<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/musubi-dark.webp">
    <img src=".github/musubi-light.webp" width="880" alt="The onigiri and the word musubi, with a trail of rice grains leading to Musubi's window, where the MX Master 4's gesture button is given four directions and a tap.">
  </picture>
</p>

<h3 align="center">Musubi</h3>

<p align="center">Gestures and actions for any mouse, on macOS, Windows and Linux. Open source.</p>

Musubi is one app for the devices around your computer: mice, keyboards, and
later your phone. It turns their buttons, wheels and gestures into
actions on your computer, and lets them work as one.

> **Status: early.** It runs on macOS, Windows and Linux with any mouse, and does more with
> the [ones it knows](#mice).
> Windows and Linux are newer and less tried than macOS. Keyboards are not supported yet.
> Shortcuts assume a U.S. keyboard for now: where letters sit elsewhere, as on French and German
> keyboards, some press the wrong one.

## Install

Download Musubi from the [latest release](https://github.com/BrielOtero/musubi/releases/latest).

**macOS 13 or later, Apple silicon:** open the `.dmg` and drag Musubi into Applications. Musubi is
not signed with an Apple developer account, so macOS blocks it the first time: open it once, then
choose **Open Anyway** in System Settings → Privacy & Security. Musubi then asks to be allowed to
press keys, and macOS asks for that again after each update.

**Windows:** unzip `x64`, or `arm64` on an ARM computer, and run `musubi.exe`. It is not signed
either: if Windows warns, choose **More info**, then **Run anyway**.

**Linux:** for `x86_64`, or `aarch64` on an ARM computer.

| System | File | Install |
| --- | --- | --- |
| Debian 12, Ubuntu 22.04 or later | `.deb` | `sudo apt install ./musubi_*.deb` |
| Fedora, openSUSE | `.rpm` | `sudo dnf install ./musubi-*.rpm` or `sudo zypper install ./musubi-*.rpm` |
| Arch, CachyOS | `.tar.zst`, `PKGBUILD` and `musubi.install`, in one folder | `makepkg -si` |

`SHA256SUMS.txt` has every file's checksum.

## What it does today

- **Gestures and actions on the mouse's buttons:** tap, hold and move for media, shortcuts,
  back and forward, or anything else, with live feedback in the window. Each direction can
  have its own sensitivity, and the buttons can work differently in each app (not yet on
  GNOME or KDE under Wayland, which do not say which app is in front).
- **A mouse button as a joystick:** point one way and it goes on while you stay there.
  Keys such as W, A, S and D stay down; volume and scrolling repeat, faster the further you
  go. Diagonals too, with the button held or left on with a tap.
- **The mouse's own settings,** where Musubi knows the mouse. Every change is saved in the
  mouse and read back.
- **Scrolling:** wheel speed, reversed direction per axis, smooth scrolling and
  acceleration, for mouse wheels only.
- **A menu-bar app** with a native menu, Liquid Glass on macOS, and a guided permission
  setup. It keeps working with its window closed, can open at login in the background, and
  can hide its icon; opening Musubi again brings its window back.
- **One window that looks native everywhere:** the same layout in the style of the system
  it runs on (macOS, Windows 11, KDE Plasma or GNOME), light or dark, in English or
  Spanish. Settings opens in a window of its own from the sidebar, the menu, or
  ⌘, (Ctrl+, elsewhere); the sidebar hides with ⌃⌘S (Ctrl+B elsewhere).

## Mice

| Mouse | Connection | Buttons for actions and gestures | Settings kept in the mouse | Tried on a real one |
| --- | --- | --- | --- | --- |
| **ASUS ProArt MD301** | Receiver, cable, Bluetooth | Middle, back, forward, DPI, side wheel | DPI presets, polling rate, button response, profile, sleep, what each button does, battery level | Yes |
| **Logitech MX Master 4** | Bolt, Bluetooth | Middle, back, forward, gesture, mode shift, haptic panel, both wheels | DPI, SmartShift, thumb wheel direction, battery level | Not yet |
| **Logitech MX Master 3S** | Bolt, Bluetooth | Middle, back, forward, gesture, mode shift, both wheels | DPI, SmartShift, thumb wheel direction, battery level | Yes |
| **Logitech MX Master 3, 2S and the first** | Receiver, Bluetooth | As the 3S | As the 3S | Not yet |
| **Logitech G203 Prodigy** | Cable | Middle, back, forward, DPI ¹ | DPI | Yes |
| **Logitech G203 LIGHTSYNC, G102** | Cable | Middle, back, forward, DPI ¹ | DPI | Not yet |
| **Other Logitech mice** ² | Receiver, cable, Bluetooth | Those of the above the mouse lets Musubi take | Those of the above it has | Not yet |
| **Any other mouse** | Any | Middle, back, forward, up to three more, wheel tilt ³ | None | Yes |

Left and right clicks stay with the mouse, so an assignment can never take them away.

1. The DPI button reaches Musubi only after changing the mouse's own memory. Musubi asks
   first, keeps a backup, and can put it back; until then the button stops changing the DPI
   where Musubi is not running.
2. Those that speak Logitech's HID++ 2.0. Gaming mice behind a Lightspeed receiver give only
   their settings for now.
3. Those the mouse reports to the system. Many mice keep their DPI button to themselves.

**A button missing?** In Buttons, choose *A button missing? Report it*, and press the button a
few times. Musubi notes what the mouse sends, shows you the whole report, and you copy it or
open an issue with it. Nothing is sent by itself.

## What it will do

- **Keyboards,** and later your phone.
- **More mice** with their own settings, and more brands.

## How it works

```
Mouse / keyboard ──► drivers ──► core: gestures and actions ──► your computer
                 desktop app (Rust + GPUI): where you set it all up
```

## The name

*Musubi* (結び) is Japanese for tying together: a knot, a bond between people,
the threads of a braided cord. Musubi ties your devices together.

## Built with

- **Rust** and **[GPUI](https://www.gpui.rs/)** for a fast, light native app.

## Mouse pictures

Any other mouse shows Musubi's own picture of a plain one. The photos of the rest belong to
ASUS and Logitech, so Musubi may not redistribute them. The app downloads them itself the
first time it shows a mouse: ASUS's from ASUS's shop (`estore.asus.com`), and Logitech's from
the mirror the [OpenLogi](https://github.com/AprilNEA/OpenLogi) project keeps
(`assets.openlogi.org`), not from Logitech. It checks each against the sha256 pinned in
`crates/musubi-desktop/assets/renders.txt` and keeps them in your cache folder. To stop it,
turn off Download mouse pictures in Settings → General; the window then draws a plain outline
instead. `just sync-assets` fetches the same
files into the checkout, which the macOS bundle includes.

## Commands

`just` lists the everyday commands: checks on each system, running the window, installing
the app, the release notes and releases. `just hardware` opens the window with every supported
mouse simulated and connected, to try it without owning them. [just](https://github.com/casey/just) is a small command
runner (`brew install just` or `cargo install just`); CI runs the scripts it calls directly.

## Build it (macOS)

```sh
packaging/macos/bundle.sh "<code-signing identity>"   # builds and installs /Applications/Musubi.app
open /Applications/Musubi.app
```

Musubi asks to post key presses the first time; allow it in System Settings →
Privacy & Security. Signing every build with the same identity keeps that
permission. Without a terminal, its log goes to `musubi.log` beside the settings
(`~/Library/Application Support/Musubi`).

## Build it (Windows)

```sh
cargo run --release -p musubi-desktop
```

Nothing to allow first. Windows does not let Musubi press keys in a window running as
administrator unless Musubi runs as administrator too.

## Build it (Linux)

```sh
sudo cp packaging/linux/70-musubi.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger
cargo run --release -p musubi-desktop
```

The rule lets the person at the computer read their mice and use `/dev/uinput`, through
which Musubi presses keys under X11 and Wayland alike. Building needs the GTK, udev,
xkbcommon, Wayland and Vulkan development packages (the list is in
`.github/workflows/ci.yml`).

`packaging/linux/build.sh` builds the packages: an RPM for Fedora and openSUSE, a `.deb`
for Debian and Ubuntu, and a tarball that `packaging/linux/arch/PKGBUILD` installs on
Arch, each with the rule, a menu entry and the icon. It needs `cargo install
cargo-generate-rpm cargo-deb` and Python 3. Built on Debian 12, as the releases are, they run on
systems with glibc 2.35 or newer.

`cargo run -p musubi-agent -- --dry-run` runs the same agent in a terminal and
prints what it would do, without a window. `--read` prints the mouse's own settings and
`--set polling=500` (or `dpi1=1600`, `response=16`, `sleep=5`, `button:Back=Disabled`…)
changes one.

## Before a change

`scripts/check.sh` runs formatting, Clippy and every test; GitHub runs the same on each
push. The mouse code is tested against a simulated ProArt MD301 that answers like the
real one, including a mouse that sleeps, refuses or loses replies, so the settings code
can be changed without touching a real mouse.

## Releases

Release notes, which the app shows as What's new, are made from the commit messages when a
release is built ([Conventional Commits](https://www.conventionalcommits.org): `feat`, `fix`
and `perf` are listed), so a commit's subject is written for the people who will read it, and
the repository keeps no changelog file. `just notes` shows what the next release will say.
`just dev-build` builds `dev` into the `dev-build` pre-release, the Dev channel.

### Trying the first time

`just first-run` opens Musubi as on its first day, in a throwaway home folder: the opening over
the whole screen, then the first steps. It only reports what the buttons would do, and leaves
your settings alone.

### Trying updates locally

On macOS `scripts/try-update.sh install` plays a whole update: a copy of the app in a throwaway
folder downloads the newest Dev build, offers it in the sidebar and turns into it.

`scripts/try-update.sh updated|available|uptodate|offline` plays one moment with no
release behind it: the first start after an update, a newer version to download by hand, an
up-to-date check, or a feed that cannot be read. It runs an optimised build (`target/release/musubi`, made
first, unless another path follows) in a throwaway home folder with copies of your settings and
a feed it writes itself, through variables any build reads at start and logs when set:

- `MUSUBI_UPDATE_FEED`: a feed read instead of the channel's, as a path, `file://` or `http(s)://`
  address.
- `MUSUBI_VERSION`: the version to pretend is running; it is never kept as the last to open.
- `MUSUBI_UPDATED_FROM`: the version to pretend opened last, so the opening after an update plays.

## License

[AGPL-3.0](LICENSE). The projects Musubi builds on and learned from are in
[ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md).
