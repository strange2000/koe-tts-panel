use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::RwLock;

use crate::paths::AppPaths;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Mili,
    Chibi,
    PiperKo,
    PiperFr,
    PiperFrUpmc,
    PiperFrTom,
    PiperEs,
    PiperEsSharvard,
    PiperEsClaude,
    PiperPt,
    PiperPtCadu,
}

impl EngineKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Mili => "mili",
            Self::Chibi => "chibi",
            Self::PiperKo => "piper_ko",
            Self::PiperFr => "piper_fr",
            Self::PiperFrUpmc => "piper_fr_upmc",
            Self::PiperFrTom => "piper_fr_tom",
            Self::PiperEs => "piper_es",
            Self::PiperEsSharvard => "piper_es_sharvard",
            Self::PiperEsClaude => "piper_es_claude",
            Self::PiperPt => "piper_pt",
            Self::PiperPtCadu => "piper_pt_cadu",
        }
    }

    pub const fn is_piper(self) -> bool {
        !matches!(self, Self::Mili | Self::Chibi)
    }
}

#[derive(Clone, Debug)]
pub struct ModelArtifact {
    pub engine: EngineKind,
    #[allow(dead_code)]
    pub id: &'static str,
    pub repo: &'static str,
    pub remote_path: &'static str,
    pub local_name: &'static str,
    pub expected_bytes: u64,
    /// Optional SHA-256 hex digest (`None` for tiny non-LFS text files like `words.tsv`).
    pub sha256: Option<&'static str>,
}

/// Pinned model registry for v0.1 (`mili-tts` ZH-EN v0.3.1+ & `chibi-tts` JA).
pub const ARTIFACTS: &[ModelArtifact] = &[
    // --- mili-tts (ZH + EN bilingual frozen trunk + 3x 126 KiB FiLM adapters + mili-yomi-zh) ---
    ModelArtifact {
        engine: EngineKind::Mili,
        id: "mili-trunk",
        repo: "kevinzhow/mili-tts",
        remote_path: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf",
        local_name: "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf",
        expected_bytes: 5_067_648,
        sha256: Some("7d906c8c849f80d1bec8a5b61e368c3bcbd0ac3d2d1cdcf8dfcf5fe550d3b5a6"),
    },
    ModelArtifact {
        engine: EngineKind::Mili,
        id: "mili-suqing",
        repo: "kevinzhow/mili-tts",
        remote_path: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf",
        local_name: "suqing.film.gguf",
        expected_bytes: 128_992,
        sha256: Some("0bda8bbb64a0ef5a8d24eca13f08332145273f5da3faa57625a42e9263547c08"),
    },
    ModelArtifact {
        engine: EngineKind::Mili,
        id: "mili-linxi",
        repo: "kevinzhow/mili-tts",
        remote_path: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf",
        local_name: "linxi.film.gguf",
        expected_bytes: 128_992,
        sha256: Some("7165b0314f631c36df56e6b89367e212087c939e13638d444d749d0fd1bae85b"),
    },
    ModelArtifact {
        engine: EngineKind::Mili,
        id: "mili-luchuan",
        repo: "kevinzhow/mili-tts",
        remote_path: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf",
        local_name: "luchuan.film.gguf",
        expected_bytes: 128_992,
        sha256: Some("6e58988e787758a763e47332b47d80ca2c78d8492eabbaed4d6e4835bc118df6"),
    },
    ModelArtifact {
        engine: EngineKind::Mili,
        id: "mili-yomi-zh",
        repo: "kevinzhow/mili-tts",
        remote_path: "mili-yomi-zh/mili-yomi-zh-q4_1.gguf",
        local_name: "mili-yomi-zh-q4_1.gguf",
        expected_bytes: 1_969_088,
        sha256: Some("fe32d8f5f578ffae197ff47a2e3851adc4b15ceafe1a2394245f40fe69d10a7d"),
    },
    // --- chibi-tts (Japanese int8 acoustic + int4 yomi + base words.tsv) ---
    ModelArtifact {
        engine: EngineKind::Chibi,
        id: "chibi-tts",
        repo: "simulacra-inc/chibi-tts",
        remote_path: "chibi-runtime/chibi-tts-int8.gguf",
        local_name: "chibi-tts-int8.gguf",
        expected_bytes: 5_050_656,
        sha256: Some("38b778d93e4defa6567f4ecf976be129b7e39ae456b16996d4a2fe670a248b66"),
    },
    ModelArtifact {
        engine: EngineKind::Chibi,
        id: "chibi-yomi",
        repo: "simulacra-inc/chibi-yomi",
        remote_path: "chibi-runtime/chibi-yomi-int4.gguf",
        local_name: "chibi-yomi-int4.gguf",
        expected_bytes: 6_764_960,
        sha256: Some("a3257c28c7c8666c9918bcd59e9865098d94382af58bb515198816bade85a873"),
    },
    ModelArtifact {
        engine: EngineKind::Chibi,
        id: "chibi-words",
        repo: "simulacra-inc/chibi-yomi",
        remote_path: "words.tsv",
        local_name: "words.tsv",
        expected_bytes: 193_974,
        sha256: Some("81fe65501b38d1428b8b23b721163d4cd80a2add9789f30fa1b66f799c0e5c3e"),
    },
    // --- Piper multilingual FP32 VITS ONNX voices (MIT, opt-in per language) ---
    ModelArtifact {
        engine: EngineKind::PiperKo,
        id: "piper-ko-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "ko/ko_KR/kss/medium/ko_KR-kss-medium.onnx",
        local_name: "ko_KR-kss-medium.onnx",
        expected_bytes: 63_221_984,
        sha256: Some("4c734a734ae97d708ef94f147ad920d92b625a8a195b2c045ab3064c29ee0281"),
    },
    ModelArtifact {
        engine: EngineKind::PiperKo,
        id: "piper-ko-json",
        repo: "rhasspy/piper-voices",
        remote_path: "ko/ko_KR/kss/medium/ko_KR-kss-medium.onnx.json",
        local_name: "ko_KR-kss-medium.onnx.json",
        expected_bytes: 6_222,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperFr,
        id: "piper-fr-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "fr/fr_FR/siwis/medium/fr_FR-siwis-medium.onnx",
        local_name: "fr_FR-siwis-medium.onnx",
        expected_bytes: 63_221_984,
        sha256: Some("b1d946fd68d0347155fa59bce0a018924abbef3c1561181db45ca463d83963ef"),
    },
    ModelArtifact {
        engine: EngineKind::PiperFr,
        id: "piper-fr-json",
        repo: "rhasspy/piper-voices",
        remote_path: "fr/fr_FR/siwis/medium/fr_FR-siwis-medium.onnx.json",
        local_name: "fr_FR-siwis-medium.onnx.json",
        expected_bytes: 6_369,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperFrUpmc,
        id: "piper-fr-upmc-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "fr/fr_FR/upmc/medium/fr_FR-upmc-medium.onnx",
        local_name: "fr_FR-upmc-medium.onnx",
        expected_bytes: 76_753_841,
        sha256: Some("5fb1f33170653efe62f5d209d7c89743c5402e24e6010cb0b66cd39ec836e315"),
    },
    ModelArtifact {
        engine: EngineKind::PiperFrUpmc,
        id: "piper-fr-upmc-json",
        repo: "rhasspy/piper-voices",
        remote_path: "fr/fr_FR/upmc/medium/fr_FR-upmc-medium.onnx.json",
        local_name: "fr_FR-upmc-medium.onnx.json",
        expected_bytes: 6_307,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperFrTom,
        id: "piper-fr-tom-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "fr/fr_FR/tom/medium/fr_FR-tom-medium.onnx",
        local_name: "fr_FR-tom-medium.onnx",
        expected_bytes: 63_511_038,
        sha256: Some("bf65074ccdeeeeaa832e75edb1c0a513c01c9a972bdf085ff8a6e71ea234fd41"),
    },
    ModelArtifact {
        engine: EngineKind::PiperFrTom,
        id: "piper-fr-tom-json",
        repo: "rhasspy/piper-voices",
        remote_path: "fr/fr_FR/tom/medium/fr_FR-tom-medium.onnx.json",
        local_name: "fr_FR-tom-medium.onnx.json",
        expected_bytes: 4_959,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperEs,
        id: "piper-es-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "es/es_ES/davefx/medium/es_ES-davefx-medium.onnx",
        local_name: "es_ES-davefx-medium.onnx",
        expected_bytes: 63_221_984,
        sha256: Some("d2c9224e122321aac3c33343957fff4d0f465226cb74c66b0f520ca3f8c0dd07"),
    },
    ModelArtifact {
        engine: EngineKind::PiperEs,
        id: "piper-es-json",
        repo: "rhasspy/piper-voices",
        remote_path: "es/es_ES/davefx/medium/es_ES-davefx-medium.onnx.json",
        local_name: "es_ES-davefx-medium.onnx.json",
        expected_bytes: 6_175,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperEsSharvard,
        id: "piper-es-sharvard-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "es/es_ES/sharvard/medium/es_ES-sharvard-medium.onnx",
        local_name: "es_ES-sharvard-medium.onnx",
        expected_bytes: 76_753_841,
        sha256: Some("234dc4cf0fdb53ccb76b9b2c4d7ef1330364762674c1b78c1b62d8608c528a54"),
    },
    ModelArtifact {
        engine: EngineKind::PiperEsSharvard,
        id: "piper-es-sharvard-json",
        repo: "rhasspy/piper-voices",
        remote_path: "es/es_ES/sharvard/medium/es_ES-sharvard-medium.onnx.json",
        local_name: "es_ES-sharvard-medium.onnx.json",
        expected_bytes: 6_160,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperEsClaude,
        id: "piper-es-claude-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "es/es_MX/claude/high/es_MX-claude-high.onnx",
        local_name: "es_MX-claude-high.onnx",
        expected_bytes: 63_122_309,
        sha256: Some("3ef40a71ea63852cd8ab7e6fa7d2ecdcfa67a0b47c9c48e3f10e02ee02083ea0"),
    },
    ModelArtifact {
        engine: EngineKind::PiperEsClaude,
        id: "piper-es-claude-json",
        repo: "rhasspy/piper-voices",
        remote_path: "es/es_MX/claude/high/es_MX-claude-high.onnx.json",
        local_name: "es_MX-claude-high.onnx.json",
        expected_bytes: 4_963,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperPt,
        id: "piper-pt-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "pt/pt_BR/faber/medium/pt_BR-faber-medium.onnx",
        local_name: "pt_BR-faber-medium.onnx",
        expected_bytes: 63_221_984,
        sha256: Some("75e913eb463db0b6ac7ddf68d3e4c9ac19ace36dc3b710a81039b448352b8ffc"),
    },
    ModelArtifact {
        engine: EngineKind::PiperPt,
        id: "piper-pt-json",
        repo: "rhasspy/piper-voices",
        remote_path: "pt/pt_BR/faber/medium/pt_BR-faber-medium.onnx.json",
        local_name: "pt_BR-faber-medium.onnx.json",
        expected_bytes: 6_257,
        sha256: None,
    },
    ModelArtifact {
        engine: EngineKind::PiperPtCadu,
        id: "piper-pt-cadu-onnx",
        repo: "rhasspy/piper-voices",
        remote_path: "pt/pt_BR/cadu/medium/pt_BR-cadu-medium.onnx",
        local_name: "pt_BR-cadu-medium.onnx",
        expected_bytes: 63_221_984,
        sha256: Some("d5a662e3f606d5a49dd29ba9ce90c304ae45dd9543f8b0c773bcb0de282499de"),
    },
    ModelArtifact {
        engine: EngineKind::PiperPtCadu,
        id: "piper-pt-cadu-json",
        repo: "rhasspy/piper-voices",
        remote_path: "pt/pt_BR/cadu/medium/pt_BR-cadu-medium.onnx.json",
        local_name: "pt_BR-cadu-medium.onnx.json",
        expected_bytes: 6_256,
        sha256: None,
    },
];

pub fn artifact_local_path(paths: &AppPaths, a: &ModelArtifact) -> PathBuf {
    match a.engine {
        EngineKind::Mili => paths.mili_dir.join(a.local_name),
        EngineKind::Chibi => paths.chibi_dir.join(a.local_name),
        _ => paths.piper_dir.join(a.local_name),
    }
}

pub fn artifacts_for_filter(filter: &str) -> Vec<&'static ModelArtifact> {
    match filter.trim().to_ascii_lowercase().as_str() {
        "mili" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::Mili).collect(),
        "chibi" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::Chibi).collect(),
        "piper_ko" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperKo).collect(),
        "piper_fr" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperFr).collect(),
        "piper_fr_upmc" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperFrUpmc).collect(),
        "piper_fr_tom" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperFrTom).collect(),
        "piper_es" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperEs).collect(),
        "piper_es_sharvard" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperEsSharvard).collect(),
        "piper_es_claude" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperEsClaude).collect(),
        "piper_pt" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperPt).collect(),
        "piper_pt_cadu" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::PiperPtCadu).collect(),
        // Default "all" downloads only the lightweight pure-Rust core engines (~19 MB).
        _ => ARTIFACTS
            .iter()
            .filter(|a| matches!(a.engine, EngineKind::Mili | EngineKind::Chibi))
            .collect(),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct EngineModelStatus {
    pub id: String,
    pub name: String,
    pub languages: Vec<String>,
    pub license: String,
    pub optional: bool,
    pub requires_onnx: bool,
    pub runtime_ready: bool,
    pub ready: bool,
    pub downloaded_files: usize,
    pub total_files: usize,
    pub installed_bytes: u64,
    pub expected_bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DownloadProgress {
    pub active: bool,
    pub target: String,
    pub current_file: String,
    pub completed_files: usize,
    pub total_files: usize,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub message: String,
    pub error: Option<String>,
}

pub type SharedDownloadProgress = Arc<RwLock<DownloadProgress>>;

pub fn verify_file_integrity(path: &Path, expected_sha256: Option<&str>) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.len() == 0 {
        return false;
    }
    let Some(expected) = expected_sha256 else {
        return true;
    };
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let digest = hex::encode(Sha256::digest(&bytes));
    digest.eq_ignore_ascii_case(expected)
}

pub fn inspect_engine_statuses(paths: &AppPaths) -> Vec<EngineModelStatus> {
    let ort_ready = crate::engine::onnx_rt::is_runtime_ready(paths);
    let specs = [
        (
            EngineKind::Mili,
            "mili-tts v0.3",
            vec!["zh".into(), "en".into()],
            "Apache-2.0",
            false,
            false,
        ),
        (
            EngineKind::Chibi,
            "chibi-tts",
            vec!["ja".into()],
            "Apache-2.0",
            false,
            false,
        ),
        (
            EngineKind::PiperKo,
            "KSS · 韩语女声",
            vec!["ko".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperFr,
            "Siwis · 法语女声",
            vec!["fr".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperFrUpmc,
            "UPMC · 法语男女双声 (Jessica + Pierre)",
            vec!["fr".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperFrTom,
            "Tom · 法语男声",
            vec!["fr".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperEs,
            "DaveFX · 西班牙语男声",
            vec!["es".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperEsSharvard,
            "Sharvard · 西班牙语男女双声",
            vec!["es".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperEsClaude,
            "Claude · 拉美西语女声 (High)",
            vec!["es".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperPt,
            "Faber · 葡萄牙语男声",
            vec!["pt".into()],
            "MIT",
            true,
            true,
        ),
        (
            EngineKind::PiperPtCadu,
            "Cadu · 葡萄牙语男声",
            vec!["pt".into()],
            "MIT",
            true,
            true,
        ),
    ];

    specs
        .into_iter()
        .map(|(kind, name, languages, license, optional, requires_onnx)| {
            let list: Vec<&ModelArtifact> = ARTIFACTS.iter().filter(|a| a.engine == kind).collect();
            let mut downloaded_files = 0usize;
            let mut installed_bytes = 0u64;
            let mut expected_bytes = 0u64;
            for a in &list {
                expected_bytes += a.expected_bytes;
                let p = artifact_local_path(paths, a);
                if let Ok(meta) = fs::metadata(&p)
                    && meta.len() > 0
                {
                    downloaded_files += 1;
                    installed_bytes += meta.len();
                }
            }
            let rt_ok = !requires_onnx || ort_ready;
            EngineModelStatus {
                id: kind.id().into(),
                name: name.into(),
                languages,
                license: license.into(),
                optional,
                requires_onnx,
                runtime_ready: rt_ok,
                ready: downloaded_files == list.len() && rt_ok,
                downloaded_files,
                total_files: list.len(),
                installed_bytes,
                expected_bytes,
            }
        })
        .collect()
}

pub fn delete_engine_models(paths: &AppPaths, engine: &str) -> Result<usize, String> {
    let mut removed = 0usize;
    for a in artifacts_for_filter(engine) {
        let p = artifact_local_path(paths, a);
        if p.exists() {
            fs::remove_file(&p).map_err(|e| format!("failed to delete {}: {e}", p.display()))?;
            removed += 1;
        }
    }
    // Automatically clean up the ONNX Runtime shared library once no Piper voices remain.
    if engine.starts_with("piper") && !crate::engine::piper::any_piper_voice_downloaded(paths) {
        crate::engine::onnx_rt::remove_local_runtime(paths);
    }
    Ok(removed)
}

pub async fn download_models(
    paths: &AppPaths,
    filter: &str,
    mirror_base: &str,
    progress: Option<SharedDownloadProgress>,
    print_cli: bool,
) -> Result<(), String> {
    paths
        .ensure_dirs()
        .map_err(|e| format!("failed to create model directories: {e}"))?;

    let list = artifacts_for_filter(filter);
    let needs_ort = list.iter().any(|a| a.engine.is_piper());
    let ort_extra_bytes = if needs_ort && !crate::engine::onnx_rt::is_runtime_ready(paths) {
        crate::engine::onnx_rt::current_runtime_artifact()
            .map(|s| s.expected_bytes)
            .unwrap_or(0)
    } else {
        0
    };
    let total_files = list.len();
    let total_bytes: u64 = list
        .iter()
        .map(|a| a.expected_bytes)
        .sum::<u64>()
        .saturating_add(ort_extra_bytes);
    let base = mirror_base.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        "https://huggingface.co"
    } else {
        base
    };

    if let Some(ref p) = progress {
        let mut guard = p.write().await;
        *guard = DownloadProgress {
            active: true,
            target: filter.to_string(),
            current_file: String::new(),
            completed_files: 0,
            total_files,
            downloaded_bytes: 0,
            total_bytes,
            message: "Checking local files...".into(),
            error: None,
        };
    }

    if needs_ort
        && let Err(e) =
            crate::engine::onnx_rt::ensure_runtime_downloaded(paths, progress.clone(), print_cli)
                .await
    {
        mark_progress_error(&progress, &e).await;
        return Err(e);
    }

    let client = build_http_client()?;

    let mut accumulated_bytes: u64 = ort_extra_bytes;

    for (idx, art) in list.iter().enumerate() {
        let dest = artifact_local_path(paths, art);
        if verify_file_integrity(&dest, art.sha256) {
            accumulated_bytes += art.expected_bytes;
            if print_cli {
                println!("[{}/{}] OK (cached) {}", idx + 1, total_files, art.local_name);
            }
            if let Some(ref p) = progress {
                let mut g = p.write().await;
                g.completed_files = idx + 1;
                g.downloaded_bytes = accumulated_bytes.min(total_bytes);
                g.current_file = art.local_name.into();
                g.message = format!("Verified cached {}", art.local_name);
            }
            continue;
        }

        let primary_url = format!("{}/{}/resolve/main/{}", base, art.repo, art.remote_path);
        let fallback_url = if base.contains("huggingface.co") {
            Some(format!(
                "https://hf-mirror.com/{}/resolve/main/{}",
                art.repo, art.remote_path
            ))
        } else {
            None
        };

        if print_cli {
            println!("[{}/{}] Downloading {} ...", idx + 1, total_files, art.local_name);
        }
        if let Some(ref p) = progress {
            let mut g = p.write().await;
            g.current_file = art.local_name.into();
            g.message = format!("正在下载 {}...", art.local_name);
        }

        let (resp, used_url) = match client.get(&primary_url).send().await {
            Ok(r) if r.status().is_success() => (r, primary_url.clone()),
            first_err => {
                if let Some(ref fb) = fallback_url {
                    if let Some(ref p) = progress {
                        let mut g = p.write().await;
                        g.message = format!("直连失败，自动切换 hf-mirror.com 下载 {}...", art.local_name);
                    }
                    match client.get(fb).send().await {
                        Ok(r) if r.status().is_success() => (r, fb.clone()),
                        Ok(r) => {
                            let msg = format!(
                                "下载 {} 失败（镜像返回 HTTP {}）",
                                art.local_name,
                                r.status()
                            );
                            mark_progress_error(&progress, &msg).await;
                            return Err(msg);
                        }
                        Err(e2) => {
                            let first_reason = match first_err {
                                Ok(r) => format!("HTTP {}", r.status()),
                                Err(e1) => format!("{e1:#}"),
                            };
                            let msg = format!(
                                "下载 {} 失败（官方: {}；镜像: {:#}）",
                                art.local_name, first_reason, e2
                            );
                            mark_progress_error(&progress, &msg).await;
                            return Err(msg);
                        }
                    }
                } else {
                    let msg = match first_err {
                        Ok(r) => format!(
                            "HTTP {} downloading {} from {}",
                            r.status(),
                            art.local_name,
                            primary_url
                        ),
                        Err(e) => format!("下载 {} 失败: {e:#}", art.local_name),
                    };
                    mark_progress_error(&progress, &msg).await;
                    return Err(msg);
                }
            }
        };
        let _ = used_url;

        let tmp = dest.with_extension("part");
        let mut file = tokio::fs::File::create(&tmp)
            .await
            .map_err(|e| format!("failed to create {}: {e}", tmp.display()))?;

        let mut hasher = Sha256::new();
        let mut stream = resp.bytes_stream();
        let mut file_bytes: u64 = 0;

        while let Some(chunk_res) = stream.next().await {
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    let msg = format!("network error while downloading {}: {e}", art.local_name);
                    mark_progress_error(&progress, &msg).await;
                    return Err(msg);
                }
            };
            hasher.update(&chunk);
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("disk write error for {}: {e}", art.local_name))?;
            file_bytes += chunk.len() as u64;
            if let Some(ref p) = progress {
                let mut g = p.write().await;
                g.downloaded_bytes = (accumulated_bytes + file_bytes).min(total_bytes);
            }
        }
        file.flush()
            .await
            .map_err(|e| format!("flush error for {}: {e}", art.local_name))?;
        drop(file);

        if let Some(expected_hash) = art.sha256 {
            let actual_hash = hex::encode(hasher.finalize());
            if !actual_hash.eq_ignore_ascii_case(expected_hash) {
                let _ = tokio::fs::remove_file(&tmp).await;
                let msg = format!(
                    "SHA-256 mismatch for {}: expected {}, got {}",
                    art.local_name, expected_hash, actual_hash
                );
                mark_progress_error(&progress, &msg).await;
                return Err(msg);
            }
        }

        if dest.exists() {
            let _ = tokio::fs::remove_file(&dest).await;
        }
        tokio::fs::rename(&tmp, &dest)
            .await
            .map_err(|e| format!("failed to finalize {}: {e}", dest.display()))?;

        accumulated_bytes += art.expected_bytes;
        if let Some(ref p) = progress {
            let mut g = p.write().await;
            g.completed_files = idx + 1;
            g.downloaded_bytes = accumulated_bytes.min(total_bytes);
            g.message = format!("Verified {}", art.local_name);
        }
    }

    if let Some(ref p) = progress {
        let mut g = p.write().await;
        g.active = false;
        g.completed_files = total_files;
        g.downloaded_bytes = total_bytes;
        g.message = "All requested models are ready.".into();
    }

    Ok(())
}

async fn mark_progress_error(progress: &Option<SharedDownloadProgress>, msg: &str) {
    if let Some(p) = progress {
        let mut g = p.write().await;
        g.active = false;
        g.error = Some(msg.to_string());
        g.message = msg.to_string();
    }
}

pub(crate) fn build_http_client() -> Result<reqwest::Client, String> {
    #[allow(unused_mut)]
    let mut builder = reqwest::Client::builder()
        .user_agent(concat!("koe-tts-panel/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20));

    // Explicitly apply Windows Registry system proxy if no proxy env var is set,
    // ensuring Clash / Mihomo / v2ray system proxies work reliably when double-clicked.
    #[cfg(target_os = "windows")]
    if std::env::var_os("HTTPS_PROXY").is_none()
        && std::env::var_os("https_proxy").is_none()
        && std::env::var_os("ALL_PROXY").is_none()
        && let Some(proxy_url) = read_windows_system_proxy()
        && let Ok(proxy) = reqwest::Proxy::all(&proxy_url)
    {
        builder = builder.proxy(proxy);
    }

    builder
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

#[cfg(target_os = "windows")]
fn read_windows_system_proxy() -> Option<String> {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };

    let subkey: Vec<u16> =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0"
            .encode_utf16()
            .collect();

    let enable_name: Vec<u16> = "ProxyEnable\0".encode_utf16().collect();
    let mut enabled: u32 = 0;
    let mut enable_size: u32 = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            enable_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut enabled as *mut u32).cast(),
            &mut enable_size,
        )
    };
    if st != 0 || enabled == 0 {
        return None;
    }

    let server_name: Vec<u16> = "ProxyServer\0".encode_utf16().collect();
    let mut buf = vec![0u16; 512];
    let mut buf_bytes = (buf.len() * 2) as u32;
    let st2 = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            server_name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut buf_bytes,
        )
    };
    if st2 != 0 || buf_bytes == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let raw = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    if raw.is_empty() {
        return None;
    }

    // Handle either `127.0.0.1:7890` or `http=127.0.0.1:7890;https=127.0.0.1:7890`.
    let picked = if raw.contains('=') {
        raw.split(';')
            .find_map(|part| {
                let (k, v) = part.split_once('=')?;
                if k.trim().eq_ignore_ascii_case("https") {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            })
            .or_else(|| {
                raw.split(';').find_map(|part| {
                    let (k, v) = part.split_once('=')?;
                    if k.trim().eq_ignore_ascii_case("http") {
                        Some(v.trim().to_string())
                    } else {
                        None
                    }
                })
            })?
    } else {
        raw
    };

    if picked.contains("://") {
        Some(picked)
    } else {
        Some(format!("http://{picked}"))
    }
}
