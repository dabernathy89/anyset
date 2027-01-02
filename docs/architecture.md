# Technical & Domain Architecture — Anyset

> Android-first native mobile app built with **Anomaly's Rune** (Rust + `wgpu`), **Cloudflare Durable Objects** (embedded SQLite sync), open-source exercise datasets, and a **Gemini Decision 2** gym equipment scanner.

---

## 1. High-Level System Architecture

```mermaid
flowchart TB
    subgraph Android["Android Native App (Anomaly Rune)"]
        UI["Rune Declarative UI<br/>(Rust + wgpu + Taffy + Parley)"]
        Engine["crates/engine<br/>(Programming, Weight-Cap, Recovery, Timer)"]
        LocalDB["Local SQLite (rusqlite)<br/>(Catalog + Workouts + Outbox)"]
        SyncClient["crates/sync<br/>(Batched Op-Log Push/Pull)"]
        KotlinShim["Thin Kotlin/JNI Host<br/>(Photo Picker, Foreground Timer, Haptics, Audio)"]

        UI <--> Engine
        Engine <--> LocalDB
        LocalDB <--> SyncClient
        UI <--> KotlinShim
    end

    subgraph CF["Cloudflare Edge"]
        Worker["Cloudflare Worker<br/>(Auth, Routing, Vision Proxy)"]
        DO["UserLiftingDO (Durable Object)<br/>(Embedded SQLite + Monotonic op_log)"]
        R2["Cloudflare R2<br/>(Optional Scan Eval Logs & DB Snapshots)"]
    end

    subgraph Gemini["Google Gemini Platform"]
        DecisionAPI["Gemini Decisions API (gemini-decision-2)<br/>Zero-Output-Token Multimodal Taxonomy"]
    end

    SyncClient <-->|"HTTPS / WebSocket<br/>(Idempotent Op Batches)"| Worker
    Worker <--> DO
    Worker <--> R2
    KotlinShim -->|"Selected Gym Photos"| Worker
    Worker -->|"Batched noul + choice Questions"| DecisionAPI
```

### Architectural Principles
1. **100% Offline-First Execution:** The workout engine (`crates/engine`), canonical exercise catalog, and user history live locally in Rust + SQLite. Zero network calls are ever needed to start, adapt, override, or log a workout.
2. **Zero-Boilerplate Cloud State via Durable Objects:** Every user maps deterministically to one `UserLiftingDO` (`env.USER_LIFTING_DO.idFromName(userId)`) with zero-latency embedded SQLite (`ctx.storage.sql`). No external Postgres, no connection poolers, no distributed locks.
3. **Pure Rust Core for Future iOS Portability:** Only thin hardware shims (Photo Picker, Foreground Notification rest timer, VibrationEffect, AudioTrack, WakeLock) live in Kotlin; 90%+ of code—UI, programming math, sync, DB—compiles directly for Android today and iOS later.

---

## 2. Anomaly's Rune: Android-First Client Architecture

### Workspace Layout (Monorepo)
```text
lifting-tool/
├── PRODUCT.md                       # Impeccable product truth
├── DESIGN.md                        # Impeccable visual & interaction system
├── crates/
│   ├── domain/                      # OpenSet-aligned types: EquipmentConstraint, Exercise, Block (all modes), SetMetric, OpLog
│   ├── openset/                     # Lossless OpenSet v1 JSON import/export adapter (openset.dev)
│   ├── catalog/                     # Build-time ETL + query layer for RepDB exercise/equipment DB
│   ├── engine/                      # Pure Rust workout generator, hybrid recovery model, weight-cap solver, cardio/plyo/conditioning planner
│   ├── storage/                     # rusqlite schema, migrations, local outbox queue
│   ├── sync/                        # HTTP/WS sync loop talking to Cloudflare Worker/DO
│   ├── vision_bridge/               # Worker `/vision/scan` client + Gemini Decision 2 precision/recall eval helpers
│   └── app/                         # Anomaly Rune UI (Option C: Field Instrument), state store, headless snapshot tests
├── android/                         # Thin Kotlin host shell (RuneActivity, TimerService, Haptics)
├── cloudflare/
│   ├── wrangler.toml                # Worker + UserLiftingDO (SQLite) + R2 bucket
│   └── src/
│       ├── index.ts                 # Auth + router + /vision/scan endpoint
│       ├── user-lifting-do.ts       # Durable Object: transactional op_log + state projection
│       └── gemini-decisions.ts      # Gemini Decision 2 canonical equipment + weight-cap query builder
├── data/
│   ├── sources/                     # Pinned snapshots of free-exercise-db, MoveKit, wger
│   └── overrides/                   # Curated biomechanics, weight-cap chains, fractional muscle weights
└── docs/
    ├── architecture.md
    ├── roadmap.md
    └── wireframes/
```

### Android Native Bridges (Kotlin ↔ Rust via JNI)
Because Rune uses a minimal Kotlin host (`RuneActivity` + `RuneView` backed by `SurfaceView` and `Choreographer`) without `winit`, we add four tightly scoped Kotlin modules bridged via `jni-sys`:

| Module | Android API | Purpose |
| --- | --- | --- |
| `TimerForegroundService` | `ForegroundService` (`specialUse` / `shortService`), `NotificationCompat`, `AlarmManager` | Keeps inter-set rest timer accurate when screen locks or user switches apps (e.g., Spotify); shows live countdown + `+15s` / `Skip` actions in notification shade. |
| `HapticsAndAudio` | `VibrationEffect` (Android 12+ primitives), `SoundPool` | Tactile confirmation on set log; distinct double-pulse + soft chime at 10s warning and 0s rest complete (respecting music ducking via `AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK`). |
| `PhotoPickerBridge` | Android Photo Picker (`PickMultipleVisualMedia`) | Lets the user pick up to 6 gym photos and sends compressed frames via `crates/vision_bridge` to Worker → Gemini Decision 2. |
| `WakeLockAndPrefs` | `FLAG_KEEP_SCREEN_ON`, `EncryptedSharedPreferences` | Optional keep-screen-on toggle during active workout; secure storage for Cloudflare auth token. |

### Headless Visual Testing with Rune
Rune's built-in headless offscreen PNG renderer lets us run automated UI snapshot tests in CI (`cargo test -p app --features headless`) against every critical state defined in `DESIGN.md`:
- Active Standard Set (with Weight-Cap badge)
- Active Superset A1/A2 + expanded "After Superset" lookahead modal
- Inter-Set Rest Timer vs. Intra-Set Cluster Rest banner
- Today Launchpad with Split Override applied

---

## 3. Adaptive Workout & Programming Engine (`crates/engine`)

All workout generation and mid-session replanning executes deterministically in Rust in `< 20 ms`.

### 3.1 Hybrid Recovery Model (Local Muscular + Systemic / Conditioning)
- **Canonical Muscle Groups (18 groups):** Chest, Upper Back, Lats, Front Delts, Side Delts, Rear Delts, Biceps, Triceps, Forearms, Quads, Hamstrings, Glutes, Calves, Adductors, Traps, Abs, Erectors, Hip Flexors.
- **Effective Sets with Fractional Credit (Per-Set Attribution):**
  - Every hard working set (`RIR ≤ 4`) is attributed via `workout_sets.exercise_id` (not the parent block), logging `1.0` set to that set's primary muscle(s) and `0.5` (or exercise-specific fractional weight) to secondary synergists (e.g., DB Chest Press = `1.0` Chest, `0.5` Triceps, `0.5` Front Delts).
  - **Myo-Rep Rounds:** The opening set credits the whole round as `1.0` set. Its `myo_mini` burst rows add no weekly volume or fatigue. Set counts, session volume and e1RM trends skip them too.
  - **Volume Caps:** The per-session cap applies to every muscle contributing `≥ 0.45` per set. The weekly-target cutoff applies only to an exercise's primary muscles, so a helper that is done for the week never blocks an undertrained primary.
  - **Mid-Block Swaps:** Because attribution and e1RM updates run per logged set, swapping exercises mid-block (e.g., Set 1 `DB Chest Press` → Sets 2–4 `DB Floor Press`) keeps the `SET 2 OF 4` UI continuous while crediting exact muscle stimulus and progression history to each exercise separately.
  - **Weekly Window:** Weekly sets cover today and the previous six days in local time, so last week's workout on the same weekday is never counted. Fatigue still decays by exact hours.
- **Cardio, Plyometrics & Conditioning Fatigue Coupling:**
  - Cardio, plyometric, and conditioning blocks compute both a **Systemic / Aerobic Load** (duration × RPE/zone multiplier, e.g., Zone 2 run vs. threshold intervals vs. hybrid race simulations such as Hyrox) and **Local Muscular Fatigue Contribution** (e.g., heavy Sled Push & Sandbag Lunges add substantial Quad/Glute/Calf fatigue; SkiErg adds Lat/Tricep/Core fatigue; Burpee Broad Jumps & Box Jumps add CNS/eccentric impact load).
  - Local fatigue depends on total minutes, not on how many sets were logged: five 1-minute rows count the same as one 5-minute row. It levels off at 0.7 for long efforts, and a set with no logged time counts as 3 minutes.
  - This prevents scheduling collisions automatically — e.g., after a heavy lower-body conditioning session, the recommender naturally biases toward Upper Body or Zone 2 aerobic recovery the next day instead of heavy Back Squats, and gates high-impact plyo primers when legs or systemic readiness are depleted.
- **Exponential Readiness / Fatigue Decay:**
  - Each muscle maintains a **Readiness Score** $R_m \in [0, 1]$ computed from recent lifting + station stimulus load decaying over its baseline recovery window (e.g., 36h for delts/biceps/calves, 48–72h for quads/hamstrings/chest/back), paired with a **Systemic Readiness** score $R_{\text{sys}} \in [0, 1]$ that caps high-CNS plyometrics/heavy compounds when acutely depleted.
  - **Due Score** combines recovery readiness + weekly volume deficit:
    $$\text{Due}_m = R_m \cdot \max\left(0,\ \text{TargetWeeklySets}_m - \text{CompletedRolling7dSets}_m\right) \cdot \text{PriorityWeight}_m$$
  - Users can optionally mark 1–3 **Specialization Muscles** (`PriorityWeight = 1.4`, plus 4 sets on the weekly target; the saved target is unchanged, and session caps still apply) and/or a **Hybrid Conditioning Goal Profile** (balancing weekly strength volume with target weekly running/erg/station sessions, such as Hyrox race prep).

### 3.2 OpenSet-Aligned Execution Modes & Hybrid Blocks (`openset.dev`)
To support both traditional progressive overload and cardio/plyometric/conditioning workouts with **zero schema rewrites** — and lossless **OpenSet v1 JSON import/export** (`crates/openset`) — our block model adopts OpenSet's execution modes natively:
- **Strength / Hypertrophy modes:** `sequential`, `superset`, `cluster` (myo-reps / rest-pause / cluster sets).
- **Cardio / Conditioning / Plyo modes:** `circuit`, `interval` (e.g., `8 × 400m @ threshold, 90s rest`), `emom`, `amrap`, `for_time` (e.g., compromised-running blocks like `1000m Run → 50m Sled Push → 1000m Run → 1000m SkiErg`).
- **Multi-axis set metrics:** Each `workout_sets` row carries optional typed metrics (`weight_lb`, `reps`, `rir`, `rpe`, `distance_m`, `duration_sec`, `pace_sec_per_km`, `watts`, `calories`) so a strength set, a 1000m SkiErg split, a 50m Sled Push at 335 lb, and a 24" Box Jump set all serialize cleanly to both local/DO SQLite and OpenSet v1 JSON.

### 3.2 "Recommend, Never Force" Split Synthesis & Overrides
1. **Default Recommendation:** The engine evaluates `Due_m` across all muscles, checks recent session splits (avoiding back-to-back identical splits unless requested), and proposes the highest-value split (e.g., `Lower Body`, `Upper Body`, `Push`, `Pull`, `Full Body`).
2. **Instant Split Override:** If the app recommends `Lower Body` and the user taps `Full Body` (or selects custom muscles):
   - The engine **never blocks or scolds**.
   - It re-ranks exercises to hit the highest-`Due` muscles matching the chosen split while respecting a configurable **Fatigue Guardrail** (e.g., if Quads are at 35% readiness from yesterday, it still includes lower-body work if the user picked Full Body, biasing toward recovered posterior chain/hamstrings or lighter stimulus rather than junk volume).
   - Completing the overridden session naturally updates each muscle's readiness and rolling 7-day volume, so **tomorrow's recommendation automatically adapts** without manual calendar rescheduling.

**Training plan (optional, opened from Today or Settings):** a goal (build muscle, or lift and condition), lifting days per week and, for the mixed goal, conditioning days per week (`crates/engine/src/schedule.rs`). It only changes the recommendation, never an override.
   - With no number set, lifting days are counted from the past week: today plus the lifting days already in it. So a new user starts with Full Body and moves to splits after training a fourth day.
   - Splits follow recovery and weekly deficits. Small muscles that mostly get helper work (calves, forearms, traps and similar) count a quarter toward that choice, since they would otherwise always look overdue.
   - At three or fewer lifting days, lifting days are Full Body. The mixed goal assumes three when no number is set.
   - The mixed goal spreads conditioning days between lifting days, counting the last seven calendar days. A short finisher after lifting doesn't count as one. The custom workout library also offers a ready-made Station Workout that alternates running with the gym's stations.
   - A recommended split has to fill most of the time with its own muscles. If it can't, because the gym or this week's targets leave too little to train, the app recommends the split with the most useful work instead, usually Full Body. A split the user picks still fills the whole time budget.

### 3.3 Time-Budget Packing Algorithm
Given `target_minutes` (e.g., 20, 30, 45, 60, 75, 90) and optional toggles (`include_warmup`, `include_plyo`, `include_cardio`, `include_stretch`):
1. Reserve `warmup_mins` (5–7 min if enabled), `plyo_mins` (6–8 min primer before main lifting while CNS is fresh, gated by readiness), `cardio_mins` (8–12 min conditioning finisher after lifting), and `stretch_mins` (4–6 min if enabled).
2. Estimate per-set time budget: `set_duration_sec` (~40s) + `rest_sec` (90–180s for heavy compounds, 60–90s for isolations) + `transition_sec` (45s between exercises).
3. Select exercises greedily by `Due_m` × `equipment_compatibility` × `user_preference` (respecting pinned favorites & disliked/injury-excluded exercises).
4. **Automatic Superset Compression (when time-constrained or enabled):** Pair antagonist or non-overlapping exercises (`A1: DB Chest Press` + `A2: Chest-Supported DB Row`) sharing the same station/equipment where possible, cutting effective rest per set by ~40% while preserving local muscle recovery. Squats and hinges are never paired automatically because they share the glutes, hamstrings and lower back; a leg extension with a leg curl can be. Custom workouts allow any pair.
5. **Complete Exercise Early (Mid-Session Control):** Rather than an opaque global set-trimmer, lifters can mark any active exercise or superset **Complete early** (keeping all logged sets for volume/progression, skipping remaining unlogged sets without recording failures) to advance directly to the next block and immediately recalculate finish time.

**Conditioning days** are built separately (`crates/engine/src/conditioning.rs`). Stations come only from a curated list of runs, ergs, sled, carries, wall balls, lunges, burpees and similar, plus cardio the user created. Each workout has a run or erg when one is available, and one of each with about an hour. The other slots go to the stations done longest ago. A favorite station is picked more often on Conditioning days but never becomes a main lift on a lifting day.

### 3.4 Progression & Location Equipment Constraint Engine
Every location stores a structured **Equipment Inventory** where each item carries a typed physical constraint model (not just a single max weight):
```rust
pub enum EquipmentConstraint {
    /// Fixed rack or adjustable pair/single (dumbbells, kettlebells)
    FreeWeight {
        per_hand: bool,
        min_lb: f32,
        max_lb: f32,
        increment_lb: f32,
        discrete_lb: Option<Vec<f32>>, // overrides min/max/inc for irregular sets
    },
    /// Olympic/EZ/Trap bar + plate inventory or quick max cap
    PlateLoaded {
        bar_weight_lb: f32,
        max_total_lb: Option<f32>,
        smallest_plate_pair_lb: f32,   // e.g. 5.0 total (two 2.5 lb plates) or 2.5 (micro-plates)
        plate_pairs: Option<Vec<(f32, u8)>>,
    },
    /// Cable column / functional trainer / selectorized machine
    SelectorizedStack {
        min_lb: f32,
        max_lb: f32,
        increment_lb: f32,
        add_on_pin_lb: Option<f32>,    // e.g. Some(5.0)
        pulley_ratio: PulleyRatio,     // OneToOne | TwoToOne
    },
    /// Resistance bands defined by actual resistance weight (color is purely an optional tag)
    ResistanceBands {
        bands: Vec<BandSpec>,          // { id, effective_lb, min_lb?, max_lb?, color_tag?, count }
        allow_stacking: bool,          // combine multiple bands e.g. 15 + 35 = 50 lb
        uses: BandUses,                // standalone | assistance (pull-ups/dips) | accommodating
    },
    /// Bench, rack, pull-up bar, dip station, attachments
    Station {
        supports_added_weight: bool,
        max_added_weight_lb: Option<f32>,
    },
}
```
This lets the engine accurately prescribe band-assisted pull-ups by actual pounds of assistance (e.g., `35 lb band` → `15 lb band` → `bodyweight`), calculate exact effective resistance on a `2:1` cable stack, and avoid impossible dumbbell or plate loads.

#### Worked Example: Home Gym 55 lb/Hand (110 lb Total) Dumbbell Cap on Chest Press
Suppose the lifter's current estimated 1RM on Flat DB Chest Press is `182 lb` total (`91 lb/hand`, e.g., at the commercial gym they press `65 lb/hand × 10 @ 2 RIR`, i.e., `130 lb total`). Today they train at **Home Gym**, where dumbbells are capped at `55 lb/hand` (`110 lb total`). The engine stores total load internally and **displays per-hand load (`55 lb each`) everywhere in the UI** to match what is stamped on the dumbbell.

1. **Compute Uncapped Target:** For a standard hypertrophy target of `8–12 reps @ 2 RIR`, uncapped target load $\approx 65\text{ lb each}$ (`130 lb total`).
2. **Detect Cap Violation:** `130 lb > location.max_weight_lb (110 lb total / 55 lb each)`.
3. **Apply Deterministic Adaptation Ladder (transparent to user via chalk cap line + `MAX` stepper button):**
   - **Step 1 — Rep-Range Expansion (Default up to 20 reps):**
     Using an Epley inverse load-rep curve adjusted for target `2 RIR`, `55 lb each` (`110 lb total`) corresponds to **`15–17 reps @ 2 RIR`** to achieve equivalent hypertrophic stimulus (effective mechanical tension near failure is equivalent across 5–30 reps when RIR is matched).
     - UI shows: `55 LB EACH HAND` | `15–17 REPS, LEAVE 2` with the chalk note: `Capped at 55s: 8–12 became 15–17`.
   - **Step 2 — Density / Mechanical Intensity Modifiers (if projected reps = 21–25):**
     Offer/preselect a structured modifier that keeps rep counts crisp and time-efficient:
     - **Paused / 3-1-1-0 Tempo** (static cue under rep target + optional haptic metronome; never a countdown timer), or
     - **Myo-Reps / Rest-Pause / Clusters** (1 opening set to 1–2 RIR, followed by 15s **short pauses** and 3–5 rep bursts — surfaced with the `96sp` Amber Short Pause screen + second pips!).
   - **Step 3 — Biomechanical Harder Variation (if projected reps > 25 or user prefers heavier feel):**
     Follow the exercise's curated `cap_escalation_chain` (e.g., `Flat DB Press` → `Incline DB Press` → `Single-Arm DB Press` → `Deficit Weighted Push-Up` → `DB Squeeze Press`) and offer a 1-tap swap row: *"Too easy? Single-arm press >"*.
4. **Cross-Location Progression Continuity:**
   All logged sets update the exercise's underlying **e1RM / strength index** normalized by RIR, so progress made doing `55 lb each × 16 @ 1 RIR` at home seamlessly carries over to prescribing `67.5–70 lb each × 9–10 @ 2 RIR` back at the commercial gym.
   - **First-time loads:** bodyweight lifts start with nothing added. Other lifts get a cautious guess (marked `~`), scaled from related lifts the user has logged or started light for a new lifter. The first logged set replaces the guess for the rest of that exercise.
   - **Working strength:** suggested loads use the best e1RM from the 28 days up to the exercise's latest session. Older peaks count only as PRs, and myo-rep mini-bursts never count.
   - **Re-acclimation after time off:** once an exercise has gone more than 14 days without a session, its load is reduced gradually (−5% at 3 weeks, −10% at 5, −15% at 7 or more). Today shows a banner after 15 days with no training, with **Use Full Load** to skip the reduction.

### 3.5 Optional Warm-Up & Stretching Modules
- **Smart Warm-Up (Toggleable per session; budgeted *inside* total duration):**
  - *General/Mobility (2–3 min):* 2–3 dynamic drills mapped to the session's primary joints (e.g., thoracic rotations + band pull-aparts for Upper; hip 90/90s + goblet squat hold for Lower).
  - *Exercise-Specific Ramp Sets:* Auto-calculated ONLY for the first compound exercise per movement pattern (`50% × 8 straight on`, `75% × 4 rest 45s`, and `90% × 1–2 rest 60s` — **automatically dropping the 90% ramp set when working sets are ≥ 15 reps**, such as weight-capped sets). Rounded cleanly to the location's per-hand increment and excluded from effective working set volume.
- **Post-Workout Stretching (Toggleable per session):**
  - 3–4 static stretches (30–45s per side) auto-selected from the muscles actually trained during the session, with a lightweight guided countdown timer.

---

## 4. Open-Source Exercise & Equipment Database Strategy

We adopt **`RepDB/exercise-dataset`** (Free Tier) as our **primary catalog & visual asset source**, paired with `MoveKit` for supplemental movement-pattern aliases:

| Source | License / Format | Role & Guardrails |
| --- | --- | --- |
| **`RepDB/exercise-dataset`** *(Primary)* | **RepDB Free Tier License** — Free for personal & commercial in-app use with visible attribution (*"Exercise data by RepDB (repdb.co)"* in Settings/About + README) | **~708 exercises** (`exercises.json` / `exercises.csv`) covering strength, stretching, and mobility; **uniform 512×512 WebP illustrations** (`<id>-start.webp` + `<id>-peak.webp` for lifts, single image for stretches); plus **companion equipment icons & target muscle heatmaps** in one consistent visual style. **Guardrails:** Do not re-host as a raw public API/dataset and **never use RepDB images to train ML/vision models**. |
| **`movekit/exercise-database`** *(Supplemental)* | Open JSON/CSV (JSON Schema 2020-12) | Cross-reference for movement pattern tags (`horizontal_push`, `vertical_pull`, `hinge`, `squat`, `carry`) and exercise search aliases. |
| **User's Own Gym Scan Photos** | User-owned local / private R2 | Optional per-location thumbnail override in Equipment Manager so Home Gym displays *your* actual dumbbells, bench, and bands. |

> **Why RepDB Free Tier fits here:** Instead of stitching together mismatched photos or navigating `free-exercise-db`'s unclear image copyrights, RepDB gives us 708 exercises, start/peak WebP form visuals, stretch visuals, muscle heatmaps, and equipment graphics in one clean offline bundle—requiring only a clean attribution line in Settings/About and README. (Optionally upgradeable later to RepDB Standard if 1024px / looping WebPs / no-attribution are ever desired.)

### Custom Enrichment Layer (`data/overrides/enrichment.toml`)
On top of `RepDB/exercise-dataset`, our build-time ETL (`crates/catalog`) attaches structured programming metadata keyed by RepDB exercise slug:
- `fractional_muscles`: exact primary (`1.0`) and secondary (`0.5` / `0.25`) weights mapped to our 18 canonical muscle groups.
- `equipment_any_of` / `equipment_all_of`: maps RepDB's equipment field to our ~48 canonical `equipment_id`s (and typed `EquipmentConstraint` models).
- `load_model`: `per_hand_pair`, `barbell_total`, `cable_stack`, `machine_plate_loaded`, `resistance_band`, `bodyweight_assisted_or_weighted`, `unilateral`.
- `cap_escalation_chain`: ordered slugs of harder variations when weight-capped.
- `default_rep_range`, `default_rest_sec`, `fatigue_cost` (low/med/high), and `warmup_eligible: bool`.

Compiled into a read-only bundled SQLite seed (`catalog_v1.sqlite`) + compressed WebP asset pack (bundled in APK or lazy-cached from private R2).

---

## 5. Gym Equipment Vision Pipeline (Gemini Decision 2)

Mapping a gym by manually tapping 30+ checkboxes is tedious. Anyset sends 1–6 user-selected gym photos in a single pass to **Gemini Decision 2** (`gemini-decision-2`) via the Cloudflare Worker `/vision/scan` endpoint for fast, calibrated closed-set equipment detection.

### 5.1 Canonical Equipment Taxonomy (~56 Equipment IDs)
Grouped into clean categories (including cardio, plyometrics & conditioning gear already present in RepDB!):
- **Free Weights:** Dumbbells (fixed rack / adjustable), Olympic Barbell, EZ Curl Bar, Trap/Hex Bar, Kettlebells, Weight Plates + Micro-plates.
- **Racks & Benches:** Flat Bench, Adjustable Incline/Decline Bench, Power Rack / Squat Stand, Smith Machine, Dip Station, Pull-Up Bar, Preacher Bench, Roman Chair / Back Extension.
- **Cables & Functional:** Dual Cable Crossover / Functional Trainer, Lat Pulldown, Seated Cable Row, Cable Attachments (rope, straight bar, V-bar, single handle, ankle strap).
- **Plate-Loaded & Selectorized Machines:** Leg Press, Hack Squat, Leg Extension, Seated/Lying Leg Curl, Calf Raise, Hip Thrust / Abductor-Adductor, Chest Press, Pec Deck / Fly, Chest-Supported Row, Shoulder Press, Lateral Raise Machine, Assisted Pull-Up/Dip.
- **Cardio, Plyo & Conditioning Stations:** Sled + Turf (empty weight + max plates), SkiErg, RowErg, Air/Assault Bike, Treadmill / Outdoor Track, Wall Ball (exact ball weights e.g. `14 / 20 lb`), Sandbag (exact bag weights e.g. `22 / 44 / 66 lb`), Plyo Box (heights e.g. `20 / 24 / 30 in`), Battle Rope, Jump Rope.
- **Bands & Accessories:** Resistance Bands (weighted & stackable), Suspension Trainer (TRX), Lifting Straps/Belt, Landmine Attachment.

### 5.2 Gemini Decisions API (`gemini-decision-2`) Single-Pass Classification
Why **Gemini Decision 2** is a uniquely great fit here:
- **Zero output tokens, ultra-low latency & cost:** We send the 4–8 keyframes (or short 10s compressed clip) **once** as shared multimodal input and evaluate **~60–80 closed-set questions in a single pass**!
- **Calibrated probabilities (not hallucinated JSON):** Every equipment item gets a real probability $p \in [0, 1]$ so the UI routes decisions cleanly.

#### Example Single-Pass Gemini Decision 2 Query Payload (Cloudflare Worker)
```typescript
// cloudflare/src/gemini-decisions.ts
const result = await genai.decisions.create({
  model: "gemini-decision-2",
  input: keyframeMediaParts, // 4-8 compressed gym keyframes or short walkaround clip
  questions: {
    // 1. Presence checks (noul = yes/no with calibrated probability)
    has_adjustable_bench: {
      type: "noul",
      instructions: "Is an adjustable incline/decline weight bench clearly visible?"
    },
    has_dumbbells: {
      type: "noul",
      instructions: "Are dumbbells (fixed rack or adjustable pairs) visible?"
    },
    has_power_rack: {
      type: "noul",
      instructions: "Is a squat rack, half rack, or power cage visible?"
    },
    has_cable_crossover: {
      type: "noul",
      instructions: "Is a cable pulley machine, functional trainer, or lat pulldown visible?"
    },
    // ... (~48 canonical equipment noul questions in the same single pass!)

    // 2. Weight-cap & equipment-style estimation (choice = single-select with per-option probs)
    dumbbell_max_tier: {
      type: "choice",
      instructions: "If dumbbells are visible, estimate the maximum weight per single dumbbell based on rack size/labels/adjustable dial type.",
      criteria: {
        none: "No dumbbells visible",
        up_to_30lb: "Light rack or compact adjustable set maxing around 25-30 lb per hand",
        up_to_55lb: "Home adjustable set (e.g. PowerBlock/Bowflex/Nuobell) or small rack maxing ~50-55 lb per hand",
        up_to_80lb: "Medium rack or heavy adjustable set maxing ~75-80 lb per hand",
        over_80lb: "Full commercial dumbbell rack going to 90-100+ lb per hand",
        uncertain: "Dumbbells visible but max weight cannot be estimated"
      }
    },
    gym_environment_class: {
      type: "choice",
      instructions: "Classify the overall gym environment.",
      criteria: {
        home_minimal: "Home/garage gym with limited free weights or compact gear",
        hotel_apartment: "Hotel or apartment fitness center (light DBs, 1-2 multi-gyms)",
        commercial_full: "Full commercial gym with racks, full DB run, and dedicated machines"
      }
    }
  }
});
```

### 5.3 Confidence-Tiered Confirmation UI & Evaluation Harness
- **Auto-Checked (`p ≥ 0.85`):** Green check, collapsed into "Detected (12)" summary so the user doesn't waste time tapping obvious items.
- **Quick Confirm (`0.35 ≤ p < 0.85`):** Surfaced prominently in a "Did we spot these?" horizontal chip strip for 1-tap Yes/No.
- **Weight-Cap Pre-Fill:** If `dumbbell_max_tier` predicts `up_to_55lb` (`p ≥ 0.6`), pre-fills `110 lb total (55 lb/hand)` with a prominent quick-adjust stepper so the lifter confirms exact cap in 1 tap.
- **Evaluation Harness:** Optionally store anonymized scan results `(decision_probs, user_confirmed_truth, latency_ms)` locally/in R2 (opt-in, off by default) to measure `gemini-decision-2` precision/recall across gym types and tune probability thresholds.

---

## 6. Cloudflare Durable Objects Architecture & Offline Sync

### 6.1 Sync Topology
- **Client (`crates/storage` + `crates/sync`):**
  - Every UI mutation writes atomically to local SQLite domain tables **and** appends a serialized domain event to `local_outbox` with a UUIDv7 `op_id`.
  - Deletes are ordinary ops (`action: "delete"`, payload `{ "id": … }`), one per row. Neither side cascades, so deleting a session queues its sets, then its blocks, then the session.
  - The server returns a device's own ops too. While a row has a local change in the outbox, pulled ops for that row are skipped, because the server will order the local change after them.
  - **Joining:** the first sync with a server and user only pulls. Once caught up, the device queues the local rows the server has never heard of, then pushes. First-run sample data is never queued directly, so a new device can't overwrite real data. Switching server or user starts a new join.
  - One sync repeats `/sync` until the outbox is empty and the last page is not full (500 ops).
  - A pulled op that can't be applied is kept in the local `unapplied_ops` table with the reason, and sync carries on.
  - Sync runs on: app foreground, workout completion, equipment change, and debounced background flush (every 15s during an active workout if online).
- **Cloudflare Worker (`cloudflare/src/index.ts`):**
  - Checks the `API_AUTH_TOKEN` bearer token, and refuses every request except `/health` if that secret is not set.
  - Routes `/sync` and `/snapshot` to `env.USER_LIFTING_DO.get(env.USER_LIFTING_DO.idFromName(userId))`.
  - Routes `/vision/scan` to the Gemini Decisions API worker handler (keeps API key strictly server-side, never bundled in the APK).
- **Durable Object (`UserLiftingDO`):**
  - Uses Cloudflare's **SQLite-backed Durable Objects** (`new_sqlite_classes = ["UserLiftingDO"]`).
  - Processes `POST /sync` inside `ctx.storage.transactionSync(...)`:
    1. Deduplicates incoming ops by `op_id`.
    2. Appends new ops to `op_log` with monotonically increasing `seq` (`INTEGER PRIMARY KEY AUTOINCREMENT`).
    3. Projects mutations into materialized DO SQLite tables (enabling fast snapshots and future web/analytics views).
    4. Returns all `op_log` entries with `seq > client.last_seq` plus `latest_seq`.
  - Supports **WebSocket Hibernation API** later if real-time multi-device sync (e.g., tablet + phone) is ever desired, at near-zero idle cost.
- **Snapshots & Media (Cloudflare R2):**
  - Periodic compressed SQLite snapshots for instant restore on a brand-new phone without replaying 50,000 ops.
  - Optional encrypted storage of gym scan keyframes for the vision experiment harness.

### 6.2 Core SQLite Schema (Shared Local & DO Projection)

```sql
-- 1. Locations & Equipment Inventory (with Weight Caps)
CREATE TABLE locations (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,                  -- "Home Gym", "Lifetime Fitness"
  kind TEXT NOT NULL,                  -- home | commercial | hotel | custom
  is_default INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL
);

CREATE TABLE location_equipment (
  location_id TEXT NOT NULL REFERENCES locations(id) ON DELETE CASCADE,
  equipment_id TEXT NOT NULL,          -- Canonical taxonomy ID e.g. "dumbbell_pair", "resistance_bands"
  available INTEGER NOT NULL DEFAULT 1,
  load_model TEXT NOT NULL,            -- free_weight | plate_loaded | selectorized_stack | resistance_bands | station
  constraint_json TEXT NOT NULL,       -- Typed JSON: ranges/discrete weights, plates, pulley ratio, or band weights [{effective_lb, min_lb, max_lb, color_tag, count}]
  custom_photo_uri TEXT,               -- Optional user-captured crop from gym scan (local/R2)
  notes TEXT,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (location_id, equipment_id)
);

-- 2. Muscle Volume Targets & Preferences
CREATE TABLE muscle_targets (
  muscle_id TEXT PRIMARY KEY,          -- "chest", "quads", "lats", ...
  weekly_min_sets REAL NOT NULL,
  weekly_target_sets REAL NOT NULL,
  priority_weight REAL NOT NULL DEFAULT 1.0, -- 1.4 for specialization
  recovery_hours REAL NOT NULL DEFAULT 48.0,
  updated_at INTEGER NOT NULL
);

-- 3. Workout Sessions, Blocks (Standard & Superset), and Logged Sets
CREATE TABLE workout_sessions (
  id TEXT PRIMARY KEY,
  location_id TEXT NOT NULL REFERENCES locations(id),
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  target_duration_min INTEGER NOT NULL,
  recommended_split TEXT NOT NULL,     -- e.g. "lower"
  chosen_split TEXT NOT NULL,          -- e.g. "full_body" (tracks overrides!)
  include_warmup INTEGER NOT NULL DEFAULT 1,
  include_plyo INTEGER NOT NULL DEFAULT 0,
  include_cardio INTEGER NOT NULL DEFAULT 0,
  include_stretch INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL                 -- planned | active | completed | abandoned
);

CREATE TABLE exercise_blocks (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES workout_sessions(id) ON DELETE CASCADE,
  block_order INTEGER NOT NULL,
  execution_mode TEXT NOT NULL,        -- OpenSet-aligned: sequential | superset | cluster | circuit | interval | emom | amrap | for_time | warmup | stretch
  group_label TEXT,                    -- e.g. "A", "B" for supersets / circuits / conditioning stations
  group_slot INTEGER,                  -- 1 (A1), 2 (A2), ...
  transition_sec INTEGER,              -- NULL = straight in; e.g. 15s station change
  planned_exercise_id TEXT NOT NULL,   -- Current/planned exercise for remaining sets in this block
  cap_adaptation_json TEXT,            -- e.g. {"capped_per_hand_lb":55,"strategy":"rep_expand","target_range":[15,17]}
  tempo_cue TEXT,                      -- e.g. "3-1-1-0" (static cue, never a countdown timer)
  burst_target_count INTEGER,          -- e.g. 3 for myo-reps / cluster sets
  block_time_cap_sec INTEGER,          -- For EMOM / AMRAP / FOR_TIME blocks
  rest_between_sets_sec INTEGER NOT NULL,
  intra_set_rest_sec INTEGER           -- NULL unless cluster/myo-rep/rest-pause
);

CREATE TABLE workout_sets (
  id TEXT PRIMARY KEY,
  block_id TEXT NOT NULL REFERENCES exercise_blocks(id) ON DELETE CASCADE,
  exercise_id TEXT NOT NULL,           -- Actual exercise performed on this set (enables clean mid-block swaps!)
  set_index INTEGER NOT NULL,
  set_kind TEXT NOT NULL,              -- warmup | working | drop | myo_mini | cluster | interval | station
  -- Strength targets & actuals
  target_weight_lb REAL,
  target_reps_min INTEGER,
  target_reps_max INTEGER,
  target_rir REAL,
  actual_weight_lb REAL,
  actual_reps INTEGER,
  actual_rir REAL,
  -- Conditioning / Plyo / Cardio targets & actuals (OpenSet dimensions)
  target_distance_m REAL,
  target_duration_sec REAL,
  target_pace_sec_per_km REAL,
  actual_distance_m REAL,
  actual_duration_sec REAL,
  actual_pace_sec_per_km REAL,
  actual_watts REAL,
  actual_calories REAL,
  actual_rpe REAL,
  actual_rest_sec INTEGER,
  completed_at INTEGER
);

-- 4. Offline-First Sync Log (Local Outbox & DO op_log)
CREATE TABLE op_log (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  op_id TEXT UNIQUE NOT NULL,
  client_id TEXT NOT NULL,
  entity_type TEXT NOT NULL,
  action TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
```

---

## 7. Key Technical Risks & Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| **Anomaly Rune is pre-release on Android** | Missing high-level mobile widgets (camera view, bottom sheets, system notifications) or API churn. | Pin exact Rune Git rev in `Cargo.toml`; isolate all UI primitives behind `crates/app/src/components/` and keep all domain logic in pure Rust crates (`engine`, `storage`, `sync`) completely decoupled from Rune. |
| **Background Rest Timer killed by Android Doze / OEM battery savers** | Lifter misses rest end while phone is locked. | Run rest timer via Kotlin `ForegroundService` with monotonic `SystemClock.elapsedRealtime()` end-timestamp (never tick counters in suspended UI thread). |
| **Vision false positives in cluttered gyms** | Partial occlusions or background gear in wide gym photos. | Surface **Gemini Decision 2** (`gemini-decision-2`) calibrated probabilities in 3 tiers (`Auto-Added p≥0.85`, `Verify 0.35–0.85`, `Not Seen`) with 1-tap user confirmation before saving. |
| **Open-source dataset inconsistencies** | Duplicate exercises, missing fractional muscles, or vague equipment names across `free-exercise-db` / `MoveKit`. | Build deterministic compile-time validation tests in `crates/catalog` verifying every exercise maps to valid canonical `equipment_id`s, valid `muscle_id`s, and a valid `load_model`. |
