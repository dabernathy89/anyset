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
#   ANYSET_REMOTE_ANDROID=1     Also install Android APK build tooling (NDK, kotlinc,
#                               aarch64-linux-android target, and pinned rune-cli).
#   ANYSET_ANDROID_NDK_VERSION  NDK version to install via sdkmanager (default: 29.0.14206865).
#   ANYSET_KOTLIN_VERSION       Kotlin compiler version to install (default: 2.0.21).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO_BIN_DIR="${CARGO_HOME:-$HOME/.cargo}/bin"
export PATH="$CARGO_BIN_DIR:$HOME/.local/bin:$PATH"

log() {
  printf '[remote-env-setup] %s\n' "$*"
}

warn() {
  printf '[remote-env-setup] warning: %s\n' "$*" >&2
}

# Symlink a tool into ~/.local/bin and (when writable) CARGO_HOME/bin so it is
# immediately available on default VM PATHs without modifying shell profiles.
link_bin() {
  local target="$1"
  local name="$2"
  mkdir -p "$HOME/.local/bin"
  ln -sf "$target" "$HOME/.local/bin/$name"
  if [[ -d "$CARGO_BIN_DIR" && -w "$CARGO_BIN_DIR" ]]; then
    ln -sf "$target" "$CARGO_BIN_DIR/$name"
  fi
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
  export PATH="$CARGO_BIN_DIR:$PATH"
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

# 3. Optional Android APK build tooling (off by default to keep cloud cold starts fast)
WANT_ANDROID="${ANYSET_REMOTE_ANDROID:-0}"
WANT_RUNE_CLI="${ANYSET_INSTALL_RUNE_CLI:-0}"
if [[ "$WANT_ANDROID" == "1" ]]; then
  WANT_RUNE_CLI="1"

  if command -v rustup >/dev/null 2>&1; then
    if ! rustup target list --installed | grep -qx "aarch64-linux-android"; then
      log "Adding aarch64-linux-android Rust target..."
      rustup target add aarch64-linux-android
    fi
  fi

  ANDROID_SDK_DIR="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
  NDK_VERSION="${ANYSET_ANDROID_NDK_VERSION:-29.0.14206865}"
  EXISTING_NDK="$(find "$ANDROID_SDK_DIR/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -n 1 || true)"
  if [[ -z "$EXISTING_NDK" ]]; then
    SDKMANAGER_BIN="$(command -v sdkmanager 2>/dev/null || true)"
    if [[ -z "$SDKMANAGER_BIN" && -x "$ANDROID_SDK_DIR/cmdline-tools/latest/bin/sdkmanager" ]]; then
      SDKMANAGER_BIN="$ANDROID_SDK_DIR/cmdline-tools/latest/bin/sdkmanager"
    fi
    if [[ -n "$SDKMANAGER_BIN" ]]; then
      log "Installing Android NDK ${NDK_VERSION} into ${ANDROID_SDK_DIR}..."
      set +o pipefail
      yes | "$SDKMANAGER_BIN" --sdk_root="$ANDROID_SDK_DIR" "ndk;${NDK_VERSION}"
      set -o pipefail
    else
      warn "Android NDK not found under ${ANDROID_SDK_DIR}/ndk and sdkmanager is unavailable."
      exit 1
    fi
  fi

  KOTLIN_VERSION="${ANYSET_KOTLIN_VERSION:-2.0.21}"
  KOTLIN_HOME_DIR="$HOME/.local/tools/kotlinc"
  if ! command -v kotlinc >/dev/null 2>&1; then
    if [[ ! -x "$KOTLIN_HOME_DIR/bin/kotlinc" ]]; then
      log "Installing Kotlin compiler v${KOTLIN_VERSION}..."
      KOTLIN_TMP="$(mktemp -d)"
      curl -fsSL "https://github.com/JetBrains/kotlin/releases/download/v${KOTLIN_VERSION}/kotlin-compiler-${KOTLIN_VERSION}.zip" \
        -o "$KOTLIN_TMP/kotlinc.zip"
      unzip -q "$KOTLIN_TMP/kotlinc.zip" -d "$KOTLIN_TMP"
      mkdir -p "$HOME/.local/tools"
      rm -rf "$KOTLIN_HOME_DIR"
      mv "$KOTLIN_TMP/kotlinc" "$KOTLIN_HOME_DIR"
      rm -rf "$KOTLIN_TMP"
    fi
    link_bin "$KOTLIN_HOME_DIR/bin/kotlinc" kotlinc
  fi
fi

# 4. Optional pinned rune-cli (off by default to keep cloud cold starts fast; enabled by ANYSET_REMOTE_ANDROID=1)
if [[ "$WANT_RUNE_CLI" == "1" ]]; then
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
    link_bin "$RUNE_ROOT/bin/rune" rune
  fi
fi

# 5. Pre-fetch Cargo dependencies for the host target (plus wasm32 / Android when enabled)
HOST_TRIPLE="$(rustc -vV | awk '/^host:/ {print $2}')"
log "Fetching Cargo workspace dependencies for ${HOST_TRIPLE}..."
(cd "$REPO_ROOT" && cargo fetch --locked --target "$HOST_TRIPLE")
if [[ "$WANT_WASM" == "1" ]]; then
  log "Fetching Cargo workspace dependencies for wasm32-unknown-unknown..."
  (cd "$REPO_ROOT" && cargo fetch --locked --target wasm32-unknown-unknown)
fi
if [[ "$WANT_ANDROID" == "1" ]]; then
  log "Fetching Cargo workspace dependencies for aarch64-linux-android..."
  (cd "$REPO_ROOT" && cargo fetch --locked --target aarch64-linux-android)
fi

# 6. Cloudflare Worker dependencies & generated Wrangler types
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

# 7. Optional RepDB 708-exercise catalog seed (non-fatal if offline/egress-restricted)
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
if command -v rune >/dev/null 2>&1; then
  log "  rune:  $(rune --version 2>/dev/null || command -v rune)"
fi
if command -v kotlinc >/dev/null 2>&1; then
  log "  kotlinc: $(kotlinc -version 2>&1 | head -n 1)"
fi
if [[ -f "$REPO_ROOT/data/generated/catalog.sqlite" ]]; then
  log "  repdb: bundled catalog.sqlite present"
else
  log "  repdb: skipped (core fallback catalog active)"
fi
