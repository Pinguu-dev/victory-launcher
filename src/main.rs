#![windows_subsystem = "windows"]

mod cli;
mod clock;
mod config;
#[cfg(test)]
mod e2e;
mod fetch;
mod game;
mod game_settings;
mod hashing;
mod ini;
mod layout;
mod manifest;
mod options;
mod publish;
mod update;

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use wry::http::{Request, Response, header::CONTENT_TYPE};
use wry::{WebContext, WebView, WebViewBuilder};

use config::Config;
use game::{Kind, SessionEvent};
use hashing::{Stamp, stamp};
use layout::Layout;
use publish::{Prepared, PublisherSettings};
use update::{Checked, Ready};

const CLIENT_HTML: &str = include_str!("../ui/index.html");
const PUBLISHER_HTML: &str = include_str!("../ui/publisher.html");
const STYLE: &str = include_str!("../ui/style.css");
const COMMON_JS: &str = include_str!("../ui/common.js");
const CLIENT_JS: &str = include_str!("../ui/app.js");
const PUBLISHER_JS: &str = include_str!("../ui/publisher.js");
const BACKGROUND: &[u8] = include_bytes!("../ui/bg.webp");

enum UserEvent {
    Ipc(String),
    Page(Value),
    Session(u64, SessionEvent),
    Checked(Checked),
    Installed(Result<usize, String>),
    SelfUpdated(Result<(), String>),
    Prepared(u64, Result<Box<Prepared>, String>),
    Published(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Client,
    Publisher,
}

struct Session {
    id: u64,
    kind: Kind,
    pid: u32,
    started: Instant,
    then_play: bool,
    fingerprint: String,
    cancelled: bool,
}

#[derive(Default)]
struct UpdateState {
    status: &'static str,
    detail: String,
    ready: Option<Ready>,
    cancel: Arc<AtomicBool>,
    checked_once: bool,
}

struct App {
    mode: Mode,
    layout: Layout,
    args: Vec<String>,
    window: Window,
    webview: WebView,
    proxy: EventLoopProxy<UserEvent>,
    config: Config,
    session: Option<Session>,
    session_counter: u64,
    update: UpdateState,
    fingerprint: Option<(Stamp, String)>,
    publisher: PublisherSettings,
    prepared: Option<(u64, Prepared)>,
    prepare_counter: u64,
    publisher_busy: bool,
    shown: bool,
    minimized: bool,
    minimize_for: Option<(u32, Instant)>,
    born: Instant,
    exit: bool,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let layout = Layout::from_args(&args);
    for line in options::move_to_settings(&layout) {
        config::log(&layout, &line);
    }
    if let Some(command) = cli::wanted(&args) {
        std::process::exit(cli::run(&command, &args, &layout));
    }
    let mode = if args.iter().any(|a| a == "--publisher") { Mode::Publisher } else { Mode::Client };
    if let Ok(exe) = std::env::current_exe() {
        std::thread::spawn(move || update::remove_old_exe(&exe));
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let title = match mode {
        Mode::Client => "Pinguu Launcher",
        Mode::Publisher => "Pinguu Launcher – Publish update",
    };
    let size = match mode {
        Mode::Client => LogicalSize::new(1000.0, 600.0),
        Mode::Publisher => LogicalSize::new(1280.0, 780.0),
    };
    let window = WindowBuilder::new()
        .with_title(title)
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_inner_size(size)
        .with_resizable(false)
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_visible(false)
        .build(&event_loop)
        .expect("window");
    round_corners(&window);

    let web_data = std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("PinguuLauncher"));
    let mut context = WebContext::new(web_data);
    let webview = build_webview(&mut context, &window, proxy.clone(), mode);

    if mode == Mode::Client && game::running_pids(&layout.pinguu_exe()).is_empty() {
        game::fold_leftovers(&layout);
    }

    let mut app = App {
        mode,
        config: Config::load(&layout),
        publisher: PublisherSettings::load(&layout),
        layout,
        args,
        window,
        webview,
        proxy,
        session: None,
        session_counter: 0,
        update: UpdateState { status: "idle", ..UpdateState::default() },
        fingerprint: None,
        prepared: None,
        prepare_counter: 0,
        publisher_busy: false,
        shown: false,
        minimized: false,
        minimize_for: None,
        born: Instant::now(),
        exit: false,
    };

    event_loop.run(move |event, _, control_flow| {
        let _ = &context;
        match event {
            Event::UserEvent(user) => app.on_event(user),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => app.exit = true,
            Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::Focused(_), .. } => app.sync_minimized(),
            _ => {}
        }
        if !app.shown && app.born.elapsed() > Duration::from_millis(2500) {
            app.show();
        }
        app.minimize_when_game_shows();
        *control_flow = if app.exit {
            ControlFlow::Exit
        } else if app.minimize_for.is_some() {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(250))
        } else if app.shown {
            ControlFlow::Wait
        } else {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(250))
        };
    });
}

fn public_config(config: &Config) -> Value {
    let mut value = serde_json::to_value(config).unwrap_or(Value::Null);
    if let Some(map) = value.as_object_mut() {
        map.remove("update_url");
    }
    value
}

fn build_webview(context: &mut WebContext, window: &Window, proxy: EventLoopProxy<UserEvent>, mode: Mode) -> WebView {
    WebViewBuilder::new_with_web_context(context)
        .with_background_color((10, 9, 16, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_custom_protocol("app".into(), move |_, request| serve(request, mode))
        .with_ipc_handler(move |request: Request<String>| {
            let _ = proxy.send_event(UserEvent::Ipc(request.into_body()));
        })
        .with_url("app://localhost/")
        .build(window)
        .expect("webview")
}

fn serve(request: Request<Vec<u8>>, mode: Mode) -> Response<Cow<'static, [u8]>> {
    let (body, kind): (&'static [u8], &str) = match request.uri().path() {
        "/style.css" => (STYLE.as_bytes(), "text/css"),
        "/common.js" => (COMMON_JS.as_bytes(), "text/javascript"),
        "/app.js" => (CLIENT_JS.as_bytes(), "text/javascript"),
        "/publisher.js" => (PUBLISHER_JS.as_bytes(), "text/javascript"),
        "/bg.webp" => (BACKGROUND, "image/webp"),
        _ if mode == Mode::Publisher => (PUBLISHER_HTML.as_bytes(), "text/html"),
        _ => (CLIENT_HTML.as_bytes(), "text/html"),
    };
    Response::builder()
        .header(CONTENT_TYPE, kind)
        .body(Cow::Borrowed(body))
        .expect("response")
}

fn round_corners(window: &Window) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    let preference = DWMWCP_ROUND;
    unsafe {
        DwmSetWindowAttribute(
            window.hwnd() as _,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            std::ptr::from_ref(&preference).cast(),
            size_of_val(&preference) as u32,
        );
    }
}

impl App {
    fn on_event(&mut self, event: UserEvent) {
        match event {
            UserEvent::Ipc(body) => self.handle(&body),
            UserEvent::Page(value) => self.emit(value),
            UserEvent::Session(id, event) => self.on_session(id, event),
            UserEvent::Checked(checked) => self.on_checked(checked),
            UserEvent::Installed(result) => self.on_installed(result),
            UserEvent::SelfUpdated(result) => self.on_self_updated(result),
            UserEvent::Prepared(id, result) => self.on_prepared(id, result),
            UserEvent::Published(result) => {
                self.publisher_busy = false;
                match result {
                    Ok(()) => {
                        self.prepared = None;
                        self.emit(json!({ "type": "published" }));
                    }
                    Err(reason) => self.emit(json!({ "type": "publish_failed", "reason": reason })),
                }
            }
        }
    }

    fn handle(&mut self, body: &str) {
        let Ok(message) = serde_json::from_str::<Value>(body) else { return };
        let text = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
        match message["cmd"].as_str().unwrap_or_default() {
            "shown" => self.show(),
            "drag" => {
                let _ = self.window.drag_window();
            }
            "minimize" => {
                self.window.set_minimized(true);
                self.sync_minimized();
            }
            "close" => self.exit = true,
            "log" => config::log(&self.layout, &text("text")),
            _ if self.mode == Mode::Publisher => self.handle_publisher(&message),
            _ => self.handle_client(&message),
        }
    }

    fn handle_client(&mut self, message: &Value) {
        let text = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
        match message["cmd"].as_str().unwrap_or_default() {
            "ready" => {
                self.send_state();
                if !self.update.checked_once {
                    self.update.checked_once = true;
                    self.start_check();
                }
            }
            "state" => self.send_state(),
            "pick_dir" => {
                let current = options::read(&self.layout).game_dir;
                let mut dialog = rfd::FileDialog::new().set_title("Choose the game folder (with game_scarlett_master.exe)").set_parent(&self.window);
                if !current.is_empty() {
                    dialog = dialog.set_directory(&current);
                }
                if let Some(dir) = dialog.pick_folder() {
                    self.emit(json!({ "type": "picked", "path": dir.to_string_lossy() }));
                }
            }
            "set_option" => {
                let key = text("key");
                match options::write(&self.layout, &key, &text("value")) {
                    Ok(value) => self.emit(json!({ "type": "saved", "key": key, "value": value })),
                    Err(reason) => self.emit(json!({ "type": "save_failed", "key": key, "reason": reason })),
                }
                self.send_state();
            }
            "set_config" => {
                let key = text("key");
                let value = &message["value"];
                match key.as_str() {
                    "series_s" => self.config.series_s = value.as_bool().unwrap_or(false),
                    "intro" => self.config.intro = value.as_bool().unwrap_or(false),
                    "auto_update" => self.config.auto_update = value.as_bool().unwrap_or(true),
                    "preload_before_play" => self.config.preload_before_play = value.as_bool().unwrap_or(true),
                    _ => return,
                }
                match self.config.save(&self.layout) {
                    Ok(()) => self.emit(json!({ "type": "saved", "key": key })),
                    Err(reason) => self.emit(json!({ "type": "save_failed", "key": key, "reason": reason })),
                }
                self.send_state();
            }
            "set_game_setting" => {
                let key = text("key");
                match game_settings::set(&self.layout.game_settings_ini(), &text("section"), &key, &text("value")) {
                    Ok(()) => self.emit(json!({ "type": "saved", "key": key })),
                    Err(reason) => self.emit(json!({ "type": "save_failed", "key": key, "reason": reason })),
                }
                self.send_state();
            }
            "open" => self.open(&text("what")),
            "play" => self.play(message["skip_preload"].as_bool().unwrap_or(false)),
            "preload" => self.start_preload(false),
            "stop" => self.stop(),
            "check_update" => self.start_check(),
            "install_update" => self.start_install(),
            "cancel_update" => self.update.cancel.store(true, Ordering::Relaxed),
            _ => {}
        }
    }

    fn open(&self, what: &str) {
        let options = options::read(&self.layout);
        let target = match what {
            "root" => Some(self.layout.root.clone()),
            "logs" => Some(self.layout.logs()),
            "game_dir" => Some(PathBuf::from(&options.game_dir)).filter(|p| p.is_dir()),
            "play_log" => Some(self.layout.logs().join("play.log")).filter(|p| p.is_file()),
            "preload_log" => Some(self.layout.logs().join("preload.log")).filter(|p| p.is_file()),
            "settings_file" => Some(self.layout.game_settings_ini()).filter(|p| p.is_file()),
            "options_file" => Some(self.layout.options_ini()).filter(|p| p.is_file()),
            _ => None,
        };
        match target {
            Some(path) if path.is_dir() => game::open(&path),
            Some(path) => game::edit(&path),
            None => self.emit(json!({ "type": "notice", "title": "Not there", "text": "This file or folder does not exist yet." })),
        }
    }

    fn pinguu_running(&self) -> Vec<u32> {
        game::running_pids(&self.layout.pinguu_exe())
    }

    fn current_fingerprint(&mut self) -> Option<String> {
        let exe = self.layout.pinguu_exe();
        let now = stamp(&exe)?;
        if let Some((known, sha)) = &self.fingerprint
            && *known == now
        {
            return Some(sha.clone());
        }
        let sha = hashing::sha256_file(&exe).ok()?;
        self.fingerprint = Some((now, sha.clone()));
        Some(sha)
    }

    fn busy_reason(&self) -> Option<String> {
        if self.session.is_some() {
            return Some("Something is already running: stop it first.".into());
        }
        if matches!(self.update.status, "downloading" | "installing" | "launcher") {
            return Some("An update is being installed.".into());
        }
        if !self.pinguu_running().is_empty() {
            return Some("pinguu.exe is already running. Quit the game first.".into());
        }
        None
    }

    fn play(&mut self, skip_preload: bool) {
        if let Some(reason) = self.busy_reason() {
            self.emit(json!({ "type": "launch_failed", "kind": "play", "reason": reason }));
            return;
        }
        let options = options::read(&self.layout);
        if let Err(reason) = game::plan(&self.layout, &options, &self.config, Kind::Play) {
            let need_dir = options::check_game_dir(&options.game_dir).is_err();
            self.emit(json!({ "type": "launch_failed", "kind": "play", "reason": reason, "need_dir": need_dir }));
            return;
        }
        let fingerprint = self.current_fingerprint().unwrap_or_default();
        if !skip_preload && self.config.preload_before_play && fingerprint != self.config.preload_fingerprint {
            self.start_preload(true);
        } else {
            self.start(Kind::Play, false, fingerprint);
        }
    }

    fn start_preload(&mut self, then_play: bool) {
        if let Some(reason) = self.busy_reason() {
            self.emit(json!({ "type": "launch_failed", "kind": "preload", "reason": reason }));
            return;
        }
        let fingerprint = self.current_fingerprint().unwrap_or_default();
        self.start(Kind::Preload, then_play, fingerprint);
    }

    fn start(&mut self, kind: Kind, then_play: bool, fingerprint: String) {
        let options = options::read(&self.layout);
        let plan = match game::plan(&self.layout, &options, &self.config, kind) {
            Ok(plan) => plan,
            Err(reason) => {
                let need_dir = options::check_game_dir(&options.game_dir).is_err();
                self.emit(json!({ "type": "launch_failed", "kind": kind, "reason": reason, "need_dir": need_dir }));
                return;
            }
        };
        self.session_counter += 1;
        let id = self.session_counter;
        let proxy = self.proxy.clone();
        match game::spawn(&self.layout, plan, kind, move |event| {
            let _ = proxy.send_event(UserEvent::Session(id, event));
        }) {
            Ok(pid) => {
                if kind == Kind::Play {
                    self.minimize_for = Some((pid, Instant::now()));
                }
                self.session = Some(Session { id, kind, pid, started: Instant::now(), then_play, fingerprint, cancelled: false });
                self.emit(json!({ "type": "launched", "kind": kind, "pid": pid, "then_play": then_play }));
            }
            Err(reason) => self.emit(json!({ "type": "launch_failed", "kind": kind, "reason": reason })),
        }
    }

    fn stop(&mut self) {
        let pids = match self.session.as_mut() {
            Some(session) => {
                session.cancelled = true;
                vec![session.pid]
            }
            None => self.pinguu_running(),
        };
        if pids.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        let external = self.session.is_none();
        std::thread::spawn(move || {
            game::kill(&pids);
            if external {
                let _ = proxy.send_event(UserEvent::Ipc(r#"{"cmd":"state"}"#.into()));
            }
        });
    }

    fn on_session(&mut self, id: u64, event: SessionEvent) {
        let Some(session) = self.session.as_ref().filter(|s| s.id == id) else { return };
        let kind = session.kind;
        match event {
            SessionEvent::Lines(lines) => self.emit(json!({ "type": "lines", "kind": kind, "lines": lines })),
            SessionEvent::Progress(progress) => self.emit(json!({ "type": "preload_progress", "made": progress.made, "of": progress.of, "listed": progress.listed })),
            SessionEvent::Ended { code, seconds, preload_done } => {
                let Some(session) = self.session.take() else { return };
                if kind == Kind::Play {
                    self.minimize_for = None;
                    self.bring_back();
                }
                let success = kind == Kind::Preload && preload_done && code == 0;
                if success && !session.fingerprint.is_empty() {
                    self.config.preload_fingerprint = session.fingerprint.clone();
                    if let Err(reason) = self.config.save(&self.layout) {
                        config::log(&self.layout, &format!("launcher.json: {reason}"));
                    }
                }
                self.emit(json!({
                    "type": "exited",
                    "kind": kind,
                    "code": code,
                    "seconds": seconds,
                    "preload_done": preload_done,
                    "cancelled": session.cancelled,
                    "then_play": session.then_play,
                }));
                if kind == Kind::Preload && session.then_play && !session.cancelled {
                    if success {
                        self.start(Kind::Play, false, session.fingerprint);
                    } else {
                        self.emit(json!({ "type": "preload_failed", "code": code }));
                    }
                }
                self.send_state();
                if kind == Kind::Play && self.update.status == "waiting" && self.config.auto_update {
                    self.start_install();
                }
            }
        }
    }

    fn start_check(&mut self) {
        if matches!(self.update.status, "checking" | "downloading" | "installing" | "launcher") {
            return;
        }
        self.update.status = "checking";
        self.update.detail.clear();
        self.send_update();
        let layout = self.layout.clone();
        let source = self.config.update_url.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let exe = std::env::current_exe().ok();
            let checked = update::check(&layout, &source, exe.as_deref());
            let _ = proxy.send_event(UserEvent::Checked(checked));
        });
    }

    fn on_checked(&mut self, checked: Checked) {
        self.update.ready = None;
        match checked {
            Checked::Unreachable(reason) => {
                config::log(&self.layout, &format!("update check: {reason}"));
                self.update.status = "unreachable";
                self.update.detail = config::hide_urls(&reason);
            }
            Checked::Invalid(reason) => {
                config::log(&self.layout, &format!("update check: {reason}"));
                self.update.status = "invalid";
                self.update.detail = config::hide_urls(&reason);
            }
            Checked::Ready(ready) => {
                let wanted = ready.has_files() || ready.self_update().is_some();
                let automatic = self.config.auto_update || ready.fresh;
                self.update.status = if wanted { "available" } else { "current" };
                self.update.detail.clear();
                self.update.ready = Some(*ready);
                if wanted && automatic {
                    self.send_update();
                    self.start_install();
                    return;
                }
            }
        }
        self.send_update();
        self.send_state();
    }

    fn start_install(&mut self) {
        let Some(ready) = self.update.ready.clone() else {
            self.start_check();
            return;
        };
        if self.session.is_some() || !self.pinguu_running().is_empty() {
            self.update.status = "waiting";
            self.update.detail = update::GAME_RUNNING.into();
            self.send_update();
            return;
        }
        self.update.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.update.cancel.clone();
        let layout = self.layout.clone();
        let proxy = self.proxy.clone();
        if ready.self_update().is_some() {
            self.update.status = "launcher";
            self.send_update();
            std::thread::spawn(move || {
                let result = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| {
                    update::self_update(&layout, &ready, &exe, &cancel, &mut |progress| {
                        let _ = proxy.send_event(UserEvent::Page(json!({ "type": "update_progress", "progress": progress })));
                    })
                });
                let _ = proxy.send_event(UserEvent::SelfUpdated(result));
            });
            return;
        }
        self.update.status = "downloading";
        self.send_update();
        std::thread::spawn(move || {
            let exe = layout.pinguu_exe();
            let running = move || !game::running_pids(&exe).is_empty();
            let result = update::install(&layout, &ready, &cancel, &running, &mut |progress| {
                let _ = proxy.send_event(UserEvent::Page(json!({ "type": "update_progress", "progress": progress })));
            });
            let _ = proxy.send_event(UserEvent::Installed(result));
        });
    }

    fn on_installed(&mut self, result: Result<usize, String>) {
        match result {
            Ok(_) => {
                self.update.status = "installed";
                self.update.detail.clear();
                self.update.ready = None;
                self.fingerprint = None;
                self.send_update();
                self.send_state();
            }
            Err(reason) if reason == update::GAME_RUNNING => {
                self.update.status = "waiting";
                self.update.detail = reason;
                self.send_update();
            }
            Err(reason) => {
                config::log(&self.layout, &format!("update: {reason}"));
                self.update.status = "error";
                self.update.detail = config::hide_urls(&reason);
                self.send_update();
                self.send_state();
            }
        }
    }

    fn on_self_updated(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(&self.args).spawn());
                match started {
                    Ok(_) => self.exit = true,
                    Err(e) => {
                        self.update.status = "error";
                        self.update.detail = format!("The new launcher does not start: {e}. Please start it by hand.");
                        self.send_update();
                    }
                }
            }
            Err(reason) => {
                config::log(&self.layout, &format!("launcher update: {reason}"));
                self.update.status = "error";
                self.update.detail = config::hide_urls(&reason);
                self.send_update();
            }
        }
    }

    fn update_json(&self) -> Value {
        let ready = self.update.ready.as_ref();
        json!({
            "status": self.update.status,
            "detail": self.update.detail,
            "auto": self.config.auto_update,
            "build": ready.map(|r| r.manifest.build),
            "commit": ready.map(|r| r.manifest.commit.clone()),
            "published": ready.map(|r| r.manifest.published.clone()),
            "notes": ready.map(|r| r.manifest.notes.clone()),
            "installed_build": ready.and_then(|r| r.installed_build),
            "fresh": ready.is_some_and(|r| r.fresh),
            "files": ready.map_or(0, |r| r.plan.downloads.len()),
            "removals": ready.map_or(0, |r| r.plan.removals.len()),
            "bytes": ready.map_or(0, |r| r.plan.download_bytes),
            "launcher": ready.and_then(|r| r.launcher.as_ref()).map(|l| l.version.clone()),
            "launcher_allowed": ready.is_some_and(|r| r.launcher_allowed),
        })
    }

    fn send_update(&self) {
        self.emit(json!({ "type": "update", "update": self.update_json() }));
    }

    fn send_state(&mut self) {
        let options = options::read(&self.layout);
        let installed = update::Installed::load(&self.layout);
        let external = self.pinguu_running();
        let running = match &self.session {
            Some(session) => json!({ "kind": session.kind, "pid": session.pid, "seconds": session.started.elapsed().as_secs(), "external": false }),
            None if !external.is_empty() => json!({ "kind": "play", "pid": external[0], "seconds": 0, "external": true }),
            None => Value::Null,
        };
        let fingerprint = self.current_fingerprint();
        let preload_needed = fingerprint.as_deref().is_some_and(|f| f != self.config.preload_fingerprint);
        let exe_present = self.layout.pinguu_exe().is_file();
        let launch_problem = if exe_present { options::launch_problem(&options) } else { Some("The game build is not installed yet.".into()) };
        let need_dir = options::check_game_dir(&options.game_dir).is_err();
        self.emit(json!({
            "type": "state",
            "version": env!("CARGO_PKG_VERSION"),
            "root": self.layout.root.to_string_lossy(),
            "config": public_config(&self.config),
            "options": options,
            "launch_problem": launch_problem,
            "need_dir": need_dir,
            "exe_present": exe_present,
            "installed": installed.manifest.as_ref().map(|m| json!({
                "build": m.build,
                "commit": m.commit,
                "published": m.published,
                "notes": m.notes,
                "installed_at": installed.installed_at,
            })),
            "running": running,
            "preload_needed": preload_needed,
            "settings": game_settings::load(&self.layout.game_settings_ini()),
            "update": self.update_json(),
        }));
    }

    fn handle_publisher(&mut self, message: &Value) {
        let text = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
        match message["cmd"].as_str().unwrap_or_default() {
            "ready" => {
                if self.publisher.commit.is_empty()
                    && let Ok(commit) = publish::read_commit(&self.publisher.source_repo)
                {
                    self.publisher.commit = commit;
                }
                self.send_publisher();
            }
            "pub_save" => {
                if let Ok(next) = serde_json::from_value::<PublisherSettings>(message["settings"].clone()) {
                    if next != self.publisher {
                        self.prepared = None;
                    }
                    self.publisher = next;
                    if let Err(reason) = self.publisher.save(&self.layout) {
                        self.emit(json!({ "type": "notice", "title": "Not saved", "text": reason }));
                    }
                    self.send_publisher();
                }
            }
            "pub_reset_excludes" => {
                self.publisher.excludes = publish::DEFAULT_EXCLUDES.iter().map(|s| (*s).to_owned()).collect();
                self.prepared = None;
                let _ = self.publisher.save(&self.layout);
                self.send_publisher();
            }
            "pub_commit" => match publish::read_commit(&self.publisher.source_repo) {
                Ok(commit) => {
                    self.publisher.commit = commit;
                    self.prepared = None;
                    let _ = self.publisher.save(&self.layout);
                    self.send_publisher();
                }
                Err(reason) => self.emit(json!({ "type": "notice", "title": "Cannot read the commit", "text": reason })),
            },
            "pub_pick" => {
                let field = text("field");
                let dialog = rfd::FileDialog::new().set_parent(&self.window);
                let picked = match field.as_str() {
                    "source_bin" => dialog.set_title("Choose the bin folder").set_directory(&self.publisher.source_bin).pick_folder(),
                    "folder" => dialog.set_title("Choose the target folder").pick_folder(),
                    "launcher_exe" => dialog.set_title("Choose the launcher file").add_filter("Program", &["exe"]).pick_file(),
                    _ => None,
                };
                if let Some(path) = picked {
                    let path = path.to_string_lossy().into_owned();
                    match field.as_str() {
                        "source_bin" => self.publisher.source_bin = path,
                        "folder" => self.publisher.folder = path,
                        _ => self.publisher.launcher_exe = path,
                    }
                    self.prepared = None;
                    let _ = self.publisher.save(&self.layout);
                    self.send_publisher();
                }
            }
            "pub_prepare" => {
                if self.publisher_busy {
                    return;
                }
                self.publisher_busy = true;
                self.prepared = None;
                self.prepare_counter += 1;
                let id = self.prepare_counter;
                let settings = self.publisher.clone();
                let layout = self.layout.clone();
                let proxy = self.proxy.clone();
                self.emit(json!({ "type": "preparing", "id": id }));
                std::thread::spawn(move || {
                    let mut last = Instant::now();
                    let result = publish::prepare(&settings, &layout, &mut |done, total, file| {
                        if last.elapsed().as_millis() >= 120 || done == total {
                            last = Instant::now();
                            let _ = proxy.send_event(UserEvent::Page(json!({ "type": "hash_progress", "done": done, "total": total, "file": file })));
                        }
                    });
                    let _ = proxy.send_event(UserEvent::Prepared(id, result.map(Box::new)));
                });
            }
            "pub_publish" => {
                let id = message["id"].as_u64().unwrap_or_default();
                let Some((prepared_id, prepared)) = self.prepared.as_ref() else {
                    self.emit(json!({ "type": "publish_failed", "reason": "Create a preview first." }));
                    return;
                };
                if *prepared_id != id || self.publisher_busy {
                    self.emit(json!({ "type": "publish_failed", "reason": "The preview is out of date: please create it again." }));
                    return;
                }
                self.publisher_busy = true;
                let prepared = prepared.clone();
                let layout = self.layout.clone();
                let proxy = self.proxy.clone();
                self.emit(json!({ "type": "publishing" }));
                std::thread::spawn(move || {
                    let log_proxy = proxy.clone();
                    let result = publish::publish(&prepared, &layout, &mut |line| {
                        let _ = log_proxy.send_event(UserEvent::Page(json!({ "type": "publish_log", "line": line })));
                    });
                    let _ = proxy.send_event(UserEvent::Published(result));
                });
            }
            _ => {}
        }
    }

    fn on_prepared(&mut self, id: u64, result: Result<Box<Prepared>, String>) {
        self.publisher_busy = false;
        if id != self.prepare_counter {
            return;
        }
        match result {
            Ok(prepared) => {
                let preview = prepared.preview();
                self.prepared = Some((id, *prepared));
                self.emit(json!({ "type": "preview", "id": id, "preview": preview }));
            }
            Err(reason) => self.emit(json!({ "type": "prepare_failed", "reason": reason })),
        }
    }

    fn send_publisher(&self) {
        let listing = publish::list(&self.publisher);
        let (files, list_error) = match listing {
            Ok(files) => (files, String::new()),
            Err(reason) => (Vec::new(), reason),
        };
        self.emit(json!({
            "type": "publisher",
            "settings": self.publisher,
            "files": files,
            "list_error": list_error,
            "root": self.layout.root.to_string_lossy(),
            "version": env!("CARGO_PKG_VERSION"),
        }));
    }

    fn show(&mut self) {
        if !self.shown {
            self.shown = true;
            self.window.set_visible(true);
            self.window.set_focus();
            let _ = self.webview.set_visible(true);
            let _ = self.webview.focus();
        }
    }

    fn sync_minimized(&mut self) {
        if !self.shown {
            return;
        }
        let minimized = self.window.is_minimized();
        if minimized == self.minimized {
            return;
        }
        self.minimized = minimized;
        let _ = self.webview.set_visible(!minimized);
        self.emit(json!({ "type": "sleep", "on": minimized }));
    }

    fn minimize_when_game_shows(&mut self) {
        let Some((pid, since)) = self.minimize_for else { return };
        if since.elapsed() > Duration::from_secs(180) {
            self.minimize_for = None;
            return;
        }
        if game::has_window(pid) {
            self.minimize_for = None;
            if !self.minimized {
                self.window.set_minimized(true);
                self.sync_minimized();
            }
        }
    }

    fn bring_back(&mut self) {
        if self.minimized {
            self.window.set_minimized(false);
            self.sync_minimized();
            self.window.set_focus();
        }
    }

    fn emit(&self, value: Value) {
        let _ = self.webview.evaluate_script(&format!("window.__pinguu&&window.__pinguu({value})"));
    }
}
