#!/usr/bin/env bash
set -euo pipefail

APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICON_PATH="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps/koe-tts-panel.png"

rm -f "${APP_DIR}/koe-tts-panel.desktop" "${ICON_PATH}"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true
fi

echo "Removed Koe TTS Panel desktop launcher and icon."
