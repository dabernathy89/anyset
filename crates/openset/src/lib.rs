//! Lossless OpenSet v1 JSON (https://openset.dev) import/export adapter
//! covering both progressive-overload strength blocks, cardio/conditioning sessions,
//! and multi-session workout history bundles.

pub mod history;

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    CustomWorkout, CustomWorkoutBlock, CustomWorkoutLocation, CustomWorkoutSlot, ExerciseBlock,
    ExecutionMode, SetKind, UNCONSTRAINED_LOCATION_ID, WorkoutSet, is_unconstrained_location,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub use history::{
    BuiltHistoryImportBatch, ExerciseMatch, HistoryImportPreview, ParsedOpenSetHistory,
    build_history_import_batch, classify_exercise_ref, parse_openset_history_json,
    resolve_exercise_mappings,
};

#[derive(Debug, Error)]
pub enum OpenSetError {
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported openset_version: {0}")]
    UnsupportedVersion(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnysetTemplateSlotMeta {
    pub exercise_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_weight_lb: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_reps_min: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_reps_max: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_rir: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnysetTemplateBlockMeta {
    pub sets: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_interval_sec: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo_cue: Option<String>,
    pub slots: Vec<AnysetTemplateSlotMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnysetTemplateExtension {
    pub version: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub include_warmup: bool,
    #[serde(default)]
    pub include_stretch: bool,
    pub blocks: Vec<AnysetTemplateBlockMeta>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_anyset_location_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_anyset_template: Option<AnysetTemplateExtension>,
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
        x_anyset_template: None,
    }
}

fn default_set_kind_for_mode(mode: ExecutionMode) -> SetKind {
    match mode {
        ExecutionMode::Cluster => SetKind::Cluster,
        ExecutionMode::Interval => SetKind::Interval,
        ExecutionMode::ForTime | ExecutionMode::Emom | ExecutionMode::Amrap | ExecutionMode::Circuit => {
            SetKind::Station
        }
        ExecutionMode::Warmup => SetKind::Warmup,
        _ => SetKind::Working,
    }
}

/// Exports a reusable `CustomWorkout` template to portable OpenSet v1 JSON.
/// Standard OpenSet `blocks`/`sets` allow any external OpenSet consumer to read the routine,
/// while the versioned `x_anyset_template` extension preserves Auto vs explicit targets, rep
/// ranges, work intervals, tempo cues, notes, and warm-up/stretch flags losslessly.
pub fn export_custom_workout(template: &CustomWorkout) -> OpenSetWorkoutDoc {
    let mut os_blocks = Vec::with_capacity(template.blocks.len());
    let mut ext_blocks = Vec::with_capacity(template.blocks.len());

    for (b_idx, blk) in template.blocks.iter().enumerate() {
        let rounds = blk.sets.max(1);
        let set_kind = default_set_kind_for_mode(blk.execution_mode);
        let mut sets = Vec::new();
        for round in 0..rounds {
            for (s_idx, slot) in blk.slots.iter().enumerate() {
                let mut dims = Vec::new();
                if slot.target_weight_lb.is_some() {
                    dims.push("load".into());
                }
                let reps = slot.target_reps_max.or(slot.target_reps_min);
                if reps.is_some() {
                    dims.push("reps".into());
                }
                if slot.target_rir.is_some() {
                    dims.push("rir".into());
                }
                sets.push(OpenSetEntry {
                    id: format!("{}-r{}-s{}", blk.id, round + 1, s_idx + 1),
                    exercise_id: slot.exercise_id.clone(),
                    set_kind,
                    dimensions: dims,
                    load_lb: slot.target_weight_lb,
                    reps,
                    rir: slot.target_rir,
                    rpe: None,
                    distance_m: None,
                    duration_sec: blk.work_interval_sec.map(f32::from),
                    pace_sec_per_km: None,
                    watts: None,
                    calories: None,
                    completed_at: None,
                });
            }
        }

        os_blocks.push(OpenSetBlock {
            id: if blk.id.is_empty() {
                format!("blk-{}", b_idx + 1)
            } else {
                blk.id.clone()
            },
            execution_mode: execution_mode_to_openset(blk.execution_mode).to_string(),
            group_label: blk.group_label.clone(),
            rest_sec: blk.rest_between_sets_sec,
            intra_set_rest_sec: blk.intra_set_rest_sec,
            time_cap_sec: blk.block_time_cap_sec,
            sets,
        });

        ext_blocks.push(AnysetTemplateBlockMeta {
            sets: rounds,
            work_interval_sec: blk.work_interval_sec,
            tempo_cue: blk.tempo_cue.clone(),
            slots: blk
                .slots
                .iter()
                .map(|sl| AnysetTemplateSlotMeta {
                    exercise_id: sl.exercise_id.clone(),
                    target_weight_lb: sl.target_weight_lb,
                    target_reps_min: sl.target_reps_min,
                    target_reps_max: sl.target_reps_max,
                    target_rir: sl.target_rir,
                })
                .collect(),
        });
    }

    // Export portable location intent only: local gym IDs are intentionally omitted so shared
    // templates never silently bind to another user's seeded `loc-home`.
    let x_anyset_location_id = match template.location {
        CustomWorkoutLocation::NoLocation => Some(UNCONSTRAINED_LOCATION_ID.to_string()),
        _ => None,
    };

    OpenSetWorkoutDoc {
        openset_version: "1.0".into(),
        doc_type: "workout".into(),
        id: template.id.clone(),
        name: template.name.clone(),
        started_at: None,
        ended_at: None,
        blocks: os_blocks,
        x_anyset_location_id,
        x_anyset_template: Some(AnysetTemplateExtension {
            version: 1,
            notes: template.notes.clone(),
            include_warmup: template.include_warmup,
            include_stretch: template.include_stretch,
            blocks: ext_blocks,
        }),
    }
}

fn resolve_imported_exercise_id(raw_ref: &str, catalog: &ExerciseCatalog) -> String {
    if catalog.get(raw_ref).is_some() {
        return raw_ref.to_string();
    }
    match classify_exercise_ref(raw_ref, 1, catalog) {
        ExerciseMatch::ExactMatch { exercise_id, .. } => exercise_id,
        ExerciseMatch::NeedsMapping { .. } => raw_ref.to_string(),
    }
}

/// Imports any OpenSet v1 JSON workout (either Anyset's lossless `x_anyset_template` export or an
/// external OpenSet v1 file) into a brand-new `CustomWorkout` template.
/// Always generates a fresh template ID, defaults location to `ActiveLocation` (unless explicitly
/// `"none"` → `NoLocation`), excludes warm-up and myo-mini sets, counts rounds per exercise slot,
/// and resolves external exercise names via `classify_exercise_ref`.
pub fn import_custom_workout_json(
    raw: &str,
    catalog: &ExerciseCatalog,
    now: i64,
) -> Result<CustomWorkout, OpenSetError> {
    let doc: OpenSetWorkoutDoc = serde_json::from_str(raw)?;
    if !doc.openset_version.starts_with("1.") {
        return Err(OpenSetError::UnsupportedVersion(doc.openset_version));
    }

    let location = match doc.x_anyset_location_id.as_deref() {
        Some(loc) if is_unconstrained_location(loc) => CustomWorkoutLocation::NoLocation,
        _ => CustomWorkoutLocation::ActiveLocation,
    };

    let ext = doc
        .x_anyset_template
        .as_ref()
        .filter(|e| e.blocks.len() == doc.blocks.len());

    let mut cw_blocks = Vec::with_capacity(doc.blocks.len());
    for (idx, b) in doc.blocks.into_iter().enumerate() {
        let mode = openset_to_execution_mode(&b.execution_mode);
        let blk_id = format!("cwb-{}", Uuid::now_v7());

        if let Some(ext_blk) = ext.and_then(|e| e.blocks.get(idx)) {
            let mut slots: Vec<CustomWorkoutSlot> = ext_blk
                .slots
                .iter()
                .map(|sl| CustomWorkoutSlot {
                    exercise_id: resolve_imported_exercise_id(&sl.exercise_id, catalog),
                    target_weight_lb: sl.target_weight_lb,
                    target_reps_min: sl.target_reps_min,
                    target_reps_max: sl.target_reps_max,
                    target_rir: sl.target_rir,
                })
                .collect();
            if mode != ExecutionMode::Superset && slots.len() > 1 {
                slots.truncate(1);
            }
            if slots.is_empty() {
                continue;
            }
            cw_blocks.push(CustomWorkoutBlock {
                id: blk_id,
                execution_mode: mode,
                group_label: b.group_label,
                slots,
                sets: ext_blk.sets.max(1),
                rest_between_sets_sec: b.rest_sec,
                block_time_cap_sec: b.time_cap_sec,
                work_interval_sec: ext_blk.work_interval_sec,
                intra_set_rest_sec: b.intra_set_rest_sec,
                tempo_cue: ext_blk.tempo_cue.clone(),
            });
            continue;
        }

        // External OpenSet v1 JSON: exclude warm-ups & myo-mini bursts, reconstruct slots in order.
        let counting_sets: Vec<OpenSetEntry> = b
            .sets
            .into_iter()
            .filter(|s| s.set_kind.counts_as_set() && !s.exercise_id.trim().is_empty())
            .collect();
        if counting_sets.is_empty() {
            continue;
        }

        let mut slot_order: Vec<String> = Vec::new();
        let mut per_ex_counts: std::collections::HashMap<String, u16> =
            std::collections::HashMap::new();
        let mut per_ex_first: std::collections::HashMap<String, &OpenSetEntry> =
            std::collections::HashMap::new();

        for s in &counting_sets {
            let resolved = resolve_imported_exercise_id(&s.exercise_id, catalog);
            if !slot_order.contains(&resolved) {
                slot_order.push(resolved.clone());
                per_ex_first.insert(resolved.clone(), s);
            }
            *per_ex_counts.entry(resolved).or_insert(0) += 1;
        }

        if mode != ExecutionMode::Superset && slot_order.len() > 1 {
            slot_order.truncate(1);
        }

        let rounds = if mode == ExecutionMode::Emom {
            b.time_cap_sec
                .map(|c| (c / 60).clamp(1, 60) as u8)
                .unwrap_or_else(|| {
                    slot_order
                        .iter()
                        .filter_map(|id| per_ex_counts.get(id).copied())
                        .max()
                        .unwrap_or(1)
                        .clamp(1, 60) as u8
                })
        } else {
            slot_order
                .iter()
                .filter_map(|id| per_ex_counts.get(id).copied())
                .max()
                .unwrap_or(1)
                .clamp(1, 20) as u8
        };

        let work_interval_sec = if mode == ExecutionMode::Interval {
            counting_sets
                .first()
                .and_then(|s| s.duration_sec)
                .map(|d| d.round().clamp(10.0, 600.0) as u16)
                .or(Some(60))
        } else {
            None
        };

        let slots = slot_order
            .into_iter()
            .map(|ex_id| {
                let first = per_ex_first.get(&ex_id).copied();
                CustomWorkoutSlot {
                    exercise_id: ex_id,
                    target_weight_lb: first.and_then(|s| s.load_lb).filter(|w| *w > 0.0),
                    target_reps_min: first.and_then(|s| s.reps).filter(|r| *r > 0),
                    target_reps_max: first.and_then(|s| s.reps).filter(|r| *r > 0),
                    target_rir: first.and_then(|s| s.rir),
                }
            })
            .collect();

        cw_blocks.push(CustomWorkoutBlock {
            id: blk_id,
            execution_mode: mode,
            group_label: b.group_label,
            slots,
            sets: rounds,
            rest_between_sets_sec: b.rest_sec,
            block_time_cap_sec: b.time_cap_sec,
            work_interval_sec,
            intra_set_rest_sec: b.intra_set_rest_sec,
            tempo_cue: None,
        });
    }

    let name = if doc.name.trim().is_empty() {
        "Imported Custom Workout".to_string()
    } else {
        doc.name.trim().to_string()
    };

    Ok(CustomWorkout {
        id: format!("cw-{}", Uuid::now_v7()),
        name,
        notes: ext.and_then(|e| e.notes.clone()),
        location,
        include_warmup: ext.is_some_and(|e| e.include_warmup),
        include_stretch: ext.is_some_and(|e| e.include_stretch),
        blocks: cw_blocks,
        created_at: now,
        updated_at: now,
        last_used_at: None,
    })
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

    #[test]
    fn custom_workout_openset_round_trip_is_lossless_and_portable() {
        let cat = ExerciseCatalog::from_specs(Vec::new());
        let original = CustomWorkout {
            id: "cw-orig-1".into(),
            name: "Hybrid Garage Upper".into(),
            notes: Some("Keep transitions crisp".into()),
            location: CustomWorkoutLocation::FixedLocation {
                location_id: "loc-home".into(),
            },
            include_warmup: true,
            include_stretch: true,
            blocks: vec![
                CustomWorkoutBlock {
                    id: "b1".into(),
                    execution_mode: ExecutionMode::Superset,
                    group_label: Some("A".into()),
                    slots: vec![
                        CustomWorkoutSlot {
                            exercise_id: "db-bench-press".into(),
                            target_weight_lb: Some(110.0),
                            target_reps_min: Some(8),
                            target_reps_max: Some(12),
                            target_rir: Some(2.0),
                        },
                        CustomWorkoutSlot {
                            exercise_id: "one-arm-dumbbell-row".into(),
                            target_weight_lb: None, // Auto!
                            target_reps_min: None,
                            target_reps_max: None,
                            target_rir: None,
                        },
                    ],
                    sets: 3,
                    rest_between_sets_sec: 90,
                    block_time_cap_sec: None,
                    work_interval_sec: None,
                    intra_set_rest_sec: None,
                    tempo_cue: Some("3-1-1-0".into()),
                },
                CustomWorkoutBlock {
                    id: "b2".into(),
                    execution_mode: ExecutionMode::Interval,
                    group_label: None,
                    slots: vec![CustomWorkoutSlot {
                        exercise_id: "ski-erg".into(),
                        target_weight_lb: None,
                        target_reps_min: None,
                        target_reps_max: None,
                        target_rir: None,
                    }],
                    sets: 6,
                    rest_between_sets_sec: 30,
                    block_time_cap_sec: None,
                    work_interval_sec: Some(45),
                    intra_set_rest_sec: None,
                    tempo_cue: None,
                },
            ],
            created_at: 1000,
            updated_at: 1000,
            last_used_at: Some(1500),
        };

        let doc = export_custom_workout(&original);
        assert_eq!(doc.x_anyset_location_id, None, "local gym id must not leak into export");
        assert_eq!(doc.blocks[0].sets.len(), 6, "3 rounds x 2 superset slots");
        assert!(doc.x_anyset_template.is_some());

        let json = serde_json::to_string_pretty(&doc).unwrap();
        let imported = import_custom_workout_json(&json, &cat, 2000).unwrap();
        assert_ne!(imported.id, original.id, "imports must get a fresh template ID");
        assert_eq!(imported.name, "Hybrid Garage Upper");
        assert_eq!(imported.notes.as_deref(), Some("Keep transitions crisp"));
        assert_eq!(imported.location, CustomWorkoutLocation::ActiveLocation);
        assert!(imported.include_warmup);
        assert!(imported.include_stretch);
        assert_eq!(imported.blocks.len(), 2);
        assert_eq!(imported.blocks[0].slots.len(), 2);
        assert_eq!(imported.blocks[0].slots[0].target_weight_lb, Some(110.0));
        assert_eq!(imported.blocks[0].slots[0].target_reps_min, Some(8));
        assert_eq!(imported.blocks[0].slots[0].target_reps_max, Some(12));
        assert_eq!(imported.blocks[0].slots[1].target_weight_lb, None, "Auto target preserved");
        assert_eq!(imported.blocks[0].tempo_cue.as_deref(), Some("3-1-1-0"));
        assert_eq!(imported.blocks[1].work_interval_sec, Some(45));

        // External OpenSet JSON without x_anyset_template excludes warmups & counts rounds per slot
        let external = r#"{
          "openset_version": "1.0",
          "type": "workout",
          "id": "ext-1",
          "name": "External Superset",
          "x_anyset_location_id": "loc-home",
          "blocks": [{
            "id": "blk-1",
            "execution_mode": "SUPERSET",
            "group_label": "A",
            "rest_sec": 90,
            "sets": [
              { "id": "w1", "exercise_id": "db-bench-press", "set_kind": "warmup", "dimensions": ["load","reps"], "load_lb": 50, "reps": 8 },
              { "id": "s1", "exercise_id": "db-bench-press", "set_kind": "working", "dimensions": ["load","reps"], "load_lb": 110, "reps": 10 },
              { "id": "s2", "exercise_id": "pull-up", "set_kind": "working", "dimensions": ["reps"], "reps": 8 },
              { "id": "s3", "exercise_id": "db-bench-press", "set_kind": "working", "dimensions": ["load","reps"], "load_lb": 110, "reps": 10 },
              { "id": "s4", "exercise_id": "pull-up", "set_kind": "working", "dimensions": ["reps"], "reps": 8 }
            ]
          }]
        }"#;
        let ext_imp = import_custom_workout_json(external, &cat, 3000).unwrap();
        assert_eq!(ext_imp.location, CustomWorkoutLocation::ActiveLocation, "foreign location_id defaults to Current Gym");
        assert_eq!(ext_imp.blocks.len(), 1);
        assert_eq!(ext_imp.blocks[0].slots.len(), 2);
        assert_eq!(ext_imp.blocks[0].sets, 2, "2 rounds per exercise, excluding warmup");
    }
}
