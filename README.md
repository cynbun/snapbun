<p align="center"><img src="assets/logo-512.png" width="128" alt="Snapbun"></p>

# Snapbun

Snapbun is a small screenshot tool for Windows and Linux. Press Print Screen, drag a box, scribble on it if you want, and copy or save it. It also has a colour picker that remembers every colour you pick.

It's one 1.7 MB file. While it waits in the background it uses about 3 MB of memory and no CPU. It only creates a window while you're taking a shot.

## What it does

- **Selecting:** drag to pick a region, click a window to take exactly that window (it lights up as you hover), or right-click to take the whole monitor. Drag the edges or corners to resize, drag inside to move it, and use the arrow keys to nudge it a pixel at a time.
- **Drawing:** pen, line, arrow, rectangle, ellipse, highlighter, text, pixelate (to hide things) and numbered steps. Shift gives straight lines and perfect squares. The mouse wheel changes the size, even halfway through a shape or while typing. The tool you used last is ready as soon as you select.
- **Colours:** eight default colours, your recently used ones, a row of saved swatches, and a colour wheel with a brightness slider.
- **Darken and blur:** the sliders button in the toolbar sets how dark the area outside your selection gets, in which colour, and can blur it (off by default). Changes are saved for next time.
- **Recording:** record the selected area as a GIF or an MP4 video (with sound, if you want). Start from the toolbar, with G or V in the overlay, or with a hotkey that lets you pick an area, a window or a monitor first. A small pill shows the time and a Stop button, and stays out of the recording. Finished recordings are saved and put on the clipboard as a file, ready to paste into a chat.
- **Copying and saving:** copy to the clipboard, save to a folder in one keystroke, or "save as" anywhere.
- **Clipboard history:** every shot you copy is also kept in its own history folder, so nothing is lost when you copy something else. It's on by default and keeps the last 200 shots or 500 MB, whichever comes first.
- **Colour picker:** a magnifier follows the cursor and shows the live pixels under it; the screen keeps running while you pick (Windows; on Linux the screen is frozen while picking). The colour panel in the overlay has its own eyedropper too. Click to copy the hex code, right-click for `rgb()`, and Shift+click to keep picking. Picked colours are kept between runs; press 1-9 to copy one again.
- **Quiet:** Snapbun makes no sounds. Messages show as a small notice in the corner, never as a popup.
- **Pixelate outline:** pixelated areas get a thin outline while you edit, so they are easy to see. It is not part of the copied image.
- **Settings:** a settings window in the style of Windows 11 (tray menu > Settings, or `snapbun settings`). Changes apply right away, hotkeys included. Everything is also in a plain text file for advanced options.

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

**Inside the overlay:**

| Key | Does |
|---|---|
| P L A R E M T B N | pen, line, arrow, rectangle, ellipse, highlighter, text, pixelate, numbered steps |
| I | pick a colour from the screen |
| C | open the colour panel |
| F | filled or outlined shapes |
| G / V | record the selection as a GIF / video |
| mouse wheel | size (zoom in the picker) |
| Enter or Ctrl+C | copy and close |
| Ctrl+S | save to your screenshots folder |
| Ctrl+Shift+S | save as... |
| Ctrl+Z / Ctrl+Y | undo / redo |
| Esc | closes a panel or drops the tool if one is active, otherwise closes the overlay |
| click (no drag) | take the window under the cursor |
| right-click | before selecting: take the monitor; after: drop the current tool |
| middle-click | close without doing anything |

**Colour picker:** click to copy hex, right-click to copy `rgb()`, Shift+click to keep picking, 1-9 to copy from history, arrow keys to move one pixel, mouse wheel to zoom.

## Install

### Windows

Run `snapbun-<version>-setup.exe`. It installs for your user only and doesn't ask for admin. You can tick:

- **Start with Windows.**
- **Let Snapbun use the Print Screen key.** Windows 11 normally sends Print Screen to the Snipping Tool. You can change this back any time in Settings > Accessibility > Keyboard. If you skip it, Snapbun offers to change it the first time it starts.

Snapbun then sits in the tray. Left-click the bunny for a screenshot; right-click it for the menu (folders, settings, start with Windows, quit).

### Linux

```sh
sh installer/linux/install.sh
```

This builds Snapbun if needed and puts it in `~/.local/bin`, with an icon and a menu entry.

- **X11:** run `snapbun` once, or `snapbun autostart on`, and it listens for Print Screen.
- **Wayland:** apps can't grab global keys, so let your compositor do it. Install `grim` for capturing. For Hyprland:

```
bind = , Print, exec, snapbun capture
bind = SHIFT, Print, exec, snapbun quick
bind = CTRL, Print, exec, snapbun full
bind = ALT SHIFT, C, exec, snapbun pick
bind = ALT SHIFT, G, exec, snapbun record gif
bind = ALT SHIFT, R, exec, snapbun record video
```

The Linux version has no tray icon on purpose, because the usual tray libraries pull in GTK and would make the app several times bigger. Everything is available from the command line.

## Command line

```
snapbun                 run in the background and listen for hotkeys
snapbun capture         open the screenshot overlay now
snapbun pick            open the colour picker now
snapbun full            copy the whole screen to the clipboard
snapbun colors          list picked colours
snapbun history         list clipboard history (history open, history clear)
snapbun settings        open the settings file (settings path just prints it)
snapbun autostart on    start with the system (autostart off)
snapbun doctor          check that capture, clipboard and hotkeys work here
```

## Settings

`snapbun settings` opens the file:

- Windows: `%APPDATA%\cynbun\snapbun\config\config.toml`
- Linux: `~/.config/snapbun/config.toml`

Every option is listed with its default. Delete a line to get the default back. The main ones are:

- `[hotkeys]`: the global keys.
- `[keys]`: the keys inside the overlay.
- `[save] folder`: where Ctrl+S saves. Empty means `Pictures/Screenshots`.
- `[save] save_on_copy`: also save a file every time you copy. Off by default.
- `[save] enter_action`: whether Enter copies or saves.
- `[history]`: turn the clipboard history on or off, and set its limits.
- `[look]`: turn animations on or off, how dark the outside gets (`dim`), the outside blur (`blur`, 0 is off), the accent colour and the default palette. The first three can also be set from the sliders button in the overlay.
- `[picker]`: what left- and right-click copy (`hex`, `rgb` or `hsl`), uppercase hex, and how many picked colours to remember.

Picked colours, saved swatches and the last tool you used are stored in `colors.json` next to the clipboard history.

## Building

You need Rust 1.85 or newer.

```sh
cargo build --release
cargo test
```

The Windows installer needs [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
powershell -ExecutionPolicy Bypass -File installer\windows\build.ps1
```

This writes `dist\snapbun-<version>-setup.exe`.

## Renaming

The name lives in `src/brand.rs`: display name, command name, folder names and file prefix. To rename the app:

1. Change `src/brand.rs`.
2. Change `name` in `Cargo.toml`.
3. Change the `#define` lines at the top of `installer/windows/snapbun.iss`.
4. Change `BIN`/`NAME` in `installer/linux/install.sh`.

The logo is the bunny grid at the top of `src/logo.rs` (the dark badge is drawn around it). Edit the rows, then run `snapbun __assets assets` to regenerate the PNG and ICO files.

## License

MIT

## Credits

Snapbun is by [cynbun](https://github.com/cynbun): the idea, the look and the bunny, and every call on what it should do and how it should feel. Much of the code was written with an AI coding assistant (Claude) working from those decisions, then tested on real use.
