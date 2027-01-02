pub mod aligned;
pub mod bilingual;
pub mod chibi;
pub mod mili;
pub mod onnx_rt;
pub mod piper;

use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use serde::Serialize;

use crate::config::AppConfig;
use crate::engine::chibi::{ChibiJaEngine, parse_ja_user_words};
use crate::engine::mili::MiliEngine;
use crate::engine::piper::{
    PiperManager, contains_korean_hangul, find_piper_spec, first_installed_piper_voice_for_lang,
};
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
    Piper,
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
    piper: PiperManager,
}

impl EngineManager {
    pub fn new(paths: AppPaths) -> Self {
        let piper = PiperManager::new(paths.clone());
        let mgr = Self {
            paths,
            mili: RwLock::new(None),
            chibi: RwLock::new(None),
            piper,
        };
        // Eagerly try loading `mili` if already downloaded; `chibi` & `piper` stay lazy until needed.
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

    pub fn is_mili_loaded(&self) -> bool {
        self.mili.read().unwrap().is_some()
    }

    pub fn is_chibi_loaded(&self) -> bool {
        self.chibi.read().unwrap().is_some()
    }

    pub fn piper_loaded_count(&self) -> usize {
        self.piper.loaded_count()
    }

    pub fn unload_engine(&self, engine: &str) {
        match engine {
            "mili" => *self.mili.write().unwrap() = None,
            "chibi" => *self.chibi.write().unwrap() = None,
            other if other.starts_with("piper") => self.piper.unload(other),
            _ => {
                *self.mili.write().unwrap() = None;
                *self.chibi.write().unwrap() = None;
                self.piper.unload("all");
            }
        }
    }

    /// Hot-reloads models, `.film.gguf` voice adapters, and all user pronunciation dictionaries.
    pub fn reload_all(&self) -> Result<(), String> {
        *self.mili.write().unwrap() = None;
        *self.chibi.write().unwrap() = None;
        self.piper.unload("all");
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
        voices.extend(self.piper.list_available_voices());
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
                // Reload mili engine to pick up new dictionary cleanly.
                if self.is_mili_loaded() {
                    *self.mili.write().unwrap() = Some(Arc::new(MiliEngine::load(&self.paths)?));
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
}

/// Detects CJK Unified Ideographs (Chinese Hanzi / Japanese Kanji).
pub fn contains_cjk_hanzi(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
        )
    })
}

/// Normalizes external language codes (e.g. `fr-FR`, `zh-Hans`, `pt_BR`, `es`, `ko`, `ja`, `en`)
/// passed via `X-Koe-Lang` or JSON `language` by clients like Bob / Pot.
pub fn normalize_lang_hint(raw: &str) -> Option<&'static str> {
    let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
    if norm.is_empty() || norm == "auto" {
        return None;
    }
    let prefix = norm.split('-').next().unwrap_or("");
    match prefix {
        "zh" | "cmn" | "yue" => Some("zh"),
        "en" => Some("en"),
        "ja" | "jp" => Some("ja"),
        "ko" | "kr" => Some("ko"),
        "fr" => Some("fr"),
        "es" | "spa" => Some("es"),
        "pt" | "por" => Some("pt"),
        _ => None,
    }
}

/// Lightweight pure-Rust Latin-script language detector for `fr` / `es` / `pt` vs `en`.
///
/// Only returns a language present in `installed_langs` when it clearly outscores English,
/// so English text is never misrouted even when Piper voices are installed.
pub fn detect_latin_language(text: &str, installed_langs: &[&str]) -> Option<&'static str> {
    if installed_langs.is_empty() || !text.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    let lower = text.to_lowercase();
    let mut fr_score: i32 = 0;
    let mut es_score: i32 = 0;
    let mut pt_score: i32 = 0;
    let mut en_score: i32 = 0;

    // 1. Distinctive diacritics & punctuation
    for c in lower.chars() {
        match c {
            '¿' | '¡' | 'ñ' => es_score += 5,
            'ã' | 'õ' => pt_score += 5,
            'œ' | 'æ' | 'è' | 'ë' | 'î' | 'ï' | 'ù' | 'û' => fr_score += 4,
            'ç' | 'à' | 'ê' | 'ô' => {
                fr_score += 2;
                pt_score += 2;
            }
            'â' => pt_score += 3,
            'á' | 'í' | 'ó' | 'ú' => {
                es_score += 2;
                pt_score += 1;
            }
            'é' => {
                fr_score += 1;
                es_score += 1;
                pt_score += 1;
            }
            _ => {}
        }
    }

    // French elision contractions (`l'`, `d'`, `qu'`, `c'`, `j'`, `n'`)
    for pat in ["l'", "d'", "qu'", "c'", "j'", "n'", "s'", "m'"] {
        if lower.contains(pat) {
            fr_score += 3;
        }
    }

    // 2. High-frequency closed-class words
    const FR_WORDS: &[&str] = &[
        "le", "la", "les", "des", "une", "un", "du", "est", "sont", "dans", "pour", "avec",
        "pas", "vous", "nous", "bonjour", "merci", "très", "tout", "mais", "qui", "que",
        "sur", "être", "avoir", "faire", "aujourd", "hui", "cette", "cet", "aux", "chez",
        "comme", "plus", "bien", "fait", "voix", "ordinateur",
    ];
    const ES_WORDS: &[&str] = &[
        "el", "los", "las", "una", "unos", "unas", "es", "son", "está", "están", "por",
        "para", "con", "pero", "como", "hola", "gracias", "muy", "todo", "también", "más",
        "qué", "donde", "cuando", "estoy", "estamos", "hace", "día", "buenos", "buenas",
        "ordenador", "voz", "sí", "esto", "esta", "este", "sin", "sobre",
    ];
    const PT_WORDS: &[&str] = &[
        "os", "as", "uma", "uns", "umas", "é", "são", "está", "estão", "não", "com", "para",
        "por", "mas", "como", "olá", "obrigado", "obrigada", "muito", "tudo", "também",
        "mais", "você", "vocês", "hoje", "estou", "estamos", "computador", "voz", "bom",
        "boa", "dia", "isso", "isto", "esse", "essa", "pelo", "pela", "dos", "das",
    ];
    const EN_WORDS: &[&str] = &[
        "the", "and", "is", "are", "was", "were", "have", "has", "had", "that", "this",
        "with", "from", "they", "your", "you", "for", "not", "but", "what", "when", "where",
        "hello", "thank", "thanks", "very", "just", "about", "would", "could", "should",
        "there", "their", "which", "been", "into", "will", "can", "how", "all", "our",
    ];

    for word in lower.split(|c: char| !c.is_alphabetic()) {
        if word.is_empty() {
            continue;
        }
        if FR_WORDS.contains(&word) {
            fr_score += 2;
        }
        if ES_WORDS.contains(&word) {
            es_score += 2;
        }
        if PT_WORDS.contains(&word) {
            pt_score += 2;
        }
        if EN_WORDS.contains(&word) {
            en_score += 2;
        }
    }

    let candidates = [("fr", fr_score), ("es", es_score), ("pt", pt_score)];
    let mut best: Option<(&'static str, i32)> = None;
    for (lang, score) in candidates {
        if !installed_langs.contains(&lang) {
            continue;
        }
        if score >= 3 && score >= en_score + 2 && best.is_none_or(|(_, b)| score > b) {
            best = Some((lang, score));
        }
    }
    best.map(|(lang, _)| lang)
}

impl EngineManager {
    /// Resolves `(RouteTarget, concrete_voice_id)` from caller voice name, text, and config aliases.
    pub fn resolve_route(&self, raw_voice: Option<&str>, text: &str, cfg: &AppConfig) -> (RouteTarget, String) {
        self.resolve_route_with_lang(raw_voice, text, None, cfg)
    }

    pub fn resolve_route_with_lang(
        &self,
        raw_voice: Option<&str>,
        text: &str,
        lang_hint: Option<&str>,
        cfg: &AppConfig,
    ) -> (RouteTarget, String) {
        let requested = raw_voice.unwrap_or("").trim();
        let mapped = if requested.is_empty() {
            "auto".to_string()
        } else if let Some(alias) = cfg.voice_aliases.get(requested) {
            alias.clone()
        } else {
            requested.to_string()
        };

        // Explicit Piper multilingual voices (piper_ko / piper_fr* / piper_es* / piper_pt*)
        if find_piper_spec(&mapped).is_some() {
            return (RouteTarget::Piper, mapped);
        }

        let is_auto = mapped == "auto" || mapped == "default";
        let chibi_available = self.paths.chibi_dir.join("chibi-tts-int8.gguf").exists()
            && self.paths.chibi_dir.join("chibi-yomi-int4.gguf").exists();

        // Explicit Japanese voices
        if matches!(mapped.as_str(), "mio" | "yamato") {
            return (RouteTarget::Chibi, mapped);
        }

        // 1. Explicit language hint from external clients (e.g. Bob / Pot `X-Koe-Lang` or JSON `language`)
        if is_auto && let Some(norm_lang) = lang_hint.and_then(normalize_lang_hint) {
            match norm_lang {
                "ko" | "fr" | "es" | "pt" => {
                    if let Some(vid) = first_installed_piper_voice_for_lang(&self.paths, norm_lang) {
                        return (RouteTarget::Piper, vid.to_string());
                    }
                }
                "ja" if chibi_available => {
                    return (RouteTarget::Chibi, cfg.default_ja_voice.clone());
                }
                "en" if cfg.japanglish_easter_egg && chibi_available => {
                    return (RouteTarget::Chibi, cfg.default_ja_voice.clone());
                }
                "zh" | "en" => {
                    return (RouteTarget::Mili, cfg.default_zh_en_voice.clone());
                }
                _ => {}
            }
        }

        // 2. Script-based auto-routing: Korean Hangul -> installed Piper KO voice
        if contains_korean_hangul(text)
            && let Some(ko_vid) = first_installed_piper_voice_for_lang(&self.paths, "ko")
        {
            return (RouteTarget::Piper, ko_vid.to_string());
        }

        // 3. Script-based auto-routing: Japanese Kana (covers pure JA AND JA + EN mixed!)
        let is_ja_text = contains_japanese_kana(text);
        if is_auto && is_ja_text && chibi_available {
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

        // 4. Latin-script language detection (FR / ES / PT) when caller is on `auto` and no CJK Hanzi
        let has_hanzi = contains_cjk_hanzi(text);
        if is_auto && !has_hanzi {
            let mut installed_latin = Vec::new();
            for lang in ["fr", "es", "pt"] {
                if first_installed_piper_voice_for_lang(&self.paths, lang).is_some() {
                    installed_latin.push(lang);
                }
            }
            if let Some(detected) = detect_latin_language(text, &installed_latin)
                && let Some(vid) = first_installed_piper_voice_for_lang(&self.paths, detected)
            {
                return (RouteTarget::Piper, vid.to_string());
            }

            // 5. Easter egg: route English text to Japanese `chibi-tts` for Japanglish pronunciation!
            if cfg.japanglish_easter_egg
                && chibi_available
                && text.chars().any(|c| c.is_ascii_alphabetic())
            {
                return (RouteTarget::Chibi, cfg.default_ja_voice.clone());
            }
        }

        let zh_en_voice = if is_auto {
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
        self.synthesize_stream_with_lang(raw_text, raw_voice, None, speed, cfg, cancel, on_chunk)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn synthesize_stream_with_lang<F>(
        &self,
        raw_text: &str,
        raw_voice: Option<&str>,
        lang_hint: Option<&str>,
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
        let (target, voice) = self.resolve_route_with_lang(raw_voice, &text, lang_hint, cfg);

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
            RouteTarget::Piper => {
                let used = self
                    .piper
                    .synthesize_stream(&text, &voice, eff_speed, cancel, on_chunk)?;
                Ok((RouteTarget::Piper, used))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_lang_hint_maps_common_codes() {
        assert_eq!(normalize_lang_hint("fr-FR"), Some("fr"));
        assert_eq!(normalize_lang_hint("pt_BR"), Some("pt"));
        assert_eq!(normalize_lang_hint("es"), Some("es"));
        assert_eq!(normalize_lang_hint("ko-KR"), Some("ko"));
        assert_eq!(normalize_lang_hint("zh-Hans"), Some("zh"));
        assert_eq!(normalize_lang_hint("ja"), Some("ja"));
        assert_eq!(normalize_lang_hint("en-US"), Some("en"));
        assert_eq!(normalize_lang_hint("auto"), None);
    }

    #[test]
    fn detect_latin_language_distinguishes_fr_es_pt_from_en() {
        let all = ["fr", "es", "pt"];
        assert_eq!(
            detect_latin_language("Bonjour ! Il fait très beau aujourd'hui.", &all),
            Some("fr")
        );
        assert_eq!(
            detect_latin_language("¡Hola! Hace un día estupendo en España.", &all),
            Some("es")
        );
        assert_eq!(
            detect_latin_language("Olá! Hoje o dia está ótimo, não é?", &all),
            Some("pt")
        );
        assert_eq!(
            detect_latin_language(
                "Have you ever noticed how fast local speech synthesis feels?",
                &all
            ),
            None
        );
        // Never routes to an uninstalled language
        assert_eq!(
            detect_latin_language("Bonjour ! Il fait très beau aujourd'hui.", &["es"]),
            None
        );
    }
}
