//! Lossless OpenSet v1 JSON (https://openset.dev) import/export adapter
//! covering both progressive-overload strength blocks, cardio/conditioning sessions,
//! and multi-session workout history bundles.

pub mod history;

use anyset_domain::{ExerciseBlock, ExecutionMode, SetKind, WorkoutSet};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use history::{
    BuiltHistoryImportBatch, ExerciseMatch, HistoryImportPreview, OPENSET_HISTORY_AI_PROMPT,
    ParsedOpenSetHistory, SAMPLE_OPENSET_HISTORY_JSON, build_history_import_batch,
    classify_exercise_ref, parse_openset_history_json, resolve_exercise_mappings,
};

#[derive(Debug, Error)]
pub enum OpenSetError {
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported openset_version: {0}")]
    UnsupportedVersion(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenSetWorkoutDoc {
    pub openset_version: String,
    #[serde(rename = "type")]
    pub doc_type: String,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    pub blocks: Vec<OpenSetBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x_anyset_location_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenSetBlock {
    pub id: String,
    pub execution_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_label: Option<String>,
    pub rest_sec: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intra_set_rest_sec: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_cap_sec: Option<u32>,
    pub sets: Vec<OpenSetEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenSetEntry {
    pub id: String,
    pub exercise_id: String,
    pub set_kind: SetKind,
    pub dimensions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_lb: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reps: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rir: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rpe: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_sec: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace_sec_per_km: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watts: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calories: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
}

pub fn execution_mode_to_openset(mode: ExecutionMode) -> &'static str {
    match mode {
        ExecutionMode::Sequential => "SEQUENTIAL",
        ExecutionMode::Superset => "SUPERSET",
        ExecutionMode::Cluster => "CLUSTER",
        ExecutionMode::Circuit => "CIRCUIT",
        ExecutionMode::Interval => "INTERVAL",
        ExecutionMode::Emom => "EMOM",
        ExecutionMode::Amrap => "AMRAP",
        ExecutionMode::ForTime => "FOR_TIME",
        ExecutionMode::Warmup => "WARMUP",
        ExecutionMode::Stretch => "STRETCH",
    }
}

pub fn openset_to_execution_mode(raw: &str) -> ExecutionMode {
    match raw.to_ascii_uppercase().as_str() {
        "SUPERSET" => ExecutionMode::Superset,
        "CLUSTER" => ExecutionMode::Cluster,
        "CIRCUIT" => ExecutionMode::Circuit,
        "INTERVAL" => ExecutionMode::Interval,
        "EMOM" => ExecutionMode::Emom,
        "AMRAP" => ExecutionMode::Amrap,
        "FOR_TIME" => ExecutionMode::ForTime,
        "WARMUP" => ExecutionMode::Warmup,
        "STRETCH" => ExecutionMode::Stretch,
        _ => ExecutionMode::Sequential,
    }
}

pub fn export_workout(
    session_id: &str,
    name: &str,
    location_id: Option<&str>,
    blocks: &[ExerciseBlock],
    sets: &[WorkoutSet],
) -> OpenSetWorkoutDoc {
    let os_blocks = blocks
        .iter()
        .map(|b| {
            let block_sets: Vec<OpenSetEntry> = sets
                .iter()
                .filter(|s| s.block_id == b.id)
                .map(|s| {
                    let mut dims = Vec::new();
                    let load = s.actual_weight_lb.or(s.target_weight_lb);
                    let reps = s.actual_reps.or(s.target_reps_max);
                    let rir = s.actual_rir.or(s.target_rir);
                    let dist = s.actual_distance_m.or(s.target_distance_m);
                    let dur = s.actual_duration_sec.or(s.target_duration_sec);
                    let pace = s.actual_pace_sec_per_km.or(s.target_pace_sec_per_km);
                    if load.is_some() { dims.push("load".into()); }
                    if reps.is_some() { dims.push("reps".into()); }
                    if rir.is_some() { dims.push("rir".into()); }
                    if s.actual_rpe.is_some() { dims.push("rpe".into()); }
                    if dist.is_some() { dims.push("distance".into()); }
                    if dur.is_some() { dims.push("duration".into()); }
                    if pace.is_some() { dims.push("pace".into()); }
                    if s.actual_watts.is_some() { dims.push("watts".into()); }
                    if s.actual_calories.is_some() { dims.push("calories".into()); }

                    OpenSetEntry {
                        id: s.id.clone(),
                        exercise_id: s.exercise_id.clone(),
                        set_kind: s.set_kind,
                        dimensions: dims,
                        load_lb: load,
                        reps,
                        rir,
                        rpe: s.actual_rpe,
                        distance_m: dist,
                        duration_sec: dur,
                        pace_sec_per_km: pace,
                        watts: s.actual_watts,
                        calories: s.actual_calories,
                        completed_at: s.completed_at.map(history::format_iso_utc),
                    }
                })
                .collect();

            OpenSetBlock {
                id: b.id.clone(),
                execution_mode: execution_mode_to_openset(b.execution_mode).to_string(),
                group_label: b.group_label.clone(),
                rest_sec: b.rest_between_sets_sec,
                intra_set_rest_sec: b.intra_set_rest_sec,
                time_cap_sec: b.block_time_cap_sec,
                sets: block_sets,
            }
        })
        .collect();

    let started_at = sets
        .iter()
        .filter_map(|s| s.completed_at)
        .min()
        .map(history::format_iso_utc);
    let ended_at = sets
        .iter()
        .filter_map(|s| s.completed_at)
        .max()
        .map(history::format_iso_utc);

    OpenSetWorkoutDoc {
        openset_version: "1.0".into(),
        doc_type: "workout".into(),
        id: session_id.into(),
        name: name.into(),
        started_at,
        ended_at,
        blocks: os_blocks,
        x_anyset_location_id: location_id.map(str::to_string),
    }
}

pub fn import_workout_json(raw: &str) -> Result<(Vec<ExerciseBlock>, Vec<WorkoutSet>), OpenSetError> {
    let doc: OpenSetWorkoutDoc = serde_json::from_str(raw)?;
    if !doc.openset_version.starts_with("1.") {
        return Err(OpenSetError::UnsupportedVersion(doc.openset_version));
    }
    let mut blocks = Vec::new();
    let mut sets = Vec::new();

    for (order, b) in doc.blocks.into_iter().enumerate() {
        let planned_ex = b
            .sets
            .first()
            .map(|s| s.exercise_id.clone())
            .unwrap_or_default();
        blocks.push(ExerciseBlock {
            id: b.id.clone(),
            session_id: doc.id.clone(),
            block_order: order as u16,
            execution_mode: openset_to_execution_mode(&b.execution_mode),
            group_label: b.group_label,
            group_slot: None,
            transition_sec: None,
            planned_exercise_id: planned_ex,
            cap_adaptation: None,
            tempo_cue: None,
            burst_target_count: None,
            block_time_cap_sec: b.time_cap_sec,
            rest_between_sets_sec: b.rest_sec,
            intra_set_rest_sec: b.intra_set_rest_sec,
        });

        for (idx, s) in b.sets.into_iter().enumerate() {
            sets.push(WorkoutSet {
                id: s.id,
                block_id: b.id.clone(),
                exercise_id: s.exercise_id,
                set_index: idx as u16,
                set_kind: s.set_kind,
                target_weight_lb: s.load_lb,
                target_reps_min: s.reps,
                target_reps_max: s.reps,
                target_rir: s.rir,
                actual_weight_lb: s.load_lb,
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
                completed_at: s
                    .completed_at
                    .as_deref()
                    .and_then(history::parse_iso_or_epoch_str),
            });
        }
    }

    Ok((blocks, sets))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_hybrid_strength_and_conditioning_for_time_session() {
        let blocks = vec![
            ExerciseBlock {
                id: "blk-strength".into(),
                session_id: "sess-1".into(),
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
            },
            ExerciseBlock {
                id: "blk-cond".into(),
                session_id: "sess-1".into(),
                block_order: 1,
                execution_mode: ExecutionMode::ForTime,
                group_label: Some("COND".into()),
                group_slot: None,
                transition_sec: None,
                planned_exercise_id: "sled-push".into(),
                cap_adaptation: None,
                tempo_cue: None,
                burst_target_count: None,
                block_time_cap_sec: Some(1200),
                rest_between_sets_sec: 60,
                intra_set_rest_sec: None,
            },
        ];

        let sets = vec![
            WorkoutSet {
                id: "s1".into(),
                block_id: "blk-strength".into(),
                exercise_id: "db-bench-press".into(),
                set_index: 0,
                set_kind: SetKind::Working,
                target_weight_lb: Some(110.0),
                target_reps_min: Some(15),
                target_reps_max: Some(17),
                target_rir: Some(2.0),
                actual_weight_lb: Some(110.0),
                actual_reps: Some(16),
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
                completed_at: Some(1000),
            },
            WorkoutSet {
                id: "s2".into(),
                block_id: "blk-cond".into(),
                exercise_id: "sled-push".into(),
                set_index: 0,
                set_kind: SetKind::Station,
                target_weight_lb: Some(335.0),
                target_reps_min: None,
                target_reps_max: None,
                target_rir: None,
                actual_weight_lb: Some(335.0),
                actual_reps: None,
                actual_rir: None,
                target_distance_m: Some(50.0),
                target_duration_sec: Some(95.0),
                target_pace_sec_per_km: None,
                actual_distance_m: Some(50.0),
                actual_duration_sec: Some(92.0),
                actual_pace_sec_per_km: None,
                actual_watts: None,
                actual_calories: None,
                actual_rpe: Some(8.5),
                actual_rest_sec: None,
                completed_at: Some(1300),
            },
        ];

        let doc = export_workout("sess-1", "Upper + Sled Conditioning", Some("loc-home"), &blocks, &sets);
        assert_eq!(doc.blocks[1].execution_mode, "FOR_TIME");
        assert!(doc.blocks[1].sets[0].dimensions.contains(&"distance".to_string()));
        assert!(doc.blocks[1].sets[0].dimensions.contains(&"duration".to_string()));

        let json = serde_json::to_string_pretty(&doc).unwrap();
        let (re_blocks, re_sets) = import_workout_json(&json).unwrap();
        assert_eq!(re_blocks.len(), 2);
        assert_eq!(re_blocks[1].execution_mode, ExecutionMode::ForTime);
        assert_eq!(re_sets.len(), 2);
        assert_eq!(re_sets[1].actual_distance_m, Some(50.0));
        assert_eq!(re_sets[1].actual_weight_lb, Some(335.0));
    }

    #[test]
    fn round_trips_emom_amrap_caps_and_erg_watts_calories() {
        let blocks = vec![
            ExerciseBlock {
                id: "blk-emom".into(),
                session_id: "sess-cond".into(),
                block_order: 0,
                execution_mode: ExecutionMode::Emom,
                group_label: Some("EMOM".into()),
                group_slot: None,
                transition_sec: None,
                planned_exercise_id: "burpees".into(),
                cap_adaptation: None,
                tempo_cue: None,
                burst_target_count: None,
                block_time_cap_sec: Some(180),
                rest_between_sets_sec: 0,
                intra_set_rest_sec: None,
            },
            ExerciseBlock {
                id: "blk-amrap".into(),
                session_id: "sess-cond".into(),
                block_order: 1,
                execution_mode: ExecutionMode::Amrap,
                group_label: Some("AMRAP".into()),
                group_slot: None,
                transition_sec: None,
                planned_exercise_id: "rowing-machine".into(),
                cap_adaptation: None,
                tempo_cue: None,
                burst_target_count: None,
                block_time_cap_sec: Some(600),
                rest_between_sets_sec: 0,
                intra_set_rest_sec: None,
            },
        ];

        let sets = vec![
            WorkoutSet {
                id: "s-emom-1".into(),
                block_id: "blk-emom".into(),
                exercise_id: "burpees".into(),
                set_index: 0,
                set_kind: SetKind::Station,
                target_weight_lb: None,
                target_reps_min: None,
                target_reps_max: None,
                target_rir: None,
                actual_weight_lb: None,
                actual_reps: None,
                actual_rir: None,
                target_distance_m: None,
                target_duration_sec: Some(45.0),
                target_pace_sec_per_km: None,
                actual_distance_m: None,
                actual_duration_sec: Some(42.0),
                actual_pace_sec_per_km: None,
                actual_watts: None,
                actual_calories: None,
                actual_rpe: Some(8.0),
                actual_rest_sec: None,
                completed_at: Some(2000),
            },
            WorkoutSet {
                id: "s-erg-1".into(),
                block_id: "blk-amrap".into(),
                exercise_id: "rowing-machine".into(),
                set_index: 0,
                set_kind: SetKind::Station,
                target_weight_lb: None,
                target_reps_min: None,
                target_reps_max: None,
                target_rir: None,
                actual_weight_lb: None,
                actual_reps: None,
                actual_rir: None,
                target_distance_m: Some(1000.0),
                target_duration_sec: Some(240.0),
                target_pace_sec_per_km: None,
                actual_distance_m: Some(1000.0),
                actual_duration_sec: Some(235.0),
                actual_pace_sec_per_km: Some(235.0),
                actual_watts: Some(215.0),
                actual_calories: Some(58.0),
                actual_rpe: Some(8.5),
                actual_rest_sec: None,
                completed_at: Some(2400),
            },
        ];

        let doc = export_workout("sess-cond", "EMOM + Erg AMRAP", Some("loc-gym"), &blocks, &sets);
        assert_eq!(doc.blocks[0].execution_mode, "EMOM");
        assert_eq!(doc.blocks[0].time_cap_sec, Some(180));
        assert_eq!(doc.blocks[1].execution_mode, "AMRAP");
        assert_eq!(doc.blocks[1].time_cap_sec, Some(600));
        assert!(doc.blocks[1].sets[0].dimensions.contains(&"watts".to_string()));
        assert!(doc.blocks[1].sets[0].dimensions.contains(&"calories".to_string()));
        assert_eq!(doc.blocks[1].sets[0].watts, Some(215.0));
        assert_eq!(doc.blocks[1].sets[0].calories, Some(58.0));

        let json = serde_json::to_string_pretty(&doc).unwrap();
        let (re_blocks, re_sets) = import_workout_json(&json).unwrap();
        assert_eq!(re_blocks[0].execution_mode, ExecutionMode::Emom);
        assert_eq!(re_blocks[0].block_time_cap_sec, Some(180));
        assert_eq!(re_blocks[1].execution_mode, ExecutionMode::Amrap);
        assert_eq!(re_blocks[1].block_time_cap_sec, Some(600));
        assert_eq!(re_sets[1].actual_distance_m, Some(1000.0));
        assert_eq!(re_sets[1].actual_watts, Some(215.0));
        assert_eq!(re_sets[1].actual_calories, Some(58.0));
    }
}
