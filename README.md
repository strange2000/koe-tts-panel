# Koe TTS Panel

[English](./README.en.md) · **简体中文**

一个**纯 Rust 单文件、免装 Python/Docker、纯 CPU 极速离线运行**的多语种（中 / 英 / 日）桌面语音面板与本地 TTS 服务端。

* **开箱即用**：Windows 任务栏托盘（无黑框）+ WinUI 3 风格原生窗口；macOS 顶部菜单栏（无 Dock 图标）+ Apple HIG 风格原生窗口；浏览器访问 `http://127.0.0.1:18765/` 提供简洁现代的通用 Web 配音台。
* **极轻低占**：关闭主窗口缩回托盘时自动销毁 WebView，后台静默常驻约 **80 MB 内存、0% CPU**；全套中/英/日开源模型仅约 **19 MB**，单核 CPU 合成速度可达 **17–30× 实时**。
* **纯绿色便携**：零注册表、不碰 `C:\Users`，默认以程序所在目录（macOS 下为 `.app` 所在父目录）为数据目录，Windows + macOS 双系统共享盘可直接共用同一份 `models/`、`config.toml`、`dicts/`；也支持 `--data-dir` 任意自定义路径。
* **双协议通吃主流客户端**：
  * **OpenAI TTS 协议**（`POST /v1/audio/speech`）：直接接入 **Cherry Studio、SillyTavern、Open WebUI、LobeChat、Home Assistant、沉浸式翻译** 等；
  * **MiMo TTS 协议**（`POST /v1/chat/completions`，含 `stream: true` 逐句 SSE 24 kHz PCM 流式输出与断连自动取消）：直接接入 **DSH (`dsh-mimo-speak`)、Pot (`pot-mimo-tts`)、Bob (`bob-mimo-tts`)**。
* **完全开源可商用**：代码与默认模型（`mili-tts`、`chibi-tts`）全部采用 **Apache-2.0** 协议。

---

## 快速上手（零命令行）

1. 前往 [Releases](https://github.com/strange2000/koe-tts-panel/releases) 下载对应平台压缩包并解压到**任意目录**（Windows 可放任意盘符或共享盘）：
   * Windows x64：`koe-tts-panel-windows-x64.zip`（解压双击 `koe-tts-panel.exe`）
   * macOS Intel：`koe-tts-panel-macos-x64-intel.zip`（解压得 `KoeTTSPanel.app`）
   * macOS Apple Silicon：`koe-tts-panel-macos-arm64.zip`（解压得 `KoeTTSPanel.app`）
   * Linux x64（无头版）：`koe-tts-panel-linux-x64-headless.tar.gz`
2. **macOS 首次放行**（因未使用付费开发者证书，去掉浏览器下载隔离属性即可）：
   ```bash
   xattr -dr com.apple.quarantine KoeTTSPanel.app
   ```
3. 双击运行后，自动弹出主面板（并在托盘/菜单栏驻留图标）：
   * 在 **「模型管理」** 点击 **「一键下载全部」**（国内用户可切换 `hf-mirror.com` 镜像，内置 SHA-256 校验，缺啥补啥）；
   * 下载完成后即可在 **「配音台」** 离线试听、导出 `.wav`，或在 **「发音词典」** 在线编辑中/英/日自定义读音。

> 如果在精简版 Windows 上未安装 Edge WebView2，程序会自动优雅降级为用系统默认浏览器打开 `http://127.0.0.1:18765/`，绝不闪退。

---

## 接入第三方客户端

程序启动后默认监听 `http://127.0.0.1:18765`：

| 客户端 | 接入方式 |
| :--- | :--- |
| **DSH (`dsh-mimo-speak`)** | 在「设置 → 语音合成」把**接口地址**改为 `http://127.0.0.1:18765/v1`（点「重置」随时切回小米官方） |
| **Pot (`pot-mimo-tts`)** | 插件设置里把 Endpoint 改为 `http://127.0.0.1:18765/v1/chat/completions`，API Key 随便填非空字符 |
| **Cherry Studio / SillyTavern / Open WebUI / LobeChat / Home Assistant** | 选择 OpenAI TTS，Base URL 填 `http://127.0.0.1:18765/v1`，Model 填 `tts-1` 或 `koe-auto`，Key 填 `local` |

---

## 命令行模式（CLI）

```bash
# 查看便携目录与模型状态
koe-tts-panel status

# 一键下载并校验全部模型（支持 --mirror https://hf-mirror.com）
koe-tts-panel download all --mirror https://hf-mirror.com

# 一行命令直接把文字合成为本地 24 kHz WAV
koe-tts-panel speak "你好，欢迎使用离线语音面板！" -o hello.wav

# 指定自定义数据目录并以后台无头模式启动
koe-tts-panel --data-dir "D:\MyTTSData" serve --headless --port 18765
```

---

## 便携目录结构（支持 Windows + macOS 双系统共享）

```text
任意目录/
├── koe-tts-panel.exe       # Windows 主程序（升级直接覆盖此文件）
├── KoeTTSPanel.app         # macOS 主程序（升级直接覆盖此目录）
├── config.toml             # 端口、启动行为与音色映射（全网页可改）
├── dicts/                  # 自定义发音词典（zh_user_dict.tsv / en_user_dict.tsv / ja_words.tsv）
├── models/
│   ├── mili/               # mili-tts 底座 + 可自动扫描的 *.film.gguf（126 KB/音色）+ mili-yomi-zh
│   └── chibi/              # chibi-tts 日语模型 + chibi-yomi + words.tsv（用到日语才懒加载）
└── koe-tts-panel.log       # 运行日志
```

---

## Roadmap

* [x] **v0.1**：`mili-tts`（中英双语 + 126 KB 音色自动扫描 + 运行时词典）+ `chibi-tts`（日语懒加载 + 重音词典）、OpenAI & MiMo（含流式 SSE PCM）双协议、Windows WinUI 3 / macOS Apple HIG / Web 三套界面、托盘/菜单栏、四平台免签名云端构建
* [ ] **v0.2**：MP3/Opus 导出、MCP Server 子命令（`koe-tts-panel mcp`）、SRT 字幕批量配音、`luroufan-tts`（台湾国语）及 ONNX 可选引擎扩展（KittenTTS / Piper / Kokoro）

## 致谢与许可

本项目基于 [Apache-2.0](./LICENSE) 开源，核心语音合成与前端能力来自 [kevinzhow/mili-tts](https://github.com/kevinzhow/mili-tts)、[kevinzhow/chibi_tts_flutter](https://github.com/kevinzhow/chibi_tts_flutter)、[simulacra-inc/chibi-tts](https://github.com/simulacra-inc/chibi-tts) 与 [simulacra-inc/chibi-runtime](https://github.com/simulacra-inc/chibi-runtime)，详见 [NOTICE](./NOTICE)。
