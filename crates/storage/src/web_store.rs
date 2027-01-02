//! Pure-Rust persistent `LocalStore` implementation for `wasm32` (backed by browser
//! `localStorage` with an in-memory materialized state matching the SQLite schema and
//! sync op-log contract). Also compiled in native `#[cfg(test)]` builds so parity tests
//! run directly under `cargo test -p anyset-storage`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use anyset_domain::{
    CapAdaptation, CustomWorkout, EquipmentConstraint, ExerciseBlock, ExercisePreference,
    ExerciseSpec, ExecutionMode, Location, LocationEquipment, MuscleGroup, MuscleTarget, SetKind,
    SplitKind, SyncOp, WorkoutSession, WorkoutSet,
};
use serde::{Deserialize, Serialize};

use crate::{
    ApplyRemoteResult, ExerciseHistoryEntry, KEY_SEPARATOR, SYNC_JOINED_KEY, SYNC_PAGE_SIZE,
    SYNC_TARGET_KEY, StorageError, custom_exercise_op, enum_to_snake, exercise_block_op,
    location_equipment_op, location_op, muscle_target_op, row_key, workout_session_op,
    workout_set_op,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OutboxRow {
    local_seq: u64,
    op: SyncOp,
    synced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CustomExerciseRow {
    spec: ExerciseSpec,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CustomWorkoutRow {
    workout: CustomWorkout,
    last_used_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ActiveCheckpointRow {
    session_id: String,
    screen_tag: String,
    checkpoint_json: String,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UnappliedOpRow {
    op: SyncOp,
    error: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct StoreSnapshot {
    #[serde(default)]
    locations: HashMap<String, Location>,
    /// Keyed by `(location_id, equipment_id)` encoded as `"{location_id}\u{0}{equipment_id}"` for JSON map compatibility.
    #[serde(default)]
    location_equipment: HashMap<String, LocationEquipment>,
    /// Keyed by snake-case `muscle_id`.
    #[serde(default)]
    muscle_targets: BTreeMap<String, MuscleTarget>,
    #[serde(default)]
    workout_sessions: HashMap<String, WorkoutSession>,
    #[serde(default)]
    exercise_blocks: HashMap<String, ExerciseBlock>,
    #[serde(default)]
    workout_sets: HashMap<String, WorkoutSet>,
    #[serde(default)]
    outbox: Vec<OutboxRow>,
    #[serde(default)]
    next_local_seq: u64,
    #[serde(default)]
    applied_ops: HashMap<String, i64>,
    #[serde(default)]
    sync_join_seen: HashSet<(String, String)>,
    #[serde(default)]
    join_queued_ops: HashSet<String>,
    #[serde(default)]
    unapplied_ops: Vec<UnappliedOpRow>,
    #[serde(default)]
    sync_state: HashMap<String, String>,
    #[serde(default)]
    custom_exercises: HashMap<String, CustomExerciseRow>,
    #[serde(default)]
    custom_workouts: HashMap<String, CustomWorkoutRow>,
    #[serde(default)]
    active_checkpoint: Option<ActiveCheckpointRow>,
    #[serde(default)]
    exercise_preferences: HashMap<String, ExercisePreference>,
}

fn eq_key(location_id: &str, equipment_id: &str) -> String {
    format!("{location_id}\0{equipment_id}")
}

#[cfg(target_arch = "wasm32")]
fn web_storage_get(key: &str) -> Option<String> {
    let window = web_sys::window()?;
    let storage = window.local_storage().ok().flatten()?;
    storage.get_item(key).ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn web_storage_set(key: &str, value: &str) {
    if let Some(storage) = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
    {
        let _ = storage.set_item(key, value);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn web_storage_get(_key: &str) -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn web_storage_set(_key: &str, _value: &str) {}

pub struct LocalStore {
    data: StoreSnapshot,
    client_id: String,
    storage_key: Option<String>,
}

impl LocalStore {
    pub fn open(path: &Path, client_id: impl Into<String>) -> Result<Self, StorageError> {
        let key = path
            .to_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("anyset:store:v1")
            .to_string();
        let data = web_storage_get(&key)
            .and_then(|raw| serde_json::from_str::<StoreSnapshot>(&raw).ok())
            .unwrap_or_default();
        Ok(Self {
            data,
            client_id: client_id.into(),
            storage_key: Some(key),
        })
    }

    pub fn open_in_memory(client_id: impl Into<String>) -> Result<Self, StorageError> {
        Ok(Self {
            data: StoreSnapshot::default(),
            client_id: client_id.into(),
            storage_key: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn export_snapshot_json(&self) -> Result<String, StorageError> {
        Ok(serde_json::to_string(&self.data)?)
    }

    #[cfg(test)]
    pub(crate) fn from_snapshot_json(
        raw: &str,
        client_id: impl Into<String>,
    ) -> Result<Self, StorageError> {
        let data: StoreSnapshot = serde_json::from_str(raw)?;
        Ok(Self {
            data,
            client_id: client_id.into(),
            storage_key: None,
        })
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    fn persist(&self) {
        if let Some(key) = &self.storage_key {
            if let Ok(raw) = serde_json::to_string(&self.data) {
                web_storage_set(key, &raw);
            }
        }
    }

    fn push_outbox(&mut self, op: &SyncOp) {
        self.data.next_local_seq += 1;
        self.data.outbox.push(OutboxRow {
            local_seq: self.data.next_local_seq,
            op: op.clone(),
            synced: false,
        });
    }

    pub fn upsert_custom_exercise(
        &mut self,
        spec: &ExerciseSpec,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let spec_json = serde_json::to_string(spec)?;
        let payload_json = serde_json::to_string(&serde_json::json!({
            "id": spec.id,
            "spec_json": spec_json,
            "updated_at": now,
        }))?;
        let op = SyncOp::new(
            &self.client_id,
            "custom_exercise",
            "upsert",
            payload_json,
            now,
        );
        self.data.custom_exercises.insert(
            spec.id.clone(),
            CustomExerciseRow {
                spec: spec.clone(),
                updated_at: now,
            },
        );
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn delete_custom_exercise(
        &mut self,
        id: &str,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(&serde_json::json!({ "id": id }))?;
        let op = SyncOp::new(
            &self.client_id,
            "custom_exercise",
            "delete",
            payload_json,
            now,
        );
        self.data.custom_exercises.remove(id);
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn list_custom_exercises(&self) -> Result<Vec<ExerciseSpec>, StorageError> {
        let mut rows: Vec<&CustomExerciseRow> = self.data.custom_exercises.values().collect();
        rows.sort_by(|a, b| {
            a.updated_at
                .cmp(&b.updated_at)
                .then_with(|| a.spec.id.cmp(&b.spec.id))
        });
        Ok(rows.into_iter().map(|r| r.spec.clone()).collect())
    }

    pub fn upsert_custom_workout(
        &mut self,
        workout: &CustomWorkout,
    ) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(workout)?;
        let op = SyncOp::new(
            &self.client_id,
            "custom_workout",
            "upsert",
            payload_json,
            workout.updated_at,
        );
        let preserved_last_used = workout.last_used_at.or_else(|| {
            self.data
                .custom_workouts
                .get(&workout.id)
                .and_then(|existing| existing.last_used_at)
        });
        self.data.custom_workouts.insert(
            workout.id.clone(),
            CustomWorkoutRow {
                workout: workout.clone(),
                last_used_at: preserved_last_used,
            },
        );
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn touch_custom_workout_last_used_local(
        &mut self,
        id: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        if let Some(row) = self.data.custom_workouts.get_mut(id) {
            row.last_used_at = Some(now);
            self.persist();
        }
        Ok(())
    }

    pub fn delete_custom_workout(
        &mut self,
        id: &str,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(&serde_json::json!({ "id": id }))?;
        let op = SyncOp::new(
            &self.client_id,
            "custom_workout",
            "delete",
            payload_json,
            now,
        );
        self.data.custom_workouts.remove(id);
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn list_custom_workouts(&self) -> Result<Vec<CustomWorkout>, StorageError> {
        let mut rows: Vec<&CustomWorkoutRow> = self.data.custom_workouts.values().collect();
        rows.sort_by(|a, b| {
            let a_key = a.last_used_at.unwrap_or(a.workout.updated_at);
            let b_key = b.last_used_at.unwrap_or(b.workout.updated_at);
            b_key
                .cmp(&a_key)
                .then_with(|| b.workout.updated_at.cmp(&a.workout.updated_at))
                .then_with(|| a.workout.id.cmp(&b.workout.id))
        });
        Ok(rows
            .into_iter()
            .map(|r| {
                let mut cw = r.workout.clone();
                cw.last_used_at = r.last_used_at;
                cw
            })
            .collect())
    }

    pub fn get_custom_workout(&self, id: &str) -> Result<Option<CustomWorkout>, StorageError> {
        Ok(self.data.custom_workouts.get(id).map(|r| {
            let mut cw = r.workout.clone();
            cw.last_used_at = r.last_used_at;
            cw
        }))
    }

    pub fn upsert_location(&mut self, loc: &Location) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(loc)?;
        let op = SyncOp::new(
            &self.client_id,
            "location",
            "upsert",
            payload_json,
            loc.updated_at,
        );
        self.data.locations.insert(loc.id.clone(), loc.clone());
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn delete_location(&mut self, location_id: &str, now: i64) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(&serde_json::json!({ "id": location_id }))?;
        let op = SyncOp::new(&self.client_id, "location", "delete", payload_json, now);
        self.data.locations.remove(location_id);
        // Mirror SQLite `ON DELETE CASCADE` on `location_equipment`
        self.data
            .location_equipment
            .retain(|_, eq| eq.location_id != location_id);
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn rename_location(
        &mut self,
        location_id: &str,
        new_name: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        if let Some(loc) = self.data.locations.get_mut(location_id) {
            loc.name = new_name.to_string();
            loc.updated_at = now;
            self.persist();
        }
        Ok(())
    }

    pub fn set_default_location(
        &mut self,
        location_id: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        for loc in self.data.locations.values_mut() {
            loc.is_default = false;
        }
        if let Some(loc) = self.data.locations.get_mut(location_id) {
            loc.is_default = true;
            loc.updated_at = now;
        }
        self.persist();
        Ok(())
    }

    pub fn delete_location_equipment(
        &mut self,
        location_id: &str,
        equipment_id: &str,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(&serde_json::json!({
            "location_id": location_id,
            "equipment_id": equipment_id,
        }))?;
        let op = SyncOp::new(
            &self.client_id,
            "location_equipment",
            "delete",
            payload_json,
            now,
        );
        self.data
            .location_equipment
            .remove(&eq_key(location_id, equipment_id));
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn upsert_location_equipment(
        &mut self,
        eq: &LocationEquipment,
    ) -> Result<SyncOp, StorageError> {
        let constraint_json = serde_json::to_string(&eq.constraint)?;
        let load_model = eq.constraint.load_model_tag();
        let payload_json = serde_json::to_string(&serde_json::json!({
            "location_id": eq.location_id,
            "equipment_id": eq.equipment_id,
            "available": eq.available,
            "load_model": load_model,
            "constraint_json": constraint_json,
            "custom_photo_uri": eq.custom_photo_uri,
            "notes": eq.notes,
            "updated_at": eq.updated_at,
        }))?;
        let op = SyncOp::new(
            &self.client_id,
            "location_equipment",
            "upsert",
            payload_json,
            eq.updated_at,
        );
        self.data
            .location_equipment
            .insert(eq_key(&eq.location_id, &eq.equipment_id), eq.clone());
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn upsert_muscle_target(&mut self, target: &MuscleTarget) -> Result<SyncOp, StorageError> {
        let muscle_id = enum_to_snake(&target.muscle)?;
        let payload_json = serde_json::to_string(&serde_json::json!({
            "muscle_id": muscle_id,
            "weekly_min_sets": target.weekly_min_sets,
            "weekly_target_sets": target.weekly_target_sets,
            "priority_weight": target.priority_weight,
            "recovery_hours": target.recovery_hours,
            "updated_at": target.updated_at,
        }))?;
        let op = SyncOp::new(
            &self.client_id,
            "muscle_target",
            "upsert",
            payload_json,
            target.updated_at,
        );
        self.data.muscle_targets.insert(muscle_id, target.clone());
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn reset_muscle_targets_to_defaults(
        &mut self,
        now: i64,
    ) -> Result<Vec<MuscleTarget>, StorageError> {
        let mut defaults = Vec::with_capacity(MuscleGroup::ALL.len());
        for muscle in MuscleGroup::ALL {
            let target = MuscleTarget::standard(muscle, now);
            let muscle_id = enum_to_snake(&target.muscle)?;
            let payload_json = serde_json::to_string(&serde_json::json!({
                "muscle_id": muscle_id,
                "weekly_min_sets": target.weekly_min_sets,
                "weekly_target_sets": target.weekly_target_sets,
                "priority_weight": target.priority_weight,
                "recovery_hours": target.recovery_hours,
                "updated_at": target.updated_at,
            }))?;
            let op = SyncOp::new(
                &self.client_id,
                "muscle_target",
                "upsert",
                payload_json,
                target.updated_at,
            );
            self.data.muscle_targets.insert(muscle_id, target.clone());
            self.push_outbox(&op);
            defaults.push(target);
        }
        self.persist();
        Ok(defaults)
    }

    pub fn upsert_workout_session(
        &mut self,
        session: &WorkoutSession,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(session)?;
        let op = SyncOp::new(
            &self.client_id,
            "workout_session",
            "upsert",
            payload_json,
            now,
        );
        self.data
            .workout_sessions
            .insert(session.id.clone(), session.clone());
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn upsert_exercise_block(
        &mut self,
        block: &ExerciseBlock,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let execution_mode = enum_to_snake(&block.execution_mode)?;
        let cap_adaptation_json = match &block.cap_adaptation {
            Some(c) => Some(serde_json::to_string(c)?),
            None => None,
        };
        let payload_json = serde_json::to_string(&serde_json::json!({
            "id": block.id,
            "session_id": block.session_id,
            "block_order": block.block_order,
            "execution_mode": execution_mode,
            "group_label": block.group_label,
            "group_slot": block.group_slot,
            "transition_sec": block.transition_sec,
            "planned_exercise_id": block.planned_exercise_id,
            "cap_adaptation_json": cap_adaptation_json,
            "tempo_cue": block.tempo_cue,
            "burst_target_count": block.burst_target_count,
            "block_time_cap_sec": block.block_time_cap_sec,
            "rest_between_sets_sec": block.rest_between_sets_sec,
            "intra_set_rest_sec": block.intra_set_rest_sec,
        }))?;
        let op = SyncOp::new(
            &self.client_id,
            "exercise_block",
            "upsert",
            payload_json,
            now,
        );
        self.data
            .exercise_blocks
            .insert(block.id.clone(), block.clone());
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn upsert_workout_set(
        &mut self,
        set: &WorkoutSet,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(set)?;
        let op = SyncOp::new(&self.client_id, "workout_set", "upsert", payload_json, now);
        self.data.workout_sets.insert(set.id.clone(), set.clone());
        self.push_outbox(&op);
        self.persist();
        Ok(op)
    }

    pub fn delete_workout_set(&mut self, set_id: &str, now: i64) -> Result<(), StorageError> {
        if self.data.workout_sets.remove(set_id).is_some() {
            let payload = serde_json::json!({ "id": set_id }).to_string();
            let op = SyncOp::new(&self.client_id, "workout_set", "delete", payload, now);
            self.push_outbox(&op);
            self.persist();
        }
        Ok(())
    }

    pub fn existing_set_ids(
        &self,
        candidate_ids: &[String],
    ) -> Result<HashSet<String>, StorageError> {
        let mut found = HashSet::new();
        for id in candidate_ids {
            if self.data.workout_sets.contains_key(id) {
                found.insert(id.clone());
            }
        }
        Ok(found)
    }

    pub fn import_history_batch(
        &mut self,
        sessions: &[WorkoutSession],
        blocks: &[ExerciseBlock],
        sets: &[WorkoutSet],
    ) -> Result<(usize, usize), StorageError> {
        let imported_at = |session_id: &str| {
            sessions
                .iter()
                .find(|s| s.id == session_id)
                .map_or(0, |s| s.started_at)
        };
        for session in sessions {
            if !self.data.workout_sessions.contains_key(&session.id) {
                let op = workout_session_op(&self.client_id, session, session.started_at)?;
                self.data
                    .workout_sessions
                    .insert(session.id.clone(), session.clone());
                self.push_outbox(&op);
            }
        }
        for block in blocks {
            if !self.data.exercise_blocks.contains_key(&block.id) {
                let op =
                    exercise_block_op(&self.client_id, block, imported_at(&block.session_id))?;
                self.data
                    .exercise_blocks
                    .insert(block.id.clone(), block.clone());
                self.push_outbox(&op);
            }
        }
        let mut inserted_sets = 0usize;
        let mut skipped_duplicates = 0usize;
        for set in sets {
            if self.data.workout_sets.contains_key(&set.id) {
                skipped_duplicates += 1;
            } else {
                let op = workout_set_op(&self.client_id, set, set.completed_at.unwrap_or(0))?;
                self.data.workout_sets.insert(set.id.clone(), set.clone());
                self.push_outbox(&op);
                inserted_sets += 1;
            }
        }
        self.persist();
        Ok((inserted_sets, skipped_duplicates))
    }

    pub fn commit_sync_batch(
        &mut self,
        sent_op_ids: &[String],
        ops: &[SyncOp],
        latest_seq: i64,
    ) -> Result<ApplyRemoteResult, StorageError> {
        let mut draft = self.data.clone();
        // Sent ops remain pending while the page is applied so older remote ops don't overwrite them.
        let result = apply_ops_snapshot(&mut draft, ops, latest_seq)?;
        if !sent_op_ids.is_empty() {
            let sent_set: HashSet<&str> = sent_op_ids.iter().map(String::as_str).collect();
            for row in &mut draft.outbox {
                if sent_set.contains(row.op.op_id.as_str()) {
                    row.synced = true;
                }
            }
        }
        self.data = draft;
        self.persist();
        Ok(result)
    }

    pub fn is_joining(&self) -> Result<bool, StorageError> {
        Ok(match self.get_setting(SYNC_JOINED_KEY)?.as_deref() {
            Some("1") => false,
            Some(_) => true,
            None => self.last_synced_seq()? == 0,
        })
    }

    pub fn commit_join_page(
        &mut self,
        ops: &[SyncOp],
        latest_seq: i64,
    ) -> Result<ApplyRemoteResult, StorageError> {
        let mut draft = self.data.clone();
        for op in ops {
            if newer_local_row_exists_snapshot(&draft, op) {
                continue;
            }
            if let Ok(Some(key)) = row_key(&op.entity_type, &op.payload_json) {
                draft.sync_join_seen.insert(key);
            }
        }
        let result = apply_ops_snapshot(&mut draft, ops, latest_seq)?;
        let caught_up = ops.len() < SYNC_PAGE_SIZE;
        if caught_up {
            queue_rows_missing_from_server_snapshot(&mut draft, &self.client_id)?;
            draft.sync_join_seen.clear();
        }
        draft.sync_state.insert(
            SYNC_JOINED_KEY.into(),
            if caught_up { "1" } else { "0" }.into(),
        );
        self.data = draft;
        self.persist();
        Ok(result)
    }

    pub fn bind_sync_target(&mut self, target: &str) -> Result<bool, StorageError> {
        let previous = self.get_setting(SYNC_TARGET_KEY)?;
        if previous.as_deref() == Some(target) {
            return Ok(false);
        }
        let started = self.last_synced_seq()? > 0 || self.get_setting(SYNC_JOINED_KEY)?.is_some();
        if started {
            self.data.applied_ops.clear();
            self.data.sync_join_seen.clear();
            self.data.unapplied_ops.clear();
            let join_ops = std::mem::take(&mut self.data.join_queued_ops);
            self.data
                .outbox
                .retain(|row| row.synced || !join_ops.contains(&row.op.op_id));
            self.data.sync_state.insert("last_seq".into(), "0".into());
            self.data
                .sync_state
                .insert(SYNC_JOINED_KEY.into(), "0".into());
        }
        self.data
            .sync_state
            .insert(SYNC_TARGET_KEY.into(), target.to_string());
        self.persist();
        Ok(started)
    }

    pub fn adopt_sync_target(&mut self, target: &str) -> Result<(), StorageError> {
        if self.get_setting(SYNC_TARGET_KEY)?.is_none() {
            self.set_setting(SYNC_TARGET_KEY, target)?;
        }
        Ok(())
    }

    pub fn discard_unsent_ops(
        &mut self,
        discard: impl Fn(&SyncOp) -> bool,
    ) -> Result<(), StorageError> {
        self.data
            .outbox
            .retain(|row| row.synced || !discard(&row.op));
        self.persist();
        Ok(())
    }

    pub fn list_unapplied_ops(&self) -> Result<Vec<(SyncOp, String)>, StorageError> {
        Ok(self
            .data
            .unapplied_ops
            .iter()
            .map(|r| (r.op.clone(), r.error.clone()))
            .collect())
    }

    pub fn apply_remote_ops(
        &mut self,
        ops: &[SyncOp],
        latest_seq: i64,
    ) -> Result<ApplyRemoteResult, StorageError> {
        self.commit_sync_batch(&[], ops, latest_seq)
    }

    pub fn list_locations(&self) -> Result<Vec<Location>, StorageError> {
        let mut locs: Vec<Location> = self.data.locations.values().cloned().collect();
        locs.sort_by(|a, b| {
            b.is_default
                .cmp(&a.is_default)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        Ok(locs)
    }

    pub fn list_location_equipment(
        &self,
        location_id: &str,
    ) -> Result<Vec<LocationEquipment>, StorageError> {
        let mut out: Vec<LocationEquipment> = self
            .data
            .location_equipment
            .values()
            .filter(|e| e.location_id == location_id)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.equipment_id.cmp(&b.equipment_id));
        Ok(out)
    }

    pub fn list_muscle_targets(&self) -> Result<Vec<MuscleTarget>, StorageError> {
        Ok(self.data.muscle_targets.values().cloned().collect())
    }

    pub fn list_workout_sessions(&self) -> Result<Vec<WorkoutSession>, StorageError> {
        let mut out: Vec<WorkoutSession> = self.data.workout_sessions.values().cloned().collect();
        out.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        Ok(out)
    }

    pub fn save_active_checkpoint(
        &mut self,
        session_id: &str,
        screen_tag: &str,
        checkpoint_json: &str,
        updated_at: i64,
    ) -> Result<(), StorageError> {
        self.data.active_checkpoint = Some(ActiveCheckpointRow {
            session_id: session_id.to_string(),
            screen_tag: screen_tag.to_string(),
            checkpoint_json: checkpoint_json.to_string(),
            updated_at,
        });
        self.persist();
        Ok(())
    }

    pub fn load_active_checkpoint(&self) -> Result<Option<(String, String, String, i64)>, StorageError> {
        Ok(self.data.active_checkpoint.as_ref().map(|c| {
            (
                c.session_id.clone(),
                c.screen_tag.clone(),
                c.checkpoint_json.clone(),
                c.updated_at,
            )
        }))
    }

    pub fn clear_active_checkpoint(&mut self) -> Result<(), StorageError> {
        self.data.active_checkpoint = None;
        self.persist();
        Ok(())
    }

    pub fn list_exercise_blocks(
        &self,
        session_id: &str,
    ) -> Result<Vec<ExerciseBlock>, StorageError> {
        let mut out: Vec<ExerciseBlock> = self
            .data
            .exercise_blocks
            .values()
            .filter(|b| b.session_id == session_id)
            .cloned()
            .collect();
        out.sort_by_key(|b| b.block_order);
        Ok(out)
    }

    pub fn list_sets_for_block(&self, block_id: &str) -> Result<Vec<WorkoutSet>, StorageError> {
        let mut out: Vec<WorkoutSet> = self
            .data
            .workout_sets
            .values()
            .filter(|s| s.block_id == block_id)
            .cloned()
            .collect();
        out.sort_by_key(|s| s.set_index);
        Ok(out)
    }

    fn is_abandoned_block(&self, block_id: &str) -> bool {
        self.data
            .exercise_blocks
            .get(block_id)
            .and_then(|b| self.data.workout_sessions.get(&b.session_id))
            .is_some_and(|s| s.status == "abandoned")
    }

    pub fn list_sets_since(&self, since_epoch_sec: i64) -> Result<Vec<WorkoutSet>, StorageError> {
        let mut out: Vec<WorkoutSet> = self
            .data
            .workout_sets
            .values()
            .filter(|s| {
                s.completed_at.is_some_and(|ts| ts >= since_epoch_sec)
                    && !self.is_abandoned_block(&s.block_id)
            })
            .cloned()
            .collect();
        out.sort_by_key(|s| s.completed_at.unwrap_or(0));
        Ok(out)
    }

    pub fn list_all_completed_sets(&self) -> Result<Vec<WorkoutSet>, StorageError> {
        let mut out: Vec<WorkoutSet> = self
            .data
            .workout_sets
            .values()
            .filter(|s| s.completed_at.is_some() && !self.is_abandoned_block(&s.block_id))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.completed_at
                .unwrap_or(0)
                .cmp(&b.completed_at.unwrap_or(0))
                .then_with(|| a.set_index.cmp(&b.set_index))
        });
        Ok(out)
    }

    pub fn get_session_detail(
        &self,
        session_id: &str,
    ) -> Result<Option<(WorkoutSession, Vec<ExerciseBlock>, Vec<WorkoutSet>)>, StorageError> {
        let Some(session) = self.data.workout_sessions.get(session_id).cloned() else {
            return Ok(None);
        };
        let blocks = self.list_exercise_blocks(session_id)?;
        let block_order: HashMap<&str, u16> = blocks
            .iter()
            .map(|b| (b.id.as_str(), b.block_order))
            .collect();
        let mut sets: Vec<WorkoutSet> = self
            .data
            .workout_sets
            .values()
            .filter(|s| block_order.contains_key(s.block_id.as_str()))
            .cloned()
            .collect();
        sets.sort_by(|a, b| {
            let ao = block_order.get(a.block_id.as_str()).copied().unwrap_or(0);
            let bo = block_order.get(b.block_id.as_str()).copied().unwrap_or(0);
            ao.cmp(&bo).then_with(|| a.set_index.cmp(&b.set_index))
        });
        Ok(Some((session, blocks, sets)))
    }

    pub fn list_session_set_counts(&self) -> Result<HashMap<String, usize>, StorageError> {
        let mut out = HashMap::new();
        for set in self.data.workout_sets.values() {
            if matches!(set.set_kind, SetKind::Warmup | SetKind::MyoMini) {
                continue;
            }
            if let Some(block) = self.data.exercise_blocks.get(&set.block_id) {
                *out.entry(block.session_id.clone()).or_insert(0) += 1;
            }
        }
        Ok(out)
    }

    pub fn delete_workout_session(
        &mut self,
        session_id: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        let block_ids: Vec<String> = self
            .data
            .exercise_blocks
            .values()
            .filter(|b| b.session_id == session_id)
            .map(|b| b.id.clone())
            .collect();
        let block_set: HashSet<&str> = block_ids.iter().map(String::as_str).collect();
        let set_ids: Vec<String> = self
            .data
            .workout_sets
            .values()
            .filter(|s| block_set.contains(s.block_id.as_str()))
            .map(|s| s.id.clone())
            .collect();

        for id in &set_ids {
            if self.data.workout_sets.remove(id).is_some() {
                let payload = serde_json::json!({ "id": id }).to_string();
                let op = SyncOp::new(&self.client_id, "workout_set", "delete", payload, now);
                self.push_outbox(&op);
            }
        }
        for id in &block_ids {
            if self.data.exercise_blocks.remove(id).is_some() {
                let payload = serde_json::json!({ "id": id }).to_string();
                let op = SyncOp::new(&self.client_id, "exercise_block", "delete", payload, now);
                self.push_outbox(&op);
            }
        }
        if self.data.workout_sessions.remove(session_id).is_some() {
            let payload = serde_json::json!({ "id": session_id }).to_string();
            let op = SyncOp::new(&self.client_id, "workout_session", "delete", payload, now);
            self.push_outbox(&op);
        }
        self.persist();
        Ok(())
    }

    pub fn clear_workout_history(&mut self) -> Result<(), StorageError> {
        self.data.workout_sets.clear();
        self.data.exercise_blocks.clear();
        self.data.workout_sessions.clear();
        self.persist();
        Ok(())
    }

    pub fn list_exercise_history(
        &self,
        exercise_id: &str,
        limit: usize,
    ) -> Result<Vec<ExerciseHistoryEntry>, StorageError> {
        let mut entries: Vec<ExerciseHistoryEntry> = self
            .data
            .workout_sets
            .values()
            .filter(|s| {
                s.exercise_id == exercise_id
                    && s.completed_at.is_some()
                    && s.set_kind != SetKind::Warmup
                    && !self.is_abandoned_block(&s.block_id)
            })
            .map(|s| {
                let session_id = self
                    .data
                    .exercise_blocks
                    .get(&s.block_id)
                    .map(|b| b.session_id.clone());
                let location_id = session_id
                    .as_deref()
                    .and_then(|sid| self.data.workout_sessions.get(sid))
                    .map(|sess| sess.location_id.clone());
                ExerciseHistoryEntry {
                    set: s.clone(),
                    session_id,
                    location_id,
                }
            })
            .collect();
        entries.sort_by(|a, b| {
            b.set
                .completed_at
                .unwrap_or(0)
                .cmp(&a.set.completed_at.unwrap_or(0))
                .then_with(|| b.set.set_index.cmp(&a.set.set_index))
        });
        entries.truncate(limit);
        Ok(entries)
    }

    pub fn pending_outbox(&self, limit: usize) -> Result<Vec<SyncOp>, StorageError> {
        let mut pending: Vec<&OutboxRow> = self
            .data
            .outbox
            .iter()
            .filter(|row| !row.synced)
            .collect();
        pending.sort_by_key(|row| row.local_seq);
        Ok(pending
            .into_iter()
            .take(limit)
            .map(|row| row.op.clone())
            .collect())
    }

    pub fn mark_outbox_synced(
        &mut self,
        op_ids: &[String],
        latest_seq: i64,
    ) -> Result<(), StorageError> {
        let set: HashSet<&str> = op_ids.iter().map(String::as_str).collect();
        for row in &mut self.data.outbox {
            if set.contains(row.op.op_id.as_str()) {
                row.synced = true;
            }
        }
        self.data
            .sync_state
            .insert("last_seq".into(), latest_seq.to_string());
        self.persist();
        Ok(())
    }

    pub fn last_synced_seq(&self) -> Result<i64, StorageError> {
        Ok(self
            .get_setting("last_seq")?
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0))
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StorageError> {
        Ok(self.data.sync_state.get(key).cloned())
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<(), StorageError> {
        self.data
            .sync_state
            .insert(key.to_string(), value.to_string());
        self.persist();
        Ok(())
    }

    pub fn set_exercise_preference(
        &mut self,
        exercise_id: &str,
        pref: Option<ExercisePreference>,
        _now: i64,
    ) -> Result<(), StorageError> {
        match pref {
            Some(p) => {
                self.data
                    .exercise_preferences
                    .insert(exercise_id.to_string(), p);
            }
            None => {
                self.data.exercise_preferences.remove(exercise_id);
            }
        }
        self.persist();
        Ok(())
    }

    pub fn list_exercise_preferences(
        &self,
    ) -> Result<HashMap<String, ExercisePreference>, StorageError> {
        Ok(self.data.exercise_preferences.clone())
    }
}

fn project_remote_op(data: &mut StoreSnapshot, op: &SyncOp) -> Result<bool, StorageError> {
    let p: serde_json::Value = serde_json::from_str(&op.payload_json)?;
    let req_str = |k: &str| -> Result<String, StorageError> {
        p.get(k)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| StorageError::InvalidPayload {
                entity_type: op.entity_type.clone(),
                reason: format!("missing string field `{k}`"),
            })
    };

    match op.entity_type.as_str() {
        "location" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                data.locations.remove(&id);
                data.location_equipment.retain(|_, eq| eq.location_id != id);
                return Ok(true);
            }
            let loc = Location {
                id: id.clone(),
                name: req_str("name")?,
                kind: p
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("custom")
                    .to_string(),
                is_default: p
                    .get("is_default")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                updated_at: p
                    .get("updated_at")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(op.created_at),
            };
            data.locations.insert(id, loc);
        }
        "location_equipment" => {
            let location_id = req_str("location_id")?;
            let equipment_id = req_str("equipment_id")?;
            if op.action == "delete" {
                data.location_equipment
                    .remove(&eq_key(&location_id, &equipment_id));
                return Ok(true);
            }
            if !data.locations.contains_key(&location_id) {
                return Ok(false);
            }
            let constraint: EquipmentConstraint = match p.get("constraint_json").and_then(|v| v.as_str()) {
                Some(s) => serde_json::from_str(s)?,
                None => serde_json::from_value(
                    p.get("constraint").cloned().unwrap_or_else(|| serde_json::json!({})),
                )?,
            };
            let eq = LocationEquipment {
                location_id: location_id.clone(),
                equipment_id: equipment_id.clone(),
                available: p.get("available").and_then(|v| v.as_bool()).unwrap_or(true),
                constraint,
                custom_photo_uri: p
                    .get("custom_photo_uri")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                notes: p.get("notes").and_then(|v| v.as_str()).map(str::to_string),
                updated_at: p
                    .get("updated_at")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(op.created_at),
            };
            data.location_equipment
                .insert(eq_key(&location_id, &equipment_id), eq);
        }
        "muscle_target" => {
            let muscle_id = p
                .get("muscle_id")
                .or_else(|| p.get("muscle"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| StorageError::InvalidPayload {
                    entity_type: op.entity_type.clone(),
                    reason: "missing `muscle_id`".into(),
                })?;
            if op.action == "delete" {
                data.muscle_targets.remove(muscle_id);
                return Ok(true);
            }
            let muscle: MuscleGroup = serde_json::from_str(&format!("\"{muscle_id}\""))?;
            let target = MuscleTarget {
                muscle,
                weekly_min_sets: p
                    .get("weekly_min_sets")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(6.0) as f32,
                weekly_target_sets: p
                    .get("weekly_target_sets")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(12.0) as f32,
                priority_weight: p
                    .get("priority_weight")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32,
                recovery_hours: p
                    .get("recovery_hours")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(48.0) as f32,
                updated_at: p
                    .get("updated_at")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(op.created_at),
            };
            data.muscle_targets.insert(muscle_id.to_string(), target);
        }
        "workout_session" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                data.workout_sessions.remove(&id);
                return Ok(true);
            }
            let rec_str = p
                .get("recommended_split")
                .and_then(|v| v.as_str())
                .unwrap_or("full_body");
            let chosen_str = p
                .get("chosen_split")
                .and_then(|v| v.as_str())
                .unwrap_or(rec_str);
            let session = WorkoutSession {
                id: id.clone(),
                location_id: req_str("location_id")?,
                name: p.get("name").and_then(|v| v.as_str()).map(str::to_string),
                started_at: p
                    .get("started_at")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(op.created_at),
                ended_at: p.get("ended_at").and_then(|v| v.as_i64()),
                target_duration_min: p
                    .get("target_duration_min")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(45) as u16,
                recommended_split: serde_json::from_str(&format!("\"{rec_str}\""))
                    .unwrap_or(SplitKind::FullBody),
                chosen_split: serde_json::from_str(&format!("\"{chosen_str}\""))
                    .unwrap_or(SplitKind::FullBody),
                include_warmup: p
                    .get("include_warmup")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                include_plyo: p
                    .get("include_plyo")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                include_cardio: p
                    .get("include_cardio")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                include_stretch: p
                    .get("include_stretch")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                status: p
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("active")
                    .to_string(),
            };
            data.workout_sessions.insert(id, session);
        }
        "exercise_block" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                data.exercise_blocks.remove(&id);
                return Ok(true);
            }
            let mode_str = p
                .get("execution_mode")
                .and_then(|v| v.as_str())
                .unwrap_or("sequential");
            let execution_mode = serde_json::from_str::<ExecutionMode>(&format!("\"{mode_str}\""))
                .unwrap_or(ExecutionMode::Sequential);
            let cap_adaptation = match p.get("cap_adaptation_json").and_then(|v| v.as_str()) {
                Some(s) => Some(serde_json::from_str::<CapAdaptation>(s)?),
                None => match p.get("cap_adaptation") {
                    Some(v) if !v.is_null() => Some(serde_json::from_value::<CapAdaptation>(v.clone())?),
                    _ => None,
                },
            };
            let block = ExerciseBlock {
                id: id.clone(),
                session_id: req_str("session_id")?,
                block_order: p.get("block_order").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                execution_mode,
                group_label: p
                    .get("group_label")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                group_slot: p.get("group_slot").and_then(|v| v.as_u64()).map(|n| n as u8),
                transition_sec: p
                    .get("transition_sec")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u16),
                planned_exercise_id: req_str("planned_exercise_id")?,
                cap_adaptation,
                tempo_cue: p
                    .get("tempo_cue")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                burst_target_count: p
                    .get("burst_target_count")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u8),
                block_time_cap_sec: p
                    .get("block_time_cap_sec")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32),
                rest_between_sets_sec: p
                    .get("rest_between_sets_sec")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(90) as u16,
                intra_set_rest_sec: p
                    .get("intra_set_rest_sec")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u16),
            };
            data.exercise_blocks.insert(id, block);
        }
        "workout_set" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                data.workout_sets.remove(&id);
                return Ok(true);
            }
            let kind_str = p
                .get("set_kind")
                .and_then(|v| v.as_str())
                .unwrap_or("working");
            let set_kind = serde_json::from_str::<SetKind>(&format!("\"{kind_str}\""))
                .unwrap_or(SetKind::Working);
            let set = WorkoutSet {
                id: id.clone(),
                block_id: req_str("block_id")?,
                exercise_id: req_str("exercise_id")?,
                set_index: p.get("set_index").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                set_kind,
                target_weight_lb: p.get("target_weight_lb").and_then(|v| v.as_f64()).map(|n| n as f32),
                target_reps_min: p.get("target_reps_min").and_then(|v| v.as_u64()).map(|n| n as u16),
                target_reps_max: p.get("target_reps_max").and_then(|v| v.as_u64()).map(|n| n as u16),
                target_rir: p.get("target_rir").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_weight_lb: p.get("actual_weight_lb").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_reps: p.get("actual_reps").and_then(|v| v.as_u64()).map(|n| n as u16),
                actual_rir: p.get("actual_rir").and_then(|v| v.as_f64()).map(|n| n as f32),
                target_distance_m: p.get("target_distance_m").and_then(|v| v.as_f64()).map(|n| n as f32),
                target_duration_sec: p.get("target_duration_sec").and_then(|v| v.as_f64()).map(|n| n as f32),
                target_pace_sec_per_km: p.get("target_pace_sec_per_km").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_distance_m: p.get("actual_distance_m").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_duration_sec: p.get("actual_duration_sec").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_pace_sec_per_km: p.get("actual_pace_sec_per_km").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_watts: p.get("actual_watts").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_calories: p.get("actual_calories").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_rpe: p.get("actual_rpe").and_then(|v| v.as_f64()).map(|n| n as f32),
                actual_rest_sec: p.get("actual_rest_sec").and_then(|v| v.as_u64()).map(|n| n as u32),
                completed_at: p.get("completed_at").and_then(|v| v.as_i64()),
            };
            data.workout_sets.insert(id, set);
        }
        "custom_workout" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                data.custom_workouts.remove(&id);
                return Ok(true);
            }
            let payload_json = match p.get("payload_json").and_then(|v| v.as_str()) {
                Some(s) => s.to_string(),
                None => op.payload_json.clone(),
            };
            let mut cw: CustomWorkout = serde_json::from_str(&payload_json)?;
            let updated_at = p
                .get("updated_at")
                .and_then(|v| v.as_i64())
                .unwrap_or(cw.updated_at.max(op.created_at));
            cw.updated_at = updated_at;
            match data.custom_workouts.get_mut(&id) {
                Some(existing) if updated_at >= existing.workout.updated_at => {
                    existing.workout = cw;
                }
                Some(_) => {}
                None => {
                    data.custom_workouts.insert(
                        id,
                        CustomWorkoutRow {
                            workout: cw,
                            last_used_at: None,
                        },
                    );
                }
            }
        }
        "custom_exercise" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                data.custom_exercises.remove(&id);
                return Ok(true);
            }
            let spec_json = match p.get("spec_json").and_then(|v| v.as_str()) {
                Some(s) => s.to_string(),
                None => match p.get("spec") {
                    Some(v) => serde_json::to_string(v)?,
                    None => op.payload_json.clone(),
                },
            };
            let spec: ExerciseSpec = serde_json::from_str(&spec_json)?;
            let updated_at = p
                .get("updated_at")
                .and_then(|v| v.as_i64())
                .unwrap_or(op.created_at);
            match data.custom_exercises.get_mut(&id) {
                Some(existing) if updated_at >= existing.updated_at => {
                    existing.spec = spec;
                    existing.updated_at = updated_at;
                }
                Some(_) => {}
                None => {
                    data.custom_exercises
                        .insert(id, CustomExerciseRow { spec, updated_at });
                }
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn push_outbox_snapshot(data: &mut StoreSnapshot, op: &SyncOp) {
    data.next_local_seq += 1;
    data.outbox.push(OutboxRow {
        local_seq: data.next_local_seq,
        op: op.clone(),
        synced: false,
    });
}

fn apply_ops_snapshot(
    draft: &mut StoreSnapshot,
    ops: &[SyncOp],
    latest_seq: i64,
) -> Result<ApplyRemoteResult, StorageError> {
    let mut applied_count = 0usize;
    let mut deduped_count = 0usize;
    let mut unapplied_count = 0usize;

    for op in ops {
        for row in &mut draft.outbox {
            if row.op.op_id == op.op_id {
                row.synced = true;
            }
        }
    }

    let mut pending_upserts = HashSet::new();
    let mut pending_deletes = HashSet::new();
    for row in &draft.outbox {
        if !row.synced {
            let set = if row.op.action == "delete" {
                &mut pending_deletes
            } else {
                &mut pending_upserts
            };
            set.extend(row_key(&row.op.entity_type, &row.op.payload_json)?);
        }
    }

    for op in ops {
        if draft.applied_ops.contains_key(&op.op_id) {
            deduped_count += 1;
            continue;
        }

        let superseded = match row_key(&op.entity_type, &op.payload_json)? {
            None => false,
            Some(key) => {
                let only_delete = match op.entity_type.as_str() {
                    "custom_workout" | "custom_exercise" => true,
                    "location" => op.action == "delete",
                    _ => false,
                };
                if only_delete {
                    pending_deletes.contains(&key)
                } else {
                    pending_upserts.contains(&key) || pending_deletes.contains(&key)
                }
            }
        };

        if !superseded {
            match project_remote_op(draft, op) {
                Ok(true) => applied_count += 1,
                Ok(false) => {}
                Err(e) if e.is_bad_op() => {
                    draft.unapplied_ops.retain(|r| r.op.op_id != op.op_id);
                    draft.unapplied_ops.push(UnappliedOpRow {
                        op: SyncOp {
                            client_id: String::new(),
                            ..op.clone()
                        },
                        error: e.to_string(),
                    });
                    unapplied_count += 1;
                }
                Err(e) => return Err(e),
            }
        }

        draft.applied_ops.entry(op.op_id.clone()).or_insert(op.created_at);
    }

    let current_seq = draft
        .sync_state
        .get("last_seq")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let next_seq = current_seq.max(latest_seq);
    draft
        .sync_state
        .insert("last_seq".into(), next_seq.to_string());

    Ok(ApplyRemoteResult {
        applied_count,
        deduped_count,
        unapplied_count,
        latest_seq: next_seq,
    })
}

fn newer_local_row_exists_snapshot(data: &StoreSnapshot, op: &SyncOp) -> bool {
    if op.action == "delete" {
        return false;
    }
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(&op.payload_json) else {
        return false;
    };
    let Some(id) = payload.get("id").and_then(|v| v.as_str()) else {
        return false;
    };
    let local = match op.entity_type.as_str() {
        "custom_workout" => data.custom_workouts.get(id).map(|r| r.workout.updated_at),
        "custom_exercise" => data.custom_exercises.get(id).map(|r| r.updated_at),
        _ => return false,
    };
    let remote = payload
        .get("updated_at")
        .and_then(|v| v.as_i64())
        .unwrap_or(op.created_at);
    local.is_some_and(|l| l > remote)
}

fn queue_rows_missing_from_server_snapshot(
    draft: &mut StoreSnapshot,
    client_id: &str,
) -> Result<(), StorageError> {
    let mut ops = Vec::new();
    let mut locs: Vec<Location> = draft.locations.values().cloned().collect();
    locs.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    for loc in &locs {
        ops.push(location_op(client_id, loc)?);
        let mut eqs: Vec<LocationEquipment> = draft
            .location_equipment
            .values()
            .filter(|e| e.location_id == loc.id)
            .cloned()
            .collect();
        eqs.sort_by(|a, b| a.equipment_id.cmp(&b.equipment_id));
        for eq in &eqs {
            ops.push(location_equipment_op(client_id, eq)?);
        }
    }
    for target in draft.muscle_targets.values() {
        ops.push(muscle_target_op(client_id, target)?);
    }
    for session in draft.workout_sessions.values() {
        ops.push(workout_session_op(client_id, session, session.started_at)?);
    }
    for block in draft.exercise_blocks.values() {
        ops.push(exercise_block_op(client_id, block, 0)?);
    }
    for set in draft.workout_sets.values() {
        ops.push(workout_set_op(
            client_id,
            set,
            set.completed_at.unwrap_or_default(),
        )?);
    }
    for row in draft.custom_exercises.values() {
        let spec_json = serde_json::to_string(&row.spec)?;
        ops.push(custom_exercise_op(
            client_id,
            &row.spec.id,
            &spec_json,
            row.updated_at,
        )?);
    }
    for row in draft.custom_workouts.values() {
        let payload_json = serde_json::to_string(&row.workout)?;
        ops.push(SyncOp::new(
            client_id,
            "custom_workout",
            "upsert",
            payload_json,
            row.workout.updated_at,
        ));
    }

    let mut pending_keys = HashSet::new();
    for row in &draft.outbox {
        if !row.synced {
            pending_keys.extend(row_key(&row.op.entity_type, &row.op.payload_json)?);
        }
    }
    let mut queued = HashSet::new();
    for op in ops {
        let Some(key) = row_key(&op.entity_type, &op.payload_json)? else {
            continue;
        };
        if draft.sync_join_seen.contains(&key) || pending_keys.contains(&key) {
            continue;
        }
        draft.join_queued_ops.insert(op.op_id.clone());
        push_outbox_snapshot(draft, &op);
        queued.insert(key);
    }

    // Re-queue pending equipment ops after any newly queued parent location op.
    let eq_to_requeue: Vec<SyncOp> = draft
        .outbox
        .iter()
        .filter(|r| !r.synced && r.op.entity_type == "location_equipment")
        .filter_map(|r| {
            let key = row_key(&r.op.entity_type, &r.op.payload_json).ok()??;
            let loc_id = key.1.split(KEY_SEPARATOR).next().unwrap_or_default();
            if queued.contains(&("location".to_string(), loc_id.to_string()))
                && !queued.contains(&("location_equipment".to_string(), key.1))
            {
                Some(r.op.clone())
            } else {
                None
            }
        })
        .collect();
    for op in eq_to_requeue {
        draft.outbox.retain(|r| r.op.op_id != op.op_id);
        push_outbox_snapshot(draft, &op);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyset_domain::{ExecutionMode, MuscleContribution, MuscleGroup};

    #[test]
    fn web_store_round_trips_snapshot_outbox_and_remote_sync() {
        let mut a = LocalStore::open_in_memory("web-a").unwrap();
        let mut b = LocalStore::open_in_memory("web-b").unwrap();

        let loc = Location {
            id: "loc-home".into(),
            name: "Home Gym".into(),
            kind: "home".into(),
            is_default: true,
            updated_at: 1000,
        };
        let op1 = a.upsert_location(&loc).unwrap();
        let eq = LocationEquipment {
            location_id: "loc-home".into(),
            equipment_id: "dumbbell_pair".into(),
            available: true,
            constraint: EquipmentConstraint::FreeWeight {
                min_lb: 5.0,
                max_lb: 55.0,
                increment_lb: 5.0,
                per_hand: true,
                discrete_lb: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 1001,
        };
        let op2 = a.upsert_location_equipment(&eq).unwrap();
        a.save_active_checkpoint("sess-1", "workout", r#"{"ok":true}"#, 1005)
            .unwrap();

        // Simulate browser reload via snapshot JSON round-trip
        let snap = a.export_snapshot_json().unwrap();
        let reloaded = LocalStore::from_snapshot_json(&snap, "web-a").unwrap();
        assert_eq!(reloaded.list_locations().unwrap().len(), 1);
        assert_eq!(reloaded.list_location_equipment("loc-home").unwrap().len(), 1);
        assert_eq!(reloaded.pending_outbox(10).unwrap().len(), 2);
        assert!(reloaded.load_active_checkpoint().unwrap().is_some());

        // Sync ops to second device idempotently
        let res1 = b.apply_remote_ops(&[op1.clone(), op2.clone()], 2).unwrap();
        assert_eq!(res1.applied_count, 2);
        assert_eq!(res1.latest_seq, 2);
        let res2 = b.apply_remote_ops(&[op1, op2], 2).unwrap();
        assert_eq!(res2.applied_count, 0);
        assert_eq!(res2.deduped_count, 2);

        // Session delete queues child deletes first, suppresses stale remote upserts
        let sess = WorkoutSession {
            id: "s-1".into(),
            location_id: "loc-home".into(),
            name: None,
            started_at: 2000,
            ended_at: Some(2600),
            target_duration_min: 45,
            recommended_split: SplitKind::Push,
            chosen_split: SplitKind::Push,
            include_warmup: true,
            include_plyo: false,
            include_cardio: false,
            include_stretch: false,
            status: "completed".into(),
        };
        let blk = ExerciseBlock {
            id: "b-1".into(),
            session_id: "s-1".into(),
            block_order: 0,
            execution_mode: ExecutionMode::Sequential,
            group_label: None,
            group_slot: None,
            transition_sec: None,
            planned_exercise_id: "db-bench-press".into(),
            cap_adaptation: None,
            tempo_cue: None,
            burst_target_count: None,
            block_time_cap_sec: None,
            rest_between_sets_sec: 90,
            intra_set_rest_sec: None,
        };
        let set = WorkoutSet {
            id: "set-1".into(),
            block_id: "b-1".into(),
            exercise_id: "db-bench-press".into(),
            set_index: 0,
            set_kind: SetKind::Working,
            target_weight_lb: Some(110.0),
            target_reps_min: Some(8),
            target_reps_max: Some(12),
            target_rir: Some(2.0),
            actual_weight_lb: Some(110.0),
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
            completed_at: Some(2500),
        };
        let s_op = b.upsert_workout_session(&sess, 2600).unwrap();
        b.upsert_exercise_block(&blk, 2600).unwrap();
        b.upsert_workout_set(&set, 2600).unwrap();
        assert_eq!(b.list_session_set_counts().unwrap().get("s-1"), Some(&1));
        assert_eq!(b.list_exercise_history("db-bench-press", 10).unwrap().len(), 1);

        b.delete_workout_session("s-1", 3000).unwrap();
        assert!(b.get_session_detail("s-1").unwrap().is_none());
        // Stale remote session upsert with new op_id is suppressed while delete is pending
        let stale = SyncOp::new("other", "workout_session", "upsert", s_op.payload_json, 2700);
        let suppressed = b.apply_remote_ops(&[stale], 3).unwrap();
        assert_eq!(suppressed.applied_count, 0);
        assert!(b.get_session_detail("s-1").unwrap().is_none());

        // Custom exercise upsert + list
        let custom = ExerciseSpec {
            id: "custom-press".into(),
            name: "Custom Press".into(),
            category: anyset_domain::ExerciseCategory::Strength,
            pattern: anyset_domain::MovementPattern::HorizontalPush,
            auto_pick_tier: anyset_domain::AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: anyset_domain::LoadDisplayMode::TotalLoad,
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
            default_rest_sec: 90,
            fatigue_cost: 1.0,
            warmup_eligible: true,
            instructions: vec![],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };
        b.upsert_custom_exercise(&custom, 3100).unwrap();
        assert_eq!(b.list_custom_exercises().unwrap().len(), 1);
    }
}
