use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use chibi_tts::film::FilmAdapter;
use chibi_tts::model::{Model as TtsModel, Options as TtsOptions};
use en_frontend::EnFrontend;
use zh_frontend::{MiliYomiZh, ZhFrontend};

use crate::engine::aligned::AlignedBytes;
use crate::engine::bilingual::read_sentences;
use crate::engine::VoiceInfo;
use crate::paths::AppPaths;
use crate::wav::limit_peak;

struct LoadedAdapter {
    voice_name: String,
    adapter: ManuallyDrop<FilmAdapter<'static>>,
    bytes: ManuallyDrop<AlignedBytes>,
}

impl Drop for LoadedAdapter {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.adapter);
            ManuallyDrop::drop(&mut self.bytes);
        }
    }
}

pub struct MiliEngine {
    trunk: ManuallyDrop<TtsModel<'static>>,
    trunk_bytes: ManuallyDrop<AlignedBytes>,
    symbols_to_id: HashMap<String, usize>,
    adapters: BTreeMap<String, LoadedAdapter>,
    zh_frontend: ZhFrontend,
    en_frontend: EnFrontend,
    yomi: Option<MiliYomiZh>,
}

unsafe impl Send for MiliEngine {}
unsafe impl Sync for MiliEngine {}

impl Drop for MiliEngine {
    fn drop(&mut self) {
        self.adapters.clear();
        unsafe {
            ManuallyDrop::drop(&mut self.trunk);
            ManuallyDrop::drop(&mut self.trunk_bytes);
        }
    }
}

impl MiliEngine {
    pub fn load(paths: &AppPaths) -> Result<Self, String> {
        let trunk_path = paths
            .mili_dir
            .join("mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf");
        if !trunk_path.exists() {
            return Err(format!(
                "mili-tts trunk model not found at {}",
                trunk_path.display()
            ));
        }

        let trunk_bytes = AlignedBytes::from_file(&trunk_path)?;
        let trunk_slice = unsafe { trunk_bytes.as_static_slice() };
        let trunk_gguf = chibi_core::gguf::read(trunk_slice)
            .map_err(|e| format!("invalid mili trunk GGUF: {e}"))?;
        let trunk = TtsModel::new(&trunk_gguf)
            .map_err(|e| format!("failed to load mili trunk model: {e}"))?;

        let symbols_to_id: HashMap<String, usize> = trunk
            .config
            .symbols
            .iter()
            .enumerate()
            .map(|(id, sym)| (sym.clone(), id))
            .collect();

        let yomi_path = paths.mili_dir.join("mili-yomi-zh-q4_1.gguf");
        let yomi = if yomi_path.exists() {
            Some(
                MiliYomiZh::from_file(&yomi_path)
                    .map_err(|e| format!("failed to load mili-yomi-zh: {e}"))?,
            )
        } else {
            None
        };

        let mut engine = Self {
            trunk: ManuallyDrop::new(trunk),
            trunk_bytes: ManuallyDrop::new(trunk_bytes),
            symbols_to_id,
            adapters: BTreeMap::new(),
            zh_frontend: ZhFrontend::new(),
            en_frontend: EnFrontend::new(),
            yomi,
        };

        engine.scan_adapters(&paths.mili_dir)?;
        engine.reload_dicts(paths)?;
        Ok(engine)
    }

    /// Auto-discovers all `*.film.gguf` voice adapters inside `models/mili/`.
    pub fn scan_adapters(&mut self, mili_dir: &Path) -> Result<usize, String> {
        let mut found = BTreeMap::new();
        let entries = fs::read_dir(mili_dir)
            .map_err(|e| format!("failed to scan {}: {e}", mili_dir.display()))?;

        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !fname.ends_with(".film.gguf") {
                continue;
            }
            let bytes = match AlignedBytes::from_file(&path) {
                Ok(b) => b,
                Err(_) => continue,
            };
            let slice = unsafe { bytes.as_static_slice() };
            let Ok(gguf) = chibi_core::gguf::read(slice) else {
                continue;
            };
            let Ok(adapter) = FilmAdapter::new(&gguf, &self.trunk.config) else {
                continue;
            };
            let voice_name = if adapter.meta.voice_name.trim().is_empty() {
                fname.trim_end_matches(".film.gguf").to_string()
            } else {
                adapter.meta.voice_name.clone()
            };
            found.insert(
                voice_name.clone(),
                LoadedAdapter {
                    voice_name,
                    adapter: ManuallyDrop::new(adapter),
                    bytes: ManuallyDrop::new(bytes),
                },
            );
        }

        if found.is_empty() {
            return Err("no valid .film.gguf voice adapters found in models/mili/".into());
        }
        self.adapters = found;
        Ok(self.adapters.len())
    }

    pub fn reload_dicts(&mut self, paths: &AppPaths) -> Result<(), String> {
        let zh_path = paths.zh_dict_path();
        if zh_path.exists() {
            let text = fs::read_to_string(&zh_path)
                .map_err(|e| format!("failed to read {}: {e}", zh_path.display()))?;
            self.zh_frontend.replace_user_dict(&text)?;
        } else {
            let _ = self.zh_frontend.replace_user_dict("");
        }

        let en_path = paths.en_dict_path();
        if en_path.exists() {
            let text = fs::read_to_string(&en_path)
                .map_err(|e| format!("failed to read {}: {e}", en_path.display()))?;
            self.en_frontend.replace_user_dict(&text)?;
        } else {
            let _ = self.en_frontend.replace_user_dict("");
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn set_zh_dict(&mut self, content: &str) -> Result<usize, String> {
        self.zh_frontend.replace_user_dict(content)
    }

    #[allow(dead_code)]
    pub fn set_en_dict(&mut self, content: &str) -> Result<usize, String> {
        self.en_frontend.replace_user_dict(content)
    }

    pub fn voices(&self) -> Vec<VoiceInfo> {
        self.adapters
            .values()
            .map(|a| {
                let (label, gender) = match a.voice_name.as_str() {
                    "suqing" => ("苏晴 · Suqing", "female"),
                    "linxi" => ("林溪 · Linxi", "female"),
                    "luchuan" => ("陆川 · Luchuan", "male"),
                    other => (other, "custom"),
                };
                VoiceInfo {
                    id: a.voice_name.clone(),
                    name: label.to_string(),
                    engine: "mili".into(),
                    languages: vec!["zh".into(), "en".into()],
                    gender: gender.into(),
                }
            })
            .collect()
    }

    #[allow(dead_code)]
    pub fn has_voice(&self, voice: &str) -> bool {
        self.adapters.contains_key(voice)
    }

    pub fn synthesize_stream<F>(
        &self,
        text: &str,
        voice: &str,
        speed_multiplier: f32,
        cancel: &AtomicBool,
        mut on_chunk: F,
    ) -> Result<(), String>
    where
        F: FnMut(Vec<f32>) -> Result<(), String>,
    {
        let adapter = self
            .adapters
            .get(voice)
            .or_else(|| self.adapters.get("suqing"))
            .or_else(|| self.adapters.values().next())
            .ok_or_else(|| "no mili-tts voice adapters loaded".to_string())?;

        let sentences = read_sentences(&self.zh_frontend, &self.en_frontend, self.yomi.as_ref(), text);
        if sentences.is_empty() {
            return Err("input contains no speakable Chinese/English text".into());
        }

        let mult = speed_multiplier.clamp(0.4, 2.5);

        for (idx, sent) in sentences.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let ids: Vec<usize> = sent
                .symbols
                .iter()
                .map(|s| {
                    self.symbols_to_id
                        .get(s)
                        .copied()
                        .or_else(|| self.symbols_to_id.get("<unk>").copied())
                        .unwrap_or(0)
                })
                .collect();
            let stress: Vec<usize> = sent.tones.iter().map(|&t| t as usize).collect();
            if ids.len() > self.trunk.config.max_tokens {
                continue;
            }
            let eff_speed = (sent.default_speed * mult).clamp(0.25, 3.0);
            let options = TtsOptions {
                voice: 0,
                speed: eff_speed,
                pitch_shift: 0.0,
                pitch_range: 1.0,
                seed: idx as u32,
            };
            let mut out = self
                .trunk
                .synthesize_with_film::<String>(
                    &ids,
                    &stress,
                    &options,
                    Some(&adapter.adapter),
                    None,
                    None,
                    Ok,
                )
                .map_err(|e| format!("mili synthesis failed: {e}"))?;

            limit_peak(&mut out.audio)?;
            if !out.audio.is_empty() {
                on_chunk(out.audio)?;
            }
        }
        Ok(())
    }
}
