#!/usr/bin/env bash
# Window smoke test of a packaged reader on its own X server.
# Usage: scripts/smoke-linux.sh <package dir> <print_proto> <output dir>
# Needs: xvfb openbox xdotool x11-utils imagemagick
set -euo pipefail
pkg=$(realpath "$1") gen=$(realpath "$2") out=$(realpath -m "$3")
export LC_ALL=C.UTF-8
export CUPS_SERVER=127.0.0.1:1 # no print system can be reached
title='Računi 12.2026'
mkdir -p "$out"
: >"$out/results.txt"
work=$(mktemp -d)
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; rm -rf "$work"' EXIT
cd "$work"

failed=0
log() { echo "$*" | tee -a "$out/results.txt"; }
fail() { log "FAIL $*"; failed=1; }
check() { # <name> <got> <wanted>
  if [ "$2" = "$3" ]; then log "ok   $1"; else fail "$1: got '$2', wanted '$3'"; fi
}
code() { local status=0; timeout 30 "$@" >/dev/null 2>&1 || status=$?; echo "$status"; }

Xvfb -displayfd 3 -screen 0 1280x1024x24 -nolisten tcp 3>display 2>"$out/xvfb.log" &
pids+=($!)
for _ in $(seq 50); do [ -s display ] && break; sleep 0.2; done
export DISPLAY=:$(<display)
openbox >"$out/openbox.log" 2>&1 &
pids+=($!)
sleep 1

"$pkg/reader" --version >version
check "--version prints 0.1.0" "$(od -c version)" "$(printf '0.1.0\n' | od -c)"
PAPIR_PDFIUM_DIR=$pkg "$gen" generate 300 "$work/300.pdf"
echo nothing >not.pdf
check "no arguments" "$(code "$pkg/reader")" 2
check "wrong argument" "$(code "$pkg/reader" --lang de 300.pdf)" 2
check "missing file" "$(code "$pkg/reader" missing.pdf)" 3
check "not a PDF" "$(code "$pkg/reader" not.pdf)" 3
# PDFium is taken only from beside the program, not from the current folder.
mkdir alone
cp "$pkg/reader" alone/
cp "$pkg/libpdfium.so" .
check "no PDFium beside the program" "$(code alone/reader 300.pdf)" 4
rm libpdfium.so

shot() { import -window root "$1" && identify -format '%#' "$1"; }
# A late drawing of the previous key must not count as the reaction to the next.
still() { # <file>: waits until the screen stops changing, prints its hash
  local last now
  last=$(shot "$1")
  for _ in $(seq 30); do
    sleep 0.4
    now=$(shot "$1")
    [ "$now" = "$last" ] && break
    last=$now
  done
  echo "$now"
}
press() { # <key> <screenshot name>: the window must react; hash in $picture
  local before now
  before=$(still now.png)
  xdotool key "$1"
  for _ in $(seq 20); do
    sleep 0.2
    now=$(shot "$out/$2.png")
    [ "$now" != "$before" ] && break
  done
  now=$(still "$out/$2.png")
  picture=$now
  if [ "$now" != "$before" ]; then log "ok   $2: reacts to $1"; else fail "$2: no reaction to $1"; fi
}

inside() { # <window> <name>: frame and all within the work area
  local ax ay aw ah l r t b x y w h info
  IFS=', ' read -r ax ay aw ah _ <<<"$(xprop -root _NET_WORKAREA | sed 's/.*= //')"
  IFS=', ' read -r l r t b <<<"$(xprop -id "$1" _NET_FRAME_EXTENTS | sed 's/.*= //')"
  info=$(xwininfo -id "$1")
  x=$(awk '/Absolute upper-left X/ { print $NF }' <<<"$info")
  y=$(awk '/Absolute upper-left Y/ { print $NF }' <<<"$info")
  w=$(awk '/Width:/ { print $NF }' <<<"$info")
  h=$(awk '/Height:/ { print $NF }' <<<"$info")
  if ((x - l >= ax && y - t >= ay && x + w + r <= ax + aw && y + h + b <= ay + ah)); then
    log "ok   $2: inside the work area"
  else
    fail "$2: window $((x - l)),$((y - t)) $((w + l + r))x$((h + t + b)) outside $ax,$ay ${aw}x$ah"
  fi
}

variant() { # <lang> <theme>
  local v=$1-$2 app id='' start status=0
  cp 300.pdf doc.pdf
  xdotool mousemove 0 0
  start=$(date +%s%N)
  "$pkg/reader" --title "$title" --lang "$1" --theme "$2" doc.pdf >"$out/$v.log" 2>&1 &
  app=$!
  pids+=("$app")
  for _ in $(seq 300); do
    id=$(xdotool search --onlyvisible --pid "$app" 2>/dev/null | head -1) || true
    [ -n "$id" ] && break
    kill -0 "$app" 2>/dev/null || break
    sleep 0.1
  done
  if [ -z "$id" ]; then
    fail "$v: no window: $(cat "$out/$v.log")"
    return
  fi
  log "     $v: window after $((($(date +%s%N) - start) / 1000000)) ms"
  sleep 2
  check "$v: title" "$(xdotool getwindowname "$id")" "$title"
  check "$v: foreground" "$(xdotool getactivewindow)" "$id"
  shot "$out/$v-1-open.png" >/dev/null
  inside "$id" "$v"
  rm doc.pdf
  press Next "$v-2-pgdn"
  press End "$v-3-end"
  press plus "$v-4-zoom"
  page=$picture
  press F1 "$v-5-help"
  press Escape "$v-6-help-closed"
  check "$v: Esc closes the key list" "$picture" "$page"
  press F10 "$v-7-print"
  # Only Esc while the print dialog is open: Enter would print.
  press Escape "$v-8-print-closed"
  check "$v: Esc closes the print dialog" "$picture" "$page"
  if ! kill -0 "$app" 2>/dev/null; then
    fail "$v: the program ended early"
  else
    log "     $v: peak memory $(awk '/VmHWM/ { print int($2 / 1024) }' "/proc/$app/status") MiB"
    xdotool key Escape
    for _ in $(seq 100); do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
    if kill -0 "$app" 2>/dev/null; then
      fail "$v: Esc did not close the window"
      kill "$app"
    fi
  fi
  wait "$app" || status=$?
  check "$v: exit code" "$status" 0
}

variant bs light
variant en dark
variant bs dark
variant en light

[ "$failed" = 0 ] && log "ALL PASSED" || log "SOME CHECKS FAILED"
exit "$failed"
