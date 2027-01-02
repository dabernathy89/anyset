use std::collections::HashMap;

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    ExerciseCategory, ExerciseSpec, MuscleGroup, MuscleTarget, SetKind, WorkoutSet,
};
use serde::{Deserialize, Serialize};

/// Per-muscle readiness and rolling 7-day volume summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuscleStatus {
    pub muscle: MuscleGroup,
    /// `0.0` (completely fatigued) to `1.0` (fully recovered).
    pub readiness: f32,
    /// Fractional effective hard sets (`RIR <= 4`) completed today and in the previous six days.
    pub weekly_effective_sets: f32,
    /// Includes the extra sets for a priority muscle.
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
    /// Days in the weekly window that were mostly lifting.
    pub lifting_days_this_week: u8,
    /// Days in the weekly window that were mostly conditioning. A short finisher after lifting
    /// doesn't make a day count.
    pub conditioning_days_this_week: u8,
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

fn is_conditioning_set(ex: &ExerciseSpec, set: &WorkoutSet) -> bool {
    matches!(
        ex.category,
        ExerciseCategory::Cardio | ExerciseCategory::Plyometrics
    ) || matches!(set.set_kind, SetKind::Interval | SetKind::Station)
}

/// Whether a logged set earns fractional muscle volume: a strength set at RIR 4 or harder. Warm-ups,
/// myo-rep mini-bursts and conditioning work don't. `compute_recovery` and per-session volume both
/// use this, so a session's credited volume always matches what it adds to the weekly totals.
pub fn counts_toward_weekly_volume(ex: &ExerciseSpec, set: &WorkoutSet) -> bool {
    !matches!(set.set_kind, SetKind::Warmup | SetKind::MyoMini)
        && !is_conditioning_set(ex, set)
        && set.actual_rir.unwrap_or(2.0) <= 4.0
}

/// The most local fatigue that conditioning alone can add to a muscle.
const MAX_CONDITIONING_LOCAL_FATIGUE: f32 = 0.7;

/// Local fatigue from the minutes of conditioning a muscle has done. It works on the total, so five
/// 1-minute sets count the same as one 5-minute set, and levels off as the total grows.
fn conditioning_local_fatigue(minutes: f32) -> f32 {
    MAX_CONDITIONING_LOCAL_FATIGUE * (1.0 - (-minutes.max(0.0) / 20.0).exp())
}

/// Time one lifting set takes with its rest, for telling lifting days from conditioning days.
const MIN_PER_LIFTING_SET: f32 = 3.0;

fn conditioning_set_min(set: &WorkoutSet) -> f32 {
    set.actual_duration_sec.unwrap_or(180.0).max(0.0) / 60.0
}

/// Start of the weekly volume window: local midnight six days ago, so it covers today and the
/// previous six days. Counting calendar days keeps last week's workout on this weekday out, whatever
/// time it was done.
pub fn weekly_window_start(now_epoch_sec: i64, utc_offset_sec: i32) -> i64 {
    let offset = i64::from(utc_offset_sec);
    let local_day = (now_epoch_sec + offset).div_euclid(86_400);
    (local_day - 6) * 86_400 - offset
}

/// Computes local muscle readiness, effective sets for the current 7 calendar days (strictly per-set
/// via `set.exercise_id` for accurate mid-block swaps), and systemic readiness. Fatigue decays by
/// exact elapsed time, while `utc_offset_sec` sets where calendar days start.
pub fn compute_recovery(
    catalog: &ExerciseCatalog,
    targets: &[MuscleTarget],
    recent_sets: &[WorkoutSet],
    now_epoch_sec: i64,
    utc_offset_sec: i32,
) -> RecoverySnapshot {
    let target_map: HashMap<MuscleGroup, &MuscleTarget> =
        targets.iter().map(|t| (t.muscle, t)).collect();

    let mut weekly_sets: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut local_fatigue: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut conditioning_min: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut systemic_fatigue = 0.0f32;
    // Approximate minutes of lifting and of conditioning on each local day
    let mut minutes_by_day: HashMap<i64, (f32, f32)> = HashMap::new();

    let seven_days_sec = 7 * 24 * 3600;
    let week_start = weekly_window_start(now_epoch_sec, utc_offset_sec);

    for set in recent_sets {
        let Some(completed_at) = set.completed_at else {
            continue;
        };
        if set.set_kind == SetKind::Warmup {
            continue;
        }
        // A myo-rep round is one opening set plus its short-pause mini-bursts, logged as separate
        // rows. The opening set already credits the round, so bursts add no volume or fatigue.
        if set.set_kind == SetKind::MyoMini {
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

        if completed_at >= week_start {
            let day = minutes_by_day
                .entry(((completed_at - week_start) / 86_400).min(6))
                .or_default();
            if !is_conditioning_set(ex, set) {
                // Easy sets that don't count toward weekly volume don't make a lifting day either.
                if counts_toward_weekly_volume(ex, set) {
                    day.0 += MIN_PER_LIFTING_SET;
                }
            } else if ex.category != ExerciseCategory::Plyometrics || set.set_kind != SetKind::Working {
                day.1 += conditioning_set_min(set);
            }
        }

        // Conditioning / Cardio / Plyo sets contribute both systemic fatigue and local muscular fatigue
        if is_conditioning_set(ex, set) {
            let duration_min = conditioning_set_min(set);
            let rpe_mult = (set.actual_rpe.unwrap_or(7.5) / 8.0).clamp(0.5, 1.4);
            let sys_decay = (-age_hours / 30.0).exp();
            systemic_fatigue += 0.06 * duration_min.min(20.0) * rpe_mult * sys_decay;

            // A minute of sled, lunges, wall balls or jumps taxes muscle more than a minute of cardio.
            let intensity = if ex.category == ExerciseCategory::Cardio { 1.0 } else { 2.0 };
            for contrib in &ex.muscles {
                let rec_h = target_map
                    .get(&contrib.muscle)
                    .map(|t| t.recovery_hours)
                    .unwrap_or_else(|| contrib.muscle.default_recovery_hours());
                let decay = (-age_hours / (rec_h * 0.65)).exp();
                *conditioning_min.entry(contrib.muscle).or_insert(0.0) +=
                    duration_min * intensity * contrib.weight * rpe_mult * decay;
            }
            continue;
        }

        if !counts_toward_weekly_volume(ex, set) {
            continue;
        }
        let rir = set.actual_rir.unwrap_or(2.0);
        let proximity_mult = match rir {
            r if r <= 0.5 => 1.25,
            r if r <= 2.0 => 1.0,
            _ => 0.8,
        };

        let sys_decay = (-age_hours / 36.0).exp();
        systemic_fatigue += 0.03 * ex.fatigue_cost * proximity_mult * sys_decay;

        for contrib in &ex.muscles {
            if completed_at >= week_start {
                *weekly_sets.entry(contrib.muscle).or_insert(0.0) += contrib.weight;
            }

            let rec_h = target_map
                .get(&contrib.muscle)
                .map(|t| t.recovery_hours)
                .unwrap_or_else(|| contrib.muscle.default_recovery_hours());
            let decay = (-age_hours / (rec_h * 0.65)).exp();
            let fat = 0.16 * contrib.weight * ex.fatigue_cost * proximity_mult * decay;
            *local_fatigue.entry(contrib.muscle).or_insert(0.0) += fat;
        }
    }

    for (muscle, minutes) in conditioning_min {
        *local_fatigue.entry(muscle).or_insert(0.0) += conditioning_local_fatigue(minutes);
    }

    let mut muscles = HashMap::with_capacity(MuscleGroup::ALL.len());
    for mg in MuscleGroup::ALL {
        let tgt = target_map.get(&mg);
        let weekly_target = tgt.map(|t| t.effective_weekly_target_sets()).unwrap_or(10.0);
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

    let conditioning_days = minutes_by_day.values().filter(|(lift, cond)| cond > lift).count();
    let lifting_days =
        minutes_by_day.values().filter(|(lift, cond)| *lift > 0.0 && lift >= cond).count();

    RecoverySnapshot {
        muscles,
        systemic_readiness: (1.0 - systemic_fatigue).clamp(0.15, 1.0),
        lifting_days_this_week: lifting_days as u8,
        conditioning_days_this_week: conditioning_days as u8,
    }
}

/// How far back from an exercise's latest session to look for its best recent set.
const RECENT_BEST_WINDOW_SEC: i64 = 28 * 86_400;

/// Current working strength for one exercise, alongside its all-time peak and any
/// post-layoff reduction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkingE1rmEstimate {
    /// `recent_best_e1rm_lb` after the re-acclimation factor.
    pub working_e1rm_lb: f32,
    /// Best e1RM in the 28 days up to the latest session of this exercise.
    pub recent_best_e1rm_lb: f32,
    /// All-time best e1RM across `history` (preserved for PRs).
    pub all_time_pr_lb: f32,
    /// Days since most recent completed working set for this exercise.
    pub days_since_last_exposure: f32,
    /// Multiplier applied for detraining re-acclimation (`1.0` = none, `0.85..=1.0` when inactive > 14d).
    pub reacclimation_factor: f32,
    /// Human-readable double-progression cue (e.g., "Hit top of rep range last time → step load up if uncapped").
    pub progression_cue: Option<String>,
}

impl WorkingE1rmEstimate {
    /// Whole-percent load reduction being applied, or `None` when there is none.
    pub fn reacclimation_pct(&self) -> Option<u8> {
        (self.reacclimation_factor < 0.999).then(|| reduction_pct(self.reacclimation_factor))
    }
}

fn reduction_pct(factor: f32) -> u8 {
    ((1.0 - factor) * 100.0).round().max(1.0) as u8
}

/// Shown when nothing has been trained for more than two weeks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReacclimationNotice {
    pub days_inactive: u16,
    pub load_reduction_pct: u8,
}

/// Best set of one exercise on one day.
#[derive(Debug, Clone, Copy)]
struct ExerciseExposure {
    exp_ts: i64,
    exp_e1rm: f32,
    best_reps: u16,
    best_rir: Option<f32>,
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

/// Groups an exercise's logged sets by day, newest first. Myo-rep mini-bursts are skipped: they are
/// rest-pause fragments of the opening set, not sets that show strength on their own.
fn collect_exercise_exposures<'a>(
    exercise_id: &str,
    history: impl IntoIterator<Item = &'a WorkoutSet>,
) -> Vec<ExerciseExposure> {
    let mut by_day: HashMap<i64, ExerciseExposure> = HashMap::new();
    for set in history {
        if set.exercise_id != exercise_id
            || matches!(set.set_kind, SetKind::Warmup | SetKind::MyoMini)
        {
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
                if e1rm > exp.exp_e1rm
                    || ((e1rm - exp.exp_e1rm).abs() < 1e-4 && r > exp.best_reps)
                {
                    exp.exp_e1rm = e1rm;
                    exp.best_reps = r;
                    exp.best_rir = set.actual_rir;
                }
            })
            .or_insert(ExerciseExposure {
                exp_ts: completed_at,
                exp_e1rm: e1rm,
                best_reps: r,
                best_rir: set.actual_rir,
            });
    }

    let mut exposures: Vec<ExerciseExposure> = by_day.into_values().collect();
    exposures.sort_by_key(|e| std::cmp::Reverse(e.exp_ts));
    exposures
}

/// Computes the all-time best RIR-normalized e1RM for a specific exercise ID across all locations.
pub fn best_exercise_e1rm_lb(exercise_id: &str, history: &[WorkoutSet]) -> Option<f32> {
    let mut best: Option<f32> = None;
    for set in history {
        if set.exercise_id != exercise_id
            || matches!(set.set_kind, SetKind::Warmup | SetKind::MyoMini)
        {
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

/// Estimates current working strength as the best e1RM in the 28 days up to the latest session, then
/// applies bounded detraining re-acclimation after >14 days off.
///
/// Best rather than average, so suggestions keep up with steady progress and one bad day doesn't
/// lower them. The window ends at the latest session rather than today, so a layoff never empties it.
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

    let recent_best_e1rm_lb = exposures
        .iter()
        .take_while(|e| newest.exp_ts - e.exp_ts <= RECENT_BEST_WINDOW_SEC)
        .map(|e| e.exp_e1rm)
        .fold(0.0f32, f32::max);

    let days_since_last_exposure = ((now_epoch_sec - newest.exp_ts).max(0) as f32) / 86_400.0;
    let reacclimation_factor = reacclimation_factor_for_days(days_since_last_exposure);
    let working_e1rm_lb = recent_best_e1rm_lb * reacclimation_factor;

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
        recent_best_e1rm_lb,
        all_time_pr_lb,
        days_since_last_exposure,
        reacclimation_factor,
        progression_cue,
    })
}

/// Reports a layoff when no exercise has been trained for 15 days or more.
pub fn detect_reacclimation(
    history: &[WorkoutSet],
    now_epoch_sec: i64,
) -> Option<ReacclimationNotice> {
    let newest_completed_ts = history
        .iter()
        .filter(|s| s.set_kind != SetKind::Warmup)
        .filter_map(|s| s.completed_at)
        .max()?;
    let days_off = ((now_epoch_sec - newest_completed_ts).max(0) as f32) / 86_400.0;
    (days_off >= 15.0).then(|| ReacclimationNotice {
        days_inactive: days_off as u16,
        load_reduction_pct: reduction_pct(reacclimation_factor_for_days(days_off)),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExerciseTrendSummary {
    pub exercise_id: String,
    pub latest_e1rm_lb: f32,
    pub best_e1rm_lb: f32,
    pub delta_30d_lb: Option<f32>,
    pub last_performed_at: i64,
    /// All days this exercise was trained, not just the ones in `points_lb`.
    pub session_count: usize,
    /// Chronological (oldest -> newest) best-set e1RM points for up to the last 8 training days.
    pub points_lb: Vec<f32>,
}

/// Summarizes an exercise's e1RM over time from its best set on each training day.
///
/// `delta_30d_lb` compares the latest day with the earliest one in the last 30 days, or with the
/// day before it when that is the only one in the window.
pub fn compute_exercise_trend<'a>(
    exercise_id: &str,
    history: impl IntoIterator<Item = &'a WorkoutSet>,
    now_epoch_sec: i64,
) -> Option<ExerciseTrendSummary> {
    // Newest first
    let exposures = collect_exercise_exposures(exercise_id, history);
    let latest = *exposures.first()?;
    let window_start = now_epoch_sec - 30 * 86_400;

    let delta_30d_lb = (latest.exp_ts >= window_start)
        .then(|| {
            exposures[1..]
                .iter()
                .take_while(|e| e.exp_ts >= window_start)
                .last()
                .or(exposures.get(1))
        })
        .flatten()
        .map(|baseline| latest.exp_e1rm - baseline.exp_e1rm);

    Some(ExerciseTrendSummary {
        exercise_id: exercise_id.to_string(),
        latest_e1rm_lb: latest.exp_e1rm,
        best_e1rm_lb: exposures.iter().map(|e| e.exp_e1rm).fold(0.0, f32::max),
        delta_30d_lb,
        last_performed_at: latest.exp_ts,
        session_count: exposures.len(),
        points_lb: exposures.iter().take(8).rev().map(|e| e.exp_e1rm).collect(),
    })
}
