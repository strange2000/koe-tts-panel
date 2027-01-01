use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    /// Open GUI panel automatically on startup (first run always opens if models are missing).
    pub open_on_start: bool,
    /// App / Window / Dock / Web icon color edition (`auto` | `light` | `dark`). Never monochrome.
    pub app_icon_theme: String,
    /// Windows tray & macOS menu-bar icon mode:
    /// - `mono`: monochrome silhouette strictly locked to system dark/light (Day=black wings-spread, Night=white perched)
    /// - `color_auto`: color icon following system dark/light
    /// - `color_light`: color icon always Light Titanium (wings-spread)
    /// - `color_dark`: color icon always Dark Space-Gray (perched)
    pub tray_icon_mode: String,
    /// Preferred Hugging Face base URL (`https://huggingface.co` or `https://hf-mirror.com`).
    pub hf_mirror: String,
    /// Default voice for ZH/EN when caller asks for `auto` / `default` / `mimo_default`.
    pub default_zh_en_voice: String,
    /// Default voice for Japanese when caller asks for `auto` / `default` / `mimo_default`.
    pub default_ja_voice: String,
    /// Global speaking speed multiplier (`1.0` uses per-language calibrated defaults).
    pub default_speed: f32,
    /// Mapping of external client voice names (MiMo / OpenAI) to local voice IDs.
    pub voice_aliases: BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut voice_aliases = BTreeMap::new();
        // MiMo preset voice mappings
        voice_aliases.insert("mimo_default".into(), "auto".into());
        voice_aliases.insert("冰糖".into(), "suqing".into());
        voice_aliases.insert("茉莉".into(), "linxi".into());
        voice_aliases.insert("苏打".into(), "luchuan".into());
        voice_aliases.insert("白桦".into(), "luchuan".into());
        voice_aliases.insert("Mia".into(), "suqing".into());
        voice_aliases.insert("Chloe".into(), "linxi".into());
        voice_aliases.insert("Milo".into(), "luchuan".into());
        voice_aliases.insert("Dean".into(), "luchuan".into());
        // OpenAI TTS default voice mappings
        voice_aliases.insert("alloy".into(), "auto".into());
        voice_aliases.insert("nova".into(), "suqing".into());
        voice_aliases.insert("shimmer".into(), "linxi".into());
        voice_aliases.insert("echo".into(), "luchuan".into());
        voice_aliases.insert("onyx".into(), "luchuan".into());
        voice_aliases.insert("fable".into(), "mio".into());

        Self {
            host: "127.0.0.1".into(),
            port: 18765,
            open_on_start: true,
            app_icon_theme: "auto".into(),
            tray_icon_mode: "mono".into(),
            hf_mirror: "https://huggingface.co".into(),
            default_zh_en_voice: "suqing".into(),
            default_ja_voice: "mio".into(),
            default_speed: 1.0,
            voice_aliases,
        }
    }
}

impl AppConfig {
    pub fn sanitize(&mut self) {
        self.app_icon_theme = match self.app_icon_theme.trim() {
            "light" => "light".into(),
            "dark" => "dark".into(),
            _ => "auto".into(),
        };
        self.tray_icon_mode = match self.tray_icon_mode.trim() {
            "color_auto" => "color_auto".into(),
            "color_light" => "color_light".into(),
            "color_dark" => "color_dark".into(),
            // Monochrome is strictly system-adaptive only (no manual white/black override).
            _ => "mono".into(),
        };
    }

    pub fn load_or_create(path: &Path) -> Self {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(mut parsed) = toml::from_str::<AppConfig>(&raw) {
                parsed.sanitize();
                return parsed;
            }
        }
        let cfg = Self::default();
        let _ = cfg.save(path);
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut clean = self.clone();
        clean.sanitize();
        let serialized = toml::to_string_pretty(&clean)
            .map_err(|e| format!("failed to serialize config: {e}"))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create config dir: {e}"))?;
        }
        fs::write(path, serialized).map_err(|e| format!("failed to write {}: {e}", path.display()))
    }

    pub fn bind_addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    pub fn base_http_url(&self) -> String {
        let display_host = if self.host == "0.0.0.0" {
            "127.0.0.1"
        } else {
            self.host.as_str()
        };
        format!("http://{}:{}", display_host, self.port)
    }
}
