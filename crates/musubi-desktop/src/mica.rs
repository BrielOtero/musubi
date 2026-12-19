//! What Musubi asks of Windows for its windows: Mica, the material Windows 11 draws behind a
//! window (GPUI asks for it, Musubi leaves the window clear for it and tints it with the
//! theme), hiding one while it readies, and covering a whole screen.

use std::sync::OnceLock;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    Graphics::Dwm::{
        DWMSBT_TRANSIENTWINDOW, DWMWA_CLOAK, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    },
    System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
};

/// Windows 11 22H2, the first to let an app ask for Mica (DWMWA_SYSTEMBACKDROP_TYPE). Before
/// it GPUI asks for nothing, and a clear window would show the desktop through.
const FIRST_BUILD: u32 = 22621;

/// Whether this Windows draws Mica behind the window.
pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| build().is_some_and(|build| build >= FIRST_BUILD))
}

fn build() -> Option<u32> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let (key, name) = (
        wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
        wide("CurrentBuildNumber"),
    );
    let mut data = [0_u16; 16];
    let mut size = size_of_val(&data) as u32;
    // SAFETY: both strings end in a nul, and `data` holds the `size` bytes offered.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if read != ERROR_SUCCESS {
        return None;
    }
    let units = &data[..(size as usize / 2)];
    String::from_utf16_lossy(units)
        .trim_end_matches('\0')
        .parse()
        .ok()
}

/// Tints the window's Mica and frame dark or light. GPUI sets them to the system's theme,
/// which a theme chosen in Musubi can differ from.
pub fn set_dark(window: &gpui::Window, dark: bool) {
    set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
}

/// Gives the window a flyout's material and round corners, as Windows 11 draws its menus.
/// Asked after GPUI's Mica, which readies the window for any system material.
pub fn make_flyout(window: &gpui::Window) {
    set(window, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW);
    set(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
}

/// Hides the window from the screen while it still draws, or shows it again: cloaked, as
/// Windows keeps apps it readies ahead of time.
pub fn set_seen(window: &gpui::Window, seen: bool) {
    set(window, DWMWA_CLOAK, i32::from(!seen));
}

/// Stretches the window's drawing area over its whole screen, the taskbar with it. GPUI keeps
/// a frame's border around even a borderless window (8 px on three sides, measured on Windows
/// 11), so the window is made that much larger than the screen.
pub fn cover_screen(window: &gpui::Window) {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{
            ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
            MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{GetClientRect, HWND_TOPMOST, SWP_NOACTIVATE, SetWindowPos},
    };
    let Some(hwnd) = hwnd(window) else {
        return;
    };
    let place = |rect: RECT| {
        // SAFETY: the handle is GPUI's live window.
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE,
            );
        }
    };
    // SAFETY: the handle is GPUI's live window; `info` is sized as the call expects.
    let screen = unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        info.rcMonitor
    };
    place(screen);
    // Where the drawing area landed, on the screen.
    // SAFETY: as above; both out values live across their calls.
    let drawn = unsafe {
        let mut client: RECT = std::mem::zeroed();
        let mut origin = POINT { x: 0, y: 0 };
        if GetClientRect(hwnd, &mut client) == 0 || ClientToScreen(hwnd, &mut origin) == 0 {
            return;
        }
        RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + client.right,
            bottom: origin.y + client.bottom,
        }
    };
    place(RECT {
        left: 2 * screen.left - drawn.left,
        top: 2 * screen.top - drawn.top,
        right: 2 * screen.right - drawn.right,
        bottom: 2 * screen.bottom - drawn.bottom,
    });
}

fn hwnd(window: &gpui::Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as _),
        _ => None,
    }
}

/// Sets a window attribute that takes a 32-bit value, as each here does.
fn set(window: &gpui::Window, attribute: i32, value: i32) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };
    // SAFETY: the handle is GPUI's live window, and `value` is the 32 bits it reads.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute as u32,
            (&raw const value).cast(),
            size_of::<i32>() as u32,
        );
    }
}
