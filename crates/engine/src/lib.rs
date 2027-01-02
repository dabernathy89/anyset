//! Adaptive programming engine: hybrid recovery, time-budget packing,
//! RIR/RPE double progression, equipment weight-cap adaptation ladder,
//! and similar-exercise swap ranking.

mod conditioning;
pub mod custom;
pub mod planner;
pub mod prescription;
pub mod recovery;
pub mod schedule;
mod starting_load;

pub use custom::{
    CustomPlanRequest, custom_workout_from_planned, custom_workout_from_session,
    materialize_custom_workout, prescribe_unconstrained_for_history,
};
pub use planner::{
    BlockRole, HARD_SESSION_MUSCLE_CAP, PlanRequest, PlannedBlock, PlannedWorkout, SwapCandidate,
    WarmupMobilityDrill, assign_pre_set_warmups, build_reason_summary,
    compute_slot_pre_set_warmups, effective_session_muscle_cap, estimate_block_min,
    estimate_pre_set_warmup_min, exercise_available, per_session_muscle_cap, plan_workout,
    prescribe_for_history, rank_similar_swaps, rank_similar_swaps_unconstrained,
};
pub use prescription::{
    HIGH_REP_TEMPO_MIN_REPS, LoadBasis, PrescribedExercise, TempoPhases, WarmupRampSet,
    automatic_tempo_for_exercise, calculate_feeler_warmup, calculate_warmup_ramp,
    display_to_total_load, display_to_total_load_opt, format_tempo_cue_readable, parse_tempo_cue,
    prescribe_exercise, prescribe_unconstrained_exercise, total_to_display_setting,
    total_to_display_setting_opt, unconstrained_warmup_constraint,
};
pub use recovery::{
    ExerciseTrendSummary, MuscleStatus, ReacclimationNotice, RecoverySnapshot, WorkingE1rmEstimate,
    best_exercise_e1rm_lb, compute_exercise_trend, compute_recovery, counts_toward_weekly_volume,
    detect_reacclimation, estimate_e1rm_epley, projected_reps_at_load,
    reacclimation_factor_for_days, target_load_from_e1rm, weekly_window_start,
    working_exercise_e1rm,
};
pub use conditioning::ready_made_station_workout;
pub use schedule::{TrainingGoal, TrainingProfile, recommend_split};
pub use starting_load::retune_starting_guess;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use anyset_catalog::ExerciseCatalog;
    use anyset_domain::{
        AutoPickTier, BandSpec, BandUses, CapStrategy, EquipmentConstraint, ExerciseCategory,
        ExercisePreference, ExecutionMode, LocationEquipment, MovementPattern, MuscleGroup,
        MuscleTarget, PreSetWarmupMode, PulleyRatio, SetKind, SplitKind, WorkoutSet,
    };
    use proptest::prelude::*;

    use super::*;

    fn load_real_catalog() -> ExerciseCatalog {
        static REAL_CAT: std::sync::OnceLock<ExerciseCatalog> = std::sync::OnceLock::new();
        REAL_CAT
            .get_or_init(|| {
                let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .to_path_buf();
                ExerciseCatalog::from_files(
                    &root.join("data/sources/repdb/exercises.json"),
                    Some(&root.join("data/overrides/enrichment.toml")),
                )
                .expect("real RepDB catalog loads")
            })
            .clone()
    }

    fn home_gym_equipment() -> Vec<LocationEquipment> {
        vec![
            LocationEquipment {
                location_id: "home".into(),
                equipment_id: "dumbbell_pair".into(),
                available: true,
                constraint: EquipmentConstraint::FreeWeight {
                    per_hand: true,
                    min_lb: 5.0,
                    max_lb: 55.0,
                    increment_lb: 5.0,
                    discrete_lb: None,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "home".into(),
                equipment_id: "adjustable_bench".into(),
                available: true,
                constraint: EquipmentConstraint::Station {
                    supports_added_weight: false,
                    max_added_weight_lb: None,
                    added_weight_increment_lb: None,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "home".into(),
                equipment_id: "resistance_bands".into(),
                available: true,
                constraint: EquipmentConstraint::ResistanceBands {
                    bands: vec![
                        BandSpec {
                            id: "b1a".into(),
                            effective_lb: 15.0,
                            min_lb: None,
                            max_lb: None,
                            color_tag: Some("red".into()),
                        },
                        BandSpec {
                            id: "b1b".into(),
                            effective_lb: 15.0,
                            min_lb: None,
                            max_lb: None,
                            color_tag: Some("red".into()),
                        },
                        BandSpec {
                            id: "b2".into(),
                            effective_lb: 35.0,
                            min_lb: Some(25.0),
                            max_lb: Some(50.0),
                            color_tag: None,
                        },
                    ],
                    allow_stacking: true,
                    uses: BandUses {
                        standalone: true,
                        assistance: true,
                        cap_boost: true,
                    },
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
        ]
    }

    #[test]
    fn home_gym_55lb_dumbbell_cap_adapts_chest_press_and_drops_90pct_ramp() {
        let cat = load_real_catalog();
        let home = home_gym_equipment();
        let press = cat.get("db-bench-press").unwrap();

        // Commercial baseline: 65 lb each (130 total) x 10 @ 2 RIR -> e1RM = 182 lb
        let e1rm = estimate_e1rm_epley(130.0, 10, 2.0);
        assert!((e1rm - 182.0).abs() < 0.01);

        let p = prescribe_exercise(&cat, press, &home, e1rm, 2.0);
        assert_eq!(p.display_setting_lb, 55.0);
        assert_eq!(p.total_load_lb, 110.0);
        assert!(p.reps_min >= 15 && p.reps_max <= 18);
        assert_eq!(p.suggested_band_boost_lb, Some(15.0));

        let cap = p.cap_adaptation.expect("must report cap adaptation");
        assert_eq!(cap.strategy, CapStrategy::RepExpand);
        assert_eq!(cap.baseline_reps, (8, 12));

        // Warm-up ramp drops the 90% set because working reps >= 15
        let ramp = calculate_warmup_ramp(p.display_setting_lb, p.reps_min, &home[0].constraint);
        assert_eq!(ramp.len(), 2);
        assert_eq!(ramp[0].display_setting_lb, 25.0);
        assert_eq!(ramp[1].display_setting_lb, 40.0);
    }

    #[test]
    fn cable_2_to_1_pulley_and_weighted_band_stacking_work_accurately() {
        let stack = EquipmentConstraint::SelectorizedStack {
            min_lb: 10.0,
            max_lb: 200.0,
            increment_lb: 10.0,
            add_on_pin_lb: Some(5.0),
            pulley_ratio: PulleyRatio::TwoToOne,
        };
        let settings = stack.available_settings_lb();
        assert!(settings.contains(&105.0));
        // 60 lb effective load on a 2:1 pulley needs 120 lb pin setting
        assert_eq!(
            total_to_display_setting(60.0, anyset_domain::LoadDisplayMode::StackSetting, &stack),
            120.0
        );

        let bands = &home_gym_equipment()[2].constraint;
        let band_loads = bands.available_settings_lb();
        assert!(band_loads.contains(&15.0));
        assert!(band_loads.contains(&30.0)); // 15 + 15 pair stacked
        assert!(band_loads.contains(&35.0));
        assert!(band_loads.contains(&50.0)); // 15 + 35 stacked
        assert!(band_loads.contains(&65.0)); // 15 + 15 + 35 stacked
    }

    #[test]
    fn mid_block_swap_credits_each_set_to_its_own_exercise_and_conditioning_fatigues_legs() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();

        // Set 1: DB Bench Press, Set 2: swapped mid-block to Dumbbell Floor Press
        let history = vec![
            WorkoutSet {
                id: "s1".into(),
                block_id: "b1".into(),
                exercise_id: "db-bench-press".into(),
                set_index: 0,
                set_kind: SetKind::Working,
                target_weight_lb: Some(110.0),
                target_reps_min: Some(15),
                target_reps_max: Some(17),
                target_rir: Some(2.0),
                actual_weight_lb: Some(110.0),
                actual_reps: Some(16),
                actual_rir: Some(2.0),
                target_distance_m: None,
                target_duration_sec: None,
                target_pace_sec_per_km: None,
                actual_distance_m: None,
                actual_duration_sec: None,
                actual_pace_sec_per_km: None,
                actual_watts: None,
                actual_calories: None,
                actual_rpe: None,
                actual_rest_sec: Some(120),
                completed_at: Some(now - 7200),
            },
            WorkoutSet {
                id: "s2".into(),
                block_id: "b1".into(),
                exercise_id: "dumbbell-floor-press".into(),
                set_index: 1,
                set_kind: SetKind::Working,
                target_weight_lb: Some(110.0),
                target_reps_min: Some(12),
                target_reps_max: Some(15),
                target_rir: Some(2.0),
                actual_weight_lb: Some(110.0),
                actual_reps: Some(14),
                actual_rir: Some(2.0),
                target_distance_m: None,
                target_duration_sec: None,
                target_pace_sec_per_km: None,
                actual_distance_m: None,
                actual_duration_sec: None,
                actual_pace_sec_per_km: None,
                actual_watts: None,
                actual_calories: None,
                actual_rpe: None,
                actual_rest_sec: Some(120),
                completed_at: Some(now - 7000),
            },
        ];

        let rec = compute_recovery(&cat, &targets, &history, now, 0);
        assert_eq!(rec.muscles[&MuscleGroup::Chest].weekly_effective_sets, 2.0);
        // e1RM stays cleanly separated per exercise_id
        assert!(best_exercise_e1rm_lb("db-bench-press", &history).unwrap() > best_exercise_e1rm_lb("dumbbell-floor-press", &history).unwrap());

        let empty_prefs = HashMap::new();
        // Plan a 45-min Home Gym workout with an explicit Upper override
        let plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home_gym_equipment(),
                history: &history,
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: true,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert_eq!(plan.chosen_split, SplitKind::Upper);
        assert!(!plan.blocks.is_empty());
        assert!(!plan.stretch_exercise_ids.is_empty());

        // Similar swaps for DB Chest Press at Home Gym return real RepDB alternatives
        let swaps = rank_similar_swaps(
            &cat,
            cat.get("db-bench-press").unwrap(),
            true,
            &home_gym_equipment(),
            &history,
            2.0,
            &empty_prefs,
            now,
            false,
            5,
        );
        assert!(!swaps.is_empty());
    }

    proptest! {
        #[test]
        fn prescribed_load_never_exceeds_location_cap_and_always_matches_valid_increment(
            max_db in 15.0f32..120.0f32,
            step in prop_oneof![
                Just(0.5f32),
                Just(1.0f32),
                Just(1.25f32),
                Just(2.0f32),
                Just(2.5f32),
                Just(3.0f32),
                Just(5.0f32),
                Just(7.5f32),
                Just(10.0f32),
                Just(12.5f32)
            ],
            e1rm in 60.0f32..360.0f32,
        ) {
            let cat = load_real_catalog();
            let press = cat.get("db-bench-press").unwrap();
            let constraint = EquipmentConstraint::FreeWeight {
                per_hand: true,
                min_lb: 5.0,
                max_lb: max_db,
                increment_lb: step,
                discrete_lb: None,
            };
            let eq = vec![
                LocationEquipment {
                    location_id: "loc".into(),
                    equipment_id: "dumbbell_pair".into(),
                    available: true,
                    constraint: constraint.clone(),
                    custom_photo_uri: None,
                    notes: None,
                    updated_at: 1,
                },
                LocationEquipment {
                    location_id: "loc".into(),
                    equipment_id: "adjustable_bench".into(),
                    available: true,
                    constraint: EquipmentConstraint::Station {
                        supports_added_weight: false,
                        max_added_weight_lb: None,
                        added_weight_increment_lb: None,
                    },
                    custom_photo_uri: None,
                    notes: None,
                    updated_at: 1,
                },
            ];

            let p = prescribe_exercise(&cat, press, &eq, e1rm, 2.0);
            let valid = constraint.available_settings_lb();
            let max_valid = *valid.last().unwrap();

            prop_assert!(p.display_setting_lb <= max_valid + 1e-3);
            prop_assert!(
                valid.iter().any(|&w| (w - p.display_setting_lb).abs() < 1e-3),
                "prescribed {} not in valid settings {:?}",
                p.display_setting_lb,
                valid
            );
            prop_assert!(p.reps_min <= p.reps_max);
            prop_assert!(p.reps_max <= 30);
        }
    }

    fn synthetic_hybrid_catalog() -> ExerciseCatalog {
        use anyset_domain::{
            ExerciseCategory, ExerciseSpec, LoadDisplayMode, MovementPattern, MuscleContribution,
        };
        let mc = |muscle, weight| MuscleContribution { muscle, weight };
        let spec = |id: &str,
                    name: &str,
                    category: ExerciseCategory,
                    pattern: MovementPattern,
                    eq: &str,
                    muscles: Vec<MuscleContribution>| ExerciseSpec {
            id: id.into(),
            name: name.into(),
            category,
            pattern,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: eq == "none",
            load_display: if eq == "dumbbell_pair" {
                LoadDisplayMode::PerHandPair
            } else if eq == "none" {
                LoadDisplayMode::BodyweightPlus
            } else {
                LoadDisplayMode::TotalLoad
            },
            primary_equipment: eq.into(),
            extra_equipment: vec![],
            muscles,
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 1.0,
            warmup_eligible: category == ExerciseCategory::Strength,
            instructions: vec![],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };

        ExerciseCatalog::from_specs(vec![
            spec(
                "db-squat",
                "DB Goblet Squat",
                ExerciseCategory::Strength,
                MovementPattern::Squat,
                "dumbbell_pair",
                vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 0.5)],
            ),
            spec(
                "db-rdl",
                "DB RDL",
                ExerciseCategory::Strength,
                MovementPattern::Hinge,
                "dumbbell_pair",
                vec![mc(MuscleGroup::Hamstrings, 1.0), mc(MuscleGroup::Glutes, 1.0)],
            ),
            spec(
                "db-press",
                "DB Bench Press",
                ExerciseCategory::Strength,
                MovementPattern::HorizontalPush,
                "dumbbell_pair",
                vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::Triceps, 0.5)],
            ),
            spec(
                "db-row",
                "DB Row",
                ExerciseCategory::Strength,
                MovementPattern::HorizontalPull,
                "dumbbell_pair",
                vec![mc(MuscleGroup::Lats, 1.0), mc(MuscleGroup::UpperBack, 1.0)],
            ),
            spec(
                "box-jump",
                "Box Jump",
                ExerciseCategory::Plyometrics,
                MovementPattern::Plyometric,
                "plyo_box",
                vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 0.5)],
            ),
            spec(
                "broad-jump",
                "Broad Jump",
                ExerciseCategory::Plyometrics,
                MovementPattern::Plyometric,
                "none",
                vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 1.0)],
            ),
            spec(
                "plyo-push-up",
                "Plyo Push-Up",
                ExerciseCategory::Plyometrics,
                MovementPattern::Plyometric,
                "none",
                vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::Triceps, 0.5)],
            ),
            spec(
                "rower-intervals",
                "RowErg Intervals",
                ExerciseCategory::Cardio,
                MovementPattern::Conditioning,
                "rower",
                vec![mc(MuscleGroup::Lats, 1.0), mc(MuscleGroup::Quads, 0.5)],
            ),
            spec(
                "burpee-intervals",
                "Burpee Conditioning",
                ExerciseCategory::Cardio,
                MovementPattern::Conditioning,
                "none",
                vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Chest, 0.5)],
            ),
        ])
    }

    #[test]
    fn optional_plyo_primer_and_cardio_finisher_schedule_and_budget_inside_duration() {
        let cat = synthetic_hybrid_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);

        let mut eq = home_gym_equipment();
        eq.push(LocationEquipment {
            location_id: "home".into(),
            equipment_id: "rower".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 1,
        });

        let empty_prefs = HashMap::new();
        let plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Lower),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: true,
                include_cardio: true,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );

        assert_eq!(plan.chosen_split, SplitKind::Lower);
        assert!(plan.blocks.len() >= 3);
        // Plyo primer comes BEFORE main lifting (and does NOT use unavailable plyo_box)
        assert_eq!(plan.blocks.first().unwrap().role, BlockRole::PlyoPrimer);
        assert_eq!(plan.blocks.first().unwrap().exercises[0].exercise_id, "broad-jump");
        // Cardio finisher comes AFTER main lifting and prefers available RowErg
        let last = plan.blocks.last().unwrap();
        assert_eq!(last.role, BlockRole::CardioFinisher);
        assert_eq!(last.exercises[0].exercise_id, "rower-intervals");
        assert_eq!(last.execution_mode, anyset_domain::ExecutionMode::ForTime);
        // Warm-up ramp targets the opening Main strength lift, not the bodyweight plyo primer
        assert!(!plan.warmup_ramp.is_empty());
        // Total estimated duration stays budgeted near target_duration_min (45m)
        assert!(plan.plyo_min > 0 && plan.cardio_min > 0);
        assert!(
            plan.estimated_duration_min <= 52,
            "expected budgeted duration near 45m, got {}m",
            plan.estimated_duration_min
        );

        // Standalone Conditioning split still works end-to-end
        let cond_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Conditioning),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert_eq!(cond_plan.chosen_split, SplitKind::Conditioning);
        assert!(!cond_plan.blocks.is_empty());
        assert!(cond_plan.blocks.iter().all(|b| b.role == BlockRole::Main));
    }

    #[test]
    fn plyo_guardrail_skips_lower_plyometrics_when_legs_are_fatigued() {
        let cat = synthetic_hybrid_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let mut rec = compute_recovery(&cat, &targets, &[], now, 0);

        // Simulate wrecked lower body while upper body stays fresh
        for m in [
            MuscleGroup::Quads,
            MuscleGroup::Hamstrings,
            MuscleGroup::Glutes,
            MuscleGroup::Calves,
        ] {
            if let Some(st) = rec.muscles.get_mut(&m) {
                st.readiness = 0.30;
            }
        }

        let empty_prefs = HashMap::new();
        // Upper day can still pick fresh upper-body plyos (Plyo Push-Up)
        let upper_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home_gym_equipment(),
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: true,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert_eq!(upper_plan.blocks[0].role, BlockRole::PlyoPrimer);
        assert_eq!(upper_plan.blocks[0].exercises[0].exercise_id, "plyo-push-up");

        // When systemic readiness is depleted, plyometrics are suppressed completely
        rec.systemic_readiness = 0.35;
        let fatigued_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home_gym_equipment(),
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Lower),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: true,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert!(
            fatigued_plan
                .blocks
                .iter()
                .all(|b| b.role != BlockRole::PlyoPrimer)
        );
        assert!(fatigued_plan.plyo_note.is_some());
    }

    #[test]
    fn disabling_supersets_produces_only_sequential_blocks_within_time_budget() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let empty_prefs = HashMap::new();

        let plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home_gym_equipment(),
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: true,
                allow_supersets: false,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );

        assert!(!plan.blocks.is_empty());
        assert!(
            plan.blocks
                .iter()
                .all(|b| b.execution_mode != anyset_domain::ExecutionMode::Superset),
            "expected zero superset blocks when allow_supersets is false"
        );
        assert!(
            plan.estimated_duration_min <= 52,
            "expected plan near 45m budget, got {}m",
            plan.estimated_duration_min
        );
    }

    #[test]
    fn default_target_rir_and_rest_scale_flow_into_plan_and_swaps() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let home = home_gym_equipment();
        let empty_prefs = HashMap::new();

        let short_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: false,
                default_target_rir: 1.0,
                rest_duration_scale: 0.75,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        let std_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: false,
                default_target_rir: 1.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        let ext_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: false,
                default_target_rir: 3.0,
                rest_duration_scale: 1.25,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );

        assert!(!short_plan.blocks.is_empty());
        for blk in &short_plan.blocks {
            assert!(blk.rest_between_sets_sec >= 30 && blk.rest_between_sets_sec <= 300);
            assert_eq!(blk.rest_between_sets_sec % 15, 0);
            for ex in &blk.exercises {
                assert_eq!(ex.target_rir, 1.0);
            }
        }
        assert!(
            short_plan.blocks[0].rest_between_sets_sec <= std_plan.blocks[0].rest_between_sets_sec
                && std_plan.blocks[0].rest_between_sets_sec
                    <= ext_plan.blocks[0].rest_between_sets_sec
        );
        assert!(
            short_plan.blocks[0].rest_between_sets_sec < ext_plan.blocks[0].rest_between_sets_sec,
            "expected 0.75x rest ({}) < 1.25x rest ({})",
            short_plan.blocks[0].rest_between_sets_sec,
            ext_plan.blocks[0].rest_between_sets_sec
        );
        for blk in &ext_plan.blocks {
            for ex in &blk.exercises {
                assert_eq!(ex.target_rir, 3.0);
            }
        }

        let swaps = rank_similar_swaps(
            &cat,
            cat.get("db-bench-press").unwrap(),
            true,
            &home,
            &[],
            1.0,
            &empty_prefs,
            now,
            false,
            5,
        );
        assert!(!swaps.is_empty());
        for cand in swaps {
            assert_eq!(cand.prescribed.target_rir, 1.0);
        }
    }

    #[test]
    fn custom_increments_prescribe_exact_settings_across_plate_stack_and_weighted_station() {
        use anyset_domain::{
            ExerciseCategory, ExerciseSpec, LoadDisplayMode, MovementPattern, MuscleContribution,
            PulleyRatio,
        };

        let make_spec = |id: &str, eq_id: &str, display: LoadDisplayMode| ExerciseSpec {
            id: id.into(),
            name: id.into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: display == LoadDisplayMode::BodyweightPlus,
            load_display: display,
            primary_equipment: eq_id.into(),
            extra_equipment: vec![],
            muscles: vec![MuscleContribution {
                muscle: MuscleGroup::Chest,
                weight: 1.0,
            }],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 120,
            fatigue_cost: 1.0,
            warmup_eligible: true,
            instructions: vec![],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };

        let bb = make_spec("bb-bench", "olympic_barbell", LoadDisplayMode::TotalLoad);
        let cable = make_spec("cable-row", "cable_stack", LoadDisplayMode::StackSetting);
        let dips = make_spec("weighted-dip", "dip_station", LoadDisplayMode::BodyweightPlus);
        let cat = ExerciseCatalog::from_specs(vec![bb.clone(), cable.clone(), dips.clone()]);

        let plate_constraint = EquipmentConstraint::PlateLoaded {
            bar_weight_lb: 45.0,
            max_total_lb: Some(315.0),
            smallest_plate_pair_lb: 1.25,
            plate_pairs: None,
        };
        let stack_constraint = EquipmentConstraint::SelectorizedStack {
            min_lb: 10.0,
            max_lb: 200.0,
            increment_lb: 12.5,
            add_on_pin_lb: Some(2.5),
            pulley_ratio: PulleyRatio::TwoToOne,
        };
        let station_constraint = EquipmentConstraint::Station {
            supports_added_weight: true,
            max_added_weight_lb: Some(90.0),
            added_weight_increment_lb: Some(2.5),
        };

        let eq = vec![
            LocationEquipment {
                location_id: "loc".into(),
                equipment_id: "olympic_barbell".into(),
                available: true,
                constraint: plate_constraint.clone(),
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "loc".into(),
                equipment_id: "cable_stack".into(),
                available: true,
                constraint: stack_constraint.clone(),
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "loc".into(),
                equipment_id: "dip_station".into(),
                available: true,
                constraint: station_constraint.clone(),
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
        ];

        let p_bb = prescribe_exercise(&cat, &bb, &eq, 165.0, 2.0);
        let bb_valid = plate_constraint.available_settings_lb();
        assert!(
            bb_valid.iter().any(|&w| (w - p_bb.display_setting_lb).abs() < 1e-3),
            "barbell {} not in valid settings",
            p_bb.display_setting_lb
        );
        // Verify fractional micro-plate setting actually snapped closer than 5 lb steps
        assert!(
            ((p_bb.display_setting_lb - 45.0) / 1.25).fract().abs() < 1e-3
                || (1.0 - ((p_bb.display_setting_lb - 45.0) / 1.25).fract().abs()) < 1e-3
        );

        let p_cable = prescribe_exercise(&cat, &cable, &eq, 105.0, 2.0);
        let cable_valid = stack_constraint.available_settings_lb();
        assert!(
            cable_valid.iter().any(|&w| (w - p_cable.display_setting_lb).abs() < 1e-3),
            "cable {} not in valid settings",
            p_cable.display_setting_lb
        );

        let p_dip = prescribe_exercise(&cat, &dips, &eq, 55.0, 2.0);
        let dip_valid = station_constraint.available_settings_lb();
        assert!(
            dip_valid.iter().any(|&w| (w - p_dip.display_setting_lb).abs() < 1e-3),
            "dip {} not in valid settings",
            p_dip.display_setting_lb
        );
    }

    #[test]
    fn plate_pairs_inventory_computes_exact_achievable_barbell_loads() {
        use anyset_domain::{
            ExerciseCategory, ExerciseSpec, LoadDisplayMode, MovementPattern, MuscleContribution,
        };

        let bb = ExerciseSpec {
            id: "bb-bench".into(),
            name: "Barbell Bench".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "olympic_barbell".into(),
            extra_equipment: vec![],
            muscles: vec![MuscleContribution {
                muscle: MuscleGroup::Chest,
                weight: 1.0,
            }],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 120,
            fatigue_cost: 1.0,
            warmup_eligible: true,
            instructions: vec![],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };
        let cat = ExerciseCatalog::from_specs(vec![bb.clone()]);
        let constraint = EquipmentConstraint::PlateLoaded {
            bar_weight_lb: 45.0,
            max_total_lb: Some(405.0),
            smallest_plate_pair_lb: 5.0,
            plate_pairs: Some(vec![(45.0, 1), (10.0, 1)]),
        };
        assert_eq!(
            constraint.available_settings_lb(),
            vec![45.0, 65.0, 135.0, 155.0]
        );
        let eq = vec![LocationEquipment {
            location_id: "loc".into(),
            equipment_id: "olympic_barbell".into(),
            available: true,
            constraint: constraint.clone(),
            custom_photo_uri: None,
            notes: None,
            updated_at: 1,
        }];

        // Target between 65 and 135 snaps strictly to 65
        let p_mid = prescribe_exercise(&cat, &bb, &eq, 160.0, 2.0);
        assert_eq!(p_mid.display_setting_lb, 65.0);
        assert!(p_mid.cap_adaptation.is_some());

        // Heavy e1RM caps strictly at max achievable inventory load (155 lb, NOT 405 lb)
        let p_heavy = prescribe_exercise(&cat, &bb, &eq, 280.0, 2.0);
        assert_eq!(p_heavy.display_setting_lb, 155.0);
        assert!(p_heavy.cap_adaptation.is_some());
    }

    #[test]
    fn discrete_weight_list_and_station_added_weight_cap_respected_by_planner() {
        use anyset_domain::{
            ExerciseCategory, ExerciseSpec, LoadDisplayMode, MovementPattern, MuscleContribution,
        };

        let kb = ExerciseSpec {
            id: "kb-press".into(),
            name: "KB Press".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::VerticalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::SingleImplement,
            primary_equipment: "kettlebells".into(),
            extra_equipment: vec![],
            muscles: vec![MuscleContribution {
                muscle: MuscleGroup::FrontDelts,
                weight: 1.0,
            }],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 0.9,
            warmup_eligible: false,
            instructions: vec![],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };
        let pullup = ExerciseSpec {
            id: "weighted-pullup".into(),
            name: "Weighted Pull-Up".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::VerticalPull,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "pullup_bar".into(),
            extra_equipment: vec![],
            muscles: vec![MuscleContribution {
                muscle: MuscleGroup::Lats,
                weight: 1.0,
            }],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 6,
            default_rep_max: 10,
            default_rest_sec: 120,
            fatigue_cost: 1.0,
            warmup_eligible: false,
            instructions: vec![],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };
        let cat = ExerciseCatalog::from_specs(vec![kb.clone(), pullup.clone()]);

        let eq = vec![
            LocationEquipment {
                location_id: "loc".into(),
                equipment_id: "kettlebells".into(),
                available: true,
                constraint: EquipmentConstraint::FreeWeight {
                    per_hand: false,
                    min_lb: 15.0,
                    max_lb: 53.0,
                    increment_lb: 5.0,
                    discrete_lb: Some(vec![15.0, 25.0, 35.0, 53.0]),
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "loc".into(),
                equipment_id: "pullup_bar".into(),
                available: true,
                constraint: EquipmentConstraint::Station {
                    supports_added_weight: true,
                    max_added_weight_lb: Some(45.0),
                    added_weight_increment_lb: Some(5.0),
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
        ];

        let p_kb = prescribe_exercise(&cat, &kb, &eq, 68.0, 2.0);
        assert!(
            [15.0, 25.0, 35.0, 53.0]
                .iter()
                .any(|&w| (w - p_kb.display_setting_lb).abs() < 1e-3),
            "kb load {} not in discrete list",
            p_kb.display_setting_lb
        );

        let p_pu = prescribe_exercise(&cat, &pullup, &eq, 120.0, 2.0);
        assert!(
            p_pu.display_setting_lb <= 45.0 + 1e-3,
            "weighted pull-up load {} exceeded station cap 45 lb",
            p_pu.display_setting_lb
        );
        assert_eq!(p_pu.display_setting_lb, 45.0);
        assert!(p_pu.cap_adaptation.is_some());

        // Disabling added weight prescribes 0 lb (bodyweight only)
        let bw_eq = vec![LocationEquipment {
            location_id: "loc".into(),
            equipment_id: "pullup_bar".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: Some(45.0),
                added_weight_increment_lb: Some(5.0),
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 1,
        }];
        let p_bw = prescribe_exercise(&cat, &pullup, &bw_eq, 120.0, 2.0);
        assert_eq!(p_bw.display_setting_lb, 0.0);
        assert!(p_bw.cap_adaptation.is_none());
    }

    #[test]
    fn compute_exercise_trend_calculates_30d_delta_and_chronological_points() {
        let now = 1_798_500_000i64;
        let mk = |id: &str, ex: &str, w: f32, reps: u16, rir: f32, kind: SetKind, ts: i64| {
            WorkoutSet {
                id: id.into(),
                block_id: "b".into(),
                exercise_id: ex.into(),
                set_index: 0,
                set_kind: kind,
                target_weight_lb: Some(w),
                target_reps_min: Some(reps),
                target_reps_max: Some(reps),
                target_rir: Some(rir),
                actual_weight_lb: Some(w),
                actual_reps: Some(reps),
                actual_rir: Some(rir),
                target_distance_m: None,
                target_duration_sec: None,
                target_pace_sec_per_km: None,
                actual_distance_m: None,
                actual_duration_sec: None,
                actual_pace_sec_per_km: None,
                actual_watts: None,
                actual_calories: None,
                actual_rpe: None,
                actual_rest_sec: None,
                completed_at: Some(ts),
            }
        };

        // 10 sessions across 45 days (tests >8 truncation, warmup exclusion, same-day max, 30d delta)
        let mut history = vec![
            mk("wu", "db-bench-press", 200.0, 10, 0.0, SetKind::Warmup, now - 86_400),
            mk("other", "dumbbell-floor-press", 180.0, 10, 0.0, SetKind::Working, now - 86_400),
        ];
        let day_offsets = [45, 38, 25, 20, 16, 12, 9, 6, 3, 1];
        let weights = [100.0f32, 105.0, 110.0, 115.0, 112.5, 117.5, 120.0, 122.5, 125.0, 130.0];
        for (i, (&d, &w)) in day_offsets.iter().zip(weights.iter()).enumerate() {
            let ts = now - d * 86_400;
            // Lower set same day should be ignored in favor of higher set
            history.push(mk(&format!("lo-{i}"), "db-bench-press", w - 10.0, 8, 2.0, SetKind::Working, ts));
            history.push(mk(&format!("hi-{i}"), "db-bench-press", w, 10, 2.0, SetKind::Working, ts + 120));
        }

        let trend = compute_exercise_trend("db-bench-press", &history, now).unwrap();
        assert_eq!(trend.points_lb.len(), 8);
        assert_eq!(trend.session_count, 10);
        assert_eq!(trend.last_performed_at, now - 86_400 + 120);
        // Oldest of the last 8 points corresponds to day 25 (110 lb x 10 @ 2 RIR -> 154 lb)
        let expected_d25 = estimate_e1rm_epley(110.0, 10, 2.0);
        let expected_latest = estimate_e1rm_epley(130.0, 10, 2.0);
        assert!((trend.points_lb[0] - expected_d25).abs() < 0.01);
        assert!((trend.points_lb[7] - expected_latest).abs() < 0.01);
        assert!((trend.latest_e1rm_lb - expected_latest).abs() < 0.01);
        assert!((trend.best_e1rm_lb - expected_latest).abs() < 0.01);
        // 30d delta compares newest (d1) vs earliest inside [now - 30d, now] (d25)
        assert!((trend.delta_30d_lb.unwrap() - (expected_latest - expected_d25)).abs() < 0.01);

        // Single exposure returns delta_30d_lb: None
        let single = compute_exercise_trend("dumbbell-floor-press", &history, now).unwrap();
        assert_eq!(single.points_lb.len(), 1);
        assert_eq!(single.delta_30d_lb, None);

        // All exposures older than 30d return delta_30d_lb: None
        let old_hist = vec![
            mk("old-1", "deadlift", 225.0, 5, 2.0, SetKind::Working, now - 60 * 86_400),
            mk("old-2", "deadlift", 245.0, 5, 2.0, SetKind::Working, now - 40 * 86_400),
        ];
        let old_trend = compute_exercise_trend("deadlift", &old_hist, now).unwrap();
        assert_eq!(old_trend.delta_30d_lb, None);

        // Myo-rep mini-bursts are fragments of the opening set, so they never form a data point,
        // even when a high-RIR entry would give them the higher e1RM.
        let myo = vec![
            mk("open", "lateral-raise", 30.0, 16, 1.0, SetKind::Working, now - 86_400),
            mk("mini", "lateral-raise", 60.0, 5, 3.0, SetKind::MyoMini, now - 86_400 + 30),
        ];
        let myo_trend = compute_exercise_trend("lateral-raise", &myo, now).unwrap();
        assert_eq!(myo_trend.points_lb, vec![estimate_e1rm_epley(30.0, 16, 1.0)]);
        assert_eq!(myo_trend.last_performed_at, now - 86_400);
        assert!(compute_exercise_trend("lateral-raise", &myo[1..], now).is_none());
    }

    fn commercial_gym_equipment() -> Vec<LocationEquipment> {
        let station = |id: &str| LocationEquipment {
            location_id: "comm".into(),
            equipment_id: id.into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 1,
        };
        let mut eq = vec![
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "dumbbell_pair".into(),
                available: true,
                constraint: EquipmentConstraint::FreeWeight {
                    per_hand: true,
                    min_lb: 5.0,
                    max_lb: 120.0,
                    increment_lb: 5.0,
                    discrete_lb: None,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "olympic_barbell".into(),
                available: true,
                constraint: EquipmentConstraint::PlateLoaded {
                    bar_weight_lb: 45.0,
                    max_total_lb: Some(500.0),
                    smallest_plate_pair_lb: 5.0,
                    plate_pairs: None,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "cable_stack".into(),
                available: true,
                constraint: EquipmentConstraint::SelectorizedStack {
                    min_lb: 10.0,
                    max_lb: 200.0,
                    increment_lb: 10.0,
                    add_on_pin_lb: Some(5.0),
                    pulley_ratio: PulleyRatio::TwoToOne,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "lat_pulldown_stack".into(),
                available: true,
                constraint: EquipmentConstraint::SelectorizedStack {
                    min_lb: 10.0,
                    max_lb: 250.0,
                    increment_lb: 10.0,
                    add_on_pin_lb: Some(5.0),
                    pulley_ratio: PulleyRatio::OneToOne,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "selectorized_machine".into(),
                available: true,
                constraint: EquipmentConstraint::SelectorizedStack {
                    min_lb: 10.0,
                    max_lb: 300.0,
                    increment_lb: 10.0,
                    add_on_pin_lb: Some(5.0),
                    pulley_ratio: PulleyRatio::OneToOne,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "leg_press".into(),
                available: true,
                constraint: EquipmentConstraint::PlateLoaded {
                    bar_weight_lb: 90.0,
                    max_total_lb: Some(900.0),
                    smallest_plate_pair_lb: 5.0,
                    plate_pairs: None,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "smith_machine".into(),
                available: true,
                constraint: EquipmentConstraint::PlateLoaded {
                    bar_weight_lb: 25.0,
                    max_total_lb: Some(450.0),
                    smallest_plate_pair_lb: 5.0,
                    plate_pairs: None,
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
            LocationEquipment {
                location_id: "comm".into(),
                equipment_id: "pullup_bar".into(),
                available: true,
                constraint: EquipmentConstraint::Station {
                    supports_added_weight: true,
                    max_added_weight_lb: Some(90.0),
                    added_weight_increment_lb: Some(5.0),
                },
                custom_photo_uri: None,
                notes: None,
                updated_at: 1,
            },
        ];
        for id in [
            "adjustable_bench",
            "power_rack",
            "squat_rack",
            "dip_station",
            "back_extension",
            "ez_bar",
            "kettlebells",
            "resistance_bands",
        ] {
            eq.push(station(id));
        }
        eq
    }

    #[test]
    fn auto_planner_only_picks_mainstream_lifts_and_gates_advanced_behind_opt_in() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let eq = commercial_gym_equipment();
        let empty_prefs = HashMap::new();

        for split in [
            SplitKind::Lower,
            SplitKind::Upper,
            SplitKind::FullBody,
            SplitKind::Push,
            SplitKind::Pull,
            SplitKind::ArmsDelts,
            SplitKind::ChestBack,
        ] {
            let plan = plan_workout(
                &cat,
                &PlanRequest {
                    location_equipment: &eq,
                    history: &[],
                    recovery: &rec,
                    target_duration_min: 75,
                    split_override: Some(split),
                    include_warmup: false,
                    include_pre_set_warmups: false,
                    pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: false,
                    allow_supersets: true,
                    default_target_rir: 2.0,
                    rest_duration_scale: 1.0,
                    exercise_preferences: &empty_prefs,
                    include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                    bypass_reacclimation: false,
                    now_epoch_sec: now,
                    training_profile: TrainingProfile::default(),
                },
            );
            assert!(!plan.blocks.is_empty(), "split {split:?} should produce blocks");
            for b in &plan.blocks {
                for p in &b.exercises {
                    let sp = cat.get(&p.exercise_id).unwrap();
                    assert_eq!(
                        sp.auto_pick_tier,
                        AutoPickTier::Mainstream,
                        "split {split:?} auto-picked non-mainstream lift {} ({:?})",
                        sp.id,
                        sp.auto_pick_tier
                    );
                }
            }
        }

        // Favoriting a ManualOnly lift explicitly allows it into auto-picks
        let mut fav_prefs = HashMap::new();
        let manual_id = cat
            .all()
            .find(|e| {
                e.category == anyset_domain::ExerciseCategory::Strength
                    && e.auto_pick_tier == AutoPickTier::ManualOnly
                    && e.primary_muscles().any(|m| m == MuscleGroup::Chest)
                    && exercise_available(e, &eq)
            })
            .expect("manual-only chest exercise exists")
            .id
            .clone();
        fav_prefs.insert(manual_id.clone(), ExercisePreference::Favorite);
        let fav_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 60,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &fav_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        let picked: Vec<&str> = fav_plan
            .blocks
            .iter()
            .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.as_str()))
            .collect();
        assert!(
            picked.contains(&manual_id.as_str()),
            "favorited ManualOnly exercise {manual_id} should be eligible in auto-picks (got {picked:?})"
        );

        // Favoriting an Advanced lift when opt-in is OFF works, and with opt-in ON Advanced lifts pass the gate
        let mut adv_fav = HashMap::new();
        adv_fav.insert("behind-the-neck-press".to_string(), ExercisePreference::Favorite);
        let adv_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 60,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &adv_fav,
                include_advanced_lifts: true,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        for b in &adv_plan.blocks {
            for p in &b.exercises {
                let sp = cat.get(&p.exercise_id).unwrap();
                assert_ne!(sp.auto_pick_tier, AutoPickTier::ManualOnly);
            }
        }
    }

    #[test]
    fn excluded_exercises_never_appear_in_plan_or_swaps_and_favorites_rank_first() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let eq = commercial_gym_equipment();

        let mut prefs = HashMap::new();
        prefs.insert("db-bench-press".into(), ExercisePreference::Excluded);
        prefs.insert("bench-press".into(), ExercisePreference::Excluded);
        prefs.insert("incline-db-press".into(), ExercisePreference::Favorite);

        let plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        let picked: Vec<&str> = plan
            .blocks
            .iter()
            .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.as_str()))
            .collect();
        assert!(!picked.contains(&"db-bench-press"));
        assert!(!picked.contains(&"bench-press"));
        assert!(picked.contains(&"incline-db-press"));

        // Swaps keep Excluded items reachable at the very bottom (after all non-excluded swaps)
        let cur = cat.get("dumbbell-floor-press").unwrap();
        let swaps = rank_similar_swaps(&cat, cur, false, &eq, &[], 2.0, &prefs, now, false, 10);
        let first_excl = swaps
            .iter()
            .position(|c| prefs.get(&c.exercise_id) == Some(&ExercisePreference::Excluded))
            .expect("excluded lifts stay available at the bottom of swaps");
        assert!(
            first_excl > 0,
            "non-excluded swaps must rank ahead of excluded swaps"
        );
        assert!(
            swaps[first_excl..]
                .iter()
                .all(|c| prefs.get(&c.exercise_id) == Some(&ExercisePreference::Excluded)),
            "all excluded swaps must sit strictly at the bottom of the list"
        );
        assert!(swaps[first_excl..].iter().any(|c| c.exercise_id == "db-bench-press"));
        assert!(swaps[first_excl..].iter().any(|c| c.exercise_id == "bench-press"));

        // Favorite non-chain alternative ranks ahead of neutral non-chain alternatives
        let mut fav_only = HashMap::new();
        fav_only.insert("decline-bench-press".into(), ExercisePreference::Favorite);
        let ranked = rank_similar_swaps(&cat, cur, false, &eq, &[], 2.0, &fav_only, now, false, 10);
        let decline_pos = ranked
            .iter()
            .position(|c| c.exercise_id == "decline-bench-press")
            .expect("decline-bench-press present in swaps");
        let chain_len = ranked
            .iter()
            .filter(|c| cur.cap_escalation_chain.contains(&c.exercise_id))
            .count();
        assert_eq!(
            decline_pos, chain_len,
            "favorite should rank immediately after cap_escalation_chain items"
        );
    }

    #[test]
    fn staple_compounds_stay_stable_over_6_to_8_weeks_while_accessories_rotate() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let eq = commercial_gym_equipment();
        let empty_prefs = HashMap::new();

        let mk_set = |id: &str, ex: &str, ts: i64| WorkoutSet {
            id: id.into(),
            block_id: "b".into(),
            exercise_id: ex.into(),
            set_index: 0,
            set_kind: SetKind::Working,
            target_weight_lb: Some(100.0),
            target_reps_min: Some(8),
            target_reps_max: Some(12),
            target_rir: Some(2.0),
            actual_weight_lb: Some(100.0),
            actual_reps: Some(10),
            actual_rir: Some(2.0),
            target_distance_m: None,
            target_duration_sec: None,
            target_pace_sec_per_km: None,
            actual_distance_m: None,
            actual_duration_sec: None,
            actual_pace_sec_per_km: None,
            actual_watts: None,
            actual_calories: None,
            actual_rpe: None,
            actual_rest_sec: Some(90),
            completed_at: Some(ts),
        };

        // Case 1: Primary compound performed 30 days ago (within 6-8 weeks) stays prioritized
        let baseline_rec = compute_recovery(&cat, &targets, &[], now, 0);
        let compound_hist = vec![mk_set("c1", "decline-bench-press", now - 30 * 86_400)];
        let stable_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &compound_hist,
                recovery: &baseline_rec,
                target_duration_min: 75,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        let stable_ids: Vec<&str> = stable_plan
            .blocks
            .iter()
            .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.as_str()))
            .collect();
        // Verify compound stability bonus actually kept the staple lift across a 4+ week block
        assert!(
            stable_ids.contains(&"decline-bench-press"),
            "30-day-old compound should receive stability bonus: {stable_ids:?}"
        );

        // Case 2: Accessory isolation performed 3 days ago rotates to another Side Delt lift
        let base_push = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &baseline_rec,
                target_duration_min: 60,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        let first_lat = base_push
            .blocks
            .iter()
            .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.as_str()))
            .find(|id| *id == "lateral-raise" || *id == "cable-lateral-raise")
            .expect("base push includes a lateral raise accessory");

        let acc_hist = vec![mk_set("a1", first_lat, now - 3 * 86_400)];
        let rotated_push = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &acc_hist,
                recovery: &baseline_rec,
                target_duration_min: 60,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        let rotated_lat = rotated_push
            .blocks
            .iter()
            .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.as_str()))
            .find(|id| *id == "lateral-raise" || *id == "cable-lateral-raise")
            .expect("rotated push includes a lateral raise accessory");
        assert_ne!(
            first_lat, rotated_lat,
            "recently performed accessory ({first_lat}) should rotate to its mainstream counterpart"
        );
    }

    #[test]
    fn long_upper_lower_push_pull_sessions_respect_per_muscle_session_caps() {
        let cat = load_real_catalog();
        let eq = commercial_gym_equipment();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let empty_prefs = HashMap::new();

        for split in [
            SplitKind::Upper,
            SplitKind::Lower,
            SplitKind::Push,
            SplitKind::Pull,
            SplitKind::FullBody,
        ] {
            for duration in [60u16, 75, 90] {
                let plan = plan_workout(
                    &cat,
                    &PlanRequest {
                        location_equipment: &eq,
                        history: &[],
                        recovery: &rec,
                        target_duration_min: duration,
                        split_override: Some(split),
                        include_warmup: true,
                        include_pre_set_warmups: false,
                        pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                        include_plyo: false,
                        include_cardio: false,
                        include_stretch: true,
                        allow_supersets: true,
                        default_target_rir: 2.0,
                        rest_duration_scale: 1.0,
                        exercise_preferences: &empty_prefs,
                        include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                        bypass_reacclimation: false,
                        now_epoch_sec: now,
                        training_profile: TrainingProfile::default(),
                    },
                );
                assert!(!plan.blocks.is_empty());
                assert!(!plan.planned_muscle_sets.is_empty());
                for (&muscle, &sets) in &plan.planned_muscle_sets {
                    let cap = per_session_muscle_cap(muscle, &rec);
                    assert!(
                        sets <= cap + 1e-3,
                        "split={split:?} dur={duration}m muscle={muscle:?}: planned {sets:.2} > cap {cap:.2}"
                    );
                }
            }
        }
    }

    #[test]
    fn narrow_split_long_duration_avoids_junk_volume_and_explains_cap() {
        let cat = load_real_catalog();
        let home = home_gym_equipment();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let empty_prefs = HashMap::new();

        let plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &[],
                recovery: &rec,
                target_duration_min: 90,
                split_override: Some(SplitKind::ArmsDelts),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert_eq!(plan.chosen_split, SplitKind::ArmsDelts);
        assert!(!plan.blocks.is_empty());
        for (&muscle, &sets) in &plan.planned_muscle_sets {
            let cap = per_session_muscle_cap(muscle, &rec);
            assert!(
                sets <= cap + 1e-3,
                "ArmsDelts 90m muscle={muscle:?}: planned {sets:.2} > cap {cap:.2}"
            );
        }
        assert!(
            plan.volume_cap_note.is_some(),
            "expected volume_cap_note on 90m ArmsDelts at Home Gym (est={}m)",
            plan.estimated_duration_min
        );

        let note = plan.volume_cap_note.unwrap();
        assert!(note.contains("Arms & Delts"));
        assert!(note.contains("90m"));

        // Conditioning split skips hypertrophy working-set capping
        let cond = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &[],
                recovery: &rec,
                target_duration_min: 60,
                split_override: Some(SplitKind::Conditioning),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: false,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert!(cond.planned_muscle_sets.is_empty());
        assert!(cond.volume_cap_note.is_none());
    }

    /// Planned sets per muscle counting only exercises that train it as a primary mover.
    fn planned_primary_sets(
        cat: &ExerciseCatalog,
        plan: &PlannedWorkout,
    ) -> std::collections::HashMap<MuscleGroup, f32> {
        let mut totals = std::collections::HashMap::new();
        for b in plan.blocks.iter().filter(|b| b.role == BlockRole::Main) {
            for p in &b.exercises {
                for m in cat.get(&p.exercise_id).unwrap().primary_muscles() {
                    *totals.entry(m).or_insert(0.0) += b.sets as f32;
                }
            }
        }
        totals
    }

    #[test]
    fn helper_muscle_at_weekly_target_does_not_block_undertrained_primary() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let empty_prefs = HashMap::new();

        for done in [
            vec![MuscleGroup::Triceps],
            vec![MuscleGroup::FrontDelts],
            vec![MuscleGroup::Triceps, MuscleGroup::FrontDelts],
        ] {
            let mut rec = compute_recovery(&cat, &targets, &[], now, 0);
            for m in &done {
                let st = rec.muscles.get_mut(m).unwrap();
                st.weekly_effective_sets = st.weekly_target_sets;
                st.due_score = 0.0;
            }
            for duration in [45u16, 60, 75] {
                let plan = plan_workout(
                    &cat,
                    &PlanRequest {
                        location_equipment: &commercial_gym_equipment(),
                        history: &[],
                        recovery: &rec,
                        target_duration_min: duration,
                        split_override: Some(SplitKind::Push),
                        include_warmup: true,
                        include_pre_set_warmups: false,
                        pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                        include_plyo: false,
                        include_cardio: false,
                        include_stretch: false,
                        allow_supersets: true,
                        default_target_rir: 2.0,
                        rest_duration_scale: 1.0,
                        exercise_preferences: &empty_prefs,
                        include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                        bypass_reacclimation: false,
                        now_epoch_sec: now,
                        training_profile: TrainingProfile::default(),
                    },
                );
                let direct = planned_primary_sets(&cat, &plan);
                let chest = direct.get(&MuscleGroup::Chest).copied().unwrap_or(0.0);
                assert!(chest >= 3.0, "{duration}m Push with {done:?} met: only {chest} chest sets");
                for m in &done {
                    assert!(!direct.contains_key(m), "{duration}m Push trained {m:?} directly");
                    assert!(
                        plan.planned_muscle_sets.get(m).copied().unwrap_or(0.0)
                            <= per_session_muscle_cap(*m, &rec) + 1e-3
                    );
                }
            }
        }
    }

    #[test]
    fn myo_rep_round_counts_as_one_set_not_one_per_mini_burst() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let row = |idx: u16, set_kind: SetKind, reps: u16| WorkoutSet {
            id: format!("s{idx}"),
            block_id: "b1".into(),
            exercise_id: "db-bench-press".into(),
            set_index: idx,
            set_kind,
            target_weight_lb: Some(110.0),
            target_reps_min: Some(15),
            target_reps_max: Some(20),
            target_rir: Some(2.0),
            actual_weight_lb: Some(110.0),
            actual_reps: Some(reps),
            actual_rir: Some(2.0),
            target_distance_m: None,
            target_duration_sec: None,
            target_pace_sec_per_km: None,
            actual_distance_m: None,
            actual_duration_sec: None,
            actual_pace_sec_per_km: None,
            actual_watts: None,
            actual_calories: None,
            actual_rpe: None,
            actual_rest_sec: None,
            completed_at: Some(now - 3600),
        };
        // Three rounds as the app logs them: an opening set, then three mini-bursts each.
        let myo: Vec<WorkoutSet> = (0..12)
            .map(|i| {
                if i % 4 == 0 {
                    row(i, SetKind::Working, 16)
                } else {
                    row(i, SetKind::MyoMini, 4)
                }
            })
            .collect();
        let straight: Vec<WorkoutSet> = (0..3).map(|i| row(i, SetKind::Working, 16)).collect();

        let myo_rec = compute_recovery(&cat, &targets, &myo, now, 0);
        assert_eq!(myo_rec.muscles[&MuscleGroup::Chest].weekly_effective_sets, 3.0);
        assert_eq!(myo_rec, compute_recovery(&cat, &targets, &straight, now, 0));
    }

    #[test]
    fn weekly_target_cutoff_stops_completed_muscles_and_fills_undertrained_or_ends_early() {
        let cat = load_real_catalog();
        let eq = commercial_gym_equipment();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let mut rec = compute_recovery(&cat, &targets, &[], now, 0);
        let empty_prefs = HashMap::new();

        // Chest, FrontDelts, and Triceps already met their weekly targets!
        for m in [
            MuscleGroup::Chest,
            MuscleGroup::FrontDelts,
            MuscleGroup::Triceps,
        ] {
            if let Some(st) = rec.muscles.get_mut(&m) {
                st.weekly_effective_sets = st.weekly_target_sets;
            }
        }

        // Request a 75m Push day: must NOT train Chest/FrontDelts/Triceps directly; fills with undertrained muscles instead.
        let plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 75,
                split_override: Some(SplitKind::Push),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        for m in [
            MuscleGroup::Chest,
            MuscleGroup::FrontDelts,
            MuscleGroup::Triceps,
        ] {
            let planned = planned_primary_sets(&cat, &plan).get(&m).copied().unwrap_or(0.0);
            assert!(
                planned <= 1e-3,
                "expected 0 direct sets for {m:?} after weekly target met, got {planned:.2}"
            );
        }
        // Undertrained muscles (e.g. SideDelts or Pass 3 Abs/Calves/Legs) filled the session instead
        assert!(!plan.blocks.is_empty());
        for &sets in plan.planned_muscle_sets.values() {
            assert!(sets <= HARD_SESSION_MUSCLE_CAP + 1e-3);
        }
        for (&m, &sets) in &planned_primary_sets(&cat, &plan) {
            let st = &rec.muscles[&m];
            assert!(
                st.weekly_effective_sets + sets <= st.weekly_target_sets + 1e-3,
                "muscle {m:?}: weekly {} + planned direct {sets:.2} > target {}",
                st.weekly_effective_sets,
                st.weekly_target_sets
            );
        }

        // Now mark ALL muscles as having met their weekly target: must end cleanly with zero sets & note.
        for st in rec.muscles.values_mut() {
            st.weekly_effective_sets = st.weekly_target_sets;
        }
        let full_week = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 60,
                split_override: Some(SplitKind::Upper),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: true,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert!(full_week.planned_muscle_sets.is_empty());
        assert!(full_week.volume_cap_note.is_some());
        assert!(full_week.volume_cap_note.unwrap().contains("weekly"));
    }

    proptest! {
        #[test]
        fn planned_workouts_never_exceed_session_or_weekly_caps(
            duration in prop_oneof![
                Just(20u16),
                Just(30u16),
                Just(45u16),
                Just(60u16),
                Just(75u16),
                Just(90u16),
            ],
            split in prop_oneof![
                Just(SplitKind::Lower),
                Just(SplitKind::Upper),
                Just(SplitKind::Push),
                Just(SplitKind::Pull),
                Just(SplitKind::FullBody),
                Just(SplitKind::ArmsDelts),
                Just(SplitKind::ChestBack),
            ],
            use_commercial in any::<bool>(),
            allow_supersets in any::<bool>(),
            prior_fraction in 0.0f32..1.05f32,
        ) {
            let cat = load_real_catalog();
            let eq = if use_commercial {
                commercial_gym_equipment()
            } else {
                home_gym_equipment()
            };
            let now = 1_700_000_000i64;
            let targets: Vec<MuscleTarget> = MuscleGroup::ALL
                .iter()
                .map(|&m| MuscleTarget::standard(m, now))
                .collect();
            let mut rec = compute_recovery(&cat, &targets, &[], now, 0);
            let empty_prefs = HashMap::new();
            // Simulate partial-to-complete weekly volume already logged
            for st in rec.muscles.values_mut() {
                st.weekly_effective_sets = (st.weekly_target_sets * prior_fraction).round();
            }

            let plan = plan_workout(
                &cat,
                &PlanRequest {
                    location_equipment: &eq,
                    history: &[],
                    recovery: &rec,
                    target_duration_min: duration,
                    split_override: Some(split),
                    include_warmup: true,
                    include_pre_set_warmups: false,
                    pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: true,
                    allow_supersets,
                    default_target_rir: 2.0,
                    rest_duration_scale: 1.0,
                    exercise_preferences: &empty_prefs,
                    include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                    bypass_reacclimation: false,
                    now_epoch_sec: now,
                    training_profile: TrainingProfile::default(),
                },
            );

            for (&muscle, &sets) in &plan.planned_muscle_sets {
                let session_cap = per_session_muscle_cap(muscle, &rec);
                prop_assert!(sets <= HARD_SESSION_MUSCLE_CAP + 1e-3);
                prop_assert!(
                    sets <= session_cap + 1e-3,
                    "split={split:?} dur={duration}m commercial={use_commercial} ss={allow_supersets} prior={prior_fraction:.2} muscle={muscle:?}: {sets:.2} > session_cap {session_cap:.2}"
                );
            }
            // The weekly target limits direct (primary) work only.
            for (&muscle, &sets) in &planned_primary_sets(&cat, &plan) {
                let eff_cap = effective_session_muscle_cap(muscle, &rec);
                prop_assert!(
                    sets <= eff_cap + 1e-3,
                    "split={split:?} dur={duration}m commercial={use_commercial} ss={allow_supersets} prior={prior_fraction:.2} muscle={muscle:?}: {sets:.2} > eff_cap {eff_cap:.2}"
                );
            }
        }
    }

    fn mk_completed_set(
        id: &str,
        ex_id: &str,
        weight_lb: f32,
        reps: u16,
        rir: f32,
        completed_at: i64,
    ) -> WorkoutSet {
        WorkoutSet {
            id: id.into(),
            block_id: format!("blk-{id}"),
            exercise_id: ex_id.into(),
            set_index: 0,
            set_kind: SetKind::Working,
            target_weight_lb: Some(weight_lb),
            target_reps_min: Some(6),
            target_reps_max: Some(10),
            target_rir: Some(2.0),
            actual_weight_lb: Some(weight_lb),
            actual_reps: Some(reps),
            actual_rir: Some(rir),
            target_distance_m: None,
            target_duration_sec: None,
            target_pace_sec_per_km: None,
            actual_distance_m: None,
            actual_duration_sec: None,
            actual_pace_sec_per_km: None,
            actual_watts: None,
            actual_calories: None,
            actual_rpe: None,
            actual_rest_sec: Some(120),
            completed_at: Some(completed_at),
        }
    }

    #[test]
    fn working_e1rm_ignores_stale_peak_while_preserving_all_time_pr() {
        let now = 1_750_000_000i64;
        // Old peak 60 days ago: 157.14 * (1 + 12/30) = 220 lb e1RM
        let old_peak = mk_completed_set("old", "db-bench-press", 157.14285, 10, 2.0, now - 60 * 86_400);
        // Recent session 3 days ago: 132.14 * (1 + 12/30) = 185 lb e1RM
        let recent = mk_completed_set("new", "db-bench-press", 132.14285, 10, 2.0, now - 3 * 86_400);
        let history = vec![old_peak, recent];

        let est = working_exercise_e1rm("db-bench-press", &history, now, 12, 2.0)
            .expect("estimate exists");
        assert!((est.all_time_pr_lb - 220.0).abs() < 0.5, "got {}", est.all_time_pr_lb);
        assert!((est.working_e1rm_lb - 185.0).abs() < 0.5, "got {}", est.working_e1rm_lb);
        assert_eq!(est.reacclimation_factor, 1.0);
        assert_eq!(best_exercise_e1rm_lb("db-bench-press", &history).unwrap().round(), 220.0);
    }

    proptest! {
        #[test]
        fn detraining_reacclimation_factor_is_bounded_and_monotonic(
            days_a in 0.0f32..120.0f32,
            days_b in 0.0f32..120.0f32,
        ) {
            let (lo, hi) = if days_a <= days_b { (days_a, days_b) } else { (days_b, days_a) };
            let f_lo = reacclimation_factor_for_days(lo);
            let f_hi = reacclimation_factor_for_days(hi);
            if lo <= 14.0 {
                prop_assert_eq!(f_lo, 1.0);
            }
            prop_assert!(f_lo >= 0.85 && f_lo <= 1.0);
            prop_assert!(f_hi >= 0.85 && f_hi <= 1.0);
            prop_assert!(f_hi <= f_lo + 1e-6);
        }
    }

    #[test]
    fn double_progression_cue_triggers_when_hitting_rep_max_at_target_rir() {
        let now = 1_750_000_000i64;
        let hit_top = vec![mk_completed_set("top", "db-bench-press", 110.0, 12, 2.0, now - 3 * 86_400)];
        let est = working_exercise_e1rm("db-bench-press", &hit_top, now, 12, 2.0).unwrap();
        assert!(est.progression_cue.is_some());

        let short_reps = vec![mk_completed_set("low", "db-bench-press", 110.0, 9, 2.0, now - 3 * 86_400)];
        let est2 = working_exercise_e1rm("db-bench-press", &short_reps, now, 12, 2.0).unwrap();
        assert!(est2.progression_cue.is_none());

        let grind = vec![mk_completed_set("gr", "db-bench-press", 110.0, 12, 0.0, now - 3 * 86_400)];
        let est3 = working_exercise_e1rm("db-bench-press", &grind, now, 12, 2.0).unwrap();
        assert!(est3.progression_cue.is_none());
    }

    fn prescribe_flat_bench(history: &[WorkoutSet], now: i64, bypass: bool) -> PrescribedExercise {
        let cat = load_real_catalog();
        let ex = cat.get("bench-press").expect("bench press in catalog");
        prescribe_for_history(&cat, ex, &commercial_gym_equipment(), history, 2.0, now, bypass)
    }

    #[test]
    fn steady_progress_is_not_dragged_down_by_earlier_lighter_sessions() {
        let now = 1_750_000_000i64;
        // 150, 155 .. 175 lb x 10 @ 2 RIR, a session every 3.5 days, the last one 3.5 days ago.
        let history: Vec<WorkoutSet> = (0..6i64)
            .map(|i| {
                let at = now - (6 - i) * 302_400;
                let lb = 150.0 + 5.0 * i as f32;
                mk_completed_set(&format!("s{i}"), "bench-press", lb, 10, 2.0, at)
            })
            .collect();
        let next = prescribe_flat_bench(&history, now, false);
        let latest_only = prescribe_flat_bench(&history[5..], now, false);
        assert_eq!(next.display_setting_lb, latest_only.display_setting_lb);
        assert!(next.display_setting_lb >= 175.0, "got {}", next.display_setting_lb);
    }

    #[test]
    fn one_bad_day_does_not_lower_the_next_load() {
        let now = 1_750_000_000i64;
        let good = mk_completed_set("good", "bench-press", 175.0, 10, 2.0, now - 7 * 86_400);
        let bad = mk_completed_set("bad", "bench-press", 155.0, 8, 1.0, now - 3 * 86_400);
        assert_eq!(
            prescribe_flat_bench(&[good.clone(), bad], now, false).display_setting_lb,
            prescribe_flat_bench(&[good], now, false).display_setting_lb,
        );
    }

    #[test]
    fn long_layoff_uses_best_set_before_it_and_can_be_bypassed() {
        let now = 1_750_000_000i64;
        // Everything is older than 28 days; the best set is a week before the last session.
        let history = [
            mk_completed_set("best", "bench-press", 175.0, 10, 2.0, now - 67 * 86_400),
            mk_completed_set("last", "bench-press", 165.0, 10, 2.0, now - 60 * 86_400),
        ];
        let full = prescribe_flat_bench(&history, now, true);
        let reentry = prescribe_flat_bench(&history, now, false);
        assert!((full.working_e1rm_lb.unwrap() - 245.0).abs() < 0.5);
        assert_eq!(full.reacclimation_pct, None);
        assert!((reentry.working_e1rm_lb.unwrap() - 245.0 * 0.85).abs() < 0.5);
        assert_eq!(reentry.reacclimation_pct, Some(15));
        assert!(reentry.display_setting_lb < full.display_setting_lb);
    }

    #[test]
    fn reacclimation_notice_appears_after_fifteen_days_without_training() {
        let now = 1_750_000_000i64;
        let at = |days: i64| {
            detect_reacclimation(
                &[mk_completed_set("a", "db-bench-press", 100.0, 10, 2.0, now - days * 86_400)],
                now,
            )
        };
        assert_eq!(detect_reacclimation(&[], now), None);
        assert_eq!(at(14), None);
        assert_eq!(at(21), Some(ReacclimationNotice { days_inactive: 21, load_reduction_pct: 5 }));
        assert_eq!(at(90), Some(ReacclimationNotice { days_inactive: 90, load_reduction_pct: 15 }));
    }

    #[test]
    fn myo_mini_bursts_do_not_affect_strength_estimate() {
        let now = 1_750_000_000i64;
        let at = now - 3 * 86_400;
        let opener = mk_completed_set("open", "db-bench-press", 110.0, 16, 2.0, at);
        let mut mini = mk_completed_set("mini", "db-bench-press", 130.0, 20, 2.0, at + 86_400);
        mini.set_kind = SetKind::MyoMini;
        let with_mini = [opener.clone(), mini];
        assert_eq!(
            working_exercise_e1rm("db-bench-press", &with_mini, now, 12, 2.0),
            working_exercise_e1rm("db-bench-press", &[opener.clone()], now, 12, 2.0),
        );
        assert_eq!(
            best_exercise_e1rm_lb("db-bench-press", &with_mini),
            best_exercise_e1rm_lb("db-bench-press", &[opener]),
        );
    }

    #[test]
    fn reason_summary_explains_recommended_and_fatigued_override_splits() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let mut rec = compute_recovery(&cat, &targets, &[], now, 0);

        // Fresh recovery on recommended split names fresh muscles + "is due"
        let recommended = recommend_split(&rec, &TrainingProfile::default());
        let fresh_summary = build_reason_summary(&rec, recommended, recommended);
        assert!(
            fresh_summary.contains("are fresh") && fresh_summary.contains("is due"),
            "unexpected fresh summary: {fresh_summary}"
        );

        // Elevated systemic fatigue recommends a lighter session
        let mut sys_tired = rec.clone();
        sys_tired.systemic_readiness = 0.48;
        let sys_summary = build_reason_summary(&sys_tired, SplitKind::Upper, SplitKind::Upper);
        assert!(
            sys_summary.contains("Systemic fatigue") && sys_summary.contains("lighter"),
            "unexpected systemic summary: {sys_summary}"
        );

        // Fatigued chest + forced Upper override explains trimmed sets
        if let Some(chest) = rec.muscles.get_mut(&MuscleGroup::Chest) {
            chest.readiness = 0.40;
        }
        let override_summary = build_reason_summary(&rec, SplitKind::Lower, SplitKind::Upper);
        assert!(
            override_summary.contains("instead")
                && override_summary.contains("Chest")
                && override_summary.contains("tired")
                && override_summary.contains("trimmed"),
            "unexpected fatigued override summary: {override_summary}"
        );

        // Conditioning override stays positive even when a muscle is fatigued
        let cond_summary = build_reason_summary(&rec, SplitKind::Lower, SplitKind::Conditioning);
        assert!(
            cond_summary.contains("Conditioning instead")
                && cond_summary.contains("Aerobic"),
            "unexpected conditioning summary: {cond_summary}"
        );
    }

    #[test]
    fn arms_delts_and_chest_back_splits_generate_valid_90m_workouts() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let eq = home_gym_equipment();
        let empty_prefs = HashMap::new();

        let arms_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 90,
                split_override: Some(SplitKind::ArmsDelts),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: true,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert_eq!(arms_plan.chosen_split, SplitKind::ArmsDelts);
        assert!(!arms_plan.blocks.is_empty());
        assert!(!arms_plan.reason_summary.is_empty());
        assert!(arms_plan.blocks.iter().any(|b| {
            b.exercises.iter().any(|e| {
                cat.get(&e.exercise_id)
                    .map(|spec| {
                        spec.primary_muscles().any(|m| {
                            matches!(
                                m,
                                MuscleGroup::Biceps
                                    | MuscleGroup::Triceps
                                    | MuscleGroup::Forearms
                                    | MuscleGroup::FrontDelts
                                    | MuscleGroup::SideDelts
                                    | MuscleGroup::RearDelts
                            )
                        })
                    })
                    .unwrap_or(false)
            })
        }));

        let chest_back_plan = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &rec,
                target_duration_min: 90,
                split_override: Some(SplitKind::ChestBack),
                include_warmup: true,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: true,
                allow_supersets: true,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert_eq!(chest_back_plan.chosen_split, SplitKind::ChestBack);
        assert!(!chest_back_plan.blocks.is_empty());
        assert!(!chest_back_plan.reason_summary.is_empty());
        assert!(chest_back_plan.blocks.iter().any(|b| {
            b.exercises.iter().any(|e| {
                cat.get(&e.exercise_id)
                    .map(|spec| {
                        spec.primary_muscles().any(|m| {
                            matches!(
                                m,
                                MuscleGroup::Chest
                                    | MuscleGroup::Lats
                                    | MuscleGroup::UpperBack
                                    | MuscleGroup::Traps
                            )
                        })
                    })
                    .unwrap_or(false)
            })
        }));
    }

    #[test]
    fn warmup_includes_joint_matched_mobility_drills_ahead_of_ramps() {
        let cat = load_real_catalog();
        let home = home_gym_equipment();
        let now = 1_700_000_000i64;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let empty_prefs = HashMap::new();

        for split in [SplitKind::Lower, SplitKind::Upper] {
            let plan = plan_workout(
                &cat,
                &PlanRequest {
                    location_equipment: &home,
                    history: &[],
                    recovery: &rec,
                    target_duration_min: 45,
                    split_override: Some(split),
                    include_warmup: true,
                    include_pre_set_warmups: false,
                    pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: true,
                    allow_supersets: true,
                    default_target_rir: 2.0,
                    rest_duration_scale: 1.0,
                    exercise_preferences: &empty_prefs,
                    include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                    bypass_reacclimation: false,
                    now_epoch_sec: now,
                    training_profile: TrainingProfile::default(),
                },
            );
            assert!(
                (2..=3).contains(&plan.warmup_drills.len()),
                "expected 2..=3 mobility drills for {split:?}, got {}",
                plan.warmup_drills.len()
            );
            let unique_ids: std::collections::HashSet<&str> = plan
                .warmup_drills
                .iter()
                .map(|d| d.exercise_id.as_str())
                .collect();
            assert_eq!(unique_ids.len(), plan.warmup_drills.len());
            let stretch_set: std::collections::HashSet<&str> = plan
                .stretch_exercise_ids
                .iter()
                .map(String::as_str)
                .collect();
            for drill in &plan.warmup_drills {
                assert!(!drill.name.is_empty());
                assert!(!drill.prescription.is_empty());
                assert!(!drill.cue.is_empty());
                assert!(
                    !stretch_set.contains(drill.exercise_id.as_str()),
                    "mobility drill {} should not duplicate post-workout stretch when enough exist",
                    drill.exercise_id
                );
            }
        }
    }

    #[test]
    fn high_rep_sets_assign_automatic_tempo_by_exercise_category() {
        let cat = load_real_catalog();
        let home = home_gym_equipment();
        let press = cat.get("db-bench-press").unwrap();

        // Standard 8-12 rep set: no tempo cue.
        let p_normal = prescribe_exercise(&cat, press, &home, 140.0, 2.0);
        assert!(p_normal.reps_min < HIGH_REP_TEMPO_MIN_REPS);
        assert!(p_normal.tempo_cue.is_none());

        // High-rep set (15+ reps): stretch-loaded compound receives 3-1-1-0.
        let p_high = prescribe_exercise(&cat, press, &home, 199.83, 2.0);
        assert!(p_high.reps_min >= HIGH_REP_TEMPO_MIN_REPS);
        assert_eq!(p_high.tempo_cue.as_deref(), Some("3-1-1-0"));
        assert_eq!(
            parse_tempo_cue("3-1-1-0"),
            Some(TempoPhases {
                down: 3,
                hold: 1,
                up: 1,
                top: 0
            })
        );
        assert_eq!(
            parse_tempo_cue("3-0-1-0"),
            Some(TempoPhases {
                down: 3,
                hold: 0,
                up: 1,
                top: 0
            })
        );

        // Stretch-loaded lifts (compound + calf raises) get 3-1-1-0 at 15+ reps.
        assert_eq!(
            automatic_tempo_for_exercise(press, 14),
            None,
            "below high-rep threshold should not get tempo"
        );
        assert_eq!(
            automatic_tempo_for_exercise(press, 15).as_deref(),
            Some("3-1-1-0")
        );
        if let Some(calves) = cat.all().find(|e| e.pattern == MovementPattern::CalfRaise) {
            assert_eq!(
                automatic_tempo_for_exercise(calves, 15).as_deref(),
                Some("3-1-1-0")
            );
        }

        // Bottom-unloaded isolations (lateral raise, curl) get 3-0-1-0 (no dead-hang pause).
        if let Some(lat) = cat.get("lateral-raise") {
            assert_eq!(
                automatic_tempo_for_exercise(lat, 12),
                None,
                "normal 12-15 isolation should stay uncued"
            );
            assert_eq!(
                automatic_tempo_for_exercise(lat, 15).as_deref(),
                Some("3-0-1-0")
            );
        }

        // Explosive / plyometric / cardio / stretching moves never receive slow tempos.
        for ex in cat.all().filter(|e| {
            matches!(
                e.category,
                ExerciseCategory::Plyometrics
                    | ExerciseCategory::Cardio
                    | ExerciseCategory::Stretching
                    | ExerciseCategory::Olympic
            ) || matches!(
                e.pattern,
                MovementPattern::Plyometric
                    | MovementPattern::Conditioning
                    | MovementPattern::Mobility
                    | MovementPattern::Carry
            )
        }) {
            assert_eq!(
                automatic_tempo_for_exercise(ex, 20),
                None,
                "{} should never receive a slow tempo cue",
                ex.id
            );
        }

        // Disabling the global setting suppresses tempo cues across the whole planned workout.
        let now = 1_798_500_000;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let history = vec![mk_completed_set(
            "bench-hist",
            "db-bench-press",
            110.0,
            22,
            2.0,
            now - 5 * 86_400,
        )];
        let rec = compute_recovery(&cat, &targets, &history, now, 0);
        let prefs = HashMap::new();
        let plan_off = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &history,
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: false,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: false,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert!(
            plan_off
                .blocks
                .iter()
                .flat_map(|b| b.exercises.iter())
                .all(|e| e.tempo_cue.is_none()),
            "plan should suppress all tempo cues when global setting is off"
        );
    }

    fn pre_set_warmup_catalog() -> ExerciseCatalog {
        use anyset_domain::{ExerciseSpec, LoadDisplayMode, MuscleContribution};
        let mc = |muscle, weight| MuscleContribution { muscle, weight };
        let mk = |id: &str,
                  name: &str,
                  pattern: MovementPattern,
                  is_compound: bool,
                  warmup_eligible: bool,
                  muscles: Vec<MuscleContribution>| ExerciseSpec {
            id: id.into(),
            name: name.into(),
            category: ExerciseCategory::Strength,
            pattern,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec![],
            muscles,
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 120,
            fatigue_cost: 1.0,
            warmup_eligible,
            instructions: vec![],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };
        ExerciseCatalog::from_specs(vec![
            mk(
                "db-bench-press",
                "DB Bench Press",
                MovementPattern::HorizontalPush,
                true,
                true,
                vec![
                    mc(MuscleGroup::Chest, 1.0),
                    mc(MuscleGroup::FrontDelts, 0.5),
                    mc(MuscleGroup::Triceps, 0.5),
                ],
            ),
            mk(
                "incline-db-press",
                "Incline DB Press",
                MovementPattern::HorizontalPush,
                true,
                true,
                vec![
                    mc(MuscleGroup::Chest, 1.0),
                    mc(MuscleGroup::FrontDelts, 0.5),
                    mc(MuscleGroup::Triceps, 0.5),
                ],
            ),
            mk(
                "one-arm-dumbbell-row",
                "One-Arm DB Row",
                MovementPattern::HorizontalPull,
                true,
                true,
                vec![
                    mc(MuscleGroup::UpperBack, 1.0),
                    mc(MuscleGroup::Lats, 1.0),
                    mc(MuscleGroup::Biceps, 0.5),
                ],
            ),
            mk(
                "db-lateral-raise",
                "DB Lateral Raise",
                MovementPattern::LateralRaise,
                false,
                false,
                vec![mc(MuscleGroup::SideDelts, 1.0)],
            ),
        ])
    }

    #[test]
    fn pre_set_warmups_smart_per_lift_vs_per_movement_pattern() {
        let cat = pre_set_warmup_catalog();
        let home = home_gym_equipment();

        let mk_block = |ex_id: &str, working_lb: f32, reps_min: u16| PlannedBlock {
            execution_mode: ExecutionMode::Sequential,
            role: BlockRole::Main,
            group_label: None,
            exercises: vec![PrescribedExercise {
                exercise_id: ex_id.to_string(),
                display_setting_lb: working_lb,
                total_load_lb: working_lb * 2.0,
                reps_min,
                reps_max: reps_min + 2,
                target_rir: 2.0,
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
                is_missing_exercise: false,
                snapped_up_to_min: false,
                load_basis: Default::default(),
            }],
            sets: 3,
            rest_between_sets_sec: 120,
            block_time_cap_sec: None,
            work_interval_sec: None,
        };

        // Sequence:
        // 0: Flat DB Press (HorizontalPush, Chest primary, FrontDelts/Triceps secondary) -> cold compound
        // 1: Incline DB Press (HorizontalPush, Chest primary) -> same pattern + already warm muscle
        // 2: One-Arm DB Row (HorizontalPull, UpperBack/Lats primary) -> new pattern + cold muscle
        // 3: DB Lateral Raise (Isolation, SideDelts primary) -> cold isolation
        let mut smart_blocks = vec![
            mk_block("db-bench-press", 55.0, 10),
            mk_block("incline-db-press", 45.0, 10),
            mk_block("one-arm-dumbbell-row", 55.0, 10),
            mk_block("db-lateral-raise", 20.0, 12),
        ];

        let smart_min = assign_pre_set_warmups(
            &cat,
            &home,
            &mut smart_blocks,
            PreSetWarmupMode::SmartPerLift,
        );
        assert!(smart_min > 0);
        // Block 0 (cold compound): full 3-set ramp (50%, 75%, 90%)
        assert_eq!(smart_blocks[0].exercises[0].warmup_sets.len(), 3);
        // Block 1 (already warm primary muscle): 1 feeler set (~65% x 5)
        assert_eq!(smart_blocks[1].exercises[0].warmup_sets.len(), 1);
        assert_eq!(smart_blocks[1].exercises[0].warmup_sets[0].reps, 5);
        // Block 2 (cold compound in a new muscle group): full 3-set ramp
        assert_eq!(smart_blocks[2].exercises[0].warmup_sets.len(), 3);
        // Block 3 (isolation): 1 feeler set
        assert_eq!(smart_blocks[3].exercises[0].warmup_sets.len(), 1);
        assert_eq!(smart_blocks[3].exercises[0].warmup_sets[0].reps, 5);

        // Same sequence under PerMovementPattern:
        let mut pattern_blocks = vec![
            mk_block("db-bench-press", 55.0, 10),
            mk_block("incline-db-press", 45.0, 10),
            mk_block("one-arm-dumbbell-row", 55.0, 10),
            mk_block("db-lateral-raise", 20.0, 12),
        ];
        let pattern_min = assign_pre_set_warmups(
            &cat,
            &home,
            &mut pattern_blocks,
            PreSetWarmupMode::PerMovementPattern,
        );
        assert!(pattern_min > 0);
        // Block 0: first HorizontalPush compound -> full ramp
        assert_eq!(pattern_blocks[0].exercises[0].warmup_sets.len(), 3);
        // Block 1: second HorizontalPush -> NONE
        assert!(pattern_blocks[1].exercises[0].warmup_sets.is_empty());
        // Block 2: first HorizontalPull compound -> full ramp
        assert_eq!(pattern_blocks[2].exercises[0].warmup_sets.len(), 3);
        // Block 3: isolation -> NONE
        assert!(pattern_blocks[3].exercises[0].warmup_sets.is_empty());
    }

    #[test]
    fn pre_set_warmups_avoid_double_ramping_with_pre_workout_warmup() {
        let cat = pre_set_warmup_catalog();
        let home = home_gym_equipment();
        let now = 1_798_500_000;
        let targets: Vec<MuscleTarget> = MuscleGroup::ALL
            .iter()
            .map(|&m| MuscleTarget::standard(m, now))
            .collect();
        let rec = compute_recovery(&cat, &targets, &[], now, 0);
        let prefs = HashMap::new();

        // Both pre-workout warmup AND pre-set warmups enabled:
        // opening lift ramp moves to Block 0 so it is never performed twice.
        let plan_both = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: true,
                include_pre_set_warmups: true,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: false,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert!(
            plan_both.warmup_ramp.is_empty(),
            "session warmup_ramp must be empty when pre-set warmups handle the opening lift"
        );
        assert_eq!(plan_both.warmup_min, 3);
        assert!(plan_both.pre_set_warmup_min > 0);
        assert!(
            !plan_both.blocks[0].exercises[0].warmup_sets.is_empty(),
            "first main lift should have per-lift warm-up sets"
        );

        // Pre-workout warmup OFF, pre-set warmups ON:
        let plan_preset_only = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &home,
                history: &[],
                recovery: &rec,
                target_duration_min: 45,
                split_override: Some(SplitKind::Upper),
                include_warmup: false,
                include_pre_set_warmups: true,
                pre_set_warmup_mode: PreSetWarmupMode::PerMovementPattern,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: false,
                default_target_rir: 2.0,
                rest_duration_scale: 1.0,
                exercise_preferences: &prefs,
                include_advanced_lifts: false,
                show_high_rep_tempo_cues: true,
                bypass_reacclimation: false,
                now_epoch_sec: now,
                training_profile: TrainingProfile::default(),
            },
        );
        assert_eq!(plan_preset_only.warmup_min, 0);
        assert!(plan_preset_only.warmup_drills.is_empty());
        assert!(plan_preset_only.warmup_ramp.is_empty());
        assert!(plan_preset_only.pre_set_warmup_min > 0);
        assert!(!plan_preset_only.blocks[0].exercises[0].warmup_sets.is_empty());
    }

    #[test]
    fn pre_set_warmups_superset_antagonists_both_get_full_ramps_when_cold() {
        let cat = pre_set_warmup_catalog();
        let home = home_gym_equipment();

        let mk_slot = |ex_id: &str, working_lb: f32| PrescribedExercise {
            exercise_id: ex_id.to_string(),
            display_setting_lb: working_lb,
            total_load_lb: working_lb * 2.0,
            reps_min: 10,
            reps_max: 12,
            target_rir: 2.0,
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
            is_missing_exercise: false,
            snapped_up_to_min: false,
            load_basis: Default::default(),
        };

        let mut blocks = vec![PlannedBlock {
            execution_mode: ExecutionMode::Superset,
            role: BlockRole::Main,
            group_label: Some("A".to_string()),
            exercises: vec![
                mk_slot("db-bench-press", 55.0),
                mk_slot("one-arm-dumbbell-row", 55.0),
            ],
            sets: 3,
            rest_between_sets_sec: 90,
            block_time_cap_sec: None,
            work_interval_sec: None,
        }];

        assign_pre_set_warmups(&cat, &home, &mut blocks, PreSetWarmupMode::SmartPerLift);
        assert_eq!(blocks[0].exercises[0].warmup_sets.len(), 3);
        assert_eq!(blocks[0].exercises[1].warmup_sets.len(), 3);

        assign_pre_set_warmups(
            &cat,
            &home,
            &mut blocks,
            PreSetWarmupMode::PerMovementPattern,
        );
        assert_eq!(blocks[0].exercises[0].warmup_sets.len(), 3);
        assert_eq!(blocks[0].exercises[1].warmup_sets.len(), 3);
    }

    #[test]
    fn custom_workout_primary_cap_holds_when_secondary_gear_missing_and_nolocation_is_unconstrained() {
        use anyset_domain::{
            CustomWorkout, CustomWorkoutBlock, CustomWorkoutLocation, CustomWorkoutSlot,
            LoadDisplayMode,
        };

        let cat = load_real_catalog();
        let press_id = "db-bench-press";
        let press = cat.get(press_id).expect("db bench press exists");
        assert_eq!(press.load_display, LoadDisplayMode::PerHandPair);

        // Verify optional-constraint load math: 55 lb each MUST store 110 lb total without constraint!
        assert_eq!(
            display_to_total_load_opt(55.0, LoadDisplayMode::PerHandPair, None),
            110.0
        );
        assert_eq!(
            total_to_display_setting_opt(110.0, LoadDisplayMode::PerHandPair, None),
            55.0
        );

        // Gym with 55 lb dumbbells ONLY (missing adjustable_bench secondary equipment!)
        let dbs_only = vec![LocationEquipment {
            location_id: "loc-home".into(),
            equipment_id: "dumbbell_pair".into(),
            available: true,
            constraint: EquipmentConstraint::FreeWeight {
                per_hand: true,
                min_lb: 5.0,
                max_lb: 55.0,
                increment_lb: 5.0,
                discrete_lb: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 0,
        }];

        // Explicit 140 lb total (70 lb/hand) x 8 reps target + missing exercise + 10m EMOM
        let cw = CustomWorkout {
            id: "cw-test".into(),
            name: "Garage Test".into(),
            notes: None,
            location: CustomWorkoutLocation::ActiveLocation,
            include_warmup: true,
            include_stretch: false,
            blocks: vec![
                CustomWorkoutBlock {
                    id: "b1".into(),
                    execution_mode: ExecutionMode::Sequential,
                    group_label: None,
                    slots: vec![CustomWorkoutSlot {
                        exercise_id: press_id.into(),
                        target_weight_lb: Some(140.0), // 70 lb each
                        target_reps_min: Some(8),
                        target_reps_max: Some(8),
                        target_rir: Some(2.0),
                    }],
                    sets: 3,
                    rest_between_sets_sec: 120,
                    block_time_cap_sec: None,
                    work_interval_sec: None,
                    intra_set_rest_sec: None,
                    tempo_cue: None,
                },
                CustomWorkoutBlock {
                    id: "b2".into(),
                    execution_mode: ExecutionMode::Sequential,
                    group_label: None,
                    slots: vec![CustomWorkoutSlot {
                        exercise_id: "deleted-custom-ex-99".into(),
                        target_weight_lb: None,
                        target_reps_min: None,
                        target_reps_max: None,
                        target_rir: None,
                    }],
                    sets: 3,
                    rest_between_sets_sec: 90,
                    block_time_cap_sec: None,
                    work_interval_sec: None,
                    intra_set_rest_sec: None,
                    tempo_cue: None,
                },
                CustomWorkoutBlock {
                    id: "b3".into(),
                    execution_mode: ExecutionMode::Emom,
                    group_label: None,
                    slots: vec![CustomWorkoutSlot {
                        exercise_id: press_id.into(),
                        target_weight_lb: None,
                        target_reps_min: None,
                        target_reps_max: None,
                        target_rir: None,
                    }],
                    sets: 3,
                    rest_between_sets_sec: 0,
                    block_time_cap_sec: Some(600), // 10 min EMOM -> 10 rounds!
                    work_interval_sec: None,
                    intra_set_rest_sec: None,
                    tempo_cue: None,
                },
            ],
            created_at: 1000,
            updated_at: 1000,
            last_used_at: None,
        };

        // 1. Bound gym (55 lb DBs, no bench): primary DB cap STILL enforced + reps expanded + missing bench badged
        let bound_plan = materialize_custom_workout(
            &cat,
            &CustomPlanRequest {
                workout: &cw,
                location_equipment: Some(&dbs_only),
                history: &[],
                recommended_split: SplitKind::Upper,
                default_target_rir: 2.0,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                show_high_rep_tempo_cues: false,
                bypass_reacclimation: false,
                unconstrained_step_lb: 5.0,
                now_epoch_sec: 2000,
            },
        );
        assert_eq!(bound_plan.chosen_split, SplitKind::Custom);
        assert_eq!(bound_plan.blocks.len(), 3);
        let p0 = &bound_plan.blocks[0].exercises[0];
        assert_eq!(p0.display_setting_lb, 55.0, "primary DB cap must hold even if bench is missing");
        assert_eq!(p0.total_load_lb, 110.0);
        assert!(p0.cap_adaptation.is_some(), "70 lb target capped at 55 lb must adapt reps");
        assert!(p0.reps_max > 8, "explicit 8-rep target must expand under cap, got {}", p0.reps_max);
        assert!(p0.is_location_override);
        assert!(!p0.missing_equipment.is_empty());

        // Missing exercise slot is preserved, never dropped
        assert!(bound_plan.blocks[1].exercises[0].is_missing_exercise);

        // EMOM derives rounds from 600s cap -> 10 rounds, ~10.5 min
        assert_eq!(bound_plan.blocks[2].sets, 10);
        assert!((estimate_block_min(&bound_plan.blocks[2]) - 10.5).abs() < 0.01);

        // 2. NoLocation mode: exact 70 lb/hand (140 lb total) x 8, no cap, warm-up ramp still built!
        let free_plan = materialize_custom_workout(
            &cat,
            &CustomPlanRequest {
                workout: &cw,
                location_equipment: None,
                history: &[],
                recommended_split: SplitKind::Upper,
                default_target_rir: 2.0,
                include_pre_set_warmups: false,
                pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
                show_high_rep_tempo_cues: false,
                bypass_reacclimation: false,
                unconstrained_step_lb: 5.0,
                now_epoch_sec: 2000,
            },
        );
        let f0 = &free_plan.blocks[0].exercises[0];
        assert_eq!(f0.display_setting_lb, 70.0);
        assert_eq!(f0.total_load_lb, 140.0);
        assert_eq!((f0.reps_min, f0.reps_max), (8, 8));
        assert!(f0.cap_adaptation.is_none());
        assert!(!f0.is_location_override);
        assert!(!free_plan.warmup_ramp.is_empty(), "NoLocation warm-up ramp should still be generated");

        // Unconstrained swaps return candidates without needing location equipment
        let swaps = rank_similar_swaps_unconstrained(&cat, press, &[], 2.0, &HashMap::new(), 2000, false, 5);
        assert!(!swaps.is_empty());
    }

    fn first_prescription(id: &str, eq: &[LocationEquipment], history: &[WorkoutSet]) -> PrescribedExercise {
        let cat = load_real_catalog();
        prescribe_for_history(&cat, cat.get(id).unwrap(), eq, history, 2.0, 1_800_000_000, false)
    }

    fn first_load_gym() -> Vec<LocationEquipment> {
        let mk = |id: &str, constraint| LocationEquipment {
            location_id: "gym".into(),
            equipment_id: id.into(),
            available: true,
            constraint,
            custom_photo_uri: None,
            notes: None,
            updated_at: 0,
        };
        vec![
            mk("pullup_bar", EquipmentConstraint::Station {
                supports_added_weight: true,
                max_added_weight_lb: Some(90.0),
                added_weight_increment_lb: Some(5.0),
            }),
            mk("dumbbell_pair", EquipmentConstraint::FreeWeight {
                per_hand: true, min_lb: 5.0, max_lb: 120.0, increment_lb: 5.0, discrete_lb: None,
            }),
            mk("olympic_barbell", EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 45.0, max_total_lb: Some(495.0), smallest_plate_pair_lb: 5.0, plate_pairs: None,
            }),
            mk("cable_stack", EquipmentConstraint::SelectorizedStack {
                min_lb: 5.0, max_lb: 200.0, increment_lb: 5.0, add_on_pin_lb: None,
                pulley_ratio: PulleyRatio::TwoToOne,
            }),
        ]
    }

    #[test]
    fn bodyweight_lifts_start_with_nothing_added() {
        let eq = first_load_gym();
        for id in ["chin-ups", "pull-up", "hanging-leg-raise", "walking-lunge"] {
            let p = first_prescription(id, &eq, &[]);
            assert_eq!((p.display_setting_lb, p.total_load_lb), (0.0, 0.0), "{id}");
            assert_eq!(p.load_basis, LoadBasis::Known, "{id}");
        }
        // Sets logged without added weight still don't trigger a guess, only a nudge.
        let now = 1_800_000_000;
        let mut set = mk_completed_set("c1", "chin-ups", 0.0, 10, 2.0, now - 86_400);
        let p = first_prescription("chin-ups", &eq, &[set.clone()]);
        assert_eq!(p.display_setting_lb, 0.0);
        assert!(p.progression_cue.is_some());
        set.actual_reps = Some(5);
        assert!(first_prescription("chin-ups", &eq, &[set]).progression_cue.is_none());
    }

    #[test]
    fn first_loads_are_cautious_for_every_load_type() {
        let eq = first_load_gym();
        // (lift, heaviest acceptable first setting for someone with no history)
        for (id, max) in [
            ("bench-press", 75.0),
            ("single-arm-dumbbell-bench-press", 25.0),
            ("db-bench-press", 30.0),
            ("deadlift", 100.0),
            ("lateral-raise", 10.0),
            ("cable-lateral-raise", 15.0),
        ] {
            let p = first_prescription(id, &eq, &[]);
            assert!(
                p.display_setting_lb > 0.0 && p.display_setting_lb <= max,
                "{id}: {}",
                p.display_setting_lb
            );
            assert_eq!(p.load_basis, LoadBasis::StartingGuess, "{id}");
        }
    }

    #[test]
    fn first_loads_scale_with_related_logged_lifts() {
        let eq = first_load_gym();
        let now = 1_800_000_000;
        let bench = |w| vec![mk_completed_set("b", "bench-press", w, 8, 2.0, now - 86_400)];
        let light = first_prescription("db-bench-press", &eq, &bench(95.0)).total_load_lb;
        let heavy = first_prescription("db-bench-press", &eq, &bench(225.0)).total_load_lb;
        assert!(heavy > light * 1.8, "{light} -> {heavy}");
        // Still below what the same barbell weight would suggest.
        assert!(heavy < 200.0, "{heavy}");
        // Bodyweight and assistance work says nothing about loaded strength.
        let chins = vec![mk_completed_set("c", "chin-ups", 25.0, 8, 2.0, now - 86_400)];
        assert_eq!(
            first_prescription("barbell-row", &eq, &chins).total_load_lb,
            first_prescription("barbell-row", &eq, &[]).total_load_lb
        );
    }

    #[test]
    fn first_logged_set_replaces_a_guess_and_keeps_the_rep_range() {
        let cat = load_real_catalog();
        let eq = first_load_gym();
        let bench = cat.get("bench-press").unwrap();
        let mut slot = first_prescription("bench-press", &eq, &[]);
        (slot.reps_min, slot.reps_max) = (5, 5);
        let set = mk_completed_set("b", "bench-press", 185.0, 5, 2.0, 1_800_000_000);
        assert!(retune_starting_guess(&mut slot, bench, &eq, &set, 5.0));
        assert_eq!(slot.display_setting_lb, 185.0);
        assert_eq!((slot.reps_min, slot.reps_max), (5, 5));
        assert_eq!(slot.load_basis, LoadBasis::FirstSet);
        assert!(!retune_starting_guess(&mut slot, bench, &eq, &set, 5.0));
    }

    #[test]
    fn rounding_a_guess_down_does_not_add_reps() {
        let cat = load_real_catalog();
        let eq = first_load_gym();
        for id in ["hammer-curl", "db-bench-press", "lateral-raise"] {
            let ex = cat.get(id).unwrap();
            let p = first_prescription(id, &eq, &[]);
            assert_eq!((p.reps_min, p.reps_max), (ex.default_rep_min, ex.default_rep_max), "{id}");
            assert!(p.cap_adaptation.is_none() && !p.use_myo_reps, "{id}");
        }
    }

    #[test]
    fn a_guess_above_the_gym_cap_is_corrected_by_the_first_set() {
        let cat = load_real_catalog();
        let mut eq = first_load_gym();
        for le in &mut eq {
            if le.equipment_id == "dumbbell_pair" {
                le.constraint = EquipmentConstraint::FreeWeight {
                    per_hand: true, min_lb: 5.0, max_lb: 50.0, increment_lb: 5.0, discrete_lb: None,
                };
            }
        }
        let ex = cat.get("db-bench-press").unwrap();
        let defaults = (ex.default_rep_min, ex.default_rep_max);
        let bench = mk_completed_set("b", "bench-press", 275.0, 8, 2.0, 1_800_000_000 - 86_400);
        let guess = first_prescription("db-bench-press", &eq, &[bench]);
        assert_eq!(guess.display_setting_lb, 50.0);
        assert!(guess.reps_max > defaults.1 && guess.cap_adaptation.is_some() && !guess.use_myo_reps);

        // Weaker than guessed: normal reps with a weight the gym has.
        let mut slot = guess.clone();
        let weak = mk_completed_set("d", "db-bench-press", 80.0, 10, 2.0, 1_800_000_000);
        assert!(retune_starting_guess(&mut slot, ex, &eq, &weak, 5.0));
        assert_eq!((slot.reps_min, slot.reps_max), defaults);
        assert!(slot.cap_adaptation.is_none() && slot.display_setting_lb == 40.0);

        // As strong as guessed: still more reps at the heaviest weight.
        let mut slot = guess;
        let strong = mk_completed_set("d", "db-bench-press", 100.0, 20, 2.0, 1_800_000_000);
        assert!(retune_starting_guess(&mut slot, ex, &eq, &strong, 5.0));
        assert_eq!((slot.display_setting_lb, slot.reps_max), (50.0, 20));
    }

    #[test]
    fn assisted_lifts_start_without_a_guess_to_correct() {
        let mut eq = first_load_gym();
        let cat = load_real_catalog();
        for ex in cat.all().filter(|ex| ex.id.contains("assisted")) {
            eq[0].equipment_id = ex.primary_equipment.clone();
            eq[0].constraint = EquipmentConstraint::SelectorizedStack {
                min_lb: 10.0, max_lb: 50.0, increment_lb: 10.0, add_on_pin_lb: None,
                pulley_ratio: PulleyRatio::OneToOne,
            };
            let p = first_prescription(&ex.id, &eq, &[]);
            assert_eq!(p.load_basis, LoadBasis::Known, "{}", ex.id);
            assert_eq!((p.reps_min, p.reps_max), (ex.default_rep_min, ex.default_rep_max), "{}", ex.id);
            assert!(!p.use_myo_reps, "{}", ex.id);
        }
    }

    #[test]
    fn a_guess_without_a_gym_is_corrected_in_the_users_plate_steps() {
        let cat = load_real_catalog();
        let bench = cat.get("bench-press").unwrap();
        let step = 2.5 * 2.204_622_6;
        let mut slot =
            prescribe_unconstrained_for_history(&cat, bench, &[], 2.0, 1_800_000_000, false, step);
        (slot.reps_min, slot.reps_max) = (8, 8);
        let set = mk_completed_set("b", "bench-press", 24.0 * step, 8, 2.0, 1_800_000_000);
        assert!(retune_starting_guess(&mut slot, bench, &[], &set, step));
        assert!((slot.display_setting_lb - 24.0 * step).abs() < 0.01);
    }

    /// A plan request with every optional block turned off.
    fn plain_request<'a>(
        eq: &'a [LocationEquipment],
        history: &'a [WorkoutSet],
        recovery: &'a RecoverySnapshot,
        prefs: &'a HashMap<String, ExercisePreference>,
        split: SplitKind,
        minutes: u16,
        now: i64,
    ) -> PlanRequest<'a> {
        PlanRequest {
            location_equipment: eq,
            history,
            recovery,
            target_duration_min: minutes,
            split_override: Some(split),
            include_warmup: false,
            include_pre_set_warmups: false,
            pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
            include_plyo: false,
            include_cardio: false,
            include_stretch: false,
            allow_supersets: true,
            default_target_rir: 2.0,
            rest_duration_scale: 1.0,
            exercise_preferences: prefs,
            include_advanced_lifts: false,
            show_high_rep_tempo_cues: true,
            bypass_reacclimation: false,
            now_epoch_sec: now,
            training_profile: TrainingProfile::default(),
        }
    }

    fn standard_targets(now: i64) -> Vec<MuscleTarget> {
        MuscleGroup::ALL.iter().map(|&m| MuscleTarget::standard(m, now)).collect()
    }

    fn full_gym_with_stations() -> Vec<LocationEquipment> {
        let mut eq = commercial_gym_equipment();
        let template = eq.last().unwrap().clone();
        for id in [
            "treadmill", "rower", "ski_erg", "air_bike", "sled_turf", "sandbag", "wall_ball",
            "plyo_box", "kettlebells", "accessories",
        ] {
            eq.push(LocationEquipment { equipment_id: id.into(), ..template.clone() });
        }
        eq
    }

    #[test]
    fn conditioning_days_use_curated_stations_with_an_engine_and_rotate() {
        let cat = load_real_catalog();
        let eq = full_gym_with_stations();
        let start = 1_700_000_000i64;
        let targets = standard_targets(start);
        let prefs = HashMap::new();
        for minutes in [30u16, 45, 60] {
            let mut history: Vec<WorkoutSet> = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for session in 0..24i64 {
                let now = start + session * 3 * 86_400;
                let rec = compute_recovery(&cat, &targets, &history, now, 0);
                let req =
                    plain_request(&eq, &history, &rec, &prefs, SplitKind::Conditioning, minutes, now);
                let plan = plan_workout(&cat, &req);
                assert!(
                    plan.estimated_duration_min.abs_diff(minutes) <= 7,
                    "{minutes} min request planned at {}",
                    plan.estimated_duration_min
                );
                let ids: Vec<String> =
                    plan.blocks.iter().map(|b| b.exercises[0].exercise_id.clone()).collect();
                assert!(ids.len() >= 2, "{ids:?}");
                assert!(
                    ids.iter().any(|id| {
                        let eq = &cat.get(id).unwrap().primary_equipment;
                        matches!(eq.as_str(), "treadmill" | "rower" | "ski_erg" | "air_bike")
                    }),
                    "no run or erg in {ids:?}"
                );
                for (b, id) in plan.blocks.iter().zip(&ids) {
                    let ex = cat.get(id).unwrap();
                    assert!(crate::conditioning::station_kind(&cat, ex).is_some(), "{id} is not a station");
                    let mut set =
                        mk_completed_set(&format!("{session}-{id}"), id, 0.0, 1, 2.0, now);
                    set.set_kind = SetKind::Station;
                    set.actual_duration_sec = Some(60.0);
                    history.extend(std::iter::repeat_n(set, b.sets as usize));
                }
                seen.extend(ids);
            }
            for id in [
                "treadmill-running", "rowing-machine", "ski-erg", "air-bike", "sled-push",
                "sled-row", "sandbag-carry", "dumbbell-farmers-walk", "wall-ball", "walking-lunge",
                "burpees", "box-jump", "jump-rope", "battle-ropes", "mountain-climbers",
            ] {
                assert!(seen.contains(id), "{id} never appeared in {minutes} min workouts: {seen:?}");
            }
        }
    }

    #[test]
    fn conditioning_runs_outside_when_the_treadmill_is_excluded() {
        let cat = load_real_catalog();
        let eq = full_gym_with_stations();
        let rec = compute_recovery(&cat, &standard_targets(0), &[], 1_800_000_000, 0);
        let runs = |id: &str, pref| {
            let prefs: HashMap<_, _> = [(id.to_string(), pref)].into();
            let plan = plan_workout(
                &cat,
                &plain_request(&eq, &[], &rec, &prefs, SplitKind::Conditioning, 60, 1_800_000_000),
            );
            plan.blocks
                .iter()
                .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.clone()))
                .filter(|id| id.ends_with("running"))
                .collect::<Vec<_>>()
        };
        assert_eq!(runs("treadmill-running", ExercisePreference::Excluded), ["running"]);
        assert_eq!(runs("running", ExercisePreference::Favorite), ["running"]);
        assert_eq!(runs("running", ExercisePreference::Disliked), ["treadmill-running"]);
    }

    #[test]
    fn short_conditioning_days_fit_their_warmup_and_stretch() {
        let cat = load_real_catalog();
        let eq = full_gym_with_stations();
        let prefs = HashMap::new();
        let rec = compute_recovery(&cat, &standard_targets(0), &[], 1_800_000_000, 0);
        let mut req =
            plain_request(&eq, &[], &rec, &prefs, SplitKind::Conditioning, 20, 1_800_000_000);
        (req.include_warmup, req.include_stretch) = (true, true);
        let plan = plan_workout(&cat, &req);
        assert!(plan.estimated_duration_min <= 23, "{}", plan.estimated_duration_min);
    }

    #[test]
    fn favorite_stations_stay_off_lifting_days() {
        let cat = load_real_catalog();
        let eq = full_gym_with_stations();
        let now = 1_700_000_000i64;
        let rec = compute_recovery(&cat, &standard_targets(now), &[], now, 0);
        let favorites = ["sled-push", "sled-row", "wall-ball", "sandbag-carry"];
        let prefs: HashMap<String, ExercisePreference> =
            favorites.iter().map(|id| (id.to_string(), ExercisePreference::Favorite)).collect();
        let ids = |split| -> Vec<String> {
            plan_workout(&cat, &plain_request(&eq, &[], &rec, &prefs, split, 75, now))
                .blocks
                .iter()
                .flat_map(|b| b.exercises.iter().map(|e| e.exercise_id.clone()))
                .collect()
        };
        for split in [SplitKind::Lower, SplitKind::FullBody, SplitKind::Upper, SplitKind::Pull] {
            let picked = ids(split);
            assert!(!picked.iter().any(|id| favorites.contains(&id.as_str())), "{picked:?}");
        }
        assert!(ids(SplitKind::Conditioning).iter().any(|id| favorites.contains(&id.as_str())));
    }

    #[test]
    fn conditioning_fatigue_follows_total_minutes_not_set_count() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let targets = standard_targets(now);
        let quads = |durations: &[Option<f32>]| {
            let sets: Vec<WorkoutSet> = durations
                .iter()
                .enumerate()
                .map(|(i, secs)| WorkoutSet {
                    set_kind: SetKind::Station,
                    actual_duration_sec: *secs,
                    ..mk_completed_set(&i.to_string(), "rowing-machine", 0.0, 1, 2.0, now - 20 * 3600)
                })
                .collect();
            compute_recovery(&cat, &targets, &sets, now, 0).muscles[&MuscleGroup::Quads].readiness
        };
        let (one_min, twenty_min) = (quads(&[Some(60.0)]), quads(&[Some(1200.0)]));
        assert!(twenty_min < one_min - 0.15, "{twenty_min} vs {one_min}");
        assert!((quads(&[Some(60.0); 5]) - quads(&[Some(300.0)])).abs() < 0.01);
        assert!((quads(&[Some(60.0); 30]) - quads(&[Some(1800.0)])).abs() < 0.01);
        assert!(quads(&[Some(60.0); 5]) > 0.8, "five 1-minute rows barely matter a day later");
        assert!((quads(&[None]) - quads(&[Some(180.0)])).abs() < 1e-6);
        assert!(quads(&[Some(7200.0)]) >= 0.3);
    }

    #[test]
    fn weekly_volume_counts_calendar_days_so_last_weeks_workout_drops_out() {
        let cat = load_real_catalog();
        let day = 86_400i64;
        let monday = 1_700_438_400i64; // 2023-11-20 00:00 UTC
        for offset in [0i32, -6 * 3600, 9 * 3600 + 1800] {
            let local = |days: i64, hour: i64| monday + days * day + hour * 3600 - i64::from(offset);
            let chest = |done_at: i64, now: i64| {
                let set = mk_completed_set("a", "bench-press", 185.0, 8, 2.0, done_at);
                compute_recovery(&cat, &[], &[set], now, offset).muscles[&MuscleGroup::Chest]
                    .weekly_effective_sets
            };
            // This Monday at 18:00, against last Monday earlier, at the same time and later.
            for hour in [6, 17, 18, 19, 23] {
                assert_eq!(chest(local(-7, hour), local(0, 18)), 0.0, "last Monday {hour}:00");
            }
            assert_eq!(chest(local(-6, 0), local(0, 18)), 1.0, "just after midnight on Tuesday");
            assert_eq!(chest(local(-6, 23), local(0, 1)), 1.0);
            assert_eq!(chest(local(0, 7), local(0, 18)), 1.0);
        }
    }

    /// Trains the app's plans on the given weekdays for `weeks` weeks and returns every plan.
    /// Each planned set is logged as prescribed.
    fn train(
        cat: &ExerciseCatalog,
        targets: &[MuscleTarget],
        days: &[i64],
        weeks: i64,
        plan: impl Fn(&[WorkoutSet], &RecoverySnapshot, i64) -> PlannedWorkout,
    ) -> (Vec<PlannedWorkout>, Vec<WorkoutSet>) {
        let mut history: Vec<WorkoutSet> = Vec::new();
        let mut plans = Vec::new();
        for week in 0..weeks {
            for day in days {
                let now = 1_700_438_400 + (week * 7 + day) * 86_400 + 18 * 3600;
                let rec = compute_recovery(cat, targets, &history, now, 0);
                let planned = plan(&history, &rec, now);
                for (i, b) in planned.blocks.iter().enumerate() {
                    for p in &b.exercises {
                        let strength = b.execution_mode != ExecutionMode::ForTime
                            && b.execution_mode != ExecutionMode::Interval;
                        for n in 0..b.sets {
                            let mut set = mk_completed_set(
                                &format!("{now}-{i}-{}-{n}", p.exercise_id),
                                &p.exercise_id,
                                p.total_load_lb,
                                p.reps_max,
                                2.0,
                                now + 60 * (i as i64 * 10 + n as i64),
                            );
                            if !strength {
                                set.set_kind = SetKind::Station;
                                set.actual_duration_sec = Some(180.0);
                            }
                            history.push(set);
                        }
                    }
                }
                plans.push(planned);
            }
        }
        (plans, history)
    }

    /// Average weekly sets for a muscle, skipping the first two weeks.
    fn weekly_sets(cat: &ExerciseCatalog, history: &[WorkoutSet], m: MuscleGroup, weeks: i64) -> f32 {
        let from = 1_700_438_400 + 14 * 86_400;
        let total: f32 = history
            .iter()
            .filter(|s| s.completed_at.unwrap() >= from)
            .filter_map(|s| Some((s, cat.get(&s.exercise_id)?)))
            .filter(|(s, ex)| counts_toward_weekly_volume(ex, s))
            .flat_map(|(_, ex)| ex.muscles.iter().filter(|c| c.muscle == m).map(|c| c.weight))
            .sum();
        total / (weeks - 2) as f32
    }

    #[test]
    fn priority_muscles_get_more_weekly_sets_within_session_caps() {
        let cat = load_real_catalog();
        let eq = commercial_gym_equipment();
        let prefs = HashMap::new();
        let priority = [MuscleGroup::Chest, MuscleGroup::SideDelts, MuscleGroup::Biceps];
        let run = |prioritize: bool| {
            let mut targets = standard_targets(0);
            for t in targets.iter_mut().filter(|t| prioritize && priority.contains(&t.muscle)) {
                t.priority_weight = 1.4;
            }
            train(&cat, &targets, &[0, 1, 2, 4, 5], 8, |history, rec, now| {
                let mut req = plain_request(&eq, history, rec, &prefs, SplitKind::Lower, 75, now);
                req.split_override = None;
                let plan = plan_workout(&cat, &req);
                for (m, sets) in &plan.planned_muscle_sets {
                    assert!(*sets <= 10.0 + 1e-3, "{m:?}: {sets}");
                }
                plan
            })
            .1
        };
        let (normal, prioritized) = (run(false), run(true));
        for m in priority {
            let (before, after) =
                (weekly_sets(&cat, &normal, m, 8), weekly_sets(&cat, &prioritized, m, 8));
            assert!(after >= before + 1.5, "{m:?}: {before:.1} -> {after:.1}");
        }
    }

    fn machine_gym_with_stations() -> Vec<LocationEquipment> {
        let mut eq = full_gym_with_stations();
        let stack = eq.iter().find(|e| e.equipment_id == "selectorized_machine").unwrap().clone();
        for id in ["leg_extension", "leg_curl", "seated_cable_row", "calf_raise_machine"] {
            eq.push(LocationEquipment { equipment_id: id.into(), ..stack.clone() });
        }
        eq
    }

    /// Eight weeks of the app's own recommendations, with each planned set logged.
    fn follow_recommendations(
        cat: &ExerciseCatalog,
        eq: &[LocationEquipment],
        days: &[i64],
        minutes: u16,
        profile: TrainingProfile,
    ) -> Vec<PlannedWorkout> {
        let prefs = HashMap::new();
        train(cat, &standard_targets(0), days, 8, |history, rec, now| {
            let mut req = plain_request(eq, history, rec, &prefs, SplitKind::Lower, minutes, now);
            req.split_override = None;
            req.training_profile = profile;
            plan_workout(cat, &req)
        })
        .0
    }

    #[test]
    fn three_or_fewer_lifting_days_recommend_full_body() {
        let cat = load_real_catalog();
        let eq = machine_gym_with_stations();
        for lifting_days in 1..=3u8 {
            let profile = TrainingProfile { lifting_days: Some(lifting_days), ..Default::default() };
            let days: Vec<i64> = (0..i64::from(lifting_days)).map(|d| d * 2).collect();
            let plans = follow_recommendations(&cat, &eq, &days, 45, profile);
            assert!(plans.iter().all(|p| p.recommended_split == SplitKind::FullBody));
        }
        let rec = compute_recovery(&cat, &standard_targets(0), &[], 1_700_000_000, 0);
        let four = TrainingProfile { lifting_days: Some(4), ..Default::default() };
        assert_ne!(recommend_split(&rec, &four), SplitKind::FullBody);

        // With nothing set, it follows how often the user lifted in the past week
        let auto = TrainingProfile::default();
        let plans = follow_recommendations(&cat, &eq, &[0, 2, 4], 45, auto);
        assert!(plans.iter().all(|p| p.recommended_split == SplitKind::FullBody));
        let mut busy = rec.clone();
        busy.lifting_days_this_week = 3;
        assert_ne!(recommend_split(&busy, &auto), SplitKind::FullBody);
    }

    #[test]
    fn mixed_goal_recommends_conditioning_at_the_chosen_frequency() {
        let cat = load_real_catalog();
        let eq = machine_gym_with_stations();
        for (lifting, conditioning, days) in [
            (Some(3), 2u8, vec![0i64, 1, 2, 4, 5]),
            (Some(3), 1, vec![0, 2, 4, 5]),
            (Some(2), 3, vec![0, 1, 3, 4, 6]),
            (Some(4), 2, vec![0, 1, 2, 3, 4, 5]),
            (None, 2, vec![0, 1, 2, 4, 5]),
        ] {
            let profile = TrainingProfile {
                goal: TrainingGoal::Mixed,
                lifting_days: lifting,
                conditioning_days: conditioning,
            };
            let plans = follow_recommendations(&cat, &eq, &days, 45, profile);
            for (week, plans) in plans.chunks(days.len()).enumerate() {
                let splits: Vec<_> = plans.iter().map(|p| p.recommended_split).collect();
                let count = splits.iter().filter(|s| **s == SplitKind::Conditioning).count();
                assert_eq!(count, conditioning as usize, "{lifting:?} week {week}: {splits:?}");
            }
        }
    }

    #[test]
    fn a_short_finisher_does_not_count_as_a_conditioning_day() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let lift = |i: i64| mk_completed_set(&format!("l{i}"), "bench-press", 135.0, 8, 2.0, now - i * 60);
        let row = |i: i64, at: i64| WorkoutSet {
            set_kind: SetKind::Station,
            actual_duration_sec: Some(240.0),
            ..mk_completed_set(&format!("r{i}"), "rowing-machine", 0.0, 1, 2.0, at - i * 60)
        };
        let mut sets: Vec<WorkoutSet> = (1..=9).map(lift).collect();
        sets.extend((1..=3).map(|i| row(i, now)));
        sets.extend((1..=5).map(|i| row(i, now - 2 * 86_400)));
        let rec = compute_recovery(&cat, &[], &sets, now, 0);
        assert_eq!((rec.lifting_days_this_week, rec.conditioning_days_this_week), (1, 1));
    }

    #[test]
    fn training_days_are_classified_by_time_not_by_set_count() {
        let cat = load_real_catalog();
        let now = 1_700_000_000i64;
        let lift = |i: i64, rir: f32| {
            mk_completed_set(&format!("l{i}"), "bench-press", 135.0, 8, rir, now - i * 60)
        };
        let cardio = |i: i64, sec: f32| WorkoutSet {
            set_kind: SetKind::Station,
            actual_duration_sec: Some(sec),
            ..mk_completed_set(&format!("c{i}"), "rowing-machine", 0.0, 1, 2.0, now - i * 60)
        };
        let days = |sets: Vec<WorkoutSet>| {
            let rec = compute_recovery(&cat, &[], &sets, now, 0);
            (rec.lifting_days_this_week, rec.conditioning_days_this_week)
        };
        let emom_finisher = (1..=8).map(|i| lift(i, 2.0)).chain((1..=10).map(|i| cardio(i, 60.0)));
        assert_eq!(days(emom_finisher.collect()), (1, 0));
        let run_with_arms = vec![lift(1, 2.0), lift(2, 2.0), cardio(1, 2400.0)];
        assert_eq!(days(run_with_arms), (0, 1));
        // Easy rehab sets are not a lifting day
        assert_eq!(days((1..=3).map(|i| lift(i, 6.0)).collect()), (0, 0));
    }

    #[test]
    fn long_sessions_do_not_switch_to_tired_muscles() {
        let cat = load_real_catalog();
        let eq = machine_gym_with_stations();
        let prefs = HashMap::new();
        let now = 1_700_000_000i64;
        let mut rec = compute_recovery(&cat, &standard_targets(0), &[], now, 0);
        for (m, s) in rec.muscles.iter_mut() {
            (s.readiness, s.weekly_effective_sets) = if m.is_lower() {
                (0.35, 8.0)
            } else if m.is_pull() {
                (0.45, s.weekly_target_sets - 2.0)
            } else {
                (1.0, 0.0)
            };
            s.due_score = s.readiness * (s.weekly_target_sets - s.weekly_effective_sets).max(0.0);
        }
        for minutes in [60, 75, 90] {
            let mut req = plain_request(&eq, &[], &rec, &prefs, SplitKind::Push, minutes, now);
            req.split_override = None;
            req.training_profile.lifting_days = Some(5);
            let plan = plan_workout(&cat, &req);
            assert!(
                matches!(plan.chosen_split, SplitKind::Push | SplitKind::Upper),
                "{minutes} min: {:?}",
                plan.chosen_split
            );
        }
    }

    #[test]
    fn recommended_lower_days_mostly_train_legs() {
        let cat = load_real_catalog();
        let mut lower_days = 0;
        for (eq, days, minutes) in [
            (machine_gym_with_stations(), vec![0i64, 1, 3, 4], 60u16),
            (machine_gym_with_stations(), vec![0, 1, 2, 4, 5], 60),
            (commercial_gym_equipment(), vec![0, 1, 2, 4, 5], 60),
            (home_gym_equipment(), vec![0, 1, 3, 4], 30),
        ] {
            for plan in follow_recommendations(&cat, &eq, &days, minutes, TrainingProfile::default()) {
                if plan.chosen_split != SplitKind::Lower || plan.blocks.is_empty() {
                    continue;
                }
                lower_days += 1;
                let (mut legs, mut all) = (0u32, 0u32);
                for b in &plan.blocks {
                    for p in &b.exercises {
                        all += u32::from(b.sets);
                        if cat.get(&p.exercise_id).unwrap().primary_muscles().any(|m| m.is_lower()) {
                            legs += u32::from(b.sets);
                        }
                    }
                }
                assert!(legs * 2 > all, "{legs} of {all} sets train legs on a Lower day");
            }
        }
        assert!(lower_days > 0);
    }

    #[test]
    fn ready_made_station_workout_alternates_running_with_available_stations() {
        let cat = load_real_catalog();
        let none = HashMap::new();
        let full = ready_made_station_workout(&cat, &full_gym_with_stations(), &none, 90);
        assert_eq!(full.len(), 16);
        assert!(full.iter().step_by(2).all(|id| id == "treadmill-running"));
        for id in ["ski-erg", "sled-push", "sled-row", "walking-lunge", "wall-ball"] {
            assert!(full.contains(&id.to_string()), "{id} missing from {full:?}");
        }
        let short = ready_made_station_workout(&cat, &full_gym_with_stations(), &none, 30);
        assert_eq!(short.len(), 4);

        // Without running or any gear it still works, and respects exclusions
        let no_run: HashMap<_, _> = ["running", "burpees"]
            .map(|id| (id.to_string(), ExercisePreference::Excluded))
            .into();
        assert!(ready_made_station_workout(&cat, &[], &no_run, 45).is_empty());
        let outdoors = ready_made_station_workout(&cat, &[], &none, 45);
        assert_eq!(outdoors[0], "running");
        assert!(outdoors.contains(&"burpees".to_string()));

        // Rowing instead of running leaves the rower's station step to the air bike
        let no_runs: HashMap<_, _> = ["running", "treadmill-running"]
            .map(|id| (id.to_string(), ExercisePreference::Excluded))
            .into();
        let rowing = ready_made_station_workout(&cat, &full_gym_with_stations(), &no_runs, 90);
        assert_eq!(rowing[0], "rowing-machine");
        assert!(rowing.contains(&"air-bike".to_string()), "{rowing:?}");
    }

    #[test]
    fn compound_squats_and_hinges_are_never_paired_automatically() {
        let cat = load_real_catalog();
        let eq = machine_gym_with_stations();
        let prefs = HashMap::new();
        let mut supersets = 0;
        for split in [None, Some(SplitKind::Lower), Some(SplitKind::FullBody)] {
            for minutes in [45u16, 60, 75] {
                let (plans, _) = train(&cat, &standard_targets(0), &[0, 2, 4], 4, |history, rec, now| {
                    let mut req =
                        plain_request(&eq, history, rec, &prefs, SplitKind::Lower, minutes, now);
                    req.split_override = split;
                    plan_workout(&cat, &req)
                });
                for plan in plans {
                    assert!(plan.estimated_duration_min <= minutes + 5);
                    for b in plan.blocks.iter().filter(|b| b.exercises.len() == 2) {
                        supersets += 1;
                        let [a, b] = [0, 1].map(|i| cat.get(&b.exercises[i].exercise_id).unwrap());
                        let legs = [MovementPattern::Squat, MovementPattern::Hinge];
                        if legs.contains(&a.pattern) && legs.contains(&b.pattern) {
                            assert!(!a.is_compound && !b.is_compound, "{} + {}", a.id, b.id);
                        }
                    }
                }
            }
        }
        assert!(supersets > 0, "opposing upper body lifts are still paired");
    }
}
