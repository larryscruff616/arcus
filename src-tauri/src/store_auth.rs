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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const GOG_CLIENT_ID: &str = "46899977096215655";
const GOG_CLIENT_SECRET: &str =
    "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const GOG_REDIRECT_URI_ENC: &str =
    "https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient";

const EPIC_BASIC_AUTH: &str =
    "MzRhMDJjZjhmNDQxNGUyOWIxNTkyMTg3NmRhMzZmOWE6ZGFhZmJjY2MzNzc3NDUwMzlkZmZlNTNkOTRmYzc2Y2Y=";
const EPIC_REDIRECT_API: &str =
    "https://www.epicgames.com/id/api/redirect?clientId=34a02cf8f4414e29b15921876da36f9a&responseType=code";

pub fn store_login_url(store: &str) -> Result<&'static str, String> {
    match store.trim().to_ascii_lowercase().as_str() {
        "steam" => Ok("https://steamcommunity.com/login/home/"),
        "gog" => Ok(
            "https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2",
        ),
        "epic" => Ok(
            "https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode",
        ),
        "ea" => Ok(
            "https://accounts.ea.com/connect/auth?client_id=ORIGIN_JS_SDK&response_type=token&redirect_uri=nucleus:rest&prompt=login",
        ),
        "xbox" => Ok(
            "https://login.live.com/oauth20_authorize.srf?client_id=000000004C12AE6F&redirect_uri=https%3A%2F%2Flogin.live.com%2Foauth20_desktop.srf&response_type=token&scope=service%3A%3Auser.auth.xboxlive.com%3A%3AMBI_SSL",
        ),
        "ubisoft" => Ok(
            "https://connect.ubisoft.com/login?appId=f35adcb5-1911-440c-b1c9-48fdc1701c68&genomeId=5b36b900-65d8-47f3-93c8-86bdaa48ab50&lang=en-US&nextUrl=https%3A%2F%2Fconnect.ubisoft.com%2Fready",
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
    if let Ok(conn) = db::open_db(&db::default_db_path()) {
        if let Ok(mut settings) = db::get_app_settings(&conn) {
            let entry = settings
                .stores
                .entry(store.to_string())
                .or_insert_with(StoreConnectionSettings::default);
            entry.enabled = true;
            entry.connected = true;
            let _ = db::save_app_settings(&conn, &settings);
        }
    }

    let _ = app.emit(
        "store-auth-changed",
        serde_json::json!({ "store": store, "connected": true }),
    );

    if let Some(w) = app.get_webview_window(label) {
        let _ = w.close();
    }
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
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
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

fn extract_param_from_str(haystack: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let start = haystack.find(&needle)? + needle.len();
    let rest = &haystack[start..];
    let end = rest.find(['&', '#']).unwrap_or(rest.len());
    let raw = rest[..end].trim();
    if raw.is_empty() {
        return None;
    }
    let decoded = percent_decode(raw);
    let trimmed = decoded.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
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

pub async fn open_store_login(app: AppHandle, store: String) -> Result<(), String> {
    let store_key = store.trim().to_ascii_lowercase();
    let url_str = store_login_url(&store_key)?;
    let parsed_url: Url = url_str
        .parse()
        .map_err(|e| format!("Invalid store login URL: {}", e))?;
    let label = login_window_label(&store_key);

    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let profile_dir = db::app_data_dir().join("auth_profiles").join(&store_key);
    let _ = std::fs::create_dir_all(&profile_dir);

    let title = format!("Connect {} — Arcus", store_display_name(&store_key));
    let completed = Arc::new(AtomicBool::new(false));
    let in_flight = Arc::new(AtomicBool::new(false));

    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(parsed_url))
        .title(title)
        .decorations(true)
        .closable(true)
        .resizable(true)
        .inner_size(980.0, 740.0)
        .center()
        .focused(true)
        .data_directory(profile_dir);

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
    let nav_in_flight = Arc::clone(&in_flight);

    builder = builder.on_navigation(move |url| {
        if nav_done.load(Ordering::SeqCst) {
            return true;
        }

        let url_str = url.as_str();
        match nav_store.as_str() {
            "gog" => {
                if url.host_str() == Some("embed.gog.com")
                    && url.path().contains("on_login_success")
                {
                    if let Some(code) = extract_query_param(url, "code") {
                        if !nav_in_flight.swap(true, Ordering::SeqCst) {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                if exchange_gog_code(&code).await.is_ok()
                                    && !done_c.swap(true, Ordering::SeqCst)
                                {
                                    finalize_store_auth(&app_c, "gog", &label_c);
                                }
                                in_flight_c.store(false, Ordering::SeqCst);
                            });
                        }
                        return false;
                    }
                }
            }
            "ea" => {
                if url_str.starts_with("nucleus:rest") && url_str.contains("access_token=") {
                    if let Some(token) = extract_param_from_str(url_str, "access_token") {
                        if !nav_in_flight.swap(true, Ordering::SeqCst) {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                if credentials::save_secret("ea_access_token", &token).is_ok()
                                    && !done_c.swap(true, Ordering::SeqCst)
                                {
                                    finalize_store_auth(&app_c, "ea", &label_c);
                                }
                                in_flight_c.store(false, Ordering::SeqCst);
                            });
                        }
                        return false;
                    }
                }
            }
            "xbox" => {
                if url.host_str() == Some("login.live.com")
                    && url.path().contains("oauth20_desktop.srf")
                {
                    if let Some(msa_token) = extract_fragment_param(url, "access_token") {
                        if !nav_in_flight.swap(true, Ordering::SeqCst) {
                            let app_c = nav_app.clone();
                            let label_c = nav_label.clone();
                            let done_c = Arc::clone(&nav_done);
                            let in_flight_c = Arc::clone(&nav_in_flight);
                            tauri::async_runtime::spawn(async move {
                                if handle_xbox_msa_token(&msa_token).await.is_ok()
                                    && !done_c.swap(true, Ordering::SeqCst)
                                {
                                    finalize_store_auth(&app_c, "xbox", &label_c);
                                }
                                in_flight_c.store(false, Ordering::SeqCst);
                            });
                        }
                        return false;
                    }
                }
            }
            _ => {}
        }

        true
    });

    let _win = builder
        .build()
        .map_err(|e| format!("Failed to open store login window: {}", e))?;

    // Spawn async poller (1200ms interval, up to 10 minutes).
    let poll_app = app.clone();
    let poll_store = store_key;
    let poll_label = label;
    let poll_done = Arc::clone(&completed);
    let poll_in_flight = Arc::clone(&in_flight);

    tauri::async_runtime::spawn(async move {
        for _ in 0..500 {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            if poll_done.load(Ordering::SeqCst) {
                break;
            }
            if poll_in_flight.load(Ordering::SeqCst) {
                continue;
            }
            let Some(win) = poll_app.get_webview_window(&poll_label) else {
                // Window closed by user.
                break;
            };

            let captured = match poll_store.as_str() {
                "steam" => poll_steam(&win).await,
                "gog" => poll_gog(&win).await,
                "epic" => poll_epic(&win).await,
                "ea" => poll_ea(&win).await,
                "xbox" => poll_xbox(&win).await,
                "ubisoft" => poll_ubisoft(&win).await,
                _ => false,
            };

            if captured && !poll_done.swap(true, Ordering::SeqCst) {
                finalize_store_auth(&poll_app, &poll_store, &poll_label);
                break;
            }
        }
    });

    Ok(())
}

// ---------------------------------------------------------------------------
// Per-store capture helpers
// ---------------------------------------------------------------------------

async fn poll_steam(win: &WebviewWindow) -> bool {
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
            if let Some((steam_id, web_jwt)) = parse_steam_login_secure(&raw_cookie) {
                if credentials::save_secret("steam_login_secure", &raw_cookie).is_err()
                    || credentials::save_secret("steam_account_id", &steam_id).is_err()
                    || credentials::save_secret("steam_web_token", &web_jwt).is_err()
                {
                    return false;
                }
                if let Some(sid) = session_id {
                    let _ = credentials::save_secret("steam_session_id", &sid);
                }
                return true;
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

async fn poll_gog(win: &WebviewWindow) -> bool {
    let Ok(url) = win.url() else {
        return false;
    };
    if url.host_str() == Some("embed.gog.com") && url.path().contains("on_login_success") {
        if let Some(code) = extract_query_param(&url, "code") {
            return exchange_gog_code(&code).await.is_ok();
        }
    }
    false
}

async fn exchange_gog_code(code: &str) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let token_url = format!(
        "https://auth.gog.com/token?client_id={GOG_CLIENT_ID}&client_secret={GOG_CLIENT_SECRET}&grant_type=authorization_code&code={code}&redirect_uri={GOG_REDIRECT_URI_ENC}"
    );
    let resp = client
        .get(&token_url)
        .send()
        .await
        .map_err(|e| format!("GOG token exchange failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GOG token exchange returned HTTP {}", resp.status()));
    }
    let body: GogTokenResponse = resp.json().await.map_err(|e| e.to_string())?;
    let access = body
        .access_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "GOG token response missing access_token".to_string())?;
    credentials::save_secret("gog_access_token", &access)?;
    if let Some(refresh) = body.refresh_token.filter(|s| !s.trim().is_empty()) {
        let _ = credentials::save_secret("gog_refresh_token", &refresh);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicRedirectResponse {
    authorization_code: Option<String>,
}

#[derive(Deserialize)]
struct EpicTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    account_id: Option<String>,
}

async fn poll_epic(win: &WebviewWindow) -> bool {
    let Ok(url) = win.url() else {
        return false;
    };
    if url.host_str() != Some("www.epicgames.com") || !url.path().contains("/id/api/redirect") {
        return false;
    }

    let Ok(parsed_base) = "https://www.epicgames.com".parse::<Url>() else {
        return false;
    };
    let Ok(cookies) = win.cookies_for_url(parsed_base) else {
        return false;
    };
    let cookie_header = cookies
        .iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ");
    if cookie_header.is_empty() {
        return false;
    }

    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
    else {
        return false;
    };

    let Ok(redir_resp) = client
        .get(EPIC_REDIRECT_API)
        .header("Cookie", cookie_header)
        .send()
        .await
    else {
        return false;
    };
    if !redir_resp.status().is_success() {
        return false;
    }
    let Ok(redir_body) = redir_resp.json::<EpicRedirectResponse>().await else {
        return false;
    };
    let Some(code) = redir_body.authorization_code.filter(|s| !s.trim().is_empty()) else {
        return false;
    };

    let Ok(token_resp) = client
        .post("https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/token")
        .header("Authorization", format!("Basic {EPIC_BASIC_AUTH}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!(
            "grant_type=authorization_code&code={code}&token_type=eg1"
        ))
        .send()
        .await
    else {
        return false;
    };
    if !token_resp.status().is_success() {
        return false;
    }
    let Ok(token_body) = token_resp.json::<EpicTokenResponse>().await else {
        return false;
    };
    let Some(access) = token_body.access_token.filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    if credentials::save_secret("epic_access_token", &access).is_err() {
        return false;
    }
    if let Some(refresh) = token_body.refresh_token.filter(|s| !s.trim().is_empty()) {
        let _ = credentials::save_secret("epic_refresh_token", &refresh);
    }
    if let Some(acct) = token_body.account_id.filter(|s| !s.trim().is_empty()) {
        let _ = credentials::save_secret("epic_account_id", &acct);
    }
    true
}

async fn poll_ea(win: &WebviewWindow) -> bool {
    let Ok(parsed_base) = "https://accounts.ea.com".parse::<Url>() else {
        return false;
    };
    let Ok(cookies) = win.cookies_for_url(parsed_base) else {
        return false;
    };
    let mut remid: Option<String> = None;
    let mut sid: Option<String> = None;
    for c in cookies {
        match c.name() {
            "remid" if !c.value().trim().is_empty() => remid = Some(c.value().to_string()),
            "sid" if !c.value().trim().is_empty() => sid = Some(c.value().to_string()),
            _ => {}
        }
    }
    let (Some(remid), Some(sid)) = (remid, sid) else {
        return false;
    };

    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return false;
    };

    let Ok(resp) = client
        .get("https://accounts.ea.com/connect/auth?client_id=ORIGIN_JS_SDK&response_type=token&redirect_uri=nucleus:rest")
        .header("Cookie", format!("remid={remid}; sid={sid}"))
        .send()
        .await
    else {
        return false;
    };

    if let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok()) {
        if let Some(token) = extract_param_from_str(loc, "access_token") {
            return credentials::save_secret("ea_access_token", &token).is_ok();
        }
    }

    if let Ok(text) = resp.text().await {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(tok) = val
                .get("access_token")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                return credentials::save_secret("ea_access_token", tok).is_ok();
            }
        }
    }

    false
}

async fn poll_xbox(win: &WebviewWindow) -> bool {
    let Ok(url) = win.url() else {
        return false;
    };
    if url.host_str() == Some("login.live.com") && url.path().contains("oauth20_desktop.srf") {
        if let Some(msa_token) = extract_fragment_param(&url, "access_token") {
            return handle_xbox_msa_token(&msa_token).await.is_ok();
        }
    }
    false
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxAuthResponse {
    token: Option<String>,
    display_claims: Option<serde_json::Value>,
}

async fn handle_xbox_msa_token(msa_token: &str) -> Result<(), String> {
    credentials::save_secret("xbox_msa_token", msa_token)?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build Xbox HTTP client: {e}"))?;

    // 1) Exchange MSA token for Xbox Live User Token
    let user_body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": msa_token
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let user_resp = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .header("Accept", "application/json")
        .json(&user_body)
        .send()
        .await
        .map_err(|e| format!("Xbox user authenticate failed: {e}"))?;
    if !user_resp.status().is_success() {
        return Err(format!(
            "Xbox user authenticate returned HTTP {}",
            user_resp.status()
        ));
    }
    let user_auth = user_resp
        .json::<XboxAuthResponse>()
        .await
        .map_err(|e| format!("Failed to parse Xbox user auth response: {e}"))?;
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
        .json(&xsts_body)
        .send()
        .await
        .map_err(|e| format!("Xbox XSTS authorize failed: {e}"))?;
    if !xsts_resp.status().is_success() {
        return Err(format!(
            "Xbox XSTS authorize returned HTTP {}",
            xsts_resp.status()
        ));
    }
    let xsts_auth = xsts_resp
        .json::<XboxAuthResponse>()
        .await
        .map_err(|e| format!("Failed to parse Xbox XSTS response: {e}"))?;
    let xsts_token = xsts_auth
        .token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Xbox XSTS response missing token".to_string())?;
    credentials::save_secret("xbox_xsts_token", &xsts_token)?;
    if let Some(xui0) = xsts_auth
        .display_claims
        .as_ref()
        .and_then(|c| c.get("xui"))
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
    {
        if let Some(uhs) = xui0
            .get("uhs")
            .and_then(|u| u.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            credentials::save_secret("xbox_uhs", uhs)?;
        }
        if let Some(xid) = xui0
            .get("xid")
            .and_then(|u| u.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            credentials::save_secret("xbox_xuid", xid)?;
        }
    }
    Ok(())
}

async fn poll_ubisoft(win: &WebviewWindow) -> bool {
    let on_ready = win
        .url()
        .map(|u| u.path().contains("/ready"))
        .unwrap_or(false);
    if !on_ready {
        return false;
    }

    let Ok(parsed_base) = "https://connect.ubisoft.com".parse::<Url>() else {
        return false;
    };
    let Ok(cookies) = win.cookies_for_url(parsed_base) else {
        return false;
    };

    for c in cookies {
        let name = c.name();
        let val = c.value().trim();
        if !val.is_empty()
            && (name == "ubi_ticket" || name == "rememberMe" || name == "PROD_UBI_SESSION")
        {
            return credentials::save_secret("ubisoft_access_token", val).is_ok();
        }
    }

    false
}
