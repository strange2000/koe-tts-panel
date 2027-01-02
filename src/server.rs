use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path as AxumPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use tokio_stream::wrappers::ReceiverStream;

use crate::config::{AppConfig, is_loopback_host};
use crate::engine::{EngineManager, RouteTarget};
use crate::icons::{ICON_DARK_64_PNG, ICON_LIGHT_64_PNG, MONO_DAY_32_PNG, MONO_NIGHT_32_PNG};
use crate::paths::AppPaths;
use crate::registry::{
    DownloadProgress, SharedDownloadProgress, delete_engine_models, download_models,
    inspect_engine_statuses,
};
use crate::srt::{ZipCueEntry, build_aligned_timeline, pack_cues_zip, parse_srt};
use crate::updater::{
    RELEASES_PAGE_URL, SharedUpdateProgress, UpdateProgress, check_for_updates,
    download_and_install_update, expected_asset_name,
};
use crate::wav::{
    SAMPLE_RATE, encode_mp3_from_f32, encode_opus_from_f32, encode_wav_from_f32, f32_to_pcm16_le,
};

const INDEX_HTML: &str = include_str!("ui/index.html");

type HookSlot = Arc<std::sync::RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>;

#[derive(Clone)]
pub struct AppState {
    pub paths: AppPaths,
    pub config: Arc<RwLock<AppConfig>>,
    pub engines: Arc<EngineManager>,
    pub download: SharedDownloadProgress,
    pub update: SharedUpdateProgress,
    pub bound_addr: String,
    pub panel_token: String,
    pub on_config_changed: HookSlot,
    pub on_shutdown_requested: HookSlot,
}

impl AppState {
    pub fn new(paths: AppPaths, config: AppConfig, bound_addr: String) -> Self {
        let engines = Arc::new(EngineManager::new(paths.clone()));
        Self {
            paths,
            config: Arc::new(RwLock::new(config)),
            engines,
            download: Arc::new(RwLock::new(DownloadProgress::default())),
            update: Arc::new(RwLock::new(UpdateProgress::default())),
            bound_addr,
            panel_token: generate_panel_token(),
            on_config_changed: Arc::new(std::sync::RwLock::new(None)),
            on_shutdown_requested: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    #[cfg_attr(
        not(all(feature = "desktop", any(target_os = "windows", target_os = "macos"))),
        allow(dead_code)
    )]
    pub fn set_config_changed_hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.on_config_changed.write() {
            *guard = Some(hook);
        }
    }

    pub fn set_shutdown_hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.on_shutdown_requested.write() {
            *guard = Some(hook);
        }
    }

    fn notify_config_changed(&self) {
        if let Ok(guard) = self.on_config_changed.read()
            && let Some(ref hook) = *guard
        {
            hook();
        }
    }

    pub fn request_shutdown(&self) {
        if let Ok(guard) = self.on_shutdown_requested.read()
            && let Some(ref hook) = *guard
        {
            hook();
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    let panel_api = Router::new()
        .route("/api/config", get(get_config).put(update_config))
        .route("/api/autostart", post(set_autostart))
        .route("/api/models", get(get_models))
        .route("/api/models/download", post(trigger_download))
        .route("/api/models/{engine}", delete(remove_engine_models))
        .route("/api/dicts/{lang}", get(get_dict).put(put_dict))
        .route("/api/reload", post(reload_engines))
        .route("/api/synthesize", post(panel_synthesize))
        .route("/api/synthesize/srt", post(panel_synthesize_srt))
        .route("/api/open-data-dir", post(open_data_dir))
        .route("/api/open-url", post(open_external_url))
        .route("/api/update/status", get(get_update_status))
        .route("/api/update/check", post(trigger_update_check))
        .route("/api/update/install", post(trigger_update_install))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            panel_api_guard,
        ));

    let v1_api = Router::new()
        .route("/health", get(health).options(preflight_noop))
        .route("/v1/models", get(list_models).options(preflight_noop))
        .route("/v1/voices", get(list_voices).options(preflight_noop))
        .route("/v1/audio/speech", post(openai_speech).options(preflight_noop))
        .route(
            "/v1/chat/completions",
            post(mimo_chat_completions).options(preflight_noop),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            public_api_guard,
        ));

    Router::new()
        .route("/", get(serve_index))
        .route("/assets/icon-light.png", get(serve_icon_light))
        .route("/assets/icon-dark.png", get(serve_icon_dark))
        .route("/assets/mono-day.png", get(serve_mono_day))
        .route("/assets/mono-night.png", get(serve_mono_night))
        .merge(panel_api)
        .merge(v1_api)
        .with_state(state)
}

fn generate_panel_token() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::getrandom(&mut bytes).is_err() {
        // Extremely unlikely fallback using process/time entropy if OS CSPRNG ever errors.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let fallback = format!("koe-fallback-{now}-{pid}");
        return hex::encode(Sha256::digest(fallback.as_bytes()));
    }
    hex::encode(bytes)
}

fn ct_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn is_allowed_origin(origin: &str, bound_addr: &str, host_header: Option<&str>) -> bool {
    let trimmed = origin.trim().trim_end_matches('/');
    let port = bound_addr.rsplit(':').next().unwrap_or("18765");
    if trimmed.eq_ignore_ascii_case(&format!("http://127.0.0.1:{port}"))
        || trimmed.eq_ignore_ascii_case(&format!("http://localhost:{port}"))
        || trimmed.eq_ignore_ascii_case(&format!("http://[::1]:{port}"))
        || trimmed.eq_ignore_ascii_case(&format!("http://{bound_addr}"))
    {
        return true;
    }
    // Allow exact same-origin match when accessed via explicit LAN host.
    if let Some(host) = host_header {
        let host_clean = host.trim();
        if !host_clean.is_empty()
            && (trimmed.eq_ignore_ascii_case(&format!("http://{host_clean}"))
                || trimmed.eq_ignore_ascii_case(&format!("https://{host_clean}")))
        {
            return true;
        }
    }
    false
}

pub(crate) fn verify_origin_and_fetch_site(
    headers: &HeaderMap,
    bound_addr: &str,
) -> Result<(), (StatusCode, &'static str)> {
    if let Some(sfs) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok())
        && sfs.eq_ignore_ascii_case("cross-site")
    {
        return Err((
            StatusCode::FORBIDDEN,
            "cross-site browser requests are blocked",
        ));
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let host_hdr = headers.get(header::HOST).and_then(|v| v.to_str().ok());
        if !is_allowed_origin(origin, bound_addr, host_hdr) {
            return Err((StatusCode::FORBIDDEN, "cross-origin request blocked"));
        }
    }
    Ok(())
}

pub(crate) fn verify_panel_headers(
    headers: &HeaderMap,
    bound_addr: &str,
    expected_token: &str,
) -> Result<(), (StatusCode, &'static str)> {
    verify_origin_and_fetch_site(headers, bound_addr)?;
    let provided = headers
        .get("x-koe-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !ct_eq(provided, expected_token) {
        return Err((
            StatusCode::UNAUTHORIZED,
            "missing or invalid X-Koe-Token for panel management API",
        ));
    }
    Ok(())
}

pub(crate) fn verify_remote_api_token(
    headers: &HeaderMap,
    expected_api_token: &str,
    panel_token: &str,
) -> Result<(), (StatusCode, &'static str)> {
    if let Some(pt) = headers.get("x-koe-token").and_then(|v| v.to_str().ok())
        && ct_eq(pt, panel_token)
    {
        return Ok(());
    }
    if let Some(ak) = headers.get("api-key").and_then(|v| v.to_str().ok())
        && ct_eq(ak.trim(), expected_api_token)
    {
        return Ok(());
    }
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        && let Some(bearer) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
        && ct_eq(bearer.trim(), expected_api_token)
    {
        return Ok(());
    }
    Err((
        StatusCode::UNAUTHORIZED,
        "remote API access requires valid Authorization: Bearer <token> or api-key header",
    ))
}

async fn panel_api_guard(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if let Err((code, msg)) =
        verify_panel_headers(req.headers(), &state.bound_addr, &state.panel_token)
    {
        return json_error(code, msg);
    }
    next.run(req).await
}

/// Origins of local desktop apps built on Tauri WebViews (e.g. Pot). Only these fixed app
/// origins may call the public TTS endpoints (`/v1/*`, `/health`) cross-origin from a WebView.
/// Browsers never let an ordinary website forge these Origin values, and the panel
/// management API (`/api/*`) never accepts them.
///
/// Why: a WebView's native `fetch` follows Chromium/WebKit rules that always bypass system
/// proxies for loopback addresses, whereas Tauri's Rust HTTP client may send `127.0.0.1`
/// requests to Clash/FlClash and get `502 Bad Gateway`. Allowing these origins lets Pot
/// reach the local server reliably whether a system proxy is on or off.
pub(crate) const TRUSTED_APP_ORIGINS: [&str; 3] = [
    "tauri://localhost",
    "https://tauri.localhost",
    "http://tauri.localhost",
];

pub(crate) fn trusted_app_origin(headers: &HeaderMap) -> Option<String> {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let trimmed = origin.trim().trim_end_matches('/');
        if let Some(matched) = TRUSTED_APP_ORIGINS
            .iter()
            .find(|allowed| allowed.eq_ignore_ascii_case(trimmed))
        {
            return Some((*matched).to_string());
        }
        // If a non-null foreign Origin is present, never fall back to Referer.
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("null") {
            return None;
        }
    }
    // WebView2 launched with `--disable-web-security` (e.g. Pot Desktop on Windows)
    // omits `Origin` on fetch() while still sending `Sec-Fetch-Site: cross-site` and
    // `Referer: https://tauri.localhost/...` (when `referrerPolicy: 'origin'` is set).
    // `Referer` is a forbidden browser header so websites cannot forge a Tauri origin.
    if let Some(referer) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()) {
        let trimmed = referer.trim();
        let bytes = trimmed.as_bytes();
        for allowed in TRUSTED_APP_ORIGINS {
            let ab = allowed.as_bytes();
            if bytes.eq_ignore_ascii_case(ab)
                || (bytes.len() > ab.len()
                    && bytes[..ab.len()].eq_ignore_ascii_case(ab)
                    && bytes[ab.len()] == b'/')
            {
                return Some(allowed.to_string());
            }
        }
    }
    None
}

fn apply_app_cors_headers(headers: &mut HeaderMap, origin: &str) {
    if let Ok(v) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type, api-key, authorization, x-koe-lang"),
    );
    headers.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    headers.insert(
        "access-control-allow-private-network",
        HeaderValue::from_static("true"),
    );
}

async fn public_api_guard(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let app_origin = trusted_app_origin(req.headers());
    if let Some(ref origin) = app_origin {
        if req.method() == axum::http::Method::OPTIONS {
            let mut resp = StatusCode::NO_CONTENT.into_response();
            apply_app_cors_headers(resp.headers_mut(), origin);
            return resp;
        }
    } else if let Err((code, msg)) =
        verify_origin_and_fetch_site(req.headers(), &state.bound_addr)
    {
        return json_error(code, msg);
    }
    let path = req.uri().path();
    if path.starts_with("/v1/") {
        let cfg = state.config.read().await;
        if cfg.allow_remote
            && !is_loopback_host(&cfg.host)
            && !cfg.api_token.is_empty()
            && let Err((code, msg)) =
                verify_remote_api_token(req.headers(), &cfg.api_token, &state.panel_token)
        {
            let mut resp = json_error(code, msg);
            if let Some(ref origin) = app_origin {
                apply_app_cors_headers(resp.headers_mut(), origin);
            }
            return resp;
        }
    }
    let mut resp = next.run(req).await;
    if let Some(ref origin) = app_origin {
        apply_app_cors_headers(resp.headers_mut(), origin);
    }
    resp
}

/// Placeholder for CORS preflight; `public_api_guard` answers trusted app preflights first.
async fn preflight_noop() -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn serve_index(State(state): State<AppState>) -> impl IntoResponse {
    let token_script = format!(
        "<script>window.__KOE_TOKEN__ = \"{}\";</script>",
        state.panel_token
    );
    let html = INDEX_HTML.replace("<!--KOE_PANEL_TOKEN-->", &token_script);
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(html),
    )
}

async fn serve_icon_light() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")],
        ICON_LIGHT_64_PNG,
    )
}

async fn serve_icon_dark() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")],
        ICON_DARK_64_PNG,
    )
}

async fn serve_mono_day() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")],
        MONO_DAY_32_PNG,
    )
}

async fn serve_mono_night() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")],
        MONO_NIGHT_32_PNG,
    )
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let models = inspect_engine_statuses(&state.paths);
    let download = state.download.read().await.clone();
    let cfg = state.config.read().await.clone();
    Json(serde_json::json!({
        "ok": true,
        "name": "koe-tts-panel",
        "version": env!("CARGO_PKG_VERSION"),
        "bind_addr": state.bound_addr,
        "base_url": cfg.base_http_url(),
        "data_dir": state.paths.root.to_string_lossy(),
        "engines": {
            "mili_loaded": state.engines.is_mili_loaded(),
            "chibi_loaded": state.engines.is_chibi_loaded(),
            "piper_loaded_count": state.engines.piper_loaded_count(),
        },
        "models": models,
        "download": download,
    }))
}

async fn list_models() -> impl IntoResponse {
    let ids = ["koe-auto", "mili-tts-zh-en", "chibi-tts-ja", "piper-multilingual", "mimo-v2.5-tts", "tts-1"];
    let data: Vec<_> = ids
        .iter()
        .map(|id| {
            serde_json::json!({
                "id": id,
                "object": "model",
                "owned_by": "koe-tts-panel"
            })
        })
        .collect();
    Json(serde_json::json!({
        "object": "list",
        "data": data
    }))
}

async fn list_voices(State(state): State<AppState>) -> impl IntoResponse {
    let cfg = state.config.read().await.clone();
    let voices = state.engines.list_voices();
    Json(serde_json::json!({
        "voices": voices,
        "aliases": cfg.voice_aliases,
        "defaults": {
            "zh_en": cfg.default_zh_en_voice,
            "ja": cfg.default_ja_voice
        }
    }))
}

// --- OpenAI TTS API: POST /v1/audio/speech ---

#[derive(Deserialize)]
struct OpenAiSpeechRequest {
    #[allow(dead_code)]
    model: Option<String>,
    input: String,
    voice: Option<String>,
    language: Option<String>,
    response_format: Option<String>,
    speed: Option<f32>,
}

fn extract_lang_hint(headers: &HeaderMap, body_lang: Option<&str>) -> Option<String> {
    if let Some(l) = body_lang.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(l.to_string());
    }
    headers
        .get("x-koe-lang")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

async fn openai_speech(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<OpenAiSpeechRequest>,
) -> Response {
    let text = req.input.trim().to_string();
    if text.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "input text is empty");
    }
    let cfg = state.config.read().await.clone();
    let engines = Arc::clone(&state.engines);
    let voice = req.voice.clone();
    let lang_hint = extract_lang_hint(&headers, req.language.as_deref());
    let speed = req.speed;
    let resp_fmt = req
        .response_format
        .as_deref()
        .unwrap_or("wav")
        .trim()
        .to_ascii_lowercase();
    let want_pcm = resp_fmt == "pcm";
    let want_mp3 = resp_fmt == "mp3";
    let want_opus = resp_fmt == "opus" || resp_fmt == "ogg";

    let result = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        let mut all_samples = Vec::new();
        let (target, used_voice) = engines.synthesize_stream_with_lang(
            &text,
            voice.as_deref(),
            lang_hint.as_deref(),
            speed,
            &cfg,
            &cancel,
            |chunk| {
                all_samples.extend_from_slice(&chunk);
                Ok(())
            },
        )?;
        let bytes = if want_pcm {
            f32_to_pcm16_le(&all_samples)
        } else if want_mp3 {
            encode_mp3_from_f32(&all_samples, SAMPLE_RATE)?
        } else if want_opus {
            encode_opus_from_f32(&all_samples, SAMPLE_RATE)?
        } else {
            encode_wav_from_f32(&all_samples, SAMPLE_RATE)
        };
        Ok::<_, String>((bytes, target, used_voice))
    })
    .await;

    match result {
        Ok(Ok((bytes, target, used_voice))) => {
            let mut headers = HeaderMap::new();
            let ct = if want_pcm {
                "audio/pcm"
            } else if want_mp3 {
                "audio/mpeg"
            } else if want_opus {
                "audio/ogg"
            } else {
                "audio/wav"
            };
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
            if let Ok(v) = HeaderValue::from_str(route_name(target)) {
                headers.insert("x-koe-engine", v);
            }
            if let Ok(v) = HeaderValue::from_str(&used_voice) {
                headers.insert("x-koe-voice", v);
            }
            (StatusCode::OK, headers, bytes).into_response()
        }
        Ok(Err(msg)) => json_error(StatusCode::BAD_REQUEST, &msg),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("worker error: {e}")),
    }
}

// --- MiMo TTS Wire-Compatible API: POST /v1/chat/completions ---

#[derive(Deserialize)]
struct MimoRequest {
    model: Option<String>,
    messages: Vec<MimoMessage>,
    audio: Option<MimoAudio>,
    #[serde(default)]
    stream: bool,
    speed: Option<f32>,
    language: Option<String>,
}

#[derive(Deserialize)]
struct MimoMessage {
    role: String,
    content: serde_json::Value,
}

#[derive(Deserialize)]
struct MimoAudio {
    format: Option<String>,
    voice: Option<String>,
}

fn extract_mimo_text(messages: &[MimoMessage]) -> String {
    // Prefer the last `assistant` message (matches dsh-mimo-speak, pot-mimo-tts, bob-mimo-tts).
    let chosen = messages
        .iter()
        .rev()
        .find(|m| m.role.eq_ignore_ascii_case("assistant"))
        .or_else(|| messages.last());
    let Some(msg) = chosen else {
        return String::new();
    };
    match &msg.content {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

struct CancelOnDrop(Arc<AtomicBool>);
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

async fn mimo_chat_completions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<MimoRequest>,
) -> Response {
    let text = extract_mimo_text(&req.messages);
    if text.trim().is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "no speakable text in messages");
    }
    let lang_hint = extract_lang_hint(&headers, req.language.as_deref());

    let raw_voice = req.audio.as_ref().and_then(|a| a.voice.clone());
    if let Some(ref v) = raw_voice
        && v.starts_with("data:")
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            "koe-tts-panel is pure offline and does not support MiMo cloud voice-clone data URIs; switch baseUrl back to MiMo official API for voice cloning.",
        );
    }

    let format = req
        .audio
        .as_ref()
        .and_then(|a| a.format.clone())
        .unwrap_or_else(|| "wav".into());
    let model_name = req.model.unwrap_or_else(|| "koe-local-tts".into());
    let cfg = state.config.read().await.clone();
    let engines = Arc::clone(&state.engines);

    if req.stream {
        // Streaming SSE mode: emits 24 kHz 16-bit mono raw PCM base64 deltas per sentence,
        // automatically cancelling remaining synthesis if the client disconnects (e.g. Esc in DSH).
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(16);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let speed = req.speed;
        let lang_hint_stream = lang_hint.clone();

        tokio::task::spawn_blocking(move || {
            let res = engines.synthesize_stream_with_lang(
                &text,
                raw_voice.as_deref(),
                lang_hint_stream.as_deref(),
                speed,
                &cfg,
                &cancel_worker,
                |chunk| {
                    let pcm = f32_to_pcm16_le(&chunk);
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&pcm);
                    let payload = serde_json::json!({
                        "id": "koe-stream",
                        "object": "chat.completion.chunk",
                        "model": model_name,
                        "choices": [{
                            "index": 0,
                            "delta": { "audio": { "data": b64 } },
                            "finish_reason": null
                        }]
                    });
                    if tx
                        .blocking_send(Ok(Event::default().data(payload.to_string())))
                        .is_err()
                    {
                        cancel_worker.store(true, Ordering::Relaxed);
                        return Err("client disconnected".into());
                    }
                    Ok(())
                },
            );
            match res {
                Ok(_) => {
                    let _ = tx.blocking_send(Ok(Event::default().data("[DONE]")));
                }
                Err(msg) if msg == "cancelled" || msg == "client disconnected" => {}
                Err(msg) => {
                    let err_payload = serde_json::json!({
                        "error": { "message": msg }
                    });
                    let _ = tx.blocking_send(Ok(Event::default().data(err_payload.to_string())));
                }
            }
        });

        let guard = CancelOnDrop(cancel);
        let stream = tokio_stream::StreamExt::map(ReceiverStream::new(rx), move |item| {
            let _keep_guard_alive = &guard;
            item
        });
        return Sse::new(stream)
            .keep_alive(KeepAlive::default())
            .into_response();
    }

    // Non-streaming JSON mode (dsh-mimo-speak audition/file, pot-mimo-tts, bob-mimo-tts)
    let want_pcm = format.eq_ignore_ascii_case("pcm");
    let want_mp3 = format.eq_ignore_ascii_case("mp3");
    let want_opus = format.eq_ignore_ascii_case("opus") || format.eq_ignore_ascii_case("ogg");
    let out_fmt = if want_pcm {
        "pcm"
    } else if want_mp3 {
        "mp3"
    } else if want_opus {
        "opus"
    } else {
        "wav"
    };
    let speed = req.speed;
    let result = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        let mut all_samples = Vec::new();
        let (target, used_voice) = engines.synthesize_stream_with_lang(
            &text,
            raw_voice.as_deref(),
            lang_hint.as_deref(),
            speed,
            &cfg,
            &cancel,
            |chunk| {
                all_samples.extend_from_slice(&chunk);
                Ok(())
            },
        )?;
        let bytes = if want_pcm {
            f32_to_pcm16_le(&all_samples)
        } else if want_mp3 {
            encode_mp3_from_f32(&all_samples, SAMPLE_RATE)?
        } else if want_opus {
            encode_opus_from_f32(&all_samples, SAMPLE_RATE)?
        } else {
            encode_wav_from_f32(&all_samples, SAMPLE_RATE)
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Ok::<_, String>((b64, target, used_voice))
    })
    .await;

    match result {
        Ok(Ok((b64, target, used_voice))) => Json(serde_json::json!({
            "id": "koe-tts-local",
            "object": "chat.completion",
            "model": model_name,
            "koe_engine": route_name(target),
            "koe_voice": used_voice,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": null,
                    "audio": { "data": b64, "format": out_fmt }
                },
                "finish_reason": "stop"
            }]
        }))
        .into_response(),
        Ok(Err(msg)) => json_error(StatusCode::BAD_REQUEST, &msg),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("worker error: {e}")),
    }
}

// --- Panel Studio & Management APIs ---

#[derive(Deserialize)]
struct PanelSynthRequest {
    text: String,
    voice: Option<String>,
    speed: Option<f32>,
    format: Option<String>,
}

async fn panel_synthesize(
    State(state): State<AppState>,
    Json(req): Json<PanelSynthRequest>,
) -> Response {
    let text = req.text.trim().to_string();
    if text.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "请输入要合成的文本");
    }
    let fmt_norm = req
        .format
        .as_deref()
        .unwrap_or("wav")
        .trim()
        .to_ascii_lowercase();
    let want_mp3 = fmt_norm == "mp3";
    let want_opus = fmt_norm == "opus" || fmt_norm == "ogg";
    let cfg = state.config.read().await.clone();
    let engines = Arc::clone(&state.engines);
    let voice = req.voice.clone();
    let speed = req.speed;
    let started = Instant::now();

    let result = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        let mut all_samples = Vec::new();
        let (target, used_voice) =
            engines.synthesize_stream(&text, voice.as_deref(), speed, &cfg, &cancel, |chunk| {
                all_samples.extend_from_slice(&chunk);
                Ok(())
            })?;
        let audio_ms = ((all_samples.len() as f64) / (SAMPLE_RATE as f64) * 1000.0).round() as u64;
        let bytes = if want_mp3 {
            encode_mp3_from_f32(&all_samples, SAMPLE_RATE)?
        } else if want_opus {
            encode_opus_from_f32(&all_samples, SAMPLE_RATE)?
        } else {
            encode_wav_from_f32(&all_samples, SAMPLE_RATE)
        };
        Ok::<_, String>((bytes, audio_ms, target, used_voice))
    })
    .await;

    let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
    match result {
        Ok(Ok((bytes, audio_ms, target, used_voice))) => {
            let rtf = (audio_ms as f64) / (elapsed_ms as f64);
            let mut headers = HeaderMap::new();
            let ct = if want_mp3 {
                "audio/mpeg"
            } else if want_opus {
                "audio/ogg"
            } else {
                "audio/wav"
            };
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
            headers.insert(
                "x-koe-latency-ms",
                HeaderValue::from_str(&elapsed_ms.to_string()).unwrap(),
            );
            headers.insert(
                "x-koe-audio-ms",
                HeaderValue::from_str(&audio_ms.to_string()).unwrap(),
            );
            headers.insert(
                "x-koe-rtf",
                HeaderValue::from_str(&format!("{rtf:.1}")).unwrap(),
            );
            headers.insert(
                "x-koe-engine",
                HeaderValue::from_str(route_name(target)).unwrap(),
            );
            if let Ok(v) = HeaderValue::from_str(&used_voice) {
                headers.insert("x-koe-voice", v);
            }
            (StatusCode::OK, headers, bytes).into_response()
        }
        Ok(Err(msg)) => json_error(StatusCode::BAD_REQUEST, &msg),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("worker error: {e}")),
    }
}

#[derive(Deserialize)]
struct SrtSynthRequest {
    srt: String,
    voice: Option<String>,
    speed: Option<f32>,
    format: Option<String>,
    mode: Option<String>,
    #[serde(default)]
    fit_slot: bool,
}

fn encode_audio_by_fmt(samples: &[f32], fmt: &str) -> Result<Vec<u8>, String> {
    match fmt {
        "mp3" => encode_mp3_from_f32(samples, SAMPLE_RATE),
        "opus" => encode_opus_from_f32(samples, SAMPLE_RATE),
        _ => Ok(encode_wav_from_f32(samples, SAMPLE_RATE)),
    }
}

async fn panel_synthesize_srt(
    State(state): State<AppState>,
    Json(req): Json<SrtSynthRequest>,
) -> Response {
    let cues = match parse_srt(&req.srt) {
        Ok(c) => c,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, &e),
    };
    const MAX_SRT_CUES: usize = 500;
    if cues.len() > MAX_SRT_CUES {
        return json_error(
            StatusCode::BAD_REQUEST,
            "单次 SRT 字幕条目超过 500 条上限，请分段处理",
        );
    }

    let fmt = match req
        .format
        .as_deref()
        .unwrap_or("mp3")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" => "wav",
        "opus" | "ogg" => "opus",
        _ => "mp3",
    };
    let zip_mode = req
        .mode
        .as_deref()
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("zip"));
    let fit_slot = req.fit_slot && !zip_mode;
    let base_speed = req.speed.unwrap_or(1.0).clamp(0.5, 2.0);
    let voice = req.voice.clone();
    let cfg = state.config.read().await.clone();
    let engines = Arc::clone(&state.engines);
    let started = Instant::now();
    let cue_count = cues.len();

    let result = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        if zip_mode {
            let mut files = Vec::with_capacity(cues.len());
            let mut manifest = Vec::with_capacity(cues.len());
            let mut total_audio_ms = 0u64;
            for cue in &cues {
                let mut samples = Vec::new();
                let (target, used_voice) = engines.synthesize_stream(
                    &cue.text,
                    voice.as_deref(),
                    Some(base_speed),
                    &cfg,
                    &cancel,
                    |chunk| {
                        samples.extend_from_slice(&chunk);
                        Ok(())
                    },
                )?;
                let audio_ms =
                    ((samples.len() as f64) / (SAMPLE_RATE as f64) * 1000.0).round() as u64;
                total_audio_ms = total_audio_ms.saturating_add(audio_ms);
                let bytes = encode_audio_by_fmt(&samples, fmt)?;
                let filename = format!("{:04}.{fmt}", cue.index);
                files.push((filename.clone(), bytes));
                manifest.push(ZipCueEntry {
                    index: cue.index,
                    start_ms: cue.start_ms,
                    end_ms: cue.end_ms,
                    text: cue.text.clone(),
                    filename,
                    audio_ms,
                    engine: route_name(target).to_string(),
                    voice: used_voice,
                });
            }
            let archive = pack_cues_zip(&files, &manifest, fmt != "wav")?;
            Ok::<_, String>((archive, total_audio_ms))
        } else {
            let mut clips: Vec<(u64, Vec<f32>)> = Vec::with_capacity(cues.len());
            for (idx, cue) in cues.iter().enumerate() {
                let mut samples = Vec::new();
                engines.synthesize_stream(
                    &cue.text,
                    voice.as_deref(),
                    Some(base_speed),
                    &cfg,
                    &cancel,
                    |chunk| {
                        samples.extend_from_slice(&chunk);
                        Ok(())
                    },
                )?;
                if fit_slot {
                    let slot_end = match cues.get(idx + 1).map(|n| n.start_ms) {
                        Some(ns) if ns > cue.start_ms => ns,
                        _ => cue.end_ms,
                    };
                    let slot_ms = slot_end.saturating_sub(cue.start_ms);
                    let audio_ms = ((samples.len() as f64) / (SAMPLE_RATE as f64) * 1000.0) as u64;
                    if slot_ms >= 300 && audio_ms > (slot_ms * 11 / 10) {
                        let ratio = (audio_ms as f32) / (slot_ms as f32);
                        let faster = (base_speed * ratio).clamp(base_speed, 1.5);
                        if faster > base_speed + 0.03 {
                            let mut retry_samples = Vec::new();
                            if engines
                                .synthesize_stream(
                                    &cue.text,
                                    voice.as_deref(),
                                    Some(faster),
                                    &cfg,
                                    &cancel,
                                    |chunk| {
                                        retry_samples.extend_from_slice(&chunk);
                                        Ok(())
                                    },
                                )
                                .is_ok()
                                && !retry_samples.is_empty()
                            {
                                samples = retry_samples;
                            }
                        }
                    }
                }
                clips.push((cue.start_ms, samples));
            }
            let timeline = build_aligned_timeline(&clips, SAMPLE_RATE);
            let total_audio_ms =
                ((timeline.len() as f64) / (SAMPLE_RATE as f64) * 1000.0).round() as u64;
            let bytes = encode_audio_by_fmt(&timeline, fmt)?;
            Ok::<_, String>((bytes, total_audio_ms))
        }
    })
    .await;

    let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
    match result {
        Ok(Ok((bytes, audio_ms))) => {
            let mut headers = HeaderMap::new();
            let ct = if zip_mode {
                "application/zip"
            } else if fmt == "mp3" {
                "audio/mpeg"
            } else if fmt == "opus" {
                "audio/ogg"
            } else {
                "audio/wav"
            };
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
            headers.insert(
                "x-koe-cues",
                HeaderValue::from_str(&cue_count.to_string()).unwrap(),
            );
            headers.insert(
                "x-koe-audio-ms",
                HeaderValue::from_str(&audio_ms.to_string()).unwrap(),
            );
            headers.insert(
                "x-koe-latency-ms",
                HeaderValue::from_str(&elapsed_ms.to_string()).unwrap(),
            );
            (StatusCode::OK, headers, bytes).into_response()
        }
        Ok(Err(msg)) => json_error(StatusCode::BAD_REQUEST, &msg),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("worker error: {e}")),
    }
}

async fn get_config(State(state): State<AppState>) -> impl IntoResponse {
    let cfg = state.config.read().await.clone();
    Json(serde_json::json!({
        "config": cfg,
        "auto_start": crate::autostart::is_enabled(),
        "data_dir": state.paths.root.to_string_lossy(),
        "bound_addr": state.bound_addr
    }))
}

#[derive(Deserialize)]
struct AutoStartRequest {
    enabled: bool,
}

async fn set_autostart(Json(req): Json<AutoStartRequest>) -> Response {
    match crate::autostart::set_enabled(req.enabled) {
        Ok(()) => Json(serde_json::json!({
            "ok": true,
            "auto_start": crate::autostart::is_enabled()
        }))
        .into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn update_config(
    State(state): State<AppState>,
    Json(mut new_cfg): Json<AppConfig>,
) -> Response {
    new_cfg.sanitize();
    if let Err(e) = new_cfg.validate_network_exposure() {
        return json_error(StatusCode::BAD_REQUEST, &e);
    }
    let old = state.config.read().await.clone();
    // Preserve any unknown fields from `config.toml` that the UI payload did not echo back.
    for (k, v) in &old.extra {
        new_cfg.extra.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let restart_required =
        old.host != new_cfg.host || old.port != new_cfg.port || old.allow_remote != new_cfg.allow_remote;
    if let Err(e) = new_cfg.save(&state.paths.config_file) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    *state.config.write().await = new_cfg.clone();
    state.notify_config_changed();
    Json(serde_json::json!({
        "ok": true,
        "restart_required": restart_required,
        "config": new_cfg
    }))
    .into_response()
}

async fn get_models(State(state): State<AppState>) -> impl IntoResponse {
    let models = inspect_engine_statuses(&state.paths);
    let download = state.download.read().await.clone();
    let cfg = state.config.read().await.clone();
    Json(serde_json::json!({
        "models": models,
        "download": download,
        "hf_mirror": cfg.hf_mirror,
        "data_dir": state.paths.models_dir.to_string_lossy()
    }))
}

#[derive(Deserialize)]
struct DownloadRequest {
    target: Option<String>,
    mirror: Option<String>,
}

async fn trigger_download(
    State(state): State<AppState>,
    Json(req): Json<DownloadRequest>,
) -> Response {
    {
        let prog = state.download.read().await;
        if prog.active {
            return json_error(StatusCode::CONFLICT, "已有模型下载任务正在进行中");
        }
    }

    let target = req.target.unwrap_or_else(|| "all".into());
    let mirror = match req.mirror {
        Some(m) if !m.trim().is_empty() => {
            // Persist preferred mirror in config.toml
            let mut cfg = state.config.write().await;
            cfg.hf_mirror = m.trim().to_string();
            let _ = cfg.save(&state.paths.config_file);
            cfg.hf_mirror.clone()
        }
        _ => state.config.read().await.hf_mirror.clone(),
    };

    let paths = state.paths.clone();
    let progress = Arc::clone(&state.download);
    let engines = Arc::clone(&state.engines);
    let target_clone = target.clone();

    tokio::spawn(async move {
        if download_models(&paths, &target_clone, &mirror, Some(progress), false)
            .await
            .is_ok()
        {
            let _ = tokio::task::spawn_blocking(move || engines.reload_all()).await;
        }
    });

    Json(serde_json::json!({
        "ok": true,
        "started": true,
        "target": target
    }))
    .into_response()
}

async fn remove_engine_models(
    State(state): State<AppState>,
    AxumPath(engine): AxumPath<String>,
) -> Response {
    state.engines.unload_engine(&engine);
    match delete_engine_models(&state.paths, &engine) {
        Ok(removed) => Json(serde_json::json!({ "ok": true, "removed": removed })).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn get_dict(State(state): State<AppState>, AxumPath(lang): AxumPath<String>) -> Response {
    match state.engines.read_dict(&lang) {
        Ok(content) => Json(serde_json::json!({ "lang": lang, "content": content })).into_response(),
        Err(e) => json_error(StatusCode::BAD_REQUEST, &e),
    }
}

#[derive(Deserialize)]
struct PutDictRequest {
    content: String,
}

async fn put_dict(
    State(state): State<AppState>,
    AxumPath(lang): AxumPath<String>,
    Json(req): Json<PutDictRequest>,
) -> Response {
    let engines = Arc::clone(&state.engines);
    let lang_c = lang.clone();
    let content = req.content;
    let res = tokio::task::spawn_blocking(move || engines.update_dict(&lang_c, &content)).await;
    match res {
        Ok(Ok(entries)) => {
            Json(serde_json::json!({ "ok": true, "lang": lang, "entries": entries })).into_response()
        }
        Ok(Err(e)) => json_error(StatusCode::BAD_REQUEST, &e),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("worker error: {e}")),
    }
}

async fn reload_engines(State(state): State<AppState>) -> Response {
    let engines = Arc::clone(&state.engines);
    let res = tokio::task::spawn_blocking(move || {
        engines.reload_all()?;
        Ok::<_, String>(engines.list_voices())
    })
    .await;
    match res {
        Ok(Ok(voices)) => Json(serde_json::json!({ "ok": true, "voices": voices })).into_response(),
        Ok(Err(e)) => json_error(StatusCode::BAD_REQUEST, &e),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("worker error: {e}")),
    }
}

async fn open_data_dir(State(state): State<AppState>) -> Response {
    let _ = state.paths.ensure_dirs();
    match open::that(&state.paths.root) {
        Ok(_) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("failed to open dir: {e}")),
    }
}

#[derive(Deserialize)]
struct OpenUrlRequest {
    url: String,
}

async fn open_external_url(Json(req): Json<OpenUrlRequest>) -> Response {
    let url = req.url.trim();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return json_error(StatusCode::BAD_REQUEST, "only http(s) URLs are allowed");
    }
    match open::that(url) {
        Ok(_) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("failed to open URL: {e}")),
    }
}

async fn get_update_status(State(state): State<AppState>) -> impl IntoResponse {
    let progress = state.update.read().await.clone();
    Json(serde_json::json!({
        "current_version": env!("CARGO_PKG_VERSION"),
        "expected_asset": expected_asset_name(),
        "releases_url": RELEASES_PAGE_URL,
        "progress": progress,
    }))
}

async fn trigger_update_check(State(state): State<AppState>) -> Response {
    match check_for_updates(&state.update).await {
        Ok(res) => Json(serde_json::json!({
            "ok": true,
            "result": res,
        }))
        .into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, &e),
    }
}

async fn trigger_update_install(State(state): State<AppState>) -> Response {
    {
        let prog = state.update.read().await;
        if prog.active || prog.stage == "restarting" {
            return json_error(StatusCode::CONFLICT, "已有更新任务正在进行中");
        }
    }

    let progress = Arc::clone(&state.update);
    let update_mirror = state.config.read().await.update_mirror.clone();
    let state_for_exit = state.clone();
    let on_exit: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        state_for_exit.request_shutdown();
    });

    tokio::spawn(async move {
        let _ = download_and_install_update(progress, update_mirror, on_exit).await;
    });

    Json(serde_json::json!({
        "ok": true,
        "started": true
    }))
    .into_response()
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    error: ErrorDetail<'a>,
}

#[derive(Serialize)]
struct ErrorDetail<'a> {
    message: &'a str,
}

fn json_error(status: StatusCode, msg: &str) -> Response {
    (
        status,
        Json(ErrorEnvelope {
            error: ErrorDetail { message: msg },
        }),
    )
        .into_response()
}

const fn route_name(target: RouteTarget) -> &'static str {
    match target {
        RouteTarget::Mili => "mili",
        RouteTarget::Chibi => "chibi",
        RouteTarget::Piper => "piper",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_mimo_text_prefers_last_assistant_and_handles_parts() {
        let msgs = vec![
            MimoMessage {
                role: "user".into(),
                content: serde_json::json!("开心"),
            },
            MimoMessage {
                role: "assistant".into(),
                content: serde_json::json!("第一句"),
            },
            MimoMessage {
                role: "assistant".into(),
                content: serde_json::json!([
                    {"type": "text", "text": "你好"},
                    {"type": "text", "text": "世界"}
                ]),
            },
        ];
        assert_eq!(extract_mimo_text(&msgs), "你好\n世界");

        let only_user = vec![MimoMessage {
            role: "user".into(),
            content: serde_json::json!("fallback text"),
        }];
        assert_eq!(extract_mimo_text(&only_user), "fallback text");
        assert_eq!(extract_mimo_text(&[]), "");
    }

    #[test]
    fn origin_and_panel_token_guard_blocks_foreign_sites_and_missing_tokens() {
        let addr = "127.0.0.1:18765";
        let token = "a".repeat(64);

        // Foreign Origin rejected
        let mut evil = HeaderMap::new();
        evil.insert(header::ORIGIN, HeaderValue::from_static("https://evil.example"));
        evil.insert("x-koe-token", HeaderValue::from_str(&token).unwrap());
        assert_eq!(
            verify_panel_headers(&evil, addr, &token).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        // Cross-site Sec-Fetch-Site rejected even without Origin
        let mut cross_site = HeaderMap::new();
        cross_site.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        cross_site.insert("x-koe-token", HeaderValue::from_str(&token).unwrap());
        assert_eq!(
            verify_panel_headers(&cross_site, addr, &token).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        // Missing or wrong token rejected even for same-origin
        let mut no_tok = HeaderMap::new();
        no_tok.insert(header::ORIGIN, HeaderValue::from_static("http://127.0.0.1:18765"));
        assert_eq!(
            verify_panel_headers(&no_tok, addr, &token).unwrap_err().0,
            StatusCode::UNAUTHORIZED
        );

        // Same-origin + valid token accepted
        let mut ok = HeaderMap::new();
        ok.insert(header::ORIGIN, HeaderValue::from_static("http://localhost:18765"));
        ok.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        ok.insert("x-koe-token", HeaderValue::from_str(&token).unwrap());
        assert!(verify_panel_headers(&ok, addr, &token).is_ok());
    }

    #[test]
    fn trusted_app_origins_only_match_tauri_webviews() {
        let mut pot_win = HeaderMap::new();
        pot_win.insert(header::ORIGIN, HeaderValue::from_static("https://tauri.localhost"));
        assert_eq!(
            trusted_app_origin(&pot_win).as_deref(),
            Some("https://tauri.localhost")
        );

        let mut pot_mac = HeaderMap::new();
        pot_mac.insert(header::ORIGIN, HeaderValue::from_static("tauri://localhost"));
        assert!(trusted_app_origin(&pot_mac).is_some());

        // Pot on Windows (`--disable-web-security`) omits Origin but sends Referer + Sec-Fetch-Site
        let mut pot_dws = HeaderMap::new();
        pot_dws.insert(
            header::REFERER,
            HeaderValue::from_static("https://tauri.localhost/"),
        );
        pot_dws.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert_eq!(
            trusted_app_origin(&pot_dws).as_deref(),
            Some("https://tauri.localhost")
        );

        // Foreign Origin must NOT be bypassed by a Referer header
        let mut spoof = HeaderMap::new();
        spoof.insert(header::ORIGIN, HeaderValue::from_static("https://evil.example"));
        spoof.insert(
            header::REFERER,
            HeaderValue::from_static("https://tauri.localhost/"),
        );
        assert!(trusted_app_origin(&spoof).is_none());

        // Prefix-spoofed Referer must not match
        let mut bad_ref = HeaderMap::new();
        bad_ref.insert(
            header::REFERER,
            HeaderValue::from_static("https://tauri.localhost.evil.example/"),
        );
        assert!(trusted_app_origin(&bad_ref).is_none());

        for evil in [
            "https://evil.example",
            "https://tauri.localhost.evil.example",
            "http://localhost:3000",
            "null",
        ] {
            let mut h = HeaderMap::new();
            h.insert(header::ORIGIN, HeaderValue::from_str(evil).unwrap());
            assert!(trusted_app_origin(&h).is_none(), "{evil} must not be trusted");
        }
        assert!(trusted_app_origin(&HeaderMap::new()).is_none());
    }

    #[test]
    fn remote_bearer_token_validation_works() {
        let api_tok = "lan-secret-token";
        let panel_tok = "panel-token-xyz";

        let empty = HeaderMap::new();
        assert_eq!(
            verify_remote_api_token(&empty, api_tok, panel_tok).unwrap_err().0,
            StatusCode::UNAUTHORIZED
        );

        let mut bearer = HeaderMap::new();
        bearer.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer lan-secret-token"),
        );
        assert!(verify_remote_api_token(&bearer, api_tok, panel_tok).is_ok());

        let mut apikey = HeaderMap::new();
        apikey.insert("api-key", HeaderValue::from_static("lan-secret-token"));
        assert!(verify_remote_api_token(&apikey, api_tok, panel_tok).is_ok());
    }
}
