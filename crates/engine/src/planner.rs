use std::collections::{HashMap, HashSet};

use anyset_catalog::{ExerciseCatalog, is_excluded_auto_pick_slug_or_name};
use anyset_domain::{
    AutoPickTier, ExerciseCategory, ExercisePreference, ExerciseSpec, ExecutionMode,
    LocationEquipment, MovementPattern, MuscleGroup, SetKind, SplitKind, WorkoutSet,
};
use serde::{Deserialize, Serialize};

use crate::prescription::{PrescribedExercise, WarmupRampSet, calculate_warmup_ramp, prescribe_exercise};
use crate::recovery::{RecoverySnapshot, best_exercise_e1rm_lb};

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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedWorkout {
    pub recommended_split: SplitKind,
    pub chosen_split: SplitKind,
    pub target_duration_min: u16,
    pub estimated_duration_min: u16,
    pub warmup_min: u16,
    pub plyo_min: u16,
    pub cardio_min: u16,
    pub stretch_min: u16,
    pub plyo_note: Option<String>,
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
    pub include_plyo: bool,
    pub include_cardio: bool,
    pub include_stretch: bool,
    pub allow_supersets: bool,
    pub exercise_preferences: &'a HashMap<String, ExercisePreference>,
    pub include_advanced_lifts: bool,
    pub now_epoch_sec: i64,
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
        SplitKind::Conditioning => true,
    }
}

fn is_conditioning_equipment(eq: &str) -> bool {
    matches!(
        eq,
        "sled_turf"
            | "ski_erg"
            | "rower"
            | "wall_ball"
            | "sandbag"
            | "plyo_box"
            | "air_bike"
            | "treadmill"
    )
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
            let mut presc = prescribe_for_history(catalog, ex, req.location_equipment, req.history);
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
            let mut presc = prescribe_for_history(catalog, ex, req.location_equipment, req.history);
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
            });
        }
    }

    // If only 1 block was chosen on a 60-75m session, bump it to 3 rounds so it fills ~10m
    if out.len() == 1 && req.target_duration_min >= 53 && out[0].sets < 3 {
        out[0].sets = 3;
    }

    out
}

/// Synthesizes a ready-to-run workout matching location equipment, caps, time budget,
/// recovery state, and optional split override ("Recommend, Never Force").
pub fn plan_workout(catalog: &ExerciseCatalog, req: &PlanRequest<'_>) -> PlannedWorkout {
    let recommended_split = recommend_split(req.recovery);
    let chosen_split = req.split_override.unwrap_or(recommended_split);

    let warmup_min_f = if req.include_warmup { 6.0 } else { 0.0 };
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
    let work_budget =
        (req.target_duration_min as f32 - warmup_min_f - stretch_min_f - plyo_est - cardio_est)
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

    let collect_candidates = |allow_fallback: bool| -> Vec<(&ExerciseSpec, f32)> {
        let mut out: Vec<(&ExerciseSpec, f32)> = catalog
            .all()
            .filter(|ex| {
                if reserved_ids.contains(&ex.id) {
                    return false;
                }
                let pref = req.exercise_preferences.get(&ex.id).copied();
                if pref == Some(ExercisePreference::Excluded) {
                    return false;
                }
                let cat_ok = if chosen_split == SplitKind::Conditioning {
                    matches!(
                        ex.category,
                        ExerciseCategory::Cardio
                            | ExerciseCategory::Plyometrics
                            | ExerciseCategory::Strength
                    )
                } else {
                    ex.category == ExerciseCategory::Strength
                };
                if !cat_ok {
                    return false;
                }
                // Gate automatic strength picks to curated Mainstream allowlist
                // (+ opt-in Advanced + user-Favorited exercises).
                if chosen_split != SplitKind::Conditioning && ex.category == ExerciseCategory::Strength {
                    let tier_ok = ex.auto_pick_tier == AutoPickTier::Mainstream
                        || (req.include_advanced_lifts
                            && ex.auto_pick_tier == AutoPickTier::Advanced)
                        || pref == Some(ExercisePreference::Favorite);
                    if !tier_ok {
                        if !allow_fallback {
                            return false;
                        }
                        if is_excluded_auto_pick_slug_or_name(&ex.id, &ex.name) {
                            return false;
                        }
                    }
                }
                exercise_available(ex, req.location_equipment)
                    && (chosen_split == SplitKind::Conditioning
                        || ex
                            .primary_muscles()
                            .any(|m| muscle_matches_split(m, chosen_split)))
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
                let compound_bonus = if ex.is_compound { 1.35 } else { 1.0 };
                let curated_bonus = if !ex.cap_escalation_chain.is_empty() { 1.15 } else { 1.0 };
                let conditioning_bonus = if chosen_split == SplitKind::Conditioning
                    && (matches!(
                        ex.category,
                        ExerciseCategory::Cardio | ExerciseCategory::Plyometrics
                    ) || is_conditioning_equipment(ex.primary_equipment.as_str()))
                {
                    2.2
                } else {
                    1.0
                };
                (
                    ex,
                    muscle_score
                        * compound_bonus
                        * curated_bonus
                        * conditioning_bonus
                        * pref_mult
                        * rotation_mult,
                )
            })
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));
        out
    };

    // Primary pass uses curated Mainstream (+ opt-in Advanced + Favorites).
    // Safety fallback only engages if a sparse gym yields zero mainstream candidates.
    let mut candidates = collect_candidates(false);
    if candidates.is_empty() && chosen_split != SplitKind::Conditioning {
        candidates = collect_candidates(true);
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
            let mode = if chosen_split == SplitKind::Conditioning {
                conditioning_mode_for(ex)
            } else {
                ExecutionMode::Sequential
            };
            let cost = estimate_block_min_for_mode(mode, sets, 1, ex.default_rest_sec);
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

    // Build prescribed main blocks (pairing an antagonist superset if enabled)
    let mut main_blocks: Vec<PlannedBlock> = Vec::new();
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
        let partner = if req.allow_supersets && chosen_split != SplitKind::Conditioning && idx > 0 {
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
            main_blocks.push(PlannedBlock {
                execution_mode: ExecutionMode::Superset,
                role: BlockRole::Main,
                group_label: Some(label),
                exercises: vec![presc_a, presc_b],
                sets: sets_a.min(3),
                rest_between_sets_sec: 90,
            });
        } else {
            paired[idx] = true;
            let mode = if chosen_split == SplitKind::Conditioning {
                conditioning_mode_for(ex_a)
            } else if presc_a.use_myo_reps {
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
                rest_between_sets_sec: ex_a.default_rest_sec,
            });
        }
    }

    // Fine-tune main block set counts so the planned workout actually hits the selected time budget:
    // - If under budget (e.g. 60m/75m or sparse gym), add sets up to 5 on compounds/blocks.
    // - If over budget (e.g. tight 20m or when Plyo + Cardio are active), trim sets down to 2 starting from trailing accessories.
    if !main_blocks.is_empty() {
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
        while total_work_min(&main_blocks) > work_budget + 2.0 && shrink_safety < 24 {
            shrink_safety += 1;
            let mut trimmed = false;
            for b in main_blocks.iter_mut().rev() {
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

    // Order blocks: Plyo Primer (fresh CNS) -> Main Lifts -> Cardio / Conditioning Finisher
    let mut blocks = Vec::with_capacity(plyo_blocks.len() + main_blocks.len() + cardio_blocks.len());
    blocks.extend(plyo_blocks);
    blocks.extend(main_blocks);
    blocks.extend(cardio_blocks);

    // Warm-up ramp for first main working exercise
    let warmup_ramp = if req.include_warmup {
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
    let stretch_exercise_ids = if req.include_stretch {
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

    let work_est = total_work_min(&blocks);
    let estimated_duration_min = (work_est + warmup_min_f + stretch_min_f).ceil() as u16;

    PlannedWorkout {
        recommended_split,
        chosen_split,
        target_duration_min: req.target_duration_min,
        estimated_duration_min,
        warmup_min: warmup_min_f.round() as u16,
        plyo_min: plyo_est.round() as u16,
        cardio_min: cardio_est.round() as u16,
        stretch_min: stretch_min_f.round() as u16,
        plyo_note,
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
/// Always allows `ManualOnly` and `Advanced` RepDB entries so users can manually choose any lift,
/// while hard-filtering `Excluded` exercises and prioritizing `Favorite` and `Mainstream` options.
pub fn rank_similar_swaps(
    catalog: &ExerciseCatalog,
    current: &ExerciseSpec,
    current_is_capped: bool,
    location_equipment: &[LocationEquipment],
    history: &[WorkoutSet],
    exercise_preferences: &HashMap<String, ExercisePreference>,
    limit: usize,
) -> Vec<SwapCandidate> {
    let cur_primary: HashSet<MuscleGroup> = current.primary_muscles().collect();
    let mut out = Vec::new();

    for cand in catalog.by_pattern(current.pattern) {
        if cand.id == current.id || cand.category != current.category {
            continue;
        }
        if exercise_preferences.get(&cand.id) == Some(&ExercisePreference::Excluded) {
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
    });
    out.truncate(limit);
    out
}

/// Counts same-pattern available exercises currently hidden from Swap by `Excluded` preference.
pub fn count_excluded_swaps(
    catalog: &ExerciseCatalog,
    current: &ExerciseSpec,
    location_equipment: &[LocationEquipment],
    exercise_preferences: &HashMap<String, ExercisePreference>,
) -> usize {
    let cur_primary: HashSet<MuscleGroup> = current.primary_muscles().collect();
    catalog
        .by_pattern(current.pattern)
        .into_iter()
        .filter(|cand| {
            if cand.id == current.id || cand.category != current.category {
                return false;
            }
            if exercise_preferences.get(&cand.id) != Some(&ExercisePreference::Excluded) {
                return false;
            }
            if !exercise_available(cand, location_equipment) {
                return false;
            }
            let cand_primary: HashSet<MuscleGroup> = cand.primary_muscles().collect();
            let overlap = if cur_primary.is_empty() {
                0.0
            } else {
                (cur_primary.intersection(&cand_primary).count() as f32) / (cur_primary.len() as f32)
            };
            overlap >= 0.5
        })
        .count()
}
