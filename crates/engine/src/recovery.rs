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

/// Recency-weighted working e1RM estimate alongside all-time peak PR and
/// detraining re-acclimation metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkingE1rmEstimate {
    /// Recency-weighted e1RM after any detraining re-acclimation factor.
    pub working_e1rm_lb: f32,
    /// All-time best e1RM across `history` (preserved for PRs).
    pub all_time_pr_lb: f32,
    /// Days since most recent completed working set for this exercise.
    pub days_since_last_exposure: f32,
    /// Multiplier applied for detraining re-acclimation (`1.0` = none, `0.85..=1.0` when inactive > 14d).
    pub reacclimation_factor: f32,
    /// Human-readable double-progression cue (e.g., "Hit top of rep range last time → step load up if uncapped").
    pub progression_cue: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisoryKind {
    DeloadSuggested,
    Reacclimation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeloadSignal {
    pub kind: AdvisoryKind,
    pub headline: String,
    pub reason: String,
    pub affected_exercises: Vec<String>,
    pub days_inactive: Option<u16>,
}

#[derive(Debug, Clone, Copy)]
struct ExerciseExposure {
    day_bucket: i64,
    exp_ts: i64,
    exp_e1rm: f32,
    best_reps: u16,
    best_rir: Option<f32>,
    rir_sum: f32,
    set_count: u32,
}

impl ExerciseExposure {
    fn avg_rir(self) -> f32 {
        if self.set_count == 0 {
            2.0
        } else {
            self.rir_sum / (self.set_count as f32)
        }
    }
}

/// Deterministic, continuous, monotonically non-increasing detraining factor:
/// - `<= 14` days: `1.0` (no decay)
/// - `14..=21` days: linear `1.0 -> 0.95` (`-5%`)
/// - `21..=35` days: linear `0.95 -> 0.90` (`-10%`)
/// - `35..=49` days: linear `0.90 -> 0.85` (`-15%`)
/// - `> 49` days: clamped floor `0.85`
pub fn reacclimation_factor_for_days(days_off: f32) -> f32 {
    if !days_off.is_finite() || days_off <= 14.0 {
        1.0
    } else if days_off <= 21.0 {
        1.0 - 0.05 * ((days_off - 14.0) / 7.0)
    } else if days_off <= 35.0 {
        0.95 - 0.05 * ((days_off - 21.0) / 14.0)
    } else if days_off <= 49.0 {
        0.90 - 0.05 * ((days_off - 35.0) / 14.0)
    } else {
        0.85
    }
}

fn collect_exercise_exposures(exercise_id: &str, history: &[WorkoutSet]) -> Vec<ExerciseExposure> {
    let mut by_day: HashMap<i64, ExerciseExposure> = HashMap::new();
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
        if w <= 0.0 || r == 0 {
            continue;
        }
        let rir = set.actual_rir.unwrap_or(2.0);
        let e1rm = estimate_e1rm_epley(w, r, rir);
        if e1rm <= 0.0 {
            continue;
        }
        let day_bucket = completed_at.div_euclid(86_400);
        by_day
            .entry(day_bucket)
            .and_modify(|exp| {
                exp.exp_ts = exp.exp_ts.max(completed_at);
                exp.rir_sum += rir;
                exp.set_count += 1;
                if e1rm > exp.exp_e1rm
                    || ((e1rm - exp.exp_e1rm).abs() < 1e-4 && r > exp.best_reps)
                {
                    exp.exp_e1rm = e1rm;
                    exp.best_reps = r;
                    exp.best_rir = set.actual_rir;
                }
            })
            .or_insert(ExerciseExposure {
                day_bucket,
                exp_ts: completed_at,
                exp_e1rm: e1rm,
                best_reps: r,
                best_rir: set.actual_rir,
                rir_sum: rir,
                set_count: 1,
            });
    }

    let mut exposures: Vec<ExerciseExposure> = by_day.into_values().collect();
    exposures.sort_by(|a, b| {
        b.exp_ts
            .cmp(&a.exp_ts)
            .then_with(|| b.day_bucket.cmp(&a.day_bucket))
    });
    exposures
}

/// Computes the all-time best RIR-normalized e1RM for a specific exercise ID across all locations.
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

/// Computes a recency-weighted working e1RM estimate across the most recent up to 6 day-exposures,
/// preserving the all-time peak PR and applying bounded detraining re-acclimation after >14 days off.
pub fn working_exercise_e1rm(
    exercise_id: &str,
    history: &[WorkoutSet],
    now_epoch_sec: i64,
    rep_max_target: u16,
    target_rir: f32,
) -> Option<WorkingE1rmEstimate> {
    let exposures = collect_exercise_exposures(exercise_id, history);
    let newest = exposures.first()?;

    let all_time_pr_lb = exposures
        .iter()
        .map(|e| e.exp_e1rm)
        .fold(0.0f32, f32::max);

    let mut weighted_sum = 0.0f32;
    let mut weight_total = 0.0f32;
    for exp in exposures.iter().take(6) {
        let age_days = ((now_epoch_sec - exp.exp_ts).max(0) as f32) / 86_400.0;
        let w = (-age_days / 28.0).exp().max(0.15);
        weighted_sum += w * exp.exp_e1rm;
        weight_total += w;
    }
    let recency_e1rm = if weight_total > 0.0 {
        weighted_sum / weight_total
    } else {
        newest.exp_e1rm
    };

    let days_since_last_exposure = ((now_epoch_sec - newest.exp_ts).max(0) as f32) / 86_400.0;
    let reacclimation_factor = reacclimation_factor_for_days(days_since_last_exposure);
    let working_e1rm_lb = recency_e1rm * reacclimation_factor;

    let progression_cue = if days_since_last_exposure <= 14.0
        && newest.best_reps >= rep_max_target
        && newest.best_rir.unwrap_or(2.0) >= target_rir - 0.5
    {
        Some("Hit top of rep range last time → step load up if uncapped".into())
    } else {
        None
    };

    Some(WorkingE1rmEstimate {
        working_e1rm_lb,
        all_time_pr_lb,
        days_since_last_exposure,
        reacclimation_factor,
        progression_cue,
    })
}

/// Deterministic stall / fatigue-driven deload and detraining re-acclimation detector.
pub fn detect_deload_or_reacclimation(
    catalog: &ExerciseCatalog,
    recovery: &RecoverySnapshot,
    history: &[WorkoutSet],
    now_epoch_sec: i64,
) -> Option<DeloadSignal> {
    let newest_completed_ts = history
        .iter()
        .filter(|s| s.set_kind != SetKind::Warmup)
        .filter_map(|s| s.completed_at)
        .max()?;

    let age_sec = (now_epoch_sec - newest_completed_ts).max(0);
    let days_inactive = ((age_sec as f32) / 86_400.0).floor() as u16;
    if days_inactive >= 15 {
        let factor = reacclimation_factor_for_days((age_sec as f32) / 86_400.0);
        let pct = ((1.0 - factor) * 100.0).round().max(1.0) as u8;
        return Some(DeloadSignal {
            kind: AdvisoryKind::Reacclimation,
            headline: format!("RE-ACCLIMATION · {days_inactive} DAYS OFF"),
            reason: format!(
                "{days_inactive} days since last session · Working loads scaled −{pct}% for re-entry"
            ),
            affected_exercises: Vec::new(),
            days_inactive: Some(days_inactive),
        });
    }

    let cutoff_35d = now_epoch_sec - 35 * 86_400;
    let mut exercise_ids: Vec<&str> = history
        .iter()
        .filter(|s| {
            s.set_kind != SetKind::Warmup
                && s.completed_at.is_some_and(|ts| ts >= cutoff_35d)
                && s.actual_weight_lb.is_some_and(|w| w > 0.0)
                && s.actual_reps.is_some_and(|r| r > 0)
        })
        .map(|s| s.exercise_id.as_str())
        .collect();
    exercise_ids.sort_unstable();
    exercise_ids.dedup();

    let mut affected_exercises = Vec::new();
    for ex_id in exercise_ids {
        let exposures: Vec<ExerciseExposure> = collect_exercise_exposures(ex_id, history)
            .into_iter()
            .filter(|e| e.exp_ts >= cutoff_35d)
            .collect();
        if exposures.len() < 3 {
            continue;
        }
        let e0 = exposures[0];
        let e1 = exposures[1];
        let e2 = exposures[2];
        let consecutive_drop = e1.exp_e1rm < e2.exp_e1rm * 0.96 && e0.exp_e1rm < e1.exp_e1rm * 0.96;
        let best_of_3 = e0.exp_e1rm.max(e1.exp_e1rm).max(e2.exp_e1rm);
        let grinding_drop = e0.exp_e1rm < best_of_3 * 0.94 && e0.avg_rir() <= 1.0;

        if consecutive_drop || grinding_drop {
            let label = catalog
                .get(ex_id)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| ex_id.to_string());
            affected_exercises.push(label);
        }
    }

    affected_exercises.sort();
    let count = affected_exercises.len();
    if count >= 2 || (count >= 1 && recovery.systemic_readiness < 0.58) {
        let ready_pct = (recovery.systemic_readiness * 100.0).round() as u8;
        let lift_word = if count == 1 { "lift" } else { "lifts" };
        return Some(DeloadSignal {
            kind: AdvisoryKind::DeloadSuggested,
            headline: "DELOAD SUGGESTED".into(),
            reason: format!(
                "Recent e1RM dipped across {count} {lift_word} · Systemic readiness {ready_pct}%"
            ),
            affected_exercises,
            days_inactive: None,
        });
    }

    None
}
