#!/usr/bin/env bash
# Fetch the full RepDB Free Tier exercise dataset (708 exercises, 1,231 flat WebPs,
# 64 equipment icons) into the gitignored data/sources/repdb/ directory and compile
# data/generated/catalog.sqlite for local/Android builds.
#
# Attribution (RepDB Free Tier License):
#   Exercise data by RepDB (repdb.co)
#   Do not commit data/sources/repdb/images/ or exercises.json to git.
#   Never use RepDB assets in any ML/CV pipeline.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Fetching RepDB/exercise-dataset (sparse: exercises.json, images/flat, images/equipment)..."
git clone --depth 1 --filter=blob:none --sparse https://github.com/RepDB/exercise-dataset.git "$TMP_DIR/repdb"
git -C "$TMP_DIR/repdb" sparse-checkout set exercises.json images/flat images/equipment

mkdir -p "$REPO_ROOT/data/sources/repdb/images/flat" "$REPO_ROOT/data/sources/repdb/images/equipment"
cp "$TMP_DIR/repdb/exercises.json" "$REPO_ROOT/data/sources/repdb/exercises.json"
cp -r "$TMP_DIR/repdb/images/flat/." "$REPO_ROOT/data/sources/repdb/images/flat/"
cp -r "$TMP_DIR/repdb/images/equipment/." "$REPO_ROOT/data/sources/repdb/images/equipment/"

echo "Rebuilding data/generated/catalog.sqlite..."
(cd "$REPO_ROOT" && cargo run --locked -p anyset-catalog --bin seed_catalog)

echo "Done: $(ls "$REPO_ROOT/data/sources/repdb/images/flat" | wc -l) flat illustrations, $(ls "$REPO_ROOT/data/sources/repdb/images/equipment" | wc -l) equipment icons."
