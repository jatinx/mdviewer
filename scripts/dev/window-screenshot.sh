#!/bin/sh
# Dev helper (macOS): screenshot ONLY the mdview window (not the whole screen).
#   scripts/dev/window-screenshot.sh out.png
# Launch the app first, e.g. `./target/release/mdview samples/sample.md &` and wait ~3s.
# Needs Xcode Command Line Tools (swift). Captures the first on-screen window owned
# by a process named "mdview".
set -eu
OUT=${1:?usage: window-screenshot.sh out.png}
WID=$(swift - <<'SWIFT'
import CoreGraphics
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
for w in list where (w[kCGWindowOwnerName as String] as? String) == "mdview" {
    print(w[kCGWindowNumber as String]!); break
}
SWIFT
)
[ -n "$WID" ] || { echo "no mdview window found" >&2; exit 1; }
screencapture -x -o -l "$WID" "$OUT"
echo "$OUT"
