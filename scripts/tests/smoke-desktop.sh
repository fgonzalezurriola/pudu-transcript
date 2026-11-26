#!/usr/bin/env bash
# Open the desktop app on macOS, check that it keeps running, and save a
# screenshot of the screen.
set -euo pipefail

binary="$1"
screenshot="$2"
seconds="${3:-15}"
log="$(mktemp)"

"$binary" >"$log" 2>&1 &
app=$!
sleep "$seconds"
if ! kill -0 "$app" 2>/dev/null; then
  status=0
  wait "$app" || status=$?
  cat "$log" >&2
  echo "The app exited with status $status before showing its window." >&2
  exit 1
fi
screencapture -x "$screenshot"
kill "$app"
wait "$app" 2>/dev/null || true
cat "$log"
