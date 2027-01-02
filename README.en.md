# 🎙️ Koe TTS Panel

<p align="center">
  <img src="assets/banner.svg" alt="Koe TTS Panel: Portable Pure-Rust Offline Multilingual TTS Panel & Server" width="100%">
</p>

<p align="center">
  <b>🌐 Language / 语言</b><br>
  <a href="README.md"><img alt="切换到简体中文" src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-%E5%88%87%E6%8D%A2%E8%AF%AD%E8%A8%80-2f81f7?style=for-the-badge&amp;logo=googletranslate&amp;logoColor=white" height="28"></a>
  <a href="README.en.md"><img alt="English (Current)" src="https://img.shields.io/badge/English-Current-3fb950?style=for-the-badge&amp;logo=googletranslate&amp;logoColor=white" height="28"></a><br>
  <sub>Current: English　·　<a href="README.md">切换到简体中文 →</a></sub>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-3fb950?style=flat-square"></a>
  <a href="https://github.com/strange2000/koe-tts-panel/releases"><img alt="Version 0.3.7" src="https://img.shields.io/badge/version-0.3.7-d29922?style=flat-square"></a>
  <img alt="Pure Rust" src="https://img.shields.io/badge/pure-Rust-f97316?style=flat-square">
  <img alt="Languages ZH EN JA KO FR ES PT" src="https://img.shields.io/badge/languages-ZH%20%C2%B7%20EN%20%C2%B7%20JA%20%C2%B7%20KO%20%C2%B7%20FR%20%C2%B7%20ES%20%C2%B7%20PT-2f81f7?style=flat-square">
  <img alt="API OpenAI + MiMo" src="https://img.shields.io/badge/API-OpenAI%20%2B%20MiMo-8b5cf6?style=flat-square">
  <img alt="Platforms Windows macOS Linux" src="https://img.shields.io/badge/platform-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-8b949e?style=flat-square">
</p>

**A single-binary, pure-Rust, zero-Python / zero-Docker offline multilingual (ZH / EN / JA + opt-in KO / FR / ES / PT) desktop voice panel and local TTS API server.**

Double-click and start speaking — no terminal setup, no GPU, no cloud APIs. Use it directly as an **offline voice studio** to audition and export `.wav` files, or keep it running quietly in your system tray / menu bar to power DSH, Pot, Bob, Cherry Studio, SillyTavern, Open WebUI, and Home Assistant via **OpenAI TTS** and **MiMo TTS** APIs.

> 🔒 **100% Local & Offline — Zero Telemetry, Zero Background Networking.** Apart from user-initiated model downloads or manual update checks, Koe TTS Panel **never makes unsolicited network calls on startup or in the background**, and your text never leaves your machine. Code, models, and voices are all **Apache-2.0** licensed for personal and commercial use.

📄 **Full Bilingual Documentation.** `README.md` (Simplified Chinese) and `README.en.md` (English) maintain full section-by-section parity with one-click switching at top and bottom.

---

## 📦 What It Is

| Item | Details |
|---|---|
| Form Factor | Pure-Rust portable binary (Windows `.exe` ~11 MB / macOS `.app` / Linux headless binary) |
| Bundled Engines | Default ultra-light **`mili-tts` v0.3** (ZH/EN, 5.1 MB trunk + 126 KB/voice) + **`chibi-tts`** (JA, lazy-loaded); opt-in **`Piper` FP32 VITS multilingual pack** (KO/FR/ES/PT via pure-Rust MIT `piper-plus-g2p` + on-demand dynamic ONNX Runtime, auto-cleaned when the last Piper voice is deleted) |
| UI Surfaces | **WinUI 3 + native Windows 11 Mica** sidebar & system tray (clean opaque fallback on Win10, no console); **Apple HIG + native Sidebar Vibrancy** frosted glass & menu bar on macOS (dynamic Dock icon while panel is open, auto-hides when closed to menu bar); clean universal **Web UI** in any browser |
| Footprint | Destroys WebView when closed to tray (~**80 MB idle RAM**, **0% CPU**); **17–30× real-time** on 1 CPU core (24 kHz mono) |
| Protocols | **OpenAI TTS** (`POST /v1/audio/speech`, `wav`/`mp3`/`opus`/`pcm`) + **MiMo TTS** (`POST /v1/chat/completions`, WAV/MP3/Opus + `stream: true` SSE PCM) + **MCP Server** (`koe-tts-panel mcp` stdio) |
| License | Apache-2.0 (code & default models commercially usable) |

| Companion / Sister Projects | Role | Repository |
|---|---|---|
| **dsh-mimo-speak** | DeepSeek Harness read-aloud plugin (SSE PCM streaming) | <https://github.com/F-YXL/dsh-mimo-speak> |
| **pot-mimo-tts** | Windows Pot TTS plugin (MiMo wire format) | <https://github.com/strange2000/pot-mimo-tts> |
| **bob-mimo-tts** | macOS Bob TTS plugin (MiMo wire format) | <https://github.com/strange2000/bob-mimo-tts> |
| **dsh-tight-sidebar** | Compact sidebar skin for DeepSeek Harness | <https://github.com/strange2000/dsh-tight-sidebar> |
| **koe-tts-panel** | Local offline multilingual TTS panel & OpenAI/MiMo server | This repository |

---

## ✨ Features

* 🖥️ **Native Desktop Feel, Zero Electron Bloat**: Powered by `tao + tray-icon + wry`, reusing system WebView2 / WKWebView with no console window. Closing the window immediately frees WebView memory (and auto-hides the macOS Dock icon); if WebView2 is missing on stripped Windows editions, it **gracefully falls back to your default browser**.
* 🌐 **100% Graphical Configuration**: Audition & export `.wav`, one-click SHA-256 verified model downloads (with Hugging Face / mirror selector), live-reloading ZH/EN/JA pronunciation dictionaries, voice alias mapping, and port settings — all inside the panel.
* 🔀 **Smart Language Routing & Disconnect Cancellation**: Automatically routes Japanese Kana to `chibi-tts`, Korean Hangul to opt-in `piper_ko` (when installed), and Chinese/English/mixed text to `mili-tts`. Dropping an SSE stream (e.g., pressing `Esc` in DSH) immediately cancels remaining synthesis.
* 🧩 **Auto-Discovered 126 KB Voice Adapters**: Drop any new `*.film.gguf` voice file into `models/mili/` and hit Reload — no rebuild required.
* 📁 **Truly Portable & Dual-Boot Friendly**: Stores all data relative to the executable (or next to `KoeTTSPanel.app` on macOS) without touching `AppData` or the registry. Windows and macOS dual-boot users can place both binaries on one shared drive and share a single ~19 MB `models/`, `dicts/`, and `config.toml` (unknown keys from newer versions are preserved across saves).
* 🔄 **Manual-Only Check & Fail-Closed In-Place Update**: Strictly no silent background checks. Click *Check for Updates* anytime from the panel or tray to verify `SHA256SUMS.txt` (fail-closed: aborts safely if checksums are missing or unreachable), validate archive paths against traversal, swap the executable/bundle in place, and restart cleanly (preserving all models, dicts, and config) — or open the Release page directly.
* 🛡️ **Local Security Hardening**: No wildcard CORS; browser cross-site / cross-origin requests are blocked (`Origin` + `Sec-Fetch-Site`), and all `/api/*` management routes require a per-session cryptographically random `X-Koe-Token`. Binds `127.0.0.1` by default; non-loopback hosts (e.g. `0.0.0.0`) require explicit opt-in and an 8+ char API Bearer token.
  - *Trust boundary note*: `SHA256SUMS.txt` protects against transport corruption and tampered mirrors; Release archives also include GitHub Build Provenance Attestations (verifiable via `gh attestation verify`), with zero paid code-signing certificates required.

---

## 🖼️ Screenshots

### 🪟 Windows 11 Native Desktop (WinUI 3 + Mica Sidebar)

| Voice Studio (Offline ZH/EN/JA Audition & WAV Export) | Settings, LAN Security & Adaptive Icon Picker |
| :---: | :---: |
| ![Windows Voice Studio](assets/screenshot-windows-studio.png) | ![Windows Settings & Icon Picker](assets/screenshot-windows-settings.jpg) |

### 🍎 macOS Native Desktop (Apple HIG + Sidebar Vibrancy · Light & Dark Mode)

| Light Mode · Voice Studio (WAV / MP3 Export) | Light Mode · Settings & Adaptive Icon Picker |
| :---: | :---: |
| ![macOS Light Mode Voice Studio](assets/screenshot-macos-studio-light.jpg) | ![macOS Light Mode Settings](assets/screenshot-macos-settings-light.jpg) |

| Dark Mode · Voice Studio (Native Dark Vibrancy) | Dark Mode · Settings & Auto-Start |
| :---: | :---: |
| ![macOS Dark Mode Voice Studio](assets/screenshot-macos-studio-dark.jpg) | ![macOS Dark Mode Settings](assets/screenshot-macos-settings-dark.jpg) |

### 🌐 Universal Web Panel (Browser / Linux Headless)

| Web Voice Studio | Web Settings & Icon Picker |
| :---: | :---: |
| ![Web Voice Studio](assets/screenshot-studio.png) | ![Web Settings & Icon Picker](assets/screenshot-settings.png) |

---

## 📖 Quick Start (Zero CLI)

### 1. Download for Your Platform

Grab the archive for your OS from [Releases](https://github.com/strange2000/koe-tts-panel/releases) and extract it to **any folder**:

| Platform | Archive | Size | Notes |
|---|---|---:|---|
| 🪟 **Windows x64** | `koe-tts-panel-windows-x64.zip` | ~6.5 MB | Extract and double-click `koe-tts-panel.exe` |
| 🍎 **macOS Intel (`x86_64`)** | `koe-tts-panel-macos-x64-intel.zip` | ~6.4 MB | Extract `KoeTTSPanel.app` |
| 🍎 **macOS Apple Silicon (`arm64`)** | `koe-tts-panel-macos-arm64.zip` | ~6.2 MB | Extract `KoeTTSPanel.app` |
| 🐧 **Linux x64 (Desktop & Server)** | `koe-tts-panel-linux-x64-headless.tar.gz` | ~6.2 MB | Zero GTK deps; auto-opens browser on X11/Wayland, includes `.desktop` launcher script |

### 2. First-Launch Clearance (No Paid Certificates)

* **Windows**: Double-click `koe-tts-panel.exe`. If SmartScreen prompts once, choose *More info → Run anyway*.
* **macOS**: Remove the browser quarantine attribute once before opening:
  ```bash
  xattr -dr com.apple.quarantine KoeTTSPanel.app
  ```
* **Linux Desktop (GNOME / KDE / XFCE)**: Run `./koe-tts-panel` (auto-opens the panel on X11 & Wayland), or register the app icon into your desktop menu (no root needed):
  ```bash
  ./install-desktop.sh
  ```

### 3. Download Models & Speak

1. Launch the app — the panel opens automatically and stays accessible from your tray / menu bar;
2. Open **Models** → pick Hugging Face or mirror (`hf-mirror.com`) → click **Download All** (~19 MB total, SHA-256 verified);
3. Return to **Studio**, choose a voice, adjust speed, and click **Synthesize & Play** or **Export WAV** — fully offline from now on!

---

## 🔌 Connect Your Apps

Default listen address: `http://127.0.0.1:18765` (configurable in **Settings**):

| Client | Protocol | Configuration |
|---|---|---|
| 🤖 **[DSH](https://www.deepseek.com/harness/) ([`dsh-mimo-speak`](https://github.com/F-YXL/dsh-mimo-speak))** | MiMo (SSE PCM streaming + `Esc` abort) | *Settings → MiMo Speak* → set **Endpoint base** to `http://127.0.0.1:18765/v1` (keep your real API key; click *Reset* anytime for cloud MiMo) |
| 🪟 **[Pot](https://pot-app.com/) ([`pot-mimo-tts`](https://github.com/strange2000/pot-mimo-tts) v0.1.5+)** | MiMo (Cloud / Local switcher + `X-Koe-Lang` forwarding) | Switch **Provider** to **Local Compatible Server** (defaults to `localhost:18765`, keeps your MiMo API key intact, forwards target language for single-word routing) |
| 🍎 **[Bob](https://bobtranslate.com) ([`bob-mimo-tts`](https://github.com/strange2000/bob-mimo-tts) v0.1.6+)** | MiMo (Cloud / Local switcher + `X-Koe-Lang` forwarding) | Switch **Provider** to **Local Compatible Server** (forwards Bob's target language for 100% accurate single-word routing) |
| 💬 **Cherry Studio / SillyTavern / Open WebUI / LobeChat / Home Assistant** | OpenAI TTS | Choose OpenAI TTS → Base URL `http://127.0.0.1:18765/v1`, Model `tts-1` or `koe-auto`, API Key `local` |

---

## 🗺️ Architecture

<p align="center">
  <img src="assets/architecture.svg" alt="Koe TTS Panel Architecture" width="100%">
</p>

### Portable Directory Layout (Dual-Boot Shared Drive Ready)

```text
<Any Folder>/
├── koe-tts-panel.exe       ← Windows binary (overwrite directly to upgrade)
├── KoeTTSPanel.app         ← macOS app bundle (overwrite directly to upgrade)
├── config.toml             ← Host/port, startup behavior & voice aliases
├── dicts/                  ← Custom pronunciation dicts (zh_user_dict.tsv / en_user_dict.tsv / ja_words.tsv)
├── models/
│   ├── mili/               ← mili-tts trunk + auto-scanned *.film.gguf (126 KB/voice) + mili-yomi-zh
│   ├── chibi/              ← chibi-tts JA model + chibi-yomi + words.tsv (lazy-loaded)
│   ├── piper/              ← Opt-in Piper FP32 VITS multilingual voices (KO/FR/ES/PT, 11 curated MIT voices)
│   └── runtime/            ← On-demand dynamic ONNX Runtime (auto-removed when last Piper voice is deleted)
└── koe-tts-panel.log       ← Runtime log
```

---

## 💻 CLI Mode

Full CLI support for scripting and headless servers (on Windows, passing arguments attaches cleanly to the parent terminal):

```bash
# Check portable paths and downloaded model status
koe-tts-panel status

# Download and SHA-256 verify models (all | mili | chibi)
koe-tts-panel download all --mirror https://hf-mirror.com

# Synthesize text directly to a 24 kHz WAV or pure-Rust MP3 file
koe-tts-panel speak "Hello from Koe TTS Panel!" -o hello.wav
koe-tts-panel speak "Hello in compact MP3!" -o hello.mp3
koe-tts-panel speak "こんにちは、ローカル音声合成のテストです。" --voice mio -o ja.mp3

# Run as a local offline MCP Server (Claude Desktop / Cursor / Windsurf / Antigravity)
koe-tts-panel mcp

# Run headless with a custom data directory
koe-tts-panel --data-dir ./my-tts-data serve --headless --port 18765
```

> **MCP Config Example** (Claude Desktop / Cursor / Windsurf / Antigravity):
> ```json
> {
>   "mcpServers": {
>     "koe-tts": {
>       "command": "koe-tts-panel",
>       "args": ["mcp"]
>     }
>   }
> }
> ```
> Exposes `list_voices` and `synthesize_speech` (`wav`/`mp3`, custom save path, optional direct host playback `play: true`, and optional base64 output).

---

## 🎛️ API Reference

| Endpoint | Method | Description |
|---|---|---|
| `/` | `GET` | Built-in control panel (`?ui=macos` / `?ui=winui` / default Web) |
| `/v1/audio/speech` | `POST` | OpenAI-compatible TTS (`wav` / `mp3` / `opus` / `pcm`, `speed`, `X-Koe-Lang` / `language` hint) |
| `/v1/chat/completions` | `POST` | MiMo-compatible TTS (non-streaming Base64 WAV/MP3/Opus + `stream: true` SSE 24 kHz PCM + `X-Koe-Lang` hint) |
| `/v1/models` | `GET` | Standard OpenAI model list |
| `/v1/voices` | `GET` | Loaded voices and alias mappings |
| `/health` | `GET` | Service status, data path, engine state, and download progress |

---

## 🧭 Troubleshooting

### 🩺 Symptom: Launching on Windows opens the browser instead of a native window
* 🔍 **Cause**: Edge WebView2 Runtime is missing (common on stripped Win10 / LTSC installs).
* 🛠️ **Fix**: This is the built-in automatic fallback — the browser UI is 100% functional. Install Microsoft Evergreen WebView2 Runtime if you prefer the standalone native window.

### 🩺 Symptom: Model downloads are slow or time out
* 🔍 **Cause**: Direct access to `huggingface.co` is throttled on your network.
* 🛠️ **Fix**: Switch the source to `hf-mirror.com` in **Models** and click download again. Already verified SHA-256 files are automatically skipped.

### 🩺 Symptom: DSH (`dsh-mimo-speak`) complains about missing API Key or voice cloning
* 🔍 **Cause**: `dsh-mimo-speak` checks for a non-empty credential before sending requests, and offline engines do not support cloud MiMo `data:audio/...` voice cloning.
* 🛠️ **Fix**: Enter any placeholder key (e.g. `local`) in DSH and clear the voice-clone sample path. Click *Reset* on the endpoint field whenever you want to use cloud MiMo.

### 🩺 Symptom: Pot local read-aloud fails with HTTP 502 (while Clash / FlClash is on)
* 🔍 **Check**: Pot's HTTP client ignores wildcard bypass entries like `127.*` on Windows and sends loopback requests to the proxy.
* 🛠️ **Minimal fix**: use Koe TTS Panel **v0.1.15+** with [pot-mimo-tts](https://github.com/strange2000/pot-mimo-tts) **v0.1.4+**. The plugin switches to the WebView's native fetch (browser engines never proxy loopback), and the server only allows the fixed Tauri app origins (`tauri://localhost` / `https://tauri.localhost`) on `/v1/*` and `/health`; the `/api/*` management API still requires the token. Toggle the proxy, rules or nodes freely — no settings needed.

### 🩺 Symptom: macOS warns that the developer cannot be verified
* 🔍 **Cause**: Unsigned binaries downloaded via a browser receive the `com.apple.quarantine` extended attribute.
* 🛠️ **Fix**: Run `xattr -dr com.apple.quarantine KoeTTSPanel.app` once in Terminal, then open normally.

---

## ✅ Verification Checklist

* [x] Four-platform GitHub Actions builds passing (Windows x64, macOS Intel, macOS ARM64, Linux x64)
* [x] Windows live smoke test verified: 11.12 MB binary (6.50 MB zip), portable Unicode path, `/health` & `/v1/models` verified
* [x] Zero signing certificates or secrets — direct file overwrite upgrades preserve all models, dicts, and config
* [x] Pure offline privacy + OpenAI & MiMo (streaming SSE PCM + disconnect cancellation) ready

---

## 🗺️ Roadmap

> See [`ROADMAP.md`](ROADMAP.md) for the detailed execution plan and [`AGENTS.md`](AGENTS.md) for architecture & engineering guardrails.

* [x] **v0.1.0–v0.1.16**: `mili-tts` (ZH/EN + 126 KB voice auto-scan + runtime dicts) + `chibi-tts` (lazy JA + accent dict), OpenAI & MiMo dual APIs, WinUI 3 Mica / macOS HIG / Web UIs, tray/menu bar, four-platform cloud releases & local security hardening
* [x] **v0.2.0–v0.2.7**: Pure-Rust MP3 & Ogg Opus export, built-in offline MCP server (`koe-tts-panel mcp`), cross-platform silent auto-start at login, macOS Light/Dark native vibrancy & dynamic Dock icon restoration, pure-Rust `.srt` subtitle batch dubbing (aligned timeline / per-cue ZIP)
* [x] **v0.3.3–v0.3.6**: Opt-in **Piper FP32 VITS Multilingual Engine** (11 curated MIT voices across KO/FR/ES/PT incl. dual-speaker `UPMC` & `Sharvard`, pure-Rust MIT `piper-plus-g2p` with zero GPL, on-demand dynamic ONNX Runtime with auto-cleanup on uninstall), per-language grouped Model Management & Voice Studio selector, dynamic sample chips, dual-layer language routing (`X-Koe-Lang` + pure-Rust Latin detector), and the "🌸 Japanglish" easter egg toggle
* [ ] **Next Up**: Dual-boot shared-drive verification, hot-discovery for user-supplied Piper `.onnx` voices, and future lightweight HD engine evaluation

---

## 🤝 Credits & License

* Powered by [kevinzhow/mili-tts](https://github.com/kevinzhow/mili-tts), [kevinzhow/chibi_tts_flutter](https://github.com/kevinzhow/chibi_tts_flutter), [simulacra-inc/chibi-tts](https://github.com/simulacra-inc/chibi-tts), and [simulacra-inc/chibi-runtime](https://github.com/simulacra-inc/chibi-runtime). See [NOTICE](NOTICE) for full attributions.
* Licensed under **[Apache-2.0](LICENSE)**. Issues and PRs are welcome!

<div align="center"><sub>🌐 <a href="README.md">切换到简体中文 →</a></sub></div>
