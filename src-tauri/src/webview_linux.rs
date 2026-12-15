//! WebKitGTK hooks: request blocking via WebKitWebExtension, document-start script injection,
//! and navigation tracking.
use std::{
    cell::{Cell, RefCell},
    fs,
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{OnceLock, atomic::Ordering},
    thread,
};

use gtk::prelude::{Cast, FixedExt, WidgetExt};
use tauri::{AppHandle, Manager, Webview};
use webkit2gtk::{
    LoadEvent, UserContentInjectedFrames, UserContentManagerExt, UserScript,
    UserScriptInjectionTime, WebViewExt,
};

use crate::{AppState, HOME, TOOLBAR_HEIGHT, blocker};

const EXT_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libyoublock_ext.so"));

static SOCKET_PATH: OnceLock<PathBuf> = OnceLock::new();

thread_local! {
    static PAGE_SCRIPT: RefCell<Option<UserScript>> = const { RefCell::new(None) };
}

fn runtime_socket_path() -> PathBuf {
    let name = format!("you-block-{}.sock", std::process::id());
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        let candidate = dir.join(&name);
        if candidate.as_os_str().len() < 100 {
            return candidate;
        }
    }
    std::env::temp_dir().join(name)
}

/// Extracts the compiled WebKitWebExtension and starts the request-blocking socket server.
/// Must be called before creating the `youtube` webview so its WebContext loads the extension.
pub fn prepare_extension(app: &AppHandle, data_dir: &Path) -> tauri::Result<PathBuf> {
    let ext_dir = data_dir.join("web-extensions");
    fs::create_dir_all(&ext_dir)?;

    let ext_path = ext_dir.join("libyoublock_ext.so");
    let up_to_date = fs::read(&ext_path).is_ok_and(|existing| existing == EXT_BYTES);
    if !up_to_date {
        let tmp_path = ext_dir.join("libyoublock_ext.so.tmp");
        fs::write(&tmp_path, EXT_BYTES)?;
        fs::rename(&tmp_path, &ext_path)?;
    }

    let sock_path = runtime_socket_path();
    let _ = fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
    }
    let _ = SOCKET_PATH.set(sock_path.clone());

    let sock_str = sock_path
        .to_str()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "non-UTF-8 socket path"))?;
    fs::write(ext_dir.join("socket-path"), sock_str)?;

    let app = app.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let app = app.clone();
            thread::spawn(move || handle_client(stream, app));
        }
    });

    Ok(ext_dir)
}

/// Removes the runtime Unix socket on shutdown.
pub fn cleanup() {
    if let Some(path) = SOCKET_PATH.get() {
        let _ = fs::remove_file(path);
    }
}

fn read_string(stream: &mut UnixStream, len: usize) -> std::io::Result<String> {
    if len == 0 {
        return Ok(String::new());
    }
    if len > 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "field too large",
        ));
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn handle_client(mut stream: UnixStream, app: AppHandle) {
    let mut header = [0u8; 20];
    while stream.read_exact(&mut header).is_ok() {
        let lens: [usize; 5] = [
            u32::from_ne_bytes(header[0..4].try_into().unwrap()) as usize,
            u32::from_ne_bytes(header[4..8].try_into().unwrap()) as usize,
            u32::from_ne_bytes(header[8..12].try_into().unwrap()) as usize,
            u32::from_ne_bytes(header[12..16].try_into().unwrap()) as usize,
            u32::from_ne_bytes(header[16..20].try_into().unwrap()) as usize,
        ];
        let Ok(url) = read_string(&mut stream, lens[0]) else { break };
        let Ok(source) = read_string(&mut stream, lens[1]) else { break };
        let Ok(dest) = read_string(&mut stream, lens[2]) else { break };
        let Ok(accept) = read_string(&mut stream, lens[3]) else { break };
        let Ok(method) = read_string(&mut stream, lens[4]) else { break };

        let block = evaluate_request(&app, &url, &source, &dest, &accept, &method);
        let reply = [u8::from(block)];
        if stream.write_all(&reply).is_err() {
            break;
        }
    }
}

fn infer_kind(url: &str, source: &str, dest: &str, accept: &str, method: &str) -> Option<&'static str> {
    let dest = dest.trim();
    if !dest.is_empty() {
        return match dest.to_ascii_lowercase().as_str() {
            // Never block top-level navigation.
            "document" => None,
            "iframe" | "frame" => Some("sub_frame"),
            "style" => Some("stylesheet"),
            "image" => Some("image"),
            "audio" | "video" => Some("media"),
            "font" => Some("font"),
            "script" => Some("script"),
            "empty" => Some("xmlhttprequest"),
            "report" => Some("ping"),
            _ => Some("other"),
        };
    }

    let accept_lower = accept.to_ascii_lowercase();
    if accept_lower.contains("text/html") || accept_lower.contains("application/xhtml+xml") {
        if source.is_empty() || source == "about:blank" || url == source {
            return None;
        }
        return Some("sub_frame");
    }
    if accept_lower.starts_with("text/css") {
        return Some("stylesheet");
    }
    if accept_lower.starts_with("image/") {
        return Some("image");
    }
    if accept_lower.starts_with("font/") {
        return Some("font");
    }
    if accept_lower.starts_with("audio/") || accept_lower.starts_with("video/") {
        return Some("media");
    }

    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    if path.ends_with(".js") || path.ends_with(".mjs") {
        return Some("script");
    }
    if path.ends_with(".css") {
        return Some("stylesheet");
    }
    if path.ends_with(".png")
        || path.ends_with(".jpg")
        || path.ends_with(".jpeg")
        || path.ends_with(".webp")
        || path.ends_with(".gif")
        || path.ends_with(".svg")
        || path.ends_with(".ico")
        || path.ends_with(".avif")
    {
        return Some("image");
    }
    if path.ends_with(".woff2") || path.ends_with(".woff") || path.ends_with(".ttf") || path.ends_with(".otf") {
        return Some("font");
    }
    if path.ends_with(".mp4") || path.ends_with(".webm") || path.ends_with(".m3u8") || path.ends_with(".mpd") {
        return Some("media");
    }
    if method.eq_ignore_ascii_case("post") || accept_lower == "*/*" {
        return Some("xmlhttprequest");
    }
    Some("other")
}

fn evaluate_request(
    app: &AppHandle,
    url: &str,
    source: &str,
    dest: &str,
    accept: &str,
    method: &str,
) -> bool {
    let state = app.state::<AppState>();
    if !state.settings.read().unwrap().adblock {
        return false;
    }
    let Some(kind) = infer_kind(url, source, dest, accept, method) else {
        return false;
    };
    let effective_source = if source.is_empty() || source == "about:blank" {
        url
    } else {
        source
    };
    let method_lower = method.to_ascii_lowercase();
    if blocker::should_block(
        &state.engine.read().unwrap(),
        url,
        effective_source,
        kind,
        &method_lower,
    ) {
        state.blocked_page.fetch_add(1, Ordering::Relaxed);
        state.blocked_total.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

fn set_script(wv: &webkit2gtk::WebView, script: String, first: bool) {
    if let Some(manager) = wv.user_content_manager() {
        PAGE_SCRIPT.with(|slot| {
            if let Some(old) = slot.borrow_mut().take() {
                manager.remove_script(&old);
            }
            let new_script = UserScript::new(
                &script,
                UserContentInjectedFrames::AllFrames,
                UserScriptInjectionTime::Start,
                &[],
                &[],
            );
            manager.add_script(&new_script);
            *slot.borrow_mut() = Some(new_script);
        });
    }
    if first {
        wv.load_uri(HOME);
    } else {
        wv.reload();
    }
}

fn sync_nav(wv: &webkit2gtk::WebView, app: &AppHandle) {
    let url = wv.uri().map(|u| u.to_string()).unwrap_or_default();
    if url == "about:blank" {
        return;
    }
    let state = app.state::<AppState>();
    let can_back = wv.can_go_back();
    let can_forward = wv.can_go_forward();
    let mut nav = state.nav.lock().unwrap();
    nav.url = url;
    nav.can_back = can_back;
    nav.can_forward = can_forward;
}

fn track_navigation(wv: &webkit2gtk::WebView, app: AppHandle) {
    let a = app.clone();
    wv.connect_uri_notify(move |wv| {
        sync_nav(wv, &a);
    });

    wv.connect_load_changed(move |wv, event| {
        if matches!(event, LoadEvent::Started) {
            app.state::<AppState>().blocked_page.store(0, Ordering::Relaxed);
        }
        sync_nav(wv, &app);
    });
}

pub fn attach(webview: &Webview, script: String) -> tauri::Result<()> {
    let app = webview.app_handle().clone();
    webview.with_webview(move |webview| {
        let wv = webview.inner();
        track_navigation(&wv, app);
        set_script(&wv, script, true);
    })
}

fn apply_layout(
    fixed: &gtk::Fixed,
    toolbar: &webkit2gtk::WebView,
    youtube: &webkit2gtk::WebView,
    width: i32,
    height: i32,
    fullscreen: bool,
) {
    if width <= 1 || height <= 1 {
        return;
    }
    if fullscreen {
        toolbar.hide();
        youtube.set_size_request(width, height);
        fixed.move_(youtube, 0, 0);
        youtube.size_allocate(&gtk::Allocation::new(0, 0, width, height));
        return;
    }
    toolbar.show();
    let bar = (TOOLBAR_HEIGHT.round() as i32).min(height);
    let body = (height - bar).max(0);
    toolbar.set_size_request(width, bar);
    fixed.move_(toolbar, 0, 0);
    youtube.set_size_request(width, body);
    fixed.move_(youtube, 0, bar);
    // `gtk::Fixed::move_` and `set_size_request` queue a resize that GTK drops if called inside
    // `size_allocate`. Allocate both webviews directly so the new bounds take effect immediately.
    toolbar.size_allocate(&gtk::Allocation::new(0, 0, width, bar));
    youtube.size_allocate(&gtk::Allocation::new(0, bar, width, body));
}

/// Sizes `toolbar` and `youtube` using the GTK container's allocated room rather than
/// `window.inner_size()`, which on Wayland includes client-side window decorations.
pub fn bind_layout(toolbar: &Webview, youtube: &Webview) -> tauri::Result<()> {
    use gtk::glib::object::ObjectExt;

    thread_local! {
        static TOOLBAR_VIEW: RefCell<Option<webkit2gtk::WebView>> = const { RefCell::new(None) };
    }

    toolbar.with_webview(|t| {
        TOOLBAR_VIEW.with(|slot| *slot.borrow_mut() = Some(t.inner()));
    })?;
    youtube.with_webview(|y| {
        let Some(t_view) = TOOLBAR_VIEW.with(|slot| slot.borrow_mut().take()) else {
            return;
        };
        let y_view = y.inner();
        let Some(fixed) = t_view.parent().and_then(|p| p.downcast::<gtk::Fixed>().ok()) else {
            return;
        };
        let fullscreen = Rc::new(Cell::new(false));
        let alloc = fixed.allocation();
        let last = Cell::new((0, 0));
        if alloc.width() > 1 && alloc.height() > 1 {
            last.set((alloc.width(), alloc.height()));
            apply_layout(&fixed, &t_view, &y_view, alloc.width(), alloc.height(), false);
        }

        {
            let (f, t, y, fs) = (
                fixed.clone(),
                t_view.clone(),
                y_view.clone(),
                fullscreen.clone(),
            );
            y_view.connect_enter_fullscreen(move |_| {
                fs.set(true);
                let a = f.allocation();
                apply_layout(&f, &t, &y, a.width(), a.height(), true);
                false
            });
        }
        {
            let (f, t, y, fs) = (
                fixed.clone(),
                t_view.clone(),
                y_view.clone(),
                fullscreen.clone(),
            );
            y_view.connect_leave_fullscreen(move |_| {
                fs.set(false);
                let a = f.allocation();
                apply_layout(&f, &t, &y, a.width(), a.height(), false);
                false
            });
        }

        fixed.connect_size_allocate(move |fixed, alloc| {
            let size = (alloc.width(), alloc.height());
            if size.0 <= 1 || size.1 <= 1 {
                return;
            }
            if last.get() != size {
                last.set(size);
                let (f, t, y, fs) = (
                    fixed.downgrade(),
                    t_view.downgrade(),
                    y_view.downgrade(),
                    fullscreen.clone(),
                );
                gtk::glib::idle_add_local_once(move || {
                    if let (Some(f), Some(t), Some(y)) = (f.upgrade(), t.upgrade(), y.upgrade()) {
                        let a = f.allocation();
                        apply_layout(&f, &t, &y, a.width(), a.height(), fs.get());
                    }
                });
            }
            apply_layout(fixed, &t_view, &y_view, size.0, size.1, fullscreen.get());
        });
    })
}

pub fn go_back(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|w| w.inner().go_back())
}

pub fn go_forward(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|w| w.inner().go_forward())
}

pub fn reload(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|w| w.inner().reload())
}

pub fn navigate(webview: &Webview, url: String) -> tauri::Result<()> {
    webview.with_webview(move |w| w.inner().load_uri(&url))
}

pub fn update_script(webview: &Webview, script: String) -> tauri::Result<()> {
    webview.with_webview(move |webview| {
        let wv = webview.inner();
        set_script(&wv, script, false);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infer_kind_uses_sec_fetch_dest() {
        assert_eq!(infer_kind("https://www.youtube.com/", "about:blank", "document", "", "GET"), None);
        assert_eq!(infer_kind("https://example.com/ad.html", "https://www.youtube.com/", "iframe", "", "GET"), Some("sub_frame"));
        assert_eq!(infer_kind("https://www.youtube.com/s.css", "https://www.youtube.com/", "style", "", "GET"), Some("stylesheet"));
        assert_eq!(infer_kind("https://i.ytimg.com/a.jpg", "https://www.youtube.com/", "image", "", "GET"), Some("image"));
        assert_eq!(infer_kind("https://rr1.googlevideo.com/v", "https://www.youtube.com/", "video", "", "GET"), Some("media"));
        assert_eq!(infer_kind("https://fonts.gstatic.com/f", "https://www.youtube.com/", "font", "", "GET"), Some("font"));
        assert_eq!(infer_kind("https://www.youtube.com/base.js", "https://www.youtube.com/", "script", "", "GET"), Some("script"));
        assert_eq!(infer_kind("https://www.youtube.com/youtubei/v1/player", "https://www.youtube.com/", "empty", "", "POST"), Some("xmlhttprequest"));
        assert_eq!(infer_kind("https://www.youtube.com/api/stats/ads", "https://www.youtube.com/", "report", "", "POST"), Some("ping"));
    }

    #[test]
    fn infer_kind_falls_back_without_sec_fetch_dest() {
        assert_eq!(infer_kind("https://www.youtube.com/", "about:blank", "", "text/html,application/xhtml+xml", "GET"), None);
        assert_eq!(infer_kind("https://ads.example/frame", "https://www.youtube.com/", "", "text/html", "GET"), Some("sub_frame"));
        assert_eq!(infer_kind("https://www.youtube.com/base.js?v=1", "https://www.youtube.com/", "", "*/*", "GET"), Some("script"));
        assert_eq!(infer_kind("https://www.youtube.com/style.css", "https://www.youtube.com/", "", "text/css,*/*;q=0.1", "GET"), Some("stylesheet"));
        assert_eq!(infer_kind("https://www.youtube.com/img.webp", "https://www.youtube.com/", "", "image/webp,*/*", "GET"), Some("image"));
        assert_eq!(infer_kind("https://www.youtube.com/api/log", "https://www.youtube.com/", "", "*/*", "POST"), Some("xmlhttprequest"));
    }

    #[test]
    fn socket_frame_roundtrip_reads_fields() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let fields = [
            "https://doubleclick.net/ad.js",
            "https://www.youtube.com/",
            "script",
            "*/*",
            "GET",
        ];
        for f in fields {
            client.write_all(&(f.len() as u32).to_ne_bytes()).unwrap();
        }
        for f in fields {
            client.write_all(f.as_bytes()).unwrap();
        }
        drop(client);

        let mut header = [0u8; 20];
        server.read_exact(&mut header).unwrap();
        let (chunks, _) = header.as_chunks::<4>();
        let parsed: Vec<String> = chunks
            .iter()
            .map(|c| read_string(&mut server, u32::from_ne_bytes(*c) as usize).unwrap())
            .collect();
        assert_eq!(parsed, fields);
    }
}
