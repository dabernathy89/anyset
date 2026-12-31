use std::collections::HashMap;

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    ExerciseCategory, MuscleGroup, MuscleTarget, SetKind, WorkoutSet,
};
use serde::{Deserialize, Serialize};

/// Per-muscle readiness and rolling 7-day volume summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuscleStatus {
    pub muscle: MuscleGroup,
    /// `0.0` (completely fatigued) to `1.0` (fully recovered).
    pub readiness: f32,
    /// Fractional effective hard sets (`RIR <= 4`) completed in the last 7 days.
    pub weekly_effective_sets: f32,
    pub weekly_target_sets: f32,
    /// Combined priority score for recommending today's split/exercises.
    pub due_score: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecoverySnapshot {
    pub muscles: HashMap<MuscleGroup, MuscleStatus>,
    /// Systemic / CNS / aerobic readiness (`0.0`..=`1.0`), impacted by heavy compounds,
    /// plyometrics, and cardio/conditioning blocks.
    pub systemic_readiness: f32,
}

/// RIR-normalized Epley estimated 1RM (total load).
/// `130 lb × 10 @ 2 RIR` -> effective reps to failure = 12 -> `130 * (1 + 12/30) = 182 lb`.
pub fn estimate_e1rm_epley(weight_lb: f32, reps: u16, rir: f32) -> f32 {
    if weight_lb <= 0.0 || reps == 0 {
        return 0.0;
    }
    let eff_reps = (reps as f32) + rir.clamp(0.0, 6.0);
    weight_lb * (1.0 + eff_reps / 30.0)
}

/// Inverse Epley: load for a target rep count and RIR given e1RM.
pub fn target_load_from_e1rm(e1rm_lb: f32, reps: f32, target_rir: f32) -> f32 {
    if e1rm_lb <= 0.0 {
        return 0.0;
    }
    let denom = 1.0 + (reps + target_rir.clamp(0.0, 6.0)) / 30.0;
    e1rm_lb / denom
}

/// Inverse Epley: projected reps at `target_rir` when forced to use a lighter `load_lb`.
pub fn projected_reps_at_load(e1rm_lb: f32, load_lb: f32, target_rir: f32) -> f32 {
    if load_lb <= 0.0 || e1rm_lb <= load_lb {
        return 1.0;
    }
    let total_to_failure = 30.0 * (e1rm_lb / load_lb - 1.0);
    (total_to_failure - target_rir.clamp(0.0, 6.0)).max(1.0)
}

/// Computes local muscle readiness, rolling 7-day effective sets (strictly per-set
/// via `set.exercise_id` for accurate mid-block swaps), and systemic readiness.
pub fn compute_recovery(
    catalog: &ExerciseCatalog,
    targets: &[MuscleTarget],
    recent_sets: &[WorkoutSet],
    now_epoch_sec: i64,
) -> RecoverySnapshot {
    let target_map: HashMap<MuscleGroup, &MuscleTarget> =
        targets.iter().map(|t| (t.muscle, t)).collect();

    let mut weekly_sets: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut local_fatigue: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut systemic_fatigue = 0.0f32;

    let seven_days_sec = 7 * 24 * 3600;

    for set in recent_sets {
        let Some(completed_at) = set.completed_at else {
            continue;
        };
        if set.set_kind == SetKind::Warmup {
            continue;
        }
        let age_sec = (now_epoch_sec - completed_at).max(0);
        if age_sec > seven_days_sec {
            continue;
        }
        let age_hours = (age_sec as f32) / 3600.0;

        let Some(ex) = catalog.get(&set.exercise_id) else {
            continue;
        };

        // Conditioning / Cardio / Plyo sets contribute both systemic fatigue and local muscular fatigue
        if matches!(
            ex.category,
            ExerciseCategory::Cardio | ExerciseCategory::Plyometrics
        ) || matches!(set.set_kind, SetKind::Interval | SetKind::Station)
        {
            let duration_min = set.actual_duration_sec.unwrap_or(180.0) / 60.0;
            let rpe_mult = (set.actual_rpe.unwrap_or(7.5) / 8.0).clamp(0.5, 1.4);
            let sys_decay = (-age_hours / 30.0).exp();
            systemic_fatigue += 0.06 * duration_min.min(20.0) * rpe_mult * sys_decay;

            for contrib in &ex.muscles {
                let rec_h = target_map
                    .get(&contrib.muscle)
                    .map(|t| t.recovery_hours)
                    .unwrap_or_else(|| contrib.muscle.default_recovery_hours());
                let decay = (-age_hours / (rec_h * 0.65)).exp();
                let load_credit = 0.22 * contrib.weight * rpe_mult * decay;
                *local_fatigue.entry(contrib.muscle).or_insert(0.0) += load_credit;
            }
            continue;
        }

        // Strength / Hypertrophy hard working sets (RIR <= 4 count as effective stimulus)
        let rir = set.actual_rir.unwrap_or(2.0);
        if rir > 4.0 {
            continue;
        }
        let proximity_mult = match rir {
            r if r <= 0.5 => 1.25,
            r if r <= 2.0 => 1.0,
            _ => 0.8,
        };

        let sys_decay = (-age_hours / 36.0).exp();
        systemic_fatigue += 0.03 * ex.fatigue_cost * proximity_mult * sys_decay;

        for contrib in &ex.muscles {
            *weekly_sets.entry(contrib.muscle).or_insert(0.0) += contrib.weight;

            let rec_h = target_map
                .get(&contrib.muscle)
                .map(|t| t.recovery_hours)
                .unwrap_or_else(|| contrib.muscle.default_recovery_hours());
            let decay = (-age_hours / (rec_h * 0.65)).exp();
            let fat = 0.16 * contrib.weight * ex.fatigue_cost * proximity_mult * decay;
            *local_fatigue.entry(contrib.muscle).or_insert(0.0) += fat;
        }
    }

    let mut muscles = HashMap::with_capacity(MuscleGroup::ALL.len());
    for mg in MuscleGroup::ALL {
        let tgt = target_map.get(&mg);
        let weekly_target = tgt.map(|t| t.weekly_target_sets).unwrap_or(10.0);
        let priority = tgt.map(|t| t.priority_weight).unwrap_or(1.0);
        let completed = weekly_sets.get(&mg).copied().unwrap_or(0.0);
        let fatigue = local_fatigue.get(&mg).copied().unwrap_or(0.0);
        let readiness = (1.0 - fatigue).clamp(0.10, 1.0);
        let deficit = (weekly_target - completed).max(0.0);
        let due_score = readiness * deficit * priority;

        muscles.insert(
            mg,
            MuscleStatus {
                muscle: mg,
                readiness,
                weekly_effective_sets: completed,
                weekly_target_sets: weekly_target,
                due_score,
            },
        );
    }

    RecoverySnapshot {
        muscles,
        systemic_readiness: (1.0 - systemic_fatigue).clamp(0.15, 1.0),
    }
}

/// Computes the best recent RIR-normalized e1RM for a specific exercise ID across all locations.
pub fn best_exercise_e1rm_lb(exercise_id: &str, history: &[WorkoutSet]) -> Option<f32> {
    let mut best: Option<f32> = None;
    for set in history {
        if set.exercise_id != exercise_id || set.set_kind == SetKind::Warmup {
            continue;
        }
        if let (Some(w), Some(r)) = (set.actual_weight_lb, set.actual_reps) {
            let e1rm = estimate_e1rm_epley(w, r, set.actual_rir.unwrap_or(2.0));
            if e1rm > 0.0 {
                best = Some(best.map_or(e1rm, |b| b.max(e1rm)));
            }
        }
    }
    best
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExerciseTrendSummary {
    pub exercise_id: String,
    pub latest_e1rm_lb: f32,
    pub best_e1rm_lb: f32,
    pub delta_30d_lb: Option<f32>,
    pub last_performed_at: i64,
    /// Chronological (oldest -> newest) best-set e1RM points for up to the last 8 sessions.
    pub points_lb: Vec<f32>,
}

/// Groups completed non-warmup sets for `exercise_id` by day bucket (`completed_at / 86_400`),
/// computes each exposure's best Epley e1RM, and returns a chronological trend summary.
pub fn compute_exercise_trend(
    exercise_id: &str,
    history: &[WorkoutSet],
    now_epoch_sec: i64,
) -> Option<ExerciseTrendSummary> {
    let mut by_day: std::collections::BTreeMap<i64, (i64, f32)> = std::collections::BTreeMap::new();

    for set in history {
        if set.exercise_id != exercise_id || set.set_kind == SetKind::Warmup {
            continue;
        }
        let Some(completed_at) = set.completed_at else {
            continue;
        };
        let (Some(w), Some(r)) = (set.actual_weight_lb, set.actual_reps) else {
            continue;
        };
        let e1rm = estimate_e1rm_epley(w, r, set.actual_rir.unwrap_or(2.0));
        if e1rm <= 0.0 {
            continue;
        }
        let day_bucket = completed_at.div_euclid(86_400);
        by_day
            .entry(day_bucket)
            .and_modify(|(ts, best)| {
                if completed_at > *ts {
                    *ts = completed_at;
                }
                if e1rm > *best {
                    *best = e1rm;
                }
            })
            .or_insert((completed_at, e1rm));
    }

    if by_day.is_empty() {
        return None;
    }

    let exposures: Vec<(i64, f32)> = by_day.into_values().collect();
    let best_e1rm_lb = exposures
        .iter()
        .map(|(_, e)| *e)
        .fold(0.0f32, f32::max);
    let &(last_performed_at, latest_e1rm_lb) = exposures.last()?;

    let window_start = now_epoch_sec - 30 * 86_400;
    let delta_30d_lb = if exposures.len() >= 2 && last_performed_at >= window_start {
        let in_window: Vec<(i64, f32)> = exposures
            .iter()
            .copied()
            .filter(|(ts, _)| *ts >= window_start && *ts <= now_epoch_sec)
            .collect();
        if in_window.len() >= 2 {
            Some(in_window.last().unwrap().1 - in_window.first().unwrap().1)
        } else {
            let prev = exposures[exposures.len() - 2].1;
            Some(latest_e1rm_lb - prev)
        }
    } else {
        None
    };

    let start_idx = exposures.len().saturating_sub(8);
    let points_lb = exposures[start_idx..].iter().map(|(_, e)| *e).collect();

    Some(ExerciseTrendSummary {
        exercise_id: exercise_id.to_string(),
        latest_e1rm_lb,
        best_e1rm_lb,
        delta_30d_lb,
        last_performed_at,
        points_lb,
    })
}
