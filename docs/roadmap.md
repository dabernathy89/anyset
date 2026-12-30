# Implementation Roadmap — Anyset

> Phased build plan from zero to daily-driver Android replacement for MyoAdapt, built with **Anomaly's Rune**, **Cloudflare Durable Objects**, **Impeccable**, open-source exercise datasets, and **On-Device + Gemini Decision 2** equipment scanning.

---

## Phase 0 — Toolchain Bootstrap & Risk Spikes (Week 1)

**Goal:** De-risk the two newest technologies (**Anomaly's Rune on Android** and **Gemini Decisions API**) in isolation before writing full product code.

### Concrete Deliverables
1. **Install Impeccable into the workspace:**
   ```bash
   npx impeccable install
   ```
   Verify `PRODUCT.md` and `DESIGN.md` are loaded cleanly by both Antigravity and Claude Code.
2. **Pin Anomaly's Rune & verify Android build pipeline:**
   ```bash
   # Pin exact known-good Rune dev revision in Cargo.toml
   cargo install --git https://github.com/anomalyco/rune --rev <pinned-rev> rune-cli
   ```
   - Boot a minimal Rune Android APK (`arm64-v8a`) on a physical Android device or emulator.
   - Verify: `Space Grotesk` + `JetBrains Mono` bundled fonts render with `tabular-nums`, `Choreographer` hits 60/120Hz, and headless PNG snapshot tests run in CI (`cargo test --features headless`).
   - **Exit Gate / Pivot Check:** Confirm Kotlin/JNI hooks for `ForegroundService` timer notifications, `VibrationEffect`, and `CameraX` can be invoked cleanly from Rune's Android host (`RuneActivity`).
3. **Cloudflare Durable Objects + Gemini Decision 2 Spike:**
   - Initialize `cloudflare/` with `wrangler` and SQLite-backed `UserLiftingDO` (`new_sqlite_classes = ["UserLiftingDO"]`).
   - Run a real benchmark against `gemini-decision-2` (`client.decisions.create`) using 5–10 real photos from your own Home Gym and Commercial Gym with our ~48 canonical equipment `noul` questions + `dumbbell_max_tier` `choice` question.
   - Record latency, token cost (0 output tokens!), and precision/recall vs. ground truth.

---

## Phase 1 — Open-Source Catalog & Rust Programming Engine (Weeks 2–3)

**Goal:** Build and thoroughly unit-test the pure Rust core (`crates/domain`, `crates/catalog`, `crates/engine`, `crates/storage`) independent of any UI framework.

### Concrete Deliverables
1. **Exercise Catalog ETL (`crates/catalog`):**
   - Pull a pinned snapshot of **`RepDB/exercise-dataset`** (Free Tier: ~708 exercises, 512×512 start/peak WebP illustrations, stretch visuals, muscle heatmaps, and equipment icons) into `data/sources/` and include required attribution (*"Exercise data by RepDB (repdb.co)"*) in Settings/About and README.
   - Optionally cross-reference `movekit/exercise-database` for search aliases and movement-pattern tags.
   - Curate `data/overrides/enrichment.toml` keyed by RepDB slug with fractional muscle weights, canonical `equipment_id` requirements, typed `load_model` (`per_hand_pair`, `barbell_total`, `cable_stack`, `resistance_band`, etc.), and `cap_escalation_chain`.
   - Compile into `catalog_v1.sqlite` + WebP asset pack with compile-time referential integrity tests. (Keep RepDB assets strictly out of ML training pipelines per license; use CC BY 4.0 Roboflow datasets for Tier A CV training.)
2. **Programming & Weight-Cap Engine (`crates/engine`):**
   - Exponential muscle readiness decay + rolling 7-day effective sets (`RIR ≤ 4`, fractional secondary credit).
   - Split recommender + instant **"Recommend, Never Force"** split override (`Lower → Full Body / Upper / Push / Pull / Custom`) with fatigue guardrails.
   - Time-budget packer (`20–90 min`, accounting for optional warm-up & stretch *inside* the budget, automatic antagonist superset compression).
   - **Weight-Cap Adaptation Ladder:**
     - `≤ 20 reps`: Rep-range expansion (e.g., 65s × 8–12 → 55s × 15–17 @ 2 RIR).
     - `21–25 reps`: Myo-reps / clusters / 3-1-1-0 tempo cue preselected.
     - `> 25 reps`: Harder variation from `cap_escalation_chain` preselected.
   - Smart warm-up ramp generator (dropping the 90% ramp set when working reps ≥ 15) + muscle-matched post-workout stretch selector.
   - Property-based tests (`proptest`) proving the engine *never* prescribes a load above any location's `max_weight_lb` or off its `increment_lb`.
3. **Local SQLite & Outbox (`crates/storage`):**
   - Implement schema from `docs/architecture.md`, WAL mode, and atomic `(domain_write + local_outbox append)` transactions.

---

## Phase 2 — Core Android Workout HUD in Anomaly's Rune (Weeks 4–6)

**Goal:** Ship a usable, offline-first daily-driver lifting app matching every interaction and dp budget in `docs/wireframes/wireframe-spec.md` and `docs/wireframes/prototype.html`.

### Concrete Deliverables
- **Shared Rune Component System (`crates/app/src/components/` — Option C: Field Instrument):**
  - Matte charcoal-olive slabs (`#121514` / `#1B201E`), physical keycaps with `2px` bottom-lip press travel, recessed numeric telemetry wells (`Space Mono`), `DM Sans` labels, Safety Orange (`#FF5A1F`) primary CTA, Signal Teal (`#2DD4BF`) Long Rest, Solar Yellow (`#FACC15`) Short Pause, and Warm Bone faceplates (`#E8E4DA`) framing RepDB photos/illustrations.
  - Fixed bottom thumb stack (`Control Row 1`, `Control Row 2`, `72dp CTA` with 600 ms input lock, `72dp Up Next Dock`).
  - `72 × 64 dp` increment-aware keycap steppers (showing `MAX` when hitting a location weight cap, opening the `Info` sheet on tap).
  - Segmented Set Rail (`20sp` `SET 2 OF 4` counter + segments) and Paired Superset Round Rail (`3dp` Violet link).
2. **All Core Screens:**
   - **Today Launchpad:** Location picker sheet, muscle readiness (5 key muscles + 18-muscle sheet), 3×2 split override grid, duration selector, warm-up/stretch toggles (`6 of 45`), live finish clock.
   - **Active Workout (Standard & Superset):** Per-hand dumbbell loads, cap explanation sheet, variation swap (preserving logged sets), and mid-screen **"After Superset" Lookahead Sheet** (y = 224..739, live strip + working CTA).
   - **Rest Execution (Long Rest & Short Pause):** `96sp` Cyan inter-set rest (continuous bar, setup card, RIR quick-select, correct-last-set, chalk overrun) vs. `96sp` Amber short pause (seconds-only, individual second pips, burst rep picker, `End the set here`).
   - **Optional Warm-Up & Stretch Blocks:** Standard session blocks with 1-tap skip and auto-advance stretch timer.
3. **Android Native Hardware Shims (`android/`):**
   - `TimerForegroundService` using `SystemClock.elapsedRealtime()` so locked-screen rest timers never drift or die.
   - `HapticsAndAudio` (distinct long-rest vs. short-pause vibration patterns + music-ducking chimes).
   - `WakeLock` toggle during active workouts.
4. **Headless Visual Regression Suite:**
   - Offscreen PNG renders via Rune verifying contrast, zero text truncation at 360dp and 412dp, and grayscale legibility of Long Rest vs. Short Pause.

---

## Phase 3 — Cloudflare Durable Objects Sync & Multi-Location Polish (Week 7)

**Goal:** Seamless cloud backup, multi-device sync, and fast manual location management.

### Concrete Deliverables
1. **Cloudflare Worker + `UserLiftingDO` (`cloudflare/`):**
   - Implement `POST /sync` inside `ctx.storage.transactionSync(...)` with `op_id` deduplication, monotonic `seq`, and materialized projections.
   - Implement `GET /snapshot` (R2-backed compressed SQLite snapshot) for instant restore on a new phone.
   - Lightweight personal auth (Cloudflare Access / signed bearer JWT stored in Android `EncryptedSharedPreferences`).
2. **Rust Sync Client (`crates/sync`):**
   - Foreground/post-workout/15s-debounced sync loop with exponential backoff and zero UI blocking.
3. **History & Locations Views:**
   - Accessed cleanly from the Today top bar (no bottom tab bar).
   - Per-hand dumbbell history & e1RM progression curves across locations (proving Home 55s progress transfers cleanly to Commercial 65s–70s).

---

## Phase 4 — Experimental Gym Vision Pipeline (On-Device + Gemini Decision 2) (Weeks 8–9)

**Goal:** Ship the camera/video gym equipment onboarding flow and run head-to-head experiments between on-device detection and Gemini Decision 2.

### Concrete Deliverables
1. **Android `CameraX` Capture & Keyframe Selector (`GymCameraBridge`):**
   - Still photo & 10-second walkaround video capture.
   - Laplacian sharpness filter + diversity sampling to pick 4–8 crisp keyframes.
   - Clear on-screen disclosure (*"Selected frames are sent to Google Gemini to identify equipment"*) + *"Keep on this phone"* toggle; R2 frame storage strictly opt-in and off by default.
2. **Tier B — Gemini Decision 2 Worker Endpoint (`POST /vision/scan`):**
   - Single-pass batched `noul` (48 equipment items) + `choice` (`dumbbell_max_tier`, `gym_environment_class`) query via `gemini-decision-2`.
   - Returns calibrated probabilities mapped to UI tiers (`p ≥ 0.85` Auto-Added, `0.35 ≤ p < 0.85` "Are these here?" with crop + Yes/No/Undo, `p ≥ 0.6` pre-filled weight cap tagged `guess from photo`).
3. **Tier A — Experimental On-Device Detector:**
   - Integrate quantized LiteRT / ONNX (`YOLOv11-n` / `YOLO-World`) in `ImageAnalysis` for live framing hints (*"Pan to the dumbbell labels"*) and offline fallback.
4. **Evaluation Harness:**
   - Compare Tier A vs. Tier B precision, recall, latency, and weight-cap accuracy against user-confirmed ground truth across Home, Commercial, and Hotel gyms.

---

## Phase 5 — Hybrid Conditioning / Hyrox Mode, OpenSet & Post-v1 (Week 10+)

- **2-week real gym dogfooding:** Test Home Gym (55 lb DB cap + weighted bands) + Commercial Gym alternation; tune rest defaults, RIR prefill ergonomics, mid-block swaps, and superset transitions.
- **Hyrox, Cardio & Plyometrics Module (zero schema migration thanks to Phase 1 OpenSet-aligned types):**
  - Unlock `INTERVAL`, `EMOM`, `AMRAP`, `FOR_TIME`, and `CIRCUIT` block execution in the Field Instrument HUD (live `96sp` hardware stopwatch/interval clock, lap/station split logging, distance/pace/watts entry).
  - Enable Hyrox station presets & compromised-running workouts (`1 km Run` + Sled Push/Pull, SkiErg, RowErg, Burpee Broad Jumps, Farmer's Carry, Sandbag Lunges, Wall Balls) with coupled local + systemic fatigue tracking so heavy Hyrox days automatically shape next-day strength recommendations.
  - Add plyometrics progression tracks (box jump height, ground-contact volume guardrails tied to systemic/CNS readiness).
- **OpenSet v1 Import / Export (`crates/openset`):** Export any session or training plan to valid `openset.dev` v1 JSON and import Hyrox/strength plans from coaches or external tools.
- **Hands-free paced myo-reps mode:** Optional automatic burst pacing that logs reps after the set ends (avoiding tapping between 15s bursts).
- **MyoAdapt / CSV importer:** Bring existing exercise PRs and history in so day-1 e1RM estimates are immediately accurate.
- **iOS Target Activation:** Reuse 100% of `crates/*` and build the thin Swift/Metal host shims (`UNUserNotificationCenter`, `AVFoundation`, `CHHapticEngine`) on top of Rune's iOS backend.
