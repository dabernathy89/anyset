#!/usr/bin/env bash
# Capture headless Rune screenshots of Anyset screens into assets/screenshots/.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="$REPO_ROOT/assets/screenshots"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

export PATH="$HOME/.cargo/bin:$PATH"

mkdir -p "$OUT_DIR"

echo "Building anyset-app..."
(cd "$REPO_ROOT" && cargo build -p anyset-app)
BIN="$REPO_ROOT/target/debug/anyset-app"

capture() {
  local name="$1"
  local scene="$2"
  local script="${3:-}"
  local db="$TMP_DIR/${name}.sqlite"
  local out="$OUT_DIR/${name}.png"
  rm -f "$db"

  if [[ -n "$script" ]]; then
    ANYSET_DB_PATH="$db" "$BIN" --scene "$scene" --script "$script" --snap "$out" --settle --scale 2
  else
    ANYSET_DB_PATH="$db" "$BIN" --scene "$scene" --snap "$out" --settle --scale 2
  fi
}

cat > "$TMP_DIR/rest.json" <<'EOF'
[{"t": 0.1, "type": "tap", "key": "log_set_btn"}]
EOF

cat > "$TMP_DIR/swap.json" <<'EOF'
[{"t": 0.1, "type": "tap", "key": "swap_btn"}]
EOF

capture today today
capture workout workout
capture rest workout "$TMP_DIR/rest.json"
capture info today-info
capture equipment equipment
capture swap workout "$TMP_DIR/swap.json"

ls -lh "$OUT_DIR"/*.png
