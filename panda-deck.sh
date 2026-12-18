#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_PATH="$ROOT_DIR/dist/linux-x86_64/panda-deck"

export PATH="$HOME/.cargo/bin:$PATH"

if [[ ! -x "$BIN_PATH" ]] || [[ "${PANDA_DECK_REBUILD:-0}" == "1" ]]; then
  echo "[Panda Deck] Building release binary..."
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/panda-deck-target}"
  (cd "$ROOT_DIR" && cargo build --release -p panda-deck-app)
  mkdir -p "$(dirname "$BIN_PATH")"
  cp "$CARGO_TARGET_DIR/release/panda-deck" "$BIN_PATH"
  chmod +x "$BIN_PATH"
fi

exec "$BIN_PATH" "$@"
