mod blocker;
mod settings;
#[cfg(windows)]
mod webview;

use std::{path::PathBuf, sync::RwLock};

use adblock::Engine;
use settings::Settings;
use tauri::{
    AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder,
    menu::{Menu, MenuItem},
};

struct AppState {
    dir: PathBuf,
    settings: RwLock<Settings>,
    engine: RwLock<Engine>,
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Settings {
    state.settings.read().unwrap().clone()
}

/// Saves settings, rebuilds the engine (re-downloading lists if `refresh`) and reloads YouTube.
#[tauri::command(async)]
fn apply_settings(app: AppHandle, settings: Settings, refresh: bool) -> Result<Vec<String>, String> {
    let state = app.state::<AppState>();
    settings.save(&state.dir)?;
    let (engine, warnings) = blocker::build_engine(&state.dir, &settings, refresh);
    let script = blocker::page_script(&engine, &settings, &warnings);
    *state.engine.write().unwrap() = engine;
    *state.settings.write().unwrap() = settings;

    #[cfg(windows)]
    if let Some(window) = app.get_webview_window("main") {
        webview::update_script(&window, script).map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    let _ = script;
    Ok(warnings)
}

fn open_settings(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("settings") {
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("index.html".into()))
        .title("Settings")
        .inner_size(520.0, 520.0)
        .build()?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![get_settings, apply_settings])
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let settings = Settings::load(&dir);
            let (engine, warnings) = blocker::build_engine(&dir, &settings, false);
            let script = blocker::page_script(&engine, &settings, &warnings);
            app.manage(AppState {
                dir,
                settings: RwLock::new(settings),
                engine: RwLock::new(engine),
            });

            let item = MenuItem::with_id(app, "settings", "Settings", true, Some("CmdOrCtrl+,"))?;
            // Windows: start blank so the blocker is in place before YouTube loads.
            let url = if cfg!(windows) { "about:blank" } else { "https://www.youtube.com/" };
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.parse()?))
                .title("you-block")
                .inner_size(1200.0, 800.0)
                .menu(Menu::with_items(app, &[&item])?)
                .on_menu_event(|window, event| {
                    if event.id() == "settings" {
                        let app = window.app_handle().clone();
                        // Creating a window inside an event handler deadlocks on Windows.
                        std::thread::spawn(move || {
                            if let Err(e) = open_settings(&app) {
                                eprintln!("failed to open settings: {e}");
                            }
                        });
                    }
                })
                .build()?;

            #[cfg(windows)]
            webview::attach(&window, script)?;
            #[cfg(not(windows))]
            let _ = (window, script);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
