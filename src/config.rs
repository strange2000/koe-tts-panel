use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    /// Explicitly opt-in to non-loopback binding (e.g. `0.0.0.0`). Requires a non-empty `api_token`.
    pub allow_remote: bool,
    /// Bearer / `api-key` token required on `/v1/*` when `allow_remote` is enabled on non-loopback hosts.
    pub api_token: String,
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
    /// Preferred GitHub Release mirror for in-app self-updates (`auto` | `direct` | custom prefix URL).
    #[serde(default = "default_update_mirror")]
    pub update_mirror: String,
    /// Default voice for ZH/EN when caller asks for `auto` / `default` / `mimo_default`.
    pub default_zh_en_voice: String,
    /// Default voice for Japanese when caller asks for `auto` / `default` / `mimo_default`.
    pub default_ja_voice: String,
    /// Global speaking speed multiplier (`1.0` uses per-language calibrated defaults).
    pub default_speed: f32,
    /// Easter egg: route English text to Japanese `chibi-tts` for fun Katakana/Japanglish pronunciation.
    #[serde(default)]
    pub japanglish_easter_egg: bool,
    /// Mapping of external client voice names (MiMo / OpenAI) to local voice IDs.
    pub voice_aliases: BTreeMap<String, String>,
    /// Preserves unknown fields written by newer versions (e.g. dual-OS shared drives)
    /// so saving settings from an older version never strips newer options.
    #[serde(flatten)]
    pub extra: BTreeMap<String, toml::Value>,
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
            allow_remote: false,
            api_token: String::new(),
            open_on_start: true,
            app_icon_theme: "auto".into(),
            tray_icon_mode: "mono".into(),
            hf_mirror: "https://huggingface.co".into(),
            update_mirror: default_update_mirror(),
            default_zh_en_voice: "suqing".into(),
            default_ja_voice: "mio".into(),
            default_speed: 1.0,
            japanglish_easter_egg: false,
            voice_aliases,
            extra: BTreeMap::new(),
        }
    }
}

impl AppConfig {
    pub fn sanitize(&mut self) {
        self.host = self.host.trim().to_string();
        if self.host.is_empty() {
            self.host = "127.0.0.1".into();
        }
        self.api_token = self.api_token.trim().to_string();
        self.update_mirror = self.update_mirror.trim().trim_end_matches('/').to_string();
        if self.update_mirror.is_empty() {
            self.update_mirror = default_update_mirror();
        }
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

    pub fn validate_network_exposure(&self) -> Result<(), String> {
        if !is_loopback_host(&self.host) {
            if !self.allow_remote {
                return Err(
                    "监听非本机地址（如 0.0.0.0）存在局域网暴露风险，请先明确开启「允许局域网访问」并设置访问令牌（API Token）"
                        .into(),
                );
            }
            if self.api_token.trim().len() < 8 {
                return Err("允许非本机/局域网访问时，必须设置至少 8 位的访问令牌（API Token）".into());
            }
        }
        Ok(())
    }

    pub fn load_or_create(path: &Path) -> Self {
        if let Ok(raw) = fs::read_to_string(path)
            && let Ok(mut parsed) = toml::from_str::<AppConfig>(&raw)
        {
            parsed.sanitize();
            return parsed;
        }
        let cfg = Self::default();
        let _ = cfg.save(path);
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut clean = self.clone();
        clean.sanitize();
        // Convert to a `toml::Table` first so scalar fields inside `extra` are always emitted
        // before sub-tables like `[voice_aliases]` (preventing `ValueAfterTable` errors).
        let table = toml::Value::try_from(&clean)
            .map_err(|e| format!("failed to build config table: {e}"))?;
        let serialized = toml::to_string_pretty(&table)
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
        let display_host = if self.host == "0.0.0.0" || self.host == "::" {
            "127.0.0.1"
        } else {
            self.host.as_str()
        };
        format!("http://{}:{}", display_host, self.port)
    }
}

fn default_update_mirror() -> String {
    "auto".into()
}

pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().trim_matches(['[', ']']);
    h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "::1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_hosts_are_recognized() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("LOCALHOST"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("192.168.1.10"));
    }

    #[test]
    fn non_loopback_requires_explicit_opt_in_and_token() {
        let mut cfg = AppConfig::default();
        assert!(cfg.validate_network_exposure().is_ok());

        cfg.host = "0.0.0.0".into();
        assert!(cfg.validate_network_exposure().is_err());

        cfg.allow_remote = true;
        assert!(cfg.validate_network_exposure().is_err());

        cfg.api_token = "short".into();
        assert!(cfg.validate_network_exposure().is_err());

        cfg.api_token = "my-secret-lan-token-123".into();
        assert!(cfg.validate_network_exposure().is_ok());
    }

    #[test]
    fn unknown_future_config_fields_survive_save_roundtrip() {
        let raw = r#"
host = "127.0.0.1"
port = 18765
future_scalar_flag = true
future_count = 42

[voice_aliases]
alloy = "auto"

[future_section]
mode = "experimental"
"#;
        let parsed: AppConfig = toml::from_str(raw).expect("parse config with unknown fields");
        assert_eq!(
            parsed.extra.get("future_scalar_flag"),
            Some(&toml::Value::Boolean(true))
        );
        assert_eq!(
            parsed.extra.get("future_count"),
            Some(&toml::Value::Integer(42))
        );
        assert!(parsed.extra.contains_key("future_section"));

        let tmp = std::env::temp_dir().join(format!(
            "koe-cfg-roundtrip-{}.toml",
            std::process::id()
        ));
        parsed.save(&tmp).expect("save config with mixed scalar/table extras");
        let reloaded = AppConfig::load_or_create(&tmp);
        let _ = fs::remove_file(&tmp);

        assert_eq!(
            reloaded.extra.get("future_scalar_flag"),
            Some(&toml::Value::Boolean(true))
        );
        assert_eq!(
            reloaded.extra.get("future_count"),
            Some(&toml::Value::Integer(42))
        );
        assert_eq!(
            reloaded
                .extra
                .get("future_section")
                .and_then(|v| v.get("mode"))
                .and_then(|v| v.as_str()),
            Some("experimental")
        );
    }
}
