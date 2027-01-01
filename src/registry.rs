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
}

impl EngineKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Mili => "mili",
            Self::Chibi => "chibi",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ModelArtifact {
    pub engine: EngineKind,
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
        sha256: None,
    },
];

pub fn artifact_local_path(paths: &AppPaths, a: &ModelArtifact) -> PathBuf {
    match a.engine {
        EngineKind::Mili => paths.mili_dir.join(a.local_name),
        EngineKind::Chibi => paths.chibi_dir.join(a.local_name),
    }
}

pub fn artifacts_for_filter(filter: &str) -> Vec<&'static ModelArtifact> {
    match filter.trim().to_ascii_lowercase().as_str() {
        "mili" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::Mili).collect(),
        "chibi" => ARTIFACTS.iter().filter(|a| a.engine == EngineKind::Chibi).collect(),
        _ => ARTIFACTS.iter().collect(),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct EngineModelStatus {
    pub id: String,
    pub name: String,
    pub languages: Vec<String>,
    pub license: String,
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
    let specs = [
        (
            EngineKind::Mili,
            "mili-tts v0.3",
            vec!["zh".into(), "en".into()],
            "Apache-2.0",
        ),
        (
            EngineKind::Chibi,
            "chibi-tts",
            vec!["ja".into()],
            "Apache-2.0",
        ),
    ];

    specs
        .into_iter()
        .map(|(kind, name, languages, license)| {
            let list: Vec<&ModelArtifact> = ARTIFACTS.iter().filter(|a| a.engine == kind).collect();
            let mut downloaded_files = 0usize;
            let mut installed_bytes = 0u64;
            let mut expected_bytes = 0u64;
            for a in &list {
                expected_bytes += a.expected_bytes;
                let p = artifact_local_path(paths, a);
                if let Ok(meta) = fs::metadata(&p) {
                    if meta.len() > 0 {
                        downloaded_files += 1;
                        installed_bytes += meta.len();
                    }
                }
            }
            EngineModelStatus {
                id: kind.id().into(),
                name: name.into(),
                languages,
                license: license.into(),
                ready: downloaded_files == list.len(),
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
    let total_files = list.len();
    let total_bytes: u64 = list.iter().map(|a| a.expected_bytes).sum();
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

    let client = reqwest::Client::builder()
        .user_agent("koe-tts-panel/0.1.0")
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))?;

    let mut accumulated_bytes: u64 = 0;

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

        let url = format!("{}/{}/resolve/main/{}", base, art.repo, art.remote_path);
        if print_cli {
            println!("[{}/{}] Downloading {} ...", idx + 1, total_files, art.local_name);
        }
        if let Some(ref p) = progress {
            let mut g = p.write().await;
            g.current_file = art.local_name.into();
            g.message = format!("Downloading {}...", art.local_name);
        }

        let resp = match client.get(&url).send().await {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("download failed for {}: {e}", art.local_name);
                mark_progress_error(&progress, &msg).await;
                return Err(msg);
            }
        };

        if !resp.status().is_success() {
            let msg = format!(
                "HTTP {} downloading {} from {}",
                resp.status(),
                art.local_name,
                url
            );
            mark_progress_error(&progress, &msg).await;
            return Err(msg);
        }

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
