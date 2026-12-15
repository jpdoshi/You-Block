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

/// Returns the cached file, downloading it if missing, old, or `refresh` is set.
/// A failed download falls back to the cache.
fn fetch(dir: &Path, (name, url): (&str, &str), refresh: bool) -> Option<String> {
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
            cached
        }
    }
}

pub fn build_engine(dir: &Path, settings: &Settings, refresh: bool) -> Engine {
    let mut set = FilterSet::new(false);
    // Lets uBO's `trusted-*` scriptlets run; only for the lists above, not custom filters.
    let trusted = ParseOptions {
        permissions: PermissionMask::from_bits(1),
        ..Default::default()
    };
    for list in LISTS {
        if let Some(text) = fetch(dir, *list, refresh) {
            set.add_filter_list(text, trusted);
        }
    }
    set.add_filter_list(settings.custom_filters.clone(), ParseOptions::default());

    let mut engine = Engine::new_with_filter_set(set);
    if let Some(json) = fetch(dir, RESOURCES, refresh) {
        match serde_json::from_str::<Vec<Resource>>(&json) {
            Ok(resources) => engine.use_resources(resources),
            Err(e) => eprintln!("invalid resources.json: {e}"),
        }
    }
    engine
}

pub fn should_block(engine: &Engine, url: &str, source: &str, kind: &str, method: &str) -> bool {
    let Ok(request) = Request::new(url, source, kind, method) else {
        return false;
    };
    engine.check_network_request(&request).should_block()
}

/// The script run at the start of every document in the YouTube window.
pub fn page_script(engine: &Engine, settings: &Settings) -> String {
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
        css.push_str("ytd-reel-shelf-renderer,ytd-rich-shelf-renderer[is-shorts],ytd-guide-entry-renderer:has(a[title=\"Shorts\"]),ytd-mini-guide-entry-renderer[aria-label=\"Shorts\"]{display:none!important}\n");
    }
    let fallback = if settings.adblock { include_str!("youtube.js") } else { "" };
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
