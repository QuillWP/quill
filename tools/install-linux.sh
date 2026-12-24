#!/bin/sh
# Add Quill to this user's application menu and give it its icon.
# Run it from the unpacked folder. It writes only under ~/.local/share, and
# the menu entry points at the program where it is now, so put the folder
# where you want it first. A Linux program cannot hold its own icon, and a
# desktop finds the one for a window through this entry.
set -eu

here=$(cd "$(dirname "$0")" && pwd)

# In an unpacked package everything sits beside this script: the quill
# program, or the AppImage. In a source checkout the files are in tools/ and
# assets/, and the program is target/release/quill. Or name the program:
# install-linux.sh /path/to/quill
# The debug build (quill-debug) is a separate program and is not installed
# as Quill.
first() { for f in "$@"; do [ -f "$f" ] && { echo "$f"; return 0; }; done; return 1; }
[ -z "${1:-}" ] || [ -f "$1" ] || { echo "install-linux.sh: $1 does not exist" >&2; exit 1; }
program=$(first "${1:-}" "$here/quill" "$here"/Quill-*.AppImage "$here/../target/release/quill") ||
    { echo "install-linux.sh: cannot find the quill program (name it as an argument)" >&2; exit 1; }
program=$(cd "$(dirname "$program")" && pwd)/$(basename "$program")
icon=$(first "$here/quill.png" "$here/../assets/quill.png") ||
    { echo "install-linux.sh: cannot find quill.png" >&2; exit 1; }
entry=$(first "$here/quill.desktop") ||
    { echo "install-linux.sh: cannot find quill.desktop" >&2; exit 1; }

# An AppImage saved by a browser is not marked as a program.
[ -x "$program" ] || chmod +x "$program"

data="${XDG_DATA_HOME:-$HOME/.local/share}"
icons="$data/icons/hicolor/512x512/apps"
apps="$data/applications"
mkdir -p "$icons" "$apps"
cp "$icon" "$icons/quill.png"

# Exec needs the full path; the packaged file just says "quill". It is quoted
# for folders with spaces. A backslash goes before the characters that are
# special inside the quotes, the file format wants each backslash twice, and
# a plain percent sign is written as two.
quoted=$(printf '%s' "$program" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')
{ grep -v '^Exec=' "$entry"; printf 'Exec="%s" %%f\n' "$quoted"; } > "$apps/quill.desktop"
chmod 644 "$apps/quill.desktop"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$data/icons/hicolor" || true
echo "Quill is in your application menu. Log out and in if the icon does not appear."
echo "It starts $program"
echo "If you move that file, run this again."
