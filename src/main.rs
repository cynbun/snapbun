#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![allow(clippy::field_reassign_with_default, clippy::too_many_arguments)]

mod app;
mod blur;
mod brand;
mod capture;
mod color;
mod config;
mod font;
mod history;
mod histwin;
mod icons;
mod ipc;
mod keys;
#[cfg(windows)]
mod livepick;
mod logo;
mod notice;
mod output;
mod overlay;
mod platform;
mod readme_art;
mod record;
mod recui;
mod settings;
mod shapes;
mod store;
#[cfg(windows)]
mod tray;
mod update;

use app::{App, Job, Leftover};
use config::Config;

fn help() -> String {
    let c = Config::default();
    format!(
        "{name} {ver}: {tag}

Usage:
  {bin}                 run in the background and listen for hotkeys
  {bin} capture         open the screenshot overlay now
  {bin} pick            open the colour picker now
  {bin} quick           pick an area, window or monitor; copied at once
  {bin} full            copy the whole screen to the clipboard
  {bin} record gif      record an area as a GIF (again to stop; also: record video)
  {bin} colors          list picked colours (newest first)
  {bin} history         list clipboard history  (history open | history clear)
  {bin} settings        open the settings window (settings file: the text file, settings path: print it)
  {bin} autostart on    start with the system   (autostart off)
  {bin} quit            stop the copy running in the background
  {bin} doctor          check that hotkeys, capture and clipboard work here
  {bin} --help | --version

Default hotkeys:
  {cap:<20} screenshot
  {pick:<20} colour picker
  {full:<20} whole screen to clipboard
  {gif:<20} record a GIF (press again to stop)
  {vid:<20} record a video

In the overlay:
  drag to select, click a window to take it, right-click for the monitor
  P pen  L line  A arrow  R rectangle  E ellipse  M highlighter  T text
  B pixelate  N numbered steps  I eyedropper  C colours  F filled shapes
  G record a GIF  V record a video
  mouse wheel: size    Shift: straight lines and squares
  arrows: nudge the selection (Shift: 10 px, Ctrl: resize)
  text: Enter for a new line, Esc or Ctrl+Enter to finish
  Enter or Ctrl+C: copy    Ctrl+S: save    Ctrl+Shift+S: save as
  Ctrl+Z / Ctrl+Y: undo / redo    right-click: drop the tool
  Esc: drop the tool or close a panel, otherwise close
  middle-click: close right away
  the sliders button sets how dark and blurry the outside is

Colour picker:
  click: copy hex    right-click: copy rgb()    Shift+click: keep picking
  1-9: copy from history    arrows: move one pixel    wheel: zoom

Everything is configurable in the settings file.
",
        name = brand::NAME,
        ver = env!("CARGO_PKG_VERSION"),
        tag = brand::TAGLINE,
        bin = brand::BIN,
        cap = c.hotkeys.capture,
        pick = c.hotkeys.pick_color,
        full = c.hotkeys.full_to_clipboard,
        gif = c.hotkeys.record_gif,
        vid = c.hotkeys.record_video,
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    if !cmd.is_empty() {
        platform::attach_console();
    }
    // Pop-up menus (the tray menu) follow the Windows dark/light app theme.
    platform::follow_system_menu_theme();
    let code = match cmd {
        "" | "daemon" | "run" => run_daemon(),
        "capture" | "shot" => run_once(Job::Capture),
        "pick" | "picker" => run_once(Job::Pick),
        "full" => run_once(Job::FullToClipboard),
        "quick" => run_once(Job::QuickCapture),
        "record" => record_cmd(args.get(1).map(String::as_str)),
        "colors" | "colours" => list_colors(),
        "history" => history_cmd(args.get(1).map(String::as_str)),
        "settings" | "config" => settings_cmd(args.get(1).map(String::as_str)),
        "autostart" => autostart_cmd(args.get(1).map(String::as_str)),
        "doctor" => doctor(),
        "quit" => {
            if ipc::send("quit") {
                println!("Stopped.");
                0
            } else {
                println!("{} isn't running.", brand::NAME);
                1
            }
        }
        "__assets" => match logo::write_assets(std::path::Path::new(
            args.get(1).map(String::as_str).unwrap_or("assets"),
        )) {
            Ok(()) => 0,
            Err(e) => fail(&format!("{e:#}")),
        },
        "__hold" => hold_cmd(
            args.get(1).map(String::as_str),
            args.get(2).map(String::as_str),
        ),
        "__settings-preview" => {
            settings_preview(args.get(1).map(String::as_str).unwrap_or("preview"))
        }
        "__readme-art" => match readme_art::write_all(std::path::Path::new(
            args.get(1).map(String::as_str).unwrap_or("docs"),
        )) {
            Ok(()) => 0,
            Err(e) => fail(&format!("{e:#}")),
        },
        "__menu-shot" => match readme_art::menu_shot(std::path::Path::new(
            args.get(1).map(String::as_str).unwrap_or("docs/tray.png"),
        )) {
            Ok(()) => 0,
            Err(e) => fail(&format!("{e:#}")),
        },
        "__preview" => preview(args.get(1).map(String::as_str).unwrap_or("preview")),
        "__set-save-folder" => set_save_folder(args.get(1).map(String::as_str)),
        "-h" | "--help" | "help" => {
            print!("{}", help());
            0
        }
        "-V" | "--version" | "version" => {
            println!("{} {}", brand::NAME, env!("CARGO_PKG_VERSION"));
            0
        }
        other => fail(&format!(
            "unknown command \"{other}\". Try `{} --help`.",
            brand::BIN
        )),
    };
    std::process::exit(code);
}

fn fail(msg: &str) -> i32 {
    eprintln!("{}: {msg}", brand::BIN);
    1
}

/// Used by the Windows installer to store the folder picked during setup.
/// Picking the default leaves the setting empty, so it keeps following the
/// system's Pictures folder.
fn set_save_folder(path: Option<&str>) -> i32 {
    let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        return fail("__set-save-folder needs a folder path");
    };
    let mut cfg = Config::load();
    cfg.save.folder.clear();
    let default = cfg.save_folder();
    // Windows paths are case-insensitive and may come with a trailing slash.
    let norm = |p: &std::path::Path| {
        let s = p.to_string_lossy();
        if cfg!(windows) {
            s.replace('/', "\\").trim_end_matches('\\').to_lowercase()
        } else {
            s.trim_end_matches('/').to_string()
        }
    };
    if norm(std::path::Path::new(path)) != norm(&default) {
        cfg.save.folder = path.to_string();
    }
    let folder = cfg.save_folder();
    if let Err(e) = std::fs::create_dir_all(&folder) {
        return fail(&format!("can't create {}: {e}", folder.display()));
    }
    match cfg.save() {
        Ok(()) => 0,
        Err(e) => fail(&format!("can't save the settings: {e:#}")),
    }
}

fn run_once(job: Job) -> i32 {
    let cfg = Config::load();
    let el = match app::build_event_loop() {
        Ok(el) => el,
        Err(e) => return fail(&format!("can't start a window: {e:#}")),
    };
    let mut app = App::new(cfg, Some(job));
    app.set_proxy(el.create_proxy());
    if let Err(e) = el.run_app(&mut app) {
        return fail(&format!("{e}"));
    }
    keep_clipboard(std::mem::replace(&mut app.leftover, Leftover::Nothing));
    0
}

/// Linux clipboards belong to a running program. After a one-shot copy we
/// stay alive in the background until something else is copied.
fn keep_clipboard(left: Leftover) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let (kind, bytes) = match &left {
            Leftover::Image(w, h, rgba) => match output::encode_png(*w, *h, rgba) {
                Ok(png) => ("image", png),
                Err(_) => return,
            },
            Leftover::Text(t) => ("text", t.clone().into_bytes()),
            Leftover::Nothing => return,
        };
        // Hand the data to a background copy of ourselves, so a terminal or
        // compositor bind gets control back right away.
        let path = config::data_dir().join(format!("hold-{}.tmp", std::process::id()));
        let _ = std::fs::create_dir_all(config::data_dir());
        if std::fs::write(&path, &bytes).is_ok()
            && let Ok(exe) = std::env::current_exe()
            && std::process::Command::new(exe)
                .arg("__hold")
                .arg(kind)
                .arg(&path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .process_group(0)
                .spawn()
                .is_ok()
        {
            return;
        }
        let _ = std::fs::remove_file(&path);
        eprintln!(
            "Keeping the copied {kind} on the clipboard until something else is copied (Ctrl+C to stop)."
        );
        hold(left);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = left;
}

/// Linux: serve the clipboard until another program takes it over.
#[cfg(target_os = "linux")]
fn hold(left: Leftover) {
    let clip = output::Clip::new();
    match left {
        Leftover::Image(w, h, rgba) => clip.hold_image(w, h, rgba),
        Leftover::Text(t) => clip.hold_text(t),
        Leftover::Nothing => {}
    }
}

/// Background helper started by `keep_clipboard`.
fn hold_cmd(kind: Option<&str>, path: Option<&str>) -> i32 {
    let (Some(kind), Some(path)) = (kind, path) else {
        return 1;
    };
    let Ok(bytes) = std::fs::read(path) else {
        return 1;
    };
    let _ = std::fs::remove_file(path);
    #[cfg(target_os = "linux")]
    {
        let left = if kind == "image" {
            match output::decode_png(&bytes) {
                Ok((w, h, rgba)) => Leftover::Image(w, h, rgba),
                Err(_) => return 1,
            }
        } else {
            Leftover::Text(String::from_utf8_lossy(&bytes).into_owned())
        };
        hold(left);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (kind, bytes);
    0
}

fn run_daemon() -> i32 {
    let cfg = Config::load();
    if platform::is_wayland() {
        // Wayland gives apps no global hotkeys (XWayland ones only fire while an
        // X11 window has focus), so the compositor has to call us instead.
        println!(
            "On Wayland, {name} doesn't need to run in the background. Bind keys in your compositor instead.
For Hyprland, add to ~/.config/hypr/hyprland.conf:

    bind = , Print, exec, {bin} capture
    bind = SHIFT, Print, exec, {bin} quick
    bind = CTRL, Print, exec, {bin} full
    bind = ALT SHIFT, C, exec, {bin} pick
    bind = ALT SHIFT, G, exec, {bin} record gif
    bind = ALT SHIFT, R, exec, {bin} record video
",
            name = brand::NAME,
            bin = brand::BIN
        );
        return 0;
    }
    let el = match app::build_event_loop() {
        Ok(el) => el,
        Err(e) => return fail(&format!("can't start: {e:#}")),
    };
    let mut app = App::new(cfg.clone(), None);
    app.set_proxy(el.create_proxy());
    let problems = app.register_hotkeys(&el.create_proxy());
    // Thumbnails for shots copied before the history panel existed.
    std::thread::spawn(history::fill_missing_thumbs);
    app.maybe_check_updates();
    {
        let proxy = el.create_proxy();
        ipc::serve(move |cmd| {
            let _ = proxy.send_event(app::UserEvent::Remote(cmd));
        });
    }

    #[cfg(windows)]
    {
        if cfg
            .hotkeys
            .capture
            .to_ascii_lowercase()
            .contains("printscreen")
            && let Some(m) = printscreen_notice()
        {
            app.queue_notice(&m);
        }
        match tray::Tray::new(&app.labels, platform::autostart_enabled()) {
            Ok(t) => app.set_tray(t),
            Err(e) => eprintln!("{}: no tray icon: {e:#}", brand::BIN),
        }
    }

    for p in &problems {
        platform::debug(p);
    }
    if !problems.is_empty() {
        let mut msg = problems.join("\n");
        if platform::is_wayland() {
            msg.push_str(&format!(
                "\n\nOn Wayland, bind keys in your compositor instead, for example in hyprland.conf:\n  bind = , Print, exec, {bin} capture\n  bind = SHIFT, Print, exec, {bin} quick\n  bind = ALT SHIFT, C, exec, {bin} pick",
                bin = brand::BIN
            ));
        } else {
            msg.push_str(&format!(
                "\n\nChange the keys in {} and start {} again.",
                config::config_path().display(),
                brand::NAME
            ));
        }
        if app_has_no_hotkeys(&problems) && !cfg!(windows) {
            eprintln!("{}: {msg}", brand::BIN);
            return 1;
        }
        app.queue_notice(&msg);
    } else {
        let key = |j: Job| {
            app.labels
                .iter()
                .find(|(x, _)| *x == j)
                .map(|(_, k)| k.as_str())
                .unwrap_or("-")
        };
        eprintln!(
            "{} is running. {} for a screenshot, {} for the colour picker.",
            brand::NAME,
            key(Job::Capture),
            key(Job::Pick)
        );
    }

    platform::trim_memory();
    let r = el.run_app(&mut app);
    ipc::stop_serving();
    if let Err(e) = r {
        return fail(&format!("{e}"));
    }
    0
}

fn app_has_no_hotkeys(problems: &[String]) -> bool {
    problems
        .iter()
        .any(|p| p.starts_with("Global hotkeys aren't available"))
}

/// Windows 11 may keep Print Screen for the Snipping Tool. Say so once, quietly
/// (no dialog, no sound); the fix is one click in Settings > Hotkeys.
#[cfg(windows)]
fn printscreen_notice() -> Option<String> {
    if platform::printscreen_taken_by_windows() != Some(true) {
        return None;
    }
    let marker = config::data_dir().join("printscreen-asked");
    if marker.exists() {
        return None;
    }
    let _ = std::fs::create_dir_all(config::data_dir());
    let _ = std::fs::write(&marker, "told");
    Some(format!(
        "Windows is using Print Screen for the Snipping Tool, so {name} may not get it. \
         Open {name} settings > Hotkeys and click \"Turn it off\".",
        name = brand::NAME
    ))
}

fn list_colors() -> i32 {
    let s = store::Store::load();
    if s.picked.is_empty() {
        println!(
            "No colours picked yet. Use the picker ({}) first.",
            Config::load().hotkeys.pick_color
        );
        return 0;
    }
    for (i, c) in s.picked.iter().enumerate() {
        println!("{:>3}  {}  {}", i + 1, c.hex(false), c.rgb_string());
    }
    if !s.saved.is_empty() {
        println!("\nSaved swatches:");
        for c in &s.saved {
            println!("     {}  {}", c.hex(false), c.rgb_string());
        }
    }
    0
}

fn history_cmd(sub: Option<&str>) -> i32 {
    match sub {
        None | Some("list") => {
            let e = history::entries();
            if e.is_empty() {
                println!("Clipboard history is empty ({}).", history::dir().display());
            }
            for (p, size) in e {
                println!("{:>8} KB  {}", size / 1024, p.display());
            }
            0
        }
        Some("open") => {
            let d = history::dir();
            let _ = std::fs::create_dir_all(&d);
            output::open_path(&d);
            0
        }
        Some("clear") => {
            println!("Deleted {} shots.", history::clear());
            0
        }
        Some(o) => fail(&format!(
            "unknown history command \"{o}\" (use list, open or clear)"
        )),
    }
}

fn settings_cmd(sub: Option<&str>) -> i32 {
    let _ = Config::load(); // writes the default file on first use
    let path = config::config_path();
    match sub {
        Some("path") => println!("{}", path.display()),
        Some("file") => {
            println!("{}", path.display());
            platform::open_in_editor(&path);
        }
        _ => {
            // Open the window in the running copy if there is one, so changes apply live.
            if ipc::send("settings") {
                return 0;
            }
            return run_once(Job::Settings);
        }
    }
    0
}

fn autostart_cmd(sub: Option<&str>) -> i32 {
    match sub {
        Some("on") | Some("off") => match platform::set_autostart(sub == Some("on")) {
            Ok(()) => {
                println!(
                    "Start with the system: {}",
                    if sub == Some("on") { "on" } else { "off" }
                );
                0
            }
            Err(e) => fail(&format!("{e:#}")),
        },
        _ => {
            println!(
                "Start with the system: {}",
                if platform::autostart_enabled() {
                    "on"
                } else {
                    "off"
                }
            );
            println!(
                "Change it with `{} autostart on` or `{} autostart off`.",
                brand::BIN,
                brand::BIN
            );
            0
        }
    }
}

fn doctor() -> i32 {
    let cfg = Config::load();
    let ok = |b: bool| if b { "ok  " } else { "FAIL" };
    println!(
        "{} {} on {}",
        brand::NAME,
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS
    );
    println!("settings:   {}", config::config_path().display());
    println!("data:       {}", config::data_dir().display());
    println!("saves to:   {}", cfg.save_folder().display());

    let shot = capture::capture();
    match &shot {
        Ok(s) => println!("[{}] screen capture ({}x{})", ok(true), s.width, s.height),
        Err(e) => println!("[{}] screen capture: {e:#}", ok(false)),
    }
    let f = font::Font::load(None);
    println!("[{}] font for text and labels", ok(f.available()));
    // Only check that the clipboard opens; writing to it would wipe what the user copied.
    let c = output::Clip::new().available();
    println!("[{}] clipboard", ok(c));
    if platform::is_wayland() {
        println!("[info] Wayland: global hotkeys come from your compositor. Example for Hyprland:");
        println!("         bind = , Print, exec, {} capture", brand::BIN);
        println!("         bind = SHIFT, Print, exec, {} quick", brand::BIN);
        println!("         bind = ALT SHIFT, C, exec, {} pick", brand::BIN);
    } else {
        let hk = global_hotkey::GlobalHotKeyManager::new().is_ok();
        println!("[{}] global hotkeys", ok(hk));
    }
    if let Some(true) = platform::printscreen_taken_by_windows() {
        println!("[warn] Windows sends Print Screen to the Snipping Tool. Turn off");
        println!(
            "       Settings > Accessibility > Keyboard > \"Use the Print screen key to open screen capture\"."
        );
    }
    println!(
        "[info] autostart: {}",
        if platform::autostart_enabled() {
            "on"
        } else {
            "off"
        }
    );
    if shot.is_ok() && c { 0 } else { 1 }
}

/// Developer aid: renders overlay frames from a real capture with scripted
/// input, so the UI can be checked without clicking through it.
fn preview(dir: &str) -> i32 {
    use winit::keyboard::Key;
    let dir = std::path::Path::new(dir);
    let _ = std::fs::create_dir_all(dir);
    let shot = match capture::capture() {
        Ok(s) => s,
        Err(e) => return fail(&format!("{e:#}")),
    };
    let (w, h) = (shot.width, shot.height);
    let cfg = Config::default();
    let save = |o: &overlay::Overlay, name: &str| {
        let rgba: Vec<u8> = o
            .frame
            .pixels()
            .iter()
            .flat_map(|p| [p.red(), p.green(), p.blue(), 255])
            .collect();
        let _ = output::write_png(&dir.join(name), w, h, &rgba);
    };
    let key = |o: &mut overlay::Overlay, k: &str| {
        o.key(&Key::Character(k.into()), Some(k));
    };
    let mut store = store::Store::default();
    store.recent = vec![color::Rgb(255, 111, 145), color::Rgb(67, 160, 71)];
    store.saved = vec![
        color::Rgb(30, 136, 229),
        color::Rgb(253, 216, 53),
        color::Rgb(142, 36, 170),
    ];
    store.picked = vec![
        color::Rgb(255, 111, 145),
        color::Rgb(30, 136, 229),
        color::Rgb(20, 20, 20),
    ];

    // 1: fresh overlay with the start hint.
    let shot2 = capture::Shot {
        x: 0,
        y: 0,
        width: w,
        height: h,
        rgba: shot.rgba.clone(),
    };
    let mut o = overlay::Overlay::new(
        overlay::Mode::Capture,
        cfg.clone(),
        store.clone(),
        shot2,
        w,
        h,
        1.0,
        vec![],
    );
    std::thread::sleep(std::time::Duration::from_millis(200));
    o.mouse_move((600.0, 400.0));
    o.render();
    save(&o, "1-start.png");

    // 2: selection with drawings and the colour panel open.
    o.mouse_down(false);
    o.mouse_move((1500.0, 1000.0));
    o.mouse_up();
    key(&mut o, "r");
    o.mouse_move((700.0, 480.0));
    o.mouse_down(false);
    o.mouse_move((1000.0, 640.0));
    o.mouse_up();
    key(&mut o, "a");
    o.mouse_move((1300.0, 800.0));
    o.mouse_down(false);
    o.mouse_move((1030.0, 650.0));
    o.mouse_up();
    key(&mut o, "n");
    o.mouse_move((1340.0, 830.0));
    o.mouse_down(false);
    o.mouse_up();
    key(&mut o, "t");
    o.mouse_move((720.0, 700.0));
    o.mouse_down(false);
    o.mouse_up();
    for c in "Hello from Snapbun".chars() {
        let s = c.to_string();
        o.key(&Key::Character(s.as_str().into()), Some(&s));
    }
    o.key(&Key::Named(winit::keyboard::NamedKey::Escape), None);
    key(&mut o, "m");
    o.mouse_move((720.0, 900.0));
    o.mouse_down(false);
    o.mouse_move((1100.0, 905.0));
    o.mouse_up();
    std::thread::sleep(std::time::Duration::from_millis(250));
    o.render();
    save(&o, "2-drawn.png");
    key(&mut o, "c");
    std::thread::sleep(std::time::Duration::from_millis(200));
    o.render();
    save(&o, "3-panel.png");
    if let Some(img) = o.export() {
        let _ = output::write_png(&dir.join("4-export.png"), img.width, img.height, &img.rgba);
    }

    // 6: blur on, sliders open.
    {
        let mut c = cfg.clone();
        c.look.blur = 14;
        c.look.dim = 0.3;
        let s = capture::Shot {
            x: 0,
            y: 0,
            width: w,
            height: h,
            rgba: shot.rgba.clone(),
        };
        let mut b = overlay::Overlay::new(
            overlay::Mode::Capture,
            c,
            store.clone(),
            s,
            w,
            h,
            1.0,
            vec![],
        );
        std::thread::sleep(std::time::Duration::from_millis(250));
        b.mouse_move((600.0, 400.0));
        b.mouse_down(false);
        b.mouse_move((1500.0, 1000.0));
        b.mouse_up();
        b.open_settings();
        std::thread::sleep(std::time::Duration::from_millis(250));
        b.render();
        save(&b, "6-blur.png");
    }

    // 5: colour picker.
    let shot3 = capture::Shot {
        x: 0,
        y: 0,
        width: w,
        height: h,
        rgba: shot.rgba,
    };
    let mut p = overlay::Overlay::new(overlay::Mode::Pick, cfg, store, shot3, w, h, 1.0, vec![]);
    std::thread::sleep(std::time::Duration::from_millis(200));
    p.mouse_move((800.0, 500.0));
    p.render();
    save(&p, "5-picker.png");
    println!("wrote previews to {}", dir.display());
    0
}

/// Developer aid: renders every settings page to PNG files.
fn settings_preview(dir: &str) -> i32 {
    let dir = std::path::Path::new(dir);
    let _ = std::fs::create_dir_all(dir);
    let mut s = settings::Settings::new(Config::default(), 900, 640, 1.0);
    for (i, p) in settings::Settings::pages().into_iter().enumerate() {
        s.show_page(p);
        s.render();
        let rgba: Vec<u8> = s
            .frame
            .pixels()
            .iter()
            .flat_map(|p| [p.red(), p.green(), p.blue(), 255])
            .collect();
        let _ = output::write_png(&dir.join(format!("settings-{i}.png")), 900, 640, &rgba);
    }
    println!("wrote settings previews to {}", dir.display());
    0
}

/// `snapbun record gif|video`: start (or, if one is running, stop) a recording.
fn record_cmd(kind: Option<&str>) -> i32 {
    let (job, cmd) = match kind {
        Some("gif") => (Job::RecordGif, "record-gif"),
        Some("video") | Some("mp4") => (Job::RecordVideo, "record-video"),
        _ => return fail("use `record gif` or `record video`"),
    };
    // Hand it to the running copy (which also stops a recording in progress).
    if ipc::send(cmd) {
        return 0;
    }
    run_once(job)
}
