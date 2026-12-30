#!/bin/bash
# Build Lee, chép vào Applications và mở lên.
set -euo pipefail
cd "$(dirname "$0")/.."

# Có chữ ký cố định thì macOS giữ quyền Trợ năng và Ghi màn hình giữa các lần build.
if [ -z "${APPLE_SIGNING_IDENTITY:-}" ]; then
  found=$(security find-identity -v -p codesigning | sed -nE 's/.*"((Apple Development|Developer ID Application)[^"]*)".*/\1/p' | head -1 || true)
  if [ -n "$found" ]; then export APPLE_SIGNING_IDENTITY="$found"; fi
fi
echo "Ký bằng: ${APPLE_SIGNING_IDENTITY:-(chữ ký tạm)}"

[ -d node_modules ] && [ node_modules -nt package-lock.json ] || npm install
npx tauri build --bundles app

app="target/release/bundle/macos/Lee.app"
osascript -e 'tell application id "vn.oi.assistant" to quit' 2>/dev/null || true
sleep 1
rm -rf "/Applications/Lee.app" "/Applications/Oi.app" # Oi là tên cũ
ditto "$app" "/Applications/Lee.app"

if [ -z "${APPLE_SIGNING_IDENTITY:-}" ]; then
  # Quyền cũ gắn với bản build cũ: công tắc vẫn bật nhưng không còn tác dụng.
  tccutil reset Accessibility vn.oi.assistant >/dev/null 2>&1 || true
  tccutil reset ScreenCapture vn.oi.assistant >/dev/null 2>&1 || true
  echo "Máy không có chứng chỉ Apple Development nên lần này phải cấp lại quyền trong Cài đặt của Lee."
fi
open "/Applications/Lee.app"
