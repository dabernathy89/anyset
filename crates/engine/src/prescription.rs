use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    CapAdaptation, CapStrategy, EquipmentConstraint, ExerciseCategory, ExerciseSpec,
    LoadDisplayMode, LocationEquipment, MovementPattern,
};
use serde::{Deserialize, Serialize};

use crate::recovery::{projected_reps_at_load, target_load_from_e1rm};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrescribedExercise {
    pub exercise_id: String,
    /// Display setting on the implement (per-hand for DB pairs, pin setting for cable stacks).
    pub display_setting_lb: f32,
    /// Equivalent total resistance load stored internally for e1RM continuity.
    pub total_load_lb: f32,
    pub reps_min: u16,
    pub reps_max: u16,
    pub target_rir: f32,
    pub cap_adaptation: Option<CapAdaptation>,
    pub use_myo_reps: bool,
    pub suggested_band_boost_lb: Option<f32>,
    pub tempo_cue: Option<String>,
    /// Best recent e1RM (after any detraining re-acclimation factor).
    pub working_e1rm_lb: Option<f32>,
    /// All-time best e1RM across full strength history.
    pub all_time_pr_lb: Option<f32>,
    /// Percentage reduction applied for detraining re-acclimation (e.g. `5` = `-5%`).
    pub reacclimation_pct: Option<u8>,
    /// Human-readable double-progression cue when applicable.
    pub progression_cue: Option<String>,
    /// Pre-set warm-up sets assigned to this lift when per-lift warm-ups are enabled.
    #[serde(default)]
    pub warmup_sets: Vec<WarmupRampSet>,
}

/// Minimum target rep floor (`reps_min`) that qualifies a set as high-rep for automatic tempo cues.
pub const HIGH_REP_TEMPO_MIN_REPS: u16 = 15;

/// Parsed 4-phase rep tempo (`down-hold-up-top`, in seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempoPhases {
    pub down: u8,
    pub hold: u8,
    pub up: u8,
    pub top: u8,
}

impl TempoPhases {
    pub fn total_seconds(self) -> usize {
        (self.down as usize) + (self.hold as usize) + (self.up as usize) + (self.top as usize)
    }
}

/// Parses a tempo code such as `"3-1-1-0"` or `"3-0-1-0"` into structured phase durations.
pub fn parse_tempo_cue(code: &str) -> Option<TempoPhases> {
    let parts: Vec<&str> = code.split('-').map(str::trim).collect();
    if parts.len() < 3 {
        return None;
    }
    let down = parts[0].parse::<u8>().ok()?;
    let hold = parts[1].parse::<u8>().ok()?;
    let up = parts[2].parse::<u8>().ok()?;
    let top = parts
        .get(3)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(0);
    let phases = TempoPhases {
        down,
        hold,
        up,
        top,
    };
    (phases.total_seconds() > 0).then_some(phases)
}

/// Automatically selects a biomechanically appropriate tempo cadence for an exercise on
/// high-rep sets (`reps_min >= HIGH_REP_TEMPO_MIN_REPS`).
///
/// - Explosive, ballistic, cardio, conditioning, stretching, carry, and isometric holds never
///   receive slow tempo prescriptions.
/// - Stretch-loaded strength lifts (presses, squats, hinges, rows, pulldowns, calf raises, and
///   stretch-biased triceps/chest isolations) receive `"3-1-1-0"` (3s controlled lowering, 1s
///   stretch hold, 1s lift).
/// - Bottom-unloaded / peak-contraction isolations (lateral raises, curls, pushdowns, face pulls,
///   leg extensions, hip thrusts, shrugs, core) receive `"3-0-1-0"` (3s controlled lowering, no
///   dead-hang bottom pause, 1s lift).
pub fn automatic_tempo_for_exercise(exercise: &ExerciseSpec, reps_min: u16) -> Option<String> {
    if reps_min < HIGH_REP_TEMPO_MIN_REPS {
        return None;
    }
    if exercise.category != ExerciseCategory::Strength {
        return None;
    }

    let lower = exercise.name.to_ascii_lowercase();
    if lower.contains("jump")
        || lower.contains("swing")
        || lower.contains("slam")
        || lower.contains("throw")
        || lower.contains("sprint")
        || lower.contains("snatch")
        || lower.contains("clean")
        || lower.contains("jerk")
        || lower.contains("plank")
        || lower.contains("hold")
        || lower.contains("wall sit")
        || lower.contains("dead hang")
    {
        return None;
    }

    match exercise.pattern {
        MovementPattern::Plyometric
        | MovementPattern::Conditioning
        | MovementPattern::Mobility
        | MovementPattern::Carry => None,

        MovementPattern::Squat => {
            if lower.contains("leg extension") {
                Some("3-0-1-0".to_string())
            } else {
                Some("3-1-1-0".to_string())
            }
        }

        MovementPattern::HorizontalPull | MovementPattern::VerticalPull => {
            if lower.contains("shrug") || lower.contains("face pull") {
                Some("3-0-1-0".to_string())
            } else {
                Some("3-1-1-0".to_string())
            }
        }

        MovementPattern::HorizontalPush
        | MovementPattern::VerticalPush
        | MovementPattern::Hinge
        | MovementPattern::CalfRaise => Some("3-1-1-0".to_string()),

        MovementPattern::ElbowExtension => {
            if lower.contains("overhead")
                || lower.contains("skull")
                || lower.contains("french")
                || lower.contains("lying")
                || lower.contains("dip")
            {
                Some("3-1-1-0".to_string())
            } else {
                Some("3-0-1-0".to_string())
            }
        }

        MovementPattern::LateralRaise
        | MovementPattern::RearDelt
        | MovementPattern::ElbowFlexion
        | MovementPattern::HipThrust
        | MovementPattern::Core => Some("3-0-1-0".to_string()),
    }
}

/// Formats a 4-digit eccentric-pause-concentric-top tempo code (e.g. `"3-1-1-0"`)
/// into a plain-language static cue (e.g. `"3 down · 1 hold · 1 up"`).
pub fn format_tempo_cue_readable(code: &str) -> String {
    let parts: Vec<&str> = code.split('-').map(str::trim).collect();
    if parts.len() >= 3 {
        let down = parts[0];
        let pause = parts[1];
        let up = parts[2];
        let pause_label = if pause == "0" { "pause" } else { "hold" };
        if parts.len() >= 4 && !parts[3].is_empty() && parts[3] != "0" {
            format!("{down} down · {pause} {pause_label} · {up} up · {} top", parts[3])
        } else {
            format!("{down} down · {pause} {pause_label} · {up} up")
        }
    } else {
        code.trim().to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarmupRampSet {
    pub display_setting_lb: f32,
    pub reps: u16,
    pub rest_sec: u16,
}

/// Converts between display setting (e.g., `55 lb each` or `120 lb` on a `2:1` cable stack)
/// and internal total resistance load.
pub fn display_to_total_load(
    display_setting_lb: f32,
    display_mode: LoadDisplayMode,
    constraint: &EquipmentConstraint,
) -> f32 {
    match (display_mode, constraint) {
        (LoadDisplayMode::PerHandPair, _) => display_setting_lb * 2.0,
        (LoadDisplayMode::StackSetting, EquipmentConstraint::SelectorizedStack { pulley_ratio, .. }) => {
            display_setting_lb / pulley_ratio.factor()
        }
        _ => display_setting_lb,
    }
}

pub fn total_to_display_setting(
    total_load_lb: f32,
    display_mode: LoadDisplayMode,
    constraint: &EquipmentConstraint,
) -> f32 {
    match (display_mode, constraint) {
        (LoadDisplayMode::PerHandPair, _) => total_load_lb / 2.0,
        (LoadDisplayMode::StackSetting, EquipmentConstraint::SelectorizedStack { pulley_ratio, .. }) => {
            total_load_lb * pulley_ratio.factor()
        }
        _ => total_load_lb,
    }
}

/// Prescribes load, rep range, and any weight-cap adaptation for `exercise` given
/// the lifter's current RIR-normalized `e1rm_total_lb` and the location's equipment.
pub fn prescribe_exercise(
    catalog: &ExerciseCatalog,
    exercise: &ExerciseSpec,
    location_equipment: &[LocationEquipment],
    e1rm_total_lb: f32,
    target_rir: f32,
) -> PrescribedExercise {
    let primary_eq = location_equipment
        .iter()
        .find(|e| e.available && e.equipment_id == exercise.primary_equipment);

    let Some(eq) = primary_eq else {
        // Bodyweight or unequipped movement
        return PrescribedExercise {
            exercise_id: exercise.id.clone(),
            display_setting_lb: 0.0,
            total_load_lb: 0.0,
            reps_min: exercise.default_rep_min,
            reps_max: exercise.default_rep_max,
            target_rir,
            cap_adaptation: None,
            use_myo_reps: false,
            suggested_band_boost_lb: None,
            tempo_cue: automatic_tempo_for_exercise(exercise, exercise.default_rep_min),
            working_e1rm_lb: None,
            all_time_pr_lb: None,
            reacclimation_pct: None,
            progression_cue: None,
            warmup_sets: Vec::new(),
        };
    };

    let mid_reps = (exercise.default_rep_min as f32 + exercise.default_rep_max as f32) / 2.0;
    let uncapped_total = target_load_from_e1rm(e1rm_total_lb, mid_reps, target_rir);
    let uncapped_display = total_to_display_setting(uncapped_total, exercise.load_display, &eq.constraint);

    let snapped_display = eq.constraint.snap_setting_lb(uncapped_display).unwrap_or(0.0);
    let actual_total = display_to_total_load(snapped_display, exercise.load_display, &eq.constraint);
    let max_display = eq.constraint.max_setting_lb().unwrap_or(snapped_display);

    // Unweighted stations (ergs, treadmills, plyo boxes, bodyweight stations) are never weight-capped
    if max_display <= 0.0 {
        return PrescribedExercise {
            exercise_id: exercise.id.clone(),
            display_setting_lb: 0.0,
            total_load_lb: 0.0,
            reps_min: exercise.default_rep_min,
            reps_max: exercise.default_rep_max,
            target_rir,
            cap_adaptation: None,
            use_myo_reps: false,
            suggested_band_boost_lb: None,
            tempo_cue: automatic_tempo_for_exercise(exercise, exercise.default_rep_min),
            working_e1rm_lb: None,
            all_time_pr_lb: None,
            reacclimation_pct: None,
            progression_cue: None,
            warmup_sets: Vec::new(),
        };
    }

    // Check if the location's equipment cap (or increment gap) forces a lighter load (>3% below target)
    let is_capped = uncapped_display > max_display + 1e-3;
    let is_under_target = uncapped_total > 0.0 && actual_total > 0.0 && (uncapped_total - actual_total) > uncapped_total * 0.03;

    if !is_capped && !is_under_target {
        return PrescribedExercise {
            exercise_id: exercise.id.clone(),
            display_setting_lb: snapped_display,
            total_load_lb: actual_total,
            reps_min: exercise.default_rep_min,
            reps_max: exercise.default_rep_max,
            target_rir,
            cap_adaptation: None,
            use_myo_reps: false,
            suggested_band_boost_lb: None,
            tempo_cue: automatic_tempo_for_exercise(exercise, exercise.default_rep_min),
            working_e1rm_lb: None,
            all_time_pr_lb: None,
            reacclimation_pct: None,
            progression_cue: None,
            warmup_sets: Vec::new(),
        };
    }

    let proj_mid = projected_reps_at_load(e1rm_total_lb, actual_total, target_rir);
    let proj_hi = (proj_mid.round() as u16).clamp(exercise.default_rep_max, 30);
    let proj_lo = proj_hi.saturating_sub(2).max(exercise.default_rep_min);

    let first_available_variation = exercise
        .cap_escalation_chain
        .iter()
        .find(|alt_id| {
            catalog.get(alt_id).is_some_and(|alt| {
                alt.required_equipment().iter().all(|req| {
                    location_equipment
                        .iter()
                        .any(|le| le.available && le.equipment_id == *req)
                })
            })
        })
        .cloned();

    let (strategy, use_myo_reps) = if proj_mid > 25.0 && first_available_variation.is_some() {
        (CapStrategy::HarderVariation, false)
    } else if proj_mid > 20.0 {
        (CapStrategy::MyoReps, true)
    } else {
        (CapStrategy::RepExpand, false)
    };

    // Optional band boost suggestion when dumbbells are capped and user has cap-boost bands
    let suggested_band_boost_lb = if is_capped && exercise.load_display == LoadDisplayMode::PerHandPair {
        location_equipment.iter().find_map(|le| {
            if !le.available {
                return None;
            }
            if let EquipmentConstraint::ResistanceBands { bands, uses, .. } = &le.constraint {
                if uses.cap_boost {
                    return bands
                        .iter()
                        .map(|b| b.effective_lb)
                        .filter(|w| *w > 0.0)
                        .min_by(|a, b| a.total_cmp(b));
                }
            }
            None
        })
    } else {
        None
    };

    let tempo_cue = automatic_tempo_for_exercise(exercise, proj_lo);

    PrescribedExercise {
        exercise_id: exercise.id.clone(),
        display_setting_lb: snapped_display,
        total_load_lb: actual_total,
        reps_min: proj_lo,
        reps_max: proj_hi,
        target_rir,
        cap_adaptation: Some(CapAdaptation {
            uncapped_setting_lb: (uncapped_display * 10.0).round() / 10.0,
            capped_setting_lb: snapped_display,
            baseline_reps: (exercise.default_rep_min, exercise.default_rep_max),
            adapted_reps: (proj_lo, proj_hi),
            strategy,
            suggested_variation_id: first_available_variation,
        }),
        use_myo_reps,
        suggested_band_boost_lb,
        tempo_cue,
        working_e1rm_lb: None,
        all_time_pr_lb: None,
        reacclimation_pct: None,
        progression_cue: None,
        warmup_sets: Vec::new(),
    }
}

/// Calculates a single quick feeler warm-up set (~65% × 5) for an isolation lift or a lift
/// whose primary muscles are already warm from earlier blocks in the current workout.
pub fn calculate_feeler_warmup(
    working_display_lb: f32,
    constraint: &EquipmentConstraint,
) -> Vec<WarmupRampSet> {
    if working_display_lb <= 0.0 {
        return Vec::new();
    }
    if let Some(w65) = constraint.snap_setting_lb(working_display_lb * 0.65) {
        if w65 > 0.0 && w65 < working_display_lb {
            return vec![WarmupRampSet {
                display_setting_lb: w65,
                reps: 5,
                rest_sec: 30,
            }];
        }
    }
    Vec::new()
}

/// Calculates warm-up ramp sets for the first compound lift, rounded cleanly to the location's
/// available settings and **automatically dropping the 90% ramp set when working reps >= 15**.
pub fn calculate_warmup_ramp(
    working_display_lb: f32,
    working_reps_min: u16,
    constraint: &EquipmentConstraint,
) -> Vec<WarmupRampSet> {
    if working_display_lb <= 0.0 {
        return Vec::new();
    }
    let mut ramp = Vec::new();
    if let Some(w50) = constraint.snap_setting_lb(working_display_lb * 0.50) {
        if w50 < working_display_lb {
            ramp.push(WarmupRampSet {
                display_setting_lb: w50,
                reps: 8,
                rest_sec: 0,
            });
        }
    }
    if let Some(w75) = constraint.snap_setting_lb(working_display_lb * 0.75) {
        if w75 < working_display_lb && ramp.last().is_none_or(|r| (r.display_setting_lb - w75).abs() > 0.1) {
            ramp.push(WarmupRampSet {
                display_setting_lb: w75,
                reps: 4,
                rest_sec: 45,
            });
        }
    }
    if working_reps_min < 15 {
        if let Some(w90) = constraint.snap_setting_lb(working_display_lb * 0.90) {
            if w90 < working_display_lb && ramp.last().is_none_or(|r| (r.display_setting_lb - w90).abs() > 0.1) {
                ramp.push(WarmupRampSet {
                    display_setting_lb: w90,
                    reps: 2,
                    rest_sec: 60,
                });
            }
        }
    }
    ramp
}
