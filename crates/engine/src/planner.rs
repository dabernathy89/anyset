use std::collections::{HashMap, HashSet};

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    ExerciseCategory, ExerciseSpec, ExecutionMode, LocationEquipment, MuscleGroup, SplitKind,
    WorkoutSet,
};
use serde::{Deserialize, Serialize};

use crate::prescription::{PrescribedExercise, WarmupRampSet, calculate_warmup_ramp, prescribe_exercise};
use crate::recovery::{RecoverySnapshot, best_exercise_e1rm_lb};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedBlock {
    pub execution_mode: ExecutionMode,
    pub group_label: Option<String>,
    pub exercises: Vec<PrescribedExercise>,
    pub sets: u8,
    pub rest_between_sets_sec: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedWorkout {
    pub recommended_split: SplitKind,
    pub chosen_split: SplitKind,
    pub target_duration_min: u16,
    pub estimated_duration_min: u16,
    pub warmup_ramp: Vec<WarmupRampSet>,
    pub blocks: Vec<PlannedBlock>,
    pub stretch_exercise_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapCandidate {
    pub exercise_id: String,
    pub name: String,
    pub prescribed: PrescribedExercise,
    pub avoids_cap: bool,
    pub primary_overlap: f32,
}

pub struct PlanRequest<'a> {
    pub location_equipment: &'a [LocationEquipment],
    pub history: &'a [WorkoutSet],
    pub recovery: &'a RecoverySnapshot,
    pub target_duration_min: u16,
    pub split_override: Option<SplitKind>,
    pub include_warmup: bool,
    pub include_stretch: bool,
    pub allow_supersets: bool,
}

pub fn exercise_available(ex: &ExerciseSpec, location_equipment: &[LocationEquipment]) -> bool {
    ex.required_equipment().iter().all(|req| {
        location_equipment
            .iter()
            .any(|le| le.available && le.equipment_id == *req)
    })
}

/// Recommends the split with the highest recovery-weighted muscle due score.
pub fn recommend_split(recovery: &RecoverySnapshot) -> SplitKind {
    let sum_due = |pred: fn(MuscleGroup) -> bool| -> f32 {
        recovery
            .muscles
            .values()
            .filter(|m| pred(m.muscle))
            .map(|m| m.due_score)
            .sum()
    };

    let lower = sum_due(MuscleGroup::is_lower);
    let push = sum_due(MuscleGroup::is_push);
    let pull = sum_due(MuscleGroup::is_pull);
    let upper = push + pull;

    // If systemic readiness is low, prefer an isolated upper/push/pull day over heavy lower
    let lower_adj = if recovery.systemic_readiness < 0.55 {
        lower * 0.65
    } else {
        lower
    };

    if lower_adj >= upper * 0.65 && lower_adj >= 10.0 {
        SplitKind::Lower
    } else if push > pull * 1.25 {
        SplitKind::Push
    } else if pull > push * 1.25 {
        SplitKind::Pull
    } else if upper >= 10.0 {
        SplitKind::Upper
    } else {
        SplitKind::FullBody
    }
}

fn muscle_matches_split(m: MuscleGroup, split: SplitKind) -> bool {
    match split {
        SplitKind::Lower => m.is_lower(),
        SplitKind::Upper => !m.is_lower(),
        SplitKind::FullBody => true,
        SplitKind::Push => m.is_push(),
        SplitKind::Pull => m.is_pull(),
        SplitKind::ArmsDelts => matches!(
            m,
            MuscleGroup::Biceps
                | MuscleGroup::Triceps
                | MuscleGroup::Forearms
                | MuscleGroup::FrontDelts
                | MuscleGroup::SideDelts
                | MuscleGroup::RearDelts
        ),
        SplitKind::ChestBack => matches!(
            m,
            MuscleGroup::Chest | MuscleGroup::Lats | MuscleGroup::UpperBack | MuscleGroup::Traps
        ),
        SplitKind::HyroxConditioning => true,
    }
}

fn estimate_block_min(sets: u8, exercise_count: usize, rest_sec: u16) -> f32 {
    let work_sec = 40.0 * (exercise_count as f32);
    (sets as f32) * (work_sec + rest_sec as f32) / 60.0 + 0.75
}

/// Synthesizes a ready-to-run workout matching location equipment, caps, time budget,
/// recovery state, and optional split override ("Recommend, Never Force").
pub fn plan_workout(catalog: &ExerciseCatalog, req: &PlanRequest<'_>) -> PlannedWorkout {
    let recommended_split = recommend_split(req.recovery);
    let chosen_split = req.split_override.unwrap_or(recommended_split);

    let warmup_min = if req.include_warmup { 6.0 } else { 0.0 };
    let stretch_min = if req.include_stretch { 5.0 } else { 0.0 };
    let work_budget = (req.target_duration_min as f32 - warmup_min - stretch_min).max(10.0);

    // Filter candidate exercises to current location + split
    let mut candidates: Vec<(&ExerciseSpec, f32)> = catalog
        .all()
        .filter(|ex| {
            let cat_ok = if chosen_split == SplitKind::HyroxConditioning {
                matches!(
                    ex.category,
                    ExerciseCategory::Cardio
                        | ExerciseCategory::Plyometrics
                        | ExerciseCategory::Strength
                )
            } else {
                ex.category == ExerciseCategory::Strength
            };
            cat_ok
                && exercise_available(ex, req.location_equipment)
                && ex
                    .primary_muscles()
                    .any(|m| muscle_matches_split(m, chosen_split))
        })
        .map(|ex| {
            let muscle_score: f32 = ex
                .muscles
                .iter()
                .filter(|c| muscle_matches_split(c.muscle, chosen_split))
                .map(|c| {
                    let st = req.recovery.muscles.get(&c.muscle);
                    let due = st.map(|s| s.due_score).unwrap_or(5.0);
                    let ready = st.map(|s| s.readiness).unwrap_or(0.8);
                    c.weight * (due + 2.0 * ready)
                })
                .sum();
            let compound_bonus = if ex.is_compound { 1.35 } else { 1.0 };
            let curated_bonus = if !ex.cap_escalation_chain.is_empty() { 1.15 } else { 1.0 };
            let hyrox_bonus = if chosen_split == SplitKind::HyroxConditioning
                && (matches!(
                    ex.category,
                    ExerciseCategory::Cardio | ExerciseCategory::Plyometrics
                ) || matches!(
                    ex.primary_equipment.as_str(),
                    "sled_turf" | "ski_erg" | "rower" | "wall_ball" | "sandbag" | "plyo_box" | "air_bike" | "treadmill"
                ))
            {
                2.2
            } else {
                1.0
            };
            (ex, muscle_score * compound_bonus * curated_bonus * hyrox_bonus)
        })
        .collect();

    candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

    // Scale exercise count and per-muscle cap cleanly with the selected time budget
    let max_exercises: usize = match req.target_duration_min {
        0..=24 => 3,
        25..=37 => 5,
        38..=52 => 7,
        53..=67 => 9,
        _ => 11,
    };
    let max_per_muscle: usize = match req.target_duration_min {
        0..=37 => 2,
        38..=59 => 3,
        _ => 4,
    };
    let base_sets_for = |ex: &ExerciseSpec| -> u8 {
        let s = adjusted_sets_for_fatigue(ex, req.recovery);
        if req.target_duration_min <= 24 {
            s.min(2)
        } else if req.target_duration_min <= 34 {
            s.min(3)
        } else {
            s
        }
    };

    // Two-pass greedy selection:
    // Pass 1 guarantees movement-pattern diversity first (never stalls on 2-3 pattern splits like Lower/Push).
    // Pass 2 fills remaining time budget with complementary variations & accessories.
    let mut chosen: Vec<&ExerciseSpec> = Vec::new();
    let mut chosen_ids: HashSet<&str> = HashSet::new();
    let mut used_patterns = HashSet::new();
    let mut muscle_hits: HashMap<MuscleGroup, usize> = HashMap::new();
    let mut used_min = 0.0f32;

    for pass in 0..2 {
        for (ex, _) in &candidates {
            if chosen.len() >= max_exercises {
                break;
            }
            if chosen_ids.contains(ex.id.as_str()) {
                continue;
            }
            if pass == 0 && used_patterns.contains(&ex.pattern) {
                continue;
            }
            let primary_overused = ex
                .primary_muscles()
                .any(|m| muscle_hits.get(&m).copied().unwrap_or(0) >= max_per_muscle);
            if primary_overused {
                continue;
            }

            let sets = base_sets_for(ex);
            let cost = estimate_block_min(sets, 1, ex.default_rest_sec);
            if used_min + cost <= work_budget + 2.0 || chosen.is_empty() {
                used_min += cost;
                used_patterns.insert(ex.pattern);
                chosen_ids.insert(ex.id.as_str());
                for m in ex.primary_muscles() {
                    *muscle_hits.entry(m).or_insert(0) += 1;
                }
                chosen.push(*ex);
            }
        }
    }

    // Build prescribed blocks (pairing an antagonist superset if enabled)
    let mut blocks: Vec<PlannedBlock> = Vec::new();
    let mut paired = vec![false; chosen.len()];
    let mut superset_idx = 0usize;

    for idx in 0..chosen.len() {
        if paired[idx] {
            continue;
        }
        let ex_a = chosen[idx];
        let presc_a = prescribe_for_history(catalog, ex_a, req.location_equipment, req.history);
        let sets_a = base_sets_for(ex_a);

        // Pair antagonist superset for slots after the primary opener when allowed
        let partner = if req.allow_supersets && idx > 0 {
            ex_a.pattern.antagonist().and_then(|ant| {
                ((idx + 1)..chosen.len()).find(|&j| !paired[j] && chosen[j].pattern == ant)
            })
        } else {
            None
        };

        if let Some(j) = partner {
            paired[idx] = true;
            paired[j] = true;
            let ex_b = chosen[j];
            let presc_b = prescribe_for_history(catalog, ex_b, req.location_equipment, req.history);
            let label = ((b'A' + (superset_idx as u8)) as char).to_string();
            superset_idx += 1;
            blocks.push(PlannedBlock {
                execution_mode: ExecutionMode::Superset,
                group_label: Some(label),
                exercises: vec![presc_a, presc_b],
                sets: sets_a.min(3),
                rest_between_sets_sec: 90,
            });
        } else {
            paired[idx] = true;
            let mode = if chosen_split == SplitKind::HyroxConditioning {
                if matches!(
                    ex_a.primary_equipment.as_str(),
                    "sled_turf" | "ski_erg" | "rower" | "treadmill" | "air_bike"
                ) || ex_a.category == ExerciseCategory::Cardio
                {
                    ExecutionMode::ForTime
                } else if ex_a.category == ExerciseCategory::Plyometrics
                    || matches!(
                        ex_a.primary_equipment.as_str(),
                        "wall_ball" | "sandbag" | "plyo_box"
                    )
                {
                    ExecutionMode::Interval
                } else {
                    ExecutionMode::ForTime
                }
            } else if presc_a.use_myo_reps {
                ExecutionMode::Cluster
            } else {
                ExecutionMode::Sequential
            };
            blocks.push(PlannedBlock {
                execution_mode: mode,
                group_label: None,
                exercises: vec![presc_a],
                sets: sets_a,
                rest_between_sets_sec: ex_a.default_rest_sec,
            });
        }
    }

    // Fine-tune block set counts so the planned workout actually hits the selected time budget:
    // - If under budget (e.g. 60m/75m or sparse gym), add sets up to 5 on compounds/blocks.
    // - If over budget (e.g. tight 20m), trim sets down to 2 starting from trailing accessories.
    let total_work_min = |blks: &[PlannedBlock]| -> f32 {
        blks.iter()
            .map(|b| estimate_block_min(b.sets, b.exercises.len(), b.rest_between_sets_sec))
            .sum()
    };

    if !blocks.is_empty() {
        let mut safety = 0usize;
        while total_work_min(&blocks) + 2.5 < work_budget && safety < 24 {
            safety += 1;
            let current_min = total_work_min(&blocks);
            let mut grew = false;
            for b in &mut blocks {
                if b.sets < 5 {
                    let delta = estimate_block_min(b.sets + 1, b.exercises.len(), b.rest_between_sets_sec)
                        - estimate_block_min(b.sets, b.exercises.len(), b.rest_between_sets_sec);
                    if current_min + delta <= work_budget + 2.0 {
                        b.sets += 1;
                        grew = true;
                        break;
                    }
                }
            }
            if !grew {
                break;
            }
        }

        let mut shrink_safety = 0usize;
        while total_work_min(&blocks) > work_budget + 2.0 && shrink_safety < 24 {
            shrink_safety += 1;
            let mut trimmed = false;
            for b in blocks.iter_mut().rev() {
                if b.sets > 2 {
                    b.sets -= 1;
                    trimmed = true;
                    break;
                }
            }
            if !trimmed {
                break;
            }
        }
    }

    // Warm-up ramp for first working exercise
    let warmup_ramp = if req.include_warmup {
        blocks
            .first()
            .and_then(|b| b.exercises.first())
            .and_then(|p| {
                let ex = catalog.get(&p.exercise_id)?;
                let le = req
                    .location_equipment
                    .iter()
                    .find(|e| e.available && e.equipment_id == ex.primary_equipment)?;
                Some(calculate_warmup_ramp(p.display_setting_lb, p.reps_min, &le.constraint))
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    // Post-workout stretches matched to muscles trained today
    let stretch_exercise_ids = if req.include_stretch {
        let trained: Vec<MuscleGroup> = chosen
            .iter()
            .flat_map(|e| e.primary_muscles())
            .collect();
        catalog
            .stretches_for_muscles(&trained)
            .into_iter()
            .filter(|s| exercise_available(s, req.location_equipment))
            .take(3)
            .map(|s| s.id.clone())
            .collect()
    } else {
        Vec::new()
    };

    let work_est = total_work_min(&blocks);
    let estimated_duration_min = (work_est + warmup_min + stretch_min).ceil() as u16;

    PlannedWorkout {
        recommended_split,
        chosen_split,
        target_duration_min: req.target_duration_min,
        estimated_duration_min,
        warmup_ramp,
        blocks,
        stretch_exercise_ids,
    }
}

fn adjusted_sets_for_fatigue(ex: &ExerciseSpec, recovery: &RecoverySnapshot) -> u8 {
    let min_ready = ex
        .primary_muscles()
        .filter_map(|m| recovery.muscles.get(&m).map(|s| s.readiness))
        .fold(1.0f32, f32::min);
    if min_ready < 0.45 {
        ex.default_sets.saturating_sub(1).max(2)
    } else {
        ex.default_sets
    }
}

fn prescribe_for_history(
    catalog: &ExerciseCatalog,
    ex: &ExerciseSpec,
    location_equipment: &[LocationEquipment],
    history: &[WorkoutSet],
) -> PrescribedExercise {
    // Fallback default e1RM when an exercise has no history yet
    let default_e1rm = if ex.is_compound { 135.0 } else { 55.0 };
    let e1rm = best_exercise_e1rm_lb(&ex.id, history).unwrap_or(default_e1rm);
    prescribe_exercise(catalog, ex, location_equipment, e1rm, 2.0)
}

/// Ranks biomechanically similar exercises available at the current location for 1-tap swapping.
pub fn rank_similar_swaps(
    catalog: &ExerciseCatalog,
    current: &ExerciseSpec,
    current_is_capped: bool,
    location_equipment: &[LocationEquipment],
    history: &[WorkoutSet],
    limit: usize,
) -> Vec<SwapCandidate> {
    let cur_primary: HashSet<MuscleGroup> = current.primary_muscles().collect();
    let mut out = Vec::new();

    for cand in catalog.by_pattern(current.pattern) {
        if cand.id == current.id || cand.category != current.category {
            continue;
        }
        if !exercise_available(cand, location_equipment) {
            continue;
        }
        let cand_primary: HashSet<MuscleGroup> = cand.primary_muscles().collect();
        let overlap = if cur_primary.is_empty() {
            0.0
        } else {
            (cur_primary.intersection(&cand_primary).count() as f32) / (cur_primary.len() as f32)
        };
        if overlap < 0.5 {
            continue;
        }
        let prescribed = prescribe_for_history(catalog, cand, location_equipment, history);
        let avoids_cap = current_is_capped && prescribed.cap_adaptation.is_none();
        out.push(SwapCandidate {
            exercise_id: cand.id.clone(),
            name: cand.name.clone(),
            prescribed,
            avoids_cap,
            primary_overlap: overlap,
        });
    }

    out.sort_by(|a, b| {
        let a_chain = current.cap_escalation_chain.contains(&a.exercise_id);
        let b_chain = current.cap_escalation_chain.contains(&b.exercise_id);
        b_chain
            .cmp(&a_chain)
            .then_with(|| b.avoids_cap.cmp(&a.avoids_cap))
            .then_with(|| b.primary_overlap.total_cmp(&a.primary_overlap))
            .then_with(|| a.name.cmp(&b.name))
    });
    out.truncate(limit);
    out
}
