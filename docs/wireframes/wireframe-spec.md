# Anyset — Wireframe Spec

Reference viewport: 412 × 915 dp, Android, dark theme, gesture navigation.
Sources: `PRODUCT.md`, `DESIGN.md`, `docs/architecture.md`.

Section 1.3 was approved in round 2. The interactive version is `docs/wireframes/prototype.html`.

**Round 3 changes:** a location-level top bar on Today (section 3), the Equipment Manager and typed editors (sections 6.3 to 6.9), bands defined by weight (section 6.5), and at least 8 dp between all neighboring targets (sections 2.2, 3, 4.1 and 4.3).

**Basis for the numbers.** Contrast ratios were calculated by hand with the WCAG formula. Text widths are estimates (0.6 em per character for JetBrains Mono, about 0.52 em for the sans). Check both in the HTML mockup. The impeccable.style site was not consulted: the Operate rules applied here are the ones already written into `DESIGN.md`.

---

## 1. Critique and refinements

### 1.1 What to keep

- Recommend, never force. It is a clear product position and it settles many layout arguments.
- One dominant accent per state.
- Lookahead that never navigates away from the set.
- Equipment increments driving the steppers.

### 1.2 Six flaws

**F1. The most-asked question has the smallest type.**
"How many sets are left?" is answered by `SET 2 OF 4 — 2 REMAINING AFTER THIS` in `--type-label`, 11sp. That is roughly 1.3 mm capitals, read at arm's length by someone out of breath. The rail helps, but counting segments is work.

*Fix:* a 20sp counter line above the rail: `SET 2 OF 4` on the left, `2 left after this` on the right. Nothing needed mid-set is set below 14sp.

*Limit:* the phone cannot count reps during a normal set, so the UI must not imply a live "reps remaining". It shows the rep target. Only myo-rep and cluster sets show progress inside the set, because the lifter logs each burst.

**F2. Short pauses look like weight caps, and are the hardest rest to see.**
- Cluster Amber `#FB923C` and Weight-Cap Gold `#F59E0B` are about 11° apart in hue. They also appear together: the cap ladder prescribes myo-reps, so a capped set shows a gold badge beside an amber timer.
- The 15-second pause, where a late glance costs the most, gets a "compact inline banner". The 2-minute rest gets the hero timer.
- `DESIGN.md` groups tempo with rest. Tempo is a way of performing a rep. There is no countdown to watch.

*Fix:* the cap marker loses its color and becomes chalk text with a plate-stop icon. Both rests get a 96sp timer, and differ in five ways, not only color (section 5). Tempo becomes a static cue with an optional haptic metronome.

**F3. "110 lb" is not written on any dumbbell the lifter owns.**
The lifter picks up two 55s. A button reading `LOG SET 2 — 110 lb × 15` forces mental arithmetic, which `PRODUCT.md` calls a failure. The documents also disagree on the step: `DESIGN.md` says ±5 lb for home dumbbells, while `architecture.md` allows 5 per hand or 10 per pair.

*Fix:* show the number stamped on the implement: `55`, `LB EACH HAND`. Store total load in the engine and never show it during a set. One press of the stepper moves 5 lb per hand (10 lb total).

**F4. The thumb zone is mostly empty, and the steppers sit above it.**
The bottom 35% is 320 dp, but the CTA and dock use only 120 of it. The controls pressed most often, weight and reps, are assigned to the middle zone.

*Fix:* put both steppers directly above the CTA, starting at y = 591. The flexible space moves above them, so the controls stay in the same place on every workout screen.

**F5. The dock overflows, and its sheet can hide the state it protects.**
- `NEXT EXERCISE → Incline DB Row · 3 sets · Bench + DBs` is 53 characters, about 440 dp at 16sp in a 380 dp column. It will truncate.
- During rest, the setup card and the dock both describe the next set.
- A normal bottom sheet covers the timer and the log button, so "zero context loss" is not met.

*Fix:* two short lines in the dock. The dock always describes the step *after* whatever the focus zone shows. The lookahead sheet covers only the middle of the screen, carries a live status strip, and leaves the CTA working.

**F6. One-tap logging can record reps that did not happen.**
The target is a range (15–17), but the button logs one number. If the lifter did 13 and taps the big button, the progression engine learns from a false result. A sweaty double tap can also log the set and then hit whatever replaced the button.

*Fix:* prefill from the previous set, show the exact value on the CTA, and allow correction during rest, when hands are free. Reps in reserve (RIR) is asked during rest too. The CTA ignores input for 600 ms after every state change.

### 1.3 Changes to DESIGN.md (approved)

| Area | Now | Proposed |
| --- | --- | --- |
| `--accent-cap` | Gold `#F59E0B` | Remove. Use `--text-primary` plus a plate-stop icon |
| `--text-muted` | Used for inactive controls and completed sets | Non-text use only. `#636B78` is about 3.6:1 on canvas and 3.0:1 on raised surfaces, below the 4.5:1 the document claims. Use `--text-secondary` for text |
| Rest overrun | Red `--state-fatigued` | Chalk, counting up. Extra rest is not an error |
| `--type-timer-hero` | 56sp | 96sp. `12:00` is about 288 dp wide and fits |
| `--type-load-hero` | 36sp, one line | 56sp, two columns: load and reps |
| New `--type-counter` | none | 20sp SemiBold, for set and round counts |
| `--type-label` | 11sp | 14sp on workout screens |
| CTA height | 56 dp | 72 dp |
| Dock height | 64 dp | 72 dp |
| Steppers | 52 × 52 dp, middle zone | 72 × 64 dp, thumb zone |
| Split override | Horizontal strip | 3 × 2 grid. A strip hides options and fights the back gesture at the screen edge |
| Dumbbell load | Total | Per hand |

### 1.4 Data model gaps

These need engine or schema decisions before the native build. None blocks the mockup.

1. `exercise_blocks` has no tempo field, no burst count and no transition time between A1 and A2.
2. `workout_sets.set_kind` has `myo_mini` but nothing for clusters.
3. The cap example differs between documents: +4 reps and 14–16 in `DESIGN.md`, +5 reps and 15–17 in `architecture.md`. This spec uses 15–17 and shows "8–12 became 15–17", which needs no baseline.
4. The worked example does not reconcile. `130 × 10 @ 2 RIR` gives about 182 lb e1RM by Epley, not 175.

---

## 2. Shared rules

### 2.1 Fixed bottom stack

All workout screens share these positions, so the thumb learns them once.

| Region | y start | Height |
| --- | ---: | ---: |
| Control row 1 | 591 | 64 |
| Gap | 655 | 8 |
| Control row 2 | 663 | 64 |
| Gap | 727 | 12 |
| Primary CTA | 739 | 72 |
| Gap | 811 | 8 |
| Up Next dock | 819 | 72 |
| Navigation inset | 891 | 24 |

- Side padding is 16 dp, leaving a 380 dp column.
- Budgets assume a 24 dp status bar and a 24 dp gesture inset. Read real insets at runtime. Three-button navigation adds 24 dp, taken from the flex row.
- Each screen has one **flex** row. It is the only row that shrinks. If it reaches zero, the content above the bottom stack scrolls.
- At large font scales, the 96sp and 56sp numerals stop growing at 1.15×. Body text scales fully.

### 2.2 Interaction rules

| Rule | Behavior |
| --- | --- |
| Input lock | CTA ignores touches for 600 ms after a state change |
| Undo | A logged set can be reopened from the rest screen or the ledger |
| Target spacing | Tap areas are at least 48 dp and sit at least 8 dp apart. This counts the invisible part of a tap area, not only the drawn shape |
| Steppers | Tap for the next load this equipment can really make, hold to repeat, tap the value for a keypad |
| Back gesture | Closes an open sheet first. Otherwise returns to Today with the workout still running and a Resume button |
| Timers | Stored as an end timestamp from `elapsedRealtime()`, never a tick count |
| Offline | No workout screen waits for the network |

### 2.3 Demo data

One story runs through every screen. At Home Gym, with 45 minutes, the app recommends Lower Body and the lifter chooses Upper.

| Block | Exercise | Work |
| --- | --- | --- |
| 1 | DB Chest Press | 4 sets, 55 each, 15–17 reps (capped) |
| 2 | A1 Seated Shoulder Press + A2 Chest-Supported Row | 3 rounds |
| 3 | DB Lateral Raise | 3 × 15 |
| 4 | Incline DB Curl | 3 × 12 |

---

## 3. Screen 1: Today

**Focal point:** the session name. **Accent:** Volt, on Start only.

```text
+--------------------------------------------+
| Home Gym v  [Equipment (14)] History Settings|
|--------------------------------------------|
| LOWER BODY                                 |
| Quads and glutes are fresh. Last trained   |
| Thursday.                                  |
|                                            |
| Quads   Glutes  Hams    Chest   Back       |
| ######  ######  #####.  ##....  ###...     |
| ready   ready   ready   tired   partly     |
|--------------------------------------------|
| 1  DB Bulgarian Split Squat      3 x 10-12 |
| 2  DB Romanian Deadlift          4 x 12-15 |
| 3  Goblet Squat                  3 x 15-17 |
| 4  DB Hip Thrust                 3 x 15-17 |
| 5  Standing Calf Raise           3 x 12-15 |
|--------------------------------------------|
| [x] Warm-up 6 of 45    [ ] Stretch 5 of 45 |
|                                            |
| Train something else                       |
| [* Lower    ] [  Full body] [  Upper    ]  |
| [  Push     ] [  Pull     ] [  More...  ]  |
| [20] [30] [*45*] [60] [75] [90]            |
| [         START  -  done by 6:52         ] |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Location bar | 24 | 56 |
| Session name and reason | 80 | 88 |
| Muscle readiness, 5 columns | 168 | 64 |
| Gap | 232 | 8 |
| Exercise list, 5 × 40 | 240 | 200 |
| Gap | 440 | 8 |
| Warm-up and stretch toggles | 448 | 56 |
| Flex | 504 | 103 |
| Override label | 607 | 24 |
| Split grid, 2 × 48 plus gap | 631 | 104 |
| Gap | 735 | 8 |
| Duration row | 743 | 56 |
| Gap | 799 | 12 |
| Start CTA | 811 | 72 |
| Gap | 883 | 8 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

**Decisions**

- Duration is the total time at the gym. Warm-up and stretch take minutes *from* it, so the toggles read "6 of 45", not "+6".
- Readiness shows the five muscle groups most relevant to the choice, each with a word as well as a bar. All 18 sit one tap away.
- The top bar describes the location, never one item in it. A gym is not its dumbbells. `Equipment (14)` counts the items turned on here and opens the Equipment Manager in one tap. A limit appears only where it matters: on the exercise it changes.
- Location stays at the top because it rarely changes. It opens a bottom sheet with 64 dp rows: each location with its equipment count, *Manage equipment*, and *Scan equipment*.
- History and Settings are 48 dp targets, each with an icon and a word. There is no bottom tab bar, and this bar is absent during a workout.
- The exercise list is one tap target that opens the editable plan.

**States**

| State | Event | Result |
| --- | --- | --- |
| Recommended | Tap split | Overridden. The plan updates in place |
| Overridden | Shown | The reason line becomes "Upper instead. Chest is still tired, so it gets fewer sets. Lower is likely next time." |
| Overridden | Tap the original split | Recommended |
| Any | Change location, duration or toggle | Rebuild the plan and keep the chosen split |
| Any | Tap Equipment | Equipment Manager. Back returns here with the plan already rebuilt |
| Any | Equipment turned off | Exercises that need it leave the plan. The reason line names what is off |
| Any | No valid plan | The reason line names the missing equipment. Start becomes an outlined `OPEN EQUIPMENT` |
| Any | Tap Start | Warm-up if enabled, otherwise Set 1 |
| Workout running | Open Today | Start becomes Resume |

---

## 4. Screens 2 and 3: active workout

### 4.1 Screen 2: standard set with a weight cap

**Focal point:** load and reps. **Accent:** Volt, on the current segment and the CTA.

```text
+--------------------------------------------+
| 18:42      Exercise 1 of 4     27 min left |
|--------------------------------------------|
| DB Chest Press            [ Info ] [ Swap ]|
|                                            |
| SET 2 OF 4                                 |
| [########] [>>>>>>>>] [        ] [        ]|
|                                            |
|     55                 15-17               |
|     LB EACH HAND       REPS · 2 RIR        |
|                                            |
| Set 1   55 x 16 · 2 RIR                    |
|                                            |
| [  -  ]         55 lb each         [ MAX ] |
| [  -  ]          16 reps           [  +  ] |
| [         LOG SET 2  -  55 x 16          ] |
|--------------------------------------------|
| NEXT  Set 3 of 4, same weight          [^] |
| then  Shoulder Press + Row superset        |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Session bar | 24 | 48 |
| Exercise name, Info, and Swap buttons | 72 | 56 |
| Set counter (`SET 2 OF 4`) and rail | 136 | 64 |
| Load (`55`) and reps (`15-17`, `REPS · 2 RIR`) | 224 | 96 |
| Today's logged sets ledger | 336 | 72 |
| Flex | 408 | 183 |
| Weight stepper | 591 | 64 |
| Gap | 655 | 8 |
| Reps stepper | 663 | 64 |
| Gap | 727 | 12 |
| Log CTA | 739 | 72 |
| Gap | 811 | 8 |
| Dock | 819 | 72 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

**Exercise Info context menu (keeps active HUD clutter-free).** Secondary context—muscles worked (`Chest, triceps, front delts`), weight-cap explanation (`Capped at 55s: 8–12 became 15–17`), last-session history (`Last time at Home Gym: 55 × 15, 15, 14`), setup cues, and cap actions (band boost, myo-reps, edit dumbbell limits)—lives inside the **`Info`** sheet (opened via the `Info` button, tapping the exercise title, or tapping `MAX` on the weight stepper). `2 RIR` is also tappable to show a quick *Reps in Reserve* definition.

**When to offer a change**

| Projected reps at the cap | Interface |
| --- | --- |
| Up to 20 | More reps. Harder variation ranked at the top of the **Swap** menu |
| 21 to 25 | Myo-reps or slow tempo preselected, with "Straight sets instead" available |
| Over 25 | Harder variation preselected; original exercise pinned at the top of **Swap** if the lifter wants to switch back |

**States**

| State | Event | Result |
| --- | --- | --- |
| Ready | Adjust weight or reps | The CTA label updates in the same frame |
| Ready | Tap Log, sets remain | Save, haptic, long rest |
| Ready | Tap Log, final set | Save, long rest, setup card shows the next exercise |
| Ready | Tap Log, myo-rep opening set | Save, short pause |
| Ready | Accept variation | Swap remaining sets only. Logged sets stay with the original exercise |
| Ready | Tap a completed segment | Edit that set in place |

### 4.2 Screen 3: superset

**Focal point:** load and reps for the current half. **Accent:** Volt. Violet appears only as a 3 dp rail joining A1 and A2.

```text
+--------------------------------------------+
| 29:10      Exercise 2 of 4     17 min left |
|--------------------------------------------|
| A1  Seated Shoulder Press              NOW |
| A2  Chest-Supported Row            no rest |
| ROUND 2 OF 3             1 left after this |
| [####|####]   [>>>>|    ]   [    |    ]    |
| Last time   40 x 10, 10, 9                 |
|                                            |
|     40                 8-10                |
|     LB EACH HAND       REPS, LEAVE 2       |
|                                            |
| Round 1   40 x 10, left 2                  |
|                                            |
| [  -  ]         40 lb each         [  +  ] |
| [  -  ]          10 reps           [  +  ] |
| [           LOG A1  -  40 x 10           ] |
|--------------------------------------------|
| NEXT  A2 Chest-Supported Row  [ AFTER    ] |
| 50 x 10-12, go straight in    [ SUPERSET ] |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Session bar | 24 | 48 |
| A1 and A2 names, 48 + 40 | 72 | 88 |
| Round counter and paired rail | 160 | 64 |
| Cap line or "Last time" | 224 | 48 |
| Load and reps | 272 | 96 |
| Ledger | 368 | 48 |
| Flex | 416 | 175 |
| Bottom stack, as section 2.1 | 591 | 324 |
| **Total** | | **915** |

**Decisions**

- Supersets count **rounds**, not sets. "Set 2 of 3" is ambiguous when two exercises alternate.
- Names never swap position. The active row is larger and marked `NOW`; the other dims to `--text-secondary`.
- The dock has two targets: the left side previews the partner, and a 124 × 56 dp button opens "After superset".

### 4.3 "After superset" lookahead

```text
+--------------------------------------------+
| A1  Seated Shoulder Press              NOW |
| A2  Chest-Supported Row            no rest |
| ROUND 2 OF 3             1 left after this |
| [####|####]   [>>>>|    ]   [    |    ]    |
|============================================|
| NOW   A1, round 2    40 lb x 8-10          |
|--------------------------------------------|
| After this superset           done by 6:52 |
| First: A2 this round, then 1 more round    |
|                                            |
| 3  DB Lateral Raise        3 x 15  [ Swap ]|
|    Side delts. Grab the 15s.               |
| 4  Incline DB Curl         3 x 12  [ Swap ]|
|    Biceps. Grab the 25s. Bench to 60 deg.  |
| 5  Stretch                         5 min   |
|                                            |
| [  Complete superset early (1 of 3 logged) ] |
|============================================|
| [           LOG A1  -  40 x 10           ] |
| [                 CLOSE                  ] |
+--------------------------------------------+
```

The sheet runs from y = 224 to y = 739, 515 dp in total.

| Sheet region | y start | Height |
| --- | ---: | ---: |
| Live strip | 224 | 56 |
| Title and finish time | 280 | 40 |
| Scrolling list, 72 dp rows | 320 | 361 |
| Complete exercise early action | 681 | 48 |
| Gap above the CTA | 729 | 10 |
| **Total** | | **515** |

- The live strip shows the current set, or the running timer in its own color during rest.
- The CTA stays visible and working. Logging with the sheet open keeps it open and updates the strip.
- `CLOSE` occupies the dock's position, so the same thumb spot opens and closes the sheet. Back and swipe down also close it.
- The timer never pauses, and stepper values and scroll position are kept.
- **Complete exercise early:** At any point in an exercise or superset, the lifter can end the current block early from this sheet (`Complete [exercise] early (N of M logged)`, or `Skip [exercise] (0 logged)`). Already-logged sets stay saved and count toward weekly volume; unlogged sets are simply skipped (never marked as failed), and the workout advances straight to the next exercise (or stretch/summary).
- **Individual exercise swap:** Every exercise can be swapped in one tap from four places — Today's full plan sheet, the active Standard Set header (`Swap`), the active Superset row (`Swap`), and every upcoming exercise row inside this Lookahead sheet (so you can swap around an occupied machine during rest). The Swap sheet filters by movement pattern and current location equipment, shows the exact prescribed load × reps for each alternative (calling out `"Not capped here"` when an alternative avoids a weight cap), offers `Just today` vs. `Prefer from now on`, and preserves any already-logged sets under the original exercise.

**Superset states**

| State | Event | Result |
| --- | --- | --- |
| A1 active | Log | A2 active at once. A short transition countdown appears in the session bar if one is set |
| A2 active | Log, rounds remain | Long rest. Setup card shows both A1 and A2 |
| A2 active | Log, last round | Long rest. Setup card shows block 3 |
| Any of these | Tap After superset | Sheet opens over the same state |
| Sheet open | Rest reaches zero | Haptic, strip changes to the next set, sheet stays open |

---

## 5. Screen 4: rest

### 5.1 Telling the two rests apart

| Signal | Long rest, between sets | Short pause, inside a set |
| --- | --- | --- |
| Color | Cyan `#38BDF8` | Amber `#FB923C` |
| Word | `REST` | `SHORT PAUSE` |
| Number format | `1:24` | `9`, seconds only |
| Progress shape | One continuous bar | One pip per second |
| Page layout | Exercise header replaced by the rest band | Exercise header and rail stay |
| Haptics | Double pulse at 10 s, long pulse at 0 | Tick at 3, 2, 1, strong pulse at 0 |
| Instruction | Set up for the next set | Stay on the bench |

Any one signal is enough. Color is never the only one.

**Which pattern applies**

| Technique | Pattern |
| --- | --- |
| Straight sets, end of a superset round | Long rest |
| Myo-reps, rest-pause, clusters | Short pause |
| Paused reps, slow tempo such as 3-1-1-0 | No timer. A cue under the rep target reads "3 down, 1 hold, 1 up", with an optional haptic metronome |

### 5.2 Long rest

**Focal point:** the timer. **Accent:** a solid cyan band with dark text (about 9:1).

```text
+--------------------------------------------+
| 19:31      Exercise 1 of 4     26 min left |
|--------------------------------------------|
| REST                     then SET 3 OF 4   |
|--------------------------------------------|
|                  1:24                      |
|               of 2:00 rest                 |
| [==========================--------------] |
|                                            |
| SET UP NOW                                 |
| Keep the 55s. Bench flat. 15-17 reps.      |
| After that: 1 more set                     |
|                                            |
| Set 2 logged   [  -  ]  16 reps  [  +  ]   |
| Reps left in you?  [0] [1] [*2*] [3] [4+]  |
| [     -15 s      ]      [     +15 s      ] |
| [               SKIP REST                ] |
|--------------------------------------------|
| THEN  Set 4 of 4, last chest set       [^] |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Session bar | 24 | 48 |
| Cyan band | 72 | 56 |
| Timer | 128 | 136 |
| Progress bar | 264 | 16 |
| Setup card | 280 | 120 |
| Flex | 400 | 127 |
| Correct last set | 527 | 64 |
| Gap | 591 | 8 |
| RIR row, 56 dp targets | 599 | 56 |
| Gap | 655 | 8 |
| ±15 s | 663 | 64 |
| Gap | 727 | 12 |
| Skip rest, outlined | 739 | 72 |
| Gap | 811 | 8 |
| Dock | 819 | 72 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

- The setup card says what to *do*: "Keep the 55s", "Swap to 40s", "Raise bench to 30 degrees". After a superset round it grows to 160 dp and lists both exercises, taking 40 dp from flex.
- RIR is optional. The target value is preselected and stored as assumed unless the lifter taps it.
- Skip Rest is outlined because skipping is not the recommended action.

### 5.3 Short pause

**Focal point:** the seconds. **Accent:** a solid amber band with dark text.

```text
+--------------------------------------------+
| 24:05      Exercise 1 of 4     21 min left |
|--------------------------------------------|
| DB Chest Press                             |
| Myo-reps: one long set, then 3 short bursts|
| SET 4 OF 4                        last set |
| [########] [########] [########] [##|#|>| ]|
|--------------------------------------------|
| SHORT PAUSE              stay on the bench |
|                     9                      |
|         then BURST 2 OF 3, 4-5 reps        |
|       * * * * * * * * * . . . . . .        |
|                                            |
| Opening set  55 x 17                       |
| Burst 1      5 reps                        |
| Total so far 22 reps                       |
|                                            |
| [           End the set here             ] |
| Burst 1 was   [3]  [4]  [*5*]  [6]  [7]    |
| [                 GO NOW                 ] |
|--------------------------------------------|
| THEN  Full rest, then the superset     [^] |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Session bar | 24 | 48 |
| Exercise name and method | 72 | 56 |
| Set counter and divided rail | 128 | 64 |
| Amber band | 192 | 56 |
| Seconds and next burst | 248 | 136 |
| Pips | 384 | 24 |
| Burst ledger | 408 | 72 |
| Flex | 480 | 127 |
| End set | 607 | 48 |
| Gap | 655 | 8 |
| Burst rep picker | 663 | 64 |
| Gap | 727 | 12 |
| Go now | 739 | 72 |
| Gap | 811 | 8 |
| Dock | 819 | 72 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

### 5.4 Rest states

| State | Event | Result |
| --- | --- | --- |
| Long rest | Reaches 0 | Next set opens automatically. The session bar counts `+0:12` in chalk |
| Long rest | ±15 s | Moves the end time. The new length is not saved as a default |
| Long rest | Skip | Next set opens, 600 ms lock |
| Long rest | App backgrounded | The foreground notification carries the countdown, +15 s and Skip |
| Short pause | Reaches 0 | Burst active. CTA reads `BURST 2 DONE` |
| Burst active | Tap CTA, bursts remain | Short pause |
| Burst active | Tap CTA, last burst | Long rest |
| Short pause | End the set here | Long rest. Unused bursts are not recorded as failures |

Opening the next set automatically keeps a normal set to one required tap: Log.

---

## 6. Screen 5: equipment

Scanning fills the inventory quickly. The Equipment Manager and its editors are where the inventory is kept correct.

### 6.1 Capture

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Header | 24 | 56 |
| Viewfinder | 80 | 523 |
| Live hint, "Pan to the dumbbell labels" | 603 | 64 |
| Upload notice | 667 | 60 |
| Gap | 727 | 12 |
| Record 10 s, or take photo | 739 | 72 |
| Gap | 811 | 8 |
| Choose photos / Add by hand | 819 | 72 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

The notice reads: "Selected frames are sent to Google Gemini to identify equipment." with the option *Keep on this phone*. Storing frames in R2 for the experiment harness needs a separate opt-in that is off by default.

### 6.2 Review

**Focal point:** the questions that need an answer. **Accent:** Volt on Save.

```text
+--------------------------------------------+
| < Home Gym             9 added, 5 to check |
|--------------------------------------------|
| [frame 1] [frame 2] [frame 3] [frame 4]    |
| v  Added for you: 9 items           review |
|--------------------------------------------|
| Are these here?                            |
| [crop] Pull-up bar        [ No ]  [ Yes ]  |
| [crop] Resistance bands   [ No ]  [ Yes ]  |
| [crop] Kettlebells        [ No ]  [ Yes ]  |
| [crop] Dip station        [ No ]  [ Yes ]  |
|--------------------------------------------|
| Heaviest you have                          |
| Dumbbells, each   guess from photo         |
| [  -  ]         55 lb each         [  +  ] |
| Barbell with plates   could not tell       |
| [  -  ]        set a limit         [  +  ] |
|                                            |
| [             SAVE HOME GYM              ] |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Header | 24 | 56 |
| Frames | 80 | 72 |
| Added for you, 48 plus an 8 gap | 152 | 56 |
| Question heading | 208 | 32 |
| Question rows, 4 × 64, page scrolls for more | 240 | 256 |
| Limits heading | 496 | 32 |
| Dumbbell limit | 528 | 88 |
| Barbell limit | 616 | 88 |
| Flex | 704 | 99 |
| Gap | 803 | 8 |
| Save | 811 | 72 |
| Gap | 883 | 8 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

**Confidence tiers**

| Probability | Interface | Used in workouts? |
| --- | --- | --- |
| p ≥ 0.85 | Included in "Added for you", collapsed and editable | Yes |
| 0.35 ≤ p < 0.85 | "Are these here?" row with a photo crop | Only after Yes |
| p < 0.35 | Listed under "Not seen", inside Review | Only if added by hand |
| Dumbbell limit tier, p ≥ 0.6 | Stepper prefilled and tagged "guess from photo" | Yes. The tag stays until confirmed |
| Limit tier below 0.6, or uncertain | Empty stepper, "could not tell" | Ask at the first exercise that uses it |

- Percentages are never shown. "Guess from photo" tells the lifter what to do; "71%" does not.
- Question rows replace the horizontal chip strip in `architecture.md`. A Yes/No needs its photo beside it and must not be hidden off-screen.
- Unanswered questions never block Save. They stay as "5 to check" on the location.

**States**

| State | Event | Result |
| --- | --- | --- |
| Capturing | Done, online | Checking. The equipment list fills in as results arrive |
| Capturing | Done, offline or phone only | Review with on-device results, tagged "check when online" |
| Checking | Fails or takes over 10 s | Review with on-device results, plus Retry |
| Review | Yes or No | Row collapses to one line with Undo |
| Review | Save | Location updated, today's plan rebuilt, Equipment Manager opens |

### 6.3 Equipment Manager

**Focal point:** the list. **Accent:** none. This is a settings screen, so no color competes with the band tags.

**Reached from:** `Equipment (14)` on Today, the location sheet, Settings, and Save after a scan.

```text
+--------------------------------------------+
| < Home Gym              [ Scan ] [ + Add ] |
| [ Search equipment                       ] |
| [*All*      ] [Free weights] [Racks, bench]|
| [ Cables and machines ] [ Bands and gear  ]|
| 14 of 14 on           Changes save as you go|
|--------------------------------------------|
| [Your ] Dumbbells                    [ On ]|
| [photo] 5-55 lb each, step 5               |
|--------------------------------------------|
| [icon ] Barbell + plates             [ On ]|
|         45 lb bar, max 315 lb, step 2.5    |
|--------------------------------------------|
| [icon ] Cable stack                  [ On ]|
|         10-200 lb, step 10, 2:1 pulley     |
|--------------------------------------------|
| [icon ] Resistance bands             [ On ]|
|         15, 35, 65, 100 lb · stackable     |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Header | 24 | 56 |
| Search | 80 | 56 |
| Gap | 136 | 8 |
| Category grid, 2 × 48 plus gap | 144 | 104 |
| Count | 248 | 32 |
| List, 72 dp rows, scrolls | 280 | 611 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

- **Two targets per row.** The row opens the editor. The switch turns the item off without deleting its settings, for a broken machine or a busy rack.
- **Off is visible without color:** the switch marker moves left, the word reads `Off`, and the text dims to `--text-secondary`.
- **Categories are a grid, not a scrolling strip,** so all five are visible at once.
- **Thumbnail, 48 dp:** the lifter's own scan crop if there is one, otherwise the shipped line diagram. The prototype shows a "Your photo" placeholder because it has no real crops.

**Summary line by type**

| Type | Pattern |
| --- | --- |
| Free weight, even steps | `5–55 lb each, step 5` |
| Free weight, list | `18, 26, 35, 53 lb`. Over six: `11 weights, 5–55 lb each` |
| Plate-loaded | `45 lb bar, max 315 lb, step 2.5` |
| Cable or selectorized | `10–200 lb, step 10, 2:1 pulley` |
| Bands | `15, 35, 65, 100 lb · stackable` |
| Station | `No weight to set`, or `Added weight to 50 lb` |

### 6.4 Editor frame

Every type uses the same frame. Only the scrolling body changes.

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Header: back, name, on/off | 24 | 56 |
| Picture: 80 dp slot and two choices | 80 | 96 |
| Gap | 176 | 8 |
| Typed body, scrolls | 184 | 555 |
| Gap | 739 | 8 |
| What this changes | 747 | 56 |
| Gap | 803 | 8 |
| Done | 811 | 72 |
| Gap | 883 | 8 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

- **Full screen, not a sheet.** The bands editor needs the height, and a keypad sheet opens on top of it.
- **Changes save at once.** Done only leaves the screen, so Back loses nothing.
- **"What this changes" updates live.** Lower the dumbbell maximum and the line goes from "DB Chest Press here: 55s, 15–17 reps" to the new result.
- **Picture:** `Diagram` or `Your scan photo`. Without a scan, the second choice reads `Scan for a photo`.
- `Remove from Home Gym` sits at the end of the body and offers Undo in the manager.

### 6.5 Resistance bands

**The problem.** MyoAdapt asks for band colors. Colors are not a standard: one brand's red is another brand's 15 lb and a third brand's 35 lb. An app that only knows "red" cannot progress a load or say how much help a pull-up gets.

**The rule.** A band *is* its weight. Color is a note that helps the lifter find it.

```text
+--------------------------------------------+
| < Resistance bands                   [ On ]|
| [diagram] [*Diagram*] [Scan for a photo]   |
|--------------------------------------------|
| Enter the weight of each band. Color only  |
| helps you find it.                         |
| [ 15 lb   pair                    Red  # ] |
| [ 35 lb   25-50 lb stretch, single Black #]|
| |  Resistance      what the app counts it as|
| |  [ - ]            35 lb            [ + ] |
| |  Printed on the band                     |
| |  [ One weight ]          [* A range *]   |
| |  Lightest stretch [ - ]  25 lb  [ + ]    |
| |  Full stretch     [ - ]  50 lb  [ + ]    |
| |  How many  [* Single *] [Matching pair]  |
| |  Color tag, optional                     |
| |  [No color] [Yellow] [Red ] [*Black*]    |
| |  [Purple  ] [Green ] [Blue] [Gray   ]    |
| |  [        Delete the 35 lb band        ] |
| [ 65 lb   single               Purple  # ] |
| [ 100 lb  single                       . ] |
| [               + Add band               ] |
| Allow stacking                       [ On ]|
|   15 + 15 = 30 lb                          |
|   15 + 35 = 50 lb                          |
| Use for                                    |
| Standalone exercises                 [ On ]|
| Assisted pull-ups and dips           [ On ]|
| Cap boost                            [ On ]|
|--------------------------------------------|
| What this changes                          |
| Pull-up help: 100, 65, 35, 15 lb, then none|
| [                  DONE                  ] |
+--------------------------------------------+
```

The body scrolls. One band is open at a time.

| Control | Behavior | Field |
| --- | --- | --- |
| Add band | Keypad opens first. A band cannot exist without a weight. It starts as a single with no color | `bands[]` |
| Resistance | Stepper, 5 lb per tap, or keypad for values such as 12.5 | `effective_lb` |
| One weight / A range | A range adds lightest and full stretch. Resistance becomes the rating the engine uses, and stays inside the range | `min_lb`, `max_lb` |
| Single / Matching pair | A pair counts as two bands when stacking | `count` |
| Color tag | 14 dp swatch, always beside its name. `No color` is valid and is the default | `color_tag` |
| Delete | Immediate, with Undo | `bands[]` |
| Allow stacking | Shows real sums from the bands owned | `allow_stacking` |
| Use for | Three independent switches | `uses` |

- A color-only selector is never allowed. Changing the color never changes the weight.
- For assistance the order is reversed: the heaviest band helps the most, so progress runs 100, 65, 35, 15, then none.
- Cap boost adds a band to a capped dumbbell exercise. The rep target does not change, because band tension varies through the lift. The band is logged with the set.

### 6.6 Dumbbells and kettlebells

| Control | Behavior | Field |
| --- | --- | --- |
| Even steps / List of weights | Switching to a list starts from the current range | `discrete_lb` |
| Lightest, Heaviest | Steppers move by the step below | `min_lb`, `max_lb` |
| Step between weights | 1, 2.5, 5, 10 | `increment_lb` |
| Weight list | Grid of 5 columns. Tap one to change or delete it. Add uses the keypad | `discrete_lb` |

A list is for gaps: with 5, 10, 25 and 55, the stepper goes from 25 straight to 55. If the target falls in a gap, the app uses the next weight down and says so: "No 40s here: 10–12 became …".

**Result of changing the maximum at Home Gym**

| Dumbbell maximum | Chest press on Today and in the set |
| --- | --- |
| 65 or more | 65s, 8–12, no cap line |
| 55 | 55s, 15–17 |
| 50 | 50s, myo-reps |
| 45 | Single-arm press, 45 |

### 6.7 Barbell and plates

| Control | Behavior | Field |
| --- | --- | --- |
| Empty bar | Stepper or keypad | `bar_weight_lb` |
| Most you can load | Total, bar and plates. Never below the bar | `max_total_lb` |
| Smallest jump, both sides together | 1, 2.5, 5, 10 | `smallest_plate_pair_lb` |

The label says "both sides together" because the field is a pair. A line below translates it: "Your smallest plate is 1.25 lb." The effect line shows the load per side. Leg press uses the same editor with "sled" in place of "bar".

### 6.8 Cable stack and stations

| Control | Behavior | Field |
| --- | --- | --- |
| Lightest, Heaviest | Numbers printed on the stack | `min_lb`, `max_lb` |
| Step between plates | 5, 10, 15, 20 | `increment_lb` |
| Add-on pin | None, 2.5, 5, 7.5 | `add_on_pin_lb` |
| Pulley | `1:1 feels like the label`, `2:1 feels like half` | `pulley_ratio` |

The set screen always shows the number on the stack, because that is where the pin goes. At 2:1 a quiet line adds the real resistance: "120 on the stack feels like 60".

**Stations** (bench, squat stand) have only the on/off switch. Pull-up bars and dip stations add an *Added weight* switch and a maximum (`supports_added_weight`, `max_added_weight_lb`).

### 6.9 Manager and editor states

| State | Event | Result |
| --- | --- | --- |
| Manager | Tap a row | Editor. Back returns to the same scroll position |
| Manager | Switch off | Row dims, count drops, today's plan rebuilds |
| Manager | + Add | Sheet of catalog items not here yet. Choosing one opens its editor |
| Manager | Search or category with no match | "Nothing matches", with the next step |
| Manager | Scan | Capture, then Review, then back here |
| Editor | Any change | Saved. Today and the active set recalculate |
| Editor | Change during a workout | Remaining targets update. Logged sets stay as they were |
| Manager or editor | Switch off during a workout | The current workout keeps its exercises. The next plan leaves them out |
| Editor | Last band deleted | "No bands added yet". Last weight in a list cannot be deleted |
| Any | Offline | Everything works. The inventory is stored on the phone |

---

## 7. Screen 6: warm-up and stretch

Both are ordinary blocks in the session, not overlays, so the dock, timers and lookahead work unchanged. Both can be skipped in one tap without a confirmation.

### 7.1 Warm-up

```text
+--------------------------------------------+
|  0:40      Warm-up             44 min left |
|--------------------------------------------|
| Warm-up for DB Chest Press                 |
|                                            |
| [ ] Thoracic rotations         8 each side |
| [ ] Band pull-aparts                    15 |
|--------------------------------------------|
| Ramp sets, not counted in your 4           |
| [ ] 25 each x 8              straight on   |
| [ ] 40 each x 4              rest 45 s     |
|                                            |
| [           Skip to first set            ] |
| [            DONE: ROTATIONS             ] |
|--------------------------------------------|
| NEXT  Set 1 of 4, 55 each x 15-17      [^] |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Session bar | 24 | 48 |
| Title | 72 | 56 |
| Mobility rows, 2 × 64 | 128 | 128 |
| Ramp heading | 256 | 32 |
| Ramp rows, 2 × 72 | 288 | 144 |
| Flex | 432 | 239 |
| Skip | 671 | 56 |
| Gap | 727 | 12 |
| CTA | 739 | 72 |
| Gap | 811 | 8 |
| Dock | 819 | 72 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

- Ramp loads round to the location's increment: 50% of 55 becomes 25, and 75% becomes 40.
- **Engine recommendation:** drop the 90% ramp set when the working set is 15 reps or more. It prepares for heavy loads, and a capped 55 is not heavy for this lifter.
- Ramp sets never appear in "Set 2 of 4" or in weekly volume.

### 7.2 Stretch

```text
+--------------------------------------------+
| 41:20      Stretch              4 min left |
|--------------------------------------------|
| Doorway chest stretch                      |
| Workout saved                              |
|                                            |
|                  0:28                      |
|            LEFT side, then right           |
|                                            |
| Forearm on the frame. Turn away slowly.    |
|            [ reference image ]             |
|                                            |
| 2  Overhead triceps            30 s a side |
| 3  Lat hang                    40 s        |
|                                            |
| [      Back      ]      [ Skip this one  ] |
| [                 FINISH                 ] |
|--------------------------------------------|
| NEXT  Overhead triceps                 [^] |
+--------------------------------------------+
```

| Region | y start | Height |
| --- | ---: | ---: |
| Status inset | 0 | 24 |
| Session bar | 24 | 48 |
| Name and saved status | 72 | 56 |
| Timer | 128 | 136 |
| Side indicator | 264 | 40 |
| Cue and image | 304 | 160 |
| Remaining, 3 × 48 | 464 | 144 |
| Flex | 608 | 55 |
| Back and Skip | 663 | 64 |
| Gap | 727 | 12 |
| Finish | 739 | 72 |
| Gap | 811 | 8 |
| Dock | 819 | 72 |
| Navigation inset | 891 | 24 |
| **Total** | | **915** |

- The stretch timer is chalk. Cyan and amber keep their meanings.
- The workout is saved after the last lifting set, so leaving during a stretch loses nothing.

### 7.3 States

| State | Event | Result |
| --- | --- | --- |
| Drill or ramp row | CTA | Tick it and move to the next. The 45 s ramp rest uses the long-rest pattern |
| Any warm-up row | Skip to first set | Set 1. Unused minutes return to the session |
| Last lifting set | Logged, stretch on | Save, then stretch |
| Last lifting set | Logged, stretch off | Summary, with "Add a 5 min stretch" |
| Stretch hold | Reaches 0 | Haptic, then the other side or next stretch, with no tap |
| Any stretch | Finish | Summary |

---

## 8. Anti-slop checklist for the prototype

### Visual

- [ ] No gradients, glows, blur or drop shadows. Depth comes from surface steps and 1 dp borders.
- [ ] One focal element per screen, identifiable in a blurred screenshot.
- [ ] Only one of Volt, Cyan or Amber fills a large area at a time.
- [ ] Violet appears only as the 3 dp superset rail. Gold does not appear. The one exception is a band's color tag: it is the lifter's own data, at most 14 dp, and always beside a weight or a color name.
- [ ] Sections are separated by space and hairlines, not stacks of rounded cards.
- [ ] Corner radius: 4 dp for controls, 0 for bands and rails. No pill shapes.
- [ ] No emoji. Every icon has a text label, except `−` and `+`.
- [ ] Bundled fonts load. Numerals are tabular and do not shift as they count.

### Copy

- [ ] Every string says what is happening or what to do. No praise, streaks or motivational lines.
- [ ] Dumbbell loads are per hand everywhere.
- [ ] No "AI", "smart" or "optimized" labels, and no confidence percentages.
- [ ] Overrides are acknowledged without a warning tone.
- [ ] No text truncates at 412 dp or at 360 dp.

### Ergonomics

- [ ] Each region matches its dp budget at 412 × 915, with insets drawn.
- [ ] All targets are at least 48 dp tall, and neighbors are at least 8 dp apart, counting invisible tap areas.
- [ ] The CTA does not move between set, rest, pause and superset states.
- [ ] A double tap on Log never skips the rest that follows.
- [ ] No action depends on a swipe, long press or hover.

### Behavior

- [ ] Timers really run, including while the lookahead sheet is open.
- [ ] Log works with the sheet open.
- [ ] Changing split, duration or location really changes the list and finish time.
- [ ] Changing the dumbbell maximum changes Today and the active set.
- [ ] A band can be added, reweighted, tagged, paired and deleted. No band exists without a weight.
- [ ] The top bar on Today never names a single piece of equipment.
- [ ] Demo data matches section 2.3 on every screen.
- [ ] A state switcher outside the phone frame reaches every state in this spec.
- [ ] Reduced motion is respected. Nothing pulses continuously.

### Acceptance tests

- [ ] **One-second test:** from a 1-second view of the set screen, a person can state the load, the reps and the sets left.
- [ ] **Grayscale test:** long rest and short pause are still told apart with color removed.
- [ ] **Distance test:** the timer is readable on a real phone from 2 m.
- [ ] **Contrast test:** measured ratios are at least 7:1 for workout numerals and 4.5:1 for all other text.

---

## 9. Open questions

1. **Burst logging.** Resolved: tap per burst in v1. Hands-free pacing comes after v1.
2. **App navigation.** Resolved: no tab bar. Location, Equipment, History and Settings sit in Today's top bar.
3. **Per-hand display.** Should history and charts also use per-hand loads? Recommendation: yes, with total load only in exported data.
