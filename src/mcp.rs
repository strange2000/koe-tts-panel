use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::AppConfig;
use crate::engine::EngineManager;
use crate::paths::AppPaths;
use crate::registry::inspect_engine_statuses;
use crate::wav::{SAMPLE_RATE, encode_mp3_from_f32, encode_opus_from_f32, encode_wav_from_f32};

const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

/// Runs a newline-delimited JSON-RPC 2.0 Model Context Protocol (MCP) server over stdio.
/// All diagnostics go to stderr/log file; stdout is strictly reserved for JSON-RPC frames.
pub fn run_mcp_stdio(paths: AppPaths, cfg: AppConfig) -> Result<(), String> {
    let engines = EngineManager::new(paths.clone());
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("failed reading stdin: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<JsonRpcRequest>(trimmed) {
            Ok(req) => handle_request(req, &paths, &cfg, &engines),
            Err(e) => Some(json_rpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {e}"),
            )),
        };
        if let Some(resp) = response {
            let serialized =
                serde_json::to_string(&resp).map_err(|e| format!("serialize error: {e}"))?;
            writeln!(out, "{serialized}").map_err(|e| format!("failed writing stdout: {e}"))?;
            out.flush().map_err(|e| format!("failed flushing stdout: {e}"))?;
        }
    }
    Ok(())
}

fn handle_request(
    req: JsonRpcRequest,
    paths: &AppPaths,
    cfg: &AppConfig,
    engines: &EngineManager,
) -> Option<Value> {
    // Notifications have no `id` and must not receive a response per JSON-RPC 2.0.
    let id = req.id?;

    match req.method.as_str() {
        "initialize" => {
            let requested = req
                .params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2024-11-05");
            let protocol = SUPPORTED_PROTOCOL_VERSIONS
                .iter()
                .copied()
                .find(|&v| v == requested)
                .unwrap_or("2024-11-05");
            Some(json_rpc_ok(
                id,
                json!({
                    "protocolVersion": protocol,
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    },
                    "serverInfo": {
                        "name": "koe-tts-panel",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": "Local offline multilingual TTS server powered by mili-tts (ZH/EN) and chibi-tts (JA). Call list_voices to inspect available voices and synthesize_speech to render WAV or MP3 audio offline."
                }),
            ))
        }
        "ping" => Some(json_rpc_ok(id, json!({}))),
        "tools/list" => Some(json_rpc_ok(id, json!({ "tools": tool_definitions() }))),
        "tools/call" => {
            let name = req
                .params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = match name {
                "list_voices" => tool_list_voices(paths, cfg, engines),
                "synthesize_speech" => tool_synthesize_speech(&args, cfg, engines),
                _ => return Some(json_rpc_error(id, -32602, &format!("Unknown tool: {name}"))),
            };
            Some(json_rpc_ok(id, result))
        }
        other => Some(json_rpc_error(
            id,
            -32601,
            &format!("Method not found: {other}"),
        )),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_voices",
            "description": "List available local offline TTS voices (Chinese, English, Japanese) and model download readiness.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "synthesize_speech",
            "description": "Synthesize text offline into a 24 kHz WAV or MP3 audio file (auto-routes Chinese/English to mili-tts and Japanese to chibi-tts), optionally playing it aloud or returning base64.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": {
                        "type": "string",
                        "description": "Text to synthesize (Chinese, English, mixed ZH/EN, or Japanese)."
                    },
                    "voice": {
                        "type": "string",
                        "description": "Voice ID or alias (e.g. 'auto', 'suqing', 'linxi', 'luchuan', 'mio'). Defaults to 'auto'."
                    },
                    "speed": {
                        "type": "number",
                        "description": "Speaking speed multiplier (0.5 to 2.0, default 1.0)."
                    },
                    "format": {
                        "type": "string",
                        "enum": ["wav", "mp3", "opus"],
                        "description": "Output audio format: 'wav' (default), 'mp3' (96 kbps pure-Rust MP3), or 'opus' (32 kbps pure-Rust Ogg Opus)."
                    },
                    "output_path": {
                        "type": "string",
                        "description": "Optional file path to save the synthesized audio. Defaults to a unique file in the OS temp directory."
                    },
                    "play": {
                        "type": "boolean",
                        "description": "If true, play the synthesized audio aloud on the host speakers."
                    },
                    "include_base64": {
                        "type": "boolean",
                        "description": "If true, include base64-encoded audio bytes in the tool response."
                    }
                },
                "required": ["text"],
                "additionalProperties": false
            }
        }
    ])
}

fn tool_list_voices(paths: &AppPaths, cfg: &AppConfig, engines: &EngineManager) -> Value {
    let payload = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": paths.root.to_string_lossy(),
        "defaults": {
            "zh_en": cfg.default_zh_en_voice,
            "ja": cfg.default_ja_voice
        },
        "engines": inspect_engine_statuses(paths),
        "voices": engines.list_voices()
    });
    mcp_tool_text(payload.to_string(), false)
}

fn tool_synthesize_speech(args: &Value, cfg: &AppConfig, engines: &EngineManager) -> Value {
    let text = args
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if text.is_empty() {
        return mcp_tool_text("Error: 'text' must be a non-empty string.".into(), true);
    }

    let voice = args
        .get("voice")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let speed = args.get("speed").and_then(Value::as_f64).map(|v| v as f32);
    let output_path_arg = args
        .get("output_path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let format_arg = args
        .get("format")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase());
    let ext = match format_arg.as_deref() {
        Some("mp3") => "mp3",
        Some("opus") => "opus",
        Some("wav") => "wav",
        Some(other) => {
            return mcp_tool_text(
                format!("Error: unsupported format '{other}', expected 'wav', 'mp3', or 'opus'."),
                true,
            );
        }
        None => {
            let lower = output_path_arg.map(|p| p.to_ascii_lowercase());
            if lower.as_deref().is_some_and(|p| p.ends_with(".mp3")) {
                "mp3"
            } else if lower
                .as_deref()
                .is_some_and(|p| p.ends_with(".opus") || p.ends_with(".ogg"))
            {
                "opus"
            } else {
                "wav"
            }
        }
    };
    let play = args.get("play").and_then(Value::as_bool).unwrap_or(false);
    let include_base64 = args
        .get("include_base64")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let cancel = AtomicBool::new(false);
    let mut all_samples = Vec::new();
    let (target, used_voice) =
        match engines.synthesize_stream(text, voice, speed, cfg, &cancel, |chunk| {
            all_samples.extend_from_slice(&chunk);
            Ok(())
        }) {
            Ok(v) => v,
            Err(e) => return mcp_tool_text(format!("Synthesis failed: {e}"), true),
        };

    let bytes = match ext {
        "mp3" => match encode_mp3_from_f32(&all_samples, SAMPLE_RATE) {
            Ok(mp3) => mp3,
            Err(e) => return mcp_tool_text(format!("MP3 encoding failed: {e}"), true),
        },
        "opus" => match encode_opus_from_f32(&all_samples, SAMPLE_RATE) {
            Ok(opus) => opus,
            Err(e) => return mcp_tool_text(format!("Opus encoding failed: {e}"), true),
        },
        _ => encode_wav_from_f32(&all_samples, SAMPLE_RATE),
    };

    let out_path = match output_path_arg {
        Some(p) => PathBuf::from(p),
        None => default_temp_output_path(ext),
    };
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        return mcp_tool_text(
            format!("Failed to create parent directory {}: {e}", parent.display()),
            true,
        );
    }
    if let Err(e) = std::fs::write(&out_path, &bytes) {
        return mcp_tool_text(format!("Failed to write {}: {e}", out_path.display()), true);
    }

    let mut play_error: Option<String> = None;
    let played = if play {
        match play_audio_file(&out_path, &all_samples, ext != "wav") {
            Ok(()) => true,
            Err(e) => {
                play_error = Some(e);
                false
            }
        }
    } else {
        false
    };

    let duration_sec = (all_samples.len() as f64) / (SAMPLE_RATE as f64);
    let mut result = json!({
        "ok": true,
        "path": out_path.to_string_lossy(),
        "format": ext,
        "bytes": bytes.len(),
        "sample_rate": SAMPLE_RATE,
        "duration_sec": (duration_sec * 100.0).round() / 100.0,
        "engine": format!("{target:?}").to_lowercase(),
        "voice": used_voice,
        "played": played
    });
    if let Some(err) = play_error {
        result["play_warning"] = Value::String(err);
    }
    if include_base64 {
        result["audio_base64"] =
            Value::String(base64::engine::general_purpose::STANDARD.encode(&bytes));
    }

    mcp_tool_text(result.to_string(), false)
}

fn default_temp_output_path(ext: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("koe-tts-{ts}-{}.{ext}", std::process::id()))
}

fn play_audio_file(path: &Path, samples: &[f32], is_compressed: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut temp_wav: Option<PathBuf> = None;
        let play_path = if is_compressed {
            let p = default_temp_output_path("wav");
            let wav = encode_wav_from_f32(samples, SAMPLE_RATE);
            std::fs::write(&p, wav)
                .map_err(|e| format!("failed writing temp wav for playback: {e}"))?;
            temp_wav = Some(p.clone());
            p
        } else {
            path.to_path_buf()
        };
        let status = Command::new("afplay")
            .arg(&play_path)
            .status()
            .map_err(|e| format!("failed to run afplay: {e}"))?;
        if let Some(tmp) = temp_wav {
            let _ = std::fs::remove_file(tmp);
        }
        if status.success() {
            Ok(())
        } else {
            Err(format!("afplay exited with {status}"))
        }
    }

    #[cfg(target_os = "windows")]
    {
        // `System.Media.SoundPlayer` plays WAV natively with zero external dependencies.
        let mut temp_wav: Option<PathBuf> = None;
        let wav_path = if is_compressed {
            let p = default_temp_output_path("wav");
            let wav = encode_wav_from_f32(samples, SAMPLE_RATE);
            std::fs::write(&p, wav).map_err(|e| format!("failed writing temp wav for playback: {e}"))?;
            temp_wav = Some(p.clone());
            p
        } else {
            path.to_path_buf()
        };
        let status = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "(New-Object System.Media.SoundPlayer $env:KOE_PLAY_PATH).PlaySync()",
            ])
            .env("KOE_PLAY_PATH", &wav_path)
            .status()
            .map_err(|e| format!("failed to run PowerShell audio player: {e}"))?;
        if let Some(tmp) = temp_wav {
            let _ = std::fs::remove_file(tmp);
        }
        if status.success() {
            Ok(())
        } else {
            Err(format!("PowerShell SoundPlayer exited with {status}"))
        }
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let mut temp_wav: Option<PathBuf> = None;
        let wav_path = if is_compressed {
            let p = default_temp_output_path("wav");
            let wav = encode_wav_from_f32(samples, SAMPLE_RATE);
            std::fs::write(&p, wav).map_err(|e| format!("failed writing temp wav for playback: {e}"))?;
            temp_wav = Some(p.clone());
            p
        } else {
            path.to_path_buf()
        };
        let res = Command::new("paplay")
            .arg(&wav_path)
            .status()
            .or_else(|_| Command::new("aplay").arg("-q").arg(&wav_path).status());
        if let Some(tmp) = temp_wav {
            let _ = std::fs::remove_file(tmp);
        }
        match res {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("audio player exited with {s}")),
            Err(e) => Err(format!("no Linux audio player (paplay/aplay) found: {e}")),
        }
    }
}

fn mcp_tool_text(text: String, is_error: bool) -> Value {
    json!({
        "content": [{
            "type": "text",
            "text": text
        }],
        "isError": is_error
    })
}

fn json_rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn json_rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> (AppPaths, AppConfig, EngineManager) {
        let root = std::env::temp_dir().join(format!("koe-mcp-test-{}", std::process::id()));
        let paths = AppPaths::resolve(Some(&root));
        let cfg = AppConfig::default();
        let engines = EngineManager::new(paths.clone());
        (paths, cfg, engines)
    }

    #[test]
    fn mcp_initialize_and_ping_handshake() {
        let (paths, cfg, engines) = test_ctx();
        let init = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(1)),
            method: "initialize".into(),
            params: json!({ "protocolVersion": "2025-03-26" }),
        };
        let resp = handle_request(init, &paths, &cfg, &engines).expect("init response");
        assert_eq!(resp["id"], json!(1));
        assert_eq!(resp["result"]["protocolVersion"], json!("2025-03-26"));
        assert_eq!(resp["result"]["serverInfo"]["name"], json!("koe-tts-panel"));

        let ping = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(2)),
            method: "ping".into(),
            params: json!({}),
        };
        let ping_resp = handle_request(ping, &paths, &cfg, &engines).expect("ping response");
        assert_eq!(ping_resp["result"], json!({}));
    }

    #[test]
    fn mcp_notification_produces_no_response() {
        let (paths, cfg, engines) = test_ctx();
        let notif = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: None,
            method: "notifications/initialized".into(),
            params: json!({}),
        };
        assert!(handle_request(notif, &paths, &cfg, &engines).is_none());
    }

    #[test]
    fn mcp_tools_list_and_error_handling() {
        let (paths, cfg, engines) = test_ctx();
        let list = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!("t1")),
            method: "tools/list".into(),
            params: json!({}),
        };
        let resp = handle_request(list, &paths, &cfg, &engines).expect("tools/list");
        let tools = resp["result"]["tools"].as_array().expect("tools array");
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["name"], json!("list_voices"));
        assert_eq!(tools[1]["name"], json!("synthesize_speech"));

        // Unknown method -> -32601
        let bad = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(9)),
            method: "does/not/exist".into(),
            params: json!({}),
        };
        let bad_resp = handle_request(bad, &paths, &cfg, &engines).expect("error response");
        assert_eq!(bad_resp["error"]["code"], json!(-32601));

        // synthesize_speech with empty text -> tool isError=true
        let empty = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(10)),
            method: "tools/call".into(),
            params: json!({ "name": "synthesize_speech", "arguments": { "text": "   " } }),
        };
        let empty_resp = handle_request(empty, &paths, &cfg, &engines).expect("tool error");
        assert_eq!(empty_resp["result"]["isError"], json!(true));
    }
}
