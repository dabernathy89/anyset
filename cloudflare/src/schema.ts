export type SqlRow = Record<string, string | number | ArrayBuffer | null>;

export type EntityType =
  | "location"
  | "location_equipment"
  | "muscle_target"
  | "workout_session"
  | "exercise_block"
  | "workout_set"
  | "custom_workout"
  | "custom_exercise";

export type OpAction = "upsert" | "delete";

export interface SyncOpRpc {
  op_id: string;
  client_id: string;
  entity_type: EntityType;
  action: OpAction;
  payload_json: string;
  created_at: number;
}

export interface SyncOpInput {
  op_id: string;
  client_id: string;
  entity_type: EntityType;
  action: OpAction;
  payload?: Record<string, unknown>;
  payload_json?: string;
  created_at: number;
}

export interface StoredSyncOpRpc extends SyncOpRpc {
  seq: number;
}

export interface SyncRequestRpc {
  client_id: string;
  last_seq: number;
  ops: SyncOpRpc[];
}

export interface SyncRequestHttp {
  client_id: string;
  last_seq: number;
  ops: SyncOpInput[];
}

export interface SyncResponse {
  accepted_count: number;
  deduped_count: number;
  latest_seq: number;
  new_ops: StoredSyncOpRpc[];
}

export interface SnapshotResponse {
  latest_seq: number;
  locations: SqlRow[];
  location_equipment: SqlRow[];
  muscle_targets: SqlRow[];
  workout_sessions: SqlRow[];
  exercise_blocks: SqlRow[];
  workout_sets: SqlRow[];
  custom_workouts: SqlRow[];
  custom_exercises: SqlRow[];
}

export interface ScanFrameInput {
  mime_type: "image/jpeg" | "image/png" | "image/webp";
  data_base64: string;
}

export interface VisionScanRequest {
  location_id?: string;
  frames: ScanFrameInput[];
  store_for_eval?: boolean;
}

export type ConfidenceTier = "auto_added" | "verify" | "not_seen";

export interface EquipmentDetection {
  equipment_id: string;
  label: string;
  category: "free_weights" | "racks_benches" | "cables_machines" | "cardio_conditioning" | "bands_accessories";
  probability: number;
  confidence: number;
  tier: ConfidenceTier;
}

export interface DumbbellCapEstimate {
  tier_id: string;
  estimated_max_per_hand_lb: number | null;
  confidence: number;
  prefill: boolean;
  probabilities: Record<string, number>;
}

export interface VisionScanResponse {
  model: string;
  latency_ms: number;
  frame_count: number;
  environment_class: {
    choice: string;
    confidence: number;
    probabilities: Record<string, number>;
  } | null;
  dumbbell_cap: DumbbellCapEstimate | null;
  auto_added: EquipmentDetection[];
  verify: EquipmentDetection[];
  not_seen: EquipmentDetection[];
}
