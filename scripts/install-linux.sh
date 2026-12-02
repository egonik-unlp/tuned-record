#!/usr/bin/env bash
# Builds tuned-record and installs it for the current user, with its icon in the application menu.
#
#   scripts/install-linux.sh              build (release) and install into ~/.local
#   scripts/install-linux.sh --no-build   install what target/release already has
#   scripts/install-linux.sh --uninstall  remove it again (projects and settings stay)
#
# Puts the binary in ~/.local/bin, the menu entry in ~/.local/share/applications and the icon in
# ~/.local/share/icons/hicolor. No root needed.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin"
apps="$data/applications"
icons="$data/icons/hicolor"
sizes=(32 48 64 128 256 512)

refresh() {
  update-desktop-database "$apps" 2>/dev/null || true
  gtk-update-icon-cache -q -t "$icons" 2>/dev/null || true
}

case "${1:-}" in
  --uninstall)
    rm -f "$bin/tuned-record" "$apps/tuned-record.desktop"
    for s in "${sizes[@]}"; do rm -f "$icons/${s}x${s}/apps/tuned-record.png"; done
    refresh
    echo "removed tuned-record"
    exit 0
    ;;
  --no-build) ;;
  "") (cd "$root" && cargo build --release) ;;
  *) sed -n '2,9p' "$0"; exit 2 ;;
esac

install -Dm755 "$root/target/release/tuned-record" "$bin/tuned-record"
for s in "${sizes[@]}"; do
  install -Dm644 "$root/assets/icon/$s.png" "$icons/${s}x${s}/apps/tuned-record.png"
done
# The menu entry runs the installed binary by its full path, so it works even when ~/.local/bin
# is not on the PATH the desktop session started with.
mkdir -p "$apps"
sed "s|^Exec=tuned-record|Exec=$bin/tuned-record|" "$root/assets/tuned-record.desktop" \
  > "$apps/tuned-record.desktop"
chmod 644 "$apps/tuned-record.desktop"
refresh

echo "installed $("$bin/tuned-record" --version | tail -1)"
echo "tuned-record is in the application menu; scripts/install-linux.sh again after a pull updates it"
