# AGENTS.md — Engineering Guide & Non-Negotiable Guardrails

> Any AI agent or contributor entering this repository should read this file together with [`ROADMAP.md`](ROADMAP.md) before modifying code or cutting a release.

## 1. Project Identity & Module Map

**`koe-tts-panel`** is a pure-Rust, single-binary, portable, offline multilingual desktop TTS panel, HTTP server (OpenAI + MiMo wire protocols), and stdio MCP server.

| Path | Responsibility |
|---|---|
| `src/main.rs` | CLI (`serve`, `download`, `speak`, `mcp`, `status`), Windows console attach (skipped for `mcp`), startup loop & unsafe-bind guard |
| `src/paths.rs` | Portable data root resolution (`KOE_TTS_DATA_DIR`, `--data-dir`, exe dir, or `.app` parent dir on macOS) + Windows WebView2 temp dir |
| `src/config.rs` | `AppConfig` (`config.toml`), `allow_remote`/`api_token` validation, and `#[serde(flatten)] extra` forward-compatibility |
| `src/autostart.rs` | OS-native silent auto-start at login (Windows `HKCU\...\Run`, macOS `LaunchAgents`, Linux XDG `.desktop`) |
| `src/engine/` | `EngineManager` + `mili.rs` (`mili-tts` ZH/EN + 126 KB `.film.gguf` hot-scan) + `chibi.rs` (`chibi-tts` JA, lazy-loaded) + `piper.rs` (opt-in MIT `piper-plus-g2p` + FP32 VITS ONNX KO/FR/ES/PT) + `onnx_rt.rs` (dynamic ONNX Runtime v1.23.2 loader) + `bilingual.rs` |
| `src/registry.rs` | Pinned model manifest (`ARTIFACTS`), SHA-256 verification, Hugging Face & `hf-mirror.com` downloader |
| `src/wav.rs` | Peak limiter (`0.99`), 24 kHz PCM16, WAV header encoder, pure-Rust MP3 (`rusty_mp3`, Apache-2.0, 96 kbps) & Ogg Opus (`opus-pure`, BSD-3-Clause, 32 kbps) encoders |
| `src/srt.rs` | Pure-Rust `.srt`/`.vtt` subtitle parser, timeline audio aligner, and per-cue ZIP archive packer |
| `src/server.rs` | Axum router: `/` UI, `/api/*` (CSPRNG `X-Koe-Token` guarded), `/v1/*` + `/health` (Origin/Referer guarded), SSE disconnect cancellation |
| `src/mcp.rs` | Standard JSON-RPC 2.0 MCP server over stdio (`list_voices`, `synthesize_speech`) |
| `src/updater.rs` | Manual-only update check (GitHub API + rate-limit-free web fallback) + fail-closed SHA-256 in-place self-updater + archive traversal check |
| `src/desktop.rs` | Native `tao + tray-icon + wry` desktop shell, Windows 11 DWM Mica sidebar, macOS Sidebar Vibrancy, browser fallback if WebView2 missing |
| `src/icons.rs` | Embedded color & monochrome icons, OS dark/light theme detection, icon switching hooks |
| `src/ui/index.html` | Single-file embedded Control Panel UI (adapts to WinUI 3 / macOS HIG / Universal Web) |

## 2. Non-Negotiable Product & Security Guardrails

Do **not** regress any of the following invariants:

1. **Zero Background Networking**: Never auto-check updates or phone home on startup or on a timer. Update checks are strictly manual-only.
2. **Fail-Closed Self-Updater**: Never skip SHA-256 verification if `SHA256SUMS.txt` is missing, unreachable, or lacks a matching entry; always abort and prompt manual download. Always validate archive entry paths against `..` traversal and absolute paths before extraction.
3. **Local API Security & Pot Compatibility**:
   - Never re-enable wildcard CORS (`CorsLayer::allow_origin(Any)`).
   - All `/api/*` management routes must enforce `Origin`/`Sec-Fetch-Site` checks AND constant-time per-run CSPRNG `X-Koe-Token`.
   - `/v1/*` and `/health` must allow the fixed Tauri app origins (`tauri://localhost`, `https://tauri.localhost`, `http://tauri.localhost`) via `Origin`, AND via `Referer` when `Origin` is absent/`null` — Windows Pot Desktop launches WebView2 with `--disable-web-security`, which omits `Origin` while still sending `Sec-Fetch-Site: cross-site`. Never weaken `/api/*` with this rule.
   - Non-loopback binding (e.g. `0.0.0.0`) must require explicit `allow_remote = true` and an 8+ char `api_token`, falling back to `127.0.0.1` on unsafe startup configs.
4. **Strict Icon Rules**:
   - Monochrome adaptive icon (`mono`) is **strictly limited to Windows system tray and macOS menu bar** and is **strictly locked to OS dark/light theme** (never offer manual white/black override for monochrome).
   - App, Window, Dock, and Web favicon icons are **always color** (`auto` / `light` / `dark`), never monochrome.
5. **Windows 11 Mica & macOS Sidebar Vibrancy**:
   - **Windows**: Never add `tao`'s `.with_transparent(true)` on Windows (it calls legacy `DwmEnableBlurBehindWindow` and causes a pure-white sidebar). Keep `try_enable_win11_mica` (`window-vibrancy` + `DwmExtendFrameIntoClientArea(-1)` + WebView2 `set_background_color(Some((0, 0, 0, 0)))`).
   - **macOS**: Always keep `wry = { ..., features = ["transparent"] }` in `Cargo.toml` (without it `WKWebView` skips `drawsBackground = NO` and paints a solid white sidebar in both Light and Dark mode), always call `window_vibrancy::apply_vibrancy` **after** `wry::WebViewBuilder::build(&win)` (because `wry` replaces `ns_window.contentView`), and leave `NSWindow` theme unset (`None`) so AppKit automatically syncs `NSVisualEffectView` and `WKWebView` appearance with macOS Light/Dark mode.
6. **Dual-Boot Shared-Drive Compatibility**:
   - macOS `.app` must resolve its portable root to the `.app` bundle's **parent directory** so Windows `.exe` and macOS `.app` share one `models/`, `dicts/`, and `config.toml`.
   - `AppConfig` must keep `#[serde(flatten)] pub extra: BTreeMap<String, toml::Value>` and serialize through `toml::Value` so older/newer versions sharing a drive never strip unknown keys or hit `ValueAfterTable`.
   - Auto-start state lives strictly in the host OS (never persisted in shared `config.toml`).
   - Windows WebView2 user data stays in `%TEMP%\koe-tts-panel-wv2` (never inside the portable folder).
7. **Zero Paid Code-Signing Certificates / Secrets**:
   - Keep CI 100% free of private keystores or paid signing certificates. Rely on keyless OIDC `actions/attest-build-provenance`.
8. **Companion Plugin Architecture Boundary**:
   - Do **not** add standalone `.potext` or `.bobplugin` wrappers inside this repository. Cloud/local switching belongs directly inside companion repos:
     - Windows Pot: [`strange2000/pot-mimo-tts`](https://github.com/strange2000/pot-mimo-tts)
     - macOS Bob: [`strange2000/bob-mimo-tts`](https://github.com/strange2000/bob-mimo-tts)
     - DSH: [`F-YXL/dsh-mimo-speak`](https://github.com/F-YXL/dsh-mimo-speak) (Issue #19)
9. **Audio Quality Bar & Pure-Rust License Hygiene**:
   - Keep all bundled dependencies compatible with **Apache-2.0** (no GPL/LGPL encoders such as `libmp3lame`/`sori-mp3-enc`/`shine-rs`; use pure-Rust Apache-2.0 `rusty_mp3`).
   - Do not bundle low-quality or CPU-unusable models (e.g. `luroufan-tts` was removed in `v0.2.3` due to noisy Common Voice audio; quantized `Kokoro-82M` ONNX was evaluated in `v0.3.0` and removed in `v0.3.1` due to uint8 ISTFTNet hiss and 0.27–0.30× real-time Intel CPU latency).
   - Keep the core binary ultra-light; ONNX engines (`Piper` in `v0.3.3+`) must remain opt-in, dynamically loaded (`ort` `load-dynamic`), and auto-clean `models/runtime/` when the last ONNX voice is deleted.

## 3. Build, Test & Release Workflow

- **CI Gate (`.github/workflows/build.yml`)**: Builds 4 targets (`windows-x64`, `macos-arm64`, `macos-x64-intel`, `linux-x64-headless`) with:
  - `cargo clippy --locked --all-targets -- -D warnings`
  - `cargo test --locked` (native targets)
  - `cargo build --locked --release`
  - Release tags `v*` auto-generate `SHA256SUMS.txt`, attach GitHub Build Provenance Attestation, and publish a GitHub Release.
- **`Cargo.lock` Policy**: Always keep `Cargo.lock` committed and in sync with `Cargo.toml`. When adding a dependency with transitive crates on a machine without local `cargo`, run a branch push to let CI generate & upload `Cargo.lock`, commit it, restore `--locked`, and only then tag the release.
- **Full Bilingual Standard**: Keep `README.md`, `README.en.md`, and every GitHub Release note fully bilingual (Simplified Chinese + English).

## 4. What to Work On Next

See [`ROADMAP.md`](ROADMAP.md) for the prioritized backlog, design specs, and acceptance criteria.
