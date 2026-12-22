#!/usr/bin/env bash
# Regenerate the checked-in desktop assets with librsvg2-bin and icoutils.
set -euo pipefail
cd "$(dirname "$0")/../apps/desktop/assets"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
for size in 16 20 24 32 40 48 64 96 128 256; do
    rsvg-convert -w "$size" -h "$size" -o "$tmp/$size.png" dumbagent.svg
done
icotool -c -o "$tmp/dumbagent.ico" "$tmp"/{16,20,24,32,40,48,64,96,128}.png -r "$tmp/256.png"
install -m644 "$tmp/128.png" dumbagent.png
install -m644 "$tmp/dumbagent.ico" dumbagent.ico
