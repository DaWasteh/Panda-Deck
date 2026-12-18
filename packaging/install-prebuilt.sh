#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_SRC="$ROOT_DIR/panda-deck"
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
      echo "Usage: ./install.sh [--install-udev] [--enable-service]"
      exit 0
      ;;
  esac
done

if [[ ! -x "$BIN_SRC" ]]; then
  echo "Error: prebuilt binary not found at $BIN_SRC" >&2
  exit 1
fi

echo "[1/3] Installing Panda Deck binary, desktop entry, and icons to ~/.local ..."
mkdir -p "$INSTALL_BIN_DIR" "$INSTALL_APP_DIR" "$INSTALL_ICON_DIR" "$INSTALL_PNG_DIR" "$CONFIG_DIR/plugins"
cp "$BIN_SRC" "$INSTALL_BIN_DIR/panda-deck"
chmod +x "$INSTALL_BIN_DIR/panda-deck"

cp "$ROOT_DIR/packaging/icons/panda-deck.svg" "$INSTALL_ICON_DIR/panda-deck.svg"
if [[ -f "$ROOT_DIR/packaging/icons/panda-deck.png" ]]; then
  cp "$ROOT_DIR/packaging/icons/panda-deck.png" "$INSTALL_PNG_DIR/panda-deck.png"
fi
sed "s|%h|${HOME}|g" "$ROOT_DIR/packaging/desktop/panda-deck.desktop" > "$INSTALL_APP_DIR/panda-deck.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$INSTALL_APP_DIR" || true
fi

echo "[2/3] Installing systemd --user daemon unit..."
mkdir -p "$SYSTEMD_USER_DIR"
cp "$ROOT_DIR/packaging/systemd/panda-deck.service" "$SYSTEMD_USER_DIR/panda-deck.service"
if [[ "$ENABLE_SERVICE" -eq 1 ]]; then
  systemctl --user daemon-reload
  systemctl --user enable --now panda-deck.service
fi

echo "[3/3] udev hardware permissions:"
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
echo "Done! Launch with: $INSTALL_BIN_DIR/panda-deck"
echo "Or run hardware check: $INSTALL_BIN_DIR/panda-deck devices"
