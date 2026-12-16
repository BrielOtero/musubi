//! Windows: input through `SendInput`, a low-level mouse hook for any mouse's extra
//! buttons, and the foreground window for the app in front. Musubi's own input carries
//! [`OURS`] in its extra info, so the hook lets it through untouched.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};

use musubi_core::{
    Action, App, Command, MouseButton, Os, Point, ScrollDirection, Scrolling, Step, SystemAction,
    any_mouse,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
        ReleaseDC,
    },
    System::{
        Shutdown::LockWorkStation,
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook},
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_MIDDLEDOWN,
            MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP,
            MOUSEINPUT, MapVirtualKeyW, SendInput,
        },
        WindowsAndMessaging::{
            CallNextHookEx, DestroyIcon, EVENT_SYSTEM_FOREGROUND, EnumWindows, GW_OWNER,
            GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetIconInfo, GetMessageW, GetWindow,
            GetWindowLongW, GetWindowThreadProcessId, HICON, ICONINFO, IsWindowVisible, MSG,
            MSLLHOOKSTRUCT, PrivateExtractIconsW, SetWindowsHookExW, WH_MOUSE_LL, WHEEL_DELTA,
            WINEVENT_OUTOFCONTEXT, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_XBUTTONDOWN,
            WM_XBUTTONUP, WS_EX_TOOLWINDOW, XBUTTON1, XBUTTON2,
        },
    },
};

use crate::{controls::Controls, keymaps::windows as keys, shortcut};

/// Marks the input Musubi sends ("musubi" in ASCII), so its own hook passes it on.
const OURS: usize = 0x6d75_7375_6269;

/// Each key Musubi holds down, by how many actions hold it, so one action letting go of
/// Control does not lift it from under another.
static HELD: Mutex<Option<HashMap<u16, u32>>> = Mutex::new(None);

fn send(inputs: &[INPUT]) {
    let size = i32::try_from(std::mem::size_of::<INPUT>()).unwrap_or(i32::MAX);
    let count = u32::try_from(inputs.len()).unwrap_or(u32::MAX);
    // SAFETY: the slice holds `count` initialised inputs of the size given.
    let sent = unsafe { SendInput(count, inputs.as_ptr(), size) };
    if sent != count {
        // An elevated window in front refuses input from a program that is not.
        tracing::warn!(sent, count, "Windows took only part of the input");
    }
}

fn key_input(key: u16, down: bool) -> INPUT {
    // SAFETY: a plain lookup with no pointers.
    let scan = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC) };
    let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
    if keys::extended(key) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: u16::try_from(scan).unwrap_or(0),
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OURS,
            },
        },
    }
}

fn mouse_input(flags: u32, data: i32, dx: i32, dy: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                // The wheel's signed delta, carried in an unsigned field.
                mouseData: data.cast_unsigned(),
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OURS,
            },
        },
    }
}

/// Presses or lets go of keys, counting holds so shared modifiers stay down while needed.
fn keys_held(order: &[u16], down: bool) {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    let held = held.get_or_insert_with(HashMap::new);
    let mut inputs = Vec::new();
    let keys: Vec<u16> = if down {
        order.to_vec()
    } else {
        order.iter().rev().copied().collect()
    };
    for key in keys {
        let count = held.entry(key).or_default();
        let changes = if down {
            *count += 1;
            *count == 1
        } else {
            *count = count.saturating_sub(1);
            *count == 0
        };
        if *count == 0 {
            held.remove(&key);
        }
        if changes {
            inputs.push(key_input(key, down));
        }
    }
    send(&inputs);
}

fn chord(usage: u8, modifiers: u8) -> Option<Vec<u16>> {
    let Some(key) = keys::key(usage) else {
        tracing::warn!(usage, "no Windows key for this usage");
        return None;
    };
    let mut order: Vec<u16> = keys::MODIFIERS
        .iter()
        .filter(|(bit, _)| modifiers & bit != 0)
        .map(|&(_, key)| key)
        .collect();
    order.push(key);
    Some(order)
}

fn tap_keys(order: &[u16]) {
    keys_held(order, true);
    keys_held(order, false);
}

fn click(button: MouseButton, down: bool) {
    let (flags, data) = match (button, down) {
        (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (MouseButton::Back, true) => (MOUSEEVENTF_XDOWN, i32::from(XBUTTON1)),
        (MouseButton::Back, false) => (MOUSEEVENTF_XUP, i32::from(XBUTTON1)),
        (MouseButton::Forward, true) => (MOUSEEVENTF_XDOWN, i32::from(XBUTTON2)),
        (MouseButton::Forward, false) => (MOUSEEVENTF_XUP, i32::from(XBUTTON2)),
    };
    send(&[mouse_input(flags, data, 0, 0)]);
}

fn notch(direction: ScrollDirection) {
    let delta = i32::try_from(WHEEL_DELTA).unwrap_or(120);
    let (flags, data) = match direction {
        ScrollDirection::Up => (MOUSEEVENTF_WHEEL, delta),
        ScrollDirection::Down => (MOUSEEVENTF_WHEEL, -delta),
        ScrollDirection::Left => (MOUSEEVENTF_HWHEEL, -delta),
        ScrollDirection::Right => (MOUSEEVENTF_HWHEEL, delta),
    };
    send(&[mouse_input(flags, data, 0, 0)]);
}

/// Windows' own shortcuts for the desktop.
fn system(action: SystemAction) {
    const ARROW_LEFT: u16 = 0x25;
    const ARROW_RIGHT: u16 = 0x27;
    const TAB: u16 = 0x09;
    const D: u16 = 0x44;
    const S: u16 = 0x53;
    let win = keys::WINDOWS_KEY;
    match action {
        // Task View shows every window and desktop; Windows has no view of one app's.
        SystemAction::Overview | SystemAction::AppWindows => tap_keys(&[win, TAB]),
        SystemAction::ShowDesktop => tap_keys(&[win, D]),
        SystemAction::Apps => tap_keys(&[win]),
        SystemAction::PreviousDesktop => tap_keys(&[win, keys::CONTROL, ARROW_LEFT]),
        SystemAction::NextDesktop => tap_keys(&[win, keys::CONTROL, ARROW_RIGHT]),
        SystemAction::Search => tap_keys(&[win, S]),
        SystemAction::Screenshot => tap_keys(&[win, keys::SHIFT, S]),
        // Input that types Win+L is ignored; the system call is not.
        SystemAction::LockScreen => {
            // SAFETY: no arguments; it only asks the session to lock.
            if unsafe { LockWorkStation() } == 0 {
                tracing::warn!("Windows did not lock the screen");
            }
        }
    }
}

pub fn execute(step: Step) {
    let (action, down) = match step {
        Step::Press(action) => (action, true),
        Step::Release(action) => (action, false),
        // Never made here: Windows animates no mouse's swipe (`glides`).
        Step::Glide(_) => return,
    };
    match action {
        Action::Key { usage, modifiers } => {
            if let Some(order) = chord(usage, modifiers) {
                keys_held(&order, down);
            }
        }
        Action::Command(command) => {
            let (usage, modifiers) = Command::keys(command, Os::Windows);
            if let Some(order) = chord(usage, modifiers) {
                keys_held(&order, down);
            }
        }
        Action::Media(usage) => match keys::media(usage) {
            Some(key) => keys_held(&[key], down),
            None => tracing::warn!(usage, "no Windows key for this media usage"),
        },
        Action::Click(button) => click(button, down),
        Action::Scroll(direction) if down => notch(direction),
        Action::System(action) if down => system(action),
        Action::Scroll(_) | Action::System(_) => {}
    }
}

/// Windows lets any program send input, except to windows running as administrator.
pub fn prepare() -> bool {
    true
}

pub fn allowed() -> bool {
    true
}

pub fn set_scrolling(scrolling: Scrolling) {
    if scrolling != Scrolling::default() {
        tracing::info!("scrolling stays as the system sets it: Musubi changes it on macOS only");
    }
}

pub fn pointer() -> Option<Point> {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: the point lives across the call.
    (unsafe { GetCursorPos(&mut at) } != 0).then(|| (f64::from(at.x), f64::from(at.y)))
}

fn process_path(pid: u32) -> Option<String> {
    // SAFETY: only asks for the image name; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut buffer = vec![0u16; 1024];
    let mut length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    // SAFETY: the buffer holds `length` UTF-16 units.
    let read = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
    // SAFETY: the handle came from OpenProcess above.
    unsafe { CloseHandle(process) };
    (read != 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
}

/// An app by its executable: Windows names apps by their program file, which stays the
/// same wherever it is installed, so that is its identity across computers.
fn app_at(path: String) -> App {
    let file = Path::new(&path);
    let name = file
        .file_stem()
        .map_or_else(|| path.clone(), |stem| stem.to_string_lossy().into_owned());
    let bundle = file
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase());
    App { name, path, bundle }
}

fn window_app(window: HWND) -> Option<App> {
    if window.is_null() {
        return None;
    }
    let mut pid = 0;
    // SAFETY: the window handle came from the system; pid lives across the call.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    process_path(pid).map(app_at)
}

pub fn front_app() -> Option<App> {
    // SAFETY: no arguments.
    window_app(unsafe { GetForegroundWindow() }).map(display_name)
}

static FRONT_CHANGED: OnceLock<Box<dyn Fn(Option<App>) + Send + Sync>> = OnceLock::new();

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if let Some(changed) = FRONT_CHANGED.get() {
        changed(window_app(window));
    }
}

/// Runs `install` on a thread of its own that then pumps the messages its hook needs.
fn hook_thread(name: &str, install: impl FnOnce() + Send + 'static) {
    let started = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            install();
            let mut message = MSG::default();
            // SAFETY: the message lives across each call; a null window takes the thread's.
            while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {}
        });
    if let Err(error) = started {
        tracing::warn!(%error, name, "could not start a hook thread");
    }
}

pub fn watch_front_app(changed: impl Fn(Option<App>) + Send + Sync + 'static) {
    if FRONT_CHANGED.set(Box::new(changed)).is_err() {
        return;
    }
    hook_thread("musubi-front-app", || {
        // SAFETY: an out-of-context hook on this thread, which pumps messages after.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(foreground_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_null() {
            tracing::warn!("Windows refused to report the front app");
        }
    });
}

unsafe extern "system" fn listed(window: HWND, apps: LPARAM) -> i32 {
    // SAFETY: `apps` is the vector `running_apps` passed, alive for the enumeration.
    let apps = unsafe { &mut *(apps as *mut Vec<App>) };
    // SAFETY: plain queries on a window the system enumerated.
    let shown = unsafe {
        IsWindowVisible(window) != 0
            && GetWindow(window, GW_OWNER).is_null()
            && GetWindowLongW(window, GWL_EXSTYLE).cast_unsigned() & WS_EX_TOOLWINDOW == 0
    };
    if shown && let Some(app) = window_app(window) {
        apps.push(display_name(app));
    }
    1
}

/// The apps with a window on the taskbar now, by name.
pub fn running_apps() -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    // SAFETY: the callback only reads windows and pushes to `apps`, which outlives the call.
    unsafe { EnumWindows(Some(listed), &raw mut apps as LPARAM) };
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.path == b.path);
    apps
}

/// The Start menu's folders, everyone's and this user's.
fn start_menus() -> Vec<PathBuf> {
    let programs = r"Microsoft\Windows\Start Menu\Programs";
    ["ProgramData", "APPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|root| PathBuf::from(root).join(programs))
        .collect()
}

fn shortcuts_in(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            shortcuts_in(&path, found);
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
        {
            found.push(path);
        }
    }
}

/// Every app the Start menu lists, by the shortcut's name, without uninstallers.
pub fn installed_apps() -> Vec<App> {
    let mut found = Vec::new();
    for folder in start_menus() {
        shortcuts_in(&folder, &mut found);
    }
    let mut apps: Vec<App> = Vec::new();
    for shortcut in found {
        let Some(name) = shortcut
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
        else {
            continue;
        };
        if name.to_lowercase().contains("uninstall") {
            continue;
        }
        let Some(link) = std::fs::read(&shortcut)
            .ok()
            .and_then(|bytes| shortcut::read(&bytes))
        else {
            continue;
        };
        let target = match shortcut::process_start(&link) {
            Some(program) => launched(&link.target, &program),
            None => Some(link.target),
        };
        let Some(target) = target
            .filter(|target| target.to_lowercase().ends_with(".exe"))
            .filter(|target| Path::new(target).is_file())
        else {
            continue;
        };
        let app = App {
            name,
            ..app_at(target)
        };
        if !apps.iter().any(|listed| listed.is(&app)) {
            apps.push(app);
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

/// The program a launcher stub starts, in its newest version folder beside the stub:
/// `<App>\Update.exe` starts `<App>\app-1.0.9\<App>.exe`.
fn launched(stub: &str, program: &str) -> Option<String> {
    let folder = Path::new(stub).parent()?;
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = shortcut::app_version(&name)?;
            let path = entry.path().join(program);
            path.is_file().then_some((version, path))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, path)| path.to_string_lossy().into_owned())
}

/// The Start menu's name for a program, read once: a program file gives only its short name.
fn display_name(app: App) -> App {
    static NAMES: OnceLock<Vec<App>> = OnceLock::new();
    match NAMES
        .get_or_init(installed_apps)
        .iter()
        .find(|named| named.is(&app))
    {
        Some(named) => App {
            name: named.name.clone(),
            ..app
        },
        None => app,
    }
}

/// An app's icon from its program file, `pixels` wide, as a PNG.
pub fn app_icon_png(executable: &str, pixels: f64) -> Option<Vec<u8>> {
    let size = pixels.round() as i32;
    let wide: Vec<u16> = executable.encode_utf16().chain([0]).collect();
    let mut icon: HICON = std::ptr::null_mut();
    // SAFETY: the name is nul-ended and lives across the call; one icon is asked for.
    let found = unsafe {
        PrivateExtractIconsW(
            wide.as_ptr(),
            0,
            size,
            size,
            &mut icon,
            std::ptr::null_mut(),
            1,
            0,
        )
    };
    if found == 0 || icon.is_null() {
        return None;
    }
    let pixels = icon_pixels(icon, size);
    // SAFETY: the icon came from PrivateExtractIconsW and is not used after.
    unsafe { DestroyIcon(icon) };
    let pixels = pixels?;
    let side = u32::try_from(size).ok()?;
    tiny_skia::Pixmap::from_vec(pixels, tiny_skia::IntSize::from_wh(side, side)?)?
        .encode_png()
        .ok()
}

/// An icon's colour bitmap as premultiplied RGBA, the order the PNG encoder takes.
fn icon_pixels(icon: HICON, size: i32) -> Option<Vec<u8>> {
    let mut info = ICONINFO::default();
    // SAFETY: the info lives across the call; its bitmaps are deleted below.
    if unsafe { GetIconInfo(icon, &mut info) } == 0 {
        return None;
    }
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
            biWidth: size,
            // Negative for rows from the top, as the PNG wants them.
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let side = usize::try_from(size).ok()?;
    let read = |bitmap, header: &mut BITMAPINFO| {
        let mut pixels = vec![0u8; side * side * 4];
        // SAFETY: the buffer holds `size` rows of 32-bit pixels; the screen's context is
        // released once read.
        let rows = unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let rows = GetDIBits(
                screen,
                bitmap,
                0,
                size.cast_unsigned(),
                pixels.as_mut_ptr().cast(),
                header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(std::ptr::null_mut(), screen);
            rows
        };
        (rows != 0).then_some(pixels)
    };
    let pixels = read(info.hbmColor, &mut header);
    // Old icons leave every alpha at zero and mark their see-through pixels in the mask:
    // white there, black where the colour shows.
    let any_alpha = pixels
        .as_ref()
        .is_some_and(|pixels| pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    let mask = if any_alpha {
        None
    } else {
        read(info.hbmMask, &mut header.clone())
    };
    // SAFETY: GetIconInfo made these copies for the caller to delete.
    unsafe {
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
    }
    let mut pixels = pixels?;
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel.swap(0, 2);
        if !any_alpha {
            let see_through = mask
                .as_ref()
                .and_then(|mask| mask.get(index * 4))
                .is_some_and(|value| *value != 0);
            pixel[3] = if see_through { 0 } else { 255 };
        }
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = u8::try_from(u16::from(*channel) * alpha / 255).unwrap_or(u8::MAX);
        }
    }
    Some(pixels)
}

/// Any mouse's controls Musubi takes, and those whose release it still takes.
static CONTROLS: Controls = Controls::new();
static BUTTONS_CHANGED: OnceLock<Box<dyn Fn(u16) + Send + Sync>> = OnceLock::new();

/// High word of a hook's mouse data: which side button, or the wheel's delta.
fn high_word(data: u32) -> u16 {
    (data >> 16) as u16
}

unsafe extern "system" fn mouse_hook(code: i32, message: WPARAM, info: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_MOUSE_LL the system passes an MSLLHOOKSTRUCT.
        let event = unsafe { &*(info as *const MSLLHOOKSTRUCT) };
        if event.dwExtraInfo != OURS {
            let message = u32::try_from(message).unwrap_or(0);
            let side = match high_word(event.mouseData) {
                XBUTTON1 => any_mouse::BACK,
                XBUTTON2 => any_mouse::FORWARD,
                _ => 0,
            };
            let (bit, down) = match message {
                WM_MBUTTONDOWN => (any_mouse::MIDDLE, Some(true)),
                WM_MBUTTONUP => (any_mouse::MIDDLE, Some(false)),
                WM_XBUTTONDOWN => (side, Some(true)),
                WM_XBUTTONUP => (side, Some(false)),
                WM_MOUSEHWHEEL if (high_word(event.mouseData) as i16) < 0 => {
                    (any_mouse::WHEEL_LEFT, None)
                }
                WM_MOUSEHWHEEL => (any_mouse::WHEEL_RIGHT, None),
                _ => (0, None),
            };
            let told = match message {
                WM_MBUTTONDOWN => Some("mouse button 3 down".to_owned()),
                WM_XBUTTONDOWN => Some(format!(
                    "mouse side button {} down",
                    high_word(event.mouseData)
                )),
                WM_MOUSEHWHEEL => Some("wheel tilted".to_owned()),
                _ => None,
            };
            if let Some(told) = told {
                crate::recording::note(|| format!("the system: {told}"));
            }
            if let Some(reports) = (bit != 0).then(|| CONTROLS.event(bit, down)).flatten() {
                if let Some(changed) = BUTTONS_CHANGED.get() {
                    reports.into_iter().for_each(changed);
                }
                return 1;
            }
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, message, info) }
}

pub fn watch_buttons(on_change: impl Fn(u16) + Send + Sync + 'static) {
    if BUTTONS_CHANGED.set(Box::new(on_change)).is_err() {
        return;
    }
    hook_thread("musubi-mouse-hook", || {
        // SAFETY: a low-level hook needs no module and runs on this thread's messages.
        let hook =
            unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), std::ptr::null_mut(), 0) };
        if hook.is_null() {
            tracing::warn!("Windows refused the mouse hook; any mouse's buttons go unread");
        }
    });
}

pub fn bind_buttons(bound: u16) {
    if let (Some(held), Some(changed)) = (CONTROLS.bind(bound), BUTTONS_CHANGED.get()) {
        changed(held);
    }
}

/// The controls the connected mice have, from Raw Input: each mouse's number of buttons and
/// whether its wheel tilts.
pub fn any_mouse_controls() -> Option<u16> {
    use windows_sys::Win32::UI::Input::{
        GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RID_DEVICE_INFO,
        RIDI_DEVICEINFO, RIM_TYPEMOUSE,
    };
    let entry = u32::try_from(std::mem::size_of::<RAWINPUTDEVICELIST>()).ok()?;
    let mut count = 0u32;
    // SAFETY: a null list only asks for the count, written to `count`.
    if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, entry) } == u32::MAX {
        return None;
    }
    let mut devices = vec![RAWINPUTDEVICELIST::default(); usize::try_from(count).ok()?];
    // SAFETY: the list holds `count` entries of the size passed.
    let listed = unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, entry) };
    if listed == u32::MAX {
        return None;
    }
    let size = u32::try_from(std::mem::size_of::<RID_DEVICE_INFO>()).ok()?;
    let controls = devices
        .iter()
        .take(usize::try_from(listed).ok()?)
        .filter(|device| device.dwType == RIM_TYPEMOUSE)
        .filter_map(|device| {
            let mut info = RID_DEVICE_INFO {
                cbSize: size,
                ..Default::default()
            };
            let mut length = size;
            // SAFETY: `info` is a whole RID_DEVICE_INFO with its size set, as the call asks.
            let read = unsafe {
                GetRawInputDeviceInfoW(
                    device.hDevice,
                    RIDI_DEVICEINFO,
                    (&raw mut info).cast(),
                    &mut length,
                )
            };
            (read != u32::MAX && read != 0).then(|| {
                // SAFETY: a mouse's entry fills the union's mouse member.
                let mouse = unsafe { info.Anonymous.mouse };
                controls_of(mouse.dwNumberOfButtons, mouse.fHasHorizontalWheel != 0)
            })
        })
        .fold(0, |all, controls| all | controls);
    Some(controls)
}

/// Windows reports buttons by number and delivers only the first five (left, right, middle,
/// back, forward), so a sixth and later never reach an app.
fn controls_of(buttons: u32, tilts: bool) -> u16 {
    use musubi_core::any_mouse::{BACK, FORWARD, MIDDLE, WHEEL_LEFT, WHEEL_RIGHT};
    let buttons = [(3, MIDDLE), (4, BACK), (5, FORWARD)]
        .into_iter()
        .filter(|(needed, _)| buttons >= *needed)
        .fold(0, |bits, (_, bit)| bits | bit);
    if tilts {
        buttons | WHEEL_LEFT | WHEEL_RIGHT
    } else {
        buttons
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_has_the_controls_its_button_count_reaches() {
        use musubi_core::any_mouse::{BACK, FORWARD, MIDDLE, WHEEL_LEFT, WHEEL_RIGHT};
        assert_eq!(controls_of(2, false), 0, "a touchpad's two buttons");
        assert_eq!(controls_of(3, false), MIDDLE);
        assert_eq!(
            controls_of(5, true),
            MIDDLE | BACK | FORWARD | WHEEL_LEFT | WHEEL_RIGHT
        );
        assert_eq!(
            controls_of(16, false),
            MIDDLE | BACK | FORWARD,
            "past five never arrive"
        );
    }

    #[test]
    fn a_windows_app_is_known_by_its_program_file() {
        let app = app_at(r"C:\Program Files\Google\Chrome\Application\chrome.exe".into());
        assert_eq!(app.name, "chrome");
        assert_eq!(app.bundle.as_deref(), Some("chrome.exe"));
    }
}
