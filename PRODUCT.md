# PRODUCT.md — Anyset

> Ground-truth product definition for the Impeccable design workflow and engineering planning.

## 1. Mission & Core Promise

Replace **MyoAdapt** with a fast, offline-first native Android training app that meets the athlete at the gym door with a ready-to-run, science-backed workout tailored to:
1. **Where they are** (available equipment + exact per-location weight caps, increments, bands, and conditioning stations),
2. **How long they have** (15 to 90+ minute time budget), and
3. **What is due & recovered** (local muscle recovery + systemic/aerobic readiness + weekly volume targets).

**Core Philosophy — Recommend, Never Cage:**
The app always has a strong, recovery-aware recommendation ready in one tap, *and* lets the athlete override the split, duration, exercise, or modality (strength, hypertrophy, plyometrics, cardio intervals, or conditioning — including hybrid race prep such as Hyrox) instantly without breaking the week's programming. If the app recommends Legs and you want Full Body, an optional Plyo/Cardio block, or a dedicated Conditioning session today, one tap adapts today's session and smoothly rebalances upcoming days.

---

## 2. Primary User & Context of Use

- **Who:** Experienced or intermediate hypertrophy/strength lifter training across multiple locations (e.g., a home gym with weight-capped adjustable dumbbells + a commercial gym with full stacks/machines, plus occasional hotel/travel gyms).
- **Physical Environment:**
  - Dim basement garages, harsh overhead fluorescent gyms, or bright sunlight.
  - Chalky, sweaty, or shaky hands between hard sets.
  - One-handed thumb operation while holding water, straps, or adjusting pins.
  - Spotty or zero cellular signal in concrete basements/commercial gyms.
- **Cognitive State During Training:** High physical fatigue, elevated heart rate, short attention windows (2–5 seconds per glance). Any UI that requires squinting, hunting through nested menus, or doing mental math during a set fails.

---

## 3. Core Jobs-To-Be-Done (JTBD)

| Job | User Need | Success Metric |
| --- | --- | --- |
| **Walk in & lift** | Open the app, confirm location + minutes, see today's workout immediately. | Start Set 1 in ≤ 2 taps from cold launch (< 5 seconds). |
| **Override without friction** | Swap recommended split (e.g., Leg Day → Full Body), swap an occupied machine, or trim 15 minutes mid-session. | Full re-plan executes locally in < 100 ms; future recovery/volume plan stays coherent. |
| **Respect weight caps automatically** | Cap home dumbbells at 110 lb total (55 lb/hand) so chest press automatically adapts to higher reps, slower tempo, or harder unilateral/incline variations rather than prescribing impossible loads. | Zero impossible weight prescriptions; transparent badge explains *why* reps/variation shifted. |
| **Map a new gym in seconds** | Snap photos or a 10-second walkaround video of a gym and get a pre-checked equipment + weight-cap checklist. | Equipment profile ready to confirm in < 20 seconds with calibrated confidence tiers. |
| **Glanceable active execution** | Always know: (a) what remains in the current set/exercise, (b) exact rest timing (between sets *and* intra-set pauses/clusters), and (c) what comes next—including what follows a superset—without losing current-set context. | Zero accidental screen exits during a set; 1-second glance comprehension from arm's length. |
| **Optional warm-up, plyo, cardio & stretching** | Add smart ramp-up sets, explosive plyo primers, cardio/conditioning finishers, or post-workout stretching without forcing them on rushed days. | Toggleable per session in 1 tap; auto-budgeted into total workout time. |

---

## 4. Key Product Pillars

1. **Location-Aware Equipment & Load-Constraint Management**
   - Multiple named locations (Home Gym, Commercial Gym, Travel/Hotel), each with a full searchable equipment inventory organized by category (Free Weights, Racks & Benches, Cables & Machines, Bands & Accessories) and optional per-location photos/crops.
   - Every equipment type uses a **physical load model**, not a one-size-fits-all checkbox:
     - **Dumbbells / Kettlebells:** range + step *or* discrete weight list, per hand.
     - **Barbells + Plates:** bar weight, plate inventory or max load + smallest plate increment (including micro-plates).
     - **Cable Stacks / Machines:** min/max, stack step, add-on weight pin, and pulley ratio (`1:1` vs. `2:1`).
     - **Resistance Bands:** explicit **resistance weight ratings** (e.g., `15 lb`, `35 lb`, `65 lb`, or tension range `25–50 lb`) with optional stacking (`15 + 35 = 50 lb`) and color strictly as an optional visual identifier — never color-only pickers.
   - Rapid onboarding via **Gemini Decision 2** multimodal closed-set photo scanning, feeding calibrated detections directly into the Equipment Manager.
2. **Hybrid-Ready Programming Engine (Strength + Cardio, Plyometrics & Conditioning)**
   - Tracks **local per-muscle recovery & weekly effective sets** (with fractional secondary-muscle credit) alongside **systemic / aerobic fatigue** so conditioning sessions (runs, SkiErg, RowErg, heavy sled pushes, plyometrics) intelligently inform strength recommendations and vice versa.
   - Hybrid **RIR/RPE + weight/rep double progression** for lifting, plus **OpenSet-aligned execution modes** (`sequential`, `superset`, `cluster`, `circuit`, `interval`, `emom`, `amrap`, `for_time`) and multi-axis metrics (`load`, `reps`, `distance`, `duration`, `pace`, `watts`, `calories`) for cardio, plyometrics, and hybrid race prep (e.g., Hyrox).
   - Automatic weight-cap adaptation hierarchy: rep-range expansion → density/tempo/myo-rep progression → harder biomechanical variation while preserving stimulus continuity across locations.
   - Lossless **OpenSet v1 JSON** import/export so strength and conditioning routines are portable across tools.
3. **Glance-First In-Workout HUD**
   - Distinct visual states for **Active Set**, **Intra-Set Rest / Cluster / Tempo Pause**, **Inter-Set Rest**, and **Superset Transition**.
   - Persistent **"Up Next" lookahead dock** showing the next set (and, inside a superset, both the alternating partner *and* a 1-tap modal/sheet showing what comes *after* the superset block completes).
4. **Open-Source Exercise Foundation**
   - Local bundled canonical catalog synthesized from open-source datasets (`free-exercise-db`, `MoveKit`, `wger`), enriched with biomechanics, fractional muscle weights, equipment mappings, and weight-cap escalation chains.
5. **Local-First Android Speed + Cloudflare Durable Objects Sync**
   - Every interaction reads/writes local SQLite instantaneously (100% offline-capable).
   - Per-user Cloudflare Durable Object (`UserLiftingDO`) with embedded SQLite syncs an idempotent append-only operation log across devices and provides instant cloud backup.

---

## 5. Explicit Non-Goals (v1)

- Social feeds, leaderboards, public workout sharing, or "streak gamification" popups.
- Macro/calorie/nutrition tracking.
- AI chat coach sidebar (recommendations are deterministic, transparent, and instant—not chat threads).
- Multi-user gym-owner admin portals or personal trainer billing tools.
- Wear OS / Apple Watch companion apps in v1 (architected for later, Android phone first).
