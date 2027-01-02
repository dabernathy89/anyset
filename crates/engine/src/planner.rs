use std::collections::{HashMap, HashSet};

use anyset_catalog::{ExerciseCatalog, is_excluded_auto_pick_slug_or_name};
use anyset_domain::{
    AutoPickTier, ExerciseCategory, ExercisePreference, ExerciseSpec, ExecutionMode,
    LocationEquipment, MovementPattern, MuscleGroup, PreSetWarmupMode, SetKind, SplitKind,
    WorkoutSet,
};
use serde::{Deserialize, Serialize};

use crate::conditioning::{plan_conditioning_blocks, station_kind, typical_round_sec};
use crate::prescription::{
    PrescribedExercise, WarmupRampSet, calculate_feeler_warmup, calculate_warmup_ramp,
    prescribe_exercise,
};
use crate::schedule::{TrainingProfile, recommend_split};
use crate::recovery::{
    ReacclimationNotice, RecoverySnapshot, detect_reacclimation, working_exercise_e1rm,
};
use crate::starting_load::{guessed_start, starting_e1rm_lb, starts_unloaded, unloaded_start};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockRole {
    #[default]
    Main,
    PlyoPrimer,
    CardioFinisher,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedBlock {
    pub execution_mode: ExecutionMode,
    pub role: BlockRole,
    pub group_label: Option<String>,
    pub exercises: Vec<PrescribedExercise>,
    pub sets: u8,
    pub rest_between_sets_sec: u16,
    pub block_time_cap_sec: Option<u32>,
    pub work_interval_sec: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarmupMobilityDrill {
    pub exercise_id: String,
    pub name: String,
    pub prescription: String,
    pub cue: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedWorkout {
    pub recommended_split: SplitKind,
    pub chosen_split: SplitKind,
    pub target_duration_min: u16,
    pub estimated_duration_min: u16,
    pub warmup_min: u16,
    pub pre_set_warmup_min: u16,
    pub plyo_min: u16,
    pub cardio_min: u16,
    pub stretch_min: u16,
    pub plyo_note: Option<String>,
    pub reason_summary: String,
    pub warmup_drills: Vec<WarmupMobilityDrill>,
    pub warmup_ramp: Vec<WarmupRampSet>,
    pub blocks: Vec<PlannedBlock>,
    pub stretch_exercise_ids: Vec<String>,
    /// Set when the lifter is returning after a layoff and loads are reduced for re-entry.
    pub reacclimation_notice: Option<ReacclimationNotice>,
    /// Planned fractional working sets per muscle across all main lifting blocks.
    pub planned_muscle_sets: HashMap<MuscleGroup, f32>,
    /// Concise note shown when a long duration on a narrow split hit per-session volume caps
    /// rather than prescribing junk volume.
    pub volume_cap_note: Option<String>,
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
    pub include_pre_set_warmups: bool,
    pub pre_set_warmup_mode: PreSetWarmupMode,
    pub include_plyo: bool,
    pub include_cardio: bool,
    pub include_stretch: bool,
    pub allow_supersets: bool,
    pub default_target_rir: f32,
    pub rest_duration_scale: f32,
    pub exercise_preferences: &'a HashMap<String, ExercisePreference>,
    pub include_advanced_lifts: bool,
    /// Show automatic tempo pacing cues on high-rep sets (`15+` reps).
    pub show_high_rep_tempo_cues: bool,
    /// Skip the post-layoff load reduction ("Use Full Load").
    pub bypass_reacclimation: bool,
    pub now_epoch_sec: i64,
    /// The user's optional training days and goal, used to recommend a split.
    pub training_profile: TrainingProfile,
}

pub(crate) fn scaled_rest_sec(base_sec: u16, scale: f32) -> u16 {
    let scaled = (base_sec as f32) * scale.clamp(0.5, 1.75);
    let rounded = (scaled / 15.0).round() * 15.0;
    (rounded as u16).clamp(30, 300)
}

pub fn exercise_available(ex: &ExerciseSpec, location_equipment: &[LocationEquipment]) -> bool {
    ex.required_equipment().iter().all(|req| {
        location_equipment
            .iter()
            .any(|le| le.available && le.equipment_id == *req)
    })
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
        SplitKind::Conditioning | SplitKind::Custom => true,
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

fn split_short_name(split: SplitKind) -> &'static str {
    match split {
        SplitKind::Lower => "Lower",
        SplitKind::Upper => "Upper",
        SplitKind::FullBody => "Full Body",
        SplitKind::Push => "Push",
        SplitKind::Pull => "Pull",
        SplitKind::ArmsDelts => "Arms & Delts",
        SplitKind::ChestBack => "Chest & Back",
        SplitKind::Conditioning => "Conditioning",
        SplitKind::Custom => "Custom",
    }
}

fn muscle_short_label(m: MuscleGroup) -> &'static str {
    match m {
        MuscleGroup::Chest => "Chest",
        MuscleGroup::UpperBack => "Upper back",
        MuscleGroup::Lats => "Lats",
        MuscleGroup::FrontDelts => "Front delts",
        MuscleGroup::SideDelts => "Side delts",
        MuscleGroup::RearDelts => "Rear delts",
        MuscleGroup::Biceps => "Biceps",
        MuscleGroup::Triceps => "Triceps",
        MuscleGroup::Forearms => "Forearms",
        MuscleGroup::Quads => "Quads",
        MuscleGroup::Hamstrings => "Hamstrings",
        MuscleGroup::Glutes => "Glutes",
        MuscleGroup::Calves => "Calves",
        MuscleGroup::Adductors => "Adductors",
        MuscleGroup::Traps => "Traps",
        MuscleGroup::Abs => "Abs",
        MuscleGroup::Erectors => "Erectors",
        MuscleGroup::HipFlexors => "Hip flexors",
    }
}

fn muscle_be_verb(m: MuscleGroup) -> &'static str {
    match m {
        MuscleGroup::Chest | MuscleGroup::UpperBack => "is",
        _ => "are",
    }
}

/// Builds a concise, deterministic Field-Instrument rationale explaining why `chosen`
/// was recommended or how an override was adapted to current recovery.
pub fn build_reason_summary(
    recovery: &RecoverySnapshot,
    recommended: SplitKind,
    chosen: SplitKind,
) -> String {
    let split = split_short_name(chosen);

    if chosen == recommended {
        if chosen == SplitKind::Conditioning {
            return match recovery.conditioning_days_this_week {
                0 => "First conditioning day this week · Conditioning is due".to_string(),
                n => format!(
                    "{n} conditioning {} this week · Conditioning is due",
                    if n == 1 { "day" } else { "days" }
                ),
            };
        }
        if recovery.systemic_readiness < 0.55 {
            return format!(
                "Systemic fatigue is elevated · lighter {} session due",
                split.to_ascii_lowercase()
            );
        }
        let mut fresh: Vec<_> = recovery
            .muscles
            .values()
            .filter(|m| muscle_matches_split(m.muscle, chosen) && m.readiness >= 0.75)
            .collect();
        fresh.sort_by(|a, b| {
            b.due_score
                .total_cmp(&a.due_score)
                .then_with(|| b.readiness.total_cmp(&a.readiness))
                .then_with(|| a.muscle.cmp(&b.muscle))
        });

        return match fresh.as_slice() {
            [first, second, ..] => format!(
                "{} and {} are fresh · {split} is due",
                muscle_short_label(first.muscle),
                muscle_short_label(second.muscle).to_ascii_lowercase()
            ),
            [first] => format!(
                "{} {} fresh · {split} is due",
                muscle_short_label(first.muscle),
                muscle_be_verb(first.muscle)
            ),
            [] => format!("Balanced recovery across groups · {split} is due"),
        };
    }

    if chosen == SplitKind::Conditioning {
        return "Conditioning instead · Aerobic & station focus today".to_string();
    }
    if chosen == SplitKind::Custom {
        return "Custom workout · Built to your specification".to_string();
    }

    let mut tired: Vec<_> = recovery
        .muscles
        .values()
        .filter(|m| muscle_matches_split(m.muscle, chosen) && m.readiness < 0.55)
        .collect();
    tired.sort_by(|a, b| {
        a.readiness
            .total_cmp(&b.readiness)
            .then_with(|| a.muscle.cmp(&b.muscle))
    });

    if let Some(first_tired) = tired.first() {
        return format!(
            "{split} instead · {} {} still tired, so sets were trimmed",
            muscle_short_label(first_tired.muscle),
            muscle_be_verb(first_tired.muscle)
        );
    }

    let mut fresh: Vec<_> = recovery
        .muscles
        .values()
        .filter(|m| muscle_matches_split(m.muscle, chosen) && m.readiness >= 0.75)
        .collect();
    fresh.sort_by(|a, b| {
        b.due_score
            .total_cmp(&a.due_score)
            .then_with(|| b.readiness.total_cmp(&a.readiness))
            .then_with(|| a.muscle.cmp(&b.muscle))
    });

    match fresh.as_slice() {
        [first, second, ..] => format!(
            "{split} instead · {} & {} are ready to train",
            muscle_short_label(first.muscle),
            muscle_short_label(second.muscle).to_ascii_lowercase()
        ),
        [first] => format!(
            "{split} instead · {} {} ready to train",
            muscle_short_label(first.muscle),
            muscle_be_verb(first.muscle)
        ),
        [] => format!("{split} instead · Selected manually for today"),
    }
}

/// Absolute safety ceiling on fractional hard sets per muscle in a single session.
/// Normal planning targets 6.0–8.0 sets per muscle (`per_session_muscle_cap`).
pub const HARD_SESSION_MUSCLE_CAP: f32 = 10.0;

/// Per-session fractional hard-set cap per muscle group.
/// Large movers and specialized/high-target muscles allow up to 8.0 sets/session;
/// smaller or secondary groups cap at 6.0 sets/session (always `<= HARD_SESSION_MUSCLE_CAP`).
pub fn per_session_muscle_cap(muscle: MuscleGroup, recovery: &RecoverySnapshot) -> f32 {
    let is_large = matches!(
        muscle,
        MuscleGroup::Chest
            | MuscleGroup::Lats
            | MuscleGroup::UpperBack
            | MuscleGroup::Quads
            | MuscleGroup::Hamstrings
            | MuscleGroup::Glutes
    );
    let high_weekly_target = recovery
        .muscles
        .get(&muscle)
        .is_some_and(|m| m.weekly_target_sets >= 14.0 || m.due_score >= 16.0);
    let cap: f32 = if is_large || high_weekly_target {
        8.0
    } else {
        6.0
    };
    cap.min(HARD_SESSION_MUSCLE_CAP)
}

/// Remaining fractional hard sets allowed for `muscle` in this session when it is trained
/// directly (as a primary mover), respecting BOTH the per-session cap (`6.0..=8.0`, hard ceiling
/// `10.0`) and the remaining weekly target (`weekly_target_sets - weekly_effective_sets`).
///
/// Secondary (synergist) work is bounded by `per_session_muscle_cap` alone: a helper muscle that
/// already met its weekly target must not veto the exercise's primary muscle.
pub fn effective_session_muscle_cap(muscle: MuscleGroup, recovery: &RecoverySnapshot) -> f32 {
    let session_cap = per_session_muscle_cap(muscle, recovery);
    match recovery.muscles.get(&muscle) {
        Some(st) if st.weekly_target_sets > 0.0 => {
            let weekly_remaining = (st.weekly_target_sets - st.weekly_effective_sets).max(0.0);
            session_cap.min(weekly_remaining)
        }
        _ => session_cap,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CapBlockReason {
    None,
    SessionCap,
    WeeklyCap,
    Both,
}

impl CapBlockReason {
    fn merge(&mut self, other: Self) {
        *self = match (*self, other) {
            (Self::None, x) | (x, Self::None) => x,
            (a, b) if a == b => a,
            _ => Self::Both,
        };
    }
}

/// Contributions below this never block an exercise, so trace weights can't veto it.
const MEANINGFUL_CONTRIBUTION: f32 = 0.45;
/// Matches `ExerciseSpec::primary_muscles`.
const PRIMARY_CONTRIBUTION: f32 = 0.99;

/// Session cap for one muscle plus which limit produced it. The weekly target only applies when
/// the muscle is a primary mover; secondaries are held to the per-session cap alone.
fn muscle_cap_for_role(
    muscle: MuscleGroup,
    is_primary: bool,
    recovery: &RecoverySnapshot,
) -> (f32, CapBlockReason) {
    let session_cap = per_session_muscle_cap(muscle, recovery);
    if !is_primary {
        return (session_cap, CapBlockReason::SessionCap);
    }
    let cap = effective_session_muscle_cap(muscle, recovery);
    let weekly_remaining = recovery
        .muscles
        .get(&muscle)
        .filter(|st| st.weekly_target_sets > 0.0)
        .map(|st| (st.weekly_target_sets - st.weekly_effective_sets).max(0.0));
    let reason = match weekly_remaining {
        Some(wr) if (wr - session_cap).abs() <= 1e-3 => CapBlockReason::Both,
        Some(wr) if wr < session_cap => CapBlockReason::WeeklyCap,
        _ => CapBlockReason::SessionCap,
    };
    (cap, reason)
}

fn max_fitting_sets_under_cap(
    ex: &ExerciseSpec,
    desired_sets: u8,
    session_muscle_sets: &HashMap<MuscleGroup, f32>,
    recovery: &RecoverySnapshot,
) -> (u8, CapBlockReason) {
    let mut max_sets = desired_sets;
    let mut reason = CapBlockReason::None;
    for c in &ex.muscles {
        if c.weight < MEANINGFUL_CONTRIBUTION {
            continue;
        }
        let cur = session_muscle_sets.get(&c.muscle).copied().unwrap_or(0.0);
        let (cap, limited_by) =
            muscle_cap_for_role(c.muscle, c.weight >= PRIMARY_CONTRIBUTION, recovery);
        let remaining = (cap + 1e-3) - cur;
        let fit = if remaining <= 0.0 {
            0
        } else {
            (remaining / c.weight).floor().max(0.0) as u8
        };
        if fit < desired_sets {
            reason.merge(limited_by);
        }
        max_sets = max_sets.min(fit);
    }
    (max_sets, reason)
}

fn add_exercise_muscle_sets(
    ex: &ExerciseSpec,
    sets: u8,
    session_muscle_sets: &mut HashMap<MuscleGroup, f32>,
) {
    let sets_f = sets as f32;
    for c in &ex.muscles {
        *session_muscle_sets.entry(c.muscle).or_insert(0.0) += c.weight * sets_f;
    }
}

fn recompute_session_muscle_sets(
    catalog: &ExerciseCatalog,
    main_blocks: &[PlannedBlock],
) -> HashMap<MuscleGroup, f32> {
    let mut totals: HashMap<MuscleGroup, f32> = HashMap::new();
    for b in main_blocks {
        if b.role != BlockRole::Main || is_conditioning_mode(b.execution_mode) {
            continue;
        }
        let sets_f = b.sets as f32;
        for p in &b.exercises {
            if let Some(spec) = catalog.get(&p.exercise_id) {
                for c in &spec.muscles {
                    *totals.entry(c.muscle).or_insert(0.0) += c.weight * sets_f;
                }
            }
        }
    }
    totals
}

fn is_complementary_accessory(ex: &ExerciseSpec) -> bool {
    let mut has_primary = false;
    for m in ex.primary_muscles() {
        has_primary = true;
        if !matches!(
            m,
            MuscleGroup::Abs
                | MuscleGroup::Calves
                | MuscleGroup::RearDelts
                | MuscleGroup::Forearms
        ) {
            return false;
        }
    }
    has_primary
}
fn is_timed_cardio_equipment(eq: &str) -> bool {
    matches!(
        eq,
        "sled_turf" | "ski_erg" | "rower" | "treadmill" | "air_bike"
    )
}

fn conditioning_mode_for(ex: &ExerciseSpec) -> ExecutionMode {
    if is_timed_cardio_equipment(ex.primary_equipment.as_str()) {
        ExecutionMode::ForTime
    } else if ex.category == ExerciseCategory::Cardio
        || ex.category == ExerciseCategory::Plyometrics
        || matches!(
            ex.primary_equipment.as_str(),
            "wall_ball" | "sandbag" | "plyo_box"
        )
    {
        ExecutionMode::Interval
    } else {
        ExecutionMode::ForTime
    }
}

/// Accurate duration estimate (in minutes) for a materialized `PlannedBlock`, using explicit
/// time caps for `EMOM`/`AMRAP`/`ForTime` and work+rest intervals for `Interval` blocks.
pub fn estimate_block_min(block: &PlannedBlock) -> f32 {
    match block.execution_mode {
        ExecutionMode::Emom | ExecutionMode::Amrap => {
            if let Some(cap) = block.block_time_cap_sec {
                (cap as f32) / 60.0 + 0.5
            } else {
                (block.sets.max(1) as f32) + 0.5
            }
        }
        ExecutionMode::ForTime => {
            // Main blocks are full efforts. Finishers keep their own short budget.
            let round_sec = (block.role == BlockRole::Main)
                .then(|| block.exercises.first().and_then(|p| typical_round_sec(&p.exercise_id)))
                .flatten();
            if let Some(cap) = block.block_time_cap_sec {
                (cap as f32) / 60.0 + 0.5
            } else if let Some(work) = round_sec {
                (block.sets.max(1) as f32) * (work + block.rest_between_sets_sec as f32) / 60.0 + 0.75
            } else {
                estimate_block_min_for_mode(
                    block.execution_mode,
                    block.sets,
                    block.exercises.len().max(1),
                    block.rest_between_sets_sec,
                )
            }
        }
        ExecutionMode::Interval => {
            let work = block.work_interval_sec.unwrap_or(60) as f32;
            (block.sets.max(1) as f32) * (work + block.rest_between_sets_sec as f32) / 60.0 + 0.75
        }
        _ => estimate_block_min_for_mode(
            block.execution_mode,
            block.sets,
            block.exercises.len().max(1),
            block.rest_between_sets_sec,
        ),
    }
}

fn estimate_block_min_for_mode(
    mode: ExecutionMode,
    sets: u8,
    exercise_count: usize,
    rest_sec: u16,
) -> f32 {
    let per_exercise_work_sec = match mode {
        ExecutionMode::ForTime
        | ExecutionMode::Interval
        | ExecutionMode::Emom
        | ExecutionMode::Amrap
        | ExecutionMode::Circuit => 120.0,
        _ => 40.0,
    };
    let work_sec = per_exercise_work_sec * (exercise_count as f32);
    (sets as f32) * (work_sec + rest_sec as f32) / 60.0 + 0.75
}

fn average_muscle_readiness(recovery: &RecoverySnapshot, muscles: &[MuscleGroup]) -> f32 {
    if muscles.is_empty() {
        return 1.0;
    }
    let sum: f32 = muscles
        .iter()
        .map(|m| recovery.muscles.get(m).map(|s| s.readiness).unwrap_or(1.0))
        .sum();
    sum / (muscles.len() as f32)
}

fn plan_plyo_primer(
    catalog: &ExerciseCatalog,
    req: &PlanRequest<'_>,
    chosen_split: SplitKind,
) -> (Vec<PlannedBlock>, Option<String>) {
    let available_plyos: Vec<&ExerciseSpec> = catalog
        .all()
        .filter(|ex| {
            ex.category == ExerciseCategory::Plyometrics
                && req.exercise_preferences.get(&ex.id) != Some(&ExercisePreference::Excluded)
                && exercise_available(ex, req.location_equipment)
        })
        .collect();

    if available_plyos.is_empty() {
        return (
            Vec::new(),
            Some("No plyometrics exercises available for current gear".into()),
        );
    }

    if req.recovery.systemic_readiness < 0.48 {
        return (
            Vec::new(),
            Some("Plyo skipped — systemic/CNS readiness is low".into()),
        );
    }

    let lower_readiness = average_muscle_readiness(
        req.recovery,
        &[
            MuscleGroup::Quads,
            MuscleGroup::Hamstrings,
            MuscleGroup::Glutes,
            MuscleGroup::Calves,
        ],
    );

    let mut scored: Vec<(&ExerciseSpec, f32)> = available_plyos
        .into_iter()
        .filter(|ex| {
            let primaries: Vec<MuscleGroup> = ex.primary_muscles().collect();
            let min_primary_ready = primaries
                .iter()
                .filter_map(|m| req.recovery.muscles.get(m).map(|s| s.readiness))
                .fold(1.0f32, f32::min);
            if min_primary_ready < 0.50 {
                return false;
            }
            let is_lower_plyo = primaries.iter().any(|m| m.is_lower());
            if is_lower_plyo && lower_readiness < 0.50 {
                return false;
            }
            true
        })
        .map(|ex| {
            let primaries: Vec<MuscleGroup> = ex.primary_muscles().collect();
            let readiness = average_muscle_readiness(req.recovery, &primaries);
            let split_bias = if primaries.iter().any(|m| muscle_matches_split(*m, chosen_split)) {
                1.8
            } else {
                1.0
            };
            let eq_bonus = if matches!(
                ex.primary_equipment.as_str(),
                "plyo_box" | "wall_ball" | "kettlebells" | "sandbag"
            ) {
                1.25
            } else {
                1.0
            };
            (ex, readiness * split_bias * eq_bonus)
        })
        .collect();

    if scored.is_empty() {
        return (
            Vec::new(),
            Some("Plyo skipped — target muscles need recovery before high-impact work".into()),
        );
    }

    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

    let plyo_budget = match req.target_duration_min {
        0..=24 => 5.5,
        25..=52 => 7.0,
        _ => 8.5,
    };
    let max_plyo_count = if req.recovery.systemic_readiness < 0.65 || req.target_duration_min <= 52 {
        1
    } else {
        2
    };
    let default_sets: u8 = if req.recovery.systemic_readiness < 0.65 || req.target_duration_min <= 30
    {
        2
    } else if max_plyo_count == 2 && scored.len() >= 2 {
        2
    } else {
        3
    };

    let mut out = Vec::new();
    let mut used_min = 0.0f32;
    for (ex, _) in scored {
        if out.len() >= max_plyo_count {
            break;
        }
        let rest_sec = ex.default_rest_sec.clamp(45, 75);
        let cost = estimate_block_min_for_mode(ExecutionMode::Sequential, default_sets, 1, rest_sec);
        if used_min + cost <= plyo_budget + 1.0 || out.is_empty() {
            let mut presc = prescribe_for_history(
                catalog,
                ex,
                req.location_equipment,
                req.history,
                req.default_target_rir,
                req.now_epoch_sec,
                req.bypass_reacclimation,
            );
            // Keep plyo primer sets crisp and explosive rather than high-rep fatigue work
            presc.reps_min = ex.default_rep_min.clamp(4, 10);
            presc.reps_max = ex.default_rep_max.clamp(presc.reps_min, 12);
            presc.use_myo_reps = false;
            used_min += cost;
            out.push(PlannedBlock {
                execution_mode: ExecutionMode::Sequential,
                role: BlockRole::PlyoPrimer,
                group_label: None,
                exercises: vec![presc],
                sets: default_sets,
                rest_between_sets_sec: rest_sec,
                block_time_cap_sec: None,
                work_interval_sec: None,
            });
        }
    }

    (out, None)
}

fn plan_cardio_finisher(
    catalog: &ExerciseCatalog,
    req: &PlanRequest<'_>,
    chosen_split: SplitKind,
    exclude_ids: &HashSet<String>,
) -> Vec<PlannedBlock> {
    let mut scored: Vec<(&ExerciseSpec, f32)> = catalog
        .all()
        .filter(|ex| {
            !exclude_ids.contains(&ex.id)
                && req.exercise_preferences.get(&ex.id) != Some(&ExercisePreference::Excluded)
                && exercise_available(ex, req.location_equipment)
                && (ex.category == ExerciseCategory::Cardio
                    || matches!(
                        ex.primary_equipment.as_str(),
                        "sled_turf"
                            | "ski_erg"
                            | "rower"
                            | "air_bike"
                            | "treadmill"
                            | "wall_ball"
                            | "sandbag"
                    ))
        })
        .map(|ex| {
            let primaries: Vec<MuscleGroup> = ex.primary_muscles().collect();
            let readiness = if primaries.is_empty() {
                0.85
            } else {
                average_muscle_readiness(req.recovery, &primaries)
            };
            let eq_bonus = if matches!(
                ex.primary_equipment.as_str(),
                "treadmill" | "rower" | "ski_erg" | "air_bike" | "sled_turf"
            ) {
                2.2
            } else if matches!(ex.primary_equipment.as_str(), "wall_ball" | "sandbag") {
                1.7
            } else {
                1.0
            };
            let cat_bonus = if ex.category == ExerciseCategory::Cardio {
                1.3
            } else {
                1.0
            };
            // On Lower days, slightly prefer ergs/bike/run over sled if quads are already moderately taxed
            let lower_sled_adj = if chosen_split == SplitKind::Lower
                && ex.primary_equipment == "sled_turf"
                && readiness < 0.75
            {
                0.75
            } else {
                1.0
            };
            (ex, readiness * eq_bonus * cat_bonus * lower_sled_adj)
        })
        .collect();

    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

    let (cardio_budget, max_blocks, rounds_per_block): (f32, usize, u8) =
        match req.target_duration_min {
            0..=24 => (7.5, 1, 2),
            25..=37 => (9.0, 1, 2),
            38..=52 => (10.5, 1, 3),
            53..=67 => (12.0, 2, 2),
            _ => (13.0, 2, 2),
        };

    let mut out = Vec::new();
    let mut used_min = 0.0f32;
    let mut used_eq: HashSet<&str> = HashSet::new();

    for (ex, _) in scored {
        if out.len() >= max_blocks {
            break;
        }
        // Prefer distinct modalities when picking 2 finisher blocks
        if !out.is_empty() && ex.primary_equipment != "none" && used_eq.contains(ex.primary_equipment.as_str()) {
            continue;
        }
        let mode = conditioning_mode_for(ex);
        let rest_sec = ex.default_rest_sec.clamp(45, 75);
        let sets = if max_blocks == 2 && out.is_empty() {
            rounds_per_block
        } else {
            rounds_per_block
        };
        let cost = estimate_block_min_for_mode(mode, sets, 1, rest_sec);
        if used_min + cost <= cardio_budget + 1.5 || out.is_empty() {
            let mut presc = prescribe_for_history(
                catalog,
                ex,
                req.location_equipment,
                req.history,
                req.default_target_rir,
                req.now_epoch_sec,
                req.bypass_reacclimation,
            );
            presc.use_myo_reps = false;
            used_min += cost;
            used_eq.insert(ex.primary_equipment.as_str());
            out.push(PlannedBlock {
                execution_mode: mode,
                role: BlockRole::CardioFinisher,
                group_label: None,
                exercises: vec![presc],
                sets,
                rest_between_sets_sec: rest_sec,
                block_time_cap_sec: match mode {
                    ExecutionMode::Amrap => Some(600),
                    ExecutionMode::Emom => Some((sets as u32) * 60),
                    _ => None,
                },
                work_interval_sec: (mode == ExecutionMode::Interval).then_some(60),
            });
        }
    }

    // If only 1 block was chosen on a 60-75m session, bump it to 3 rounds so it fills ~10m
    if out.len() == 1 && req.target_duration_min >= 53 && out[0].sets < 3 {
        out[0].sets = 3;
    }

    out
}

/// Whether two lifts can share a superset without one tiring the other. Leg extensions and leg curls
/// are the only squat and hinge pattern lifts that qualify, since both are isolation work.
fn can_superset(a: &ExerciseSpec, b: &ExerciseSpec) -> bool {
    use MovementPattern::{Hinge, Squat};
    let isolation_legs = !a.is_compound
        && !b.is_compound
        && matches!((a.pattern, b.pattern), (Squat, Hinge) | (Hinge, Squat));
    isolation_legs || a.pattern.antagonist() == Some(b.pattern)
}

/// Synthesizes a ready-to-run workout matching location equipment, caps, time budget,
/// recovery state, and optional split override ("Recommend, Never Force").
pub fn plan_workout(catalog: &ExerciseCatalog, req: &PlanRequest<'_>) -> PlannedWorkout {
    let due = recommend_split(req.recovery, &req.training_profile);
    let first = plan_split(catalog, req, due, due);
    let recommended = if fills_its_split(catalog, &first, req.target_duration_min) {
        first
    } else {
        best_alternative(catalog, req, first)
    };
    match req.split_override {
        Some(split) if split != recommended.chosen_split => {
            plan_split(catalog, req, recommended.recommended_split, split)
        }
        _ => recommended,
    }
}

/// Main sets that train the plan's own split, and all main sets.
fn split_set_counts(catalog: &ExerciseCatalog, plan: &PlannedWorkout) -> (u32, u32) {
    let (mut inside, mut all) = (0, 0);
    for b in plan.blocks.iter().filter(|b| b.role == BlockRole::Main) {
        for ex in b.exercises.iter().filter_map(|p| catalog.get(&p.exercise_id)) {
            all += u32::from(b.sets);
            if ex.primary_muscles().any(|m| muscle_matches_split(m, plan.chosen_split)) {
                inside += u32::from(b.sets);
            }
        }
    }
    (inside, all)
}

/// Session length a single split can usually fill. Time beyond it goes to other muscles.
const SPLIT_MINUTES: u16 = 60;
/// Main sets for its own muscles that make a split worth one of those longer sessions.
const FULL_SPLIT_SETS: u32 = 12;

/// Whether a recommended split has enough work left this week to be worth a session: mostly its own
/// muscles, and not far shorter than requested. Full Body and Conditioning always qualify.
fn fills_its_split(catalog: &ExerciseCatalog, plan: &PlannedWorkout, minutes: u16) -> bool {
    if matches!(plan.chosen_split, SplitKind::FullBody | SplitKind::Conditioning) {
        return true;
    }
    let (inside, all) = split_set_counts(catalog, plan);
    let mostly_inside =
        inside * 2 > all || (minutes > SPLIT_MINUTES && inside >= FULL_SPLIT_SETS);
    let enough_min = 0.7 * f32::from(minutes.min(SPLIT_MINUTES));
    mostly_inside && f32::from(plan.estimated_duration_min) >= enough_min
}

/// Muscles below this readiness don't count as a reason to recommend a different split.
const RECOVERED_READINESS: f32 = 0.5;
/// How many more useful sets another split needs before it replaces the one most due.
const MIN_EXTRA_SETS: u32 = 4;

/// Main sets that train at least one recovered muscle of the plan's own split.
fn recovered_split_sets(
    catalog: &ExerciseCatalog,
    recovery: &RecoverySnapshot,
    plan: &PlannedWorkout,
) -> u32 {
    let recovered =
        |m| recovery.muscles.get(&m).is_none_or(|s| s.readiness >= RECOVERED_READINESS);
    plan.blocks
        .iter()
        .filter(|b| b.role == BlockRole::Main)
        .flat_map(|b| b.exercises.iter().map(|p| (u32::from(b.sets), p)))
        .filter(|(_, p)| {
            catalog.get(&p.exercise_id).is_some_and(|ex| {
                ex.primary_muscles()
                    .any(|m| muscle_matches_split(m, plan.chosen_split) && recovered(m))
            })
        })
        .map(|(sets, _)| sets)
        .sum()
}

/// The most due split can be one this gym can't train further, for example quads with no leg
/// extension once glutes have hit their weekly target. Recommends whichever split has the most useful
/// work instead.
fn best_alternative(
    catalog: &ExerciseCatalog,
    req: &PlanRequest<'_>,
    first: PlannedWorkout,
) -> PlannedWorkout {
    let mut best_sets = recovered_split_sets(catalog, req.recovery, &first);
    let mut best = first;
    for split in [SplitKind::Lower, SplitKind::Upper, SplitKind::FullBody] {
        if split == best.chosen_split {
            continue;
        }
        let plan = plan_split(catalog, req, split, split);
        let sets = recovered_split_sets(catalog, req.recovery, &plan);
        // With nothing left to train this week, Full Body is the honest label for the empty day.
        if sets >= best_sets + MIN_EXTRA_SETS || (best_sets == 0 && split == SplitKind::FullBody) {
            (best, best_sets) = (plan, sets);
        }
    }
    best
}

fn plan_split(
    catalog: &ExerciseCatalog,
    req: &PlanRequest<'_>,
    recommended_split: SplitKind,
    chosen_split: SplitKind,
) -> PlannedWorkout {

    let warmup_min_f = if req.include_warmup {
        if req.include_pre_set_warmups { 3.0 } else { 6.0 }
    } else {
        0.0
    };
    let pre_set_reserve_f = if req.include_pre_set_warmups {
        match req.pre_set_warmup_mode {
            PreSetWarmupMode::SmartPerLift => 4.0,
            PreSetWarmupMode::PerMovementPattern => 3.0,
        }
    } else {
        0.0
    };
    let stretch_min_f = if req.include_stretch { 5.0 } else { 0.0 };

    let total_work_min = |blks: &[PlannedBlock]| -> f32 {
        blks.iter()
            .map(|b| {
                estimate_block_min_for_mode(
                    b.execution_mode,
                    b.sets,
                    b.exercises.len(),
                    b.rest_between_sets_sec,
                )
            })
            .sum()
    };

    // Optional Plyo Primer (before main lifting while CNS is fresh) and
    // Cardio / Conditioning Finisher (after lifting) for non-Conditioning splits.
    let (plyo_blocks, plyo_note) = if req.include_plyo && chosen_split != SplitKind::Conditioning {
        plan_plyo_primer(catalog, req, chosen_split)
    } else {
        (Vec::new(), None)
    };

    let plyo_ids: HashSet<String> = plyo_blocks
        .iter()
        .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.clone()))
        .collect();

    let cardio_blocks = if req.include_cardio && chosen_split != SplitKind::Conditioning {
        plan_cardio_finisher(catalog, req, chosen_split, &plyo_ids)
    } else {
        Vec::new()
    };

    let reserved_ids: HashSet<String> = plyo_ids
        .into_iter()
        .chain(
            cardio_blocks
                .iter()
                .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.clone())),
        )
        .collect();

    let plyo_est = total_work_min(&plyo_blocks);
    let cardio_est = total_work_min(&cardio_blocks);
    let work_budget = (req.target_duration_min as f32
        - warmup_min_f
        - pre_set_reserve_f
        - stretch_min_f
        - plyo_est
        - cardio_est)
        .max(8.0);
    let effective_main_min = (req.target_duration_min as f32 - plyo_est - cardio_est)
        .round()
        .max(15.0) as u16;

    // Build recent history lookups for 6-8 week staple compound stability and accessory rotation.
    let mut last_used_by_ex: HashMap<&str, i64> = HashMap::new();
    let mut newest_acc_by_pattern: HashMap<MovementPattern, (&str, i64)> = HashMap::new();
    for ws in req.history {
        let Some(ts) = ws.completed_at else {
            continue;
        };
        if ws.set_kind == SetKind::Warmup || ts > req.now_epoch_sec {
            continue;
        }
        let age_sec = req.now_epoch_sec - ts;
        if age_sec > 56 * 86_400 {
            continue;
        }
        last_used_by_ex
            .entry(ws.exercise_id.as_str())
            .and_modify(|prev| {
                if ts > *prev {
                    *prev = ts;
                }
            })
            .or_insert(ts);

        if age_sec <= 10 * 86_400 {
            if let Some(ex) = catalog.get(&ws.exercise_id) {
                if !ex.is_compound {
                    newest_acc_by_pattern
                        .entry(ex.pattern)
                        .and_modify(|prev| {
                            if ts > prev.1 {
                                *prev = (ws.exercise_id.as_str(), ts);
                            }
                        })
                        .or_insert((ws.exercise_id.as_str(), ts));
                }
            }
        }
    }

    let auto_pick_eligible = |ex: &ExerciseSpec, allow_fallback: bool| -> bool {
        let pref = req.exercise_preferences.get(&ex.id).copied();
        if pref == Some(ExercisePreference::Excluded) {
            return false;
        }
        let tier_ok = ex.auto_pick_tier == AutoPickTier::Mainstream
            || (req.include_advanced_lifts && ex.auto_pick_tier == AutoPickTier::Advanced)
            // A favorite conditioning station belongs on Conditioning days, not among the lifts.
            || (pref == Some(ExercisePreference::Favorite) && station_kind(catalog, ex).is_none());
        if !tier_ok {
            if !allow_fallback {
                return false;
            }
            if is_excluded_auto_pick_slug_or_name(&ex.id, &ex.name) {
                return false;
            }
        }
        true
    };

    let pref_and_rotation_mult = |ex: &ExerciseSpec| -> f32 {
        let pref = req.exercise_preferences.get(&ex.id).copied();
        let pref_mult = match pref {
            Some(ExercisePreference::Favorite) => 1.65,
            Some(ExercisePreference::Disliked) => 0.45,
            _ => 1.0,
        };
        // 6-8 week staple compound stability vs. accessory-only rotation
        let rotation_mult = if ex.is_compound {
            if last_used_by_ex.contains_key(ex.id.as_str())
                && pref != Some(ExercisePreference::Disliked)
            {
                1.22
            } else {
                1.0
            }
        } else if pref != Some(ExercisePreference::Favorite)
            && newest_acc_by_pattern
                .get(&ex.pattern)
                .is_some_and(|(newest_id, _)| *newest_id == ex.id.as_str())
        {
            0.72
        } else {
            1.0
        };
        pref_mult * rotation_mult
    };

    let collect_candidates = |allow_fallback: bool| -> Vec<(&ExerciseSpec, f32)> {
        let mut out: Vec<(&ExerciseSpec, f32)> = catalog
            .all()
            .filter(|ex| {
                if reserved_ids.contains(&ex.id) {
                    return false;
                }
                if req.exercise_preferences.get(&ex.id) == Some(&ExercisePreference::Excluded) {
                    return false;
                }
                // Gate automatic strength picks to curated Mainstream allowlist
                // (+ opt-in Advanced + user-Favorited exercises).
                ex.category == ExerciseCategory::Strength
                    && auto_pick_eligible(ex, allow_fallback)
                    && exercise_available(ex, req.location_equipment)
                    && ex
                        .primary_muscles()
                        .any(|m| muscle_matches_split(m, chosen_split))
            })
            .map(|ex| {
                let muscle_score: f32 = if ex.muscles.is_empty() {
                    5.0
                } else {
                    ex.muscles
                        .iter()
                        .filter(|c| muscle_matches_split(c.muscle, chosen_split))
                        .map(|c| {
                            let st = req.recovery.muscles.get(&c.muscle);
                            let due = st.map(|s| s.due_score).unwrap_or(5.0);
                            let ready = st.map(|s| s.readiness).unwrap_or(0.8);
                            c.weight * (due + 2.0 * ready)
                        })
                        .sum()
                };
                let compound_bonus = if ex.is_compound { 1.35 } else { 1.0 };
                let curated_bonus = if !ex.cap_escalation_chain.is_empty() { 1.15 } else { 1.0 };
                (
                    ex,
                    muscle_score
                        * compound_bonus
                        * curated_bonus
                        * pref_and_rotation_mult(ex),
                )
            })
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));
        out
    };

    // Primary pass uses curated Mainstream (+ opt-in Advanced + Favorites).
    // Safety fallback only engages if a sparse gym yields zero mainstream candidates.
    // Conditioning workouts are built separately by `plan_conditioning_blocks`.
    let is_conditioning = chosen_split == SplitKind::Conditioning;
    let mut candidates = Vec::new();
    if !is_conditioning {
        candidates = collect_candidates(false);
        if candidates.is_empty() {
            candidates = collect_candidates(true);
        }
    }

    // Scale exercise count and per-muscle cap cleanly with the remaining main time budget
    let max_exercises: usize = match effective_main_min {
        0..=24 => 3,
        25..=37 => 5,
        38..=52 => 7,
        53..=67 => 9,
        _ => 11,
    };
    let max_per_muscle: usize = match effective_main_min {
        0..=37 => 2,
        38..=59 => 3,
        _ if chosen_split == SplitKind::Lower => 5,
        _ => 4,
    };
    let base_sets_for = |ex: &ExerciseSpec| -> u8 {
        let s = adjusted_sets_for_fatigue(ex, req.recovery);
        if effective_main_min <= 24 {
            s.min(2)
        } else if effective_main_min <= 34 {
            s.min(3)
        } else {
            s
        }
    };

    // Two-pass greedy selection (+ Pass 3 undertrained muscle fill when capped):
    // Pass 1 guarantees movement-pattern diversity first (never stalls on 2-3 pattern splits like Lower/Push).
    // Pass 2 fills remaining time budget with complementary variations & accessories.
    // Pass 3 fills leftover budget with recovered, undertrained muscles (first low-fatigue accessories like
    //        abs/calves/rear delts/forearms, then any recovered undertrained strength muscle if still open)
    //        rather than exceeding per-session caps (6–8 target, hard stop 10) or weekly targets.
    let enforce_volume_cap = !is_conditioning;
    let mut chosen: Vec<&ExerciseSpec> = Vec::new();
    let mut chosen_sets: Vec<u8> = Vec::new();
    let mut chosen_ids: HashSet<&str> = HashSet::new();
    let mut used_patterns = HashSet::new();
    let mut muscle_hits: HashMap<MuscleGroup, usize> = HashMap::new();
    let mut session_muscle_sets: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut cap_reason = CapBlockReason::None;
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

            let desired_sets = base_sets_for(ex);
            let (sets, reason) = max_fitting_sets_under_cap(
                ex,
                desired_sets,
                &session_muscle_sets,
                req.recovery,
            );
            cap_reason.merge(reason);
            if sets < 2 {
                continue;
            }

            let rest_sec = scaled_rest_sec(ex.default_rest_sec, req.rest_duration_scale);
            let cost = estimate_block_min_for_mode(ExecutionMode::Sequential, sets, 1, rest_sec);
            if used_min + cost <= work_budget + 2.0 || chosen.is_empty() {
                used_min += cost;
                used_patterns.insert(ex.pattern);
                chosen_ids.insert(ex.id.as_str());
                for m in ex.primary_muscles() {
                    *muscle_hits.entry(m).or_insert(0) += 1;
                }
                add_exercise_muscle_sets(ex, sets, &mut session_muscle_sets);
                chosen.push(*ex);
                chosen_sets.push(sets);
            }
        }
    }

    // Pass 3: Undertrained muscle fill when split muscles hit session or weekly caps
    // and substantial budget (>= 8 min) remains (or split had zero eligible exercises left).
    if enforce_volume_cap
        && cap_reason != CapBlockReason::None
        && (chosen.is_empty() || (work_budget - used_min >= 8.0 && chosen.len() < max_exercises))
    {
        for tier in 0..2 {
            if tier == 1 && !chosen.is_empty() && work_budget - used_min < 12.0 {
                break;
            }
            let min_ready = if tier == 0 { 0.65 } else { 0.70 };
            let mut acc_candidates: Vec<(&ExerciseSpec, f32)> = catalog
                .all()
                .filter(|ex| {
                    if reserved_ids.contains(&ex.id)
                        || chosen_ids.contains(ex.id.as_str())
                        || ex.category != ExerciseCategory::Strength
                        || !auto_pick_eligible(ex, false)
                        || !exercise_available(ex, req.location_equipment)
                    {
                        return false;
                    }
                    if tier == 0 && !is_complementary_accessory(ex) {
                        return false;
                    }
                    let mut has_primary = false;
                    let all_ready_and_undertrained = ex.primary_muscles().all(|m| {
                        has_primary = true;
                        match req.recovery.muscles.get(&m) {
                            Some(st) => {
                                let undertrained = st.weekly_target_sets <= 0.0
                                    || st.weekly_effective_sets < st.weekly_target_sets;
                                st.readiness >= min_ready && undertrained
                            }
                            None => true,
                        }
                    });
                    has_primary && all_ready_and_undertrained
                })
                .map(|ex| {
                    let score: f32 = ex
                        .primary_muscles()
                        .map(|m| {
                            let st = req.recovery.muscles.get(&m);
                            let remaining_ratio = st
                                .filter(|s| s.weekly_target_sets > 0.0)
                                .map(|s| {
                                    ((s.weekly_target_sets - s.weekly_effective_sets)
                                        / s.weekly_target_sets)
                                        .max(0.0)
                                })
                                .unwrap_or(1.0);
                            let due = st.map(|s| s.due_score).unwrap_or(5.0);
                            let ready = st.map(|s| s.readiness).unwrap_or(0.8);
                            due * (0.5 + remaining_ratio) + 2.0 * ready
                        })
                        .sum();
                    let compound_bonus = if tier == 1 && ex.is_compound { 1.25 } else { 1.0 };
                    (ex, score * compound_bonus * pref_and_rotation_mult(ex))
                })
                .collect();

            acc_candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

            for (ex, _) in acc_candidates {
                if chosen.len() >= max_exercises || (!chosen.is_empty() && work_budget - used_min < 2.5)
                {
                    break;
                }
                let primary_overused = ex
                    .primary_muscles()
                    .any(|m| muscle_hits.get(&m).copied().unwrap_or(0) >= max_per_muscle);
                if primary_overused {
                    continue;
                }
                let desired_sets = base_sets_for(ex);
                let (allowed, _) = max_fitting_sets_under_cap(
                    ex,
                    desired_sets,
                    &session_muscle_sets,
                    req.recovery,
                );
                if allowed < 2 {
                    continue;
                }
                let rest_sec = scaled_rest_sec(ex.default_rest_sec, req.rest_duration_scale);
                let cost = estimate_block_min_for_mode(
                    ExecutionMode::Sequential,
                    allowed,
                    1,
                    rest_sec,
                );
                if used_min + cost <= work_budget + 2.0 || chosen.is_empty() {
                    used_min += cost;
                    used_patterns.insert(ex.pattern);
                    chosen_ids.insert(ex.id.as_str());
                    for m in ex.primary_muscles() {
                        *muscle_hits.entry(m).or_insert(0) += 1;
                    }
                    add_exercise_muscle_sets(ex, allowed, &mut session_muscle_sets);
                    chosen.push(ex);
                    chosen_sets.push(allowed);
                }
            }
        }
    }

    // Build prescribed main blocks (pairing an antagonist superset if enabled)
    let mut main_blocks: Vec<PlannedBlock> = if is_conditioning {
        plan_conditioning_blocks(catalog, req, work_budget)
    } else {
        Vec::new()
    };
    let mut paired = vec![false; chosen.len()];
    let mut superset_idx = 0usize;

    for idx in 0..chosen.len() {
        if paired[idx] {
            continue;
        }
        let ex_a = chosen[idx];
        let presc_a = prescribe_for_history(
            catalog,
            ex_a,
            req.location_equipment,
            req.history,
            req.default_target_rir,
            req.now_epoch_sec,
            req.bypass_reacclimation,
        );
        let sets_a = chosen_sets[idx];

        // Pair antagonist superset for slots after the primary opener when allowed
        let partner = if req.allow_supersets && idx > 0 {
            ((idx + 1)..chosen.len()).find(|&j| !paired[j] && can_superset(ex_a, chosen[j]))
        } else {
            None
        };

        if let Some(j) = partner {
            paired[idx] = true;
            paired[j] = true;
            let ex_b = chosen[j];
            let presc_b = prescribe_for_history(
                catalog,
                ex_b,
                req.location_equipment,
                req.history,
                req.default_target_rir,
                req.now_epoch_sec,
                req.bypass_reacclimation,
            );
            let label = ((b'A' + (superset_idx as u8)) as char).to_string();
            superset_idx += 1;
            main_blocks.push(PlannedBlock {
                execution_mode: ExecutionMode::Superset,
                role: BlockRole::Main,
                group_label: Some(label),
                exercises: vec![presc_a, presc_b],
                sets: sets_a.min(chosen_sets[j]).min(3),
                rest_between_sets_sec: scaled_rest_sec(90, req.rest_duration_scale),
                block_time_cap_sec: None,
                work_interval_sec: None,
            });
        } else {
            paired[idx] = true;
            let mode = if presc_a.use_myo_reps {
                ExecutionMode::Cluster
            } else {
                ExecutionMode::Sequential
            };
            main_blocks.push(PlannedBlock {
                execution_mode: mode,
                role: BlockRole::Main,
                group_label: None,
                exercises: vec![presc_a],
                sets: sets_a,
                rest_between_sets_sec: scaled_rest_sec(ex_a.default_rest_sec, req.rest_duration_scale),
                block_time_cap_sec: None,
                work_interval_sec: None,
            });
        }
    }

    // Recompute exact fractional sets from constructed main blocks before fine-tuning
    let mut session_muscle_sets = if enforce_volume_cap {
        recompute_session_muscle_sets(catalog, &main_blocks)
    } else {
        HashMap::new()
    };

    // Fine-tune main block set counts so the planned workout actually hits the selected time budget:
    // - If under budget (e.g. 60m/75m or sparse gym), add sets up to 5 while respecting per-muscle caps.
    // - If over budget (e.g. tight 20m or when Plyo + Cardio are active), trim sets down to 2 starting from trailing accessories.
    if enforce_volume_cap && !main_blocks.is_empty() {
        let mut safety = 0usize;
        while total_work_min(&main_blocks) + 2.5 < work_budget && safety < 24 {
            safety += 1;
            let current_min = total_work_min(&main_blocks);
            let mut grew = false;
            for b in &mut main_blocks {
                if b.sets < 5 {
                    let delta = estimate_block_min_for_mode(
                        b.execution_mode,
                        b.sets + 1,
                        b.exercises.len(),
                        b.rest_between_sets_sec,
                    ) - estimate_block_min_for_mode(
                        b.execution_mode,
                        b.sets,
                        b.exercises.len(),
                        b.rest_between_sets_sec,
                    );
                    if current_min + delta > work_budget + 2.0 {
                        continue;
                    }
                    if !is_conditioning_mode(b.execution_mode) {
                        // (added fractional sets, trained as a primary by any paired exercise)
                        let mut needed: HashMap<MuscleGroup, (f32, bool)> = HashMap::new();
                        for p in &b.exercises {
                            if let Some(spec) = catalog.get(&p.exercise_id) {
                                for c in &spec.muscles {
                                    if c.weight >= MEANINGFUL_CONTRIBUTION {
                                        let entry = needed.entry(c.muscle).or_insert((0.0, false));
                                        entry.0 += c.weight;
                                        entry.1 |= c.weight >= PRIMARY_CONTRIBUTION;
                                    }
                                }
                            }
                        }
                        let mut limiting = CapBlockReason::None;
                        for (&m, &(add, is_primary)) in &needed {
                            let cur = session_muscle_sets.get(&m).copied().unwrap_or(0.0);
                            let (cap, limited_by) =
                                muscle_cap_for_role(m, is_primary, req.recovery);
                            if cur + add > cap + 1e-3 {
                                limiting.merge(limited_by);
                            }
                        }
                        let exceeds = limiting != CapBlockReason::None;
                        if exceeds {
                            cap_reason.merge(limiting);
                            continue;
                        }
                        b.sets += 1;
                        for p in &b.exercises {
                            if let Some(spec) = catalog.get(&p.exercise_id) {
                                add_exercise_muscle_sets(spec, 1, &mut session_muscle_sets);
                            }
                        }
                    } else {
                        b.sets += 1;
                    }
                    if b.execution_mode == ExecutionMode::Emom {
                        b.block_time_cap_sec = Some((b.sets as u32) * 60);
                    }
                    grew = true;
                    break;
                }
            }
            if !grew {
                break;
            }
        }

        let mut shrink_safety = 0usize;
        while total_work_min(&main_blocks) > work_budget + 2.0 && shrink_safety < 24 {
            shrink_safety += 1;
            let mut trimmed = false;
            for b in main_blocks.iter_mut().rev() {
                if b.sets > 2 {
                    b.sets -= 1;
                    if b.execution_mode == ExecutionMode::Emom {
                        b.block_time_cap_sec = Some((b.sets as u32) * 60);
                    }
                    trimmed = true;
                    break;
                }
            }
            if !trimmed {
                break;
            }
        }
    }

    // Post-superset fill: superset pairing can compress total work time well below `work_budget`
    // while primary split muscles are already at their per-session/weekly cap. Add recovered,
    // uncapped complementary accessories (Abs, Calves, RearDelts, Forearms) so budgets like 60m/75m
    // still deliver useful training time without junk volume on already-capped movers.
    if enforce_volume_cap
        && cap_reason != CapBlockReason::None
        && total_work_min(&main_blocks) + 5.0 < work_budget
        && main_blocks.len() < max_exercises
    {
        let mut session_muscle_sets = recompute_session_muscle_sets(catalog, &main_blocks);
        let mut post_candidates: Vec<(&ExerciseSpec, f32)> = catalog
            .all()
            .filter(|ex| {
                !reserved_ids.contains(&ex.id)
                    && !chosen_ids.contains(ex.id.as_str())
                    && ex.category == ExerciseCategory::Strength
                    && auto_pick_eligible(ex, false)
                    && exercise_available(ex, req.location_equipment)
                    && is_complementary_accessory(ex)
                    && ex.primary_muscles().all(|m| match req.recovery.muscles.get(&m) {
                        Some(st) => {
                            let undertrained = st.weekly_target_sets <= 0.0
                                || st.weekly_effective_sets < st.weekly_target_sets;
                            st.readiness >= 0.65 && undertrained
                        }
                        None => true,
                    })
            })
            .map(|ex| {
                let score: f32 = ex
                    .primary_muscles()
                    .map(|m| {
                        let st = req.recovery.muscles.get(&m);
                        let due = st.map(|s| s.due_score).unwrap_or(5.0);
                        let ready = st.map(|s| s.readiness).unwrap_or(0.8);
                        due + 2.0 * ready
                    })
                    .sum();
                (ex, score * pref_and_rotation_mult(ex))
            })
            .collect();
        post_candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

        for (ex, _) in post_candidates {
            let current_min = total_work_min(&main_blocks);
            if main_blocks.len() >= max_exercises || current_min + 3.0 >= work_budget {
                break;
            }
            let primary_overused = ex
                .primary_muscles()
                .any(|m| muscle_hits.get(&m).copied().unwrap_or(0) >= max_per_muscle);
            if primary_overused {
                continue;
            }
            let desired_sets = base_sets_for(ex);
            let (allowed, _) = max_fitting_sets_under_cap(
                ex,
                desired_sets,
                &session_muscle_sets,
                req.recovery,
            );
            if allowed < 2 {
                continue;
            }
            let rest_sec = scaled_rest_sec(ex.default_rest_sec, req.rest_duration_scale);
            let cost =
                estimate_block_min_for_mode(ExecutionMode::Sequential, allowed, 1, rest_sec);
            if current_min + cost <= work_budget + 2.0 {
                let presc = prescribe_for_history(
                    catalog,
                    ex,
                    req.location_equipment,
                    req.history,
                    req.default_target_rir,
                    req.now_epoch_sec,
                    req.bypass_reacclimation,
                );
                chosen_ids.insert(ex.id.as_str());
                for m in ex.primary_muscles() {
                    *muscle_hits.entry(m).or_insert(0) += 1;
                }
                add_exercise_muscle_sets(ex, allowed, &mut session_muscle_sets);
                main_blocks.push(PlannedBlock {
                    execution_mode: if presc.use_myo_reps {
                        ExecutionMode::Cluster
                    } else {
                        ExecutionMode::Sequential
                    },
                    role: BlockRole::Main,
                    group_label: None,
                    exercises: vec![presc],
                    sets: allowed,
                    rest_between_sets_sec: rest_sec,
                    block_time_cap_sec: None,
                    work_interval_sec: None,
                });
            }
        }
    }

    let planned_muscle_sets = recompute_session_muscle_sets(catalog, &main_blocks);
    let main_blocks_empty = main_blocks.is_empty();

    // Order blocks: Plyo Primer (fresh CNS) -> Main Lifts -> Cardio / Conditioning Finisher
    let mut blocks = Vec::with_capacity(plyo_blocks.len() + main_blocks.len() + cardio_blocks.len());
    blocks.extend(plyo_blocks);
    blocks.extend(main_blocks);
    blocks.extend(cardio_blocks);

    // Per-lift / per-pattern pre-set warm-ups (when enabled separately from the pre-workout warm-up).
    let pre_set_warmup_min = if req.include_pre_set_warmups {
        assign_pre_set_warmups(
            catalog,
            req.location_equipment,
            &mut blocks,
            req.pre_set_warmup_mode,
        )
    } else {
        0
    };

    // Session-opening warm-up ramp for the first main lift (skipped when per-lift warm-ups are ON
    // so Block 1 is never warmed up twice; mobility drills still run when `include_warmup` is ON).
    let warmup_ramp = if req.include_warmup && !req.include_pre_set_warmups {
        blocks
            .iter()
            .find(|b| b.role == BlockRole::Main)
            .or_else(|| blocks.first())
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

    // Post-workout stretches matched to muscles trained across all planned blocks
    let stretch_exercise_ids: Vec<String> = if req.include_stretch {
        let trained: Vec<MuscleGroup> = blocks
            .iter()
            .flat_map(|b| b.exercises.iter())
            .filter_map(|p| catalog.get(&p.exercise_id))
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

    // Joint-matched dynamic mobility drills ahead of load ramp sets
    let warmup_drills = if req.include_warmup {
        let trained_primary_muscles: Vec<MuscleGroup> = {
            let main_muscles: Vec<MuscleGroup> = blocks
                .iter()
                .filter(|b| b.role == BlockRole::Main)
                .flat_map(|b| b.exercises.iter())
                .filter_map(|p| catalog.get(&p.exercise_id))
                .flat_map(|e| e.primary_muscles())
                .collect();
            if main_muscles.is_empty() {
                blocks
                    .iter()
                    .flat_map(|b| b.exercises.iter())
                    .filter_map(|p| catalog.get(&p.exercise_id))
                    .flat_map(|e| e.primary_muscles())
                    .collect()
            } else {
                main_muscles
            }
        };
        select_warmup_mobility_drills(
            catalog,
            &trained_primary_muscles,
            req.location_equipment,
            &stretch_exercise_ids,
        )
    } else {
        Vec::new()
    };

    if !req.show_high_rep_tempo_cues {
        for blk in &mut blocks {
            for ex in &mut blk.exercises {
                ex.tempo_cue = None;
            }
        }
    }

    let work_est = if is_conditioning {
        blocks.iter().map(estimate_block_min).sum()
    } else {
        total_work_min(&blocks)
    };
    let estimated_duration_min =
        (work_est + warmup_min_f + (pre_set_warmup_min as f32) + stretch_min_f).ceil() as u16;
    let reacclimation_notice = if req.bypass_reacclimation {
        None
    } else {
        detect_reacclimation(req.history, req.now_epoch_sec)
    };

    let volume_cap_note = if enforce_volume_cap
        && main_blocks_empty
        && cap_reason != CapBlockReason::None
    {
        Some(
            "All weekly muscle targets are already met — rest, add Cardio/Stretch, or adjust targets."
                .to_string(),
        )
    } else if enforce_volume_cap
        && cap_reason != CapBlockReason::None
        && estimated_duration_min + 6 < req.target_duration_min
    {
        let split_name = split_short_name(chosen_split);
        Some(match cap_reason {
            CapBlockReason::WeeklyCap => format!(
                "Stopped at ~{}m — {} muscles hit weekly targets. Add Cardio/Stretch or switch split for {}m.",
                estimated_duration_min, split_name, req.target_duration_min
            ),
            CapBlockReason::Both => format!(
                "Volume capped at ~{}m — {} hit session and weekly set targets. Add Cardio/Stretch or switch split for {}m.",
                estimated_duration_min, split_name, req.target_duration_min
            ),
            CapBlockReason::SessionCap | CapBlockReason::None => format!(
                "Volume capped at ~{}m to avoid junk sets on {} — add Cardio/Stretch or switch split to use full {}m.",
                estimated_duration_min, split_name, req.target_duration_min
            ),
        })
    } else {
        None
    };

    let reason_summary = if blocks.is_empty() {
        if volume_cap_note.is_some() {
            "Weekly targets are met across all muscle groups".to_string()
        } else {
            format!(
                "Add equipment for {} to build a plan",
                split_short_name(chosen_split).to_ascii_lowercase()
            )
        }
    } else {
        build_reason_summary(req.recovery, recommended_split, chosen_split)
    };

    PlannedWorkout {
        recommended_split,
        chosen_split,
        target_duration_min: req.target_duration_min,
        estimated_duration_min,
        warmup_min: warmup_min_f.round() as u16,
        pre_set_warmup_min,
        plyo_min: plyo_est.round() as u16,
        cardio_min: cardio_est.round() as u16,
        stretch_min: stretch_min_f.round() as u16,
        plyo_note,
        reason_summary,
        warmup_drills,
        warmup_ramp,
        blocks,
        stretch_exercise_ids,
        reacclimation_notice,
        planned_muscle_sets,
        volume_cap_note,
    }
}

pub(crate) fn select_warmup_mobility_drills(
    catalog: &ExerciseCatalog,
    trained_primary_muscles: &[MuscleGroup],
    location_equipment: &[LocationEquipment],
    stretch_exercise_ids: &[String],
) -> Vec<WarmupMobilityDrill> {
    if trained_primary_muscles.is_empty() {
        return Vec::new();
    }
    let candidates: Vec<&ExerciseSpec> = catalog
        .stretches_for_muscles(trained_primary_muscles)
        .into_iter()
        .filter(|s| exercise_available(s, location_equipment))
        .collect();

    if candidates.is_empty() {
        return Vec::new();
    }

    let stretch_set: HashSet<&str> = stretch_exercise_ids.iter().map(String::as_str).collect();
    let mut picked: Vec<&ExerciseSpec> = Vec::new();
    let mut picked_ids: HashSet<&str> = HashSet::new();
    let mut covered_muscles: HashSet<MuscleGroup> = HashSet::new();

    // Pass 1: distinct primary muscle, not duplicated in post-workout stretches
    // Pass 2: any remaining not duplicated in post-workout stretches
    // Pass 3: allow overlap with stretches if fewer than 3 unique drills exist
    for pass in 0..3 {
        for ex in &candidates {
            if picked.len() >= 3 {
                break;
            }
            if picked_ids.contains(ex.id.as_str()) {
                continue;
            }
            let in_stretch = stretch_set.contains(ex.id.as_str());
            if pass < 2 && in_stretch {
                continue;
            }
            if pass == 0 {
                let adds_new_muscle = ex
                    .primary_muscles()
                    .any(|m| trained_primary_muscles.contains(&m) && !covered_muscles.contains(&m));
                if !adds_new_muscle {
                    continue;
                }
            }
            picked_ids.insert(ex.id.as_str());
            for m in ex.primary_muscles() {
                covered_muscles.insert(m);
            }
            picked.push(*ex);
        }
    }

    picked
        .into_iter()
        .map(|ex| {
            let prescription = if ex.is_unilateral {
                "8 each side".to_string()
            } else {
                "10 smooth reps".to_string()
            };
            let cue = ex
                .instructions
                .first()
                .cloned()
                .unwrap_or_else(|| "Move smoothly through a pain-free range with steady breathing.".to_string());
            WarmupMobilityDrill {
                exercise_id: ex.id.clone(),
                name: ex.name.clone(),
                prescription,
                cue,
            }
        })
        .collect()
}

fn is_strength_warmup_mode(mode: ExecutionMode) -> bool {
    matches!(
        mode,
        ExecutionMode::Sequential | ExecutionMode::Superset | ExecutionMode::Cluster
    )
}

/// Estimates total minutes required for all assigned pre-set warm-up sets across `blocks`.
pub fn estimate_pre_set_warmup_min(blocks: &[PlannedBlock]) -> u16 {
    let total_sec: u32 = blocks
        .iter()
        .flat_map(|b| b.exercises.iter())
        .flat_map(|p| p.warmup_sets.iter())
        .map(|w| 35u32 + (w.rest_sec as u32))
        .sum();
    if total_sec == 0 {
        0
    } else {
        ((total_sec as f32) / 60.0).ceil() as u16
    }
}

/// Computes pre-set warm-up sets for a single exercise given the exercises already performed
/// earlier in the current workout.
pub fn compute_slot_pre_set_warmups(
    catalog: &ExerciseCatalog,
    location_equipment: &[LocationEquipment],
    prior_exercise_ids: &[&str],
    prescribed: &PrescribedExercise,
    mode: PreSetWarmupMode,
) -> Vec<WarmupRampSet> {
    if prescribed.display_setting_lb <= 0.0 {
        return Vec::new();
    }
    let Some(ex) = catalog.get(&prescribed.exercise_id) else {
        return Vec::new();
    };
    let Some(le) = location_equipment
        .iter()
        .find(|e| e.available && e.equipment_id == ex.primary_equipment)
    else {
        return Vec::new();
    };

    let mut warmed_muscles: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut warmed_patterns: HashSet<MovementPattern> = HashSet::new();
    for id in prior_exercise_ids {
        if let Some(prev) = catalog.get(id) {
            for mc in &prev.muscles {
                *warmed_muscles.entry(mc.muscle).or_insert(0.0) += mc.weight;
            }
            if prev.is_compound || prev.warmup_eligible {
                warmed_patterns.insert(prev.pattern);
            }
        }
    }

    let is_compound_like = ex.is_compound || ex.warmup_eligible;
    match mode {
        PreSetWarmupMode::SmartPerLift => {
            let is_cold = ex
                .primary_muscles()
                .any(|m| warmed_muscles.get(&m).copied().unwrap_or(0.0) < 0.4);
            if is_cold && is_compound_like {
                calculate_warmup_ramp(prescribed.display_setting_lb, prescribed.reps_min, &le.constraint)
            } else {
                calculate_feeler_warmup(prescribed.display_setting_lb, &le.constraint)
            }
        }
        PreSetWarmupMode::PerMovementPattern => {
            if is_compound_like && !warmed_patterns.contains(&ex.pattern) {
                calculate_warmup_ramp(prescribed.display_setting_lb, prescribed.reps_min, &le.constraint)
            } else {
                Vec::new()
            }
        }
    }
}

/// Assigns per-lift pre-set warm-up sets across `blocks` in execution order according to `mode`,
/// returning the estimated minutes required for those warm-up sets.
pub fn assign_pre_set_warmups(
    catalog: &ExerciseCatalog,
    location_equipment: &[LocationEquipment],
    blocks: &mut [PlannedBlock],
    mode: PreSetWarmupMode,
) -> u16 {
    let mut warmed_muscles: HashMap<MuscleGroup, f32> = HashMap::new();
    let mut warmed_patterns: HashSet<MovementPattern> = HashSet::new();

    for blk in blocks.iter_mut() {
        for p in &mut blk.exercises {
            p.warmup_sets.clear();
        }
        if blk.role != BlockRole::Main || !is_strength_warmup_mode(blk.execution_mode) {
            continue;
        }

        for p in &mut blk.exercises {
            if p.display_setting_lb <= 0.0 {
                continue;
            }
            let Some(ex) = catalog.get(&p.exercise_id) else {
                continue;
            };
            let Some(le) = location_equipment
                .iter()
                .find(|e| e.available && e.equipment_id == ex.primary_equipment)
            else {
                continue;
            };

            let is_compound_like = ex.is_compound || ex.warmup_eligible;
            match mode {
                PreSetWarmupMode::SmartPerLift => {
                    let is_cold = ex
                        .primary_muscles()
                        .any(|m| warmed_muscles.get(&m).copied().unwrap_or(0.0) < 0.4);
                    if is_cold && is_compound_like {
                        p.warmup_sets = calculate_warmup_ramp(
                            p.display_setting_lb,
                            p.reps_min,
                            &le.constraint,
                        );
                    } else {
                        p.warmup_sets =
                            calculate_feeler_warmup(p.display_setting_lb, &le.constraint);
                    }
                }
                PreSetWarmupMode::PerMovementPattern => {
                    if is_compound_like && !warmed_patterns.contains(&ex.pattern) {
                        p.warmup_sets = calculate_warmup_ramp(
                            p.display_setting_lb,
                            p.reps_min,
                            &le.constraint,
                        );
                        warmed_patterns.insert(ex.pattern);
                    }
                }
            }
        }

        // Update within-session warmth after evaluating all slots in the block (so antagonist
        // superset partners both evaluate against pre-block warmth).
        for p in &blk.exercises {
            if let Some(ex) = catalog.get(&p.exercise_id) {
                for mc in &ex.muscles {
                    *warmed_muscles.entry(mc.muscle).or_insert(0.0) += mc.weight;
                }
                if ex.is_compound || ex.warmup_eligible {
                    warmed_patterns.insert(ex.pattern);
                }
            }
        }
    }

    estimate_pre_set_warmup_min(blocks)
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

/// Prescribes `ex` from logged history, reducing the load after a layoff unless
/// `bypass_reacclimation` is set. Lifts with no logged weight get a cautious starting guess, or no
/// added weight for bodyweight lifts.
#[allow(clippy::too_many_arguments)]
pub fn prescribe_for_history(
    catalog: &ExerciseCatalog,
    ex: &ExerciseSpec,
    location_equipment: &[LocationEquipment],
    history: &[WorkoutSet],
    target_rir: f32,
    now_epoch_sec: i64,
    bypass_reacclimation: bool,
) -> PrescribedExercise {
    let target_rir = target_rir.clamp(0.0, 4.0);
    let Some(est) =
        working_exercise_e1rm(&ex.id, history, now_epoch_sec, ex.default_rep_max, target_rir)
    else {
        if starts_unloaded(ex) {
            return unloaded_start(
                prescribe_exercise(catalog, ex, location_equipment, 0.0, target_rir),
                ex,
                history,
            );
        }
        let guess = starting_e1rm_lb(catalog, ex, history, now_epoch_sec);
        let prescribed = prescribe_exercise(catalog, ex, location_equipment, guess, target_rir);
        let max_setting_lb = location_equipment
            .iter()
            .find(|le| le.available && le.equipment_id == ex.primary_equipment)
            .and_then(|le| le.constraint.max_setting_lb());
        return guessed_start(prescribed, ex, max_setting_lb);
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
        ..prescribe_exercise(catalog, ex, location_equipment, working_e1rm_lb, target_rir)
    }
}

/// Ranks biomechanically similar exercises available at the current location for 1-tap swapping.
/// Always allows `ManualOnly`, `Advanced`, and `Excluded` RepDB entries so users are never caged:
/// `Favorite` and `Mainstream` options rank near the top, while `Excluded` exercises are placed
/// at the bottom of the list (after the top `limit` non-excluded options) so they remain reachable.
#[allow(clippy::too_many_arguments)]
pub fn rank_similar_swaps(
    catalog: &ExerciseCatalog,
    current: &ExerciseSpec,
    current_is_capped: bool,
    location_equipment: &[LocationEquipment],
    history: &[WorkoutSet],
    target_rir: f32,
    exercise_preferences: &HashMap<String, ExercisePreference>,
    now_epoch_sec: i64,
    bypass_reacclimation: bool,
    limit: usize,
) -> Vec<SwapCandidate> {
    rank_similar_swaps_inner(
        catalog,
        current,
        current_is_capped,
        Some(location_equipment),
        history,
        target_rir,
        exercise_preferences,
        now_epoch_sec,
        bypass_reacclimation,
        limit,
    )
}

/// Ranks biomechanically similar exercises across the full catalog without filtering by location
/// equipment (used in `NoLocation` custom workouts).
#[allow(clippy::too_many_arguments)]
pub fn rank_similar_swaps_unconstrained(
    catalog: &ExerciseCatalog,
    current: &ExerciseSpec,
    history: &[WorkoutSet],
    target_rir: f32,
    exercise_preferences: &HashMap<String, ExercisePreference>,
    now_epoch_sec: i64,
    bypass_reacclimation: bool,
    limit: usize,
) -> Vec<SwapCandidate> {
    rank_similar_swaps_inner(
        catalog,
        current,
        false,
        None,
        history,
        target_rir,
        exercise_preferences,
        now_epoch_sec,
        bypass_reacclimation,
        limit,
    )
}

#[allow(clippy::too_many_arguments)]
fn rank_similar_swaps_inner(
    catalog: &ExerciseCatalog,
    current: &ExerciseSpec,
    current_is_capped: bool,
    location_equipment: Option<&[LocationEquipment]>,
    history: &[WorkoutSet],
    target_rir: f32,
    exercise_preferences: &HashMap<String, ExercisePreference>,
    now_epoch_sec: i64,
    bypass_reacclimation: bool,
    limit: usize,
) -> Vec<SwapCandidate> {
    let cur_primary: HashSet<MuscleGroup> = current.primary_muscles().collect();
    let mut regular = Vec::new();
    let mut excluded = Vec::new();

    for cand in catalog.by_pattern(current.pattern) {
        if cand.id == current.id || cand.category != current.category {
            continue;
        }
        if let Some(eq_list) = location_equipment {
            if !exercise_available(cand, eq_list) {
                continue;
            }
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
        let prescribed = match location_equipment {
            Some(eq_list) => prescribe_for_history(
                catalog,
                cand,
                eq_list,
                history,
                target_rir,
                now_epoch_sec,
                bypass_reacclimation,
            ),
            None => crate::custom::prescribe_unconstrained_for_history(
                catalog,
                cand,
                history,
                target_rir,
                now_epoch_sec,
                bypass_reacclimation,
                5.0,
            ),
        };
        let avoids_cap = current_is_capped && prescribed.cap_adaptation.is_none();
        let item = SwapCandidate {
            exercise_id: cand.id.clone(),
            name: cand.name.clone(),
            prescribed,
            avoids_cap,
            primary_overlap: overlap,
        };
        if exercise_preferences.get(&cand.id) == Some(&ExercisePreference::Excluded) {
            excluded.push(item);
        } else {
            regular.push(item);
        }
    }

    let cmp = |a: &SwapCandidate, b: &SwapCandidate| {
        let a_chain = current.cap_escalation_chain.contains(&a.exercise_id);
        let b_chain = current.cap_escalation_chain.contains(&b.exercise_id);
        let a_pref = exercise_preferences.get(&a.exercise_id).copied();
        let b_pref = exercise_preferences.get(&b.exercise_id).copied();
        let a_fav = a_pref == Some(ExercisePreference::Favorite);
        let b_fav = b_pref == Some(ExercisePreference::Favorite);
        let a_main = catalog
            .get(&a.exercise_id)
            .is_some_and(|e| e.auto_pick_tier == AutoPickTier::Mainstream);
        let b_main = catalog
            .get(&b.exercise_id)
            .is_some_and(|e| e.auto_pick_tier == AutoPickTier::Mainstream);
        let a_not_disliked = a_pref != Some(ExercisePreference::Disliked);
        let b_not_disliked = b_pref != Some(ExercisePreference::Disliked);
        b_chain
            .cmp(&a_chain)
            .then_with(|| b_fav.cmp(&a_fav))
            .then_with(|| b_main.cmp(&a_main))
            .then_with(|| b.avoids_cap.cmp(&a.avoids_cap))
            .then_with(|| b.primary_overlap.total_cmp(&a.primary_overlap))
            .then_with(|| b_not_disliked.cmp(&a_not_disliked))
            .then_with(|| a.name.cmp(&b.name))
    };

    regular.sort_by(&cmp);
    regular.truncate(limit);
    excluded.sort_by(&cmp);
    regular.extend(excluded);
    regular
}
