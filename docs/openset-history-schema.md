# OpenSet v1 History Import Schema

Anyset imports historical workout logs in one standardized **OpenSet v1 JSON** format so you (or your AI assistant) can convert exports from any other app (MyoAdapt, Strong, Hevy, spreadsheets, etc.) into a single lossless schema.

## Accepted JSON Shapes

1. **History Bundle (recommended for multi-session imports):**
   ```json
   {
     "openset_version": "1.0",
     "type": "history",
     "sessions": [
       {
         "name": "Upper A",
         "started_at": "2026-11-18T08:30:00Z",
         "ended_at": "2026-11-18T09:15:00Z",
         "blocks": [
           {
             "execution_mode": "SEQUENTIAL",
             "rest_sec": 120,
             "sets": [
               { "exercise_id": "db-bench-press", "set_kind": "warmup", "load_lb": 80, "reps": 8, "rir": 5 },
               { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 140, "reps": 10, "rir": 2 }
             ]
           }
         ]
       }
     ]
   }
   ```
2. **Single OpenSet v1 Workout Document** (`"type": "workout"` — including any session exported directly from Anyset).
3. **JSON Array of OpenSet v1 Workout Documents** (`[ { ... }, { ... } ]`).

## Field Notes

| Field | Required? | Notes |
| --- | --- | --- |
| `openset_version` | Yes (root) | Must start with `"1."` (e.g., `"1.0"`). Optional on inner sessions inside `"sessions": [...]`. |
| `started_at` / `ended_at` | Recommended | ISO-8601 UTC (`"2026-11-18"`, `"2026-11-18T08:30:00Z"`) or Unix epoch seconds. |
| `execution_mode` | Optional | Defaults to `"SEQUENTIAL"`. Also supports `"SUPERSET"`, `"CLUSTER"`, `"CIRCUIT"`, `"INTERVAL"`, `"EMOM"`, `"AMRAP"`, `"FOR_TIME"`. |
| `exercise_id` | Yes | Exact RepDB / custom exercise slug (e.g. `"db-bench-press"`, `"squat"`) or a clean English exercise name (mapped interactively in Step 2). |
| `set_kind` | Optional | `"working"` (default), `"warmup"`, `"myo_mini"`, `"interval"`, `"station"`. |
| `load_lb` / `load_kg` | Optional | Total load (for dumbbells, total pair weight). `load_kg` is automatically converted to `lb`. |
| `reps` | Strength sets | Integer reps performed. |
| `rir` / `rpe` | Optional | `rir` (`0`–`6`) or `rpe` (`1`–`10`, automatically converted via `10 - rpe`). |
| `distance_m`, `duration_sec`, `watts`, `calories` | Conditioning / Erg | Preserved losslessly on conditioning and erg blocks. |
| `id` (session / block / set) | Optional | Preserved if provided; otherwise generated deterministically from content so re-importing the same JSON skips duplicates cleanly. |
