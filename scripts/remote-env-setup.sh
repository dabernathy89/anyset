#!/usr/bin/env bash
# Idempotent environment bootstrap for Antigravity Remote Agents (and fresh Linux dev VMs).
# Referenced by .agents/environment.json.
#
# Sets up everything needed for fast Rust workspace tests, headless Rune UI screenshots,
# Cloudflare Worker tests/typecheck, and optional RepDB catalog seeding.
#
# Optional environment variables:
#   ANYSET_SKIP_REPDB=1         Skip fetching the optional RepDB 708-exercise seed dataset.
#   ANYSET_REMOTE_WASM=1        Also install wasm32-unknown-unknown + matching wasm-bindgen-cli.
#   ANYSET_INSTALL_RUNE_CLI=1   Also build/install the pinned rune-cli revision from Cargo.toml.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

log() {
  printf '[remote-env-setup] %s\n' "$*"
}

warn() {
  printf '[remote-env-setup] warning: %s\n' "$*" >&2
}

# Compare the numeric components of rustc and Node release versions.
version_at_least() {
  local major minor patch
  [[ "$1" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+) ]] || return 1
  major="${BASH_REMATCH[1]}"
  minor="${BASH_REMATCH[2]}"
  patch="${BASH_REMATCH[3]}"
  (( major > $2 || (major == $2 && (minor > $3 || (minor == $3 && patch >= $4))) ))
}

# 1. The pinned Rune workspace requires Rust 1.99.
cd "$REPO_ROOT"
if ! command -v cargo >/dev/null 2>&1; then
  log "Installing Rust stable toolchain via rustup..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain stable
  export PATH="$HOME/.cargo/bin:$PATH"
fi

rust_version() {
  rustc --version 2>/dev/null | awk '{print $2}' || true
}

if ! version_at_least "$(rust_version)" 1 99 0; then
  if command -v rustup >/dev/null 2>&1; then
    log "Updating stable for Rune (requires Rust >= 1.99)..."
    rustup update stable
  fi
  if ! version_at_least "$(rust_version)" 1 99 0; then
    warn "Rune requires Rust >= 1.99. Install or select a compatible compiler and check PATH and rustup overrides."
    exit 1
  fi
fi

if command -v rustup >/dev/null 2>&1; then
  INSTALLED_COMPONENTS="$(rustup component list --installed)"
  for component in rustfmt clippy; do
    if ! grep -Eq "^${component}(-|$)" <<<"$INSTALLED_COMPONENTS"; then
      log "Adding rustup component: ${component}"
      rustup component add "$component"
    fi
  done
fi

# 2. Optional WebAssembly / PWA tooling (auto-enabled when scripts/web-build.sh is present)
WANT_WASM="${ANYSET_REMOTE_WASM:-0}"
if [[ -f "$REPO_ROOT/scripts/web-build.sh" ]]; then
  WANT_WASM="1"
fi

if [[ "$WANT_WASM" == "1" ]]; then
  if command -v rustup >/dev/null 2>&1; then
    if ! rustup target list --installed | grep -qx "wasm32-unknown-unknown"; then
      log "Adding wasm32-unknown-unknown Rust target..."
      rustup target add wasm32-unknown-unknown
    fi
  fi

  WASM_BINDGEN_VER="$(awk '
    /^name = "wasm-bindgen"$/ { found=1; next }
    found && /^version = "/ { gsub(/^version = "|"/, ""); print; exit }
    /^$/ { found=0 }
  ' "$REPO_ROOT/Cargo.lock")"

  if [[ -n "$WASM_BINDGEN_VER" ]]; then
    CURRENT_WBG="$(wasm-bindgen --version 2>/dev/null | awk '{print $2}' || true)"
    if [[ "$CURRENT_WBG" != "$WASM_BINDGEN_VER" ]]; then
      log "Installing wasm-bindgen-cli v${WASM_BINDGEN_VER}..."
      cargo install --locked --version "$WASM_BINDGEN_VER" wasm-bindgen-cli
    fi
  fi
fi

# 3. Optional pinned rune-cli (off by default to keep cloud cold starts fast)
if [[ "${ANYSET_INSTALL_RUNE_CLI:-0}" == "1" ]]; then
  RUNE_REV="$(sed -n 's/^rune = {[^}]*rev = "\([0-9a-f]\{7,40\}\)".*/\1/p' "$REPO_ROOT/crates/app/Cargo.toml" | head -n 1)"
  if [[ -n "$RUNE_REV" ]]; then
    RUNE_ROOT="$HOME/.local/rune-cli/$RUNE_REV"
    if [[ ! -x "$RUNE_ROOT/bin/rune" ]]; then
      log "Installing pinned rune-cli (${RUNE_REV})..."
      cargo install \
        --git https://github.com/anomalyco/rune \
        --rev "$RUNE_REV" \
        --locked \
        --root "$RUNE_ROOT" \
        rune-cli
    fi
    mkdir -p "$HOME/.local/bin"
    ln -sf "$RUNE_ROOT/bin/rune" "$HOME/.local/bin/rune"
  fi
fi

# 4. Pre-fetch Cargo dependencies for the host target (plus wasm32 when enabled)
HOST_TRIPLE="$(rustc -vV | awk '/^host:/ {print $2}')"
log "Fetching Cargo workspace dependencies for ${HOST_TRIPLE}..."
(cd "$REPO_ROOT" && cargo fetch --locked --target "$HOST_TRIPLE")
if [[ "$WANT_WASM" == "1" ]]; then
  log "Fetching Cargo workspace dependencies for wasm32-unknown-unknown..."
  (cd "$REPO_ROOT" && cargo fetch --locked --target wasm32-unknown-unknown)
fi

# 5. Cloudflare Worker dependencies & generated Wrangler types
CF_DIR="$REPO_ROOT/cloudflare"
if [[ -f "$CF_DIR/package.json" ]]; then
  # Wrangler's minimum Node version is recorded in cloudflare/package-lock.json.
  NODE_VERSION="$(node --version 2>/dev/null || true)"
  if ! version_at_least "${NODE_VERSION#v}" 22 19 0; then
    warn "Wrangler requires Node.js >= 22.19.0 (found ${NODE_VERSION:-none}). Skipping cloudflare/ setup."
  elif command -v npm >/dev/null 2>&1; then
    if [[ -f "$CF_DIR/package-lock.json" ]]; then
      LOCK_STAMP="$CF_DIR/node_modules/.anyset-lock-sha256"
      if command -v sha256sum >/dev/null 2>&1; then
        LOCK_HASH="$(sha256sum "$CF_DIR/package-lock.json" | awk '{print $1}')"
      else
        LOCK_HASH="$(shasum -a 256 "$CF_DIR/package-lock.json" | awk '{print $1}')"
      fi
      CURRENT_HASH="$(cat "$LOCK_STAMP" 2>/dev/null || true)"
      if [[ ! -d "$CF_DIR/node_modules" || "$CURRENT_HASH" != "$LOCK_HASH" ]]; then
        log "Installing Cloudflare Worker npm dependencies..."
        npm --prefix "$CF_DIR" ci --no-audit --no-fund
        printf '%s\n' "$LOCK_HASH" > "$LOCK_STAMP"
      fi
    elif [[ ! -d "$CF_DIR/node_modules" ]]; then
      log "Installing Cloudflare Worker npm dependencies..."
      npm --prefix "$CF_DIR" install --no-audit --no-fund
    fi

    if [[ ! -f "$CF_DIR/worker-configuration.d.ts" || "$CF_DIR/wrangler.jsonc" -nt "$CF_DIR/worker-configuration.d.ts" ]]; then
      log "Generating cloudflare/worker-configuration.d.ts..."
      npm --prefix "$CF_DIR" run types
    fi
  else
    warn "npm not found; skipping cloudflare/ setup."
  fi
fi

# 6. Optional RepDB 708-exercise catalog seed (non-fatal if offline/egress-restricted)
if [[ "${ANYSET_SKIP_REPDB:-0}" != "1" ]]; then
  if [[ ! -f "$REPO_ROOT/data/generated/catalog.sqlite" ]]; then
    log "Fetching RepDB exercise dataset and building catalog.sqlite..."
    if ! bash "$REPO_ROOT/scripts/fetch-repdb.sh"; then
      warn "Could not fetch RepDB dataset (network/egress restricted?); continuing without optional bundled catalog."
    fi
  fi
fi

log "Environment ready:"
log "  rustc: $(rustc --version)"
log "  cargo: $(cargo --version)"
if command -v node >/dev/null 2>&1; then
  log "  node:  $(node --version)"
fi
if [[ -f "$REPO_ROOT/data/generated/catalog.sqlite" ]]; then
  log "  repdb: bundled catalog.sqlite present"
else
  log "  repdb: skipped (core fallback catalog active)"
fi
