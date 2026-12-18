//! Android WebView JNI bridge: request blocking, script injection, navigation helpers, and settings.
use std::sync::{
    Mutex, OnceLock,
    atomic::Ordering,
};

use jni::{
    JNIEnv,
    objects::{JClass, JString},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jlong, jstring},
};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::{AppState, blocker, resolve_input, settings::Settings};

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static PAGE_SCRIPT: Mutex<String> = Mutex::new(String::new());

pub fn init(app: AppHandle, initial_script: String) {
    *PAGE_SCRIPT.lock().unwrap() = initial_script;
    let _ = APP_HANDLE.set(app);
}

#[derive(Serialize)]
struct ApplyResult {
    ok: bool,
    warnings: Vec<String>,
    script: String,
    error: Option<String>,
}

fn jstring_to_string(env: &mut JNIEnv, s: &JString) -> String {
    if s.is_null() {
        return String::new();
    }
    env.get_string(s)
        .map(|js| js.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn string_to_jstring(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s)
        .map(|js| js.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_isReady(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    if APP_HANDLE.get().is_some() {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_shouldBlock(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
    source: JString,
    kind: JString,
    method: JString,
) -> jboolean {
    let Some(app) = APP_HANDLE.get() else {
        return JNI_FALSE;
    };
    let state = app.state::<AppState>();
    if !state.settings.read().unwrap().adblock {
        return JNI_FALSE;
    }

    let url = jstring_to_string(&mut env, &url);
    let source = jstring_to_string(&mut env, &source);
    let kind = jstring_to_string(&mut env, &kind);
    let method = jstring_to_string(&mut env, &method);

    if blocker::should_block(&state.engine.read().unwrap(), &url, &source, &kind, &method) {
        state.blocked_page.fetch_add(1, Ordering::Relaxed);
        state.blocked_total.fetch_add(1, Ordering::Relaxed);
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_resetPageBlocked(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(app) = APP_HANDLE.get() {
        app.state::<AppState>()
            .blocked_page
            .store(0, Ordering::Relaxed);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_getBlockedCounts(
    _env: JNIEnv,
    _class: JClass,
) -> jlong {
    if let Some(app) = APP_HANDLE.get() {
        let state = app.state::<AppState>();
        let page = state.blocked_page.load(Ordering::Relaxed) as u64;
        let total = state.blocked_total.load(Ordering::Relaxed) as u64;
        ((total << 32) | (page & 0xffff_ffff)) as jlong
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_getPageScript(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let script = PAGE_SCRIPT.lock().unwrap().clone();
    string_to_jstring(&mut env, &script)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_resolveInput(
    mut env: JNIEnv,
    _class: JClass,
    input: JString,
) -> jstring {
    let text = jstring_to_string(&mut env, &input);
    let resolved = resolve_input(&text);
    string_to_jstring(&mut env, &resolved)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_getSettingsJson(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let json = if let Some(app) = APP_HANDLE.get() {
        let settings = app.state::<AppState>().settings.read().unwrap().clone();
        serde_json::to_string(&settings).unwrap_or_else(|_| "{}".to_string())
    } else {
        serde_json::to_string(&Settings::default()).unwrap_or_else(|_| "{}".to_string())
    };
    string_to_jstring(&mut env, &json)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_jpdoshi_youblock_YouBlockNative_applySettingsJson(
    mut env: JNIEnv,
    _class: JClass,
    settings_json: JString,
    refresh: jboolean,
) -> jstring {
    let raw = jstring_to_string(&mut env, &settings_json);
    let refresh = refresh != JNI_FALSE;

    let result = (|| -> Result<ApplyResult, String> {
        let app = APP_HANDLE
            .get()
            .ok_or_else(|| "App state is not initialized yet".to_string())?;
        let settings: Settings =
            serde_json::from_str(&raw).map_err(|e| format!("Invalid settings JSON: {e}"))?;
        let state = app.state::<AppState>();
        settings.save(&state.dir)?;
        let (engine, warnings) = blocker::build_engine(&state.dir, &settings, refresh);
        let script = blocker::page_script(&engine, &settings, &warnings);
        *state.engine.write().unwrap() = engine;
        *state.settings.write().unwrap() = settings;
        let clean_script = blocker::page_script(
            &state.engine.read().unwrap(),
            &state.settings.read().unwrap(),
            &[],
        );
        *PAGE_SCRIPT.lock().unwrap() = clean_script;

        Ok(ApplyResult {
            ok: true,
            warnings,
            script,
            error: None,
        })
    })();

    let payload = match result {
        Ok(res) => res,
        Err(err) => ApplyResult {
            ok: false,
            warnings: Vec::new(),
            script: String::new(),
            error: Some(err),
        },
    };
    let json = serde_json::to_string(&payload).unwrap_or_else(|_| {
        r#"{"ok":false,"warnings":[],"script":"","error":"Serialization error"}"#.to_string()
    });
    string_to_jstring(&mut env, &json)
}
