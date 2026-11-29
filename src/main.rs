#![windows_subsystem = "windows"]

mod config;
mod game;
mod settings;

use std::borrow::Cow;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Window, WindowBuilder};
use wry::http::{Request, Response, header::CONTENT_TYPE};
use wry::{WebContext, WebView, WebViewBuilder};

use config::Config;
use game::{GpuProbe, Kind, Session};

const INDEX: &str = include_str!("../ui/index.html");
const STYLE: &str = include_str!("../ui/style.css");
const SCRIPT: &str = include_str!("../ui/app.js");
const ITEMS: &str = include_str!("../ui/items.js");

enum UserEvent {
    Ipc(String),
}

struct App {
    window: Window,
    webview: WebView,
    config: Config,
    session: Option<Session>,
    probe: Option<GpuProbe>,
    gpus: Vec<String>,
    shown: bool,
    born: Instant,
}

fn main() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("VIctory Launcher")
        .with_inner_size(LogicalSize::new(1280.0, 780.0))
        .with_resizable(false)
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_visible(false)
        .build(&event_loop)
        .expect("window");
    round_corners(&window);

    let mut context = WebContext::new(config::data_dir());
    let webview = build_webview(&mut context, &window, proxy);

    let mut app = App {
        window,
        webview,
        config: Config::load(),
        session: None,
        probe: GpuProbe::start(),
        gpus: Vec::new(),
        shown: false,
        born: Instant::now(),
    };

    event_loop.run(move |event, _, control_flow| {
        let _ = &context;
        match event {
            Event::UserEvent(UserEvent::Ipc(body)) => {
                if app.handle(&body) {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                *control_flow = ControlFlow::Exit;
                return;
            }
            _ => {}
        }
        app.tick();
        *control_flow = app.next_wake();
    });
}

fn build_webview(context: &mut WebContext, window: &Window, proxy: EventLoopProxy<UserEvent>) -> WebView {
    WebViewBuilder::new_with_web_context(context)
        .with_background_color((10, 9, 16, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_custom_protocol("app".into(), |_, request| serve(request))
        .with_ipc_handler(move |request: Request<String>| {
            let _ = proxy.send_event(UserEvent::Ipc(request.into_body()));
        })
        .with_url("app://localhost/")
        .build(window)
        .expect("webview")
}

fn serve(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let (body, kind) = match request.uri().path() {
        "/style.css" => (STYLE, "text/css"),
        "/app.js" => (SCRIPT, "text/javascript"),
        "/items.js" => (ITEMS, "text/javascript"),
        _ => (INDEX, "text/html"),
    };
    Response::builder()
        .header(CONTENT_TYPE, kind)
        .body(Cow::Borrowed(body.as_bytes()))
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
    fn handle(&mut self, body: &str) -> bool {
        let Ok(message) = serde_json::from_str::<Value>(body) else { return false };
        let text = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
        match message["cmd"].as_str().unwrap_or_default() {
            "ready" | "rescan" => self.send_state(),
            "shown" => self.show(),
            "drag" => {
                let _ = self.window.drag_window();
            }
            "minimize" => self.window.set_minimized(true),
            "close" => return true,
            "log" => config::log(&text("text")),
            "pick_dir" => {
                let mut dialog = rfd::FileDialog::new().set_title("Choose the game folder").set_parent(&self.window);
                if !self.config.game_dir.is_empty() {
                    dialog = dialog.set_directory(&self.config.game_dir);
                }
                if let Some(dir) = dialog.pick_folder() {
                    self.emit(json!({ "type": "picked", "path": dir.to_string_lossy() }));
                }
            }
            "set_dir" => {
                let path = text("path").trim().to_string();
                let scan = game::scan(&path, &self.config.build);
                if scan.ok {
                    self.config.game_dir = path;
                    self.config.save();
                    self.send_state();
                } else {
                    self.emit(json!({ "type": "dir_invalid", "reason": scan.problem }));
                }
            }
            "save_launcher" => {
                if let Ok(next) = serde_json::from_value::<Config>(message["config"].clone()) {
                    let rescan = next.build != self.config.build;
                    self.config = next;
                    self.config.save();
                    if rescan {
                        self.send_state();
                    }
                }
            }
            "set_setting" => {
                let key = text("key");
                match settings::set(&key, &text("value")) {
                    Ok(()) => self.emit(json!({ "type": "saved", "key": key })),
                    Err(reason) => self.emit(json!({ "type": "save_failed", "reason": reason })),
                }
            }
            "reset_settings" => {
                match settings::reset() {
                    Ok(()) => self.emit(json!({ "type": "reset_done" })),
                    Err(reason) => self.emit(json!({ "type": "save_failed", "reason": reason })),
                }
                self.send_state();
            }
            "open_dir" => {
                if !self.config.game_dir.is_empty() {
                    game::open(Path::new(&self.config.game_dir));
                }
            }
            "open_home" => {
                if let Some(home) = settings::home() {
                    let _ = std::fs::create_dir_all(&home);
                    game::open(&home);
                }
            }
            "open_settings_file" => {
                if let Some(path) = settings::path().filter(|p| p.is_file()) {
                    game::edit(&path);
                }
            }
            "open_bindings" => {
                if let Some(path) = settings::home().map(|h| h.join("bindings.ini")) {
                    if path.is_file() {
                        game::edit(&path);
                    } else {
                        self.emit(json!({ "type": "notice", "title": "No key bindings yet", "text": "Turn on Mouse and keyboard and start the game once: it writes bindings.ini." }));
                    }
                }
            }
            "open_log" => {
                if let Some(path) = game::run_log().filter(|p| p.is_file()) {
                    game::edit(&path);
                }
            }
            "launch" => self.launch(Kind::Play),
            "preload" => self.launch(Kind::Preload),
            "clear_shaders" => self.launch(Kind::Clear),
            "stop" => {
                if let Some(session) = self.session.as_mut() {
                    session.kill();
                }
            }
            _ => {}
        }
        false
    }

    fn launch(&mut self, kind: Kind) {
        if self.session.is_some() {
            return;
        }
        let scan = game::scan(&self.config.game_dir, &self.config.build);
        if !scan.ok {
            self.emit(json!({ "type": "launch_failed", "kind": kind, "reason": scan.problem }));
            return;
        }
        if game::already_running(&self.config.build) {
            self.emit(json!({
                "type": "launch_failed",
                "kind": kind,
                "reason": format!("{} is already running. Close its window first.", self.config.build)
            }));
            return;
        }
        match Session::start(kind, &self.config) {
            Ok(session) => {
                self.emit(json!({ "type": "launched", "kind": kind, "pid": session.pid() }));
                self.session = Some(session);
            }
            Err(reason) => self.emit(json!({ "type": "launch_failed", "kind": kind, "reason": reason })),
        }
    }

    fn tick(&mut self) {
        if !self.shown && self.born.elapsed() > Duration::from_millis(2500) {
            self.show();
        }
        if let Some(probe) = self.probe.as_mut()
            && let Some(gpus) = probe.done()
        {
            self.probe = None;
            self.gpus = gpus;
            self.emit(json!({ "type": "gpus", "list": self.gpus }));
        }
        let Some(session) = self.session.as_mut() else { return };
        let lines = session.tail.as_mut().map(|t| t.lines()).unwrap_or_default();
        let finished = session.finished();
        let (kind, seconds) = (session.kind, session.uptime().as_secs());
        let lines = if finished.is_some() {
            let mut all = lines;
            all.extend(session.tail.as_mut().map(|t| t.lines()).unwrap_or_default());
            all
        } else {
            lines
        };
        if !lines.is_empty() {
            self.emit(json!({ "type": "lines", "kind": kind, "lines": lines }));
        }
        if let Some(code) = finished {
            self.session = None;
            self.emit(json!({ "type": "exited", "kind": kind, "code": code, "seconds": seconds }));
            if kind == Kind::Clear {
                self.send_state();
            }
        }
    }

    fn next_wake(&self) -> ControlFlow {
        if self.session.is_some() || self.probe.is_some() || !self.shown {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(250))
        } else {
            ControlFlow::Wait
        }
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

    fn send_state(&mut self) {
        let scan = game::scan(&self.config.game_dir, &self.config.build);
        let running = self
            .session
            .as_ref()
            .map(|s| json!({ "kind": s.kind, "pid": s.pid(), "seconds": s.uptime().as_secs() }));
        self.emit(json!({
            "type": "state",
            "config": self.config,
            "settings": settings::read(),
            "settings_path": settings::path().map(|p| p.to_string_lossy().into_owned()),
            "scan": scan,
            "gpus": self.gpus,
            "running": running,
            "version": env!("CARGO_PKG_VERSION"),
        }));
    }

    fn emit(&self, value: Value) {
        let _ = self.webview.evaluate_script(&format!("window.__victory&&window.__victory({value})"));
    }
}
