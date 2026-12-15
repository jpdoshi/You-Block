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

/// Covers both the old (`ytd-reel-shelf-renderer`) and the newer view-model markup,
/// on home, search, watch-page sidebar, channel pages and the nav menus.
const SHORTS_SELECTORS: &[&str] = &[
    "ytd-reel-shelf-renderer",
    "ytd-rich-shelf-renderer[is-shorts]",
    "ytd-rich-section-renderer:has(ytd-reel-shelf-renderer)",
    "ytd-rich-section-renderer:has(a[href^=\"/shorts/\"])",
    "ytd-item-section-renderer:has(grid-shelf-view-model a[href^=\"/shorts/\"])",
    "grid-shelf-view-model:has(a[href^=\"/shorts/\"])",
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
        let res = engine.url_cosmetic_resources("https://www.youtube.com/");
        // One rule per selector, so one unsupported selector can't void the rest.
        for selector in res.hide_selectors {
            css.push_str(&format!("{selector}{{display:none!important}}\n"));
        }
        scripts = res.injected_script;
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
