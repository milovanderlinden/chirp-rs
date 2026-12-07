#!/usr/bin/env bash
# Enforces the layering described in ARCHITECTURE.md:
#  1. chirp-core, chirp-drivers and chirp-session never pull in a UI toolkit.
#  2. Frontends depend on chirp-session only, never directly on core/drivers.
set -euo pipefail
cd "$(dirname "$0")/.."

forbidden='^(libcosmic|cosmic-[a-z-]+|iced(_[a-z_]+)?|winit|wgpu|gtk[0-9]?|gtk4|gdk[0-9a-z-]*|qt[a-z_-]*|egui|eframe|slint|tauri|fltk|ratatui|crossterm) '
status=0

for crate in chirp-core chirp-drivers chirp-session; do
    if hits=$(cargo tree -p "$crate" -e normal --prefix none --no-dedupe 2>/dev/null | grep -E "$forbidden" | sort -u); then
        echo "FAIL: $crate depends on UI crates:"; echo "$hits" | sed 's/^/    /'
        status=1
    else
        echo "ok:   $crate has no UI toolkit dependencies"
    fi
done

for frontend in chirp-cli chirp-cosmic; do
    direct=$(cargo tree -p "$frontend" -e normal --depth 1 --prefix none | tail -n +2 | awk '{print $1}')
    if echo "$direct" | grep -qE '^chirp-(core|drivers)$'; then
        echo "FAIL: $frontend uses chirp-core/chirp-drivers directly; go through chirp-session"
        status=1
    else
        echo "ok:   $frontend only uses chirp-session"
    fi
done
exit $status
