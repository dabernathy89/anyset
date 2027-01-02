//! Pure-Rust materializer and conversion helpers for user-authored `CustomWorkout` templates.

use std::collections::HashMap;

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    CapAdaptation, CapStrategy, CustomWorkout, CustomWorkoutBlock, CustomWorkoutLocation,
    CustomWorkoutSlot, ExerciseBlock, ExerciseCategory, ExerciseSpec, ExecutionMode,
    LocationEquipment, MuscleGroup, PreSetWarmupMode, SplitKind, WorkoutSession, WorkoutSet,
    is_unconstrained_location,
};

use crate::planner::{
    BlockRole, PlannedBlock, PlannedWorkout, assign_pre_set_warmups, estimate_block_min,
    exercise_available, prescribe_for_history, select_warmup_mobility_drills,
};
use crate::prescription::{
    LoadBasis, PrescribedExercise, automatic_tempo_for_exercise, calculate_warmup_ramp, display_to_total_load,
    prescribe_unconstrained_exercise, total_to_display_setting, total_to_display_setting_opt,
    unconstrained_warmup_constraint,
};
use crate::recovery::{
    detect_reacclimation, estimate_e1rm_epley, projected_reps_at_load, working_exercise_e1rm,
};
use crate::starting_load::{guessed_start, starting_e1rm_lb, starts_unloaded, unloaded_start};

pub struct CustomPlanRequest<'a> {
    pub workout: &'a CustomWorkout,
    /// `None` when running in `NoLocation` (unconstrained) mode; `Some(eq)` when bound to a gym.
    pub location_equipment: Option<&'a [LocationEquipment]>,
    pub history: &'a [WorkoutSet],
    pub recommended_split: SplitKind,
    pub default_target_rir: f32,
    pub include_pre_set_warmups: bool,
    pub pre_set_warmup_mode: PreSetWarmupMode,
    pub show_high_rep_tempo_cues: bool,
    pub bypass_reacclimation: bool,
    /// Rounding step (in lb) for unconstrained history prescriptions (`5.0` for lb, `5.51` / `5.0` for kg).
    pub unconstrained_step_lb: f32,
    pub now_epoch_sec: i64,
}

/// Prescribes an exercise from logged history in unconstrained mode (no gym caps).
pub fn prescribe_unconstrained_for_history(
    catalog: &ExerciseCatalog,
    ex: &ExerciseSpec,
    history: &[WorkoutSet],
    target_rir: f32,
    now_epoch_sec: i64,
    bypass_reacclimation: bool,
    step_lb: f32,
) -> PrescribedExercise {
    let target_rir = target_rir.clamp(0.0, 4.0);
    let Some(est) =
        working_exercise_e1rm(&ex.id, history, now_epoch_sec, ex.default_rep_max, target_rir)
    else {
        if starts_unloaded(ex) {
            return unloaded_start(
                prescribe_unconstrained_exercise(ex, 0.0, target_rir, step_lb),
                ex,
                history,
            );
        }
        let guess = starting_e1rm_lb(catalog, ex, history, now_epoch_sec);
        let prescribed = prescribe_unconstrained_exercise(ex, guess, target_rir, step_lb);
        return guessed_start(prescribed, ex, None);
    };

    let (working_e1rm_lb, reacclimation_pct) = if bypass_reacclimation {
        (est.recent_best_e1rm_lb, None)
    } else {
        (est.working_e1rm_lb, est.reacclimation_pct())
    };
    PrescribedExercise {
        working_e1rm_lb: Some(working_e1rm_lb),
        all_time_pr_lb: Some(est.all_time_pr_lb),
        reacclimation_pct,
        progression_cue: est.progression_cue,
        ..prescribe_unconstrained_exercise(ex, working_e1rm_lb, target_rir, step_lb)
    }
}

/// Duration of one block. Conditioning the user picked is a full effort, not a short finisher.
fn estimate_custom_block_min(block: &PlannedBlock) -> f32 {
    if block.execution_mode == ExecutionMode::ForTime {
        estimate_block_min(&PlannedBlock { role: BlockRole::Main, ..block.clone() })
    } else {
        estimate_block_min(block)
    }
}

fn missing_exercise_placeholder(slot: &CustomWorkoutSlot, default_rir: f32) -> PrescribedExercise {
    let reps_min = slot.target_reps_min.unwrap_or(8);
    let reps_max = slot.target_reps_max.unwrap_or(reps_min.max(12));
    let weight = slot.target_weight_lb.unwrap_or(0.0);
    PrescribedExercise {
        exercise_id: slot.exercise_id.clone(),
        display_setting_lb: weight,
        total_load_lb: weight,
        reps_min,
        reps_max,
        target_rir: slot.target_rir.unwrap_or(default_rir),
        cap_adaptation: None,
        use_myo_reps: false,
        suggested_band_boost_lb: None,
        tempo_cue: None,
        working_e1rm_lb: None,
        all_time_pr_lb: None,
        reacclimation_pct: None,
        progression_cue: None,
        warmup_sets: Vec::new(),
        is_location_override: false,
        missing_equipment: Vec::new(),
        is_missing_exercise: true,
        snapped_up_to_min: false,
        load_basis: Default::default(),
    }
}

fn is_conditioning_mode(mode: ExecutionMode) -> bool {
    matches!(
        mode,
        ExecutionMode::ForTime
            | ExecutionMode::Interval
            | ExecutionMode::Emom
            | ExecutionMode::Amrap
            | ExecutionMode::Circuit
    )
}

fn prescribe_custom_slot(
    catalog: &ExerciseCatalog,
    slot: &CustomWorkoutSlot,
    block_mode: ExecutionMode,
    block_tempo: Option<&str>,
    req: &CustomPlanRequest<'_>,
) -> PrescribedExercise {
    let rir = slot.target_rir.unwrap_or(req.default_target_rir).clamp(0.0, 4.0);
    let Some(spec) = catalog.get(&slot.exercise_id) else {
        return missing_exercise_placeholder(slot, rir);
    };

    let desired_lo = slot.target_reps_min.unwrap_or(spec.default_rep_min).max(1);
    let desired_hi = slot
        .target_reps_max
        .unwrap_or_else(|| {
            if slot.target_reps_min.is_some() {
                desired_lo
            } else {
                spec.default_rep_max
            }
        })
        .max(desired_lo);

    let (missing_equipment, primary_eq) = match req.location_equipment {
        Some(eq_list) => {
            let missing: Vec<String> = spec
                .required_equipment()
                .into_iter()
                .filter(|req_eq| {
                    !eq_list
                        .iter()
                        .any(|le| le.available && le.equipment_id == *req_eq)
                })
                .map(str::to_string)
                .collect();
            let primary = eq_list
                .iter()
                .find(|le| le.available && le.equipment_id == spec.primary_equipment);
            (missing, primary)
        }
        None => (Vec::new(), None),
    };
    let is_location_override = !missing_equipment.is_empty();

    let mut prescribed = match (req.location_equipment, primary_eq) {
        // Bound location AND primary equipment exists: ALWAYS enforce its weight cap & increments
        // (even if secondary/support equipment like a bench is missing).
        (Some(eq_list), Some(eq)) => {
            if let Some(explicit_total) = slot.target_weight_lb.filter(|w| *w > 0.0) {
                let uncapped_display =
                    total_to_display_setting(explicit_total, spec.load_display, &eq.constraint);
                let snapped_display = eq.constraint.snap_setting_lb(uncapped_display).unwrap_or(0.0);
                let snapped_up_to_min = snapped_display > uncapped_display + 1e-3;
                let actual_total =
                    display_to_total_load(snapped_display, spec.load_display, &eq.constraint);
                let max_display = eq.constraint.max_setting_lb().unwrap_or(snapped_display);

                let is_capped = max_display > 0.0 && uncapped_display > max_display + 1e-3;
                let is_under_target = max_display > 0.0
                    && actual_total > 0.0
                    && (explicit_total - actual_total) > explicit_total * 0.03;

                let (reps_min, reps_max, cap_adaptation, use_myo_reps) =
                    if (is_capped || is_under_target) && !is_conditioning_mode(block_mode) {
                        let mid_reps = ((desired_lo as f32 + desired_hi as f32) / 2.0).round().max(1.0) as u16;
                        let implied_e1rm = estimate_e1rm_epley(explicit_total, mid_reps, rir);
                        let proj_mid = projected_reps_at_load(implied_e1rm, actual_total, rir);
                        let proj_hi = (proj_mid.round() as u16).clamp(desired_hi, 30);
                        let proj_lo = proj_hi.saturating_sub(2).max(desired_lo);
                        let first_alt = spec
                            .cap_escalation_chain
                            .iter()
                            .find(|alt_id| {
                                catalog
                                    .get(alt_id)
                                    .is_some_and(|alt| exercise_available(alt, eq_list))
                            })
                            .cloned();
                        let (strategy, myo) = if proj_mid > 25.0 && first_alt.is_some() {
                            (CapStrategy::HarderVariation, false)
                        } else if proj_mid > 20.0 {
                            (CapStrategy::MyoReps, true)
                        } else {
                            (CapStrategy::RepExpand, false)
                        };
                        (
                            proj_lo,
                            proj_hi,
                            Some(CapAdaptation {
                                uncapped_setting_lb: (uncapped_display * 10.0).round() / 10.0,
                                capped_setting_lb: snapped_display,
                                baseline_reps: (desired_lo, desired_hi),
                                adapted_reps: (proj_lo, proj_hi),
                                strategy,
                                suggested_variation_id: first_alt,
                            }),
                            myo,
                        )
                    } else {
                        (desired_lo, desired_hi, None, block_mode == ExecutionMode::Cluster)
                    };

                PrescribedExercise {
                    exercise_id: spec.id.clone(),
                    display_setting_lb: snapped_display,
                    total_load_lb: actual_total,
                    reps_min,
                    reps_max,
                    target_rir: rir,
                    cap_adaptation,
                    use_myo_reps,
                    suggested_band_boost_lb: None,
                    tempo_cue: block_tempo.map(str::to_string).or_else(|| {
                        if req.show_high_rep_tempo_cues {
                            automatic_tempo_for_exercise(spec, reps_min)
                        } else {
                            None
                        }
                    }),
                    working_e1rm_lb: None,
                    all_time_pr_lb: None,
                    reacclimation_pct: None,
                    progression_cue: None,
                    warmup_sets: Vec::new(),
                    is_location_override,
                    missing_equipment,
                    is_missing_exercise: false,
                    snapped_up_to_min,
                    load_basis: Default::default(),
                }
            } else {
                let mut p = prescribe_for_history(
                    catalog,
                    spec,
                    eq_list,
                    req.history,
                    rir,
                    req.now_epoch_sec,
                    req.bypass_reacclimation,
                );
                if p.cap_adaptation.is_none()
                    && (slot.target_reps_min.is_some() || slot.target_reps_max.is_some())
                {
                    p.reps_min = desired_lo;
                    p.reps_max = desired_hi;
                }
                if let (LoadBasis::StartingGuess, Some(cap)) = (p.load_basis, &mut p.cap_adaptation) {
                    // The reps to go back to if the first set shows the gym is heavy enough.
                    cap.baseline_reps = (desired_lo, desired_hi);
                }
                p.is_location_override = is_location_override;
                p.missing_equipment = missing_equipment;
                p
            }
        }
        // Either NoLocation OR bound location missing the primary implement: unconstrained load.
        _ => {
            if let Some(explicit_total) = slot.target_weight_lb.filter(|w| *w > 0.0) {
                let display_lb =
                    total_to_display_setting_opt(explicit_total, spec.load_display, None);
                PrescribedExercise {
                    exercise_id: spec.id.clone(),
                    display_setting_lb: display_lb,
                    total_load_lb: explicit_total,
                    reps_min: desired_lo,
                    reps_max: desired_hi,
                    target_rir: rir,
                    cap_adaptation: None,
                    use_myo_reps: block_mode == ExecutionMode::Cluster,
                    suggested_band_boost_lb: None,
                    tempo_cue: block_tempo.map(str::to_string).or_else(|| {
                        if req.show_high_rep_tempo_cues {
                            automatic_tempo_for_exercise(spec, desired_lo)
                        } else {
                            None
                        }
                    }),
                    working_e1rm_lb: None,
                    all_time_pr_lb: None,
                    reacclimation_pct: None,
                    progression_cue: None,
                    warmup_sets: Vec::new(),
                    is_location_override,
                    missing_equipment,
                    is_missing_exercise: false,
                    snapped_up_to_min: false,
                    load_basis: Default::default(),
                }
            } else {
                let mut p = prescribe_unconstrained_for_history(
                    catalog,
                    spec,
                    req.history,
                    rir,
                    req.now_epoch_sec,
                    req.bypass_reacclimation,
                    req.unconstrained_step_lb,
                );
                if slot.target_reps_min.is_some() || slot.target_reps_max.is_some() {
                    p.reps_min = desired_lo;
                    p.reps_max = desired_hi;
                }
                p.is_location_override = is_location_override;
                p.missing_equipment = missing_equipment;
                p
            }
        }
    };

    if let Some(t) = block_tempo {
        prescribed.tempo_cue = Some(t.to_string());
    } else if !req.show_high_rep_tempo_cues {
        prescribed.tempo_cue = None;
    }
    if block_mode == ExecutionMode::Cluster {
        prescribed.use_myo_reps = true;
    } else if is_conditioning_mode(block_mode) {
        prescribed.use_myo_reps = false;
    }

    prescribed
}

/// Materializes a `CustomWorkout` template into a runnable `PlannedWorkout` respecting the chosen
/// location constraints (`None` = unconstrained `NoLocation`, `Some(eq)` = bound gym).
pub fn materialize_custom_workout(
    catalog: &ExerciseCatalog,
    req: &CustomPlanRequest<'_>,
) -> PlannedWorkout {
    let mut blocks = Vec::with_capacity(req.workout.blocks.len());
    let mut superset_letter: u8 = b'A';

    for cb in &req.workout.blocks {
        if cb.slots.is_empty() {
            continue;
        }
        // Only Superset supports multiple slots in v1; guard single-slot modes defensively.
        let slot_slice: &[CustomWorkoutSlot] = if cb.execution_mode == ExecutionMode::Superset {
            &cb.slots
        } else {
            &cb.slots[..1]
        };

        let exercises: Vec<PrescribedExercise> = slot_slice
            .iter()
            .map(|sl| {
                prescribe_custom_slot(
                    catalog,
                    sl,
                    cb.execution_mode,
                    cb.tempo_cue.as_deref(),
                    req,
                )
            })
            .collect();

        let (sets, block_time_cap_sec) = match cb.execution_mode {
            ExecutionMode::Emom => {
                let cap = cb
                    .block_time_cap_sec
                    .unwrap_or((cb.sets.clamp(1, 60) as u32) * 60);
                let mins = (cap / 60).clamp(1, 60) as u8;
                (mins, Some((mins as u32) * 60))
            }
            ExecutionMode::Amrap => {
                let cap = cb.block_time_cap_sec.unwrap_or(600).max(60);
                (cb.sets.max(1), Some(cap))
            }
            _ => (cb.sets.clamp(1, 20), cb.block_time_cap_sec),
        };

        let work_interval_sec = if cb.execution_mode == ExecutionMode::Interval {
            Some(cb.work_interval_sec.unwrap_or(60).clamp(10, 600))
        } else {
            None
        };

        let group_label = if cb.execution_mode == ExecutionMode::Superset {
            let lbl = cb.group_label.clone().unwrap_or_else(|| {
                let ch = (superset_letter as char).to_string();
                superset_letter = (superset_letter + 1).min(b'Z');
                ch
            });
            Some(lbl)
        } else {
            cb.group_label.clone()
        };

        let role = if is_conditioning_mode(cb.execution_mode) {
            BlockRole::CardioFinisher
        } else if exercises
            .first()
            .and_then(|p| catalog.get(&p.exercise_id))
            .is_some_and(|e| e.category == ExerciseCategory::Plyometrics)
        {
            BlockRole::PlyoPrimer
        } else {
            BlockRole::Main
        };

        blocks.push(PlannedBlock {
            execution_mode: cb.execution_mode,
            role,
            group_label,
            exercises,
            sets,
            rest_between_sets_sec: cb.rest_between_sets_sec,
            block_time_cap_sec,
            work_interval_sec,
        });
    }

    // Per-lift pre-set warm-ups (if enabled and bound to a location)
    let pre_set_warmup_min = if req.include_pre_set_warmups {
        if let Some(eq_list) = req.location_equipment {
            assign_pre_set_warmups(catalog, eq_list, &mut blocks, req.pre_set_warmup_mode)
        } else {
            0
        }
    } else {
        0
    };

    // Session-opening warm-up ramp for first weighted lift (works in BOTH bound and NoLocation!)
    let warmup_ramp = if req.workout.include_warmup && !req.include_pre_set_warmups {
        blocks
            .iter()
            .find(|b| b.role == BlockRole::Main)
            .or_else(|| blocks.first())
            .and_then(|b| b.exercises.first())
            .and_then(|p| {
                if p.display_setting_lb <= 0.0 || p.is_missing_exercise {
                    return None;
                }
                let ex = catalog.get(&p.exercise_id)?;
                let eq_constraint = req.location_equipment.and_then(|eq_list| {
                    eq_list
                        .iter()
                        .find(|e| e.available && e.equipment_id == ex.primary_equipment)
                        .map(|e| e.constraint.clone())
                });
                let constraint = eq_constraint.unwrap_or_else(|| {
                    unconstrained_warmup_constraint(ex.load_display, req.unconstrained_step_lb)
                });
                Some(calculate_warmup_ramp(
                    p.display_setting_lb,
                    p.reps_min,
                    &constraint,
                ))
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let trained_muscles: Vec<MuscleGroup> = blocks
        .iter()
        .flat_map(|b| b.exercises.iter())
        .filter_map(|p| catalog.get(&p.exercise_id))
        .flat_map(|e| e.primary_muscles())
        .collect();

    // Post-workout stretches matched to muscles trained in the custom workout
    let stretch_exercise_ids: Vec<String> = if req.workout.include_stretch {
        catalog
            .stretches_for_muscles(&trained_muscles)
            .into_iter()
            .filter(|s| {
                req.location_equipment
                    .is_none_or(|eq_list| exercise_available(s, eq_list))
            })
            .take(3)
            .map(|s| s.id.clone())
            .collect()
    } else {
        Vec::new()
    };

    let warmup_drills = if req.workout.include_warmup {
        let eq_slice = req.location_equipment.unwrap_or(&[]);
        select_warmup_mobility_drills(catalog, &trained_muscles, eq_slice, &stretch_exercise_ids)
    } else {
        Vec::new()
    };

    let mut planned_muscle_sets: HashMap<MuscleGroup, f32> = HashMap::new();
    for b in &blocks {
        if is_conditioning_mode(b.execution_mode) {
            continue;
        }
        let sets_f = b.sets as f32;
        for p in &b.exercises {
            if let Some(spec) = catalog.get(&p.exercise_id) {
                for mc in &spec.muscles {
                    *planned_muscle_sets.entry(mc.muscle).or_insert(0.0) += mc.weight * sets_f;
                }
            }
        }
    }

    let warmup_min = if req.workout.include_warmup { 6 } else { 0 };
    let stretch_min = if req.workout.include_stretch { 5 } else { 0 };
    let work_min: f32 = blocks.iter().map(estimate_custom_block_min).sum();
    let estimated_duration_min =
        (work_min + warmup_min as f32 + pre_set_warmup_min as f32 + stretch_min as f32)
            .ceil()
            .max(1.0) as u16;

    let reacclimation_notice = if req.bypass_reacclimation {
        None
    } else {
        detect_reacclimation(req.history, req.now_epoch_sec)
    };

    PlannedWorkout {
        recommended_split: req.recommended_split,
        chosen_split: SplitKind::Custom,
        target_duration_min: estimated_duration_min,
        estimated_duration_min,
        warmup_min,
        pre_set_warmup_min,
        plyo_min: 0,
        cardio_min: 0,
        stretch_min,
        plyo_note: None,
        reason_summary: format!("Custom workout · {}", req.workout.name),
        warmup_drills,
        warmup_ramp,
        blocks,
        stretch_exercise_ids,
        reacclimation_notice,
        planned_muscle_sets,
        volume_cap_note: None,
    }
}

/// Converts a generated `PlannedWorkout` (e.g., Today's plan) into an editable `CustomWorkout` draft.
/// Targets default to Auto (`None`) so the template continues to progress dynamically from history.
pub fn custom_workout_from_planned(
    id: String,
    name: String,
    plan: &PlannedWorkout,
    location: CustomWorkoutLocation,
    include_warmup: bool,
    include_stretch: bool,
    now: i64,
) -> CustomWorkout {
    let blocks = plan
        .blocks
        .iter()
        .enumerate()
        .map(|(i, pb)| CustomWorkoutBlock {
            id: format!("cwb-{}-{}", now, i),
            execution_mode: pb.execution_mode,
            group_label: pb.group_label.clone(),
            slots: pb
                .exercises
                .iter()
                .map(|ex| CustomWorkoutSlot {
                    exercise_id: ex.exercise_id.clone(),
                    target_weight_lb: None,
                    target_reps_min: None,
                    target_reps_max: None,
                    target_rir: None,
                })
                .collect(),
            sets: pb.sets.max(1),
            rest_between_sets_sec: pb.rest_between_sets_sec,
            block_time_cap_sec: pb.block_time_cap_sec,
            work_interval_sec: pb.work_interval_sec,
            intra_set_rest_sec: (pb.execution_mode == ExecutionMode::Cluster).then_some(15),
            tempo_cue: pb.exercises.first().and_then(|e| e.tempo_cue.clone()),
        })
        .collect();

    CustomWorkout {
        id,
        name,
        notes: None,
        location,
        include_warmup,
        include_stretch,
        blocks,
        created_at: now,
        updated_at: now,
        last_used_at: None,
    }
}

/// Converts a completed/historical `WorkoutSession` (with its blocks and logged sets) into a
/// reusable `CustomWorkout` template. Excludes warm-up and myo-mini rows when counting rounds.
pub fn custom_workout_from_session(
    id: String,
    name: String,
    session: &WorkoutSession,
    blocks: &[ExerciseBlock],
    sets: &[WorkoutSet],
    now: i64,
) -> CustomWorkout {
    let location = if is_unconstrained_location(&session.location_id) {
        CustomWorkoutLocation::NoLocation
    } else {
        CustomWorkoutLocation::ActiveLocation
    };

    let mut cw_blocks = Vec::with_capacity(blocks.len());
    for (i, eb) in blocks.iter().enumerate() {
        let counting_sets: Vec<&WorkoutSet> = sets
            .iter()
            .filter(|s| s.block_id == eb.id && s.set_kind.counts_as_set())
            .collect();

        // Collect distinct exercise IDs performed in this block in encounter order
        let mut slot_ids: Vec<String> = Vec::new();
        for s in &counting_sets {
            if !slot_ids.contains(&s.exercise_id) {
                slot_ids.push(s.exercise_id.clone());
            }
        }
        if slot_ids.is_empty() && !eb.planned_exercise_id.is_empty() {
            slot_ids.push(eb.planned_exercise_id.clone());
        }
        if eb.execution_mode != ExecutionMode::Superset && slot_ids.len() > 1 {
            // Single-slot block that had a mid-block swap: keep the last-performed exercise
            if let Some(last_ex) = counting_sets.last().map(|s| s.exercise_id.clone()) {
                slot_ids = vec![last_ex];
            } else {
                slot_ids.truncate(1);
            }
        }

        let slot_count = slot_ids.len().max(1);
        let rounds = if eb.execution_mode == ExecutionMode::Emom {
            eb.block_time_cap_sec
                .map(|c| (c / 60).clamp(1, 60) as u8)
                .unwrap_or_else(|| (counting_sets.len() as u8).clamp(1, 60))
        } else {
            ((counting_sets.len() + slot_count - 1) / slot_count).clamp(1, 10) as u8
        };

        let slots = slot_ids
            .into_iter()
            .map(|ex_id| CustomWorkoutSlot {
                exercise_id: ex_id,
                target_weight_lb: None,
                target_reps_min: None,
                target_reps_max: None,
                target_rir: None,
            })
            .collect();

        cw_blocks.push(CustomWorkoutBlock {
            id: format!("cwb-{}-{}", now, i),
            execution_mode: eb.execution_mode,
            group_label: eb.group_label.clone(),
            slots,
            sets: rounds,
            rest_between_sets_sec: eb.rest_between_sets_sec,
            block_time_cap_sec: eb.block_time_cap_sec,
            work_interval_sec: (eb.execution_mode == ExecutionMode::Interval).then_some(60),
            intra_set_rest_sec: eb.intra_set_rest_sec,
            tempo_cue: eb.tempo_cue.clone(),
        });
    }

    CustomWorkout {
        id,
        name: session.name.clone().unwrap_or(name),
        notes: None,
        location,
        include_warmup: session.include_warmup,
        include_stretch: session.include_stretch,
        blocks: cw_blocks,
        created_at: now,
        updated_at: now,
        last_used_at: None,
    }
}
