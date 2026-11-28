#!/bin/sh
# Installs Snapbun for the current user (no root needed).
# Run from the project folder:  sh installer/linux/install.sh
# Builds with cargo if there's no release binary yet.
set -eu

BIN=snapbun
NAME=Snapbun
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

if [ ! -x "target/release/$BIN" ]; then
    echo "Building release binary..."
    cargo build --release
fi

bindir="${XDG_BIN_HOME:-$HOME/.local/bin}"
datadir="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bindir" "$datadir/applications" "$datadir/icons/hicolor/256x256/apps"

install -m 755 "target/release/$BIN" "$bindir/$BIN"
install -m 644 assets/icon.png "$datadir/icons/hicolor/256x256/apps/$BIN.png"

cat > "$datadir/applications/$BIN.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$NAME
Comment=Quick screenshots, scribbles and colour picks
Exec=$bindir/$BIN capture
Icon=$BIN
Terminal=false
Categories=Utility;Graphics;
Actions=Pick;

[Desktop Action Pick]
Name=Pick a colour
Exec=$bindir/$BIN pick
EOF

echo "Installed $bindir/$BIN"
case ":$PATH:" in
    *":$bindir:"*) ;;
    *) echo "Note: $bindir isn't on your PATH yet." ;;
esac

if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    command -v grim >/dev/null 2>&1 || echo "Wayland needs grim for screen capture: install it with your package manager."
    command -v wl-copy >/dev/null 2>&1 || echo "Tip: wl-clipboard (wl-copy) is a good clipboard fallback."
    cat <<EOF

Wayland has no global hotkeys for apps, so bind keys in your compositor.
For Hyprland, add to ~/.config/hypr/hyprland.conf:

    bind = , Print, exec, $BIN capture
    bind = SHIFT, Print, exec, $BIN quick
    bind = CTRL, Print, exec, $BIN full
    bind = ALT SHIFT, C, exec, $BIN pick
    bind = ALT SHIFT, G, exec, $BIN record gif
    bind = ALT SHIFT, R, exec, $BIN record video

EOF
else
    echo
    echo "On X11, run '$BIN' once (or '$BIN autostart on') and it listens for Print Screen."
fi
