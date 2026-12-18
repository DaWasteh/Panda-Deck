#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
INSTALL_BIN_DIR="${HOME}/.local/bin"
INSTALL_APP_DIR="${HOME}/.local/share/applications"
INSTALL_ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"
INSTALL_PNG_DIR="${HOME}/.local/share/icons/hicolor/128x128/apps"
SYSTEMD_USER_DIR="${HOME}/.config/systemd/user"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/panda-deck"

INSTALL_UDEV=0
ENABLE_SERVICE=0

for arg in "$@"; do
  case "$arg" in
    --install-udev) INSTALL_UDEV=1 ;;
    --enable-service) ENABLE_SERVICE=1 ;;
    --help|-h)
      echo "Usage: ./install-ubuntu.sh [--install-udev] [--enable-service]"
      exit 0
      ;;
  esac
done

export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/panda-deck-target}"

echo "[1/4] Building Panda Deck release binary..."
(cd "$ROOT_DIR" && cargo build --release -p panda-deck-app)
mkdir -p "$ROOT_DIR/dist/linux-x86_64"
cp "$CARGO_TARGET_DIR/release/panda-deck" "$ROOT_DIR/dist/linux-x86_64/panda-deck"
chmod +x "$ROOT_DIR/dist/linux-x86_64/panda-deck"

echo "[2/4] Installing binary, desktop entry, and icons to ~/.local ..."
mkdir -p "$INSTALL_BIN_DIR" "$INSTALL_APP_DIR" "$INSTALL_ICON_DIR" "$INSTALL_PNG_DIR" "$CONFIG_DIR/plugins"
cp "$ROOT_DIR/dist/linux-x86_64/panda-deck" "$INSTALL_BIN_DIR/panda-deck"
chmod +x "$INSTALL_BIN_DIR/panda-deck"

cp "$ROOT_DIR/packaging/icons/panda-deck.svg" "$INSTALL_ICON_DIR/panda-deck.svg"
if [[ -f "$ROOT_DIR/packaging/icons/panda-deck.png" ]]; then
  cp "$ROOT_DIR/packaging/icons/panda-deck.png" "$INSTALL_PNG_DIR/panda-deck.png"
fi
sed "s|%h|${HOME}|g" "$ROOT_DIR/packaging/desktop/panda-deck.desktop" > "$INSTALL_APP_DIR/panda-deck.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$INSTALL_APP_DIR" || true
fi

echo "[3/4] Installing systemd --user daemon unit..."
mkdir -p "$SYSTEMD_USER_DIR"
cp "$ROOT_DIR/packaging/systemd/panda-deck.service" "$SYSTEMD_USER_DIR/panda-deck.service"
if [[ "$ENABLE_SERVICE" -eq 1 ]]; then
  systemctl --user daemon-reload
  systemctl --user enable --now panda-deck.service
fi

echo "[4/4] udev hardware permissions:"
if [[ "$INSTALL_UDEV" -eq 1 ]]; then
  sudo cp "$ROOT_DIR/packaging/udev/60-panda-deck.rules" /etc/udev/rules.d/60-panda-deck.rules
  sudo udevadm control --reload-rules
  sudo udevadm trigger
  echo "  Installed /etc/udev/rules.d/60-panda-deck.rules"
else
  echo "  Run with --install-udev (or copy packaging/udev/60-panda-deck.rules to /etc/udev/rules.d/)"
  echo "  so /dev/hidraw* (VID 0x0FD9) and /dev/uinput work without root!"
fi

echo ""
echo "Optional X11 runtime note:"
if ! ldconfig -p 2>/dev/null | grep -q 'libxkbcommon-x11\.so'; then
  echo "  Wayland sessions work out of the box. For pure X11 sessions, install:"
  echo "  sudo apt-get install libxkbcommon-x11-0"
fi
echo ""
echo "Done! Launch with: $INSTALL_BIN_DIR/panda-deck"
echo "Or run hardware check: $INSTALL_BIN_DIR/panda-deck devices"
