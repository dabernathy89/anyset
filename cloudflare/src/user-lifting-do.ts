import { DurableObject } from "cloudflare:workers";
import type {
  SnapshotResponse,
  StoredSyncOpRpc,
  SyncOpRpc,
  SyncRequestRpc,
  SyncResponse,
} from "./schema";

interface OpLogRow {
  [key: string]: SqlStorageValue;
  seq: number;
  op_id: string;
  client_id: string;
  entity_type: string;
  action: string;
  payload_json: string;
  created_at: number;
}

export class UserLiftingDO extends DurableObject<Env> {
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    ctx.blockConcurrencyWhile(async () => {
      this.initSchema();
    });
  }

  private initSchema(): void {
    const sql = this.ctx.storage.sql;
    sql.exec(`
      CREATE TABLE IF NOT EXISTS locations (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        kind TEXT NOT NULL,
        is_default INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS location_equipment (
        location_id TEXT NOT NULL,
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

      CREATE TABLE IF NOT EXISTS op_log (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        op_id TEXT UNIQUE NOT NULL,
        client_id TEXT NOT NULL,
        entity_type TEXT NOT NULL,
        action TEXT NOT NULL,
        payload_json TEXT NOT NULL,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS custom_workouts (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        payload_json TEXT NOT NULL,
        updated_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS custom_exercises (
        id TEXT PRIMARY KEY,
        spec_json TEXT NOT NULL,
        updated_at INTEGER NOT NULL
      );

      CREATE INDEX IF NOT EXISTS idx_workout_sets_block ON workout_sets(block_id);
      CREATE INDEX IF NOT EXISTS idx_workout_sets_exercise ON workout_sets(exercise_id);
      CREATE INDEX IF NOT EXISTS idx_exercise_blocks_session ON exercise_blocks(session_id);
      CREATE INDEX IF NOT EXISTS idx_custom_workouts_updated ON custom_workouts(updated_at DESC);
    `);

    const sessionCols = sql
      .exec<{ name: string }>("PRAGMA table_info(workout_sessions)")
      .toArray();
    if (!sessionCols.some((c) => c.name === "name")) {
      sql.exec("ALTER TABLE workout_sessions ADD COLUMN name TEXT");
    }
  }

  /**
   * Idempotently applies a batch of client outbox operations in a single SQLite
   * transaction and returns all operations sequenced after `req.last_seq`.
   */
  async syncOps(req: SyncRequestRpc): Promise<SyncResponse> {
    const sql = this.ctx.storage.sql;
    let accepted = 0;
    let deduped = 0;

    const result = this.ctx.storage.transactionSync(() => {
      for (const op of req.ops) {
        const existing = sql
          .exec<{ seq: number }>("SELECT seq FROM op_log WHERE op_id = ?", op.op_id)
          .toArray();

        if (existing.length > 0) {
          deduped++;
          continue;
        }

        sql.exec(
          `INSERT INTO op_log (op_id, client_id, entity_type, action, payload_json, created_at)
           VALUES (?, ?, ?, ?, ?, ?)`,
          op.op_id,
          op.client_id || req.client_id,
          op.entity_type,
          op.action,
          op.payload_json,
          op.created_at,
        );

        this.projectOp(op);
        accepted++;
      }

      const rows = sql
        .exec<OpLogRow>(
          `SELECT seq, op_id, client_id, entity_type, action, payload_json, created_at
           FROM op_log
           WHERE seq > ?
           ORDER BY seq ASC
           LIMIT 500`,
          req.last_seq,
        )
        .toArray();

      const maxRow = sql
        .exec<{ latest: number | null }>("SELECT MAX(seq) AS latest FROM op_log")
        .one();

      const newOps: StoredSyncOpRpc[] = rows.map((row) => ({
        seq: row.seq,
        op_id: row.op_id,
        client_id: row.client_id,
        entity_type: row.entity_type as SyncOpRpc["entity_type"],
        action: row.action as SyncOpRpc["action"],
        payload_json: row.payload_json,
        created_at: row.created_at,
      }));

      // When a pull hits the 500-op page cap, report the last seq actually included in
      // this page rather than global MAX(seq) so the client paginates without skipping ops.
      const pageLatestSeq =
        newOps.length === 500 ? newOps[newOps.length - 1]!.seq : (maxRow.latest ?? 0);

      return {
        accepted_count: accepted,
        deduped_count: deduped,
        latest_seq: pageLatestSeq,
        new_ops: newOps,
      };
    });

    return result;
  }

  /**
   * Returns a complete materialized snapshot for bootstrapping a fresh device.
   */
  async getSnapshot(): Promise<SnapshotResponse> {
    const sql = this.ctx.storage.sql;
    const latest = sql
      .exec<{ latest: number | null }>("SELECT MAX(seq) AS latest FROM op_log")
      .one().latest;

    return {
      latest_seq: latest ?? 0,
      locations: sql.exec("SELECT * FROM locations ORDER BY updated_at DESC").toArray(),
      location_equipment: sql
        .exec("SELECT * FROM location_equipment ORDER BY location_id, equipment_id")
        .toArray(),
      muscle_targets: sql.exec("SELECT * FROM muscle_targets ORDER BY muscle_id").toArray(),
      workout_sessions: sql
        .exec("SELECT * FROM workout_sessions ORDER BY started_at DESC")
        .toArray(),
      exercise_blocks: sql
        .exec("SELECT * FROM exercise_blocks ORDER BY session_id, block_order")
        .toArray(),
      workout_sets: sql
        .exec("SELECT * FROM workout_sets ORDER BY block_id, set_index")
        .toArray(),
      custom_workouts: sql
        .exec("SELECT * FROM custom_workouts ORDER BY updated_at DESC")
        .toArray(),
      custom_exercises: sql
        .exec("SELECT * FROM custom_exercises ORDER BY updated_at ASC, id ASC")
        .toArray(),
    };
  }

  private projectOp(op: SyncOpRpc): void {
    const sql = this.ctx.storage.sql;
    const p = JSON.parse(op.payload_json) as Record<string, unknown>;

    if (op.entity_type === "location") {
      if (op.action === "delete") {
        sql.exec("DELETE FROM locations WHERE id = ?", String(p.id));
        sql.exec("DELETE FROM location_equipment WHERE location_id = ?", String(p.id));
        return;
      }
      sql.exec(
        `INSERT OR REPLACE INTO locations (id, name, kind, is_default, updated_at)
         VALUES (?, ?, ?, ?, ?)`,
        String(p.id),
        String(p.name),
        String(p.kind ?? "custom"),
        Number(p.is_default ? 1 : 0),
        Number(p.updated_at ?? op.created_at),
      );
      return;
    }

    if (op.entity_type === "location_equipment") {
      if (op.action === "delete") {
        sql.exec(
          "DELETE FROM location_equipment WHERE location_id = ? AND equipment_id = ?",
          String(p.location_id),
          String(p.equipment_id),
        );
        return;
      }
      // Same rule as the app: equipment for a deleted location is ignored.
      const location = sql.exec("SELECT 1 FROM locations WHERE id = ?", String(p.location_id));
      if (location.toArray().length === 0) return;
      const constraintJson =
        typeof p.constraint_json === "string"
          ? p.constraint_json
          : JSON.stringify(p.constraint ?? {});
      sql.exec(
        `INSERT OR REPLACE INTO location_equipment
         (location_id, equipment_id, available, load_model, constraint_json, custom_photo_uri, notes, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
        String(p.location_id),
        String(p.equipment_id),
        Number(p.available === false ? 0 : 1),
        String(p.load_model ?? "station"),
        constraintJson,
        p.custom_photo_uri != null ? String(p.custom_photo_uri) : null,
        p.notes != null ? String(p.notes) : null,
        Number(p.updated_at ?? op.created_at),
      );
      return;
    }

    if (op.entity_type === "muscle_target") {
      if (op.action === "delete") {
        sql.exec("DELETE FROM muscle_targets WHERE muscle_id = ?", String(p.muscle_id));
        return;
      }
      sql.exec(
        `INSERT OR REPLACE INTO muscle_targets
         (muscle_id, weekly_min_sets, weekly_target_sets, priority_weight, recovery_hours, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)`,
        String(p.muscle_id),
        Number(p.weekly_min_sets ?? 6),
        Number(p.weekly_target_sets ?? 12),
        Number(p.priority_weight ?? 1.0),
        Number(p.recovery_hours ?? 48.0),
        Number(p.updated_at ?? op.created_at),
      );
      return;
    }

    if (op.entity_type === "workout_session") {
      if (op.action === "delete") {
        sql.exec("DELETE FROM workout_sessions WHERE id = ?", String(p.id));
        return;
      }
      sql.exec(
        `INSERT OR REPLACE INTO workout_sessions
         (id, location_id, name, started_at, ended_at, target_duration_min, recommended_split, chosen_split, include_warmup, include_plyo, include_cardio, include_stretch, status)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
        String(p.id),
        String(p.location_id),
        p.name != null ? String(p.name) : null,
        Number(p.started_at ?? op.created_at),
        p.ended_at != null ? Number(p.ended_at) : null,
        Number(p.target_duration_min ?? 45),
        String(p.recommended_split ?? "full_body"),
        String(p.chosen_split ?? p.recommended_split ?? "full_body"),
        Number(p.include_warmup === false ? 0 : 1),
        Number(p.include_plyo ? 1 : 0),
        Number(p.include_cardio ? 1 : 0),
        Number(p.include_stretch ? 1 : 0),
        String(p.status ?? "active"),
      );
      return;
    }

    if (op.entity_type === "exercise_block") {
      if (op.action === "delete") {
        sql.exec("DELETE FROM exercise_blocks WHERE id = ?", String(p.id));
        return;
      }
      sql.exec(
        `INSERT OR REPLACE INTO exercise_blocks
         (id, session_id, block_order, execution_mode, group_label, group_slot, transition_sec, planned_exercise_id, cap_adaptation_json, tempo_cue, burst_target_count, block_time_cap_sec, rest_between_sets_sec, intra_set_rest_sec)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
        String(p.id),
        String(p.session_id),
        Number(p.block_order ?? 0),
        String(p.execution_mode ?? "sequential"),
        p.group_label != null ? String(p.group_label) : null,
        p.group_slot != null ? Number(p.group_slot) : null,
        p.transition_sec != null ? Number(p.transition_sec) : null,
        String(p.planned_exercise_id),
        p.cap_adaptation_json != null ? String(p.cap_adaptation_json) : null,
        p.tempo_cue != null ? String(p.tempo_cue) : null,
        p.burst_target_count != null ? Number(p.burst_target_count) : null,
        p.block_time_cap_sec != null ? Number(p.block_time_cap_sec) : null,
        Number(p.rest_between_sets_sec ?? 90),
        p.intra_set_rest_sec != null ? Number(p.intra_set_rest_sec) : null,
      );
      return;
    }

    if (op.entity_type === "workout_set") {
      if (op.action === "delete") {
        sql.exec("DELETE FROM workout_sets WHERE id = ?", String(p.id));
        return;
      }
      sql.exec(
        `INSERT OR REPLACE INTO workout_sets
         (id, block_id, exercise_id, set_index, set_kind, target_weight_lb, target_reps_min, target_reps_max, target_rir, actual_weight_lb, actual_reps, actual_rir, target_distance_m, target_duration_sec, target_pace_sec_per_km, actual_distance_m, actual_duration_sec, actual_pace_sec_per_km, actual_watts, actual_calories, actual_rpe, actual_rest_sec, completed_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
        String(p.id),
        String(p.block_id),
        String(p.exercise_id),
        Number(p.set_index ?? 0),
        String(p.set_kind ?? "working"),
        numOrNull(p.target_weight_lb),
        numOrNull(p.target_reps_min),
        numOrNull(p.target_reps_max),
        numOrNull(p.target_rir),
        numOrNull(p.actual_weight_lb),
        numOrNull(p.actual_reps),
        numOrNull(p.actual_rir),
        numOrNull(p.target_distance_m),
        numOrNull(p.target_duration_sec),
        numOrNull(p.target_pace_sec_per_km),
        numOrNull(p.actual_distance_m),
        numOrNull(p.actual_duration_sec),
        numOrNull(p.actual_pace_sec_per_km),
        numOrNull(p.actual_watts),
        numOrNull(p.actual_calories),
        numOrNull(p.actual_rpe),
        numOrNull(p.actual_rest_sec),
        numOrNull(p.completed_at),
      );
      return;
    }

    if (op.entity_type === "custom_workout") {
      if (op.action === "delete") {
        sql.exec("DELETE FROM custom_workouts WHERE id = ?", String(p.id));
        return;
      }
      const id = String(p.id);
      const name = String(p.name ?? "Custom Workout");
      const updatedAt = Number(p.updated_at ?? op.created_at);
      const payloadJson =
        typeof p.payload_json === "string" ? p.payload_json : op.payload_json;
      sql.exec(
        `INSERT INTO custom_workouts (id, name, payload_json, updated_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           payload_json = excluded.payload_json,
           updated_at = excluded.updated_at
         WHERE excluded.updated_at >= custom_workouts.updated_at`,
        id,
        name,
        payloadJson,
        updatedAt,
      );
      return;
    }

    if (op.entity_type === "custom_exercise") {
      if (op.action === "delete") {
        sql.exec("DELETE FROM custom_exercises WHERE id = ?", String(p.id));
        return;
      }
      const id = String(p.id);
      const updatedAt = Number(p.updated_at ?? op.created_at);
      const specJson =
        typeof p.spec_json === "string"
          ? p.spec_json
          : JSON.stringify(p.spec ?? p);
      sql.exec(
        `INSERT INTO custom_exercises (id, spec_json, updated_at)
         VALUES (?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
           spec_json = excluded.spec_json,
           updated_at = excluded.updated_at
         WHERE excluded.updated_at >= custom_exercises.updated_at`,
        id,
        specJson,
        updatedAt,
      );
    }
  }
}

function numOrNull(v: unknown): number | null {
  return v === null || v === undefined ? null : Number(v);
}
