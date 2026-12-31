#!/bin/sh
# Installs VT-LINK for the current user, without root.
# Usage: install.sh [path/to/vt-link]
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$here/../.." && pwd)
[ "$(id -u)" -ne 0 ] || { echo "Run this as your normal user, not as root." >&2; exit 1; }

bin=${1-}
if [ -z "$bin" ]; then
    for f in "$root/vt-link" "${CARGO_TARGET_DIR:-$root/target}/release/vt-link"; do
        if [ -f "$f" ]; then bin=$f; break; fi
    done
fi
[ -n "$bin" ] && [ -f "$bin" ] || { echo "vt-link binary not found. Build it with 'cargo build --release' or pass its path." >&2; exit 1; }

data=${XDG_DATA_HOME:-$HOME/.local/share}
exe=$HOME/.local/bin/vt-link
install -D -m 755 -- "$bin" "$exe"

icon=input-gaming
if [ -f "$here/../icon.png" ]; then
    icon=$data/vt-link/icon.png
    install -D -m 644 -- "$here/../icon.png" "$icon"
fi

# Absolute paths: ~/.local/bin is not in every desktop session's PATH.
mkdir -p -- "$data/applications"
while IFS= read -r line; do
    case $line in
        Exec=*) printf 'Exec="%s"\n' "$exe" ;;
        Icon=*) printf 'Icon=%s\n' "$icon" ;;
        *) printf '%s\n' "$line" ;;
    esac
done < "$here/vt-link.desktop" > "$data/applications/vt-link.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database -q "$data/applications" || true; fi

echo "Installed $exe and a VT-LINK menu entry."
[ -e /etc/udev/rules.d/70-vt-link.rules ] || echo "Next, once per machine: $here/install-udev.sh (gives access to the controller, asks for sudo)."
