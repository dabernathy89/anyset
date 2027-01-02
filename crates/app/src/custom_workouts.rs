//! State actions for Custom Workouts: reusable template library, scratchpad/template builder,
//! block & slot configuration, deleted-gym guards, OpenSet v1 export/import, and session launch.

use anyset_domain::{
    CustomWorkout, CustomWorkoutBlock, CustomWorkoutLocation, CustomWorkoutSlot,
    EquipmentConstraint, ExerciseCategory, ExecutionMode, LocationEquipment, MovementPattern,
    UNCONSTRAINED_LOCATION_ID, is_unconstrained_location,
};
use anyset_engine::{
    CustomPlanRequest, PlannedWorkout, custom_workout_from_planned, custom_workout_from_session,
    display_to_total_load_opt, materialize_custom_workout, ready_made_station_workout, total_to_display_setting_opt,
};
use anyset_openset::{export_custom_workout, import_custom_workout_json};
use rune::{Haptic, HapticOutcome, ImpactStrength, Share, TextEdit, Tx};
use uuid::Uuid;

use crate::app::{
    CustomBuilderReturn, Overlay, Screen, State, WeightUnit, round2_lb, split_label,
    step_canonical_lb_by_display_delta, step_in_display_unit,
};

impl State {
    pub(crate) fn blank_custom_workout_draft(now_sec: i64) -> CustomWorkout {
        CustomWorkout {
            id: format!("cw-{}", Uuid::now_v7()),
            name: String::new(),
            notes: None,
            location: CustomWorkoutLocation::ActiveLocation,
            include_warmup: false,
            include_stretch: false,
            blocks: Vec::new(),
            created_at: now_sec,
            updated_at: now_sec,
            last_used_at: None,
        }
    }

    /// Reloads synced custom templates & custom exercises from `LocalStore` (called after
    /// background sync even while a workout is active).
    pub(crate) fn reload_custom_entities_from_store(&mut self) {
        self.custom_workouts = self.store.list_custom_workouts().unwrap_or_default();
        let synced_custom_ex = self.store.list_custom_exercises().unwrap_or_default();
        self.catalog.merge_custom_exercises(synced_custom_ex);
    }

    pub(crate) fn return_overlay_from_custom_builder(&self) -> Overlay {
        match &self.cw_draft_return_to {
            CustomBuilderReturn::Today | CustomBuilderReturn::Summary => Overlay::None,
            CustomBuilderReturn::CustomWorkouts => Overlay::CustomWorkouts,
            CustomBuilderReturn::SessionDetail { session_id } => Overlay::SessionDetail {
                session_id: session_id.clone(),
            },
        }
    }

    pub fn open_custom_workouts_library(&mut self, tx: &mut Tx) {
        self.custom_workouts = self.store.list_custom_workouts().unwrap_or_default();
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkouts;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn open_new_custom_workout(
        &mut self,
        now_ms: i64,
        return_to: CustomBuilderReturn,
        tx: &mut Tx,
    ) {
        self.cw_draft = Self::blank_custom_workout_draft(now_ms / 1000);
        self.cw_draft.location = CustomWorkoutLocation::FixedLocation {
            location_id: self.active_location_id.clone(),
        };
        self.cw_draft_name = TextEdit::default();
        self.cw_draft_editing_id = None;
        self.cw_draft_dirty = false;
        self.cw_draft_return_to = return_to;
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    /// Exercises for the ready-made station workout at the active gym, or empty if it has too few.
    pub fn ready_made_station_exercises(&self) -> Vec<String> {
        ready_made_station_workout(
            &self.catalog,
            &self.location_equipment,
            &self.exercise_preferences,
            self.target_duration_min,
        )
    }

    /// Opens the ready-made station workout as an unsaved draft to edit, save or start.
    pub fn open_ready_made_station_workout(&mut self, now_ms: i64, tx: &mut Tx) {
        let exercises = self.ready_made_station_exercises();
        if exercises.is_empty() {
            return;
        }
        self.open_new_custom_workout(now_ms, CustomBuilderReturn::CustomWorkouts, tx);
        self.cw_draft.notes =
            Some("Cover about 1 km on the run or erg before each station. Keep a pace you can hold to the end.".into());
        self.cw_draft.include_warmup = true;
        self.cw_draft.blocks = exercises
            .into_iter()
            .map(|exercise_id| CustomWorkoutBlock {
                id: format!("cwb-{}", Uuid::now_v7()),
                execution_mode: ExecutionMode::ForTime,
                group_label: None,
                slots: vec![CustomWorkoutSlot {
                    exercise_id,
                    target_weight_lb: None,
                    target_reps_min: None,
                    target_reps_max: None,
                    target_rir: None,
                }],
                sets: 1,
                rest_between_sets_sec: 30,
                block_time_cap_sec: None,
                work_interval_sec: None,
                intra_set_rest_sec: None,
                tempo_cue: None,
            })
            .collect();
        self.cw_draft_name = TextEdit::new("Station Workout".to_string());
        self.cw_draft_dirty = true;
    }

    pub fn open_edit_custom_workout(&mut self, workout_id: &str, tx: &mut Tx) {
        let Some(cw) = self
            .custom_workouts
            .iter()
            .find(|w| w.id == workout_id)
            .cloned()
            .or_else(|| self.store.get_custom_workout(workout_id).ok().flatten())
        else {
            return;
        };
        self.cw_draft_name = TextEdit::new(cw.name.clone());
        self.cw_draft_editing_id = Some(cw.id.clone());
        self.cw_draft = cw;
        self.cw_draft_dirty = false;
        self.cw_draft_return_to = CustomBuilderReturn::CustomWorkouts;
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn open_custom_builder_from_today_plan(&mut self, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        let name = format!("Custom {}", split_label(self.plan.chosen_split));
        let draft = custom_workout_from_planned(
            format!("cw-{}", Uuid::now_v7()),
            name.clone(),
            &self.plan,
            CustomWorkoutLocation::FixedLocation {
                location_id: self.active_location_id.clone(),
            },
            self.include_warmup,
            self.include_stretch,
            now_sec,
        );
        self.cw_draft_name = TextEdit::new(name);
        self.cw_draft_editing_id = None;
        self.cw_draft = draft;
        self.cw_draft_dirty = true;
        self.cw_draft_return_to = CustomBuilderReturn::Today;
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn open_custom_builder_from_session(
        &mut self,
        session_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let Ok(Some((sess, blocks, sets))) = self.store.get_session_detail(session_id) else {
            return;
        };
        let now_sec = now_ms / 1000;
        let fallback_name = format!("Custom {}", split_label(sess.chosen_split));
        let draft = custom_workout_from_session(
            format!("cw-{}", Uuid::now_v7()),
            fallback_name,
            &sess,
            &blocks,
            &sets,
            now_sec,
        );
        self.cw_draft_name = TextEdit::new(draft.name.clone());
        self.cw_draft_editing_id = None;
        self.cw_draft = draft;
        self.cw_draft_dirty = true;
        self.cw_draft_return_to = CustomBuilderReturn::SessionDetail {
            session_id: session_id.to_string(),
        };
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn open_custom_builder_from_summary(&mut self, now_ms: i64, tx: &mut Tx) {
        let Some(session_id) = self.active.as_ref().map(|a| a.session_id.clone()) else {
            return;
        };
        let Ok(Some((sess, blocks, sets))) = self.store.get_session_detail(&session_id) else {
            return;
        };
        let now_sec = now_ms / 1000;
        let fallback_name = self
            .active
            .as_ref()
            .and_then(|a| a.custom_workout_name.clone())
            .unwrap_or_else(|| format!("Custom {}", split_label(sess.chosen_split)));
        let draft = custom_workout_from_session(
            format!("cw-{}", Uuid::now_v7()),
            fallback_name,
            &sess,
            &blocks,
            &sets,
            now_sec,
        );
        self.cw_draft_name = TextEdit::new(draft.name.clone());
        self.cw_draft_editing_id = None;
        self.cw_draft = draft;
        self.cw_draft_dirty = true;
        self.cw_draft_return_to = CustomBuilderReturn::Summary;
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn discard_custom_draft(&mut self, tx: &mut Tx) {
        self.cw_draft_dirty = false;
        self.cw_feedback = None;
        self.overlay = self.return_overlay_from_custom_builder();
        tx.haptic(Haptic::Selection);
    }

    /// Resolves `(location_id, Option<equipment>)` for `cw`, returning an error string if the
    /// workout is pinned to a gym location that has since been deleted.
    pub fn resolve_custom_workout_location(
        &self,
        cw: &CustomWorkout,
    ) -> Result<(String, Option<Vec<LocationEquipment>>), String> {
        match &cw.location {
            CustomWorkoutLocation::ActiveLocation => Ok((
                self.active_location_id.clone(),
                Some(self.location_equipment.clone()),
            )),
            CustomWorkoutLocation::NoLocation => Ok((UNCONSTRAINED_LOCATION_ID.to_string(), None)),
            CustomWorkoutLocation::FixedLocation { location_id } => {
                if self.locations.iter().any(|l| &l.id == location_id) {
                    Ok((
                        location_id.clone(),
                        Some(self.equipment_for_location(location_id)),
                    ))
                } else {
                    Err("Gym deleted — choose a location before starting.".into())
                }
            }
        }
    }

    pub fn custom_workout_location_label(&self, location: &CustomWorkoutLocation) -> (String, bool) {
        match location {
            CustomWorkoutLocation::ActiveLocation => {
                let name = self
                    .active_location()
                    .map(|l| l.name.as_str())
                    .unwrap_or("Any Gym");
                (name.to_string(), false)
            }
            CustomWorkoutLocation::NoLocation => ("No Location".into(), false),
            CustomWorkoutLocation::FixedLocation { location_id } => {
                if let Some(loc) = self.locations.iter().find(|l| &l.id == location_id) {
                    (loc.name.clone(), false)
                } else {
                    ("Gym Deleted".into(), true)
                }
            }
        }
    }

    pub fn location_display_name(&self, location_id: &str) -> String {
        if is_unconstrained_location(location_id) {
            return "No Location".into();
        }
        self.locations
            .iter()
            .find(|l| l.id == location_id)
            .map(|l| l.name.clone())
            .unwrap_or_else(|| location_id.to_string())
    }

    /// Materializes `cw` against its resolved location for live preview in Library/Builder.
    pub fn materialize_custom_workout_preview(
        &self,
        cw: &CustomWorkout,
        now_ms: i64,
    ) -> PlannedWorkout {
        let eq_opt = self
            .resolve_custom_workout_location(cw)
            .ok()
            .and_then(|(_, eq)| eq);
        let step_lb = self.unconstrained_step_lb();
        materialize_custom_workout(
            &self.catalog,
            &CustomPlanRequest {
                workout: cw,
                location_equipment: eq_opt.as_deref(),
                history: &self.history,
                recommended_split: self.plan.recommended_split,
                default_target_rir: self.default_target_rir,
                include_pre_set_warmups: self.include_pre_set_warmups,
                pre_set_warmup_mode: self.pre_set_warmup_mode,
                show_high_rep_tempo_cues: self.show_high_rep_tempo_cues,
                bypass_reacclimation: self.bypass_reacclimation,
                unconstrained_step_lb: step_lb,
                now_epoch_sec: now_ms / 1000,
            },
        )
    }

    pub fn cw_set_location(&mut self, loc: CustomWorkoutLocation, tx: &mut Tx) {
        self.cw_draft.location = loc;
        self.cw_draft_dirty = true;
        self.cw_feedback = None;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_toggle_warmup(&mut self, tx: &mut Tx) {
        self.cw_draft.include_warmup = !self.cw_draft.include_warmup;
        self.cw_draft_dirty = true;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_toggle_stretch(&mut self, tx: &mut Tx) {
        self.cw_draft.include_stretch = !self.cw_draft.include_stretch;
        self.cw_draft_dirty = true;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_add_exercise(&mut self, exercise_id: &str, now_ms: i64, tx: &mut Tx) {
        let Some(spec) = self.catalog.get(exercise_id) else {
            return;
        };
        let execution_mode = if spec.category == ExerciseCategory::Cardio
            || spec.pattern == MovementPattern::Conditioning
        {
            ExecutionMode::ForTime
        } else {
            ExecutionMode::Sequential
        };
        let sets = spec.default_sets.clamp(2, 4);
        let rest_sec = (((spec.default_rest_sec as f32 * self.rest_duration_scale) / 15.0).round()
            as u16
            * 15)
            .clamp(30, 300);

        self.cw_draft.blocks.push(CustomWorkoutBlock {
            id: format!("cwb-{}", Uuid::now_v7()),
            execution_mode,
            group_label: None,
            slots: vec![CustomWorkoutSlot {
                exercise_id: exercise_id.to_string(),
                target_weight_lb: None,
                target_reps_min: None,
                target_reps_max: None,
                target_rir: None,
            }],
            sets,
            rest_between_sets_sec: rest_sec,
            block_time_cap_sec: None,
            work_interval_sec: None,
            intra_set_rest_sec: None,
            tempo_cue: None,
        });
        self.cw_draft.updated_at = now_ms / 1000;
        self.cw_draft_dirty = true;
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn cw_add_superset_partner(&mut self, block_idx: usize, exercise_id: &str, tx: &mut Tx) {
        if self.catalog.get(exercise_id).is_none() {
            return;
        }
        if let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) {
            if blk.slots.len() < 2 {
                blk.slots.push(CustomWorkoutSlot {
                    exercise_id: exercise_id.to_string(),
                    target_weight_lb: None,
                    target_reps_min: None,
                    target_reps_max: None,
                    target_rir: None,
                });
            } else {
                blk.slots[1] = CustomWorkoutSlot {
                    exercise_id: exercise_id.to_string(),
                    target_weight_lb: None,
                    target_reps_min: None,
                    target_reps_max: None,
                    target_rir: None,
                };
            }
            blk.execution_mode = ExecutionMode::Superset;
            if blk.group_label.is_none() {
                blk.group_label = Some("A".into());
            }
            self.cw_draft_dirty = true;
            self.cw_feedback = None;
        }
        self.overlay = Overlay::CustomBlockEditor { block_idx };
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn cw_replace_slot(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        exercise_id: &str,
        tx: &mut Tx,
    ) {
        if self.catalog.get(exercise_id).is_none() {
            return;
        }
        if let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) {
            if let Some(slot) = blk.slots.get_mut(slot_idx) {
                slot.exercise_id = exercise_id.to_string();
                slot.target_weight_lb = None;
                self.cw_draft_dirty = true;
                self.cw_feedback = None;
            }
        }
        self.overlay = Overlay::CustomBlockEditor { block_idx };
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn cw_split_superset(&mut self, block_idx: usize, tx: &mut Tx) {
        let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) else {
            return;
        };
        if blk.slots.len() < 2 {
            blk.execution_mode = ExecutionMode::Sequential;
            blk.group_label = None;
            self.cw_draft_dirty = true;
            tx.haptic(Haptic::Selection);
            return;
        }
        let second_slot = blk.slots.remove(1);
        let sets = blk.sets;
        let rest = blk.rest_between_sets_sec;
        blk.execution_mode = ExecutionMode::Sequential;
        blk.group_label = None;
        let new_blk = CustomWorkoutBlock {
            id: format!("cwb-{}", Uuid::now_v7()),
            execution_mode: ExecutionMode::Sequential,
            group_label: None,
            slots: vec![second_slot],
            sets,
            rest_between_sets_sec: rest,
            block_time_cap_sec: None,
            work_interval_sec: None,
            intra_set_rest_sec: None,
            tempo_cue: None,
        };
        self.cw_draft.blocks.insert(block_idx + 1, new_blk);
        self.cw_draft_dirty = true;
        self.cw_feedback = None;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_set_block_mode(&mut self, block_idx: usize, mode: ExecutionMode, tx: &mut Tx) {
        let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) else {
            return;
        };
        // Enforce single-slot rule for non-Superset modes (Blocker #5).
        if mode != ExecutionMode::Superset && blk.slots.len() > 1 {
            self.cw_feedback =
                Some("Split superset first before switching to a single-slot mode.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        blk.execution_mode = mode;
        match mode {
            ExecutionMode::Superset => {
                if blk.group_label.is_none() {
                    blk.group_label = Some("A".into());
                }
                blk.block_time_cap_sec = None;
                blk.work_interval_sec = None;
                blk.intra_set_rest_sec = None;
            }
            ExecutionMode::Cluster => {
                blk.group_label = None;
                blk.intra_set_rest_sec = Some(15);
                blk.block_time_cap_sec = None;
                blk.work_interval_sec = None;
            }
            ExecutionMode::Emom => {
                blk.group_label = None;
                let mins = blk
                    .block_time_cap_sec
                    .map(|c| (c / 60).clamp(1, 60))
                    .unwrap_or(10);
                blk.block_time_cap_sec = Some(mins * 60);
                blk.sets = mins as u8;
                blk.rest_between_sets_sec = 0;
                blk.work_interval_sec = None;
                blk.intra_set_rest_sec = None;
            }
            ExecutionMode::Amrap => {
                blk.group_label = None;
                blk.block_time_cap_sec = Some(blk.block_time_cap_sec.unwrap_or(600).max(60));
                blk.rest_between_sets_sec = 0;
                blk.work_interval_sec = None;
                blk.intra_set_rest_sec = None;
            }
            ExecutionMode::ForTime => {
                blk.group_label = None;
                blk.work_interval_sec = None;
                blk.intra_set_rest_sec = None;
            }
            ExecutionMode::Interval => {
                blk.group_label = None;
                blk.work_interval_sec = Some(blk.work_interval_sec.unwrap_or(60));
                if blk.rest_between_sets_sec == 0 {
                    blk.rest_between_sets_sec = 30;
                }
                blk.block_time_cap_sec = None;
                blk.intra_set_rest_sec = None;
            }
            _ => {
                blk.group_label = None;
                blk.block_time_cap_sec = None;
                blk.work_interval_sec = None;
                blk.intra_set_rest_sec = None;
            }
        }
        self.cw_draft_dirty = true;
        self.cw_feedback = None;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_adjust_block_sets(&mut self, block_idx: usize, delta: i16, tx: &mut Tx) {
        let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) else {
            return;
        };
        if blk.execution_mode == ExecutionMode::Emom {
            let mins = ((blk.sets as i16) + delta).clamp(1, 60) as u8;
            blk.sets = mins;
            blk.block_time_cap_sec = Some((mins as u32) * 60);
        } else {
            blk.sets = ((blk.sets as i16) + delta).clamp(1, 10) as u8;
        }
        self.cw_draft_dirty = true;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_adjust_block_rest(&mut self, block_idx: usize, delta_sec: i32, tx: &mut Tx) {
        let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) else {
            return;
        };
        blk.rest_between_sets_sec =
            ((blk.rest_between_sets_sec as i32) + delta_sec).clamp(0, 300) as u16;
        self.cw_draft_dirty = true;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_adjust_block_time_cap_min(&mut self, block_idx: usize, delta_min: i32, tx: &mut Tx) {
        let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) else {
            return;
        };
        let cur_min = blk.block_time_cap_sec.map(|s| (s / 60) as i32).unwrap_or(0);
        if blk.execution_mode == ExecutionMode::ForTime {
            let next_min = (cur_min + delta_min).clamp(0, 60);
            blk.block_time_cap_sec = (next_min > 0).then_some((next_min as u32) * 60);
        } else {
            let next_min = (if cur_min == 0 { 10 } else { cur_min } + delta_min).clamp(1, 60);
            blk.block_time_cap_sec = Some((next_min as u32) * 60);
            if blk.execution_mode == ExecutionMode::Emom {
                blk.sets = next_min as u8;
            }
        }
        self.cw_draft_dirty = true;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_adjust_block_work_interval(&mut self, block_idx: usize, delta_sec: i32, tx: &mut Tx) {
        let Some(blk) = self.cw_draft.blocks.get_mut(block_idx) else {
            return;
        };
        let cur = blk.work_interval_sec.unwrap_or(60) as i32;
        blk.work_interval_sec = Some((cur + delta_sec).clamp(15, 300) as u16);
        self.cw_draft_dirty = true;
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_move_block(&mut self, block_idx: usize, delta: isize, tx: &mut Tx) {
        let target = (block_idx as isize) + delta;
        if target < 0 || (target as usize) >= self.cw_draft.blocks.len() {
            return;
        }
        let target = target as usize;
        self.cw_draft.blocks.swap(block_idx, target);
        self.cw_draft_dirty = true;
        if matches!(self.overlay, Overlay::CustomBlockEditor { .. }) {
            self.overlay = Overlay::CustomBlockEditor { block_idx: target };
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_remove_block(&mut self, block_idx: usize, tx: &mut Tx) {
        if block_idx < self.cw_draft.blocks.len() {
            self.cw_draft.blocks.remove(block_idx);
            self.cw_draft_dirty = true;
            self.cw_feedback = None;
        }
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Selection);
    }

    fn cw_draft_constraint_for_exercise(&self, exercise_id: &str) -> Option<EquipmentConstraint> {
        let eq = self
            .resolve_custom_workout_location(&self.cw_draft)
            .ok()
            .and_then(|(_, e)| e)?;
        let spec = self.catalog.get(exercise_id)?;
        eq.iter()
            .find(|le| le.available && le.equipment_id == spec.primary_equipment)
            .map(|le| le.constraint.clone())
    }

    pub fn cw_toggle_slot_weight_override(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let preview = self.materialize_custom_workout_preview(&self.cw_draft, now_ms);
        let default_total = preview
            .blocks
            .get(block_idx)
            .and_then(|b| b.exercises.get(slot_idx))
            .map(|p| p.total_load_lb)
            .filter(|w| *w > 0.0)
            .unwrap_or(50.0);
        if let Some(slot) = self
            .cw_draft
            .blocks
            .get_mut(block_idx)
            .and_then(|b| b.slots.get_mut(slot_idx))
        {
            if slot.target_weight_lb.is_some() {
                slot.target_weight_lb = None;
            } else {
                slot.target_weight_lb = Some(round2_lb(default_total));
            }
            self.cw_draft_dirty = true;
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_adjust_slot_weight(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        direction: i8,
        tx: &mut Tx,
    ) {
        let Some((ex_id, cur_total)) = self
            .cw_draft
            .blocks
            .get(block_idx)
            .and_then(|b| b.slots.get(slot_idx))
            .and_then(|s| s.target_weight_lb.map(|w| (s.exercise_id.clone(), w)))
        else {
            return;
        };
        let load_display = self
            .catalog
            .get(&ex_id)
            .map(|e| e.load_display)
            .unwrap_or(anyset_domain::LoadDisplayMode::TotalLoad);
        let constraint = self.cw_draft_constraint_for_exercise(&ex_id);
        let cur_display = total_to_display_setting_opt(cur_total, load_display, constraint.as_ref());
        let step_lb = constraint
            .as_ref()
            .and_then(|c| c.weight_increment_lb())
            .unwrap_or(5.0);

        let next_display = if self.units.weight == WeightUnit::Kg {
            let step_kg = step_in_display_unit(step_lb, WeightUnit::Kg);
            step_canonical_lb_by_display_delta(
                cur_display,
                if direction > 0 { step_kg } else { -step_kg },
                WeightUnit::Kg,
            )
            .max(0.0)
        } else {
            round2_lb((cur_display + (direction as f32) * step_lb).max(0.0))
        };

        let next_total = round2_lb(display_to_total_load_opt(
            next_display,
            load_display,
            constraint.as_ref(),
        ));
        if let Some(slot) = self
            .cw_draft
            .blocks
            .get_mut(block_idx)
            .and_then(|b| b.slots.get_mut(slot_idx))
        {
            slot.target_weight_lb = Some(next_total.max(0.0));
            self.cw_draft_dirty = true;
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_toggle_slot_reps_override(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        tx: &mut Tx,
    ) {
        let ex_id = self
            .cw_draft
            .blocks
            .get(block_idx)
            .and_then(|b| b.slots.get(slot_idx))
            .map(|s| s.exercise_id.clone());
        let (def_min, def_max) = ex_id
            .as_deref()
            .and_then(|id| self.catalog.get(id))
            .map(|e| (e.default_rep_min, e.default_rep_max))
            .unwrap_or((8, 12));
        if let Some(slot) = self
            .cw_draft
            .blocks
            .get_mut(block_idx)
            .and_then(|b| b.slots.get_mut(slot_idx))
        {
            if slot.target_reps_min.is_some() || slot.target_reps_max.is_some() {
                slot.target_reps_min = None;
                slot.target_reps_max = None;
            } else {
                slot.target_reps_min = Some(def_min);
                slot.target_reps_max = Some(def_max);
            }
            self.cw_draft_dirty = true;
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_adjust_slot_reps(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        min_delta: i16,
        max_delta: i16,
        tx: &mut Tx,
    ) {
        if let Some(slot) = self
            .cw_draft
            .blocks
            .get_mut(block_idx)
            .and_then(|b| b.slots.get_mut(slot_idx))
        {
            let lo = ((slot.target_reps_min.unwrap_or(8) as i16) + min_delta).clamp(1, 50) as u16;
            let hi = ((slot.target_reps_max.unwrap_or(12) as i16) + max_delta)
                .clamp(lo as i16, 50) as u16;
            slot.target_reps_min = Some(lo);
            slot.target_reps_max = Some(hi);
            self.cw_draft_dirty = true;
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_set_slot_rir(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        rir: Option<f32>,
        tx: &mut Tx,
    ) {
        if let Some(slot) = self
            .cw_draft
            .blocks
            .get_mut(block_idx)
            .and_then(|b| b.slots.get_mut(slot_idx))
        {
            slot.target_rir = rir;
            self.cw_draft_dirty = true;
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn cw_save_draft(&mut self, now_ms: i64, tx: &mut Tx) -> bool {
        if self.cw_draft.blocks.is_empty() {
            self.cw_feedback = Some("Add at least one exercise before saving.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return false;
        }
        let now_sec = now_ms / 1000;
        let trimmed = self.cw_draft_name.text.trim();
        let name = if trimmed.is_empty() {
            "Custom Workout".to_string()
        } else {
            trimmed.to_string()
        };
        self.cw_draft.name = name.clone();
        self.cw_draft_name = TextEdit::new(name);
        if self.cw_draft_editing_id.is_none() {
            self.cw_draft.created_at = now_sec;
        }
        self.cw_draft.updated_at = now_sec;

        if let Err(err) = self.store.upsert_custom_workout(&self.cw_draft) {
            self.cw_feedback = Some(format!("Save failed: {err}"));
            tx.haptic(Haptic::Notify(HapticOutcome::Error));
            return false;
        }
        self.cw_draft_editing_id = Some(self.cw_draft.id.clone());
        self.cw_draft_dirty = false;
        self.custom_workouts = self.store.list_custom_workouts().unwrap_or_default();
        self.cw_feedback = Some("Template saved.".into());
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
        true
    }

    pub fn cw_duplicate_draft(&mut self, now_ms: i64, tx: &mut Tx) {
        if self.cw_draft.blocks.is_empty() {
            return;
        }
        let now_sec = now_ms / 1000;
        let base_name = self.cw_draft_name.text.trim();
        let copy_name = if base_name.is_empty() {
            "Custom Workout (Copy)".to_string()
        } else {
            format!("{base_name} (Copy)")
        };
        let mut copy = self.cw_draft.clone();
        copy.id = format!("cw-{}", Uuid::now_v7());
        copy.name = copy_name.clone();
        copy.created_at = now_sec;
        copy.updated_at = now_sec;
        copy.last_used_at = None;
        for blk in &mut copy.blocks {
            blk.id = format!("cwb-{}", Uuid::now_v7());
        }
        if self.store.upsert_custom_workout(&copy).is_ok() {
            self.custom_workouts = self.store.list_custom_workouts().unwrap_or_default();
            self.cw_draft_name = TextEdit::new(copy_name);
            self.cw_draft_editing_id = Some(copy.id.clone());
            self.cw_draft = copy;
            self.cw_draft_dirty = false;
            self.cw_feedback = Some("Duplicated template.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        }
    }

    pub fn cw_confirm_delete_workout(&mut self, workout_id: &str, now_ms: i64, tx: &mut Tx) {
        let _ = self.store.delete_custom_workout(workout_id, now_ms / 1000);
        self.custom_workouts = self.store.list_custom_workouts().unwrap_or_default();
        self.cw_draft_editing_id = None;
        self.cw_draft_dirty = false;
        self.cw_feedback = None;
        self.overlay = Overlay::CustomWorkouts;
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn start_custom_workout_by_id(&mut self, workout_id: &str, now_ms: i64, tx: &mut Tx) {
        let Some(cw) = self
            .custom_workouts
            .iter()
            .find(|w| w.id == workout_id)
            .cloned()
            .or_else(|| self.store.get_custom_workout(workout_id).ok().flatten())
        else {
            return;
        };
        self.launch_custom_workout(&cw, true, now_ms, tx);
    }

    pub fn start_custom_workout_draft(&mut self, now_ms: i64, tx: &mut Tx) {
        if self.cw_draft.blocks.is_empty() {
            self.cw_feedback = Some("Add at least one exercise before starting.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        // If editing an existing saved template with unsaved changes, persist it before starting.
        let is_saved_template = if self.cw_draft_editing_id.is_some() {
            if self.cw_draft_dirty && !self.cw_save_draft(now_ms, tx) {
                return;
            }
            true
        } else {
            false
        };
        let mut draft = self.cw_draft.clone();
        let trimmed = self.cw_draft_name.text.trim();
        draft.name = if trimmed.is_empty() {
            "Custom Workout".to_string()
        } else {
            trimmed.to_string()
        };
        self.launch_custom_workout(&draft, is_saved_template, now_ms, tx);
    }

    fn launch_custom_workout(
        &mut self,
        cw: &CustomWorkout,
        is_saved_template: bool,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        if self.active.is_some() && self.screen != Screen::Summary {
            self.cw_feedback =
                Some("Finish or discard your active workout before starting another.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        if cw.blocks.is_empty() {
            self.cw_feedback = Some("Custom workout has no exercises.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        let (location_id, eq_opt) = match self.resolve_custom_workout_location(cw) {
            Ok(pair) => pair,
            Err(msg) => {
                self.cw_feedback = Some(msg);
                tx.haptic(Haptic::Notify(HapticOutcome::Warning));
                return;
            }
        };
        let step_lb = self.unconstrained_step_lb();
        let plan = materialize_custom_workout(
            &self.catalog,
            &CustomPlanRequest {
                workout: cw,
                location_equipment: eq_opt.as_deref(),
                history: &self.history,
                recommended_split: self.plan.recommended_split,
                default_target_rir: self.default_target_rir,
                include_pre_set_warmups: self.include_pre_set_warmups,
                pre_set_warmup_mode: self.pre_set_warmup_mode,
                show_high_rep_tempo_cues: self.show_high_rep_tempo_cues,
                bypass_reacclimation: self.bypass_reacclimation,
                unconstrained_step_lb: step_lb,
                now_epoch_sec: now_ms / 1000,
            },
        );
        let started = self.start_session_from_planned(
            plan,
            location_id,
            Some(cw.name.clone()),
            is_saved_template.then(|| cw.id.clone()),
            cw.include_warmup,
            false,
            false,
            cw.include_stretch,
            self.include_pre_set_warmups && eq_opt.is_some(),
            self.pre_set_warmup_mode,
            now_ms,
            tx,
        );
        if started && is_saved_template {
            // Strictly local-only timestamp update (never queues a sync op).
            let _ = self
                .store
                .touch_custom_workout_last_used_local(&cw.id, now_ms / 1000);
            self.custom_workouts = self.store.list_custom_workouts().unwrap_or_default();
        }
    }

    pub fn export_custom_workout_openset(
        &mut self,
        workout_id: &str,
        anchor_key: impl Into<String>,
        tx: &mut Tx,
    ) {
        let Some(cw) = self
            .custom_workouts
            .iter()
            .find(|w| w.id == workout_id)
            .cloned()
        else {
            return;
        };
        let doc = export_custom_workout(&cw);
        if let Ok(json) = serde_json::to_string_pretty(&doc) {
            self.last_openset_export = Some(json.clone());
            self.cw_feedback = Some(format!(
                "Exported {} as OpenSet v1 JSON ({} B).",
                cw.name,
                json.len()
            ));
            let title = format!("Anyset — {}", cw.name);
            tx.share(
                Share::new().title(title).text(json),
                anchor_key.into(),
                |st: &mut State, res, _| {
                    st.cw_feedback = match res {
                        Ok(Some(target)) => Some(format!("Shared template to {target}")),
                        Ok(None) => Some("Template share sheet closed.".into()),
                        Err(e) => Some(format!("Share error: {e:?}")),
                    };
                },
            );
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        }
    }

    pub fn import_openset_to_custom_workout(&mut self, now_ms: i64, tx: &mut Tx) {
        let raw = self.openset_import_input.text.trim();
        if raw.is_empty() {
            self.openset_import_error =
                Some("Paste OpenSet v1 JSON or tap Load Sample first.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        let imported = match import_custom_workout_json(raw, &self.catalog, now_ms / 1000) {
            Ok(cw) => cw,
            Err(e) => {
                self.openset_import_error = Some(format!("Invalid OpenSet v1 JSON: {e}"));
                tx.haptic(Haptic::Notify(HapticOutcome::Error));
                return;
            }
        };
        if imported.blocks.is_empty() {
            self.openset_import_error = Some("OpenSet workout contains zero usable blocks.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        self.openset_import_error = None;
        self.cw_draft_name = TextEdit::new(imported.name.clone());
        self.cw_draft_editing_id = None;
        self.cw_draft = imported;
        self.cw_draft_dirty = true;
        self.cw_draft_return_to = CustomBuilderReturn::CustomWorkouts;
        self.cw_feedback = Some("Imported from OpenSet v1 · Review and Save or Start.".into());
        self.overlay = Overlay::CustomWorkoutBuilder;
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }
}
