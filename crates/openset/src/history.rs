//! Pure-Rust OpenSet v1 JSON workout history importer.
//!
//! Accepts one standardized OpenSet v1 JSON format in three natural shapes:
//! 1. History bundle object: `{ "openset_version": "1.0", "type": "history", "sessions": [...] }`
//! 2. Single workout document: `{ "openset_version": "1.0", "type": "workout", "started_at": "...", "blocks": [...] }`
//! 3. Array of workout documents: `[ { "openset_version": "1.0", ... }, ... ]`
//!
//! Features:
//! - Lossless import of strength, supersets, myo-reps, cardio, plyo, and erg metrics (`watts`, `calories`, `distance_m`, `duration_sec`, `rpe`, `rir`)
//! - Supports `load_lb` or `load_kg` (normalized to canonical `lb`), `rir` or `rpe`, and ISO-8601 UTC strings or Unix epoch timestamps
//! - Exact RepDB/custom `exercise_id` matching plus guided fuzzy name matching when an AI/translator supplies human names instead of slugs
//! - Deterministic FNV-1a content-addressed IDs (`imp-os-sess-*`, `imp-os-blk-*`, `imp-os-set-*`) when IDs are omitted (or preserves explicit IDs), ensuring 100% idempotent re-imports with zero duplicates

use std::collections::{BTreeMap, HashMap, HashSet};

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{ExerciseBlock, ExecutionMode, SetKind, SplitKind, WorkoutSession, WorkoutSet};
use serde::Deserialize;

use crate::openset_to_execution_mode;

pub const KG_TO_LB: f32 = 2.204_622_6;
const EXACT_MATCH_THRESHOLD: f32 = 0.92;
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// Prompt template users can share with any AI assistant to convert exports from another
/// training app (MyoAdapt, Strong, Hevy, spreadsheets, etc.) into canonical OpenSet v1 History JSON.
pub const OPENSET_HISTORY_AI_PROMPT: &str = r#"Convert my attached workout history into canonical Anyset OpenSet v1 History JSON.

Output ONLY valid JSON matching this schema:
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
            { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 140, "reps": 10, "rir": 2 }
          ]
        }
      ]
    }
  ]
}

Rules:
- Use total pair weight for dumbbells (e.g. two 55 lb dumbbells = load_lb: 110). You may use "load_kg" instead of "load_lb" if source weights are in kg.
- Use "rir" (0-6) or "rpe" (1-10). Tag warmups with "set_kind": "warmup".
- Conditioning/erg sets may include "distance_m", "duration_sec", "watts", "calories", "rpe".
- Use RepDB slug IDs when known (e.g. "barbell-back-squat", "db-bench-press", "romanian-deadlift"), or clean English exercise names (Anyset's importer maps them interactively).
- Keep timestamps in ISO-8601 UTC (YYYY-MM-DD or YYYY-MM-DDTHH:MM:SSZ)."#;

/// Realistic multi-session OpenSet v1 History bundle mixing exact RepDB slugs, `load_lb` & `load_kg`,
/// `rir` & `rpe`, warm-ups, conditioning/erg metrics, and 3 human-readable exercise names for Step 2 mapping.
pub const SAMPLE_OPENSET_HISTORY_JSON: &str = r#"{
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
            { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 135, "reps": 10, "rir": 2 },
            { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 140, "reps": 10, "rir": 1 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "Incline DB Bench", "set_kind": "working", "load_lb": 120, "reps": 10, "rir": 2 },
            { "exercise_id": "Incline DB Bench", "set_kind": "working", "load_lb": 120, "reps": 9, "rir": 1 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "lat-pulldown", "set_kind": "working", "load_lb": 150, "reps": 10, "rpe": 8.0 },
            { "exercise_id": "lat-pulldown", "set_kind": "working", "load_lb": 150, "reps": 9, "rpe": 8.5 }
          ]
        }
      ]
    },
    {
      "name": "Lower A",
      "started_at": "2026-12-02T08:30:00Z",
      "ended_at": "2026-12-02T09:20:00Z",
      "blocks": [
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 180,
          "sets": [
            { "exercise_id": "squat", "set_kind": "working", "load_lb": 265, "reps": 6, "rir": 2 },
            { "exercise_id": "squat", "set_kind": "working", "load_lb": 275, "reps": 6, "rir": 2 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 150,
          "sets": [
            { "exercise_id": "romanian-deadlift", "set_kind": "working", "load_kg": 100, "reps": 8, "rir": 2 },
            { "exercise_id": "romanian-deadlift", "set_kind": "working", "load_kg": 100, "reps": 8, "rir": 1 }
          ]
        }
      ]
    },
    {
      "name": "Push",
      "started_at": "2026-12-16T08:30:00Z",
      "ended_at": "2026-12-16T09:10:00Z",
      "blocks": [
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 120,
          "sets": [
            { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 140, "reps": 10, "rir": 2 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "Seated DB OHP", "set_kind": "working", "load_lb": 90, "reps": 8, "rir": 1 },
            { "exercise_id": "Seated DB OHP", "set_kind": "working", "load_lb": 90, "reps": 8, "rir": 2 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 60,
          "sets": [
            { "exercise_id": "lateral-raise", "set_kind": "working", "load_lb": 40, "reps": 14, "rir": 1 }
          ]
        }
      ]
    },
    {
      "name": "Pull + RowErg",
      "started_at": "2026-12-27T08:30:00Z",
      "ended_at": "2026-12-27T09:15:00Z",
      "blocks": [
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "lat-pulldown", "set_kind": "working", "load_lb": 155, "reps": 10, "rpe": 8.0 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 60,
          "sets": [
            { "exercise_id": "DB Curl", "set_kind": "working", "load_lb": 60, "reps": 12, "rir": 2 },
            { "exercise_id": "DB Curl", "set_kind": "working", "load_lb": 60, "reps": 11, "rir": 1 }
          ]
        },
        {
          "execution_mode": "FOR_TIME",
          "rest_sec": 60,
          "sets": [
            { "exercise_id": "rowing-machine", "set_kind": "station", "distance_m": 1000, "duration_sec": 235, "watts": 215, "calories": 58, "rpe": 8.5 }
          ]
        }
      ]
    }
  ]
}"#;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum TimestampValue {
    Epoch(i64),
    Iso(String),
}

impl TimestampValue {
    fn to_epoch_sec(&self) -> Option<i64> {
        match self {
            TimestampValue::Epoch(ts) if *ts > 0 => Some(*ts),
            TimestampValue::Epoch(_) => None,
            TimestampValue::Iso(s) => parse_iso_or_epoch_str(s),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RawHistoryBundle {
    openset_version: String,
    #[serde(rename = "type")]
    doc_type: String,
    #[serde(default)]
    sessions: Vec<RawWorkoutDoc>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawWorkoutDoc {
    #[serde(default)]
    openset_version: Option<String>,
    #[serde(rename = "type", default)]
    doc_type: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    started_at: Option<TimestampValue>,
    #[serde(default)]
    ended_at: Option<TimestampValue>,
    #[serde(default)]
    date: Option<TimestampValue>,
    #[serde(default)]
    blocks: Vec<RawBlockDoc>,
    #[serde(default)]
    x_anyset_location_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawBlockDoc {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    execution_mode: Option<String>,
    #[serde(default)]
    group_label: Option<String>,
    #[serde(default)]
    rest_sec: Option<u16>,
    #[serde(default)]
    intra_set_rest_sec: Option<u16>,
    #[serde(default)]
    time_cap_sec: Option<u32>,
    #[serde(default)]
    sets: Vec<RawEntryDoc>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawEntryDoc {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    exercise_id: Option<String>,
    #[serde(default)]
    exercise: Option<String>,
    #[serde(default)]
    set_kind: Option<SetKind>,
    #[serde(default)]
    load_lb: Option<f32>,
    #[serde(default)]
    load_kg: Option<f32>,
    #[serde(default)]
    reps: Option<u16>,
    #[serde(default)]
    rir: Option<f32>,
    #[serde(default)]
    rpe: Option<f32>,
    #[serde(default)]
    distance_m: Option<f32>,
    #[serde(default)]
    duration_sec: Option<f32>,
    #[serde(default)]
    pace_sec_per_km: Option<f32>,
    #[serde(default)]
    watts: Option<f32>,
    #[serde(default)]
    calories: Option<f32>,
    #[serde(default)]
    completed_at: Option<TimestampValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedHistorySession {
    pub explicit_id: Option<String>,
    pub name: String,
    pub started_at: i64,
    pub ended_at: i64,
    pub location_id: Option<String>,
    pub blocks: Vec<ParsedHistoryBlock>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedHistoryBlock {
    pub explicit_id: Option<String>,
    pub execution_mode: ExecutionMode,
    pub group_label: Option<String>,
    pub rest_sec: u16,
    pub intra_set_rest_sec: Option<u16>,
    pub time_cap_sec: Option<u32>,
    pub sets: Vec<ParsedHistorySet>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedHistorySet {
    pub explicit_id: Option<String>,
    pub raw_exercise_ref: String,
    pub set_kind: SetKind,
    pub load_lb: Option<f32>,
    pub reps: Option<u16>,
    pub rir: Option<f32>,
    pub rpe: Option<f32>,
    pub distance_m: Option<f32>,
    pub duration_sec: Option<f32>,
    pub pace_sec_per_km: Option<f32>,
    pub watts: Option<f32>,
    pub calories: Option<f32>,
    pub completed_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExerciseMatch {
    ExactMatch {
        raw_name: String,
        exercise_id: String,
        exercise_name: String,
        score: f32,
    },
    NeedsMapping {
        raw_name: String,
        set_count: usize,
        /// Top 3 catalog suggestions: `(exercise_id, exercise_name, similarity_score)`.
        suggestions: Vec<(String, String, f32)>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedOpenSetHistory {
    pub source_kind: String,
    pub sessions: Vec<ParsedHistorySession>,
    pub total_sets: usize,
    pub matches: Vec<ExerciseMatch>,
    pub warnings: Vec<String>,
}

impl ParsedOpenSetHistory {
    /// Returns `(exact_count, needs_mapping_count, skipped_count)` applying user overrides.
    pub fn mapping_counts(&self, overrides: &HashMap<String, Option<String>>) -> (usize, usize, usize) {
        let mut exact = 0usize;
        let mut needs_mapping = 0usize;
        let mut skipped = 0usize;
        for m in &self.matches {
            match m {
                ExerciseMatch::ExactMatch { raw_name, .. } => match overrides.get(raw_name) {
                    Some(None) => skipped += 1,
                    _ => exact += 1,
                },
                ExerciseMatch::NeedsMapping { raw_name, .. } => match overrides.get(raw_name) {
                    Some(Some(_)) => exact += 1,
                    Some(None) => skipped += 1,
                    None => needs_mapping += 1,
                },
            }
        }
        (exact, needs_mapping, skipped)
    }

    pub fn resolved_exercise_id(
        &self,
        raw_name: &str,
        overrides: &HashMap<String, Option<String>>,
    ) -> Option<String> {
        if let Some(ov) = overrides.get(raw_name) {
            return ov.clone();
        }
        self.matches.iter().find_map(|m| match m {
            ExerciseMatch::ExactMatch {
                raw_name: name,
                exercise_id,
                ..
            } if name == raw_name => Some(exercise_id.clone()),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryImportPreview {
    pub source_kind: String,
    pub sessions_count: usize,
    pub new_sets_count: usize,
    pub duplicate_sets_skipped: usize,
    pub unmapped_count: usize,
    /// Top exercises by computed RIR-normalized e1RM: `(exercise_id, name, best_e1rm_lb)`.
    pub top_e1rms: Vec<(String, String, f32)>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct BuiltHistoryImportBatch {
    pub sessions: Vec<WorkoutSession>,
    pub blocks: Vec<ExerciseBlock>,
    pub sets: Vec<WorkoutSet>,
    pub preview: HistoryImportPreview,
}

/// Parses OpenSet v1 JSON (history bundle, single workout doc, or array of workout docs)
/// and classifies every referenced exercise against `catalog`.
pub fn parse_openset_history_json(
    raw: &str,
    catalog: &ExerciseCatalog,
    fallback_now_sec: i64,
) -> Result<ParsedOpenSetHistory, String> {
    let cleaned = raw.trim().trim_start_matches('\u{feff}');
    if cleaned.is_empty() {
        return Err("Paste OpenSet v1 JSON history or tap Load Sample JSON first.".into());
    }

    let val: serde_json::Value =
        serde_json::from_str(cleaned).map_err(|e| format!("Invalid JSON: {e}"))?;

    let (source_kind, raw_sessions): (&str, Vec<RawWorkoutDoc>) = if val.is_array() {
        let docs: Vec<RawWorkoutDoc> = serde_json::from_value(val)
            .map_err(|e| format!("Invalid OpenSet workout array: {e}"))?;
        ("OpenSet v1 Workout List", docs)
    } else if let Some(obj) = val.as_object() {
        let doc_type = obj
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if doc_type == "history" || obj.contains_key("sessions") {
            let bundle: RawHistoryBundle = serde_json::from_value(val)
                .map_err(|e| format!("Invalid OpenSet v1 history bundle: {e}"))?;
            if !bundle.openset_version.starts_with("1.") {
                return Err(format!(
                    "Unsupported openset_version \"{}\". Expected \"1.0\".",
                    bundle.openset_version
                ));
            }
            if !bundle.doc_type.eq_ignore_ascii_case("history") {
                return Err(format!(
                    "Expected \"type\": \"history\" (or \"workout\"), got \"{}\".",
                    bundle.doc_type
                ));
            }
            ("OpenSet v1 History", bundle.sessions)
        } else {
            let doc: RawWorkoutDoc = serde_json::from_value(val)
                .map_err(|e| format!("Invalid OpenSet v1 workout JSON: {e}"))?;
            if let Some(ver) = &doc.openset_version {
                if !ver.starts_with("1.") {
                    return Err(format!(
                        "Unsupported openset_version \"{ver}\". Expected \"1.0\"."
                    ));
                }
            } else {
                return Err("Missing `openset_version` (expected \"1.0\").".into());
            }
            ("OpenSet v1 Workout", vec![doc])
        }
    } else {
        return Err("Expected an OpenSet v1 JSON object or array of workout objects.".into());
    };

    if raw_sessions.is_empty() {
        return Err("No workout sessions found in this OpenSet v1 JSON.".into());
    }

    let mut sessions = Vec::new();
    let mut warnings = Vec::new();
    let mut ref_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_sets = 0usize;

    for (sess_idx, raw_sess) in raw_sessions.into_iter().enumerate() {
        if let Some(ver) = &raw_sess.openset_version {
            if !ver.starts_with("1.") {
                warnings.push(format!(
                    "Session #{}: unsupported openset_version \"{ver}\" — skipped.",
                    sess_idx + 1
                ));
                continue;
            }
        }
        if let Some(dt) = &raw_sess.doc_type {
            if !dt.eq_ignore_ascii_case("workout") {
                warnings.push(format!(
                    "Session #{}: unexpected type \"{dt}\" — skipped.",
                    sess_idx + 1
                ));
                continue;
            }
        }

        let name = raw_sess
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Imported Session")
            .to_string();

        // Derive session timestamp from started_at -> date -> earliest set completed_at -> fallback
        let earliest_set_ts = raw_sess
            .blocks
            .iter()
            .flat_map(|b| b.sets.iter())
            .filter_map(|s| s.completed_at.as_ref().and_then(TimestampValue::to_epoch_sec))
            .min();
        let started_at = raw_sess
            .started_at
            .as_ref()
            .and_then(TimestampValue::to_epoch_sec)
            .or_else(|| raw_sess.date.as_ref().and_then(TimestampValue::to_epoch_sec))
            .or(earliest_set_ts)
            .unwrap_or_else(|| {
                warnings.push(format!(
                    "Session \"{name}\" had no timestamp — defaulted to today."
                ));
                fallback_now_sec
            });

        let latest_set_ts = raw_sess
            .blocks
            .iter()
            .flat_map(|b| b.sets.iter())
            .filter_map(|s| s.completed_at.as_ref().and_then(TimestampValue::to_epoch_sec))
            .max();
        let ended_at = raw_sess
            .ended_at
            .as_ref()
            .and_then(TimestampValue::to_epoch_sec)
            .or(latest_set_ts)
            .unwrap_or(started_at + 2700)
            .max(started_at + 60);

        let mut parsed_blocks = Vec::new();
        let mut set_offset = 0i64;

        for raw_blk in raw_sess.blocks {
            let execution_mode = raw_blk
                .execution_mode
                .as_deref()
                .map(openset_to_execution_mode)
                .unwrap_or(ExecutionMode::Sequential);
            let rest_sec = raw_blk.rest_sec.unwrap_or(90);

            let mut parsed_sets = Vec::new();
            for raw_set in raw_blk.sets {
                let raw_ex = raw_set
                    .exercise_id
                    .as_deref()
                    .or(raw_set.exercise.as_deref())
                    .map(str::trim)
                    .unwrap_or("");
                if raw_ex.is_empty() {
                    warnings.push(format!(
                        "Session \"{name}\": skipped a set with missing `exercise_id`."
                    ));
                    continue;
                }

                let load_lb = if let Some(lb) = raw_set.load_lb {
                    if lb.is_finite() && lb >= 0.0 {
                        Some(lb)
                    } else {
                        None
                    }
                } else if let Some(kg) = raw_set.load_kg {
                    if kg.is_finite() && kg >= 0.0 {
                        Some(kg * KG_TO_LB)
                    } else {
                        None
                    }
                } else {
                    None
                };

                let rpe = raw_set
                    .rpe
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(1.0, 10.0));
                let rir = raw_set
                    .rir
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(0.0, 6.0))
                    .or_else(|| rpe.map(|r| (10.0 - r).clamp(0.0, 6.0)));

                let set_kind = raw_set.set_kind.unwrap_or(SetKind::Working);
                let has_work = raw_set.reps.is_some_and(|r| r > 0)
                    || raw_set.distance_m.is_some_and(|d| d > 0.0)
                    || raw_set.duration_sec.is_some_and(|d| d > 0.0)
                    || raw_set.calories.is_some_and(|c| c > 0.0)
                    || raw_set.watts.is_some_and(|w| w > 0.0);
                if !has_work {
                    warnings.push(format!(
                        "Session \"{name}\" ({raw_ex}): skipped empty set with no reps/distance/duration."
                    ));
                    continue;
                }

                let completed_at = raw_set
                    .completed_at
                    .as_ref()
                    .and_then(TimestampValue::to_epoch_sec)
                    .unwrap_or(started_at + set_offset);
                set_offset += 1;

                *ref_counts.entry(raw_ex.to_string()).or_insert(0) += 1;
                total_sets += 1;

                parsed_sets.push(ParsedHistorySet {
                    explicit_id: raw_set.id.filter(|s| !s.trim().is_empty()),
                    raw_exercise_ref: raw_ex.to_string(),
                    set_kind,
                    load_lb,
                    reps: raw_set.reps,
                    rir,
                    rpe,
                    distance_m: raw_set.distance_m,
                    duration_sec: raw_set.duration_sec,
                    pace_sec_per_km: raw_set.pace_sec_per_km,
                    watts: raw_set.watts,
                    calories: raw_set.calories,
                    completed_at,
                });
            }

            if !parsed_sets.is_empty() {
                parsed_blocks.push(ParsedHistoryBlock {
                    explicit_id: raw_blk.id.filter(|s| !s.trim().is_empty()),
                    execution_mode,
                    group_label: raw_blk.group_label,
                    rest_sec,
                    intra_set_rest_sec: raw_blk.intra_set_rest_sec,
                    time_cap_sec: raw_blk.time_cap_sec,
                    sets: parsed_sets,
                });
            }
        }

        if !parsed_blocks.is_empty() {
            sessions.push(ParsedHistorySession {
                explicit_id: raw_sess.id.filter(|s| !s.trim().is_empty()),
                name,
                started_at,
                ended_at,
                location_id: raw_sess.x_anyset_location_id.filter(|s| !s.trim().is_empty()),
                blocks: parsed_blocks,
            });
        }
    }

    if sessions.is_empty() || total_sets == 0 {
        return Err(if let Some(first_warn) = warnings.first() {
            first_warn.clone()
        } else {
            "No valid workout sets found in this OpenSet v1 JSON.".into()
        });
    }

    let matches = ref_counts
        .into_iter()
        .map(|(raw_name, set_count)| classify_exercise_ref(&raw_name, set_count, catalog))
        .collect();

    Ok(ParsedOpenSetHistory {
        source_kind: source_kind.to_string(),
        sessions,
        total_sets,
        matches,
        warnings,
    })
}

/// Resolves the deterministic exercise mapping map from `parsed` + user `overrides`.
pub fn resolve_exercise_mappings(
    parsed: &ParsedOpenSetHistory,
    overrides: &HashMap<String, Option<String>>,
) -> (HashMap<String, String>, usize) {
    let mut map = HashMap::new();
    let mut unmapped = 0usize;

    for m in &parsed.matches {
        match m {
            ExerciseMatch::ExactMatch {
                raw_name,
                exercise_id,
                ..
            } => {
                if let Some(ov) = overrides.get(raw_name) {
                    if let Some(id) = ov {
                        map.insert(raw_name.clone(), id.clone());
                    }
                } else {
                    map.insert(raw_name.clone(), exercise_id.clone());
                }
            }
            ExerciseMatch::NeedsMapping { raw_name, .. } => {
                if let Some(ov) = overrides.get(raw_name) {
                    if let Some(id) = ov {
                        map.insert(raw_name.clone(), id.clone());
                    }
                } else {
                    unmapped += 1;
                }
            }
        }
    }

    (map, unmapped)
}

/// Builds deterministic, content-addressed `WorkoutSession`, `ExerciseBlock`, and `WorkoutSet`
/// records plus a dry-run [`HistoryImportPreview`] checked against `existing_set_ids`.
pub fn build_history_import_batch(
    parsed: &ParsedOpenSetHistory,
    catalog: &ExerciseCatalog,
    overrides: &HashMap<String, Option<String>>,
    default_location_id: &str,
    existing_set_ids: &HashSet<String>,
) -> BuiltHistoryImportBatch {
    let (resolved, unmapped_count) = resolve_exercise_mappings(parsed, overrides);

    let mut sessions = Vec::new();
    let mut blocks = Vec::new();
    let mut sets = Vec::new();
    let mut new_sets_count = 0usize;
    let mut duplicate_sets_skipped = 0usize;
    let mut best_e1rm: HashMap<String, f32> = HashMap::new();
    let mut seen_session_ids: HashSet<String> = HashSet::new();
    let mut seen_block_ids: HashSet<String> = HashSet::new();
    let mut seen_set_ids: HashSet<String> = HashSet::new();

    for sess in &parsed.sessions {
        let day_ts = day_bucket_epoch_sec(sess.started_at);
        let session_id = sess.explicit_id.clone().unwrap_or_else(|| {
            format!(
                "imp-os-sess-{:016x}",
                fnv1a_parts(&[
                    &day_ts.to_string(),
                    &sess.started_at.to_string(),
                    &sess.name.to_ascii_lowercase(),
                ])
            )
        });

        let mut sess_blocks = Vec::new();
        let mut sess_sets = Vec::new();

        for (blk_order, blk) in sess.blocks.iter().enumerate() {
            let mut blk_sets: Vec<(&ParsedHistorySet, String)> = Vec::new();
            for s in &blk.sets {
                if let Some(mapped_id) = resolved.get(&s.raw_exercise_ref) {
                    blk_sets.push((s, mapped_id.clone()));
                }
            }
            if blk_sets.is_empty() {
                continue;
            }

            let planned_ex = blk_sets[0].1.clone();
            let block_id = blk.explicit_id.clone().unwrap_or_else(|| {
                format!(
                    "imp-os-blk-{:016x}",
                    fnv1a_parts(&[&session_id, &planned_ex, &(blk_order as u16).to_string()])
                )
            });

            if seen_block_ids.insert(block_id.clone()) {
                sess_blocks.push(ExerciseBlock {
                    id: block_id.clone(),
                    session_id: session_id.clone(),
                    block_order: blk_order as u16,
                    execution_mode: blk.execution_mode,
                    group_label: blk.group_label.clone(),
                    group_slot: None,
                    transition_sec: None,
                    planned_exercise_id: planned_ex,
                    cap_adaptation: None,
                    tempo_cue: None,
                    burst_target_count: None,
                    block_time_cap_sec: blk.time_cap_sec,
                    rest_between_sets_sec: blk.rest_sec,
                    intra_set_rest_sec: blk.intra_set_rest_sec,
                });
            }

            for (set_idx, (s, ex_id)) in blk_sets.into_iter().enumerate() {
                let w_tenths = s.load_lb.map(|w| (w * 10.0).round() as i64).unwrap_or(-1);
                let reps_val = s.reps.map(|r| r as i64).unwrap_or(-1);
                let dist_val = s.distance_m.map(|d| d.round() as i64).unwrap_or(-1);
                let set_id = s.explicit_id.clone().unwrap_or_else(|| {
                    format!(
                        "imp-os-set-{:016x}",
                        fnv1a_parts(&[
                            &block_id,
                            &ex_id,
                            &set_idx.to_string(),
                            &w_tenths.to_string(),
                            &reps_val.to_string(),
                            &dist_val.to_string(),
                        ])
                    )
                });

                if !seen_set_ids.insert(set_id.clone()) || existing_set_ids.contains(&set_id) {
                    duplicate_sets_skipped += 1;
                } else {
                    new_sets_count += 1;
                }

                if s.set_kind != SetKind::Warmup && s.set_kind != SetKind::MyoMini {
                    if let (Some(w), Some(r)) = (s.load_lb, s.reps) {
                        if w > 0.0 && r > 0 {
                            let e1rm = estimate_e1rm_epley(w, r, s.rir.unwrap_or(2.0));
                            best_e1rm
                                .entry(ex_id.clone())
                                .and_modify(|v| *v = v.max(e1rm))
                                .or_insert(e1rm);
                        }
                    }
                }

                let rounded_lb = s.load_lb.map(round1);
                sess_sets.push(WorkoutSet {
                    id: set_id,
                    block_id: block_id.clone(),
                    exercise_id: ex_id,
                    set_index: set_idx as u16,
                    set_kind: s.set_kind,
                    target_weight_lb: rounded_lb,
                    target_reps_min: s.reps,
                    target_reps_max: s.reps,
                    target_rir: s.rir,
                    actual_weight_lb: rounded_lb,
                    actual_reps: s.reps,
                    actual_rir: s.rir,
                    target_distance_m: s.distance_m,
                    target_duration_sec: s.duration_sec,
                    target_pace_sec_per_km: s.pace_sec_per_km,
                    actual_distance_m: s.distance_m,
                    actual_duration_sec: s.duration_sec,
                    actual_pace_sec_per_km: s.pace_sec_per_km,
                    actual_watts: s.watts,
                    actual_calories: s.calories,
                    actual_rpe: s.rpe,
                    actual_rest_sec: None,
                    completed_at: Some(s.completed_at),
                });
            }
        }

        if !sess_sets.is_empty() {
            if seen_session_ids.insert(session_id.clone()) {
                let split = infer_split_from_name(&sess.name);
                let dur_min = (((sess.ended_at - sess.started_at) / 60).clamp(15, 180)) as u16;
                sessions.push(WorkoutSession {
                    id: session_id,
                    location_id: sess
                        .location_id
                        .clone()
                        .unwrap_or_else(|| default_location_id.to_string()),
                    started_at: sess.started_at,
                    ended_at: Some(sess.ended_at),
                    target_duration_min: dur_min,
                    recommended_split: split,
                    chosen_split: split,
                    include_warmup: false,
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: false,
                    status: "completed".into(),
                });
            }
            blocks.extend(sess_blocks);
            sets.extend(sess_sets);
        }
    }

    let mut top_e1rms: Vec<(String, String, f32)> = best_e1rm
        .into_iter()
        .map(|(ex_id, e1rm)| {
            let name = catalog
                .get(&ex_id)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| ex_id.clone());
            (ex_id, name, round1(e1rm))
        })
        .collect();
    top_e1rms.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
    top_e1rms.truncate(8);

    let preview = HistoryImportPreview {
        source_kind: parsed.source_kind.clone(),
        sessions_count: sessions.len(),
        new_sets_count,
        duplicate_sets_skipped,
        unmapped_count,
        top_e1rms,
        warnings: parsed.warnings.clone(),
    };

    BuiltHistoryImportBatch {
        sessions,
        blocks,
        sets,
        preview,
    }
}

/// Classifies an exercise ID or human-readable name from OpenSet JSON against `catalog`.
/// Direct slug matches (including user custom exercises) resolve immediately with score `1.0`.
pub fn classify_exercise_ref(
    raw_ref: &str,
    set_count: usize,
    catalog: &ExerciseCatalog,
) -> ExerciseMatch {
    // 1. Direct catalog ID match (RepDB or custom exercise)
    if let Some(spec) = catalog.get(raw_ref) {
        return ExerciseMatch::ExactMatch {
            raw_name: raw_ref.to_string(),
            exercise_id: spec.id.clone(),
            exercise_name: spec.name.clone(),
            score: 1.0,
        };
    }
    let lowered = raw_ref.trim().to_ascii_lowercase();
    if let Some(spec) = catalog.get(&lowered) {
        return ExerciseMatch::ExactMatch {
            raw_name: raw_ref.to_string(),
            exercise_id: spec.id.clone(),
            exercise_name: spec.name.clone(),
            score: 1.0,
        };
    }

    // 2. Common canonical shorthand aliases
    if let Some(ex_id) = match_exact_alias(raw_ref) {
        if let Some(spec) = catalog.get(ex_id) {
            return ExerciseMatch::ExactMatch {
                raw_name: raw_ref.to_string(),
                exercise_id: spec.id.clone(),
                exercise_name: spec.name.clone(),
                score: 1.0,
            };
        }
    }

    // 3. Normalized name / fuzzy token similarity against all catalog entries
    let norm_query = normalize_exercise_name(raw_ref);
    let query_tokens: HashSet<String> = norm_query
        .split_whitespace()
        .map(str::to_string)
        .collect();

    let mut scored: Vec<(String, String, f32)> = Vec::new();
    for spec in catalog.all() {
        let norm_name = normalize_exercise_name(&spec.name);
        let norm_slug = normalize_exercise_name(&spec.id.replace('-', " "));
        let score = if norm_query == norm_name || norm_query == norm_slug {
            1.0
        } else {
            let name_score = similarity_score(&norm_query, &query_tokens, &norm_name);
            let slug_score = similarity_score(&norm_query, &query_tokens, &norm_slug);
            name_score.max(slug_score)
        };
        if score > 0.15 {
            scored.push((spec.id.clone(), spec.name.clone(), score));
        }
    }

    scored.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.1.cmp(&b.1)));

    if let Some((top_id, top_name, top_score)) = scored.first() {
        if *top_score >= EXACT_MATCH_THRESHOLD {
            return ExerciseMatch::ExactMatch {
                raw_name: raw_ref.to_string(),
                exercise_id: top_id.clone(),
                exercise_name: top_name.clone(),
                score: *top_score,
            };
        }
    }

    scored.truncate(3);
    ExerciseMatch::NeedsMapping {
        raw_name: raw_ref.to_string(),
        set_count,
        suggestions: scored,
    }
}

fn match_exact_alias(raw: &str) -> Option<&'static str> {
    let key = raw
        .trim()
        .to_ascii_lowercase()
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match key.as_str() {
        "barbell back squat" | "back squat" | "bb back squat" | "bb squat" => Some("squat"),
        "barbell bench press" | "flat barbell bench press" | "bb bench press" | "bb bench" => {
            Some("bench-press")
        }
        "dumbbell bench press" | "db bench press" | "db bench" | "flat db bench" => {
            Some("db-bench-press")
        }
        "incline dumbbell press" | "db incline press" | "incline db press" => {
            Some("incline-db-press")
        }
        "romanian deadlift" | "bb rdl" | "barbell rdl" | "barbell romanian deadlift" => {
            Some("romanian-deadlift")
        }
        "lat pulldown" | "wide grip lat pulldown" => Some("lat-pulldown"),
        "dumbbell lateral raise" | "db lateral raise" | "lateral raise" => Some("lateral-raise"),
        _ => None,
    }
}

fn normalize_exercise_name(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            cleaned.push(ch.to_ascii_lowercase());
        } else {
            cleaned.push(' ');
        }
    }
    let mut tokens: Vec<&str> = Vec::new();
    for tok in cleaned.split_whitespace() {
        match tok {
            "db" | "dbs" => tokens.push("dumbbell"),
            "bb" => tokens.push("barbell"),
            "kb" | "kbs" => tokens.push("kettlebell"),
            "bw" => tokens.push("bodyweight"),
            "ohp" => {
                tokens.push("overhead");
                tokens.push("press");
            }
            "rdl" => {
                tokens.push("romanian");
                tokens.push("deadlift");
            }
            "inc" | "incl" => tokens.push("incline"),
            "dec" | "decl" => tokens.push("decline"),
            "ext" => tokens.push("extension"),
            "tri" | "tricep" => tokens.push("triceps"),
            "bi" | "bicep" => tokens.push("biceps"),
            "pullups" => tokens.push("pullup"),
            "pushups" => tokens.push("pushup"),
            "curls" => tokens.push("curl"),
            "rows" => tokens.push("row"),
            "raises" => tokens.push("raise"),
            "squats" => tokens.push("squat"),
            "presses" => tokens.push("press"),
            "pulldowns" => tokens.push("pulldown"),
            "extensions" => tokens.push("extension"),
            _ => tokens.push(tok),
        }
    }
    tokens.join(" ")
}

fn similarity_score(norm_query: &str, query_tokens: &HashSet<String>, norm_target: &str) -> f32 {
    if query_tokens.is_empty() || norm_target.is_empty() {
        return 0.0;
    }
    let target_tokens: HashSet<String> = norm_target
        .split_whitespace()
        .map(str::to_string)
        .collect();
    if target_tokens.is_empty() {
        return 0.0;
    }

    let inter = query_tokens.intersection(&target_tokens).count() as f32;
    let union = query_tokens.union(&target_tokens).count() as f32;
    let jaccard = inter / union.max(1.0);

    if inter == query_tokens.len() as f32 && inter == target_tokens.len() as f32 {
        return 0.96;
    }

    let mut bonus = 0.0f32;
    if norm_target.starts_with(norm_query) || norm_query.starts_with(norm_target) {
        bonus += 0.14;
    } else if norm_target.contains(norm_query) || norm_query.contains(norm_target) {
        bonus += 0.08;
    }

    let mut partial = 0.0f32;
    for qt in query_tokens {
        if !target_tokens.contains(qt)
            && qt.len() >= 3
            && target_tokens
                .iter()
                .any(|tt| tt.starts_with(qt) || qt.starts_with(tt))
        {
            partial += 0.25 / union.max(1.0);
        }
    }

    let mut intent = 0.0f32;
    let q_has_bench = query_tokens.contains("bench");
    let t_has_press = target_tokens.contains("press");
    let q_has_pull = query_tokens.contains("pull") || query_tokens.contains("row");
    if q_has_bench && t_has_press && !target_tokens.contains("bench") {
        intent += 0.16;
    }
    if !q_has_pull && (target_tokens.contains("pull") || target_tokens.contains("fly")) {
        intent -= 0.12;
    }
    for modifier in [
        "incline", "decline", "seated", "paused", "deficit", "standing", "preacher", "ez",
    ] {
        if target_tokens.contains(modifier) && !query_tokens.contains(modifier) {
            intent -= 0.05;
        }
    }

    (jaccard + bonus + partial + intent).clamp(0.0, 0.90)
}

fn estimate_e1rm_epley(weight_lb: f32, reps: u16, rir: f32) -> f32 {
    if weight_lb <= 0.0 || reps == 0 {
        return 0.0;
    }
    weight_lb * (1.0 + (reps as f32 + rir.clamp(0.0, 6.0)) / 30.0)
}

fn round1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

fn fnv1a_parts(parts: &[&str]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn infer_split_from_name(name: &str) -> SplitKind {
    let low = name.to_ascii_lowercase();
    if low.contains("lower") || low.contains("leg") {
        SplitKind::Lower
    } else if low.contains("push") {
        SplitKind::Push
    } else if low.contains("pull") {
        SplitKind::Pull
    } else if low.contains("arm") || low.contains("delt") || low.contains("shoulder") {
        SplitKind::ArmsDelts
    } else if low.contains("chest") && low.contains("back") {
        SplitKind::ChestBack
    } else if low.contains("upper") {
        SplitKind::Upper
    } else if low.contains("cond") || low.contains("cardio") || low.contains("hyrox") {
        SplitKind::Conditioning
    } else {
        SplitKind::FullBody
    }
}

fn day_bucket_epoch_sec(ts: i64) -> i64 {
    ts.div_euclid(86_400) * 86_400
}

/// Parses ISO-8601 UTC (`YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SSZ`, `YYYY-MM-DD HH:MM:SS`) or numeric epoch seconds.
pub fn parse_iso_or_epoch_str(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(ts) = s.parse::<i64>() {
        if ts > 1_000_000_000 {
            return Some(ts);
        }
    }
    if s.len() >= 10 && s.as_bytes().get(4) == Some(&b'-') && s.as_bytes().get(7) == Some(&b'-') {
        let y: i64 = s[0..4].parse().ok()?;
        let m: u32 = s[5..7].parse().ok()?;
        let d: u32 = s[8..10].parse().ok()?;
        let time_part = s[10..].trim_start_matches(['T', 't', ' ']);
        let (hh, mm, ss) = parse_hms_opt(time_part);
        return gregorian_to_epoch(y, m, d, hh, mm, ss);
    }
    None
}

/// Formats Unix epoch seconds into canonical ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_iso_utc(epoch_sec: i64) -> String {
    let days = epoch_sec.div_euclid(86_400);
    let rem = epoch_sec.rem_euclid(86_400);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    format!("{year:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn parse_hms_opt(raw: &str) -> (u32, u32, u32) {
    let core = raw
        .trim()
        .trim_end_matches(['Z', 'z'])
        .split(['+', '.'])
        .next()
        .unwrap_or("")
        .trim();
    if core.is_empty() {
        return (12, 0, 0);
    }
    let parts: Vec<&str> = core.split(':').collect();
    let hh = parts.first().and_then(|p| p.parse::<u32>().ok()).unwrap_or(12);
    let mm = parts.get(1).and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    let ss = parts.get(2).and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    if hh > 23 || mm > 59 || ss > 59 {
        return (12, 0, 0);
    }
    (hh, mm, ss)
}

fn gregorian_to_epoch(year: i64, month: u32, day: u32, hh: u32, mm: u32, ss: u32) -> Option<i64> {
    if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + (day as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + (doe as i64) - 719_468;
    Some(days * 86_400 + (hh as i64) * 3600 + (mm as i64) * 60 + (ss as i64))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::export_workout;

    fn load_real_catalog() -> ExerciseCatalog {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        ExerciseCatalog::from_files(
            &root.join("data/sources/repdb/exercises.json"),
            Some(&root.join("data/overrides/enrichment.toml")),
        )
        .expect("real RepDB catalog loads")
    }

    #[test]
    fn parses_history_bundle_single_workout_and_array_with_kg_rpe_and_ergs() {
        let cat = load_real_catalog();
        let now = 1_798_500_000i64;

        // 1. Canonical OpenSet v1 history bundle
        let parsed = parse_openset_history_json(SAMPLE_OPENSET_HISTORY_JSON, &cat, now).unwrap();
        assert_eq!(parsed.source_kind, "OpenSet v1 History");
        assert_eq!(parsed.sessions.len(), 4);
        assert_eq!(parsed.total_sets, 19);

        // Verify load_kg conversion (100 kg -> 220.46 lb) and RPE -> RIR conversion (8.0 -> 2.0)
        let rdl_set = parsed
            .sessions
            .iter()
            .flat_map(|s| s.blocks.iter())
            .flat_map(|b| b.sets.iter())
            .find(|s| s.raw_exercise_ref == "romanian-deadlift")
            .expect("RDL set present");
        assert!((rdl_set.load_lb.unwrap() - 220.46226).abs() < 0.1);

        let pulldown_set = parsed
            .sessions
            .iter()
            .flat_map(|s| s.blocks.iter())
            .flat_map(|b| b.sets.iter())
            .find(|s| s.raw_exercise_ref == "lat-pulldown")
            .expect("Lat pulldown set present");
        assert_eq!(pulldown_set.rpe, Some(8.0));
        assert_eq!(pulldown_set.rir, Some(2.0));

        // Verify erg station metrics preserved
        let erg_set = parsed
            .sessions
            .iter()
            .flat_map(|s| s.blocks.iter())
            .flat_map(|b| b.sets.iter())
            .find(|s| s.raw_exercise_ref == "rowing-machine")
            .expect("Rowing machine set present");
        assert_eq!(erg_set.watts, Some(215.0));
        assert_eq!(erg_set.calories, Some(58.0));
        assert_eq!(erg_set.distance_m, Some(1000.0));

        // 2. Round-trip an exported Anyset OpenSet v1 single workout document directly into history import
        let blocks = vec![ExerciseBlock {
            id: "blk-1".into(),
            session_id: "sess-exp-1".into(),
            block_order: 0,
            execution_mode: ExecutionMode::Sequential,
            group_label: None,
            group_slot: None,
            transition_sec: None,
            planned_exercise_id: "db-bench-press".into(),
            cap_adaptation: None,
            tempo_cue: None,
            burst_target_count: None,
            block_time_cap_sec: None,
            rest_between_sets_sec: 120,
            intra_set_rest_sec: None,
        }];
        let sets = vec![WorkoutSet {
            id: "set-exp-1".into(),
            block_id: "blk-1".into(),
            exercise_id: "db-bench-press".into(),
            set_index: 0,
            set_kind: SetKind::Working,
            target_weight_lb: Some(130.0),
            target_reps_min: Some(10),
            target_reps_max: Some(10),
            target_rir: Some(2.0),
            actual_weight_lb: Some(130.0),
            actual_reps: Some(10),
            actual_rir: Some(2.0),
            target_distance_m: None,
            target_duration_sec: None,
            target_pace_sec_per_km: None,
            actual_distance_m: None,
            actual_duration_sec: None,
            actual_pace_sec_per_km: None,
            actual_watts: None,
            actual_calories: None,
            actual_rpe: None,
            actual_rest_sec: Some(120),
            completed_at: Some(1_795_000_000),
        }];
        let exported = export_workout("sess-exp-1", "Push", Some("loc-home"), &blocks, &sets);
        let exported_json = serde_json::to_string_pretty(&exported).unwrap();
        let re_parsed = parse_openset_history_json(&exported_json, &cat, now).unwrap();
        assert_eq!(re_parsed.source_kind, "OpenSet v1 Workout");
        assert_eq!(re_parsed.sessions.len(), 1);
        assert_eq!(re_parsed.sessions[0].started_at, 1_795_000_000);
        assert_eq!(re_parsed.sessions[0].blocks[0].sets[0].completed_at, 1_795_000_000);

        // 3. Bare JSON array of workout documents
        let arr_json = format!("[{exported_json}]");
        let arr_parsed = parse_openset_history_json(&arr_json, &cat, now).unwrap();
        assert_eq!(arr_parsed.source_kind, "OpenSet v1 Workout List");
        assert_eq!(arr_parsed.sessions.len(), 1);
    }

    #[test]
    fn exact_slugs_and_fuzzy_names_match_catalog_and_ids_are_idempotent() {
        let cat = load_real_catalog();

        match classify_exercise_ref("db-bench-press", 2, &cat) {
            ExerciseMatch::ExactMatch { exercise_id, .. } => assert_eq!(exercise_id, "db-bench-press"),
            other => panic!("expected direct slug exact match, got {other:?}"),
        }
        match classify_exercise_ref("BB RDL", 2, &cat) {
            ExerciseMatch::ExactMatch { exercise_id, .. } => assert_eq!(exercise_id, "romanian-deadlift"),
            other => panic!("expected alias exact match, got {other:?}"),
        }
        match classify_exercise_ref("Incline DB Bench", 2, &cat) {
            ExerciseMatch::NeedsMapping { suggestions, .. } => {
                assert_eq!(suggestions.first().map(|s| s.0.as_str()), Some("incline-db-press"));
            }
            ExerciseMatch::ExactMatch { exercise_id, .. } => assert_eq!(exercise_id, "incline-db-press"),
        }

        // Deterministic IDs + duplicate detection
        let parsed = parse_openset_history_json(SAMPLE_OPENSET_HISTORY_JSON, &cat, 1_798_500_000).unwrap();
        let batch1 = build_history_import_batch(&parsed, &cat, &HashMap::new(), "loc-home", &HashSet::new());
        let existing: HashSet<String> = batch1.sets.iter().map(|s| s.id.clone()).collect();
        let batch2 = build_history_import_batch(&parsed, &cat, &HashMap::new(), "loc-home", &existing);

        assert!(batch1.preview.new_sets_count > 0);
        assert_eq!(batch1.preview.duplicate_sets_skipped, 0);
        assert_eq!(batch2.preview.new_sets_count, 0);
        assert_eq!(batch2.preview.duplicate_sets_skipped, batch1.sets.len());
        assert_eq!(
            batch1.sets.iter().map(|s| &s.id).collect::<Vec<_>>(),
            batch2.sets.iter().map(|s| &s.id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn iso_utc_format_and_parse_round_trip() {
        let ts = parse_iso_or_epoch_str("2026-11-18T08:30:45Z").unwrap();
        assert_eq!(format_iso_utc(ts), "2026-11-18T08:30:45Z");
        assert!(parse_iso_or_epoch_str("2026-11-18").is_some());
        assert_eq!(parse_iso_or_epoch_str("1795000000"), Some(1_795_000_000));
    }
}
