use std::fs;
use std::path::{Path, PathBuf};

/// Resolves all portable data paths relative to the executable directory (or `--data-dir`).
/// On macOS `.app` bundles (`Foo.app/Contents/MacOS/koe-tts-panel`), resolves to the parent
/// folder containing `Foo.app` so Windows `.exe` and macOS `.app` on a shared dual-boot drive
/// share the exact same `models/`, `dicts/`, and `config.toml`.
#[derive(Clone, Debug)]
pub struct AppPaths {
    pub root: PathBuf,
    pub models_dir: PathBuf,
    pub mili_dir: PathBuf,
    pub chibi_dir: PathBuf,
    pub piper_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub dicts_dir: PathBuf,
    pub config_file: PathBuf,
    pub log_file: PathBuf,
}

impl AppPaths {
    pub fn resolve(custom_data_dir: Option<&Path>) -> Self {
        let root = match custom_data_dir {
            Some(dir) => dir.to_path_buf(),
            None => default_portable_root(),
        };
        let models_dir = root.join("models");
        let mili_dir = models_dir.join("mili");
        let chibi_dir = models_dir.join("chibi");
        let piper_dir = models_dir.join("piper");
        let runtime_dir = models_dir.join("runtime").join(runtime_platform_tag());
        let dicts_dir = root.join("dicts");
        let config_file = root.join("config.toml");
        let log_file = root.join("koe-tts-panel.log");

        Self {
            root,
            models_dir,
            mili_dir,
            chibi_dir,
            piper_dir,
            runtime_dir,
            dicts_dir,
            config_file,
            log_file,
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.mili_dir)?;
        fs::create_dir_all(&self.chibi_dir)?;
        fs::create_dir_all(&self.piper_dir)?;
        fs::create_dir_all(&self.dicts_dir)?;
        // Clean up retired experimental v0.3.0 Kokoro ONNX artifacts if present.
        let legacy_kokoro = self.models_dir.join("kokoro");
        if legacy_kokoro.exists() {
            let _ = fs::remove_dir_all(legacy_kokoro);
        }
        Ok(())
    }

    pub fn zh_dict_path(&self) -> PathBuf {
        self.dicts_dir.join("zh_user_dict.tsv")
    }

    pub fn en_dict_path(&self) -> PathBuf {
        self.dicts_dir.join("en_user_dict.tsv")
    }

    pub fn ja_dict_path(&self) -> PathBuf {
        self.dicts_dir.join("ja_words.tsv")
    }

    /// Temporary directory for WebView2 user data on Windows, kept outside the portable
    /// folder so read-only install locations or shared exFAT drives never break WebView2.
    #[cfg(target_os = "windows")]
    pub fn webview_temp_dir() -> PathBuf {
        std::env::temp_dir().join("koe-tts-panel-wv2")
    }
}

fn runtime_platform_tag() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "win-x64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "osx-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "osx-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x64"
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
    )))]
    {
        "generic"
    }
}

fn default_portable_root() -> PathBuf {
    if let Ok(env_dir) = std::env::var("KOE_TTS_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    let Ok(exe) = std::env::current_exe() else {
        return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    };
    let Some(exe_dir) = exe.parent() else {
        return PathBuf::from(".");
    };

    // Detect macOS `.app/Contents/MacOS/<bin>` layout and step up to the `.app`'s parent folder.
    #[cfg(target_os = "macos")]
    if exe_dir.file_name().and_then(|n| n.to_str()) == Some("MacOS")
        && let Some(contents_dir) = exe_dir.parent()
        && contents_dir.file_name().and_then(|n| n.to_str()) == Some("Contents")
        && let Some(app_bundle) = contents_dir.parent()
        && app_bundle.extension().and_then(|e| e.to_str()) == Some("app")
        && let Some(bundle_parent) = app_bundle.parent()
    {
        return bundle_parent.to_path_buf();
    }

    exe_dir.to_path_buf()
}
