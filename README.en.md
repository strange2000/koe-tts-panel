# Koe TTS Panel

**English** · [简体中文](./README.md)

A **single-binary, pure-Rust, zero-Python / zero-Docker offline multilingual TTS desktop panel & local API server** (Chinese, English, and Japanese) powered by [`mili-tts`](https://github.com/kevinzhow/mili-tts) and [`chibi-tts`](https://github.com/simulacra-inc/chibi-tts).

## Highlights

* **Native Desktop Feel, Zero Electron Bloat**:
  * **Windows**: System tray icon (no console window) + WinUI 3 Fluent window via system WebView2 (auto-falls back to default browser if WebView2 is absent).
  * **macOS**: Menu bar icon (`LSUIElement`, no Dock icon) + Apple HIG window via native WKWebView.
  * **Web / Linux**: Clean modern universal web studio at `http://127.0.0.1:18765/`.
  * Closing the main window destroys the WebView immediately, keeping idle background RAM around **~80 MB** and **0% CPU**.
* **Portable by Design**: Stores `models/`, `dicts/`, and `config.toml` next to the binary (or next to `KoeTTSPanel.app` on macOS). Override with `--data-dir <path>`.
* **Tiny & Fast on CPU**: ~19 MB total for ZH/EN/JA models, 17–30× real-time on a single CPU core, 24 kHz mono output.
* **Dual API Compatibility**:
  * **OpenAI TTS** (`POST /v1/audio/speech`, `GET /v1/models`, `GET /v1/voices`) — works with Cherry Studio, SillyTavern, Open WebUI, LobeChat, Home Assistant, etc.
  * **MiMo TTS** (`POST /v1/chat/completions`, both non-streaming WAV and `stream: true` sentence-by-sentence SSE 24 kHz PCM with disconnect cancellation) — works out of the box with DSH (`dsh-mimo-speak`), Pot (`pot-mimo-tts`), and Bob (`bob-mimo-tts`).
* **Apache-2.0 Licensed**: Code, models, and voices are free for personal and commercial use.

## Quick Start

1. Download the archive for your platform from [Releases](https://github.com/strange2000/koe-tts-panel/releases) and extract it to any folder.
2. On macOS, remove the browser quarantine flag once:
   ```bash
   xattr -dr com.apple.quarantine KoeTTSPanel.app
   ```
3. Launch the app → open **Models** → click **Download All** (SHA-256 verified, supports mirror override) → start synthesizing in **Studio** or connect your apps via `http://127.0.0.1:18765/v1`.

## CLI Usage

```bash
koe-tts-panel status
koe-tts-panel download all
koe-tts-panel speak "Hello from Koe TTS Panel!" -o hello.wav
koe-tts-panel --data-dir ./my-data serve --headless --port 18765
```

## License

Licensed under [Apache-2.0](./LICENSE). See [NOTICE](./NOTICE) for upstream attributions.
