#!/usr/bin/env bash
# Build and launch the Tauri shell headlessly. A timeout exit (124) means the
# window stayed up; any other non-zero exit is a runtime failure.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$ROOT/target/debug/nocturne-desktop"
SECONDS_UP="${NOCTURNE_DESKTOP_SECONDS:-8}"
LOG="$(mktemp)"

if [ -z "${NOCTURNE_SKIP_BUILD:-}" ]; then
  cargo build -p nocturne-desktop || exit 2
fi
if [ ! -x "$BIN" ]; then
  echo "missing $BIN" >&2
  exit 2
fi
if ! command -v xvfb-run >/dev/null; then
  echo "xvfb-run is required for the headless runtime check" >&2
  exit 2
fi

rc=0
timeout "$SECONDS_UP" xvfb-run -a env \
  WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1 \
  "$BIN" >"$LOG" 2>&1 || rc=$?

if [ "$rc" -eq 124 ]; then
  echo "PASS Tauri window stayed up for ${SECONDS_UP}s"
  rm -f "$LOG"
  exit 0
fi

echo "FAIL Tauri exited with $rc" >&2
tail -30 "$LOG" >&2
rm -f "$LOG"
exit 1
