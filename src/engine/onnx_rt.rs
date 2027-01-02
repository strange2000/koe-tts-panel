//! Opt-in dynamic ONNX Runtime (`ort` `load-dynamic`) manager.
//!
//! Keeps the default portable pure-Rust binary tiny (~11 MB, zero C++ linking) while allowing
//! users who opt into v0.3+ HD ONNX engines (e.g. Kokoro-82M) to download and SHA-256 verify
//! the official Microsoft ONNX Runtime shared library into `models/runtime/<platform>/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::paths::AppPaths;
use crate::registry::SharedDownloadProgress;

pub const ORT_VERSION: &str = "1.23.2";

#[derive(Clone, Copy, Debug)]
pub struct RuntimeArtifact {
    pub archive_name: &'static str,
    pub dylib_name: &'static str,
    pub expected_bytes: u64,
    pub sha256: &'static str,
}

impl RuntimeArtifact {
    pub fn download_url(&self) -> String {
        format!(
            "https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/{}",
            self.archive_name
        )
    }
}

pub fn current_runtime_artifact() -> Option<RuntimeArtifact> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some(RuntimeArtifact {
            archive_name: "onnxruntime-win-x64-1.23.2.zip",
            dylib_name: "onnxruntime.dll",
            expected_bytes: 78_127_794,
            sha256: "0b38df9af21834e41e73d602d90db5cb06dbd1ca618948b8f1d66d607ac9f3cd",
        })
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some(RuntimeArtifact {
            archive_name: "onnxruntime-osx-arm64-1.23.2.tgz",
            dylib_name: "libonnxruntime.dylib",
            expected_bytes: 9_999_931,
            sha256: "b4d513ab2b26f088c66891dbbc1408166708773d7cc4163de7bdca0e9bbb7856",
        })
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some(RuntimeArtifact {
            archive_name: "onnxruntime-osx-x86_64-1.23.2.tgz",
            dylib_name: "libonnxruntime.dylib",
            expected_bytes: 11_676_322,
            sha256: "d10359e16347b57d9959f7e80a225a5b4a66ed7d7e007274a15cae86836485a6",
        })
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some(RuntimeArtifact {
            archive_name: "onnxruntime-linux-x64-1.23.2.tgz",
            dylib_name: "libonnxruntime.so",
            expected_bytes: 8_309_231,
            sha256: "1fa4dcaef22f6f7d5cd81b28c2800414350c10116f5fdd46a2160082551c5f9b",
        })
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
    )))]
    {
        None
    }
}

pub fn expected_dylib_path(paths: &AppPaths) -> Option<PathBuf> {
    let spec = current_runtime_artifact()?;
    Some(paths.runtime_dir.join(spec.dylib_name))
}

/// Locates the ONNX Runtime shared library, preferring `ORT_DYLIB_PATH` if explicitly set,
/// otherwise checking `models/runtime/<platform>/<dylib_name>`.
pub fn find_dylib(paths: &AppPaths) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("ORT_DYLIB_PATH") {
        let p = PathBuf::from(env_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let local = expected_dylib_path(paths)?;
    if local.is_file() {
        return Some(local);
    }
    None
}

pub fn is_runtime_ready(paths: &AppPaths) -> bool {
    find_dylib(paths).is_some()
}

static ORT_ENV: OnceLock<ort::environment::Environment> = OnceLock::new();

/// Lazily initializes the process-wide `ort::environment::Environment` from the local dynamic library.
pub fn ensure_environment(paths: &AppPaths) -> Result<&'static ort::environment::Environment, String> {
    if let Some(env) = ORT_ENV.get() {
        return Ok(env);
    }
    let dylib = find_dylib(paths).ok_or_else(|| {
        "ONNX Runtime 运行时尚未下载，请先在「模型管理」中下载高清引擎（将自动安装运行时）"
            .to_string()
    })?;
    let builder = ort::init_from(&dylib)
        .map_err(|e| format!("无法加载 ONNX Runtime ({}): {e}", dylib.display()))?;
    let env = builder
        .with_name("koe-tts-panel")
        .build()
        .map_err(|e| format!("初始化 ONNX Runtime 失败: {e}"))?;
    let _ = ORT_ENV.set(env);
    ORT_ENV
        .get()
        .ok_or_else(|| "ONNX Runtime 环境初始化异常".to_string())
}

/// Downloads and SHA-256 verifies the official Microsoft ONNX Runtime shared library into
/// `models/runtime/<platform>/`. Skips immediately if already present.
pub async fn ensure_runtime_downloaded(
    paths: &AppPaths,
    progress: Option<SharedDownloadProgress>,
    print_cli: bool,
) -> Result<PathBuf, String> {
    if let Some(existing) = find_dylib(paths) {
        return Ok(existing);
    }
    let spec = current_runtime_artifact()
        .ok_or_else(|| "当前系统架构暂不支持自动下载 ONNX Runtime，请手动设置 ORT_DYLIB_PATH".to_string())?;
    paths
        .ensure_dirs()
        .map_err(|e| format!("创建运行时目录失败: {e}"))?;

    let url = spec.download_url();
    if print_cli {
        println!("Downloading ONNX Runtime v{ORT_VERSION} ({})...", spec.archive_name);
    }
    if let Some(ref p) = progress {
        let mut g = p.write().await;
        g.current_file = spec.archive_name.into();
        g.message = format!("正在下载 ONNX Runtime v{ORT_VERSION} 运行时 ({})...", spec.archive_name);
    }

    let client = reqwest::Client::builder()
        .user_agent(concat!("koe-tts-panel/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("下载 ONNX Runtime 失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "下载 ONNX Runtime 失败 (HTTP {}): {url}",
            resp.status()
        ));
    }

    let tmp_archive = paths.runtime_dir.join(format!("{}.part", spec.archive_name));
    let mut file = tokio::fs::File::create(&tmp_archive)
        .await
        .map_err(|e| format!("创建临时文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("下载 ONNX Runtime 中断: {e}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("写入 ONNX Runtime 失败: {e}"))?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        if let Some(ref p) = progress {
            let mut g = p.write().await;
            g.downloaded_bytes = g.downloaded_bytes.saturating_add(chunk.len() as u64);
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("刷新缓存失败: {e}"))?;
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    if !actual_sha.eq_ignore_ascii_case(spec.sha256) {
        let _ = fs::remove_file(&tmp_archive);
        return Err(format!(
            "ONNX Runtime SHA-256 校验失败: 期望 {}, 实际 {actual_sha} (已下载 {downloaded} bytes)",
            spec.sha256
        ));
    }

    let dest_dylib = paths.runtime_dir.join(spec.dylib_name);
    if let Some(ref p) = progress {
        let mut g = p.write().await;
        g.message = format!("正在解压 {}...", spec.dylib_name);
    }

    let archive_clone = tmp_archive.clone();
    let dest_clone = dest_dylib.clone();
    let dylib_name = spec.dylib_name;
    let extract_res = tokio::task::spawn_blocking(move || {
        extract_dylib_from_archive(&archive_clone, &dest_clone, dylib_name)
    })
    .await
    .map_err(|e| format!("解压任务异常: {e}"))?;

    let _ = fs::remove_file(&tmp_archive);
    extract_res?;

    Ok(dest_dylib)
}

fn extract_dylib_from_archive(
    archive_path: &Path,
    dest_dylib: &Path,
    dylib_name: &str,
) -> Result<(), String> {
    let name_lower = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if name_lower.contains(".zip") {
        let f = fs::File::open(archive_path)
            .map_err(|e| format!("打开 ZIP 失败: {e}"))?;
        let mut zip = zip::ZipArchive::new(f)
            .map_err(|e| format!("解析 ONNX Runtime ZIP 失败: {e}"))?;
        for i in 0..zip.len() {
            let mut entry = zip
                .by_index(i)
                .map_err(|e| format!("读取 ZIP 条目失败: {e}"))?;
            let entry_name = entry.name().to_string();
            if entry_name.ends_with(&format!("/lib/{dylib_name}"))
                || entry_name.ends_with(&format!("\\lib\\{dylib_name}"))
                || entry_name == dylib_name
            {
                let mut out = fs::File::create(dest_dylib)
                    .map_err(|e| format!("写入 {} 失败: {e}", dest_dylib.display()))?;
                std::io::copy(&mut entry, &mut out)
                    .map_err(|e| format!("解压 {} 失败: {e}", dest_dylib.display()))?;
                return Ok(());
            }
        }
        Err(format!("ZIP 中未找到 {dylib_name}"))
    } else {
        // `.tgz` on macOS / Linux: extract into a clean sibling staging dir and copy the real
        // versioned shared library directly (avoids symlinks on exFAT/FAT32 shared drives).
        let stage = dest_dylib
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("_ort_stage");
        let _ = fs::remove_dir_all(&stage);
        fs::create_dir_all(&stage)
            .map_err(|e| format!("创建临时解压目录失败: {e}"))?;

        let status = std::process::Command::new("tar")
            .arg("-xzf")
            .arg(archive_path)
            .arg("-C")
            .arg(&stage)
            .status()
            .map_err(|e| format!("执行 tar 解压失败: {e}"))?;
        if !status.success() {
            let _ = fs::remove_dir_all(&stage);
            return Err(format!("tar 解压 ONNX Runtime 失败 (exit {status})"));
        }

        let found = find_real_dylib_in_dir(&stage, dylib_name);
        let copy_res = match found {
            Some(src) => fs::copy(&src, dest_dylib)
                .map(|_| ())
                .map_err(|e| format!("复制 {} 失败: {e}", src.display())),
            None => Err(format!("解压包中未找到 {dylib_name}")),
        };
        let _ = fs::remove_dir_all(&stage);
        copy_res
    }
}

fn find_real_dylib_in_dir(root: &Path, dylib_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(root).ok()?;
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            if let Some(sub) = find_real_dylib_in_dir(&path, dylib_name) {
                return Some(sub);
            }
        } else if meta.file_type().is_file() {
            let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let matches_lib = fname == dylib_name
                || (dylib_name == "libonnxruntime.dylib"
                    && fname.starts_with("libonnxruntime.")
                    && fname.ends_with(".dylib"))
                || (dylib_name == "libonnxruntime.so"
                    && fname.starts_with("libonnxruntime.so."));
            if matches_lib && meta.len() > 1_000_000 {
                let is_better = best.as_ref().is_none_or(|(sz, _)| meta.len() > *sz);
                if is_better {
                    best = Some((meta.len(), path));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}
