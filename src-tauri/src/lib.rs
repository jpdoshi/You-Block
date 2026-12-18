mod blocker;
mod settings;
#[cfg(windows)]
mod webview;
#[cfg(target_os = "linux")]
#[path = "webview_linux.rs"]
mod webview;
#[cfg(target_os = "android")]
#[path = "webview_android.rs"]
mod webview;

use std::{
    path::PathBuf,
    sync::{
        Mutex, RwLock,
        atomic::{AtomicU32, Ordering},
    },
};

use adblock::Engine;
use serde::Serialize;
use settings::Settings;
use tauri::{AppHandle, Manager, State, Url, Webview, WebviewUrl, WebviewWindowBuilder};
#[cfg(not(target_os = "android"))]
use tauri::{PhysicalPosition, PhysicalSize, webview::WebviewBuilder, window::WindowBuilder};
#[cfg(not(any(target_os = "linux", target_os = "android")))]
use tauri::{Position, Rect, Size, Window, WindowEvent};

/// Height of the toolbar strip above YouTube, in logical pixels.
#[cfg(not(target_os = "android"))]
const TOOLBAR_HEIGHT: f64 = 44.0;
#[cfg(target_os = "android")]
const HOME: &str = "https://m.youtube.com/";
#[cfg(not(target_os = "android"))]
const HOME: &str = "https://www.youtube.com/";

#[derive(Default)]
struct Nav {
    url: String,
    can_back: bool,
    can_forward: bool,
}

struct AppState {
    dir: PathBuf,
    settings: RwLock<Settings>,
    engine: RwLock<Engine>,
    nav: Mutex<Nav>,
    blocked_page: AtomicU32,
    blocked_total: AtomicU32,
}

#[derive(Serialize)]
struct NavInfo {
    url: String,
    can_back: bool,
    can_forward: bool,
    blocked_page: u32,
    blocked_total: u32,
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Settings {
    state.settings.read().unwrap().clone()
}

/// Saves settings, rebuilds the engine (re-downloading lists if `refresh`) and reloads YouTube.
/// Returns warnings, such as filter lists that could not be downloaded.
#[tauri::command(async)]
fn apply_settings(app: AppHandle, settings: Settings, refresh: bool) -> Result<Vec<String>, String> {
    let state = app.state::<AppState>();
    settings.save(&state.dir)?;
    let (engine, warnings) = blocker::build_engine(&state.dir, &settings, refresh);
    let script = blocker::page_script(&engine, &settings, &warnings);
    *state.engine.write().unwrap() = engine;
    *state.settings.write().unwrap() = settings;

    #[cfg(any(windows, target_os = "linux"))]
    if let Some(view) = app.get_webview("youtube") {
        webview::update_script(&view, script).map_err(|e| e.to_string())?;
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = script;
    Ok(warnings)
}

/// Called by the toolbar a few times a second.
#[tauri::command]
fn nav_state(state: State<AppState>) -> NavInfo {
    let page = state.blocked_page.load(Ordering::Relaxed);
    let total = state.blocked_total.load(Ordering::Relaxed);
    let nav = state.nav.lock().unwrap();
    NavInfo {
        url: nav.url.clone(),
        can_back: nav.can_back,
        can_forward: nav.can_forward,
        blocked_page: page,
        blocked_total: total,
    }
}

fn youtube(app: &AppHandle) -> Result<Webview, String> {
    app.get_webview("youtube").ok_or_else(|| "the YouTube view is not open".to_string())
}

#[tauri::command]
fn nav_back(app: AppHandle) -> Result<(), String> {
    let view = youtube(&app)?;
    #[cfg(any(windows, target_os = "linux"))]
    return webview::go_back(&view).map_err(|e| e.to_string());
    #[cfg(not(any(windows, target_os = "linux")))]
    view.eval("history.back()").map_err(|e| e.to_string())
}

#[tauri::command]
fn nav_forward(app: AppHandle) -> Result<(), String> {
    let view = youtube(&app)?;
    #[cfg(any(windows, target_os = "linux"))]
    return webview::go_forward(&view).map_err(|e| e.to_string());
    #[cfg(not(any(windows, target_os = "linux")))]
    view.eval("history.forward()").map_err(|e| e.to_string())
}

#[tauri::command]
fn nav_reload(app: AppHandle) -> Result<(), String> {
    let view = youtube(&app)?;
    #[cfg(any(windows, target_os = "linux"))]
    return webview::reload(&view).map_err(|e| e.to_string());
    #[cfg(not(any(windows, target_os = "linux")))]
    view.eval("location.reload()").map_err(|e| e.to_string())
}

/// Turns what was typed into a YouTube address: YouTube links are opened as they are,
/// youtu.be links are expanded, and anything else becomes a YouTube search.
pub(crate) fn resolve_input(input: &str) -> String {
    let text = input.trim();
    let base_host = if cfg!(target_os = "android") {
        "m.youtube.com"
    } else {
        "www.youtube.com"
    };
    let candidate = if text.contains("://") {
        text.to_string()
    } else if !text.contains(' ') && text.contains('.') {
        format!("https://{text}")
    } else {
        String::new()
    };
    if let Ok(url) = Url::parse(&candidate)
        && matches!(url.scheme(), "http" | "https")
        && let Some(host) = url.host_str()
    {
        let host = host.trim_start_matches("www.");
        if host == "youtube.com" || host.ends_with(".youtube.com") {
            let mut url = url.clone();
            let _ = url.set_scheme("https");
            return url.to_string();
        }
        if host == "youtu.be" {
            let id = url.path().trim_matches('/');
            if !id.is_empty() {
                return format!("https://{base_host}/watch?v={id}");
            }
        }
    }
    Url::parse_with_params(&format!("https://{base_host}/results"), [("search_query", text)])
        .map(|u| u.to_string())
        .unwrap_or_else(|_| HOME.to_string())
}

#[tauri::command]
fn nav_go(app: AppHandle, input: String) -> Result<(), String> {
    let view = youtube(&app)?;
    let url = resolve_input(&input);
    #[cfg(any(windows, target_os = "linux"))]
    return webview::navigate(&view, url).map_err(|e| e.to_string());
    #[cfg(not(any(windows, target_os = "linux")))]
    view.navigate(url.parse().map_err(|e: url::ParseError| e.to_string())?)
        .map_err(|e| e.to_string())
}

/// Opens the settings window, or focuses it if it is already open.
/// Async so the window is created off the main thread, which would deadlock on Windows.
#[tauri::command(async)]
fn open_settings(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("settings") {
        return window.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(&app, "settings", WebviewUrl::App("index.html".into()))
        .title("Settings")
        .inner_size(520.0, 520.0)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Places the toolbar across the top of the window and YouTube below it, or fills the window in fullscreen.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) fn layout(window: &Window, toolbar: &Webview, youtube: &Webview, fullscreen: bool) {
    let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) else {
        return;
    };
    if fullscreen {
        let _ = toolbar.hide();
        let _ = youtube.set_bounds(Rect {
            position: Position::Physical(PhysicalPosition::new(0, 0)),
            size: Size::Physical(PhysicalSize::new(size.width, size.height)),
        });
        return;
    }
    let _ = toolbar.show();
    let bar = ((TOOLBAR_HEIGHT * scale).round() as u32).min(size.height);
    let _ = toolbar.set_bounds(Rect {
        position: Position::Physical(PhysicalPosition::new(0, 0)),
        size: Size::Physical(PhysicalSize::new(size.width, bar)),
    });
    let _ = youtube.set_bounds(Rect {
        position: Position::Physical(PhysicalPosition::new(0, bar as i32)),
        size: Size::Physical(PhysicalSize::new(size.width, size.height - bar)),
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_settings,
            apply_settings,
            nav_state,
            nav_back,
            nav_forward,
            nav_reload,
            nav_go,
            open_settings
        ])
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let settings = Settings::load(&dir);
            let (engine, warnings) = blocker::build_engine(&dir, &settings, false);
            let script = blocker::page_script(&engine, &settings, &warnings);

            #[cfg(target_os = "linux")]
            let data_dir = dir.clone();
            app.manage(AppState {
                dir,
                settings: RwLock::new(settings),
                engine: RwLock::new(engine),
                nav: Mutex::new(Nav::default()),
                blocked_page: AtomicU32::new(0),
                blocked_total: AtomicU32::new(0),
            });

            #[cfg(target_os = "android")]
            {
                webview::init(app.handle().clone(), script);
                WebviewWindowBuilder::new(app, "main", WebviewUrl::External("about:blank".parse()?))
                    .build()?;
                return Ok(());
            }

            #[cfg(not(target_os = "android"))]
            {
                let window = WindowBuilder::new(app, "main")
                    .title("you-block")
                    .inner_size(1200.0, 800.0)
                    .build()?;

                let (init_size, init_bar) = if cfg!(target_os = "linux") {
                    (PhysicalSize::new(1, 1), 1)
                } else {
                    let size = window.inner_size()?;
                    let bar = (TOOLBAR_HEIGHT * window.scale_factor()?).round() as u32;
                    (size, bar)
                };
                let toolbar = window.add_child(
                    WebviewBuilder::new("toolbar", WebviewUrl::App("toolbar.html".into())),
                    PhysicalPosition::new(0, 0),
                    PhysicalSize::new(init_size.width, init_bar),
                )?;
                // Start blank on platforms with native hooks so the blocker is in place before YouTube loads.
                let url = if cfg!(any(windows, target_os = "linux")) {
                    "about:blank"
                } else {
                    HOME
                };
                #[allow(unused_mut)]
                let mut youtube_builder = WebviewBuilder::new("youtube", WebviewUrl::External(url.parse()?));
                #[cfg(target_os = "linux")]
                {
                    let ext_dir = webview::prepare_extension(app.handle(), &data_dir)?;
                    youtube_builder = youtube_builder
                        .data_directory(data_dir.join("youtube"))
                        .extensions_path(ext_dir);
                }
                let youtube = window.add_child(
                    youtube_builder,
                    PhysicalPosition::new(0, init_bar as i32),
                    PhysicalSize::new(init_size.width, init_size.height.saturating_sub(init_bar)),
                )?;

                #[cfg(target_os = "linux")]
                webview::bind_layout(&toolbar, &youtube)?;
                #[cfg(not(target_os = "linux"))]
                {
                    let fullscreen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    #[cfg(windows)]
                    webview::bind_fullscreen(&window, &toolbar, &youtube, fullscreen.clone())?;
                    let (w, t, y, fs) = (window.clone(), toolbar, youtube.clone(), fullscreen);
                    window.on_window_event(move |event| {
                        if let WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } = event {
                            layout(&w, &t, &y, fs.load(std::sync::atomic::Ordering::Relaxed));
                        }
                    });
                }

                #[cfg(any(windows, target_os = "linux"))]
                webview::attach(&youtube, script)?;
                #[cfg(not(any(windows, target_os = "linux")))]
                let _ = (youtube, script);
                Ok(())
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");

    #[cfg(target_os = "linux")]
    webview::cleanup();
}
