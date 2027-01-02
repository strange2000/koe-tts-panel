pub mod aligned;
pub mod bilingual;
pub mod chibi;
pub mod kokoro;
pub mod mili;
pub mod onnx_rt;

use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use serde::Serialize;

use crate::config::AppConfig;
use crate::engine::chibi::{ChibiJaEngine, parse_ja_user_words};
use crate::engine::kokoro::{KOKORO_MODEL_FILENAME, KokoroEngine, kokoro_voice_info, scan_voice_ids};
use crate::engine::mili::MiliEngine;
use crate::paths::AppPaths;

#[derive(Clone, Debug, Serialize)]
pub struct VoiceInfo {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub languages: Vec<String>,
    pub gender: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteTarget {
    Mili,
    Chibi,
    Kokoro,
}

/// Strips leading `<style>...</style>` tags emitted by `dsh-mimo-speak`.
pub fn strip_style_tags(input: &str) -> String {
    let mut s = input.trim();
    loop {
        if let Some(rest) = s.strip_prefix("<style>")
            && let Some(end) = rest.find("</style>")
        {
            s = rest[end + "</style>".len()..].trim_start();
            continue;
        }
        break;
    }
    s.to_string()
}

/// Detects Japanese text by checking for Hiragana or Katakana characters.
pub fn contains_japanese_kana(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x31F0..=0x31FF // Katakana Phonetic Extensions
            | 0xFF65..=0xFF9F // Halfwidth Katakana
        )
    })
}

pub struct EngineManager {
    paths: AppPaths,
    mili: RwLock<Option<Arc<MiliEngine>>>,
    chibi: RwLock<Option<Arc<ChibiJaEngine>>>,
    kokoro: RwLock<Option<Arc<KokoroEngine>>>,
}

impl EngineManager {
    pub fn new(paths: AppPaths) -> Self {
        let mgr = Self {
            paths,
            mili: RwLock::new(None),
            chibi: RwLock::new(None),
            kokoro: RwLock::new(None),
        };
        // Eagerly try loading `mili` if already downloaded; `chibi` & `kokoro` stay lazy until needed.
        let _ = mgr.ensure_mili();
        mgr
    }

    pub fn ensure_mili(&self) -> Result<Arc<MiliEngine>, String> {
        if let Some(existing) = self.mili.read().unwrap().as_ref() {
            return Ok(Arc::clone(existing));
        }
        let loaded = Arc::new(MiliEngine::load(&self.paths)?);
        *self.mili.write().unwrap() = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    pub fn ensure_chibi(&self) -> Result<Arc<ChibiJaEngine>, String> {
        if let Some(existing) = self.chibi.read().unwrap().as_ref() {
            return Ok(Arc::clone(existing));
        }
        let loaded = Arc::new(ChibiJaEngine::load(&self.paths)?);
        *self.chibi.write().unwrap() = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    pub fn ensure_kokoro(&self) -> Result<Arc<KokoroEngine>, String> {
        if let Some(existing) = self.kokoro.read().unwrap().as_ref() {
            return Ok(Arc::clone(existing));
        }
        let loaded = Arc::new(KokoroEngine::load(&self.paths)?);
        *self.kokoro.write().unwrap() = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    pub fn is_mili_loaded(&self) -> bool {
        self.mili.read().unwrap().is_some()
    }

    pub fn is_chibi_loaded(&self) -> bool {
        self.chibi.read().unwrap().is_some()
    }

    pub fn is_kokoro_loaded(&self) -> bool {
        self.kokoro.read().unwrap().is_some()
    }

    pub fn unload_engine(&self, engine: &str) {
        match engine {
            "mili" => *self.mili.write().unwrap() = None,
            "chibi" => *self.chibi.write().unwrap() = None,
            "kokoro" => *self.kokoro.write().unwrap() = None,
            _ => {
                *self.mili.write().unwrap() = None;
                *self.chibi.write().unwrap() = None;
                *self.kokoro.write().unwrap() = None;
            }
        }
    }

    /// Hot-reloads models, `.film.gguf` voice adapters, Kokoro `.bin` voices, and all user pronunciation dictionaries.
    pub fn reload_all(&self) -> Result<(), String> {
        *self.mili.write().unwrap() = None;
        *self.chibi.write().unwrap() = None;
        *self.kokoro.write().unwrap() = None;
        // Re-load mili immediately if present; chibi remains lazy-loaded on next Japanese call.
        if self
            .paths
            .mili_dir
            .join("mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf")
            .exists()
        {
            self.ensure_mili()?;
        }
        Ok(())
    }

    pub fn list_voices(&self) -> Vec<VoiceInfo> {
        let mut voices = Vec::new();
        if let Ok(m) = self.ensure_mili() {
            voices.extend(m.voices());
        }
        // List chibi voices without forcing heavy model load if not yet loaded,
        // or return exact voices if loaded / downloaded.
        if let Some(c) = self.chibi.read().unwrap().as_ref() {
            voices.extend(c.voices());
        } else if self.paths.chibi_dir.join("chibi-tts-int8.gguf").exists()
            && self.paths.chibi_dir.join("chibi-yomi-int4.gguf").exists()
        {
            voices.push(VoiceInfo {
                id: "mio".into(),
                name: "ミオ · Mio (日本語)".into(),
                engine: "chibi".into(),
                languages: vec!["ja".into()],
                gender: "female".into(),
            });
            voices.push(VoiceInfo {
                id: "yamato".into(),
                name: "ヤマト · Yamato (日本語)".into(),
                engine: "chibi".into(),
                languages: vec!["ja".into()],
                gender: "male".into(),
            });
        }
        // List Kokoro-82M HD voices lazily without forcing ONNX session load.
        if let Some(k) = self.kokoro.read().unwrap().as_ref() {
            voices.extend(k.voices());
        } else if self.paths.kokoro_dir.join(KOKORO_MODEL_FILENAME).exists()
            && onnx_rt::is_runtime_ready(&self.paths)
        {
            for id in scan_voice_ids(&self.paths.kokoro_voices_dir) {
                voices.push(kokoro_voice_info(&id));
            }
        }
        voices
    }

    pub fn update_dict(&self, lang: &str, content: &str) -> Result<usize, String> {
        self.paths
            .ensure_dirs()
            .map_err(|e| format!("failed to prepare dicts dir: {e}"))?;
        match lang {
            "zh" => {
                // Validate atomically via ZhFrontend before writing to disk.
                let mut probe = zh_frontend::ZhFrontend::new();
                let count = probe.replace_user_dict(content)?;
                fs::write(self.paths.zh_dict_path(), content)
                    .map_err(|e| format!("failed to save zh dict: {e}"))?;
                // Reload mili / kokoro engines to pick up new dictionary cleanly.
                if self.is_mili_loaded() {
                    *self.mili.write().unwrap() = Some(Arc::new(MiliEngine::load(&self.paths)?));
                }
                if self.is_kokoro_loaded() {
                    *self.kokoro.write().unwrap() = Some(Arc::new(KokoroEngine::load(&self.paths)?));
                }
                Ok(count)
            }
            "en" => {
                let mut probe = en_frontend::EnFrontend::new();
                let count = probe.replace_user_dict(content)?;
                fs::write(self.paths.en_dict_path(), content)
                    .map_err(|e| format!("failed to save en dict: {e}"))?;
                if self.is_mili_loaded() {
                    *self.mili.write().unwrap() = Some(Arc::new(MiliEngine::load(&self.paths)?));
                }
                if self.is_kokoro_loaded() {
                    *self.kokoro.write().unwrap() = Some(Arc::new(KokoroEngine::load(&self.paths)?));
                }
                Ok(count)
            }
            "ja" => {
                let _ = parse_ja_user_words(content)?;
                let count = content
                    .lines()
                    .filter(|l| {
                        let t = l.trim();
                        !t.is_empty() && !t.starts_with('#') && !t.starts_with("chibi-yomi-words")
                    })
                    .count();
                fs::write(self.paths.ja_dict_path(), content)
                    .map_err(|e| format!("failed to save ja dict: {e}"))?;
                if self.is_chibi_loaded() {
                    *self.chibi.write().unwrap() =
                        Some(Arc::new(ChibiJaEngine::load(&self.paths)?));
                }
                Ok(count)
            }
            other => Err(format!("unsupported dictionary language: {other}")),
        }
    }

    pub fn read_dict(&self, lang: &str) -> Result<String, String> {
        let p = match lang {
            "zh" => self.paths.zh_dict_path(),
            "en" => self.paths.en_dict_path(),
            "ja" => self.paths.ja_dict_path(),
            other => return Err(format!("unsupported dictionary language: {other}")),
        };
        if p.exists() {
            fs::read_to_string(&p).map_err(|e| format!("failed to read {}: {e}", p.display()))
        } else {
            Ok(String::new())
        }
    }

    /// Resolves `(RouteTarget, concrete_voice_id)` from caller voice name, text, and config aliases.
    pub fn resolve_route(&self, raw_voice: Option<&str>, text: &str, cfg: &AppConfig) -> (RouteTarget, String) {
        let requested = raw_voice.unwrap_or("").trim();
        let mapped = if requested.is_empty() {
            "auto".to_string()
        } else if let Some(alias) = cfg.voice_aliases.get(requested) {
            alias.clone()
        } else {
            requested.to_string()
        };

        let is_ja_text = contains_japanese_kana(text);
        let chibi_available = self.paths.chibi_dir.join("chibi-tts-int8.gguf").exists()
            && self.paths.chibi_dir.join("chibi-yomi-int4.gguf").exists();

        // Explicit Japanese voices
        if matches!(mapped.as_str(), "mio" | "yamato") {
            return (RouteTarget::Chibi, mapped);
        }

        // Auto routing: Japanese text goes to chibi-tts if downloaded
        if (mapped == "auto" || mapped == "default") && is_ja_text && chibi_available {
            return (RouteTarget::Chibi, cfg.default_ja_voice.clone());
        }

        // If caller picked a male/female MiMo preset while speaking Japanese, adapt gender to chibi!
        if is_ja_text && chibi_available {
            let ja_voice = if matches!(mapped.as_str(), "luchuan") {
                "yamato"
            } else {
                cfg.default_ja_voice.as_str()
            };
            return (RouteTarget::Chibi, ja_voice.to_string());
        }

        // Explicit Kokoro-82M HD voices (either loaded or present as `models/kokoro/voices/<id>.bin`)
        let is_kokoro_voice = self
            .kokoro
            .read()
            .unwrap()
            .as_ref()
            .is_some_and(|k| k.has_voice(&mapped))
            || self
                .paths
                .kokoro_voices_dir
                .join(format!("{mapped}.bin"))
                .is_file();
        if is_kokoro_voice && !is_ja_text {
            return (RouteTarget::Kokoro, mapped);
        }

        let zh_en_voice = if mapped == "auto" || mapped == "default" {
            cfg.default_zh_en_voice.clone()
        } else {
            mapped
        };
        (RouteTarget::Mili, zh_en_voice)
    }

    pub fn synthesize_stream<F>(
        &self,
        raw_text: &str,
        raw_voice: Option<&str>,
        speed: Option<f32>,
        cfg: &AppConfig,
        cancel: &AtomicBool,
        on_chunk: F,
    ) -> Result<(RouteTarget, String), String>
    where
        F: FnMut(Vec<f32>) -> Result<(), String>,
    {
        let text = strip_style_tags(raw_text);
        if text.is_empty() {
            return Err("text is empty".into());
        }
        let eff_speed = speed.unwrap_or(cfg.default_speed);
        let (target, voice) = self.resolve_route(raw_voice, &text, cfg);

        match target {
            RouteTarget::Mili => {
                let engine = self.ensure_mili().map_err(|e| {
                    format!("mili-tts engine not ready ({e}). Open panel or run `koe-tts-panel download`.")
                })?;
                engine.synthesize_stream(&text, &voice, eff_speed, cancel, on_chunk)?;
                Ok((RouteTarget::Mili, voice))
            }
            RouteTarget::Chibi => {
                let engine = self.ensure_chibi().map_err(|e| {
                    format!("chibi-tts Japanese engine not ready ({e}). Download Japanese models in panel.")
                })?;
                engine.synthesize_stream(&text, &voice, eff_speed, cancel, on_chunk)?;
                Ok((RouteTarget::Chibi, voice))
            }
            RouteTarget::Kokoro => {
                let engine = self.ensure_kokoro().map_err(|e| {
                    format!("Kokoro-82M HD engine not ready ({e}). Download Kokoro in Model Management.")
                })?;
                let used = engine.synthesize_stream(&text, &voice, Some(eff_speed), cancel, on_chunk)?;
                Ok((RouteTarget::Kokoro, used))
            }
        }
    }
}
