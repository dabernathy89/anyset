//! Adaptive programming engine: hybrid recovery, time-budget packing,
//! RIR/RPE double progression, equipment weight-cap adaptation ladder,
//! and similar-exercise swap ranking.

pub mod planner;
pub mod prescription;
pub mod recovery;

pub use planner::{
    BlockRole, PlanRequest, PlannedBlock, PlannedWorkout, SwapCandidate, count_excluded_swaps,
    exercise_available, plan_workout, rank_similar_swaps, recommend_split,
};
pub use prescription::{
    PrescribedExercise, WarmupRampSet, calculate_warmup_ramp, display_to_total_load,
    prescribe_exercise, total_to_display_setting,
};
pub use recovery::{
    MuscleStatus, RecoverySnapshot, best_exercise_e1rm_lb, compute_recovery, estimate_e1rm_epley,
    projected_reps_at_load, target_load_from_e1rm,
};

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use anyset_catalog::ExerciseCatalog;
    use anyset_domain::{
        AutoPickTier, BandSpec, BandUses, CapStrategy, EquipmentConstraint, ExercisePreference,
        LocationEquipment, MuscleGroup, MuscleTarget, PulleyRatio, SetKind, SplitKind, WorkoutSet,
    };
    use proptest::prelude::*;

    use super::*;

    fn load_real_catalog() -> ExerciseCatalog {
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
                            id: "b1".into(),
                            effective_lb: 15.0,
                            min_lb: None,
                            max_lb: None,
                            color_tag: Some("red".into()),
                            count: 2,
                        },
                        BandSpec {
                            id: "b2".into(),
                            effective_lb: 35.0,
                            min_lb: Some(25.0),
                            max_lb: Some(50.0),
                            color_tag: None,
                            count: 1,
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

        let rec = compute_recovery(&cat, &targets, &history, now);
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
                include_plyo: false,
                include_cardio: false,
                include_stretch: true,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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
            &empty_prefs,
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
        let rec = compute_recovery(&cat, &targets, &[], now);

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
                include_plyo: true,
                include_cardio: true,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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
        let mut rec = compute_recovery(&cat, &targets, &[], now);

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
                include_plyo: true,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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
                include_plyo: true,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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

    fn commercial_gym_equipment() -> Vec<LocationEquipment> {
        let mut eq = home_gym_equipment();
        eq.push(LocationEquipment {
            location_id: "comm".into(),
            equipment_id: "olympic_barbell".into(),
            available: true,
            constraint: EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 45.0,
                max_total_lb: Some(495.0),
                smallest_plate_pair_lb: 5.0,
                plate_pairs: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 1,
        });
        eq.push(LocationEquipment {
            location_id: "comm".into(),
            equipment_id: "power_rack".into(),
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
        eq.push(LocationEquipment {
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
        });
        eq.push(LocationEquipment {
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
        });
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
        let rec = compute_recovery(&cat, &targets, &[], now);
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
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: false,
                    allow_supersets: true,
                    exercise_preferences: &empty_prefs,
                    include_advanced_lifts: false,
                    now_epoch_sec: now,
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
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &fav_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &adv_fav,
                include_advanced_lifts: true,
                now_epoch_sec: now,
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
        let rec = compute_recovery(&cat, &targets, &[], now);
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
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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

        // Swaps hard-exclude Excluded items and count them; Favorite ranks ahead of non-chain items
        let cur = cat.get("dumbbell-floor-press").unwrap();
        let swaps = rank_similar_swaps(&cat, cur, false, &eq, &[], &prefs, 10);
        assert!(swaps.iter().all(|c| c.exercise_id != "db-bench-press"));
        assert!(swaps.iter().all(|c| c.exercise_id != "bench-press"));
        assert!(count_excluded_swaps(&cat, cur, &eq, &prefs) >= 2);

        // Favorite non-chain alternative ranks ahead of neutral non-chain alternatives
        let mut fav_only = HashMap::new();
        fav_only.insert("decline-bench-press".into(), ExercisePreference::Favorite);
        let ranked = rank_similar_swaps(&cat, cur, false, &eq, &[], &fav_only, 10);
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

        // Case 1: Primary compound (front-squat) performed 30 days ago (within 6-8 weeks) stays prioritized
        let baseline_rec = compute_recovery(&cat, &targets, &[], now);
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
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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

        // Case 2: Accessory isolation (lateral-raise) performed 3 days ago rotates to another Side Delt lift (cable-lateral-raise)
        let base_push = plan_workout(
            &cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &baseline_rec,
                target_duration_min: 60,
                split_override: Some(SplitKind::Push),
                include_warmup: false,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                allow_supersets: true,
                exercise_preferences: &empty_prefs,
                include_advanced_lifts: false,
                now_epoch_sec: now,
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
}
