//! The event loop: global hotkeys, tray menu, and the overlay window that's
//! created for each capture and destroyed afterwards. Between captures there
//! are no windows at all, so the idle cost is close to nothing.

use crate::brand;
use crate::capture;
use crate::config::Config;
use crate::history;
use crate::output::{self, Clip};
use crate::overlay::{Image, Mode, Outcome, Overlay, RecKind, Wake};
use crate::platform;
use crate::store::Store;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Capture,
    QuickCapture,
    Pick,
    FullToClipboard,
    RecordGif,
    RecordVideo,
    StopRecording,
    Settings,
}

#[derive(Debug)]
pub enum UserEvent {
    Hotkey(u32),
    /// A command handed over by another `snapbun ...` (see ipc.rs).
    Remote(String),
    /// Recording pill timer.
    RecTick,
    /// Time to check whether the corner notice should go.
    NoticeTick,
    /// A message from a helper thread, shown as a corner notice.
    Notice(String),
    /// A screenshot was added to the clipboard history.
    HistoryChanged,
    /// An update check finished (`bool`: the user asked for it).
    Update(UpdateMsg, bool),
    /// The new installer was started (Ok) or the download failed.
    UpdateStarted(Result<(), String>),
    /// Live colour picker refresh.
    #[cfg_attr(not(windows), allow(dead_code))]
    PickTick,
    #[allow(dead_code)]
    Menu(String),
}

struct Active {
    window: Rc<Window>,
    _context: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    overlay: Overlay,
    shown: bool,
    last_paint: Instant,
    pending: bool,
    surface_size: (u32, u32),
    /// Damage of the previous frame (inner None = it was a full repaint).
    prev_damage: Option<Option<(u32, u32, u32, u32)>>,
    /// Keeps the X11 keyboard grab alive while the overlay is open.
    _grab: Option<Box<dyn std::any::Any>>,
    /// Held while the overlay is open; see platform::overlay_lock.
    _lock: Option<std::fs::File>,
    origin: PhysicalPosition<i32>,
}

/// What the last one-shot run left on the clipboard, so main() can keep it
/// alive on Linux after the event loop ends.
pub enum Leftover {
    Nothing,
    #[allow(dead_code)]
    Image(u32, u32, Vec<u8>),
    #[allow(dead_code)]
    Text(String),
}

pub struct App {
    cfg: Config,
    store: Store,
    clip: Option<Clip>,
    oneshot: Option<Job>,
    started: bool,
    active: Option<Active>,
    hotkeys: Vec<(u32, Job)>,
    /// The key each job actually ended up on, for menus and messages.
    pub labels: Vec<(Job, String)>,
    /// Hotkeys currently registered, so they can be swapped out live.
    registered: Vec<global_hotkey::hotkey::HotKey>,
    /// The stop-recording hotkey, registered only while recording.
    stop_hk: Option<global_hotkey::hotkey::HotKey>,
    settings: Option<SettingsWin>,
    rec: Option<crate::recui::RecUi>,
    /// Quiet notices waiting to be shown, and the one on screen.
    notices: Vec<String>,
    notice: Option<crate::notice::Notice>,
    /// The clipboard history panel, while open.
    hist: Option<crate::histwin::HistWin>,
    /// A newer version found by the last check.
    found_update: Option<crate::update::Release>,
    /// Set from the settings window; installed from the event loop.
    pending_install: Option<crate::update::Release>,
    #[cfg(windows)]
    live: Option<(crate::livepick::LivePick, std::fs::File)>,
    #[cfg(windows)]
    live_alive: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    rec_alive: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    proxy: Option<EventLoopProxy<UserEvent>>,
    _manager: Option<global_hotkey::GlobalHotKeyManager>,
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    pub leftover: Leftover,
}

impl App {
    pub fn new(cfg: Config, oneshot: Option<Job>) -> App {
        App {
            store: Store::load(),
            clip: Some(Clip::new()),
            oneshot,
            started: false,
            active: None,
            hotkeys: vec![],
            labels: vec![],
            registered: vec![],
            stop_hk: None,
            settings: None,
            rec: None,
            notices: vec![],
            notice: None,
            hist: None,
            found_update: None,
            pending_install: None,
            #[cfg(windows)]
            live: None,
            #[cfg(windows)]
            live_alive: None,
            rec_alive: None,
            proxy: None,
            _manager: None,
            #[cfg(windows)]
            tray: None,
            leftover: Leftover::Nothing,
            cfg,
        }
    }

    /// Registers the global hotkeys. Returns a list of problems to show the user.
    pub fn register_hotkeys(&mut self, proxy: &EventLoopProxy<UserEvent>) -> Vec<String> {
        use global_hotkey::GlobalHotKeyEvent;
        use global_hotkey::{GlobalHotKeyManager, HotKeyState};
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => m,
            Err(e) => return vec![format!("Global hotkeys aren't available here ({e}).")],
        };
        self._manager = Some(manager);
        let problems = self
            .apply_hotkeys(true)
            .into_iter()
            .map(|(_, m)| m)
            .collect();
        // Hotkeys arrive in a handler (on Windows inside the message loop, also
        // while the tray menu runs its own loop); it closes an open menu and
        // wakes the event loop with the key.
        {
            let proxy = proxy.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state() == HotKeyState::Pressed {
                    platform::close_open_menu();
                    let _ = proxy.send_event(UserEvent::Hotkey(e.id()));
                }
            }));
        }
        problems
    }

    /// (Re)registers every global hotkey from the current settings. With
    /// `fallback`, a key taken by another program moves to a spare combination
    /// (used at startup); without it, the problem is just reported (used when
    /// the user picks a key in the settings window, so they see it right away).
    fn apply_hotkeys(&mut self, fallback: bool) -> Vec<(Job, String)> {
        use global_hotkey::hotkey::HotKey;
        let Some(manager) = self._manager.as_ref() else {
            return vec![];
        };
        for hk in self.registered.drain(..) {
            let _ = manager.unregister(hk);
        }
        self.hotkeys.clear();
        self.labels.clear();
        if let Some(s) = self.stop_hk {
            self.hotkeys.push((s.id(), Job::StopRecording));
        }
        let h = &self.cfg.hotkeys;
        let wanted = [
            (
                h.capture.clone(),
                Job::Capture,
                "screenshots",
                "Alt+Shift+PrintScreen",
            ),
            (
                h.pick_color.clone(),
                Job::Pick,
                "the colour picker",
                "Ctrl+Shift+PrintScreen",
            ),
            (
                h.full_to_clipboard.clone(),
                Job::FullToClipboard,
                "whole-screen copy",
                "Ctrl+Alt+PrintScreen",
            ),
            (
                h.quick_capture.clone(),
                Job::QuickCapture,
                "quick screenshots",
                "",
            ),
            (h.record_gif.clone(), Job::RecordGif, "GIF recording", ""),
            (
                h.record_video.clone(),
                Job::RecordVideo,
                "video recording",
                "",
            ),
        ];
        let blamed = crate::platform::known_conflicts();
        let who = if blamed.is_empty() {
            "another program".to_string()
        } else {
            format!("another program (maybe {})", blamed.join(" or "))
        };
        let mut problems = vec![];
        let mut taken: Vec<u32> = vec![];
        for (text, job, what, spare) in wanted {
            if text.trim().is_empty() {
                continue;
            }
            let hk = match text.parse::<HotKey>() {
                Ok(hk) => hk,
                Err(e) => {
                    problems.push((
                        job,
                        format!("\"{text}\" (for {what}) isn't a key name I know ({e})."),
                    ));
                    continue;
                }
            };
            if taken.contains(&hk.id()) {
                problems.push((
                    job,
                    format!("{text} is already used for another action here."),
                ));
                continue;
            }
            if manager.register(hk).is_ok() {
                taken.push(hk.id());
                self.registered.push(hk);
                self.hotkeys.push((hk.id(), job));
                self.labels.push((job, text.clone()));
                continue;
            }
            let spare_hk = (fallback && !spare.is_empty())
                .then(|| spare.parse::<HotKey>().ok())
                .flatten()
                .filter(|f| manager.register(*f).is_ok());
            match spare_hk {
                Some(f) => {
                    self.registered.push(f);
                    self.hotkeys.push((f.id(), job));
                    self.labels.push((job, spare.to_string()));
                    problems.push((
                        job,
                        format!("{text} is taken by {who}, so {what} is on {spare} for now."),
                    ));
                }
                None => problems.push((
                    job,
                    format!("{text} is taken by {who}, so {what} has no hotkey."),
                )),
            }
        }
        problems
    }

    #[cfg(windows)]
    pub fn set_tray(&mut self, t: crate::tray::Tray) {
        self.tray = Some(t);
        self.refresh_tray_lists();
    }

    fn run_job(&mut self, el: &ActiveEventLoop, job: Job) {
        if job == Job::Settings {
            self.open_settings(el);
            return;
        }
        // The record hotkeys stop a running recording instead of starting another.
        if job == Job::StopRecording {
            self.stop_recording();
            return;
        }
        if matches!(job, Job::RecordGif | Job::RecordVideo) && self.recording_now() {
            self.stop_recording();
            return;
        }
        if self.active.is_some() {
            return; // one overlay at a time
        }
        let Some(lock) = platform::overlay_lock() else {
            // Another process has an overlay open.
            self.end_oneshot(el);
            return;
        };
        platform::debug(&format!("job {job:?}"));
        // Windows: the colour picker works on the live screen, no frozen overlay.
        #[cfg(windows)]
        if job == Job::Pick {
            self.open_live_pick(el, lock);
            return;
        }
        // Grab the screen before any window of ours exists.
        let shot = match capture::capture() {
            Ok(s) => s,
            Err(e) => {
                self.report(&format!("Couldn't capture the screen: {e:#}"));
                self.end_oneshot(el);
                return;
            }
        };
        platform::debug("captured");
        if job == Job::FullToClipboard {
            let img = Image {
                width: shot.width,
                height: shot.height,
                rgba: shot.rgba,
            };
            self.copy_image(img);
            self.end_oneshot(el);
            return;
        }
        match self.open_window(el, job, shot) {
            Ok(mut a) => {
                platform::debug("overlay shown");
                a._lock = Some(lock);
                self.active = Some(a)
            }
            Err(e) => {
                self.report(&format!("Couldn't open the overlay: {e:#}"));
                self.end_oneshot(el);
            }
        }
    }

    fn open_window(
        &mut self,
        el: &ActiveEventLoop,
        job: Job,
        shot: capture::Shot,
    ) -> anyhow::Result<Active> {
        let (icon_w, icon_h, icon_rgba) = crate::logo::rgba(32);
        let mut attrs = WindowAttributes::default()
            .with_title(brand::NAME)
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_window_icon(winit::window::Icon::from_rgba(icon_rgba, icon_w, icon_h).ok());

        let wayland = platform::is_wayland();
        if wayland {
            attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        } else {
            attrs = attrs
                .with_position(PhysicalPosition::new(shot.x, shot.y))
                .with_inner_size(PhysicalSize::new(shot.width, shot.height));
        }
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs.with_skip_taskbar(true);
        }
        #[cfg(target_os = "linux")]
        if !wayland {
            use winit::platform::x11::WindowAttributesExtX11;
            attrs = attrs.with_override_redirect(true);
        }

        let window = Rc::new(el.create_window(attrs)?);
        platform::no_window_transitions(&window);
        let size = window.inner_size();
        let (w, h) = if size.width > 0 && size.height > 0 {
            (size.width, size.height)
        } else {
            (shot.width, shot.height)
        };
        let origin = window
            .outer_position()
            .unwrap_or(PhysicalPosition::new(shot.x, shot.y));
        let monitors = monitor_rects(el, origin);
        let mode = if job == Job::Pick {
            Mode::Pick
        } else {
            Mode::Capture
        };
        // Window positions, in the overlay's own coordinates, for click-to-capture.
        let wins: Vec<tiny_skia::Rect> = if matches!(
            job,
            Job::Capture | Job::QuickCapture | Job::RecordGif | Job::RecordVideo
        ) {
            let (ox, oy) = if platform::is_wayland() {
                (0, 0)
            } else {
                (origin.x, origin.y)
            };
            capture::window_rects(&shot)
                .into_iter()
                .filter_map(|(x, y, w, h)| {
                    tiny_skia::Rect::from_xywh((x - ox) as f32, (y - oy) as f32, w as f32, h as f32)
                })
                .collect()
        } else {
            vec![]
        };
        let mut overlay = Overlay::new(
            mode,
            self.cfg.clone(),
            self.store.clone(),
            shot,
            w,
            h,
            window.scale_factor() as f32,
            monitors,
        );
        overlay.set_windows(wins);
        match job {
            Job::QuickCapture => overlay.set_quick_mode(),
            Job::RecordGif => overlay.set_record_mode(crate::overlay::RecKind::Gif),
            Job::RecordVideo => overlay.set_record_mode(crate::overlay::RecKind::Video),
            _ => {}
        }
        let context =
            softbuffer::Context::new(window.clone()).map_err(|e| anyhow::anyhow!("{e}"))?;
        let surface = softbuffer::Surface::new(&context, window.clone())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        window.set_cursor(winit::window::CursorIcon::Crosshair);
        let mut active = Active {
            window,
            _context: context,
            surface,
            overlay,
            shown: false,
            last_paint: Instant::now(),
            pending: false,
            surface_size: (0, 0),
            prev_damage: None,
            _grab: None,
            _lock: None,
            origin,
        };
        // Draw the first frame before showing the window, so it never flashes
        // empty. Hidden windows get no paint events on Windows, so do it here.
        active.paint();
        Ok(active)
    }

    /// Tell the user something went wrong, in a way that survives a one-shot exit.
    /// Tell the user something, quietly (a corner notice, never a dinging box).
    fn report(&mut self, msg: &str) {
        self.queue_notice(msg);
    }

    pub fn queue_notice(&mut self, msg: &str) {
        self.notices.push(msg.to_string());
    }

    fn close(&mut self, el: &ActiveEventLoop) {
        if let Some(mut a) = self.active.take() {
            a.window.set_visible(false);
            self.store = std::mem::take(&mut a.overlay.store);
            self.store.save();
            self.refresh_tray_lists();
            if let Some(c) = a.overlay.changed_config() {
                let c = c.clone();
                if let Err(e) = c.save() {
                    self.report(&format!("Couldn't save settings: {e:#}"));
                }
                self.cfg = c;
            }
            // Free the screenshot buffers before trimming, or there is nothing to trim.
            drop(a);
            platform::trim_memory();
        }
        self.end_oneshot(el);
    }

    fn end_oneshot(&mut self, el: &ActiveEventLoop) {
        if self.oneshot.is_some()
            && self.rec.is_none()
            && self.notice.is_none()
            && self.notices.is_empty()
            && self.live_idle()
            && self.settings.is_none()
        {
            el.exit();
        }
    }

    fn copy_image(&mut self, img: Image) {
        // Clipboard first, so pasting works right away; the history PNG
        // (which takes a moment for a big screen) is written after.
        #[cfg(target_os = "linux")]
        let handed_over =
            self.oneshot.is_some() && self.clip.as_ref().is_some_and(|c| c.available());
        #[cfg(not(target_os = "linux"))]
        let handed_over = false;
        if !handed_over {
            let result = match self.clip.as_mut() {
                Some(c) => c.set_image(img.width, img.height, &img.rgba),
                None => Err(anyhow::anyhow!("no clipboard")),
            };
            match result {
                Ok(()) => {}
                Err(e) => self.report(&format!("Couldn't copy to the clipboard: {e:#}")),
            }
        }
        let history = self.cfg.history.clone();
        let save_to = self.cfg.save.save_on_copy.then(|| self.cfg.save_folder());
        let proxy = self.proxy.clone();
        let write = move |img: &Image| {
            if let Err(e) = history::record(&history, img.width, img.height, &img.rgba) {
                eprintln!("{}: couldn't add to clipboard history: {e:#}", brand::BIN);
            } else if let Some(p) = &proxy {
                let _ = p.send_event(UserEvent::HistoryChanged);
            }
            if let Some(folder) = save_to
                && let Err(e) = output::save_png(&folder, img.width, img.height, &img.rgba)
            {
                let msg = format!("Couldn't save the copy: {e:#}");
                match &proxy {
                    Some(p) => {
                        let _ = p.send_event(UserEvent::Notice(msg));
                    }
                    None => platform::notify(brand::NAME, &msg),
                }
            }
        };
        if self.oneshot.is_some() {
            // The process is about to exit, so do it now.
            write(&img);
            // On Linux main() keeps serving the image after the window closes.
            #[cfg(target_os = "linux")]
            if handed_over {
                self.leftover = Leftover::Image(img.width, img.height, img.rgba);
            }
        } else {
            std::thread::spawn(move || write(&img));
        }
    }

    fn copy_text(&mut self, text: &str) {
        #[cfg(target_os = "linux")]
        if self.oneshot.is_some() {
            self.leftover = Leftover::Text(text.to_string());
        }
        if let Some(c) = self.clip.as_mut() {
            let _ = c.set_text(text);
        }
    }

    fn save_image(&mut self, img: &Image, ask: bool) {
        let folder = self.cfg.save_folder();
        let result = if ask {
            match output::ask_save_path(&folder) {
                Ok(Some(p)) => output::write_png(&p, img.width, img.height, &img.rgba).map(|_| p),
                Ok(None) => return,
                Err(e) => {
                    // No dialog available: save to the usual folder rather than lose the shot.
                    let r = output::save_png(&folder, img.width, img.height, &img.rgba);
                    if let Ok(p) = &r {
                        self.report(&format!("{e}. Saved to {} instead.", p.display()));
                    }
                    r
                }
            }
        } else {
            output::save_png(&folder, img.width, img.height, &img.rgba)
        };
        match result {
            Ok(p) => {
                println!("{}", p.display())
            }
            Err(e) => self.report(&format!("Couldn't save: {e:#}")),
        }
    }

    fn handle(&mut self, el: &ActiveEventLoop, out: Outcome) {
        match out {
            // Wired to the recording engine once it lands (recui.rs).
            Outcome::Record { kind, x, y, w, h } => {
                let origin = self
                    .active
                    .as_ref()
                    .map(|a| (a.origin.x, a.origin.y))
                    .unwrap_or((0, 0));
                self.close_window_only();
                // Keep a one-shot run alive while it records.
                let one = self.oneshot.take();
                self.close(el);
                self.oneshot = one;
                self.start_recording(el, kind, origin, x, y, w, h);
            }
            Outcome::Continue => {}
            Outcome::Cancel => self.close(el),
            Outcome::Copy(img) => {
                self.close_window_only();
                self.copy_image(img);
                self.close(el);
            }
            Outcome::Save(img) => {
                self.close_window_only();
                self.save_image(&img, false);
                if self.cfg.save.copy_on_save {
                    self.copy_image(img);
                }
                self.close(el);
            }
            Outcome::SaveAs(img) => {
                self.close_window_only();
                self.save_image(&img, true);
                self.close(el);
            }
            Outcome::CopyColor {
                text,
                color,
                keep_open,
            } => {
                self.copy_text(&text);
                if let Some(a) = self.active.as_mut() {
                    a.overlay
                        .store
                        .add_picked(color, self.cfg.picker.history_size);
                    a.overlay.store.save();
                    a.overlay.toast(format!("Copied {text}"), Some(color));
                    if !keep_open {
                        a.overlay.close_soon();
                    }
                    a.window.request_redraw();
                }
            }
            Outcome::MoveCursor(dx, dy) => {
                if let Some(a) = self.active.as_mut() {
                    let p = a.overlay_mouse();
                    let np = (p.0 as f64 + dx, p.1 as f64 + dy);
                    let _ = a
                        .window
                        .set_cursor_position(PhysicalPosition::new(np.0, np.1));
                    a.overlay.mouse_move((np.0 as f32, np.1 as f32));
                    a.window.request_redraw();
                }
            }
        }
    }

    /// Hide the overlay right away so saving or a dialog doesn't sit behind it.
    fn close_window_only(&mut self) {
        if let Some(a) = self.active.as_ref() {
            a.window.set_visible(false);
        }
    }

    #[cfg(windows)]
    fn tray_command(&mut self, el: &ActiveEventLoop, id: &str) {
        use crate::tray::Cmd;
        if self.copy_from_menu(id) {
            return;
        }
        match crate::tray::Tray::command(id) {
            Some(Cmd::Capture) => self.run_job(el, Job::Capture),
            Some(Cmd::Pick) => self.run_job(el, Job::Pick),
            Some(Cmd::Full) => self.run_job(el, Job::FullToClipboard),
            Some(Cmd::OpenFolder) => {
                let f = self.cfg.save_folder();
                let _ = std::fs::create_dir_all(&f);
                output::open_path(&f);
            }
            Some(Cmd::OpenHistory) => {
                let d = history::dir();
                let _ = std::fs::create_dir_all(&d);
                output::open_path(&d);
            }
            Some(Cmd::Settings) => self.open_settings(el),
            Some(Cmd::HistoryPanel) => self.open_history(el),
            Some(Cmd::CheckUpdates) => self.start_update_check(true),
            Some(Cmd::Reload) => {
                self.cfg = Config::load();
                self.apply_hotkeys(true);
                self.report("Settings reloaded.");
            }
            Some(Cmd::Autostart) => {
                let on = !platform::autostart_enabled();
                if let Err(e) = platform::set_autostart(on) {
                    self.report(&format!("{e:#}"));
                }
                if let Some(t) = self.tray.as_ref() {
                    t.set_autostart_checked(platform::autostart_enabled());
                }
            }
            Some(Cmd::Quit) => el.exit(),
            None => {}
        }
    }
}

impl Active {
    fn overlay_mouse(&self) -> (f32, f32) {
        self.overlay.mouse_pos()
    }
}

fn monitor_rects(el: &ActiveEventLoop, origin: PhysicalPosition<i32>) -> Vec<tiny_skia::Rect> {
    if platform::is_wayland() {
        return vec![];
    }
    el.available_monitors()
        .filter_map(|m| {
            let p = m.position();
            let s = m.size();
            tiny_skia::Rect::from_xywh(
                (p.x - origin.x) as f32,
                (p.y - origin.y) as f32,
                s.width as f32,
                s.height as f32,
            )
        })
        .collect()
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if !self.started {
            self.started = true;
            if let Some(job) = self.oneshot {
                self.run_job(el, job);
            }
        }
    }

    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause
            && let Some(a) = self.active.as_ref()
        {
            a.window.request_redraw();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: UserEvent) {
        match ev {
            UserEvent::Hotkey(id) => {
                platform::debug(&format!("hotkey {id}"));
                // While a hotkey box in settings is waiting for keys, those keys are for it.
                if self
                    .settings
                    .as_ref()
                    .is_some_and(|s| s.view.capturing.is_some())
                {
                    return;
                }
                if let Some((_, job)) = self.hotkeys.iter().find(|(i, _)| *i == id).copied() {
                    self.run_job(el, job);
                }
            }
            UserEvent::RecTick => self.rec_tick(el),
            UserEvent::NoticeTick => self.notice_tick(el),
            UserEvent::Notice(m) => self.queue_notice(&m),
            UserEvent::HistoryChanged => self.refresh_tray_lists(),
            UserEvent::Update(m, manual) => self.update_result(el, m, manual),
            UserEvent::UpdateStarted(Ok(())) => {
                self.store.save();
                el.exit();
            }
            UserEvent::UpdateStarted(Err(e)) => {
                let msg = format!("Couldn't update: {e}");
                if let Some(s) = self.settings.as_mut() {
                    s.view.update_status = msg.clone();
                    s.window.request_redraw();
                }
                self.report(&msg);
            }
            UserEvent::PickTick => {
                #[cfg(windows)]
                self.live_tick(el);
            }
            UserEvent::Remote(cmd) if cmd == "quit" => {
                // Also what the installer sends before it replaces the program.
                self.store.save();
                el.exit();
            }
            UserEvent::Remote(cmd) => {
                let job = match cmd.as_str() {
                    "record-gif" => Some(Job::RecordGif),
                    "record-video" => Some(Job::RecordVideo),
                    "stop-recording" => {
                        self.stop_recording();
                        None
                    }
                    "settings" => Some(Job::Settings),
                    "capture" => Some(Job::Capture),
                    "pick" => Some(Job::Pick),
                    "full" => Some(Job::FullToClipboard),
                    _ => None,
                };
                if let Some(j) = job {
                    self.run_job(el, j);
                }
            }
            UserEvent::Menu(_id) => {
                #[cfg(windows)]
                self.tray_command(el, &_id);
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.settings.as_ref().is_some_and(|s| s.window.id() == id) {
            self.settings_event(el, event);
            return;
        }
        #[cfg(windows)]
        if self.live.as_ref().is_some_and(|(p, _)| p.owns(id)) {
            self.live_event(el, event);
            return;
        }
        if self.hist.as_ref().is_some_and(|h| h.window.id() == id) {
            self.hist_event(event);
            return;
        }
        if let Some(n) = self.notice.as_mut()
            && n.window.id() == id
        {
            match event {
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    ..
                } => {
                    n.close();
                    self.notice_tick(el);
                }
                WindowEvent::RedrawRequested => n.paint(),
                _ => {}
            }
            return;
        }
        if self.rec.as_ref().is_some_and(|r| r.window.id() == id) {
            self.rec_event(event);
            return;
        }
        let Some(a) = self.active.as_mut() else {
            return;
        };
        if a.window.id() != id {
            return;
        }
        let out = match event {
            WindowEvent::CloseRequested => Outcome::Cancel,
            WindowEvent::Resized(size) => {
                a.overlay.resize(size.width, size.height);
                let pos = a.window.outer_position().unwrap_or(a.origin);
                a.origin = pos;
                a.overlay.set_monitors(monitor_rects(el, pos));
                a.window.request_redraw();
                Outcome::Continue
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                mut inner_size_writer,
            } => {
                // Moving between monitors with different scaling must not resize the
                // overlay away from the desktop it covers; only the UI scale changes.
                let (w, h) = a.overlay.full_size();
                let _ = inner_size_writer.request_inner_size(PhysicalSize::new(w, h));
                a.overlay.set_ui(scale_factor as f32);
                Outcome::Continue
            }
            WindowEvent::ModifiersChanged(m) => {
                a.overlay.modifiers(m.state());
                Outcome::Continue
            }
            WindowEvent::CursorMoved { position, .. } => {
                let o = a.overlay.mouse_move((position.x as f32, position.y as f32));
                a.window.set_cursor(a.overlay.cursor());
                o
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let o = match (state, button) {
                    (ElementState::Pressed, MouseButton::Left) => a.overlay.mouse_down(false),
                    (ElementState::Pressed, MouseButton::Right) => a.overlay.mouse_down(true),
                    (ElementState::Released, MouseButton::Left) => a.overlay.mouse_up(),
                    (ElementState::Released, MouseButton::Right) => Outcome::Continue,
                    (ElementState::Pressed, MouseButton::Middle) => Outcome::Cancel,
                    _ => Outcome::Continue,
                };
                a.window.set_cursor(a.overlay.cursor());
                o
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                if lines.abs() > 0.01 {
                    a.overlay.scroll(lines)
                } else {
                    Outcome::Continue
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    a.overlay.key_with(
                        &event.logical_key,
                        event.text.as_deref(),
                        crate::keys::physical_name(&event.physical_key),
                    )
                } else {
                    Outcome::Continue
                }
            }
            WindowEvent::RedrawRequested => {
                a.paint();
                Outcome::Continue
            }
            _ => Outcome::Continue,
        };
        let closing_done = a.overlay.finished();
        // While a skipped frame is pending, about_to_wait schedules it; asking
        // again here would spin until the frame cap passes.
        if a.overlay.needs_redraw() && !a.pending {
            a.window.request_redraw();
        }
        if closing_done {
            self.close(el);
            return;
        }
        self.handle(el, out);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(r) = self.pending_install.take() {
            self.install_update(el, r);
        }
        self.show_notices(el);
        #[cfg(windows)]
        {
            while let Ok(ev) = tray_icon::menu::MenuEvent::receiver().try_recv() {
                let id = ev.id().0.clone();
                self.tray_command(el, &id);
            }
            // Left-clicking the tray icon takes a screenshot.
            while let Ok(ev) = tray_icon::TrayIconEvent::receiver().try_recv() {
                if let tray_icon::TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                } = ev
                {
                    self.run_job(el, Job::Capture);
                }
            }
        }
        if let Some(s) = self.settings.as_ref()
            && s.view.animating()
        {
            s.window.request_redraw();
            el.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(16),
            ));
        }
        let Some(a) = self.active.as_mut() else {
            if !self.settings.as_ref().is_some_and(|s| s.view.animating()) {
                el.set_control_flow(ControlFlow::Wait);
            }
            return;
        };
        if a.overlay.finished() {
            self.close(el);
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        // A paint that was skipped by the frame cap goes out a few ms later.
        if a.pending {
            el.set_control_flow(ControlFlow::WaitUntil(a.last_paint + FRAME));
            return;
        }
        match a.overlay.wake() {
            Wake::Now => {
                a.window.request_redraw();
                el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + FRAME));
            }
            Wake::At(t) => el.set_control_flow(ControlFlow::WaitUntil(t)),
            Wake::Idle => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// Shortest time between frames (about 120 fps). Mouse movement on a 1000 Hz
/// mouse would otherwise ask for far more frames than anyone can see.
const FRAME: Duration = Duration::from_millis(8);

pub fn build_event_loop() -> anyhow::Result<EventLoop<UserEvent>> {
    Ok(EventLoop::<UserEvent>::with_user_event().build()?)
}

impl Active {
    /// Render the overlay into the window and show it on the first call.
    fn paint(&mut self) {
        if self.shown && self.last_paint.elapsed() < FRAME {
            self.pending = true;
            return;
        }
        self.pending = false;
        self.last_paint = Instant::now();
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        self.overlay.resize(size.width, size.height);
        self.overlay.render();
        let resized = self.surface_size != (size.width, size.height);
        if resized {
            if self.surface.resize(w, h).is_err() {
                return;
            }
            self.surface_size = (size.width, size.height);
        }
        let Ok(mut buf) = self.surface.buffer_mut() else {
            return;
        };
        let src = self.overlay.frame.pixels();
        let fw = size.width;
        // Only copy what changed, when the buffer still holds the last frame.
        // The buffer we draw into may hold the frame from one or two presents
        // ago (Wayland double-buffers), so repaint this frame's damage plus
        // the damage of the frames it missed.
        let cur = self.overlay.last_damage();
        let age = buf.age();
        let region = match (cur, age, resized) {
            (Some(d), 1, false) => Some(d),
            (Some(d), 2, false) => self.prev_damage.and_then(|p| p).map(|p| union(d, p)),
            _ => None,
        };
        self.prev_damage = Some(cur);
        match region {
            Some((x, y, dw, dh)) => {
                for row in y..(y + dh).min(size.height) {
                    let start = (row * fw + x) as usize;
                    let end = start + dw.min(fw - x) as usize;
                    for (d, s) in buf[start..end].iter_mut().zip(&src[start..end]) {
                        *d = (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
                    }
                }
                let rect = softbuffer::Rect {
                    x,
                    y,
                    width: NonZeroU32::new(dw).unwrap_or(w),
                    height: NonZeroU32::new(dh).unwrap_or(h),
                };
                let _ = buf.present_with_damage(&[rect]);
            }
            _ => {
                for (d, s) in buf.iter_mut().zip(src.iter()) {
                    *d = (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
                }
                let _ = buf.present();
            }
        }
        if !self.shown {
            self.shown = true;
            self.window.set_visible(true);
            self.window.focus_window();
            #[cfg(target_os = "linux")]
            {
                self._grab = platform::x11_grab_keyboard(&self.window);
            }
            self.window.request_redraw();
        }
    }
}

fn union(a: (u32, u32, u32, u32), b: (u32, u32, u32, u32)) -> (u32, u32, u32, u32) {
    let l = a.0.min(b.0);
    let t = a.1.min(b.1);
    let r = (a.0 + a.2).max(b.0 + b.2);
    let bt = (a.1 + a.3).max(b.1 + b.3);
    (l, t, r - l, bt - t)
}

/// The settings window and what it draws into.
struct SettingsWin {
    window: Rc<Window>,
    _context: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    view: crate::settings::Settings,
    shown: bool,
}

impl SettingsWin {
    fn paint(&mut self) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        self.view
            .resize(size.width, size.height, self.window.scale_factor() as f32);
        self.view.render();
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buf) = self.surface.buffer_mut() else {
            return;
        };
        for (d, s) in buf.iter_mut().zip(self.view.frame.pixels()) {
            *d = (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
        }
        let _ = buf.present();
        if !self.shown {
            self.shown = true;
            self.window.set_visible(true);
            self.window.focus_window();
        }
    }
}

impl App {
    fn open_settings(&mut self, el: &ActiveEventLoop) {
        if let Some(s) = self.settings.as_ref() {
            s.window.set_minimized(false);
            s.window.focus_window();
            return;
        }
        let (iw, ih, icon) = crate::logo::rgba(32);
        let attrs = WindowAttributes::default()
            .with_title(format!("{} settings", brand::NAME))
            .with_inner_size(winit::dpi::LogicalSize::new(900.0, 640.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(680.0, 440.0))
            .with_visible(false)
            .with_window_icon(winit::window::Icon::from_rgba(icon, iw, ih).ok());
        let window = match el.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                self.report(&format!("Couldn't open the settings window: {e}"));
                return;
            }
        };
        let size = window.inner_size();
        let mut view = crate::settings::Settings::new(
            self.cfg.clone(),
            size.width,
            size.height,
            window.scale_factor() as f32,
        );
        // Show what the hotkeys actually ended up on (e.g. after a fallback).
        for (job, key) in &self.labels {
            let configured = match job {
                Job::Capture => &self.cfg.hotkeys.capture,
                Job::Pick => &self.cfg.hotkeys.pick_color,
                Job::FullToClipboard => &self.cfg.hotkeys.full_to_clipboard,
                Job::QuickCapture => &self.cfg.hotkeys.quick_capture,
                Job::RecordGif => &self.cfg.hotkeys.record_gif,
                Job::RecordVideo => &self.cfg.hotkeys.record_video,
                Job::StopRecording => continue,
                Job::Settings => continue,
            };
            if configured != key
                && let Some(hk) = hk_for(*job)
            {
                view.hotkey_notes.insert(
                    hk,
                    format!(
                        "Taken by another program, so it is on {} for now.",
                        crate::settings::pretty_hotkey(key)
                    ),
                );
            }
        }
        platform::dark_title_bar(&window, view.dark());
        let Ok(context) = softbuffer::Context::new(window.clone()) else {
            return;
        };
        let Ok(surface) = softbuffer::Surface::new(&context, window.clone()) else {
            return;
        };
        let mut sw = SettingsWin {
            window,
            _context: context,
            surface,
            view,
            shown: false,
        };
        sw.paint();
        self.settings = Some(sw);
    }

    fn close_settings(&mut self, el: &ActiveEventLoop) {
        // A hotkey box was waiting (our hotkeys were paused): turn them back on.
        let was_waiting = self
            .settings
            .as_ref()
            .is_some_and(|s| s.view.capturing.is_some());
        self.settings = None;
        // Settings may have cleared the history or the picked colours.
        self.refresh_tray_lists();
        if was_waiting {
            self.apply_hotkeys(true);
            #[cfg(windows)]
            if self.tray.is_some()
                && let Ok(t) = crate::tray::Tray::new(&self.labels, platform::autostart_enabled())
            {
                self.tray = Some(t);
                self.refresh_tray_lists();
            }
        }
        platform::trim_memory();
        if self.oneshot == Some(Job::Settings) {
            el.exit();
        }
    }

    fn settings_event(&mut self, el: &ActiveEventLoop, event: WindowEvent) {
        use crate::settings::Out;
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        let waiting_before = s.view.capturing.is_some();
        let out = match event {
            WindowEvent::CloseRequested => {
                self.close_settings(el);
                return;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                s.window.request_redraw();
                Out::Nothing
            }
            WindowEvent::ModifiersChanged(m) => {
                s.view.modifiers(m.state());
                Out::Nothing
            }
            WindowEvent::CursorMoved { position, .. } => {
                let o = s.view.mouse_move((position.x as f32, position.y as f32));
                s.window.set_cursor(s.view.cursor());
                o
            }
            WindowEvent::CursorLeft { .. } => s.view.mouse_move((-1.0, -1.0)),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if state == ElementState::Pressed {
                    s.view.mouse_down()
                } else {
                    s.view.mouse_up();
                    Out::Nothing
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                s.view.scroll(lines);
                Out::Nothing
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let was_waiting = s.view.capturing.is_some();
                let o = s.view.key(
                    &event.physical_key,
                    &event.logical_key,
                    event.state == ElementState::Pressed,
                );
                // Esc closes the window when no hotkey box was waiting, like a dialog.
                let esc = matches!(
                    event.logical_key,
                    winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
                );
                if esc && !was_waiting && event.state == ElementState::Pressed {
                    self.close_settings(el);
                    return;
                }
                o
            }
            WindowEvent::RedrawRequested => {
                s.paint();
                Out::Nothing
            }
            _ => Out::Nothing,
        };
        // While a hotkey box waits, our own hotkeys are switched off, or pressing
        // e.g. Print Screen would fire them instead of reaching the box.
        let waiting_now = self
            .settings
            .as_ref()
            .is_some_and(|s| s.view.capturing.is_some());
        if waiting_now && !waiting_before {
            self.release_hotkeys();
        } else if !waiting_now
            && waiting_before
            && !matches!(out, crate::settings::Out::Changed { hotkeys: true })
        {
            self.apply_hotkeys(false);
        }
        self.apply_settings(out);
        if let Some(s) = self.settings.as_mut()
            && s.view.needs_redraw()
        {
            s.window.request_redraw();
        }
    }

    /// Settings changed in the window: save, and make them live.
    fn apply_settings(&mut self, out: crate::settings::Out) {
        use crate::settings::Out;
        match out {
            Out::Nothing => {}
            Out::CheckUpdates => self.start_update_check(true),
            Out::InstallUpdate => {
                if let Some(r) = self.found_update.take() {
                    self.pending_install = Some(r);
                }
            }
            Out::ClearPicked => {
                self.store.picked.clear();
                self.store.save();
            }
            Out::Changed { hotkeys } => {
                let Some(s) = self.settings.as_mut() else {
                    return;
                };
                self.cfg = s.view.cfg.clone();
                if let Err(e) = self.cfg.save() {
                    self.report(&format!("Couldn't save settings: {e:#}"));
                }
                if hotkeys && self._manager.is_some() {
                    let problems = self.apply_hotkeys(false);
                    if let Some(s) = self.settings.as_mut() {
                        s.view.hotkey_notes.clear();
                        for (job, msg) in problems {
                            if let Some(hk) = hk_for(job) {
                                s.view.hotkey_notes.insert(hk, msg);
                            }
                        }
                    }
                    #[cfg(windows)]
                    if self.tray.is_some()
                        && let Ok(t) =
                            crate::tray::Tray::new(&self.labels, platform::autostart_enabled())
                    {
                        self.tray = Some(t);
                        self.refresh_tray_lists();
                    }
                }
            }
        }
    }
}

fn hk_for(job: Job) -> Option<crate::settings::Hk> {
    use crate::settings::Hk;
    Some(match job {
        Job::Capture => Hk::Capture,
        Job::Pick => Hk::Pick,
        Job::FullToClipboard => Hk::Full,
        Job::QuickCapture => Hk::Quick,
        Job::RecordGif => Hk::Gif,
        Job::RecordVideo => Hk::Video,
        Job::StopRecording => Hk::Stop,
        Job::Settings => return None,
    })
}

impl App {
    /// Unregisters every global hotkey (they come back with apply_hotkeys).
    fn release_hotkeys(&mut self) {
        if let Some(m) = self._manager.as_ref() {
            for hk in self.registered.drain(..) {
                let _ = m.unregister(hk);
            }
        }
        self.hotkeys.clear();
    }
}

impl App {
    /// Lets background threads (the recording timer) wake the event loop.
    pub fn set_proxy(&mut self, p: EventLoopProxy<UserEvent>) {
        self.proxy = Some(p);
    }

    fn recording_now(&self) -> bool {
        self.rec.as_ref().is_some_and(|r| r.is_recording())
    }

    fn stop_recording(&mut self) {
        if let Some(r) = self.rec.as_mut() {
            r.stop();
        }
    }

    /// The overlay picked an area to record (in screenshot pixels).
    fn start_recording(
        &mut self,
        el: &ActiveEventLoop,
        kind: RecKind,
        origin: (i32, i32),
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    ) {
        if self.recording_now() {
            return;
        }
        let area = capture::to_record_area(origin.0 + x as i32, origin.1 + y as i32, w, h);
        match crate::recui::RecUi::start(el, &self.cfg, kind, area) {
            Ok(ui) => {
                self.rec = Some(ui);
                // The stop key only exists while recording.
                self.set_stop_key(true);
                // A small timer thread wakes us a few times a second while the
                // pill is up; nothing runs once it's gone.
                if let Some(proxy) = self.proxy.clone() {
                    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                    self.rec_alive = Some(alive.clone());
                    std::thread::spawn(move || {
                        while alive.load(std::sync::atomic::Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(250));
                            if proxy.send_event(UserEvent::RecTick).is_err() {
                                break;
                            }
                        }
                    });
                }
                // Wayland one-shot runs: let a second press of the bind reach us.
                if self.oneshot.is_some()
                    && let Some(proxy) = self.proxy.clone()
                {
                    {
                        crate::ipc::serve(move |cmd| {
                            let _ = proxy.send_event(UserEvent::Remote(cmd));
                        });
                    }
                }
            }
            Err(e) => {
                self.report(&format!("Couldn't start recording: {e}"));
                self.end_oneshot(el);
            }
        }
    }

    fn rec_tick(&mut self, el: &ActiveEventLoop) {
        let Some(r) = self.rec.as_mut() else { return };
        if let Some(path) = r.tick() {
            // Finished: put the file on the clipboard, ready to paste into a chat.
            if let Some(c) = self.clip.as_mut() {
                let _ = c.set_file(&path);
            }
        }
        r.paint();
        if r.done() {
            self.rec = None;
            self.set_stop_key(false);
            if let Some(a) = self.rec_alive.take() {
                a.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            if self.oneshot.is_some() {
                crate::ipc::stop_serving();
                el.exit();
            }
        }
    }

    fn rec_event(&mut self, event: WindowEvent) {
        let Some(r) = self.rec.as_mut() else { return };
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                r.mouse_move((position.x as f32, position.y as f32));
                r.paint();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                r.click();
                r.paint();
            }
            WindowEvent::RedrawRequested => r.paint(),
            _ => {}
        }
    }
}

impl App {
    /// Shows the next queued notice if none is up. Called from about_to_wait.
    fn show_notices(&mut self, el: &ActiveEventLoop) {
        if self.notice.is_some() || self.notices.is_empty() {
            return;
        }
        let msg = self.notices.remove(0);
        let a = crate::color::Rgb::parse(&self.cfg.look.accent)
            .unwrap_or(crate::color::Rgb(255, 111, 145));
        match crate::notice::Notice::show(el, &msg, [a.0, a.1, a.2, 255]) {
            Some(n) => {
                self.notice = Some(n);
                // Wake up once its time is over.
                if let Some(proxy) = self.proxy.clone() {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(9100));
                        let _ = proxy.send_event(UserEvent::NoticeTick);
                    });
                }
            }
            None => {
                eprintln!("{}: {msg}", brand::BIN);
                if self.active.is_none() {
                    self.end_oneshot(el);
                }
            }
        }
    }

    fn notice_tick(&mut self, el: &ActiveEventLoop) {
        if self.notice.as_ref().is_some_and(|n| n.done()) {
            self.notice = None;
        }
        self.show_notices(el);
        // A one-shot run that only stayed for its message can go now.
        if self.active.is_none() {
            self.end_oneshot(el);
        }
    }
}

#[cfg(windows)]
impl App {
    /// Opens the live colour picker (the screen keeps running).
    fn open_live_pick(&mut self, el: &ActiveEventLoop, lock: std::fs::File) {
        let history = self.store.picked.clone();
        match crate::livepick::LivePick::open(el, &self.cfg, history) {
            Some(p) => {
                self.live = Some((p, lock));
                // Refresh the magnifier about 30 times a second while it's open.
                if let Some(proxy) = self.proxy.clone() {
                    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                    self.live_alive = Some(alive.clone());
                    std::thread::spawn(move || {
                        while alive.load(std::sync::atomic::Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(33));
                            if proxy.send_event(UserEvent::PickTick).is_err() {
                                break;
                            }
                        }
                    });
                }
            }
            None => {
                self.report("Couldn't open the colour picker.");
                self.end_oneshot(el);
            }
        }
    }

    fn close_live_pick(&mut self, el: &ActiveEventLoop) {
        self.live = None;
        if let Some(a) = self.live_alive.take() {
            a.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        self.store.save();
        platform::trim_memory();
        self.end_oneshot(el);
    }

    fn live_tick(&mut self, el: &ActiveEventLoop) {
        let Some((p, _)) = self.live.as_mut() else {
            return;
        };
        if p.finished() {
            self.close_live_pick(el);
            return;
        }
        p.refresh();
    }

    fn live_out(&mut self, el: &ActiveEventLoop, out: crate::livepick::PickOut) {
        use crate::livepick::PickOut;
        match out {
            PickOut::Nothing => {}
            PickOut::Close => self.close_live_pick(el),
            PickOut::Copy { text, color, .. } => {
                self.copy_text(&text);
                self.store.add_picked(color, self.cfg.picker.history_size);
                self.store.save();
                self.refresh_tray_lists();
                // The picker shows "Copied" briefly and then closes on a tick.
            }
        }
    }

    fn live_event(&mut self, el: &ActiveEventLoop, event: WindowEvent) {
        use crate::livepick::PickOut;
        let Some((p, _)) = self.live.as_mut() else {
            return;
        };
        let out = match event {
            WindowEvent::ModifiersChanged(m) => {
                p.modifiers(m.state());
                PickOut::Nothing
            }
            WindowEvent::CursorMoved { position, .. } => {
                p.mouse_move((position.x, position.y));
                PickOut::Nothing
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => match button {
                MouseButton::Left => p.click(false),
                MouseButton::Right => p.click(true),
                MouseButton::Middle => PickOut::Close,
                _ => PickOut::Nothing,
            },
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                p.key(&event.logical_key)
            }
            WindowEvent::ScaleFactorChanged {
                mut inner_size_writer,
                ..
            } => {
                // Keep covering the whole desktop when Windows rescales the window.
                let (dx, dy, dw, dh) = p.desk();
                let _ = inner_size_writer.request_inner_size(winit::dpi::PhysicalSize::new(
                    dw.max(1) as u32,
                    dh.max(1) as u32,
                ));
                p.catcher
                    .set_outer_position(winit::dpi::PhysicalPosition::new(dx, dy));
                PickOut::Nothing
            }
            WindowEvent::CloseRequested => PickOut::Close,
            _ => PickOut::Nothing,
        };
        self.live_out(el, out);
    }
}

impl App {
    /// No live colour picker open (always true off Windows).
    fn live_idle(&self) -> bool {
        #[cfg(windows)]
        {
            self.live.is_none()
        }
        #[cfg(not(windows))]
        {
            true
        }
    }
}

impl App {
    /// The stop-recording key is registered only while something records, so
    /// it doesn't take that key away from other apps the rest of the time.
    /// Only this one key is touched; the other hotkeys stay as they are.
    fn set_stop_key(&mut self, on: bool) {
        use global_hotkey::hotkey::HotKey;
        let Some(manager) = self._manager.as_ref() else {
            return;
        };
        if let Some(hk) = self.stop_hk.take() {
            let _ = manager.unregister(hk);
            self.hotkeys.retain(|(id, _)| *id != hk.id());
        }
        if !on {
            return;
        }
        let text = self.cfg.hotkeys.stop_recording.trim().to_string();
        if text.is_empty() {
            return;
        }
        match text.parse::<HotKey>() {
            Ok(hk) if manager.register(hk).is_ok() => {
                self.hotkeys.push((hk.id(), Job::StopRecording));
                self.stop_hk = Some(hk);
            }
            _ => self.report(&format!(
                "{text} (stop recording) is taken by another program; use the Stop button or press the record key again."
            )),
        }
    }
}

impl App {
    /// Refresh the tray's history and colour submenus.
    pub fn refresh_tray_lists(&self) {
        #[cfg(windows)]
        if let Some(t) = self.tray.as_ref() {
            let colors: Vec<crate::color::Rgb> =
                self.store.picked.iter().take(10).copied().collect();
            t.refresh(&colors, self.cfg.picker.uppercase_hex);
        }
    }

    /// Tray menu entries made from history: "hist:<file>" copies that
    /// screenshot again, "color:<hex>" copies the colour code.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn copy_from_menu(&mut self, id: &str) -> bool {
        if let Some(path) = id.strip_prefix("hist:") {
            match std::fs::read(path)
                .ok()
                .and_then(|b| output::decode_png(&b).ok())
            {
                Some((w, h, rgba)) => {
                    if let Some(c) = self.clip.as_mut()
                        && let Err(e) = c.set_image(w, h, &rgba)
                    {
                        self.report(&format!("Couldn't copy to the clipboard: {e:#}"));
                    }
                }
                None => self.report("That screenshot is no longer in the history folder."),
            }
            return true;
        }
        if let Some(hex) = id.strip_prefix("color:") {
            self.copy_text(hex);
            return true;
        }
        false
    }
}

impl App {
    /// Opens the clipboard history panel near the tray.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn open_history(&mut self, el: &ActiveEventLoop) {
        if let Some(h) = self.hist.as_ref() {
            h.window.focus_window();
            return;
        }
        let a = crate::color::Rgb::parse(&self.cfg.look.accent)
            .unwrap_or(crate::color::Rgb(255, 111, 145));
        self.hist = crate::histwin::HistWin::open(el, [a.0, a.1, a.2, 255]);
        if self.hist.is_none() {
            self.report("Couldn't open the clipboard history.");
        }
    }

    fn hist_event(&mut self, event: WindowEvent) {
        use crate::histwin::HistOut;
        let Some(h) = self.hist.as_mut() else { return };
        let out = match event {
            WindowEvent::CursorMoved { position, .. } => {
                h.mouse_move((position.x as f32, position.y as f32));
                HistOut::Nothing
            }
            WindowEvent::CursorLeft { .. } => {
                h.mouse_move((-1.0, -1.0));
                HistOut::Nothing
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => h.click(),
            WindowEvent::Focused(false) => h.focus_lost(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && matches!(
                        event.logical_key,
                        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
                    ) =>
            {
                HistOut::Close
            }
            WindowEvent::CloseRequested => HistOut::Close,
            WindowEvent::RedrawRequested => {
                h.paint();
                HistOut::Nothing
            }
            _ => HistOut::Nothing,
        };
        match out {
            HistOut::Nothing => {}
            HistOut::Close => self.hist = None,
            HistOut::OpenFolder => {
                self.hist = None;
                let d = history::dir();
                let _ = std::fs::create_dir_all(&d);
                output::open_path(&d);
            }
            HistOut::Copy(path) => {
                self.hist = None;
                let id = format!("hist:{}", path.display());
                self.copy_from_menu(&id);
            }
        }
    }
}

/// Result of a background update check, sent back to the event loop.
pub enum UpdateMsg {
    Latest,
    Found(crate::update::Release),
    Failed(String),
}

impl App {
    /// Checks GitHub for a newer version on a helper thread. `manual` means the
    /// user asked (show the result even when there's nothing new).
    fn start_update_check(&mut self, manual: bool) {
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        self.store.last_update_check = chrono::Utc::now().timestamp();
        self.store.save();
        std::thread::spawn(move || {
            let msg = match crate::update::check() {
                Ok(Some(r)) => UpdateMsg::Found(r),
                Ok(None) => UpdateMsg::Latest,
                Err(e) => UpdateMsg::Failed(format!("{e:#}")),
            };
            let _ = proxy.send_event(UserEvent::Update(msg, manual));
        });
    }

    /// The daily check at startup, when it's on.
    pub fn maybe_check_updates(&mut self) {
        let day = 24 * 60 * 60;
        if self.cfg.updates.auto_check
            && chrono::Utc::now().timestamp() - self.store.last_update_check > day
        {
            self.start_update_check(false);
        }
    }

    fn update_result(&mut self, el: &ActiveEventLoop, msg: UpdateMsg, manual: bool) {
        let status = match &msg {
            UpdateMsg::Latest => format!(
                "You have the latest version ({}).",
                env!("CARGO_PKG_VERSION")
            ),
            UpdateMsg::Found(r) => format!(
                "Version {} is available.",
                r.version.trim_start_matches('v')
            ),
            UpdateMsg::Failed(e) => format!("Couldn't check: {e}"),
        };
        if let Some(s) = self.settings.as_mut() {
            s.view.update_status = status.clone();
            s.view.update_ready = matches!(msg, UpdateMsg::Found(_));
            s.window.request_redraw();
        }
        match msg {
            UpdateMsg::Found(r) => {
                if self.cfg.updates.auto_install && crate::update::can_self_install() {
                    self.install_update(el, r);
                } else {
                    let how = if crate::update::can_self_install() {
                        "Open Settings > General and click Update now."
                    } else {
                        "Download it from the releases page."
                    };
                    self.report(&format!(
                        "{} {} is available. {how}",
                        brand::NAME,
                        r.version.trim_start_matches('v')
                    ));
                    self.found_update = Some(r);
                }
            }
            _ if manual && self.settings.is_none() => self.report(&status),
            _ => {}
        }
    }

    /// Download and run the new installer, then quit so it can replace us.
    fn install_update(&mut self, el: &ActiveEventLoop, r: crate::update::Release) {
        if !crate::update::can_self_install() {
            output::open_url(&r.page);
            return;
        }
        if let Some(s) = self.settings.as_mut() {
            s.view.update_status = format!("Downloading {}...", r.version.trim_start_matches('v'));
            s.window.request_redraw();
        }
        // The download can take a while: do it on a helper thread, and quit once
        // the installer has started so it can replace this exe.
        let _ = el;
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let res = crate::update::install(&r).map_err(|e| format!("{e:#}"));
            let _ = proxy.send_event(UserEvent::UpdateStarted(res));
        });
    }
}

impl std::fmt::Debug for UpdateMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            UpdateMsg::Latest => "Latest",
            UpdateMsg::Found(_) => "Found",
            UpdateMsg::Failed(_) => "Failed",
        })
    }
}
