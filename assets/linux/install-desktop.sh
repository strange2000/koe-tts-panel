#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
BIN_PATH="${SCRIPT_DIR}/koe-tts-panel"
ICON_SRC="${SCRIPT_DIR}/koe-tts-panel.png"

if [[ ! -x "${BIN_PATH}" ]]; then
  echo "Error: ${BIN_PATH} not found or not executable." >&2
  exit 1
fi

APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICON_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps"
mkdir -p "${APP_DIR}" "${ICON_DIR}"

if [[ -f "${ICON_SRC}" ]]; then
  cp "${ICON_SRC}" "${ICON_DIR}/koe-tts-panel.png"
fi

cat > "${APP_DIR}/koe-tts-panel.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Koe TTS Panel
GenericName=Offline Multilingual TTS Panel
GenericName[zh_CN]=离线多语种语音面板
Comment=Portable offline ZH/EN/JA TTS studio and local OpenAI/MiMo API server
Comment[zh_CN]=纯本地离线中英日语音配音台与 OpenAI/MiMo 本地 TTS 服务
Exec="${BIN_PATH}" serve --open-browser
Icon=koe-tts-panel
Terminal=false
Categories=AudioVideo;Audio;Utility;
StartupNotify=false
EOF

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed desktop launcher: ${APP_DIR}/koe-tts-panel.desktop"
echo "You can now launch Koe TTS Panel from your desktop application menu."
