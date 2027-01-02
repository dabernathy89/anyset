//! Local-first SQLite persistence, atomic outbox queue, and idempotent remote op projection
//! matching Cloudflare `UserLiftingDO` schema and payload contracts.

#[cfg(not(target_arch = "wasm32"))]
use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use anyset_domain::{
    ExerciseBlock, Location, LocationEquipment, MuscleTarget, SyncOp, WorkoutSession, WorkoutSet,
};
#[cfg(not(target_arch = "wasm32"))]
use anyset_domain::{
    CapAdaptation, CustomWorkout, EquipmentConstraint, ExercisePreference, ExerciseSpec,
    ExecutionMode, MuscleGroup, SetKind, SplitKind,
};
#[cfg(not(target_arch = "wasm32"))]
use rusqlite::{Connection, OptionalExtension, params};
use thiserror::Error;

/// Most ops the server returns per `/sync` response. A full page means there may be more to pull.
pub const SYNC_PAGE_SIZE: usize = 500;

#[cfg(any(target_arch = "wasm32", test))]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod web_store;

#[cfg(target_arch = "wasm32")]
pub use web_store::LocalStore;

#[derive(Debug, Error)]
pub enum StorageError {
    #[cfg(not(target_arch = "wasm32"))]
    #[error("sqlite error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid op payload for {entity_type}: {reason}")]
    InvalidPayload { entity_type: String, reason: String },
    #[error("the server sent a full page of changes without moving the sync position forward")]
    SyncStalled,
}

impl StorageError {
    /// True when the op itself is bad, so retrying can't help. Disk and lock errors are not.
    fn is_bad_op(&self) -> bool {
        match self {
            Self::Json(_) | Self::InvalidPayload { .. } => true,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Sql(e) => e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation),
            Self::SyncStalled => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyRemoteResult {
    pub applied_count: usize,
    pub deduped_count: usize,
    /// Ops that could not be applied. They are kept in `unapplied_ops` so they don't block the rest.
    pub unapplied_count: usize,
    pub latest_seq: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExerciseHistoryEntry {
    pub set: WorkoutSet,
    pub session_id: Option<String>,
    pub location_id: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub struct LocalStore {
    conn: Connection,
    client_id: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl LocalStore {
    pub fn open(path: &Path, client_id: impl Into<String>) -> Result<Self, StorageError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Self {
            conn,
            client_id: client_id.into(),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory(client_id: impl Into<String>) -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Self {
            conn,
            client_id: client_id.into(),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    fn init_schema(&self) -> Result<(), StorageError> {
        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS locations (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                is_default INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS location_equipment (
                location_id TEXT NOT NULL REFERENCES locations(id) ON DELETE CASCADE,
                equipment_id TEXT NOT NULL,
                available INTEGER NOT NULL DEFAULT 1,
                load_model TEXT NOT NULL,
                constraint_json TEXT NOT NULL,
                custom_photo_uri TEXT,
                notes TEXT,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (location_id, equipment_id)
            );

            CREATE TABLE IF NOT EXISTS muscle_targets (
                muscle_id TEXT PRIMARY KEY,
                weekly_min_sets REAL NOT NULL,
                weekly_target_sets REAL NOT NULL,
                priority_weight REAL NOT NULL DEFAULT 1.0,
                recovery_hours REAL NOT NULL DEFAULT 48.0,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS workout_sessions (
                id TEXT PRIMARY KEY,
                location_id TEXT NOT NULL,
                name TEXT,
                started_at INTEGER NOT NULL,
                ended_at INTEGER,
                target_duration_min INTEGER NOT NULL,
                recommended_split TEXT NOT NULL,
                chosen_split TEXT NOT NULL,
                include_warmup INTEGER NOT NULL DEFAULT 1,
                include_plyo INTEGER NOT NULL DEFAULT 0,
                include_cardio INTEGER NOT NULL DEFAULT 0,
                include_stretch INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS exercise_blocks (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                block_order INTEGER NOT NULL,
                execution_mode TEXT NOT NULL,
                group_label TEXT,
                group_slot INTEGER,
                transition_sec INTEGER,
                planned_exercise_id TEXT NOT NULL,
                cap_adaptation_json TEXT,
                tempo_cue TEXT,
                burst_target_count INTEGER,
                block_time_cap_sec INTEGER,
                rest_between_sets_sec INTEGER NOT NULL,
                intra_set_rest_sec INTEGER
            );

            CREATE TABLE IF NOT EXISTS workout_sets (
                id TEXT PRIMARY KEY,
                block_id TEXT NOT NULL,
                exercise_id TEXT NOT NULL,
                set_index INTEGER NOT NULL,
                set_kind TEXT NOT NULL,
                target_weight_lb REAL,
                target_reps_min INTEGER,
                target_reps_max INTEGER,
                target_rir REAL,
                actual_weight_lb REAL,
                actual_reps INTEGER,
                actual_rir REAL,
                target_distance_m REAL,
                target_duration_sec REAL,
                target_pace_sec_per_km REAL,
                actual_distance_m REAL,
                actual_duration_sec REAL,
                actual_pace_sec_per_km REAL,
                actual_watts REAL,
                actual_calories REAL,
                actual_rpe REAL,
                actual_rest_sec INTEGER,
                completed_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS local_outbox (
                local_seq INTEGER PRIMARY KEY AUTOINCREMENT,
                op_id TEXT UNIQUE NOT NULL,
                client_id TEXT NOT NULL,
                entity_type TEXT NOT NULL,
                action TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                synced INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS applied_ops (
                op_id TEXT PRIMARY KEY,
                applied_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS unapplied_ops (
                op_id TEXT PRIMARY KEY,
                entity_type TEXT NOT NULL,
                action TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                error TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sync_join_seen (
                entity_type TEXT NOT NULL,
                row_key TEXT NOT NULL,
                PRIMARY KEY (entity_type, row_key)
            );

            -- Ops the end of a join queued, as opposed to changes the user made.
            CREATE TABLE IF NOT EXISTS join_queued_ops (
                op_id TEXT PRIMARY KEY
            );

            CREATE TABLE IF NOT EXISTS sync_state (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS custom_exercises (
                id TEXT PRIMARY KEY,
                spec_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS custom_workouts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                last_used_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS active_workout_checkpoint (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                session_id TEXT NOT NULL,
                screen_tag TEXT NOT NULL,
                checkpoint_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS exercise_preferences (
                exercise_id TEXT PRIMARY KEY,
                preference TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_blocks_session ON exercise_blocks(session_id);
            CREATE INDEX IF NOT EXISTS idx_sets_block ON workout_sets(block_id);
            CREATE INDEX IF NOT EXISTS idx_sets_exercise ON workout_sets(exercise_id);
            CREATE INDEX IF NOT EXISTS idx_sets_completed ON workout_sets(completed_at);
            CREATE INDEX IF NOT EXISTS idx_custom_workouts_updated ON custom_workouts(updated_at DESC);
            "#,
        )?;
        self.ensure_column_exists("workout_sessions", "name", "TEXT")?;
        Ok(())
    }

    fn ensure_column_exists(
        &self,
        table: &str,
        column: &str,
        col_type: &str,
    ) -> Result<(), StorageError> {
        let mut stmt = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let exists = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .any(|res| res.is_ok_and(|name| name == column));
        if !exists {
            self.conn.execute(
                &format!("ALTER TABLE {table} ADD COLUMN {column} {col_type}"),
                [],
            )?;
        }
        Ok(())
    }

    pub fn upsert_custom_exercise(
        &mut self,
        spec: &ExerciseSpec,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let spec_json = serde_json::to_string(spec)?;
        let op = custom_exercise_op(&self.client_id, &spec.id, &spec_json, now)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO custom_exercises (id, spec_json, updated_at) VALUES (?1, ?2, ?3)",
            params![spec.id, spec_json, now],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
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
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM custom_exercises WHERE id = ?1", params![id])?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn list_custom_exercises(&self) -> Result<Vec<ExerciseSpec>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT spec_json FROM custom_exercises ORDER BY updated_at ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            let raw = r?;
            let spec: ExerciseSpec = serde_json::from_str(&raw)?;
            out.push(spec);
        }
        Ok(out)
    }

    /// Saves a custom workout template locally and enqueues an idempotent sync op.
    /// Preserves any existing local `last_used_at` timestamp (which is intentionally local-only).
    pub fn upsert_custom_workout(
        &mut self,
        workout: &CustomWorkout,
    ) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(workout)?;
        let op = SyncOp::new(
            &self.client_id,
            "custom_workout",
            "upsert",
            payload_json.clone(),
            workout.updated_at,
        );
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO custom_workouts (id, name, payload_json, updated_at, last_used_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at,
               last_used_at = COALESCE(excluded.last_used_at, custom_workouts.last_used_at)",
            params![
                workout.id,
                workout.name,
                payload_json,
                workout.updated_at,
                workout.last_used_at,
            ],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    /// Updates ONLY the local `last_used_at` column without queuing a sync op, so running a
    /// template on one device never overwrites a template edit made on another device.
    pub fn touch_custom_workout_last_used_local(
        &mut self,
        id: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE custom_workouts SET last_used_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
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
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM custom_workouts WHERE id = ?1", params![id])?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn list_custom_workouts(&self) -> Result<Vec<CustomWorkout>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT payload_json, last_used_at
             FROM custom_workouts
             ORDER BY COALESCE(last_used_at, updated_at) DESC, updated_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (raw, last_used_at) = r?;
            let mut cw: CustomWorkout = serde_json::from_str(&raw)?;
            cw.last_used_at = last_used_at;
            out.push(cw);
        }
        Ok(out)
    }

    pub fn get_custom_workout(&self, id: &str) -> Result<Option<CustomWorkout>, StorageError> {
        let row = self
            .conn
            .query_row(
                "SELECT payload_json, last_used_at FROM custom_workouts WHERE id = ?1",
                params![id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .optional()?;
        match row {
            Some((raw, last_used_at)) => {
                let mut cw: CustomWorkout = serde_json::from_str(&raw)?;
                cw.last_used_at = last_used_at;
                Ok(Some(cw))
            }
            None => Ok(None),
        }
    }

    pub fn upsert_location(&mut self, loc: &Location) -> Result<SyncOp, StorageError> {
        let op = location_op(&self.client_id, loc)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            UPSERT_LOCATION_SQL,
            params![
                loc.id,
                loc.name,
                loc.kind,
                if loc.is_default { 1 } else { 0 },
                loc.updated_at
            ],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn delete_location(&mut self, location_id: &str, now: i64) -> Result<SyncOp, StorageError> {
        let payload_json = serde_json::to_string(&serde_json::json!({ "id": location_id }))?;
        let op = SyncOp::new(&self.client_id, "location", "delete", payload_json, now);
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM locations WHERE id = ?1", params![location_id])?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn rename_location(
        &mut self,
        location_id: &str,
        new_name: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE locations SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![new_name, now, location_id],
        )?;
        queue_location(&tx, &self.client_id, location_id)?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_default_location(
        &mut self,
        location_id: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        let previous: Vec<String> = tx
            .prepare("SELECT id FROM locations WHERE is_default != 0 AND id != ?1")?
            .query_map(params![location_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in &previous {
            tx.execute("UPDATE locations SET is_default = 0 WHERE id = ?1", params![id])?;
            queue_location(&tx, &self.client_id, id)?;
        }
        tx.execute(
            "UPDATE locations SET is_default = 1, updated_at = ?1 WHERE id = ?2",
            params![now, location_id],
        )?;
        queue_location(&tx, &self.client_id, location_id)?;
        tx.commit()?;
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
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM location_equipment WHERE location_id = ?1 AND equipment_id = ?2",
            params![location_id, equipment_id],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn upsert_location_equipment(
        &mut self,
        eq: &LocationEquipment,
    ) -> Result<SyncOp, StorageError> {
        let constraint_json = serde_json::to_string(&eq.constraint)?;
        let load_model = eq.constraint.load_model_tag();
        let op = location_equipment_op(&self.client_id, eq)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO location_equipment
             (location_id, equipment_id, available, load_model, constraint_json, custom_photo_uri, notes, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                eq.location_id,
                eq.equipment_id,
                if eq.available { 1 } else { 0 },
                load_model,
                constraint_json,
                eq.custom_photo_uri,
                eq.notes,
                eq.updated_at,
            ],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn upsert_muscle_target(&mut self, target: &MuscleTarget) -> Result<SyncOp, StorageError> {
        let muscle_id = enum_to_snake(&target.muscle)?;
        let op = muscle_target_op(&self.client_id, target)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO muscle_targets
             (muscle_id, weekly_min_sets, weekly_target_sets, priority_weight, recovery_hours, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                muscle_id,
                target.weekly_min_sets,
                target.weekly_target_sets,
                target.priority_weight,
                target.recovery_hours,
                target.updated_at,
            ],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn reset_muscle_targets_to_defaults(
        &mut self,
        now: i64,
    ) -> Result<Vec<MuscleTarget>, StorageError> {
        let tx = self.conn.transaction()?;
        let mut defaults = Vec::with_capacity(MuscleGroup::ALL.len());
        for muscle in MuscleGroup::ALL {
            let target = MuscleTarget::standard(muscle, now);
            let muscle_id = enum_to_snake(&target.muscle)?;
            let op = muscle_target_op(&self.client_id, &target)?;
            tx.execute(
                "INSERT OR REPLACE INTO muscle_targets
                 (muscle_id, weekly_min_sets, weekly_target_sets, priority_weight, recovery_hours, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    muscle_id,
                    target.weekly_min_sets,
                    target.weekly_target_sets,
                    target.priority_weight,
                    target.recovery_hours,
                    target.updated_at,
                ],
            )?;
            insert_outbox(&tx, &op)?;
            defaults.push(target);
        }
        tx.commit()?;
        Ok(defaults)
    }

    pub fn upsert_workout_session(
        &mut self,
        session: &WorkoutSession,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let rec_split = enum_to_snake(&session.recommended_split)?;
        let chosen_split = enum_to_snake(&session.chosen_split)?;
        let op = workout_session_op(&self.client_id, session, now)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO workout_sessions
             (id, location_id, name, started_at, ended_at, target_duration_min, recommended_split, chosen_split, include_warmup, include_plyo, include_cardio, include_stretch, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                session.id,
                session.location_id,
                session.name,
                session.started_at,
                session.ended_at,
                session.target_duration_min,
                rec_split,
                chosen_split,
                if session.include_warmup { 1 } else { 0 },
                if session.include_plyo { 1 } else { 0 },
                if session.include_cardio { 1 } else { 0 },
                if session.include_stretch { 1 } else { 0 },
                session.status,
            ],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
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
        let op = exercise_block_op(&self.client_id, block, now)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO exercise_blocks
             (id, session_id, block_order, execution_mode, group_label, group_slot, transition_sec, planned_exercise_id, cap_adaptation_json, tempo_cue, burst_target_count, block_time_cap_sec, rest_between_sets_sec, intra_set_rest_sec)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                block.id,
                block.session_id,
                block.block_order,
                execution_mode,
                block.group_label,
                block.group_slot,
                block.transition_sec,
                block.planned_exercise_id,
                cap_adaptation_json,
                block.tempo_cue,
                block.burst_target_count,
                block.block_time_cap_sec,
                block.rest_between_sets_sec,
                block.intra_set_rest_sec,
            ],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn upsert_workout_set(
        &mut self,
        set: &WorkoutSet,
        now: i64,
    ) -> Result<SyncOp, StorageError> {
        let set_kind = enum_to_snake(&set.set_kind)?;
        let op = workout_set_op(&self.client_id, set, now)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO workout_sets
             (id, block_id, exercise_id, set_index, set_kind, target_weight_lb, target_reps_min, target_reps_max, target_rir, actual_weight_lb, actual_reps, actual_rir, target_distance_m, target_duration_sec, target_pace_sec_per_km, actual_distance_m, actual_duration_sec, actual_pace_sec_per_km, actual_watts, actual_calories, actual_rpe, actual_rest_sec, completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
            params![
                set.id,
                set.block_id,
                set.exercise_id,
                set.set_index,
                set_kind,
                set.target_weight_lb,
                set.target_reps_min,
                set.target_reps_max,
                set.target_rir,
                set.actual_weight_lb,
                set.actual_reps,
                set.actual_rir,
                set.target_distance_m,
                set.target_duration_sec,
                set.target_pace_sec_per_km,
                set.actual_distance_m,
                set.actual_duration_sec,
                set.actual_pace_sec_per_km,
                set.actual_watts,
                set.actual_calories,
                set.actual_rpe,
                set.actual_rest_sec,
                set.completed_at,
            ],
        )?;
        insert_outbox(&tx, &op)?;
        tx.commit()?;
        Ok(op)
    }

    pub fn delete_workout_set(&mut self, set_id: &str, now: i64) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        delete_row_and_queue(&tx, &self.client_id, DeletableRow::WorkoutSet, set_id, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Returns the subset of `candidate_ids` already persisted in `workout_sets`.
    /// Chunked in batches of 400 to stay comfortably under SQLite bind-parameter limits.
    pub fn existing_set_ids(
        &self,
        candidate_ids: &[String],
    ) -> Result<HashSet<String>, StorageError> {
        let mut found = HashSet::new();
        if candidate_ids.is_empty() {
            return Ok(found);
        }
        for chunk in candidate_ids.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!("SELECT id FROM workout_sets WHERE id IN ({placeholders})");
            let mut stmt = self.conn.prepare(&sql)?;
            let params = rusqlite::params_from_iter(chunk.iter().map(String::as_str));
            let rows = stmt.query_map(params, |r| r.get::<_, String>(0))?;
            for id in rows {
                found.insert(id?);
            }
        }
        Ok(found)
    }

    /// Atomically commits an imported history batch (sessions, blocks, and sets) into local SQLite
    /// using `INSERT OR IGNORE` so re-importing the same batch is 100% idempotent with zero duplicates.
    /// Inserted rows are queued for sync. Returns `(inserted_sets, skipped_duplicate_sets)`.
    pub fn import_history_batch(
        &mut self,
        sessions: &[WorkoutSession],
        blocks: &[ExerciseBlock],
        sets: &[WorkoutSet],
    ) -> Result<(usize, usize), StorageError> {
        let tx = self.conn.transaction()?;
        let imported_at = |session_id: &str| {
            sessions
                .iter()
                .find(|s| s.id == session_id)
                .map_or(0, |s| s.started_at)
        };

        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO workout_sessions
                 (id, location_id, name, started_at, ended_at, target_duration_min, recommended_split, chosen_split, include_warmup, include_plyo, include_cardio, include_stretch, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            )?;
            for session in sessions {
                let rec_split = enum_to_snake(&session.recommended_split)?;
                let chosen_split = enum_to_snake(&session.chosen_split)?;
                let changed = stmt.execute(params![
                    session.id,
                    session.location_id,
                    session.name,
                    session.started_at,
                    session.ended_at,
                    session.target_duration_min,
                    rec_split,
                    chosen_split,
                    if session.include_warmup { 1 } else { 0 },
                    if session.include_plyo { 1 } else { 0 },
                    if session.include_cardio { 1 } else { 0 },
                    if session.include_stretch { 1 } else { 0 },
                    session.status,
                ])?;
                if changed > 0 {
                    let op = workout_session_op(&self.client_id, session, session.started_at)?;
                    insert_outbox(&tx, &op)?;
                }
            }
        }

        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO exercise_blocks
                 (id, session_id, block_order, execution_mode, group_label, group_slot, transition_sec, planned_exercise_id, cap_adaptation_json, tempo_cue, burst_target_count, block_time_cap_sec, rest_between_sets_sec, intra_set_rest_sec)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for block in blocks {
                let execution_mode = enum_to_snake(&block.execution_mode)?;
                let cap_adaptation_json = match &block.cap_adaptation {
                    Some(c) => Some(serde_json::to_string(c)?),
                    None => None,
                };
                let changed = stmt.execute(params![
                    block.id,
                    block.session_id,
                    block.block_order,
                    execution_mode,
                    block.group_label,
                    block.group_slot,
                    block.transition_sec,
                    block.planned_exercise_id,
                    cap_adaptation_json,
                    block.tempo_cue,
                    block.burst_target_count,
                    block.block_time_cap_sec,
                    block.rest_between_sets_sec,
                    block.intra_set_rest_sec,
                ])?;
                if changed > 0 {
                    let op = exercise_block_op(&self.client_id, block, imported_at(&block.session_id))?;
                    insert_outbox(&tx, &op)?;
                }
            }
        }

        let mut inserted_sets = 0usize;
        let mut skipped_duplicates = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO workout_sets
                 (id, block_id, exercise_id, set_index, set_kind, target_weight_lb, target_reps_min, target_reps_max, target_rir, actual_weight_lb, actual_reps, actual_rir, target_distance_m, target_duration_sec, target_pace_sec_per_km, actual_distance_m, actual_duration_sec, actual_pace_sec_per_km, actual_watts, actual_calories, actual_rpe, actual_rest_sec, completed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
            )?;
            for set in sets {
                let set_kind = enum_to_snake(&set.set_kind)?;
                let changed = stmt.execute(params![
                    set.id,
                    set.block_id,
                    set.exercise_id,
                    set.set_index,
                    set_kind,
                    set.target_weight_lb,
                    set.target_reps_min,
                    set.target_reps_max,
                    set.target_rir,
                    set.actual_weight_lb,
                    set.actual_reps,
                    set.actual_rir,
                    set.target_distance_m,
                    set.target_duration_sec,
                    set.target_pace_sec_per_km,
                    set.actual_distance_m,
                    set.actual_duration_sec,
                    set.actual_pace_sec_per_km,
                    set.actual_watts,
                    set.actual_calories,
                    set.actual_rpe,
                    set.actual_rest_sec,
                    set.completed_at,
                ])?;
                if changed > 0 {
                    inserted_sets += 1;
                    let op =
                        workout_set_op(&self.client_id, set, set.completed_at.unwrap_or_default())?;
                    insert_outbox(&tx, &op)?;
                } else {
                    skipped_duplicates += 1;
                }
            }
        }

        tx.commit()?;
        Ok((inserted_sets, skipped_duplicates))
    }

    /// Atomically marks `sent_op_ids` as synced, applies remote `ops` idempotently, and advances
    /// `last_seq` inside a single SQLite transaction.
    ///
    /// An op that can't be applied is set aside in `unapplied_ops`, so it can't block every later
    /// sync. Errors that might clear up, such as a full disk, roll the whole batch back.
    pub fn commit_sync_batch(
        &mut self,
        sent_op_ids: &[String],
        ops: &[SyncOp],
        latest_seq: i64,
    ) -> Result<ApplyRemoteResult, StorageError> {
        let tx = self.conn.transaction()?;
        // Sent ops count as pending while the page is applied: on a device more than a page behind,
        // it holds older ops for the same rows.
        let result = apply_ops(&tx, ops, latest_seq)?;
        for id in sent_op_ids {
            tx.execute(
                "UPDATE local_outbox SET synced = 1 WHERE op_id = ?1",
                params![id],
            )?;
        }
        tx.commit()?;
        Ok(result)
    }

    /// True until this device has pulled everything its sync target already has. While joining,
    /// a device only pulls: pushing first would overwrite the other devices' data with its own
    /// defaults.
    pub fn is_joining(&self) -> Result<bool, StorageError> {
        Ok(match self.get_setting(SYNC_JOINED_KEY)?.as_deref() {
            Some("1") => false,
            Some(_) => true,
            None => self.last_synced_seq()? == 0,
        })
    }

    /// Applies one pulled page while joining. Once caught up, queues every local row the server
    /// has never heard of, and ends the join.
    pub fn commit_join_page(
        &mut self,
        ops: &[SyncOp],
        latest_seq: i64,
    ) -> Result<ApplyRemoteResult, StorageError> {
        // `unchecked_transaction` leaves `self` readable for the row queries below.
        let tx = self.conn.unchecked_transaction()?;
        for op in ops {
            if newer_local_row_exists(&tx, op)? {
                // This device's version wins, so the server still needs it.
                continue;
            }
            if let Ok(Some((entity_type, row_key))) = row_key(&op.entity_type, &op.payload_json) {
                tx.execute(
                    "INSERT OR IGNORE INTO sync_join_seen (entity_type, row_key) VALUES (?1, ?2)",
                    params![entity_type, row_key],
                )?;
            }
        }
        let result = apply_ops(&tx, ops, latest_seq)?;
        let caught_up = ops.len() < SYNC_PAGE_SIZE;
        if caught_up {
            self.queue_rows_missing_from_server(&tx)?;
            tx.execute("DELETE FROM sync_join_seen", [])?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO sync_state (key, value) VALUES (?1, ?2)",
            params![SYNC_JOINED_KEY, if caught_up { "1" } else { "0" }],
        )?;
        tx.commit()?;
        Ok(result)
    }

    fn queue_rows_missing_from_server(
        &self,
        tx: &rusqlite::Transaction<'_>,
    ) -> Result<(), StorageError> {
        let client_id = &self.client_id;
        let mut ops = Vec::new();
        // Locations first: other devices can't apply equipment before its location.
        for loc in self.list_locations()? {
            ops.push(location_op(client_id, &loc)?);
            for eq in self.list_location_equipment(&loc.id)? {
                ops.push(location_equipment_op(client_id, &eq)?);
            }
        }
        for target in self.list_muscle_targets()? {
            ops.push(muscle_target_op(client_id, &target)?);
        }
        for session in self.list_workout_sessions()? {
            ops.push(workout_session_op(client_id, &session, session.started_at)?);
        }
        let block_sessions: Vec<String> = tx
            .prepare("SELECT DISTINCT session_id FROM exercise_blocks")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for session_id in &block_sessions {
            for block in self.list_exercise_blocks(session_id)? {
                ops.push(exercise_block_op(client_id, &block, 0)?);
            }
        }
        let set_blocks: Vec<String> = tx
            .prepare("SELECT DISTINCT block_id FROM workout_sets")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for block_id in &set_blocks {
            for set in self.list_sets_for_block(block_id)? {
                ops.push(workout_set_op(client_id, &set, set.completed_at.unwrap_or_default())?);
            }
        }
        let custom_exercises: Vec<(String, String, i64)> = tx
            .prepare("SELECT id, spec_json, updated_at FROM custom_exercises")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (id, spec_json, updated_at) in &custom_exercises {
            ops.push(custom_exercise_op(client_id, id, spec_json, *updated_at)?);
        }
        let custom_workouts: Vec<(String, i64)> = tx
            .prepare("SELECT payload_json, updated_at FROM custom_workouts")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (payload_json, updated_at) in custom_workouts {
            ops.push(SyncOp::new(client_id, "custom_workout", "upsert", payload_json, updated_at));
        }

        let pending = PendingRows::load(tx)?;
        let seen: HashSet<(String, String)> = tx
            .prepare("SELECT entity_type, row_key FROM sync_join_seen")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut queued = HashSet::new();
        for op in &ops {
            let Some(key) = row_key(&op.entity_type, &op.payload_json)? else {
                continue;
            };
            if !seen.contains(&key) && !pending.contains(&key) {
                insert_outbox(tx, op)?;
                tx.execute("INSERT INTO join_queued_ops (op_id) VALUES (?1)", params![op.op_id])?;
                queued.insert(key);
            }
        }
        // Equipment edits that were already waiting have to follow the locations queued just now.
        for op in self.pending_outbox(i64::MAX as usize)? {
            if op.entity_type != "location_equipment" {
                continue;
            }
            let Some((_, key)) = row_key(&op.entity_type, &op.payload_json)? else {
                continue;
            };
            let location_id = key.split(KEY_SEPARATOR).next().unwrap_or_default();
            if queued.contains(&("location".to_string(), location_id.to_string()))
                && !queued.contains(&("location_equipment".to_string(), key.clone()))
            {
                tx.execute("DELETE FROM local_outbox WHERE op_id = ?1", params![op.op_id])?;
                insert_outbox(tx, &op)?;
            }
        }
        Ok(())
    }

    /// Ties the sync position to one server and user. If this store was last synced with a
    /// different one, starts over with a fresh join, so the new target gets the existing history.
    /// Returns true when that happened.
    pub fn bind_sync_target(&mut self, target: &str) -> Result<bool, StorageError> {
        let previous = self.get_setting(SYNC_TARGET_KEY)?;
        if previous.as_deref() == Some(target) {
            return Ok(false);
        }
        let started = self.last_synced_seq()? > 0 || self.get_setting(SYNC_JOINED_KEY)?.is_some();
        let tx = self.conn.transaction()?;
        if started {
            tx.execute("DELETE FROM applied_ops", [])?;
            tx.execute("DELETE FROM sync_join_seen", [])?;
            tx.execute("DELETE FROM unapplied_ops", [])?;
            // What the last join queued was meant for the old target, and would overwrite the new
            // one's rows. The next join queues whatever is missing there. The user's own unsent
            // changes stay.
            tx.execute(
                "DELETE FROM local_outbox
                 WHERE synced = 0 AND op_id IN (SELECT op_id FROM join_queued_ops)",
                [],
            )?;
            tx.execute("DELETE FROM join_queued_ops", [])?;
            tx.execute(
                "INSERT OR REPLACE INTO sync_state (key, value) VALUES ('last_seq', '0'), (?1, '0')",
                params![SYNC_JOINED_KEY],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO sync_state (key, value) VALUES (?1, ?2)",
            params![SYNC_TARGET_KEY, target],
        )?;
        tx.commit()?;
        Ok(started)
    }

    /// Records the target of a store synced by an older version, which didn't save it.
    pub fn adopt_sync_target(&mut self, target: &str) -> Result<(), StorageError> {
        if self.get_setting(SYNC_TARGET_KEY)?.is_none() {
            self.set_setting(SYNC_TARGET_KEY, target)?;
        }
        Ok(())
    }

    /// Drops unsent ops that match `discard`, leaving the rows they describe in place.
    pub fn discard_unsent_ops(
        &mut self,
        discard: impl Fn(&SyncOp) -> bool,
    ) -> Result<(), StorageError> {
        let ops = self.pending_outbox(i64::MAX as usize)?;
        let tx = self.conn.transaction()?;
        for op in ops.iter().filter(|op| discard(op)) {
            tx.execute("DELETE FROM local_outbox WHERE op_id = ?1", params![op.op_id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Pulled ops that could not be applied, with the reason.
    pub fn list_unapplied_ops(&self) -> Result<Vec<(SyncOp, String)>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT op_id, entity_type, action, payload_json, created_at, error
             FROM unapplied_ops ORDER BY rowid",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                SyncOp {
                    op_id: row.get(0)?,
                    client_id: String::new(),
                    entity_type: row.get(1)?,
                    action: row.get(2)?,
                    payload_json: row.get(3)?,
                    created_at: row.get(4)?,
                },
                row.get(5)?,
            ))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Idempotently projects remote operations pulled from Cloudflare `UserLiftingDO`
    /// into local SQLite without re-enqueuing them into `local_outbox`.
    ///
    /// Ops for a row that has a local change waiting in the outbox are skipped. The server will
    /// order that change after every op pulled here, so applying them would only undo it until the
    /// next sync.
    pub fn apply_remote_ops(
        &mut self,
        ops: &[SyncOp],
        latest_seq: i64,
    ) -> Result<ApplyRemoteResult, StorageError> {
        self.commit_sync_batch(&[], ops, latest_seq)
    }

    pub fn list_locations(&self) -> Result<Vec<Location>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, kind, is_default, updated_at FROM locations ORDER BY is_default DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], map_location_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn list_location_equipment(
        &self,
        location_id: &str,
    ) -> Result<Vec<LocationEquipment>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT location_id, equipment_id, available, constraint_json, custom_photo_uri, notes, updated_at
             FROM location_equipment
             WHERE location_id = ?1
             ORDER BY equipment_id",
        )?;
        let rows = stmt.query_map(params![location_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)? != 0,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })?;

        let mut out = Vec::new();
        for r in rows {
            let (location_id, equipment_id, available, cjson, custom_photo_uri, notes, updated_at) =
                r?;
            let constraint: EquipmentConstraint = serde_json::from_str(&cjson)?;
            out.push(LocationEquipment {
                location_id,
                equipment_id,
                available,
                constraint,
                custom_photo_uri,
                notes,
                updated_at,
            });
        }
        Ok(out)
    }

    pub fn list_muscle_targets(&self) -> Result<Vec<MuscleTarget>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT muscle_id, weekly_min_sets, weekly_target_sets, priority_weight, recovery_hours, updated_at
             FROM muscle_targets
             ORDER BY muscle_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, f32>(1)?,
                row.get::<_, f32>(2)?,
                row.get::<_, f32>(3)?,
                row.get::<_, f32>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (mid, min_s, tgt_s, pw, rh, upd) = r?;
            let muscle: MuscleGroup = serde_json::from_str(&format!("\"{mid}\""))?;
            out.push(MuscleTarget {
                muscle,
                weekly_min_sets: min_s,
                weekly_target_sets: tgt_s,
                priority_weight: pw,
                recovery_hours: rh,
                updated_at: upd,
            });
        }
        Ok(out)
    }

    pub fn list_workout_sessions(&self) -> Result<Vec<WorkoutSession>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, location_id, started_at, ended_at, target_duration_min, recommended_split, chosen_split, include_warmup, include_plyo, include_cardio, include_stretch, status, name
             FROM workout_sessions
             ORDER BY started_at DESC",
        )?;
        let rows = stmt.query_map([], map_workout_session_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn save_active_checkpoint(
        &mut self,
        session_id: &str,
        screen_tag: &str,
        checkpoint_json: &str,
        updated_at: i64,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO active_workout_checkpoint (id, session_id, screen_tag, checkpoint_json, updated_at)
             VALUES (1, ?1, ?2, ?3, ?4)",
            params![session_id, screen_tag, checkpoint_json, updated_at],
        )?;
        Ok(())
    }

    pub fn load_active_checkpoint(&self) -> Result<Option<(String, String, String, i64)>, StorageError> {
        self.conn
            .query_row(
                "SELECT session_id, screen_tag, checkpoint_json, updated_at
                 FROM active_workout_checkpoint
                 WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn clear_active_checkpoint(&mut self) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM active_workout_checkpoint WHERE id = 1", [])?;
        Ok(())
    }

    pub fn list_exercise_blocks(
        &self,
        session_id: &str,
    ) -> Result<Vec<ExerciseBlock>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, block_order, execution_mode, group_label, group_slot, transition_sec, planned_exercise_id, cap_adaptation_json, tempo_cue, burst_target_count, block_time_cap_sec, rest_between_sets_sec, intra_set_rest_sec
             FROM exercise_blocks
             WHERE session_id = ?1
             ORDER BY block_order ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, u16>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<u8>>(5)?,
                row.get::<_, Option<u16>>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<u8>>(10)?,
                row.get::<_, Option<u32>>(11)?,
                row.get::<_, u16>(12)?,
                row.get::<_, Option<u16>>(13)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (
                id,
                session_id,
                block_order,
                mode_str,
                group_label,
                group_slot,
                transition_sec,
                planned_exercise_id,
                cap_json,
                tempo_cue,
                burst_target_count,
                block_time_cap_sec,
                rest_between_sets_sec,
                intra_set_rest_sec,
            ) = r?;
            let execution_mode = serde_json::from_str::<ExecutionMode>(&format!("\"{mode_str}\""))
                .unwrap_or(ExecutionMode::Sequential);
            let cap_adaptation = match cap_json {
                Some(raw) => Some(serde_json::from_str::<CapAdaptation>(&raw)?),
                None => None,
            };
            out.push(ExerciseBlock {
                id,
                session_id,
                block_order,
                execution_mode,
                group_label,
                group_slot,
                transition_sec,
                planned_exercise_id,
                cap_adaptation,
                tempo_cue,
                burst_target_count,
                block_time_cap_sec,
                rest_between_sets_sec,
                intra_set_rest_sec,
            });
        }
        Ok(out)
    }

    pub fn list_sets_for_block(&self, block_id: &str) -> Result<Vec<WorkoutSet>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, block_id, exercise_id, set_index, set_kind, target_weight_lb, target_reps_min, target_reps_max, target_rir, actual_weight_lb, actual_reps, actual_rir, target_distance_m, target_duration_sec, target_pace_sec_per_km, actual_distance_m, actual_duration_sec, actual_pace_sec_per_km, actual_watts, actual_calories, actual_rpe, actual_rest_sec, completed_at
             FROM workout_sets
             WHERE block_id = ?1
             ORDER BY set_index ASC",
        )?;
        let rows = stmt.query_map(params![block_id], map_workout_set_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Sets from discarded (`abandoned`) sessions are excluded, so they don't affect recovery or loads.
    pub fn list_sets_since(&self, since_epoch_sec: i64) -> Result<Vec<WorkoutSet>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, block_id, exercise_id, set_index, set_kind, target_weight_lb, target_reps_min, target_reps_max, target_rir, actual_weight_lb, actual_reps, actual_rir, target_distance_m, target_duration_sec, target_pace_sec_per_km, actual_distance_m, actual_duration_sec, actual_pace_sec_per_km, actual_watts, actual_calories, actual_rpe, actual_rest_sec, completed_at
             FROM workout_sets
             WHERE completed_at >= ?1
               AND NOT EXISTS (
                   SELECT 1 FROM exercise_blocks eb
                   JOIN workout_sessions s ON s.id = eb.session_id
                   WHERE eb.id = workout_sets.block_id AND s.status = 'abandoned'
               )
             ORDER BY completed_at ASC",
        )?;
        let rows = stmt.query_map(params![since_epoch_sec], map_workout_set_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Returns all completed sets ordered chronologically across all history
    /// (used for recent and all-time e1RM and detraining re-acclimation,
    /// while `compute_recovery` filters internally to its 7-day rolling window).
    /// Sets from discarded (`abandoned`) sessions are excluded.
    pub fn list_all_completed_sets(&self) -> Result<Vec<WorkoutSet>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, block_id, exercise_id, set_index, set_kind, target_weight_lb, target_reps_min, target_reps_max, target_rir, actual_weight_lb, actual_reps, actual_rir, target_distance_m, target_duration_sec, target_pace_sec_per_km, actual_distance_m, actual_duration_sec, actual_pace_sec_per_km, actual_watts, actual_calories, actual_rpe, actual_rest_sec, completed_at
             FROM workout_sets
             WHERE completed_at IS NOT NULL
               AND NOT EXISTS (
                   SELECT 1 FROM exercise_blocks eb
                   JOIN workout_sessions s ON s.id = eb.session_id
                   WHERE eb.id = workout_sets.block_id AND s.status = 'abandoned'
               )
             ORDER BY completed_at ASC, set_index ASC",
        )?;
        let rows = stmt.query_map([], map_workout_set_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Returns `(session, ordered blocks, ordered sets across blocks)` for a single session.
    pub fn get_session_detail(
        &self,
        session_id: &str,
    ) -> Result<Option<(WorkoutSession, Vec<ExerciseBlock>, Vec<WorkoutSet>)>, StorageError> {
        let session = self
            .conn
            .query_row(
                "SELECT id, location_id, started_at, ended_at, target_duration_min, recommended_split, chosen_split, include_warmup, include_plyo, include_cardio, include_stretch, status, name
                 FROM workout_sessions
                 WHERE id = ?1",
                params![session_id],
                map_workout_session_row,
            )
            .optional()?;

        let Some(session) = session else {
            return Ok(None);
        };
        let blocks = self.list_exercise_blocks(session_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT ws.id, ws.block_id, ws.exercise_id, ws.set_index, ws.set_kind,
                    ws.target_weight_lb, ws.target_reps_min, ws.target_reps_max, ws.target_rir,
                    ws.actual_weight_lb, ws.actual_reps, ws.actual_rir,
                    ws.target_distance_m, ws.target_duration_sec, ws.target_pace_sec_per_km,
                    ws.actual_distance_m, ws.actual_duration_sec, ws.actual_pace_sec_per_km,
                    ws.actual_watts, ws.actual_calories, ws.actual_rpe, ws.actual_rest_sec, ws.completed_at
             FROM workout_sets ws
             INNER JOIN exercise_blocks eb ON eb.id = ws.block_id
             WHERE eb.session_id = ?1
             ORDER BY eb.block_order ASC, ws.set_index ASC",
        )?;
        let sets = stmt
            .query_map(params![session_id], map_workout_set_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some((session, blocks, sets)))
    }

    /// Returns set counts keyed by `session_id` in a single query, leaving out warm-ups and myo-rep
    /// mini-bursts (see `SetKind::counts_as_set`).
    pub fn list_session_set_counts(
        &self,
    ) -> Result<std::collections::HashMap<String, usize>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT eb.session_id, COUNT(ws.id)
             FROM exercise_blocks eb
             INNER JOIN workout_sets ws ON ws.block_id = eb.id
             WHERE ws.set_kind NOT IN ('warmup', 'myo_mini')
             GROUP BY eb.session_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        let mut out = std::collections::HashMap::new();
        for r in rows {
            let (sid, count) = r?;
            out.insert(sid, count);
        }
        Ok(out)
    }

    /// Deletes a workout session with its blocks and sets, and queues one delete op per row, all in
    /// a single SQLite transaction. The sync protocol deletes by row ID without cascading, so
    /// children go first and the session last.
    pub fn delete_workout_session(
        &mut self,
        session_id: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        let ids = |sql: &str| -> Result<Vec<String>, rusqlite::Error> {
            tx.prepare(sql)?
                .query_map(params![session_id], |row| row.get(0))?
                .collect()
        };
        let set_ids = ids(
            "SELECT ws.id FROM workout_sets ws
             INNER JOIN exercise_blocks eb ON eb.id = ws.block_id
             WHERE eb.session_id = ?1",
        )?;
        let block_ids = ids("SELECT id FROM exercise_blocks WHERE session_id = ?1")?;
        for id in &set_ids {
            delete_row_and_queue(&tx, &self.client_id, DeletableRow::WorkoutSet, id, now)?;
        }
        for id in &block_ids {
            delete_row_and_queue(&tx, &self.client_id, DeletableRow::ExerciseBlock, id, now)?;
        }
        delete_row_and_queue(&tx, &self.client_id, DeletableRow::WorkoutSession, session_id, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn clear_workout_history(&mut self) -> Result<(), StorageError> {
        self.conn.execute_batch(
            "DELETE FROM workout_sets; DELETE FROM exercise_blocks; DELETE FROM workout_sessions;",
        )?;
        Ok(())
    }

    /// Returns completed non-warmup sets for `exercise_id` ordered most-recent first (across all
    /// history, not limited to 14 days), joined with optional session and location context.
    pub fn list_exercise_history(
        &self,
        exercise_id: &str,
        limit: usize,
    ) -> Result<Vec<ExerciseHistoryEntry>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT ws.id, ws.block_id, ws.exercise_id, ws.set_index, ws.set_kind,
                    ws.target_weight_lb, ws.target_reps_min, ws.target_reps_max, ws.target_rir,
                    ws.actual_weight_lb, ws.actual_reps, ws.actual_rir,
                    ws.target_distance_m, ws.target_duration_sec, ws.target_pace_sec_per_km,
                    ws.actual_distance_m, ws.actual_duration_sec, ws.actual_pace_sec_per_km,
                    ws.actual_watts, ws.actual_calories, ws.actual_rpe, ws.actual_rest_sec, ws.completed_at,
                    eb.session_id, s.location_id
             FROM workout_sets ws
             LEFT JOIN exercise_blocks eb ON eb.id = ws.block_id
             LEFT JOIN workout_sessions s ON s.id = eb.session_id
             WHERE ws.exercise_id = ?1
               AND ws.completed_at IS NOT NULL
               AND ws.set_kind != 'warmup'
               AND (s.status IS NULL OR s.status != 'abandoned')
             ORDER BY ws.completed_at DESC, ws.set_index DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![exercise_id, limit as i64], |row| {
            Ok(ExerciseHistoryEntry {
                set: map_workout_set_row(row)?,
                session_id: row.get(23)?,
                location_id: row.get(24)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn pending_outbox(&self, limit: usize) -> Result<Vec<SyncOp>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT op_id, client_id, entity_type, action, payload_json, created_at
             FROM local_outbox
             WHERE synced = 0
             ORDER BY local_seq ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(SyncOp {
                op_id: row.get(0)?,
                client_id: row.get(1)?,
                entity_type: row.get(2)?,
                action: row.get(3)?,
                payload_json: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn mark_outbox_synced(
        &mut self,
        op_ids: &[String],
        latest_seq: i64,
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        for id in op_ids {
            tx.execute(
                "UPDATE local_outbox SET synced = 1 WHERE op_id = ?1",
                params![id],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO sync_state (key, value) VALUES ('last_seq', ?1)",
            params![latest_seq.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn last_synced_seq(&self) -> Result<i64, StorageError> {
        let val = self.get_setting("last_seq")?;
        Ok(val.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0))
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StorageError> {
        self.conn
            .query_row(
                "SELECT value FROM sync_state WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO sync_state (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn set_exercise_preference(
        &mut self,
        exercise_id: &str,
        pref: Option<ExercisePreference>,
        now: i64,
    ) -> Result<(), StorageError> {
        match pref {
            Some(p) => {
                let raw = enum_to_snake(&p)?;
                self.conn.execute(
                    "INSERT OR REPLACE INTO exercise_preferences (exercise_id, preference, updated_at)
                     VALUES (?1, ?2, ?3)",
                    params![exercise_id, raw, now],
                )?;
            }
            None => {
                self.conn.execute(
                    "DELETE FROM exercise_preferences WHERE exercise_id = ?1",
                    params![exercise_id],
                )?;
            }
        }
        Ok(())
    }

    pub fn list_exercise_preferences(
        &self,
    ) -> Result<HashMap<String, ExercisePreference>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT exercise_id, preference FROM exercise_preferences")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (id, raw) = r?;
            if let Ok(pref) = serde_json::from_str::<ExercisePreference>(&format!("\"{raw}\"")) {
                out.insert(id, pref);
            }
        }
        Ok(out)
    }
}

/// Updates in place: `INSERT OR REPLACE` would delete the old row first, and that cascades to the
/// gym's equipment.
#[cfg(not(target_arch = "wasm32"))]
const UPSERT_LOCATION_SQL: &str = "INSERT INTO locations (id, name, kind, is_default, updated_at)
     VALUES (?1, ?2, ?3, ?4, ?5)
     ON CONFLICT(id) DO UPDATE SET
       name = excluded.name,
       kind = excluded.kind,
       is_default = excluded.is_default,
       updated_at = excluded.updated_at";

fn location_op(client_id: &str, loc: &Location) -> Result<SyncOp, StorageError> {
    Ok(SyncOp::new(
        client_id,
        "location",
        "upsert",
        serde_json::to_string(loc)?,
        loc.updated_at,
    ))
}

fn location_equipment_op(client_id: &str, eq: &LocationEquipment) -> Result<SyncOp, StorageError> {
    let payload_json = serde_json::to_string(&serde_json::json!({
        "location_id": eq.location_id,
        "equipment_id": eq.equipment_id,
        "available": eq.available,
        "load_model": eq.constraint.load_model_tag(),
        "constraint_json": serde_json::to_string(&eq.constraint)?,
        "custom_photo_uri": eq.custom_photo_uri,
        "notes": eq.notes,
        "updated_at": eq.updated_at,
    }))?;
    Ok(SyncOp::new(
        client_id,
        "location_equipment",
        "upsert",
        payload_json,
        eq.updated_at,
    ))
}

fn muscle_target_op(client_id: &str, target: &MuscleTarget) -> Result<SyncOp, StorageError> {
    let payload_json = serde_json::to_string(&serde_json::json!({
        "muscle_id": enum_to_snake(&target.muscle)?,
        "weekly_min_sets": target.weekly_min_sets,
        "weekly_target_sets": target.weekly_target_sets,
        "priority_weight": target.priority_weight,
        "recovery_hours": target.recovery_hours,
        "updated_at": target.updated_at,
    }))?;
    Ok(SyncOp::new(
        client_id,
        "muscle_target",
        "upsert",
        payload_json,
        target.updated_at,
    ))
}

fn workout_session_op(
    client_id: &str,
    session: &WorkoutSession,
    now: i64,
) -> Result<SyncOp, StorageError> {
    let payload_json = serde_json::to_string(session)?;
    Ok(SyncOp::new(client_id, "workout_session", "upsert", payload_json, now))
}

fn exercise_block_op(
    client_id: &str,
    block: &ExerciseBlock,
    now: i64,
) -> Result<SyncOp, StorageError> {
    let cap_adaptation_json = match &block.cap_adaptation {
        Some(c) => Some(serde_json::to_string(c)?),
        None => None,
    };
    let payload_json = serde_json::to_string(&serde_json::json!({
        "id": block.id,
        "session_id": block.session_id,
        "block_order": block.block_order,
        "execution_mode": enum_to_snake(&block.execution_mode)?,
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
    Ok(SyncOp::new(client_id, "exercise_block", "upsert", payload_json, now))
}

fn workout_set_op(client_id: &str, set: &WorkoutSet, now: i64) -> Result<SyncOp, StorageError> {
    let payload_json = serde_json::to_string(set)?;
    Ok(SyncOp::new(client_id, "workout_set", "upsert", payload_json, now))
}

fn custom_exercise_op(
    client_id: &str,
    id: &str,
    spec_json: &str,
    updated_at: i64,
) -> Result<SyncOp, StorageError> {
    let payload_json = serde_json::to_string(&serde_json::json!({
        "id": id,
        "spec_json": spec_json,
        "updated_at": updated_at,
    }))?;
    Ok(SyncOp::new(client_id, "custom_exercise", "upsert", payload_json, updated_at))
}

fn enum_to_snake<T: serde::Serialize>(val: &T) -> Result<String, StorageError> {
    let v = serde_json::to_value(val)?;
    Ok(v.as_str().unwrap_or_default().to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn map_workout_session_row(row: &rusqlite::Row<'_>) -> Result<WorkoutSession, rusqlite::Error> {
    let rec: String = row.get(5)?;
    let chosen: String = row.get(6)?;
    Ok(WorkoutSession {
        id: row.get(0)?,
        location_id: row.get(1)?,
        name: row.get(12)?,
        started_at: row.get(2)?,
        ended_at: row.get(3)?,
        target_duration_min: row.get(4)?,
        recommended_split: serde_json::from_str(&format!("\"{rec}\""))
            .unwrap_or(SplitKind::FullBody),
        chosen_split: serde_json::from_str(&format!("\"{chosen}\""))
            .unwrap_or(SplitKind::FullBody),
        include_warmup: row.get::<_, i64>(7)? != 0,
        include_plyo: row.get::<_, i64>(8)? != 0,
        include_cardio: row.get::<_, i64>(9)? != 0,
        include_stretch: row.get::<_, i64>(10)? != 0,
        status: row.get(11)?,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn map_workout_set_row(row: &rusqlite::Row<'_>) -> Result<WorkoutSet, rusqlite::Error> {
    let kind_str: String = row.get(4)?;
    let set_kind = serde_json::from_str::<SetKind>(&format!("\"{kind_str}\""))
        .unwrap_or(SetKind::Working);
    Ok(WorkoutSet {
        id: row.get(0)?,
        block_id: row.get(1)?,
        exercise_id: row.get(2)?,
        set_index: row.get(3)?,
        set_kind,
        target_weight_lb: row.get(5)?,
        target_reps_min: row.get(6)?,
        target_reps_max: row.get(7)?,
        target_rir: row.get(8)?,
        actual_weight_lb: row.get(9)?,
        actual_reps: row.get(10)?,
        actual_rir: row.get(11)?,
        target_distance_m: row.get(12)?,
        target_duration_sec: row.get(13)?,
        target_pace_sec_per_km: row.get(14)?,
        actual_distance_m: row.get(15)?,
        actual_duration_sec: row.get(16)?,
        actual_pace_sec_per_km: row.get(17)?,
        actual_watts: row.get(18)?,
        actual_calories: row.get(19)?,
        actual_rpe: row.get(20)?,
        actual_rest_sec: row.get(21)?,
        completed_at: row.get(22)?,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn project_remote_op(tx: &rusqlite::Transaction<'_>, op: &SyncOp) -> Result<bool, StorageError> {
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
                tx.execute("DELETE FROM locations WHERE id = ?1", params![id])?;
                return Ok(true);
            }
            tx.execute(
                UPSERT_LOCATION_SQL,
                params![
                    id,
                    req_str("name")?,
                    p.get("kind").and_then(|v| v.as_str()).unwrap_or("custom"),
                    if p.get("is_default").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    p.get("updated_at").and_then(|v| v.as_i64()).unwrap_or(op.created_at),
                ],
            )?;
        }
        "location_equipment" => {
            let location_id = req_str("location_id")?;
            let equipment_id = req_str("equipment_id")?;
            if op.action == "delete" {
                tx.execute(
                    "DELETE FROM location_equipment WHERE location_id = ?1 AND equipment_id = ?2",
                    params![location_id, equipment_id],
                )?;
                return Ok(true);
            }
            // Another device may edit a gym's equipment after this one deleted the gym.
            let location_exists = tx
                .query_row("SELECT 1 FROM locations WHERE id = ?1", params![location_id], |_| Ok(()))
                .optional()?
                .is_some();
            if !location_exists {
                return Ok(false);
            }
            let constraint_json = match p.get("constraint_json").and_then(|v| v.as_str()) {
                Some(s) => s.to_string(),
                None => serde_json::to_string(p.get("constraint").unwrap_or(&serde_json::json!({})))?,
            };
            tx.execute(
                "INSERT OR REPLACE INTO location_equipment
                 (location_id, equipment_id, available, load_model, constraint_json, custom_photo_uri, notes, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    location_id,
                    equipment_id,
                    if p.get("available").and_then(|v| v.as_bool()).unwrap_or(true) { 1 } else { 0 },
                    p.get("load_model").and_then(|v| v.as_str()).unwrap_or("station"),
                    constraint_json,
                    p.get("custom_photo_uri").and_then(|v| v.as_str()),
                    p.get("notes").and_then(|v| v.as_str()),
                    p.get("updated_at").and_then(|v| v.as_i64()).unwrap_or(op.created_at),
                ],
            )?;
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
                tx.execute(
                    "DELETE FROM muscle_targets WHERE muscle_id = ?1",
                    params![muscle_id],
                )?;
                return Ok(true);
            }
            tx.execute(
                "INSERT OR REPLACE INTO muscle_targets
                 (muscle_id, weekly_min_sets, weekly_target_sets, priority_weight, recovery_hours, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    muscle_id,
                    p.get("weekly_min_sets").and_then(|v| v.as_f64()).unwrap_or(6.0),
                    p.get("weekly_target_sets").and_then(|v| v.as_f64()).unwrap_or(12.0),
                    p.get("priority_weight").and_then(|v| v.as_f64()).unwrap_or(1.0),
                    p.get("recovery_hours").and_then(|v| v.as_f64()).unwrap_or(48.0),
                    p.get("updated_at").and_then(|v| v.as_i64()).unwrap_or(op.created_at),
                ],
            )?;
        }
        "workout_session" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                tx.execute("DELETE FROM workout_sessions WHERE id = ?1", params![id])?;
                return Ok(true);
            }
            let rec = p
                .get("recommended_split")
                .and_then(|v| v.as_str())
                .unwrap_or("full_body");
            let chosen = p
                .get("chosen_split")
                .and_then(|v| v.as_str())
                .unwrap_or(rec);
            tx.execute(
                "INSERT OR REPLACE INTO workout_sessions
                 (id, location_id, name, started_at, ended_at, target_duration_min, recommended_split, chosen_split, include_warmup, include_plyo, include_cardio, include_stretch, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    id,
                    req_str("location_id")?,
                    p.get("name").and_then(|v| v.as_str()),
                    p.get("started_at").and_then(|v| v.as_i64()).unwrap_or(op.created_at),
                    p.get("ended_at").and_then(|v| v.as_i64()),
                    p.get("target_duration_min").and_then(|v| v.as_i64()).unwrap_or(45),
                    rec,
                    chosen,
                    if p.get("include_warmup").and_then(|v| v.as_bool()).unwrap_or(true) { 1 } else { 0 },
                    if p.get("include_plyo").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    if p.get("include_cardio").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    if p.get("include_stretch").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    p.get("status").and_then(|v| v.as_str()).unwrap_or("active"),
                ],
            )?;
        }
        "exercise_block" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                tx.execute("DELETE FROM exercise_blocks WHERE id = ?1", params![id])?;
                return Ok(true);
            }
            let cap_json = match p.get("cap_adaptation_json").and_then(|v| v.as_str()) {
                Some(s) => Some(s.to_string()),
                None => match p.get("cap_adaptation") {
                    Some(v) if !v.is_null() => Some(serde_json::to_string(v)?),
                    _ => None,
                },
            };
            tx.execute(
                "INSERT OR REPLACE INTO exercise_blocks
                 (id, session_id, block_order, execution_mode, group_label, group_slot, transition_sec, planned_exercise_id, cap_adaptation_json, tempo_cue, burst_target_count, block_time_cap_sec, rest_between_sets_sec, intra_set_rest_sec)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    id,
                    req_str("session_id")?,
                    p.get("block_order").and_then(|v| v.as_i64()).unwrap_or(0),
                    p.get("execution_mode").and_then(|v| v.as_str()).unwrap_or("sequential"),
                    p.get("group_label").and_then(|v| v.as_str()),
                    p.get("group_slot").and_then(|v| v.as_i64()),
                    p.get("transition_sec").and_then(|v| v.as_i64()),
                    req_str("planned_exercise_id")?,
                    cap_json,
                    p.get("tempo_cue").and_then(|v| v.as_str()),
                    p.get("burst_target_count").and_then(|v| v.as_i64()),
                    p.get("block_time_cap_sec").and_then(|v| v.as_i64()),
                    p.get("rest_between_sets_sec").and_then(|v| v.as_i64()).unwrap_or(90),
                    p.get("intra_set_rest_sec").and_then(|v| v.as_i64()),
                ],
            )?;
        }
        "workout_set" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                tx.execute("DELETE FROM workout_sets WHERE id = ?1", params![id])?;
                return Ok(true);
            }
            tx.execute(
                "INSERT OR REPLACE INTO workout_sets
                 (id, block_id, exercise_id, set_index, set_kind, target_weight_lb, target_reps_min, target_reps_max, target_rir, actual_weight_lb, actual_reps, actual_rir, target_distance_m, target_duration_sec, target_pace_sec_per_km, actual_distance_m, actual_duration_sec, actual_pace_sec_per_km, actual_watts, actual_calories, actual_rpe, actual_rest_sec, completed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                params![
                    id,
                    req_str("block_id")?,
                    req_str("exercise_id")?,
                    p.get("set_index").and_then(|v| v.as_i64()).unwrap_or(0),
                    p.get("set_kind").and_then(|v| v.as_str()).unwrap_or("working"),
                    p.get("target_weight_lb").and_then(|v| v.as_f64()),
                    p.get("target_reps_min").and_then(|v| v.as_i64()),
                    p.get("target_reps_max").and_then(|v| v.as_i64()),
                    p.get("target_rir").and_then(|v| v.as_f64()),
                    p.get("actual_weight_lb").and_then(|v| v.as_f64()),
                    p.get("actual_reps").and_then(|v| v.as_i64()),
                    p.get("actual_rir").and_then(|v| v.as_f64()),
                    p.get("target_distance_m").and_then(|v| v.as_f64()),
                    p.get("target_duration_sec").and_then(|v| v.as_f64()),
                    p.get("target_pace_sec_per_km").and_then(|v| v.as_f64()),
                    p.get("actual_distance_m").and_then(|v| v.as_f64()),
                    p.get("actual_duration_sec").and_then(|v| v.as_f64()),
                    p.get("actual_pace_sec_per_km").and_then(|v| v.as_f64()),
                    p.get("actual_watts").and_then(|v| v.as_f64()),
                    p.get("actual_calories").and_then(|v| v.as_f64()),
                    p.get("actual_rpe").and_then(|v| v.as_f64()),
                    p.get("actual_rest_sec").and_then(|v| v.as_i64()),
                    p.get("completed_at").and_then(|v| v.as_i64()),
                ],
            )?;
        }
        "custom_workout" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                tx.execute("DELETE FROM custom_workouts WHERE id = ?1", params![id])?;
                return Ok(true);
            }
            let payload_json = match p.get("payload_json").and_then(|v| v.as_str()) {
                Some(s) => s.to_string(),
                None => op.payload_json.clone(),
            };
            let cw: CustomWorkout = serde_json::from_str(&payload_json)?;
            let updated_at = p
                .get("updated_at")
                .and_then(|v| v.as_i64())
                .unwrap_or(cw.updated_at.max(op.created_at));
            tx.execute(
                "INSERT INTO custom_workouts (id, name, payload_json, updated_at, last_used_at)
                 VALUES (?1, ?2, ?3, ?4, NULL)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   payload_json = excluded.payload_json,
                   updated_at = excluded.updated_at
                 WHERE excluded.updated_at >= custom_workouts.updated_at",
                params![id, cw.name, payload_json, updated_at],
            )?;
        }
        "custom_exercise" => {
            let id = req_str("id")?;
            if op.action == "delete" {
                tx.execute("DELETE FROM custom_exercises WHERE id = ?1", params![id])?;
                return Ok(true);
            }
            let spec_json = match p.get("spec_json").and_then(|v| v.as_str()) {
                Some(s) => s.to_string(),
                None => match p.get("spec") {
                    Some(v) => serde_json::to_string(v)?,
                    None => op.payload_json.clone(),
                },
            };
            let _validated: ExerciseSpec = serde_json::from_str(&spec_json)?;
            let updated_at = p
                .get("updated_at")
                .and_then(|v| v.as_i64())
                .unwrap_or(op.created_at);
            tx.execute(
                "INSERT INTO custom_exercises (id, spec_json, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET
                   spec_json = excluded.spec_json,
                   updated_at = excluded.updated_at
                 WHERE excluded.updated_at >= custom_exercises.updated_at",
                params![id, spec_json, updated_at],
            )?;
        }
        _ => {
            // Forward-compatibility: skip unknown future entity types rather than failing the
            // entire batch and blocking unrelated workout/location ops.
            return Ok(false);
        }
    }
    Ok(true)
}

/// Queues the current contents of one location row. Does nothing if the row is gone.
#[cfg(not(target_arch = "wasm32"))]
fn queue_location(
    tx: &rusqlite::Transaction<'_>,
    client_id: &str,
    id: &str,
) -> Result<(), StorageError> {
    let loc = tx
        .query_row(
            "SELECT id, name, kind, is_default, updated_at FROM locations WHERE id = ?1",
            params![id],
            map_location_row,
        )
        .optional()?;
    if let Some(loc) = loc {
        insert_outbox(tx, &location_op(client_id, &loc)?)?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn map_location_row(row: &rusqlite::Row<'_>) -> Result<Location, rusqlite::Error> {
    Ok(Location {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: row.get(2)?,
        is_default: row.get::<_, i64>(3)? != 0,
        updated_at: row.get(4)?,
    })
}

/// Workout tables whose rows can be deleted by `id`.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy)]
enum DeletableRow {
    WorkoutSession,
    ExerciseBlock,
    WorkoutSet,
}

#[cfg(not(target_arch = "wasm32"))]
impl DeletableRow {
    fn table(self) -> &'static str {
        match self {
            Self::WorkoutSession => "workout_sessions",
            Self::ExerciseBlock => "exercise_blocks",
            Self::WorkoutSet => "workout_sets",
        }
    }

    fn entity_type(self) -> &'static str {
        match self {
            Self::WorkoutSession => "workout_session",
            Self::ExerciseBlock => "exercise_block",
            Self::WorkoutSet => "workout_set",
        }
    }
}

/// Deletes one workout row and queues the delete for sync. Does nothing if the row is already gone.
#[cfg(not(target_arch = "wasm32"))]
fn delete_row_and_queue(
    tx: &rusqlite::Transaction<'_>,
    client_id: &str,
    row: DeletableRow,
    id: &str,
    now: i64,
) -> Result<(), StorageError> {
    let deleted = tx.execute(
        &format!("DELETE FROM {} WHERE id = ?1", row.table()),
        params![id],
    )?;
    if deleted > 0 {
        let payload = serde_json::json!({ "id": id }).to_string();
        insert_outbox(
            tx,
            &SyncOp::new(client_id, row.entity_type(), "delete", payload, now),
        )?;
    }
    Ok(())
}

const SYNC_JOINED_KEY: &str = "sync_joined";
const SYNC_TARGET_KEY: &str = "sync_target";

#[cfg(not(target_arch = "wasm32"))]
fn apply_ops(
    tx: &rusqlite::Transaction<'_>,
    ops: &[SyncOp],
    latest_seq: i64,
) -> Result<ApplyRemoteResult, StorageError> {
    let mut applied_count = 0usize;
    let mut deduped_count = 0usize;
    let mut unapplied_count = 0usize;
    // The server sends a device's own ops back, which proves it has them.
    for op in ops {
        tx.execute(
            "UPDATE local_outbox SET synced = 1 WHERE op_id = ?1",
            params![op.op_id],
        )?;
    }
    let pending = PendingRows::load(tx)?;

    for op in ops {
        let already_applied = tx
            .query_row(
                "SELECT 1 FROM applied_ops WHERE op_id = ?1",
                params![op.op_id],
                |_| Ok(()),
            )
            .optional()?;
        if already_applied.is_some() {
            deduped_count += 1;
            continue;
        }

        tx.execute_batch("SAVEPOINT remote_op")?;
        let applied = pending
            .supersede(op)
            .and_then(|superseded| Ok(!superseded && project_remote_op(tx, op)?));
        match applied {
            Ok(true) => applied_count += 1,
            Ok(false) => {}
            Err(e) if e.is_bad_op() => {
                tx.execute_batch("ROLLBACK TO remote_op")?;
                tx.execute(
                    "INSERT OR REPLACE INTO unapplied_ops
                     (op_id, entity_type, action, payload_json, created_at, error)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        op.op_id,
                        op.entity_type,
                        op.action,
                        op.payload_json,
                        op.created_at,
                        e.to_string(),
                    ],
                )?;
                unapplied_count += 1;
            }
            Err(e) => return Err(e),
        }
        tx.execute_batch("RELEASE remote_op")?;

        tx.execute(
            "INSERT OR IGNORE INTO applied_ops (op_id, applied_at) VALUES (?1, ?2)",
            params![op.op_id, op.created_at],
        )?;
    }

    let current_seq: i64 = tx
        .query_row(
            "SELECT value FROM sync_state WHERE key = 'last_seq'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let next_seq = current_seq.max(latest_seq);
    tx.execute(
        "INSERT OR REPLACE INTO sync_state (key, value) VALUES ('last_seq', ?1)",
        params![next_seq.to_string()],
    )?;

    Ok(ApplyRemoteResult {
        applied_count,
        deduped_count,
        unapplied_count,
        latest_seq: next_seq,
    })
}

/// Whether `op` is an upsert that loses to this device's newer copy of the same custom workout or
/// exercise.
#[cfg(not(target_arch = "wasm32"))]
fn newer_local_row_exists(
    tx: &rusqlite::Transaction<'_>,
    op: &SyncOp,
) -> Result<bool, StorageError> {
    let table = match op.entity_type.as_str() {
        "custom_workout" => "custom_workouts",
        "custom_exercise" => "custom_exercises",
        _ => return Ok(false),
    };
    if op.action == "delete" {
        return Ok(false);
    }
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(&op.payload_json) else {
        return Ok(false);
    };
    let local: Option<i64> = tx
        .query_row(
            &format!("SELECT updated_at FROM {table} WHERE id = ?1"),
            params![payload.get("id").and_then(|v| v.as_str())],
            |row| row.get(0),
        )
        .optional()?;
    let remote = payload.get("updated_at").and_then(|v| v.as_i64()).unwrap_or(op.created_at);
    Ok(local.is_some_and(|local| local > remote))
}

/// Joins the parts of a row key that has more than one.
const KEY_SEPARATOR: char = '\u{1f}';

/// `(entity_type, key)` of the row an op writes, or `None` for entity types this version doesn't
/// know.
fn row_key(
    entity_type: &str,
    payload_json: &str,
) -> Result<Option<(String, String)>, StorageError> {
    let fields: &[&str] = match entity_type {
        "location" | "workout_session" | "exercise_block" | "workout_set" | "custom_workout"
        | "custom_exercise" => &["id"],
        "location_equipment" => &["location_id", "equipment_id"],
        "muscle_target" => &["muscle_id"],
        _ => return Ok(None),
    };
    let payload: serde_json::Value = serde_json::from_str(payload_json)?;
    let parts: Option<Vec<&str>> = fields
        .iter()
        .map(|f| payload.get(f).and_then(|v| v.as_str()))
        .collect();
    Ok(parts.map(|p| (entity_type.to_string(), p.join(&KEY_SEPARATOR.to_string()))))
}

/// Rows with a local change that hasn't been sent yet.
#[cfg(not(target_arch = "wasm32"))]
struct PendingRows {
    upserts: HashSet<(String, String)>,
    deletes: HashSet<(String, String)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PendingRows {
    fn load(tx: &rusqlite::Transaction<'_>) -> Result<Self, StorageError> {
        let mut stmt = tx
            .prepare("SELECT entity_type, action, payload_json FROM local_outbox WHERE synced = 0")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut pending = Self {
            upserts: HashSet::new(),
            deletes: HashSet::new(),
        };
        for r in rows {
            let (entity_type, action, payload_json) = r?;
            let set = if action == "delete" {
                &mut pending.deletes
            } else {
                &mut pending.upserts
            };
            set.extend(row_key(&entity_type, &payload_json)?);
        }
        Ok(pending)
    }

    fn contains(&self, key: &(String, String)) -> bool {
        self.upserts.contains(key) || self.deletes.contains(key)
    }

    /// Whether a pending local change will replace what `op` does once it is sent.
    fn supersede(&self, op: &SyncOp) -> Result<bool, StorageError> {
        let Some(key) = row_key(&op.entity_type, &op.payload_json)? else {
            return Ok(false);
        };
        let only_a_delete_replaces_it = match op.entity_type.as_str() {
            // These keep the newest `updated_at`, not the last to arrive, so every op has to be
            // applied in the server's order to end up with the same version.
            "custom_workout" | "custom_exercise" => true,
            // Deleting a location also deletes its equipment, which a pending upsert won't restore.
            "location" => op.action == "delete",
            _ => false,
        };
        if only_a_delete_replaces_it {
            return Ok(self.deletes.contains(&key));
        }
        Ok(self.contains(&key))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn insert_outbox(tx: &rusqlite::Transaction<'_>, op: &SyncOp) -> Result<(), rusqlite::Error> {
    tx.execute(
        "INSERT INTO local_outbox (op_id, client_id, entity_type, action, payload_json, created_at, synced)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
        params![
            op.op_id,
            op.client_id,
            op.entity_type,
            op.action,
            op.payload_json,
            op.created_at,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyset_domain::{BandSpec, BandUses, CapStrategy};

    #[test]
    fn atomic_writes_populate_domain_tables_and_outbox_in_sync() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();

        let loc = Location {
            id: "loc-home".into(),
            name: "Home Gym".into(),
            kind: "home".into(),
            is_default: true,
            updated_at: 1000,
        };
        let op1 = store.upsert_location(&loc).unwrap();

        let bands = LocationEquipment {
            location_id: "loc-home".into(),
            equipment_id: "resistance_bands".into(),
            available: true,
            constraint: EquipmentConstraint::ResistanceBands {
                bands: vec![BandSpec {
                    id: "b1".into(),
                    effective_lb: 35.0,
                    min_lb: Some(25.0),
                    max_lb: Some(50.0),
                    color_tag: None,
                }],
                allow_stacking: true,
                uses: BandUses {
                    standalone: true,
                    assistance: true,
                    cap_boost: true,
                },
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: 1001,
        };
        let op2 = store.upsert_location_equipment(&bands).unwrap();

        let set = WorkoutSet {
            id: "set-1".into(),
            block_id: "blk-1".into(),
            exercise_id: "dumbbell-floor-press".into(),
            set_index: 1,
            set_kind: SetKind::Working,
            target_weight_lb: Some(110.0),
            target_reps_min: Some(10),
            target_reps_max: Some(12),
            target_rir: Some(2.0),
            actual_weight_lb: Some(110.0),
            actual_reps: Some(12),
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
            completed_at: Some(1050),
        };
        let op3 = store.upsert_workout_set(&set, 1050).unwrap();

        let pending = store.pending_outbox(50).unwrap();
        assert_eq!(pending.len(), 3);
        assert_eq!(pending[0].op_id, op1.op_id);
        assert_eq!(pending[1].op_id, op2.op_id);
        assert_eq!(pending[2].op_id, op3.op_id);

        let eq = store.list_location_equipment("loc-home").unwrap();
        assert_eq!(eq.len(), 1);
        assert_eq!(eq[0].constraint.available_settings_lb(), vec![35.0]);

        let sets = store.list_sets_since(1000).unwrap();
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].exercise_id, "dumbbell-floor-press");

        store
            .mark_outbox_synced(&[op1.op_id, op2.op_id, op3.op_id], 3)
            .unwrap();
        assert_eq!(store.pending_outbox(50).unwrap().len(), 0);
        assert_eq!(store.last_synced_seq().unwrap(), 3);
    }

    #[test]
    fn two_device_sync_round_trip_is_lossless_and_idempotent() {
        let mut device_a = LocalStore::open_in_memory("pixel-9").unwrap();
        let mut device_b = LocalStore::open_in_memory("pixel-tablet").unwrap();

        device_a
            .upsert_location(&Location {
                id: "loc-home".into(),
                name: "Home Gym".into(),
                kind: "home".into(),
                is_default: true,
                updated_at: 2000,
            })
            .unwrap();

        device_a
            .upsert_location_equipment(&LocationEquipment {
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
                notes: Some("55 lb cap per hand".into()),
                updated_at: 2001,
            })
            .unwrap();

        device_a
            .upsert_muscle_target(&MuscleTarget::standard(MuscleGroup::Chest, 2002))
            .unwrap();

        device_a
            .upsert_workout_session(
                &WorkoutSession {
                    id: "sess-1".into(),
                    location_id: "loc-home".into(),
                    name: None,
                    started_at: 2010,
                    ended_at: None,
                    target_duration_min: 45,
                    recommended_split: SplitKind::Lower,
                    chosen_split: SplitKind::FullBody,
                    include_warmup: true,
                    include_plyo: true,
                    include_cardio: true,
                    include_stretch: true,
                    status: "active".into(),
                },
                2010,
            )
            .unwrap();

        device_a
            .upsert_exercise_block(
                &ExerciseBlock {
                    id: "blk-1".into(),
                    session_id: "sess-1".into(),
                    block_order: 0,
                    execution_mode: ExecutionMode::Sequential,
                    group_label: None,
                    group_slot: None,
                    transition_sec: None,
                    planned_exercise_id: "db-bench-press".into(),
                    cap_adaptation: Some(CapAdaptation {
                        uncapped_setting_lb: 67.5,
                        capped_setting_lb: 55.0,
                        baseline_reps: (8, 12),
                        adapted_reps: (15, 17),
                        strategy: CapStrategy::RepExpand,
                        suggested_variation_id: Some("single-arm-dumbbell-bench-press".into()),
                    }),
                    tempo_cue: None,
                    burst_target_count: None,
                    block_time_cap_sec: None,
                    rest_between_sets_sec: 120,
                    intra_set_rest_sec: None,
                },
                2011,
            )
            .unwrap();

        // Mid-block swap: set 0 is DB bench press, set 1 is DB floor press
        for (idx, ex) in [(0u16, "db-bench-press"), (1u16, "dumbbell-floor-press")] {
            device_a
                .upsert_workout_set(
                    &WorkoutSet {
                        id: format!("set-{idx}"),
                        block_id: "blk-1".into(),
                        exercise_id: ex.into(),
                        set_index: idx,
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
                        completed_at: Some(2050 + idx as i64 * 150),
                    },
                    2050 + idx as i64 * 150,
                )
                .unwrap();
        }

        let ops = device_a.pending_outbox(100).unwrap();
        assert_eq!(ops.len(), 7);

        // Device B applies all ops from server
        let res1 = device_b.apply_remote_ops(&ops, 7).unwrap();
        assert_eq!(res1.applied_count, 7);
        assert_eq!(res1.deduped_count, 0);
        assert_eq!(res1.latest_seq, 7);
        assert_eq!(device_b.pending_outbox(100).unwrap().len(), 0);

        // Verify full state parity on Device B
        assert_eq!(device_b.list_locations().unwrap().len(), 1);
        assert_eq!(
            device_b.list_location_equipment("loc-home").unwrap()[0]
                .constraint
                .max_setting_lb(),
            Some(55.0)
        );
        assert_eq!(device_b.list_muscle_targets().unwrap().len(), 1);
        let sessions = device_b.list_workout_sessions().unwrap();
        assert_eq!(sessions[0].recommended_split, SplitKind::Lower);
        assert_eq!(sessions[0].chosen_split, SplitKind::FullBody);
        assert!(sessions[0].include_plyo);
        assert!(sessions[0].include_cardio);

        let blocks = device_b.list_exercise_blocks("sess-1").unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(
            blocks[0].cap_adaptation.as_ref().unwrap().adapted_reps,
            (15, 17)
        );

        let sets = device_b.list_sets_for_block("blk-1").unwrap();
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[0].exercise_id, "db-bench-press");
        assert_eq!(sets[1].exercise_id, "dumbbell-floor-press");

        // Replaying the same ops on Device B is strictly idempotent
        let res2 = device_b.apply_remote_ops(&ops, 7).unwrap();
        assert_eq!(res2.applied_count, 0);
        assert_eq!(res2.deduped_count, 7);
        assert_eq!(device_b.last_synced_seq().unwrap(), 7);
    }

    #[test]
    fn list_exercise_history_joins_sessions_respects_mid_block_swaps_and_spans_beyond_14_days() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();

        let sess = WorkoutSession {
            id: "sess-old".into(),
            location_id: "loc-comm".into(),
            name: None,
            started_at: 1_000,
            ended_at: Some(3_000),
            target_duration_min: 45,
            recommended_split: SplitKind::Upper,
            chosen_split: SplitKind::Upper,
            include_warmup: true,
            include_plyo: false,
            include_cardio: false,
            include_stretch: false,
            status: "completed".into(),
        };
        store.upsert_workout_session(&sess, 1_000).unwrap();

        let blk = ExerciseBlock {
            id: "blk-old".into(),
            session_id: "sess-old".into(),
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
            rest_between_sets_sec: 120,
            intra_set_rest_sec: None,
        };
        store.upsert_exercise_block(&blk, 1_000).unwrap();

        let mk_set = |id: &str, block_id: &str, ex: &str, idx: u16, kind: SetKind, ts: Option<i64>| {
            WorkoutSet {
                id: id.into(),
                block_id: block_id.into(),
                exercise_id: ex.into(),
                set_index: idx,
                set_kind: kind,
                target_weight_lb: Some(130.0),
                target_reps_min: Some(8),
                target_reps_max: Some(12),
                target_rir: Some(2.0),
                actual_weight_lb: Some(130.0),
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
                actual_rest_sec: Some(120),
                completed_at: ts,
            }
        };

        // Warmup set should be excluded
        store
            .upsert_workout_set(
                &mk_set("s-wu", "blk-old", "db-bench-press", 0, SetKind::Warmup, Some(1_050)),
                1_050,
            )
            .unwrap();
        // Old completed working set (>30 days earlier) with session/location join
        store
            .upsert_workout_set(
                &mk_set("s-old", "blk-old", "db-bench-press", 1, SetKind::Working, Some(1_100)),
                1_100,
            )
            .unwrap();
        // Mid-block swap set under different exercise_id must not leak into db-bench-press
        store
            .upsert_workout_set(
                &mk_set("s-swap", "blk-old", "dumbbell-floor-press", 2, SetKind::Working, Some(1_250)),
                1_250,
            )
            .unwrap();
        // Uncompleted set should be excluded
        store
            .upsert_workout_set(
                &mk_set("s-inc", "blk-old", "db-bench-press", 3, SetKind::Working, None),
                1_300,
            )
            .unwrap();
        // Standalone seeded set (no matching exercise_blocks row) 30 days later
        let recent_ts = 1_100 + 30 * 86_400;
        store
            .upsert_workout_set(
                &mk_set("s-seed", "seed-block", "db-bench-press", 0, SetKind::Working, Some(recent_ts)),
                recent_ts,
            )
            .unwrap();

        let hist = store.list_exercise_history("db-bench-press", 20).unwrap();
        assert_eq!(hist.len(), 2);
        // Most recent first (seed set without joined session)
        assert_eq!(hist[0].set.id, "s-seed");
        assert_eq!(hist[0].session_id, None);
        assert_eq!(hist[0].location_id, None);
        // Older set with joined session & location
        assert_eq!(hist[1].set.id, "s-old");
        assert_eq!(hist[1].session_id.as_deref(), Some("sess-old"));
        assert_eq!(hist[1].location_id.as_deref(), Some("loc-comm"));

        // Swapped exercise sees only its own set
        let swap_hist = store.list_exercise_history("dumbbell-floor-press", 20).unwrap();
        assert_eq!(swap_hist.len(), 1);
        assert_eq!(swap_hist[0].set.id, "s-swap");
        assert_eq!(swap_hist[0].location_id.as_deref(), Some("loc-comm"));

        // list_all_completed_sets returns all completed sets chronologically across >30d
        // while excluding uncompleted sets (completed_at IS NULL).
        let all_completed = store.list_all_completed_sets().unwrap();
        let ids: Vec<&str> = all_completed.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["s-wu", "s-old", "s-swap", "s-seed"]);
    }

    #[test]
    fn save_load_and_clear_active_checkpoint_round_trips() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();
        assert_eq!(store.load_active_checkpoint().unwrap(), None);

        store
            .save_active_checkpoint("sess-1", "workout", r#"{"step":1}"#, 1000)
            .unwrap();
        assert_eq!(
            store.load_active_checkpoint().unwrap(),
            Some(("sess-1".into(), "workout".into(), r#"{"step":1}"#.into(), 1000))
        );

        // Overwrite keeps a single row (id = 1)
        store
            .save_active_checkpoint("sess-2", "stretch", r#"{"step":2}"#, 2000)
            .unwrap();
        assert_eq!(
            store.load_active_checkpoint().unwrap(),
            Some(("sess-2".into(), "stretch".into(), r#"{"step":2}"#.into(), 2000))
        );

        store.clear_active_checkpoint().unwrap();
        assert_eq!(store.load_active_checkpoint().unwrap(), None);
    }

    #[test]
    fn sets_from_abandoned_sessions_are_left_out_of_history() {
        let store = LocalStore::open_in_memory("pixel-9").unwrap();
        for (sid, status) in [("done", "completed"), ("dropped", "abandoned"), ("live", "active")] {
            store
                .conn
                .execute_batch(&format!(
                    "INSERT INTO workout_sessions (id, location_id, started_at, target_duration_min, recommended_split, chosen_split, include_warmup, include_plyo, include_cardio, include_stretch, status)
                     VALUES ('{sid}', 'loc-home', 1000, 45, 'push', 'push', 0, 0, 0, 0, '{status}');
                     INSERT INTO exercise_blocks (id, session_id, block_order, execution_mode, planned_exercise_id, rest_between_sets_sec)
                     VALUES ('blk-{sid}', '{sid}', 0, 'sequential', 'db-bench-press', 90);
                     INSERT INTO workout_sets (id, block_id, exercise_id, set_index, set_kind, actual_weight_lb, actual_reps, completed_at)
                     VALUES ('set-{sid}', 'blk-{sid}', 'db-bench-press', 0, 'working', 100, 10, 1500);"
                ))
                .unwrap();
        }
        let mut recent: Vec<String> =
            store.list_sets_since(0).unwrap().into_iter().map(|s| s.id).collect();
        recent.sort();
        assert_eq!(recent, ["set-done", "set-live"]);
        let mut all: Vec<String> =
            store.list_all_completed_sets().unwrap().into_iter().map(|s| s.id).collect();
        all.sort();
        assert_eq!(all, ["set-done", "set-live"]);
        let mut history: Vec<String> = store
            .list_exercise_history("db-bench-press", 10)
            .unwrap()
            .into_iter()
            .map(|e| e.set.id)
            .collect();
        history.sort();
        assert_eq!(history, ["set-done", "set-live"]);
    }

    #[test]
    fn delete_workout_session_cascades_blocks_and_sets_atomically() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();

        let mk_sess = |id: &str, started_at: i64| WorkoutSession {
            id: id.into(),
            location_id: "loc-home".into(),
            name: None,
            started_at,
            ended_at: Some(started_at + 2400),
            target_duration_min: 45,
            recommended_split: SplitKind::Lower,
            chosen_split: SplitKind::Upper,
            include_warmup: true,
            include_plyo: false,
            include_cardio: false,
            include_stretch: false,
            status: "completed".into(),
        };
        let mk_blk = |id: &str, sid: &str, order: u16, ex: &str| ExerciseBlock {
            id: id.into(),
            session_id: sid.into(),
            block_order: order,
            execution_mode: ExecutionMode::Sequential,
            group_label: None,
            group_slot: None,
            transition_sec: None,
            planned_exercise_id: ex.into(),
            cap_adaptation: None,
            tempo_cue: None,
            burst_target_count: None,
            block_time_cap_sec: None,
            rest_between_sets_sec: 120,
            intra_set_rest_sec: None,
        };
        let mk_set = |id: &str, bid: &str, ex: &str, idx: u16, kind: SetKind, ts: i64| WorkoutSet {
            id: id.into(),
            block_id: bid.into(),
            exercise_id: ex.into(),
            set_index: idx,
            set_kind: kind,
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
            actual_rest_sec: Some(120),
            completed_at: Some(ts),
        };

        store.upsert_workout_session(&mk_sess("sess-del", 1_000), 1_000).unwrap();
        store.upsert_exercise_block(&mk_blk("blk-del-1", "sess-del", 0, "db-bench-press"), 1_000).unwrap();
        store.upsert_exercise_block(&mk_blk("blk-del-2", "sess-del", 1, "one-arm-dumbbell-row"), 1_000).unwrap();
        store.upsert_workout_set(&mk_set("s-del-1", "blk-del-1", "db-bench-press", 0, SetKind::Working, 1_100), 1_100).unwrap();
        store.upsert_workout_set(&mk_set("s-del-2", "blk-del-1", "dumbbell-floor-press", 1, SetKind::Working, 1_200), 1_200).unwrap();
        store.upsert_workout_set(&mk_set("s-del-3", "blk-del-2", "one-arm-dumbbell-row", 0, SetKind::Working, 1_300), 1_300).unwrap();
        store.upsert_workout_set(&mk_set("s-del-4", "blk-del-2", "one-arm-dumbbell-row", 1, SetKind::Warmup, 1_250), 1_250).unwrap();

        // Keep an unrelated session to verify delete only touches target session
        store.upsert_workout_session(&mk_sess("sess-keep", 5_000), 5_000).unwrap();
        store.upsert_exercise_block(&mk_blk("blk-keep", "sess-keep", 0, "db-bench-press"), 5_000).unwrap();
        store.upsert_workout_set(&mk_set("s-keep-1", "blk-keep", "db-bench-press", 0, SetKind::Working, 5_100), 5_100).unwrap();

        // Verify get_session_detail returns blocks & sets in block_order, set_index order
        let (sess, blocks, sets) = store.get_session_detail("sess-del").unwrap().unwrap();
        assert_eq!(sess.id, "sess-del");
        assert_eq!(blocks.len(), 2);
        assert_eq!(sets.len(), 4);
        assert_eq!(sets[0].id, "s-del-1");
        assert_eq!(sets[1].id, "s-del-2");
        assert_eq!(sets[2].id, "s-del-3");

        // Verify set counts exclude warmup
        let counts = store.list_session_set_counts().unwrap();
        assert_eq!(counts.get("sess-del"), Some(&3));
        assert_eq!(counts.get("sess-keep"), Some(&1));

        assert_eq!(store.list_all_completed_sets().unwrap().len(), 5);

        // Delete target session atomically
        store.delete_workout_session("sess-del", 6_000).unwrap();

        assert!(store.get_session_detail("sess-del").unwrap().is_none());
        assert!(store.list_exercise_blocks("sess-del").unwrap().is_empty());
        assert!(store.list_sets_for_block("blk-del-1").unwrap().is_empty());
        assert!(store.list_sets_for_block("blk-del-2").unwrap().is_empty());

        // Unrelated session stays completely intact
        let kept = store.get_session_detail("sess-keep").unwrap().unwrap();
        assert_eq!(kept.1.len(), 1);
        assert_eq!(kept.2.len(), 1);
        assert_eq!(store.list_workout_sessions().unwrap().len(), 1);
        assert_eq!(store.list_all_completed_sets().unwrap().len(), 1);
    }

    fn log_session(store: &mut LocalStore, sid: &str, ts: i64) {
        store
            .upsert_workout_session(
                &WorkoutSession {
                    id: sid.into(),
                    location_id: "loc-home".into(),
                    name: None,
                    started_at: ts,
                    ended_at: Some(ts + 2400),
                    target_duration_min: 45,
                    recommended_split: SplitKind::Push,
                    chosen_split: SplitKind::Push,
                    include_warmup: true,
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: false,
                    status: "completed".into(),
                },
                ts,
            )
            .unwrap();
        store
            .upsert_exercise_block(
                &ExerciseBlock {
                    id: format!("{sid}-blk"),
                    session_id: sid.into(),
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
                    rest_between_sets_sec: 120,
                    intra_set_rest_sec: None,
                },
                ts,
            )
            .unwrap();
        for (idx, set_kind) in [SetKind::Working, SetKind::MyoMini, SetKind::Working]
            .into_iter()
            .enumerate()
        {
            store
                .upsert_workout_set(
                    &WorkoutSet {
                        id: format!("{sid}-set-{idx}"),
                        block_id: format!("{sid}-blk"),
                        exercise_id: "db-bench-press".into(),
                        set_index: idx as u16,
                        set_kind,
                        target_weight_lb: None,
                        target_reps_min: None,
                        target_reps_max: None,
                        target_rir: None,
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
                        actual_rest_sec: None,
                        completed_at: Some(ts + 60 * idx as i64),
                    },
                    ts,
                )
                .unwrap();
        }
    }

    /// Minimal stand-in for `UserLiftingDO`: appends ops, then returns everything after `last_seq`,
    /// including the caller's own ops.
    #[derive(Default)]
    struct FakeServer {
        log: Vec<SyncOp>,
    }

    impl FakeServer {
        fn sync(&mut self, store: &mut LocalStore, batch_limit: usize) {
            let last_seq = store.last_synced_seq().unwrap() as usize;
            let sent = store.pending_outbox(batch_limit).unwrap();
            self.log.extend(sent.iter().cloned());
            let latest = self.log.len() as i64;
            let ids: Vec<String> = sent.into_iter().map(|o| o.op_id).collect();
            store.mark_outbox_synced(&ids, latest).unwrap();
            store
                .apply_remote_ops(&self.log[last_seq..], latest)
                .unwrap();
        }
    }

    fn assert_session_gone(store: &LocalStore, sid: &str) {
        assert!(store.get_session_detail(sid).unwrap().is_none());
        assert!(store.list_exercise_blocks(sid).unwrap().is_empty());
        assert!(
            store
                .list_sets_for_block(&format!("{sid}-blk"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn deleted_session_is_removed_from_other_devices() {
        let mut server = FakeServer::default();
        let mut phone = LocalStore::open_in_memory("phone").unwrap();
        let mut tablet = LocalStore::open_in_memory("tablet").unwrap();
        log_session(&mut phone, "sess-del", 1_000);
        log_session(&mut phone, "sess-keep", 5_000);
        server.sync(&mut phone, 200);
        server.sync(&mut tablet, 200);
        assert_eq!(tablet.list_workout_sessions().unwrap().len(), 2);

        phone.delete_workout_session("sess-del", 9_000).unwrap();
        server.sync(&mut phone, 200);
        server.sync(&mut tablet, 200);

        for store in [&phone, &tablet] {
            assert_session_gone(store, "sess-del");
            // Myo-rep mini-bursts are stored, but don't count as sets
            assert_eq!(store.list_sets_for_block("sess-keep-blk").unwrap().len(), 3);
            assert_eq!(
                store.list_session_set_counts().unwrap().get("sess-keep"),
                Some(&2)
            );
        }

        // Deleting it again queues nothing
        phone.delete_workout_session("sess-del", 9_100).unwrap();
        assert!(phone.pending_outbox(10).unwrap().is_empty());
    }

    #[test]
    fn session_deleted_before_its_first_sync_does_not_come_back() {
        // Batches of 3 split the 5 upserts from the 5 deletes across several syncs, so the server
        // echoes the original save while the deletes are still waiting.
        for batch_limit in [200, 3] {
            let mut server = FakeServer::default();
            let mut phone = LocalStore::open_in_memory("phone").unwrap();
            let mut tablet = LocalStore::open_in_memory("tablet").unwrap();
            log_session(&mut phone, "sess-del", 1_000);
            phone.delete_workout_session("sess-del", 2_000).unwrap();

            while !phone.pending_outbox(1).unwrap().is_empty() {
                server.sync(&mut phone, batch_limit);
                assert_session_gone(&phone, "sess-del");
            }
            server.sync(&mut tablet, batch_limit);
            assert_session_gone(&tablet, "sess-del");
        }
    }

    #[test]
    fn session_deleted_while_a_sync_is_in_flight_stays_deleted() {
        let mut phone = LocalStore::open_in_memory("phone").unwrap();
        log_session(&mut phone, "sess-del", 1_000);
        let sent = phone.pending_outbox(200).unwrap();

        // The user deletes the session after the request left and before the response arrives
        phone.delete_workout_session("sess-del", 2_000).unwrap();
        let ids: Vec<String> = sent.iter().map(|o| o.op_id.clone()).collect();
        phone.mark_outbox_synced(&ids, sent.len() as i64).unwrap();
        phone.apply_remote_ops(&sent, sent.len() as i64).unwrap();

        assert_session_gone(&phone, "sess-del");
        assert!(
            phone
                .pending_outbox(200)
                .unwrap()
                .iter()
                .all(|op| op.action == "delete")
        );
    }

    #[test]
    fn exercise_preferences_crud_persists_and_clears_cleanly() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();
        assert!(store.list_exercise_preferences().unwrap().is_empty());

        store
            .set_exercise_preference("db-bench-press", Some(ExercisePreference::Favorite), 100)
            .unwrap();
        store
            .set_exercise_preference("bulgarian-split-squat", Some(ExercisePreference::Excluded), 101)
            .unwrap();
        store
            .set_exercise_preference("lateral-raise", Some(ExercisePreference::Disliked), 102)
            .unwrap();

        let prefs = store.list_exercise_preferences().unwrap();
        assert_eq!(prefs.len(), 3);
        assert_eq!(prefs.get("db-bench-press"), Some(&ExercisePreference::Favorite));
        assert_eq!(prefs.get("bulgarian-split-squat"), Some(&ExercisePreference::Excluded));
        assert_eq!(prefs.get("lateral-raise"), Some(&ExercisePreference::Disliked));

        // Update existing
        store
            .set_exercise_preference("db-bench-press", Some(ExercisePreference::Disliked), 105)
            .unwrap();
        assert_eq!(
            store.list_exercise_preferences().unwrap().get("db-bench-press"),
            Some(&ExercisePreference::Disliked)
        );

        // Clear back to neutral
        store
            .set_exercise_preference("db-bench-press", None, 106)
            .unwrap();
        let after = store.list_exercise_preferences().unwrap();
        assert_eq!(after.len(), 2);
        assert!(!after.contains_key("db-bench-press"));
    }

    #[test]
    fn reset_muscle_targets_to_defaults_restores_all_18_standard_targets() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();

        let custom_chest = MuscleTarget {
            muscle: MuscleGroup::Chest,
            weekly_min_sets: 12.0,
            weekly_target_sets: 22.0,
            priority_weight: 1.4,
            recovery_hours: 72.0,
            updated_at: 1000,
        };
        store.upsert_muscle_target(&custom_chest).unwrap();

        let reset = store.reset_muscle_targets_to_defaults(2000).unwrap();
        assert_eq!(reset.len(), MuscleGroup::ALL.len());

        let persisted = store.list_muscle_targets().unwrap();
        assert_eq!(persisted.len(), 18);
        for muscle in MuscleGroup::ALL {
            let expected = MuscleTarget::standard(muscle, 2000);
            let actual = persisted
                .iter()
                .find(|t| t.muscle == muscle)
                .expect("expected muscle row");
            assert_eq!(actual, &expected);
        }
    }

    #[test]
    fn rename_and_set_default_location_updates_sqlite_atomically() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();

        store
            .upsert_location(&Location {
                id: "loc-a".into(),
                name: "Home Gym".into(),
                kind: "home".into(),
                is_default: true,
                updated_at: 1000,
            })
            .unwrap();
        store
            .upsert_location(&Location {
                id: "loc-b".into(),
                name: "Commercial Gym".into(),
                kind: "commercial".into(),
                is_default: false,
                updated_at: 1001,
            })
            .unwrap();

        store
            .rename_location("loc-b", "Lifetime Fitness", 1050)
            .unwrap();
        store.set_default_location("loc-b", 1051).unwrap();

        let locs = store.list_locations().unwrap();
        assert_eq!(locs.len(), 2);
        // list_locations orders by is_default DESC, updated_at DESC
        assert_eq!(locs[0].id, "loc-b");
        assert_eq!(locs[0].name, "Lifetime Fitness");
        assert!(locs[0].is_default);
        assert_eq!(locs[0].updated_at, 1051);

        assert_eq!(locs[1].id, "loc-a");
        assert_eq!(locs[1].name, "Home Gym");
        assert!(!locs[1].is_default);

        // Every change is queued, including the one to the gym that stopped being the default.
        let queued: Vec<(String, bool)> = store
            .pending_outbox(10)
            .unwrap()
            .iter()
            .skip(2)
            .map(|op| serde_json::from_str::<Location>(&op.payload_json).unwrap())
            .map(|l| (l.name, l.is_default))
            .collect();
        assert_eq!(
            queued,
            [
                ("Lifetime Fitness".to_string(), false),
                ("Home Gym".to_string(), false),
                ("Lifetime Fitness".to_string(), true),
            ]
        );

        // Switching default back clears loc-b and sets loc-a cleanly
        store.set_default_location("loc-a", 1060).unwrap();
        let locs2 = store.list_locations().unwrap();
        let defaults: Vec<&Location> = locs2.iter().filter(|l| l.is_default).collect();
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0].id, "loc-a");
    }

    #[test]
    fn delete_workout_set_removes_row_from_sqlite() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();

        let mk_set = |id: &str, idx: u16| WorkoutSet {
            id: id.into(),
            block_id: "blk-del".into(),
            exercise_id: "db-bench-press".into(),
            set_index: idx,
            set_kind: SetKind::Working,
            target_weight_lb: Some(110.0),
            target_reps_min: Some(10),
            target_reps_max: Some(12),
            target_rir: Some(2.0),
            actual_weight_lb: Some(110.0),
            actual_reps: Some(12),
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
            completed_at: Some(2000 + idx as i64),
        };

        store.upsert_workout_set(&mk_set("set-a", 0), 2000).unwrap();
        store.upsert_workout_set(&mk_set("set-b", 1), 2001).unwrap();
        assert_eq!(store.list_sets_for_block("blk-del").unwrap().len(), 2);

        store.delete_workout_set("set-a", 2002).unwrap();
        let remaining = store.list_sets_for_block("blk-del").unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "set-b");
    }

    #[test]
    fn custom_exercises_round_trip_upsert_and_delete() {
        use anyset_domain::{
            AutoPickTier, ExerciseCategory, LoadDisplayMode, MovementPattern, MuscleContribution,
        };

        let mut store = LocalStore::open_in_memory("test-client").unwrap();
        assert!(store.list_custom_exercises().unwrap().is_empty());

        let mut spec = ExerciseSpec {
            id: "custom-pendulum-squat".into(),
            name: "Pendulum Squat".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::Squat,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "leg_press".into(),
            extra_equipment: vec![],
            muscles: vec![
                MuscleContribution {
                    muscle: MuscleGroup::Quads,
                    weight: 1.0,
                },
                MuscleContribution {
                    muscle: MuscleGroup::Glutes,
                    weight: 0.5,
                },
            ],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 1.0,
            warmup_eligible: true,
            instructions: vec!["Full depth.".into()],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };

        store.upsert_custom_exercise(&spec, 100).unwrap();
        let loaded = store.list_custom_exercises().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0], spec);

        spec.name = "Pendulum Squat v2".into();
        store.upsert_custom_exercise(&spec, 200).unwrap();
        let updated = store.list_custom_exercises().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].name, "Pendulum Squat v2");

        store.delete_custom_exercise("custom-pendulum-squat", 300).unwrap();
        assert!(store.list_custom_exercises().unwrap().is_empty());
    }

    #[test]
    fn custom_workouts_and_custom_exercises_sync_with_lww_local_last_used_and_unknown_entity_skip() {
        use anyset_domain::{
            CustomWorkoutBlock, CustomWorkoutLocation, CustomWorkoutSlot,
        };

        let mut phone = LocalStore::open_in_memory("phone-1").unwrap();
        let mut tablet = LocalStore::open_in_memory("tablet-1").unwrap();

        let cw = CustomWorkout {
            id: "cw-upper-a".into(),
            name: "Garage Upper A".into(),
            notes: Some("Fast session".into()),
            location: CustomWorkoutLocation::ActiveLocation,
            include_warmup: true,
            include_stretch: false,
            blocks: vec![CustomWorkoutBlock {
                id: "cwb-1".into(),
                execution_mode: ExecutionMode::Sequential,
                group_label: None,
                slots: vec![CustomWorkoutSlot {
                    exercise_id: "db-bench-press".into(),
                    target_weight_lb: Some(110.0),
                    target_reps_min: Some(8),
                    target_reps_max: Some(12),
                    target_rir: Some(2.0),
                }],
                sets: 3,
                rest_between_sets_sec: 120,
                block_time_cap_sec: None,
                work_interval_sec: None,
                intra_set_rest_sec: None,
                tempo_cue: None,
            }],
            created_at: 1000,
            updated_at: 1000,
            last_used_at: None,
        };

        phone.upsert_custom_workout(&cw).unwrap();
        // Touching last_used_at stays strictly local (no extra outbox op).
        phone.touch_custom_workout_last_used_local("cw-upper-a", 1500).unwrap();
        assert_eq!(phone.pending_outbox(50).unwrap().len(), 1);
        assert_eq!(
            phone.get_custom_workout("cw-upper-a").unwrap().unwrap().last_used_at,
            Some(1500)
        );

        let ops = phone.pending_outbox(50).unwrap();
        // Include an unknown future entity type in the same batch — must be skipped, not fail!
        let mut batch = ops.clone();
        batch.push(SyncOp::new(
            "future-client",
            "future_entity_v9",
            "upsert",
            r#"{"id":"x"}"#.into(),
            1600,
        ));

        let res = tablet.commit_sync_batch(&[], &batch, 10).unwrap();
        assert_eq!(res.applied_count, 1);
        assert_eq!(res.latest_seq, 10);
        let synced = tablet.get_custom_workout("cw-upper-a").unwrap().unwrap();
        assert_eq!(synced.name, "Garage Upper A");
        assert_eq!(synced.last_used_at, None);

        // Touch local last_used_at on tablet, then apply a newer remote edit -> local last_used_at preserved.
        tablet.touch_custom_workout_last_used_local("cw-upper-a", 1800).unwrap();
        let mut newer = cw.clone();
        newer.name = "Garage Upper A v2".into();
        newer.updated_at = 2000;
        let newer_op = phone.upsert_custom_workout(&newer).unwrap();
        tablet.apply_remote_ops(&[newer_op], 11).unwrap();
        let after_update = tablet.get_custom_workout("cw-upper-a").unwrap().unwrap();
        assert_eq!(after_update.name, "Garage Upper A v2");
        assert_eq!(after_update.last_used_at, Some(1800));

        // Stale remote op (older updated_at) must not overwrite newer edit.
        let stale_op = SyncOp::new(
            "old-device",
            "custom_workout",
            "upsert",
            serde_json::to_string(&cw).unwrap(),
            1000,
        );
        tablet.apply_remote_ops(&[stale_op], 12).unwrap();
        assert_eq!(
            tablet.get_custom_workout("cw-upper-a").unwrap().unwrap().name,
            "Garage Upper A v2"
        );

        // Pending local delete must not be resurrected by an incoming remote upsert.
        tablet.delete_custom_workout("cw-upper-a", 2500).unwrap();
        let concurrent_upsert = SyncOp::new(
            "phone-1",
            "custom_workout",
            "upsert",
            serde_json::to_string(&newer).unwrap(),
            2100,
        );
        tablet.apply_remote_ops(&[concurrent_upsert], 13).unwrap();
        assert!(tablet.get_custom_workout("cw-upper-a").unwrap().is_none());
    }

    #[test]
    fn malformed_op_is_set_aside_and_does_not_block_the_rest() {
        let mut store = LocalStore::open_in_memory("pixel-9").unwrap();
        let loc = Location {
            id: "loc-1".into(),
            name: "Home".into(),
            kind: "home".into(),
            is_default: true,
            updated_at: 100,
        };
        let sent = store.upsert_location(&loc).unwrap();
        let bad_op = SyncOp::new(
            "other",
            "location",
            "upsert",
            r#"{"missing_id":true}"#.into(),
            101,
        );
        let good_op = location_op("other", &Location { id: "loc-2".into(), ..loc }).unwrap();
        let res = store
            .commit_sync_batch(&[sent.op_id.clone()], &[bad_op.clone(), good_op], 99)
            .unwrap();
        assert_eq!((res.applied_count, res.unapplied_count), (1, 1));
        assert_eq!(store.last_synced_seq().unwrap(), 99);
        assert!(store.pending_outbox(10).unwrap().is_empty());
        assert_eq!(store.list_locations().unwrap().len(), 2);

        let unapplied = store.list_unapplied_ops().unwrap();
        assert_eq!(unapplied.len(), 1);
        assert_eq!(unapplied[0].0.op_id, bad_op.op_id);
        assert!(unapplied[0].1.contains("missing string field `id`"));
    }

    #[test]
    fn import_history_batch_is_idempotent_with_zero_duplicates() {
        let mut store = LocalStore::open_in_memory("test-client").unwrap();
        let sess = WorkoutSession {
            id: "imp-os-sess-1".into(),
            location_id: "loc-home".into(),
            name: Some("Imported Upper".into()),
            started_at: 1_795_000_000,
            ended_at: Some(1_795_002_700),
            target_duration_min: 45,
            recommended_split: SplitKind::Upper,
            chosen_split: SplitKind::Upper,
            include_warmup: false,
            include_plyo: false,
            include_cardio: false,
            include_stretch: false,
            status: "completed".into(),
        };
        let blk = ExerciseBlock {
            id: "imp-os-blk-1".into(),
            session_id: "imp-os-sess-1".into(),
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
            rest_between_sets_sec: 120,
            intra_set_rest_sec: None,
        };
        let sets = vec![
            WorkoutSet {
                id: "imp-os-set-1".into(),
                block_id: "imp-os-blk-1".into(),
                exercise_id: "db-bench-press".into(),
                set_index: 0,
                set_kind: SetKind::Working,
                target_weight_lb: Some(140.0),
                target_reps_min: Some(10),
                target_reps_max: Some(10),
                target_rir: Some(2.0),
                actual_weight_lb: Some(140.0),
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
                actual_rest_sec: None,
                completed_at: Some(1_795_000_100),
            },
            WorkoutSet {
                id: "imp-os-set-2".into(),
                block_id: "imp-os-blk-1".into(),
                exercise_id: "db-bench-press".into(),
                set_index: 1,
                set_kind: SetKind::Working,
                target_weight_lb: Some(140.0),
                target_reps_min: Some(9),
                target_reps_max: Some(9),
                target_rir: Some(1.0),
                actual_weight_lb: Some(140.0),
                actual_reps: Some(9),
                actual_rir: Some(1.0),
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
                completed_at: Some(1_795_000_250),
            },
        ];

        assert!(store
            .existing_set_ids(&["imp-os-set-1".into(), "imp-os-set-2".into()])
            .unwrap()
            .is_empty());

        let (ins1, skip1) = store.import_history_batch(&[sess.clone()], &[blk.clone()], &sets).unwrap();
        assert_eq!((ins1, skip1), (2, 0));
        let queued: Vec<String> =
            store.pending_outbox(10).unwrap().into_iter().map(|op| op.entity_type).collect();
        assert_eq!(
            queued,
            ["workout_session", "exercise_block", "workout_set", "workout_set"]
        );
        assert_eq!(store.list_all_completed_sets().unwrap().len(), 2);

        let existing = store
            .existing_set_ids(&["imp-os-set-1".into(), "imp-os-set-2".into(), "other".into()])
            .unwrap();
        assert_eq!(existing.len(), 2);
        assert!(existing.contains("imp-os-set-1"));
        assert!(existing.contains("imp-os-set-2"));

        let (ins2, skip2) = store.import_history_batch(&[sess], &[blk], &sets).unwrap();
        assert_eq!((ins2, skip2), (0, 2));
        assert_eq!(store.pending_outbox(10).unwrap().len(), 4, "a re-import queues nothing");
        assert_eq!(store.list_all_completed_sets().unwrap().len(), 2);
    }
}
