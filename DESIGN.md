# DESIGN.md — Anyset Design System (Field Instrument)

> Locked visual identity, layout rules, typography, color tokens, and Impeccable anti-slop guardrails for **Anyset**, targeting **Anomaly's Rune** (`wgpu` + Taffy Flexbox/Grid + Parley/HarfRust/skrifa) on Android first.

## 1. Surface Mode & Locked Visual World

- **Impeccable Surface Mode:** `Operate` (instrument-grade product surface). Every pixel serves physical execution, spatial clarity, and rapid state comprehension.
- **Locked Visual World — Option C: "Field Instrument" (Tactile Gym Hardware):**
  - *References:* Teenage Engineering tactile keycaps, Garmin Tactix / rugged athletic stopwatches, calibrated gym timers.
  - Deep matte charcoal-olive slabs (`#121514` / `#1B201E`), physical keycap buttons with a crisp `2px` bottom lip that travel `2px` down when pressed (and stay visibly depressed when selected), recessed dark telemetry windows for numbers, segmented recovery gauges, micro-tick section dividers, and warm bone-white faceplates for RepDB visual assets.
  - Naturally spans both **progressive overload lifting** and **cardio / plyometrics / conditioning execution** (EMOM, FOR_TIME, sled/erg timers) in one cohesive physical-instrument aesthetic.
  - Optional future daylight companion theme ("Chalk & Paper") shares the exact same component geometry and semantic tokens.

---

## 2. Anti-Slop Guardrails (Impeccable Enforcement)

1. **No AI-slop gradients:** Zero purple-to-blue gradients, neon glow halos, glassmorphism blur cards, or decorative mesh backgrounds. Depth comes strictly from matte slab steps, recessed numeric windows, hairline borders, and tactile `2px` keycap lips (all 120Hz-native in Rune `wgpu`).
2. **No equal-weight card soup:** One unmistakable focal anchor per screen (Load & Reps on Active Set; `96sp` countdown on Rest/Interval; Session Title + Start CTA on Today).
3. **Tabular numerals everywhere:** Strict `tnum` monospace figures (`Space Mono`) so timers, paces, distances, and weights never jitter horizontally.
4. **No decorative icons or emoji clutter:** Icons only where they compress recognition faster than a word (plate-stop cap icon, superset rail, camera scan, History/Settings).
5. **No hidden critical state:** Persistent Up Next dock and mid-screen Lookahead sheet ensure you always see what comes next without losing the active set or running timer.

---

## 3. Color System (Field Instrument Palette)

All primary workout numeral pairs meet **WCAG AAA (7:1+)**; secondary labels meet **WCAG AA (4.5:1+)**.

| Token | Hex | Role |
| --- | --- | --- |
| `--bg-canvas` | `#121514` | Primary matte charcoal-olive viewport canvas |
| `--bg-slab` | `#1B201E` | Brushed elevated instrument slabs, dock, sheets |
| `--bg-recess` | `#0C0E0D` | Recessed numeric telemetry wells (load/reps, timers, gauges) |
| `--bg-keycap` | `#252B28` | Unpressed tactile keycap surface |
| `--bg-keycap-lip` | `#090B0A` | `2px` physical bottom lip beneath keycaps (collapses on press/active) |
| `--border-hairline` | `#2F3733` | `1dp` structural dividers and tick-mark tracks |
| `--bg-faceplate` | `#E8E4DA` | Warm bone faceplate framing RepDB equipment photos & exercise illustrations |
| `--text-primary` | `#F0EDE6` | Warm bone white — primary numerals, exercise titles, active targets |
| `--text-secondary` | `#9CA6A0` | Metadata, RIR labels, logged set history |
| `--text-muted` | `#636E68` | Non-text use only (inactive borders, empty gauge pips; never text) |
| `--accent-action` | `#FF5A1F` | **Safety Orange** — Primary CTA (`LOG SET`, `START`), active set/interval segment |
| `--accent-rest` | `#2DD4BF` | **Signal Teal** — Long rest (inter-set / inter-interval) band, countdown, continuous bar |
| `--accent-pause` | `#FACC15` | **Solar Yellow** — Short pause (myo-reps / clusters / rest-pause) band and second pips |
| `--accent-superset` | `#C084FC` | **Superset / Station Link** — Strictly a `3dp` vertical rail joining paired blocks (A1/A2 or Run + Station) |
| `--state-ready` | `#34D399` | Muscle recovered / high-confidence vision detection (`p ≥ 0.85`) |
| `--state-fatigued` | `#F87171` | Fatigued muscle / destructive cancel (never rest overrun — overrun counts up in bone white) |

> **Weight-Cap Marker:** Uses bone `--text-primary` with a plate-stop icon inside the `Info` sheet and `MAX` on the weight stepper keycap (zero separate gold accent, avoiding collision with Solar Yellow short pauses).

### Semantic State Rule
At any moment during a workout, **only one semantic accent fills a large area**:
- **Active set / work interval:** Safety Orange (`#FF5A1F`) on the primary CTA keycap and active rail segment.
- **Long rest (between sets / intervals):** Solid Signal Teal (`#2DD4BF`) band with dark ink text + `96sp` `mm:ss` countdown + continuous progress bar.
- **Short pause (inside a set — myo-reps / clusters):** Solid Solar Yellow (`#FACC15`) band with dark ink text + `96sp` seconds-only countdown + individual second pips while the exercise header and divided rail stay visible above it.
- **Reduced motion respected:** Nothing pulses continuously.

---

## 4. Typography Scale (Parley / HarfRust / skrifa on Rune)

- **Display & UI Sans:** `DM Sans` (bundled TTF/OTF in Rune assets for deterministic OEM rendering).
- **Numerals & Telemetry:** `Space Mono` with `tnum` (tabular figures) for all loads, reps, RIR, distances, paces, and timers.

| Token | Size / Weight | Line Height | Usage |
| --- | --- | --- | --- |
| `--type-timer-hero` | `96sp` Bold Mono | `1.0` | Inter-set rest (`1:24`), short pause (`9`), or live cardio/interval clock |
| `--type-load-hero` | `56sp` Bold Mono | `1.0` | Two-column primary targets (`55` LB EACH HAND \| `15–17` REPS, or `1000m` \| `3:55 /km`) |
| `--type-screen-title` | `24sp` SemiBold Sans | `1.2` | Active exercise / station name, Today header |
| `--type-counter` | `20sp` SemiBold Sans | `1.2` | Set, round, or interval counter (`SET 2 OF 4`, `ROUND 2 OF 3`, `INTERVAL 4 OF 8`) |
| `--type-section` | `16sp` SemiBold Sans | `1.3` | Up Next dock title, sheet headings |
| `--type-body` | `14sp` Regular Sans | `1.45` | Cues, equipment constraints, swap descriptions (minimum size on workout screens) |
| `--type-label` | `14sp` SemiBold Mono Uppercase | `1.2` | Workout telemetry labels (`LB EACH HAND`, `REPS · 2 RIR`, `SHORT PAUSE`, `PACE /500M`) |

---

## 5. Layout, Ergonomics & Tactile Keycap Rules

- **Fixed Thumb-Zone Stack (responsive `100dvh` / Android 412 × 915 dp reference):**
  - **Top Glance Zone:** Session bar, exercise/station title + `Info` + `Swap` keycaps, `20sp` counter + segmented rail, recessed `56sp` target window (or `96sp` rest/interval timer), and today's logged sets only.
  - **Fixed Bottom Thumb Stack (identical positions across all workout states):**
    - Control Row 1 (`64dp`): Primary stepper (`72 × 64 dp` `−` / `+` keycaps; `+` reads `MAX` when weight-capped).
    - Control Row 2 (`64dp`): Secondary stepper (Reps / Distance / Split) or RIR / burst quick-select keycaps during rest.
    - Primary CTA (`72dp`): Full-width Safety Orange keycap (`LOG SET 2 — 55 × 16`, or `LAP / COMPLETE STATION` for conditioning) with **600 ms post-transition input lock**.
    - Persistent **Up Next Dock (`72dp`)**: Previews what comes next; opens the mid-screen Lookahead sheet (`y = 224..739`) without hiding the active set, timer, or CTA.
- **Physical Keycap Tactility:**
  - Interactive buttons render as `4dp`-radius keycaps with a `2px` bottom lip; on press (or when selected in a toggle/split grid), the cap translates `2px` down and collapses the lip, paired with a crisp Android `VibrationEffect` click.
  - Minimum touch target: `48dp × 48dp` with ≥ `8dp` separation; primary steppers are `72dp × 64dp`.
- **Per-Hand Dumbbell Display:** Always display the number stamped on the dumbbell (`55 lb each`), storing total pair load internally.
- **RepDB Asset Integration:** RepDB equipment photos and 512×512 start/peak illustrations sit inside crisp **Warm Bone Faceplates (`#E8E4DA`)** framed by `1dp` dark bezels so bright studio/flat art looks intentional and instrument-grade on the dark charcoal-olive canvas.

---

## 6. Signature Interaction Patterns

### A. Uncluttered Active Set HUD + `Info` & `Swap` Context Menus
- Active lifting screen shows **only** what you need mid-set: exercise name (`Info` + `Swap` keycaps beside it), `SET 2 OF 4` + segmented rail (no redundant `"2 left after this"`), recessed `55 LB EACH HAND` | `15–17 REPS · 2 RIR` window (`2 RIR` tappable for quick definition), and today's logged sets.
- Secondary metadata (**RepDB Start/Peak illustrations**, **anatomical primary/secondary muscles**, **weight-cap explanation & band boost**, **last-session history**, and **RepDB form cues**) lives cleanly inside **`Info`** (also reachable via the exercise title or `MAX` stepper).
- Mid-block exercise swapping lives in **`Swap`** (same-pattern alternatives filtered to current location equipment, showing RepDB thumbnails, prescribed load × reps, `Just today` vs `Prefer from now on`, and keeping already-logged sets under their original exercise).

### B. Superset, Station & Up-Next Lookahead (Zero Context Loss)
- Supersets and paired Run+Station circuits count **rounds** (`ROUND 2 OF 3`) with a `3dp` Violet rail joining fixed-position headers.
- The mid-screen Lookahead sheet shows remaining blocks (each with a 1-tap `Swap` keycap), a live status/timer strip, and a **`Complete [exercise / superset] early (N of M logged)`** keycap at the bottom while keeping the main CTA live underneath.

### C. Clear Rest & Interval Hierarchy (Grayscale-Proof)
- **Long Rest (Signal Teal):** Solid Teal band, `96sp` `mm:ss`, continuous progress bar, actionable Setup Card, RIR & rep-correction row, `−15s / +15s`, outlined `SKIP REST`, and bone-white overrun (`+0:12`).
- **Short Pause (Solar Yellow):** Solid Solar Yellow band, `96sp` seconds-only, individual second pips, exercise header and divided rail preserved, burst rep picker, `End the set here`, `GO NOW`.
- **Cardio / Conditioning Intervals (`FOR_TIME` / `EMOM` / `INTERVAL`):** Uses the same `96sp` recessed hardware stopwatch window with Safety Orange work band, lap/split counter, distance/pace readouts, and Signal Teal recovery intervals.
- **Tempo / Paused Reps (`3-1-1-0`):** Static form cue + optional haptic metronome (never a countdown timer).

### D. "Recommend, Never Force" Launchpad
- Today opens directly to the recommended session (`LOWER BODY`, `UPPER BODY`, or `CONDITIONING`) with top bar (`Home Gym ▾`, `Equipment (14)`, History, Settings), segmented recovery gauges, tappable plan rows, Warm-up / Plyo / Cardio / Stretch toggles budgeted inside total duration, `3 × 2` split override keycap grid, duration row, and `START — ~45 MIN`.

---

## 7. Rune Rendering & Implementation Notes

- Every Field Instrument primitive—matte slabs, `2px` bottom-lip keycaps, recessed numeric wells, segmented gauge ticks, and bone faceplates—renders via solid fills and `1dp` borders in `wgpu` at locked 120Hz with zero blur shaders.
- Drive timer, stopwatch, and keycap press feedback cleanly through Rune's `Choreographer`-synced frame loop and verify every screen state with headless offscreen PNG regression tests.
