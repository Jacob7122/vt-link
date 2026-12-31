#!/bin/sh
# Lets the logged-in user open the controller and create virtual input devices.
# Usage: install-udev.sh [--uninstall]    Safe to run again. Asks for sudo itself.
set -eu
rule=70-vt-link.rules
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)/$rule
dst=/etc/udev/rules.d/$rule
if [ "$(id -u)" -eq 0 ]; then sudo=; else sudo=sudo; fi

case ${1-} in
    '') [ -r "$src" ] || { echo "Missing file: $src" >&2; exit 1; }
        $sudo install -D -m 644 -- "$src" "$dst"
        $sudo modprobe uinput || echo "Could not load the uinput module; it may be built into the kernel." >&2 ;;
    --uninstall) $sudo rm -f -- "$dst" ;;
    *) echo "Usage: $0 [--uninstall]" >&2; exit 2 ;;
esac

$sudo udevadm control --reload
$sudo udevadm trigger --action=change --subsystem-match=usb --attr-match=idVendor=0a7b --attr-match=idProduct=d000
$sudo udevadm trigger --action=change --subsystem-match=misc --sysname-match=uinput
$sudo udevadm settle --timeout=10 || true

if [ "${1-}" = --uninstall ]; then
    echo "Removed $dst. Permissions already given last until you unplug the controller and restart."
else
    echo "Installed $dst. If VT-LINK still has no access, unplug the controller and plug it back in."
fi
