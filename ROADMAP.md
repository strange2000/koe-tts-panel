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
- **`v0.2.0`–`v0.2.7`**:
  - Pure-Rust MP3 (`rusty_mp3`, 96 kbps) & Ogg Opus (`opus-pure`, BSD-3-Clause, 32 kbps) encoding across Studio UI, OpenAI/MiMo APIs, MCP Server, and CLI
  - Built-in offline MCP Server (`koe-tts-panel mcp`, JSON-RPC 2.0 stdio: `list_voices`, `synthesize_speech`)
  - Cross-platform silent auto-start at login (`src/autostart.rs`)
  - macOS native Sidebar Vibrancy (Light & Dark, `v0.2.4`), dynamic Dock icon (`v0.2.5`), and `Event::Reopen` Dock click restoration (`v0.2.7`)
  - Pure-Rust `.srt` subtitle batch dubbing (`src/srt.rs` + `POST /api/synthesize/srt`: merged aligned timeline WAV/MP3/Opus with optional slot speed-fit, or per-cue ZIP with `manifest.json`, `v0.2.6`)
- **`v0.3.0`–`v0.3.6`**:
  - Evaluated `Kokoro-82M v1.1-zh` quantized ONNX (`v0.3.0`) on Intel macOS CPU; found uint8 ISTFTNet vocoder hiss and 0.27–0.30× real-time latency, cleanly reverted in `v0.3.1` with automatic legacy model cleanup
  - Replaced `window.confirm()` with inline two-click model deletion confirmation (`v0.3.2`) for macOS `WKWebView` compatibility
  - Opt-in **Piper FP32 VITS Multilingual Engine** (`v0.3.3`–`v0.3.6`): 11 curated MIT FP32 voices across KO/FR/ES/PT (including multi-speaker `fr_FR-upmc-medium` and `es_ES-sharvard-medium` sharing one ONNX session), pure-Rust MIT `piper-plus-g2p` (zero `espeak-ng` / GPL), on-demand dynamic ONNX Runtime (`ort` `load-dynamic`) with automatic `models/runtime/` cleanup on uninstall
  - Dual-layer external language routing: `X-Koe-Lang` / JSON `language` hint (paired with `bob-mimo-tts v0.1.6`) + pure-Rust Latin-script language detector (`fr`/`es`/`pt` vs `en`), plus the "🌸 Japanglish" easter egg toggle (`japanglish_easter_egg`)
  - Per-language grouped Model Management cards, `<optgroup>` grouped Studio voice picker, dynamic language sample chips, and non-wrapping status badges across macOS / Windows / Linux / Web (`v0.3.4`–`v0.3.6`)

---

## 📋 Next Up — Prioritized Backlog

### 0. Dual-Boot & Windows Companion Follow-Ups (When Back on Windows)
- [ ] Run `koe-tts-panel-windows-x64.zip` and `koe-tts-panel-macos-*.zip` on a shared dual-boot folder; verify both OSes reuse `models/`, `dicts/`, and `config.toml` seamlessly.
- [ ] Update Windows companion plugin `pot-mimo-tts` (`v0.1.5`) to forward Pot's target language via `X-Koe-Lang` / `language` (matching `bob-mimo-tts v0.1.6`; `koe-tts-panel` CORS already allows `x-koe-lang`).
- [x] Verify macOS menu-bar monochrome template icon, Apple HIG Sidebar Vibrancy (Light & Dark, `v0.2.4`), dynamic Dock icon (`v0.2.5`), Dock reopen (`v0.2.7`), and `bob-mimo-tts v0.1.5`–`v0.1.6` offline read-aloud.
- [x] Capture macOS native screenshots (`assets/screenshot-macos-{studio,settings}-{light,dark}.jpg`) and add them to `README.md` & `README.en.md`.

---

### 1. Future Enhancements (`v0.3.x`+)
- **User-Supplied Piper Voice Auto-Discovery**: Scan `models/piper/` for user-dropped `.onnx` + `.onnx.json` pairs (similar to `models/mili/*.film.gguf`) so power users can add any `piper-plus-g2p`-supported language/voice without rebuilding.
- **Core Design Principle**: Never bloat the default pure-Rust portable binary; keep ONNX engines opt-in, dynamically loaded (`ort` `load-dynamic`), SHA-256 pinned, FP32 / clean vocoder quality, and auto-cleaned when uninstalled.
- **Engine Candidates**:
  1. **`Piper` FP32 VITS** (MIT, ~60–73 MB per pack, pure-Rust MIT `piper-plus-g2p`, zero GPL): **Shipped in `v0.3.3`–`v0.3.6`** (11 voices across KO/FR/ES/PT).
  2. **`Kokoro-82M` quantized ONNX** (evaluated in `v0.3.0`, **rejected** in `v0.3.1`): `model_quantized.onnx` (uint8) produced ISTFTNet hiss and 0.27–0.30× real-time CPU latency on Intel Mac. Only reconsider if a fast, clean FP32/INT16 CPU vocoder becomes practical.
  3. **`KittenTTS`** (Apache-2.0, ~15–25 MB Nano/Micro ONNX): Candidate crisp English-focused lightweight upgrade once a clean pure-Rust G2P + FP32 ONNX path is verified.
