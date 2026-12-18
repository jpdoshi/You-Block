use adblock::{
    Engine,
    lists::{FilterSet, ParseOptions},
    request::Request,
    resources::{PermissionMask, Resource},
};
use std::{fs, path::Path, time::Duration};

use crate::settings::Settings;

const LISTS: &[(&str, &str)] = &[
    ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
    ("easyprivacy.txt", "https://easylist.to/easylist/easyprivacy.txt"),
    ("ubo-filters.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt"),
    ("ubo-quick-fixes.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt"),
];
const RESOURCES: (&str, &str) = (
    "resources.json",
    "https://raw.githubusercontent.com/brave/adblock-resources/master/dist/resources.json",
);

/// Covers both desktop (`ytd-*`) and mobile (`ytm-*`) view-model markup,
/// on home, search, watch-page sidebar, channel pages and nav menus.
const SHORTS_SELECTORS: &[&str] = &[
    "ytd-reel-shelf-renderer",
    "ytd-rich-shelf-renderer[is-shorts]",
    "ytd-rich-section-renderer:has(ytd-reel-shelf-renderer)",
    "ytd-rich-section-renderer:has(a[href^=\"/shorts/\"])",
    "ytd-item-section-renderer:has(grid-shelf-view-model a[href^=\"/shorts/\"])",
    "grid-shelf-view-model:has(a[href^=\"/shorts/\"])",
    "ytm-reel-shelf-renderer",
    "ytm-rich-section-renderer:has(a[href^=\"/shorts/\"])",
    "ytm-rich-section-renderer:has(ytm-shorts-lockup-view-model)",
    "ytm-rich-section-renderer:has(ytm-shorts-lockup-view-model-v2)",
    "ytm-rich-item-renderer:has(a[href^=\"/shorts/\"])",
    "ytm-video-with-context-renderer:has(a[href^=\"/shorts/\"])",
    "ytm-compact-video-renderer:has(a[href^=\"/shorts/\"])",
    "ytm-pivot-bar-item-renderer:has(.pivot-shorts)",
    "ytm-shorts-lockup-view-model",
    "ytm-shorts-lockup-view-model-v2",
    "ytd-video-renderer:has(a[href^=\"/shorts/\"])",
    "ytd-grid-video-renderer:has(a[href^=\"/shorts/\"])",
    "ytd-compact-video-renderer:has(a[href^=\"/shorts/\"])",
    "yt-lockup-view-model:has(a[href^=\"/shorts/\"])",
    "ytd-guide-entry-renderer:has(a[title=\"Shorts\"])",
    "ytd-mini-guide-entry-renderer[aria-label=\"Shorts\"]",
    "yt-tab-shape[tab-title=\"Shorts\"]",
];

/// Returns the cached file, downloading it if missing, old, or `refresh` is set.
/// A failed download falls back to the cache.
fn fetch(
    dir: &Path,
    (name, url): (&str, &str),
    refresh: bool,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let path = dir.join(name);
    let cached = fs::read_to_string(&path).ok();
    let stale = fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age > Duration::from_secs(2 * 24 * 60 * 60));
    if !refresh && !stale && cached.is_some() {
        return cached;
    }
    match ureq::get(url).call().and_then(|mut r| r.body_mut().read_to_string()) {
        Ok(text) => {
            let _ = fs::create_dir_all(dir);
            let _ = fs::write(&path, &text);
            Some(text)
        }
        Err(e) => {
            eprintln!("failed to download {url}: {e}");
            warnings.push(if cached.is_some() {
                format!("Could not download {name}; using the saved copy.")
            } else {
                format!("Could not download {name}; it is not applied.")
            });
            cached
        }
    }
}

/// Builds the engine; the second value lists problems worth telling the user about.
pub fn build_engine(dir: &Path, settings: &Settings, refresh: bool) -> (Engine, Vec<String>) {
    let mut warnings = Vec::new();
    let mut set = FilterSet::new(false);
    // Lets uBO's `trusted-*` scriptlets run; only for the lists above, not custom filters.
    let trusted = ParseOptions {
        permissions: PermissionMask::from_bits(1),
        ..Default::default()
    };
    for list in LISTS {
        if let Some(text) = fetch(dir, *list, refresh, &mut warnings) {
            set.add_filter_list(text, trusted);
        }
    }
    set.add_filter_list(settings.custom_filters.clone(), ParseOptions::default());

    let mut engine = Engine::new_with_filter_set(set);
    if let Some(json) = fetch(dir, RESOURCES, refresh, &mut warnings) {
        match serde_json::from_str::<Vec<Resource>>(&json) {
            Ok(resources) => engine.use_resources(resources),
            Err(e) => {
                eprintln!("invalid resources.json: {e}");
                warnings.push("The scriptlet resources file is invalid; some ad scripts are not blocked.".into());
            }
        }
    }
    (engine, warnings)
}

pub fn should_block(engine: &Engine, url: &str, source: &str, kind: &str, method: &str) -> bool {
    let Ok(request) = Request::new(url, source, kind, method) else {
        return false;
    };
    engine.check_network_request(&request).should_block()
}

/// The script run at the start of every document in the YouTube window.
pub fn page_script(engine: &Engine, settings: &Settings, warnings: &[String]) -> String {
    let mut css = String::new();
    let mut scripts = String::new();
    if settings.adblock {
        let mut selectors = std::collections::BTreeSet::new();
        for origin in ["https://www.youtube.com/", "https://m.youtube.com/"] {
            let res = engine.url_cosmetic_resources(origin);
            selectors.extend(res.hide_selectors);
            if scripts.is_empty() {
                scripts = res.injected_script;
            }
        }
        // One rule per selector, so one unsupported selector can't void the rest.
        for selector in selectors {
            css.push_str(&format!("{selector}{{display:none!important}}\n"));
        }
        for mobile_ad in [
            "ytm-promoted-sparkles-web-renderer",
            "ytm-promoted-video-renderer",
            "ytm-ad-slot-renderer",
            "ad-slot-renderer",
            "ytm-companion-slot-renderer",
        ] {
            css.push_str(&format!("{mobile_ad}{{display:none!important}}\n"));
        }
    }
    if settings.hide_shorts {
        // One rule per selector, so one unsupported selector can't void the rest.
        for selector in SHORTS_SELECTORS {
            css.push_str(&format!("{selector}{{display:none!important}}\n"));
        }
    }
    let mut fallback = String::from(include_str!("toast.js"));
    fallback.push('\n');
    for warning in warnings {
        let message = serde_json::to_string(warning).unwrap_or_default();
        fallback.push_str(&format!("toast({message}, 'error', 8000);\n"));
    }
    if settings.adblock {
        fallback.push_str(include_str!("youtube.js"));
    }
    if settings.return_dislike {
        fallback.push('\n');
        fallback.push_str(include_str!("ryd.js"));
    }
    if settings.dearrow {
        fallback.push_str("\n");
        fallback.push_str(include_str!("dearrow.js"));
    }
    if settings.sponsorblock {
        fallback.push_str("\n(() => {\n");
        fallback.push_str(include_str!("sponsorblock.js"));
        fallback.push_str("\n})();");
    }
    #[cfg(target_os = "android")]
    {
        if settings.background_play {
            fallback.push_str(
                "\n(() => {\n\
                 try {\n\
                   Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });\n\
                   Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'visible' });\n\
                   const stopVis = (e) => e.stopImmediatePropagation();\n\
                   document.addEventListener('visibilitychange', stopVis, true);\n\
                   window.addEventListener('visibilitychange', stopVis, true);\n\
                   document.addEventListener('webkitvisibilitychange', stopVis, true);\n\
                   window.addEventListener('pagehide', stopVis, true);\n\
                 } catch (e) {}\n\
                 })();",
            );
        }
        fallback.push('\n');
        fallback.push_str(include_str!("android_player.js"));
    }
    format!(
        "(() => {{\nif (!/(^|\\.)youtube\\.com$/.test(location.hostname)) return;\n\
         const style = document.createElement('style');\n\
         style.textContent = {css};\n\
         const attach = () => document.documentElement ? document.documentElement.append(style) : setTimeout(attach);\n\
         attach();\n\
         try {{\n{scripts}\n}} catch (e) {{ console.error(e); }}\n\
         {fallback}\n}})();",
        css = serde_json::to_string(&css).unwrap_or_default(),
    )
}
