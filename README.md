<p align="center">
  <img src="docs/banner.png" alt="Snapbun: quick screenshots, scribbles, recordings and colour picks" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-1c1a22?style=flat-square&logo=windows&logoColor=ff6f91" alt="Windows">
  <img src="https://img.shields.io/badge/Linux-1c1a22?style=flat-square&logo=linux&logoColor=ff6f91" alt="Linux">
  <img src="https://img.shields.io/badge/made_with-Rust-ff6f91?style=flat-square&labelColor=1c1a22" alt="Made with Rust">
  <img src="https://img.shields.io/badge/size-2_MB-ff6f91?style=flat-square&labelColor=1c1a22" alt="2 MB">
  <img src="https://img.shields.io/badge/license-MIT-ff6f91?style=flat-square&labelColor=1c1a22" alt="MIT">
</p>

<p align="center">
  Press <b>Print Screen</b>, drag a box, scribble on it, and copy, save or record it.<br>
  One small program. On Windows it waits in the tray as a pixel bunny.
</p>

<p align="center">
  <img src="docs/draw.png" alt="Snapbun drawing on a selected area" width="90%">
</p>

## What it does

### Select

Drag an area, or click a window to take exactly that window. Hover over a window for two seconds and it lights up, so you can see what a click would take. Right-click takes the whole monitor. After that, drag the edges to resize, drag inside to move, or nudge it with the arrow keys.

### Draw

Pen, line, arrow, rectangle, ellipse, highlighter, text, pixelate and numbered steps. The mouse wheel changes the size, even halfway through a shape. The tool you used last is ready as soon as you select.

The toolbar sits under the selection. The GIF and video buttons and a separate close button sit at its top-right corner.

### Copy, save, record

Copy to the clipboard, save with Ctrl+S, or record the area. Videos are MP4 at 24, 30 or 60 fps, with your computer's sound if you want it. GIFs run at 10, 15 or 30 fps. Recordings are saved in `Screenshots/Recordings` and put on the clipboard as a file, so you can paste them straight into a chat. To stop, press the record hotkey again, Alt+Shift+S, or the stop button on the small recording bar.

Shift+Print Screen is the quick version: pick an area, window or monitor and it's copied at once, no toolbar.

<table>
  <tr>
    <td width="58%"><img src="docs/colours.png" alt="Colour panel"></td>
    <td width="42%"><img src="docs/picker.png" alt="Colour picker magnifier"></td>
  </tr>
  <tr>
    <td valign="top"><b>Colours.</b> Eight defaults, your recent colours, saved swatches, a colour wheel, and an eyedropper that picks any pixel on the screen.</td>
    <td valign="top"><b>Colour picker.</b> A magnifier follows the cursor. On Windows it reads the live screen, so video and animations keep moving while you pick. Click to copy the hex code, right-click for <code>rgb()</code>.</td>
  </tr>
</table>

### The tray

<table>
  <tr>
    <td width="50%"><img src="docs/tray.png" alt="Snapbun tray menu with Picked colours open"></td>
    <td width="50%"><img src="docs/history.png" alt="Clipboard history panel"></td>
  </tr>
  <tr>
    <td valign="top"><b>Tray menu.</b> The real Windows menu, so it follows your dark or light theme. <b>Picked colours</b> lists the colours you picked as swatches; click one to copy it again.</td>
    <td valign="top"><b>Clipboard history.</b> <b>Clipboard history...</b> opens this panel with big thumbnails of your last shots. Click one to copy it again.</td>
  </tr>
</table>

Left-click the bunny for a screenshot. Right-click it for the menu. Everything you copy is also kept in a history folder (200 shots or 500 MB, oldest go first), so a shot isn't lost when you copy something else.

### Light and quiet

About 2 MB on disk and around 3 MB of memory while it waits, with no CPU use. Its windows only exist while you take a shot. It makes no sounds and shows no popups; anything it needs to tell you shows up as a small notice in the corner.

<p align="center">
  <img src="docs/settings.png" alt="Settings window" width="80%">
</p>

### Settings

A Windows 11 style settings window that follows your dark or light theme. Changes apply right away. Set hotkeys by clicking a box and pressing the keys, and set how dark or blurred the outside of the selection gets, where shots are saved, the history limits, recording and the colour picker.

## Keys

| Global | Default |
|---|---|
| Screenshot | Print Screen |
| Quick screenshot (pick an area, window or monitor, copied at once) | Shift + Print Screen |
| Whole screen straight to the clipboard | Ctrl + Print Screen |
| Colour picker | Alt + Shift + C |
| Record a GIF (pick an area, window or monitor first; press again to stop) | Alt + Shift + G |
| Record a video | Alt + Shift + R |
| Stop recording (only taken while recording) | Alt + Shift + S |

If another program already has one of these keys (Lightshot does), Snapbun moves that action to a nearby combination, tells you which, and shows the real key in the tray menu.

<details>
<summary><b>Keys inside the overlay</b></summary>
<br>

| Key | Does |
|---|---|
| P L A R E M T B N | pen, line, arrow, rectangle, ellipse, highlighter, text, pixelate, numbered steps |
| I | pick a colour from the screen |
| C | open the colour panel |
| F | filled or outlined shapes |
| G / V | record the selection as a GIF / video |
| mouse wheel | size |
| Shift while drawing | straight lines and squares |
| arrow keys | move the selection (Shift: 10 px, Ctrl: resize) |
| Enter or Ctrl+C | copy and close |
| Ctrl+S | save to your screenshots folder |
| Ctrl+Shift+S | save as... |
| Ctrl+Z / Ctrl+Y | undo / redo |
| Esc | closes a panel or drops the tool if one is active, otherwise closes the overlay |
| click (no drag) | take the window under the cursor |
| right-click | before selecting: take the monitor; after: drop the current tool |
| middle-click | close without doing anything |

In text, Enter starts a new line and Esc or Ctrl+Enter finishes.

**Colour picker:** click to copy hex, right-click to copy `rgb()`, Shift+click to keep picking, 1-9 to copy from history, arrow keys to move one pixel, mouse wheel to zoom.

</details>

## Install

Downloads are on the [releases page](https://github.com/cynbun/snapbun/releases/latest).

### Windows

Run `snapbun-<version>-setup.exe`. It installs for your user only and doesn't ask for admin. It asks where to install (default `%LOCALAPPDATA%\Programs\Snapbun`) and where to save screenshots (default `Pictures\Screenshots`; recordings go in a `Recordings` folder inside it). Then you can tick:

- Start with Windows.
- Let Snapbun use the Print Screen key. Windows 11 normally sends Print Screen to the Snipping Tool. You can change this back any time in Windows' Settings > Accessibility > Keyboard. If you skip it, Snapbun tells you once with a small notice, and Snapbun's Settings > Hotkeys has a "Turn it off" button.
- A desktop shortcut, and adding `snapbun` to PATH so it works in a terminal. Both are off by default.

Updates: Settings > General can check for new versions and install them for you. It checks once a day and only tells you; installing on its own is off until you turn it on.

### Windows, portable

Prefer not to install? Unzip `snapbun-<version>-portable.zip` anywhere and run `snapbun.exe`. Because of the `portable.txt` file in that folder, settings, picked colours and the clipboard history stay in a `snapbun-data` folder right there instead of your user profile, so the whole folder can move to another PC or a USB stick. Delete `portable.txt` to switch back to the normal locations. Updates there are a matter of unzipping the new version over the old one.

To check a download, compare it with `SHA256SUMS.txt` on the release page.

### Linux

There's no ready-made Linux download, so you build it; that takes a few minutes.

**1. Packages.** A C compiler and git for building, `grim` and `wl-clipboard` for Wayland, `wf-recorder` or `ffmpeg` for recording. The rest are small libraries most desktops already have.

Arch, CachyOS, EndeavourOS, Manjaro:

```sh
sudo pacman -S --needed base-devel git curl grim wl-clipboard wf-recorder ffmpeg libxkbcommon libxkbcommon-x11 libxcursor libxi
```

Debian, Ubuntu, Linux Mint, Pop!_OS:

```sh
sudo apt install build-essential pkg-config git curl grim wl-clipboard wf-recorder ffmpeg libxkbcommon0 libxkbcommon-x11-0 libxcursor1 libxi6
```

Fedora:

```sh
sudo dnf install gcc pkgconf-pkg-config git curl grim wl-clipboard wf-recorder ffmpeg-free libxkbcommon libxkbcommon-x11 libXcursor libXi
```

openSUSE:

```sh
sudo zypper install gcc pkg-config git curl grim wl-clipboard wf-recorder ffmpeg libxkbcommon0 libxkbcommon-x11-0 libXcursor1 libXi6
```

On X11 only, you can leave out `grim`, `wl-clipboard` and `wf-recorder`.

**2. Rust 1.88 or newer.** Many distributions ship an older one. If `rustc --version` says less, get it from [rustup.rs](https://rustup.rs).

**3. Snapbun itself:**

```sh
git clone https://github.com/cynbun/snapbun.git
cd snapbun
sh installer/linux/install.sh
```

This builds Snapbun and puts it in `~/.local/bin`, with an icon and a menu entry. To update, run `git pull`, `cargo build --release` and the install script again. Then, depending on your desktop:

- **X11:** run `snapbun` once, or `snapbun autostart on`, and it listens for the hotkeys.
- **Wayland:** apps can't grab global keys, so let your compositor do it. Install `grim` for capturing, and `wf-recorder` or `ffmpeg` for recording. For Hyprland:

```
bind = , Print, exec, snapbun capture
bind = SHIFT, Print, exec, snapbun quick
bind = CTRL, Print, exec, snapbun full
bind = ALT SHIFT, C, exec, snapbun pick
bind = ALT SHIFT, G, exec, snapbun record gif
bind = ALT SHIFT, R, exec, snapbun record video
```

The Linux version has no tray icon on purpose, because the usual tray libraries pull in GTK and would make the app several times bigger. Everything is available from the command line. The colour picker there works on a frozen copy of the screen.

## Command line

<details>
<summary><b>All commands</b></summary>
<br>

```
snapbun                 run in the background and listen for hotkeys
snapbun capture         open the screenshot overlay now
snapbun quick           pick an area, window or monitor; copied at once
snapbun pick            open the colour picker now
snapbun full            copy the whole screen to the clipboard
snapbun record gif      record an area as a GIF (run again to stop; also: record video)
snapbun colors          list picked colours
snapbun history         list clipboard history (history open, history clear)
snapbun settings        open the settings window
snapbun settings file   open the settings file (settings path just prints where it is)
snapbun autostart on    start with the system (autostart off)
snapbun doctor          check that capture, clipboard and hotkeys work here
```

</details>

## Settings file

The settings window writes to a plain text file, which you can also edit by hand. `snapbun settings file` opens it:

- Windows: `%APPDATA%\cynbun\snapbun\config\config.toml`
- Linux: `~/.config/snapbun/config.toml`

Every option is listed with its default. Delete a line to get the default back. The sections are:

- `[hotkeys]`: the global keys.
- `[keys]`: the keys inside the overlay.
- `[save]`: the folder Ctrl+S saves to (empty means `Pictures/Screenshots`), whether copying also saves a file, and whether Enter copies or saves.
- `[history]`: turn the clipboard history on or off, and set its limits.
- `[record]`: system sound in videos, frame rates, and how long a GIF may run (30 seconds by default, 0 for no limit).
- `[look]`: animations, how dark the outside gets (`dim`), the outside blur (`blur`, 0 is off), the accent colour and the default palette. The sliders button in the overlay sets dim and blur too.
- `[picker]`: what left- and right-click copy (`hex`, `rgb` or `hsl`), uppercase hex, and how many picked colours to remember.

Picked colours, saved swatches and the last tool you used are stored in `colors.json` next to the clipboard history.

## Building

You need Rust 1.88 or newer.

```sh
cargo build --release
cargo test
```

This also builds `snapbun-cli`, which only matters on Windows. The installer ships it as `snapbun.com` next to `snapbun.exe`. Typing `snapbun` in a terminal runs the .com first, which starts the .exe with the terminal attached, so you see its output.

The Windows installer needs [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
powershell -ExecutionPolicy Bypass -File installer\windows\build.ps1
```

This writes `dist\snapbun-<version>-setup.exe`.

The images in `docs/` are drawn by the app's own UI code on a made-up desktop, so they never contain anything from a real screen. The tray menu is the exception: Windows draws that one, so `__menu-shot` opens the real menu over the same made-up desktop in a window of its own and saves only that window's part of the screen. To redraw them after changing the look:

```sh
cargo build
./target/debug/snapbun __readme-art docs
./target/debug/snapbun __menu-shot docs/tray.png   # Windows only
```

## Renaming

The name lives in `src/brand.rs`: display name, command name, folder names and file prefix. To rename the app:

1. Change `src/brand.rs`.
2. In `Cargo.toml`, change the package `name`, `default-run` and the two `[[bin]]` names.
3. Change the `#define` lines at the top of `installer/windows/snapbun.iss`, then the few places in that file that still spell out `snapbun`: `OutputBaseFilename`, the PATH option and the `snapbun-cli.exe`/`snapbun.com` line in `[Files]`. Rename the file itself too, and the name in `installer/windows/build.ps1`.
4. Change `BIN`/`NAME` in `installer/linux/install.sh`.

The logo is the bunny grid at the top of `src/logo.rs` (the dark badge is drawn around it). Edit the rows, then run `snapbun __assets assets` to regenerate the PNG and ICO files.

## License

MIT. See [LICENSE](LICENSE).

## Credits

Snapbun is by [cynbun](https://github.com/cynbun): the idea, the look and the bunny, and every call on what it should do and how it should feel. Much of the code was written with an AI coding assistant (Claude) working from those decisions, then tested on real use.
