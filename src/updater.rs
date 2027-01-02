use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::RwLock;

use crate::registry::build_http_client;

pub const RELEASES_PAGE_URL: &str = "https://github.com/strange2000/koe-tts-panel/releases";
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/strange2000/koe-tts-panel/releases/latest";
const LATEST_RELEASE_WEB: &str =
    "https://github.com/strange2000/koe-tts-panel/releases/latest";

#[derive(Clone, Debug, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_name: String,
    pub release_notes: String,
    pub release_url: String,
    pub published_at: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: u64,
    pub sha256sums_url: Option<String>,
    pub can_auto_update: bool,
    pub checked_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct UpdateProgress {
    /// idle | downloading | verifying | applying | restarting | error
    pub stage: String,
    pub active: bool,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub message: String,
    pub error: Option<String>,
    pub last_check: Option<UpdateCheckResult>,
}

impl Default for UpdateProgress {
    fn default() -> Self {
        Self {
            stage: "idle".into(),
            active: false,
            downloaded_bytes: 0,
            total_bytes: 0,
            message: String::new(),
            error: None,
            last_check: None,
        }
    }
}

pub type SharedUpdateProgress = Arc<RwLock<UpdateProgress>>;

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    size: u64,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GithubWebLatest {
    tag_name: Option<String>,
}

pub fn expected_asset_name() -> Option<&'static str> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some("koe-tts-panel-windows-x64.zip")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some("koe-tts-panel-macos-x64-intel.zip")
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some("koe-tts-panel-macos-arm64.zip")
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some("koe-tts-panel-linux-x64-headless.tar.gz")
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
    )))]
    {
        None
    }
}

fn parse_semver(v: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = v.trim().trim_start_matches(['v', 'V']);
    let (core, has_pre) = match trimmed.split_once('-') {
        Some((c, _)) => (c, true),
        None => (trimmed, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch, has_pre))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some((c1, c2, c3, c_pre)), Some((l1, l2, l3, l_pre))) => {
            if (l1, l2, l3) != (c1, c2, c3) {
                (l1, l2, l3) > (c1, c2, c3)
            } else {
                // Stable release beats prerelease of the same version.
                c_pre && !l_pre
            }
        }
        _ => {
            let c = current.trim().trim_start_matches(['v', 'V']);
            let l = latest.trim().trim_start_matches(['v', 'V']);
            !l.is_empty() && l != c
        }
    }
}

/// Manually checks GitHub Releases for the latest version.
/// Never invoked automatically — strictly user-triggered to honor the pure-offline commitment.
/// Automatically falls back to `github.com/.../releases/latest` when `api.github.com` is
/// rate-limited (HTTP 403/429 on shared proxy IPs).
pub async fn check_for_updates(
    progress: &SharedUpdateProgress,
) -> Result<UpdateCheckResult, String> {
    let client = build_http_client()?;

    let result = match check_via_github_api(&client).await {
        Ok(res) => res,
        Err(api_err) => match check_via_github_web(&client).await {
            Ok(res) => res,
            Err(web_err) => {
                return Err(format!("{api_err}；免限流回退也失败：{web_err}"));
            }
        },
    };

    {
        let mut guard = progress.write().await;
        guard.last_check = Some(result.clone());
        if !guard.active {
            guard.error = None;
        }
    }

    Ok(result)
}

async fn check_via_github_api(client: &reqwest::Client) -> Result<UpdateCheckResult, String> {
    let resp = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("无法连接 GitHub Releases API: {e:#}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API 返回 HTTP {}", resp.status()));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("解析 Release 信息失败: {e}"))?;

    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    let has_update = is_newer_version(&current, &latest);

    let want_asset = expected_asset_name();
    let matched_asset = want_asset.and_then(|wanted| {
        release
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(wanted))
    });
    let sha_asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"));

    Ok(UpdateCheckResult {
        current_version: current,
        latest_version: latest,
        has_update,
        release_name: release
            .name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| release.tag_name.clone()),
        release_notes: release.body.unwrap_or_default(),
        release_url: if release.html_url.is_empty() {
            RELEASES_PAGE_URL.into()
        } else {
            release.html_url
        },
        published_at: release.published_at.unwrap_or_default(),
        asset_name: matched_asset.map(|a| a.name.clone()),
        asset_url: matched_asset.map(|a| a.browser_download_url.clone()),
        asset_size: matched_asset.map(|a| a.size).unwrap_or(0),
        sha256sums_url: sha_asset.map(|a| a.browser_download_url.clone()),
        can_auto_update: matched_asset.is_some(),
        checked_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    })
}

/// Rate-limit-free fallback using `github.com/.../releases/latest` (Accept: application/json +
/// redirect URL), which is unaffected by the 60 req/hr unauthenticated `api.github.com` limit
/// commonly hit on shared VPN/proxy exit IPs.
async fn check_via_github_web(client: &reqwest::Client) -> Result<UpdateCheckResult, String> {
    let resp = client
        .get(LATEST_RELEASE_WEB)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("无法连接 github.com: {e:#}"))?;

    if !resp.status().is_success() {
        return Err(format!("github.com 返回 HTTP {}", resp.status()));
    }

    let final_url = resp.url().as_str().to_string();
    let body_tag = resp
        .json::<GithubWebLatest>()
        .await
        .ok()
        .and_then(|j| j.tag_name)
        .filter(|t| !t.trim().is_empty());

    let url_tag = final_url
        .split("/releases/tag/")
        .nth(1)
        .map(|s| s.split(['?', '#', '/']).next().unwrap_or("").to_string())
        .filter(|t| !t.trim().is_empty());

    let tag = body_tag
        .or(url_tag)
        .ok_or_else(|| "未能从 GitHub 页面解析最新版本号".to_string())?;

    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = tag.trim_start_matches(['v', 'V']).to_string();
    let has_update = is_newer_version(&current, &latest);

    let release_url = format!(
        "https://github.com/strange2000/koe-tts-panel/releases/tag/{tag}"
    );
    let want_asset = expected_asset_name();
    let asset_name = want_asset.map(|s| s.to_string());
    let asset_url = want_asset.map(|name| {
        format!("https://github.com/strange2000/koe-tts-panel/releases/download/{tag}/{name}")
    });
    let sha256sums_url = Some(format!(
        "https://github.com/strange2000/koe-tts-panel/releases/download/{tag}/SHA256SUMS.txt"
    ));

    let mut asset_size = 0u64;
    if has_update
        && let Some(ref url) = asset_url
        && let Ok(head_resp) = client.head(url).send().await
        && head_resp.status().is_success()
    {
        asset_size = head_resp.content_length().unwrap_or(0);
    }

    let release_notes = if has_update {
        "已通过 GitHub 免限流通道检测到新版本（当前出口 IP 触发了 api.github.com 匿名限流，不影响自动更新）。\n可直接点击上方「一键下载并自动更新」，或点击「前往该版本下载页」查看完整更新说明。".into()
    } else {
        String::new()
    };

    Ok(UpdateCheckResult {
        current_version: current,
        latest_version: latest,
        has_update,
        release_name: format!("Koe TTS Panel {tag}"),
        release_notes,
        release_url,
        published_at: String::new(),
        can_auto_update: asset_url.is_some(),
        asset_name,
        asset_url,
        asset_size,
        sha256sums_url,
        checked_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    })
}

const DEFAULT_UPDATE_MIRRORS: [(&str, &str); 2] = [
    ("gh-proxy.org", "https://gh-proxy.org"),
    ("hk.gh-proxy.org", "https://hk.gh-proxy.org"),
];

/// Builds ordered `(source_label, url)` candidates for downloading a GitHub Release archive.
/// Always ends with the official direct GitHub URL as the final authoritative fallback.
pub(crate) fn build_mirror_download_urls(mirror_mode: &str, direct_url: &str) -> Vec<(String, String)> {
    let mode = mirror_mode.trim().trim_end_matches('/');
    let mut out: Vec<(String, String)> = Vec::new();
    if mode.eq_ignore_ascii_case("direct") {
        out.push(("GitHub 官方直连".into(), direct_url.to_string()));
        return out;
    }
    if mode.is_empty() || mode.eq_ignore_ascii_case("auto") {
        for (label, prefix) in DEFAULT_UPDATE_MIRRORS {
            out.push((label.into(), format!("{prefix}/{direct_url}")));
        }
        out.push(("GitHub 官方直连".into(), direct_url.to_string()));
        return out;
    }
    if mode.starts_with("https://") || mode.starts_with("http://") {
        let label = mode
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_string();
        out.push((label, format!("{mode}/{direct_url}")));
    }
    out.push(("GitHub 官方直连".into(), direct_url.to_string()));
    out
}

/// Downloads the matched release archive, verifies SHA-256 (fail closed),
/// swaps the running binary/bundle in place, spawns the new instance, and triggers graceful exit.
pub async fn download_and_install_update(
    progress: SharedUpdateProgress,
    update_mirror: String,
    on_ready_to_exit: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), String> {
    let check = {
        let g = progress.read().await;
        g.last_check.clone()
    };
    let check = match check {
        Some(c) => c,
        None => check_for_updates(&progress).await?,
    };

    if !check.has_update {
        return Err("当前已是最新版本，无需更新".into());
    }
    let asset_name = check
        .asset_name
        .clone()
        .ok_or_else(|| "当前平台暂无匹配的自动更新包，请前往下载页手动获取".to_string())?;
    let asset_url = check
        .asset_url
        .clone()
        .ok_or_else(|| "未找到新版本安装包下载地址".to_string())?;

    {
        let mut g = progress.write().await;
        g.active = true;
        g.stage = "downloading".into();
        g.downloaded_bytes = 0;
        g.total_bytes = check.asset_size;
        g.error = None;
        g.message = format!("正在下载 {}...", asset_name);
    }

    let client = build_http_client()?;

    // 1. Fail-closed SHA-256 requirement: refuse auto-update if SHA256SUMS.txt is missing,
    //    unreachable, or lacks an entry for this platform's archive.
    //    Always try official GitHub direct first (~400 bytes) for authoritative checksums,
    //    only falling back to mirrors if direct GitHub cannot be reached at all.
    let sums_url = match check.sha256sums_url.as_deref() {
        Some(u) if !u.trim().is_empty() => u,
        _ => {
            let msg = "该 Release 未提供 SHA256SUMS.txt 校验文件，已安全中止自动更新；请点击「前往下载页」手动核验下载".to_string();
            mark_update_error(&progress, &msg).await;
            return Err(msg);
        }
    };

    let mut sums_candidates: Vec<(String, String)> =
        vec![("GitHub 官方".into(), sums_url.to_string())];
    for (label, url) in build_mirror_download_urls(&update_mirror, sums_url) {
        if url != sums_url {
            sums_candidates.push((label, url));
        }
    }

    let mut sums_text_opt: Option<String> = None;
    let mut last_sums_err = String::new();
    for (label, cand_url) in &sums_candidates {
        match client
            .get(cand_url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => match r.text().await {
                Ok(t) if !t.trim().is_empty() => {
                    sums_text_opt = Some(t);
                    break;
                }
                Ok(_) => last_sums_err = format!("{label} 返回空的 SHA256SUMS.txt"),
                Err(e) => last_sums_err = format!("读取 {label} SHA256SUMS.txt 失败（{e}）"),
            },
            Ok(r) => last_sums_err = format!("{label} 返回 HTTP {}", r.status()),
            Err(e) => last_sums_err = format!("无法连接 {label}（{e:#}）"),
        }
    }

    let sums_text = match sums_text_opt {
        Some(t) => t,
        None => {
            let msg = format!(
                "获取 SHA256SUMS.txt 失败（{last_sums_err}），已安全中止自动更新；请前往下载页手动更新"
            );
            mark_update_error(&progress, &msg).await;
            return Err(msg);
        }
    };

    let expected_sha256 = match resolve_required_sha256(Some(&sums_text), &asset_name) {
        Ok(hash) => hash,
        Err(msg) => {
            mark_update_error(&progress, &msg).await;
            return Err(msg);
        }
    };

    // 2. Stream archive into system temp directory while hashing SHA-256.
    //    Tries configured accelerator mirror(s) first and automatically falls back to
    //    official GitHub direct if a mirror errors out or fails SHA-256 verification.
    let tmp_dir = std::env::temp_dir().join("koe-tts-panel-update");
    fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("无法创建临时更新目录 {}: {e}", tmp_dir.display()))?;
    let archive_path = tmp_dir.join(&asset_name);
    let part_path = append_suffix(&archive_path, ".part");

    let download_candidates = build_mirror_download_urls(&update_mirror, &asset_url);
    let mut verified_digest: Option<String> = None;
    let mut last_dl_err = String::new();

    for (label, cand_url) in &download_candidates {
        {
            let mut g = progress.write().await;
            g.stage = "downloading".into();
            g.downloaded_bytes = 0;
            g.total_bytes = check.asset_size;
            g.message = format!("正在通过 {label} 下载 {asset_name}...");
        }

        let resp = match client.get(cand_url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_dl_err = format!("{label} 返回 HTTP {}", r.status());
                continue;
            }
            Err(e) => {
                last_dl_err = format!("{label} 连接失败: {e:#}");
                continue;
            }
        };

        let content_len = resp.content_length().unwrap_or(check.asset_size);
        if content_len > 0 {
            let mut g = progress.write().await;
            g.total_bytes = content_len;
        }

        let mut file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| format!("无法写入临时文件 {}: {e}", part_path.display()))?;

        let mut hasher = Sha256::new();
        let mut stream = resp.bytes_stream();
        let mut downloaded: u64 = 0;
        let mut stream_failed = false;

        while let Some(chunk_res) = stream.next().await {
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    last_dl_err = format!("{label} 下载中断: {e:#}");
                    stream_failed = true;
                    break;
                }
            };
            hasher.update(&chunk);
            if let Err(e) = file.write_all(&chunk).await {
                let _ = tokio::fs::remove_file(&part_path).await;
                let msg = format!("写入临时更新包失败: {e}");
                mark_update_error(&progress, &msg).await;
                return Err(msg);
            }
            downloaded += chunk.len() as u64;
            let mut g = progress.write().await;
            g.downloaded_bytes = downloaded;
            if g.total_bytes < downloaded {
                g.total_bytes = downloaded;
            }
        }

        if stream_failed {
            let _ = tokio::fs::remove_file(&part_path).await;
            continue;
        }
        if let Err(e) = file.flush().await {
            let _ = tokio::fs::remove_file(&part_path).await;
            let msg = format!("刷新更新包缓存失败: {e}");
            mark_update_error(&progress, &msg).await;
            return Err(msg);
        }
        drop(file);

        let actual_sha = hex::encode(hasher.finalize());
        if !actual_sha.eq_ignore_ascii_case(&expected_sha256) {
            let _ = tokio::fs::remove_file(&part_path).await;
            last_dl_err = format!(
                "{label} SHA-256 不匹配（期望 {}，实际 {}）",
                &expected_sha256[..12.min(expected_sha256.len())],
                &actual_sha[..12.min(actual_sha.len())]
            );
            continue;
        }

        verified_digest = Some(actual_sha);
        break;
    }

    if verified_digest.is_none() {
        let _ = tokio::fs::remove_file(&part_path).await;
        let msg = format!("下载更新包失败（{last_dl_err}），请尝试前往下载页手动下载");
        mark_update_error(&progress, &msg).await;
        return Err(msg);
    }

    {
        let mut g = progress.write().await;
        g.stage = "verifying".into();
        g.message = "SHA-256 校验通过，正在准备解压替换...".into();
    }

    if archive_path.exists() {
        let _ = tokio::fs::remove_file(&archive_path).await;
    }
    tokio::fs::rename(&part_path, &archive_path)
        .await
        .map_err(|e| format!("无法准备更新包: {e}"))?;

    // 4. Extract and atomically swap binary / .app bundle on a blocking worker.
    {
        let mut g = progress.write().await;
        g.stage = "applying".into();
        g.message = "校验通过，正在原地替换程序（模型与配置保持不变）...".into();
    }

    let archive_for_swap = archive_path.clone();
    let swap_res = tokio::task::spawn_blocking(move || apply_archive_and_spawn(&archive_for_swap))
        .await
        .map_err(|e| format!("更新任务异常: {e}"))?;

    let _ = fs::remove_file(&archive_path);

    if let Err(msg) = swap_res {
        mark_update_error(&progress, &msg).await;
        return Err(msg);
    }

    // 5. Mark restarting so the UI polls /health until the newly launched version comes online.
    {
        let mut g = progress.write().await;
        g.stage = "restarting".into();
        g.active = false;
        g.message = format!(
            "已更新至 v{}，正在自动重启服务...",
            check.latest_version
        );
    }

    crate::log_line(&format!(
        "Update to v{} installed; shutting down old instance for restart.",
        check.latest_version
    ));

    // Give the UI one short beat to receive the `restarting` status before closing the HTTP server.
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(450)).await;
        on_ready_to_exit();
        tokio::time::sleep(Duration::from_millis(1500)).await;
        std::process::exit(0);
    });

    Ok(())
}

async fn mark_update_error(progress: &SharedUpdateProgress, msg: &str) {
    let mut g = progress.write().await;
    g.active = false;
    g.stage = "error".into();
    g.error = Some(msg.to_string());
    g.message = msg.to_string();
}

fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(file) = parts.next() else { continue };
        let clean_name = file.trim_start_matches('*');
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && clean_name.eq_ignore_ascii_case(asset_name)
        {
            return Some(hash.to_string());
        }
    }
    None
}

pub(crate) fn resolve_required_sha256(
    sums_text: Option<&str>,
    asset_name: &str,
) -> Result<String, String> {
    let text = sums_text.ok_or_else(|| {
        "未能获取 SHA256SUMS.txt 校验文件，已安全中止自动更新；请前往下载页手动下载".to_string()
    })?;
    parse_sha256_for_asset(text, asset_name).ok_or_else(|| {
        format!(
            "SHA256SUMS.txt 中未找到 {asset_name} 的有效校验条目，已安全中止自动更新；请前往下载页手动下载"
        )
    })
}

/// Validates archive entry paths before extraction to prevent `../` path traversal or absolute writes.
pub(crate) fn validate_archive_entry_paths<S: AsRef<str>>(entries: &[S]) -> Result<(), String> {
    for raw in entries {
        let entry = raw.as_ref().trim();
        if entry.is_empty() {
            continue;
        }
        let normalized = entry.replace('\\', "/");
        if normalized.starts_with('/') {
            return Err(format!("更新包包含非法绝对路径条目（{entry}），已中止解压"));
        }
        let bytes = normalized.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return Err(format!("更新包包含非法盘符路径条目（{entry}），已中止解压"));
        }
        for seg in normalized.split('/') {
            if seg == ".." {
                return Err(format!("更新包包含非法路径穿越条目（{entry}），已中止解压"));
            }
        }
    }
    Ok(())
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// Cleans up `.old` leftover binary / `.app.old` bundle from a previous in-place self-update.
pub fn cleanup_old_binary_on_startup() {
    let Ok(cur_exe) = std::env::current_exe() else {
        return;
    };
    let wait_after_update = std::env::var_os("KOE_WAIT_AFTER_UPDATE").is_some();
    let old_exe = append_suffix(&cur_exe, ".old");

    let retries = if wait_after_update { 12 } else { 1 };
    for attempt in 0..retries {
        let mut pending = false;

        if old_exe.exists() && fs::remove_file(&old_exe).is_err() {
            pending = true;
        }

        #[cfg(target_os = "macos")]
        if let Some(bundle) = detect_macos_app_bundle(&cur_exe) {
            let old_bundle = append_suffix(&bundle, ".old");
            if old_bundle.exists() && fs::remove_dir_all(&old_bundle).is_err() {
                pending = true;
            }
        }

        if !pending || attempt + 1 >= retries {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn apply_archive_and_spawn(archive_path: &Path) -> Result<(), String> {
    let cur_exe = std::env::current_exe()
        .map_err(|e| format!("无法获取当前可执行文件路径: {e}"))?;

    #[cfg(target_os = "windows")]
    extract_and_swap_windows(archive_path, &cur_exe)?;

    #[cfg(target_os = "macos")]
    extract_and_swap_macos(archive_path, &cur_exe)?;

    #[cfg(target_os = "linux")]
    extract_and_swap_linux(archive_path, &cur_exe)?;

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    return Err("当前操作系统暂不支持原地自动更新，请前往下载页手动替换".into());

    // Spawn the newly swapped executable with the same CLI arguments and a wait hint so it
    // waits cleanly for this process to release its TCP port & .old file lock.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    Command::new(&cur_exe)
        .args(&args)
        .env("KOE_WAIT_AFTER_UPDATE", "1")
        .spawn()
        .map_err(|e| {
            format!(
                "新版程序已替换完成，但自动重启失败（{e}），请手动重新双击启动 {}",
                cur_exe.display()
            )
        })?;

    Ok(())
}

#[cfg(target_os = "windows")]
fn extract_and_swap_windows(archive_path: &Path, cur_exe: &Path) -> Result<(), String> {
    let exe_dir = cur_exe
        .parent()
        .ok_or_else(|| "无法解析当前程序所在目录".to_string())?;
    let file = fs::File::open(archive_path)
        .map_err(|e| format!("无法打开更新压缩包: {e}"))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("更新包解压失败（ZIP 格式异常）: {e}"))?;

    let mut entry_names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        entry_names.push(entry.name().to_string());
    }
    validate_archive_entry_paths(&entry_names)?;

    let new_exe = append_suffix(cur_exe, ".new");
    let mut found_exe = false;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().replace('\\', "/");
        let base_name = raw_name.rsplit('/').next().unwrap_or("");

        if base_name.eq_ignore_ascii_case("koe-tts-panel.exe") {
            let mut out = fs::File::create(&new_exe)
                .map_err(|e| format!("无法写入新程序文件 {}（请检查目录写权限）: {e}", new_exe.display()))?;
            std::io::copy(&mut entry, &mut out)
                .map_err(|e| format!("解压新程序失败: {e}"))?;
            found_exe = true;
        } else if matches!(
            base_name,
            "README.md" | "README.en.md" | "LICENSE" | "NOTICE"
        ) {
            // Companion docs are non-fatal to refresh.
            let dest = exe_dir.join(base_name);
            if let Ok(mut out) = fs::File::create(&dest) {
                let _ = std::io::copy(&mut entry, &mut out);
            }
        }
    }

    if !found_exe {
        let _ = fs::remove_file(&new_exe);
        return Err("更新压缩包中未找到 koe-tts-panel.exe".into());
    }

    // Windows NTFS allows renaming a running .exe on the same volume, avoiding .bat scripts
    // and Chinese path encoding issues completely.
    let old_exe = append_suffix(cur_exe, ".old");
    if old_exe.exists() {
        let _ = fs::remove_file(&old_exe);
    }

    if let Err(e) = fs::rename(cur_exe, &old_exe) {
        let _ = fs::remove_file(&new_exe);
        return Err(format!(
            "无法替换当前程序（{e}），可能位于受保护目录，请点击「前往下载页手动更新」"
        ));
    }

    if let Err(e) = fs::rename(&new_exe, cur_exe) {
        // Roll back immediately so the user is never left without an executable.
        let _ = fs::rename(&old_exe, cur_exe);
        let _ = fs::remove_file(&new_exe);
        return Err(format!("激活新版程序失败（已自动回滚）: {e}"));
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn detect_macos_app_bundle(cur_exe: &Path) -> Option<PathBuf> {
    let macos_dir = cur_exe.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    if bundle_dir.extension()?.to_str()? == "app" {
        Some(bundle_dir.to_path_buf())
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn extract_and_swap_macos(archive_path: &Path, cur_exe: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let bundle_opt = detect_macos_app_bundle(cur_exe);
    let target_parent = bundle_opt
        .as_deref()
        .and_then(|b| b.parent())
        .or_else(|| cur_exe.parent())
        .ok_or_else(|| "无法解析当前应用目录".to_string())?;

    let list_out = Command::new("/usr/bin/unzip")
        .arg("-Z1")
        .arg(archive_path)
        .output()
        .map_err(|e| format!("校验更新包目录失败（unzip -Z1）: {e}"))?;
    if !list_out.status.success() {
        return Err("更新包校验失败（ZIP 目录读取异常）".into());
    }
    let listing: Vec<String> = String::from_utf8_lossy(&list_out.stdout)
        .lines()
        .map(|s| s.to_string())
        .collect();
    validate_archive_entry_paths(&listing)?;

    let staging = target_parent.join(".koe-update-staging");
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging)
        .map_err(|e| format!("无法在应用目录创建临时更新目录（请检查目录写权限）: {e}"))?;

    let status = Command::new("/usr/bin/ditto")
        .arg("-xk")
        .arg(archive_path)
        .arg(&staging)
        .status()
        .map_err(|e| {
            let _ = fs::remove_dir_all(&staging);
            format!("调用 ditto 解压更新包失败: {e}")
        })?;
    if !status.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("更新包解压失败（ditto 退出码 {:?}）", status.code()));
    }

    let staged_app = staging.join("KoeTTSPanel.app");
    if let Some(ref bundle_dir) = bundle_opt {
        if !staged_app.exists() {
            let _ = fs::remove_dir_all(&staging);
            return Err("更新包中未找到 KoeTTSPanel.app".into());
        }
        let old_bundle = append_suffix(bundle_dir, ".old");
        if old_bundle.exists() {
            let _ = fs::remove_dir_all(&old_bundle);
        }
        if let Err(e) = fs::rename(bundle_dir, &old_bundle) {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!(
                "无法替换当前应用包（{e}），请点击「前往下载页手动更新」"
            ));
        }
        if let Err(e) = fs::rename(&staged_app, bundle_dir) {
            let _ = fs::rename(&old_bundle, bundle_dir);
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("激活新版应用包失败（已自动回滚）: {e}"));
        }
        let _ = fs::remove_dir_all(&old_bundle);
    } else {
        let staged_bin = staged_app.join("Contents/MacOS/koe-tts-panel");
        if !staged_bin.exists() {
            let _ = fs::remove_dir_all(&staging);
            return Err("更新包中未找到可执行文件".into());
        }
        let _ = fs::set_permissions(&staged_bin, fs::Permissions::from_mode(0o755));
        let old_exe = append_suffix(cur_exe, ".old");
        if old_exe.exists() {
            let _ = fs::remove_file(&old_exe);
        }
        if let Err(e) = fs::rename(cur_exe, &old_exe) {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("无法替换当前可执行文件: {e}"));
        }
        if let Err(e) = fs::rename(&staged_bin, cur_exe) {
            let _ = fs::rename(&old_exe, cur_exe);
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("激活新版程序失败（已自动回滚）: {e}"));
        }
        let _ = fs::remove_file(&old_exe);
    }

    for doc in ["README.md", "README.en.md", "LICENSE", "NOTICE"] {
        let src = staging.join(doc);
        if src.exists() {
            let _ = fs::copy(&src, target_parent.join(doc));
        }
    }

    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

#[cfg(target_os = "linux")]
fn extract_and_swap_linux(archive_path: &Path, cur_exe: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let exe_dir = cur_exe
        .parent()
        .ok_or_else(|| "无法解析当前程序目录".to_string())?;
    let list_out = Command::new("tar")
        .arg("-tzf")
        .arg(archive_path)
        .output()
        .map_err(|e| format!("校验更新包目录失败（tar -tzf）: {e}"))?;
    if !list_out.status.success() {
        return Err("更新包校验失败（tar.gz 目录读取异常）".into());
    }
    let listing: Vec<String> = String::from_utf8_lossy(&list_out.stdout)
        .lines()
        .map(|s| s.to_string())
        .collect();
    validate_archive_entry_paths(&listing)?;

    let staging = exe_dir.join(".koe-update-staging");
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging)
        .map_err(|e| format!("无法在程序目录创建临时更新目录（请检查写权限）: {e}"))?;

    let status = Command::new("tar")
        .arg("-xzf")
        .arg(archive_path)
        .arg("-C")
        .arg(&staging)
        .status()
        .map_err(|e| {
            let _ = fs::remove_dir_all(&staging);
            format!("调用 tar 解压更新包失败: {e}")
        })?;
    if !status.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("更新包解压失败（tar 退出码 {:?}）", status.code()));
    }

    let staged_bin = staging.join("koe-tts-panel");
    if !staged_bin.exists() {
        let _ = fs::remove_dir_all(&staging);
        return Err("更新包中未找到 koe-tts-panel 可执行文件".into());
    }
    let _ = fs::set_permissions(&staged_bin, fs::Permissions::from_mode(0o755));

    let old_exe = append_suffix(cur_exe, ".old");
    if old_exe.exists() {
        let _ = fs::remove_file(&old_exe);
    }
    if let Err(e) = fs::rename(cur_exe, &old_exe) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("无法替换当前可执行文件（请检查写权限）: {e}"));
    }
    if let Err(e) = fs::rename(&staged_bin, cur_exe) {
        let _ = fs::rename(&old_exe, cur_exe);
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("激活新版程序失败（已自动回滚）: {e}"));
    }
    let _ = fs::remove_file(&old_exe);

    for extra in [
        "koe-tts-panel.png",
        "install-desktop.sh",
        "uninstall-desktop.sh",
        "README.md",
        "README.en.md",
        "LICENSE",
        "NOTICE",
    ] {
        let src = staging.join(extra);
        if src.exists() {
            let dest = exe_dir.join(extra);
            let _ = fs::copy(&src, &dest);
            if extra.ends_with(".sh") {
                let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o755));
            }
        }
    }

    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_prefixes_and_prereleases() {
        assert!(is_newer_version("0.1.12", "0.1.13"));
        assert!(is_newer_version("v0.1.9", "v0.1.10"));
        assert!(is_newer_version("0.1.13-rc.1", "0.1.13"));
        assert!(!is_newer_version("0.1.13", "0.1.13"));
        assert!(!is_newer_version("0.1.13", "0.1.12"));
        assert!(!is_newer_version("0.2.0", "0.1.99"));
    }

    #[test]
    fn parse_sha256_extracts_matching_asset_only() {
        let sample = concat!(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  koe-tts-panel-linux-x64-headless.tar.gz\n",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *koe-tts-panel-windows-x64.zip\n",
            "not-a-valid-hash  koe-tts-panel-macos-arm64.zip\n"
        );
        assert_eq!(
            parse_sha256_for_asset(sample, "koe-tts-panel-windows-x64.zip").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(
            parse_sha256_for_asset(sample, "koe-tts-panel-macos-arm64.zip"),
            None
        );
        assert_eq!(
            parse_sha256_for_asset(sample, "missing.zip"),
            None
        );
    }

    #[test]
    fn resolve_required_sha256_fails_closed_when_missing() {
        assert!(resolve_required_sha256(None, "koe-tts-panel-windows-x64.zip").is_err());
        assert!(resolve_required_sha256(Some(""), "koe-tts-panel-windows-x64.zip").is_err());
        let other_only =
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc  other.zip\n";
        assert!(resolve_required_sha256(Some(other_only), "koe-tts-panel-windows-x64.zip").is_err());

        let valid =
            "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd  koe-tts-panel-windows-x64.zip\n";
        assert_eq!(
            resolve_required_sha256(Some(valid), "koe-tts-panel-windows-x64.zip").unwrap(),
            "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"
        );
    }

    #[test]
    fn archive_entry_validation_rejects_traversal_and_absolute_paths() {
        assert!(validate_archive_entry_paths(&[
            "koe-tts-panel.exe",
            "KoeTTSPanel.app/Contents/MacOS/koe-tts-panel",
            "./install-desktop.sh",
        ])
        .is_ok());

        assert!(validate_archive_entry_paths(&["../evil.exe"]).is_err());
        assert!(validate_archive_entry_paths(&["a/../../escape"]).is_err());
        assert!(validate_archive_entry_paths(&["/etc/passwd"]).is_err());
        assert!(validate_archive_entry_paths(&["C:\\Windows\\evil.dll"]).is_err());
    }

    #[test]
    fn mirror_download_urls_order_and_fallback_correctly() {
        let direct = "https://github.com/strange2000/koe-tts-panel/releases/download/v0.3.7/a.zip";

        let auto_urls = build_mirror_download_urls("auto", direct);
        assert_eq!(auto_urls.len(), 3);
        assert_eq!(auto_urls[0].1, format!("https://gh-proxy.org/{direct}"));
        assert_eq!(auto_urls[1].1, format!("https://hk.gh-proxy.org/{direct}"));
        assert_eq!(auto_urls[2].1, direct);

        let direct_only = build_mirror_download_urls("direct", direct);
        assert_eq!(direct_only.len(), 1);
        assert_eq!(direct_only[0].1, direct);

        let custom = build_mirror_download_urls("https://my-mirror.example/", direct);
        assert_eq!(custom.len(), 2);
        assert_eq!(custom[0].1, format!("https://my-mirror.example/{direct}"));
        assert_eq!(custom[1].1, direct);
    }
}
