use std::collections::{HashMap, HashSet};
use std::fs;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};

use chibi_tts::model::{Model as TtsModel, Options as TtsOptions};
use chibi_yomi::layer1::layer1;
use chibi_yomi::model::Model as YomiModel;
use chibi_yomi::words::Words;
use unicode_normalization::UnicodeNormalization;

use crate::engine::aligned::AlignedBytes;
use crate::engine::VoiceInfo;
use crate::paths::AppPaths;
use crate::wav::limit_peak;

const PAD: &str = "<pad>";
const BOS: &str = "<bos>";
const EOS: &str = "<eos>";
const SP: &str = "<sp>";
const UNK: &str = "<unk>";
const HIGH: u8 = 2;
const FALL: u8 = 3;
const ENDS: &str = "。．！？!?…";
const OPENING: &str = "「『（(【〈《“‘";
const CLOSING: &str = "」』）)】〉》\"'”’";

pub struct ChibiJaEngine {
    tts: ManuallyDrop<TtsModel<'static>>,
    yomi: ManuallyDrop<YomiModel<'static>>,
    tts_bytes: ManuallyDrop<AlignedBytes>,
    yomi_bytes: ManuallyDrop<AlignedBytes>,
    id_map: HashMap<String, usize>,
    phones: HashSet<String>,
    unk_id: usize,
    devoice_v2: bool,
    base_words: Words,
    user_words: Words,
}

unsafe impl Send for ChibiJaEngine {}
unsafe impl Sync for ChibiJaEngine {}

impl Drop for ChibiJaEngine {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.tts);
            ManuallyDrop::drop(&mut self.yomi);
            ManuallyDrop::drop(&mut self.tts_bytes);
            ManuallyDrop::drop(&mut self.yomi_bytes);
        }
    }
}

impl ChibiJaEngine {
    pub fn load(paths: &AppPaths) -> Result<Self, String> {
        let tts_path = paths.chibi_dir.join("chibi-tts-int8.gguf");
        let yomi_path = paths.chibi_dir.join("chibi-yomi-int4.gguf");
        if !tts_path.exists() || !yomi_path.exists() {
            return Err("chibi-tts Japanese model files not downloaded yet".into());
        }

        let tts_bytes = AlignedBytes::from_file(&tts_path)?;
        let tts_slice = unsafe { tts_bytes.as_static_slice() };
        let tts_gguf = chibi_core::gguf::read(tts_slice)
            .map_err(|e| format!("invalid chibi-tts GGUF: {e}"))?;
        let tts =
            TtsModel::new(&tts_gguf).map_err(|e| format!("failed to load chibi-tts model: {e}"))?;

        let yomi_bytes = AlignedBytes::from_file(&yomi_path)?;
        let yomi_slice = unsafe { yomi_bytes.as_static_slice() };
        let yomi_gguf = chibi_core::gguf::read(yomi_slice)
            .map_err(|e| format!("invalid chibi-yomi GGUF: {e}"))?;
        let yomi = YomiModel::new(&yomi_gguf)
            .map_err(|e| format!("failed to load chibi-yomi model: {e}"))?;

        let id_map: HashMap<String, usize> = tts
            .config
            .symbols
            .iter()
            .enumerate()
            .map(|(i, s)| (s.clone(), i))
            .collect();
        let unk_id = *id_map
            .get(UNK)
            .ok_or_else(|| "chibi-tts inventory missing <unk>".to_string())?;
        let phones: HashSet<String> = tts
            .config
            .symbols
            .iter()
            .filter(|s| {
                let sym = s.as_str();
                !matches!(sym, PAD | BOS | EOS | SP | UNK | "_" | "?" | "!")
            })
            .cloned()
            .collect();
        let devoice_v2 = tts.config.input_devoice == "devoice-v2";

        let base_words_path = paths.chibi_dir.join("words.tsv");
        let base_words = if base_words_path.exists() {
            let raw = fs::read_to_string(&base_words_path).unwrap_or_default();
            let norm: String = raw.nfkc().collect();
            Words::parse(&norm).unwrap_or_default()
        } else {
            Words::default()
        };

        let mut engine = Self {
            tts: ManuallyDrop::new(tts),
            yomi: ManuallyDrop::new(yomi),
            tts_bytes: ManuallyDrop::new(tts_bytes),
            yomi_bytes: ManuallyDrop::new(yomi_bytes),
            id_map,
            phones,
            unk_id,
            devoice_v2,
            base_words,
            user_words: Words::default(),
        };

        engine.reload_user_dict(paths)?;
        Ok(engine)
    }

    pub fn reload_user_dict(&mut self, paths: &AppPaths) -> Result<(), String> {
        let p = paths.ja_dict_path();
        if p.exists() {
            let raw = fs::read_to_string(&p)
                .map_err(|e| format!("failed to read {}: {e}", p.display()))?;
            self.set_user_dict(&raw)?;
        } else {
            self.user_words = Words::default();
        }
        Ok(())
    }

    pub fn set_user_dict(&mut self, raw: &str) -> Result<usize, String> {
        let parsed = parse_ja_user_words(raw)?;
        let count = raw
            .lines()
            .filter(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with('#') && !t.starts_with("chibi-yomi-words")
            })
            .count();
        self.user_words = parsed;
        Ok(count)
    }

    pub fn voices(&self) -> Vec<VoiceInfo> {
        self.tts
            .config
            .voices
            .iter()
            .map(|v| {
                let (label, gender) = match v.as_str() {
                    "mio" => ("ミオ · Mio (日本語)", "female"),
                    "yamato" => ("ヤマト · Yamato (日本語)", "male"),
                    other => (other, "custom"),
                };
                VoiceInfo {
                    id: v.clone(),
                    name: label.to_string(),
                    engine: "chibi".into(),
                    languages: vec!["ja".into()],
                    gender: gender.into(),
                }
            })
            .collect()
    }

    #[allow(dead_code)]
    pub fn has_voice(&self, voice: &str) -> bool {
        self.tts.config.voices.iter().any(|v| v == voice)
    }

    pub fn synthesize_stream<F>(
        &self,
        text: &str,
        voice: &str,
        speed: f32,
        cancel: &AtomicBool,
        mut on_chunk: F,
    ) -> Result<(), String>
    where
        F: FnMut(Vec<f32>) -> Result<(), String>,
    {
        let voice_idx = self
            .tts
            .config
            .voices
            .iter()
            .position(|v| v == voice)
            .unwrap_or(0);

        let mut inputs = Vec::new();
        for sent in split_ja_sentences(&finish_ja(text)) {
            self.collect_utterances(&sent, &mut inputs)?;
        }
        if inputs.is_empty() {
            return Err("input contains no speakable Japanese text".into());
        }

        let eff_speed = speed.clamp(0.4, 2.5);
        for (idx, (ids, stress)) in inputs.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let options = TtsOptions {
                voice: voice_idx,
                speed: eff_speed,
                pitch_shift: 0.0,
                pitch_range: 1.0,
                seed: idx as u32,
            };
            let mut out = self
                .tts
                .synthesize_with_film::<String>(&ids, &stress, &options, None, None, None, Ok)
                .map_err(|e| format!("chibi synthesis failed: {e}"))?;
            limit_peak(&mut out.audio)?;
            if !out.audio.is_empty() {
                on_chunk(out.audio)?;
            }
        }
        Ok(())
    }

    fn collect_utterances(
        &self,
        sentence: &str,
        out: &mut Vec<(Vec<usize>, Vec<usize>)>,
    ) -> Result<(), String> {
        let normalized: String = sentence.nfkc().collect();
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            return Ok(());
        }

        let (text, spans) = self.base_words.find(trimmed, &self.user_words);
        let reading = match self.yomi.read(&text, &spans) {
            Ok(r) => r,
            Err(_) => return self.split_and_collect(sentence, out),
        };
        let Ok(layer) = layer1(&text, &reading.tokens, &reading.long) else {
            return Ok(());
        };
        let Some((ids, stress)) = self.encode_layer1(&layer.symbols, &layer.pitch)? else {
            return Ok(());
        };
        let token_limit = self.tts.config.max_tokens.saturating_sub(12);
        if ids.len() <= token_limit {
            out.push((ids, stress));
            return Ok(());
        }
        self.split_and_collect(sentence, out)
    }

    fn split_and_collect(
        &self,
        sentence: &str,
        out: &mut Vec<(Vec<usize>, Vec<usize>)>,
    ) -> Result<(), String> {
        let pieces = shorter_ja(sentence);
        if pieces.is_empty() {
            return Err(format!("Japanese segment too long to split: {sentence}"));
        }
        for p in pieces {
            self.collect_utterances(&p, out)?;
        }
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    fn encode_layer1(
        &self,
        layer_symbols: &[String],
        pitch: &[u8],
    ) -> Result<Option<(Vec<usize>, Vec<usize>)>, String> {
        if layer_symbols.is_empty() || layer_symbols.len() != pitch.len() {
            return Ok(None);
        }
        let mut named = Vec::with_capacity(layer_symbols.len());
        let mut has_pronounceable = false;
        for sym in layer_symbols {
            if self.id_map.contains_key(sym) {
                if self.phones.contains(sym) || sym == UNK {
                    has_pronounceable = true;
                }
                named.push(sym.clone());
            } else {
                has_pronounceable = true;
                named.push(UNK.to_string());
            }
        }
        if !has_pronounceable {
            return Ok(None);
        }

        let devoiced = if self.devoice_v2 {
            self.devoice(&named, pitch)
        } else {
            named
        };
        let pv = self.tts.config.pitch_values;
        let stress: Vec<usize> = if pv != 4 {
            pitch
                .iter()
                .map(|&p| if p == FALL { HIGH as usize } else { p as usize })
                .collect()
        } else {
            pitch.iter().map(|&p| p as usize).collect()
        };
        let ids: Vec<usize> = devoiced
            .iter()
            .map(|s| self.id_map.get(s).copied().unwrap_or(self.unk_id))
            .collect();
        Ok(Some((ids, stress)))
    }

    fn devoice(&self, symbols: &[String], stress: &[u8]) -> Vec<String> {
        struct Mora<'a> {
            onset: Vec<&'a str>,
            end: usize,
            pitch: u8,
            after: &'a str,
        }
        let mut morae: Vec<Mora<'_>> = Vec::new();
        let mut onset = Vec::new();
        for (i, sym) in symbols.iter().enumerate() {
            let s = sym.as_str();
            if s == SP || s == EOS || matches!(s, "_" | "?" | "!") {
                if let Some(last) = morae.last_mut()
                    && (last.after.is_empty() || last.after == SP)
                {
                    last.after = s;
                }
                continue;
            }
            if is_mora_end(s) {
                morae.push(Mora {
                    onset: std::mem::take(&mut onset),
                    end: i,
                    pitch: stress[i],
                    after: "",
                });
            } else if self.phones.contains(s) {
                onset.push(s);
            }
        }

        let mut out = symbols.to_vec();
        let mut done = vec![false; morae.len()];

        let candidate = |m: &Mora<'_>, out: &[String]| -> bool {
            let vowel = out[m.end].as_str();
            (vowel == "i" || vowel == "u")
                && m.onset.last().is_some_and(|&o| is_voiceless_onset(o))
        };
        let can_go = |k: usize, out: &[String]| -> bool {
            let m = &morae[k];
            if matches!(m.after, "_" | "?" | "!" | "<eos>") || k + 1 == morae.len() {
                return m.onset.last().copied() == Some("s") && out[m.end] == "u";
            }
            let next = &morae[k + 1];
            m.pitch != FALL
                && symbols[next.end] != "cl"
                && next.onset.first().is_some_and(|&o| is_voiceless_onset(o))
        };

        let mut k = 0;
        while k < morae.len() {
            if !candidate(&morae[k], &out) || (k > 0 && done[k - 1]) || !can_go(k, &out) {
                k += 1;
                continue;
            }
            if k + 1 < morae.len() {
                let next = &morae[k + 1];
                if !matches!(morae[k].after, "_" | "?" | "!" | "<eos>")
                    && next.onset.first().is_some_and(|&o| is_fricative(o))
                    && candidate(next, &out)
                    && can_go(k + 1, &out)
                {
                    done[k + 1] = true;
                    k += 2;
                    continue;
                }
            }
            done[k] = true;
            k += 1;
        }

        for (k, &d) in done.iter().enumerate() {
            if d {
                let idx = morae[k].end;
                out[idx] = out[idx].to_ascii_uppercase();
            }
        }
        out
    }
}

pub fn parse_ja_user_words(raw: &str) -> Result<Words, String> {
    let mut words = Words::default();
    let normalized: String = raw.nfkc().collect();
    for (line_no, line) in normalized.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("chibi-yomi-words")
        {
            continue;
        }
        let mut cols = trimmed.split('\t');
        let surface = cols.next().unwrap_or("").trim();
        let reading = cols.next().unwrap_or("").trim();
        if surface.is_empty() || reading.is_empty() {
            return Err(format!(
                "line {}: expected `<surface><TAB><katakana reading>` (e.g. 箸\\tハ'シ)",
                line_no + 1
            ));
        }
        words
            .add(surface, reading)
            .map_err(|e| format!("line {}: {e}", line_no + 1))?;
    }
    Ok(words)
}

fn is_mora_end(s: &str) -> bool {
    matches!(
        s,
        "a" | "i" | "u" | "e" | "o" | "A" | "I" | "U" | "E" | "O" | "N" | "cl"
    )
}

fn is_voiceless_onset(s: &str) -> bool {
    matches!(
        s,
        "k" | "s"
            | "t"
            | "h"
            | "p"
            | "f"
            | "sh"
            | "ch"
            | "ts"
            | "ky"
            | "hy"
            | "py"
            | "fy"
            | "ty"
            | "kw"
    )
}

fn is_fricative(s: &str) -> bool {
    matches!(s, "s" | "sh" | "h" | "f" | "hy" | "fy")
}

fn finish_ja(text: &str) -> String {
    let body = text.trim_end();
    if body.is_empty() {
        return text.to_string();
    }
    let chars: Vec<char> = body.chars().collect();
    let mut end = chars.len();
    while end > 0 && CLOSING.contains(chars[end - 1]) {
        end -= 1;
    }
    if end > 0 {
        let last = chars[end - 1];
        if ENDS.contains(last) || matches!(last, '、' | '，' | ',') {
            return text.to_string();
        }
    }
    format!("{body}。")
}

fn split_ja_sentences(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for line in text.split(['\r', '\n']) {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let chars: Vec<char> = collapsed.chars().collect();
        let mut current = String::new();
        let mut depth = 0usize;
        let mut ended = false;
        for (i, &ch) in chars.iter().enumerate() {
            if ended && (CLOSING.contains(ch) || ENDS.contains(ch)) {
                if let Some(last) = parts.last_mut() {
                    last.push(ch);
                }
                continue;
            }
            ended = false;
            current.push(ch);
            if OPENING.contains(ch) {
                depth += 1;
            } else if CLOSING.contains(ch) && depth > 0 {
                depth -= 1;
            } else if ENDS.contains(ch) && depth == 0 {
                let is_decimal = ch == '.'
                    && i > 0
                    && i + 1 < chars.len()
                    && chars[i - 1].is_ascii_digit()
                    && chars[i + 1].is_ascii_digit();
                if !is_decimal {
                    parts.push(std::mem::take(&mut current));
                    ended = true;
                }
            }
        }
        if !current.trim().is_empty() {
            parts.push(current);
        }
    }
    parts
        .into_iter()
        .filter(|p| p.chars().any(|c| c.is_alphanumeric()))
        .map(|p| p.trim().to_string())
        .collect()
}

fn shorter_ja(text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (idx, ch) in text.char_indices() {
        if matches!(ch, '、' | '，' | ',' | '；' | ';' | '：' | ':') {
            let end = idx + ch.len_utf8();
            if end > start {
                pieces.push(text[start..end].to_string());
            }
            start = end;
        }
    }
    if start < text.len() {
        pieces.push(text[start..].to_string());
    }
    if pieces.len() > 1 {
        return pieces;
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 2 {
        return Vec::new();
    }
    let half = chars.len().div_ceil(2);
    vec![
        chars[..half].iter().collect(),
        chars[half..].iter().collect(),
    ]
}
