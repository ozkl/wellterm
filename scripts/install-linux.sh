#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
bin_dir="$HOME/.local/bin"
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
target_dir="${CARGO_TARGET_DIR:-target}"

cargo build --locked --release --bin wellterm --target-dir "$target_dir"
install -Dm755 "$target_dir/release/wellterm" "$bin_dir/wellterm"

icons="$data_dir/icons/hicolor"
install -Dm644 assets/icon/wellterm.svg "$icons/scalable/apps/wellterm.svg"
for png in assets/icon/png/wellterm-*.png; do
    size=${png##*-}
    size=${size%.png}
    install -Dm644 "$png" "$icons/${size}x${size}/apps/wellterm.png"
done

# Desktop entries decode string escapes before parsing the quoted Exec argument.
exec_path=$(printf '%s' "$bin_dir/wellterm" | sed 's/[\`"$\\]/\\&/g; s/\\/\\\\/g; s/%/%%/g')
mkdir -p "$data_dir/applications"
cat > "$data_dir/applications/wellterm.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Wellterm
Exec="$exec_path"
Icon=wellterm
Terminal=false
Categories=System;TerminalEmulator;
StartupWMClass=wellterm
DESKTOP

if command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -q -t "$icons" || true
fi
printf 'Installed %s and the Wellterm application launcher.\n' "$bin_dir/wellterm"
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) echo 'To run wellterm from a shell, add ~/.local/bin to your PATH.' ;;
esac
