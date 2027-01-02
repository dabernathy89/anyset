# AGENTS.md

Guidance for AI coding agents working in **Anyset** (`lifting-tool`) — an offline-first native Android strength, hypertrophy, cardio, plyometrics, and conditioning training app (supporting hybrid/race prep such as Hyrox) built with **Rust + Anomaly's Rune**, **Cloudflare Workers & SQLite Durable Objects**, **OpenSet v1**, and **Gemini Decision 2** gym equipment scanning.

## Source-of-Truth Documentation

Read the relevant doc before making product, UI, or architectural changes:

- `PRODUCT.md` — Product principles ("Recommend, Never Cage"), core JTBD, load models, and v1 non-goals.
- `DESIGN.md` — Locked **Option C ("Field Instrument")** design system, color tokens, typography, layout rules, and anti-slop guardrails.
- `docs/architecture.md` — Domain model, recovery/weight-cap math, SQLite schema, sync protocol, and vision pipeline. *(Note: actual Cloudflare config is `cloudflare/wrangler.jsonc`, and the Android manifest lives at `crates/app/AndroidManifest.xml` via Rune rather than a separate `android/` directory.)*
- `docs/roadmap.md` — Phased roadmap and completed/upcoming milestones.
- `docs/wireframes/wireframe-spec.md` & `docs/wireframes/prototype.html` — Reference HUD ergonomics and screen specs.

## Repository Layout

```text
lifting-tool/
├── Cargo.toml                       # Rust 2024 workspace
├── crates/
│   ├── domain/                      # OpenSet-aligned core types (EquipmentConstraint, ExerciseSpec, ExecutionMode, WorkoutSession/Block/Set)
│   ├── openset/                     # Lossless OpenSet v1 JSON import/export adapter
│   ├── catalog/                     # RepDB ETL, SQLite catalog queries, and `seed_catalog` binary
│   ├── engine/                      # Pure Rust recovery, progression, weight-cap ladder, time-budget planner, swap ranker
│   ├── storage/                     # Local SQLite (bundled rusqlite), atomic outbox queue, idempotent op projection
│   ├── sync/                        # HTTP batched op-log sync client (`/sync`, `/snapshot`, `/health`)
│   ├── vision_bridge/               # Worker `/vision/scan` client + scan precision-recall eval helpers
│   └── app/                         # Anomaly Rune UI (`anyset-app`), state store, Field Instrument theme, Android manifest, fonts
├── cloudflare/
│   ├── wrangler.jsonc               # Worker + SQLite-backed `UserLiftingDO` + `ANYSET_MEDIA` R2 binding
│   ├── src/
│   │   ├── index.ts                 # Auth, routing (`/health`, `/sync`, `/snapshot`, `/vision/scan`)
│   │   ├── user-lifting-do.ts       # Durable Object: transactional `op_log` + materialized SQLite tables
│   │   ├── gemini-decisions.ts      # Single-pass `gemini-decision-2` batched `noul` + `choice` equipment scanner
│   │   └── schema.ts                # Sync & vision TypeScript contracts
│   ├── test/worker.test.ts          # Vitest + `@cloudflare/vitest-plugin` integration tests
│   └── scripts/bench-vision.ts      # Real-photo Gemini Decision 2 benchmark script
├── data/
│   ├── overrides/enrichment.toml    # Curated fractional muscle weights, equipment mappings, cap escalation chains
│   ├── sources/repdb/               # Attribution/license tracked; raw `exercises.json` & `images/` gitignored
│   └── generated/                   # Gitignored `catalog.sqlite` compiled by `seed_catalog`
└── scripts/android-env.sh           # Android SDK/NDK/JDK PATH exports for `rune android build`
```

## Build, Test & Verification Commands

Run the relevant checks before finishing any change:

### Rust Workspace
```bash
# Run all workspace unit tests, proptest invariants, and headless Rune UI flow tests
cargo test --workspace

# Rebuild the bundled 708-exercise RepDB SQLite seed (when enrichment.toml or catalog ETL changes)
cargo run -p anyset-catalog --bin seed_catalog
```

### Anomaly Rune App (`crates/app`)
```bash
# Interactive desktop hot-reload (patches src/view.rs and src/ui/**/*.rs per crates/app/rune.toml)
rune dev

# Verify Rune checks / dependency pin consistency
rune check --manifest-path crates/app/Cargo.toml
rune check --pins-only --manifest-path crates/app/Cargo.toml

# Build Android release APK (requires Android SDK/NDK + kotlinc + rune-cli)
source scripts/android-env.sh
rune android build --release --manifest-path crates/app/Cargo.toml --abi arm64-v8a

# Build, install, and launch on the booted iOS Simulator (requires Xcode)
scripts/ios-build.sh --install
```

- `crates/app/build.rs` reads `ANYSET_DEFAULT_API_URL` from the environment or gitignored `anyset.local.env`, and embeds `data/generated/catalog.sqlite` (setting `cfg(has_bundled_catalog)`) if present.
- Rune is pinned to an exact Git revision in `crates/app/Cargo.toml`. Do not bump it casually without running `rune check --pins-only --manifest-path crates/app/Cargo.toml` and full headless tests.
- **Cloud / remote agent VMs:** Default startup (`.agents/environment.json` -> `scripts/remote-env-setup.sh`) skips `rune-cli` and Android NDK to keep cold starts fast. Any provisioned VM can opt in on demand by running `ANYSET_REMOTE_ANDROID=1 bash scripts/remote-env-setup.sh` (installs Android NDK, `kotlinc`, `aarch64-linux-android` target, and pinned `rune-cli` onto `PATH`) or `ANYSET_INSTALL_RUNE_CLI=1 bash scripts/remote-env-setup.sh` (`rune-cli` only).

### Cloudflare Worker (`cloudflare/`)
```bash
cd cloudflare
npm test              # Vitest + @cloudflare/vitest-plugin against wrangler.jsonc
npm run typecheck     # tsc --noEmit
npm run types         # Regenerate worker-configuration.d.ts after wrangler.jsonc changes
npm run dev           # Local Wrangler dev server
npm run deploy        # Deploy to default *.workers.dev
npm run deploy:local  # Deploy with gitignored wrangler.local.jsonc custom route
```

## Architecture & Engineering Invariants

1. **Offline-First & Pure Rust Core:**
   - All workout generation, mid-session replanning, progression math, weight-cap adaptation, and logging live in pure Rust crates (`domain`, `engine`, `catalog`, `storage`, `openset`) with zero network dependency.
   - Keep `crates/app` focused on Rune state, actions, and UI views; do not move domain/programming math into UI code.
   - Preserve `#![forbid(unsafe_code)]` in `crates/app`.

2. **Schema & Sync Parity (Rust ↔ Cloudflare DO):**
   - `crates/storage` and `cloudflare/src/user-lifting-do.ts` share the SQLite table schema and `op_log` mutation contracts (`crates/sync` ↔ `cloudflare/src/schema.ts`).
   - Whenever you change a table column, entity type, sync action, or op payload, update **both** Rust and TypeScript sides and verify with both `cargo test --workspace` and `cd cloudflare && npm test`.
   - All sync ops must remain idempotent by UUIDv7 `op_id` and applied atomically inside a transaction.

3. **Equipment Constraints & Load Math:**
   - Every location's equipment uses typed `EquipmentConstraint` models (`FreeWeight`, `PlateLoaded`, `SelectorizedStack` with `1:1`/`2:1` pulley ratio, `ResistanceBands` with explicit lb ratings + stacking, `Station`). Never prescribe weights above a location cap or off its increment.
   - **Per-hand dumbbells:** Store total pair load internally and display the single-dumbbell stamped weight (`55 lb each`) in the UI.
   - **Per-set exercise attribution:** `workout_sets.exercise_id` records the exercise actually performed on each set (separate from `exercise_blocks.planned_exercise_id`) so mid-block swaps keep history, muscle volume, and e1RM progression accurate.

4. **Canonical Equipment Taxonomy Alignment:**
   - Keep canonical `equipment_id` strings synchronized across `crates/catalog`, `crates/vision_bridge`, `crates/app/src/seed.rs`, `data/overrides/enrichment.toml`, and `cloudflare/src/gemini-decisions.ts` (`CANONICAL_EQUIPMENT`).

5. **Self-Hosting & Secrets Hygiene:**
   - **Never commit** personal domains, Cloudflare account IDs, `API_AUTH_TOKEN`, or `GEMINI_API_KEY`.
   - Local custom domain routing belongs in gitignored `cloudflare/wrangler.local.jsonc` (template: `cloudflare/wrangler.local.example.jsonc`).
   - Optional local Android default API URL belongs in gitignored `anyset.local.env` (template: `anyset.local.example.env`); never put tokens or secrets in it.
   - `GEMINI_API_KEY` and `API_AUTH_TOKEN` live strictly in Cloudflare Worker secrets (`wrangler secret put`) and must never be bundled in the APK.

6. **RepDB Licensing Guardrails:**
   - Retain visible attribution (`Exercise data by RepDB (repdb.co)`) in app Settings/About and `README.md`.
   - Do not commit raw RepDB dumps (`data/sources/repdb/exercises.json`, `data/sources/repdb/images/`) or `data/generated/` artifacts.
   - Never use RepDB images for ML/vision model training.

## UI & Field Instrument Conventions (`crates/app`)

- **Design system:** Use the locked tokens and primitives in `crates/app/src/theme.rs` (`BG_CANVAS`, `BG_SLAB`, `BG_RECESS`, `BG_KEYCAP`, `SAFETY_ORANGE`, `SIGNAL_TEAL`, `SOLAR_YELLOW`, `SUPERSET_VIOLET`, `BG_FACEPLATE`, `keycap`, `header_keycap`, `primary_cta`).
- **No AI-slop styling:** No decorative gradients, neon glows, blur shaders, or emoji clutter. Depth comes strictly from matte slabs, `1dp` hairline borders, recessed telemetry wells, and tactile `2px`/`3px` bottom-lip keycaps.
- **Single large semantic accent per state:** Safety Orange (`#FF5A1F`) for active CTA/work, Signal Teal (`#2DD4BF`) for Long Rest, Solar Yellow (`#FACC15`) for Short Pause (myo-reps/clusters), and Violet (`#C084FC`) strictly as a `3dp` superset/station link rail.
- **Typography:** Use `DM Sans` (`theme::sans`) for UI text and `Space Mono` (`theme::mono`) with tabular figures for all loads, reps, RIR, paces, distances, and timers.
- **Ergonomics:** Preserve the fixed bottom thumb stack, `CTA_LOCK_MS` (`600 ms`) post-transition input lock on primary workout CTAs, safe-area + keyboard inset padding (`crates/app/src/view.rs`), and stable `.key(...)` / `.role("button")` / `.label(...)` attributes on interactive controls so headless `rune::Runtime` tests in `crates/app/src/app.rs` can reliably tap and assert flows.
