//! Picks the blocks of a Conditioning workout from a curated list of stations.
//!
//! Every workout is built around a run or erg when the location has one (both, with enough time),
//! then filled with the stations the user has gone longest without.

use std::collections::{HashMap, HashSet};

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    ExerciseCategory, ExercisePreference, ExerciseSpec, ExecutionMode, LocationEquipment, SetKind,
};

use crate::planner::{
    BlockRole, PlanRequest, PlannedBlock, estimate_block_min, exercise_available,
    prescribe_for_history, scaled_rest_sec,
};

/// Interchangeable groups of stations. One workout uses each group at most once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum StationKind {
    Run,
    Erg,
    Sled,
    Carry,
    WallBall,
    Lunge,
    Burpee,
    Swing,
    Jump,
    Bodyweight,
}

impl StationKind {
    fn is_engine(self) -> bool {
        matches!(self, Self::Run | Self::Erg)
    }
}

/// Curated catalog stations, best first within each kind. The catalog files stair climbers and
/// ellipticals under the treadmill, stationary bikes under the air bike and slam balls under the
/// wall ball, so those are left out: having one doesn't mean having the other.
const STATIONS: &[(&str, StationKind)] = &[
    ("treadmill-running", StationKind::Run),
    ("running", StationKind::Run),
    ("rowing-machine", StationKind::Erg),
    ("ski-erg", StationKind::Erg),
    ("air-bike", StationKind::Erg),
    ("sled-push", StationKind::Sled),
    ("sled-row", StationKind::Sled),
    ("sandbag-carry", StationKind::Carry),
    ("kettlebell-farmers-walk", StationKind::Carry),
    ("dumbbell-farmers-walk", StationKind::Carry),
    ("wall-ball", StationKind::WallBall),
    ("walking-lunge", StationKind::Lunge),
    ("burpees", StationKind::Burpee),
    ("kettlebell-swing", StationKind::Swing),
    ("box-jump", StationKind::Jump),
    ("jump-rope", StationKind::Jump),
    ("battle-ropes", StationKind::Bodyweight),
    ("mountain-climbers", StationKind::Bodyweight),
    ("high-knees", StationKind::Bodyweight),
    ("jumping-jacks", StationKind::Bodyweight),
];

fn curated_rank(id: &str) -> Option<usize> {
    STATIONS.iter().position(|(station, _)| *station == id)
}

/// The station group an exercise belongs to, or `None` if it isn't used on Conditioning days.
/// RepDB exercises must be on the curated list. Cardio the user created is accepted as well.
pub(crate) fn station_kind(catalog: &ExerciseCatalog, ex: &ExerciseSpec) -> Option<StationKind> {
    if let Some(rank) = curated_rank(&ex.id) {
        return Some(STATIONS[rank].1);
    }
    if ex.category != ExerciseCategory::Cardio || !catalog.is_custom(&ex.id) {
        return None;
    }
    Some(cardio_kind(ex))
}

fn cardio_kind(ex: &ExerciseSpec) -> StationKind {
    match ex.primary_equipment.as_str() {
        "treadmill" => StationKind::Run,
        "rower" | "ski_erg" | "air_bike" => StationKind::Erg,
        "sled_turf" => StationKind::Sled,
        _ => StationKind::Bodyweight,
    }
}

/// Typical seconds per round when a station is done for time: about 1 km on a run or erg, and
/// 50 m with a sled.
pub(crate) fn typical_round_sec(exercise_id: &str) -> Option<f32> {
    match STATIONS[curated_rank(exercise_id)?].1 {
        StationKind::Run => Some(330.0),
        StationKind::Erg => Some(270.0),
        StationKind::Sled => Some(90.0),
        _ => None,
    }
}

fn station_mode(kind: StationKind) -> ExecutionMode {
    match kind {
        StationKind::Run | StationKind::Erg | StationKind::Sled => ExecutionMode::ForTime,
        _ => ExecutionMode::Interval,
    }
}

struct Candidate<'a> {
    ex: &'a ExerciseSpec,
    kind: StationKind,
    /// Days since this exact station was last done.
    days_off: f32,
    /// Freshness and preference, without recency.
    weight: f32,
    rank: usize,
}

impl Candidate<'_> {
    fn score(&self, days_off: f32) -> f32 {
        (days_off + 1.0) * self.weight
    }
}

/// Long enough that every variant within a station kind gets its turn.
const MAX_DAYS_OFF: f32 = 84.0;

fn days_since_last_use<'a>(
    catalog: &ExerciseCatalog,
    req: &'a PlanRequest<'_>,
) -> HashMap<&'a str, f32> {
    let mut days: HashMap<&str, f32> = HashMap::new();
    for set in req.history {
        let Some(ts) = set.completed_at.filter(|ts| *ts <= req.now_epoch_sec) else {
            continue;
        };
        let age = (req.now_epoch_sec - ts) as f32 / 86_400.0;
        if age >= MAX_DAYS_OFF {
            continue;
        }
        // Lunges or swings done as a lift don't count as having done the station.
        let as_station = matches!(set.set_kind, SetKind::Station | SetKind::Interval)
            || catalog
                .get(&set.exercise_id)
                .is_some_and(|ex| ex.category != ExerciseCategory::Strength);
        if as_station {
            days.entry(set.exercise_id.as_str())
                .and_modify(|d| *d = d.min(age))
                .or_insert(age);
        }
    }
    days
}

fn candidates<'a>(
    catalog: &'a ExerciseCatalog,
    req: &PlanRequest<'_>,
    kind_of: impl Fn(&ExerciseSpec) -> Option<StationKind>,
) -> Vec<Candidate<'a>> {
    let days = days_since_last_use(catalog, req);
    // Runs go on the treadmill where there is one, unless the user would rather run outside.
    let preference = |id: &str| req.exercise_preferences.get(id).copied();
    let run_on_treadmill = preference("running") != Some(ExercisePreference::Favorite)
        && preference("treadmill-running") != Some(ExercisePreference::Excluded)
        && req
            .location_equipment
            .iter()
            .any(|le| le.available && le.equipment_id == "treadmill");
    catalog
        .all()
        .filter_map(|ex| {
            let kind = kind_of(ex)?;
            let pref = preference(&ex.id);
            if pref == Some(ExercisePreference::Excluded)
                || !exercise_available(ex, req.location_equipment)
                || (ex.id == "running" && run_on_treadmill)
            {
                return None;
            }
            let pref_mult = match pref {
                Some(ExercisePreference::Favorite) => 1.65,
                Some(ExercisePreference::Disliked) => 0.45,
                _ => 1.0,
            };
            let ready: Vec<f32> = ex
                .primary_muscles()
                .filter_map(|m| req.recovery.muscles.get(&m).map(|s| s.readiness))
                .collect();
            let readiness = if ready.is_empty() {
                1.0
            } else {
                ready.iter().sum::<f32>() / ready.len() as f32
            };
            Some(Candidate {
                ex,
                kind,
                days_off: days.get(ex.id.as_str()).copied().unwrap_or(MAX_DAYS_OFF),
                weight: pref_mult * (0.4 + 0.6 * readiness),
                rank: curated_rank(&ex.id).unwrap_or(STATIONS.len()),
            })
        })
        .collect()
}

/// The best exercise of each kind, ordered by how overdue the kind is.
fn best_per_kind<'a>(all: &'a [Candidate<'a>], engines: bool) -> Vec<&'a Candidate<'a>> {
    let mut kind_days: HashMap<StationKind, f32> = HashMap::new();
    for c in all {
        kind_days
            .entry(c.kind)
            .and_modify(|d| *d = d.min(c.days_off))
            .or_insert(c.days_off);
    }
    let mut seen = HashSet::new();
    let mut by_exercise: Vec<&Candidate> =
        all.iter().filter(|c| c.kind.is_engine() == engines).collect();
    by_exercise.sort_by(|a, b| {
        b.score(b.days_off)
            .total_cmp(&a.score(a.days_off))
            .then_with(|| a.rank.cmp(&b.rank))
            .then_with(|| a.ex.id.cmp(&b.ex.id))
    });
    let mut best: Vec<&Candidate> = by_exercise
        .into_iter()
        .filter(|c| seen.insert(c.kind))
        .collect();
    best.sort_by(|a, b| {
        b.score(kind_days[&b.kind])
            .total_cmp(&a.score(kind_days[&a.kind]))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    best
}

/// Builds the main blocks of a Conditioning workout within `work_budget_min`.
pub(crate) fn plan_conditioning_blocks(
    catalog: &ExerciseCatalog,
    req: &PlanRequest<'_>,
    work_budget_min: f32,
) -> Vec<PlannedBlock> {
    let mut all = candidates(catalog, req, |ex| station_kind(catalog, ex));
    if all.is_empty() {
        // Nothing on the list fits, for example because all of it is excluded. Any cardio will do.
        all = candidates(catalog, req, |ex| {
            (ex.category == ExerciseCategory::Cardio).then(|| cardio_kind(ex))
        });
    }
    let block = |c: &Candidate, sets: u8| -> PlannedBlock {
        let mode = station_mode(c.kind);
        let mut prescribed = prescribe_for_history(
            catalog,
            c.ex,
            req.location_equipment,
            req.history,
            req.default_target_rir,
            req.now_epoch_sec,
            req.bypass_reacclimation,
        );
        prescribed.use_myo_reps = false;
        PlannedBlock {
            execution_mode: mode,
            role: BlockRole::Main,
            group_label: None,
            exercises: vec![prescribed],
            sets,
            rest_between_sets_sec: scaled_rest_sec(
                c.ex.default_rest_sec.clamp(45, 75),
                req.rest_duration_scale,
            ),
            block_time_cap_sec: None,
            work_interval_sec: (mode == ExecutionMode::Interval).then_some(60),
        }
    };
    let total = |blocks: &[PlannedBlock]| blocks.iter().map(estimate_block_min).sum::<f32>();

    // 1. A run or erg always. With about an hour, one of each.
    let mut blocks: Vec<PlannedBlock> = Vec::new();
    let engines = best_per_kind(&all, true);
    if let Some(first) = engines.first() {
        let mut engine = block(first, if work_budget_min >= 36.0 { 3 } else { 2 });
        // Very short workouts only have time for one round.
        while engine.sets > 1 && estimate_block_min(&engine) > work_budget_min + 2.0 {
            engine.sets -= 1;
        }
        blocks.push(engine);
    }
    let second_engine = engines
        .get(1)
        .filter(|_| work_budget_min >= 46.0)
        .map(|c| block(c, 2));
    let reserved = second_engine.as_ref().map_or(0.0, estimate_block_min);

    // 2. Fill up with the stations the user has gone longest without.
    let rounds = if work_budget_min >= 36.0 { 3 } else { 2 };
    for c in best_per_kind(&all, false) {
        let candidate = block(c, rounds);
        let used = total(&blocks) + reserved;
        if blocks.is_empty() || used + estimate_block_min(&candidate) <= work_budget_min + 2.0 {
            blocks.push(candidate);
        }
    }

    // 3. Split the running and erg work around the stations.
    if let Some(second) = second_engine {
        let middle = blocks.len().div_ceil(2).max(1);
        blocks.insert(middle.min(blocks.len()), second);
    }

    // 4. Use leftover time for extra rounds, shortest blocks first.
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by(|&a, &b| estimate_block_min(&blocks[a]).total_cmp(&estimate_block_min(&blocks[b])));
    for max_sets in [4, 5] {
        for &i in &order {
            if blocks[i].sets < max_sets {
                blocks[i].sets += 1;
                if total(&blocks) > work_budget_min + 2.0 {
                    blocks[i].sets -= 1;
                }
            }
        }
    }
    blocks
}

/// Steps of the ready-made station workout, in order. Each lists interchangeable exercises.
const READY_MADE_STEPS: &[&[&str]] = &[
    &["ski-erg"],
    &["sled-push"],
    &["sled-row"],
    &["burpees"],
    &["rowing-machine", "air-bike"],
    &["kettlebell-farmers-walk", "dumbbell-farmers-walk", "sandbag-carry"],
    &["walking-lunge"],
    &["wall-ball", "kettlebell-swing"],
    &["jump-rope", "mountain-climbers"],
];

/// The most steps in one ready-made workout.
const READY_MADE_MAX_STEPS: usize = 8;

/// Exercise ids, in order, for a workout that alternates running with stations the location has.
/// Uses an erg when running is excluded. Empty if fewer than two stations are available.
pub fn ready_made_station_workout(
    catalog: &ExerciseCatalog,
    location_equipment: &[LocationEquipment],
    preferences: &HashMap<String, ExercisePreference>,
    minutes: u16,
) -> Vec<String> {
    let usable = |id: &&str| {
        preferences.get(*id) != Some(&ExercisePreference::Excluded)
            && catalog.get(id).is_some_and(|ex| exercise_available(ex, location_equipment))
    };
    let first = |options: &[&'static str]| options.iter().copied().find(|id| usable(&id));
    let Some(engine) = first(&["treadmill-running", "running", "rowing-machine", "air-bike", "ski-erg"])
    else {
        return Vec::new();
    };
    let stations: Vec<&str> = READY_MADE_STEPS
        .iter()
        .filter_map(|options| options.iter().copied().find(|id| *id != engine && usable(&id)))
        .take(READY_MADE_MAX_STEPS)
        .collect();
    if stations.len() < 2 {
        return Vec::new();
    }
    // After the warm-up, a run of about 1 km plus a station and changeovers takes around 10 minutes.
    let count = usize::from(minutes.saturating_sub(6) / 10).clamp(2, stations.len());
    (0..count)
        .flat_map(|i| [engine, stations[i * stations.len() / count]])
        .map(String::from)
        .collect()
}
