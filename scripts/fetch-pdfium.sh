#!/usr/bin/env bash
# Downloads the pinned PDFium build into ./pdfium/<platform>/.
# Usage: scripts/fetch-pdfium.sh [linux-x64|win-x64]
set -euo pipefail

release=chromium/8179
case "${1:-$(uname -s)}" in
  linux-x64 | Linux) platform=linux-x64 sha=b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b ;;
  win-x64 | MINGW* | MSYS* | CYGWIN*) platform=win-x64 sha=836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6 ;;
  *) echo "unsupported platform" >&2; exit 1 ;;
esac

cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --retry 3 -o "$tmp/pdfium.tgz" \
  "https://github.com/bblanchon/pdfium-binaries/releases/download/$release/pdfium-$platform.tgz"
echo "$sha  $tmp/pdfium.tgz" | sha256sum -c - >/dev/null
rm -rf "pdfium/$platform"
mkdir -p "pdfium/$platform"
tar -xzf "$tmp/pdfium.tgz" -C "pdfium/$platform"
echo "PDFium $release in pdfium/$platform"
