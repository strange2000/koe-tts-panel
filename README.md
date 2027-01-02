# 🎙️ Koe TTS Panel

<p align="center">
  <img src="assets/banner.svg" alt="Koe TTS Panel：纯 Rust 单文件离线多语种语音面板与本地 TTS 服务" width="100%">
</p>

<p align="center">
  <b>🌐 语言 / Language</b><br>
  <a href="README.md"><img alt="简体中文（当前）" src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-%E5%BD%93%E5%89%8D-3fb950?style=for-the-badge&amp;logo=googletranslate&amp;logoColor=white" height="28"></a>
  <a href="README.en.md"><img alt="Switch to English" src="https://img.shields.io/badge/English-Switch%20Language-2f81f7?style=for-the-badge&amp;logo=googletranslate&amp;logoColor=white" height="28"></a><br>
  <sub>当前：简体中文　·　<a href="README.en.md">Switch to English →</a></sub>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-3fb950?style=flat-square"></a>
  <a href="https://github.com/strange2000/koe-tts-panel/releases"><img alt="Version 0.3.6" src="https://img.shields.io/badge/version-0.3.6-d29922?style=flat-square"></a>
  <img alt="Pure Rust" src="https://img.shields.io/badge/pure-Rust-f97316?style=flat-square">
  <img alt="Languages ZH EN JA KO FR ES PT" src="https://img.shields.io/badge/languages-ZH%20%C2%B7%20EN%20%C2%B7%20JA%20%C2%B7%20KO%20%C2%B7%20FR%20%C2%B7%20ES%20%C2%B7%20PT-2f81f7?style=flat-square">
  <img alt="API OpenAI + MiMo" src="https://img.shields.io/badge/API-OpenAI%20%2B%20MiMo-8b5cf6?style=flat-square">
  <img alt="Platforms Windows macOS Linux" src="https://img.shields.io/badge/platform-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-8b949e?style=flat-square">
</p>

**一个纯 Rust 单文件、免装 Python/Docker、纯 CPU 极速离线运行的多语种（中 / 英 / 日 + 可选韩 / 法 / 西 / 葡）桌面语音面板与本地 TTS 服务端。**

双击即用：不需要命令行、不需要显卡、不需要把文本发给任何云端——既可以直接当**本地离线配音软件**试听导出 `.wav`，也可以静默驻留在托盘/菜单栏，通过 **OpenAI TTS** 与 **MiMo TTS** 双协议给 DSH、Pot、Bob、Cherry Studio、SillyTavern、Open WebUI 等软件供电。

> 🔒 **100% 本地离线，零凭证、零外传、零后台静默联网。** 除您主动点击下载模型或手动点击「检查更新」外，本软件**绝不在启动或后台偷偷发任何网络请求**，您的朗读文本永远不会离开本机。代码、模型与音色全部采用 **Apache-2.0** 协议，个人与商业项目均可免费使用。

📄 **全量中英双语。** `README.md`（中文）与 `README.en.md`（英文）逐节对译，顶部与底部均可一键切换。

---

## 📦 它是什么

| 项目 | 说明 |
|---|---|
| 形态 | 纯 Rust 单文件便携应用（Windows `.exe` ~11 MB / macOS `.app` / Linux 无头二进制） |
| 内置引擎 | 默认轻量双引擎 **`mili-tts` v0.3**（中/英，5.1 MB + 126 KB/音色）+ **`chibi-tts`**（日，按需懒加载）；可选 **`Piper` FP32 VITS 多语种扩展**（韩/法/西/葡，纯 Rust MIT `piper-plus-g2p` + 按需动态加载 ONNX Runtime，卸载最后一个扩展音色时自动清理运行时） |
| 桌面界面 | Windows **WinUI 3 + 原生 Mica 材质** 侧栏与任务栏托盘（Win10 自动优雅降级，无黑框）；macOS **Apple HIG + 原生毛玻璃（Vibrancy）** 侧栏与顶部菜单栏（开窗动态显示 Dock 图标，关窗退回菜单栏自动隐藏）；浏览器访问提供**简洁现代通用 Web 界面** |
| 后台占用 | 关窗即销毁 WebView，静默常驻约 **80 MB 内存、0% CPU**；纯 CPU 合成 **17–30× 实时**（24 kHz 单声道） |
| 兼容协议 | **OpenAI TTS**（`/v1/audio/speech`，支持 `wav`/`mp3`/`opus`/`pcm`）+ **MiMo TTS**（`/v1/chat/completions`，非流式 WAV/MP3/Opus + `stream: true` 逐句 SSE PCM）+ **MCP Server**（`koe-tts-panel mcp` stdio） |
| 开源协议 | Apache-2.0（代码与默认模型均可商用） |

| 姊妹 / 推荐配套项目 | 用途 | 链接 |
|---|---|---|
| **dsh-mimo-speak** | DeepSeek Harness 语音朗读插件（支持流式播报） | <https://github.com/F-YXL/dsh-mimo-speak> |
| **pot-mimo-tts** | Windows Pot 划词翻译 TTS 插件（MiMo 协议） | <https://github.com/strange2000/pot-mimo-tts> |
| **bob-mimo-tts** | macOS Bob 翻译 TTS 插件（MiMo 协议） | <https://github.com/strange2000/bob-mimo-tts> |
| **dsh-tight-sidebar** | DeepSeek Harness 紧凑侧边栏皮肤 | <https://github.com/strange2000/dsh-tight-sidebar> |
| **koe-tts-panel** | 本地离线多语种语音面板 & OpenAI/MiMo 服务 | 本仓库 |

---

## ✨ 核心特性

* 🖥️ **三端原生质感，零 Electron 臃肿**：基于 Rust 原生 `tao + tray-icon + wry`，复用系统自带 WebView2 / WKWebView，无黑框、关窗即释放窗口内存并自动隐藏 macOS Dock 图标；Windows 精简系统若缺 WebView2，**自动优雅降级至默认浏览器**，永不闪退。
* 🌐 **全配置图形化**：配音试听与 WAV 导出、模型一键下载与 SHA-256 校验（支持 `hf-mirror.com` 国内镜像）、中/英/日三语自定义发音词典（原子校验热生效）、音色映射与端口设置，全部在面板内点点鼠标完成。
* 🔀 **智能语种路由 & 断连秒停**：自动识别日文假名走 `chibi-tts`，韩文谚文走可选 `piper_ko`（已下载时），中文/英文/中英混排走 `mili-tts`；流式播报时如果客户端按下 `Esc` 打断，服务端立刻取消后续句子合成，不浪费 CPU。
* 🧩 **126 KB 音色自动发现**：往 `models/mili/` 里放入新的 `.film.gguf` 音色文件，在面板或托盘点一下「重新加载」即可直接上线，无需重编译。
* 📁 **纯绿色便携，双系统共享友好**：默认以程序所在目录（macOS 下为 `.app` 所在父目录）为数据根目录，绝不往 `C:\Users` 或注册表写垃圾；Windows 与 macOS 双系统可把成品放进共享盘同一目录，共用同一份 ~19 MB 模型、词典和 `config.toml`（且保存设置时自动保留未来版本新增的未知字段，跨版本混用不丢配置）。
* 🔄 **零后台联网 · 手动一键原地更新**：坚持纯离线隐私，绝不静默弹窗或后台偷跑更新检查；需要升级时在面板或托盘点一下「检查更新」，强制核对 `SHA256SUMS.txt`（fail closed：缺失或无法校验时安全中止）并校验压缩包路径防穿越后原地热更新重启（保留全部模型、词典与配置），同时提供一键直达 GitHub Releases 下载页手动覆盖。
* 🛡️ **本地安全边界防护**：移除宽泛 CORS、拒绝跨站网页请求（校验 `Origin` / `Sec-Fetch-Site`），所有 `/api/*` 管理接口强制校验每次启动随机生成的 `X-Koe-Token`；默认仅监听 `127.0.0.1`，若显式改为 `0.0.0.0` 等非本机地址必须手动开启局域网开关并配置至少 8 位访问令牌。
  - *安全边界说明*：自更新核对的 `SHA256SUMS.txt` 与安装包同源，用于防传输损坏与镜像篡改；Release 产物同时附带 GitHub Build Provenance Attestation（可用 `gh attestation verify` 校验由本仓库 GitHub Actions 构建），未使用付费代码签名证书。

---

## 🖼️ 界面预览

### 🪟 Windows 11 原生桌面端（WinUI 3 + Mica 云母侧栏）

| 配音台（中/英/日离线试听 & WAV 导出） | 设置、局域网安全开关与自适应图标选择 |
| :---: | :---: |
| ![Windows 配音台界面](assets/screenshot-windows-studio.png) | ![Windows 设置与图标选择界面](assets/screenshot-windows-settings.jpg) |

### 🍎 macOS 原生桌面端（Apple HIG + 原生毛玻璃侧栏 · 浅色 / 深色自适应）

| 浅色模式 · 配音台（WAV / MP3 导出） | 浅色模式 · 设置与自适应图标选择 |
| :---: | :---: |
| ![macOS 浅色模式配音台](assets/screenshot-macos-studio-light.jpg) | ![macOS 浅色模式设置](assets/screenshot-macos-settings-light.jpg) |

| 深色模式 · 配音台（原生深色毛玻璃） | 深色模式 · 设置与开机自启 |
| :---: | :---: |
| ![macOS 深色模式配音台](assets/screenshot-macos-studio-dark.jpg) | ![macOS 深色模式设置](assets/screenshot-macos-settings-dark.jpg) |

### 🌐 通用 Web 控制面板（浏览器 / Linux 无头模式）

| Web 配音台 | Web 设置与图标选择 |
| :---: | :---: |
| ![Web 配音台界面](assets/screenshot-studio.png) | ![Web 设置与图标选择界面](assets/screenshot-settings.png) |

---

## 📖 怎么用（零命令行）

### 1. 下载对应平台成品

前往 [Releases](https://github.com/strange2000/koe-tts-panel/releases) 下载并解压到**任意目录**（Windows 支持任意盘符及中文路径）：

| 平台 | 文件名 | 大小 | 说明 |
|---|---|---:|---|
| 🪟 **Windows x64** | `koe-tts-panel-windows-x64.zip` | ~6.5 MB | 解压双击 `koe-tts-panel.exe` |
| 🍎 **macOS Intel (`x86_64`)** | `koe-tts-panel-macos-x64-intel.zip` | ~6.4 MB | 解压得 `KoeTTSPanel.app` |
| 🍎 **macOS Apple Silicon (`arm64`)** | `koe-tts-panel-macos-arm64.zip` | ~6.2 MB | 解压得 `KoeTTSPanel.app` |
| 🐧 **Linux x64（桌面 & 服务器通用）** | `koe-tts-panel-linux-x64-headless.tar.gz` | ~6.2 MB | 零 GTK 依赖；X11/Wayland 自动弹浏览器，附带 `.desktop` 图标注册脚本 |

### 2. 首次启动放行（无需任何付费证书）

* **Windows**：双击 `koe-tts-panel.exe`，首次若弹出 SmartScreen 提示，点「更多信息 → 仍要运行」即可。
* **macOS**：因未购买付费开发者证书，下载解压后在终端去掉一次浏览器隔离标记即可双击打开：
  ```bash
  xattr -dr com.apple.quarantine KoeTTSPanel.app
  ```
* **Linux 桌面（GNOME / KDE / XFCE）**：解压后可直接运行 `./koe-tts-panel`（X11/Wayland 会自动打开浏览器面板）；想把应用图标放进桌面程序菜单，只需运行一次免 root 脚本：
  ```bash
  ./install-desktop.sh
  ```

### 3. 一键下载模型并试听

1. 启动后主窗口会自动打开（同时在任务栏右侧 / 顶部菜单栏驻留图标）；
2. 切到 **「模型管理」**，按需选择 Hugging Face 官方或 **国内镜像 (`hf-mirror.com`)**，点击 **「一键下载全部」**（全套中/英/日约 **19 MB**，内置 SHA-256 校验）；
3. 切回 **「配音台」**，选音色、调语速，点击 **「合成并试听」** 或 **「导出 WAV」**，以后彻底断网也能用！

---

## 🔌 接入主流客户端

服务默认监听 `http://127.0.0.1:18765`（端口可在面板「设置」页修改）：

| 客户端 | 协议 | 怎么填 |
|---|---|---|
| 🤖 **[DSH](https://www.deepseek.com/harness/) ([`dsh-mimo-speak`](https://github.com/F-YXL/dsh-mimo-speak))** | MiMo（流式 SSE PCM + `Esc` 秒断） | 「设置 → MiMo 朗读」→ **接口地址** 改为 `http://127.0.0.1:18765/v1`（原 Key 不动，点「恢复默认」随时切回官方云端） |
| 🪟 **[Pot](https://pot-app.com/) ([`pot-mimo-tts`](https://github.com/strange2000/pot-mimo-tts) v0.1.2+)** | MiMo（内置「服务源」下拉一键切云端/本地） | 将 **「服务源」** 切为 **本地离线兼容服务**（默认 `127.0.0.1:18765`，保留原 Key，随时一键切回云端） |
| 🍎 **[Bob](https://bobtranslate.com) ([`bob-mimo-tts`](https://github.com/strange2000/bob-mimo-tts) v0.1.6+)** | MiMo（内置「服务源」一键切云端/本地 + 自动透传 `X-Koe-Lang` 语种） | 将 **「服务源」** 切为 **本地离线兼容服务**（查单个法/西/葡/韩单词也能精准路由对应语种） |
| 💬 **Cherry Studio / SillyTavern / Open WebUI / LobeChat / Home Assistant** | OpenAI TTS | 选 OpenAI TTS → Base URL 填 `http://127.0.0.1:18765/v1`，Model 填 `tts-1` 或 `koe-auto`，Key 填 `local` |

---

## 🗺️ 架构与生态地图

<p align="center">
  <img src="assets/architecture.svg" alt="Koe TTS Panel 架构图" width="100%">
</p>

### 便携目录结构（支持 Windows + macOS 双系统共享盘）

```text
任意目录（如 D:\Tools\koe-tts\ 或双系统 exFAT 共享盘）/
├── koe-tts-panel.exe       ← Windows 主程序（升级直接覆盖此文件）
├── KoeTTSPanel.app         ← macOS 主程序（升级直接覆盖此目录）
├── config.toml             ← 端口、启动行为与外部音色映射（网页实时可改）
├── dicts/                  ← 三语自定义发音词典（zh_user_dict.tsv / en_user_dict.tsv / ja_words.tsv）
├── models/
│   ├── mili/               ← mili-tts 底座 + 自动扫描的 *.film.gguf（126 KB/音色）+ mili-yomi-zh
│   ├── chibi/              ← chibi-tts 日语模型 + chibi-yomi + words.tsv（懒加载）
│   ├── piper/              ← 可选 Piper FP32 VITS 多语种模型（韩/法/西/葡，11 个精选 MIT 音色）
│   └── runtime/            ← 按需动态下载的 ONNX Runtime（删除最后一个 Piper 音色时自动清理）
└── koe-tts-panel.log       ← 运行日志
```

---

## 💻 命令行模式（CLI）

除了双击图形化使用，也完整支持脚本与自动化调用（Windows 下传参数时自动附着当前终端输出）：

```bash
# 查看便携目录路径与模型就绪状态
koe-tts-panel status

# 命令行下载并校验模型（可指定 all / mili / chibi 与国内镜像）
koe-tts-panel download all --mirror https://hf-mirror.com

# 一行命令直接把文字合成为 24 kHz WAV 或纯 Rust 编码的 MP3
koe-tts-panel speak "你好，欢迎使用 Koe TTS Panel！" -o hello.wav
koe-tts-panel speak "你好，这是纯 Rust 编码的 MP3！" -o hello.mp3
koe-tts-panel speak "こんにちは、ローカル音声合成のテストです。" --voice mio -o ja.mp3

# 作为本地离线 MCP Server 接入 Claude Desktop / Cursor / Windsurf / Antigravity
koe-tts-panel mcp

# 指定自定义数据目录并以后台无头模式运行
koe-tts-panel --data-dir "D:\MyTTSData" serve --headless --port 18765
```

> **MCP 配置示例**（Claude Desktop / Cursor / Windsurf / Antigravity）：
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
> 暴露 `list_voices` 与 `synthesize_speech`（支持 `wav`/`mp3`、保存路径、本机直接朗读 `play: true` 及可选 Base64 返回）。

---

## 🎛️ 接口速查

| 端点 | 方法 | 说明 |
|---|---|---|
| `/` | `GET` | 内置控制面板（支持 `?ui=macos` / `?ui=winui` / 默认通用 Web） |
| `/v1/audio/speech` | `POST` | OpenAI TTS 兼容接口（支持 `wav` / `mp3` / `opus` / `pcm`、`speed`、`X-Koe-Lang` / `language` 语种提示） |
| `/v1/chat/completions` | `POST` | MiMo TTS 兼容接口（非流式 Base64 WAV/MP3/Opus + `stream: true` 逐句 SSE 24 kHz PCM + `X-Koe-Lang` 语种提示） |
| `/v1/models` | `GET` | 标准模型列表 |
| `/v1/voices` | `GET` | 已加载音色列表与别名映射 |
| `/health` | `GET` | 服务状态、数据目录、引擎加载与模型下载进度 |

---

## 🧭 排障

### 🩺 症状：精简版 Windows 上双击没弹出独立窗口，而是打开了浏览器
* 🔍 **判据**：系统未安装 Edge WebView2 Runtime（常见于深度精简版 Win10 / LTSC）。
* 🛠️ **最小修法**：这是**内置自动降级保护**，浏览器里看到的界面和功能完全一致，可以直接正常用；若想要独立窗口，安装微软官方 Evergreen WebView2 Runtime 即可。

### 🩺 症状：点击「一键下载全部」很慢或超时
* 🔍 **判据**：当前网络直连 `huggingface.co` 不畅。
* 🛠️ **最小修法**：在「模型管理」页面把下载源切为 **国内镜像 (`hf-mirror.com`)** 再点下载；已下完并通过 SHA-256 校验的文件会自动跳过，不会重复下载。

### 🩺 症状：DSH (`dsh-mimo-speak`) 报未配置 API Key 或不支持语音克隆
* 🔍 **判据**：`dsh-mimo-speak` 发请求前要求凭证库中 Key 非空；且本地离线引擎不支持 MiMo 云端参考音频克隆（`data:audio/...`）。
* 🛠️ **最小修法**：在 DSH 插件卡片填任意占位 Key（如 `local`），清空语音克隆参考文件路径即可；需要云端克隆时在 DSH 点「接口地址 → 重置」切回官方。

### 🩺 症状：Pot 本地朗读报 HTTP 502（开着 Clash / FlClash 时）
* 🔍 **判据**：Pot 底层 HTTP 客户端不认 Windows「跳过代理」里的 `127.*`，把本机请求交给了代理。
* 🛠️ **最小修法**：使用 Koe TTS Panel **v0.1.15+** 搭配 [pot-mimo-tts](https://github.com/strange2000/pot-mimo-tts) **v0.1.4+**：插件改走 WebView 原生直连（浏览器内核对本机地址永不走代理），服务端仅对 Pot 等 Tauri 应用的固定来源（`tauri://localhost` / `https://tauri.localhost`）放行 `/v1/*` 与 `/health`，管理接口 `/api/*` 仍强制令牌校验。代理开关、规则、节点随意切换都无需任何设置。

### 🩺 症状：macOS 提示「无法打开，因为无法验证开发者」
* 🔍 **判据**：浏览器从 GitHub Release 下载的未签名 `.app` 带有 `com.apple.quarantine` 属性。
* 🛠️ **最小修法**：在终端执行 `xattr -dr com.apple.quarantine KoeTTSPanel.app` 后再双击打开。

---

## ✅ 自查

* [x] GitHub Actions 四平台云端构建全绿（Windows x64 / macOS Intel / macOS ARM64 / Linux x64）
* [x] Windows 实机冒烟验证：单文件 11.12 MB（压缩包 6.50 MB），支持中文自定义路径便携生成 `config.toml` / `models/` / `dicts/`
* [x] 零签名私钥、零 Secrets，升级新版本直接覆盖主程序即可，模型与配置完整保留
* [x] 纯离线不外传文本，OpenAI + MiMo（含流式 SSE PCM 与断连取消）双协议就绪

---

## 🗺️ 路线图

> 完整开发计划、验收标准与项目工程规范见 [`ROADMAP.md`](ROADMAP.md) 与 [`AGENTS.md`](AGENTS.md)。

* [x] **v0.1.0–v0.1.16**：`mili-tts`（中英双语 + 126 KB 音色自动扫描 + 运行时词典）+ `chibi-tts`（日语懒加载 + 重音词典）、OpenAI & MiMo 双协议、WinUI 3 Mica / macOS HIG / Web 三套界面、托盘/菜单栏、四平台云端发版与安全边界加固
* [x] **v0.2.0–v0.2.7**：纯 Rust MP3 & Ogg Opus 编码导出、内置离线 MCP Server（`koe-tts-panel mcp`）、三端开机静默自启、macOS 浅/深色原生毛玻璃与动态 Dock 图标恢复、纯 Rust `.srt` 字幕批量配音（合并时间轴 / 逐句 ZIP）
* [x] **v0.3.3–v0.3.6**：可选 **Piper FP32 VITS 多语种引擎**（韩/法/西/葡共 11 个精选 MIT 音色，含单文件双说话人 `UPMC` / `Sharvard`，纯 Rust MIT `piper-plus-g2p` 零 GPL + 按需动态加载 ONNX Runtime + 卸载自动清理）、按语种分组的模型管理与音色选择器、动态语种示例按钮、`X-Koe-Lang` 语种透传 + 拉丁语系自动识别、以及「🌸 日式英语（Japanglish）」彩蛋开关
* [ ] **后续计划**：Windows 端 `pot-mimo-tts` 同步透传 `X-Koe-Lang`、双系统共享盘实测、用户自定义 Piper `.onnx` 热扫描与更多轻量高品质引擎评估

---

## 🤝 致谢与许可证

* 核心推理与前端能力基于 [kevinzhow/mili-tts](https://github.com/kevinzhow/mili-tts)、[kevinzhow/chibi_tts_flutter](https://github.com/kevinzhow/chibi_tts_flutter)、[simulacra-inc/chibi-tts](https://github.com/simulacra-inc/chibi-tts) 与 [simulacra-inc/chibi-runtime](https://github.com/simulacra-inc/chibi-runtime)，完整归属见 [NOTICE](NOTICE)。
* 本项目采用 **[Apache-2.0](LICENSE)** 许可证开源，欢迎 Issue 与 PR！

<div align="center"><sub>🌐 <a href="README.en.md">Read this in English →</a></sub></div>
