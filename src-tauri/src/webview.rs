//! WebView2 hooks: request blocking and document-start script injection.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use tauri::{Manager, Webview};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::System::Com::CoTaskMemFree,
    core::{HSTRING, Interface, PCWSTR, PWSTR},
};

use crate::{AppState, blocker};

const HOME: &str = "https://www.youtube.com/";

/// Id of the currently registered page script, so it can be replaced.
static SCRIPT_ID: Mutex<Option<HSTRING>> = Mutex::new(None);

unsafe fn take_string(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut ptr = PWSTR::null();
    if f(&mut ptr).is_err() || ptr.is_null() {
        return String::new();
    }
    let s = unsafe { ptr.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(ptr.0 as _)) };
    s
}

/// Replaces the page script, then loads YouTube (first run) or reloads.
unsafe fn set_script(core: ICoreWebView2, script: String, first: bool) -> windows::core::Result<()> {
    if let Some(id) = SCRIPT_ID.lock().unwrap().take() {
        unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&id)? };
    }
    let target = core.clone();
    let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
        move |result, id| {
            result?;
            *SCRIPT_ID.lock().unwrap() = Some(HSTRING::from(id));
            unsafe {
                if first {
                    target.Navigate(&HSTRING::from(HOME))
                } else {
                    target.Reload()
                }
            }
        },
    ));
    unsafe { core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &done) }
}

unsafe fn block_requests(
    core: &ICoreWebView2,
    env: ICoreWebView2Environment,
    app: tauri::AppHandle,
) -> windows::core::Result<()> {
    let all = HSTRING::from("*");
    unsafe {
        // The newer filter also covers requests made by YouTube's service worker.
        match core.cast::<ICoreWebView2_22>() {
            Ok(core) => core.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &all,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => core.AddWebResourceRequestedFilter(&all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
        }
    }

    let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
        let (Some(sender), Some(args)) = (sender, args) else {
            return Ok(());
        };
        let state = app.state::<AppState>();
        if !state.settings.read().unwrap().adblock {
            return Ok(());
        }
        unsafe {
            let request = args.Request()?;
            let url = take_string(|p| request.Uri(p));
            let method = take_string(|p| request.Method(p)).to_ascii_lowercase();
            let source = take_string(|p| sender.Source(p));
            let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
            args.ResourceContext(&mut context)?;
            let kind = match context {
                // Never block top-level navigation.
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT if url == source => return Ok(()),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "sub_frame",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
                | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
                _ => "other",
            };
            if blocker::should_block(&state.engine.read().unwrap(), &url, &source, kind, &method) {
                state.blocked_page.fetch_add(1, Ordering::Relaxed);
                state.blocked_total.fetch_add(1, Ordering::Relaxed);
                let response = env.CreateWebResourceResponse(
                    None,
                    403,
                    &HSTRING::from("Blocked"),
                    PCWSTR::null(),
                )?;
                args.SetResponse(&response)?;
            }
        }
        Ok(())
    }));
    let mut token = 0;
    unsafe { core.add_WebResourceRequested(&handler, &mut token) }
}

/// Copies the address and back/forward availability into the shared state.
unsafe fn sync_nav(core: &ICoreWebView2, app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let url = unsafe { take_string(|p| core.Source(p)) };
    let (mut back, mut forward) = (windows::core::BOOL::default(), windows::core::BOOL::default());
    unsafe {
        let _ = core.CanGoBack(&mut back);
        let _ = core.CanGoForward(&mut forward);
    }
    let mut nav = state.nav.lock().unwrap();
    nav.url = url;
    nav.can_back = back.as_bool();
    nav.can_forward = forward.as_bool();
}

/// Keeps the toolbar's address and buttons current, and resets the per-page blocked count.
unsafe fn track_navigation(core: &ICoreWebView2, app: tauri::AppHandle) -> windows::core::Result<()> {
    let mut token = 0;
    unsafe {
        let a = app.clone();
        let handler = SourceChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(core) = sender {
                sync_nav(&core, &a);
            }
            Ok(())
        }));
        core.add_SourceChanged(&handler, &mut token)?;

        let a = app.clone();
        let handler = HistoryChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(core) = sender {
                sync_nav(&core, &a);
            }
            Ok(())
        }));
        core.add_HistoryChanged(&handler, &mut token)?;

        let handler = NavigationStartingEventHandler::create(Box::new(move |_, _| {
            app.state::<AppState>().blocked_page.store(0, Ordering::Relaxed);
            Ok(())
        }));
        core.add_NavigationStarting(&handler, &mut token)?;
    }
    Ok(())
}

pub fn attach(webview: &Webview, script: String) -> tauri::Result<()> {
    let app = webview.app_handle().clone();
    webview.with_webview(move |webview| unsafe {
        let result = webview.controller().CoreWebView2().and_then(|core| {
            block_requests(&core, webview.environment(), app.clone())?;
            track_navigation(&core, app)?;
            set_script(core, script, true)
        });
        if let Err(e) = result {
            eprintln!("failed to set up webview: {e}");
        }
    })
}

/// Hides the toolbar and fullscreens the window when the YouTube webview enters HTML5 fullscreen.
pub fn bind_fullscreen(
    window: &tauri::Window,
    toolbar: &Webview,
    youtube: &Webview,
    fullscreen: Arc<AtomicBool>,
) -> tauri::Result<()> {
    let window = window.clone();
    let toolbar = toolbar.clone();
    let y_webview = youtube.clone();
    let was_window_fs = Arc::new(AtomicBool::new(false));

    youtube.with_webview(move |webview| unsafe {
        let Ok(core) = webview.controller().CoreWebView2() else {
            return;
        };
        let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(
            move |sender, _| {
                let Some(core) = sender else {
                    return Ok(());
                };
                let mut is_fs = windows::core::BOOL::default();
                core.ContainsFullScreenElement(&mut is_fs)?;
                let is_fs = is_fs.as_bool();
                if fullscreen.swap(is_fs, Ordering::Relaxed) == is_fs {
                    return Ok(());
                }
                if is_fs {
                    let already_fs = window.is_fullscreen().unwrap_or(false);
                    was_window_fs.store(already_fs, Ordering::Relaxed);
                    if !already_fs {
                        let _ = window.set_fullscreen(true);
                    }
                } else if !was_window_fs.load(Ordering::Relaxed) {
                    let _ = window.set_fullscreen(false);
                }
                crate::layout(&window, &toolbar, &y_webview, is_fs);
                Ok(())
            },
        ));
        let mut token = 0;
        if let Err(e) = core.add_ContainsFullScreenElementChanged(&handler, &mut token) {
            eprintln!("failed to hook fullscreen handler: {e}");
        }
    })
}

pub fn go_back(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|w| unsafe {
        if let Ok(core) = w.controller().CoreWebView2() {
            let _ = core.GoBack();
        }
    })
}

pub fn go_forward(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|w| unsafe {
        if let Ok(core) = w.controller().CoreWebView2() {
            let _ = core.GoForward();
        }
    })
}

pub fn reload(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|w| unsafe {
        if let Ok(core) = w.controller().CoreWebView2() {
            let _ = core.Reload();
        }
    })
}

pub fn navigate(webview: &Webview, url: String) -> tauri::Result<()> {
    webview.with_webview(move |w| unsafe {
        if let Ok(core) = w.controller().CoreWebView2() {
            let _ = core.Navigate(&HSTRING::from(url));
        }
    })
}

pub fn update_script(webview: &Webview, script: String) -> tauri::Result<()> {
    webview.with_webview(move |webview| unsafe {
        let result = webview
            .controller()
            .CoreWebView2()
            .and_then(|core| set_script(core, script, false));
        if let Err(e) = result {
            eprintln!("failed to update page script: {e}");
        }
    })
}
