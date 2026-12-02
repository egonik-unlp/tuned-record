#!/usr/bin/env bash
# Redraws the app icon from icon.html and writes every size the app and its package use, in assets/icon.
#
#   ./render.sh            the icon as chosen, in the sleeve's reds, oranges and yellows
#   ./render.sh tuned      or in greens, the app's in-tune colour
#
# Needs Google Chrome (or set CHROME to another Chromium-based browser) and ImageMagick.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
out="$(dirname "$here")"
chrome="${CHROME:-google-chrome}"
palette="${1:-sleeve}"
master="$out/tuned-record.png"

"$chrome" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
  --default-background-color=00000000 --window-size=1024,1024 --virtual-time-budget=10000 \
  --screenshot="$master" "file://$here/icon.html?size=1024&p=$palette" >/dev/null 2>&1
echo "drew $master"

for size in 32 48 64 128 256 512; do
  magick "$master" -filter Lanczos -resize "${size}x${size}" "$out/${size}.png"
done
magick "$master" -define icon:auto-resize=256,128,64,48,32,16 "$out/tuned-record.ico"
echo "updated the icon sizes in $out"
