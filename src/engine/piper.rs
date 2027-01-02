//! Opt-in multilingual Piper VITS FP32 ONNX engine (Korean, French, Spanish, Portuguese).
//!
//! Uses pure-Rust MIT-licensed `piper-plus-g2p` (zero `espeak-ng`, zero GPL) + official
//! `rhasspy/piper-voices` FP32 VITS ONNX models (no uint8 vocoder hiss, fast CPU inference),
//! resampled cleanly from 22,050 Hz to Koe TTS Panel's standard 24,000 Hz mono f32 pipeline.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use ort::session::Session;
use ort::value::Tensor;
use piper_plus_g2p::french::FrenchPhonemizer;
use piper_plus_g2p::korean::KoreanPhonemizer;
use piper_plus_g2p::portuguese::PortuguesePhonemizer;
use piper_plus_g2p::spanish::SpanishPhonemizer;
use piper_plus_g2p::{PhonemeIdMap, Phonemizer, PiperEncoder, UnknownTokenMode};
use serde::Deserialize;

use crate::engine::VoiceInfo;
use crate::engine::onnx_rt::ensure_environment;
use crate::paths::AppPaths;
use crate::wav::{SAMPLE_RATE, limit_peak};

#[derive(Clone, Copy, Debug)]
pub struct PiperVoiceSpec {
    pub id: &'static str,
    pub lang: &'static str,
    pub display_name: &'static str,
    pub gender: &'static str,
    pub onnx_file: &'static str,
    pub config_file: &'static str,
}

pub const PIPER_VOICES: &[PiperVoiceSpec] = &[
    PiperVoiceSpec {
        id: "piper_ko",
        lang: "ko",
        display_name: "Piper · KSS (한국어 · 韩语女声)",
        gender: "female",
        onnx_file: "ko_KR-kss-medium.onnx",
        config_file: "ko_KR-kss-medium.onnx.json",
    },
    PiperVoiceSpec {
        id: "piper_fr",
        lang: "fr",
        display_name: "Piper · Siwis (Français · 法语女声)",
        gender: "female",
        onnx_file: "fr_FR-siwis-medium.onnx",
        config_file: "fr_FR-siwis-medium.onnx.json",
    },
    PiperVoiceSpec {
        id: "piper_es",
        lang: "es",
        display_name: "Piper · DaveFX (Español · 西班牙语男声)",
        gender: "male",
        onnx_file: "es_ES-davefx-medium.onnx",
        config_file: "es_ES-davefx-medium.onnx.json",
    },
    PiperVoiceSpec {
        id: "piper_pt",
        lang: "pt",
        display_name: "Piper · Faber (Português · 葡萄牙语男声)",
        gender: "male",
        onnx_file: "pt_BR-faber-medium.onnx",
        config_file: "pt_BR-faber-medium.onnx.json",
    },
];

pub fn find_piper_spec(voice_id: &str) -> Option<&'static PiperVoiceSpec> {
    PIPER_VOICES.iter().find(|s| s.id == voice_id)
}

pub fn piper_voice_is_downloaded(paths: &AppPaths, spec: &PiperVoiceSpec) -> bool {
    paths.piper_dir.join(spec.onnx_file).is_file()
        && paths.piper_dir.join(spec.config_file).is_file()
}

pub fn any_piper_voice_downloaded(paths: &AppPaths) -> bool {
    PIPER_VOICES
        .iter()
        .any(|s| piper_voice_is_downloaded(paths, s))
}

#[derive(Deserialize)]
struct PiperConfigJson {
    audio: PiperAudioCfg,
    #[serde(default)]
    inference: PiperInferenceCfg,
    phoneme_id_map: PhonemeIdMap,
}

#[derive(Deserialize)]
struct PiperAudioCfg {
    #[serde(default = "default_piper_sr")]
    sample_rate: u32,
}

const fn default_piper_sr() -> u32 {
    22_050
}

#[derive(Deserialize)]
struct PiperInferenceCfg {
    #[serde(default = "default_noise_scale")]
    noise_scale: f32,
    #[serde(default = "default_length_scale")]
    length_scale: f32,
    #[serde(default = "default_noise_w")]
    noise_w: f32,
}

impl Default for PiperInferenceCfg {
    fn default() -> Self {
        Self {
            noise_scale: default_noise_scale(),
            length_scale: default_length_scale(),
            noise_w: default_noise_w(),
        }
    }
}

const fn default_noise_scale() -> f32 {
    0.667
}
const fn default_length_scale() -> f32 {
    1.0
}
const fn default_noise_w() -> f32 {
    0.8
}

struct LoadedPiperVoice {
    spec: &'static PiperVoiceSpec,
    session: Mutex<Session>,
    encoder: PiperEncoder,
    phonemizer: Box<dyn Phonemizer>,
    sample_rate: u32,
    noise_scale: f32,
    length_scale: f32,
    noise_w: f32,
}

unsafe impl Send for LoadedPiperVoice {}
unsafe impl Sync for LoadedPiperVoice {}

pub struct PiperManager {
    paths: AppPaths,
    loaded: RwLock<HashMap<&'static str, Arc<LoadedPiperVoice>>>,
}

impl PiperManager {
    pub fn new(paths: AppPaths) -> Self {
        Self {
            paths,
            loaded: RwLock::new(HashMap::new()),
        }
    }

    pub fn unload(&self, voice_id: &str) {
        if voice_id == "all" || voice_id == "piper" {
            self.loaded.write().unwrap().clear();
        } else if let Some(spec) = find_piper_spec(voice_id) {
            self.loaded.write().unwrap().remove(spec.id);
        }
    }

    pub fn loaded_count(&self) -> usize {
        self.loaded.read().unwrap().len()
    }

    pub fn list_available_voices(&self) -> Vec<VoiceInfo> {
        if !crate::engine::onnx_rt::is_runtime_ready(&self.paths) {
            return Vec::new();
        }
        PIPER_VOICES
            .iter()
            .filter(|s| piper_voice_is_downloaded(&self.paths, s))
            .map(|s| VoiceInfo {
                id: s.id.to_string(),
                name: s.display_name.to_string(),
                engine: "piper".to_string(),
                languages: vec![s.lang.to_string()],
                gender: s.gender.to_string(),
            })
            .collect()
    }

    fn ensure_voice(&self, spec: &'static PiperVoiceSpec) -> Result<Arc<LoadedPiperVoice>, String> {
        if let Some(existing) = self.loaded.read().unwrap().get(spec.id) {
            return Ok(Arc::clone(existing));
        }

        let onnx_path: PathBuf = self.paths.piper_dir.join(spec.onnx_file);
        let cfg_path: PathBuf = self.paths.piper_dir.join(spec.config_file);
        if !onnx_path.is_file() || !cfg_path.is_file() {
            return Err(format!(
                "{} 尚未下载，请在「模型管理」中点击下载",
                spec.display_name
            ));
        }

        let cfg_text = fs::read_to_string(&cfg_path)
            .map_err(|e| format!("读取 Piper 配置失败 ({}): {e}", cfg_path.display()))?;
        let parsed: PiperConfigJson = serde_json::from_str(&cfg_text)
            .map_err(|e| format!("解析 Piper 配置 JSON 失败: {e}"))?;

        let encoder = PiperEncoder::new(parsed.phoneme_id_map, UnknownTokenMode::Skip)
            .map_err(|e| format!("初始化 Piper 音素编码器失败: {e}"))?;
        let phonemizer = build_phonemizer(spec.lang)?;

        let env = ensure_environment(&self.paths)?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 6))
            .unwrap_or(4);
        let session = Session::builder(env)
            .map_err(|e| format!("创建 Piper ONNX 会话失败: {e}"))?
            .with_intra_threads(threads)
            .map_err(|e| format!("配置 Piper 线程数失败: {e}"))?
            .commit_from_file(&onnx_path)
            .map_err(|e| format!("加载 Piper 模型失败 ({}): {e}", onnx_path.display()))?;

        let voice = Arc::new(LoadedPiperVoice {
            spec,
            session: Mutex::new(session),
            encoder,
            phonemizer,
            sample_rate: parsed.audio.sample_rate.max(8_000),
            noise_scale: parsed.inference.noise_scale,
            length_scale: parsed.inference.length_scale,
            noise_w: parsed.inference.noise_w,
        });
        self.loaded
            .write()
            .unwrap()
            .insert(spec.id, Arc::clone(&voice));
        Ok(voice)
    }

    pub fn synthesize_stream<F>(
        &self,
        text: &str,
        voice_id: &str,
        speed: f32,
        cancel: &AtomicBool,
        mut on_chunk: F,
    ) -> Result<String, String>
    where
        F: FnMut(Vec<f32>) -> Result<(), String>,
    {
        let spec = find_piper_spec(voice_id)
            .ok_or_else(|| format!("未知的 Piper 音色: {voice_id}"))?;
        let voice = self.ensure_voice(spec)?;
        let sentences = split_multilingual_sentences(text);
        if sentences.is_empty() {
            return Err("未检测到可合成的文本内容".to_string());
        }

        let eff_speed = speed.clamp(0.5, 2.0);
        let length_scale = voice.length_scale / eff_speed;
        let mut produced_any = false;

        for sentence in sentences {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            let (tokens, _prosody) = voice
                .phonemizer
                .phonemize_with_prosody(&sentence)
                .map_err(|e| format!("Piper G2P 失败 ({}): {e}", voice.spec.lang))?;
            if tokens.is_empty() {
                continue;
            }
            let ids = voice
                .encoder
                .encode(&tokens)
                .map_err(|e| format!("Piper 音素编码失败: {e}"))?;
            if ids.len() <= 2 {
                continue;
            }

            let seq_len = ids.len();
            let input_t = Tensor::from_array(([1usize, seq_len], ids))
                .map_err(|e| format!("构造 Piper input 张量失败: {e}"))?;
            let lengths_t = Tensor::from_array(([1usize], vec![seq_len as i64]))
                .map_err(|e| format!("构造 Piper input_lengths 张量失败: {e}"))?;
            let scales_t = Tensor::from_array((
                [3usize],
                vec![voice.noise_scale, length_scale, voice.noise_w],
            ))
            .map_err(|e| format!("构造 Piper scales 张量失败: {e}"))?;

            let raw_audio = {
                let mut guard = voice
                    .session
                    .lock()
                    .map_err(|_| "Piper ONNX session lock poisoned".to_string())?;
                let outputs = guard
                    .run(ort::inputs![
                        "input" => input_t,
                        "input_lengths" => lengths_t,
                        "scales" => scales_t,
                    ])
                    .map_err(|e| format!("Piper ONNX 推理失败: {e}"))?;
                let (_shape, slice) = outputs[0]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("提取 Piper 音频张量失败: {e}"))?;
                slice.to_vec()
            };

            if raw_audio.is_empty() {
                continue;
            }

            let mut resampled = resample_linear_f32(&raw_audio, voice.sample_rate, SAMPLE_RATE);
            limit_peak(&mut resampled)?;
            produced_any = true;
            on_chunk(resampled)?;
        }

        if !produced_any {
            return Err("Piper 未生成有效音频".to_string());
        }
        Ok(spec.id.to_string())
    }
}

fn build_phonemizer(lang: &str) -> Result<Box<dyn Phonemizer>, String> {
    match lang {
        "ko" => Ok(Box::new(KoreanPhonemizer::new())),
        "fr" => Ok(Box::new(FrenchPhonemizer::new())),
        "es" => Ok(Box::new(SpanishPhonemizer::new())),
        "pt" => Ok(Box::new(PortuguesePhonemizer::new())),
        other => Err(format!("不支持的 Piper 语种: {other}")),
    }
}

/// Detects Korean Hangul text so Bob / Pot Korean translations can auto-route to `piper_ko`.
pub fn contains_korean_hangul(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0xAC00..=0xD7A3 // Hangul Syllables
            | 0x1100..=0x11FF // Hangul Jamo
            | 0x3130..=0x318F // Hangul Compatibility Jamo
        )
    })
}

fn split_multilingual_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            let trimmed = cur.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            cur.clear();
            continue;
        }
        cur.push(ch);
        let is_term = matches!(ch, '.' | '!' | '?' | '。' | '！' | '？' | ';');
        if is_term && cur.chars().count() >= 12 {
            let trimmed = cur.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            cur.clear();
        }
    }
    let trimmed = cur.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    out
}

/// Clean linear-interpolation resampler (e.g. 22,050 Hz -> 24,000 Hz) for mono f32 audio.
pub fn resample_linear_f32(input: &[f32], from_sr: u32, to_sr: u32) -> Vec<f32> {
    if input.is_empty() || from_sr == 0 || to_sr == 0 || from_sr == to_sr {
        return input.to_vec();
    }
    let out_len = ((input.len() as f64) * (to_sr as f64) / (from_sr as f64)).round() as usize;
    if out_len == 0 {
        return Vec::new();
    }
    let ratio = (from_sr as f64) / (to_sr as f64);
    let mut out = Vec::with_capacity(out_len);
    let last_idx = input.len() - 1;
    for i in 0..out_len {
        let src_pos = (i as f64) * ratio;
        let idx = (src_pos.floor() as usize).min(last_idx);
        let next = (idx + 1).min(last_idx);
        let frac = (src_pos - (idx as f64)) as f32;
        out.push(input[idx] * (1.0 - frac) + input[next] * frac);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_preserves_duration_from_22050_to_24000() {
        let input = vec![0.25f32; 22_050]; // 1.0 s at 22.05 kHz
        let output = resample_linear_f32(&input, 22_050, 24_000);
        assert_eq!(output.len(), 24_000);
        assert!((output[12_000] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn korean_french_spanish_portuguese_phonemizers_produce_ipa() {
        let cases = [
            ("ko", "안녕하세요, 반갑습니다."),
            ("fr", "Bonjour tout le monde."),
            ("es", "Hola, buenos días."),
            ("pt", "Olá, bom dia."),
        ];
        for (lang, text) in cases {
            let p = build_phonemizer(lang).expect("build phonemizer");
            let (tokens, _) = p.phonemize_with_prosody(text).expect("phonemize");
            assert!(!tokens.is_empty(), "{lang} produced empty IPA tokens");
        }
        assert!(contains_korean_hangul("안녕하세요"));
        assert!(!contains_korean_hangul("Bonjour"));
    }
}
