use std::fs;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};

use chibi_tts::model::{Model as TtsModel, Options as TtsOptions};
use luroufan_yomi::{LuroufanFrontend, symbol_id};

use crate::engine::VoiceInfo;
use crate::engine::aligned::AlignedBytes;
use crate::paths::AppPaths;
use crate::wav::limit_peak;

const MAX_CHARS: usize = 60;

pub struct LuroufanTwEngine {
    tts: ManuallyDrop<TtsModel<'static>>,
    tts_bytes: ManuallyDrop<AlignedBytes>,
    frontend: LuroufanFrontend,
}

unsafe impl Send for LuroufanTwEngine {}
unsafe impl Sync for LuroufanTwEngine {}

impl Drop for LuroufanTwEngine {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.tts);
            ManuallyDrop::drop(&mut self.tts_bytes);
        }
    }
}

impl LuroufanTwEngine {
    pub fn load(paths: &AppPaths) -> Result<Self, String> {
        let tts_path = paths.luroufan_dir.join("luroufan-girl-v3_1-q8_0.gguf");
        let yomi_path = paths.luroufan_dir.join("luroufan-yomi-v2-q8_0.gguf");
        if !tts_path.exists() || !yomi_path.exists() {
            return Err("luroufan-tts Taiwan Mandarin model files not downloaded yet".into());
        }

        let tts_bytes = AlignedBytes::from_file(&tts_path)?;
        let tts_slice = unsafe { tts_bytes.as_static_slice() };
        let tts_gguf = chibi_core::gguf::read(tts_slice)
            .map_err(|e| format!("invalid luroufan-tts GGUF: {e}"))?;
        let tts = TtsModel::new(&tts_gguf)
            .map_err(|e| format!("failed to load luroufan-tts model: {e}"))?;

        let yomi_raw = fs::read(&yomi_path)
            .map_err(|e| format!("failed to read {}: {e}", yomi_path.display()))?;
        let frontend = LuroufanFrontend::from_bytes(&yomi_raw)
            .map_err(|e| format!("failed to load luroufan-yomi frontend: {e}"))?;

        Ok(Self {
            tts: ManuallyDrop::new(tts),
            tts_bytes: ManuallyDrop::new(tts_bytes),
            frontend,
        })
    }

    pub fn voices(&self) -> Vec<VoiceInfo> {
        vec![VoiceInfo {
            id: "luroufan".into(),
            name: "滷肉飯少女 · Luroufan (臺灣國語)".into(),
            engine: "luroufan".into(),
            languages: vec!["zh-TW".into()],
            gender: "female".into(),
        }]
    }

    pub fn synthesize_stream<F>(
        &self,
        text: &str,
        speed: f32,
        cancel: &AtomicBool,
        mut on_chunk: F,
    ) -> Result<(), String>
    where
        F: FnMut(Vec<f32>) -> Result<(), String>,
    {
        let sentences = self.frontend.frontend_sentences(text, MAX_CHARS);
        if sentences.is_empty() {
            return Err("luroufan-tts: no speakable Chinese characters found in input".into());
        }

        let eff_speed = if speed.is_finite() && speed > 0.25 && speed < 3.0 {
            speed
        } else {
            1.0
        };

        for (idx, sent) in sentences.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            if sent.symbols.is_empty() {
                continue;
            }
            let ids = sent
                .symbols
                .iter()
                .map(|s| {
                    symbol_id(s)
                        .map(usize::from)
                        .ok_or_else(|| format!("luroufan-tts unknown symbol: {s}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let tones: Vec<usize> = sent.tones.iter().map(|&t| usize::from(t)).collect();
            let options = TtsOptions {
                voice: 0,
                speed: eff_speed,
                pitch_shift: 0.0,
                pitch_range: 1.0,
                seed: 42u32.wrapping_add(idx as u32),
            };
            let mut out = self
                .tts
                .synthesize::<String>(&ids, &tones, &options, None, None, Ok)
                .map_err(|e| format!("luroufan-tts synthesis failed: {e}"))?;
            limit_peak(&mut out.audio)?;
            if !out.audio.is_empty() {
                on_chunk(out.audio)?;
            }
        }
        Ok(())
    }
}
