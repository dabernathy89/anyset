//! Cautious first-time loads for lifts with no logged weight.
//!
//! A lift the user hasn't logged is estimated from related lifts they have logged, using rough
//! strength ratios. With no lifting history at all, it starts light. Either way the result is a
//! guess that the first logged set replaces.

use std::collections::HashMap;

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    CapAdaptation, CapStrategy,
    ExerciseCategory, ExerciseSpec, LoadDisplayMode, LocationEquipment, MovementPattern, SetKind,
    WorkoutSet,
};

use crate::prescription::{
    LoadBasis, PrescribedExercise, automatic_tempo_for_exercise, display_to_total_load_opt, total_to_display_setting_opt,
};
use crate::recovery::{estimate_e1rm_epley, projected_reps_at_load, target_load_from_e1rm};

/// Assumed bench press e1RM for someone with no lifting history. Kept low on purpose: a first set
/// that is too light is safe, and it corrects itself as soon as it is logged.
const NEW_LIFTER_BENCH_E1RM_LB: f32 = 90.0;
/// Margin below an estimate taken from related lifts.
const RELATED_LIFT_MARGIN: f32 = 0.85;
/// Extra margin when only an unrelated body region has been logged.
const OTHER_REGION_MARGIN: f32 = 0.70;
const LOOKBACK_SEC: i64 = 180 * 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Push,
    Pull,
    Lower,
    Other,
}

fn region(pattern: MovementPattern) -> Region {
    use MovementPattern as P;
    match pattern {
        P::HorizontalPush | P::VerticalPush | P::ElbowExtension | P::LateralRaise => Region::Push,
        P::HorizontalPull | P::VerticalPull | P::ElbowFlexion | P::RearDelt => Region::Pull,
        P::Squat | P::Hinge | P::HipThrust | P::CalfRaise => Region::Lower,
        _ => Region::Other,
    }
}

/// True for lifts whose load is weight added to the body, so "no weight" is the right start.
pub(crate) fn starts_unloaded(ex: &ExerciseSpec) -> bool {
    ex.is_bodyweight || ex.load_display == LoadDisplayMode::BodyweightPlus
}

/// Assistance machines and bands work backwards (more weight is easier), so they can't be compared
/// with other lifts or started light.
fn is_assisted(ex: &ExerciseSpec) -> bool {
    ex.id.contains("assisted")
}
const ASSISTED_E1RM_LB: f32 = 135.0;

/// Rough e1RM relative to the same person's barbell bench press, in the total load Anyset stores
/// (both dumbbells of a pair, or the one dumbbell of a single-arm lift).
fn bench_ratio(ex: &ExerciseSpec) -> f32 {
    use MovementPattern as P;
    let barbell = matches!(
        ex.primary_equipment.as_str(),
        "olympic_barbell" | "smith_machine" | "ez_curl_bar" | "trap_bar"
    );
    let single = ex.load_display == LoadDisplayMode::SingleImplement;
    let pair = ex.load_display == LoadDisplayMode::PerHandPair;
    let compound = ex.is_compound;
    let pick = |bar: f32, machine: f32, two_dumbbells: f32, one: f32| {
        if barbell && !single {
            bar
        } else if pair {
            two_dumbbells
        } else if single {
            one
        } else {
            machine
        }
    };
    if ex.load_display == LoadDisplayMode::BandResistance {
        return if compound { 0.35 } else { 0.15 };
    }
    match ex.pattern {
        P::Squat if compound => {
            if ex.primary_equipment == "leg_press" {
                2.0
            } else if ex.id.contains("lunge") || ex.id.contains("split-squat") {
                pick(0.70, 0.70, 0.45, 0.35)
            } else {
                pick(1.20, 1.20, 0.55, 0.40)
            }
        }
        P::Squat => pick(0.60, 0.60, 0.30, 0.20),
        P::Hinge if compound => pick(1.25, 0.60, 0.85, 0.35),
        P::Hinge => pick(0.80, 0.50, 0.50, 0.25),
        P::HipThrust => pick(1.30, 1.00, 0.70, 0.40),
        P::CalfRaise => pick(1.00, 0.90, 0.70, 0.35),
        P::HorizontalPush if compound => pick(0.90, 0.85, 0.75, 0.30),
        P::HorizontalPush => pick(0.50, 0.40, 0.35, 0.15),
        P::VerticalPush => pick(0.60, 0.60, 0.50, 0.22),
        P::HorizontalPull if compound => pick(0.85, 0.75, 0.70, 0.40),
        P::HorizontalPull => pick(0.90, 0.60, 0.70, 0.35),
        P::VerticalPull if compound => pick(0.75, 0.75, 0.50, 0.30),
        P::VerticalPull => pick(0.35, 0.30, 0.25, 0.20),
        P::ElbowFlexion => pick(0.40, 0.35, 0.30, 0.15),
        P::ElbowExtension if compound => pick(0.75, 0.50, 0.50, 0.20),
        P::ElbowExtension => pick(0.35, 0.30, 0.25, 0.12),
        P::LateralRaise => pick(0.20, 0.08, 0.15, 0.07),
        P::RearDelt => pick(0.25, 0.22, 0.16, 0.08),
        P::Core => pick(0.30, 0.30, 0.25, 0.15),
        P::Carry => pick(0.80, 0.60, 0.60, 0.30),
        _ if compound => pick(0.50, 0.50, 0.40, 0.25),
        _ => pick(0.20, 0.20, 0.15, 0.10),
    }
}

fn median(values: &mut [f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f32::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 0 {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    })
}

/// Cautious e1RM for a loaded lift that has never been logged.
pub(crate) fn starting_e1rm_lb(
    catalog: &ExerciseCatalog,
    ex: &ExerciseSpec,
    history: &[WorkoutSet],
    now_epoch_sec: i64,
) -> f32 {
    if is_assisted(ex) {
        return ASSISTED_E1RM_LB;
    }
    let ratio = bench_ratio(ex);
    let mut best: HashMap<&str, f32> = HashMap::new();
    for set in history {
        if !matches!(set.set_kind, SetKind::Working | SetKind::Drop | SetKind::Cluster)
            || set.completed_at.is_none_or(|ts| now_epoch_sec - ts > LOOKBACK_SEC)
        {
            continue;
        }
        let (Some(weight), Some(reps)) = (set.actual_weight_lb, set.actual_reps) else {
            continue;
        };
        let e1rm = estimate_e1rm_epley(weight, reps, set.actual_rir.unwrap_or(2.0));
        if e1rm > 0.0 {
            let entry = best.entry(set.exercise_id.as_str()).or_insert(0.0);
            *entry = entry.max(e1rm);
        }
    }

    // What each logged lift implies about the user's bench press, by body region.
    let (mut same_region, mut other_region) = (Vec::new(), Vec::new());
    for (id, e1rm) in best {
        let Some(logged) = catalog.get(id) else {
            continue;
        };
        if logged.category != ExerciseCategory::Strength 
            || starts_unloaded(logged)
            || is_assisted(logged)
        {
            continue;
        }
        let bench_equivalent = e1rm / bench_ratio(logged);
        if region(logged.pattern) == region(ex.pattern) {
            same_region.push(bench_equivalent);
        } else {
            other_region.push(bench_equivalent);
        }
    }
    let bench = median(&mut same_region)
        .map(|b| b * RELATED_LIFT_MARGIN)
        .or_else(|| median(&mut other_region).map(|b| b * OTHER_REGION_MARGIN))
        .unwrap_or(NEW_LIFTER_BENCH_E1RM_LB);
    bench * ratio
}

/// Finishes the prescription of a bodyweight lift with no logged added weight: nothing added, and a
/// nudge to add some once the user reaches the top of the rep range.
pub(crate) fn unloaded_start(
    prescribed: PrescribedExercise,
    ex: &ExerciseSpec,
    history: &[WorkoutSet],
) -> PrescribedExercise {
    let add_weight = ex.category == ExerciseCategory::Strength
        && ready_to_add_weight(ex, history, prescribed.target_rir);
    PrescribedExercise {
        display_setting_lb: 0.0,
        total_load_lb: 0.0,
        cap_adaptation: None,
        use_myo_reps: false,
        progression_cue: add_weight
            .then(|| "Hit top of rep range last time → add a little weight if you can".into()),
        ..prescribed
    }
}

/// Whether the user last did this lift without added weight and finished at the top of the rep range.
fn ready_to_add_weight(
    ex: &ExerciseSpec,
    history: &[WorkoutSet],
    target_rir: f32,
) -> bool {
    let sets = || {
        history.iter().filter(|s| {
            s.exercise_id == ex.id && s.set_kind == SetKind::Working && s.completed_at.is_some()
        })
    };
    let Some(latest_day) = sets()
        .filter_map(|s| s.completed_at)
        .max()
        .map(|ts| ts.div_euclid(86_400))
    else {
        return false;
    };
    sets()
        .filter(|s| s.completed_at.is_some_and(|ts| ts.div_euclid(86_400) == latest_day))
        .any(|s| {
            s.actual_weight_lb.unwrap_or(0.0) <= 0.0
                && s.actual_reps.unwrap_or(0) >= ex.default_rep_max
                && s.actual_rir.unwrap_or(2.0) >= target_rir - 0.5
        })
}

/// Finishes the prescription of a guessed load. A guess isn't precise enough to justify extra reps
/// because of a rounding step, or myo-reps, so only a guess above the gym's heaviest weight keeps an
/// expanded rep range.
pub(crate) fn guessed_start(
    mut prescribed: PrescribedExercise,
    ex: &ExerciseSpec,
    max_setting_lb: Option<f32>,
) -> PrescribedExercise {
    let over_cap = |c: &CapAdaptation| max_setting_lb.is_some_and(|m| c.uncapped_setting_lb > m + 0.05);
    if is_assisted(ex) || !prescribed.cap_adaptation.as_ref().is_some_and(over_cap) {
        clear_cap_adaptation(&mut prescribed, ex);
    } else if let Some(cap) = &mut prescribed.cap_adaptation {
        if cap.strategy == CapStrategy::MyoReps {
            cap.strategy = CapStrategy::RepExpand;
        }
    }
    prescribed.use_myo_reps = false;
    // The first set can't correct an assisted lift, so don't promise that it will.
    prescribed.load_basis = LoadBasis::guess_if(prescribed.total_load_lb > 0.0 && !is_assisted(ex));
    prescribed
}

fn clear_cap_adaptation(slot: &mut PrescribedExercise, ex: &ExerciseSpec) {
    if let Some(cap) = slot.cap_adaptation.take() {
        (slot.reps_min, slot.reps_max) = cap.baseline_reps;
        slot.suggested_band_boost_lb = None;
        if slot.tempo_cue.is_some() {
            slot.tempo_cue = automatic_tempo_for_exercise(ex, slot.reps_min);
        }
    }
}

/// Replaces a starting guess with the load implied by the first set the user logged, keeping the
/// slot's rep range. A rep range expanded for a gym's weight cap is worked out again. Without a gym,
/// loads round to `unconstrained_step_lb`. Returns false when the slot isn't a guess or the set can't
/// be used.
pub fn retune_starting_guess(
    slot: &mut PrescribedExercise,
    ex: &ExerciseSpec,
    location_equipment: &[LocationEquipment],
    logged: &WorkoutSet,
    unconstrained_step_lb: f32,
) -> bool {
    if slot.load_basis != LoadBasis::StartingGuess || is_assisted(ex) || logged.set_kind != SetKind::Working {
        return false;
    }
    let (Some(weight), Some(reps)) = (logged.actual_weight_lb, logged.actual_reps) else {
        return false;
    };
    let e1rm = estimate_e1rm_epley(weight, reps, logged.actual_rir.unwrap_or(2.0));
    if e1rm <= 0.0 {
        return false;
    }
    let constraint = location_equipment
        .iter()
        .find(|le| le.available && le.equipment_id == ex.primary_equipment)
        .map(|le| &le.constraint);
    let old_cap = slot.cap_adaptation.clone();
    let (reps_min, reps_max) =
        old_cap.as_ref().map_or((slot.reps_min, slot.reps_max), |c| c.baseline_reps);
    let mid_reps = (reps_min as f32 + reps_max as f32) / 2.0;
    let total = target_load_from_e1rm(e1rm, mid_reps, slot.target_rir);
    let display = total_to_display_setting_opt(total, ex.load_display, constraint);
    let snapped = match constraint {
        Some(c) => c.snap_setting_lb(display).unwrap_or(0.0),
        None => {
            let step = if unconstrained_step_lb > 0.0 { unconstrained_step_lb } else { 5.0 };
            ((display / step).round() * step).max(step)
        }
    };
    if snapped <= 0.0 {
        return false;
    }
    slot.display_setting_lb = snapped;
    slot.total_load_lb = display_to_total_load_opt(snapped, ex.load_display, constraint);
    slot.load_basis = LoadBasis::FirstSet;
    clear_cap_adaptation(slot, ex);
    let max = constraint.and_then(|c| c.max_setting_lb());
    if let (Some(cap), true) = (old_cap, max.is_some_and(|m| display > m + 0.05)) {
        let reps = projected_reps_at_load(e1rm, slot.total_load_lb, slot.target_rir);
        slot.reps_max = (reps.round() as u16).clamp(reps_max, reps_max.max(30));
        slot.reps_min = slot.reps_max.saturating_sub(2).max(reps_min);
        slot.cap_adaptation = Some(CapAdaptation {
            uncapped_setting_lb: (display * 10.0).round() / 10.0,
            capped_setting_lb: snapped,
            adapted_reps: (slot.reps_min, slot.reps_max),
            ..cap
        });
    }
    true
}
