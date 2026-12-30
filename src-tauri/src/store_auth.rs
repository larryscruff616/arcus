//! Real async WebView2 OAuth / cookie capture for store sign-in popups.
//!
//! CRITICAL WINDOWS WEBVIEW2 RULES (NO DEADLOCKS):
//! - Never call `window.cookies_for_url(...)` or `window.close()` synchronously
//!   inside `on_navigation` or `on_page_load`. Always offload to
//!   `tauri::async_runtime::spawn(async move { ... })`.
//! - Each store uses an isolated WebView2 profile directory under
//!   `app_data_dir()/auth_profiles/<store>` so sessions never collide.
//! - Completion is guarded by an `Arc<AtomicBool>` so capture runs at most once.

use crate::credentials;
use crate::db;
use crate::launchers::steam::parse_steam_login_secure;
use crate::models::StoreConnectionSettings;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const GOG_CLIENT_ID: &str = "46899977096215655";
const GOG_CLIENT_SECRET: &str =
    "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const GOG_REDIRECT_URI: &str = "https://embed.gog.com/on_login_success?origin=client";

struct FlagGuard(Arc<AtomicBool>);

impl Drop for FlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

enum PollOutcome {
    Pending,
    Captured,
    Failed(String),
}

#[derive(Clone)]
struct StoreSessionState {
    auth_gen: u64,
    completed: Arc<AtomicBool>,
    in_flight: Arc<AtomicBool>,
    callback_in_flight: Arc<AtomicBool>,
    poller_alive: Arc<AtomicBool>,
    initial_steam_cookie: Arc<Mutex<Option<Option<String>>>>,
    epic_cleared_once: Arc<AtomicBool>,
    ea_navigated_deals: Arc<AtomicBool>,
    ea_saw_signin: Arc<AtomicBool>,
}

impl StoreSessionState {
    fn new(auth_gen: u64) -> Self {
        Self {
            auth_gen,
            completed: Arc::new(AtomicBool::new(false)),
            in_flight: Arc::new(AtomicBool::new(false)),
            callback_in_flight: Arc::new(AtomicBool::new(false)),
            poller_alive: Arc::new(AtomicBool::new(false)),
            initial_steam_cookie: Arc::new(Mutex::new(None)),
            epic_cleared_once: Arc::new(AtomicBool::new(false)),
            ea_navigated_deals: Arc::new(AtomicBool::new(false)),
            ea_saw_signin: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn active_sessions() -> &'static Mutex<HashMap<String, StoreSessionState>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, StoreSessionState>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

const EPIC_BASIC_AUTH: &str =
    "MzRhMDJjZjhmNDQxNGUyOWIxNTkyMTg3NmRhMzZmOWE6ZGFhZmJjY2MzNzc3NDUwMzlkZmZlNTNkOTRmYzc2Y2Y=";
const EPIC_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) EpicGamesLauncher";
const EPIC_LOGIN_URL: &str =
    "https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode";

const EA_JWT_CAPTURE_INIT_SCRIPT: &str = r#"(function() {
  if (window.__arcusEaHooked) return;
  window.__arcusEaHooked = true;
  function isEaApiUrl(u) {
    if (!u) return false;
    var s = String(u);
    return s.indexOf('drop-api.ea.com') !== -1 || s.indexOf('service-aggregation-layer.juno.ea.com') !== -1;
  }
  function sendToken(authHeader) {
    if (window.__arcusEaSent || !authHeader) return;
    var s = String(authHeader).trim();
    if (!/^Bearer\s+/i.test(s)) return;
    var tok = s.replace(/^Bearer\s+/i, '').trim();
    if (!tok) return;
    window.__arcusEaSent = true;
    window.location.replace('https://arcus.local/ea-callback?token=' + encodeURIComponent(tok));
  }
  function readAuthFromHeaders(headers) {
    if (!headers) return null;
    if (typeof Headers !== 'undefined' && headers instanceof Headers) {
      return headers.get('authorization') || headers.get('Authorization');
    }
    if (Array.isArray(headers)) {
      for (var i = 0; i < headers.length; i++) {
        var pair = headers[i];
        if (pair && pair.length >= 2 && String(pair[0]).toLowerCase() === 'authorization') {
          return pair[1];
        }
      }
      return null;
    }
    if (typeof headers === 'object') {
      for (var k in headers) {
        if (Object.prototype.hasOwnProperty.call(headers, k) && k.toLowerCase() === 'authorization') {
          return headers[k];
        }
      }
    }
    return null;
  }
  var origFetch = window.fetch;
  if (typeof origFetch === 'function') {
    window.fetch = function(input, init) {
      try {
        var reqUrl = (typeof Request !== 'undefined' && input instanceof Request) ? input.url : input;
        if (isEaApiUrl(reqUrl)) {
          var auth = readAuthFromHeaders(init && init.headers);
          if (!auth && typeof Request !== 'undefined' && input instanceof Request) {
            auth = readAuthFromHeaders(input.headers);
          }
          sendToken(auth);
        }
      } catch (_) {}
      return origFetch.apply(this, arguments);
    };
  }
  var origOpen = XMLHttpRequest.prototype.open;
  var origSetHeader = XMLHttpRequest.prototype.setRequestHeader;
  XMLHttpRequest.prototype.open = function(method, url) {
    this.__arcusEaUrl = url;
    return origOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
    try {
      if (isEaApiUrl(this.__arcusEaUrl) && String(name).toLowerCase() === 'authorization') {
        sendToken(value);
      }
    } catch (_) {}
    return origSetHeader.apply(this, arguments);
  };
})();"#;

pub fn store_login_url(store: &str) -> Result<&'static str, String> {
    match store.trim().to_ascii_lowercase().as_str() {
        "steam" => Ok("https://steamcommunity.com/login/home/"),
        "gog" => Ok(
            "https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2",
        ),
        "epic" => Ok(EPIC_LOGIN_URL),
        "ea" => Ok("https://myaccount.ea.com/am/ui/account-information"),
        "xbox" => Ok(
            "https://login.live.com/oauth20_authorize.srf?client_id=38cd2fa8-66fd-4760-afb2-405eb65d5b0c&redirect_uri=https%3A%2F%2Flogin.live.com%2Foauth20_desktop.srf&response_type=code&approval_prompt=auto&scope=Xboxlive.signin%20Xboxlive.offline_access",
        ),
        "ubisoft" => Ok(
            "https://connect.ubisoft.com/login?appId=4391c956-8943-48eb-8859-07b0778f47b9&genomeId=1a6f2698-1350-416e-b8e8-29d77fb86437&lang=en-US&nextUrl=https%3A%2F%2Fconnect.ubisoft.com%2Flogged-in.html%3FappId%3D4391c956-8943-48eb-8859-07b0778f47b9%26lang%3Den-US%26genomeId%3D1a6f2698-1350-416e-b8e8-29d77fb86437",
        ),
        other => Err(format!("Unsupported store for login popup: {}", other)),
    }
}

pub fn login_window_label(store: &str) -> String {
    format!("store-login-{}", store.trim().to_ascii_lowercase())
}

fn store_display_name(store: &str) -> &'static str {
    match store {
        "steam" => "Steam",
        "gog" => "GOG",
        "epic" => "Epic Games",
        "ea" => "EA",
        "xbox" => "Xbox",
        "ubisoft" => "Ubisoft Connect",
        _ => "Store",
    }
}

pub fn finalize_store_auth(app: &AppHandle, store: &str, label: &str) {
    let expected_gen = credentials::auth_generation(store);
    finalize_store_auth_checked(app, store, label, expected_gen);
}

fn finalize_store_auth_checked(
    app: &AppHandle,
    store: &str,
    label: &str,
    expected_gen: u64,
) {
    if credentials::auth_generation(store) != expected_gen {
        eprintln!(
            "[store_auth] Aborting finalize for '{store}': auth generation changed (expected {expected_gen})"
        );
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.close();
        }
        return;
    }

    let app_c = app.clone();
    let store_c = store.to_string();
    let label_c = label.to_string();
    tauri::async_runtime::spawn(async move {
        let store_db = store_c.clone();
        let db_res = tokio::task::spawn_blocking(move || -> Result<bool, String> {
            if credentials::auth_generation(&store_db) != expected_gen {
                return Ok(false);
            }
            let conn = db::open_db(&db::default_db_path())?;
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| format!("Failed to begin store auth transaction: {e}"))?;
            let tx_res = (|| -> Result<bool, String> {
                if credentials::auth_generation(&store_db) != expected_gen {
                    return Ok(false);
                }
                let raw: Option<String> = conn
                    .query_row(
                        "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                        [],
                        |r| r.get(0),
                    )
                    .ok();
                let mut root_val: serde_json::Value = match raw {
                    Some(ref json) => serde_json::from_str(json).unwrap_or_else(|_| {
                        serde_json::to_value(crate::models::AppSettings::default())
                            .unwrap_or_default()
                    }),
                    None => serde_json::to_value(crate::models::AppSettings::default())
                        .unwrap_or_default(),
                };
                let root_obj = root_val
                    .as_object_mut()
                    .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
                let stores_val = root_obj
                    .entry("stores".to_string())
                    .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
                let stores_obj = stores_val
                    .as_object_mut()
                    .ok_or_else(|| "Stored app_settings.stores is not a JSON object".to_string())?;
                let entry_val = stores_obj
                    .entry(store_db.clone())
                    .or_insert_with(|| {
                        serde_json::to_value(StoreConnectionSettings::default())
                            .unwrap_or_else(|_| {
                                serde_json::json!({
                                    "enabled": false,
                                    "connected": false,
                                    "last_synced_at": null,
                                    "last_game_count": 0
                                })
                            })
                    });
                if let Some(entry_obj) = entry_val.as_object_mut() {
                    entry_obj.insert("enabled".to_string(), serde_json::Value::Bool(true));
                    entry_obj.insert("connected".to_string(), serde_json::Value::Bool(true));
                }
                let serialized = serde_json::to_string(&root_val)
                    .map_err(|e| format!("Failed to serialize app_settings: {e}"))?;
                conn.execute(
                    "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                    [serialized],
                )
                .map_err(|e| e.to_string())?;
                Ok(true)
            })();
            match tx_res {
                Ok(true) => {
                    conn.execute_batch("COMMIT")
                        .map_err(|e| format!("Failed to commit store auth transaction: {e}"))?;
                    Ok(true)
                }
                Ok(false) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Ok(false)
                }
                Err(e) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(e)
                }
            }
        })
        .await;

        match db_res {
            Ok(Ok(true)) => {
                if credentials::auth_generation(&store_c) == expected_gen {
                    let _ = app_c.emit(
                        "store-auth-changed",
                        serde_json::json!({ "store": store_c, "connected": true }),
                    );
                }
            }
            Ok(Ok(false)) => {
                eprintln!(
                    "[store_auth] Skipped finalizing '{store_c}' after disconnect/generation change"
                );
            }
            Ok(Err(e)) => {
                eprintln!("[store_auth] Failed to persist store auth for '{store_c}': {e}");
                let _ = app_c.emit(
                    "store-auth-error",
                    serde_json::json!({ "store": store_c, "error": e }),
                );
            }
            Err(e) => {
                eprintln!("[store_auth] spawn_blocking join error finalizing '{store_c}': {e}");
            }
        }

        if let Some(w) = app_c.get_webview_window(&label_c) {
            let _ = w.close();
        }
    });
}

fn report_auth_error(app: &AppHandle, store: &str, label: &str, error: &str) {
    eprintln!("[store_auth] Sign-in error for '{store}': {error}");
    let _ = app.emit(
        "store-auth-error",
        serde_json::json!({ "store": store, "error": error }),
    );
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.close();
    }
}

fn rollback_secrets(keys: &[&str]) {
    for key in keys {
        if let Err(e) = credentials::delete_secret(key) {
            eprintln!("[store_auth] Failed to roll back secret '{key}': {e}");
        }
    }
}

fn save_secrets_atomic(store: &str, expected_gen: u64, pairs: &[(&str, &str)]) -> Result<(), String> {
    if credentials::auth_generation(store) != expected_gen {
        return Err(format!("Sign-in cancelled for '{store}'"));
    }
    let mut saved: Vec<&str> = Vec::with_capacity(pairs.len());
    for &(key, value) in pairs {
        if credentials::auth_generation(store) != expected_gen {
            rollback_secrets(&saved);
            return Err(format!("Sign-in cancelled for '{store}'"));
        }
        if let Err(e) = credentials::save_secret(key, value) {
            rollback_secrets(&saved);
            return Err(format!("Failed to save secret '{key}': {e}"));
        }
        saved.push(key);
    }
    if credentials::auth_generation(store) != expected_gen {
        rollback_secrets(&saved);
        return Err(format!("Sign-in cancelled for '{store}'"));
    }
    Ok(())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        // Preserve literal '+' (e.g., base64/OAuth fragment tokens).
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn extract_param_from_segment_list(list: &str, needle: &str) -> Option<String> {
    for part in list.split('&') {
        if let Some(raw_val) = part.strip_prefix(needle) {
            let raw = raw_val.trim();
            if raw.is_empty() {
                continue;
            }
            let decoded = percent_decode(raw);
            let trimmed = decoded.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_param_from_str(haystack: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    if let Some((before_frag, frag)) = haystack.split_once('#') {
        if let Some(val) = extract_param_from_segment_list(frag, &needle) {
            return Some(val);
        }
        if let Some((_, query)) = before_frag.split_once('?') {
            return extract_param_from_segment_list(query, &needle);
        }
        return None;
    }
    if let Some((_, query)) = haystack.split_once('?') {
        return extract_param_from_segment_list(query, &needle);
    }
    extract_param_from_segment_list(haystack, &needle)
}

fn extract_query_param(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .filter(|s| !s.trim().is_empty())
}

fn extract_fragment_param(url: &Url, key: &str) -> Option<String> {
    let frag = url.fragment()?;
    extract_param_from_str(frag, key)
}

fn spawn_store_poller(
    app: AppHandle,
    store_key: String,
    label: String,
    session: StoreSessionState,
) {
    if session
        .poller_alive
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let auth_gen = session.auth_gen;
    tauri::async_runtime::spawn(async move {
        let _alive_guard = FlagGuard(Arc::clone(&session.poller_alive));

        // Snapshot pre-existing Steam auth cookie before polling (CORE-14) without
        // calling WebView2 APIs synchronously on the navigation/UI thread.
        if store_key == "steam" {
            if let Some(win) = app.get_webview_window(&label) {
                let needs_snap = session
                    .initial_steam_cookie
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_none();
                if needs_snap {
                    let snap = read_steam_login_cookie(&win);
                    *session
                        .initial_steam_cookie
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some(snap);
                }
            }
        }

        for _ in 0..500 {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            if session.completed.load(Ordering::SeqCst) {
                break;
            }
            if credentials::auth_generation(&store_key) != auth_gen {
                if let Some(win) = app.get_webview_window(&label) {
                    let _ = win.close();
                }
                break;
            }
            if session.callback_in_flight.load(Ordering::SeqCst) {
                continue;
            }
            if session
                .in_flight
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                continue;
            }
            let _in_flight_guard = FlagGuard(Arc::clone(&session.in_flight));

            let Some(win) = app.get_webview_window(&label) else {
                // Window closed by user.
                break;
            };

            let outcome = match store_key.as_str() {
                "steam" => {
                    let initial = session
                        .initial_steam_cookie
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone()
                        .flatten();
                    if poll_steam(&win, auth_gen, initial.as_deref()).await {
                        PollOutcome::Captured
                    } else {
                        PollOutcome::Pending
                    }
                }
                "gog" => poll_gog(&win, auth_gen).await,
                "epic" => poll_epic(&win, auth_gen).await,
                "ea" => {
                    let _ = poll_ea(&win, &session.ea_navigated_deals, &session.ea_saw_signin).await;
                    PollOutcome::Pending
                }
                "xbox" => poll_xbox(&win, auth_gen).await,
                "ubisoft" => {
                    if poll_ubisoft(&win, auth_gen).await {
                        PollOutcome::Captured
                    } else {
                        PollOutcome::Pending
                    }
                }
                _ => PollOutcome::Pending,
            };

            match outcome {
                PollOutcome::Captured => {
                    if credentials::auth_generation(&store_key) == auth_gen
                        && !session.completed.swap(true, Ordering::SeqCst)
                    {
                        finalize_store_auth_checked(&app, &store_key, &label, auth_gen);
                        break;
                    }
                }
                PollOutcome::Failed(err) => {
                    if credentials::auth_generation(&store_key) == auth_gen
                        && !session.completed.swap(true, Ordering::SeqCst)
                    {
                        report_auth_error(&app, &store_key, &label, &err);
                        break;
                    }
                }
                PollOutcome::Pending => {}
            }
        }
    });
}

pub async fn open_store_login(app: AppHandle, store: String) -> Result<(), String> {
    let store_key = store.trim().to_ascii_lowercase();
    let url_str = store_login_url(&store_key)?;
    let parsed_url: Url = url_str
        .parse()
        .map_err(|e| format!("Invalid store login URL: {}", e))?;
    let label = login_window_label(&store_key);
    let current_gen = credentials::auth_generation(&store_key);

    if let Some(existing) = app.get_webview_window(&label) {
        let existing_session = active_sessions()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&store_key)
            .cloned();
        if let Some(session) = existing_session {
            if session.auth_gen == current_gen && !session.completed.load(Ordering::SeqCst) {
                let _ = existing.show();
                let _ = existing.set_focus();
                if !session.poller_alive.load(Ordering::SeqCst) {
                    spawn_store_poller(app, store_key, label, session);
                }
                return Ok(());
            }
        }
        // STORE-06: close stale/completed/orphaned window and recreate session.
        let _ = existing.close();
        active_sessions()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&store_key);
        for _ in 0..10 {
            if app.get_webview_window(&label).is_none() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    // CORE-06: bump auth generation before creating/opening profile_dir so any
    // detached disconnect cleanup loop cannot delete the new session's profile.
    let auth_gen = credentials::bump_auth_generation(&store_key);

    let profile_dir = db::app_data_dir().join("auth_profiles").join(&store_key);
    let _ = std::fs::create_dir_all(&profile_dir);

    let title = format!("Connect {} — Arcus", store_display_name(&store_key));
    let session = StoreSessionState::new(auth_gen);
    let completed = Arc::clone(&session.completed);
    let callback_in_flight = Arc::clone(&session.callback_in_flight);
    let epic_cleared_once = Arc::clone(&session.epic_cleared_once);
    let ea_saw_signin = Arc::clone(&session.ea_saw_signin);

    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(parsed_url))
        .title(title)
        .decorations(true)
        .closable(true)
        .resizable(true)
        .inner_size(980.0, 740.0)
        .center()
        .focused(true)
        .data_directory(profile_dir);

    if store_key == "epic" {
        builder = builder.user_agent(EPIC_USER_AGENT);
    } else if store_key == "ea" {
        builder = builder.initialization_script(EA_JWT_CAPTURE_INIT_SCRIPT);
    }

    let app_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png"))
        .ok()
        .or_else(|| app.default_window_icon().cloned());
    if let Some(icon) = app_icon {
        if let Ok(b) = builder.icon(icon) {
            builder = b;
        } else {
            return Err("Failed to set login window icon".to_string());
        }
    }

    // Install non-blocking navigation hooks for redirect-based OAuth flows.
    let nav_app = app.clone();
    let nav_store = store_key.clone();
    let nav_label = label.clone();
    let nav_done = Arc::clone(&completed);
    let nav_in_flight = Arc::clone(&callback_in_flight);
    let nav_epic_cleared = Arc::clone(&epic_cleared_once);
    let nav_ea_saw_signin = Arc::clone(&ea_saw_signin);

    builder = builder.on_navigation(move |url| {
        if nav_done.load(Ordering::SeqCst) {
            return true;
        }
        if credentials::auth_generation(&nav_store) != auth_gen {
            return false;
        }

        match nav_store.as_str() {
            "gog" => {
                if url.host_str() == Some("embed.gog.com")
                    && url.path().contains("on_login_success")
                {
                    if let Some(code) = extract_query_param(url, "code") {
                        if nav_in_flight
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                let _in_flight_guard = FlagGuard(in_flight_c);
                                match exchange_gog_code(&code, auth_gen).await {
                                    Ok(()) => {
                                        if credentials::auth_generation("gog") == auth_gen
                                            && !done_c.swap(true, Ordering::SeqCst)
                                        {
                                            finalize_store_auth_checked(&app_c, "gog", &label_c, auth_gen);
                                        }
                                    }
                                    Err(e) => {
                                        if !done_c.load(Ordering::SeqCst) {
                                            report_auth_error(&app_c, "gog", &label_c, &e);
                                        }
                                    }
                                }
                            });
                        }
                        return false;
                    }
                }
            }
            "epic" => {
                if url.host_str() == Some("arcus.local") && url.path() == "/epic-callback" {
                    if let Some(code) = extract_query_param(url, "code") {
                        if nav_in_flight
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                let _in_flight_guard = FlagGuard(in_flight_c);
                                match exchange_epic_code(&code, auth_gen).await {
                                    Ok(()) => {
                                        if credentials::auth_generation("epic") == auth_gen
                                            && !done_c.swap(true, Ordering::SeqCst)
                                        {
                                            finalize_store_auth_checked(&app_c, "epic", &label_c, auth_gen);
                                        }
                                    }
                                    Err(e) => {
                                        if !done_c.load(Ordering::SeqCst) {
                                            report_auth_error(&app_c, "epic", &label_c, &e);
                                        }
                                    }
                                }
                            });
                        }
                        return false;
                    }
                    if extract_query_param(url, "error").as_deref() == Some("null_code") {
                        let app_c = nav_app.clone();
                        let label_c = nav_label.clone();
                        let done_c = Arc::clone(&nav_done);
                        let cleared_once = nav_epic_cleared.swap(true, Ordering::SeqCst);
                        if !cleared_once {
                            tauri::async_runtime::spawn(async move {
                                if let Some(win) = app_c.get_webview_window(&label_c) {
                                    let _ = win.clear_all_browsing_data();
                                    // Wait briefly for WebView2 async browsing-data clear to finish.
                                    tokio::time::sleep(Duration::from_millis(250)).await;
                                    if !done_c.load(Ordering::SeqCst)
                                        && credentials::auth_generation("epic") == auth_gen
                                    {
                                        let js = format!(
                                            "window.location.replace('{}');",
                                            EPIC_LOGIN_URL
                                        );
                                        let _ = win.eval(&js);
                                    }
                                }
                            });
                        } else if !done_c.load(Ordering::SeqCst) {
                            tauri::async_runtime::spawn(async move {
                                report_auth_error(
                                    &app_c,
                                    "epic",
                                    &label_c,
                                    "Epic Games returned an empty authorization code. Please sign in at epicgames.com in your browser to accept any pending agreements or MFA prompts, then try again.",
                                );
                            });
                        }
                        return false;
                    }
                    return false;
                }
                if url.host_str() == Some("localhost")
                    && url.path().contains("/launcher/authorized")
                {
                    if let Some(code) = extract_query_param(url, "code") {
                        if nav_in_flight
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                let _in_flight_guard = FlagGuard(in_flight_c);
                                match exchange_epic_code(&code, auth_gen).await {
                                    Ok(()) => {
                                        if credentials::auth_generation("epic") == auth_gen
                                            && !done_c.swap(true, Ordering::SeqCst)
                                        {
                                            finalize_store_auth_checked(&app_c, "epic", &label_c, auth_gen);
                                        }
                                    }
                                    Err(e) => {
                                        if !done_c.load(Ordering::SeqCst) {
                                            report_auth_error(&app_c, "epic", &label_c, &e);
                                        }
                                    }
                                }
                            });
                        }
                        return false;
                    }
                }
            }
            "ea" => {
                if matches!(url.host_str(), Some("signin.ea.com") | Some("accounts.ea.com")) {
                    nav_ea_saw_signin.store(true, Ordering::SeqCst);
                }
                if url.host_str() == Some("arcus.local") && url.path() == "/ea-callback" {
                    if let Some(token) = extract_query_param(url, "token") {
                        if nav_in_flight
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                let _in_flight_guard = FlagGuard(in_flight_c);
                                match save_secrets_atomic("ea", auth_gen, &[("ea_access_token", &token)]) {
                                    Ok(()) => {
                                        if credentials::auth_generation("ea") == auth_gen
                                            && !done_c.swap(true, Ordering::SeqCst)
                                        {
                                            finalize_store_auth_checked(&app_c, "ea", &label_c, auth_gen);
                                        }
                                    }
                                    Err(e) => {
                                        if !done_c.load(Ordering::SeqCst) {
                                            report_auth_error(&app_c, "ea", &label_c, &e);
                                        }
                                    }
                                }
                            });
                        }
                    }
                    return false;
                }
            }
            "xbox" => {
                if url.host_str() == Some("login.live.com")
                    && url.path().contains("oauth20_desktop.srf")
                {
                    if let Some(code) = extract_query_param(url, "code") {
                        if nav_in_flight
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                let _in_flight_guard = FlagGuard(in_flight_c);
                                match exchange_xbox_code(&code, auth_gen).await {
                                    Ok(()) => {
                                        if credentials::auth_generation("xbox") == auth_gen
                                            && !done_c.swap(true, Ordering::SeqCst)
                                        {
                                            finalize_store_auth_checked(&app_c, "xbox", &label_c, auth_gen);
                                        }
                                    }
                                    Err(e) => {
                                        if !done_c.load(Ordering::SeqCst) {
                                            report_auth_error(&app_c, "xbox", &label_c, &e);
                                        }
                                    }
                                }
                            });
                        }
                        return false;
                    }
                    if let Some(msa_token) = extract_fragment_param(url, "access_token") {
                        let refresh_token = extract_fragment_param(url, "refresh_token");
                        if nav_in_flight
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                let _in_flight_guard = FlagGuard(in_flight_c);
                                match handle_xbox_msa_token(
                                    &msa_token,
                                    refresh_token.as_deref(),
                                    auth_gen,
                                )
                                .await
                                {
                                    Ok(()) => {
                                        if credentials::auth_generation("xbox") == auth_gen
                                            && !done_c.swap(true, Ordering::SeqCst)
                                        {
                                            finalize_store_auth_checked(&app_c, "xbox", &label_c, auth_gen);
                                        }
                                    }
                                    Err(e) => {
                                        if !done_c.load(Ordering::SeqCst) {
                                            report_auth_error(&app_c, "xbox", &label_c, &e);
                                        }
                                    }
                                }
                            });
                        }
                        return false;
                    }
                }
            }
            "ubisoft" => {
                let path = url.path();
                if url.host_str() == Some("connect.ubisoft.com")
                    && (path.contains("/logged-in.html") || path.contains("/ready"))
                {
                    if nav_in_flight
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                    {
                        let app_c = nav_app.clone();
                        let label_c = nav_label.clone();
                        let done_c = Arc::clone(&nav_done);
                        let in_flight_c = Arc::clone(&nav_in_flight);
                        tauri::async_runtime::spawn(async move {
                            let _in_flight_guard = FlagGuard(in_flight_c);
                            if let Some(win) = app_c.get_webview_window(&label_c) {
                                if capture_ubisoft_cookies(&win, auth_gen)
                                    && credentials::auth_generation("ubisoft") == auth_gen
                                    && !done_c.swap(true, Ordering::SeqCst)
                                {
                                    finalize_store_auth_checked(&app_c, "ubisoft", &label_c, auth_gen);
                                }
                            }
                        });
                    }
                    // Allow navigation so poll_ubisoft can capture cookies once set.
                    return true;
                }
            }
            _ => {}
        }

        true
    });

    let _win = builder
        .build()
        .map_err(|e| format!("Failed to open store login window: {}", e))?;

    active_sessions()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(store_key.clone(), session.clone());

    // Spawn async poller (1200ms interval, up to 10 minutes).
    spawn_store_poller(app, store_key, label, session);

    Ok(())
}

// ---------------------------------------------------------------------------
// Per-store capture helpers
// ---------------------------------------------------------------------------

fn read_steam_login_cookie(win: &WebviewWindow) -> Option<String> {
    let urls = [
        "https://steamcommunity.com",
        "https://store.steampowered.com",
    ];
    for base in urls {
        let Ok(parsed) = base.parse::<Url>() else {
            continue;
        };
        let Ok(cookies) = win.cookies_for_url(parsed) else {
            continue;
        };
        for c in cookies {
            if c.name() == "steamLoginSecure" && !c.value().trim().is_empty() {
                return Some(c.value().to_string());
            }
        }
    }
    None
}

async fn poll_steam(
    win: &WebviewWindow,
    expected_gen: u64,
    initial_login_secure: Option<&str>,
) -> bool {
    let urls = [
        "https://steamcommunity.com",
        "https://store.steampowered.com",
    ];
    for base in urls {
        let Ok(parsed) = base.parse::<Url>() else {
            continue;
        };
        let Ok(cookies) = win.cookies_for_url(parsed) else {
            continue;
        };
        let mut login_secure: Option<String> = None;
        let mut session_id: Option<String> = None;
        for c in cookies {
            match c.name() {
                "steamLoginSecure" if !c.value().trim().is_empty() => {
                    login_secure = Some(c.value().to_string());
                }
                "sessionid" if !c.value().trim().is_empty() => {
                    session_id = Some(c.value().to_string());
                }
                _ => {}
            }
        }
        if let Some(raw_cookie) = login_secure {
            if initial_login_secure == Some(raw_cookie.as_str()) {
                continue;
            }
            if let Some((steam_id, web_jwt)) = parse_steam_login_secure(&raw_cookie) {
                let mut pairs: Vec<(&str, &str)> = vec![
                    ("steam_login_secure", raw_cookie.as_str()),
                    ("steam_account_id", steam_id.as_str()),
                    ("steam_web_token", web_jwt.as_str()),
                ];
                if let Some(ref sid) = session_id {
                    pairs.push(("steam_session_id", sid.as_str()));
                }
                return save_secrets_atomic("steam", expected_gen, &pairs).is_ok();
            }
        }
    }
    false
}

#[derive(Deserialize)]
struct GogTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
}

async fn poll_gog(win: &WebviewWindow, expected_gen: u64) -> PollOutcome {
    let Ok(url) = win.url() else {
        return PollOutcome::Pending;
    };
    if url.host_str() == Some("embed.gog.com") && url.path().contains("on_login_success") {
        if let Some(code) = extract_query_param(&url, "code") {
            return match exchange_gog_code(&code, expected_gen).await {
                Ok(()) => PollOutcome::Captured,
                Err(e) => PollOutcome::Failed(e),
            };
        }
    }
    PollOutcome::Pending
}

async fn exchange_gog_code(code: &str, expected_gen: u64) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get("https://auth.gog.com/token")
        .query(&[
            ("client_id", GOG_CLIENT_ID),
            ("client_secret", GOG_CLIENT_SECRET),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", GOG_REDIRECT_URI),
        ])
        .send()
        .await
        .map_err(|e| format!("GOG token exchange failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!("GOG token exchange returned HTTP {}", resp.status()));
    }
    let body: GogTokenResponse = resp
        .json()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let access = body
        .access_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "GOG token response missing access_token".to_string())?;
    let refresh = body.refresh_token.filter(|s| !s.trim().is_empty());
    let mut pairs: Vec<(&str, &str)> = vec![("gog_access_token", access.as_str())];
    if let Some(ref r) = refresh {
        pairs.push(("gog_refresh_token", r.as_str()));
    }
    save_secrets_atomic("gog", expected_gen, &pairs)
}

#[derive(Deserialize)]
struct EpicTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    account_id: Option<String>,
}

#[cfg_attr(not(test), allow(dead_code))]
fn extract_epic_code_from_page_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(code) = val
            .get("authorizationCode")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(code.to_string());
        }
    }
    // Regex-free fallback for JSON-like text containing "authorizationCode": "..."
    if let Some(pos) = trimmed.find("\"authorizationCode\"") {
        let after_key = &trimmed[pos + "\"authorizationCode\"".len()..];
        if let Some(colon) = after_key.find(':') {
            let after_colon = after_key[colon + 1..].trim_start();
            if let Some(after_quote) = after_colon.strip_prefix('"') {
                if let Some(end_quote) = after_quote.find('"') {
                    let code = after_quote[..end_quote].trim();
                    if !code.is_empty() {
                        return Some(code.to_string());
                    }
                }
            }
        }
    }
    // Fallback for localhost/launcher/authorized?code=...
    let lower = trimmed.to_ascii_lowercase();
    if let Some(pos) = lower.find("localhost/launcher/authorized?code=") {
        let start = pos + "localhost/launcher/authorized?code=".len();
        let rest = &trimmed[start..];
        let code: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if !code.is_empty() {
            return Some(code);
        }
    }
    None
}

async fn exchange_epic_code(code: &str, expected_gen: u64) -> Result<(), String> {
    if credentials::auth_generation("epic") != expected_gen {
        return Err("Sign-in cancelled for 'epic'".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build Epic HTTP client: {e}"))?;

    let token_resp = client
        .post("https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/token")
        .header("Authorization", format!("Basic {EPIC_BASIC_AUTH}"))
        .header("User-Agent", EPIC_USER_AGENT)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("token_type", "eg1"),
        ])
        .send()
        .await
        .map_err(|e| format!("Epic token exchange failed: {}", e.without_url()))?;
    if !token_resp.status().is_success() {
        return Err(format!(
            "Epic token exchange returned HTTP {}",
            token_resp.status()
        ));
    }
    let token_body = token_resp
        .json::<EpicTokenResponse>()
        .await
        .map_err(|e| format!("Failed to parse Epic token response: {}", e.without_url()))?;
    let access = token_body
        .access_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Epic token response missing access_token".to_string())?;
    let refresh = token_body.refresh_token.filter(|s| !s.trim().is_empty());
    let acct = token_body.account_id.filter(|s| !s.trim().is_empty());
    let mut pairs: Vec<(&str, &str)> = vec![("epic_access_token", access.as_str())];
    if let Some(ref r) = refresh {
        pairs.push(("epic_refresh_token", r.as_str()));
    }
    if let Some(ref a) = acct {
        pairs.push(("epic_account_id", a.as_str()));
    }
    save_secrets_atomic("epic", expected_gen, &pairs)
}

async fn poll_epic(win: &WebviewWindow, expected_gen: u64) -> PollOutcome {
    let Ok(url) = win.url() else {
        return PollOutcome::Pending;
    };
    if url.host_str() != Some("www.epicgames.com") || !url.path().contains("/id/api/redirect") {
        return PollOutcome::Pending;
    }

    if let Some(code) = extract_query_param(&url, "code") {
        return match exchange_epic_code(&code, expected_gen).await {
            Ok(()) => PollOutcome::Captured,
            Err(e) => PollOutcome::Failed(e),
        };
    }

    let js = r#"(function() {
  if (window.__arcusEpicExtracted) return;
  var txt = (document.body ? (document.body.innerText || document.body.textContent || '') : '').trim();
  if (!txt) return;
  var code = null;
  var sawNullCode = false;
  try {
    var obj = JSON.parse(txt);
    if (obj && typeof obj.authorizationCode === 'string' && obj.authorizationCode.trim()) {
      code = obj.authorizationCode.trim();
    } else if (obj && obj.authorizationCode === null) {
      sawNullCode = true;
    }
  } catch (_) {}
  if (!code) {
    var m = txt.match(/"authorizationCode"\s*:\s*"([^"]+)"/);
    if (m && m[1]) code = m[1].trim();
  }
  if (!code) {
    var m2 = txt.match(/localhost\/launcher\/authorized\?code=([A-Za-z0-9]+)/i);
    if (m2 && m2[1]) code = m2[1].trim();
  }
  if (code) {
    window.__arcusEpicExtracted = true;
    window.location.replace('https://arcus.local/epic-callback?code=' + encodeURIComponent(code));
  } else if (sawNullCode) {
    window.__arcusEpicExtracted = true;
    window.location.replace('https://arcus.local/epic-callback?error=null_code');
  }
})();"#;
    let _ = win.eval(js);
    PollOutcome::Pending
}

fn has_ea_auth_cookie(win: &WebviewWindow) -> bool {
    for base in ["https://www.ea.com", "https://myaccount.ea.com"] {
        let Ok(parsed) = base.parse::<Url>() else {
            continue;
        };
        let Ok(cookies) = win.cookies_for_url(parsed) else {
            continue;
        };
        if cookies.iter().any(|c| {
            matches!(c.name(), "remid" | "sid" | "EARememberMe" | "ea_session")
                && !c.value().trim().is_empty()
        }) {
            return true;
        }
    }
    false
}

async fn poll_ea(
    win: &WebviewWindow,
    navigated_deals: &Arc<AtomicBool>,
    saw_signin: &Arc<AtomicBool>,
) -> bool {
    let Ok(url) = win.url() else {
        return false;
    };
    if matches!(url.host_str(), Some("signin.ea.com") | Some("accounts.ea.com")) {
        saw_signin.store(true, Ordering::SeqCst);
        return false;
    }
    if url.host_str() == Some("myaccount.ea.com")
        && url.path().contains("account-information")
        && (saw_signin.load(Ordering::SeqCst) || has_ea_auth_cookie(win))
        && !navigated_deals.swap(true, Ordering::SeqCst)
    {
        let _ = win.eval("window.location.href = 'https://www.ea.com/sales/deals';");
    }
    false
}

async fn poll_xbox(win: &WebviewWindow, expected_gen: u64) -> PollOutcome {
    let Ok(url) = win.url() else {
        return PollOutcome::Pending;
    };
    if url.host_str() == Some("login.live.com") && url.path().contains("oauth20_desktop.srf") {
        if let Some(code) = extract_query_param(&url, "code") {
            return match exchange_xbox_code(&code, expected_gen).await {
                Ok(()) => PollOutcome::Captured,
                Err(e) => PollOutcome::Failed(e),
            };
        }
        if let Some(msa_token) = extract_fragment_param(&url, "access_token") {
            let refresh_token = extract_fragment_param(&url, "refresh_token");
            return match handle_xbox_msa_token(&msa_token, refresh_token.as_deref(), expected_gen)
                .await
            {
                Ok(()) => PollOutcome::Captured,
                Err(e) => PollOutcome::Failed(e),
            };
        }
    }
    PollOutcome::Pending
}

#[derive(Deserialize)]
struct XboxTokenExchangeResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
}

async fn exchange_xbox_code(code: &str, expected_gen: u64) -> Result<(), String> {
    if credentials::auth_generation("xbox") != expected_gen {
        return Err("Sign-in cancelled for 'xbox'".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build Xbox HTTP client: {e}"))?;
    let resp = client
        .post("https://login.live.com/oauth20_token.srf")
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", "38cd2fa8-66fd-4760-afb2-405eb65d5b0c"),
            ("scope", "Xboxlive.signin Xboxlive.offline_access"),
            ("redirect_uri", "https://login.live.com/oauth20_desktop.srf"),
            ("code", code),
        ])
        .send()
        .await
        .map_err(|e| format!("Xbox OAuth token exchange failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Xbox OAuth token exchange returned HTTP {}",
            resp.status()
        ));
    }
    let body: XboxTokenExchangeResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse Xbox OAuth token response: {}", e.without_url()))?;
    let msa_token = body
        .access_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Xbox OAuth token response missing access_token".to_string())?;
    let refresh_token = body
        .refresh_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    handle_xbox_msa_token(&msa_token, refresh_token.as_deref(), expected_gen).await
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxAuthResponse {
    token: Option<String>,
    display_claims: Option<serde_json::Value>,
}

async fn handle_xbox_msa_token(
    msa_token: &str,
    refresh_token: Option<&str>,
    expected_gen: u64,
) -> Result<(), String> {
    if credentials::auth_generation("xbox") != expected_gen {
        return Err("Sign-in cancelled for 'xbox'".to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build Xbox HTTP client: {e}"))?;

    // 1) Exchange MSA token for Xbox Live User Token (prefer Playnite's d= format, retry raw / t= on HTTP 400).
    let ticket_candidates = [
        format!("d={msa_token}"),
        msa_token.to_string(),
        format!("t={msa_token}"),
    ];
    let mut user_auth: Option<XboxAuthResponse> = None;
    let mut last_err = String::new();
    for (idx, ticket) in ticket_candidates.iter().enumerate() {
        let user_body = serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": ticket
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        });
        let user_resp = client
            .post("https://user.auth.xboxlive.com/user/authenticate")
            .header("Accept", "application/json")
            .header("x-xbl-contract-version", "1")
            .json(&user_body)
            .send()
            .await
            .map_err(|e| format!("Xbox user authenticate failed: {}", e.without_url()))?;
        let status = user_resp.status();
        if status.is_success() {
            user_auth = Some(
                user_resp
                    .json::<XboxAuthResponse>()
                    .await
                    .map_err(|e| {
                        format!("Failed to parse Xbox user auth response: {}", e.without_url())
                    })?,
            );
            break;
        }
        last_err = format!("Xbox user authenticate returned HTTP {status}");
        if status.as_u16() != 400 || idx + 1 == ticket_candidates.len() {
            return Err(last_err);
        }
    }
    let user_auth = user_auth.ok_or(last_err)?;
    let user_token = user_auth
        .token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Xbox user auth response missing token".to_string())?;

    // 2) Exchange Xbox Live User Token for XSTS Token
    let xsts_body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [user_token]
        },
        "RelyingParty": "http://xboxlive.com",
        "TokenType": "JWT"
    });
    let xsts_resp = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .header("Accept", "application/json")
        .header("x-xbl-contract-version", "1")
        .json(&xsts_body)
        .send()
        .await
        .map_err(|e| format!("Xbox XSTS authorize failed: {}", e.without_url()))?;
    if !xsts_resp.status().is_success() {
        return Err(format!(
            "Xbox XSTS authorize returned HTTP {}",
            xsts_resp.status()
        ));
    }
    let xsts_auth = xsts_resp
        .json::<XboxAuthResponse>()
        .await
        .map_err(|e| format!("Failed to parse Xbox XSTS response: {}", e.without_url()))?;
    let xsts_token = xsts_auth
        .token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Xbox XSTS response missing token".to_string())?;

    // 3) Extract required uhs/xuid in memory before persisting any secret
    let xui0 = xsts_auth
        .display_claims
        .as_ref()
        .and_then(|c| c.get("xui"))
        .and_then(|x| x.as_array())
        .and_then(|a| a.first());
    let uhs = xui0
        .and_then(|x| x.get("uhs"))
        .and_then(|u| u.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Xbox XSTS response missing DisplayClaims.xui[0].uhs".to_string())?;
    let xuid = xui0
        .and_then(|x| x.get("xid"))
        .and_then(|u| u.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Xbox XSTS response missing DisplayClaims.xui[0].xid".to_string())?;

    let mut pairs: Vec<(&str, &str)> = vec![
        ("xbox_msa_token", msa_token),
        ("xbox_xsts_token", xsts_token.as_str()),
        ("xbox_uhs", uhs),
        ("xbox_xuid", xuid),
    ];
    if let Some(rt) = refresh_token.map(str::trim).filter(|s| !s.is_empty()) {
        pairs.push(("xbox_refresh_token", rt));
    }

    save_secrets_atomic("xbox", expected_gen, &pairs)
}

fn capture_ubisoft_cookies(win: &WebviewWindow, expected_gen: u64) -> bool {
    let Ok(parsed_base) = "https://connect.ubisoft.com".parse::<Url>() else {
        return false;
    };
    let Ok(cookies) = win.cookies_for_url(parsed_base) else {
        return false;
    };

    let mut ubi_ticket: Option<String> = None;
    let mut prod_session: Option<String> = None;
    let mut remember_me: Option<String> = None;
    for c in cookies {
        let val = c.value().trim();
        if val.is_empty() {
            continue;
        }
        match c.name() {
            "ubi_ticket" => ubi_ticket = Some(val.to_string()),
            "PROD_UBI_SESSION" => prod_session = Some(val.to_string()),
            "rememberMe" => remember_me = Some(val.to_string()),
            _ => {}
        }
    }

    let Some(token) = ubi_ticket.or(prod_session).or(remember_me) else {
        return false;
    };

    save_secrets_atomic("ubisoft", expected_gen, &[("ubisoft_access_token", &token)]).is_ok()
}

async fn poll_ubisoft(win: &WebviewWindow, expected_gen: u64) -> bool {
    let on_done_page = win
        .url()
        .map(|u| {
            u.host_str() == Some("connect.ubisoft.com")
                && (u.path().contains("/logged-in.html") || u.path().contains("/ready"))
        })
        .unwrap_or(false);
    if !on_done_page {
        return false;
    }

    capture_ubisoft_cookies(win, expected_gen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_preserves_literal_plus() {
        assert_eq!(percent_decode("abc+def%2Bghi%20jkl"), "abc+def+ghi jkl");
        assert_eq!(percent_decode("tok+en==%2F1"), "tok+en==/1");
    }

    #[test]
    fn extract_param_matches_exact_key_boundaries() {
        assert_eq!(
            extract_param_from_str(
                "not_access_token=wrong&access_token=right+val&expires_in=3600",
                "access_token"
            )
            .as_deref(),
            Some("right+val")
        );
        assert_eq!(
            extract_param_from_str("nucleus:rest#my_access_token=bad", "access_token"),
            None
        );
        assert_eq!(
            extract_param_from_str(
                "nucleus:rest#access_token=tok%2B123&token_type=Bearer",
                "access_token"
            )
            .as_deref(),
            Some("tok+123")
        );
        assert_eq!(
            extract_param_from_str(
                "https://embed.gog.com/on_login_success?x_code=bad&code=good123#frag",
                "code"
            )
            .as_deref(),
            Some("good123")
        );
    }

    #[test]
    fn extract_epic_code_handles_json_fallback_and_null() {
        assert_eq!(
            extract_epic_code_from_page_text(
                r#"{"redirectUrl":"https://localhost/launcher/authorized?code=abc123","authorizationCode":"abc123"}"#
            )
            .as_deref(),
            Some("abc123")
        );
        assert_eq!(
            extract_epic_code_from_page_text(
                r#"{"redirectUrl":"https://localhost/launcher/authorized?code=def456","authorizationCode":null}"#
            )
            .as_deref(),
            Some("def456")
        );
        assert_eq!(
            extract_epic_code_from_page_text(r#"{"authorizationCode":null}"#),
            None
        );
        assert_eq!(
            extract_epic_code_from_page_text(r#"prefix {"authorizationCode": "xyz789"} suffix"#)
                .as_deref(),
            Some("xyz789")
        );
    }
}
