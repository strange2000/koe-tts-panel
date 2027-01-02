# Roadmap & Execution Plan

> This document is the source of truth for what is done and what to build next. Read [`AGENTS.md`](AGENTS.md) first for architecture guardrails and release rules.

---

## ✅ Completed Milestones

- **`v0.1.0`–`v0.1.16`**:
  - Pure-Rust portable core (`mili-tts` ZH/EN + 126 KB `.film.gguf` hot-scan + `chibi-tts` JA lazy-loaded + ZH/EN/JA atomic hot-reload dicts)
  - OpenAI TTS (`/v1/audio/speech`) + MiMo TTS (`/v1/chat/completions`, streaming SSE PCM + disconnect cancellation)
  - WinUI 3 + Windows 11 Mica / macOS Apple HIG + Sidebar Vibrancy / Universal Web UIs + system-adaptive monochrome tray/menu-bar icon + visual icon picker
  - Security hardening (no wildcard CORS, Origin/Sec-Fetch-Site/Tauri Referer guards, CSPRNG `X-Koe-Token`, `0.0.0.0` opt-in + Bearer token, fail-closed SHA-256 self-updater, archive traversal validation, GitHub Build Provenance Attestation, `--locked` 4-platform CI + unit tests + `clippy -D warnings`)
  - Dual-boot shared-drive forward-compatible `config.toml` (`#[serde(flatten)] extra`)
  - Companion plugins updated: `pot-mimo-tts v0.1.4` (proxy-proof local/cloud switch), `bob-mimo-tts v0.1.4` (local/cloud switch)
- **`v0.2.0`–`v0.2.6`**:
  - Pure-Rust MP3 (`rusty_mp3`, 96 kbps) & Ogg Opus (`opus-pure`, BSD-3-Clause, 32 kbps) encoding across Studio UI, OpenAI/MiMo APIs, MCP Server, and CLI
  - Built-in offline MCP Server (`koe-tts-panel mcp`, JSON-RPC 2.0 stdio: `list_voices`, `synthesize_speech`)
  - Cross-platform silent auto-start at login (`src/autostart.rs`)
  - macOS native Sidebar Vibrancy (Light & Dark, `v0.2.4`) + dynamic Dock icon (`v0.2.5`)
  - Pure-Rust `.srt` subtitle batch dubbing (`src/srt.rs` + `POST /api/synthesize/srt`: merged aligned timeline WAV/MP3/Opus with optional slot speed-fit, or per-cue ZIP with `manifest.json`, `v0.2.6`)

---

## 📋 Next Up — Prioritized Backlog

### 0. macOS On-Device Verification (When on macOS)
- [ ] Run `koe-tts-panel-macos-x64-intel.zip` (or `arm64`) on a shared dual-boot folder alongside Windows `.exe`; verify it reuses existing `models/`, `dicts/`, and `config.toml`.
- [x] Verify menu-bar monochrome template icon (auto light/dark), Apple HIG Sidebar Vibrancy frosted glass (Light & Dark, fixed in `v0.2.4`), dynamic Dock icon (`v0.2.5`), and fail-closed in-place `.app` self-update.
- [x] Upgrade Bob plugin `bob-mimo-tts` to `v0.1.5` (MP3 playback fix) and verify local offline read-aloud.
- [x] Capture clean macOS native window screenshots (`assets/screenshot-macos-{studio,settings}-{light,dark}.jpg`) and add them to `README.md` and `README.en.md` alongside the Windows 11 Mica and Web screenshots.

---

### 1. `v0.2.x` — Studio Batch Dubbing & Opus Export

#### 1A. Long-Text / SRT Subtitle Batch Dubbing
- **Goal**: Let everyday users (without DSH/Pot/Bob) drop long articles or `.srt` subtitle files directly into the Studio panel and export aligned/batched audio offline.
- **Implementation Notes**:
  - Add a pure-Rust SRT parser (`src/srt.rs`) with unit tests (timestamps `HH:MM:SS,mmm --> HH:MM:SS,mmm`, multi-line cues, malformed cue tolerance).
  - Add `POST /api/synthesize/srt` (under `/api/*` token guard):
    - Mode 1 (**Merged Timeline WAV/MP3**): place each synthesized cue at its exact SRT start time with silence padding (and optional speed-fit if a cue overflows the next cue's start time).
    - Mode 2 (**Per-Cue ZIP**): pack `0001.mp3`, `0002.mp3`, ... using the `zip` crate (already in `Cargo.toml` on Windows; enable cross-platform if needed).
  - Add a clean "SRT 批量配音" sub-tab or collapsible panel in Studio UI with file dropzone + progress indicator.
- **Acceptance Criteria**: Unit tests for SRT parsing & timeline alignment; zero regression in idle memory or binary size (< +100 KB).

#### 1B. Opus Export (Optional `v0.2.x` Polish)
- **Goal**: Support `response_format: "opus"` on `/v1/audio/speech` and Studio export for ultra-compact voice files (~24–32 kbps).
- **Constraint**: Must use a permissively licensed crate (Apache-2.0 / MIT / BSD) that cross-compiles cleanly on all 4 CI targets (`windows-x64`, `macos-arm64`, `macos-x64-intel`, `linux-x64-headless`) without requiring system `libopus`. If no clean pure-Rust/static BSD encoder exists without breaking `macos-x64-intel` cross-compilation, defer until available.

---

### 2. `v0.3.0` — Audio Quality & Multilingual Upgrade (Opt-In ONNX Engines)

- **Core Design Principle**: **Never bloat the default pure-Rust portable binary.**
  - Keep `mili-tts` + `chibi-tts` as the zero-DLL default core.
  - Gate ONNX Runtime behind an opt-in Cargo feature (`--features onnx`) OR dynamically load an optional ONNX Runtime shared library downloaded on demand with SHA-256 verification (preferred if feasible, so even a single binary stays ~11 MB until the user opts into `v0.3.0` HD engines).
  - All ONNX models must be **lazy-loaded**, **pinned by SHA-256**, and support both Hugging Face and `hf-mirror.com`.
- **Target High-Quality Engines (Quality-First Selection)**:
  1. **`Kokoro-82M`** (Apache-2.0, ~80 MB INT8 ONNX, including `v1.1-zh` Chinese voices): Primary high-fidelity upgrade for English, Chinese, and Japanese.
  2. **`Piper`** (MIT, ~20–60 MB per voice ONNX): Broad 30+ language coverage (Korean, French, German, Spanish, Russian, Vietnamese, etc.) for Pot / Bob multilingual translation users.
  3. **`KittenTTS`** (Apache-2.0, ~15–25 MB Nano/Micro ONNX): Crisp, ultra-fast English-focused lightweight upgrade.
- **Acceptance Criteria**:
  - Default binary size & idle RAM when ONNX engines are not enabled remain essentially unchanged.
  - Model Management UI clearly marks model sizes and lets users download/delete individual ONNX voices.
  - All 4 CI targets remain 100% green with `--locked`, `clippy -D warnings`, and unit tests.
