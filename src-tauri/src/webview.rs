//! WebView2 hooks: request blocking and document-start script injection.
use std::sync::Mutex;

use tauri::{Manager, WebviewWindow};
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

pub fn attach(window: &WebviewWindow, script: String) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    window.with_webview(move |webview| unsafe {
        let result = webview.controller().CoreWebView2().and_then(|core| {
            block_requests(&core, webview.environment(), app)?;
            set_script(core, script, true)
        });
        if let Err(e) = result {
            eprintln!("failed to set up webview: {e}");
        }
    })
}

pub fn update_script(window: &WebviewWindow, script: String) -> tauri::Result<()> {
    window.with_webview(move |webview| unsafe {
        let result = webview
            .controller()
            .CoreWebView2()
            .and_then(|core| set_script(core, script, false));
        if let Err(e) = result {
            eprintln!("failed to update page script: {e}");
        }
    })
}
