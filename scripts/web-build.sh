#!/usr/bin/env bash
# Build Anyset as an offline-first Progressive Web App (PWA) via Rune's wasm32 pipeline.
#
# Usage:
#   scripts/web-build.sh                     # Release PWA -> target/web (with Service Worker + precompression)
#   scripts/web-build.sh --dev               # Fast dev build -> target/web
#   scripts/web-build.sh --dev --watch       # Watch & live-reload dev build -> target/web
#   scripts/web-build.sh --out dist/web      # Custom output directory
#   scripts/web-build.sh --size              # Smaller release build (fat LTO, opt-level=z)
#
# Serve locally:
#   python3 -m http.server 8080 -d target/web

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="$REPO_ROOT/target/web"
IS_DEV=false
IS_WATCH=false
PASS_ARGS=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        --out)
            OUT_DIR="$2"
            shift 2
            ;;
        --dev)
            IS_DEV=true
            PASS_ARGS+=("$1")
            shift
            ;;
        --watch)
            IS_WATCH=true
            PASS_ARGS+=("$1")
            shift
            ;;
        -h|--help)
            sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            PASS_ARGS+=("$1")
            shift
            ;;
    esac
done

# 1. Ensure 708-exercise catalog.json exists when local RepDB data is present.
if [[ -f "$REPO_ROOT/data/sources/repdb/exercises.json" ]]; then
    if [[ ! -f "$REPO_ROOT/data/generated/catalog.json" ]] || \
       [[ "$REPO_ROOT/data/overrides/enrichment.toml" -nt "$REPO_ROOT/data/generated/catalog.json" ]]; then
        echo "[anyset-pwa] Building RepDB catalog seed (SQLite + JSON)..."
        cargo run --manifest-path "$REPO_ROOT/Cargo.toml" -p anyset-catalog --bin seed_catalog
    fi
fi

# 2. Locate Rune's pinned web-build.sh script.
RUNE_REV="$(python3 - "$REPO_ROOT/crates/app/Cargo.toml" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r'anomalyco/rune",\s*rev\s*=\s*"([0-9a-f]+)"', text)
if m:
    print(m.group(1)[:7])
PY
)"

RUNE_WEB_BUILD=""
if [[ -n "${RUNE_DIR:-}" && -f "$RUNE_DIR/scripts/web-build.sh" ]]; then
    RUNE_WEB_BUILD="$RUNE_DIR/scripts/web-build.sh"
else
    CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
    for candidate in "$CARGO_HOME_DIR"/git/checkouts/rune-*/"${RUNE_REV}"*/scripts/web-build.sh; do
        if [[ -f "$candidate" ]]; then
            RUNE_WEB_BUILD="$candidate"
            break
        fi
    done
fi

if [[ -z "$RUNE_WEB_BUILD" ]]; then
    echo "error: could not locate Rune's scripts/web-build.sh (expected rev ${RUNE_REV:-unknown})." >&2
    echo "Run 'cargo fetch --target wasm32-unknown-unknown' or set RUNE_DIR=/path/to/rune." >&2
    exit 1
fi

# 3. Disable native-only Rune defaults (jspi/hunspell/devtools) on wasm32; default release
#    builds enable offline Service Worker (--sw) and precompression (--precompress).
RUNE_FLAGS=(anyset-app --no-default-features --out "$OUT_DIR")
if ! $IS_WATCH; then
    RUNE_FLAGS+=(--sw)
fi
if ! $IS_DEV && ! $IS_WATCH; then
    RUNE_FLAGS+=(--precompress)
fi
RUNE_FLAGS+=("${PASS_ARGS[@]}")

patch_pwa_shell() {
    mkdir -p "$OUT_DIR/icons"
    cp "$REPO_ROOT/web/manifest.webmanifest" "$OUT_DIR/manifest.webmanifest"
    cp "$REPO_ROOT/web/icons/"* "$OUT_DIR/icons/"

    # Copy local RepDB WebP illustrations & equipment icons for on-demand lazy loading
    # (kept outside app_bg.wasm so initial PWA download stays small; gitignored in target/web).
    for subdir in flat equipment; do
        src_dir="$REPO_ROOT/data/sources/repdb/images/$subdir"
        if [[ -d "$src_dir" ]]; then
            mkdir -p "$OUT_DIR/images/$subdir"
            cp -u "$src_dir"/*.webp "$OUT_DIR/images/$subdir/" 2>/dev/null || true
        fi
    done

    python3 - "$OUT_DIR" <<'PY'
import pathlib, re, sys

out_dir = pathlib.Path(sys.argv[1])
index_path = out_dir / "index.html"
if index_path.is_file():
    html = index_path.read_text(encoding="utf-8")
    # Update title and viewport for notched/standalone PWA ergonomics.
    html = re.sub(r"<title>.*?</title>", "<title>Anyset</title>", html, count=1, flags=re.S)
    html = re.sub(
        r'<meta name="viewport" content="[^"]*">',
        '<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">',
        html,
        count=1,
    )
    pwa_tags = (
        '  <meta name="application-name" content="Anyset">\n'
        '  <meta name="theme-color" content="#121514">\n'
        '  <meta name="apple-mobile-web-app-capable" content="yes">\n'
        '  <meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">\n'
        '  <meta name="apple-mobile-web-app-title" content="Anyset">\n'
        '  <link rel="manifest" href="./manifest.webmanifest">\n'
        '  <link rel="icon" type="image/svg+xml" href="./icons/icon.svg">\n'
        '  <link rel="icon" type="image/png" sizes="192x192" href="./icons/icon-192.png">\n'
        '  <link rel="apple-touch-icon" sizes="180x180" href="./icons/apple-touch-icon.png">\n'
        '  <style>html, body { background: #121514; color: #F0EDE6; }</style>\n'
    )
    if 'rel="manifest"' not in html:
        if "</head>" in html:
            html = html.replace("</head>", pwa_tags + "</head>", 1)
        elif "</title>" in html:
            html = html.replace("</title>", "</title>\n" + pwa_tags.rstrip("\n"), 1)
    index_path.write_text(html, encoding="utf-8")

sw_path = out_dir / "sw.js"
if sw_path.is_file():
    sw = sw_path.read_text(encoding="utf-8")
    extra_urls = [
        "./manifest.webmanifest",
        "./icons/icon.svg",
        "./icons/icon-192.png",
        "./icons/icon-512.png",
        "./icons/icon-maskable-512.png",
        "./icons/apple-touch-icon.png",
    ]
    marker = "const OPTIONAL_PRECACHE_URLS = ["
    if marker in sw and "./manifest.webmanifest" not in sw:
        insert = ",\n".join(f'  "{u}"' for u in extra_urls)
        sw = sw.replace(marker, marker + "\n" + insert + ",", 1)
    fetch_rule = "if (PRECACHE_EXACT.has(url.href) || CACHE_FIRST_PATHS.has(relPath)) {"
    if fetch_rule in sw:
        sw = sw.replace(
            fetch_rule,
            "if (PRECACHE_EXACT.has(url.href) || CACHE_FIRST_PATHS.has(relPath) || relPath.startsWith('images/')) {",
            1,
        )
    sw_path.write_text(sw, encoding="utf-8")
PY
}

echo "[anyset-pwa] Running Rune web build ($RUNE_WEB_BUILD)..."
(cd "$REPO_ROOT" && bash "$RUNE_WEB_BUILD" "${RUNE_FLAGS[@]}")

if ! $IS_WATCH; then
    patch_pwa_shell
    echo "[anyset-pwa] PWA bundle ready in $OUT_DIR"
    echo "[anyset-pwa] Serve locally: python3 -m http.server 8080 -d \"$OUT_DIR\""
fi
