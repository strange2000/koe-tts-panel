use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tokio_stream::wrappers::ReceiverStream;
use tower_http::cors::{Any, CorsLayer};

use crate::config::AppConfig;
use crate::engine::{EngineManager, RouteTarget};
use crate::icons::{ICON_DARK_64_PNG, ICON_LIGHT_64_PNG, MONO_DAY_32_PNG, MONO_NIGHT_32_PNG};
use crate::paths::AppPaths;
use crate::registry::{
    DownloadProgress, SharedDownloadProgress, delete_engine_models, download_models,
    inspect_engine_statuses,
};
use crate::updater::{
    RELEASES_PAGE_URL, SharedUpdateProgress, UpdateProgress, check_for_updates,
    download_and_install_update, expected_asset_name,
};
use crate::wav::{SAMPLE_RATE, encode_wav_from_f32, f32_to_pcm16_le};

const INDEX_HTML: &str = include_str!("ui/index.html");

#[derive(Clone)]
pub struct AppState {
    pub paths: AppPaths,
    pub config: Arc<RwLock<AppConfig>>,
    pub engines: Arc<EngineManager>,
    pub download: SharedDownloadProgress,
    pub update: SharedUpdateProgress,
    pub bound_addr: String,
    pub on_config_changed: Arc<std::sync::RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>,
    pub on_shutdown_requested: Arc<std::sync::RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>,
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
            on_config_changed: Arc::new(std::sync::RwLock::new(None)),
            on_shutdown_requested: Arc::new(std::sync::RwLock::new(None)),
        }
    }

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
        if let Ok(guard) = self.on_config_changed.read() {
            if let Some(ref hook) = *guard {
                hook();
            }
        }
    }

    pub fn request_shutdown(&self) {
        if let Ok(guard) = self.on_shutdown_requested.read() {
            if let Some(ref hook) = *guard {
                hook();
            }
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/", get(serve_index))
        .route("/assets/icon-light.png", get(serve_icon_light))
        .route("/assets/icon-dark.png", get(serve_icon_dark))
        .route("/assets/mono-day.png", get(serve_mono_day))
        .route("/assets/mono-night.png", get(serve_mono_night))
        .route("/health", get(health))
        .route("/v1/models", get(list_models))
        .route("/v1/voices", get(list_voices))
        .route("/v1/audio/speech", post(openai_speech))
        .route("/v1/chat/completions", post(mimo_chat_completions))
        .route("/api/config", get(get_config).put(update_config))
        .route("/api/models", get(get_models))
        .route("/api/models/download", post(trigger_download))
        .route("/api/models/{engine}", delete(remove_engine_models))
        .route("/api/dicts/{lang}", get(get_dict).put(put_dict))
        .route("/api/reload", post(reload_engines))
        .route("/api/synthesize", post(panel_synthesize))
        .route("/api/open-data-dir", post(open_data_dir))
        .route("/api/open-url", post(open_external_url))
        .route("/api/update/status", get(get_update_status))
        .route("/api/update/check", post(trigger_update_check))
        .route("/api/update/install", post(trigger_update_install))
        .layer(cors)
        .with_state(state)
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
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
        },
        "models": models,
        "download": download,
    }))
}

async fn list_models() -> impl IntoResponse {
    let ids = ["koe-auto", "mili-tts-zh-en", "chibi-tts-ja", "mimo-v2.5-tts", "tts-1"];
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
    response_format: Option<String>,
    speed: Option<f32>,
}

async fn openai_speech(
    State(state): State<AppState>,
    Json(req): Json<OpenAiSpeechRequest>,
) -> Response {
    let text = req.input.trim().to_string();
    if text.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "input text is empty");
    }
    let cfg = state.config.read().await.clone();
    let engines = Arc::clone(&state.engines);
    let voice = req.voice.clone();
    let speed = req.speed;
    let want_pcm = req
        .response_format
        .as_deref()
        .map(|f| f.eq_ignore_ascii_case("pcm"))
        .unwrap_or(false);

    let result = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        let mut all_samples = Vec::new();
        let (target, used_voice) =
            engines.synthesize_stream(&text, voice.as_deref(), speed, &cfg, &cancel, |chunk| {
                all_samples.extend_from_slice(&chunk);
                Ok(())
            })?;
        let bytes = if want_pcm {
            f32_to_pcm16_le(&all_samples)
        } else {
            encode_wav_from_f32(&all_samples, SAMPLE_RATE)
        };
        Ok::<_, String>((bytes, target, used_voice))
    })
    .await;

    match result {
        Ok(Ok((bytes, target, used_voice))) => {
            let mut headers = HeaderMap::new();
            let ct = if want_pcm { "audio/pcm" } else { "audio/wav" };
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
    Json(req): Json<MimoRequest>,
) -> Response {
    let text = extract_mimo_text(&req.messages);
    if text.trim().is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "no speakable text in messages");
    }

    let raw_voice = req.audio.as_ref().and_then(|a| a.voice.clone());
    if let Some(ref v) = raw_voice {
        if v.starts_with("data:") {
            return json_error(
                StatusCode::BAD_REQUEST,
                "koe-tts-panel is pure offline and does not support MiMo cloud voice-clone data URIs; switch baseUrl back to MiMo official API for voice cloning.",
            );
        }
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

        tokio::task::spawn_blocking(move || {
            let res = engines.synthesize_stream(
                &text,
                raw_voice.as_deref(),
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
    let speed = req.speed;
    let result = tokio::task::spawn_blocking(move || {
        let cancel = AtomicBool::new(false);
        let mut all_samples = Vec::new();
        let (target, used_voice) = engines.synthesize_stream(
            &text,
            raw_voice.as_deref(),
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
                    "audio": { "data": b64 }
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
}

async fn panel_synthesize(
    State(state): State<AppState>,
    Json(req): Json<PanelSynthRequest>,
) -> Response {
    let text = req.text.trim().to_string();
    if text.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "请输入要合成的文本");
    }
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
        let wav = encode_wav_from_f32(&all_samples, SAMPLE_RATE);
        Ok::<_, String>((wav, audio_ms, target, used_voice))
    })
    .await;

    let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
    match result {
        Ok(Ok((wav, audio_ms, target, used_voice))) => {
            let rtf = (audio_ms as f64) / (elapsed_ms as f64);
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("audio/wav"));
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
            (StatusCode::OK, headers, wav).into_response()
        }
        Ok(Err(msg)) => json_error(StatusCode::BAD_REQUEST, &msg),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("worker error: {e}")),
    }
}

async fn get_config(State(state): State<AppState>) -> impl IntoResponse {
    let cfg = state.config.read().await.clone();
    Json(serde_json::json!({
        "config": cfg,
        "data_dir": state.paths.root.to_string_lossy(),
        "bound_addr": state.bound_addr
    }))
}

async fn update_config(
    State(state): State<AppState>,
    Json(mut new_cfg): Json<AppConfig>,
) -> Response {
    new_cfg.sanitize();
    let old = state.config.read().await.clone();
    let restart_required = old.host != new_cfg.host || old.port != new_cfg.port;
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
    let state_for_exit = state.clone();
    let on_exit: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        state_for_exit.request_shutdown();
    });

    tokio::spawn(async move {
        let _ = download_and_install_update(progress, on_exit).await;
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
    }
}
