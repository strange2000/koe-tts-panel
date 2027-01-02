//! Pure-Rust Kokoro-82M v1.1-zh HD ONNX engine (24 kHz mono, Chinese + English).
//!
//! Reuses `zh_frontend` (with optional `MiliYomiZh` neural polyphone model & user `zh_user_dict.tsv`)
//! and `en_frontend` (CMU dict + user `en_user_dict.tsv`), mapping them in pure Rust to Kokoro
//! v1.1-zh's exact 172-token phoneme vocabulary — zero Python and zero `espeak-ng` C dependency.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use en_frontend::EnFrontend;
use ort::session::Session;
use ort::value::Tensor;
use zh_frontend::{MiliYomiZh, ZhFrontend};

use crate::engine::VoiceInfo;
use crate::engine::bilingual::read_sentences;
use crate::engine::onnx_rt::ensure_environment;
use crate::paths::AppPaths;
use crate::wav::limit_peak;

pub const KOKORO_MODEL_FILENAME: &str = "model_quantized.onnx";
const STYLE_DIM: usize = 256;
const MAX_TOKENS_PER_CHUNK: usize = 450;
const MAX_STYLE_SLOTS: usize = 510;

pub struct KokoroEngine {
    session: Mutex<Session>,
    voices: BTreeMap<String, Vec<f32>>,
    zh_frontend: ZhFrontend,
    en_frontend: EnFrontend,
    yomi: Option<MiliYomiZh>,
}

unsafe impl Send for KokoroEngine {}
unsafe impl Sync for KokoroEngine {}

impl KokoroEngine {
    pub fn load(paths: &AppPaths) -> Result<Self, String> {
        let model_path = paths.kokoro_dir.join(KOKORO_MODEL_FILENAME);
        if !model_path.exists() {
            return Err(format!(
                "Kokoro-82M 模型未下载: {}",
                model_path.display()
            ));
        }
        let env = ensure_environment(paths)?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 6))
            .unwrap_or(4);
        let session = Session::builder(env)
            .map_err(|e| format!("创建 Kokoro ONNX 会话失败: {e}"))?
            .with_intra_threads(threads)
            .map_err(|e| format!("配置 ONNX 线程数失败: {e}"))?
            .commit_from_file(&model_path)
            .map_err(|e| format!("加载 Kokoro ONNX 模型失败: {e}"))?;

        let voices = scan_voice_bins(&paths.kokoro_voices_dir)?;
        if voices.is_empty() {
            return Err(format!(
                "未在 {} 找到有效的 Kokoro 音色 (.bin) 文件",
                paths.kokoro_voices_dir.display()
            ));
        }

        let yomi_path = paths.mili_dir.join("mili-yomi-zh-q4_1.gguf");
        let yomi = if yomi_path.exists() {
            MiliYomiZh::from_file(&yomi_path).ok()
        } else {
            None
        };

        let mut engine = Self {
            session: Mutex::new(session),
            voices,
            zh_frontend: ZhFrontend::new(),
            en_frontend: EnFrontend::new(),
            yomi,
        };
        engine.reload_dicts(paths)?;
        Ok(engine)
    }

    pub fn reload_dicts(&mut self, paths: &AppPaths) -> Result<(), String> {
        let zh_path = paths.zh_dict_path();
        if zh_path.exists() {
            let text = fs::read_to_string(&zh_path)
                .map_err(|e| format!("failed to read {}: {e}", zh_path.display()))?;
            self.zh_frontend.replace_user_dict(&text)?;
        }
        let en_path = paths.en_dict_path();
        if en_path.exists() {
            let text = fs::read_to_string(&en_path)
                .map_err(|e| format!("failed to read {}: {e}", en_path.display()))?;
            self.en_frontend.replace_user_dict(&text)?;
        }
        Ok(())
    }

    pub fn has_voice(&self, voice_id: &str) -> bool {
        self.voices.contains_key(voice_id)
    }

    pub fn voices(&self) -> Vec<VoiceInfo> {
        self.voices
            .keys()
            .map(|id| kokoro_voice_info(id))
            .collect()
    }

    pub fn synthesize_stream<F>(
        &self,
        text: &str,
        voice_id: &str,
        speed: Option<f32>,
        cancel: &AtomicBool,
        mut on_chunk: F,
    ) -> Result<String, String>
    where
        F: FnMut(Vec<f32>) -> Result<(), String>,
    {
        let resolved_voice = if self.voices.contains_key(voice_id) {
            voice_id.to_string()
        } else if self.voices.contains_key("zf_001") {
            "zf_001".to_string()
        } else {
            self.voices
                .keys()
                .next()
                .cloned()
                .ok_or_else(|| "no Kokoro voice available".to_string())?
        };
        let voice_table = self
            .voices
            .get(&resolved_voice)
            .ok_or_else(|| format!("Kokoro voice '{resolved_voice}' not loaded"))?;

        let sentences = read_sentences(&self.zh_frontend, &self.en_frontend, self.yomi.as_ref(), text);
        if sentences.is_empty() {
            return Err("未检测到可合成的文本内容".to_string());
        }

        let speed_val = speed.unwrap_or(1.0).clamp(0.5, 2.0);
        let mut produced_any = false;

        for sentence in sentences {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            let phoneme_str = bilingual_symbols_to_kokoro_phonemes(&sentence.symbols, &sentence.tones);
            let raw_tokens = encode_kokoro_tokens(&phoneme_str);
            if raw_tokens.is_empty() {
                continue;
            }

            for chunk in raw_tokens.chunks(MAX_TOKENS_PER_CHUNK) {
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled".to_string());
                }
                let mut padded = Vec::with_capacity(chunk.len() + 2);
                padded.push(0i64);
                padded.extend_from_slice(chunk);
                padded.push(0i64);

                let style_vec = select_style_vector(voice_table, chunk.len());
                let input_ids = Tensor::from_array(([1usize, padded.len()], padded))
                    .map_err(|e| format!("构造 Kokoro input_ids 失败: {e}"))?;
                let style = Tensor::from_array(([1usize, STYLE_DIM], style_vec))
                    .map_err(|e| format!("构造 Kokoro style 失败: {e}"))?;
                let speed_t = Tensor::from_array(([1usize], vec![speed_val]))
                    .map_err(|e| format!("构造 Kokoro speed 失败: {e}"))?;

                let mut audio = {
                    let mut guard = self
                        .session
                        .lock()
                        .map_err(|_| "Kokoro ONNX session lock poisoned".to_string())?;
                    let outputs = guard
                        .run(ort::inputs![
                            "input_ids" => input_ids,
                            "style" => style,
                            "speed" => speed_t,
                        ])
                        .map_err(|e| format!("Kokoro ONNX 推理失败: {e}"))?;
                    let (_shape, slice) = outputs[0]
                        .try_extract_tensor::<f32>()
                        .map_err(|e| format!("提取 Kokoro 音频张量失败: {e}"))?;
                    slice.to_vec()
                };

                if audio.is_empty() {
                    continue;
                }
                limit_peak(&mut audio)?;
                produced_any = true;
                on_chunk(audio)?;
            }
        }

        if !produced_any {
            return Err("Kokoro 未生成有效音频".to_string());
        }
        Ok(resolved_voice)
    }
}

pub fn kokoro_voice_info(id: &str) -> VoiceInfo {
    let (display, langs, gender) = match id {
        "zf_001" => ("Kokoro · 晴岚 (高清中文女声)", vec!["zh".into(), "en".into()], "female"),
        "zf_002" => ("Kokoro · 温婉 (高清中文女声)", vec!["zh".into(), "en".into()], "female"),
        "zm_010" => ("Kokoro · 沉舟 (高清中文男声)", vec!["zh".into(), "en".into()], "male"),
        "af_maple" => ("Kokoro · Maple (HD English Female)", vec!["en".into(), "zh".into()], "female"),
        "bf_vale" => ("Kokoro · Vale (HD British Female)", vec!["en".into(), "zh".into()], "female"),
        other => {
            let g = if other.starts_with("zm_") || other.starts_with("am_") || other.starts_with("bm_") {
                "male"
            } else {
                "female"
            };
            return VoiceInfo {
                id: other.to_string(),
                name: format!("Kokoro · {other} (HD)"),
                engine: "kokoro".into(),
                languages: vec!["zh".into(), "en".into()],
                gender: g.into(),
            };
        }
    };
    VoiceInfo {
        id: id.to_string(),
        name: display.to_string(),
        engine: "kokoro".into(),
        languages: langs,
        gender: gender.to_string(),
    }
}

pub fn scan_voice_ids(voices_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(voices_dir) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("bin")
            && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
        {
            ids.push(stem.to_string());
        }
    }
    ids.sort();
    ids
}

fn scan_voice_bins(voices_dir: &Path) -> Result<BTreeMap<String, Vec<f32>>, String> {
    let mut out = BTreeMap::new();
    let entries = fs::read_dir(voices_dir)
        .map_err(|e| format!("扫描 Kokoro 音色目录失败 ({}): {e}", voices_dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("bin") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(raw) = fs::read(&path) else {
            continue;
        };
        if raw.len() < STYLE_DIM * 4 || raw.len() % 4 != 0 {
            continue;
        }
        let floats: Vec<f32> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| f32::from_le_bytes(c))
            .collect();
        out.insert(stem.to_string(), floats);
    }
    Ok(out)
}

fn select_style_vector(voice_table: &[f32], token_len: usize) -> Vec<f32> {
    let max_slots = (voice_table.len() / STYLE_DIM).min(MAX_STYLE_SLOTS);
    if max_slots == 0 {
        return vec![0.0; STYLE_DIM];
    }
    let idx = token_len.min(max_slots - 1);
    let start = idx * STYLE_DIM;
    voice_table[start..start + STYLE_DIM].to_vec()
}

/// Converts `bilingual::read_sentences` symbols + tones into Kokoro-82M v1.1-zh phoneme strings.
///
/// - Chinese symbols from `zh_frontend` (initials/finals with tone `1..=5`) map to Misaki `ZH_MAP`
///   Zhuyin/compound-final tokens + tone digits `1..5`.
/// - English ARPAbet symbols from `en_frontend` (tones `5..=7`, i.e. `ZH_EN_EN_STRESS_OFFSET + stress`)
///   map to Kokoro Misaki IPA tokens with `ˈ`/`ˌ` stress markers.
pub fn bilingual_symbols_to_kokoro_phonemes(symbols: &[String], tones: &[u8]) -> String {
    let mut out = String::with_capacity(symbols.len() * 2);
    let mut prev_initial: Option<&str> = None;

    for (i, sym) in symbols.iter().enumerate() {
        let s = sym.as_str();
        let tone = tones.get(i).copied().unwrap_or(0);

        match s {
            "<pad>" | "<bos>" | "<eos>" | "<sp>" => {
                prev_initial = None;
            }
            "#1" => {
                prev_initial = None;
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            "#2" => {
                prev_initial = None;
                if !out.is_empty() && !out.ends_with(' ') && !out.ends_with(',') {
                    out.push(',');
                    out.push(' ');
                }
            }
            "," | "." | "!" | "?" | ";" | ":" | "—" | "…" => {
                prev_initial = None;
                out.push_str(s);
                out.push(' ');
            }
            _ => {
                // English ARPAbet phones are uppercase (AA, AE, B, CH, ...).
                if is_arpabet_phone(s) {
                    prev_initial = None;
                    let stress = tone.saturating_sub(5);
                    if stress == 1 {
                        out.push('ˈ');
                    } else if stress == 2 {
                        out.push('ˌ');
                    }
                    out.push_str(arpabet_to_misaki_ipa(s, stress));
                } else if let Some(zh_tok) = map_zh_initial(s) {
                    out.push_str(zh_tok);
                    prev_initial = Some(s);
                } else if let Some(zh_fin) = map_zh_final(s, prev_initial) {
                    out.push_str(zh_fin);
                    let t = if (1..=5).contains(&tone) { tone } else { 5 };
                    out.push(char::from(b'0' + t));
                    prev_initial = None;
                } else {
                    prev_initial = None;
                }
            }
        }
    }
    out.trim().to_string()
}

fn map_zh_initial(s: &str) -> Option<&'static str> {
    match s {
        "b" => Some("ㄅ"),
        "p" => Some("ㄆ"),
        "m" => Some("ㄇ"),
        "f" => Some("ㄈ"),
        "d" => Some("ㄉ"),
        "t" => Some("ㄊ"),
        "n" => Some("ㄋ"),
        "l" => Some("ㄌ"),
        "g" => Some("ㄍ"),
        "k" => Some("ㄎ"),
        "h" => Some("ㄏ"),
        "j" => Some("ㄐ"),
        "q" => Some("ㄑ"),
        "x" => Some("ㄒ"),
        "zh" => Some("ㄓ"),
        "ch" => Some("ㄔ"),
        "sh" => Some("ㄕ"),
        "r" => Some("ㄖ"),
        "z" => Some("ㄗ"),
        "c" => Some("ㄘ"),
        "s" => Some("ㄙ"),
        _ => None,
    }
}

fn map_zh_final(s: &str, prev_initial: Option<&str>) -> Option<&'static str> {
    if s == "i" {
        return match prev_initial {
            Some("z" | "c" | "s") => Some("ㄭ"),
            Some("zh" | "ch" | "sh" | "r") => Some("十"),
            _ => Some("ㄧ"),
        };
    }
    match s {
        "a" => Some("ㄚ"),
        "o" => Some("ㄛ"),
        "e" => Some("ㄜ"),
        "ie" | "ye" => Some("ㄝ"),
        "ai" => Some("ㄞ"),
        "ei" => Some("ㄟ"),
        "ao" => Some("ㄠ"),
        "ou" => Some("ㄡ"),
        "an" => Some("ㄢ"),
        "en" => Some("ㄣ"),
        "ang" => Some("ㄤ"),
        "eng" => Some("ㄥ"),
        "er" => Some("ㄦ"),
        "u" | "wu" => Some("ㄨ"),
        "v" | "ü" | "yu" => Some("ㄩ"),
        "ii" | "ib" => Some("ㄭ"),
        "iii" | "ir" => Some("十"),
        "ve" | "üe" | "ue" | "yue" => Some("月"),
        "ia" | "ya" => Some("压"),
        "ian" | "yan" => Some("言"),
        "iang" | "yang" => Some("阳"),
        "iao" | "yao" => Some("要"),
        "in" | "yin" => Some("阴"),
        "ing" | "ying" => Some("应"),
        "iong" | "yong" => Some("用"),
        "iou" | "iu" | "you" => Some("又"),
        "ong" => Some("中"),
        "ua" | "wa" => Some("穵"),
        "uai" | "wai" => Some("外"),
        "uan" | "wan" => Some("万"),
        "uang" | "wang" => Some("王"),
        "uei" | "ui" | "wei" => Some("为"),
        "uen" | "un" | "wen" => Some("文"),
        "ueng" | "weng" => Some("瓮"),
        "uo" | "wo" => Some("我"),
        "van" | "üan" | "yuan" => Some("元"),
        "vn" | "ün" | "yun" => Some("云"),
        "yi" => Some("ㄧ"),
        _ => None,
    }
}

fn is_arpabet_phone(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase())
}

fn arpabet_to_misaki_ipa(phone: &str, stress: u8) -> &'static str {
    match phone {
        "AA" => "ɑ",
        "AE" => "æ",
        "AH" => if stress == 0 { "ə" } else { "ʌ" },
        "AO" => "ɔ",
        "AW" => "W",
        "AY" => "I",
        "B" => "b",
        "CH" => "ʧ",
        "D" => "d",
        "DH" => "ð",
        "EH" => "ɛ",
        "ER" => if stress == 0 { "ɚ" } else { "ɜɹ" },
        "EY" => "A",
        "F" => "f",
        "G" => "ɡ",
        "HH" => "h",
        "IH" => "ɪ",
        "IY" => "i",
        "JH" => "ʤ",
        "K" => "k",
        "L" => "l",
        "M" => "m",
        "N" => "n",
        "NG" => "ŋ",
        "OW" => "O",
        "OY" => "ɔɪ",
        "P" => "p",
        "R" => "ɹ",
        "S" => "s",
        "SH" => "ʃ",
        "T" => "t",
        "TH" => "θ",
        "UH" => "ʊ",
        "UW" => "u",
        "V" => "v",
        "W" => "w",
        "Y" => "j",
        "Z" => "z",
        "ZH" => "ʒ",
        _ => "",
    }
}

/// Maps a Kokoro-82M v1.1-zh phoneme string into token IDs using the exact
/// `onnx-community/Kokoro-82M-v1.1-zh-ONNX` `tokenizer.json` vocabulary.
pub fn encode_kokoro_tokens(phonemes: &str) -> Vec<i64> {
    let mut ids = Vec::with_capacity(phonemes.len());
    for ch in phonemes.chars() {
        if let Some(id) = kokoro_char_to_id(ch) {
            ids.push(id);
        } else if ch == 'ɚ' {
            ids.push(83); // ə
            ids.push(123); // ɹ
        }
    }
    ids
}

fn kokoro_char_to_id(ch: char) -> Option<i64> {
    Some(match ch {
        '$' => 0,
        ';' => 1,
        ':' => 2,
        ',' => 3,
        '.' => 4,
        '!' => 5,
        '?' => 6,
        '/' => 7,
        '—' => 9,
        '…' => 10,
        '"' => 11,
        '(' => 12,
        ')' => 13,
        '“' => 14,
        '”' => 15,
        ' ' => 16,
        '\u{0303}' => 17,
        'ʣ' => 18,
        'ʥ' => 19,
        'ʦ' => 20,
        'ʨ' => 21,
        'ᵝ' => 22,
        'ㄓ' => 23,
        'A' => 24,
        'I' => 25,
        'ㄅ' => 30,
        'O' => 31,
        'ㄆ' => 32,
        'Q' => 33,
        'R' => 34,
        'S' => 35,
        'T' => 36,
        'ㄇ' => 37,
        'ㄈ' => 38,
        'W' => 39,
        'ㄉ' => 40,
        'Y' => 41,
        'ᵊ' => 42,
        'a' => 43,
        'b' => 44,
        'c' => 45,
        'd' => 46,
        'e' => 47,
        'f' => 48,
        'ㄊ' => 49,
        'h' => 50,
        'i' => 51,
        'j' => 52,
        'k' => 53,
        'l' => 54,
        'm' => 55,
        'n' => 56,
        'o' => 57,
        'p' => 58,
        'q' => 59,
        'r' => 60,
        's' => 61,
        't' => 62,
        'u' => 63,
        'v' => 64,
        'w' => 65,
        'x' => 66,
        'y' => 67,
        'z' => 68,
        'ɑ' => 69,
        'ɐ' => 70,
        'ɒ' => 71,
        'æ' => 72,
        'ㄋ' => 73,
        'ㄌ' => 74,
        'β' => 75,
        'ɔ' => 76,
        'ɕ' => 77,
        'ç' => 78,
        'ㄍ' => 79,
        'ɖ' => 80,
        'ð' => 81,
        'ʤ' => 82,
        'ə' => 83,
        'ㄎ' => 84,
        'ㄦ' => 85,
        'ɛ' => 86,
        'ɜ' => 87,
        'ㄏ' => 88,
        'ㄐ' => 89,
        'ɟ' => 90,
        'ㄑ' => 91,
        'ɡ' => 92,
        'ㄒ' => 93,
        'ㄔ' => 94,
        'ㄕ' => 95,
        'ㄗ' => 96,
        'ㄘ' => 97,
        'ㄙ' => 98,
        '月' => 99,
        'ㄚ' => 100,
        'ɨ' => 101,
        'ɪ' => 102,
        'ʝ' => 103,
        'ㄛ' => 104,
        'ㄝ' => 105,
        'ㄞ' => 106,
        'ㄟ' => 107,
        'ㄠ' => 108,
        'ㄡ' => 109,
        'ɯ' => 110,
        'ɰ' => 111,
        'ŋ' => 112,
        'ɳ' => 113,
        'ɲ' => 114,
        'ɴ' => 115,
        'ø' => 116,
        'ㄢ' => 117,
        'ɸ' => 118,
        'θ' => 119,
        'œ' => 120,
        'ㄣ' => 121,
        'ㄤ' => 122,
        'ɹ' => 123,
        'ㄥ' => 124,
        'ɾ' => 125,
        'ㄖ' => 126,
        'ㄧ' => 127,
        'ʁ' => 128,
        'ɽ' => 129,
        'ʂ' => 130,
        'ʃ' => 131,
        'ʈ' => 132,
        'ʧ' => 133,
        'ㄨ' => 134,
        'ʊ' => 135,
        'ʋ' => 136,
        'ㄩ' => 137,
        'ʌ' => 138,
        'ɣ' => 139,
        'ㄜ' => 140,
        'ㄭ' => 141,
        'χ' => 142,
        'ʎ' => 143,
        '十' => 144,
        '压' => 145,
        '言' => 146,
        'ʒ' => 147,
        'ʔ' => 148,
        '阳' => 149,
        '要' => 150,
        '阴' => 151,
        '应' => 152,
        '用' => 153,
        '又' => 154,
        '中' => 155,
        'ˈ' => 156,
        'ˌ' => 157,
        'ː' => 158,
        '穵' => 159,
        '外' => 160,
        '万' => 161,
        'ʰ' => 162,
        '王' => 163,
        'ʲ' => 164,
        '为' => 165,
        '文' => 166,
        '瓮' => 167,
        '我' => 168,
        '3' => 169,
        '5' => 170,
        '1' => 171,
        '2' => 172,
        '4' => 173,
        '元' => 175,
        '云' => 176,
        'ᵻ' => 177,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_zh_pinyin_and_en_arpabet_to_valid_kokoro_tokens() {
        let symbols: Vec<String> = vec![
            "n", "i", "h", "ao", "#1", "zh", "i", "z", "i", "#2", "HH", "AH", "L", "OW", ".",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let tones = vec![0, 3, 0, 3, 0, 0, 1, 0, 4, 0, 5, 5, 5, 6, 0];
        let ph = bilingual_symbols_to_kokoro_phonemes(&symbols, &tones);
        assert!(ph.contains("ㄋㄧ3ㄏㄠ3"), "got: {ph}");
        assert!(ph.contains("ㄓ十1ㄗㄭ4"), "got: {ph}");
        assert!(ph.contains("həlˈO"), "got: {ph}");

        let ids = encode_kokoro_tokens(&ph);
        assert!(!ids.is_empty());
        assert!(ids.contains(&73)); // ㄋ
        assert!(ids.contains(&127)); // ㄧ
        assert!(ids.contains(&144)); // 十 (zhi)
        assert!(ids.contains(&141)); // ㄭ (zi)
        assert!(ids.contains(&156)); // ˈ
    }

    #[test]
    fn style_vector_selector_clamps_to_available_slots() {
        let mut table = vec![0.0f32; STYLE_DIM * 3];
        table[STYLE_DIM] = 1.5;
        table[STYLE_DIM * 2] = 2.5;
        assert_eq!(select_style_vector(&table, 1)[0], 1.5);
        assert_eq!(select_style_vector(&table, 999)[0], 2.5);
    }
}
