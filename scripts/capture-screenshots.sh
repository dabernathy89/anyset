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

# Resume: start a workout and log a set, then reopen the app on the same database.
RESUME_DB="$TMP_DIR/resume.sqlite"
cat > "$TMP_DIR/discard.json" <<'EOF'
[{"t": 0.1, "type": "tap", "key": "today_discard_active_btn"}]
EOF
snap() { ANYSET_DB_PATH="$RESUME_DB" "$BIN" "$@" --settle --scale 2; }
snap --scene workout --script "$TMP_DIR/rest.json" --snap "$TMP_DIR/before-close.png"
snap --scene today --snap "$OUT_DIR/resume.png"
snap --scene today --script "$TMP_DIR/discard.json" --snap "$OUT_DIR/discard.png"

ls -lh "$OUT_DIR"/*.png
