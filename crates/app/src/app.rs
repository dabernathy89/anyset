//! Core Anyset application state and actions wiring `anyset-catalog`, `anyset-engine`,
//! `anyset-storage`, and `anyset-openset` into Anomaly Rune.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

use anyset_android_bridge::{
    PlatformBridge, PlatformTimerAction, RestAlertMode, TimerKind, TimerNotificationSpec,
    default_platform_bridge, next_process_timer_id,
};
use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    AutoPickTier, BandSpec, CustomWorkout, CustomWorkoutLocation, EquipmentConstraint,
    ExerciseBlock, ExerciseCategory, ExercisePreference, ExerciseSpec, ExecutionMode,
    LoadDisplayMode, Location, LocationEquipment, MovementPattern, MuscleContribution, MuscleGroup,
    MuscleTarget, PreSetWarmupMode, SetKind, SplitKind, WorkoutSession, WorkoutSet,
    is_unconstrained_location,
};
use anyset_engine::{
    BlockRole, LoadBasis, PlanRequest, PlannedBlock, PlannedWorkout, PrescribedExercise,
    RecoverySnapshot, TrainingGoal, TrainingProfile,
    SwapCandidate, WarmupMobilityDrill, WarmupRampSet, assign_pre_set_warmups,
    automatic_tempo_for_exercise, compute_recovery, compute_slot_pre_set_warmups,
    display_to_total_load_opt, plan_workout, prescribe_exercise, prescribe_for_history,
    prescribe_unconstrained_for_history, rank_similar_swaps, rank_similar_swaps_unconstrained,
    retune_starting_guess,
};
use anyset_openset::{
    BuiltHistoryImportBatch, ParsedOpenSetHistory, build_history_import_batch, export_workout,
    import_workout_json, parse_openset_history_json,
};
use anyset_storage::LocalStore;
use anyset_sync::{
    SyncClient, SyncConfig, SyncError, SyncResponse, build_sync_request, commit_sync_response,
    needs_another_round,
};
use anyset_vision_bridge::{
    ScanEvalSummary, VisionClient, VisionError, VisionScanRequest, VisionScanResponse,
    encode_frame_bytes, evaluate_scan, sample_offline_scan,
};
use rune::{
    AppSpec, Haptic, HapticOutcome, ImpactStrength, PhotoFilter, PhotoPickerOptions, Share,
    TextEdit, Tx, Waker,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::assets::AssetLoader;
use crate::seed::{
    EQUIPMENT_CATALOG, HOME_LOC_ID, LocationPreset, default_equipment_item, ensure_seeded,
    load_catalog,
};
pub use crate::units::{
    DistanceUnit, UnitOverride, UnitPrefs, WeightUnit, display_step_in_unit, format_lb,
    round2 as round2_lb, step_canonical_lb_by_display_delta, step_in_display_unit, to_canonical_lb,
};
use crate::view;

pub const CTA_LOCK_MS: i64 = 600;

const FONT_DM_SANS: &[u8] = include_bytes!("../assets/fonts/DMSans-Variable.ttf");
const FONT_SPACE_MONO_REG: &[u8] = include_bytes!("../assets/fonts/SpaceMono-Regular.ttf");
const FONT_SPACE_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/SpaceMono-Bold.ttf");
const BUNDLED_FONTS: &[&[u8]] = &[FONT_DM_SANS, FONT_SPACE_MONO_REG, FONT_SPACE_MONO_BOLD];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Today,
    EquipmentManager,
    Warmup,
    Workout,
    Stretch,
    Summary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentFilterCategory {
    All,
    FreeWeights,
    RacksAndBenches,
    CablesAndMachines,
    CardioAndConditioning,
    BandsAndGear,
}

impl EquipmentFilterCategory {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::FreeWeights,
        Self::RacksAndBenches,
        Self::CablesAndMachines,
        Self::CardioAndConditioning,
        Self::BandsAndGear,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::FreeWeights => "Free Weights",
            Self::RacksAndBenches => "Racks & Bench",
            Self::CablesAndMachines => "Cables & Mach",
            Self::CardioAndConditioning => "Cardio & Cond",
            Self::BandsAndGear => "Bands & Gear",
        }
    }

    pub fn key_suffix(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::FreeWeights => "free",
            Self::RacksAndBenches => "racks",
            Self::CablesAndMachines => "cables",
            Self::CardioAndConditioning => "cardio",
            Self::BandsAndGear => "bands",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveScreenKind {
    Warmup,
    #[default]
    Workout,
    Stretch,
}

impl ActiveScreenKind {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Warmup => "warmup",
            Self::Workout => "workout",
            Self::Stretch => "stretch",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag {
            "warmup" => Self::Warmup,
            "stretch" => Self::Stretch,
            _ => Self::Workout,
        }
    }

    pub fn from_screen(screen: Screen) -> Option<Self> {
        match screen {
            Screen::Warmup => Some(Self::Warmup),
            Screen::Workout => Some(Self::Workout),
            Screen::Stretch => Some(Self::Stretch),
            _ => None,
        }
    }

    pub fn to_screen(self) -> Screen {
        match self {
            Self::Warmup => Screen::Warmup,
            Self::Workout => Screen::Workout,
            Self::Stretch => Screen::Stretch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkoutPhase {
    WarmupSet,
    ActiveSet,
    LongRest,
    ShortPause,
}

pub const SPECIALIZATION_PRIORITY: f32 = 1.4;
pub const MAX_SPECIALIZED_MUSCLES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuscleSheetTab {
    Readiness,
    Targets,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoReturn {
    None,
    History,
    Catalog,
    Lookahead,
    Swap { block_idx: usize, slot_idx: usize },
    AddExercise(AddExerciseTarget),
    CustomBuilder,
    CustomBlockEditor { block_idx: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustomEditorReturn {
    Catalog,
    AddExercise(AddExerciseTarget),
    HistoryImport { raw_name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustomBuilderReturn {
    Today,
    CustomWorkouts,
    SessionDetail { session_id: String },
    Summary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddExerciseTarget {
    TodayPlan,
    ActiveWorkout,
    CustomBuilder,
    CustomBuilderSupersetPartner(usize),
    CustomBuilderReplaceSlot(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryTab {
    Sessions,
    ExercisePrs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryPrSort {
    Recent,
    BestE1rm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryImportStep {
    Source,
    Mapping,
    Preview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    LocationPicker,
    NewLocation,
    AddEquipment,
    EquipmentEditor {
        equipment_id: String,
    },
    EditWeightIncrement {
        equipment_id: String,
    },
    VisionScan,
    History,
    ExerciseCatalog,
    CustomExerciseEditor {
        editing_id: Option<String>,
        return_to: CustomEditorReturn,
    },
    ConfirmDeleteCustomExercise {
        exercise_id: String,
    },
    TrainingPlan,
    MuscleReadiness {
        tab: MuscleSheetTab,
    },
    SessionDetail {
        session_id: String,
    },
    ConfirmDeleteSession {
        session_id: String,
    },
    ImportOpenSet,
    ImportHistory {
        step: HistoryImportStep,
    },
    CustomWorkouts,
    CustomWorkoutBuilder,
    CustomBlockEditor {
        block_idx: usize,
    },
    ConfirmDeleteCustomWorkout {
        workout_id: String,
    },
    ConfirmDiscardCustomDraft,
    Info {
        exercise_id: String,
        block_idx: Option<usize>,
        slot_idx: Option<usize>,
        return_to: InfoReturn,
    },
    Swap { block_idx: usize, slot_idx: usize },
    EditLoggedSet {
        block_idx: usize,
        set_id: String,
    },
    AddExercisePicker { target: AddExerciseTarget },
    Lookahead,
    ConfirmEndWorkout,
    ConfirmDiscardWorkout,
    RirHelp,
    Settings,
}

#[derive(Debug, Clone)]
pub struct ExerciseHistorySession {
    pub completed_at: i64,
    pub location_name: Option<String>,
    pub sets: Vec<WorkoutSet>,
}

#[derive(Debug, Clone)]
pub struct ExerciseHistorySummary {
    pub best_e1rm_lb: Option<f32>,
    pub total_logged_sets: usize,
    pub sessions: Vec<ExerciseHistorySession>,
    pub trend: Option<anyset_engine::ExerciseTrendSummary>,
}

#[derive(Debug, Clone)]
pub enum VisionScanState {
    Idle,
    Scanning { frame_count: usize },
    Review {
        response: VisionScanResponse,
        selected_ids: HashSet<String>,
        apply_db_cap: bool,
        db_cap_lb: f32,
    },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncStatus {
    Idle,
    Syncing,
    /// `unapplied` counts pulled changes that were set aside because they could not be applied.
    Synced { pushed: usize, pulled: usize, unapplied: usize, seq: i64 },
    Error(String),
}

/// Totals across the round trips of one sync.
#[derive(Debug, Clone, Copy, Default)]
pub struct SyncTotals {
    pub pushed: usize,
    pub pulled: usize,
    pub unapplied: usize,
}

pub struct SyncJobOutcome {
    pub sent_ids: Vec<String>,
    pub result: Result<SyncResponse, SyncError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErgMetricAxis {
    Distance,
    Calories,
    Watts,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggedRow {
    pub set_id: String,
    pub set_number: u16,
    pub exercise_id: String,
    pub exercise_name: String,
    pub display_weight_lb: f32,
    pub total_weight_lb: f32,
    pub reps: u16,
    pub rir: f32,
    pub is_myo_mini: bool,
    pub distance_m: Option<f32>,
    pub duration_sec: Option<f32>,
    pub watts: Option<f32>,
    pub calories: Option<f32>,
    pub rpe: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveBlock {
    pub block_id: String,
    pub execution_mode: ExecutionMode,
    pub role: BlockRole,
    pub group_label: Option<String>,
    pub slots: Vec<PrescribedExercise>,
    pub total_rounds: u8,
    pub current_round: u8,
    pub active_slot: usize,
    pub rest_between_sets_sec: u16,
    /// Per-slot warm-up set progress (only applies on Round 1 before working sets).
    #[serde(default)]
    pub slot_warmup_idx: Vec<usize>,
    /// Per-slot session-only unit overrides (falls back to global `State::units` when unset).
    #[serde(default)]
    pub slot_unit_overrides: Vec<UnitOverride>,
    pub block_time_cap_sec: Option<u32>,
    pub work_interval_sec: Option<u16>,
    pub logged_sets: Vec<LoggedRow>,
    pub completed: bool,
}

impl ActiveBlock {
    /// Returns `(warmup_idx, total_warmups, &WarmupRampSet)` when the current slot still has
    /// pre-set warm-up sets remaining before its opening working set.
    pub fn current_warmup_set(&self) -> Option<(usize, usize, &WarmupRampSet)> {
        if self.current_round != 1 {
            return None;
        }
        let slot = self.slots.get(self.active_slot)?;
        let idx = self
            .slot_warmup_idx
            .get(self.active_slot)
            .copied()
            .unwrap_or(0);
        slot.warmup_sets
            .get(idx)
            .map(|w| (idx, slot.warmup_sets.len(), w))
    }

    pub fn remaining_warmup_sets(&self) -> usize {
        if self.completed || self.current_round != 1 {
            return 0;
        }
        self.slots
            .iter()
            .enumerate()
            .map(|(idx, sl)| {
                let done = self.slot_warmup_idx.get(idx).copied().unwrap_or(0);
                sl.warmup_sets.len().saturating_sub(done)
            })
            .sum()
    }

    pub fn slot_unit_override(&self, slot_idx: usize) -> UnitOverride {
        self.slot_unit_overrides
            .get(slot_idx)
            .copied()
            .unwrap_or_default()
    }
}

/// An unfinished workout left alone this long is treated as abandoned-until-resumed: its running
/// clocks are meaningless, so resuming restarts them and finishing dates it to the last set.
pub const STALE_WORKOUT_IDLE_MS: i64 = 3 * 3600 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveWorkout {
    pub session_id: String,
    pub location_id: String,
    pub split_kind: SplitKind,
    pub recommended_split: SplitKind,
    pub target_duration_min: u16,
    pub last_active_screen: ActiveScreenKind,
    pub started_at_ms: i64,
    pub phase: WorkoutPhase,
    pub warmup_drills: Vec<WarmupMobilityDrill>,
    pub warmup_drill_idx: usize,
    pub warmup_ramp: Vec<WarmupRampSet>,
    pub warmup_idx: usize,
    #[serde(default)]
    pub include_pre_set_warmups: bool,
    #[serde(default)]
    pub pre_set_warmup_mode: PreSetWarmupMode,
    pub blocks: Vec<ActiveBlock>,
    pub block_idx: usize,
    pub stretch_ids: Vec<String>,
    pub stretch_idx: usize,
    pub stretch_side: u8,
    pub stretch_started_at_ms: Option<i64>,
    pub stretch_alert_fired: bool,
    // Current live input steppers
    pub input_weight_lb: f32,
    pub input_reps: u16,
    pub input_rir: f32,
    pub max_display_weight_lb: Option<f32>,
    pub weight_step_lb: f32,
    // Phase 5: Conditioning / Cardio live stopwatch & multi-axis metrics
    pub station_started_at_ms: i64,
    pub input_distance_m: f32,
    pub distance_step_m: f32,
    pub input_rpe: f32,
    pub erg_metric_axis: ErgMetricAxis,
    pub input_calories: f32,
    pub input_watts: f32,
    pub emom_last_rollover_min: u32,
    pub amrap_cap_alert_fired: bool,
    pub interval_work_alert_fired: bool,
    pub hands_free_myo_reps: bool,
    // Wall-clock rest / short-pause timers (doze/sleep proof)
    pub rest_started_at_ms: i64,
    pub rest_duration_sec: i32,
    /// When Long Rest auto-advances at 0:00, records the deadline timestamp so the
    /// Active Set session bar displays bone-white overrun (`+0:12`) until the set is logged.
    pub rest_overrun_since_ms: Option<i64>,
    pub timer_id: u64,
    pub rest_alert_fired: bool,
    pub short_pause_burst: u8,
    pub last_logged_set_id: Option<String>,
    pub last_logged_block_idx: Option<usize>,
    // Anti-accidental-double-tap 600ms lock
    pub cta_lock_until_ms: i64,
    // Persisted session summary data
    pub all_session_sets: Vec<WorkoutSet>,
    pub openset_preview: Option<String>,
    /// Set once the workout is finished, so Summary stops counting.
    #[serde(default)]
    pub ended_at_ms: Option<i64>,
    /// Optional human-readable workout title (e.g., custom workout template name).
    #[serde(default)]
    pub custom_workout_name: Option<String>,
    /// Optional source `CustomWorkout.id` when launched from a saved template.
    #[serde(default)]
    pub custom_workout_id: Option<String>,
}

impl ActiveWorkout {
    fn last_logged_ms(&self) -> i64 {
        self.all_session_sets
            .iter()
            .filter_map(|s| s.completed_at)
            .max()
            .map_or(self.started_at_ms, |sec| (sec * 1000).max(self.started_at_ms))
    }

    pub fn last_activity_ms(&self) -> i64 {
        self.last_logged_ms()
            .max(self.station_started_at_ms)
            .max(self.stretch_started_at_ms.unwrap_or(0))
    }

    pub fn is_stale(&self, now_ms: i64) -> bool {
        now_ms - self.last_activity_ms() >= STALE_WORKOUT_IDLE_MS
    }

    /// When the workout ended if it is closed now. One forgotten for hours or days ended at its
    /// last logged set, not when the user got around to closing it.
    pub fn end_ms_if_closed_at(&self, now_ms: i64) -> i64 {
        let last_logged = self.last_logged_ms();
        if now_ms - last_logged >= STALE_WORKOUT_IDLE_MS {
            last_logged
        } else {
            now_ms
        }
    }
}

pub struct State {
    pub catalog: ExerciseCatalog,
    pub assets: AssetLoader,
    pub store: LocalStore,
    pub screen: Screen,
    pub overlay: Overlay,
    pub locations: Vec<Location>,
    pub active_location_id: String,
    pub location_equipment: Vec<LocationEquipment>,
    pub muscle_targets: Vec<MuscleTarget>,
    pub history: Vec<WorkoutSet>,
    pub recovery: RecoverySnapshot,
    // Today launchpad preferences
    pub target_duration_min: u16,
    pub split_override: Option<SplitKind>,
    pub include_warmup: bool,
    /// Global default for per-lift / per-pattern pre-set warm-ups (persisted in Settings).
    pub default_pre_set_warmups: bool,
    /// Global default mode for pre-set warm-ups (persisted in Settings).
    pub default_pre_set_warmup_mode: PreSetWarmupMode,
    /// Per-workout toggle for pre-set warm-ups (initialized from `default_pre_set_warmups`).
    pub include_pre_set_warmups: bool,
    /// Per-workout mode for pre-set warm-ups (initialized from `default_pre_set_warmup_mode`).
    pub pre_set_warmup_mode: PreSetWarmupMode,
    pub include_plyo: bool,
    pub include_cardio: bool,
    pub include_stretch: bool,
    pub allow_supersets: bool,
    pub default_target_rir: f32,
    pub rest_auto_advance: bool,
    pub rest_duration_scale: f32,
    pub default_hands_free_myo_reps: bool,
    pub reacclimation_dismissed: bool,
    pub bypass_reacclimation: bool,
    pub plan: PlannedWorkout,
    /// Exercises the user added to Today's plan, in order. `recompute_plan` re-appends them as the
    /// last blocks of `plan`, so plan rebuilds keep them. Cleared once a workout starts with them.
    pub added_plan_exercise_ids: Vec<String>,
    // Active workout (when in Warmup / Workout / Stretch / Summary, or paused on Today)
    pub active: Option<ActiveWorkout>,
    pub active_recovered: bool,
    // Equipment manager & custom location scratch inputs
    pub new_band_lb: f32,
    pub new_location_name: TextEdit,
    pub new_location_preset: LocationPreset,
    pub eq_search: TextEdit,
    pub eq_category: EquipmentFilterCategory,
    pub add_eq_search: TextEdit,
    pub add_eq_category: EquipmentFilterCategory,
    pub renaming_location_id: Option<String>,
    pub rename_location_input: TextEdit,
    pub increment_input: TextEdit,
    pub pin_input: TextEdit,
    pub increment_error: Option<String>,
    // In-workout Edit Logged Set bottom-sheet scratch fields
    pub edit_set_weight_lb: f32,
    pub edit_set_reps: u16,
    pub edit_set_rir: f32,
    pub edit_set_step_lb: f32,
    pub edit_set_max_lb: Option<f32>,
    pub eq_discrete_input: TextEdit,
    pub eq_expanded_band_id: Option<String>,
    pub eq_editor_feedback: Option<String>,
    pub eq_show_plate_inventory: bool,
    pub muscle_editor_note: Option<String>,
    pub expanded_muscle_targets: HashSet<MuscleGroup>,
    // Clock anchor used when initializing outside a view frame
    pub now_ms: i64,
    // Phase 3: Persistent storage label, background Cloudflare Worker sync & OpenSet share status
    pub db_label: String,
    pub sync_config: SyncConfig,
    pub sync_url_input: TextEdit,
    pub sync_user_input: TextEdit,
    pub sync_token_input: TextEdit,
    pub sync_status: SyncStatus,
    pub waker: Option<Waker>,
    pub sync_rx: Option<mpsc::Receiver<SyncJobOutcome>>,
    pub sync_totals: SyncTotals,
    pub last_openset_export: Option<String>,
    pub share_feedback: Option<String>,
    // Phase 4: Gym Vision Equipment Scanner (Native Photo Picker -> Gemini Decision 2)
    pub vision_state: VisionScanState,
    pub vision_store_for_eval: bool,
    pub vision_rx: Option<mpsc::Receiver<Result<VisionScanResponse, VisionError>>>,
    pub last_vision_eval: Option<ScanEvalSummary>,
    // Phase 5: OpenSet v1 JSON importer state (single-workout template + multi-session history wizard)
    pub openset_import_input: TextEdit,
    pub openset_import_error: Option<String>,
    pub history_import_input: TextEdit,
    pub history_import_error: Option<String>,
    pub history_import_parsed: Option<ParsedOpenSetHistory>,
    pub history_import_overrides: HashMap<String, Option<String>>,
    pub history_import_show_exact: bool,
    pub history_import_result: Option<String>,
    // Add-exercise picker scratch search & filters
    pub add_exercise_search: TextEdit,
    pub add_exercise_available_only: bool,
    pub add_exercise_category: Option<ExerciseCategory>,
    // Native Android background timer service, completion alerts, and keep-screen-on state
    pub platform: Box<dyn PlatformBridge>,
    pub rest_alert_mode: RestAlertMode,
    pub keep_screen_on: bool,
    pub units: UnitPrefs,
    pub stretch_hold_sec: i32,
    pub stretch_auto_advance: bool,
    last_keep_screen_on_applied: Option<bool>,
    // Exercise Catalog Browser & Custom Exercise Editor state
    pub catalog_search: TextEdit,
    pub catalog_available_only: bool,
    pub catalog_category: Option<ExerciseCategory>,
    pub catalog_muscle_filter: Option<MuscleGroup>,
    pub catalog_pattern_filter: Option<MovementPattern>,
    pub catalog_filters_expanded: bool,
    pub custom_ex_name: TextEdit,
    pub custom_ex_notes: TextEdit,
    pub custom_ex_category: ExerciseCategory,
    pub custom_ex_pattern: MovementPattern,
    pub custom_ex_primary_muscle: Option<MuscleGroup>,
    pub custom_ex_secondary_muscles: HashSet<MuscleGroup>,
    pub custom_ex_secondary_expanded: bool,
    pub custom_ex_equipment: String,
    pub custom_ex_load_display: LoadDisplayMode,
    pub custom_ex_error: Option<String>,
    pub custom_ex_more_patterns_expanded: bool,
    // History tab, PR search, and PR sort state
    pub history_tab: HistoryTab,
    pub history_pr_search: TextEdit,
    pub history_pr_sort: HistoryPrSort,
    #[cfg(target_os = "ios")]
    last_keep_awake_sent: bool,
    // Issue #19: Exercise preferences, opt-in advanced auto-picks, and swap mode
    pub exercise_preferences: HashMap<String, ExercisePreference>,
    pub include_advanced_lifts: bool,
    pub show_high_rep_tempo_cues: bool,
    /// Optional training days and goal, used to recommend a split.
    pub training_profile: TrainingProfile,
    pub swap_prefer_mode: bool,
    pub show_pre_set_warmup_style_info: bool,
    // Custom Workouts library & builder draft state
    pub custom_workouts: Vec<CustomWorkout>,
    pub cw_draft: CustomWorkout,
    pub cw_draft_name: TextEdit,
    pub cw_draft_editing_id: Option<String>,
    pub cw_draft_dirty: bool,
    pub cw_draft_return_to: CustomBuilderReturn,
    pub cw_feedback: Option<String>,
}

/// High enough that an exercise's all-time best is never cut off, as it was at 200 sets.
const EXERCISE_HISTORY_LIMIT: usize = 20_000;

fn system_now_ms() -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        let ms = js_sys::Date::now();
        if ms.is_finite() && ms > 0.0 {
            ms as i64
        } else {
            1_798_500_000_000
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(1_798_500_000_000)
    }
}

/// Sync client id stamped on ops recorded by this install.
#[cfg(target_arch = "wasm32")]
const PRIMARY_CLIENT_ID: &str = "web-primary";
#[cfg(target_os = "ios")]
const PRIMARY_CLIENT_ID: &str = "ios-primary";
#[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
const PRIMARY_CLIENT_ID: &str = "android-primary";

#[cfg(not(target_arch = "wasm32"))]
fn default_db_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ANYSET_DB_PATH") {
        return Some(PathBuf::from(p));
    }
    #[cfg(target_os = "android")]
    {
        for dir in [
            "/data/user/0/app.anyset.android/files",
            "/data/data/app.anyset.android/files",
        ] {
            let p = PathBuf::from(dir);
            if p.exists() || std::fs::create_dir_all(&p).is_ok() {
                return Some(p.join("anyset.sqlite"));
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        // On iOS `HOME` is the app's sandbox container, whose root is read-only on devices.
        #[cfg(target_os = "ios")]
        let dir = PathBuf::from(home).join("Library/Application Support/anyset");
        #[cfg(not(target_os = "ios"))]
        let dir = PathBuf::from(home).join(".local/share/anyset");
        if std::fs::create_dir_all(&dir).is_ok() {
            return Some(dir.join("anyset.sqlite"));
        }
    }
    None
}

/// Database path shown in Settings. The iOS sandbox container prefix is long and meaningless to
/// the user, so it is dropped there.
#[cfg(not(target_arch = "wasm32"))]
fn db_display_path(path: &Path) -> &Path {
    #[cfg(target_os = "ios")]
    if let Some(relative) =
        std::env::var_os("HOME").and_then(|home| path.strip_prefix(home).ok())
    {
        return relative;
    }
    path
}

impl State {
    pub fn new_live() -> Self {
        let now_ms = system_now_ms();
        #[cfg(target_arch = "wasm32")]
        {
            let store = LocalStore::open(Path::new("anyset:store:v1"), PRIMARY_CLIENT_ID)
                .unwrap_or_else(|_| {
                    LocalStore::open_in_memory(PRIMARY_CLIENT_ID).expect("web store")
                });
            return Self::from_store_with_label(
                load_catalog(),
                store,
                now_ms,
                "Browser Storage (Offline PWA)".into(),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (store, db_label) = match default_db_path() {
                Some(p) => match LocalStore::open(&p, PRIMARY_CLIENT_ID) {
                    Ok(s) => (s, format!("SQLite ({})", db_display_path(&p).display())),
                    Err(_) => (
                        LocalStore::open_in_memory(PRIMARY_CLIENT_ID).expect("sqlite memory"),
                        "In-memory fallback".into(),
                    ),
                },
                None => (
                    LocalStore::open_in_memory(PRIMARY_CLIENT_ID).expect("sqlite memory"),
                    "In-memory fallback".into(),
                ),
            };
            Self::from_store_with_label(load_catalog(), store, now_ms, db_label)
        }
    }

    pub fn new_in_memory(now_ms: i64) -> Self {
        Self::new_in_memory_with_platform(now_ms, default_platform_bridge())
    }

    pub fn new_in_memory_with_platform(now_ms: i64, platform: Box<dyn PlatformBridge>) -> Self {
        let mut store = LocalStore::open_in_memory("test-device").expect("sqlite memory");
        let _ = store.set_setting("sync_url", "");
        Self::from_store_with_label_and_platform(
            load_catalog(),
            store,
            now_ms,
            "In-memory test".into(),
            platform,
        )
    }

    pub fn from_store_with_label(
        catalog: ExerciseCatalog,
        store: LocalStore,
        now_ms: i64,
        db_label: String,
    ) -> Self {
        Self::from_store_with_label_and_platform(
            catalog,
            store,
            now_ms,
            db_label,
            default_platform_bridge(),
        )
    }

    pub fn from_store_with_label_and_platform(
        mut catalog: ExerciseCatalog,
        mut store: LocalStore,
        now_ms: i64,
        db_label: String,
        platform: Box<dyn PlatformBridge>,
    ) -> Self {
        let now_sec = now_ms / 1000;
        ensure_seeded(&mut store, now_sec);
        let custom_exercises = store.list_custom_exercises().unwrap_or_default();
        catalog.merge_custom_exercises(custom_exercises);

        let rest_alert_mode = store
            .get_setting("rest_alert_mode")
            .ok()
            .flatten()
            .map(|raw| RestAlertMode::from_setting_str(&raw))
            .unwrap_or_default();
        let keep_screen_on = store
            .get_setting("keep_screen_on")
            .ok()
            .flatten()
            .map(|raw| raw.trim() != "0" && !raw.trim().eq_ignore_ascii_case("false"))
            .unwrap_or(true);
        let weight_unit = store
            .get_setting("weight_unit")
            .ok()
            .flatten()
            .map(|raw| WeightUnit::from_setting_str(&raw))
            .unwrap_or_default();
        let distance_unit = store
            .get_setting("distance_unit")
            .ok()
            .flatten()
            .map(|raw| DistanceUnit::from_setting_str(&raw))
            .unwrap_or_default();
        let units = UnitPrefs {
            weight: weight_unit,
            distance: distance_unit,
        };
        let stretch_hold_sec = store
            .get_setting("stretch_hold_sec")
            .ok()
            .flatten()
            .and_then(|raw| raw.trim().parse::<i32>().ok())
            .map(|v| if v >= 45 { 45 } else { 30 })
            .unwrap_or(30);
        let stretch_auto_advance = store
            .get_setting("stretch_auto_advance")
            .ok()
            .flatten()
            .map(|raw| raw.trim() != "0" && !raw.trim().eq_ignore_ascii_case("false"))
            .unwrap_or(true);

        let base_url = store
            .get_setting("sync_url")
            .ok()
            .flatten()
            .or_else(|| std::env::var("ANYSET_API_URL").ok())
            .unwrap_or_else(|| option_env!("ANYSET_DEFAULT_API_URL").unwrap_or("").into());
        let user_id = store
            .get_setting("sync_user_id")
            .ok()
            .flatten()
            .or_else(|| std::env::var("ANYSET_USER_ID").ok())
            .unwrap_or_else(|| "default-user".into());
        let auth_token = store
            .get_setting("sync_auth_token")
            .ok()
            .flatten()
            .or_else(|| std::env::var("ANYSET_AUTH_TOKEN").ok())
            .filter(|s| !s.trim().is_empty());

        let mut sync_config = SyncConfig::new(base_url, user_id);
        if let Some(tok) = auth_token {
            sync_config = sync_config.with_auth_token(tok);
        }
        if sync_config.is_configured() {
            let _ = store.adopt_sync_target(&sync_config.target());
        }

        let locations = store.list_locations().unwrap_or_default();
        let active_location_id = locations
            .iter()
            .find(|l| l.is_default)
            .or_else(|| locations.first())
            .map(|l| l.id.clone())
            .unwrap_or_else(|| HOME_LOC_ID.into());

        // Attempt cold-launch crash recovery of any in-progress workout before computing Today's plan.
        let mut recovered_active: Option<ActiveWorkout> = None;
        let mut active_recovered = false;
        let checkpoint_opt = store.load_active_checkpoint().ok().flatten();
        let all_sessions = store.list_workout_sessions().unwrap_or_default();

        if let Some((cp_session_id, cp_screen_tag, cp_json, _cp_updated_at)) = checkpoint_opt {
            let matching_active_session = all_sessions
                .iter()
                .find(|s| s.id == cp_session_id && s.status == "active");
            if let Some(session) = matching_active_session {
                let eq_for_session = if is_unconstrained_location(&session.location_id) {
                    Vec::new()
                } else {
                    store
                        .list_location_equipment(&session.location_id)
                        .unwrap_or_default()
                };
                if let Ok(mut active) = serde_json::from_str::<ActiveWorkout>(&cp_json) {
                    active.last_active_screen = ActiveScreenKind::from_tag(&cp_screen_tag);
                    if active.custom_workout_name.is_none() {
                        active.custom_workout_name = session.name.clone();
                    }
                    reconcile_active_workout_from_store(
                        &catalog,
                        &eq_for_session,
                        &store,
                        &mut active,
                        now_ms,
                    );
                    recovered_active = Some(active);
                } else {
                    // Written by a different app version: rebuild what we can from the logged sets.
                    // Sessions without a checkpoint are never resumed. They may be running on another
                    // synced device, or predate checkpoints and be months old.
                    recovered_active = build_fallback_active_workout(
                        &catalog,
                        &eq_for_session,
                        &store,
                        session,
                    );
                }
                active_recovered = recovered_active.is_some();
            } else {
                // Checkpoint refers to a completed/abandoned/missing session — clean it up.
                let _ = store.clear_active_checkpoint();
            }
        }

        let custom_workouts = store.list_custom_workouts().unwrap_or_default();

        let location_equipment = store
            .list_location_equipment(&active_location_id)
            .unwrap_or_default();
        let muscle_targets = store.list_muscle_targets().unwrap_or_default();
        let history = store.list_all_completed_sets().unwrap_or_default();
        let exercise_preferences = store.list_exercise_preferences().unwrap_or_default();

        let bool_setting = |store: &LocalStore, key: &str, default: bool| -> bool {
            store
                .get_setting(key)
                .ok()
                .flatten()
                .map(|raw| raw.trim() != "0" && !raw.trim().eq_ignore_ascii_case("false"))
                .unwrap_or(default)
        };
        let include_warmup = bool_setting(&store, "include_warmup", true);
        let default_pre_set_warmups = bool_setting(&store, "pre_set_warmups_enabled", false);
        let default_pre_set_warmup_mode = store
            .get_setting("pre_set_warmup_mode")
            .ok()
            .flatten()
            .map(|raw| PreSetWarmupMode::from_setting_str(&raw))
            .unwrap_or_default();
        let include_pre_set_warmups = default_pre_set_warmups;
        let pre_set_warmup_mode = default_pre_set_warmup_mode;
        let include_plyo = bool_setting(&store, "include_plyo", false);
        let include_cardio = bool_setting(&store, "include_cardio", false);
        let include_stretch = bool_setting(&store, "include_stretch", false);
        let allow_supersets = bool_setting(&store, "allow_supersets", true);
        let default_target_rir = store
            .get_setting("default_target_rir")
            .ok()
            .flatten()
            .and_then(|raw| raw.trim().parse::<f32>().ok())
            .map(normalize_target_rir)
            .unwrap_or(2.0);
        let target_duration_min = store
            .get_setting("target_duration_min")
            .ok()
            .flatten()
            .and_then(|raw| raw.trim().parse::<u16>().ok())
            .map(|m| m.clamp(20, 90))
            .unwrap_or(45);
        let rest_auto_advance = bool_setting(&store, "rest_auto_advance", false);
        let rest_duration_scale = store
            .get_setting("rest_duration_scale")
            .ok()
            .flatten()
            .and_then(|raw| raw.trim().parse::<f32>().ok())
            .map(normalize_rest_scale)
            .unwrap_or(1.0);
        let default_hands_free_myo_reps = bool_setting(&store, "hands_free_myo_reps", false);
        let include_advanced_lifts = bool_setting(&store, "include_advanced_auto_picks", false);
        let show_high_rep_tempo_cues = bool_setting(&store, "show_high_rep_tempo_cues", true);
        let training_profile = load_training_profile(&store);

        let recovery = compute_recovery(
            &catalog,
            &muscle_targets,
            &history,
            now_sec,
            platform.local_utc_offset_sec(now_sec),
        );
        let plan = plan_workout(
            &catalog,
            &PlanRequest {
                location_equipment: &location_equipment,
                history: &history,
                recovery: &recovery,
                target_duration_min,
                split_override: None,
                include_warmup,
                include_pre_set_warmups,
                pre_set_warmup_mode,
                include_plyo,
                include_cardio,
                include_stretch,
                allow_supersets,
                default_target_rir,
                rest_duration_scale,
                exercise_preferences: &exercise_preferences,
                include_advanced_lifts,
                show_high_rep_tempo_cues,
                bypass_reacclimation: false,
                now_epoch_sec: now_sec,
                training_profile,
            },
        );

        let sync_url_input = TextEdit::new(sync_config.base_url.clone());
        let sync_user_input = TextEdit::new(sync_config.user_id.clone());
        let sync_token_input = TextEdit::new(sync_config.auth_token.clone().unwrap_or_default());

        let mut state = Self {
            catalog,
            assets: AssetLoader::bundled(),
            store,
            screen: Screen::Today,
            overlay: Overlay::None,
            locations,
            active_location_id,
            location_equipment,
            muscle_targets,
            history,
            recovery,
            target_duration_min,
            split_override: None,
            include_warmup,
            default_pre_set_warmups,
            default_pre_set_warmup_mode,
            include_pre_set_warmups,
            pre_set_warmup_mode,
            include_plyo,
            include_cardio,
            include_stretch,
            allow_supersets,
            default_target_rir,
            rest_auto_advance,
            rest_duration_scale,
            default_hands_free_myo_reps,
            reacclimation_dismissed: false,
            bypass_reacclimation: false,
            plan,
            active: recovered_active,
            active_recovered,
            new_band_lb: 25.0,
            new_location_name: TextEdit::default(),
            new_location_preset: LocationPreset::HomeBasics,
            eq_search: TextEdit::default(),
            eq_category: EquipmentFilterCategory::All,
            add_eq_search: TextEdit::default(),
            add_eq_category: EquipmentFilterCategory::All,
            renaming_location_id: None,
            rename_location_input: TextEdit::default(),
            increment_input: TextEdit::default(),
            pin_input: TextEdit::default(),
            increment_error: None,
            edit_set_weight_lb: 0.0,
            edit_set_reps: 10,
            edit_set_rir: 2.0,
            edit_set_step_lb: 5.0,
            edit_set_max_lb: None,
            eq_discrete_input: TextEdit::default(),
            eq_expanded_band_id: None,
            eq_editor_feedback: None,
            eq_show_plate_inventory: false,
            muscle_editor_note: None,
            expanded_muscle_targets: HashSet::new(),
            now_ms,
            db_label,
            sync_config,
            sync_url_input,
            sync_user_input,
            sync_token_input,
            sync_status: SyncStatus::Idle,
            waker: None,
            sync_rx: None,
            sync_totals: SyncTotals::default(),
            last_openset_export: None,
            share_feedback: None,
            vision_state: VisionScanState::Idle,
            vision_store_for_eval: false,
            vision_rx: None,
            last_vision_eval: None,
            openset_import_input: TextEdit::default(),
            openset_import_error: None,
            history_import_input: TextEdit::default(),
            history_import_error: None,
            history_import_parsed: None,
            history_import_overrides: HashMap::new(),
            history_import_show_exact: false,
            history_import_result: None,
            add_exercise_search: TextEdit::default(),
            add_exercise_available_only: true,
            add_exercise_category: None,
            added_plan_exercise_ids: Vec::new(),
            platform,
            rest_alert_mode,
            keep_screen_on,
            units,
            stretch_hold_sec,
            stretch_auto_advance,
            last_keep_screen_on_applied: None,
            catalog_search: TextEdit::default(),
            catalog_available_only: false,
            catalog_category: None,
            catalog_muscle_filter: None,
            catalog_pattern_filter: None,
            catalog_filters_expanded: false,
            custom_ex_name: TextEdit::default(),
            custom_ex_notes: TextEdit::default(),
            custom_ex_category: ExerciseCategory::Strength,
            custom_ex_pattern: MovementPattern::HorizontalPush,
            custom_ex_primary_muscle: None,
            custom_ex_secondary_muscles: HashSet::new(),
            custom_ex_secondary_expanded: false,
            custom_ex_equipment: "dumbbell_pair".into(),
            custom_ex_load_display: LoadDisplayMode::PerHandPair,
            custom_ex_error: None,
            custom_ex_more_patterns_expanded: false,
            history_tab: HistoryTab::Sessions,
            history_pr_search: TextEdit::default(),
            history_pr_sort: HistoryPrSort::Recent,
            #[cfg(target_os = "ios")]
            last_keep_awake_sent: false,
            exercise_preferences,
            include_advanced_lifts,
            show_high_rep_tempo_cues,
            training_profile,
            swap_prefer_mode: false,
            show_pre_set_warmup_style_info: false,
            custom_workouts,
            cw_draft: Self::blank_custom_workout_draft(now_sec),
            cw_draft_name: TextEdit::default(),
            cw_draft_editing_id: None,
            cw_draft_dirty: false,
            cw_draft_return_to: CustomBuilderReturn::CustomWorkouts,
            cw_feedback: None,
        };
        state.sync_keep_screen_on();
        // A recovered rest that is still counting down needs its notification and alert back.
        if state.active.as_ref().is_some_and(|a| !a.rest_alert_fired) {
            if let Some(spec) = state.build_timer_spec(now_ms) {
                state.platform.start_timer(&spec);
            }
        }
        state
    }

    // -------------------------------------------------------------------------
    // Native Timer Service, Alert Mode, and Keep-Screen-On Controls
    // -------------------------------------------------------------------------

    pub fn sync_keep_screen_on(&mut self) {
        let desired = self.keep_screen_on
            && matches!(self.screen, Screen::Warmup | Screen::Workout | Screen::Stretch);
        if self.last_keep_screen_on_applied != Some(desired) {
            self.last_keep_screen_on_applied = Some(desired);
            self.platform.set_keep_screen_on(desired);
        }
    }

    pub fn set_rest_alert_mode(&mut self, mode: RestAlertMode, now_ms: i64, tx: &mut Tx) {
        self.rest_alert_mode = mode;
        let _ = self
            .store
            .set_setting("rest_alert_mode", mode.as_setting_str());
        if self
            .active
            .as_ref()
            .is_some_and(|a| matches!(a.phase, WorkoutPhase::LongRest | WorkoutPhase::ShortPause))
        {
            self.sync_active_timer_update(now_ms);
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_keep_screen_on(&mut self, tx: &mut Tx) {
        self.keep_screen_on = !self.keep_screen_on;
        let _ = self
            .store
            .set_setting("keep_screen_on", if self.keep_screen_on { "1" } else { "0" });
        self.sync_keep_screen_on();
        tx.haptic(Haptic::Selection);
    }

    pub fn set_weight_unit(&mut self, unit: WeightUnit, tx: &mut Tx) {
        self.units.weight = unit;
        let _ = self.store.set_setting("weight_unit", unit.as_setting_str());
        // If increment editor is currently open, refresh inputs to show the active unit cleanly.
        if let Overlay::EditWeightIncrement { equipment_id } = &self.overlay {
            let eq_id = equipment_id.clone();
            if let Some(eq) = self
                .location_equipment
                .iter()
                .find(|e| e.equipment_id == eq_id)
            {
                if let Some(step) = eq.constraint.weight_increment_lb() {
                    self.increment_input = TextEdit::new(format_lb(
                        crate::units::display_step_in_unit(step, self.units.weight),
                    ));
                }
                if let EquipmentConstraint::SelectorizedStack {
                    add_on_pin_lb: Some(pin),
                    ..
                } = &eq.constraint
                {
                    if *pin > 0.0 {
                        self.pin_input = TextEdit::new(self.units.format_weight_value(*pin));
                    }
                }
                self.increment_error = None;
            }
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn set_distance_unit(&mut self, unit: DistanceUnit, tx: &mut Tx) {
        self.units.distance = unit;
        let _ = self
            .store
            .set_setting("distance_unit", unit.as_setting_str());
        tx.haptic(Haptic::Selection);
    }

    /// Effective units for a specific `(block_idx, slot_idx)` in the active workout,
    /// falling back to the global `self.units` when no per-exercise override is set.
    pub fn effective_units_for_slot(&self, block_idx: usize, slot_idx: usize) -> UnitPrefs {
        self.active
            .as_ref()
            .and_then(|a| a.blocks.get(block_idx))
            .map(|b| b.slot_unit_override(slot_idx).resolve(self.units))
            .unwrap_or(self.units)
    }

    /// Effective units for the currently active workout block & slot.
    pub fn active_units(&self) -> UnitPrefs {
        self.active
            .as_ref()
            .and_then(|a| {
                a.blocks
                    .get(a.block_idx)
                    .map(|b| b.slot_unit_override(b.active_slot).resolve(self.units))
            })
            .unwrap_or(self.units)
    }

    /// Effective units for a logged set inside `block_idx`, matching its `exercise_id` slot
    /// (so superset slots with mixed overrides format each exercise in its own unit).
    pub fn effective_units_for_logged_set(&self, block_idx: usize, exercise_id: &str) -> UnitPrefs {
        let Some(blk) = self.active.as_ref().and_then(|a| a.blocks.get(block_idx)) else {
            return self.units;
        };
        let slot_idx = blk
            .slots
            .iter()
            .position(|sl| sl.exercise_id == exercise_id)
            .unwrap_or(blk.active_slot);
        blk.slot_unit_override(slot_idx).resolve(self.units)
    }

    pub fn is_slot_weight_overridden(&self, block_idx: usize, slot_idx: usize) -> bool {
        self.active
            .as_ref()
            .and_then(|a| a.blocks.get(block_idx))
            .is_some_and(|b| b.slot_unit_override(slot_idx).is_weight_overridden(self.units))
    }

    pub fn is_slot_distance_overridden(&self, block_idx: usize, slot_idx: usize) -> bool {
        self.active
            .as_ref()
            .and_then(|a| a.blocks.get(block_idx))
            .is_some_and(|b| {
                b.slot_unit_override(slot_idx)
                    .is_distance_overridden(self.units)
            })
    }

    /// Session-only weight unit override for one exercise slot inside the active workout.
    /// Setting it back to the global unit clears the override cleanly.
    pub fn set_slot_weight_unit(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        unit: WeightUnit,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let global_weight = self.units.weight;
        let changed = if let Some(blk) = self
            .active
            .as_mut()
            .and_then(|a| a.blocks.get_mut(block_idx))
        {
            if slot_idx < blk.slots.len() {
                if blk.slot_unit_overrides.len() < blk.slots.len() {
                    blk.slot_unit_overrides
                        .resize(blk.slots.len(), UnitOverride::default());
                }
                let desired = (unit != global_weight).then_some(unit);
                let prev = blk.slot_unit_overrides[slot_idx].weight;
                blk.slot_unit_overrides[slot_idx].weight = desired;
                prev != desired
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Selection);
        }
    }

    /// Session-only distance unit override for one conditioning slot inside the active workout.
    /// Setting it back to the global unit clears the override cleanly.
    pub fn set_slot_distance_unit(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        unit: DistanceUnit,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let global_distance = self.units.distance;
        let changed = if let Some(blk) = self
            .active
            .as_mut()
            .and_then(|a| a.blocks.get_mut(block_idx))
        {
            if slot_idx < blk.slots.len() {
                if blk.slot_unit_overrides.len() < blk.slots.len() {
                    blk.slot_unit_overrides
                        .resize(blk.slots.len(), UnitOverride::default());
                }
                let desired = (unit != global_distance).then_some(unit);
                let prev = blk.slot_unit_overrides[slot_idx].distance;
                blk.slot_unit_overrides[slot_idx].distance = desired;
                prev != desired
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Selection);
        }
    }

    fn build_timer_spec(&self, now_ms: i64) -> Option<TimerNotificationSpec> {
        let active = self.active.as_ref()?;
        let kind = match active.phase {
            WorkoutPhase::LongRest => TimerKind::LongRest,
            WorkoutPhase::ShortPause => TimerKind::ShortPause,
            WorkoutPhase::ActiveSet | WorkoutPhase::WarmupSet => return None,
        };
        let end_ms = active.rest_started_at_ms + (active.rest_duration_sec as i64) * 1000;
        let remaining_ms = (end_ms - now_ms).max(0) as u64;
        let blk = active.blocks.get(active.block_idx);

        let (title, subtitle) = match kind {
            TimerKind::LongRest => {
                let subtitle = if let Some(b) = blk {
                    let next_round = (b.current_round + 1).min(b.total_rounds);
                    let slot = b.slots.first();
                    let spec = slot.and_then(|sl| self.catalog.get(&sl.exercise_id));
                    let ex_name = spec.map(|e| e.name.as_str()).unwrap_or("Next set");
                    if b.execution_mode == ExecutionMode::Superset {
                        format!("Next: Round {next_round} of {} · {ex_name}", b.total_rounds)
                    } else if active.input_weight_lb > 0.0 {
                        let next_units = self.effective_units_for_slot(active.block_idx, 0);
                        format!(
                            "Next: Set {next_round} of {} · {ex_name} ({} {})",
                            b.total_rounds,
                            next_units.format_weight_value(active.input_weight_lb),
                            next_units.short_unit_label(spec)
                        )
                    } else {
                        format!("Next: Set {next_round} of {} · {ex_name}", b.total_rounds)
                    }
                } else {
                    "Next set".to_string()
                };
                ("LONG REST".to_string(), subtitle)
            }
            TimerKind::ShortPause => {
                let ex_name = blk
                    .and_then(|b| b.slots.get(b.active_slot))
                    .and_then(|sl| self.catalog.get(&sl.exercise_id))
                    .map(|e| e.name.as_str())
                    .unwrap_or("Myo-Rep Burst");
                let hands_free_tag = if active.hands_free_myo_reps {
                    " · Hands-free GO"
                } else {
                    ""
                };
                (
                    "SHORT PAUSE · MYO-REP".to_string(),
                    format!(
                        "Burst {} of 3 · {ex_name}{hands_free_tag}",
                        active.short_pause_burst
                    ),
                )
            }
        };

        Some(TimerNotificationSpec {
            timer_id: active.timer_id,
            kind,
            remaining_ms,
            title,
            subtitle,
            alert_mode: self.rest_alert_mode,
        })
    }

    fn start_phase_timer(&mut self, now_ms: i64, tx: &mut Tx) {
        let timer_id = next_process_timer_id();
        if let Some(active) = &mut self.active {
            active.timer_id = timer_id;
            active.rest_alert_fired = false;
        }
        if let Some(spec) = self.build_timer_spec(now_ms) {
            self.platform.start_timer(&spec);
            tx.wake_after(Duration::from_millis(spec.remaining_ms));
        }
    }

    fn sync_active_timer_update(&mut self, now_ms: i64) {
        if let Some(spec) = self.build_timer_spec(now_ms) {
            self.platform.update_timer(&spec);
        }
    }

    fn cancel_phase_timer(&mut self) {
        if let Some(active) = &mut self.active {
            active.timer_id = 0;
            active.rest_alert_fired = true;
        }
        self.platform.cancel_timer();
    }

    /// Processes notification quick actions (`+15s`, `Skip`) scoped to the active `timer_id`,
    /// and fires distinct audio/haptic completion alerts when an active Long Rest or Short Pause
    /// countdown reaches 0.
    pub fn poll_timers(&mut self, now_ms: i64, tx: &mut Tx) -> bool {
        let mut changed = false;
        let actions = self.platform.drain_actions();
        for action in actions {
            let current = self.active.as_ref().map(|a| (a.phase, a.timer_id));
            match (action, current) {
                (
                    PlatformTimerAction::AdjustRestSec {
                        timer_id,
                        delta_sec,
                    },
                    Some((WorkoutPhase::LongRest | WorkoutPhase::ShortPause, cur_id)),
                ) if cur_id > 0 && timer_id == cur_id => {
                    self.adjust_rest_sec(delta_sec, now_ms, tx);
                    changed = true;
                }
                (
                    PlatformTimerAction::SkipRest { timer_id },
                    Some((WorkoutPhase::LongRest, cur_id)),
                ) if cur_id > 0 && timer_id == cur_id => {
                    self.skip_rest(now_ms, tx);
                    changed = true;
                }
                (
                    PlatformTimerAction::SkipRest { timer_id },
                    Some((WorkoutPhase::ShortPause, cur_id)),
                ) if cur_id > 0 && timer_id == cur_id => {
                    self.end_short_pause_set_here(now_ms, tx);
                    changed = true;
                }
                _ => {}
            }
        }

        // Rest and conditioning station timers keep running while the user looks at Today.
        {
            let mut haptic_medium = false;
            let mut haptic_success = false;
            let alert_to_fire = if let Some(active) = &mut self.active {
                match active.phase {
                    WorkoutPhase::LongRest | WorkoutPhase::ShortPause => {
                        let end_ms =
                            active.rest_started_at_ms + (active.rest_duration_sec as i64) * 1000;
                        if now_ms >= end_ms && !active.rest_alert_fired {
                            active.rest_alert_fired = true;
                            let kind = if active.phase == WorkoutPhase::ShortPause {
                                TimerKind::ShortPause
                            } else {
                                TimerKind::LongRest
                            };
                            Some((active.timer_id, kind, active.hands_free_myo_reps, Some(end_ms)))
                        } else {
                            None
                        }
                    }
                    WorkoutPhase::ActiveSet => {
                        if let Some(blk) = active.blocks.get_mut(active.block_idx) {
                            let elapsed_sec =
                                ((now_ms - active.station_started_at_ms) / 1000).max(0);
                            match blk.execution_mode {
                                ExecutionMode::Emom => {
                                    let total_min = blk
                                        .block_time_cap_sec
                                        .map(|c| (c / 60).max(1))
                                        .unwrap_or(blk.total_rounds.max(1) as u32);
                                    let completed_mins = ((elapsed_sec as u32) / 60).min(total_min);
                                    if completed_mins > active.emom_last_rollover_min
                                        && completed_mins <= total_min
                                    {
                                        active.emom_last_rollover_min = completed_mins;
                                        let cur_min = (completed_mins + 1).min(total_min);
                                        blk.current_round =
                                            cur_min.min(blk.total_rounds.max(1) as u32) as u8;
                                        haptic_medium = true;
                                        Some((
                                            next_process_timer_id(),
                                            TimerKind::ShortPause,
                                            false,
                                            None,
                                        ))
                                    } else {
                                        None
                                    }
                                }
                                ExecutionMode::Amrap => {
                                    let cap_sec = blk.block_time_cap_sec.unwrap_or(600) as i64;
                                    if elapsed_sec >= cap_sec && !active.amrap_cap_alert_fired {
                                        active.amrap_cap_alert_fired = true;
                                        haptic_success = true;
                                        Some((
                                            next_process_timer_id(),
                                            TimerKind::LongRest,
                                            false,
                                            None,
                                        ))
                                    } else {
                                        None
                                    }
                                }
                                ExecutionMode::Interval => {
                                    let work_sec = blk.work_interval_sec.unwrap_or(60) as i64;
                                    if elapsed_sec >= work_sec && !active.interval_work_alert_fired {
                                        active.interval_work_alert_fired = true;
                                        haptic_medium = true;
                                        Some((
                                            next_process_timer_id(),
                                            TimerKind::ShortPause,
                                            false,
                                            None,
                                        ))
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            }
                        } else {
                            None
                        }
                    }
                    WorkoutPhase::WarmupSet => None,
                }
            } else {
                None
            };

            if let Some((timer_id, kind, hands_free, rest_end_ms)) = alert_to_fire {
                self.platform
                    .play_timer_alert(timer_id, kind, self.rest_alert_mode);
                // iOS has no native alert bridge yet, so the completion pulse goes through Rune.
                let ios_pulse =
                    cfg!(target_os = "ios") && self.rest_alert_mode != RestAlertMode::Silent;
                if (ios_pulse && kind == TimerKind::LongRest) || haptic_success {
                    tx.haptic(Haptic::Notify(HapticOutcome::Success));
                } else if (kind == TimerKind::ShortPause && (hands_free || ios_pulse))
                    || haptic_medium
                {
                    tx.haptic(Haptic::Impact(ImpactStrength::Medium));
                }
                if let Some(end_ms) = rest_end_ms {
                    if kind == TimerKind::LongRest && self.rest_auto_advance {
                        self.auto_advance_rest(end_ms, now_ms);
                    }
                }
                changed = true;
            }
        }

        if self.screen == Screen::Stretch {
            let fire_stretch_alert = if let Some(active) = &mut self.active {
                let started_ms = active.stretch_started_at_ms.unwrap_or(now_ms);
                let rem = self.stretch_hold_sec - ((now_ms - started_ms) / 1000) as i32;
                if rem <= 0 && !active.stretch_alert_fired {
                    active.stretch_alert_fired = true;
                    true
                } else {
                    false
                }
            } else {
                false
            };

            if fire_stretch_alert {
                self.platform.play_timer_alert(
                    next_process_timer_id(),
                    TimerKind::ShortPause,
                    self.rest_alert_mode,
                );
                tx.haptic(Haptic::Impact(ImpactStrength::Light));
                if self.stretch_auto_advance {
                    self.advance_stretch_step(now_ms, tx);
                }
                changed = true;
            }
        }

        changed
    }

    /// Moves from a finished Long Rest to the next set, showing the overrun since `end_ms`.
    fn auto_advance_rest(&mut self, end_ms: i64, now_ms: i64) {
        let eq = self.active_session_equipment();
        if let Some(active) = &mut self.active {
            if let Some(blk) = active.blocks.get_mut(active.block_idx) {
                blk.current_round = (blk.current_round + 1).min(blk.total_rounds);
                blk.active_slot = 0;
            }
            active.phase = WorkoutPhase::ActiveSet;
            active.short_pause_burst = 0;
            active.station_started_at_ms = now_ms;
            active.rest_overrun_since_ms = Some(end_ms);
            active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
            Self::sync_inputs_for_current_slot(&self.catalog, &eq, active);
        }
        self.cancel_phase_timer();
        self.persist_active_checkpoint(now_ms);
    }

    pub fn poll_runtime(&mut self, now_ms: i64, tx: &mut Tx) -> bool {
        let sync_changed = self.poll_background_sync(now_ms);
        let timer_changed = self.poll_timers(now_ms, tx);
        #[cfg(target_os = "ios")]
        {
            let keep_awake = self.last_keep_screen_on_applied == Some(true);
            if self.last_keep_awake_sent != keep_awake {
                self.last_keep_awake_sent = keep_awake;
                tx.set_keep_awake(keep_awake);
            }
        }
        sync_changed || timer_changed
    }

    pub fn pending_outbox_count(&self) -> usize {
        self.store.pending_outbox(500).map(|v| v.len()).unwrap_or(0)
    }

    pub fn last_synced_seq(&self) -> i64 {
        self.store.last_synced_seq().unwrap_or(0)
    }

    pub fn configure_sync(&mut self, cfg: SyncConfig) {
        let _ = self.store.set_setting("sync_url", &cfg.base_url);
        let _ = self.store.set_setting("sync_user_id", &cfg.user_id);
        let _ = self
            .store
            .set_setting("sync_auth_token", cfg.auth_token.as_deref().unwrap_or(""));
        self.sync_url_input = TextEdit::new(cfg.base_url.clone());
        self.sync_user_input = TextEdit::new(cfg.user_id.clone());
        self.sync_token_input = TextEdit::new(cfg.auth_token.clone().unwrap_or_default());
        // Drop any reply still on its way: it may be from another server, or from a rejected token.
        // Ops it carried are sent again, and the server ignores the ones it already has.
        self.sync_rx = None;
        self.sync_status = SyncStatus::Idle;
        self.sync_config = cfg;
    }

    pub fn save_sync_inputs(&mut self, tx: &mut Tx) {
        let url = self.sync_url_input.text.trim().to_string();
        let uid = self.sync_user_input.text.trim().to_string();
        let uid = if uid.is_empty() {
            "default-user".to_string()
        } else {
            uid
        };
        let tok = self.sync_token_input.text.trim().to_string();
        let mut cfg = SyncConfig::new(url, uid);
        if !tok.is_empty() {
            cfg = cfg.with_auth_token(tok);
        }
        self.configure_sync(cfg);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    // -------------------------------------------------------------------------
    // Phase 4: Gym Photo Vision Scanner (Native Photo Picker -> Gemini Decision 2)
    // -------------------------------------------------------------------------

    pub fn launch_photo_scanner(&mut self, tx: &mut Tx) {
        let opts = PhotoPickerOptions::new()
            .filter(PhotoFilter::Images)
            .selection_limit(NonZeroUsize::new(6));
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
        tx.pick_photos(opts, |st: &mut State, res, tx| match res {
            Ok(Some(handles)) if !handles.is_empty() => {
                st.start_vision_scan_handles(handles, tx);
            }
            Ok(_) => {}
            Err(e) => {
                st.vision_state = VisionScanState::Error(format!(
                    "Photo picker unavailable ({e}). Use Demo Scan or configure a Worker URL."
                ));
            }
        });
    }

    fn start_vision_scan_handles(&mut self, handles: Vec<rune::FileHandle>, tx: &mut Tx) {
        if !self.sync_config.is_configured() {
            self.vision_state = VisionScanState::Error(
                "Configure your Cloudflare Worker URL in Sync & Export first (or try Demo Scan below)."
                    .into(),
            );
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }

        let frame_count = handles.len();
        let client = VisionClient::new(
            self.sync_config.base_url.clone(),
            self.sync_config.user_id.clone(),
            self.sync_config.auth_token.clone(),
        );
        let location_id = Some(self.active_location_id.clone());
        let store_for_eval = self.vision_store_for_eval;
        let waker = self.waker.clone();
        let (sender, receiver) = mpsc::channel();

        self.vision_state = VisionScanState::Scanning { frame_count };
        self.vision_rx = Some(receiver);

        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let mut frames = Vec::new();
            let mut err_out = None;
            for h in handles {
                let mime_hint = h.mime().map(str::to_string);
                match h.read_bytes() {
                    Ok(bytes) => match encode_frame_bytes(&bytes, mime_hint.as_deref()) {
                        Ok(f) => frames.push(f),
                        Err(e) => {
                            err_out = Some(e);
                            break;
                        }
                    },
                    Err(e) => {
                        err_out = Some(VisionError::Transport(e.to_string()));
                        break;
                    }
                }
            }
            let result = match err_out {
                Some(e) => Err(e),
                None => client.scan_gym(&VisionScanRequest {
                    location_id,
                    frames,
                    store_for_eval,
                }),
            };
            let _ = sender.send(result);
            if let Some(w) = waker {
                w();
            }
        });

        #[cfg(target_arch = "wasm32")]
        {
            let mut frames = Vec::new();
            let mut err_out = None;
            for h in handles {
                let mime_hint = h.mime().map(str::to_string);
                match h.read_bytes() {
                    Ok(bytes) => match encode_frame_bytes(&bytes, mime_hint.as_deref()) {
                        Ok(f) => frames.push(f),
                        Err(e) => {
                            err_out = Some(e);
                            break;
                        }
                    },
                    Err(e) => {
                        err_out = Some(VisionError::Transport(e.to_string()));
                        break;
                    }
                }
            }
            wasm_bindgen_futures::spawn_local(async move {
                let result = match err_out {
                    Some(e) => Err(e),
                    None => {
                        client
                            .scan_gym_async(&VisionScanRequest {
                                location_id,
                                frames,
                                store_for_eval,
                            })
                            .await
                    }
                };
                let _ = sender.send(result);
                if let Some(w) = waker {
                    w();
                }
            });
        }
    }

    pub fn load_vision_review(&mut self, resp: VisionScanResponse) {
        let selected_ids: HashSet<String> = resp
            .auto_added
            .iter()
            .map(|d| d.equipment_id.clone())
            .collect();
        let (apply_db_cap, db_cap_lb) = match &resp.dumbbell_cap {
            Some(c) if c.prefill && c.estimated_max_per_hand_lb.is_some() => {
                (true, c.estimated_max_per_hand_lb.unwrap_or(55.0))
            }
            _ => (false, 55.0),
        };
        self.vision_state = VisionScanState::Review {
            response: resp,
            selected_ids,
            apply_db_cap,
            db_cap_lb,
        };
    }

    pub fn run_offline_demo_scan(&mut self, tx: &mut Tx) {
        self.load_vision_review(sample_offline_scan());
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn toggle_vision_item(&mut self, equipment_id: &str, tx: &mut Tx) {
        if let VisionScanState::Review { selected_ids, .. } = &mut self.vision_state {
            if selected_ids.contains(equipment_id) {
                selected_ids.remove(equipment_id);
            } else {
                selected_ids.insert(equipment_id.to_string());
            }
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn adjust_vision_db_cap(&mut self, delta_display: f32, tx: &mut Tx) {
        let unit = self.units.weight;
        if let VisionScanState::Review { db_cap_lb, .. } = &mut self.vision_state {
            *db_cap_lb =
                step_canonical_lb_by_display_delta(*db_cap_lb, delta_display, unit)
                    .clamp(15.0, 150.0);
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn toggle_vision_apply_cap(&mut self, tx: &mut Tx) {
        if let VisionScanState::Review { apply_db_cap, .. } = &mut self.vision_state {
            *apply_db_cap = !*apply_db_cap;
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn apply_vision_scan_to_location(&mut self, now_ms: i64, tx: &mut Tx) {
        let review = match &self.vision_state {
            VisionScanState::Review {
                response,
                selected_ids,
                apply_db_cap,
                db_cap_lb,
            } => (
                response.clone(),
                selected_ids.clone(),
                *apply_db_cap,
                *db_cap_lb,
            ),
            _ => return,
        };
        let (response, selected_ids, apply_db_cap, db_cap_lb) = review;
        let now_sec = now_ms / 1000;

        for eq_id in &selected_ids {
            let mut item = self
                .location_equipment
                .iter()
                .find(|e| e.equipment_id == *eq_id)
                .cloned()
                .unwrap_or_else(|| default_equipment_item(&self.active_location_id, eq_id, now_sec));
            item.available = true;
            item.updated_at = now_sec;
            if eq_id == "dumbbell_pair" && apply_db_cap {
                if let EquipmentConstraint::FreeWeight { max_lb, .. } = &mut item.constraint {
                    *max_lb = db_cap_lb;
                }
                item.notes = Some(format!(
                    "Guess from photo ({} each)",
                    self.units.format_weight_with_unit(db_cap_lb)
                ));
            }
            let _ = self.store.upsert_location_equipment(&item);
        }

        self.last_vision_eval = Some(evaluate_scan(&response, &selected_ids));
        self.vision_state = VisionScanState::Idle;
        self.overlay = Overlay::None;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    /// Launches a non-blocking background sync pass against Cloudflare `UserLiftingDO`.
    pub fn trigger_sync(&mut self, tx: &mut Tx) {
        if matches!(self.sync_status, SyncStatus::Syncing) {
            return;
        }
        if !self.sync_config.is_configured() {
            self.sync_status = SyncStatus::Error(
                "No Worker URL configured yet (local SQLite outbox stays safely queued)".into(),
            );
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        if let Err(e) = self.store.bind_sync_target(&self.sync_config.target()) {
            self.sync_status = SyncStatus::Error(e.to_string());
            return;
        }
        self.sync_totals = SyncTotals::default();
        self.start_sync_round();
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    fn start_sync_round(&mut self) {
        let req = match build_sync_request(&self.store, self.sync_config.batch_limit) {
            Ok(r) => r,
            Err(e) => {
                self.sync_status = SyncStatus::Error(e.to_string());
                return;
            }
        };
        let sent_ids: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
        let client = SyncClient::new(self.sync_config.clone());
        let (sender, receiver) = mpsc::channel();
        let waker = self.waker.clone();

        self.sync_status = SyncStatus::Syncing;
        self.sync_rx = Some(receiver);

        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let result = client.post_sync_with_backoff(&req, 3);
            let _ = sender.send(SyncJobOutcome { sent_ids, result });
            if let Some(w) = waker {
                w();
            }
        });

        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            let result = client.post_sync_with_backoff_async(&req, 3).await;
            let _ = sender.send(SyncJobOutcome { sent_ids, result });
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Polls any completed background sync or vision scan job on the UI thread.
    pub fn poll_background_sync(&mut self, now_ms: i64) -> bool {
        let mut changed = false;

        if let Some(outcome) = self.sync_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.sync_rx = None;
            changed = true;
            match outcome.result {
                Ok(resp) => match commit_sync_response(&mut self.store, &outcome.sent_ids, &resp) {
                    Ok(apply_res) => {
                        self.sync_totals.pushed += outcome.sent_ids.len();
                        self.sync_totals.pulled += apply_res.applied_count;
                        self.sync_totals.unapplied += apply_res.unapplied_count;
                        match needs_another_round(&self.store, &resp) {
                            Ok(true) => self.start_sync_round(),
                            Ok(false) => {
                                let SyncTotals { pushed, pulled, unapplied } = self.sync_totals;
                                self.sync_status = SyncStatus::Synced {
                                    pushed,
                                    pulled,
                                    unapplied,
                                    seq: apply_res.latest_seq,
                                };
                            }
                            Err(e) => self.sync_status = SyncStatus::Error(e.to_string()),
                        }
                        if apply_res.applied_count > 0 {
                            self.reload_custom_entities_from_store();
                            if self.active.is_none() {
                                self.recompute_plan(now_ms);
                            }
                        }
                    }
                    Err(e) => {
                        self.sync_status = SyncStatus::Error(format!("SQLite apply failed: {e}"));
                    }
                },
                Err(e) => {
                    self.sync_status = SyncStatus::Error(e.to_string());
                }
            }
        }

        if let Some(vision_res) = self.vision_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.vision_rx = None;
            changed = true;
            match vision_res {
                Ok(resp) => self.load_vision_review(resp),
                Err(e) => {
                    self.vision_state = VisionScanState::Error(e.to_string());
                }
            }
        }

        changed
    }

    /// Shares the latest OpenSet v1 JSON workout via Android's native Share Sheet (`Intent.createChooser`).
    pub fn share_openset_json(&mut self, anchor_key: &'static str, tx: &mut Tx) {
        let json = self
            .active
            .as_ref()
            .and_then(|a| a.openset_preview.clone())
            .or_else(|| self.last_openset_export.clone())
            .or_else(|| {
                // Export most recent completed session from SQLite if none in memory
                let sessions = self.store.list_workout_sessions().ok()?;
                let latest = sessions.first()?;
                let blocks = self.store.list_exercise_blocks(&latest.id).ok()?;
                let mut sets = Vec::new();
                for b in &blocks {
                    if let Ok(mut bs) = self.store.list_sets_for_block(&b.id) {
                        sets.append(&mut bs);
                    }
                }
                let doc = export_workout(
                    &latest.id,
                    split_label(latest.chosen_split),
                    Some(&latest.location_id),
                    &blocks,
                    &sets,
                );
                serde_json::to_string_pretty(&doc).ok()
            });

        let Some(payload) = json else {
            self.share_feedback = Some("Log a workout first to export OpenSet v1 JSON.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        };

        self.last_openset_export = Some(payload.clone());
        self.share_feedback = Some(format!("Opened share sheet ({} B OpenSet v1 JSON)", payload.len()));
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
        tx.share(
            Share::new()
                .title("Anyset Workout (OpenSet v1)")
                .text(payload),
            anchor_key,
            |st: &mut State, res, _| {
                st.share_feedback = match res {
                    Ok(Some(target)) => Some(format!("Shared OpenSet v1 JSON to {target}")),
                    Ok(None) => Some("OpenSet v1 JSON share sheet closed".into()),
                    Err(e) => Some(format!("Share error: {e:?}")),
                };
            },
        );
    }

    /// Shares a specific workout session as OpenSet v1 JSON via the native Share Sheet.
    pub fn share_session_openset(&mut self, session_id: &str, anchor_key: &'static str, tx: &mut Tx) {
        let detail = self.store.get_session_detail(session_id).ok().flatten();
        let Some((sess, blocks, sets)) = detail else {
            self.share_feedback = Some("Session not found.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        };
        let doc = export_workout(
            &sess.id,
            split_label(sess.chosen_split),
            Some(&sess.location_id),
            &blocks,
            &sets,
        );
        let Ok(payload) = serde_json::to_string_pretty(&doc) else {
            self.share_feedback = Some("Could not serialize session JSON.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        };

        self.last_openset_export = Some(payload.clone());
        self.share_feedback = Some(format!(
            "Opened share sheet ({} B OpenSet v1 JSON)",
            payload.len()
        ));
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
        tx.share(
            Share::new()
                .title("Anyset Workout (OpenSet v1)")
                .text(payload),
            anchor_key,
            |st: &mut State, res, _| {
                st.share_feedback = match res {
                    Ok(Some(target)) => Some(format!("Shared OpenSet v1 JSON to {target}")),
                    Ok(None) => Some("OpenSet v1 JSON share sheet closed".into()),
                    Err(e) => Some(format!("Share error: {e:?}")),
                };
            },
        );
    }

    pub fn set_history_tab(&mut self, tab: HistoryTab, tx: &mut Tx) {
        self.history_tab = tab;
        tx.haptic(Haptic::Selection);
    }

    pub fn set_history_pr_sort(&mut self, sort: HistoryPrSort, tx: &mut Tx) {
        self.history_pr_sort = sort;
        tx.haptic(Haptic::Selection);
    }

    pub fn clear_history_pr_search(&mut self, tx: &mut Tx) {
        self.history_pr_search = TextEdit::default();
        tx.haptic(Haptic::Selection);
    }

    pub fn open_session_detail(&mut self, session_id: String, tx: &mut Tx) {
        self.share_feedback = None;
        self.overlay = Overlay::SessionDetail { session_id };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    /// The workout in progress is ended from Today or the workout screen. Deleting its rows from
    /// History would leave it running with nowhere to save sets.
    pub fn is_session_in_progress(&self, session_id: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.session_id == session_id && a.ended_at_ms.is_none())
    }

    pub fn request_delete_session(&mut self, session_id: String, tx: &mut Tx) {
        self.overlay = Overlay::ConfirmDeleteSession { session_id };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn confirm_delete_session(&mut self, session_id: &str, now_ms: i64, tx: &mut Tx) {
        if self.is_session_in_progress(session_id) {
            self.overlay = Overlay::SessionDetail {
                session_id: session_id.to_string(),
            };
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        if let Err(e) = self.store.delete_workout_session(session_id, now_ms / 1000) {
            self.share_feedback = Some(format!("Delete failed: {e}"));
            self.overlay = Overlay::SessionDetail {
                session_id: session_id.to_string(),
            };
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        self.share_feedback = None;
        self.recompute_plan(now_ms);
        self.overlay = Overlay::History;
        if self.sync_config.is_configured() {
            self.trigger_sync(tx);
        }
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn active_location(&self) -> Option<&Location> {
        self.locations
            .iter()
            .find(|l| l.id == self.active_location_id)
    }

    pub fn available_equipment_count(&self) -> usize {
        self.location_equipment
            .iter()
            .filter(|e| e.available)
            .count()
    }

    pub fn recompute_plan(&mut self, now_ms: i64) {
        self.now_ms = now_ms;
        let now_sec = now_ms / 1000;
        self.locations = self.store.list_locations().unwrap_or_default();
        self.location_equipment = self
            .store
            .list_location_equipment(&self.active_location_id)
            .unwrap_or_default();
        self.muscle_targets = self.store.list_muscle_targets().unwrap_or_default();
        self.history = self.store.list_all_completed_sets().unwrap_or_default();
        self.exercise_preferences = self.store.list_exercise_preferences().unwrap_or_default();
        self.recovery = compute_recovery(
            &self.catalog,
            &self.muscle_targets,
            &self.history,
            now_sec,
            self.platform.local_utc_offset_sec(now_sec),
        );
        self.plan = plan_workout(
            &self.catalog,
            &PlanRequest {
                location_equipment: &self.location_equipment,
                history: &self.history,
                recovery: &self.recovery,
                target_duration_min: self.target_duration_min,
                split_override: self.split_override,
                include_warmup: self.include_warmup,
                include_pre_set_warmups: self.include_pre_set_warmups,
                pre_set_warmup_mode: self.pre_set_warmup_mode,
                include_plyo: self.include_plyo,
                include_cardio: self.include_cardio,
                include_stretch: self.include_stretch,
                allow_supersets: self.allow_supersets,
                default_target_rir: self.default_target_rir,
                rest_duration_scale: self.rest_duration_scale,
                exercise_preferences: &self.exercise_preferences,
                include_advanced_lifts: self.include_advanced_lifts,
                show_high_rep_tempo_cues: self.show_high_rep_tempo_cues,
                bypass_reacclimation: self.bypass_reacclimation,
                now_epoch_sec: now_sec,
                training_profile: self.training_profile,
            },
        );
        for exercise_id in self.added_plan_exercise_ids.clone() {
            self.append_added_plan_block(&exercise_id, now_sec);
        }
    }

    fn append_added_plan_block(&mut self, exercise_id: &str, now_sec: i64) {
        let Some(block) = self.ad_hoc_block(exercise_id, now_sec) else {
            return;
        };
        let added_min =
            (((block.sets as f32) * (45.0 + block.rest_between_sets_sec as f32)) / 60.0).ceil() as u16;
        self.plan.estimated_duration_min = self.plan.estimated_duration_min.saturating_add(added_min);
        self.plan.blocks.push(block);
        self.refresh_plan_pre_set_warmups();
    }

    fn refresh_plan_pre_set_warmups(&mut self) {
        let prev_min = self.plan.pre_set_warmup_min;
        let next_min = if self.include_pre_set_warmups {
            assign_pre_set_warmups(
                &self.catalog,
                &self.location_equipment,
                &mut self.plan.blocks,
                self.pre_set_warmup_mode,
            )
        } else {
            for blk in &mut self.plan.blocks {
                for ex in &mut blk.exercises {
                    ex.warmup_sets.clear();
                }
            }
            0
        };
        self.plan.pre_set_warmup_min = next_min;
        self.plan.estimated_duration_min = self
            .plan
            .estimated_duration_min
            .saturating_sub(prev_min)
            .saturating_add(next_min);
    }

    pub fn set_exercise_preference(
        &mut self,
        exercise_id: &str,
        pref: ExercisePreference,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let next = if self.exercise_preferences.get(exercise_id) == Some(&pref) {
            None
        } else {
            Some(pref)
        };
        let _ = self.store.set_exercise_preference(exercise_id, next, now_sec);
        if next == Some(ExercisePreference::Excluded) {
            self.added_plan_exercise_ids.retain(|id| id != exercise_id);
        }
        match next {
            Some(p) => {
                self.exercise_preferences.insert(exercise_id.to_string(), p);
            }
            None => {
                self.exercise_preferences.remove(exercise_id);
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_include_advanced_lifts(&mut self, now_ms: i64, tx: &mut Tx) {
        self.include_advanced_lifts = !self.include_advanced_lifts;
        let _ = self.store.set_setting(
            "include_advanced_auto_picks",
            if self.include_advanced_lifts { "1" } else { "0" },
        );
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn open_training_plan(&mut self, tx: &mut Tx) {
        self.overlay = Overlay::TrainingPlan;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    fn update_training_profile(&mut self, profile: TrainingProfile, now_ms: i64, tx: &mut Tx) {
        self.training_profile = profile;
        for (key, value) in [
            (GOAL_KEY, profile.goal.as_setting_str().to_string()),
            (LIFTING_DAYS_KEY, profile.lifting_days.map(|d| d.to_string()).unwrap_or_default()),
            (CONDITIONING_DAYS_KEY, profile.conditioning_days.to_string()),
        ] {
            let _ = self.store.set_setting(key, &value);
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn set_training_goal(&mut self, goal: TrainingGoal, now_ms: i64, tx: &mut Tx) {
        self.update_training_profile(TrainingProfile { goal, ..self.training_profile }, now_ms, tx);
    }

    /// `None` goes back to choosing splits from recovery alone.
    pub fn set_lifting_days(&mut self, lifting_days: Option<u8>, now_ms: i64, tx: &mut Tx) {
        self.update_training_profile(
            TrainingProfile { lifting_days, ..self.training_profile },
            now_ms,
            tx,
        );
    }

    pub fn set_conditioning_days(&mut self, conditioning_days: u8, now_ms: i64, tx: &mut Tx) {
        self.update_training_profile(
            TrainingProfile { conditioning_days, ..self.training_profile },
            now_ms,
            tx,
        );
    }

    pub fn toggle_show_high_rep_tempo_cues(&mut self, now_ms: i64, tx: &mut Tx) {
        self.show_high_rep_tempo_cues = !self.show_high_rep_tempo_cues;
        let enabled = self.show_high_rep_tempo_cues;
        let _ = self
            .store
            .set_setting("show_high_rep_tempo_cues", if enabled { "1" } else { "0" });

        let mut persist_blocks: Vec<(String, String, Option<String>)> = Vec::new();
        if let Some(active) = &mut self.active {
            for blk in &mut active.blocks {
                for slot in &mut blk.slots {
                    slot.tempo_cue = if enabled {
                        self.catalog
                            .get(&slot.exercise_id)
                            .and_then(|sp| automatic_tempo_for_exercise(sp, slot.reps_min))
                    } else {
                        None
                    };
                }
                let first_cue = blk.slots.first().and_then(|sl| sl.tempo_cue.clone());
                persist_blocks.push((active.session_id.clone(), blk.block_id.clone(), first_cue));
            }
        }
        if !persist_blocks.is_empty() {
            let now_sec = now_ms / 1000;
            for (session_id, block_id, cue) in persist_blocks {
                if let Ok(blocks) = self.store.list_exercise_blocks(&session_id) {
                    if let Some(mut eb) = blocks.into_iter().find(|b| b.id == block_id) {
                        eb.tempo_cue = cue;
                        let _ = self.store.upsert_exercise_block(&eb, now_sec);
                    }
                }
            }
            self.persist_active_checkpoint(now_ms);
        }

        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn set_swap_prefer_mode(&mut self, prefer: bool, tx: &mut Tx) {
        self.swap_prefer_mode = prefer;
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_pre_set_warmup_style_info(&mut self, tx: &mut Tx) {
        self.show_pre_set_warmup_style_info = !self.show_pre_set_warmup_style_info;
        tx.haptic(Haptic::Selection);
    }

    // -------------------------------------------------------------------------
    // Re-acclimation after time off (issue #16)
    // -------------------------------------------------------------------------

    pub fn keep_reentry_loads(&mut self, tx: &mut Tx) {
        self.reacclimation_dismissed = true;
        tx.haptic(Haptic::Selection);
    }

    pub fn use_full_load_reacclimation(&mut self, now_ms: i64, tx: &mut Tx) {
        self.bypass_reacclimation = true;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    // -------------------------------------------------------------------------
    // Today Launchpad & Navigation Actions
    // -------------------------------------------------------------------------

    pub fn select_location(&mut self, loc_id: &str, now_ms: i64, tx: &mut Tx) {
        self.active_location_id = loc_id.to_string();
        self.renaming_location_id = None;
        self.rename_location_input = TextEdit::default();
        self.overlay = Overlay::None;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn set_eq_category(&mut self, cat: EquipmentFilterCategory, tx: &mut Tx) {
        self.eq_category = cat;
        tx.haptic(Haptic::Selection);
    }

    pub fn clear_eq_search(&mut self, tx: &mut Tx) {
        self.eq_search = TextEdit::default();
        tx.haptic(Haptic::Selection);
    }

    pub fn clear_eq_filters(&mut self, tx: &mut Tx) {
        self.eq_search = TextEdit::default();
        self.eq_category = EquipmentFilterCategory::All;
        tx.haptic(Haptic::Selection);
    }

    pub fn set_add_eq_category(&mut self, cat: EquipmentFilterCategory, tx: &mut Tx) {
        self.add_eq_category = cat;
        tx.haptic(Haptic::Selection);
    }

    pub fn clear_add_eq_search(&mut self, tx: &mut Tx) {
        self.add_eq_search = TextEdit::default();
        tx.haptic(Haptic::Selection);
    }

    pub fn clear_add_eq_filters(&mut self, tx: &mut Tx) {
        self.add_eq_search = TextEdit::default();
        self.add_eq_category = EquipmentFilterCategory::All;
        tx.haptic(Haptic::Selection);
    }

    pub fn start_rename_location(&mut self, location_id: &str, tx: &mut Tx) {
        if let Some(loc) = self.locations.iter().find(|l| l.id == location_id) {
            self.rename_location_input = TextEdit::new(loc.name.clone());
            self.renaming_location_id = Some(loc.id.clone());
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn cancel_rename_location(&mut self, tx: &mut Tx) {
        self.renaming_location_id = None;
        self.rename_location_input = TextEdit::default();
        tx.haptic(Haptic::Selection);
    }

    pub fn clear_rename_location_input(&mut self, tx: &mut Tx) {
        self.rename_location_input = TextEdit::default();
        tx.haptic(Haptic::Selection);
    }

    pub fn commit_rename_location(&mut self, now_ms: i64, tx: &mut Tx) {
        let Some(loc_id) = self.renaming_location_id.clone() else {
            return;
        };
        let trimmed = self.rename_location_input.text.trim().to_string();
        if trimmed.is_empty() {
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        let now_sec = now_ms / 1000;
        if self.store.rename_location(&loc_id, &trimmed, now_sec).is_ok() {
            self.locations = self.store.list_locations().unwrap_or_default();
            self.renaming_location_id = None;
            self.rename_location_input = TextEdit::default();
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        } else {
            tx.haptic(Haptic::Notify(HapticOutcome::Error));
        }
    }

    pub fn set_default_location(&mut self, location_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if self.store.set_default_location(location_id, now_sec).is_ok() {
            self.locations = self.store.list_locations().unwrap_or_default();
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        } else {
            tx.haptic(Haptic::Notify(HapticOutcome::Error));
        }
    }

    pub fn set_split(&mut self, split: SplitKind, now_ms: i64, tx: &mut Tx) {
        self.split_override = if split == self.plan.recommended_split && self.split_override == Some(split) {
            None
        } else {
            Some(split)
        };
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn set_duration(&mut self, mins: u16, now_ms: i64, tx: &mut Tx) {
        self.target_duration_min = mins.clamp(20, 90);
        let _ = self
            .store
            .set_setting("target_duration_min", &self.target_duration_min.to_string());
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_allow_supersets(&mut self, now_ms: i64, tx: &mut Tx) {
        self.allow_supersets = !self.allow_supersets;
        let _ = self
            .store
            .set_setting("allow_supersets", if self.allow_supersets { "1" } else { "0" });
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn set_default_target_rir(&mut self, rir: f32, now_ms: i64, tx: &mut Tx) {
        self.default_target_rir = normalize_target_rir(rir);
        let _ = self.store.set_setting(
            "default_target_rir",
            &format!("{}", self.default_target_rir.round() as u8),
        );
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_rest_auto_advance(&mut self, tx: &mut Tx) {
        self.rest_auto_advance = !self.rest_auto_advance;
        let _ = self
            .store
            .set_setting("rest_auto_advance", if self.rest_auto_advance { "1" } else { "0" });
        tx.haptic(Haptic::Selection);
    }

    pub fn set_rest_duration_scale(&mut self, scale: f32, now_ms: i64, tx: &mut Tx) {
        self.rest_duration_scale = normalize_rest_scale(scale);
        let raw = format!("{:.2}", self.rest_duration_scale);
        let trimmed = if raw == "1.00" { "1.0" } else { raw.as_str() };
        let _ = self.store.set_setting("rest_duration_scale", trimmed);
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_default_hands_free_myo_reps(&mut self, tx: &mut Tx) {
        self.default_hands_free_myo_reps = !self.default_hands_free_myo_reps;
        let _ = self.store.set_setting(
            "hands_free_myo_reps",
            if self.default_hands_free_myo_reps { "1" } else { "0" },
        );
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_warmup(&mut self, now_ms: i64, tx: &mut Tx) {
        self.include_warmup = !self.include_warmup;
        let _ = self
            .store
            .set_setting("include_warmup", if self.include_warmup { "1" } else { "0" });
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    /// Global default toggle in Settings: persists the preference and syncs Today's current plan.
    pub fn toggle_default_pre_set_warmups(&mut self, now_ms: i64, tx: &mut Tx) {
        self.default_pre_set_warmups = !self.default_pre_set_warmups;
        self.include_pre_set_warmups = self.default_pre_set_warmups;
        let _ = self.store.set_setting(
            "pre_set_warmups_enabled",
            if self.default_pre_set_warmups { "1" } else { "0" },
        );
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    /// Global default mode in Settings: persists the preference and syncs Today's current plan.
    pub fn set_default_pre_set_warmup_mode(
        &mut self,
        mode: PreSetWarmupMode,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        self.default_pre_set_warmup_mode = mode;
        self.pre_set_warmup_mode = mode;
        let _ = self
            .store
            .set_setting("pre_set_warmup_mode", mode.as_setting_str());
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    /// Per-workout toggle on Today: overrides pre-set warm-ups for this workout only without
    /// changing the global default in Settings.
    pub fn toggle_pre_set_warmups(&mut self, now_ms: i64, tx: &mut Tx) {
        self.include_pre_set_warmups = !self.include_pre_set_warmups;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    /// Per-workout mode picker on Today: overrides the pre-set warm-up mode for this workout only
    /// without changing the global default in Settings.
    pub fn set_workout_pre_set_warmup_mode(
        &mut self,
        mode: PreSetWarmupMode,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        self.pre_set_warmup_mode = mode;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_plyo(&mut self, now_ms: i64, tx: &mut Tx) {
        self.include_plyo = !self.include_plyo;
        let _ = self
            .store
            .set_setting("include_plyo", if self.include_plyo { "1" } else { "0" });
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_cardio(&mut self, now_ms: i64, tx: &mut Tx) {
        self.include_cardio = !self.include_cardio;
        let _ = self
            .store
            .set_setting("include_cardio", if self.include_cardio { "1" } else { "0" });
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_stretch(&mut self, now_ms: i64, tx: &mut Tx) {
        self.include_stretch = !self.include_stretch;
        let _ = self
            .store
            .set_setting("include_stretch", if self.include_stretch { "1" } else { "0" });
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn is_muscle_specialized(&self, muscle: MuscleGroup) -> bool {
        self.muscle_targets
            .iter()
            .find(|t| t.muscle == muscle)
            .is_some_and(MuscleTarget::is_priority)
    }

    pub fn specialized_muscles(&self) -> Vec<MuscleGroup> {
        MuscleGroup::ALL
            .into_iter()
            .filter(|m| self.is_muscle_specialized(*m))
            .collect()
    }

    pub fn muscle_target_for(&self, muscle: MuscleGroup) -> MuscleTarget {
        self.muscle_targets
            .iter()
            .find(|t| t.muscle == muscle)
            .cloned()
            .unwrap_or_else(|| MuscleTarget::standard(muscle, self.now_ms / 1000))
    }

    pub fn is_muscle_target_customized(&self, muscle: MuscleGroup) -> bool {
        let cur = self.muscle_target_for(muscle);
        let std_t = MuscleTarget::standard(muscle, 0);
        (cur.weekly_target_sets - std_t.weekly_target_sets).abs() > 0.05
            || (cur.recovery_hours - std_t.recovery_hours).abs() > 0.05
    }

    pub fn customized_muscle_count(&self) -> usize {
        MuscleGroup::ALL
            .into_iter()
            .filter(|m| self.is_muscle_target_customized(*m))
            .count()
    }

    pub fn has_any_muscle_overrides(&self) -> bool {
        !self.specialized_muscles().is_empty() || self.customized_muscle_count() > 0
    }

    pub fn is_muscle_target_expanded(&self, muscle: MuscleGroup) -> bool {
        self.expanded_muscle_targets.contains(&muscle)
    }

    pub fn toggle_muscle_target_expanded(&mut self, muscle: MuscleGroup, tx: &mut Tx) {
        if !self.expanded_muscle_targets.remove(&muscle) {
            self.expanded_muscle_targets.insert(muscle);
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn reset_muscle_target_to_default(
        &mut self,
        muscle: MuscleGroup,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let mut target = self.muscle_target_for(muscle);
        let std_t = MuscleTarget::standard(muscle, now_ms / 1000);
        target.weekly_min_sets = std_t.weekly_min_sets;
        target.weekly_target_sets = std_t.weekly_target_sets;
        target.recovery_hours = std_t.recovery_hours;
        target.updated_at = now_ms / 1000;
        let _ = self.store.upsert_muscle_target(&target);
        self.expanded_muscle_targets.remove(&muscle);
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn open_muscle_readiness(&mut self, tab: MuscleSheetTab, tx: &mut Tx) {
        self.muscle_editor_note = None;
        self.overlay = Overlay::MuscleReadiness { tab };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn set_muscle_sheet_tab(&mut self, tab: MuscleSheetTab, tx: &mut Tx) {
        self.muscle_editor_note = None;
        self.overlay = Overlay::MuscleReadiness { tab };
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_muscle_specialization(
        &mut self,
        muscle: MuscleGroup,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let mut target = self.muscle_target_for(muscle);
        if self.is_muscle_specialized(muscle) {
            target.priority_weight = 1.0;
            self.muscle_editor_note = None;
        } else if self.specialized_muscles().len() >= MAX_SPECIALIZED_MUSCLES {
            self.muscle_editor_note =
                Some("Max 3 priority muscles — turn one off first.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        } else {
            target.priority_weight = SPECIALIZATION_PRIORITY;
            self.muscle_editor_note = None;
        }
        target.updated_at = now_ms / 1000;
        let _ = self.store.upsert_muscle_target(&target);
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_muscle_weekly_target(
        &mut self,
        muscle: MuscleGroup,
        delta_sets: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let mut target = self.muscle_target_for(muscle);
        let new_target = (target.weekly_target_sets + delta_sets)
            .round()
            .clamp(4.0, 26.0);
        target.weekly_target_sets = new_target;
        target.weekly_min_sets = (new_target * 0.55).round().clamp(2.0, new_target);
        target.updated_at = now_ms / 1000;
        let _ = self.store.upsert_muscle_target(&target);
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_muscle_recovery_hours(
        &mut self,
        muscle: MuscleGroup,
        delta_hours: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let mut target = self.muscle_target_for(muscle);
        let new_hours = (target.recovery_hours + delta_hours)
            .round()
            .clamp(24.0, 96.0);
        target.recovery_hours = new_hours;
        target.updated_at = now_ms / 1000;
        let _ = self.store.upsert_muscle_target(&target);
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn reset_muscle_targets(&mut self, now_ms: i64, tx: &mut Tx) {
        let _ = self.store.reset_muscle_targets_to_defaults(now_ms / 1000);
        self.expanded_muscle_targets.clear();
        self.muscle_editor_note = None;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn open_equipment_manager(&mut self, tx: &mut Tx) {
        self.overlay = Overlay::None;
        self.screen = Screen::EquipmentManager;
        self.sync_keep_screen_on();
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn close_equipment_manager(&mut self, now_ms: i64, tx: &mut Tx) {
        self.screen = Screen::Today;
        self.sync_keep_screen_on();
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    // -------------------------------------------------------------------------
    // Equipment Manager Actions (Typed Constraints & Weighted Bands)
    // -------------------------------------------------------------------------

    pub fn toggle_equipment(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            eq.available = !eq.available;
            eq.updated_at = now_sec;
            let _ = self.store.upsert_location_equipment(eq);
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_free_weight_cap_in_unit(
        &mut self,
        equipment_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::FreeWeight {
                min_lb, max_lb, ..
            } = &mut eq.constraint
            {
                *max_lb = step_canonical_lb_by_display_delta(*max_lb, delta_display, unit)
                    .clamp((*min_lb).max(0.25), 250.0);
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_station_max_added_weight_in_unit(
        &mut self,
        equipment_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::Station {
                supports_added_weight: true,
                max_added_weight_lb,
                ..
            } = &mut eq.constraint
            {
                let cur = max_added_weight_lb.unwrap_or(90.0);
                *max_added_weight_lb = Some(
                    step_canonical_lb_by_display_delta(cur, delta_display, unit).clamp(0.0, 300.0),
                );
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn open_increment_editor(&mut self, equipment_id: &str, tx: &mut Tx) {
        let Some(eq) = self
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == equipment_id)
        else {
            return;
        };
        let Some(step) = eq.constraint.weight_increment_lb() else {
            return;
        };
        self.increment_input = TextEdit::new(format_lb(
            crate::units::display_step_in_unit(step, self.units.weight),
        ));
        self.pin_input = match &eq.constraint {
            EquipmentConstraint::SelectorizedStack {
                add_on_pin_lb: Some(pin),
                ..
            } if *pin > 0.0 => TextEdit::new(self.units.format_weight_value(*pin)),
            _ => TextEdit::default(),
        };
        self.increment_error = None;
        self.overlay = Overlay::EditWeightIncrement {
            equipment_id: equipment_id.to_string(),
        };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn set_equipment_increment(
        &mut self,
        equipment_id: &str,
        increment_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        if !increment_lb.is_finite() || increment_lb < 0.25 || increment_lb > 100.0 {
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        let step = round2_lb(increment_lb);
        let now_sec = now_ms / 1000;
        let mut updated = false;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            match &mut eq.constraint {
                EquipmentConstraint::FreeWeight {
                    increment_lb: cur,
                    discrete_lb,
                    ..
                } => {
                    *cur = step;
                    *discrete_lb = None;
                    updated = true;
                }
                EquipmentConstraint::PlateLoaded {
                    smallest_plate_pair_lb,
                    ..
                } => {
                    *smallest_plate_pair_lb = step;
                    updated = true;
                }
                EquipmentConstraint::SelectorizedStack {
                    increment_lb: cur, ..
                } => {
                    *cur = step;
                    updated = true;
                }
                EquipmentConstraint::Station {
                    supports_added_weight: true,
                    added_weight_increment_lb,
                    ..
                } => {
                    *added_weight_increment_lb = Some(step);
                    updated = true;
                }
                _ => {}
            }
            if updated {
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        if updated {
            if matches!(
                &self.overlay,
                Overlay::EditWeightIncrement {
                    equipment_id: open_id
                } if open_id == equipment_id
            ) {
                self.increment_input = TextEdit::new(format_lb(
            crate::units::display_step_in_unit(step, self.units.weight),
        ));
                self.increment_error = None;
            }
            self.recompute_plan(now_ms);
            self.refresh_active_weight_constraints();
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn set_stack_add_on_pin(
        &mut self,
        equipment_id: &str,
        pin_lb: Option<f32>,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let normalized = match pin_lb {
            Some(v) if v.is_finite() && v > 0.0 => Some(round2_lb(v).clamp(0.25, 50.0)),
            _ => None,
        };
        let now_sec = now_ms / 1000;
        let mut updated = false;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::SelectorizedStack { add_on_pin_lb, .. } = &mut eq.constraint
            {
                *add_on_pin_lb = normalized;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
                updated = true;
            }
        }
        if updated {
            if matches!(
                &self.overlay,
                Overlay::EditWeightIncrement {
                    equipment_id: open_id
                } if open_id == equipment_id
            ) {
                self.pin_input = normalized
                    .map(|p| TextEdit::new(self.units.format_weight_value(p)))
                    .unwrap_or_default();
                self.increment_error = None;
            }
            self.recompute_plan(now_ms);
            self.refresh_active_weight_constraints();
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn apply_custom_increment(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let unit = self.units.weight;
        let (min_step, max_step) = unit.increment_bounds();
        let (min_pin, max_pin) = unit.pin_bounds();
        let raw_step = self.increment_input.text.trim();
        let parsed_step = match raw_step.parse::<f32>() {
            Ok(v) if v.is_finite() && (min_step..=max_step).contains(&v) => {
                self.units.to_canonical_lb(v)
            }
            _ => {
                self.increment_error = Some(format!(
                    "Enter a step between {} and {} {}.",
                    format_lb(min_step),
                    format_lb(max_step),
                    unit.short()
                ));
                tx.haptic(Haptic::Notify(HapticOutcome::Warning));
                return;
            }
        };

        let is_stack = self
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == equipment_id)
            .is_some_and(|e| matches!(e.constraint, EquipmentConstraint::SelectorizedStack { .. }));

        let parsed_pin = if is_stack {
            let raw_pin = self.pin_input.text.trim();
            if raw_pin.is_empty() || raw_pin.eq_ignore_ascii_case("none") {
                None
            } else {
                match raw_pin.parse::<f32>() {
                    Ok(v) if v.is_finite() && v == 0.0 => None,
                    Ok(v) if v.is_finite() && (min_pin..=max_pin).contains(&v) => {
                        Some(self.units.to_canonical_lb(v))
                    }
                    _ => {
                        self.increment_error = Some(format!(
                            "Add-on pin must be blank (none) or {}–{} {}.",
                            format_lb(min_pin),
                            format_lb(max_pin),
                            unit.short()
                        ));
                        tx.haptic(Haptic::Notify(HapticOutcome::Warning));
                        return;
                    }
                }
            }
        } else {
            None
        };

        let now_sec = now_ms / 1000;
        let mut updated = false;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            match &mut eq.constraint {
                EquipmentConstraint::FreeWeight {
                    increment_lb,
                    discrete_lb,
                    ..
                } => {
                    *increment_lb = parsed_step;
                    *discrete_lb = None;
                    updated = true;
                }
                EquipmentConstraint::PlateLoaded {
                    smallest_plate_pair_lb,
                    ..
                } => {
                    *smallest_plate_pair_lb = parsed_step;
                    updated = true;
                }
                EquipmentConstraint::SelectorizedStack {
                    increment_lb,
                    add_on_pin_lb,
                    ..
                } => {
                    *increment_lb = parsed_step;
                    *add_on_pin_lb = parsed_pin;
                    updated = true;
                }
                EquipmentConstraint::Station {
                    supports_added_weight: true,
                    added_weight_increment_lb,
                    ..
                } => {
                    *added_weight_increment_lb = Some(parsed_step);
                    updated = true;
                }
                _ => {}
            }
            if updated {
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }

        if updated {
            self.increment_error = None;
            self.overlay = Overlay::EquipmentEditor {
                equipment_id: equipment_id.to_string(),
            };
            self.recompute_plan(now_ms);
            self.refresh_active_weight_constraints();
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        }
    }

    // -------------------------------------------------------------------------
    // Full-Screen Typed Equipment Editor Actions (Issue #30)
    // -------------------------------------------------------------------------

    pub fn open_equipment_editor(&mut self, equipment_id: &str, tx: &mut Tx) {
        if !self
            .location_equipment
            .iter()
            .any(|e| e.equipment_id == equipment_id)
        {
            return;
        }
        self.eq_discrete_input = TextEdit::default();
        self.eq_editor_feedback = None;
        self.eq_show_plate_inventory = false;
        self.eq_expanded_band_id = None;
        self.overlay = Overlay::EquipmentEditor {
            equipment_id: equipment_id.to_string(),
        };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn adjust_free_weight_min(
        &mut self,
        equipment_id: &str,
        delta_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::FreeWeight { min_lb, max_lb, .. } = &mut eq.constraint {
                *min_lb = round2_lb(*min_lb + delta_lb).clamp(0.25, (*max_lb).max(0.25));
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.eq_editor_feedback = None;
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_free_weight_min_in_unit(
        &mut self,
        equipment_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::FreeWeight { min_lb, max_lb, .. } = &mut eq.constraint {
                *min_lb = step_canonical_lb_by_display_delta(*min_lb, delta_display, unit)
                    .clamp(0.25, (*max_lb).max(0.25));
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.eq_editor_feedback = None;
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn set_free_weight_mode_range(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::FreeWeight { discrete_lb, .. } = &mut eq.constraint {
                *discrete_lb = None;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.eq_editor_feedback = None;
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn set_free_weight_mode_discrete(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::FreeWeight {
                min_lb,
                max_lb,
                increment_lb,
                discrete_lb,
                ..
            } = &mut eq.constraint
            {
                let needs_seed = discrete_lb.as_ref().is_none_or(|l| l.is_empty());
                if needs_seed {
                    let step = if increment_lb.is_finite() && *increment_lb > 0.0 {
                        *increment_lb
                    } else {
                        5.0
                    };
                    let mut seeded = Vec::new();
                    let mut w = min_lb.max(0.25);
                    let hi = max_lb.max(w);
                    while w <= hi + 1e-3 && seeded.len() < 24 {
                        seeded.push(round2_lb(w));
                        w += step;
                    }
                    if seeded.is_empty() {
                        seeded.push(round2_lb(hi));
                    } else if seeded.last().copied().unwrap_or(0.0) < hi - 1e-3 && seeded.len() < 24
                    {
                        seeded.push(round2_lb(hi));
                    }
                    *discrete_lb = Some(seeded);
                }
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.eq_editor_feedback = None;
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn add_free_weight_discrete(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let unit = self.units.weight;
        let (min_disp, max_disp) = match unit {
            WeightUnit::Lb => (0.25_f32, 500.0_f32),
            WeightUnit::Kg => (0.125_f32, 250.0_f32),
        };
        let raw = self.eq_discrete_input.text.trim();
        let parsed = match raw.parse::<f32>() {
            Ok(v) if v.is_finite() && (min_disp..=max_disp).contains(&v) => {
                to_canonical_lb(v, unit)
            }
            _ => {
                self.eq_editor_feedback = Some(format!(
                    "Enter a weight between {} and {} {}.",
                    format_lb(min_disp),
                    format_lb(max_disp),
                    unit.short()
                ));
                tx.haptic(Haptic::Notify(HapticOutcome::Warning));
                return;
            }
        };

        let now_sec = now_ms / 1000;
        let mut updated = false;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::FreeWeight {
                min_lb,
                max_lb,
                discrete_lb,
                ..
            } = &mut eq.constraint
            {
                let list = discrete_lb.get_or_insert_with(Vec::new);
                if !list.iter().any(|&w| (w - parsed).abs() < 0.01) {
                    list.push(parsed);
                    list.sort_by(|a, b| a.total_cmp(b));
                }
                if let (Some(&lo), Some(&hi)) = (list.first(), list.last()) {
                    *min_lb = lo;
                    *max_lb = hi;
                }
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
                updated = true;
            }
        }
        if updated {
            self.eq_discrete_input = TextEdit::default();
            self.eq_editor_feedback = None;
            self.recompute_plan(now_ms);
            self.refresh_active_weight_constraints();
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        }
    }

    pub fn remove_free_weight_discrete(
        &mut self,
        equipment_id: &str,
        weight_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let mut blocked_last = false;
        let mut updated = false;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::FreeWeight {
                min_lb,
                max_lb,
                discrete_lb: Some(list),
                ..
            } = &mut eq.constraint
            {
                if list.len() <= 1 {
                    blocked_last = true;
                } else {
                    list.retain(|&w| (w - weight_lb).abs() >= 0.01);
                    if let (Some(&lo), Some(&hi)) = (list.first(), list.last()) {
                        *min_lb = lo;
                        *max_lb = hi;
                    }
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                    updated = true;
                }
            }
        }
        if blocked_last {
            self.eq_editor_feedback =
                Some("Keep at least 1 weight or switch to Even Steps.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
        } else if updated {
            self.eq_editor_feedback = None;
            self.recompute_plan(now_ms);
            self.refresh_active_weight_constraints();
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn set_plate_bar_weight(
        &mut self,
        equipment_id: &str,
        bar_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let next_bar = round2_lb(bar_lb).clamp(0.0, 300.0);
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::PlateLoaded {
                bar_weight_lb,
                max_total_lb,
                ..
            } = &mut eq.constraint
            {
                *bar_weight_lb = next_bar;
                if let Some(max_v) = max_total_lb.as_mut() {
                    if *max_v < next_bar {
                        *max_v = next_bar;
                    }
                }
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.eq_editor_feedback = None;
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_plate_bar_weight(
        &mut self,
        equipment_id: &str,
        delta_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let cur = self
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == equipment_id)
            .and_then(|e| match e.constraint {
                EquipmentConstraint::PlateLoaded { bar_weight_lb, .. } => Some(bar_weight_lb),
                _ => None,
            })
            .unwrap_or(45.0);
        self.set_plate_bar_weight(equipment_id, cur + delta_lb, now_ms, tx);
    }

    pub fn adjust_plate_bar_weight_in_unit(
        &mut self,
        equipment_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let cur = self
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == equipment_id)
            .and_then(|e| match e.constraint {
                EquipmentConstraint::PlateLoaded { bar_weight_lb, .. } => Some(bar_weight_lb),
                _ => None,
            })
            .unwrap_or(45.0);
        let next = step_canonical_lb_by_display_delta(cur, delta_display, self.units.weight);
        self.set_plate_bar_weight(equipment_id, next, now_ms, tx);
    }

    pub fn toggle_plate_inventory_visible(&mut self, tx: &mut Tx) {
        self.eq_show_plate_inventory = !self.eq_show_plate_inventory;
        tx.haptic(Haptic::Selection);
    }

    pub fn set_plate_inventory_enabled(
        &mut self,
        equipment_id: &str,
        enabled: bool,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::PlateLoaded { plate_pairs, .. } = &mut eq.constraint {
                if enabled {
                    if plate_pairs.as_ref().is_none_or(|p| p.is_empty()) {
                        *plate_pairs = Some(vec![
                            (45.0, 4),
                            (35.0, 2),
                            (25.0, 2),
                            (10.0, 2),
                            (5.0, 2),
                            (2.5, 2),
                        ]);
                    }
                } else {
                    *plate_pairs = None;
                }
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_plate_pair_count(
        &mut self,
        equipment_id: &str,
        plate_lb: f32,
        delta: i8,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::PlateLoaded { plate_pairs, .. } = &mut eq.constraint {
                let list = plate_pairs.get_or_insert_with(Vec::new);
                if let Some((_, count)) = list.iter_mut().find(|(w, _)| (*w - plate_lb).abs() < 0.01)
                {
                    let next = (*count as i16 + delta as i16).clamp(0, 20) as u8;
                    if next == 0 {
                        list.retain(|(w, _)| (*w - plate_lb).abs() >= 0.01);
                    } else {
                        *count = next;
                    }
                } else if delta > 0 {
                    list.push((round2_lb(plate_lb), (delta as u8).clamp(1, 20)));
                }
                list.sort_by(|a, b| b.0.total_cmp(&a.0));
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_stack_min(
        &mut self,
        equipment_id: &str,
        delta_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::SelectorizedStack { min_lb, max_lb, .. } = &mut eq.constraint
            {
                *min_lb = round2_lb(*min_lb + delta_lb).clamp(0.0, (*max_lb).max(0.0));
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_stack_min_in_unit(
        &mut self,
        equipment_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::SelectorizedStack { min_lb, max_lb, .. } = &mut eq.constraint
            {
                *min_lb = step_canonical_lb_by_display_delta(*min_lb, delta_display, unit)
                    .clamp(0.0, (*max_lb).max(0.0));
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn set_stack_pulley_ratio(
        &mut self,
        equipment_id: &str,
        ratio: anyset_domain::PulleyRatio,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::SelectorizedStack { pulley_ratio, .. } = &mut eq.constraint
            {
                *pulley_ratio = ratio;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_expand_band(&mut self, band_id: &str, tx: &mut Tx) {
        if self.eq_expanded_band_id.as_deref() == Some(band_id) {
            self.eq_expanded_band_id = None;
        } else {
            self.eq_expanded_band_id = Some(band_id.to_string());
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_band_effective_lb(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        delta_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    b.effective_lb = round2_lb(b.effective_lb + delta_lb).clamp(2.5, 250.0);
                    bands.sort_by(|a, b| a.effective_lb.total_cmp(&b.effective_lb));
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_band_effective_in_unit(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    b.effective_lb =
                        step_canonical_lb_by_display_delta(b.effective_lb, delta_display, unit)
                            .clamp(2.5, 250.0);
                    bands.sort_by(|a, b| a.effective_lb.total_cmp(&b.effective_lb));
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn set_band_stretch_range_mode(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        use_range: bool,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    if use_range {
                        if b.min_lb.is_none() || b.max_lb.is_none() {
                            let lo = (b.effective_lb * 0.7).round().max(1.0);
                            let hi = (b.effective_lb * 1.3).round().max(lo + 5.0);
                            b.min_lb = Some(lo);
                            b.max_lb = Some(hi);
                        }
                    } else {
                        b.min_lb = None;
                        b.max_lb = None;
                    }
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_band_min_lb(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        delta_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    let hi = b.max_lb.unwrap_or((b.effective_lb * 1.3).round());
                    let cur = b.min_lb.unwrap_or((b.effective_lb * 0.7).round());
                    let next = round2_lb(cur + delta_lb).clamp(1.0, hi.max(1.0));
                    b.min_lb = Some(next);
                    b.max_lb = Some(hi.max(next));
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_band_min_in_unit(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    let hi = b.max_lb.unwrap_or((b.effective_lb * 1.3).round());
                    let cur = b.min_lb.unwrap_or((b.effective_lb * 0.7).round());
                    let next = step_canonical_lb_by_display_delta(cur, delta_display, unit)
                        .clamp(1.0, hi.max(1.0));
                    b.min_lb = Some(next);
                    b.max_lb = Some(hi.max(next));
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_band_max_lb(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        delta_lb: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    let lo = b.min_lb.unwrap_or((b.effective_lb * 0.7).round().max(1.0));
                    let cur = b.max_lb.unwrap_or((b.effective_lb * 1.3).round());
                    let next = round2_lb(cur + delta_lb).clamp(lo, 400.0);
                    b.min_lb = Some(lo);
                    b.max_lb = Some(next);
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_band_max_in_unit(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    let lo = b.min_lb.unwrap_or((b.effective_lb * 0.7).round().max(1.0));
                    let cur = b.max_lb.unwrap_or((b.effective_lb * 1.3).round());
                    let next = step_canonical_lb_by_display_delta(cur, delta_display, unit)
                        .clamp(lo, 400.0);
                    b.min_lb = Some(lo);
                    b.max_lb = Some(next);
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn set_band_color_tag(
        &mut self,
        equipment_id: &str,
        band_id: &str,
        color: Option<&'static str>,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                if let Some(b) = bands.iter_mut().find(|b| b.id == band_id) {
                    b.color_tag = color.map(|c| c.to_string());
                    eq.updated_at = now_sec;
                    let _ = self.store.upsert_location_equipment(eq);
                }
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_band_use_standalone(
        &mut self,
        equipment_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { uses, .. } = &mut eq.constraint {
                uses.standalone = !uses.standalone;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_band_use_assistance(
        &mut self,
        equipment_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::ResistanceBands { uses, .. } = &mut eq.constraint {
                uses.assistance = !uses.assistance;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_station_supports_added_weight(
        &mut self,
        equipment_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::Station {
                supports_added_weight,
                max_added_weight_lb,
                added_weight_increment_lb,
            } = &mut eq.constraint
            {
                *supports_added_weight = !*supports_added_weight;
                if *supports_added_weight {
                    if max_added_weight_lb.is_none() {
                        *max_added_weight_lb = Some(90.0);
                    }
                    if added_weight_increment_lb.is_none() {
                        *added_weight_increment_lb = Some(5.0);
                    }
                }
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn remove_equipment_and_close_editor(
        &mut self,
        equipment_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let _ = self
            .store
            .delete_location_equipment(&self.active_location_id, equipment_id, now_sec);
        self.overlay = Overlay::None;
        self.eq_expanded_band_id = None;
        self.eq_editor_feedback = None;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    /// Computes a concise live `"WHAT THIS CHANGES"` readout using the engine's actual
    /// `prescribe_exercise` / `available_settings_lb` math for a representative exercise.
    pub fn equipment_live_preview(&self, eq: &LocationEquipment) -> String {
        if !eq.available {
            return "Turned off — exercises using this gear are skipped at this location.".into();
        }
        let unit = self.units.weight;
        let unit_s = unit.short();
        match &eq.constraint {
            EquipmentConstraint::FreeWeight {
                per_hand,
                discrete_lb,
                ..
            } => {
                let preferred_id = match eq.equipment_id.as_str() {
                    "dumbbell_pair" => Some("db-bench-press"),
                    "wall_ball" => Some("wall-ball"),
                    _ => None,
                };
                let spec = preferred_id
                    .and_then(|id| self.catalog.get(id))
                    .filter(|s| s.primary_equipment == eq.equipment_id)
                    .or_else(|| {
                        self.catalog
                            .all()
                            .find(|s| s.primary_equipment == eq.equipment_id && s.is_compound)
                    })
                    .or_else(|| {
                        self.catalog
                            .all()
                            .find(|s| s.primary_equipment == eq.equipment_id)
                    });

                let settings = eq.constraint.available_settings_lb();
                let unit_ea = if *per_hand {
                    format!("{unit_s} ea")
                } else {
                    unit_s.to_string()
                };
                if let Some(ex) = spec {
                    let e1rm = anyset_engine::best_exercise_e1rm_lb(&ex.id, &self.history)
                        .unwrap_or(if *per_hand { 165.0 } else { 55.0 });
                    let p = anyset_engine::prescribe_exercise(
                        &self.catalog,
                        ex,
                        &self.location_equipment,
                        e1rm,
                        2.0,
                    );
                    let suffix = if p.cap_adaptation.is_some() {
                        " (capped)"
                    } else if discrete_lb.as_ref().is_some_and(|l| !l.is_empty()) {
                        " (discrete)"
                    } else {
                        ""
                    };
                    let name = if ex.id == "db-bench-press" {
                        "DB Chest Press"
                    } else {
                        ex.name.as_str()
                    };
                    format!(
                        "{name} here: {} {unit_ea} × {}–{} reps{suffix}",
                        self.units.format_weight_value(p.display_setting_lb),
                        p.reps_min,
                        p.reps_max
                    )
                } else if let (Some(&lo), Some(&hi)) = (settings.first(), settings.last()) {
                    format!(
                        "{} weights available: {}–{} {unit_ea}",
                        settings.len(),
                        self.units.format_weight_value(lo),
                        self.units.format_weight_value(hi)
                    )
                } else {
                    "No weights configured.".into()
                }
            }
            EquipmentConstraint::PlateLoaded {
                smallest_plate_pair_lb,
                plate_pairs,
                ..
            } => {
                let ex_label = match eq.equipment_id.as_str() {
                    "olympic_barbell" => "Barbell Bench",
                    "ez_curl_bar" => "EZ Curl",
                    "trap_bar" => "Trap Bar Deadlift",
                    "leg_press" => "Leg Press",
                    "sled_turf" => "Sled Push",
                    _ => equipment_label(&eq.equipment_id),
                };
                let settings = eq.constraint.available_settings_lb();
                let lo = settings.first().copied().unwrap_or(0.0);
                let hi = settings.last().copied().unwrap_or(lo);
                if plate_pairs.as_ref().is_some_and(|p| !p.is_empty()) {
                    format!(
                        "{ex_label}: {} achievable loads ({}–{} {unit_s}) from inventory",
                        settings.len(),
                        self.units.format_weight_value(lo),
                        self.units.format_weight_value(hi)
                    )
                } else {
                    let step = if smallest_plate_pair_lb.is_finite() && *smallest_plate_pair_lb > 0.0
                    {
                        *smallest_plate_pair_lb
                    } else {
                        5.0
                    };
                    format!(
                        "{ex_label}: {}–{} {unit_s} in {} {unit_s} jumps",
                        self.units.format_weight_value(lo),
                        self.units.format_weight_value(hi),
                        format_lb(display_step_in_unit(step, unit))
                    )
                }
            }
            EquipmentConstraint::SelectorizedStack {
                min_lb,
                max_lb,
                increment_lb,
                add_on_pin_lb,
                pulley_ratio,
            } => {
                let name = equipment_label(&eq.equipment_id);
                let pin_note = match add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0) {
                    Some(p) => format!(" · +{} pin", self.units.format_weight_value(p)),
                    None => String::new(),
                };
                match pulley_ratio {
                    anyset_domain::PulleyRatio::TwoToOne => format!(
                        "{name}: {}–{} {unit_s} pin ({}–{} {unit_s} felt · 2:1){pin_note}",
                        self.units.format_weight_value(*min_lb),
                        self.units.format_weight_value(*max_lb),
                        self.units.format_weight_value(*min_lb / 2.0),
                        self.units.format_weight_value(*max_lb / 2.0)
                    ),
                    anyset_domain::PulleyRatio::OneToOne => format!(
                        "{name}: {}–{} {unit_s} in {} {unit_s} steps{pin_note}",
                        self.units.format_weight_value(*min_lb),
                        self.units.format_weight_value(*max_lb),
                        format_lb(display_step_in_unit(
                            if increment_lb.is_finite() && *increment_lb > 0.0 {
                                *increment_lb
                            } else {
                                10.0
                            },
                            unit
                        ))
                    ),
                }
            }
            EquipmentConstraint::ResistanceBands { bands, uses, .. } => {
                if bands.is_empty() {
                    return "No bands added — band exercises and assistance unavailable.".into();
                }
                let settings = eq.constraint.available_settings_lb();
                if uses.assistance {
                    let mut desc: Vec<String> = settings
                        .iter()
                        .rev()
                        .take(4)
                        .map(|w| self.units.format_weight_value(*w))
                        .collect();
                    if desc.is_empty() {
                        desc.push("0".into());
                    }
                    format!("Pull-up help: {} {unit_s}, then BW", desc.join(", "))
                } else if uses.cap_boost {
                    let lo = settings.first().copied().unwrap_or(0.0);
                    let hi = settings.last().copied().unwrap_or(lo);
                    format!(
                        "Cap boost: +{} to +{} {unit_s} added to capped DB lifts",
                        self.units.format_weight_value(lo),
                        self.units.format_weight_value(hi)
                    )
                } else if uses.standalone {
                    let shown: Vec<String> = settings
                        .iter()
                        .take(5)
                        .map(|w| self.units.format_weight_value(*w))
                        .collect();
                    format!("Band lifts: {} {unit_s} available", shown.join(", "))
                } else {
                    "No uses enabled — toggle at least one use above.".into()
                }
            }
            EquipmentConstraint::Station {
                supports_added_weight,
                max_added_weight_lb,
                added_weight_increment_lb,
            } => {
                if *supports_added_weight {
                    let label = match eq.equipment_id.as_str() {
                        "pullup_bar" => "Weighted Pull-Ups",
                        "dip_station" => "Weighted Dips",
                        _ => equipment_label(&eq.equipment_id),
                    };
                    let max_lb = max_added_weight_lb.unwrap_or(90.0);
                    let step = added_weight_increment_lb
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .unwrap_or(5.0);
                    format!(
                        "{label}: BW up to +{} {unit_s} ({} {unit_s} step)",
                        self.units.format_weight_value(max_lb),
                        format_lb(display_step_in_unit(step, unit))
                    )
                } else {
                    "Availability only — exercises using this station are enabled.".into()
                }
            }
        }
    }

    pub fn adjust_new_band_lb(&mut self, delta: i16, tx: &mut Tx) {
        self.new_band_lb = round2_lb(self.new_band_lb + delta as f32).clamp(5.0, 150.0);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_new_band_in_unit(&mut self, delta_display: f32, tx: &mut Tx) {
        self.new_band_lb = step_canonical_lb_by_display_delta(
            self.new_band_lb,
            delta_display,
            self.units.weight,
        )
        .clamp(5.0, 150.0);
        tx.haptic(Haptic::Selection);
    }

    pub fn add_weighted_band(&mut self, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == "resistance_bands")
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                let w = round2_lb(self.new_band_lb);
                bands.push(BandSpec {
                    id: format!("band-{}", Uuid::now_v7()),
                    effective_lb: w,
                    min_lb: Some((w * 0.7).round()),
                    max_lb: Some((w * 1.3).round()),
                    color_tag: None,
                });
                bands.sort_by(|a, b| a.effective_lb.total_cmp(&b.effective_lb));
                eq.available = true;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn remove_weighted_band(&mut self, band_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| matches!(e.constraint, EquipmentConstraint::ResistanceBands { .. }))
        {
            if let EquipmentConstraint::ResistanceBands { bands, .. } = &mut eq.constraint {
                bands.retain(|b| b.id != band_id);
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        if self.eq_expanded_band_id.as_deref() == Some(band_id) {
            self.eq_expanded_band_id = None;
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_band_stacking(&mut self, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == "resistance_bands")
        {
            if let EquipmentConstraint::ResistanceBands { allow_stacking, .. } = &mut eq.constraint {
                *allow_stacking = !*allow_stacking;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_band_cap_boost(&mut self, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == "resistance_bands")
        {
            if let EquipmentConstraint::ResistanceBands { uses, .. } = &mut eq.constraint {
                uses.cap_boost = !uses.cap_boost;
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_plate_max_in_unit(
        &mut self,
        equipment_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::PlateLoaded {
                bar_weight_lb,
                max_total_lb,
                ..
            } = &mut eq.constraint
            {
                let cur = max_total_lb.unwrap_or(405.0);
                *max_total_lb = Some(
                    step_canonical_lb_by_display_delta(cur, delta_display, unit)
                        .clamp((*bar_weight_lb).max(15.0), 1200.0),
                );
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_stack_cap_in_unit(
        &mut self,
        equipment_id: &str,
        delta_display: f32,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let now_sec = now_ms / 1000;
        let unit = self.units.weight;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::SelectorizedStack { min_lb, max_lb, .. } = &mut eq.constraint {
                *max_lb = step_canonical_lb_by_display_delta(*max_lb, delta_display, unit)
                    .clamp((*min_lb).max(5.0), 500.0);
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        self.refresh_active_weight_constraints();
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_stack_pulley(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        if let Some(eq) = self
            .location_equipment
            .iter_mut()
            .find(|e| e.equipment_id == equipment_id)
        {
            if let EquipmentConstraint::SelectorizedStack { pulley_ratio, .. } = &mut eq.constraint {
                *pulley_ratio = match pulley_ratio {
                    anyset_domain::PulleyRatio::OneToOne => anyset_domain::PulleyRatio::TwoToOne,
                    anyset_domain::PulleyRatio::TwoToOne => anyset_domain::PulleyRatio::OneToOne,
                };
                eq.updated_at = now_sec;
                let _ = self.store.upsert_location_equipment(eq);
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn add_equipment_to_location(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        let item = default_equipment_item(&self.active_location_id, equipment_id, now_sec);
        let _ = self.store.upsert_location_equipment(&item);
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn remove_equipment_from_location(&mut self, equipment_id: &str, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        let _ = self
            .store
            .delete_location_equipment(&self.active_location_id, equipment_id, now_sec);
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn create_custom_location(&mut self, now_ms: i64, tx: &mut Tx) {
        let now_sec = now_ms / 1000;
        let raw_name = self.new_location_name.text.trim().to_string();
        let name = if raw_name.is_empty() {
            format!("Gym {}", self.locations.len() + 1)
        } else {
            raw_name
        };
        let loc_id = format!("loc-{}", Uuid::now_v7());
        let loc = Location {
            id: loc_id.clone(),
            name,
            kind: self.new_location_preset.kind_tag().into(),
            is_default: false,
            updated_at: now_sec,
        };
        let _ = self.store.upsert_location(&loc);
        for &eq_id in self.new_location_preset.default_equipment_ids() {
            let item = default_equipment_item(&loc_id, eq_id, now_sec);
            let _ = self.store.upsert_location_equipment(&item);
        }
        self.active_location_id = loc_id;
        self.new_location_name = TextEdit::default();
        self.overlay = Overlay::None;
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn delete_location_by_id(&mut self, location_id: &str, now_ms: i64, tx: &mut Tx) {
        if self.locations.len() <= 1 {
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        let now_sec = now_ms / 1000;
        let _ = self.store.delete_location(location_id, now_sec);
        if self.renaming_location_id.as_deref() == Some(location_id) {
            self.renaming_location_id = None;
            self.rename_location_input = TextEdit::default();
        }
        if self.active_location_id == location_id {
            if let Some(fallback) = self.locations.iter().find(|l| l.id != location_id) {
                self.active_location_id = fallback.id.clone();
            }
        }
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    // -------------------------------------------------------------------------
    // Workout Execution Actions
    // -------------------------------------------------------------------------

    pub fn start_workout(&mut self, now_ms: i64, tx: &mut Tx) {
        if self.active.is_some() && self.screen != Screen::Summary {
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        if self.plan.blocks.is_empty() {
            return;
        }
        let plan = self.plan.clone();
        let location_id = self.active_location_id.clone();
        self.start_session_from_planned(
            plan,
            location_id,
            None,
            None,
            self.include_warmup,
            self.include_plyo,
            self.include_cardio,
            self.include_stretch,
            self.include_pre_set_warmups,
            self.pre_set_warmup_mode,
            now_ms,
            tx,
        );
        self.added_plan_exercise_ids.clear();
    }

    /// Shared session launcher used by Today (`start_workout`), OpenSet import, and Custom Workouts.
    /// Enforces the active-workout guard and resolves equipment from `location_id` without
    /// mutating Today's `active_location_id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_session_from_planned(
        &mut self,
        plan: PlannedWorkout,
        location_id: String,
        custom_workout_name: Option<String>,
        custom_workout_id: Option<String>,
        include_warmup: bool,
        include_plyo: bool,
        include_cardio: bool,
        include_stretch: bool,
        include_pre_set_warmups: bool,
        pre_set_warmup_mode: PreSetWarmupMode,
        now_ms: i64,
        tx: &mut Tx,
    ) -> bool {
        if self.active.is_some() && self.screen != Screen::Summary {
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return false;
        }
        if plan.blocks.is_empty() {
            return false;
        }
        let now_sec = now_ms / 1000;
        let session_id = format!("sess-{}", Uuid::now_v7());

        let session = WorkoutSession {
            id: session_id.clone(),
            location_id: location_id.clone(),
            name: custom_workout_name.clone(),
            started_at: now_sec,
            ended_at: None,
            target_duration_min: plan.target_duration_min,
            recommended_split: plan.recommended_split,
            chosen_split: plan.chosen_split,
            include_warmup,
            include_plyo,
            include_cardio,
            include_stretch,
            status: "active".into(),
        };
        let _ = self.store.upsert_workout_session(&session, now_sec);

        let mut active_blocks = Vec::new();
        for (idx, pb) in plan.blocks.iter().enumerate() {
            let block_id = format!("blk-{}", Uuid::now_v7());
            let first = pb.exercises.first().expect("planned block has exercise");
            let eb = ExerciseBlock {
                id: block_id.clone(),
                session_id: session_id.clone(),
                block_order: idx as u16,
                execution_mode: pb.execution_mode,
                group_label: pb.group_label.clone(),
                group_slot: None,
                transition_sec: if pb.execution_mode == ExecutionMode::Superset {
                    Some(15)
                } else {
                    None
                },
                planned_exercise_id: first.exercise_id.clone(),
                cap_adaptation: first.cap_adaptation.clone(),
                tempo_cue: first.tempo_cue.clone(),
                burst_target_count: if pb.execution_mode == ExecutionMode::Cluster {
                    Some(3)
                } else {
                    None
                },
                block_time_cap_sec: pb.block_time_cap_sec,
                rest_between_sets_sec: pb.rest_between_sets_sec,
                intra_set_rest_sec: if pb.execution_mode == ExecutionMode::Cluster {
                    Some(15)
                } else {
                    None
                },
            };
            let _ = self.store.upsert_exercise_block(&eb, now_sec);

            active_blocks.push(ActiveBlock {
                block_id,
                execution_mode: pb.execution_mode,
                role: pb.role,
                group_label: pb.group_label.clone(),
                slots: pb.exercises.clone(),
                total_rounds: pb.sets,
                current_round: 1,
                active_slot: 0,
                rest_between_sets_sec: pb.rest_between_sets_sec,
                slot_warmup_idx: vec![0; pb.exercises.len()],
                slot_unit_overrides: vec![UnitOverride::default(); pb.exercises.len()],
                block_time_cap_sec: pb.block_time_cap_sec,
                work_interval_sec: pb.work_interval_sec,
                logged_sets: Vec::new(),
                completed: false,
            });
        }

        let has_warmup = include_warmup
            && (!plan.warmup_drills.is_empty() || !plan.warmup_ramp.is_empty());
        let session_eq = self.equipment_for_location(&location_id);
        let mut active = ActiveWorkout {
            session_id,
            location_id,
            split_kind: plan.chosen_split,
            recommended_split: plan.recommended_split,
            target_duration_min: plan.target_duration_min,
            last_active_screen: if has_warmup {
                ActiveScreenKind::Warmup
            } else {
                ActiveScreenKind::Workout
            },
            started_at_ms: now_ms,
            phase: WorkoutPhase::ActiveSet,
            warmup_drills: plan.warmup_drills,
            warmup_drill_idx: 0,
            warmup_ramp: plan.warmup_ramp,
            warmup_idx: 0,
            include_pre_set_warmups,
            pre_set_warmup_mode,
            blocks: active_blocks,
            block_idx: 0,
            stretch_ids: plan.stretch_exercise_ids,
            stretch_idx: 0,
            stretch_side: 0,
            stretch_started_at_ms: None,
            stretch_alert_fired: false,
            input_weight_lb: 0.0,
            input_reps: 10,
            input_rir: 2.0,
            max_display_weight_lb: None,
            weight_step_lb: 5.0,
            station_started_at_ms: now_ms,
            input_distance_m: 0.0,
            distance_step_m: 50.0,
            input_rpe: 8.0,
            erg_metric_axis: ErgMetricAxis::Distance,
            input_calories: 0.0,
            input_watts: 0.0,
            emom_last_rollover_min: 0,
            amrap_cap_alert_fired: false,
            interval_work_alert_fired: false,
            hands_free_myo_reps: self.default_hands_free_myo_reps,
            rest_started_at_ms: now_ms,
            rest_duration_sec: 120,
            rest_overrun_since_ms: None,
            timer_id: 0,
            rest_alert_fired: false,
            short_pause_burst: 0,
            last_logged_set_id: None,
            last_logged_block_idx: None,
            cta_lock_until_ms: 0,
            all_session_sets: Vec::new(),
            openset_preview: None,
            ended_at_ms: None,
            custom_workout_name,
            custom_workout_id,
        };
        Self::enter_current_slot_phase(&mut active);
        Self::sync_inputs_for_current_slot(&self.catalog, &session_eq, &mut active);

        self.active = Some(active);
        self.active_recovered = false;
        self.overlay = Overlay::None;
        self.screen = if has_warmup { Screen::Warmup } else { Screen::Workout };
        self.cancel_phase_timer();
        self.persist_active_checkpoint(now_ms);
        self.platform.request_notification_permission();
        self.sync_keep_screen_on();
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
        true
    }

    /// Rounding step for loads that no gym equipment constrains.
    pub(crate) fn unconstrained_step_lb(&self) -> f32 {
        match self.units.weight {
            WeightUnit::Lb => 5.0,
            WeightUnit::Kg => crate::units::to_canonical_lb(2.5, WeightUnit::Kg),
        }
    }

    /// Works out set 2 of a never-logged lift again after set 1 was logged or corrected.
    fn refresh_load_from_first_set(
        catalog: &ExerciseCatalog,
        location_equipment: &[LocationEquipment],
        unconstrained_step_lb: f32,
        active: &mut ActiveWorkout,
        block_idx: usize,
    ) {
        let Some(blk) = active.blocks.get_mut(block_idx) else {
            return;
        };
        for (slot_idx, slot) in blk.slots.iter_mut().enumerate() {
            if slot.load_basis == LoadBasis::Known {
                continue;
            }
            let mut rows = blk
                .logged_sets
                .iter()
                .filter(|row| !row.is_myo_mini && row.exercise_id == slot.exercise_id);
            let (Some(first), None) = (rows.next(), rows.next()) else {
                continue;
            };
            let logged = active.all_session_sets.iter().find(|ws| ws.id == first.set_id);
            let (basis, old_setting_lb) = (slot.load_basis, slot.display_setting_lb);
            if let (Some(ex), Some(logged)) = (catalog.get(&slot.exercise_id), logged) {
                slot.load_basis = LoadBasis::StartingGuess;
                if !retune_starting_guess(slot, ex, location_equipment, logged, unconstrained_step_lb) {
                    slot.load_basis = basis;
                }
            }
            if slot.load_basis != LoadBasis::FirstSet
                || block_idx != active.block_idx
                || slot_idx != blk.active_slot
            {
                continue;
            }
            let show_next = match active.phase {
                // The rest screen and its notification show the weight to set up for the next set.
                WorkoutPhase::LongRest => blk.execution_mode != ExecutionMode::Superset,
                // Set 2 is already on screen. Keep a weight the user picked for it.
                WorkoutPhase::ActiveSet => {
                    basis == LoadBasis::StartingGuess || active.input_weight_lb == old_setting_lb
                }
                _ => false,
            };
            if show_next {
                active.input_weight_lb = slot.display_setting_lb;
            }
        }
    }

    pub fn sync_inputs_for_current_slot(
        catalog: &ExerciseCatalog,
        location_equipment: &[LocationEquipment],
        active: &mut ActiveWorkout,
    ) {
        let Some(blk) = active.blocks.get(active.block_idx) else {
            return;
        };
        let Some(slot) = blk.slots.get(blk.active_slot) else {
            return;
        };
        // Start from the weight used on the previous set of this exercise, not the original target.
        let sets_of_this_exercise = blk
            .logged_sets
            .iter()
            .filter(|row| !row.is_myo_mini && row.exercise_id == slot.exercise_id)
            .count();
        let previous_weight_lb = blk
            .logged_sets
            .iter()
            .rev()
            .find(|row| !row.is_myo_mini && row.exercise_id == slot.exercise_id)
            .map(|row| row.display_weight_lb)
            // After a starting guess, set 2 uses the load worked out from set 1 instead.
            .filter(|_| slot.load_basis != LoadBasis::FirstSet || sets_of_this_exercise != 1);
        active.input_weight_lb = previous_weight_lb.unwrap_or(slot.display_setting_lb);
        active.input_reps = ((slot.reps_min + slot.reps_max) / 2).max(1);
        active.input_rir = slot.target_rir;
        active.short_pause_burst = 0;

        let (max_lb, step_lb) = catalog
            .get(&slot.exercise_id)
            .and_then(|ex| {
                location_equipment
                    .iter()
                    .find(|le| le.available && le.equipment_id == ex.primary_equipment)
            })
            .map(|le| {
                let step = match &le.constraint {
                    EquipmentConstraint::SelectorizedStack {
                        increment_lb,
                        add_on_pin_lb,
                        ..
                    } => add_on_pin_lb
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .unwrap_or(*increment_lb)
                        .max(0.25),
                    other => other.weight_increment_lb().unwrap_or(5.0).max(0.25),
                };
                (le.constraint.max_setting_lb(), step)
            })
            .unwrap_or((None, 5.0));

        active.max_display_weight_lb = max_lb;
        active.weight_step_lb = step_lb;
        if let (Some(previous), Some(max_lb)) = (previous_weight_lb, max_lb) {
            active.input_weight_lb = previous.min(max_lb);
        }

        // Default conditioning distance & increment based on equipment / station
        let eq = catalog
            .get(&slot.exercise_id)
            .map(|e| e.primary_equipment.as_str())
            .unwrap_or("");
        let (dist_m, step_m) = match eq {
            "sled_turf" => (50.0, 10.0),
            "ski_erg" | "rower" | "treadmill" => (1000.0, 100.0),
            "air_bike" => (1000.0, 200.0),
            "sandbag" => (100.0, 25.0),
            _ if slot.exercise_id == "running" => (1000.0, 100.0),
            _ => (0.0, 50.0),
        };
        active.input_distance_m = dist_m;
        active.distance_step_m = step_m;
        active.input_rpe = 8.0;
        active.erg_metric_axis = ErgMetricAxis::Distance;
        active.input_calories = 0.0;
        active.input_watts = 0.0;
        active.emom_last_rollover_min = 0;
        active.amrap_cap_alert_fired = false;
        active.interval_work_alert_fired = false;
    }

    pub fn set_erg_metric_axis(&mut self, axis: ErgMetricAxis, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.erg_metric_axis = axis;
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_calories(&mut self, delta: f32, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.input_calories = (active.input_calories + delta).max(0.0);
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_watts(&mut self, delta: f32, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.input_watts = (active.input_watts + delta).max(0.0);
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_amrap_cap_sec(&mut self, delta_sec: i32, now_ms: i64, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        let Some(blk) = active.blocks.get_mut(active.block_idx) else {
            return;
        };
        if blk.execution_mode != ExecutionMode::Amrap || !blk.logged_sets.is_empty() {
            return;
        }
        let cur = blk.block_time_cap_sec.unwrap_or(600) as i32;
        let next = (cur + delta_sec).clamp(60, 3600) as u32;
        blk.block_time_cap_sec = Some(next);
        active.amrap_cap_alert_fired = false;
        if let Ok(blocks) = self.store.list_exercise_blocks(&active.session_id) {
            if let Some(mut eb) = blocks.into_iter().find(|b| b.id == blk.block_id) {
                eb.block_time_cap_sec = Some(next);
                let _ = self.store.upsert_exercise_block(&eb, now_ms / 1000);
            }
        }
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_distance_m(&mut self, delta_m: f32, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.input_distance_m = (active.input_distance_m + delta_m).max(0.0);
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_hands_free_myo_reps(&mut self, now_ms: i64, tx: &mut Tx) {
        let (in_short_pause, new_val) = {
            let Some(active) = &mut self.active else {
                return;
            };
            active.hands_free_myo_reps = !active.hands_free_myo_reps;
            (active.phase == WorkoutPhase::ShortPause, active.hands_free_myo_reps)
        };
        self.default_hands_free_myo_reps = new_val;
        let _ = self
            .store
            .set_setting("hands_free_myo_reps", if new_val { "1" } else { "0" });
        if in_short_pause {
            self.sync_active_timer_update(now_ms);
        }
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn load_sample_conditioning_openset(&mut self, tx: &mut Tx) {
        let sample = r#"{
  "openset_version": "1.0",
  "type": "workout",
  "id": "conditioning-hybrid-sim",
  "name": "Sled + Upper Hybrid",
  "blocks": [
    {
      "id": "blk-sled",
      "execution_mode": "FOR_TIME",
      "group_label": "COND",
      "rest_sec": 90,
      "sets": [
        {
          "id": "st-1",
          "exercise_id": "sled-push",
          "set_kind": "station",
          "dimensions": ["load", "distance", "duration", "rpe"],
          "load_lb": 335.0,
          "distance_m": 50.0,
          "duration_sec": 90.0,
          "rpe": 8.5
        },
        {
          "id": "st-2",
          "exercise_id": "sled-push",
          "set_kind": "station",
          "dimensions": ["load", "distance", "duration", "rpe"],
          "load_lb": 335.0,
          "distance_m": 50.0,
          "duration_sec": 90.0,
          "rpe": 8.5
        }
      ]
    },
    {
      "id": "blk-press",
      "execution_mode": "SEQUENTIAL",
      "rest_sec": 120,
      "sets": [
        {
          "id": "sp-1",
          "exercise_id": "db-bench-press",
          "set_kind": "working",
          "dimensions": ["load", "reps", "rir"],
          "load_lb": 110.0,
          "reps": 15,
          "rir": 2.0
        },
        {
          "id": "sp-2",
          "exercise_id": "db-bench-press",
          "set_kind": "working",
          "dimensions": ["load", "reps", "rir"],
          "load_lb": 110.0,
          "reps": 15,
          "rir": 2.0
        }
      ]
    }
  ]
}"#;
        self.openset_import_input = TextEdit::new(sample);
        self.openset_import_error = None;
        tx.haptic(Haptic::Selection);
    }

    // -------------------------------------------------------------------------
    // OpenSet v1 History Importer Wizard (3-Step Guided Import)
    // -------------------------------------------------------------------------

    pub fn open_history_importer(&mut self, tx: &mut Tx) {
        self.history_import_error = None;
        self.history_import_parsed = None;
        self.history_import_overrides.clear();
        self.history_import_show_exact = false;
        self.overlay = Overlay::ImportHistory {
            step: HistoryImportStep::Source,
        };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn parse_openset_history_and_advance(&mut self, now_ms: i64, tx: &mut Tx) {
        let raw = self.history_import_input.text.clone();
        match parse_openset_history_json(&raw, &self.catalog, now_ms / 1000) {
            Ok(parsed) => {
                self.history_import_parsed = Some(parsed);
                self.history_import_overrides.clear();
                self.history_import_error = None;
                self.history_import_show_exact = false;
                self.overlay = Overlay::ImportHistory {
                    step: HistoryImportStep::Mapping,
                };
                tx.haptic(Haptic::Impact(ImpactStrength::Light));
            }
            Err(err) => {
                self.history_import_error = Some(err);
                tx.haptic(Haptic::Notify(HapticOutcome::Error));
            }
        }
    }

    pub fn set_history_mapping(&mut self, raw_name: String, target_id: Option<String>, tx: &mut Tx) {
        self.history_import_overrides.insert(raw_name, target_id);
        tx.haptic(Haptic::Selection);
    }

    pub fn clear_history_mapping(&mut self, raw_name: &str, tx: &mut Tx) {
        self.history_import_overrides.remove(raw_name);
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_history_exact_matches(&mut self, tx: &mut Tx) {
        self.history_import_show_exact = !self.history_import_show_exact;
        tx.haptic(Haptic::Selection);
    }

    pub fn go_history_import_step(&mut self, step: HistoryImportStep, tx: &mut Tx) {
        self.overlay = Overlay::ImportHistory { step };
        tx.haptic(Haptic::Selection);
    }

    /// Builds a dry-run [`BuiltHistoryImportBatch`] checked against existing SQLite set IDs.
    pub fn build_history_import_preview(&self) -> Option<BuiltHistoryImportBatch> {
        let parsed = self.history_import_parsed.as_ref()?;
        let dry = build_history_import_batch(
            parsed,
            &self.catalog,
            &self.history_import_overrides,
            &self.active_location_id,
            &HashSet::new(),
        );
        let candidate_ids: Vec<String> = dry.sets.iter().map(|s| s.id.clone()).collect();
        let existing = self.store.existing_set_ids(&candidate_ids).unwrap_or_default();
        Some(build_history_import_batch(
            parsed,
            &self.catalog,
            &self.history_import_overrides,
            &self.active_location_id,
            &existing,
        ))
    }

    pub fn commit_history_import(&mut self, now_ms: i64, tx: &mut Tx) {
        let Some(batch) = self.build_history_import_preview() else {
            return;
        };
        if batch.preview.new_sets_count == 0 {
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        match self
            .store
            .import_history_batch(&batch.sessions, &batch.blocks, &batch.sets)
        {
            Ok((inserted, skipped)) => {
                self.recompute_plan(now_ms);
                self.history_import_result = Some(if skipped > 0 {
                    format!(
                        "Imported {inserted} sets ({} sessions) · {skipped} duplicates skipped",
                        batch.sessions.len()
                    )
                } else {
                    format!(
                        "Imported {inserted} sets across {} sessions · Today's plan updated",
                        batch.sessions.len()
                    )
                });
                self.history_import_parsed = None;
                self.history_import_overrides.clear();
                self.history_import_error = None;
                self.history_tab = HistoryTab::Sessions;
                self.overlay = Overlay::History;
                tx.haptic(Haptic::Notify(HapticOutcome::Success));
            }
            Err(e) => {
                self.history_import_error = Some(format!("Failed to save history: {e}"));
                tx.haptic(Haptic::Notify(HapticOutcome::Error));
            }
        }
    }

    pub fn import_and_start_openset(&mut self, now_ms: i64, tx: &mut Tx) {
        if self.active.is_some() && self.screen != Screen::Summary {
            self.openset_import_error =
                Some("Finish or discard your current workout before starting another.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        let raw = self.openset_import_input.text.trim();
        if raw.is_empty() {
            self.openset_import_error = Some("Paste OpenSet v1 JSON or tap Load Sample first.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        let (blocks, sets) = match import_workout_json(raw) {
            Ok(parsed) => parsed,
            Err(e) => {
                self.openset_import_error = Some(format!("Invalid OpenSet v1 JSON: {e}"));
                tx.haptic(Haptic::Notify(HapticOutcome::Error));
                return;
            }
        };
        if blocks.is_empty() {
            self.openset_import_error = Some("OpenSet workout contains zero blocks.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }

        let now_sec = now_ms / 1000;
        let session_id = format!("sess-{}", Uuid::now_v7());
        let session = WorkoutSession {
            id: session_id.clone(),
            location_id: self.active_location_id.clone(),
            name: None,
            started_at: now_sec,
            ended_at: None,
            target_duration_min: self.target_duration_min,
            recommended_split: self.plan.recommended_split,
            chosen_split: SplitKind::Conditioning,
            include_warmup: false,
            include_plyo: false,
            include_cardio: false,
            include_stretch: self.include_stretch,
            status: "active".into(),
        };
        let _ = self.store.upsert_workout_session(&session, now_sec);

        let mut active_blocks = Vec::new();
        for (idx, mut eb) in blocks.into_iter().enumerate() {
            let orig_blk_id = eb.id.clone();
            let blk_sets: Vec<&WorkoutSet> =
                sets.iter().filter(|s| s.block_id == orig_blk_id).collect();
            let first_set = blk_sets.first().copied();

            let mut rounds = (blk_sets.len() as u8).max(1);
            if eb.execution_mode == ExecutionMode::Emom {
                if let Some(cap) = eb.block_time_cap_sec {
                    let cap_min = (cap / 60).clamp(1, u8::MAX as u32) as u8;
                    rounds = rounds.max(cap_min);
                }
            }
            let block_time_cap_sec = eb.block_time_cap_sec.or(match eb.execution_mode {
                ExecutionMode::Amrap => Some(600),
                ExecutionMode::Emom => Some((rounds.max(1) as u32) * 60),
                _ => None,
            });
            let work_interval_sec = match eb.execution_mode {
                ExecutionMode::Interval => Some(60),
                _ => None,
            };
            eb.block_time_cap_sec = block_time_cap_sec;

            let new_blk_id = format!("blk-{}", Uuid::now_v7());
            eb.id = new_blk_id.clone();
            eb.session_id = session_id.clone();
            eb.block_order = idx as u16;
            let _ = self.store.upsert_exercise_block(&eb, now_sec);

            let ex_id = eb.planned_exercise_id.clone();
            let total_lb = first_set.and_then(|s| s.target_weight_lb).unwrap_or(0.0);
            let display_lb = self
                .catalog
                .get(&ex_id)
                .map(|sp| {
                    if sp.load_display == LoadDisplayMode::PerHandPair {
                        total_lb / 2.0
                    } else {
                        total_lb
                    }
                })
                .unwrap_or(total_lb);
            let reps = first_set.and_then(|s| s.target_reps_max).unwrap_or(10);
            let rir = first_set.and_then(|s| s.target_rir).unwrap_or(2.0);

            active_blocks.push(ActiveBlock {
                block_id: new_blk_id,
                execution_mode: eb.execution_mode,
                role: BlockRole::Main,
                group_label: eb.group_label,
                slots: vec![PrescribedExercise {
                    exercise_id: ex_id,
                    display_setting_lb: display_lb,
                    total_load_lb: total_lb,
                    reps_min: reps,
                    reps_max: reps,
                    target_rir: rir,
                    cap_adaptation: None,
                    use_myo_reps: eb.execution_mode == ExecutionMode::Cluster,
                    suggested_band_boost_lb: None,
                    tempo_cue: eb.tempo_cue.clone(),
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
                total_rounds: rounds,
                current_round: 1,
                active_slot: 0,
                rest_between_sets_sec: eb.rest_between_sets_sec,
                slot_warmup_idx: vec![0],
                slot_unit_overrides: vec![UnitOverride::default()],
                block_time_cap_sec,
                work_interval_sec,
                logged_sets: Vec::new(),
                completed: false,
            });
        }

        let mut active = ActiveWorkout {
            session_id,
            location_id: self.active_location_id.clone(),
            split_kind: SplitKind::Conditioning,
            recommended_split: self.plan.recommended_split,
            target_duration_min: self.target_duration_min,
            last_active_screen: ActiveScreenKind::Workout,
            started_at_ms: now_ms,
            phase: WorkoutPhase::ActiveSet,
            warmup_drills: Vec::new(),
            warmup_drill_idx: 0,
            warmup_ramp: Vec::new(),
            warmup_idx: 0,
            include_pre_set_warmups: false,
            pre_set_warmup_mode: self.pre_set_warmup_mode,
            blocks: active_blocks,
            block_idx: 0,
            stretch_ids: self.plan.stretch_exercise_ids.clone(),
            stretch_idx: 0,
            stretch_side: 0,
            stretch_started_at_ms: None,
            stretch_alert_fired: false,
            input_weight_lb: 0.0,
            input_reps: 10,
            input_rir: 2.0,
            max_display_weight_lb: None,
            weight_step_lb: 5.0,
            station_started_at_ms: now_ms,
            input_distance_m: 0.0,
            distance_step_m: 50.0,
            input_rpe: 8.0,
            erg_metric_axis: ErgMetricAxis::Distance,
            input_calories: 0.0,
            input_watts: 0.0,
            emom_last_rollover_min: 0,
            amrap_cap_alert_fired: false,
            interval_work_alert_fired: false,
            hands_free_myo_reps: self.default_hands_free_myo_reps,
            rest_started_at_ms: now_ms,
            rest_duration_sec: 90,
            rest_overrun_since_ms: None,
            timer_id: 0,
            rest_alert_fired: false,
            short_pause_burst: 0,
            last_logged_set_id: None,
            last_logged_block_idx: None,
            cta_lock_until_ms: 0,
            all_session_sets: Vec::new(),
            openset_preview: None,
            ended_at_ms: None,
            custom_workout_name: None,
            custom_workout_id: None,
        };
        Self::sync_inputs_for_current_slot(&self.catalog, &self.location_equipment, &mut active);

        // Preserve distance/watts/calories/rpe target from imported first set if specified
        if let Some(first_s) = sets.first() {
            if let Some(d) = first_s.target_distance_m {
                active.input_distance_m = d;
            }
            if let Some(w) = first_s.actual_watts {
                active.input_watts = w;
            }
            if let Some(c) = first_s.actual_calories {
                active.input_calories = c;
            }
            if let Some(rpe) = first_s.actual_rpe {
                active.input_rpe = rpe;
            }
        }

        self.openset_import_error = None;
        self.active = Some(active);
        self.active_recovered = false;
        self.overlay = Overlay::None;
        self.screen = Screen::Workout;
        self.cancel_phase_timer();
        self.persist_active_checkpoint(now_ms);
        self.platform.request_notification_permission();
        self.sync_keep_screen_on();
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn complete_warmup_step(&mut self, now_ms: i64, tx: &mut Tx) {
        enum StepOutcome {
            Advance,
            FinishToWorkout,
            RunRamp,
        }
        let outcome = {
            let Some(active) = &mut self.active else {
                return;
            };
            if active.warmup_drill_idx < active.warmup_drills.len() {
                active.warmup_drill_idx += 1;
                if active.warmup_drill_idx >= active.warmup_drills.len()
                    && active.warmup_ramp.is_empty()
                {
                    active.last_active_screen = ActiveScreenKind::Workout;
                    active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
                    StepOutcome::FinishToWorkout
                } else {
                    active.last_active_screen = ActiveScreenKind::Warmup;
                    StepOutcome::Advance
                }
            } else {
                StepOutcome::RunRamp
            }
        };
        match outcome {
            StepOutcome::Advance => {
                self.persist_active_checkpoint(now_ms);
                tx.haptic(Haptic::Selection);
            }
            StepOutcome::FinishToWorkout => {
                self.screen = Screen::Workout;
                self.sync_keep_screen_on();
                self.persist_active_checkpoint(now_ms);
                tx.haptic(Haptic::Notify(HapticOutcome::Success));
            }
            StepOutcome::RunRamp => self.log_warmup_set(now_ms, tx),
        }
    }

    pub fn log_warmup_set(&mut self, now_ms: i64, tx: &mut Tx) {
        let finished_warmup = {
            let Some(active) = &mut self.active else {
                return;
            };
            if active.warmup_idx + 1 < active.warmup_ramp.len() {
                active.warmup_idx += 1;
                active.last_active_screen = ActiveScreenKind::Warmup;
                false
            } else {
                active.last_active_screen = ActiveScreenKind::Workout;
                active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
                true
            }
        };
        if finished_warmup {
            self.screen = Screen::Workout;
            self.sync_keep_screen_on();
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        } else {
            tx.haptic(Haptic::Selection);
        }
        self.persist_active_checkpoint(now_ms);
    }

    pub fn skip_warmup(&mut self, now_ms: i64, tx: &mut Tx) {
        if let Some(active) = &mut self.active {
            active.last_active_screen = ActiveScreenKind::Workout;
        }
        self.screen = Screen::Workout;
        self.sync_keep_screen_on();
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    fn enter_current_slot_phase(active: &mut ActiveWorkout) {
        let has_slot_warmup = active
            .blocks
            .get(active.block_idx)
            .is_some_and(|b| b.current_warmup_set().is_some());
        active.phase = if has_slot_warmup {
            WorkoutPhase::WarmupSet
        } else {
            WorkoutPhase::ActiveSet
        };
    }

    pub fn log_block_warmup_set(&mut self, now_ms: i64, tx: &mut Tx) {
        let transition = {
            let Some(active) = &mut self.active else {
                return;
            };
            if now_ms < active.cta_lock_until_ms {
                return;
            }
            let Some(blk) = active.blocks.get_mut(active.block_idx) else {
                return;
            };
            let slot_idx = blk.active_slot;
            let total_warmups = blk
                .slots
                .get(slot_idx)
                .map(|s| s.warmup_sets.len())
                .unwrap_or(0);
            if blk.slot_warmup_idx.len() < blk.slots.len() {
                blk.slot_warmup_idx.resize(blk.slots.len(), 0);
            }
            if let Some(cur) = blk.slot_warmup_idx.get_mut(slot_idx) {
                *cur = (*cur + 1).min(total_warmups);
            }
            active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
            active.last_active_screen = ActiveScreenKind::Workout;
            let done_for_slot = blk.current_warmup_set().is_none();
            if done_for_slot {
                active.phase = WorkoutPhase::ActiveSet;
                active.station_started_at_ms = now_ms;
            }
            done_for_slot
        };
        if transition {
            let eq = self.active_session_equipment();
            if let Some(active) = &mut self.active {
                Self::sync_inputs_for_current_slot(&self.catalog, &eq, active);
            }
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        } else {
            tx.haptic(Haptic::Selection);
        }
        self.persist_active_checkpoint(now_ms);
    }

    pub fn skip_block_warmup(&mut self, now_ms: i64, tx: &mut Tx) {
        let skipped = {
            let Some(active) = &mut self.active else {
                return;
            };
            let Some(blk) = active.blocks.get_mut(active.block_idx) else {
                return;
            };
            let slot_idx = blk.active_slot;
            let total_warmups = blk
                .slots
                .get(slot_idx)
                .map(|s| s.warmup_sets.len())
                .unwrap_or(0);
            if blk.slot_warmup_idx.len() < blk.slots.len() {
                blk.slot_warmup_idx.resize(blk.slots.len(), 0);
            }
            if let Some(cur) = blk.slot_warmup_idx.get_mut(slot_idx) {
                *cur = total_warmups;
            }
            active.phase = WorkoutPhase::ActiveSet;
            active.last_active_screen = ActiveScreenKind::Workout;
            active.station_started_at_ms = now_ms;
            active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
            true
        };
        if skipped {
            let eq = self.active_session_equipment();
            if let Some(active) = &mut self.active {
                Self::sync_inputs_for_current_slot(&self.catalog, &eq, active);
            }
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Selection);
        }
    }

    /// Resolves equipment constraints for `location_id` without mutating Today's `active_location_id`.
    /// Returns an empty list for `UNCONSTRAINED_LOCATION_ID` (`NoLocation` mode).
    pub(crate) fn equipment_for_location(&self, location_id: &str) -> Vec<LocationEquipment> {
        if is_unconstrained_location(location_id) {
            return Vec::new();
        }
        if location_id == self.active_location_id {
            return self.location_equipment.clone();
        }
        self.store
            .list_location_equipment(location_id)
            .unwrap_or_default()
    }

    /// Resolves equipment for the currently running workout (isolated from Today's selected gym).
    pub(crate) fn active_session_equipment(&self) -> Vec<LocationEquipment> {
        match &self.active {
            Some(active) => self.equipment_for_location(&active.location_id),
            None => self.location_equipment.clone(),
        }
    }

    fn constraint_for_exercise_in(
        &self,
        exercise_id: &str,
        equipment: &[LocationEquipment],
    ) -> Option<EquipmentConstraint> {
        let ex = self.catalog.get(exercise_id)?;
        equipment
            .iter()
            .find(|le| le.available && le.equipment_id == ex.primary_equipment)
            .map(|le| le.constraint.clone())
    }

    fn constraint_for_active_exercise(&self, exercise_id: &str) -> Option<EquipmentConstraint> {
        let eq = self.active_session_equipment();
        self.constraint_for_exercise_in(exercise_id, &eq)
    }

    fn constraint_max_and_step(constraint: &EquipmentConstraint) -> (Option<f32>, f32) {
        let step = match constraint {
            EquipmentConstraint::SelectorizedStack {
                increment_lb,
                add_on_pin_lb,
                ..
            } => add_on_pin_lb
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(*increment_lb)
                .max(0.25),
            other => other.weight_increment_lb().unwrap_or(5.0).max(0.25),
        };
        (constraint.max_setting_lb(), step)
    }

    fn active_slot_constraint(&self) -> Option<EquipmentConstraint> {
        let active = self.active.as_ref()?;
        let blk = active.blocks.get(active.block_idx)?;
        let slot = blk.slots.get(blk.active_slot)?;
        self.constraint_for_active_exercise(&slot.exercise_id)
    }

    fn refresh_active_weight_constraints(&mut self) {
        let constraint = self.active_slot_constraint();
        let Some(active) = &mut self.active else {
            return;
        };
        match constraint {
            Some(c) => {
                let (max_lb, step_lb) = Self::constraint_max_and_step(&c);
                active.max_display_weight_lb = max_lb;
                active.weight_step_lb = step_lb;
            }
            None => {
                active.max_display_weight_lb = None;
                active.weight_step_lb = 5.0;
            }
        }
    }

    pub fn dec_weight(&mut self, tx: &mut Tx) {
        let constraint = self.active_slot_constraint();
        let unit = self.active_units().weight;
        let Some(active) = &mut self.active else {
            return;
        };
        let is_discrete = constraint.as_ref().is_some_and(|c| match c {
            EquipmentConstraint::FreeWeight { discrete_lb, .. } => {
                discrete_lb.as_ref().is_some_and(|l| !l.is_empty())
            }
            EquipmentConstraint::ResistanceBands { .. } => true,
            _ => false,
        });
        if unit == WeightUnit::Kg && !is_discrete {
            let step_kg = step_in_display_unit(active.weight_step_lb, WeightUnit::Kg);
            let min_lb = constraint
                .as_ref()
                .and_then(|c| c.available_settings_lb().into_iter().next())
                .unwrap_or(0.0);
            active.input_weight_lb =
                step_canonical_lb_by_display_delta(active.input_weight_lb, -step_kg, WeightUnit::Kg)
                    .max(min_lb);
        } else if let Some(c) = constraint {
            if let Some(prev) = c.prev_setting_lb(active.input_weight_lb) {
                active.input_weight_lb = prev;
            }
        } else {
            active.input_weight_lb =
                round2_lb((active.input_weight_lb - active.weight_step_lb).max(0.0));
        }
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn inc_weight(&mut self, tx: &mut Tx) {
        let constraint = self.active_slot_constraint();
        let unit = self.active_units().weight;
        let Some(active) = &mut self.active else {
            return;
        };
        let is_discrete = constraint.as_ref().is_some_and(|c| match c {
            EquipmentConstraint::FreeWeight { discrete_lb, .. } => {
                discrete_lb.as_ref().is_some_and(|l| !l.is_empty())
            }
            EquipmentConstraint::ResistanceBands { .. } => true,
            _ => false,
        });
        if let Some(max_lb) = active.max_display_weight_lb {
            if active.input_weight_lb >= max_lb - 0.01 {
                // Tapping MAX opens Info explaining the equipment cap + band boost
                if let Some(blk) = active.blocks.get(active.block_idx) {
                    if let Some(slot) = blk.slots.get(blk.active_slot) {
                        self.overlay = Overlay::Info {
                            exercise_id: slot.exercise_id.clone(),
                            block_idx: Some(active.block_idx),
                            slot_idx: Some(blk.active_slot),
                            return_to: InfoReturn::None,
                        };
                    }
                }
                tx.haptic(Haptic::Impact(ImpactStrength::Medium));
                return;
            }
            if unit == WeightUnit::Kg && !is_discrete {
                let step_kg = step_in_display_unit(active.weight_step_lb, WeightUnit::Kg);
                let next = step_canonical_lb_by_display_delta(
                    active.input_weight_lb,
                    step_kg,
                    WeightUnit::Kg,
                );
                // Snap directly to cap when within 0.05 kg so MAX state triggers cleanly.
                let max_kg = crate::units::lb_to_kg_display(max_lb);
                if crate::units::lb_to_kg_display(next) >= max_kg {
                    active.input_weight_lb = max_lb;
                } else {
                    active.input_weight_lb = next.min(max_lb);
                }
            } else if let Some(c) = constraint {
                if let Some(next) = c.next_setting_lb(active.input_weight_lb) {
                    active.input_weight_lb = next.min(max_lb);
                } else {
                    active.input_weight_lb = max_lb;
                }
            } else {
                active.input_weight_lb =
                    round2_lb((active.input_weight_lb + active.weight_step_lb).min(max_lb));
            }
        } else if unit == WeightUnit::Kg && !is_discrete {
            let step_kg = step_in_display_unit(active.weight_step_lb, WeightUnit::Kg);
            active.input_weight_lb =
                step_canonical_lb_by_display_delta(active.input_weight_lb, step_kg, WeightUnit::Kg);
        } else if let Some(c) = constraint {
            if let Some(next) = c.next_setting_lb(active.input_weight_lb) {
                active.input_weight_lb = next;
            } else {
                active.input_weight_lb = round2_lb(active.input_weight_lb + active.weight_step_lb);
            }
        } else {
            active.input_weight_lb = round2_lb(active.input_weight_lb + active.weight_step_lb);
        }
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn dec_reps(&mut self, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.input_reps = active.input_reps.saturating_sub(1).max(1);
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn inc_reps(&mut self, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.input_reps = (active.input_reps + 1).min(60);
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn log_current_set(&mut self, now_ms: i64, tx: &mut Tx) {
        let session_eq = self.active_session_equipment();
        let step_lb = self.unconstrained_step_lb();
        let Some(active) = &mut self.active else {
            return;
        };
        if now_ms < active.cta_lock_until_ms {
            return;
        }

        let now_sec = now_ms / 1000;
        let b_idx = active.block_idx;
        let Some(blk) = active.blocks.get_mut(b_idx) else {
            return;
        };
        let slot_idx = blk.active_slot;
        let Some(slot) = blk.slots.get(slot_idx).cloned() else {
            return;
        };

        let ex_spec = self.catalog.get(&slot.exercise_id);
        let ex_name = ex_spec
            .map(|e| e.name.clone())
            .unwrap_or_else(|| slot.exercise_id.clone());

        let total_load = ex_spec
            .map(|ex| {
                let constraint = session_eq
                    .iter()
                    .find(|le| le.available && le.equipment_id == ex.primary_equipment)
                    .map(|le| &le.constraint);
                display_to_total_load_opt(active.input_weight_lb, ex.load_display, constraint)
            })
            .unwrap_or(active.input_weight_lb);

        let is_myo_mini = active.phase == WorkoutPhase::ShortPause;
        let is_conditioning = is_conditioning_mode(blk.execution_mode);
        let exec_mode = blk.execution_mode;
        let elapsed_cond_sec = ((now_ms - active.station_started_at_ms) / 1000).max(0);

        // AMRAP after time cap hits 0:00 -> FINISH AMRAP without logging an extra phantom round.
        if exec_mode == ExecutionMode::Amrap {
            let cap_sec = blk.block_time_cap_sec.unwrap_or(600) as i64;
            if elapsed_cond_sec >= cap_sec {
                blk.completed = true;
                active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
                self.advance_to_next_block_or_finish(now_ms, tx);
                return;
            }
        }

        let set_id = format!("set-{}", Uuid::now_v7());
        let set_number = (blk.logged_sets.len() + 1) as u16;

        let elapsed_station_sec = if is_conditioning {
            Some((((now_ms - active.station_started_at_ms).max(1000)) as f32) / 1000.0)
        } else {
            None
        };
        let dist_opt = if is_conditioning && active.input_distance_m > 0.0 {
            Some(active.input_distance_m)
        } else {
            None
        };
        let watts_opt = if is_conditioning && active.input_watts > 0.0 {
            Some(active.input_watts)
        } else {
            None
        };
        let cal_opt = if is_conditioning && active.input_calories > 0.0 {
            Some(active.input_calories)
        } else {
            None
        };
        let load_opt = if is_conditioning {
            (total_load > 0.0).then_some(total_load)
        } else {
            Some(total_load)
        };
        let eq_str = ex_spec.map(|e| e.primary_equipment.as_str()).unwrap_or("");
        let is_loaded_cond_reps = is_conditioning
            && is_loaded_conditioning_equipment(eq_str)
            && dist_opt.is_none()
            && !matches!(eq_str, "sled_turf" | "sandbag")
            && active.input_reps > 0;
        let pace_opt = match (dist_opt, elapsed_station_sec) {
            (Some(d), Some(sec)) if d > 0.0 => Some(sec * (1000.0 / d)),
            _ => None,
        };

        let ws = WorkoutSet {
            id: set_id.clone(),
            block_id: blk.block_id.clone(),
            exercise_id: slot.exercise_id.clone(),
            set_index: set_number - 1,
            set_kind: if is_myo_mini {
                SetKind::MyoMini
            } else if exec_mode == ExecutionMode::Interval {
                SetKind::Interval
            } else if is_conditioning {
                SetKind::Station
            } else {
                SetKind::Working
            },
            target_weight_lb: if is_conditioning && slot.total_load_lb <= 0.0 {
                None
            } else {
                Some(slot.total_load_lb)
            },
            target_reps_min: if is_conditioning && !is_loaded_cond_reps {
                None
            } else {
                Some(slot.reps_min)
            },
            target_reps_max: if is_conditioning && !is_loaded_cond_reps {
                None
            } else {
                Some(slot.reps_max)
            },
            target_rir: if is_conditioning { None } else { Some(slot.target_rir) },
            actual_weight_lb: load_opt,
            actual_reps: if is_conditioning {
                is_loaded_cond_reps.then_some(active.input_reps)
            } else {
                Some(active.input_reps)
            },
            actual_rir: if is_conditioning { None } else { Some(active.input_rir) },
            target_distance_m: None,
            target_duration_sec: None,
            target_pace_sec_per_km: None,
            actual_distance_m: dist_opt,
            actual_duration_sec: elapsed_station_sec,
            actual_pace_sec_per_km: pace_opt,
            actual_watts: watts_opt,
            actual_calories: cal_opt,
            actual_rpe: if is_conditioning { Some(active.input_rpe) } else { None },
            actual_rest_sec: None,
            completed_at: Some(now_sec),
        };
        let _ = self.store.upsert_workout_set(&ws, now_sec);
        // The first logged set of a never-logged lift replaces the starting guess for later sets.
        if let (Some(ex), Some(planned)) = (ex_spec, blk.slots.get_mut(slot_idx)) {
            // Set 1 was undone and is being logged again.
            if planned.load_basis == LoadBasis::FirstSet
                && !blk.logged_sets.iter().any(|row| row.exercise_id == planned.exercise_id)
            {
                planned.load_basis = LoadBasis::StartingGuess;
            }
            retune_starting_guess(planned, ex, &session_eq, &ws, step_lb);
        }
        active.all_session_sets.push(ws);

        blk.logged_sets.push(LoggedRow {
            set_id: set_id.clone(),
            set_number,
            exercise_id: slot.exercise_id.clone(),
            exercise_name: ex_name,
            display_weight_lb: active.input_weight_lb,
            total_weight_lb: total_load,
            reps: active.input_reps,
            rir: active.input_rir,
            is_myo_mini,
            distance_m: dist_opt,
            duration_sec: elapsed_station_sec,
            watts: watts_opt,
            calories: cal_opt,
            rpe: if is_conditioning { Some(active.input_rpe) } else { None },
        });
        active.rest_overrun_since_ms = None;
        active.last_logged_set_id = Some(set_id);
        active.last_logged_block_idx = Some(b_idx);
        active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;

        // AMRAP: keep the wall-clock countdown running continuously; do NOT enter Long Rest.
        if exec_mode == ExecutionMode::Amrap {
            blk.current_round = (blk.logged_sets.len() as u8).saturating_add(1);
            active.phase = WorkoutPhase::ActiveSet;
            active.last_active_screen = ActiveScreenKind::Workout;
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
            return;
        }

        // EMOM: keep the wall-clock cadence locked; complete block when logging final minute.
        if exec_mode == ExecutionMode::Emom {
            let total_min = blk
                .block_time_cap_sec
                .map(|c| (c / 60).max(1))
                .unwrap_or(blk.total_rounds.max(1) as u32);
            let cur_min = ((elapsed_cond_sec as u32) / 60 + 1).min(total_min);
            if cur_min >= total_min || (elapsed_cond_sec as u32) >= total_min * 60 {
                blk.completed = true;
                self.advance_to_next_block_or_finish(now_ms, tx);
            } else {
                active.phase = WorkoutPhase::ActiveSet;
                active.last_active_screen = ActiveScreenKind::Workout;
                self.persist_active_checkpoint(now_ms);
                tx.haptic(Haptic::Notify(HapticOutcome::Success));
            }
            return;
        }

        active.station_started_at_ms = now_ms;
        active.interval_work_alert_fired = false;

        // Determine next transition:
        // 1. Cluster / Myo-Rep short pause (Solar Yellow, 15s, up to 3 mini-bursts)
        if blk.execution_mode == ExecutionMode::Cluster && active.short_pause_burst < 3 {
            let entering_burst_1 = active.short_pause_burst == 0;
            active.short_pause_burst += 1;
            active.phase = WorkoutPhase::ShortPause;
            active.rest_started_at_ms = now_ms;
            active.rest_duration_sec = 15;
            if entering_burst_1 {
                active.input_reps = 4; // typical myo-rep mini burst on burst 1 entry
            }
            active.last_active_screen = ActiveScreenKind::Workout;
            self.start_phase_timer(now_ms, tx);
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
            return;
        }

        // 2. Superset with next slot still in this round -> advance directly to A2
        if blk.execution_mode == ExecutionMode::Superset && blk.active_slot + 1 < blk.slots.len() {
            let was_timed = matches!(
                active.phase,
                WorkoutPhase::LongRest | WorkoutPhase::ShortPause
            );
            blk.active_slot += 1;
            active.last_active_screen = ActiveScreenKind::Workout;
            Self::enter_current_slot_phase(active);
            Self::sync_inputs_for_current_slot(&self.catalog, &session_eq, active);
            if was_timed {
                self.cancel_phase_timer();
            }
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
            return;
        }

        // 3. End of round — either enter Long Rest (Signal Teal) or complete block
        if blk.current_round < blk.total_rounds {
            active.phase = WorkoutPhase::LongRest;
            active.rest_started_at_ms = now_ms;
            active.rest_duration_sec = blk.rest_between_sets_sec as i32;
            active.last_active_screen = ActiveScreenKind::Workout;
            Self::refresh_load_from_first_set(&self.catalog, &session_eq, step_lb, active, b_idx);
            self.start_phase_timer(now_ms, tx);
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Notify(HapticOutcome::Success));
        } else {
            blk.completed = true;
            self.advance_to_next_block_or_finish(now_ms, tx);
        }
    }

    /// Manually enter Solar Yellow short pause (myo-rep / rest-pause mode) or resume from it.
    pub fn end_short_pause_set_here(&mut self, now_ms: i64, tx: &mut Tx) {
        let session_eq = self.active_session_equipment();
        let step_lb = self.unconstrained_step_lb();
        let enter_long_rest = {
            let Some(active) = &mut self.active else {
                return;
            };
            active.short_pause_burst = 0;
            active.last_active_screen = ActiveScreenKind::Workout;
            active.rest_overrun_since_ms = None;
            let Some(blk) = active.blocks.get_mut(active.block_idx) else {
                return;
            };
            if blk.current_round < blk.total_rounds {
                active.phase = WorkoutPhase::LongRest;
                active.rest_started_at_ms = now_ms;
                active.rest_duration_sec = blk.rest_between_sets_sec as i32;
                active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
                let block_idx = active.block_idx;
                Self::refresh_load_from_first_set(&self.catalog, &session_eq, step_lb, active, block_idx);
                true
            } else {
                blk.completed = true;
                false
            }
        };
        if enter_long_rest {
            self.start_phase_timer(now_ms, tx);
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Selection);
        } else {
            self.advance_to_next_block_or_finish(now_ms, tx);
        }
    }

    pub fn go_now_from_short_pause(&mut self, now_ms: i64, tx: &mut Tx) {
        self.log_current_set(now_ms, tx);
    }

    pub fn set_short_pause_burst_reps(&mut self, reps: u16, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.input_reps = reps.clamp(1, 30);
        self.persist_active_checkpoint(self.now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_rest_sec(&mut self, delta: i32, now_ms: i64, tx: &mut Tx) {
        if self.screen != Screen::Workout {
            return;
        }
        let wake_ms = {
            let Some(active) = &mut self.active else {
                return;
            };
            if !matches!(
                active.phase,
                WorkoutPhase::LongRest | WorkoutPhase::ShortPause
            ) {
                return;
            }
            let old_end_ms = active.rest_started_at_ms + (active.rest_duration_sec as i64) * 1000;
            let new_duration_sec = if delta > 0 && now_ms > old_end_ms {
                (((now_ms - active.rest_started_at_ms) + (delta as i64) * 1000 + 999) / 1000) as i32
            } else {
                (active.rest_duration_sec + delta).max(0)
            };
            active.rest_duration_sec = new_duration_sec;
            let new_end_ms = active.rest_started_at_ms + (active.rest_duration_sec as i64) * 1000;
            if new_end_ms > now_ms {
                // Only allocate a fresh timer_id when re-arming from overrun so an in-flight
                // notification Skip tap for the still-running timer keeps matching cleanly.
                if active.rest_alert_fired {
                    active.timer_id = next_process_timer_id();
                    active.rest_alert_fired = false;
                }
                Some((new_end_ms - now_ms) as u64)
            } else {
                // User intentionally cut remaining rest to <= 0: avoid firing a surprise alert.
                active.rest_alert_fired = true;
                None
            }
        };
        self.sync_active_timer_update(now_ms);
        self.persist_active_checkpoint(now_ms);
        if let Some(rem_ms) = wake_ms {
            tx.wake_after(Duration::from_millis(rem_ms));
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_last_logged_rir(&mut self, new_rir: f32, now_ms: i64, tx: &mut Tx) {
        let session_eq = self.active_session_equipment();
        let step_lb = self.unconstrained_step_lb();
        let Some(active) = &mut self.active else {
            return;
        };
        active.input_rir = new_rir;
        let Some(set_id) = active.last_logged_set_id.clone() else {
            return;
        };
        let now_sec = now_ms / 1000;
        if let Some(ws) = active.all_session_sets.iter_mut().find(|s| s.id == set_id) {
            ws.actual_rir = Some(new_rir);
            let _ = self.store.upsert_workout_set(ws, now_sec);
        }
        if let Some(b_idx) = active.last_logged_block_idx {
            if let Some(blk) = active.blocks.get_mut(b_idx) {
                if let Some(row) = blk.logged_sets.iter_mut().find(|r| r.set_id == set_id) {
                    row.rir = new_rir;
                }
            }
            Self::refresh_load_from_first_set(&self.catalog, &session_eq, step_lb, active, b_idx);
        }
        self.sync_active_timer_update(now_ms);
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_last_logged_rpe(&mut self, new_rpe: f32, now_ms: i64, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        let clamped = new_rpe.clamp(5.0, 10.0);
        let Some(set_id) = active.last_logged_set_id.clone() else {
            return;
        };
        let now_sec = now_ms / 1000;
        if let Some(ws) = active.all_session_sets.iter_mut().find(|s| s.id == set_id) {
            ws.actual_rpe = Some(clamped);
            let _ = self.store.upsert_workout_set(ws, now_sec);
        }
        if let Some(b_idx) = active.last_logged_block_idx {
            if let Some(blk) = active.blocks.get_mut(b_idx) {
                if let Some(row) = blk.logged_sets.iter_mut().find(|r| r.set_id == set_id) {
                    row.rpe = Some(clamped);
                }
            }
        }
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn undo_last_logged_set(&mut self, now_ms: i64, tx: &mut Tx) {
        let undone_opt = {
            let Some(active) = &mut self.active else {
                return;
            };
            let (Some(set_id), Some(b_idx)) = (
                active.last_logged_set_id.clone(),
                active.last_logged_block_idx,
            ) else {
                return;
            };
            let _ = self.store.delete_workout_set(&set_id, now_ms / 1000);
            active.all_session_sets.retain(|s| s.id != set_id);
            let Some(blk) = active.blocks.get_mut(b_idx) else {
                return;
            };
            let pos = blk.logged_sets.iter().position(|r| r.set_id == set_id);
            let undone = pos.map(|i| blk.logged_sets.remove(i));
            for (i, r) in blk.logged_sets.iter_mut().enumerate() {
                r.set_number = (i + 1) as u16;
            }
            blk.completed = false;
            if blk.execution_mode == ExecutionMode::Superset {
                blk.active_slot = blk.logged_sets.len() % blk.slots.len().max(1);
            }
            active.block_idx = b_idx;
            active.phase = WorkoutPhase::ActiveSet;
            active.last_active_screen = ActiveScreenKind::Workout;
            active.short_pause_burst = 0;
            active.rest_overrun_since_ms = None;
            active.last_logged_set_id = blk.logged_sets.last().map(|r| r.set_id.clone());
            active.last_logged_block_idx = if blk.logged_sets.is_empty() {
                None
            } else {
                Some(b_idx)
            };
            active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
            undone
        };
        if let Some(undone) = undone_opt {
            self.refresh_active_weight_constraints();
            if let Some(active) = &mut self.active {
                active.input_weight_lb = undone.display_weight_lb;
                active.input_reps = undone.reps;
                active.input_rir = undone.rir;
            }
        }
        self.cancel_phase_timer();
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn open_edit_logged_set(&mut self, block_idx: usize, set_id: String, tx: &mut Tx) {
        let Some(row) = self
            .active
            .as_ref()
            .and_then(|a| a.blocks.get(block_idx))
            .and_then(|b| b.logged_sets.iter().find(|r| r.set_id == set_id))
            .cloned()
        else {
            return;
        };
        let (max_lb, step_lb) = self
            .constraint_for_active_exercise(&row.exercise_id)
            .as_ref()
            .map(Self::constraint_max_and_step)
            .unwrap_or((None, 5.0));
        self.edit_set_weight_lb = row.display_weight_lb;
        self.edit_set_reps = row.reps;
        self.edit_set_rir = row.rir;
        self.edit_set_step_lb = step_lb;
        self.edit_set_max_lb = max_lb;
        self.overlay = Overlay::EditLoggedSet { block_idx, set_id };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn dec_edit_set_weight(&mut self, tx: &mut Tx) {
        let (edit_block_idx, ex_id) = match &self.overlay {
            Overlay::EditLoggedSet { block_idx, set_id } => (
                Some(*block_idx),
                self.active
                    .as_ref()
                    .and_then(|a| a.blocks.get(*block_idx))
                    .and_then(|b| b.logged_sets.iter().find(|r| &r.set_id == set_id))
                    .map(|r| r.exercise_id.clone()),
            ),
            _ => (None, None),
        };
        let eff_weight_unit = match (edit_block_idx, ex_id.as_deref()) {
            (Some(b_idx), Some(id)) => self.effective_units_for_logged_set(b_idx, id).weight,
            _ => self.units.weight,
        };
        let constraint = ex_id
            .as_deref()
            .and_then(|id| self.constraint_for_active_exercise(id));
        let is_discrete = constraint.as_ref().is_some_and(|c| match c {
            EquipmentConstraint::FreeWeight { discrete_lb, .. } => {
                discrete_lb.as_ref().is_some_and(|l| !l.is_empty())
            }
            EquipmentConstraint::ResistanceBands { .. } => true,
            _ => false,
        });
        if eff_weight_unit == WeightUnit::Kg && !is_discrete {
            let step_kg = step_in_display_unit(self.edit_set_step_lb, WeightUnit::Kg);
            let min_lb = constraint
                .as_ref()
                .and_then(|c| c.available_settings_lb().into_iter().next())
                .unwrap_or(0.0);
            self.edit_set_weight_lb =
                step_canonical_lb_by_display_delta(self.edit_set_weight_lb, -step_kg, WeightUnit::Kg)
                    .max(min_lb);
        } else if let Some(c) = constraint {
            if let Some(prev) = c.prev_setting_lb(self.edit_set_weight_lb) {
                self.edit_set_weight_lb = prev;
            }
        } else {
            self.edit_set_weight_lb =
                round2_lb((self.edit_set_weight_lb - self.edit_set_step_lb).max(0.0));
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn inc_edit_set_weight(&mut self, tx: &mut Tx) {
        let (edit_block_idx, ex_id) = match &self.overlay {
            Overlay::EditLoggedSet { block_idx, set_id } => (
                Some(*block_idx),
                self.active
                    .as_ref()
                    .and_then(|a| a.blocks.get(*block_idx))
                    .and_then(|b| b.logged_sets.iter().find(|r| &r.set_id == set_id))
                    .map(|r| r.exercise_id.clone()),
            ),
            _ => (None, None),
        };
        let eff_weight_unit = match (edit_block_idx, ex_id.as_deref()) {
            (Some(b_idx), Some(id)) => self.effective_units_for_logged_set(b_idx, id).weight,
            _ => self.units.weight,
        };
        let constraint = ex_id
            .as_deref()
            .and_then(|id| self.constraint_for_active_exercise(id));
        let is_discrete = constraint.as_ref().is_some_and(|c| match c {
            EquipmentConstraint::FreeWeight { discrete_lb, .. } => {
                discrete_lb.as_ref().is_some_and(|l| !l.is_empty())
            }
            EquipmentConstraint::ResistanceBands { .. } => true,
            _ => false,
        });
        if let Some(max_lb) = self.edit_set_max_lb {
            if self.edit_set_weight_lb >= max_lb - 0.01 {
                tx.haptic(Haptic::Impact(ImpactStrength::Light));
                return;
            }
            if eff_weight_unit == WeightUnit::Kg && !is_discrete {
                let step_kg = step_in_display_unit(self.edit_set_step_lb, WeightUnit::Kg);
                let next = step_canonical_lb_by_display_delta(
                    self.edit_set_weight_lb,
                    step_kg,
                    WeightUnit::Kg,
                );
                let max_kg = crate::units::lb_to_kg_display(max_lb);
                if crate::units::lb_to_kg_display(next) >= max_kg {
                    self.edit_set_weight_lb = max_lb;
                } else {
                    self.edit_set_weight_lb = next.min(max_lb);
                }
            } else if let Some(c) = constraint {
                if let Some(next) = c.next_setting_lb(self.edit_set_weight_lb) {
                    self.edit_set_weight_lb = next.min(max_lb);
                } else {
                    self.edit_set_weight_lb = max_lb;
                }
            } else {
                self.edit_set_weight_lb =
                    round2_lb((self.edit_set_weight_lb + self.edit_set_step_lb).min(max_lb));
            }
        } else if eff_weight_unit == WeightUnit::Kg && !is_discrete {
            let step_kg = step_in_display_unit(self.edit_set_step_lb, WeightUnit::Kg);
            self.edit_set_weight_lb =
                step_canonical_lb_by_display_delta(self.edit_set_weight_lb, step_kg, WeightUnit::Kg);
        } else if let Some(c) = constraint {
            if let Some(next) = c.next_setting_lb(self.edit_set_weight_lb) {
                self.edit_set_weight_lb = next;
            } else {
                self.edit_set_weight_lb =
                    round2_lb(self.edit_set_weight_lb + self.edit_set_step_lb);
            }
        } else {
            self.edit_set_weight_lb =
                round2_lb(self.edit_set_weight_lb + self.edit_set_step_lb);
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn adjust_edit_set_reps(&mut self, delta: i16, tx: &mut Tx) {
        self.edit_set_reps = (self.edit_set_reps as i16 + delta).clamp(1, 60) as u16;
        tx.haptic(Haptic::Selection);
    }

    pub fn set_edit_set_rir(&mut self, rir: f32, tx: &mut Tx) {
        self.edit_set_rir = rir.clamp(0.0, 10.0);
        tx.haptic(Haptic::Selection);
    }

    pub fn save_edited_logged_set(&mut self, now_ms: i64, tx: &mut Tx) {
        let (block_idx, set_id) = match &self.overlay {
            Overlay::EditLoggedSet { block_idx, set_id } => (*block_idx, set_id.clone()),
            _ => return,
        };
        let new_display_w = self.edit_set_weight_lb;
        let new_reps = self.edit_set_reps.clamp(1, 60);
        let new_rir = self.edit_set_rir;
        let ex_id = self
            .active
            .as_ref()
            .and_then(|a| a.blocks.get(block_idx))
            .and_then(|b| b.logged_sets.iter().find(|r| r.set_id == set_id))
            .map(|r| r.exercise_id.clone());
        let Some(ex_id) = ex_id else {
            self.overlay = Overlay::None;
            return;
        };
        let session_eq = self.active_session_equipment();
        let step_lb = self.unconstrained_step_lb();
        let total_load = self
            .catalog
            .get(&ex_id)
            .map(|ex| {
                let constraint = session_eq
                    .iter()
                    .find(|le| le.available && le.equipment_id == ex.primary_equipment)
                    .map(|le| &le.constraint);
                display_to_total_load_opt(new_display_w, ex.load_display, constraint)
            })
            .unwrap_or(new_display_w);

        let now_sec = now_ms / 1000;
        if let Some(active) = &mut self.active {
            if let Some(blk) = active.blocks.get_mut(block_idx) {
                if let Some(row) = blk.logged_sets.iter_mut().find(|r| r.set_id == set_id) {
                    row.display_weight_lb = new_display_w;
                    row.total_weight_lb = total_load;
                    row.reps = new_reps;
                    row.rir = new_rir;
                }
            }
            if let Some(ws) = active.all_session_sets.iter_mut().find(|s| s.id == set_id) {
                ws.actual_weight_lb = Some(total_load);
                ws.actual_reps = Some(new_reps);
                ws.actual_rir = Some(new_rir);
                let _ = self.store.upsert_workout_set(ws, now_sec);
            }
            if active.phase == WorkoutPhase::LongRest
                && active.last_logged_set_id.as_deref() == Some(set_id.as_str())
            {
                active.input_rir = new_rir;
                // The next set starts from this one's weight, and the rest screen already shows it.
                let next = active.blocks.get(active.block_idx).and_then(|b| b.slots.first());
                if next.is_some_and(|slot| slot.exercise_id == ex_id) {
                    active.input_weight_lb =
                        new_display_w.min(active.max_display_weight_lb.unwrap_or(f32::INFINITY));
                }
            }
            Self::refresh_load_from_first_set(&self.catalog, &session_eq, step_lb, active, block_idx);
        }
        self.overlay = Overlay::None;
        self.sync_active_timer_update(now_ms);
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn delete_edited_logged_set(&mut self, now_ms: i64, tx: &mut Tx) {
        let (block_idx, set_id) = match &self.overlay {
            Overlay::EditLoggedSet { block_idx, set_id } => (*block_idx, set_id.clone()),
            _ => return,
        };
        let undo_instead = self.active.as_ref().is_some_and(|a| {
            a.phase == WorkoutPhase::LongRest
                && a.last_logged_set_id.as_deref() == Some(set_id.as_str())
                && a.last_logged_block_idx == Some(block_idx)
        });
        if undo_instead {
            self.overlay = Overlay::None;
            self.undo_last_logged_set(now_ms, tx);
            return;
        }

        let _ = self.store.delete_workout_set(&set_id, now_ms / 1000);
        if let Some(active) = &mut self.active {
            active.all_session_sets.retain(|s| s.id != set_id);
            if let Some(blk) = active.blocks.get_mut(block_idx) {
                blk.logged_sets.retain(|r| r.set_id != set_id);
                // The sets that remain decide the next weight, not the one the first set implied.
                for slot in &mut blk.slots {
                    if slot.load_basis == LoadBasis::FirstSet
                        && blk.logged_sets.iter().any(|r| r.exercise_id == slot.exercise_id)
                    {
                        slot.load_basis = LoadBasis::Known;
                    }
                }
                for (i, r) in blk.logged_sets.iter_mut().enumerate() {
                    r.set_number = (i + 1) as u16;
                }
                let max_round = blk.total_rounds.max(1);
                if blk.execution_mode == ExecutionMode::Superset {
                    let slots_len = blk.slots.len().max(1);
                    let completed_rounds = (blk.logged_sets.len() / slots_len) as u8;
                    blk.current_round = (completed_rounds + 1).clamp(1, max_round);
                    blk.active_slot = blk.logged_sets.len() % slots_len;
                } else {
                    let completed_rounds = blk
                        .logged_sets
                        .iter()
                        .filter(|r| !r.is_myo_mini)
                        .count() as u8;
                    blk.current_round = (completed_rounds + 1).clamp(1, max_round);
                }
                if active.last_logged_set_id.as_deref() == Some(set_id.as_str()) {
                    active.last_logged_set_id = blk.logged_sets.last().map(|r| r.set_id.clone());
                    active.last_logged_block_idx = if blk.logged_sets.is_empty() {
                        None
                    } else {
                        Some(block_idx)
                    };
                }
            }
        }
        self.overlay = Overlay::None;
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn skip_rest(&mut self, now_ms: i64, tx: &mut Tx) {
        {
            let Some(active) = &mut self.active else {
                return;
            };
            if let Some(blk) = active.blocks.get_mut(active.block_idx) {
                if blk.current_round < blk.total_rounds {
                    blk.current_round += 1;
                }
                blk.active_slot = 0;
            }
            active.phase = WorkoutPhase::ActiveSet;
            active.last_active_screen = ActiveScreenKind::Workout;
            active.short_pause_burst = 0;
            active.rest_overrun_since_ms = None;
            active.station_started_at_ms = now_ms;
            active.interval_work_alert_fired = false;
            active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
        }
        let session_eq = self.active_session_equipment();
        if let Some(active) = &mut self.active {
            Self::sync_inputs_for_current_slot(&self.catalog, &session_eq, active);
        }
        self.cancel_phase_timer();
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    /// 1-tap skip for optional Plyo / Cardio blocks mid-workout (matches Warm-up skip ergonomics).
    pub fn skip_current_block(&mut self, now_ms: i64, tx: &mut Tx) {
        self.complete_current_block_early(now_ms, tx);
    }

    /// "Complete [exercise / superset] early (N of M logged)" from the Lookahead sheet.
    pub fn complete_current_block_early(&mut self, now_ms: i64, tx: &mut Tx) {
        self.overlay = Overlay::None;
        if let Some(active) = &mut self.active {
            if let Some(blk) = active.blocks.get_mut(active.block_idx) {
                blk.completed = true;
            }
        }
        self.advance_to_next_block_or_finish(now_ms, tx);
    }

    fn advance_to_next_block_or_finish(&mut self, now_ms: i64, tx: &mut Tx) {
        self.cancel_phase_timer();
        let session_eq = self.active_session_equipment();
        let next_step = {
            let Some(active) = &mut self.active else {
                return;
            };
            let next_idx = ((active.block_idx + 1)..active.blocks.len())
                .find(|&i| !active.blocks[i].completed);

            if let Some(idx) = next_idx {
                active.block_idx = idx;
                active.last_active_screen = ActiveScreenKind::Workout;
                active.short_pause_burst = 0;
                active.rest_overrun_since_ms = None;
                active.station_started_at_ms = now_ms;
                active.emom_last_rollover_min = 0;
                active.amrap_cap_alert_fired = false;
                active.interval_work_alert_fired = false;
                active.cta_lock_until_ms = now_ms + CTA_LOCK_MS;
                Self::enter_current_slot_phase(active);
                Self::sync_inputs_for_current_slot(&self.catalog, &session_eq, active);
                0u8
            } else if !active.stretch_ids.is_empty() {
                active.stretch_idx = 0;
                active.stretch_side = 0;
                active.stretch_started_at_ms = Some(now_ms);
                active.stretch_alert_fired = false;
                active.last_active_screen = ActiveScreenKind::Stretch;
                1u8
            } else {
                2u8
            }
        };

        match next_step {
            0 => {
                self.sync_keep_screen_on();
                self.persist_active_checkpoint(now_ms);
                tx.haptic(Haptic::Notify(HapticOutcome::Success));
            }
            1 => {
                self.screen = Screen::Stretch;
                self.sync_keep_screen_on();
                self.persist_active_checkpoint(now_ms);
                tx.haptic(Haptic::Notify(HapticOutcome::Success));
            }
            _ => {
                self.finalize_workout(now_ms, tx);
            }
        }
    }

    pub fn set_stretch_hold_sec(&mut self, sec: i32, now_ms: i64, tx: &mut Tx) {
        let normalized = if sec >= 45 { 45 } else { 30 };
        self.stretch_hold_sec = normalized;
        let _ = self
            .store
            .set_setting("stretch_hold_sec", &normalized.to_string());
        if self.screen == Screen::Stretch {
            if let Some(active) = &mut self.active {
                active.stretch_started_at_ms = Some(now_ms);
                active.stretch_alert_fired = false;
                active.last_active_screen = ActiveScreenKind::Stretch;
            }
            self.persist_active_checkpoint(now_ms);
        }
        tx.haptic(Haptic::Selection);
    }

    pub fn toggle_stretch_auto_advance(&mut self, tx: &mut Tx) {
        self.stretch_auto_advance = !self.stretch_auto_advance;
        let _ = self.store.set_setting(
            "stretch_auto_advance",
            if self.stretch_auto_advance { "1" } else { "0" },
        );
        tx.haptic(Haptic::Selection);
    }

    pub fn advance_stretch_step(&mut self, now_ms: i64, tx: &mut Tx) {
        let finished = if let Some(active) = &mut self.active {
            let is_unilateral = active
                .stretch_ids
                .get(active.stretch_idx)
                .and_then(|id| self.catalog.get(id))
                .is_some_and(|spec| spec.is_unilateral);
            if is_unilateral && active.stretch_side == 0 {
                active.stretch_side = 1;
                active.stretch_started_at_ms = Some(now_ms);
                active.stretch_alert_fired = false;
                active.last_active_screen = ActiveScreenKind::Stretch;
                false
            } else if active.stretch_idx + 1 < active.stretch_ids.len() {
                active.stretch_idx += 1;
                active.stretch_side = 0;
                active.stretch_started_at_ms = Some(now_ms);
                active.stretch_alert_fired = false;
                active.last_active_screen = ActiveScreenKind::Stretch;
                false
            } else {
                true
            }
        } else {
            true
        };
        if finished {
            self.finalize_workout(now_ms, tx);
        } else {
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn next_stretch(&mut self, now_ms: i64, tx: &mut Tx) {
        self.advance_stretch_step(now_ms, tx);
    }

    pub fn skip_stretch(&mut self, now_ms: i64, tx: &mut Tx) {
        let finished = if let Some(active) = &mut self.active {
            if active.stretch_idx + 1 < active.stretch_ids.len() {
                active.stretch_idx += 1;
                active.stretch_side = 0;
                active.stretch_started_at_ms = Some(now_ms);
                active.stretch_alert_fired = false;
                active.last_active_screen = ActiveScreenKind::Stretch;
                false
            } else {
                true
            }
        } else {
            true
        };
        if finished {
            self.finalize_workout(now_ms, tx);
        } else {
            self.persist_active_checkpoint(now_ms);
            tx.haptic(Haptic::Selection);
        }
    }

    pub fn prev_stretch(&mut self, now_ms: i64, tx: &mut Tx) {
        let Some(active) = &mut self.active else {
            return;
        };
        if active.stretch_side == 1 {
            active.stretch_side = 0;
        } else if active.stretch_idx > 0 {
            active.stretch_idx -= 1;
            active.stretch_side = 0;
        }
        active.stretch_started_at_ms = Some(now_ms);
        active.stretch_alert_fired = false;
        active.last_active_screen = ActiveScreenKind::Stretch;
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    fn persist_active_checkpoint(&mut self, now_ms: i64) {
        let Some(active) = &mut self.active else {
            return;
        };
        if let Some(kind) = ActiveScreenKind::from_screen(self.screen) {
            active.last_active_screen = kind;
        } else if self.screen == Screen::Summary {
            return;
        }
        let screen_tag = active.last_active_screen.as_tag();
        if let Ok(json) = serde_json::to_string(active) {
            let _ = self.store.save_active_checkpoint(
                &active.session_id,
                screen_tag,
                &json,
                now_ms / 1000,
            );
        }
    }

    fn clear_active_checkpoint(&mut self) {
        let _ = self.store.clear_active_checkpoint();
    }

    /// Leaves the active workout running and returns to Today so the user can check gear/history
    /// or choose Finish / Discard without losing sets or rest timer state.
    pub fn return_to_today_keeping_session(&mut self, now_ms: i64, tx: &mut Tx) {
        if let Some(active) = &mut self.active {
            if let Some(kind) = ActiveScreenKind::from_screen(self.screen) {
                active.last_active_screen = kind;
            }
        }
        self.persist_active_checkpoint(now_ms);
        self.overlay = Overlay::None;
        self.screen = Screen::Today;
        self.sync_keep_screen_on();
        tx.haptic(Haptic::Selection);
    }

    pub fn resume_active_workout(&mut self, now_ms: i64, tx: &mut Tx) {
        let resume_info = self.active.as_ref().map(|a| {
            let target_screen = a.last_active_screen.to_screen();
            let rest_still_running = matches!(
                a.phase,
                WorkoutPhase::LongRest | WorkoutPhase::ShortPause
            ) && (now_ms
                < a.rest_started_at_ms + (a.rest_duration_sec as i64) * 1000);
            let loc_id = a.location_id.clone();
            (target_screen, rest_still_running, loc_id)
        });
        let Some((target_screen, rest_still_running, _session_loc_id)) = resume_info else {
            return;
        };
        // Never mutate Today's `active_location_id` or `location_equipment` on resume;
        // active workout constraints are always resolved directly from `active.location_id`.
        self.refresh_active_weight_constraints();
        self.overlay = Overlay::None;
        self.screen = target_screen;
        self.sync_keep_screen_on();
        if let Some(active) = self.active.as_mut().filter(|a| a.is_stale(now_ms)) {
            let was_resting = active.phase == WorkoutPhase::LongRest;
            active.station_started_at_ms = now_ms;
            active.rest_overrun_since_ms = None;
            if active.stretch_started_at_ms.is_some() {
                active.stretch_started_at_ms = Some(now_ms);
            }
            if was_resting {
                self.skip_rest(now_ms, tx);
            } else {
                self.persist_active_checkpoint(now_ms);
            }
        } else if self.rest_auto_advance {
            // The rest ran out while the app was closed, so nothing was there to advance it.
            let ended_rest = self
                .active
                .as_ref()
                .filter(|a| a.phase == WorkoutPhase::LongRest && !rest_still_running)
                .map(|a| a.rest_started_at_ms + (a.rest_duration_sec as i64) * 1000);
            if let Some(end_ms) = ended_rest {
                self.auto_advance_rest(end_ms, now_ms);
            }
        }
        if target_screen == Screen::Workout && rest_still_running {
            self.start_phase_timer(now_ms, tx);
        } else if target_screen == Screen::Stretch {
            if let Some(active) = &mut self.active {
                if active.stretch_started_at_ms.is_none() {
                    active.stretch_started_at_ms = Some(now_ms);
                }
            }
        }
        tx.haptic(Haptic::Impact(ImpactStrength::Medium));
    }

    pub fn request_discard_active_workout(&mut self, now_ms: i64, tx: &mut Tx) {
        let logged_count = self
            .active
            .as_ref()
            .map(|a| a.all_session_sets.len())
            .unwrap_or(0);
        if logged_count > 0 {
            self.overlay = Overlay::ConfirmDiscardWorkout;
            tx.haptic(Haptic::Impact(ImpactStrength::Light));
        } else {
            self.discard_active_workout(now_ms, tx);
        }
    }

    /// Marks the session row closed, keeping the options it was started with even if Today's
    /// toggles have changed since.
    fn close_active_session(&mut self, status: &str, now_ms: i64) {
        let Some(active) = &mut self.active else {
            return;
        };
        let end_ms = active.end_ms_if_closed_at(now_ms);
        active.ended_at_ms = Some(end_ms);
        let mut session = self
            .store
            .list_workout_sessions()
            .unwrap_or_default()
            .into_iter()
            .find(|s| s.id == active.session_id)
            .unwrap_or_else(|| WorkoutSession {
                id: active.session_id.clone(),
                location_id: active.location_id.clone(),
                name: active.custom_workout_name.clone(),
                started_at: active.started_at_ms / 1000,
                ended_at: None,
                target_duration_min: active.target_duration_min,
                recommended_split: active.recommended_split,
                chosen_split: active.split_kind,
                include_warmup: self.include_warmup,
                include_plyo: self.include_plyo,
                include_cardio: self.include_cardio,
                include_stretch: self.include_stretch,
                status: String::new(),
            });
        session.ended_at = Some(end_ms / 1000);
        session.status = status.into();
        let _ = self.store.upsert_workout_session(&session, now_ms / 1000);
    }

    pub fn discard_active_workout(&mut self, now_ms: i64, tx: &mut Tx) {
        self.cancel_phase_timer();
        self.close_active_session("abandoned", now_ms);
        self.clear_active_checkpoint();
        self.active = None;
        self.active_recovered = false;
        self.include_pre_set_warmups = self.default_pre_set_warmups;
        self.pre_set_warmup_mode = self.default_pre_set_warmup_mode;
        self.overlay = Overlay::None;
        self.screen = Screen::Today;
        self.sync_keep_screen_on();
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Warning));
    }

    pub fn finalize_workout(&mut self, now_ms: i64, tx: &mut Tx) {
        self.cancel_phase_timer();
        self.clear_active_checkpoint();
        self.active_recovered = false;
        self.close_active_session("completed", now_ms);
        if let Some(active) = &mut self.active {
            active.phase = WorkoutPhase::ActiveSet;
            active.rest_overrun_since_ms = None;
            active.timer_id = 0;
            active.rest_alert_fired = true;

            // Build lossless OpenSet v1 export preview
            let domain_blocks = self
                .store
                .list_exercise_blocks(&active.session_id)
                .unwrap_or_default();
            let doc = export_workout(
                &active.session_id,
                active
                    .custom_workout_name
                    .as_deref()
                    .unwrap_or_else(|| split_label(active.split_kind)),
                Some(&active.location_id),
                &domain_blocks,
                &active.all_session_sets,
            );
            active.openset_preview = serde_json::to_string_pretty(&doc).ok();
            self.last_openset_export = active.openset_preview.clone();
        }
        self.overlay = Overlay::None;
        self.screen = Screen::Summary;
        self.sync_keep_screen_on();
        if self.sync_config.is_configured() {
            self.trigger_sync(tx);
        }
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn finish_summary_to_today(&mut self, now_ms: i64, tx: &mut Tx) {
        self.cancel_phase_timer();
        self.clear_active_checkpoint();
        self.active = None;
        self.active_recovered = false;
        self.include_pre_set_warmups = self.default_pre_set_warmups;
        self.pre_set_warmup_mode = self.default_pre_set_warmup_mode;
        self.overlay = Overlay::None;
        self.screen = Screen::Today;
        self.sync_keep_screen_on();
        self.recompute_plan(now_ms);
        tx.haptic(Haptic::Selection);
    }

    // -------------------------------------------------------------------------
    // Mid-Block & Upcoming Exercise Swapping (Per-Set Attribution Preserved)
    // -------------------------------------------------------------------------

    pub fn swap_candidates(&self, block_idx: usize, slot_idx: usize) -> Vec<SwapCandidate> {
        let (ex_id, is_unconstrained, eq_list) = if let Some(active) = &self.active {
            let ex = active
                .blocks
                .get(block_idx)
                .and_then(|b| b.slots.get(slot_idx))
                .map(|s| (s.exercise_id.as_str(), s.cap_adaptation.is_some()));
            let unc = is_unconstrained_location(&active.location_id);
            let eq = if unc {
                Vec::new()
            } else {
                self.equipment_for_location(&active.location_id)
            };
            (ex, unc, eq)
        } else {
            let ex = self
                .plan
                .blocks
                .get(block_idx)
                .and_then(|b| b.exercises.get(slot_idx))
                .map(|s| (s.exercise_id.as_str(), s.cap_adaptation.is_some()));
            (ex, false, self.location_equipment.clone())
        };

        let Some((id, is_capped)) = ex_id else {
            return Vec::new();
        };
        let Some(spec) = self.catalog.get(id) else {
            return Vec::new();
        };

        let mut cands = if is_unconstrained {
            rank_similar_swaps_unconstrained(
                &self.catalog,
                spec,
                &self.history,
                self.default_target_rir,
                &self.exercise_preferences,
                self.now_ms / 1000,
                self.bypass_reacclimation,
                6,
            )
        } else {
            rank_similar_swaps(
                &self.catalog,
                spec,
                is_capped,
                &eq_list,
                &self.history,
                self.default_target_rir,
                &self.exercise_preferences,
                self.now_ms / 1000,
                self.bypass_reacclimation,
                6,
            )
        };

        // If the pattern only had 1 available exercise at this location, include same-primary-muscle backups
        if cands.is_empty() {
            let primary: Vec<MuscleGroup> = spec.primary_muscles().collect();
            let mut regular = Vec::new();
            let mut excluded = Vec::new();
            for alt in self.catalog.all() {
                if alt.id == spec.id || alt.category != spec.category {
                    continue;
                }
                if !is_unconstrained && !anyset_engine::exercise_available(alt, &eq_list) {
                    continue;
                }
                if alt.primary_muscles().any(|m| primary.contains(&m)) {
                    let is_excl =
                        self.exercise_preferences.get(&alt.id) == Some(&ExercisePreference::Excluded);
                    if !is_excl && regular.len() >= 5 {
                        continue;
                    }
                    let presc = if is_unconstrained {
                        prescribe_unconstrained_for_history(
                            &self.catalog,
                            alt,
                            &self.history,
                            self.default_target_rir,
                            self.now_ms / 1000,
                            self.bypass_reacclimation,
                            5.0,
                        )
                    } else {
                        prescribe_for_history(
                            &self.catalog,
                            alt,
                            &eq_list,
                            &self.history,
                            self.default_target_rir,
                            self.now_ms / 1000,
                            self.bypass_reacclimation,
                        )
                    };
                    let item = SwapCandidate {
                        exercise_id: alt.id.clone(),
                        name: alt.name.clone(),
                        avoids_cap: is_capped && presc.cap_adaptation.is_none(),
                        prescribed: presc,
                        primary_overlap: 1.0,
                    };
                    if is_excl {
                        excluded.push(item);
                    } else {
                        regular.push(item);
                    }
                }
            }
            regular.extend(excluded);
            cands = regular;
        }
        cands
    }

    pub fn apply_swap(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        new_exercise_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let Some(spec) = self.catalog.get(new_exercise_id) else {
            return;
        };
        let is_unconstrained = self
            .active
            .as_ref()
            .is_some_and(|a| is_unconstrained_location(&a.location_id));
        let eq_list = if self.active.is_some() {
            self.active_session_equipment()
        } else {
            self.location_equipment.clone()
        };
        let mut prescribed = if is_unconstrained {
            prescribe_unconstrained_for_history(
                &self.catalog,
                spec,
                &self.history,
                self.default_target_rir,
                self.now_ms / 1000,
                self.bypass_reacclimation,
                5.0,
            )
        } else {
            prescribe_for_history(
                &self.catalog,
                spec,
                &eq_list,
                &self.history,
                self.default_target_rir,
                self.now_ms / 1000,
                self.bypass_reacclimation,
            )
        };
        if !self.show_high_rep_tempo_cues {
            prescribed.tempo_cue = None;
        }

        let now_sec = now_ms / 1000;
        let mut persist_block_info: Option<(String, String, Option<anyset_domain::CapAdaptation>, usize)> =
            None;
        let persist_favorite = self.swap_prefer_mode;
        if persist_favorite {
            let _ = self.store.set_exercise_preference(
                new_exercise_id,
                Some(ExercisePreference::Favorite),
                now_sec,
            );
            self.exercise_preferences
                .insert(new_exercise_id.to_string(), ExercisePreference::Favorite);
        }

        if let Some(active) = &mut self.active {
            let prior_ids: Vec<String> = active
                .blocks
                .iter()
                .take(block_idx)
                .filter(|b| b.role == BlockRole::Main)
                .flat_map(|b| b.slots.iter().map(|s| s.exercise_id.clone()))
                .collect();
            let prior_refs: Vec<&str> = prior_ids.iter().map(String::as_str).collect();
            if let Some(blk) = active.blocks.get_mut(block_idx) {
                let slot_has_logged_sets = blk
                    .slots
                    .get(slot_idx)
                    .is_some_and(|old| {
                        blk.logged_sets
                            .iter()
                            .any(|r| r.exercise_id == old.exercise_id)
                    });
                if active.include_pre_set_warmups
                    && !is_unconstrained
                    && blk.role == BlockRole::Main
                    && blk.current_round == 1
                    && !slot_has_logged_sets
                    && !is_conditioning_mode(blk.execution_mode)
                {
                    prescribed.warmup_sets = compute_slot_pre_set_warmups(
                        &self.catalog,
                        &eq_list,
                        &prior_refs,
                        &prescribed,
                        active.pre_set_warmup_mode,
                    );
                    if blk.slot_warmup_idx.len() < blk.slots.len() {
                        blk.slot_warmup_idx.resize(blk.slots.len(), 0);
                    }
                    if let Some(w_idx) = blk.slot_warmup_idx.get_mut(slot_idx) {
                        *w_idx = 0;
                    }
                }
                if let Some(slot) = blk.slots.get_mut(slot_idx) {
                    *slot = prescribed.clone();
                }
                if let Some(ov) = blk.slot_unit_overrides.get_mut(slot_idx) {
                    *ov = UnitOverride::default();
                }
                if slot_idx == 0 {
                    persist_block_info = Some((
                        active.session_id.clone(),
                        blk.block_id.clone(),
                        prescribed.cap_adaptation.clone(),
                        block_idx,
                    ));
                }
            }
            if active.block_idx == block_idx {
                if matches!(
                    active.phase,
                    WorkoutPhase::ActiveSet | WorkoutPhase::WarmupSet
                ) {
                    Self::enter_current_slot_phase(active);
                }
                Self::sync_inputs_for_current_slot(&self.catalog, &eq_list, active);
            }
        } else if let Some(pb) = self.plan.blocks.get_mut(block_idx) {
            if let Some(slot) = pb.exercises.get_mut(slot_idx) {
                *slot = prescribed;
            }
            // Added exercises are the plan's last blocks; keep the swapped-in one on rebuild.
            let first_added = self
                .plan
                .blocks
                .len()
                .saturating_sub(self.added_plan_exercise_ids.len());
            if let Some(id) = block_idx
                .checked_sub(first_added)
                .and_then(|i| self.added_plan_exercise_ids.get_mut(i))
            {
                *id = new_exercise_id.to_string();
            }
            self.refresh_plan_pre_set_warmups();
        }

        if let Some((session_id, block_id, cap_adaptation, blk_order)) = persist_block_info {
            let existing = self
                .store
                .list_exercise_blocks(&session_id)
                .unwrap_or_default()
                .into_iter()
                .find(|eb| eb.id == block_id);
            if let Some(mut eb) = existing {
                eb.planned_exercise_id = new_exercise_id.to_string();
                eb.cap_adaptation = cap_adaptation;
                let _ = self.store.upsert_exercise_block(&eb, now_sec);
            } else if let Some(blk) = self.active.as_ref().and_then(|a| a.blocks.get(blk_order)) {
                let eb = ExerciseBlock {
                    id: block_id,
                    session_id,
                    block_order: blk_order as u16,
                    execution_mode: blk.execution_mode,
                    group_label: blk.group_label.clone(),
                    group_slot: None,
                    transition_sec: if blk.execution_mode == ExecutionMode::Superset {
                        Some(15)
                    } else {
                        None
                    },
                    planned_exercise_id: new_exercise_id.to_string(),
                    cap_adaptation,
                    tempo_cue: None,
                    burst_target_count: if blk.execution_mode == ExecutionMode::Cluster {
                        Some(3)
                    } else {
                        None
                    },
                    block_time_cap_sec: None,
                    rest_between_sets_sec: blk.rest_between_sets_sec,
                    intra_set_rest_sec: if blk.execution_mode == ExecutionMode::Cluster {
                        Some(15)
                    } else {
                        None
                    },
                };
                let _ = self.store.upsert_exercise_block(&eb, now_sec);
            }
            self.persist_active_checkpoint(now_ms);
        } else if self.active.is_some() {
            self.persist_active_checkpoint(now_ms);
        }

        self.swap_prefer_mode = false;
        self.overlay = Overlay::None;
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn open_exercise_info(
        &mut self,
        exercise_id: impl Into<String>,
        block_idx: Option<usize>,
        slot_idx: Option<usize>,
        return_to: InfoReturn,
        tx: &mut Tx,
    ) {
        self.overlay = Overlay::Info {
            exercise_id: exercise_id.into(),
            block_idx,
            slot_idx,
            return_to,
        };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    /// Opens Exercise Info for a planned slot on the Today start screen, reading the
    /// current `exercise_id` live from `self.plan` so split switches and swaps never go stale.
    pub fn open_planned_exercise_info(
        &mut self,
        block_idx: usize,
        slot_idx: usize,
        tx: &mut Tx,
    ) {
        if let Some(ex_id) = self
            .plan
            .blocks
            .get(block_idx)
            .and_then(|b| b.exercises.get(slot_idx))
            .map(|e| e.exercise_id.clone())
        {
            // With a workout in progress, Today's rows only preview the next one, and swaps would
            // land in the running workout instead. Leave the slot off so Info offers no swap.
            let slot = self.active.is_none().then_some((block_idx, slot_idx));
            self.open_exercise_info(ex_id, slot.map(|s| s.0), slot.map(|s| s.1), InfoReturn::None, tx);
        }
    }

    /// Opens Exercise Info for the currently active workout block & slot, reading live from `self.active`.
    pub fn open_active_exercise_info(&mut self, tx: &mut Tx) {
        if let Some((ex_id, b_idx, s_idx)) = self.active.as_ref().and_then(|a| {
            let b_idx = a.block_idx;
            let blk = a.blocks.get(b_idx)?;
            let s_idx = blk.active_slot;
            let slot = blk.slots.get(s_idx)?;
            Some((slot.exercise_id.clone(), b_idx, s_idx))
        }) {
            self.open_exercise_info(ex_id, Some(b_idx), Some(s_idx), InfoReturn::None, tx);
        }
    }

    /// Adds or removes planned sets/rounds. Never finishes a block: "Complete early" does that.
    pub fn adjust_active_block_sets(&mut self, block_idx: usize, delta: i8, now_ms: i64, tx: &mut Tx) {
        let Some(blk) = self
            .active
            .as_mut()
            .and_then(|active| active.blocks.get_mut(block_idx))
        else {
            return;
        };
        if blk.completed {
            return;
        }
        let total = blk.total_rounds;
        let new_total = if delta < 0 {
            let floor = block_min_rounds(blk).min(total);
            total.saturating_add_signed(delta).max(floor)
        } else {
            total.saturating_add_signed(delta).min(total.max(10))
        };
        if new_total == total {
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }
        blk.total_rounds = new_total;
        self.persist_active_checkpoint(now_ms);
        tx.haptic(Haptic::Selection);
    }

    pub fn open_add_exercise_picker(&mut self, target: AddExerciseTarget, tx: &mut Tx) {
        self.add_exercise_search = TextEdit::default();
        self.add_exercise_available_only = match target {
            AddExerciseTarget::ActiveWorkout => self
                .active
                .as_ref()
                .is_none_or(|a| !is_unconstrained_location(&a.location_id)),
            AddExerciseTarget::CustomBuilder
            | AddExerciseTarget::CustomBuilderSupersetPartner(_)
            | AddExerciseTarget::CustomBuilderReplaceSlot(_, _) => {
                !matches!(self.cw_draft.location, CustomWorkoutLocation::NoLocation)
            }
            AddExerciseTarget::TodayPlan => true,
        };
        self.add_exercise_category = None;
        self.overlay = Overlay::AddExercisePicker { target };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    /// Resolves `(location_label, Option<equipment_list>)` for the active `AddExerciseTarget`.
    pub fn add_exercise_target_equipment(
        &self,
        target: AddExerciseTarget,
    ) -> (Option<String>, Option<Vec<LocationEquipment>>) {
        match target {
            AddExerciseTarget::TodayPlan => {
                let name = self
                    .active_location()
                    .map(|l| l.name.clone())
                    .or_else(|| Some("Home Gym".into()));
                (name, Some(self.location_equipment.clone()))
            }
            AddExerciseTarget::ActiveWorkout => match &self.active {
                Some(a) if is_unconstrained_location(&a.location_id) => (None, None),
                Some(a) => {
                    let name = self
                        .locations
                        .iter()
                        .find(|l| l.id == a.location_id)
                        .map(|l| l.name.clone());
                    (name, Some(self.equipment_for_location(&a.location_id)))
                }
                None => (
                    self.active_location().map(|l| l.name.clone()),
                    Some(self.location_equipment.clone()),
                ),
            },
            AddExerciseTarget::CustomBuilder
            | AddExerciseTarget::CustomBuilderSupersetPartner(_)
            | AddExerciseTarget::CustomBuilderReplaceSlot(_, _) => match &self.cw_draft.location {
                CustomWorkoutLocation::NoLocation => (None, None),
                CustomWorkoutLocation::ActiveLocation => (
                    self.active_location().map(|l| l.name.clone()),
                    Some(self.location_equipment.clone()),
                ),
                CustomWorkoutLocation::FixedLocation { location_id } => {
                    if let Some(loc) = self.locations.iter().find(|l| &l.id == location_id) {
                        (
                            Some(loc.name.clone()),
                            Some(self.equipment_for_location(location_id)),
                        )
                    } else {
                        (None, None)
                    }
                }
            },
        }
    }

    pub fn filtered_add_exercise_candidates(
        &self,
        limit: usize,
    ) -> Vec<(&ExerciseSpec, PrescribedExercise)> {
        let target = match self.overlay {
            Overlay::AddExercisePicker { target } => target,
            _ => AddExerciseTarget::TodayPlan,
        };
        let (_, target_eq) = self.add_exercise_target_equipment(target);
        let query = self.add_exercise_search.text.trim().to_lowercase();
        let mut matches: Vec<&ExerciseSpec> = self
            .catalog
            .all()
            .filter(|ex| {
                let cat_ok = match self.add_exercise_category {
                    None => matches!(
                        ex.category,
                        ExerciseCategory::Strength
                            | ExerciseCategory::Olympic
                            | ExerciseCategory::Plyometrics
                            | ExerciseCategory::Cardio
                    ),
                    Some(ExerciseCategory::Strength) => {
                        matches!(ex.category, ExerciseCategory::Strength | ExerciseCategory::Olympic)
                    }
                    Some(cat) => ex.category == cat,
                };
                if !cat_ok {
                    return false;
                }
                if self.add_exercise_available_only {
                    if let Some(eq_list) = target_eq.as_deref() {
                        if !anyset_engine::exercise_available(ex, eq_list) {
                            return false;
                        }
                    }
                }
                if query.is_empty() {
                    return true;
                }
                if ex.name.to_lowercase().contains(&query)
                    || ex.id.to_lowercase().contains(&query)
                    || pattern_label(ex.pattern).to_lowercase().contains(&query)
                {
                    return true;
                }
                ex.muscles
                    .iter()
                    .any(|m| muscle_label(m.muscle).to_lowercase().contains(&query))
            })
            .collect();

        matches.sort_by(|a, b| {
            let a_prefix = !query.is_empty() && a.name.to_lowercase().starts_with(&query);
            let b_prefix = !query.is_empty() && b.name.to_lowercase().starts_with(&query);
            let a_custom = self.catalog.is_custom(&a.id);
            let b_custom = self.catalog.is_custom(&b.id);
            b_prefix
                .cmp(&a_prefix)
                .then_with(|| b_custom.cmp(&a_custom))
                .then_with(|| b.is_compound.cmp(&a.is_compound))
                .then_with(|| a.name.cmp(&b.name))
        });

        matches
            .into_iter()
            .take(limit)
            .map(|ex| {
                let presc = match target_eq.as_deref() {
                    Some(eq_list) => prescribe_for_history(
                        &self.catalog,
                        ex,
                        eq_list,
                        &self.history,
                        self.default_target_rir,
                        self.now_ms / 1000,
                        self.bypass_reacclimation,
                    ),
                    None => prescribe_unconstrained_for_history(
                        &self.catalog,
                        ex,
                        &self.history,
                        self.default_target_rir,
                        self.now_ms / 1000,
                        self.bypass_reacclimation,
                        5.0,
                    ),
                };
                (ex, presc)
            })
            .collect()
    }

    fn ad_hoc_block_for_equipment(
        &self,
        exercise_id: &str,
        equipment: Option<&[LocationEquipment]>,
        now_sec: i64,
    ) -> Option<PlannedBlock> {
        let spec = self.catalog.get(exercise_id)?;
        let mut prescribed = match equipment {
            Some(eq_list) => prescribe_for_history(
                &self.catalog,
                spec,
                eq_list,
                &self.history,
                self.default_target_rir,
                now_sec,
                self.bypass_reacclimation,
            ),
            None => prescribe_unconstrained_for_history(
                &self.catalog,
                spec,
                &self.history,
                self.default_target_rir,
                now_sec,
                self.bypass_reacclimation,
                5.0,
            ),
        };
        if !self.show_high_rep_tempo_cues {
            prescribed.tempo_cue = None;
        }

        let execution_mode = if spec.category == ExerciseCategory::Cardio
            || spec.pattern == MovementPattern::Conditioning
        {
            ExecutionMode::ForTime
        } else if prescribed.use_myo_reps {
            ExecutionMode::Cluster
        } else {
            ExecutionMode::Sequential
        };
        let role = if spec.category == ExerciseCategory::Cardio {
            BlockRole::CardioFinisher
        } else if spec.category == ExerciseCategory::Plyometrics {
            BlockRole::PlyoPrimer
        } else {
            BlockRole::Main
        };
        let sets = spec.default_sets.clamp(2, 4);
        let rest_sec = (((spec.default_rest_sec as f32 * self.rest_duration_scale) / 5.0).round()
            as u16
            * 5)
            .clamp(30, 300);

        Some(PlannedBlock {
            execution_mode,
            role,
            group_label: None,
            exercises: vec![prescribed],
            sets,
            rest_between_sets_sec: rest_sec,
            block_time_cap_sec: match execution_mode {
                ExecutionMode::Amrap => Some(600),
                ExecutionMode::Emom => Some((sets as u32) * 60),
                _ => None,
            },
            work_interval_sec: (execution_mode == ExecutionMode::Interval).then_some(60),
        })
    }

    fn ad_hoc_block(&self, exercise_id: &str, now_sec: i64) -> Option<PlannedBlock> {
        self.ad_hoc_block_for_equipment(exercise_id, Some(&self.location_equipment), now_sec)
    }

    pub fn add_exercise_to_session(
        &mut self,
        target: AddExerciseTarget,
        exercise_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        match target {
            AddExerciseTarget::TodayPlan => {
                if self.catalog.get(exercise_id).is_none() {
                    return;
                }
                self.added_plan_exercise_ids.push(exercise_id.to_string());
                self.append_added_plan_block(exercise_id, now_ms / 1000);
                self.overlay = Overlay::None;
            }
            AddExerciseTarget::CustomBuilder => {
                self.cw_add_exercise(exercise_id, now_ms, tx);
                return;
            }
            AddExerciseTarget::CustomBuilderSupersetPartner(block_idx) => {
                self.cw_add_superset_partner(block_idx, exercise_id, tx);
                return;
            }
            AddExerciseTarget::CustomBuilderReplaceSlot(block_idx, slot_idx) => {
                self.cw_replace_slot(block_idx, slot_idx, exercise_id, tx);
                return;
            }
            AddExerciseTarget::ActiveWorkout => {
                let is_unc = self
                    .active
                    .as_ref()
                    .is_some_and(|a| is_unconstrained_location(&a.location_id));
                let session_eq = self.active_session_equipment();
                let eq_opt = (!is_unc).then_some(session_eq.as_slice());
                let Some(block) = self.ad_hoc_block_for_equipment(exercise_id, eq_opt, now_ms / 1000) else {
                    return;
                };
                let PlannedBlock {
                    execution_mode,
                    role,
                    mut exercises,
                    sets,
                    rest_between_sets_sec: rest_sec,
                    block_time_cap_sec,
                    work_interval_sec,
                    ..
                } = block;
                if let Some(active) = &mut self.active {
                    if active.include_pre_set_warmups
                        && !is_unc
                        && role == BlockRole::Main
                        && !is_conditioning_mode(execution_mode)
                    {
                        let prior_ids: Vec<String> = active
                            .blocks
                            .iter()
                            .filter(|b| b.role == BlockRole::Main)
                            .flat_map(|b| b.slots.iter().map(|s| s.exercise_id.clone()))
                            .collect();
                        let prior_refs: Vec<&str> =
                            prior_ids.iter().map(String::as_str).collect();
                        for ex in &mut exercises {
                            ex.warmup_sets = compute_slot_pre_set_warmups(
                                &self.catalog,
                                &session_eq,
                                &prior_refs,
                                ex,
                                active.pre_set_warmup_mode,
                            );
                        }
                    }
                    let block_id = format!("blk-{}", Uuid::now_v7());
                    let block_order = active.blocks.len() as u16;
                    let now_sec = now_ms / 1000;
                    let eb = ExerciseBlock {
                        id: block_id.clone(),
                        session_id: active.session_id.clone(),
                        block_order,
                        execution_mode,
                        group_label: None,
                        group_slot: None,
                        transition_sec: None,
                        planned_exercise_id: exercise_id.to_string(),
                        cap_adaptation: exercises[0].cap_adaptation.clone(),
                        tempo_cue: None,
                        burst_target_count: if execution_mode == ExecutionMode::Cluster {
                            Some(3)
                        } else {
                            None
                        },
                        block_time_cap_sec,
                        rest_between_sets_sec: rest_sec,
                        intra_set_rest_sec: if execution_mode == ExecutionMode::Cluster {
                            Some(15)
                        } else {
                            None
                        },
                    };
                    let _ = self.store.upsert_exercise_block(&eb, now_sec);

                    let slot_len = exercises.len();
                    active.blocks.push(ActiveBlock {
                        block_id,
                        execution_mode,
                        role,
                        group_label: None,
                        slots: exercises,
                        total_rounds: sets,
                        current_round: 1,
                        active_slot: 0,
                        rest_between_sets_sec: rest_sec,
                        slot_warmup_idx: vec![0; slot_len],
                        slot_unit_overrides: vec![UnitOverride::default(); slot_len],
                        block_time_cap_sec,
                        work_interval_sec,
                        logged_sets: Vec::new(),
                        completed: false,
                    });
                    self.persist_active_checkpoint(now_ms);
                    self.overlay = Overlay::Lookahead;
                } else {
                    self.overlay = Overlay::None;
                }
            }
        }
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn dismiss_current_overlay(&mut self, tx: &mut Tx) {
        if matches!(self.overlay, Overlay::LocationPicker) && self.renaming_location_id.is_some() {
            self.cancel_rename_location(tx);
            return;
        }
        self.overlay = match &self.overlay {
            Overlay::Info { return_to, .. } => match return_to {
                InfoReturn::None => Overlay::None,
                InfoReturn::History => Overlay::History,
                InfoReturn::Catalog => Overlay::ExerciseCatalog,
                InfoReturn::Lookahead => Overlay::Lookahead,
                InfoReturn::Swap {
                    block_idx,
                    slot_idx,
                } => Overlay::Swap {
                    block_idx: *block_idx,
                    slot_idx: *slot_idx,
                },
                InfoReturn::AddExercise(target) => Overlay::AddExercisePicker { target: *target },
                InfoReturn::CustomBuilder => Overlay::CustomWorkoutBuilder,
                InfoReturn::CustomBlockEditor { block_idx } => Overlay::CustomBlockEditor {
                    block_idx: *block_idx,
                },
            },
            Overlay::CustomExerciseEditor { return_to, .. } => match return_to {
                CustomEditorReturn::Catalog => Overlay::ExerciseCatalog,
                CustomEditorReturn::AddExercise(target) => {
                    Overlay::AddExercisePicker { target: *target }
                }
                CustomEditorReturn::HistoryImport { .. } => Overlay::ImportHistory {
                    step: HistoryImportStep::Mapping,
                },
            },
            Overlay::ConfirmDeleteCustomExercise { exercise_id } => {
                Overlay::CustomExerciseEditor {
                    editing_id: Some(exercise_id.clone()),
                    return_to: CustomEditorReturn::Catalog,
                }
            }
            Overlay::EditWeightIncrement { equipment_id } => Overlay::EquipmentEditor {
                equipment_id: equipment_id.clone(),
            },
            Overlay::AddExercisePicker {
                target: AddExerciseTarget::ActiveWorkout,
            } => Overlay::Lookahead,
            Overlay::AddExercisePicker {
                target: AddExerciseTarget::CustomBuilder,
            } => Overlay::CustomWorkoutBuilder,
            Overlay::AddExercisePicker {
                target:
                    AddExerciseTarget::CustomBuilderSupersetPartner(block_idx)
                    | AddExerciseTarget::CustomBuilderReplaceSlot(block_idx, _),
            } => Overlay::CustomBlockEditor {
                block_idx: *block_idx,
            },
            Overlay::CustomBlockEditor { .. } => Overlay::CustomWorkoutBuilder,
            Overlay::ConfirmDeleteCustomWorkout { .. } => Overlay::CustomWorkoutBuilder,
            Overlay::ConfirmDiscardCustomDraft => Overlay::CustomWorkoutBuilder,
            Overlay::CustomWorkoutBuilder => {
                if self.cw_draft_dirty && !self.cw_draft.blocks.is_empty() {
                    Overlay::ConfirmDiscardCustomDraft
                } else {
                    self.return_overlay_from_custom_builder()
                }
            }
            Overlay::SessionDetail { .. } => Overlay::History,
            Overlay::ConfirmDeleteSession { session_id } => Overlay::SessionDetail {
                session_id: session_id.clone(),
            },
            _ => Overlay::None,
        };
        tx.haptic(Haptic::Selection);
    }

    // -------------------------------------------------------------------------
    // Exercise Catalog Browser & Custom Exercise CRUD
    // -------------------------------------------------------------------------

    pub fn open_exercise_catalog(&mut self, tx: &mut Tx) {
        self.overlay = Overlay::ExerciseCatalog;
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn clear_catalog_filters(&mut self, tx: &mut Tx) {
        self.catalog_search = TextEdit::default();
        self.catalog_available_only = false;
        self.catalog_category = None;
        self.catalog_muscle_filter = None;
        self.catalog_pattern_filter = None;
        tx.haptic(Haptic::Selection);
    }

    pub fn active_catalog_advanced_filter_count(&self) -> usize {
        usize::from(self.catalog_muscle_filter.is_some())
            + usize::from(self.catalog_pattern_filter.is_some())
    }

    pub fn filtered_catalog_ids(&self) -> Vec<String> {
        let query = self.catalog_search.text.trim().to_lowercase();
        let mut ids: Vec<(bool, String, String)> = self
            .catalog
            .all()
            .filter(|spec| {
                if self.catalog_available_only
                    && !anyset_engine::exercise_available(spec, &self.location_equipment)
                {
                    return false;
                }
                if let Some(cat) = self.catalog_category {
                    if !catalog_category_matches(spec, cat) {
                        return false;
                    }
                }
                if let Some(muscle) = self.catalog_muscle_filter {
                    if !spec.muscles.iter().any(|m| m.muscle == muscle) {
                        return false;
                    }
                }
                if let Some(pattern) = self.catalog_pattern_filter {
                    if spec.pattern != pattern {
                        return false;
                    }
                }
                if !query.is_empty() {
                    let name_hit = spec.name.to_lowercase().contains(&query);
                    let id_hit = spec.id.to_lowercase().contains(&query);
                    let eq_hit = equipment_label(&spec.primary_equipment)
                        .to_lowercase()
                        .contains(&query);
                    let muscle_hit = spec
                        .muscles
                        .iter()
                        .any(|m| muscle_label(m.muscle).to_lowercase().contains(&query));
                    let pattern_hit = pattern_label(spec.pattern)
                        .to_lowercase()
                        .contains(&query);
                    if !(name_hit || id_hit || eq_hit || muscle_hit || pattern_hit) {
                        return false;
                    }
                }
                true
            })
            .map(|spec| {
                (
                    !self.catalog.is_custom(&spec.id),
                    spec.name.to_lowercase(),
                    spec.id.clone(),
                )
            })
            .collect();
        ids.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        ids.into_iter().map(|(_, _, id)| id).collect()
    }

    pub fn open_new_custom_exercise(
        &mut self,
        prefill_name: Option<String>,
        return_to: CustomEditorReturn,
        tx: &mut Tx,
    ) {
        self.custom_ex_name = TextEdit::new(prefill_name.unwrap_or_default());
        self.custom_ex_notes = TextEdit::default();
        self.custom_ex_category = ExerciseCategory::Strength;
        self.custom_ex_pattern = MovementPattern::HorizontalPush;
        self.custom_ex_primary_muscle = None;
        self.custom_ex_secondary_muscles.clear();
        self.custom_ex_secondary_expanded = false;
        self.custom_ex_equipment = "dumbbell_pair".into();
        self.custom_ex_load_display = LoadDisplayMode::PerHandPair;
        self.custom_ex_error = None;
        self.custom_ex_more_patterns_expanded = false;
        self.overlay = Overlay::CustomExerciseEditor {
            editing_id: None,
            return_to,
        };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn open_edit_custom_exercise(&mut self, exercise_id: &str, tx: &mut Tx) {
        let Some(spec) = self.catalog.get(exercise_id).cloned() else {
            return;
        };
        self.custom_ex_name = TextEdit::new(spec.name);
        self.custom_ex_notes = TextEdit::new(spec.instructions.join("\n"));
        self.custom_ex_category = if spec.category == ExerciseCategory::Olympic {
            ExerciseCategory::Strength
        } else {
            spec.category
        };
        self.custom_ex_pattern = spec.pattern;
        self.custom_ex_primary_muscle = spec
            .muscles
            .iter()
            .find(|m| m.weight >= 0.99)
            .or_else(|| spec.muscles.first())
            .map(|m| m.muscle);
        self.custom_ex_secondary_muscles = spec
            .muscles
            .iter()
            .filter(|m| m.weight < 0.99 && Some(m.muscle) != self.custom_ex_primary_muscle)
            .map(|m| m.muscle)
            .collect();
        self.custom_ex_secondary_expanded = !self.custom_ex_secondary_muscles.is_empty();
        self.custom_ex_equipment = spec.primary_equipment;
        self.custom_ex_load_display = spec.load_display;
        self.custom_ex_error = None;
        self.custom_ex_more_patterns_expanded = !is_core_custom_pattern(spec.pattern);
        self.overlay = Overlay::CustomExerciseEditor {
            editing_id: Some(exercise_id.to_string()),
            return_to: CustomEditorReturn::Catalog,
        };
        tx.haptic(Haptic::Impact(ImpactStrength::Light));
    }

    pub fn save_custom_exercise(&mut self, now_ms: i64, tx: &mut Tx) {
        let name = self.custom_ex_name.text.trim().to_string();
        let Some(primary_muscle) = self.custom_ex_primary_muscle else {
            self.custom_ex_error =
                Some("Enter an exercise name and pick a primary muscle.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        };
        if name.is_empty() {
            self.custom_ex_error =
                Some("Enter an exercise name and pick a primary muscle.".into());
            tx.haptic(Haptic::Notify(HapticOutcome::Warning));
            return;
        }

        let (editing_id, return_to) = match &self.overlay {
            Overlay::CustomExerciseEditor {
                editing_id,
                return_to,
            } => (editing_id.clone(), return_to.clone()),
            _ => (None, CustomEditorReturn::Catalog),
        };

        let id = if let Some(existing_id) = editing_id {
            existing_id
        } else {
            let base = format!("custom-{}", slugify_exercise_name(&name));
            if self.catalog.get(&base).is_none() {
                base
            } else {
                let mut suffix = 2usize;
                loop {
                    let candidate = format!("{base}-{suffix}");
                    if self.catalog.get(&candidate).is_none() {
                        break candidate;
                    }
                    suffix += 1;
                }
            }
        };

        let mut muscles = vec![MuscleContribution {
            muscle: primary_muscle,
            weight: 1.0,
        }];
        let mut secondaries: Vec<MuscleGroup> = self
            .custom_ex_secondary_muscles
            .iter()
            .copied()
            .filter(|m| *m != primary_muscle)
            .collect();
        secondaries.sort();
        for m in secondaries {
            muscles.push(MuscleContribution {
                muscle: m,
                weight: 0.5,
            });
        }

        let is_compound = is_compound_pattern(self.custom_ex_pattern);
        let is_bodyweight = self.custom_ex_load_display == LoadDisplayMode::BodyweightPlus
            || self.custom_ex_equipment == "none";
        let instructions: Vec<String> = self
            .custom_ex_notes
            .text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToString::to_string)
            .collect();

        let (default_rep_min, default_rep_max, default_rest_sec, fatigue_cost) = if is_compound {
            (8, 12, 90, 1.0)
        } else {
            (12, 15, 60, 0.65)
        };

        let spec = ExerciseSpec {
            id,
            name,
            category: self.custom_ex_category,
            pattern: self.custom_ex_pattern,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound,
            is_unilateral: self.custom_ex_load_display == LoadDisplayMode::SingleImplement,
            is_bodyweight,
            load_display: self.custom_ex_load_display,
            primary_equipment: self.custom_ex_equipment.clone(),
            extra_equipment: Vec::new(),
            muscles,
            cap_escalation_chain: Vec::new(),
            default_sets: 3,
            default_rep_min,
            default_rep_max,
            default_rest_sec,
            fatigue_cost,
            warmup_eligible: is_compound && self.custom_ex_category == ExerciseCategory::Strength,
            instructions,
            tips: Vec::new(),
            image_start: None,
            image_peak: None,
        };

        if let Err(err) = self.store.upsert_custom_exercise(&spec, now_ms / 1000) {
            self.custom_ex_error = Some(format!("Failed to save custom exercise: {err}"));
            tx.haptic(Haptic::Notify(HapticOutcome::Error));
            return;
        }
        let saved_id = spec.id.clone();
        let saved_name_lower = spec.name.to_lowercase();
        let saved_available = anyset_engine::exercise_available(&spec, &self.location_equipment);
        self.catalog.upsert_custom(spec);
        self.custom_ex_error = None;
        self.recompute_plan(now_ms);
        self.overlay = match return_to {
            CustomEditorReturn::Catalog => Overlay::ExerciseCatalog,
            CustomEditorReturn::AddExercise(target) => {
                if self.add_exercise_available_only && !saved_available {
                    self.add_exercise_available_only = false;
                }
                let q = self.add_exercise_search.text.trim().to_lowercase();
                if !q.is_empty() && !saved_name_lower.contains(&q) {
                    self.add_exercise_search = TextEdit::default();
                }
                Overlay::AddExercisePicker { target }
            }
            CustomEditorReturn::HistoryImport { raw_name } => {
                self.history_import_overrides
                    .insert(raw_name, Some(saved_id));
                Overlay::ImportHistory {
                    step: HistoryImportStep::Mapping,
                }
            }
        };
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    pub fn confirm_delete_custom_exercise(
        &mut self,
        exercise_id: &str,
        now_ms: i64,
        tx: &mut Tx,
    ) {
        let _ = self.store.delete_custom_exercise(exercise_id, now_ms / 1000);
        self.catalog.remove_custom(exercise_id);
        self.recompute_plan(now_ms);
        self.overlay = Overlay::ExerciseCatalog;
        tx.haptic(Haptic::Notify(HapticOutcome::Success));
    }

    /// Returns the most recent completed sets for `exercise_id` from recent in-memory history.
    pub fn last_session_sets(&self, exercise_id: &str) -> Vec<&WorkoutSet> {
        self.history
            .iter()
            .filter(|s| s.exercise_id == exercise_id && s.completed_at.is_some())
            .rev()
            .take(4)
            .collect()
    }

    /// Fractional muscle volume credited to `sets`, highest first. Uses each set's own exercise, so
    /// mid-block swaps are credited correctly, and the same rules as the weekly recovery totals.
    pub fn credited_muscle_volume(&self, sets: &[WorkoutSet]) -> Vec<(MuscleGroup, f32)> {
        let mut credited: HashMap<MuscleGroup, f32> = HashMap::new();
        for ws in sets {
            let Some(ex) = self.catalog.get(&ws.exercise_id) else {
                continue;
            };
            if anyset_engine::counts_toward_weekly_volume(ex, ws) {
                for contrib in &ex.muscles {
                    *credited.entry(contrib.muscle).or_insert(0.0) += contrib.weight;
                }
            }
        }
        let mut out: Vec<_> = credited.into_iter().collect();
        out.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| muscle_label(a.0).cmp(muscle_label(b.0)))
        });
        out
    }

    /// Returns grouped historical sessions and best cross-location e1RM for `exercise_id`
    /// directly from SQLite (spanning all history, not limited to the 14-day recovery window).
    pub fn exercise_history_summary(&self, exercise_id: &str) -> ExerciseHistorySummary {
        self.exercise_history_summary_at(exercise_id, self.now_ms / 1000)
    }

    pub fn exercise_history_summary_at(
        &self,
        exercise_id: &str,
        now_sec: i64,
    ) -> ExerciseHistorySummary {
        let entries = self
            .store
            .list_exercise_history(exercise_id, EXERCISE_HISTORY_LIMIT)
            .unwrap_or_default();
        let all_sets: Vec<WorkoutSet> = entries.iter().map(|e| e.set.clone()).collect();
        let best_e1rm_lb = anyset_engine::best_exercise_e1rm_lb(exercise_id, &all_sets);
        let trend = anyset_engine::compute_exercise_trend(exercise_id, &all_sets, now_sec);
        let total_logged_sets = all_sets
            .iter()
            .filter(|ws| ws.set_kind.counts_as_set())
            .count();

        let mut sessions: Vec<ExerciseHistorySession> = Vec::new();
        let mut group_keys: Vec<(Option<String>, String, i64)> = Vec::new();

        for entry in entries {
            let ts = entry.set.completed_at.unwrap_or(0);
            let same_group = group_keys.last().is_some_and(|(prev_sid, prev_bid, prev_ts)| {
                match (&entry.session_id, prev_sid) {
                    (Some(a), Some(b)) => a == b,
                    (None, None) => entry.set.block_id == *prev_bid && (*prev_ts - ts).abs() <= 7200,
                    _ => false,
                }
            });

            if same_group {
                if let Some(last_sess) = sessions.last_mut() {
                    last_sess.sets.push(entry.set);
                }
                if let Some(last_key) = group_keys.last_mut() {
                    last_key.2 = ts;
                }
            } else {
                let location_name = entry.location_id.as_deref().map(|loc_id| {
                    self.locations
                        .iter()
                        .find(|l| l.id == loc_id)
                        .map(|l| l.name.clone())
                        .unwrap_or_else(|| loc_id.to_string())
                });
                group_keys.push((entry.session_id, entry.set.block_id.clone(), ts));
                sessions.push(ExerciseHistorySession {
                    completed_at: ts,
                    location_name,
                    sets: vec![entry.set],
                });
            }
        }

        for sess in &mut sessions {
            sess.sets.reverse();
        }
        sessions.truncate(5);

        ExerciseHistorySummary {
            best_e1rm_lb,
            total_logged_sets,
            sessions,
            trend,
        }
    }
}

pub fn block_completed_rounds(blk: &ActiveBlock) -> u8 {
    if blk.execution_mode == ExecutionMode::Superset {
        (blk.logged_sets.len() / blk.slots.len().max(1)) as u8
    } else {
        blk.logged_sets.iter().filter(|r| !r.is_myo_mini).count() as u8
    }
}

/// Fewest rounds an unfinished block can be trimmed to: what's logged plus one still to do.
pub fn block_min_rounds(blk: &ActiveBlock) -> u8 {
    block_completed_rounds(blk).saturating_add(1)
}

pub fn readiness_status_word(readiness: f32) -> &'static str {
    if readiness >= 0.72 {
        "Ready"
    } else if readiness >= 0.45 {
        "Partly"
    } else {
        "Tired"
    }
}

pub fn muscle_slug(m: MuscleGroup) -> &'static str {
    match m {
        MuscleGroup::Chest => "chest",
        MuscleGroup::UpperBack => "upper_back",
        MuscleGroup::Lats => "lats",
        MuscleGroup::FrontDelts => "front_delts",
        MuscleGroup::SideDelts => "side_delts",
        MuscleGroup::RearDelts => "rear_delts",
        MuscleGroup::Biceps => "biceps",
        MuscleGroup::Triceps => "triceps",
        MuscleGroup::Forearms => "forearms",
        MuscleGroup::Quads => "quads",
        MuscleGroup::Hamstrings => "hamstrings",
        MuscleGroup::Glutes => "glutes",
        MuscleGroup::Calves => "calves",
        MuscleGroup::Adductors => "adductors",
        MuscleGroup::Traps => "traps",
        MuscleGroup::Abs => "abs",
        MuscleGroup::Erectors => "erectors",
        MuscleGroup::HipFlexors => "hip_flexors",
    }
}

pub fn muscle_label(m: MuscleGroup) -> &'static str {
    match m {
        MuscleGroup::Chest => "Chest",
        MuscleGroup::UpperBack => "Upper Back",
        MuscleGroup::Lats => "Lats",
        MuscleGroup::FrontDelts => "Front Delts",
        MuscleGroup::SideDelts => "Side Delts",
        MuscleGroup::RearDelts => "Rear Delts",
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
        MuscleGroup::HipFlexors => "Hip Flexors",
    }
}

pub fn pattern_label(p: MovementPattern) -> &'static str {
    match p {
        MovementPattern::HorizontalPush => "Horizontal Push",
        MovementPattern::VerticalPush => "Vertical Push",
        MovementPattern::HorizontalPull => "Horizontal Pull",
        MovementPattern::VerticalPull => "Vertical Pull",
        MovementPattern::LateralRaise => "Lateral Raise",
        MovementPattern::RearDelt => "Rear Delt",
        MovementPattern::ElbowFlexion => "Elbow Flexion",
        MovementPattern::ElbowExtension => "Elbow Extension",
        MovementPattern::Squat => "Squat",
        MovementPattern::Hinge => "Hinge",
        MovementPattern::HipThrust => "Hip Thrust",
        MovementPattern::CalfRaise => "Calf Raise",
        MovementPattern::Core => "Core",
        MovementPattern::Carry => "Carry",
        MovementPattern::Conditioning => "Conditioning",
        MovementPattern::Plyometric => "Plyometric",
        MovementPattern::Mobility => "Mobility",
    }
}

pub fn format_relative_age(completed_at_sec: i64, now_sec: i64) -> String {
    let diff = (now_sec - completed_at_sec).max(0);
    if diff < 3600 {
        let mins = (diff / 60).max(1);
        format!("{mins}m ago")
    } else if diff < 86_400 {
        let hrs = diff / 3600;
        format!("{hrs}h ago")
    } else {
        let days = diff / 86_400;
        if days == 1 {
            "Yesterday".into()
        } else {
            format!("{days}d ago")
        }
    }
}

/// Formats a Unix epoch timestamp (seconds) as a compact UTC date `YYYY-MM-DD`.
pub fn format_utc_date(epoch_sec: i64) -> String {
    let z = epoch_sec.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn history_display_weight_lb(total_weight_lb: f32, spec: Option<&ExerciseSpec>) -> f32 {
    match spec.map(|s| s.load_display) {
        Some(LoadDisplayMode::PerHandPair) => total_weight_lb / 2.0,
        _ => total_weight_lb,
    }
}

/// Formats a local 12-hour wall-clock finish time (e.g., `"6:52"` or `"12:05"`),
/// given `now_ms`, `duration_min`, and `utc_offset_sec`.
pub fn format_finish_clock(now_ms: i64, duration_min: u16, utc_offset_sec: i32) -> String {
    let finish_sec = (now_ms / 1000) + (duration_min as i64) * 60 + (utc_offset_sec as i64);
    let day_sec = finish_sec.rem_euclid(86_400);
    let hour24 = (day_sec / 3600) as u32;
    let min = ((day_sec % 3600) / 60) as u32;
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour12}:{min:02}")
}
pub fn split_label(split: SplitKind) -> &'static str {
    match split {
        SplitKind::Lower => "Lower Body",
        SplitKind::Upper => "Upper Body",
        SplitKind::FullBody => "Full Body",
        SplitKind::Push => "Push",
        SplitKind::Pull => "Pull",
        SplitKind::ArmsDelts => "Arms & Delts",
        SplitKind::ChestBack => "Chest & Back",
        SplitKind::Conditioning => "Conditioning",
        SplitKind::Custom => "Custom",
    }
}

pub fn equipment_label(id: &str) -> &'static str {
    if let Some(tpl) = EQUIPMENT_CATALOG.iter().find(|t| t.id == id) {
        return tpl.name;
    }
    match id {
        "none" | "" => "Bodyweight / None",
        "smith_machine" => "Smith Machine",
        "hack_squat" => "Hack Squat",
        "chest_press_machine" => "Chest Press Machine",
        "pec_deck" => "Pec Deck",
        "calf_raise_machine" => "Calf Raise Machine",
        "preacher_bench" => "Preacher Bench",
        "back_extension" => "Back Extension",
        "selectorized_machine" => "Selectorized Machine",
        "plate_loaded_machine" => "Plate-Loaded Machine",
        "suspension_trainer" => "Suspension Trainer",
        "accessories" => "Accessories",
        _ => "Equipment",
    }
}

pub fn slugify_exercise_name(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "exercise".to_string()
    } else {
        out
    }
}

pub fn is_compound_pattern(pattern: MovementPattern) -> bool {
    matches!(
        pattern,
        MovementPattern::HorizontalPush
            | MovementPattern::VerticalPush
            | MovementPattern::HorizontalPull
            | MovementPattern::VerticalPull
            | MovementPattern::Squat
            | MovementPattern::Hinge
            | MovementPattern::HipThrust
    )
}

pub fn is_core_custom_pattern(pattern: MovementPattern) -> bool {
    matches!(
        pattern,
        MovementPattern::HorizontalPush
            | MovementPattern::VerticalPush
            | MovementPattern::HorizontalPull
            | MovementPattern::VerticalPull
            | MovementPattern::Squat
            | MovementPattern::Hinge
            | MovementPattern::HipThrust
            | MovementPattern::LateralRaise
            | MovementPattern::ElbowFlexion
            | MovementPattern::ElbowExtension
            | MovementPattern::Core
            | MovementPattern::Conditioning
    )
}

pub fn catalog_category_label(cat: ExerciseCategory) -> &'static str {
    match cat {
        ExerciseCategory::Strength | ExerciseCategory::Olympic => "Strength",
        ExerciseCategory::Plyometrics => "Plyo",
        ExerciseCategory::Cardio => "Cardio",
        ExerciseCategory::Stretching => "Stretch",
    }
}

pub fn catalog_category_matches(spec: &ExerciseSpec, filter: ExerciseCategory) -> bool {
    match filter {
        ExerciseCategory::Strength => {
            matches!(spec.category, ExerciseCategory::Strength | ExerciseCategory::Olympic)
        }
        other => spec.category == other,
    }
}

pub fn load_display_label(mode: LoadDisplayMode) -> &'static str {
    match mode {
        LoadDisplayMode::PerHandPair => "Per-Hand Pair",
        LoadDisplayMode::SingleImplement => "Single Implement",
        LoadDisplayMode::TotalLoad => "Total Load",
        LoadDisplayMode::StackSetting => "Stack Setting",
        LoadDisplayMode::BandResistance => "Band",
        LoadDisplayMode::BodyweightPlus => "Bodyweight+",
    }
}

pub fn default_load_display_for_equipment(equipment_id: &str) -> LoadDisplayMode {
    match equipment_id {
        "dumbbell_pair" => LoadDisplayMode::PerHandPair,
        "kettlebells" | "wall_ball" | "sandbag" => LoadDisplayMode::SingleImplement,
        "cable_stack" | "lat_pulldown" | "seated_cable_row" | "leg_extension" | "leg_curl" => {
            LoadDisplayMode::StackSetting
        }
        "resistance_bands" => LoadDisplayMode::BandResistance,
        "none" | "pullup_bar" | "dip_station" | "adjustable_bench" | "power_rack" | "plyo_box" => {
            LoadDisplayMode::BodyweightPlus
        }
        _ => LoadDisplayMode::TotalLoad,
    }
}

pub fn equipment_category(id: &str) -> EquipmentFilterCategory {
    if let Some(tmpl) = EQUIPMENT_CATALOG.iter().find(|t| t.id == id) {
        return match tmpl.category {
            "Free Weights" => EquipmentFilterCategory::FreeWeights,
            "Benches & Racks" => EquipmentFilterCategory::RacksAndBenches,
            "Cables & Machines" => EquipmentFilterCategory::CablesAndMachines,
            "Cardio & Conditioning" => EquipmentFilterCategory::CardioAndConditioning,
            "Bands" => EquipmentFilterCategory::BandsAndGear,
            _ => EquipmentFilterCategory::BandsAndGear,
        };
    }
    match id {
        "barbell" | "dumbbells" | "plates" | "ez_bar" | "kettlebell" => {
            EquipmentFilterCategory::FreeWeights
        }
        "flat_bench" | "incline_bench" | "squat_rack" | "half_rack" | "ghd" | "roman_chair"
        | "preacher_curl_bench" | "landmine" => EquipmentFilterCategory::RacksAndBenches,
        "smith_machine"
        | "hack_squat"
        | "pec_deck"
        | "chest_press_machine"
        | "selectorized_machine"
        | "plate_loaded_machine"
        | "calf_raise_machine"
        | "shoulder_press_machine"
        | "row_machine"
        | "adductor_abductor"
        | "assisted_pullup" => EquipmentFilterCategory::CablesAndMachines,
        "elliptical" | "stairmaster" | "jump_rope" | "battle_ropes" | "medicine_ball" => {
            EquipmentFilterCategory::CardioAndConditioning
        }
        "suspension_trainer" | "accessories" | "lifting_belt" | "wrist_wraps" | "ankle_straps"
        | "resistance_tubes" => EquipmentFilterCategory::BandsAndGear,
        _ => EquipmentFilterCategory::BandsAndGear,
    }
}

pub fn matches_equipment_filter(
    equipment_id: &str,
    name: &str,
    secondary_text: Option<&str>,
    query: &str,
    category: EquipmentFilterCategory,
) -> bool {
    if category != EquipmentFilterCategory::All && equipment_category(equipment_id) != category {
        return false;
    }
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    name.to_ascii_lowercase().contains(&q)
        || equipment_id.to_ascii_lowercase().contains(&q)
        || secondary_text.is_some_and(|s| s.to_ascii_lowercase().contains(&q))
}

pub fn equipment_constraint_summary(eq: &LocationEquipment, units: UnitPrefs) -> String {
    let unit = units.weight;
    let unit_s = unit.short();
    match &eq.constraint {
        EquipmentConstraint::FreeWeight {
            per_hand,
            min_lb,
            max_lb,
            increment_lb,
            discrete_lb,
        } => {
            if let Some(list) = discrete_lb.as_ref().filter(|l| !l.is_empty()) {
                if list.len() <= 4 {
                    let joined = list
                        .iter()
                        .map(|w| units.format_weight_value(*w))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!("{joined} {unit_s} · discrete")
                } else {
                    format!(
                        "{} / {} … {} {unit_s} ({})",
                        units.format_weight_value(list[0]),
                        units.format_weight_value(list[1]),
                        units.format_weight_value(list[list.len() - 1]),
                        list.len()
                    )
                }
            } else {
                let step = if increment_lb.is_finite() && *increment_lb > 0.0 {
                    *increment_lb
                } else {
                    5.0
                };
                let step_disp = display_step_in_unit(step, unit);
                if *per_hand {
                    format!(
                        "{}–{} {unit_s} ea · {} {unit_s} step",
                        units.format_weight_value(*min_lb),
                        units.format_weight_value(*max_lb),
                        format_lb(step_disp)
                    )
                } else {
                    format!(
                        "{}–{} {unit_s} · {} {unit_s} step",
                        units.format_weight_value(*min_lb),
                        units.format_weight_value(*max_lb),
                        format_lb(step_disp)
                    )
                }
            }
        }
        EquipmentConstraint::PlateLoaded {
            bar_weight_lb,
            max_total_lb,
            smallest_plate_pair_lb,
            plate_pairs,
        } => {
            let max_lb = max_total_lb.unwrap_or(405.0);
            if plate_pairs.as_ref().is_some_and(|p| !p.is_empty()) {
                let count = eq.constraint.available_settings_lb().len();
                format!(
                    "Bar {} {unit_s} · Max {} {unit_s} · {count} loads",
                    units.format_weight_value(*bar_weight_lb),
                    units.format_weight_value(max_lb)
                )
            } else {
                let step = if smallest_plate_pair_lb.is_finite() && *smallest_plate_pair_lb > 0.0 {
                    *smallest_plate_pair_lb
                } else {
                    5.0
                };
                format!(
                    "Bar {} {unit_s} · Max {} {unit_s} · {} {unit_s} step",
                    units.format_weight_value(*bar_weight_lb),
                    units.format_weight_value(max_lb),
                    format_lb(display_step_in_unit(step, unit))
                )
            }
        }
        EquipmentConstraint::SelectorizedStack {
            min_lb,
            max_lb,
            increment_lb,
            add_on_pin_lb,
            pulley_ratio,
        } => {
            let ratio = match pulley_ratio {
                anyset_domain::PulleyRatio::OneToOne => "1:1",
                anyset_domain::PulleyRatio::TwoToOne => "2:1",
            };
            let tail = match add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0) {
                Some(p) => format!("+{} pin", units.format_weight_value(p)),
                None => format!(
                    "{} {unit_s} step",
                    format_lb(display_step_in_unit(
                        if increment_lb.is_finite() && *increment_lb > 0.0 {
                            *increment_lb
                        } else {
                            10.0
                        },
                        unit
                    ))
                ),
            };
            format!(
                "{}–{} {unit_s} · {ratio} · {tail}",
                units.format_weight_value(*min_lb),
                units.format_weight_value(*max_lb)
            )
        }
        EquipmentConstraint::ResistanceBands { bands, .. } => {
            if bands.is_empty() {
                "No bands added".into()
            } else {
                let max_stack = eq.constraint.max_setting_lb().unwrap_or(0.0);
                let noun = if bands.len() == 1 { "band" } else { "bands" };
                format!(
                    "{} {noun} · Max {}",
                    bands.len(),
                    units.format_weight_with_unit(max_stack)
                )
            }
        }
        EquipmentConstraint::Station {
            supports_added_weight,
            max_added_weight_lb,
            added_weight_increment_lb,
        } => {
            if *supports_added_weight {
                let max_lb = max_added_weight_lb.unwrap_or(90.0);
                let step = added_weight_increment_lb
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(5.0);
                format!(
                    "BW to +{} {unit_s} · {} {unit_s} step",
                    units.format_weight_value(max_lb),
                    format_lb(display_step_in_unit(step, unit))
                )
            } else {
                "Availability only".into()
            }
        }
    }
}

pub fn format_mmss(total_secs: i64) -> String {
    let s = total_secs.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

fn logged_row_from_set(
    catalog: &ExerciseCatalog,
    ws: &WorkoutSet,
    set_number: u16,
) -> LoggedRow {
    let spec = catalog.get(&ws.exercise_id);
    let total_lb = ws.actual_weight_lb.or(ws.target_weight_lb).unwrap_or(0.0);
    let display_lb = history_display_weight_lb(total_lb, spec);
    let name = spec
        .map(|e| e.name.clone())
        .unwrap_or_else(|| ws.exercise_id.clone());
    LoggedRow {
        set_id: ws.id.clone(),
        set_number,
        exercise_id: ws.exercise_id.clone(),
        exercise_name: name,
        display_weight_lb: display_lb,
        total_weight_lb: total_lb,
        reps: ws.actual_reps.or(ws.target_reps_max).unwrap_or(0),
        rir: ws.actual_rir.or(ws.target_rir).unwrap_or(2.0),
        is_myo_mini: ws.set_kind == SetKind::MyoMini,
        distance_m: ws.actual_distance_m,
        duration_sec: ws.actual_duration_sec,
        watts: ws.actual_watts,
        calories: ws.actual_calories,
        rpe: ws.actual_rpe,
    }
}

fn reconcile_active_workout_from_store(
    catalog: &ExerciseCatalog,
    _location_equipment: &[LocationEquipment],
    store: &LocalStore,
    active: &mut ActiveWorkout,
    now_ms: i64,
) {
    let domain_blocks = store
        .list_exercise_blocks(&active.session_id)
        .unwrap_or_default();

    let mut seen_all: HashSet<String> = active
        .all_session_sets
        .iter()
        .map(|s| s.id.clone())
        .collect();
    let mut db_by_id: std::collections::HashMap<String, WorkoutSet> =
        std::collections::HashMap::new();

    for eb in &domain_blocks {
        let db_sets = store.list_sets_for_block(&eb.id).unwrap_or_default();
        for ws in db_sets {
            db_by_id.insert(ws.id.clone(), ws.clone());
            if seen_all.insert(ws.id.clone()) {
                active.all_session_sets.push(ws.clone());
            }
            if let Some(blk) = active.blocks.iter_mut().find(|b| b.block_id == eb.id) {
                if !blk.logged_sets.iter().any(|r| r.set_id == ws.id) {
                    let next_num = (blk.logged_sets.len() + 1) as u16;
                    blk.logged_sets
                        .push(logged_row_from_set(catalog, &ws, next_num));
                }
            }
        }
    }

    // Prefer persisted SQLite set data if any field (e.g. RIR) was updated.
    for ws in &mut active.all_session_sets {
        if let Some(db_ws) = db_by_id.get(&ws.id) {
            *ws = db_ws.clone();
        }
    }
    for blk in &mut active.blocks {
        let mut deduped_rows = Vec::with_capacity(blk.logged_sets.len());
        let mut seen_blk = HashSet::new();
        for mut row in blk.logged_sets.drain(..) {
            if seen_blk.insert(row.set_id.clone()) {
                if let Some(db_ws) = db_by_id.get(&row.set_id) {
                    if let Some(rir) = db_ws.actual_rir {
                        row.rir = rir;
                    }
                    if let Some(reps) = db_ws.actual_reps {
                        row.reps = reps;
                    }
                }
                row.set_number = (deduped_rows.len() + 1) as u16;
                deduped_rows.push(row);
            }
        }
        blk.logged_sets = deduped_rows;
    }

    active.timer_id = next_process_timer_id();
    active.cta_lock_until_ms = 0;
    active.rest_alert_fired = true;
    if matches!(
        active.phase,
        WorkoutPhase::LongRest | WorkoutPhase::ShortPause
    ) {
        let end_ms = active.rest_started_at_ms + (active.rest_duration_sec as i64) * 1000;
        active.rest_alert_fired = now_ms >= end_ms;
    }
    if active.blocks.is_empty() {
        active.block_idx = 0;
    } else if active.block_idx >= active.blocks.len() {
        active.block_idx = active.blocks.len() - 1;
    }
    if active.warmup_drills.is_empty()
        && active.warmup_ramp.is_empty()
        && active.last_active_screen == ActiveScreenKind::Warmup
    {
        active.last_active_screen = ActiveScreenKind::Workout;
    }
    if active.phase == WorkoutPhase::WarmupSet
        && active
            .blocks
            .get(active.block_idx)
            .is_none_or(|b| b.current_warmup_set().is_none())
    {
        active.phase = WorkoutPhase::ActiveSet;
    }
    if active.stretch_ids.is_empty() && active.last_active_screen == ActiveScreenKind::Stretch {
        active.last_active_screen = ActiveScreenKind::Workout;
    }
}

fn build_fallback_active_workout(
    catalog: &ExerciseCatalog,
    location_equipment: &[LocationEquipment],
    store: &LocalStore,
    session: &WorkoutSession,
) -> Option<ActiveWorkout> {
    let domain_blocks = store.list_exercise_blocks(&session.id).ok()?;
    if domain_blocks.is_empty() {
        return None;
    }

    let history = store.list_all_completed_sets().unwrap_or_default();
    let default_sets: u8 = 3;
    let mut blocks = Vec::with_capacity(domain_blocks.len());
    let mut all_session_sets = Vec::new();
    let mut first_incomplete_idx: Option<usize> = None;

    for (idx, eb) in domain_blocks.into_iter().enumerate() {
        let sets = store.list_sets_for_block(&eb.id).unwrap_or_default();
        let total_rounds = (sets.len() as u8).max(default_sets);
        let logged_sets: Vec<LoggedRow> = sets
            .iter()
            .enumerate()
            .map(|(i, ws)| logged_row_from_set(catalog, ws, (i + 1) as u16))
            .collect();
        let completed = logged_sets.len() >= total_rounds as usize;
        if !completed && first_incomplete_idx.is_none() {
            first_incomplete_idx = Some(idx);
        }
        all_session_sets.extend(sets);

        let slot = if let Some(spec) = catalog.get(&eb.planned_exercise_id) {
            prescribe_for_history(
                catalog,
                spec,
                location_equipment,
                &history,
                2.0,
                session.started_at,
                false,
            )
        } else {
            PrescribedExercise {
                exercise_id: eb.planned_exercise_id.clone(),
                display_setting_lb: 0.0,
                total_load_lb: 0.0,
                reps_min: 8,
                reps_max: 12,
                target_rir: 2.0,
                cap_adaptation: eb.cap_adaptation.clone(),
                use_myo_reps: eb.execution_mode == ExecutionMode::Cluster,
                suggested_band_boost_lb: None,
                tempo_cue: eb.tempo_cue.clone(),
                working_e1rm_lb: None,
                all_time_pr_lb: None,
                reacclimation_pct: None,
                progression_cue: None,
                warmup_sets: Vec::new(),
                is_location_override: false,
                missing_equipment: Vec::new(),
                is_missing_exercise: true,
                snapped_up_to_min: false,
                load_basis: Default::default(),
            }
        };

        let current_round = ((logged_sets.len() as u8) + 1).min(total_rounds);
        blocks.push(ActiveBlock {
            block_id: eb.id,
            execution_mode: eb.execution_mode,
            role: BlockRole::Main,
            group_label: eb.group_label,
            slots: vec![slot],
            total_rounds,
            current_round,
            active_slot: 0,
            rest_between_sets_sec: eb.rest_between_sets_sec,
            slot_warmup_idx: vec![0],
            slot_unit_overrides: vec![UnitOverride::default()],
            block_time_cap_sec: eb.block_time_cap_sec,
            work_interval_sec: (eb.execution_mode == ExecutionMode::Interval).then_some(60),
            logged_sets,
            completed,
        });
    }

    let last_set_ms = all_session_sets
        .iter()
        .filter_map(|s: &WorkoutSet| s.completed_at)
        .max()
        .unwrap_or(session.started_at)
        * 1000;
    let block_idx = first_incomplete_idx.unwrap_or_else(|| blocks.len().saturating_sub(1));
    let mut active = ActiveWorkout {
        session_id: session.id.clone(),
        location_id: session.location_id.clone(),
        split_kind: session.chosen_split,
        recommended_split: session.recommended_split,
        target_duration_min: session.target_duration_min,
        last_active_screen: ActiveScreenKind::Workout,
        started_at_ms: session.started_at * 1000,
        phase: WorkoutPhase::ActiveSet,
        warmup_drills: Vec::new(),
        warmup_drill_idx: 0,
        warmup_ramp: Vec::new(),
        warmup_idx: 0,
        include_pre_set_warmups: false,
        pre_set_warmup_mode: PreSetWarmupMode::SmartPerLift,
        blocks,
        block_idx,
        stretch_ids: Vec::new(),
        stretch_idx: 0,
        stretch_side: 0,
        stretch_started_at_ms: None,
        stretch_alert_fired: false,
        input_weight_lb: 0.0,
        input_reps: 10,
        input_rir: 2.0,
        max_display_weight_lb: None,
        weight_step_lb: 5.0,
        station_started_at_ms: last_set_ms,
        input_distance_m: 0.0,
        distance_step_m: 50.0,
        input_rpe: 8.0,
        erg_metric_axis: ErgMetricAxis::Distance,
        input_calories: 0.0,
        input_watts: 0.0,
        emom_last_rollover_min: 0,
        amrap_cap_alert_fired: false,
        interval_work_alert_fired: false,
        hands_free_myo_reps: false,
        rest_started_at_ms: last_set_ms,
        rest_overrun_since_ms: None,
        rest_duration_sec: 90,
        timer_id: next_process_timer_id(),
        rest_alert_fired: true,
        short_pause_burst: 0,
        last_logged_set_id: all_session_sets.last().map(|s| s.id.clone()),
        last_logged_block_idx: Some(block_idx),
        cta_lock_until_ms: 0,
        all_session_sets,
        openset_preview: None,
        ended_at_ms: None,
        custom_workout_name: session.name.clone(),
        custom_workout_id: None,
    };
    State::sync_inputs_for_current_slot(catalog, location_equipment, &mut active);
    Some(active)
}

const GOAL_KEY: &str = "training_goal";
const LIFTING_DAYS_KEY: &str = "lifting_days_per_week";
const CONDITIONING_DAYS_KEY: &str = "conditioning_days_per_week";

fn load_training_profile(store: &LocalStore) -> TrainingProfile {
    let setting = |key: &str| store.get_setting(key).ok().flatten().unwrap_or_default();
    let days = |key: &str, max: u8| {
        setting(key).trim().parse::<u8>().ok().filter(|d| (1..=max).contains(d))
    };
    TrainingProfile {
        goal: TrainingGoal::from_setting_str(&setting(GOAL_KEY)),
        lifting_days: days(LIFTING_DAYS_KEY, 7),
        conditioning_days: days(CONDITIONING_DAYS_KEY, 7)
            .unwrap_or(TrainingProfile::DEFAULT_CONDITIONING_DAYS),
    }
}

fn normalize_target_rir(v: f32) -> f32 {
    if v <= 1.5 {
        1.0
    } else if v >= 2.5 {
        3.0
    } else {
        2.0
    }
}

fn normalize_rest_scale(v: f32) -> f32 {
    if v <= 0.87 {
        0.75
    } else if v >= 1.12 {
        1.25
    } else {
        1.0
    }
}

pub fn is_loaded_conditioning_equipment(eq: &str) -> bool {
    matches!(
        eq,
        "sled_turf" | "sandbag" | "wall_ball" | "kettlebells" | "dumbbell_pair" | "olympic_barbell"
    )
}

pub fn is_erg_equipment(eq: &str) -> bool {
    matches!(eq, "ski_erg" | "rower" | "air_bike")
}

pub fn is_conditioning_mode(mode: ExecutionMode) -> bool {
    matches!(
        mode,
        ExecutionMode::ForTime
            | ExecutionMode::Interval
            | ExecutionMode::Emom
            | ExecutionMode::Amrap
            | ExecutionMode::Circuit
    )
}

pub fn execution_mode_badge(mode: ExecutionMode) -> &'static str {
    match mode {
        ExecutionMode::ForTime => "FOR TIME",
        ExecutionMode::Interval => "INTERVAL · WORK",
        ExecutionMode::Emom => "EMOM · WORK",
        ExecutionMode::Amrap => "AMRAP · WORK",
        ExecutionMode::Circuit => "CIRCUIT · STATION",
        ExecutionMode::Superset => "SUPERSET",
        ExecutionMode::Cluster => "MYO-REP · CLUSTER",
        _ => "STRENGTH",
    }
}

fn seed_rich_history_for_scene(s: &mut State) -> String {
    let now_sec = s.now_ms / 1000;
    let mk_sess = |id: &str, loc: &str, days_ago: i64, dur_min: i64, rec: SplitKind, chosen: SplitKind| {
        let started_at = now_sec - days_ago * 86_400 - dur_min * 60;
        WorkoutSession {
            id: id.into(),
            location_id: loc.into(),
            name: None,
            started_at,
            ended_at: Some(started_at + dur_min * 60),
            target_duration_min: 45,
            recommended_split: rec,
            chosen_split: chosen,
            include_warmup: true,
            include_plyo: false,
            include_cardio: false,
            include_stretch: true,
            status: "completed".into(),
        }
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
    let mk_set = |id: &str, bid: &str, ex: &str, idx: u16, w: f32, reps: u16, rir: f32, ts: i64| WorkoutSet {
        id: id.into(),
        block_id: bid.into(),
        exercise_id: ex.into(),
        set_index: idx,
        set_kind: SetKind::Working,
        target_weight_lb: Some(w),
        target_reps_min: Some(8),
        target_reps_max: Some(12),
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
        actual_rest_sec: Some(120),
        completed_at: Some(ts),
    };

    let sessions = [
        ("rich-sess-1", HOME_LOC_ID, 1, 44, SplitKind::Lower, SplitKind::Upper),
        ("rich-sess-2", crate::seed::GYM_LOC_ID, 3, 52, SplitKind::Lower, SplitKind::Lower),
        ("rich-sess-3", HOME_LOC_ID, 5, 39, SplitKind::Pull, SplitKind::Pull),
        ("rich-sess-4", crate::seed::GYM_LOC_ID, 10, 48, SplitKind::Push, SplitKind::Push),
        ("rich-sess-5", crate::seed::GYM_LOC_ID, 16, 56, SplitKind::Lower, SplitKind::Lower),
        ("rich-sess-6", HOME_LOC_ID, 24, 41, SplitKind::Upper, SplitKind::Upper),
    ];
    for (id, loc, d, dur, rec, chosen) in sessions {
        let sess = mk_sess(id, loc, d, dur, rec, chosen);
        let _ = s.store.upsert_workout_session(&sess, sess.started_at);
    }

    // Session 1 (1d ago, Home Gym, Upper override) — includes a MID-BLOCK SWAP
    let t1 = now_sec - 86_400;
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b1-1", "rich-sess-1", 0, "db-bench-press"), t1);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s1-1", "rich-b1-1", "db-bench-press", 0, 110.0, 16, 1.0, t1 - 600), t1 - 600);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s1-2", "rich-b1-1", "db-bench-press", 1, 110.0, 15, 2.0, t1 - 450), t1 - 450);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s1-3", "rich-b1-1", "dumbbell-floor-press", 2, 110.0, 14, 1.0, t1 - 300), t1 - 300);
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b1-2", "rich-sess-1", 1, "single-arm-db-row"), t1);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s1-4", "rich-b1-2", "single-arm-db-row", 0, 55.0, 13, 1.0, t1 - 150), t1 - 150);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s1-5", "rich-b1-2", "single-arm-db-row", 1, 55.0, 12, 2.0, t1 - 60), t1 - 60);
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b1-3", "rich-sess-1", 2, "lateral-raise"), t1);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s1-6", "rich-b1-3", "lateral-raise", 0, 30.0, 15, 1.0, t1 - 20), t1 - 20);

    // Session 2 (3d ago, Commercial Gym, Lower)
    let t2 = now_sec - 3 * 86_400;
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b2-1", "rich-sess-2", 0, "romanian-deadlift"), t2);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s2-1", "rich-b2-1", "romanian-deadlift", 0, 225.0, 8, 2.0, t2 - 500), t2 - 500);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s2-2", "rich-b2-1", "romanian-deadlift", 1, 225.0, 8, 2.0, t2 - 300), t2 - 300);

    // Session 3 (5d ago, Home Gym, Pull)
    let t3 = now_sec - 5 * 86_400;
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b3-1", "rich-sess-3", 0, "single-arm-db-row"), t3);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s3-1", "rich-b3-1", "single-arm-db-row", 0, 55.0, 11, 2.0, t3 - 400), t3 - 400);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s3-2", "rich-b3-1", "single-arm-db-row", 1, 55.0, 11, 2.0, t3 - 250), t3 - 250);
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b3-2", "rich-sess-3", 1, "bicep-curl"), t3);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s3-3", "rich-b3-2", "bicep-curl", 0, 60.0, 12, 1.0, t3 - 100), t3 - 100);

    // Session 4 (10d ago, Commercial Gym, Push)
    let t4 = now_sec - 10 * 86_400;
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b4-1", "rich-sess-4", 0, "db-bench-press"), t4);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s4-1", "rich-b4-1", "db-bench-press", 0, 125.0, 10, 2.0, t4 - 400), t4 - 400);
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b4-2", "rich-sess-4", 1, "dumbbell-shoulder-press"), t4);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s4-2", "rich-b4-2", "dumbbell-shoulder-press", 0, 85.0, 9, 2.0, t4 - 200), t4 - 200);

    // Session 5 (16d ago, Commercial Gym, Lower)
    let t5 = now_sec - 16 * 86_400;
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b5-1", "rich-sess-5", 0, "romanian-deadlift"), t5);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s5-1", "rich-b5-1", "romanian-deadlift", 0, 235.0, 8, 2.0, t5 - 400), t5 - 400);
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b5-2", "rich-sess-5", 1, "single-arm-db-row"), t5);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s5-2", "rich-b5-2", "single-arm-db-row", 0, 50.0, 11, 2.0, t5 - 200), t5 - 200);

    // Session 6 (24d ago, Home Gym, Upper)
    let t6 = now_sec - 24 * 86_400;
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b6-1", "rich-sess-6", 0, "db-bench-press"), t6);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s6-1", "rich-b6-1", "db-bench-press", 0, 120.0, 9, 2.0, t6 - 400), t6 - 400);
    let _ = s.store.upsert_exercise_block(&mk_blk("rich-b6-2", "rich-sess-6", 1, "dumbbell-shoulder-press"), t6);
    let _ = s.store.upsert_workout_set(&mk_set("rich-s6-2", "rich-b6-2", "dumbbell-shoulder-press", 0, 75.0, 10, 2.0, t6 - 200), t6 - 200);

    s.recompute_plan(s.now_ms);
    "rich-sess-1".into()
}

const SCENE_HISTORY_JSON: &str = r#"{
  "openset_version": "1.0",
  "type": "history",
  "sessions": [
    {
      "name": "Upper A",
      "started_at": "2026-11-18T08:30:00Z",
      "ended_at": "2026-11-18T09:15:00Z",
      "blocks": [
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 120,
          "sets": [
            { "exercise_id": "db-bench-press", "set_kind": "warmup", "load_lb": 80, "reps": 8, "rir": 5 },
            { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 135, "reps": 10, "rir": 2 },
            { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 140, "reps": 10, "rir": 1 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "Incline DB Bench", "set_kind": "working", "load_lb": 120, "reps": 10, "rir": 2 },
            { "exercise_id": "Incline DB Bench", "set_kind": "working", "load_lb": 120, "reps": 9, "rir": 1 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "lat-pulldown", "set_kind": "working", "load_lb": 150, "reps": 10, "rpe": 8.0 },
            { "exercise_id": "lat-pulldown", "set_kind": "working", "load_lb": 150, "reps": 9, "rpe": 8.5 }
          ]
        }
      ]
    },
    {
      "name": "Lower A",
      "started_at": "2026-12-02T08:30:00Z",
      "ended_at": "2026-12-02T09:20:00Z",
      "blocks": [
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 180,
          "sets": [
            { "exercise_id": "squat", "set_kind": "working", "load_lb": 265, "reps": 6, "rir": 2 },
            { "exercise_id": "squat", "set_kind": "working", "load_lb": 275, "reps": 6, "rir": 2 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 150,
          "sets": [
            { "exercise_id": "romanian-deadlift", "set_kind": "working", "load_kg": 100, "reps": 8, "rir": 2 },
            { "exercise_id": "romanian-deadlift", "set_kind": "working", "load_kg": 100, "reps": 8, "rir": 1 }
          ]
        }
      ]
    },
    {
      "name": "Push",
      "started_at": "2026-12-16T08:30:00Z",
      "ended_at": "2026-12-16T09:10:00Z",
      "blocks": [
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 120,
          "sets": [
            { "exercise_id": "db-bench-press", "set_kind": "working", "load_lb": 140, "reps": 10, "rir": 2 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "Seated DB OHP", "set_kind": "working", "load_lb": 90, "reps": 8, "rir": 1 },
            { "exercise_id": "Seated DB OHP", "set_kind": "working", "load_lb": 90, "reps": 8, "rir": 2 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 60,
          "sets": [
            { "exercise_id": "lateral-raise", "set_kind": "working", "load_lb": 40, "reps": 14, "rir": 1 }
          ]
        }
      ]
    },
    {
      "name": "Pull + RowErg",
      "started_at": "2026-12-27T08:30:00Z",
      "ended_at": "2026-12-27T09:15:00Z",
      "blocks": [
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 90,
          "sets": [
            { "exercise_id": "lat-pulldown", "set_kind": "working", "load_lb": 155, "reps": 10, "rpe": 8.0 }
          ]
        },
        {
          "execution_mode": "SEQUENTIAL",
          "rest_sec": 60,
          "sets": [
            { "exercise_id": "DB Curl", "set_kind": "working", "load_lb": 60, "reps": 12, "rir": 2 },
            { "exercise_id": "DB Curl", "set_kind": "working", "load_lb": 60, "reps": 11, "rir": 1 }
          ]
        },
        {
          "execution_mode": "FOR_TIME",
          "rest_sec": 60,
          "sets": [
            { "exercise_id": "rowing-machine", "set_kind": "station", "distance_m": 1000, "duration_sec": 235, "watts": 215, "calories": 58, "rpe": 8.5 }
          ]
        }
      ]
    }
  ]
}"#;

fn seed_scene_sets(store: &mut LocalStore, samples: &[(&str, &str, f32, u16, f32, i64)]) {
    for (i, (id, ex, w, reps, rir, ts)) in samples.iter().enumerate() {
        let _ = store.upsert_workout_set(
            &WorkoutSet {
                id: (*id).into(),
                block_id: format!("scene-blk-{id}"),
                exercise_id: (*ex).into(),
                set_index: i as u16,
                set_kind: SetKind::Working,
                target_weight_lb: Some(*w),
                target_reps_min: Some(6),
                target_reps_max: Some(10),
                target_rir: Some(*rir),
                actual_weight_lb: Some(*w),
                actual_reps: Some(*reps),
                actual_rir: Some(*rir),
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
                completed_at: Some(*ts),
            },
            *ts,
        );
    }
}

pub fn start() {
    #[cfg(target_os = "android")]
    anyset_android_bridge::init_android_runtime(
        rune::android::java_vm(),
        rune::android::application_context(),
    );

    let app = rune::App::new(AppSpec::<State> {
        scenes: &[
            ("today", |_| {}),
            ("today-recovery-mixed", |s| {
                for (mg, readiness) in [
                    (MuscleGroup::Chest, 0.32),
                    (MuscleGroup::Lats, 0.58),
                    (MuscleGroup::Quads, 0.96),
                    (MuscleGroup::Hamstrings, 1.00),
                ] {
                    if let Some(st) = s.recovery.muscles.get_mut(&mg) {
                        st.readiness = readiness;
                    }
                }
            }),
            ("today-info", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.open_planned_exercise_info(0, 0, &mut tx);
            }),
            ("today-history", |s| {
                s.overlay = Overlay::History;
            }),
            ("catalog", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.open_new_custom_exercise(
                    Some("Pendulum Squat".into()),
                    CustomEditorReturn::Catalog,
                    &mut tx,
                );
                s.custom_ex_pattern = MovementPattern::Squat;
                s.custom_ex_primary_muscle = Some(MuscleGroup::Quads);
                s.custom_ex_secondary_muscles.insert(MuscleGroup::Glutes);
                s.custom_ex_equipment = "leg_press".into();
                s.custom_ex_load_display = LoadDisplayMode::TotalLoad;
                s.custom_ex_notes = TextEdit::new("Control 3s eccentric to full depth.");
                s.save_custom_exercise(now, &mut tx);
            }),
            ("catalog-filters", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.open_new_custom_exercise(
                    Some("Pendulum Squat".into()),
                    CustomEditorReturn::Catalog,
                    &mut tx,
                );
                s.custom_ex_pattern = MovementPattern::Squat;
                s.custom_ex_primary_muscle = Some(MuscleGroup::Quads);
                s.custom_ex_secondary_muscles.insert(MuscleGroup::Glutes);
                s.custom_ex_equipment = "leg_press".into();
                s.custom_ex_load_display = LoadDisplayMode::TotalLoad;
                s.save_custom_exercise(now, &mut tx);
                s.catalog_filters_expanded = true;
                s.catalog_muscle_filter = Some(MuscleGroup::Quads);
            }),
            ("custom-editor", |s| {
                let mut tx = Tx::default();
                s.open_new_custom_exercise(
                    Some("Pendulum Squat".into()),
                    CustomEditorReturn::Catalog,
                    &mut tx,
                );
                s.custom_ex_category = ExerciseCategory::Strength;
                s.custom_ex_pattern = MovementPattern::Squat;
                s.custom_ex_primary_muscle = Some(MuscleGroup::Quads);
                s.custom_ex_secondary_muscles.insert(MuscleGroup::Glutes);
                s.custom_ex_secondary_expanded = true;
                s.custom_ex_equipment = "leg_press".into();
                s.custom_ex_load_display = LoadDisplayMode::TotalLoad;
                s.custom_ex_notes = TextEdit::new("Full depth with controlled 3s eccentric.\nDrive knees over toes smoothly.");
            }),
            ("openset-history-step1", |s| {
                let mut tx = Tx::default();
                s.open_history_importer(&mut tx);
            }),
            ("openset-history-step2", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.open_history_importer(&mut tx);
                s.history_import_input = TextEdit::new(SCENE_HISTORY_JSON);
                s.parse_openset_history_and_advance(now, &mut tx);
            }),
            ("openset-history-step3", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                let _ = s.store.clear_workout_history();
                s.open_history_importer(&mut tx);
                s.history_import_input = TextEdit::new(SCENE_HISTORY_JSON);
                s.parse_openset_history_and_advance(now, &mut tx);
                let ohp_id = if s.catalog.get("seated-db-press").is_some() {
                    "seated-db-press"
                } else {
                    "seated-dumbbell-shoulder-press"
                };
                let curl_id = if s.catalog.get("bicep-curl").is_some() {
                    "bicep-curl"
                } else {
                    "dumbbell-bicep-curl"
                };
                s.set_history_mapping(
                    "Incline DB Bench".into(),
                    Some("incline-db-press".into()),
                    &mut tx,
                );
                s.set_history_mapping("Seated DB OHP".into(), Some(ohp_id.into()), &mut tx);
                s.set_history_mapping("DB Curl".into(), Some(curl_id.into()), &mut tx);
                s.go_history_import_step(HistoryImportStep::Preview, &mut tx);
            }),
            ("add-exercise-custom", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.open_new_custom_exercise(
                    Some("Pendulum Squat".into()),
                    CustomEditorReturn::AddExercise(AddExerciseTarget::TodayPlan),
                    &mut tx,
                );
                s.custom_ex_pattern = MovementPattern::Squat;
                s.custom_ex_primary_muscle = Some(MuscleGroup::Quads);
                s.custom_ex_secondary_muscles.insert(MuscleGroup::Glutes);
                s.custom_ex_equipment = "leg_press".into();
                s.custom_ex_load_display = LoadDisplayMode::TotalLoad;
                s.save_custom_exercise(now, &mut tx);
            }),
            ("readiness-18", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.toggle_muscle_specialization(MuscleGroup::Chest, now, &mut tx);
                s.toggle_muscle_specialization(MuscleGroup::SideDelts, now, &mut tx);
                s.overlay = Overlay::MuscleReadiness {
                    tab: MuscleSheetTab::Readiness,
                };
            }),
            ("targets-editor", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.toggle_muscle_specialization(MuscleGroup::Chest, now, &mut tx);
                s.toggle_muscle_specialization(MuscleGroup::SideDelts, now, &mut tx);
                s.toggle_muscle_target_expanded(MuscleGroup::Chest, &mut tx);
                s.adjust_muscle_weekly_target(MuscleGroup::Chest, 2.0, now, &mut tx);
                s.adjust_muscle_recovery_hours(MuscleGroup::Chest, 12.0, now, &mut tx);
                s.overlay = Overlay::MuscleReadiness {
                    tab: MuscleSheetTab::Targets,
                };
            }),
            ("history-rich", |s| {
                let _ = seed_rich_history_for_scene(s);
                s.history_tab = HistoryTab::Sessions;
                s.overlay = Overlay::History;
            }),
            ("history-detail", |s| {
                let sid = seed_rich_history_for_scene(s);
                s.overlay = Overlay::SessionDetail { session_id: sid };
            }),
            ("history-prs", |s| {
                let _ = seed_rich_history_for_scene(s);
                s.history_tab = HistoryTab::ExercisePrs;
                s.overlay = Overlay::History;
            }),
            ("history-info", |s| {
                let _ = seed_rich_history_for_scene(s);
                s.overlay = Overlay::Info {
                    exercise_id: "db-bench-press".into(),
                    block_idx: None,
                    slot_idx: None,
                    return_to: InfoReturn::History,
                };
            }),
            ("today-cap-note", |s| {
                s.split_override = Some(SplitKind::ArmsDelts);
                s.target_duration_min = 90;
                s.include_stretch = false;
                s.recompute_plan(s.now_ms);
                if s.plan.volume_cap_note.is_none() {
                    for st in s.recovery.muscles.values_mut() {
                        if matches!(
                            st.muscle,
                            MuscleGroup::Biceps
                                | MuscleGroup::Triceps
                                | MuscleGroup::Forearms
                                | MuscleGroup::FrontDelts
                                | MuscleGroup::SideDelts
                                | MuscleGroup::RearDelts
                        ) {
                            st.weekly_effective_sets = st.weekly_target_sets;
                        }
                    }
                    s.plan = plan_workout(
                        &s.catalog,
                        &PlanRequest {
                            location_equipment: &s.location_equipment,
                            history: &s.history,
                            recovery: &s.recovery,
                            target_duration_min: 90,
                            split_override: Some(SplitKind::ArmsDelts),
                            include_warmup: s.include_warmup,
                            include_pre_set_warmups: s.include_pre_set_warmups,
                            pre_set_warmup_mode: s.pre_set_warmup_mode,
                            include_plyo: s.include_plyo,
                            include_cardio: s.include_cardio,
                            include_stretch: false,
                            allow_supersets: s.allow_supersets,
                            default_target_rir: s.default_target_rir,
                            rest_duration_scale: s.rest_duration_scale,
                            exercise_preferences: &s.exercise_preferences,
                            include_advanced_lifts: s.include_advanced_lifts,
                            show_high_rep_tempo_cues: s.show_high_rep_tempo_cues,
                            bypass_reacclimation: false,
                            now_epoch_sec: s.now_ms / 1000,
                            training_profile: TrainingProfile::default(),
                        },
                    );
                }
            }),
            ("equipment", |s| s.screen = Screen::EquipmentManager),
            ("equipment-filtered", |s| {
                s.screen = Screen::EquipmentManager;
                s.eq_search = TextEdit::new("dumb");
                s.eq_category = EquipmentFilterCategory::FreeWeights;
            }),
            ("add-equipment-filtered", |s| {
                s.screen = Screen::EquipmentManager;
                s.overlay = Overlay::AddEquipment;
                s.add_eq_category = EquipmentFilterCategory::CardioAndConditioning;
            }),
            ("location-picker", |s| {
                s.screen = Screen::EquipmentManager;
                s.overlay = Overlay::LocationPicker;
            }),
            ("location-picker-rename", |s| {
                s.screen = Screen::EquipmentManager;
                s.overlay = Overlay::LocationPicker;
                let mut tx = Tx::default();
                s.start_rename_location(crate::seed::GYM_LOC_ID, &mut tx);
                s.rename_location_input = TextEdit::new("Lifetime Fitness");
            }),
            ("equipment-editor-discrete", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.screen = Screen::EquipmentManager;
                if let Some(eq) = s
                    .location_equipment
                    .iter_mut()
                    .find(|e| e.equipment_id == "dumbbell_pair")
                {
                    eq.constraint = EquipmentConstraint::FreeWeight {
                        per_hand: true,
                        min_lb: 15.0,
                        max_lb: 53.0,
                        increment_lb: 5.0,
                        discrete_lb: Some(vec![15.0, 25.0, 35.0, 53.0]),
                    };
                    eq.updated_at = now / 1000;
                    let _ = s.store.upsert_location_equipment(eq);
                }
                s.recompute_plan(now);
                s.open_equipment_editor("dumbbell_pair", &mut tx);
            }),
            ("equipment-editor-barbell", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.select_location(crate::seed::GYM_LOC_ID, now, &mut tx);
                s.screen = Screen::EquipmentManager;
                s.open_equipment_editor("olympic_barbell", &mut tx);
                s.eq_show_plate_inventory = true;
            }),
            ("equipment-editor-stack", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.select_location(crate::seed::GYM_LOC_ID, now, &mut tx);
                s.screen = Screen::EquipmentManager;
                s.open_equipment_editor("cable_stack", &mut tx);
            }),
            ("equipment-editor-bands", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.screen = Screen::EquipmentManager;
                let first_band_id = s
                    .location_equipment
                    .iter()
                    .find(|e| e.equipment_id == "resistance_bands")
                    .and_then(|e| match &e.constraint {
                        EquipmentConstraint::ResistanceBands { bands, .. } => {
                            bands.first().map(|b| b.id.clone())
                        }
                        _ => None,
                    });
                if let Some(bid) = first_band_id.as_deref() {
                    s.set_band_color_tag("resistance_bands", bid, Some("Red"), now, &mut tx);
                    s.open_equipment_editor("resistance_bands", &mut tx);
                    s.eq_expanded_band_id = Some(bid.to_string());
                } else {
                    s.open_equipment_editor("resistance_bands", &mut tx);
                }
            }),
            ("equipment-editor-bands-uses", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.screen = Screen::EquipmentManager;
                let first_band_id = s
                    .location_equipment
                    .iter()
                    .find(|e| e.equipment_id == "resistance_bands")
                    .and_then(|e| match &e.constraint {
                        EquipmentConstraint::ResistanceBands { bands, .. } => {
                            bands.first().map(|b| b.id.clone())
                        }
                        _ => None,
                    });
                if let Some(bid) = first_band_id.as_deref() {
                    s.set_band_color_tag("resistance_bands", bid, Some("Red"), now, &mut tx);
                }
                s.open_equipment_editor("resistance_bands", &mut tx);
            }),
            ("equipment-editor-station", |s| {
                let mut tx = Tx::default();
                s.screen = Screen::EquipmentManager;
                s.open_equipment_editor("pullup_bar", &mut tx);
            }),
            ("workout", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
            }),
            ("settings-units-kg-mi", |s| {
                let mut tx = Tx::default();
                s.set_weight_unit(WeightUnit::Kg, &mut tx);
                s.set_distance_unit(DistanceUnit::Imperial, &mut tx);
                s.overlay = Overlay::Settings;
            }),
            ("today-kg", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_weight_unit(WeightUnit::Kg, &mut tx);
                s.set_distance_unit(DistanceUnit::Imperial, &mut tx);
                s.set_split(SplitKind::Push, now, &mut tx);
            }),
            ("equipment-kg", |s| {
                let mut tx = Tx::default();
                s.set_weight_unit(WeightUnit::Kg, &mut tx);
                s.set_distance_unit(DistanceUnit::Imperial, &mut tx);
                s.screen = Screen::EquipmentManager;
            }),
            ("workout-kg", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_weight_unit(WeightUnit::Kg, &mut tx);
                s.set_distance_unit(DistanceUnit::Imperial, &mut tx);
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
            }),
            ("conditioning-mi", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_weight_unit(WeightUnit::Kg, &mut tx);
                s.set_distance_unit(DistanceUnit::Imperial, &mut tx);
                // Seed a 1000m running / conditioning station with live projected /mi pace
                let sample = r#"{
  "openset_version": "1.0",
  "type": "workout",
  "id": "cond-mi-scene",
  "name": "1 km Run Test",
  "blocks": [
    {
      "id": "blk-run",
      "execution_mode": "FOR_TIME",
      "group_label": "COND",
      "rest_sec": 90,
      "sets": [
        {
          "id": "st-1",
          "exercise_id": "treadmill-running",
          "set_kind": "station",
          "dimensions": ["distance", "duration", "rpe"],
          "distance_m": 1000.0,
          "duration_sec": 240.0,
          "rpe": 8.0
        },
        {
          "id": "st-2",
          "exercise_id": "treadmill-running",
          "set_kind": "station",
          "dimensions": ["distance", "duration", "rpe"],
          "distance_m": 1000.0,
          "duration_sec": 240.0,
          "rpe": 8.0
        }
      ]
    }
  ]
}"#;
                s.openset_import_input = TextEdit::new(sample);
                s.import_and_start_openset(now, &mut tx);
                if let Some(a) = &mut s.active {
                    a.input_distance_m = 1000.0;
                    a.distance_step_m = 100.0;
                    a.station_started_at_ms = now - 240_000;
                }
            }),
            ("workout-unit-override-kg", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                // Keep global default LB, override only this active exercise to KG
                s.set_weight_unit(WeightUnit::Lb, &mut tx);
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                s.set_slot_weight_unit(0, 0, WeightUnit::Kg, now, &mut tx);
            }),
            ("info-unit-override-kg", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_weight_unit(WeightUnit::Lb, &mut tx);
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                s.set_slot_weight_unit(0, 0, WeightUnit::Kg, now, &mut tx);
                s.open_active_exercise_info(&mut tx);
            }),
            ("conditioning-unit-override-mi", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                // Keep global Metric (KM/M), override only this conditioning station to MI/FT
                s.set_distance_unit(DistanceUnit::Metric, &mut tx);
                let sample = r#"{
  "openset_version": "1.0",
  "type": "workout",
  "id": "cond-override-mi-scene",
  "name": "1 km Run Test",
  "blocks": [
    {
      "id": "blk-run",
      "execution_mode": "FOR_TIME",
      "group_label": "COND",
      "rest_sec": 90,
      "sets": [
        {
          "id": "st-1",
          "exercise_id": "treadmill-running",
          "set_kind": "station",
          "dimensions": ["distance", "duration", "rpe"],
          "distance_m": 1000.0,
          "duration_sec": 240.0,
          "rpe": 8.0
        },
        {
          "id": "st-2",
          "exercise_id": "treadmill-running",
          "set_kind": "station",
          "dimensions": ["distance", "duration", "rpe"],
          "distance_m": 1000.0,
          "duration_sec": 240.0,
          "rpe": 8.0
        }
      ]
    }
  ]
}"#;
                s.openset_import_input = TextEdit::new(sample);
                s.import_and_start_openset(now, &mut tx);
                if let Some(a) = &mut s.active {
                    a.input_distance_m = 1000.0;
                    a.distance_step_m = 100.0;
                    a.station_started_at_ms = now - 240_000;
                }
                s.set_slot_distance_unit(0, 0, DistanceUnit::Imperial, now, &mut tx);
            }),
            ("workout-emom", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.openset_import_input = TextEdit::new(
                    r#"{"openset_version":"1.0","type":"workout","id":"scene-emom","name":"10-Min EMOM","blocks":[{"id":"b1","execution_mode":"EMOM","rest_sec":0,"time_cap_sec":600,"sets":[{"id":"s1","exercise_id":"burpees","set_kind":"station","dimensions":["duration","rpe"],"duration_sec":42.0,"rpe":8.0}]}]}"#,
                );
                s.import_and_start_openset(now - 138_000, &mut tx);
                if let Some(a) = &mut s.active {
                    a.cta_lock_until_ms = 0;
                    a.station_started_at_ms = now - 138_000;
                    a.emom_last_rollover_min = 2;
                    a.input_rpe = 8.0;
                    if let Some(blk) = a.blocks.get_mut(0) {
                        blk.current_round = 3;
                        blk.logged_sets.push(LoggedRow {
                            set_id: "emom-1".into(),
                            set_number: 1,
                            exercise_id: "burpees".into(),
                            exercise_name: "Burpees".into(),
                            display_weight_lb: 0.0,
                            total_weight_lb: 0.0,
                            reps: 0,
                            rir: 0.0,
                            is_myo_mini: false,
                            distance_m: None,
                            duration_sec: Some(41.0),
                            watts: None,
                            calories: None,
                            rpe: Some(7.5),
                        });
                        blk.logged_sets.push(LoggedRow {
                            set_id: "emom-2".into(),
                            set_number: 2,
                            exercise_id: "burpees".into(),
                            exercise_name: "Burpees".into(),
                            display_weight_lb: 0.0,
                            total_weight_lb: 0.0,
                            reps: 0,
                            rir: 0.0,
                            is_myo_mini: false,
                            distance_m: None,
                            duration_sec: Some(103.0),
                            watts: None,
                            calories: None,
                            rpe: Some(8.0),
                        });
                    }
                }
            }),
            ("workout-amrap", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.openset_import_input = TextEdit::new(
                    r#"{"openset_version":"1.0","type":"workout","id":"scene-amrap","name":"10-Min AMRAP","blocks":[{"id":"b1","execution_mode":"AMRAP","rest_sec":0,"time_cap_sec":600,"sets":[{"id":"s1","exercise_id":"burpees","set_kind":"station","dimensions":["duration","rpe"],"duration_sec":40.0,"rpe":8.5}]}]}"#,
                );
                s.import_and_start_openset(now - 162_000, &mut tx);
                if let Some(a) = &mut s.active {
                    a.cta_lock_until_ms = 0;
                    a.station_started_at_ms = now - 162_000;
                    a.input_rpe = 8.5;
                    if let Some(blk) = a.blocks.get_mut(0) {
                        for (n, sec) in [(1u16, 38.0f32), (2, 79.0), (3, 121.0), (4, 159.0)] {
                            blk.logged_sets.push(LoggedRow {
                                set_id: format!("amrap-{n}"),
                                set_number: n,
                                exercise_id: "burpees".into(),
                                exercise_name: "Burpees".into(),
                                display_weight_lb: 0.0,
                                total_weight_lb: 0.0,
                                reps: 0,
                                rir: 0.0,
                                is_myo_mini: false,
                                distance_m: None,
                                duration_sec: Some(sec),
                                watts: None,
                                calories: None,
                                rpe: Some(8.5),
                            });
                        }
                        blk.current_round = 5;
                    }
                }
            }),
            ("workout-sled", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.load_sample_conditioning_openset(&mut tx);
                s.import_and_start_openset(now - 48_000, &mut tx);
                if let Some(a) = &mut s.active {
                    a.cta_lock_until_ms = 0;
                    a.station_started_at_ms = now - 48_000;
                    a.input_weight_lb = 335.0;
                    a.input_distance_m = 50.0;
                    a.input_rpe = 8.5;
                    if let Some(blk) = a.blocks.get_mut(0) {
                        blk.logged_sets.push(LoggedRow {
                            set_id: "sled-1".into(),
                            set_number: 1,
                            exercise_id: "sled-push".into(),
                            exercise_name: "Sled Push (50m)".into(),
                            display_weight_lb: 335.0,
                            total_weight_lb: 335.0,
                            reps: 0,
                            rir: 0.0,
                            is_myo_mini: false,
                            distance_m: Some(50.0),
                            duration_sec: Some(88.0),
                            watts: None,
                            calories: None,
                            rpe: Some(8.5),
                        });
                        blk.current_round = 2;
                    }
                }
            }),
            ("workout-erg", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.openset_import_input = TextEdit::new(
                    r#"{"openset_version":"1.0","type":"workout","id":"scene-erg","name":"Rowing Machine Intervals","blocks":[{"id":"b1","execution_mode":"INTERVAL","rest_sec":60,"sets":[{"id":"s1","exercise_id":"rowing-machine","set_kind":"interval","dimensions":["distance","duration","watts","calories","rpe"],"distance_m":1000.0,"duration_sec":60.0,"watts":220.0,"calories":62.0,"rpe":8.5},{"id":"s2","exercise_id":"rowing-machine","set_kind":"interval","dimensions":["distance","duration"],"distance_m":1000.0,"duration_sec":60.0},{"id":"s3","exercise_id":"rowing-machine","set_kind":"interval","dimensions":["distance","duration"],"distance_m":1000.0,"duration_sec":60.0},{"id":"s4","exercise_id":"rowing-machine","set_kind":"interval","dimensions":["distance","duration"],"distance_m":1000.0,"duration_sec":60.0}]}]}"#,
                );
                s.import_and_start_openset(now - 22_000, &mut tx);
                if let Some(a) = &mut s.active {
                    a.cta_lock_until_ms = 0;
                    a.station_started_at_ms = now - 22_000;
                    a.erg_metric_axis = ErgMetricAxis::Watts;
                    a.input_distance_m = 1000.0;
                    a.input_watts = 220.0;
                    a.input_calories = 62.0;
                    a.input_rpe = 8.5;
                    if let Some(blk) = a.blocks.get_mut(0) {
                        blk.logged_sets.push(LoggedRow {
                            set_id: "erg-1".into(),
                            set_number: 1,
                            exercise_id: "rowing-machine".into(),
                            exercise_name: "Rowing Machine".into(),
                            display_weight_lb: 0.0,
                            total_weight_lb: 0.0,
                            reps: 0,
                            rir: 0.0,
                            is_myo_mini: false,
                            distance_m: Some(1000.0),
                            duration_sec: Some(59.0),
                            watts: Some(215.0),
                            calories: Some(58.0),
                            rpe: Some(8.0),
                        });
                        blk.current_round = 2;
                    }
                }
            }),
            ("warmup-mobility", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Lower, now, &mut tx);
                s.include_warmup = true;
                s.include_stretch = true;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
            }),
            ("today-pre-set-smart", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.allow_supersets = false;
                s.set_split(SplitKind::Upper, now, &mut tx);
                s.include_warmup = true;
                s.include_pre_set_warmups = true;
                s.pre_set_warmup_mode = PreSetWarmupMode::SmartPerLift;
                s.recompute_plan(now);
            }),
            ("today-pre-set-pattern", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.allow_supersets = false;
                s.set_split(SplitKind::Upper, now, &mut tx);
                s.include_warmup = true;
                s.include_pre_set_warmups = true;
                s.pre_set_warmup_mode = PreSetWarmupMode::PerMovementPattern;
                s.recompute_plan(now);
            }),
            ("workout-pre-set-warmup", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.allow_supersets = false;
                s.set_split(SplitKind::Upper, now, &mut tx);
                s.include_warmup = false;
                s.include_pre_set_warmups = true;
                s.pre_set_warmup_mode = PreSetWarmupMode::SmartPerLift;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
            }),
            ("settings-pre-set-warmups", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.toggle_default_pre_set_warmups(now, &mut tx);
                s.overlay = Overlay::Settings;
            }),
            ("stretch-unilateral", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Lower, now, &mut tx);
                s.include_warmup = false;
                s.include_stretch = true;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                if let Some(active) = &mut s.active {
                    let uni_id = s
                        .catalog
                        .all()
                        .find(|e| {
                            e.category == anyset_domain::ExerciseCategory::Stretching
                                && e.is_unilateral
                                && anyset_engine::exercise_available(e, &s.location_equipment)
                        })
                        .map(|e| e.id.clone());
                    if let Some(id) = uni_id {
                        active.stretch_ids.insert(0, id);
                    }
                    active.stretch_idx = 0;
                    active.stretch_side = 0;
                    active.stretch_started_at_ms = Some(now - 6_000);
                    active.stretch_alert_fired = false;
                }
                s.screen = Screen::Stretch;
                s.sync_keep_screen_on();
            }),
            ("workout-tempo", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.show_high_rep_tempo_cues = true;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                if let Some(active) = &mut s.active {
                    let ex_id = active.blocks[0].slots[0].exercise_id.clone();
                    if let Some(spec) = s.catalog.get(&ex_id) {
                        let high_rep = prescribe_exercise(
                            &s.catalog,
                            spec,
                            &s.location_equipment,
                            202.0,
                            2.0,
                        );
                        active.input_weight_lb = high_rep.display_setting_lb;
                        active.input_reps = ((high_rep.reps_min + high_rep.reps_max) / 2).max(1);
                        active.blocks[0].slots[0] = high_rep;
                    }
                }
            }),
            ("workout-tempo-iso", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.show_high_rep_tempo_cues = true;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                if let Some(active) = &mut s.active {
                    if let Some(spec) = s.catalog.get("lateral-raise") {
                        let mut high_rep = prescribe_exercise(
                            &s.catalog,
                            spec,
                            &s.location_equipment,
                            180.0,
                            2.0,
                        );
                        if high_rep.reps_min < 15 {
                            high_rep.reps_min = 16;
                            high_rep.reps_max = 18;
                            high_rep.tempo_cue = automatic_tempo_for_exercise(spec, high_rep.reps_min);
                        }
                        active.input_weight_lb = high_rep.display_setting_lb;
                        active.input_reps = ((high_rep.reps_min + high_rep.reps_max) / 2).max(1);
                        active.blocks[0].slots[0] = high_rep;
                    }
                }
            }),
            ("workout-rest", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                s.log_current_set(now + 1_000, &mut tx);
                if let Some(active) = &mut s.active {
                    active.started_at_ms = now - 165_000;
                    active.rest_started_at_ms = now - 18_000;
                }
            }),
            ("workout-edit-set", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                s.log_current_set(now + 1_000, &mut tx);
                s.skip_rest(now + 2_000, &mut tx);
                let first_set_id = s
                    .active
                    .as_ref()
                    .and_then(|a| a.blocks.first())
                    .and_then(|b| b.logged_sets.first())
                    .map(|r| r.set_id.clone());
                if let Some(sid) = first_set_id {
                    s.open_edit_logged_set(0, sid, &mut tx);
                }
            }),
            ("workout-myorep", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now, &mut tx);
                if let Some(active) = &mut s.active {
                    active.started_at_ms = now - 240_000;
                    if let Some(blk) = active.blocks.first_mut() {
                        blk.execution_mode = ExecutionMode::Cluster;
                        blk.total_rounds = 3;
                    }
                    active.input_reps = 17;
                }
                // Log opening set (17 reps) -> enters Short Pause Burst 1
                s.log_current_set(now + 1_000, &mut tx);
                // Select 5 mini-reps and log Burst 1 -> enters Short Pause Burst 2
                s.set_short_pause_burst_reps(5, &mut tx);
                s.go_now_from_short_pause(now + 2_000, &mut tx);
                if let Some(active) = &mut s.active {
                    active.cta_lock_until_ms = 0;
                    active.rest_started_at_ms = now - 3_000;
                }
            }),
            ("workout-overrun", |s| {
                let mut tx = Tx::default();
                let now = s.now_ms;
                s.rest_auto_advance = true;
                s.set_split(SplitKind::Push, now, &mut tx);
                s.include_warmup = false;
                s.recompute_plan(now);
                s.start_workout(now - 195_000, &mut tx);
                if let Some(active) = s.active.as_mut() {
                    active.cta_lock_until_ms = 0;
                }
                s.log_current_set(now - 150_000, &mut tx);
                if let Some(active) = s.active.as_mut() {
                    active.rest_started_at_ms =
                        now - (active.rest_duration_sec as i64) * 1000 - 12_000;
                }
                s.poll_timers(now, &mut tx);
            }),
            ("today-reacclimation", |s| {
                let now_sec = s.now_ms / 1000;
                let _ = s.store.clear_workout_history();
                let samples = [
                    ("ra-sq1", "squat", 275.0, 6, 2.0, now_sec - 18 * 86_400),
                    ("ra-bp1", "db-bench-press", 130.0, 10, 2.0, now_sec - 18 * 86_400),
                ];
                seed_scene_sets(&mut s.store, &samples);
                s.active_location_id = crate::seed::GYM_LOC_ID.into();
                s.split_override = Some(SplitKind::Lower);
                s.recompute_plan(s.now_ms);
                let mut tx = Tx::default();
                if !s.plan.blocks.is_empty() {
                    s.apply_swap(0, 0, "squat", s.now_ms, &mut tx);
                }
            }),
            ("info-reacclimation", |s| {
                let now_sec = s.now_ms / 1000;
                let _ = s.store.clear_workout_history();
                let samples = [
                    ("inf-old", "db-bench-press", 130.0, 10, 2.0, now_sec - 60 * 86_400),
                    ("inf-mid", "db-bench-press", 110.0, 10, 2.0, now_sec - 21 * 86_400),
                ];
                seed_scene_sets(&mut s.store, &samples);
                s.active_location_id = crate::seed::GYM_LOC_ID.into();
                s.split_override = Some(SplitKind::Push);
                s.recompute_plan(s.now_ms);
                let mut tx = Tx::default();
                s.open_exercise_info("db-bench-press", None, None, InfoReturn::None, &mut tx);
            }),
        ],
        fonts: BUNDLED_FONTS,
        families: ("DM Sans", "Space Mono"),
        setup: Some(|s, waker| {
            s.assets.attach_waker(waker.clone());
            let platform_waker = waker.clone();
            s.platform.register_waker(Box::new(move || platform_waker()));
            s.waker = Some(waker);
        }),
        poll: Some(|s, _t, tx| s.poll_runtime(system_now_ms(), tx)),
        ..AppSpec::new("Anyset", (412.0, 915.0), State::new_live, view::view)
    });
    #[cfg(target_arch = "wasm32")]
    let app = app.on_service_worker_update(|s, _tx| {
        // Apply PWA updates automatically when idle; never reload on top of an active workout.
        if s.active.is_none() {
            let _ = rune::web::service_worker::apply_update();
        }
    });
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use rune::{Env, Runtime};

    fn tap(rt: &mut Runtime<State>, key: &str, t_sec: f64) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("expected key `{key}` in view"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(t_sec);
    }

    fn tap_scrolled(rt: &mut Runtime<State>, key: &str, t_sec: f64) {
        for step in 0..8 {
            if let Some((_, y)) = rt.find(key) {
                if y >= 80.0 && y <= 760.0 {
                    break;
                }
                let dy = if y > 760.0 { -220.0 } else { 220.0 };
                rt.wheel(200.0, 420.0, dy);
                rt.frame(t_sec - 0.01 + step as f64 * 0.001);
            } else {
                break;
            }
        }
        tap(rt, key, t_sec);
    }

    #[test]
    fn full_field_instrument_workout_swap_cap_and_early_complete_flow() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Today opens with a recommended split (not Push, since chest was trained recently)
        assert_eq!(rt.state.screen, Screen::Today);
        let rec = rt.state.plan.recommended_split;
        assert_ne!(rec, SplitKind::Push);

        // 1-tap override to Push (Recommend, Never Force!)
        tap_scrolled(&mut rt, "split_push", 0.1);
        assert_eq!(rt.state.plan.chosen_split, SplitKind::Push);

        // Start workout -> enters Warm-up ramp for opening chest press
        tap(&mut rt, "start_workout_btn", 0.2);
        assert_eq!(rt.state.screen, Screen::Warmup);

        // Skip warm-up straight into Active Set
        tap(&mut rt, "skip_warmup_btn", 0.3);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);

        // Opening lift is capped at Home Gym 55 lb each; tapping MAX opens Info sheet
        let first_ex = rt.state.active.as_ref().unwrap().blocks[0].slots[0]
            .exercise_id
            .clone();
        if rt.state.active.as_ref().unwrap().input_weight_lb >= 54.9 {
            tap(&mut rt, "weight_inc", 0.4);
            assert!(matches!(rt.state.overlay, Overlay::Info { .. }));
            tap(&mut rt, "overlay_close_btn", 0.5);
            assert_eq!(rt.state.overlay, Overlay::None);
        }

        // Advance wall clock past 600ms lock and log Set 1 -> transitions to Signal Teal Long Rest
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 2_000) as u64));
        rt.frame(0.6);
        tap(&mut rt, "log_set_btn", 0.7);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        assert_eq!(rt.state.active.as_ref().unwrap().all_session_sets.len(), 1);
        assert_eq!(
            rt.state.active.as_ref().unwrap().all_session_sets[0].exercise_id,
            first_ex
        );

        // Adjust RIR during Long Rest and skip rest -> Set 2
        tap(&mut rt, "rir_set_1", 0.8);
        assert_eq!(
            rt.state.active.as_ref().unwrap().all_session_sets[0].actual_rir,
            Some(1.0)
        );
        tap(&mut rt, "skip_rest_btn", 0.9);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].current_round, 2);

        // Mid-block Swap on Set 2 -> Set 2 logs under swapped exercise while Set 1 stays on original!
        tap(&mut rt, "swap_btn", 1.0);
        assert!(matches!(rt.state.overlay, Overlay::Swap { .. }));
        if rt.find("swap_pick_0").is_some() {
            tap(&mut rt, "swap_pick_0", 1.1);
            let swapped_ex = rt.state.active.as_ref().unwrap().blocks[0].slots[0]
                .exercise_id
                .clone();
            assert_ne!(swapped_ex, first_ex);

            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 5_000) as u64));
            rt.frame(1.2);
            tap(&mut rt, "log_set_btn", 1.3);
            let sets = &rt.state.active.as_ref().unwrap().all_session_sets;
            assert_eq!(sets.len(), 2);
            assert_eq!(sets[0].exercise_id, first_ex);
            assert_eq!(sets[1].exercise_id, swapped_ex);
        }

        // Open mid-screen Lookahead dock and tap "Complete early"
        tap(&mut rt, "up_next_dock", 1.4);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);
        tap(&mut rt, "complete_early_btn", 1.5);
        assert!(rt.state.active.as_ref().unwrap().blocks[0].completed);

        // Finish session -> End requires confirmation; cancelling keeps workout active
        tap(&mut rt, "end_session_btn", 1.6);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        assert_eq!(rt.state.screen, Screen::Workout);
        tap(&mut rt, "cancel_end_workout_btn", 1.65);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Workout);

        // Confirming End finishes session -> Summary has OpenSet export + SQLite outbox entries
        tap(&mut rt, "end_session_btn", 1.7);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        tap(&mut rt, "confirm_end_workout_btn", 1.75);
        assert_eq!(rt.state.screen, Screen::Summary);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert!(rt.state.active.as_ref().unwrap().openset_preview.is_some());
        assert!(!rt.state.store.pending_outbox(100).unwrap().is_empty());

        // Done returns cleanly to Today
        tap(&mut rt, "summary_done_btn", 1.8);
        assert_eq!(rt.state.screen, Screen::Today);
    }

    #[test]
    fn equipment_manager_updates_dumbbell_cap_and_weighted_bands_in_sqlite() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        tap(&mut rt, "equipment_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);

        // Open Dumbbells typed editor and lower cap from 55 -> 50 lb each
        tap(&mut rt, "eq_edit_dumbbell_pair", 0.15);
        assert_eq!(
            rt.state.overlay,
            Overlay::EquipmentEditor {
                equipment_id: "dumbbell_pair".into()
            }
        );
        tap(&mut rt, "fw_max_dec", 0.2);
        let db_eq = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .unwrap();
        assert_eq!(db_eq.constraint.max_setting_lb(), Some(50.0));
        tap(&mut rt, "eq_editor_done_btn", 0.25);
        assert_eq!(rt.state.overlay, Overlay::None);

        // Open Weighted Bands typed editor and add a new 25 lb weighted resistance band
        tap(&mut rt, "eq_edit_resistance_bands", 0.28);
        rt.wheel(200.0, 500.0, -300.0);
        rt.frame(0.3);
        tap(&mut rt, "band_add_btn", 0.35);
        let band_eq = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "resistance_bands")
            .unwrap();
        if let EquipmentConstraint::ResistanceBands { bands, .. } = band_eq.constraint {
            assert_eq!(bands.len(), 4);
            assert!(bands.iter().any(|b| (b.effective_lb - 25.0).abs() < 0.1));
        } else {
            panic!("expected ResistanceBands constraint");
        }

        // Done closes editor; Back returns to Today
        tap(&mut rt, "eq_editor_done_btn", 0.38);
        tap(&mut rt, "eq_back_btn", 0.4);
        assert_eq!(rt.state.screen, Screen::Today);
    }

    #[test]
    fn custom_locations_add_remove_gear_independent_band_toggles_and_no_overflow() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        tap(&mut rt, "equipment_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);

        // Verify Dumbbell toggle button stays strictly inside the 412 dp viewport (no overflow!)
        let (dx, _dy) = rt.find("eq_toggle_dumbbell_pair").expect("dumbbell toggle present");
        assert!(dx < 395.0, "dumbbell toggle overflowed right edge: x={dx}");

        // Open Weighted Bands typed editor; Stacking and Cap Boost are independent toggles
        tap(&mut rt, "eq_edit_resistance_bands", 0.12);
        rt.wheel(200.0, 450.0, -500.0);
        rt.frame(0.15);
        tap(&mut rt, "band_stack_toggle", 0.2);
        let band_after_stack = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "resistance_bands")
            .unwrap();
        if let EquipmentConstraint::ResistanceBands { allow_stacking, uses, .. } = band_after_stack.constraint {
            assert!(!allow_stacking);
            assert!(uses.cap_boost, "toggling stacking must not toggle cap_boost");
        } else {
            panic!("expected bands");
        }

        rt.wheel(200.0, 450.0, -400.0);
        rt.frame(0.25);
        tap(&mut rt, "band_use_cap_boost", 0.3);
        let band_after_boost = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "resistance_bands")
            .unwrap();
        if let EquipmentConstraint::ResistanceBands { allow_stacking, uses, .. } = band_after_boost.constraint {
            assert!(!allow_stacking);
            assert!(!uses.cap_boost);
        }
        tap(&mut rt, "eq_editor_done_btn", 0.35);

        // Create a 3rd custom location ("Hotel Gym") with Empty preset
        tap(&mut rt, "eq_new_loc_btn", 0.4);
        assert_eq!(rt.state.overlay, Overlay::NewLocation);
        rt.state.new_location_name = TextEdit::new("Hotel Gym");
        rt.frame(0.45);
        tap(&mut rt, "preset_Empty", 0.5);
        tap(&mut rt, "create_location_confirm_btn", 0.6);

        assert_eq!(rt.state.locations.len(), 3);
        assert_eq!(rt.state.active_location().unwrap().name, "Hotel Gym");
        assert_eq!(rt.state.location_equipment.len(), 0);

        // Add Kettlebells via "+ Add Equipment" modal, then remove them from EquipmentEditor
        tap(&mut rt, "eq_empty_add_btn", 0.7);
        assert_eq!(rt.state.overlay, Overlay::AddEquipment);
        tap(&mut rt, "add_eq_btn_kettlebells", 0.8);
        tap(&mut rt, "overlay_close_btn", 0.9);
        assert_eq!(rt.state.location_equipment.len(), 1);
        assert_eq!(rt.state.location_equipment[0].equipment_id, "kettlebells");

        tap(&mut rt, "eq_edit_kettlebells", 0.95);
        rt.wheel(200.0, 450.0, -500.0);
        rt.frame(0.98);
        tap(&mut rt, "eq_editor_remove_btn", 1.0);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.location_equipment.len(), 0);

        // Android Back (Key::Escape) dismisses an open modal first, then navigates Equipment -> Today
        tap(&mut rt, "eq_manage_locs_btn", 1.1);
        assert_eq!(rt.state.overlay, Overlay::LocationPicker);
        rt.key(rune::Key::Escape.into());
        rt.frame(1.2);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);

        rt.key(rune::Key::Escape.into());
        rt.frame(1.3);
        assert_eq!(rt.state.screen, Screen::Today);
    }

    #[test]
    fn time_budget_buttons_scale_lower_body_workout_duration_across_20_to_75_min() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        if cfg!(has_bundled_catalog) {
            assert_eq!(rt.state.catalog.len(), 708);
        } else {
            assert!(rt.state.catalog.len() >= 24);
        }

        // Select Lower Body at Home Gym (exact scenario reported by user)
        rt.state.set_split(SplitKind::Lower, base_ms, &mut Tx::default());
        rt.frame(0.1);
        assert_eq!(rt.state.plan.chosen_split, SplitKind::Lower);

        // Scroll Today down to bring TIME BUDGET buttons into viewport, then verify 20m..75m
        rt.wheel(200.0, 400.0, -900.0);
        rt.frame(0.15);

        let mut prev_est = 0u16;
        for (idx, mins) in [20u16, 30, 45, 60, 75].into_iter().enumerate() {
            rt.wheel(200.0, 400.0, -900.0);
            rt.frame(0.18 + idx as f64 * 0.1);
            tap(&mut rt, &format!("dur_{mins}"), 0.2 + idx as f64 * 0.1);
            assert_eq!(
                rt.state.target_duration_min, mins,
                "dur_{mins} button did not update target_duration_min"
            );
            let est = rt.state.plan.estimated_duration_min;
            if cfg!(has_bundled_catalog) {
                assert!(
                    est + 7 >= mins && est <= mins + 5,
                    "for {mins}m budget on Lower Body, got ~{est}m ({} blocks)",
                    rt.state.plan.blocks.len()
                );
                assert!(
                    est > prev_est,
                    "expected duration to grow monotonically: prev={prev_est}m, {mins}m -> {est}m"
                );
            } else {
                assert!(est > 0 && est <= mins + 5);
                assert!(est >= prev_est);
            }
            prev_est = est;
        }
    }

    #[test]
    fn today_displays_volume_cap_note_without_overflow_at_360() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut state = State::new_in_memory(base_ms);
        state.split_override = Some(SplitKind::ArmsDelts);
        state.target_duration_min = 90;
        state.include_stretch = false;
        state.recompute_plan(base_ms);
        // If this equipment preset still had enough accessories to fill 90m, simulate met weekly targets
        // so the test always asserts the rendered `today_volume_cap_note` widget at 360x800.
        if state.plan.volume_cap_note.is_none() {
            for st in state.recovery.muscles.values_mut() {
                st.weekly_effective_sets = st.weekly_target_sets;
            }
            state.plan = plan_workout(
                &state.catalog,
                &PlanRequest {
                    location_equipment: &state.location_equipment,
                    history: &state.history,
                    recovery: &state.recovery,
                    target_duration_min: 90,
                    split_override: Some(SplitKind::ArmsDelts),
                    include_warmup: state.include_warmup,
                    include_pre_set_warmups: state.include_pre_set_warmups,
                    pre_set_warmup_mode: state.pre_set_warmup_mode,
                    include_plyo: state.include_plyo,
                    include_cardio: state.include_cardio,
                    include_stretch: false,
                    allow_supersets: state.allow_supersets,
                    default_target_rir: state.default_target_rir,
                    rest_duration_scale: state.rest_duration_scale,
                    exercise_preferences: &state.exercise_preferences,
                    include_advanced_lifts: state.include_advanced_lifts,
                    show_high_rep_tempo_cues: state.show_high_rep_tempo_cues,
                    bypass_reacclimation: false,
                    now_epoch_sec: base_ms / 1000,
                    training_profile: TrainingProfile::default(),
                },
            );
        }
        assert!(state.plan.volume_cap_note.is_some());

        let mut rt = Runtime::new(state, view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        let note_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("today_volume_cap_note"))
            .map(|e| e.rect)
            .expect("today_volume_cap_note should render when volume_cap_note is Some");
        assert!(note_rect[2] <= 360.0 && note_rect[0] + note_rect[2] <= 360.0);
        assert!(note_rect[3] > 20.0);
    }

    #[test]
    fn warmup_long_exercise_name_keeps_skip_button_on_screen_at_360() {
        let base_ms: i64 = 1_798_500_000_000;
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (360.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);
        tap(&mut rt, "start_workout_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::Warmup);

        // Show the longest exercise name in the catalog as the opening lift
        let longest = rt
            .state
            .catalog
            .all()
            .max_by_key(|e| e.name.len())
            .map(|e| e.id.clone())
            .unwrap();
        let active = rt.state.active.as_mut().unwrap();
        let main_idx = active
            .blocks
            .iter()
            .position(|b| b.role == BlockRole::Main)
            .unwrap_or(0);
        active.blocks[main_idx].slots[0].exercise_id = longest;
        rt.frame(0.2);

        let skip = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("skip_warmup_btn"))
            .map(|e| e.rect)
            .expect("skip_warmup_btn should render");
        assert!(skip[0] + skip[2] <= 360.0, "Skip overflowed right edge: {skip:?}");
    }

    #[test]
    fn vision_scanner_review_and_history_and_sync_config_work_end_to_end() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // History overlay opens and dismisses via Escape
        tap(&mut rt, "history_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::History);
        rt.key(rune::Key::Escape.into());
        rt.frame(0.2);
        assert_eq!(rt.state.overlay, Overlay::None);

        // Sync config text inputs save directly to SQLite sync_state
        tap(&mut rt, "sync_settings_btn", 0.3);
        rt.state.sync_url_input = TextEdit::new("https://anyset-api.example.workers.dev");
        rt.state.sync_user_input = TextEdit::new("demo-user");
        rt.frame(0.35);
        rt.wheel(200.0, 500.0, -700.0);
        rt.frame(0.38);
        tap(&mut rt, "settings_save_config_btn", 0.4);
        assert_eq!(
            rt.state.store.get_setting("sync_url").unwrap().as_deref(),
            Some("https://anyset-api.example.workers.dev")
        );
        rt.key(rune::Key::Escape.into());
        rt.frame(0.45);

        // Create an empty Travel Gym and populate it via Vision Scanner 3-tier review
        tap(&mut rt, "equipment_btn", 0.5);
        tap(&mut rt, "eq_new_loc_btn", 0.6);
        rt.state.new_location_name = TextEdit::new("Travel Gym");
        rt.frame(0.65);
        tap(&mut rt, "preset_Empty", 0.7);
        tap(&mut rt, "create_location_confirm_btn", 0.8);
        assert_eq!(rt.state.location_equipment.len(), 0);

        tap(&mut rt, "eq_empty_scan_btn", 0.9);
        assert_eq!(rt.state.overlay, Overlay::VisionScan);
        tap(&mut rt, "vision_demo_scan_btn", 1.0);

        // Promote kettlebells from Verify tier & adjust photo dumbbell cap guess 55 -> 60 lb
        tap(&mut rt, "vision_cap_inc", 1.1);
        rt.wheel(200.0, 400.0, -600.0);
        rt.frame(1.15);
        tap(&mut rt, "vision_item_kettlebells", 1.2);
        rt.wheel(200.0, 400.0, -600.0);
        rt.frame(1.25);
        tap(&mut rt, "vision_apply_btn", 1.3);

        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.location_equipment.len(), 4);
        let db = rt
            .state
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .unwrap();
        assert_eq!(db.constraint.max_setting_lb(), Some(60.0));
        assert!(rt.state.last_vision_eval.is_some());
    }

    #[test]
    fn openset_import_and_conditioning_for_time_stopwatch_station_logging_work_end_to_end() {
        assert!(!FONT_DM_SANS.is_empty());
        assert!(!FONT_SPACE_MONO_REG.is_empty());
        assert!(!FONT_SPACE_MONO_BOLD.is_empty());

        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Open Sync & Export -> Import OpenSet v1 -> Load Sample Conditioning + Strength -> Start
        tap(&mut rt, "sync_settings_btn", 0.1);
        rt.wheel(200.0, 400.0, -1400.0);
        rt.frame(0.15);
        tap(&mut rt, "settings_import_openset_btn", 0.2);
        assert_eq!(rt.state.overlay, Overlay::ImportOpenSet);

        tap(&mut rt, "openset_load_sample_btn", 0.3);
        rt.wheel(200.0, 400.0, -800.0);
        rt.frame(0.35);
        tap(&mut rt, "openset_import_start_btn", 0.4);

        // Launched straight into FOR_TIME Stopwatch HUD
        assert_eq!(rt.state.screen, Screen::Workout);
        assert_eq!(
            rt.state.active.as_ref().unwrap().blocks[0].execution_mode,
            ExecutionMode::ForTime
        );
        assert!(rt.find("conditioning_station_body").is_some());

        // Prescribed target RPE is shown on the active station (no pre-effort RPE stepper);
        // adjust distance 50m -> 60m, advance wall-clock 92s, log station -> logs prescribed RPE 8.5
        assert!(rt.find("cond_target_rpe").is_some());
        assert!(rt.find("rpe_inc").is_none());
        tap(&mut rt, "dist_inc", 0.5);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 92_000) as u64));
        rt.frame(0.7);
        tap(&mut rt, "log_set_btn", 0.8);

        let logged = &rt.state.active.as_ref().unwrap().all_session_sets[0];
        assert_eq!(logged.set_kind, SetKind::Station);
        assert_eq!(logged.actual_distance_m, Some(60.0));
        assert!(logged.actual_duration_sec.unwrap() >= 90.0);
        assert!(logged.actual_pace_sec_per_km.is_some());
        assert_eq!(logged.actual_rpe, Some(8.5));
    }

    #[test]
    fn stretch_and_short_pause_myo_rep_flows_work_headlessly() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Enable post-workout stretch & disable warm-up
        tap(&mut rt, "toggle_warmup", 0.1);
        tap(&mut rt, "toggle_stretch", 0.2);
        assert!(!rt.state.include_warmup);
        assert!(rt.state.include_stretch);

        tap(&mut rt, "start_workout_btn", 0.3);
        assert_eq!(rt.state.screen, Screen::Workout);

        // Put block 0 into Cluster/Myo-Rep mode to exercise Solar Yellow Short Pause band + pips
        rt.state.active.as_mut().unwrap().blocks[0].execution_mode = ExecutionMode::Cluster;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 2_000) as u64));
        rt.frame(0.4);

        tap(&mut rt, "log_set_btn", 0.5);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ShortPause);
        assert_eq!(rt.state.active.as_ref().unwrap().short_pause_burst, 1);

        // "End the set here" moves cleanly from Short Pause -> Long Rest
        tap(&mut rt, "end_short_pause_btn", 0.6);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);

        // Complete all remaining blocks early -> lands in Stretch screen
        for step in 0..10 {
            if rt.state.screen != Screen::Workout {
                break;
            }
            tap(&mut rt, "up_next_dock", 0.7 + (step as f64) * 0.2);
            tap(&mut rt, "complete_early_btn", 0.8 + (step as f64) * 0.2);
        }
        assert_eq!(rt.state.screen, Screen::Stretch);

        // Advance through stretches -> Summary (allowing for unilateral side switches)
        for step in 0..8 {
            if rt.state.screen == Screen::Summary {
                break;
            }
            tap(&mut rt, "next_stretch_btn", 3.0 + (step as f64) * 0.1);
        }
        assert_eq!(rt.state.screen, Screen::Summary);
    }

    #[test]
    fn settings_background_sync_drains_outbox_over_http_without_blocking_ui() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            // Round 1 pulls from an empty server. Round 2 sends what it was missing.
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut raw_bytes = Vec::new();
                let mut chunk = [0u8; 8192];
                let mut content_len: Option<usize> = None;
                let mut body_offset: Option<usize> = None;
                loop {
                    let n = stream.read(&mut chunk).unwrap();
                    if n == 0 {
                        break;
                    }
                    raw_bytes.extend_from_slice(&chunk[..n]);
                    if body_offset.is_none() {
                        if let Some(pos) = raw_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw_bytes[..pos]);
                            for line in head.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().ok();
                                    }
                                }
                            }
                            body_offset = Some(pos + 4);
                        }
                    }
                    if let (Some(off), Some(cl)) = (body_offset, content_len) {
                        if raw_bytes.len() >= off + cl {
                            break;
                        }
                    }
                }
                let body = &raw_bytes[body_offset.unwrap()..];
                let req: anyset_sync::SyncRequest = serde_json::from_slice(body).unwrap();
                let count = req.ops.len();
                let resp_body = serde_json::to_string(&SyncResponse {
                    accepted_count: count,
                    deduped_count: 0,
                    latest_seq: count as i64,
                    new_ops: req.ops,
                })
                .unwrap();
                let http = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                stream.write_all(http.as_bytes()).unwrap();
            }
        });

        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut st = State::new_in_memory(base_ms);
        st.configure_sync(SyncConfig::new(format!("http://{addr}"), "demo-user"));
        assert_eq!(st.pending_outbox_count(), 0, "sample data is not queued");

        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Open Settings sheet, scroll down past Training Preferences, and tap SYNC OUTBOX NOW
        tap(&mut rt, "sync_settings_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::Settings);
        rt.wheel(200.0, 400.0, -600.0);
        rt.frame(0.15);
        tap(&mut rt, "settings_sync_now_btn", 0.2);
        assert_eq!(rt.state.sync_status, SyncStatus::Syncing);

        // Poll until background thread finishes (fast loopback)
        for _ in 0..200 {
            rt.state.poll_background_sync(base_ms + 500);
            if rt.state.sync_status != SyncStatus::Syncing {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        srv.join().unwrap();

        assert!(matches!(rt.state.sync_status, SyncStatus::Synced { pushed: 1.., .. }));
        assert_eq!(rt.state.pending_outbox_count(), 0);
        assert!(rt.state.last_synced_seq() > 0);
    }

    #[test]
    fn repdb_illustrations_and_equipment_icons_render_with_graceful_fallback() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        let has_bundle = rt.state.assets.has_bundled_assets();

        // 1) Info sheet: side-by-side Start -> Peak Warm Bone illustrations above muscles/cues
        rt.state.overlay = Overlay::Info {
            exercise_id: "db-bench-press".into(),
            block_idx: Some(0),
            slot_idx: Some(0),
            return_to: InfoReturn::None,
        };
        rt.invalidate();
        rt.frame(0.1);
        assert!(rt.find("info_illus_frame").is_some());
        if has_bundle {
            assert!(rt.find("info_illus_start_img").is_some());
            assert!(rt.find("info_illus_peak_img").is_some());
        } else {
            assert!(rt.find("info_illus_start_fallback").is_some());
            assert!(rt.find("info_illus_peak_fallback").is_some());
        }
        // Android Back dismisses Info sheet cleanly
        rt.key(rune::Key::Escape.into());
        rt.frame(0.2);
        assert_eq!(rt.state.overlay, Overlay::None);

        // 2) Swap sheet: compact square Warm Bone thumbnail beside candidate
        tap_scrolled(&mut rt, "split_push", 0.25);
        rt.wheel(200.0, 420.0, 600.0);
        rt.frame(0.28);
        tap(&mut rt, "today_swap_0_0", 0.3);
        assert!(matches!(rt.state.overlay, Overlay::Swap { .. }));
        assert!(rt.find("swap_thumb_0").is_some());
        rt.key(rune::Key::Escape.into());
        rt.frame(0.35);
        assert_eq!(rt.state.overlay, Overlay::None);

        // 3) Equipment Manager: equipment icon faceplate on each card with zero horizontal overflow
        tap(&mut rt, "equipment_btn", 0.4);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);
        if has_bundle {
            assert!(rt.find("eq_icon_dumbbell_pair_img").is_some());
            assert!(rt.find("eq_icon_adjustable_bench_img").is_some());
            assert!(rt.find("eq_icon_resistance_bands_img").is_some());
        } else {
            assert!(rt.find("eq_icon_dumbbell_pair_fallback").is_some());
        }
        let (dx, _dy) = rt
            .find("eq_toggle_dumbbell_pair")
            .expect("dumbbell toggle stays visible alongside icon faceplate");
        assert!(dx < 395.0, "dumbbell toggle overflowed right edge: x={dx}");

        // 4) Add Equipment sheet: bundled icons + graceful Warm Bone fallback for unmapped stations
        tap(&mut rt, "eq_add_gear_btn", 0.5);
        assert_eq!(rt.state.overlay, Overlay::AddEquipment);
        if has_bundle {
            assert!(rt.find("add_eq_icon_olympic_barbell_img").is_some());
        } else {
            assert!(rt.find("add_eq_icon_olympic_barbell_fallback").is_some());
        }
        // power_rack has no RepDB equipment photo -> renders Warm Bone RACK fallback badge
        assert!(rt.find("add_eq_icon_power_rack_fallback").is_some());
        // Scroll down to Hyrox & Conditioning items (sled_turf renders WebP when full pack is bundled)
        rt.wheel(200.0, 400.0, -1400.0);
        rt.frame(0.55);
        if rt.state.assets.equipment_image("sled_turf", 42.0, 2.0).is_some() {
            assert!(rt.find("add_eq_icon_sled_turf_img").is_some());
        } else {
            assert!(rt.find("add_eq_icon_sled_turf_fallback").is_some());
        }
        rt.key(rune::Key::Escape.into());
        rt.frame(0.6);
        assert_eq!(rt.state.overlay, Overlay::None);

        // 5) Graceful fallback mode (simulating fresh clone without local RepDB WebPs)
        rt.state.assets = AssetLoader::empty();
        rt.invalidate();
        rt.frame(0.65);
        assert!(rt.find("eq_icon_dumbbell_pair_fallback").is_some());

        rt.state.overlay = Overlay::Info {
            exercise_id: "db-bench-press".into(),
            block_idx: Some(0),
            slot_idx: Some(0),
            return_to: InfoReturn::None,
        };
        rt.invalidate();
        rt.frame(0.7);
        assert!(rt.find("info_illus_start_fallback").is_some());
        assert!(rt.find("info_illus_peak_fallback").is_some());

        rt.state.overlay = Overlay::Swap {
            block_idx: 0,
            slot_idx: 0,
        };
        rt.invalidate();
        rt.frame(0.75);
        assert!(rt.find("swap_thumb_0_fallback").is_some());
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum RecordedPlatformCall {
        RequestNotificationPermission,
        StartTimer(TimerNotificationSpec),
        UpdateTimer(TimerNotificationSpec),
        CancelTimer,
        PlayAlert {
            timer_id: u64,
            kind: TimerKind,
            mode: RestAlertMode,
        },
        SetKeepScreenOn(bool),
    }

    #[derive(Clone, Default)]
    struct RecordingPlatformBridge {
        calls: std::sync::Arc<std::sync::Mutex<Vec<RecordedPlatformCall>>>,
        pending_actions: std::sync::Arc<std::sync::Mutex<Vec<PlatformTimerAction>>>,
    }

    impl RecordingPlatformBridge {
        fn take_calls(&self) -> Vec<RecordedPlatformCall> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }

        fn push_action(&self, action: PlatformTimerAction) {
            self.pending_actions.lock().unwrap().push(action);
        }
    }

    impl PlatformBridge for RecordingPlatformBridge {
        fn request_notification_permission(&self) {
            self.calls
                .lock()
                .unwrap()
                .push(RecordedPlatformCall::RequestNotificationPermission);
        }

        fn start_timer(&self, spec: &TimerNotificationSpec) {
            self.calls
                .lock()
                .unwrap()
                .push(RecordedPlatformCall::StartTimer(spec.clone()));
        }

        fn update_timer(&self, spec: &TimerNotificationSpec) {
            self.calls
                .lock()
                .unwrap()
                .push(RecordedPlatformCall::UpdateTimer(spec.clone()));
        }

        fn cancel_timer(&self) {
            self.calls
                .lock()
                .unwrap()
                .push(RecordedPlatformCall::CancelTimer);
        }

        fn play_timer_alert(&self, timer_id: u64, kind: TimerKind, mode: RestAlertMode) {
            self.calls
                .lock()
                .unwrap()
                .push(RecordedPlatformCall::PlayAlert {
                    timer_id,
                    kind,
                    mode,
                });
        }

        fn set_keep_screen_on(&self, enabled: bool) {
            self.calls
                .lock()
                .unwrap()
                .push(RecordedPlatformCall::SetKeepScreenOn(enabled));
        }

        fn drain_actions(&self) -> Vec<PlatformTimerAction> {
            std::mem::take(&mut *self.pending_actions.lock().unwrap())
        }

        fn register_waker(&self, _waker: Box<dyn Fn() + Send + Sync>) {}
    }

    #[test]
    fn timer_service_alerts_adjust_skip_end_session_and_keep_screen_on_transitions() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));

        // Today screen initializes keep-screen-on OFF even though preference defaults ON
        assert!(st.keep_screen_on);
        assert_eq!(st.rest_alert_mode, RestAlertMode::SoundAndVibe);
        assert_eq!(
            recorder.take_calls(),
            vec![RecordedPlatformCall::SetKeepScreenOn(false)]
        );

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // EquipmentManager keeps screen-on OFF (no spurious true call)
        tap(&mut rt, "equipment_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);
        assert!(recorder.take_calls().is_empty());
        tap(&mut rt, "eq_back_btn", 0.2);
        assert_eq!(rt.state.screen, Screen::Today);
        assert!(recorder.take_calls().is_empty());

        // Start workout -> enters Warmup -> cancels stale timer, primes notification permission, enables keep-screen-on
        tap_scrolled(&mut rt, "split_push", 0.25);
        tap(&mut rt, "start_workout_btn", 0.3);
        assert_eq!(rt.state.screen, Screen::Warmup);
        assert_eq!(
            recorder.take_calls(),
            vec![
                RecordedPlatformCall::CancelTimer,
                RecordedPlatformCall::RequestNotificationPermission,
                RecordedPlatformCall::SetKeepScreenOn(true),
            ]
        );

        // Skip warmup -> stays on Workout with keep-screen-on still ON (deduplicated)
        tap(&mut rt, "skip_warmup_btn", 0.35);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert!(recorder.take_calls().is_empty());

        // Log Set 1 -> enters LongRest and starts Foreground Service timer
        let log_ms = base_ms + 2_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(log_ms as u64));
        rt.frame(0.4);
        tap(&mut rt, "log_set_btn", 0.45);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        let start_calls = recorder.take_calls();
        assert_eq!(start_calls.len(), 1);
        let (initial_timer_id, initial_rem_ms) = match &start_calls[0] {
            RecordedPlatformCall::StartTimer(spec) => {
                assert_eq!(spec.kind, TimerKind::LongRest);
                assert_eq!(spec.alert_mode, RestAlertMode::SoundAndVibe);
                assert!(spec.remaining_ms >= 60_000);
                assert!(spec.subtitle.contains("Next:"));
                (spec.timer_id, spec.remaining_ms)
            }
            other => panic!("expected StartTimer, got {other:?}"),
        };

        // Tap -15s and +15s while timer is running -> emits UpdateTimer keeping timer_id in sync
        let initial_dur_sec = rt.state.active.as_ref().unwrap().rest_duration_sec;
        let rest_start_ms = rt.state.active.as_ref().unwrap().rest_started_at_ms;
        tap(&mut rt, "rest_minus_15", 0.5);
        assert_eq!(
            rt.state.active.as_ref().unwrap().rest_duration_sec,
            initial_dur_sec - 15
        );
        let minus_calls = recorder.take_calls();
        assert_eq!(minus_calls.len(), 1);
        let after_minus_ms = match &minus_calls[0] {
            RecordedPlatformCall::UpdateTimer(spec) => {
                assert_eq!(spec.kind, TimerKind::LongRest);
                assert!(
                    spec.remaining_ms <= initial_rem_ms - 15_000
                        && spec.remaining_ms + 2_000 >= initial_rem_ms - 15_000,
                    "expected ~15s drop from {initial_rem_ms}, got {}",
                    spec.remaining_ms
                );
                assert_eq!(spec.timer_id, initial_timer_id);
                spec.remaining_ms
            }
            other => panic!("expected UpdateTimer after -15s, got {other:?}"),
        };

        tap(&mut rt, "rest_plus_15", 0.55);
        assert_eq!(
            rt.state.active.as_ref().unwrap().rest_duration_sec,
            initial_dur_sec
        );
        let plus_calls = recorder.take_calls();
        assert_eq!(plus_calls.len(), 1);
        let active_timer_id = match &plus_calls[0] {
            RecordedPlatformCall::UpdateTimer(spec) => {
                assert!(
                    spec.remaining_ms >= after_minus_ms + 13_000
                        && spec.remaining_ms <= after_minus_ms + 15_000,
                    "expected ~15s increase from {after_minus_ms}, got {}",
                    spec.remaining_ms
                );
                assert_eq!(spec.timer_id, initial_timer_id);
                spec.timer_id
            }
            other => panic!("expected UpdateTimer after +15s, got {other:?}"),
        };

        // Advance wall clock to 0s -> LongRest completion alert fires exactly ONCE
        let done_ms = rest_start_ms + (initial_dur_sec as i64) * 1000;
        assert!(rt.state.poll_timers(done_ms, &mut Tx::default()));
        assert_eq!(
            recorder.take_calls(),
            vec![RecordedPlatformCall::PlayAlert {
                timer_id: active_timer_id,
                kind: TimerKind::LongRest,
                mode: RestAlertMode::SoundAndVibe,
            }]
        );
        // Polling again at overrun does not double-fire
        assert!(!rt.state.poll_timers(done_ms + 3_000, &mut Tx::default()));
        assert!(recorder.take_calls().is_empty());

        // Notification shade "+15s" action during overrun adds 15s from now and allocates a new timer_id
        recorder.push_action(PlatformTimerAction::AdjustRestSec {
            timer_id: active_timer_id,
            delta_sec: 15,
        });
        assert!(rt.state.poll_timers(done_ms + 4_000, &mut Tx::default()));
        let notif_add_calls = recorder.take_calls();
        assert!(matches!(
            notif_add_calls.as_slice(),
            [RecordedPlatformCall::UpdateTimer(spec)]
                if spec.remaining_ms >= 14_000 && spec.timer_id > active_timer_id
        ));

        // Skip Rest -> cancels Foreground Service timer cleanly
        tap(&mut rt, "skip_rest_btn", 0.6);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(recorder.take_calls(), vec![RecordedPlatformCall::CancelTimer]);

        // Log Set 2 -> starts LongRest again, then End Session cancels timer, resets phase, and clears keep-screen-on
        let set2_ms = done_ms + 10_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(set2_ms as u64));
        rt.frame(0.7);
        tap(&mut rt, "log_set_btn", 0.75);
        let set2_timer_id = match recorder.take_calls().as_slice() {
            [RecordedPlatformCall::StartTimer(spec)] if spec.kind == TimerKind::LongRest => {
                spec.timer_id
            }
            other => panic!("expected LongRest StartTimer, got {other:?}"),
        };

        // Tapping End opens confirmation without cancelling active timer or keep-screen-on
        tap(&mut rt, "end_session_btn", 0.8);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert!(recorder.take_calls().is_empty());

        // Confirming End finishes workout, cancels timer, and clears keep-screen-on
        tap(&mut rt, "confirm_end_workout_btn", 0.85);
        assert_eq!(rt.state.screen, Screen::Summary);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(
            recorder.take_calls(),
            vec![
                RecordedPlatformCall::CancelTimer,
                RecordedPlatformCall::SetKeepScreenOn(false),
            ]
        );

        // Late +15s / Skip arriving on Summary screen MUST be ignored and never restart a timer!
        recorder.push_action(PlatformTimerAction::AdjustRestSec {
            timer_id: set2_timer_id,
            delta_sec: 15,
        });
        recorder.push_action(PlatformTimerAction::SkipRest {
            timer_id: set2_timer_id,
        });
        assert!(!rt.state.poll_timers(set2_ms + 5_000, &mut Tx::default()));
        assert!(recorder.take_calls().is_empty());
    }

    #[test]
    fn hands_free_myo_reps_short_pause_and_notification_skip_work_cleanly() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));
        let _ = recorder.take_calls();

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Disable warm-up, enable stretch, start workout
        tap(&mut rt, "toggle_warmup", 0.1);
        tap(&mut rt, "toggle_stretch", 0.15);
        tap(&mut rt, "start_workout_btn", 0.2);
        let _ = recorder.take_calls();

        // Put block 0 into Cluster/Myo-Rep mode and log activation set -> enters ShortPause (15s)
        rt.state.active.as_mut().unwrap().blocks[0].execution_mode = ExecutionMode::Cluster;
        let log_ms = base_ms + 2_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(log_ms as u64));
        rt.frame(0.25);
        tap(&mut rt, "log_set_btn", 0.3);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ShortPause);
        let start_calls = recorder.take_calls();
        let pause_timer_id = match start_calls.as_slice() {
            [RecordedPlatformCall::StartTimer(spec)] => {
                assert_eq!(spec.kind, TimerKind::ShortPause);
                assert_eq!(spec.remaining_ms, 15_000);
                spec.timer_id
            }
            other => panic!("expected ShortPause StartTimer, got {other:?}"),
        };

        // Enable Hands-Free Pacing -> updates notification subtitle with hands-free cue
        tap(&mut rt, "hands_free_myo_toggle", 0.35);
        assert!(rt.state.active.as_ref().unwrap().hands_free_myo_reps);
        assert!(matches!(
            recorder.take_calls().as_slice(),
            [RecordedPlatformCall::UpdateTimer(spec)]
                if spec.kind == TimerKind::ShortPause && spec.subtitle.contains("Hands-free GO")
        ));

        // Advance 15s -> ShortPause crisp single-pip alert fires!
        let pause_start_ms = rt.state.active.as_ref().unwrap().rest_started_at_ms;
        let go_ms = pause_start_ms + 15_000;
        assert!(rt.state.poll_timers(go_ms, &mut Tx::default()));
        assert_eq!(
            recorder.take_calls(),
            vec![RecordedPlatformCall::PlayAlert {
                timer_id: pause_timer_id,
                kind: TimerKind::ShortPause,
                mode: RestAlertMode::SoundAndVibe,
            }]
        );

        // Double-tapping notification "Skip" during ShortPause (both carrying pause_timer_id):
        // the first advances to LongRest with a NEW timer_id, and the duplicate Skip is dropped!
        recorder.push_action(PlatformTimerAction::SkipRest {
            timer_id: pause_timer_id,
        });
        recorder.push_action(PlatformTimerAction::SkipRest {
            timer_id: pause_timer_id,
        });
        assert!(rt.state.poll_timers(go_ms + 1_000, &mut Tx::default()));
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        let long_rest_timer_id = match recorder.take_calls().as_slice() {
            [RecordedPlatformCall::StartTimer(spec)] if spec.kind == TimerKind::LongRest => {
                assert_ne!(spec.timer_id, pause_timer_id);
                spec.timer_id
            }
            other => panic!("expected only LongRest StartTimer (duplicate Skip dropped), got {other:?}"),
        };

        // Notification shade "Skip" with matching long_rest_timer_id skips to ActiveSet and cancels timer
        recorder.push_action(PlatformTimerAction::SkipRest {
            timer_id: long_rest_timer_id,
        });
        assert!(rt.state.poll_timers(go_ms + 2_000, &mut Tx::default()));
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(recorder.take_calls(), vec![RecordedPlatformCall::CancelTimer]);
    }

    #[test]
    fn settings_persist_rest_alert_mode_and_keep_screen_on_in_sqlite() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));
        let _ = recorder.take_calls();

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Open Sync & Export / Settings sheet and scroll down to Timer & Display controls
        tap(&mut rt, "sync_settings_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::Settings);
        rt.wheel(200.0, 400.0, -1100.0);
        rt.frame(0.15);

        // Switch Rest Alerts -> Vibe Only, then Silent -> persisted in SQLite sync_state
        tap(&mut rt, "alert_mode_vibe_only", 0.2);
        assert_eq!(rt.state.rest_alert_mode, RestAlertMode::VibeOnly);
        assert_eq!(
            rt.state.store.get_setting("rest_alert_mode").unwrap().as_deref(),
            Some("vibe_only")
        );

        tap(&mut rt, "alert_mode_silent", 0.25);
        assert_eq!(rt.state.rest_alert_mode, RestAlertMode::Silent);
        assert_eq!(
            rt.state.store.get_setting("rest_alert_mode").unwrap().as_deref(),
            Some("silent")
        );

        // Toggle Keep Screen On -> OFF -> persisted in SQLite sync_state
        tap(&mut rt, "keep_screen_on_toggle", 0.3);
        assert!(!rt.state.keep_screen_on);
        assert_eq!(
            rt.state.store.get_setting("keep_screen_on").unwrap().as_deref(),
            Some("0")
        );

        // Close Settings and start a workout -> keep_screen_on remains OFF!
        tap(&mut rt, "overlay_close_btn", 0.35);
        tap(&mut rt, "start_workout_btn", 0.4);
        assert!(matches!(rt.state.screen, Screen::Warmup | Screen::Workout));
        assert_eq!(
            recorder.take_calls(),
            vec![
                RecordedPlatformCall::CancelTimer,
                RecordedPlatformCall::RequestNotificationPermission,
            ]
        );

        // Reloading State from the same SQLite store restores both persisted preferences
        let reloaded_store = std::mem::replace(
            &mut rt.state.store,
            LocalStore::open_in_memory("dummy").unwrap(),
        );
        let reloaded = State::from_store_with_label_and_platform(
            load_catalog(),
            reloaded_store,
            base_ms,
            "Reloaded".into(),
            Box::new(RecordingPlatformBridge::default()),
        );
        assert_eq!(reloaded.rest_alert_mode, RestAlertMode::Silent);
        assert!(!reloaded.keep_screen_on);
    }

    #[test]
    fn timer_edge_cases_batched_actions_short_minus15_zero_rest_superset_and_mid_workout_alerts() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));
        let _ = recorder.take_calls();

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        tap(&mut rt, "toggle_warmup", 0.1);
        tap(&mut rt, "start_workout_btn", 0.15);
        let _ = recorder.take_calls();

        // 1. Late action in ActiveSet is ignored cleanly
        recorder.push_action(PlatformTimerAction::AdjustRestSec {
            timer_id: 999,
            delta_sec: 15,
        });
        assert!(!rt.state.poll_timers(base_ms + 1_000, &mut Tx::default()));
        assert!(recorder.take_calls().is_empty());

        // 2. Two actions drained in one poll ([+15s, Skip] for the same running timer_id)
        let log1_ms = base_ms + 2_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(log1_ms as u64));
        rt.frame(0.2);
        tap(&mut rt, "log_set_btn", 0.25);
        let tid1 = match recorder.take_calls().as_slice() {
            [RecordedPlatformCall::StartTimer(spec)] => spec.timer_id,
            other => panic!("expected StartTimer, got {other:?}"),
        };
        recorder.push_action(PlatformTimerAction::AdjustRestSec {
            timer_id: tid1,
            delta_sec: 15,
        });
        recorder.push_action(PlatformTimerAction::SkipRest { timer_id: tid1 });
        assert!(rt.state.poll_timers(log1_ms + 500, &mut Tx::default()));
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        let batch_calls = recorder.take_calls();
        assert_eq!(batch_calls.len(), 2);
        assert!(matches!(batch_calls[0], RecordedPlatformCall::UpdateTimer(_)));
        assert_eq!(batch_calls[1], RecordedPlatformCall::CancelTimer);

        // 3. -15s when < 15s remain clamps cleanly to 0ms without firing a surprise alert
        let log2_ms = log1_ms + 5_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(log2_ms as u64));
        rt.frame(0.3);
        tap(&mut rt, "log_set_btn", 0.35);
        let _ = recorder.take_calls();
        let rest_start = rt.state.active.as_ref().unwrap().rest_started_at_ms;
        let dur_sec = rt.state.active.as_ref().unwrap().rest_duration_sec;
        let near_end_ms = rest_start + ((dur_sec - 10) as i64) * 1000;
        rt.state.adjust_rest_sec(-15, near_end_ms, &mut Tx::default());
        assert!(matches!(
            recorder.take_calls().as_slice(),
            [RecordedPlatformCall::UpdateTimer(spec)] if spec.remaining_ms == 0
        ));
        assert!(!rt.state.poll_timers(near_end_ms + 500, &mut Tx::default()));
        assert!(recorder.take_calls().is_empty());

        // 4. Mid-workout alert setting change works via ← Today -> Settings -> Resume without a dedicated Alerts button in Lookahead
        tap(&mut rt, "up_next_dock", 0.4);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);
        assert!(rt.find("lookahead_settings_btn").is_none());
        tap(&mut rt, "overlay_close_btn", 0.42);
        assert_eq!(rt.state.overlay, Overlay::None);

        tap(&mut rt, "workout_back_today_btn", 0.44);
        assert_eq!(rt.state.screen, Screen::Today);
        assert_eq!(
            recorder.take_calls(),
            vec![RecordedPlatformCall::SetKeepScreenOn(false)]
        );

        tap(&mut rt, "sync_settings_btn", 0.46);
        assert_eq!(rt.state.overlay, Overlay::Settings);
        rt.wheel(200.0, 400.0, -900.0);
        rt.frame(0.48);
        tap(&mut rt, "alert_mode_vibe_only", 0.5);
        assert!(matches!(
            recorder.take_calls().as_slice(),
            [RecordedPlatformCall::UpdateTimer(spec)] if spec.alert_mode == RestAlertMode::VibeOnly
        ));
        tap(&mut rt, "overlay_close_btn", 0.52);
        tap(&mut rt, "resume_workout_btn", 0.55);
        assert_eq!(rt.state.screen, Screen::Workout);
        let resume_calls = recorder.take_calls();
        assert!(resume_calls.contains(&RecordedPlatformCall::SetKeepScreenOn(true)));
        assert!(resume_calls.iter().any(|c| matches!(
            c,
            RecordedPlatformCall::StartTimer(spec) if spec.alert_mode == RestAlertMode::VibeOnly
        )));

        // 5. Complete block early cancels timer cleanly
        tap(&mut rt, "up_next_dock", 0.6);
        tap(&mut rt, "complete_early_btn", 0.65);
        assert!(recorder
            .take_calls()
            .contains(&RecordedPlatformCall::CancelTimer));

        // 6. Zero-second rest block starts and alerts cleanly without panicking
        if let Some(active) = rt.state.active.as_mut() {
            let b_idx = active.block_idx;
            active.blocks[b_idx].execution_mode = ExecutionMode::Sequential;
            active.blocks[b_idx].total_rounds = 2;
            active.blocks[b_idx].current_round = 1;
            active.blocks[b_idx].rest_between_sets_sec = 0;
        }
        let z_ms = near_end_ms + 5_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(z_ms as u64));
        rt.frame(0.7);
        tap(&mut rt, "log_set_btn", 0.75);
        let z_tid = match recorder.take_calls().as_slice() {
            [RecordedPlatformCall::StartTimer(spec)] => {
                assert_eq!(spec.remaining_ms, 0);
                spec.timer_id
            }
            other => panic!("expected zero-rest StartTimer, got {other:?}"),
        };
        assert!(rt.state.poll_timers(z_ms + 1_000, &mut Tx::default()));
        assert_eq!(
            recorder.take_calls(),
            vec![RecordedPlatformCall::PlayAlert {
                timer_id: z_tid,
                kind: TimerKind::LongRest,
                mode: RestAlertMode::VibeOnly,
            }]
        );

        // 7. Superset slot A1 -> A2 does not start a rest timer; A2 -> LongRest does
        rt.state.skip_rest(z_ms + 2_000, &mut Tx::default());
        let _ = recorder.take_calls();
        if let Some(active) = rt.state.active.as_mut() {
            let b_idx = active.block_idx;
            let slot0 = active.blocks[b_idx].slots[0].clone();
            active.blocks[b_idx].execution_mode = ExecutionMode::Superset;
            active.blocks[b_idx].slots = vec![slot0.clone(), slot0];
            active.blocks[b_idx].active_slot = 0;
            active.blocks[b_idx].current_round = 1;
            active.blocks[b_idx].total_rounds = 2;
            active.blocks[b_idx].rest_between_sets_sec = 60;
        }
        let ss_ms = z_ms + 5_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(ss_ms as u64));
        rt.frame(0.8);
        tap(&mut rt, "log_set_btn", 0.85);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert!(recorder.take_calls().is_empty());

        let ss2_ms = ss_ms + 2_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(ss2_ms as u64));
        rt.frame(0.9);
        tap(&mut rt, "log_set_btn", 0.95);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        assert!(matches!(
            recorder.take_calls().as_slice(),
            [RecordedPlatformCall::StartTimer(spec)] if spec.kind == TimerKind::LongRest
        ));
    }

    #[test]
    fn end_workout_requires_confirmation_and_supports_all_dismiss_paths() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Start a workout -> enters Warm-up
        tap_scrolled(&mut rt, "split_push", 0.1);
        tap(&mut rt, "start_workout_btn", 0.2);
        assert_eq!(rt.state.screen, Screen::Warmup);

        // Warm-up: tapping End opens confirmation without leaving Warm-up; Escape dismisses
        tap(&mut rt, "end_session_btn", 0.3);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        assert_eq!(rt.state.screen, Screen::Warmup);
        rt.key(rune::Key::Escape.into());
        rt.frame(0.35);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Warmup);

        // Move into Active Set and log Set 1 -> enters LongRest
        tap(&mut rt, "skip_warmup_btn", 0.4);
        assert_eq!(rt.state.screen, Screen::Workout);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 2_000) as u64));
        rt.frame(0.5);
        tap(&mut rt, "log_set_btn", 0.55);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        assert_eq!(rt.state.active.as_ref().unwrap().all_session_sets.len(), 1);

        // Dismiss via "KEEP TRAINING" button
        tap(&mut rt, "end_session_btn", 0.6);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        let (cx, cy) = rt
            .find("cancel_end_workout_btn")
            .expect("cancel_end_workout_btn present");
        let (ex, ey) = rt
            .find("confirm_end_workout_btn")
            .expect("confirm_end_workout_btn present");
        assert!(cx > 0.0 && cx < 412.0 && cy > 0.0 && cy < 915.0);
        assert!(ex > 0.0 && ex < 412.0 && ey > 0.0 && ey < 915.0);
        assert!(ey - cy >= 54.0, "confirmation buttons should be clearly separated: cy={cy}, ey={ey}");
        tap(&mut rt, "cancel_end_workout_btn", 0.65);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        assert_eq!(rt.state.active.as_ref().unwrap().all_session_sets.len(), 1);

        // Dismiss via Close header button
        tap(&mut rt, "end_session_btn", 0.7);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        tap(&mut rt, "overlay_close_btn", 0.75);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Workout);

        // Dismiss via dimmed backdrop tap
        tap(&mut rt, "end_session_btn", 0.8);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        tap(&mut rt, "sheet_backdrop", 0.85);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Workout);

        // Dismiss via Android Back (Key::Escape)
        tap(&mut rt, "end_session_btn", 0.9);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        rt.key(rune::Key::Escape.into());
        rt.frame(0.95);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Workout);

        // Confirming via "END WORKOUT" finishes the session cleanly
        tap(&mut rt, "end_session_btn", 1.0);
        assert_eq!(rt.state.overlay, Overlay::ConfirmEndWorkout);
        tap(&mut rt, "confirm_end_workout_btn", 1.05);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Summary);
        assert_eq!(rt.state.active.as_ref().unwrap().all_session_sets.len(), 1);
    }

    #[test]
    fn start_screen_shows_exercise_info_and_history_before_starting_workout() {
        let base_ms: i64 = 1_798_500_000_000;
        let base_sec = base_ms / 1000;
        let mut st = State::new_in_memory(base_ms);

        // Add a prior workout session from 21 days ago (>14-day recovery window) for db-bench-press
        let old_ts = base_sec - 21 * 86_400;
        st.store
            .upsert_workout_session(
                &WorkoutSession {
                    id: "sess-21d".into(),
                    location_id: crate::seed::GYM_LOC_ID.into(),
                    name: None,
                    started_at: old_ts,
                    ended_at: Some(old_ts + 2400),
                    target_duration_min: 45,
                    recommended_split: SplitKind::Push,
                    chosen_split: SplitKind::Push,
                    include_warmup: true,
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: false,
                    status: "completed".into(),
                },
                old_ts,
            )
            .unwrap();
        st.store
            .upsert_exercise_block(
                &ExerciseBlock {
                    id: "blk-21d".into(),
                    session_id: "sess-21d".into(),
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
                old_ts,
            )
            .unwrap();
        for idx in 0..2u16 {
            st.store
                .upsert_workout_set(
                    &WorkoutSet {
                        id: format!("old-db-bench-{idx}"),
                        block_id: "blk-21d".into(),
                        exercise_id: "db-bench-press".into(),
                        set_index: idx,
                        set_kind: SetKind::Working,
                        target_weight_lb: Some(120.0),
                        target_reps_min: Some(8),
                        target_reps_max: Some(12),
                        target_rir: Some(2.0),
                        actual_weight_lb: Some(120.0),
                        actual_reps: Some(10 - idx),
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
                        completed_at: Some(old_ts + (idx as i64) * 150),
                    },
                    old_ts + (idx as i64) * 150,
                )
                .unwrap();
        }

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // On Today before starting a workout: verify Info + Swap fit cleanly within 412dp viewport
        assert_eq!(rt.state.screen, Screen::Today);
        assert!(rt.state.active.is_none());
        let (ix, _) = rt.find("today_info_0_0").expect("today Info keycap present");
        let (sx, _) = rt.find("today_swap_0_0").expect("today Swap keycap present");
        assert!(ix < sx && sx < 395.0, "today Info/Swap overflowed: info_x={ix}, swap_x={sx}");

        // Exercise with no prior history (recommended Lower Body) opens Info via row tap & shows empty history
        let lower_ex = rt.state.plan.blocks[0].exercises[0].exercise_id.clone();
        tap(&mut rt, "today_ex_body_0_0", 0.1);
        assert_eq!(
            rt.state.overlay,
            Overlay::Info {
                exercise_id: lower_ex,
                block_idx: Some(0),
                slot_idx: Some(0),
                return_to: InfoReturn::None,
            }
        );
        assert!(rt.find("info_sheet").is_some());
        assert!(rt.find("info_overview_card").is_some());
        assert!(rt.find("info_history_section").is_some());
        assert!(rt.find("info_history_empty").is_some());
        tap(&mut rt, "overlay_close_btn", 0.15);
        assert_eq!(rt.state.overlay, Overlay::None);

        // Switch to Push split and ensure db-bench-press (with 2 historical sessions: 4d ago + 21d ago)
        // is in block 0 (already block 0 in the 15-exercise fallback catalog; swapped in under the 708-exercise catalog)
        rt.state.set_split(SplitKind::Push, base_ms, &mut Tx::default());
        if rt.state.plan.blocks[0].exercises[0].exercise_id != "db-bench-press" {
            rt.state
                .apply_swap(0, 0, "db-bench-press", base_ms, &mut Tx::default());
        }
        rt.frame(0.2);
        let push_ex = rt.state.plan.blocks[0].exercises[0].exercise_id.clone();
        assert_eq!(push_ex, "db-bench-press");

        // Verify full history summary spans beyond 14 days and preserves chronological set order per session
        let hist = rt.state.exercise_history_summary("db-bench-press");
        assert_eq!(hist.total_logged_sets, 5);
        assert!(hist.best_e1rm_lb.unwrap() > 180.0);
        assert_eq!(hist.sessions.len(), 2);
        assert_eq!(hist.sessions[0].sets.len(), 3); // 4d ago seeded session
        assert_eq!(hist.sessions[0].sets[0].actual_reps, Some(10));
        assert_eq!(hist.sessions[0].sets[2].actual_reps, Some(9));
        assert_eq!(hist.sessions[1].sets.len(), 2); // 21d ago session at Commercial Gym
        assert_eq!(hist.sessions[1].location_name.as_deref(), Some("Commercial Gym"));
        assert_eq!(hist.sessions[1].sets[0].actual_reps, Some(10));
        assert_eq!(hist.sessions[1].sets[1].actual_reps, Some(9));

        // Open Info via explicit Info button on Today start screen
        tap(&mut rt, "today_info_0_0", 0.25);
        assert_eq!(
            rt.state.overlay,
            Overlay::Info {
                exercise_id: "db-bench-press".into(),
                block_idx: Some(0),
                slot_idx: Some(0),
                return_to: InfoReturn::None,
            }
        );
        assert!(rt.find("info_hist_sess_0").is_some());
        assert!(rt.find("info_hist_sess_1").is_some());

        // Jump from Info directly into Swap, preview a candidate's Info, and navigate Back -> Swap -> Close
        rt.wheel(200.0, 400.0, -1200.0);
        rt.frame(0.3);
        tap(&mut rt, "info_swap_btn", 0.35);
        assert_eq!(rt.state.overlay, Overlay::Swap { block_idx: 0, slot_idx: 0 });
        if rt.find("swap_info_0").is_some() {
            tap(&mut rt, "swap_info_0", 0.4);
            assert!(matches!(
                rt.state.overlay,
                Overlay::Info {
                    block_idx: None,
                    slot_idx: None,
                    return_to: InfoReturn::Swap { block_idx: 0, slot_idx: 0 },
                    ..
                }
            ));
            tap(&mut rt, "overlay_close_btn", 0.45);
            assert_eq!(rt.state.overlay, Overlay::Swap { block_idx: 0, slot_idx: 0 });
        }
        tap(&mut rt, "overlay_close_btn", 0.5);
        assert_eq!(rt.state.overlay, Overlay::None);

        // From Today top bar History sheet, switching to Exercise PRs and tapping an exercise opens Info; Escape returns to History
        tap(&mut rt, "history_btn", 0.55);
        assert_eq!(rt.state.overlay, Overlay::History);
        tap(&mut rt, "history_tab_prs", 0.57);
        assert_eq!(rt.state.history_tab, HistoryTab::ExercisePrs);
        tap(&mut rt, "history_ex_0", 0.6);
        assert!(matches!(
            rt.state.overlay,
            Overlay::Info {
                block_idx: None,
                slot_idx: None,
                return_to: InfoReturn::History,
                ..
            }
        ));
        rt.key(rune::Key::Escape.into());
        rt.frame(0.65);
        assert_eq!(rt.state.overlay, Overlay::History);
        rt.key(rune::Key::Escape.into());
        rt.frame(0.7);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.screen, Screen::Today);
    }

    #[test]
    fn optional_plyo_cardio_toggles_skip_ergonomics_and_conditioning_split_work_end_to_end() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Scroll to optional session block toggles and enable Plyo + Cardio (disable Warm-up)
        rt.wheel(200.0, 400.0, -700.0);
        rt.frame(0.05);
        tap(&mut rt, "toggle_warmup", 0.1);
        tap(&mut rt, "toggle_plyo", 0.15);
        tap(&mut rt, "toggle_cardio", 0.2);

        assert!(!rt.state.include_warmup);
        assert!(rt.state.include_plyo);
        assert!(rt.state.include_cardio);
        assert_eq!(
            rt.state.plan.blocks.first().unwrap().role,
            BlockRole::PlyoPrimer
        );
        assert_eq!(
            rt.state.plan.blocks.last().unwrap().role,
            BlockRole::CardioFinisher
        );
        assert!(rt.state.plan.plyo_min > 0);
        assert!(rt.state.plan.cardio_min > 0);

        // Start workout -> lands on Plyo Primer first with 1-tap Skip button
        tap(&mut rt, "start_workout_btn", 0.25);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert_eq!(
            rt.state.active.as_ref().unwrap().blocks[0].role,
            BlockRole::PlyoPrimer
        );
        assert!(rt.find("skip_block_btn").is_some());

        // 1-tap skip Plyo Primer -> advances cleanly to first Main lift with 0 logged sets
        tap(&mut rt, "skip_block_btn", 0.3);
        let active = rt.state.active.as_ref().unwrap();
        assert_eq!(active.blocks[active.block_idx].role, BlockRole::Main);
        assert!(active.all_session_sets.is_empty());

        // Complete Main lifts early until we reach the Cardio Finisher stopwatch HUD
        for step in 0..8 {
            let cur_role = rt
                .state
                .active
                .as_ref()
                .map(|a| a.blocks[a.block_idx].role);
            if cur_role == Some(BlockRole::CardioFinisher) {
                break;
            }
            tap(&mut rt, "up_next_dock", 0.4 + step as f64 * 0.2);
            tap(&mut rt, "complete_early_btn", 0.5 + step as f64 * 0.2);
        }
        assert_eq!(
            rt.state.active.as_ref().unwrap().blocks[rt.state.active.as_ref().unwrap().block_idx]
                .role,
            BlockRole::CardioFinisher
        );
        assert!(rt.find("conditioning_station_body").is_some());
        assert!(rt.find("skip_block_btn").is_some());

        // 1-tap skip Cardio Finisher -> finishes cleanly to Summary
        tap(&mut rt, "skip_block_btn", 3.0);
        assert_eq!(rt.state.screen, Screen::Summary);

        // Verify persisted include_plyo & include_cardio across State reload
        let sessions = rt.state.store.list_workout_sessions().unwrap();
        assert!(sessions[0].include_plyo);
        assert!(sessions[0].include_cardio);

        // Return to Today and select standalone Conditioning split
        tap(&mut rt, "summary_done_btn", 3.2);
        assert_eq!(rt.state.screen, Screen::Today);
        rt.wheel(200.0, 400.0, -900.0);
        rt.frame(3.3);
        tap(&mut rt, "split_conditioning", 3.4);
        assert_eq!(rt.state.plan.chosen_split, SplitKind::Conditioning);
        assert!(!rt.state.plan.blocks.is_empty());
        assert!(rt.state.plan.blocks.iter().all(|b| b.role == BlockRole::Main));

        // Reloading State preserves include_plyo and include_cardio preferences
        let reloaded_store = std::mem::replace(
            &mut rt.state.store,
            LocalStore::open_in_memory("dummy").unwrap(),
        );
        let reloaded = State::from_store_with_label_and_platform(
            load_catalog(),
            reloaded_store,
            base_ms,
            "Reloaded".into(),
            Box::new(RecordingPlatformBridge::default()),
        );
        assert!(reloaded.include_plyo);
        assert!(reloaded.include_cardio);
    }

    #[test]
    fn lookahead_queue_bottom_sheet_wrapping_and_settings_alerts_layout() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let (vw, vh) = (360.0f32, 800.0f32);
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (vw, vh),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Start a workout without warmup so we land directly in ActiveSet
        rt.state.include_warmup = false;
        rt.state.recompute_plan(base_ms);
        tap(&mut rt, "start_workout_btn", 0.05);
        assert_eq!(rt.state.screen, Screen::Workout);
        // Use the longest-named exercise in the catalog on block 0 to stress-test complete_early_btn wrapping
        if let Some(longest_id) = rt
            .state
            .catalog
            .all()
            .max_by_key(|e| e.name.len())
            .map(|e| e.id.clone())
        {
            if let Some(slot) = rt
                .state
                .active
                .as_mut()
                .and_then(|a| a.blocks.first_mut())
                .and_then(|b| b.slots.first_mut())
            {
                slot.exercise_id = longest_id;
            }
        }
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 1_000) as u64));
        rt.frame(0.1);

        let rect_of = |rt: &Runtime<State>, key: &str| -> [f32; 4] {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("expected rect for key `{key}`"))
        };

        let log_rect = rect_of(&rt, "log_set_btn");
        let dock_rect = rect_of(&rt, "up_next_dock");

        // Open Up Next Queue bottom sheet
        tap(&mut rt, "up_next_dock", 0.2);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);

        let panel_rect = rect_of(&rt, "lookahead_sheet_panel");
        let btn_rect = rect_of(&rt, "complete_early_btn");
        let title_rect = rect_of(&rt, "complete_early_title");
        let sub_rect = rect_of(&rt, "complete_early_sub");

        // Bottom sheet must sit flush at the bottom of the viewport and cover both LOG SET and the dock
        assert!(
            ((panel_rect[1] + panel_rect[3]) - vh).abs() <= 1.0,
            "lookahead panel should sit flush at viewport bottom: panel={panel_rect:?}, vh={vh}"
        );
        assert!(
            panel_rect[1] <= log_rect[1] + 1.0,
            "lookahead panel should cover log_set_btn instead of sitting above it: panel={panel_rect:?}, log={log_rect:?}"
        );
        assert!(
            panel_rect[1] + panel_rect[3] >= dock_rect[1] + dock_rect[3] - 1.0,
            "lookahead panel should cover up_next_dock cleanly: panel={panel_rect:?}, dock={dock_rect:?}"
        );

        // Complete-early button text must never overflow horizontally outside its button or viewport
        assert!(
            btn_rect[0] >= 0.0 && btn_rect[0] + btn_rect[2] <= vw + 0.5,
            "complete_early_btn overflows viewport: btn={btn_rect:?}, vw={vw}"
        );
        assert!(
            title_rect[0] >= btn_rect[0] - 0.5 && title_rect[0] + title_rect[2] <= btn_rect[0] + btn_rect[2] + 0.5,
            "complete_early_title overflows button: title={title_rect:?}, btn={btn_rect:?}"
        );
        assert!(
            sub_rect[0] >= btn_rect[0] - 0.5 && sub_rect[0] + sub_rect[2] <= btn_rect[0] + btn_rect[2] + 0.5,
            "complete_early_sub overflows button: sub={sub_rect:?}, btn={btn_rect:?}"
        );

        // Up Next Queue no longer exposes a dedicated Alerts button; tapping dimmed backdrop dismisses Queue cleanly
        assert!(rt.find("lookahead_settings_btn").is_none());
        tap(&mut rt, "sheet_backdrop", 0.3);
        assert_eq!(rt.state.overlay, Overlay::None);

        // Rest Alerts & Keep Screen On remain accessible mid-workout via ← Today -> Settings and fit a 360dp viewport
        tap(&mut rt, "workout_back_today_btn", 0.35);
        assert_eq!(rt.state.screen, Screen::Today);
        tap(&mut rt, "sync_settings_btn", 0.4);
        assert_eq!(rt.state.overlay, Overlay::Settings);
        rt.wheel(180.0, 400.0, -1000.0);
        rt.frame(0.45);

        for key in [
            "alert_mode_sound_vibe",
            "alert_mode_vibe_only",
            "alert_mode_silent",
            "keep_screen_on_toggle",
        ] {
            let r = rect_of(&rt, key);
            assert!(
                r[0] >= 0.0 && r[0] + r[2] <= vw + 0.5,
                "{key} overflows narrow 360dp viewport: rect={r:?}"
            );
        }

        // Toggling Keep Screen On mid-workout in Settings takes effect on Resume
        tap_scrolled(&mut rt, "keep_screen_on_toggle", 0.5);
        assert!(!rt.state.keep_screen_on);
        tap(&mut rt, "overlay_close_btn", 0.55);
        tap(&mut rt, "resume_workout_btn", 0.6);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert!(!rt.state.keep_screen_on);
    }

    #[test]
    fn custom_weight_increments_work_across_all_adjustable_equipment_and_workout_stepper() {
        use crate::seed::GYM_LOC_ID;

        let base_ms: i64 = 1_798_500_000_000;
        let vw = 360.0f32;
        let vh = 800.0f32;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(State::new_in_memory(base_ms), view::view, (vw, vh), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        let rect_of = |rt: &Runtime<State>, key: &str| -> [f32; 4] {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("expected rect for key `{key}`"))
        };

        // Open Equipment Manager (starts on Home Gym: Dumbbells + Weighted Pull-Up Bar)
        tap(&mut rt, "equipment_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);

        // Open Dumbbells Typed Equipment Editor
        tap(&mut rt, "eq_edit_dumbbell_pair", 0.15);
        assert_eq!(
            rt.state.overlay,
            Overlay::EquipmentEditor {
                equipment_id: "dumbbell_pair".into()
            }
        );

        // Verify all FreeWeight increment chips fit inside a narrow 360dp viewport
        for key in [
            "inc_preset_dumbbell_pair_1",
            "inc_preset_dumbbell_pair_2_5",
            "inc_preset_dumbbell_pair_5",
            "inc_preset_dumbbell_pair_10",
            "inc_custom_dumbbell_pair",
        ] {
            let r = rect_of(&rt, key);
            assert!(
                r[0] >= 0.0 && r[0] + r[2] <= vw + 0.5,
                "{key} overflowed 360dp viewport: rect={r:?}"
            );
        }

        // 1. Preset increment on FreeWeight (Dumbbells): 5 -> 2.5 lb
        tap(&mut rt, "inc_preset_dumbbell_pair_2_5", 0.2);
        let db_after_preset = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .unwrap();
        assert_eq!(db_after_preset.constraint.weight_increment_lb(), Some(2.5));

        // Cap stepper now steps by the configured 2.5 lb increment (55 -> 52.5 -> 55)
        tap(&mut rt, "fw_max_dec", 0.25);
        let db_after_dec = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .unwrap();
        assert_eq!(db_after_dec.constraint.max_setting_lb(), Some(52.5));
        tap(&mut rt, "fw_max_inc", 0.3);

        // 2. Custom fractional increment (1.25 lb) via bottom sheet + invalid input validation
        tap(&mut rt, "inc_custom_dumbbell_pair", 0.35);
        assert_eq!(
            rt.state.overlay,
            Overlay::EditWeightIncrement {
                equipment_id: "dumbbell_pair".into()
            }
        );
        let panel_rect = rect_of(&rt, "edit_weight_increment_sheet_panel");
        assert!(
            ((panel_rect[1] + panel_rect[3]) - vh).abs() <= 1.0,
            "increment bottom sheet should sit flush at viewport bottom: panel={panel_rect:?}"
        );

        // Invalid input ("0") keeps overlay open and shows an error
        rt.state.increment_input = TextEdit::new("0");
        rt.frame(0.4);
        tap(&mut rt, "save_increment_btn", 0.45);
        assert!(matches!(rt.state.overlay, Overlay::EditWeightIncrement { .. }));
        assert!(rt.state.increment_error.is_some());

        // Valid custom decimal ("1.25") persists to SQLite and returns cleanly to EquipmentEditor
        rt.state.increment_input = TextEdit::new("1.25");
        rt.frame(0.5);
        tap(&mut rt, "save_increment_btn", 0.55);
        assert_eq!(
            rt.state.overlay,
            Overlay::EquipmentEditor {
                equipment_id: "dumbbell_pair".into()
            }
        );
        let db_custom = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .unwrap();
        assert_eq!(db_custom.constraint.weight_increment_lb(), Some(1.25));
        tap(&mut rt, "eq_editor_done_btn", 0.58);

        // 3. Weighted Station (Pull-Up Bar) custom added-weight increment (1.5 lb) & cap step
        tap(&mut rt, "eq_edit_pullup_bar", 0.6);
        tap(&mut rt, "inc_custom_pullup_bar", 0.65);
        assert_eq!(
            rt.state.overlay,
            Overlay::EditWeightIncrement {
                equipment_id: "pullup_bar".into()
            }
        );
        rt.state.increment_input = TextEdit::new("1.5");
        rt.frame(0.7);
        tap(&mut rt, "save_increment_btn", 0.75);
        assert_eq!(
            rt.state.overlay,
            Overlay::EquipmentEditor {
                equipment_id: "pullup_bar".into()
            }
        );
        tap(&mut rt, "station_max_inc", 0.8);
        let pullup_after = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "pullup_bar")
            .unwrap();
        assert_eq!(pullup_after.constraint.weight_increment_lb(), Some(1.5));
        assert_eq!(pullup_after.constraint.max_setting_lb(), Some(46.5));
        tap(&mut rt, "eq_editor_done_btn", 0.82);

        // 4. Switch to Commercial Gym to test PlateLoaded (Olympic Barbell) & SelectorizedStack (Cable Stack)
        tap(&mut rt, &format!("eq_loc_{GYM_LOC_ID}"), 0.85);
        assert_eq!(rt.state.active_location_id, GYM_LOC_ID);

        // PlateLoaded: custom 1.25 lb plate pair (0.625 lb per side micro-plates)
        tap(&mut rt, "eq_edit_olympic_barbell", 0.9);
        rt.wheel(180.0, 400.0, -260.0);
        rt.frame(0.92);
        tap(&mut rt, "inc_custom_olympic_barbell", 0.95);
        assert_eq!(
            rt.state.overlay,
            Overlay::EditWeightIncrement {
                equipment_id: "olympic_barbell".into()
            }
        );
        rt.state.increment_input = TextEdit::new("1.25");
        rt.frame(1.0);
        tap(&mut rt, "save_increment_btn", 1.05);
        let bb_after = rt
            .state
            .store
            .list_location_equipment(GYM_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "olympic_barbell")
            .unwrap();
        assert_eq!(bb_after.constraint.weight_increment_lb(), Some(1.25));
        tap(&mut rt, "eq_editor_done_btn", 1.08);

        // SelectorizedStack: scroll until eq_edit_cable_stack is visible, open editor, then scroll stack_pin_cable_stack
        for step_i in 0..8 {
            if let Some((_, y)) = rt.find("eq_edit_cable_stack") {
                if y >= 340.0 && y <= vh - 40.0 {
                    break;
                }
                let delta = if y > vh - 40.0 { -220.0 } else { 220.0 };
                rt.wheel(180.0, 500.0, delta);
                rt.frame(1.09 + step_i as f64 * 0.005);
            } else {
                rt.wheel(180.0, 500.0, -220.0);
                rt.frame(1.09 + step_i as f64 * 0.005);
            }
        }
        tap(&mut rt, "eq_edit_cable_stack", 1.1);
        for step_i in 0..8 {
            if let Some((_, y)) = rt.find("stack_pin_cable_stack") {
                if y >= 120.0 && y <= vh - 160.0 {
                    break;
                }
                let delta = if y > vh - 160.0 { -220.0 } else { 220.0 };
                rt.wheel(180.0, 400.0, delta);
                rt.frame(1.12 + step_i as f64 * 0.01);
            }
        }
        tap(&mut rt, "stack_pin_cable_stack", 1.2);
        assert_eq!(
            rt.state.overlay,
            Overlay::EditWeightIncrement {
                equipment_id: "cable_stack".into()
            }
        );
        rt.state.increment_input = TextEdit::new("12.5");
        rt.state.pin_input = TextEdit::new("2.5");
        rt.frame(1.25);
        tap(&mut rt, "save_increment_btn", 1.3);
        assert_eq!(
            rt.state.overlay,
            Overlay::EquipmentEditor {
                equipment_id: "cable_stack".into()
            }
        );
        let cable_after = rt
            .state
            .store
            .list_location_equipment(GYM_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "cable_stack")
            .unwrap();
        assert_eq!(cable_after.constraint.weight_increment_lb(), Some(12.5));
        if let EquipmentConstraint::SelectorizedStack { add_on_pin_lb, .. } = cable_after.constraint
        {
            assert_eq!(add_on_pin_lb, Some(2.5));
        } else {
            panic!("expected SelectorizedStack");
        }
        tap(&mut rt, "eq_editor_done_btn", 1.31);

        // 5. Switch back to Home Gym (1.25 lb DB step), start Push workout, verify workout stepper uses exact 1.25 lb step!
        tap(&mut rt, &format!("eq_loc_{HOME_LOC_ID}"), 1.3);
        tap(&mut rt, "eq_back_btn", 1.35);
        assert_eq!(rt.state.screen, Screen::Today);

        rt.state.set_split(SplitKind::Push, base_ms, &mut Tx::default());
        rt.frame(1.4);
        tap(&mut rt, "start_workout_btn", 1.45);
        if rt.state.screen == Screen::Warmup {
            tap(&mut rt, "skip_warmup_btn", 1.5);
        }
        assert_eq!(rt.state.screen, Screen::Workout);
        let initial_w = rt.state.active.as_ref().unwrap().input_weight_lb;
        assert!(
            initial_w >= 10.0,
            "expected loaded dumbbell exercise, got {initial_w}"
        );

        // Decrement steps cleanly by custom 1.25 lb (NOT clamped to 2.5 lb!)
        tap(&mut rt, "weight_dec", 1.55);
        let after_dec1 = rt.state.active.as_ref().unwrap().input_weight_lb;
        assert!(
            (after_dec1 - (initial_w - 1.25)).abs() < 0.01,
            "expected {} after 1.25 lb decrement from {initial_w}, got {after_dec1}",
            initial_w - 1.25
        );
        tap(&mut rt, "weight_dec", 1.6);
        let after_dec2 = rt.state.active.as_ref().unwrap().input_weight_lb;
        assert!(
            (after_dec2 - (initial_w - 2.5)).abs() < 0.01,
            "expected {} after second 1.25 lb decrement from {initial_w}, got {after_dec2}",
            initial_w - 2.5
        );
        tap(&mut rt, "weight_inc", 1.65);
        let after_inc = rt.state.active.as_ref().unwrap().input_weight_lb;
        assert!(
            (after_inc - (initial_w - 1.25)).abs() < 0.01,
            "expected {} after 1.25 lb increment, got {after_inc}",
            initial_w - 1.25
        );
        assert_eq!(format_lb(53.75), "53.75");
        assert_eq!(format_lb(52.5), "52.5");
        assert_eq!(format_lb(55.0), "55");
    }

    #[test]
    fn custom_exercise_persists_merges_and_participates_in_recovery_caps_planning_swaps_and_openset() {
        use anyset_domain::{EquipmentConstraint, LocationEquipment, MuscleContribution};

        let now_sec: i64 = 1_798_500_000;
        let mut store = LocalStore::open_in_memory("custom-ex-test").unwrap();
        let custom = ExerciseSpec {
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
            extra_equipment: Vec::new(),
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
            cap_escalation_chain: Vec::new(),
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 1.0,
            warmup_eligible: true,
            instructions: vec!["Control 3s eccentric.".into()],
            tips: Vec::new(),
            image_start: None,
            image_peak: None,
        };
        store.upsert_custom_exercise(&custom, now_sec).unwrap();

        let mut catalog = load_catalog();
        catalog.merge_custom_exercises(store.list_custom_exercises().unwrap());
        assert!(catalog.is_custom("custom-pendulum-squat"));

        let eq = vec![LocationEquipment {
            location_id: "loc-gym".into(),
            equipment_id: "leg_press".into(),
            available: true,
            constraint: EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 90.0,
                max_total_lb: Some(200.0),
                smallest_plate_pair_lb: 10.0,
                plate_pairs: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: now_sec,
        }];

        // Logged set credits Quads (1.0) and Glutes (0.5) in recovery
        let set = WorkoutSet {
            id: "set-custom-1".into(),
            block_id: "blk-custom-1".into(),
            exercise_id: "custom-pendulum-squat".into(),
            set_index: 1,
            set_kind: SetKind::Working,
            target_weight_lb: Some(180.0),
            target_reps_min: Some(8),
            target_reps_max: Some(12),
            target_rir: Some(2.0),
            actual_weight_lb: Some(180.0),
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
            completed_at: Some(now_sec - 3600),
        };
        let recovery = compute_recovery(&catalog, &[], &[set.clone()], now_sec, 0);
        let quads_sets = recovery
            .muscles
            .get(&MuscleGroup::Quads)
            .map(|m| m.weekly_effective_sets)
            .unwrap_or(0.0);
        let glutes_sets = recovery
            .muscles
            .get(&MuscleGroup::Glutes)
            .map(|m| m.weekly_effective_sets)
            .unwrap_or(0.0);
        assert!(
            (quads_sets - 1.0).abs() < 0.01 && (glutes_sets - 0.5).abs() < 0.01,
            "expected Quads=1.0 and Glutes=0.5, got {quads_sets} / {glutes_sets}"
        );

        // Prescription respects equipment cap
        let prescribed = prescribe_exercise(&catalog, &custom, &eq, 320.0, 2.0);
        assert!(
            prescribed.display_setting_lb <= 200.0 + 1e-3,
            "expected prescribed load <= 200 lb cap, got {}",
            prescribed.display_setting_lb
        );
        assert!(prescribed.cap_adaptation.is_some());

        // Planning & swap ranking include the custom exercise
        let empty_prefs = HashMap::new();
        let mut plan_cat = ExerciseCatalog::from_specs(vec![]);
        plan_cat.merge_custom_exercises(store.list_custom_exercises().unwrap());
        let planned = plan_workout(
            &plan_cat,
            &PlanRequest {
                location_equipment: &eq,
                history: &[],
                recovery: &recovery,
                target_duration_min: 45,
                split_override: Some(SplitKind::Lower),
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
                now_epoch_sec: now_sec,
                training_profile: TrainingProfile::default(),
            },
        );
        assert!(
            planned
                .blocks
                .iter()
                .flat_map(|b| &b.exercises)
                .any(|e| e.exercise_id == "custom-pendulum-squat"),
            "custom exercise should be picked by plan_workout when equipment matches"
        );

        let anchor = catalog
            .by_pattern(MovementPattern::Squat)
            .into_iter()
            .find(|e| {
                e.id != "custom-pendulum-squat"
                    && e.primary_muscles().collect::<Vec<_>>() == vec![MuscleGroup::Quads]
            })
            .cloned()
            .expect("built-in quad-primary squat exercise exists");
        let swaps = rank_similar_swaps(
            &catalog,
            &anchor,
            false,
            &eq,
            &[],
            2.0,
            &empty_prefs,
            now_sec,
            false,
            100,
        );
        assert!(
            swaps.iter().any(|c| c.exercise_id == "custom-pendulum-squat"),
            "custom pendulum squat should appear as a squat swap candidate"
        );

        // Lossless OpenSet v1 JSON export
        let block = ExerciseBlock {
            id: "blk-custom-1".into(),
            session_id: "sess-custom-1".into(),
            block_order: 0,
            execution_mode: ExecutionMode::Sequential,
            group_label: None,
            group_slot: None,
            transition_sec: None,
            planned_exercise_id: "custom-pendulum-squat".into(),
            cap_adaptation: prescribed.cap_adaptation.clone(),
            tempo_cue: None,
            burst_target_count: None,
            block_time_cap_sec: None,
            rest_between_sets_sec: 90,
            intra_set_rest_sec: None,
        };
        let doc = export_workout("sess-custom-1", "Lower", Some("loc-gym"), &[block], &[set]);
        let json = serde_json::to_string(&doc).expect("serialize OpenSet v1 doc");
        assert!(json.contains("custom-pendulum-squat"));
        let (imp_blocks, imp_sets) =
            import_workout_json(&json).expect("re-import OpenSet v1 doc");
        assert_eq!(imp_blocks[0].planned_exercise_id, "custom-pendulum-squat");
        assert_eq!(imp_sets[0].exercise_id, "custom-pendulum-squat");
    }

    #[test]
    fn catalog_browser_search_filters_and_custom_exercise_crud_work_end_to_end() {
        let base_ms: i64 = 1_798_500_000_000;
        let vw = 360.0f32;
        let vh = 800.0f32;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(State::new_in_memory(base_ms), view::view, (vw, vh), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        let rect_of = |rt: &Runtime<State>, key: &str| -> [f32; 4] {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("expected rect for key `{key}`"))
        };

        // 1. Today has no competing Catalog button; Exercise Library opens from History ("Exercises")
        assert!(
            rt.find("today_catalog_btn").is_none(),
            "Catalog button must not appear on Today launchpad"
        );
        tap(&mut rt, "history_btn", 0.05);
        assert_eq!(rt.state.overlay, Overlay::History);
        tap(&mut rt, "history_catalog_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::ExerciseCatalog);

        // Narrow 360dp check: all 5 category chips & top filter row fit with zero overflow
        for key in [
            "catalog_new_custom_btn",
            "catalog_avail_toggle",
            "catalog_filters_toggle",
            "catalog_cat_all",
            "catalog_cat_strength",
            "catalog_cat_plyo",
            "catalog_cat_cardio",
            "catalog_cat_stretch",
        ] {
            let r = rect_of(&rt, key);
            assert!(
                r[0] >= 0.0 && r[0] + r[2] <= vw + 0.5,
                "{key} overflowed 360dp viewport: rect={r:?}"
            );
        }

        // 2. Search "bench", toggle Available Here, open Info, return to Catalog
        rt.state.catalog_search = TextEdit::new("bench");
        rt.frame(0.2);
        let all_bench = rt.state.filtered_catalog_ids();
        assert!(!all_bench.is_empty());

        tap(&mut rt, "catalog_avail_toggle", 0.3);
        assert!(rt.state.catalog_available_only);
        let avail_bench = rt.state.filtered_catalog_ids();
        assert!(avail_bench.len() <= all_bench.len());
        let first_id = avail_bench[0].clone();

        tap(&mut rt, &format!("catalog_ex_{first_id}"), 0.4);
        assert!(matches!(
            rt.state.overlay,
            Overlay::Info {
                return_to: InfoReturn::Catalog,
                ..
            }
        ));
        tap(&mut rt, "overlay_close_btn", 0.5);
        assert_eq!(rt.state.overlay, Overlay::ExerciseCatalog);

        // 3. Create custom exercise with validation check first
        tap(&mut rt, "catalog_new_custom_btn", 0.6);
        assert_eq!(
            rt.state.overlay,
            Overlay::CustomExerciseEditor {
                editing_id: None,
                return_to: CustomEditorReturn::Catalog,
            }
        );
        // Silent save blocked with visible error
        tap(&mut rt, "custom_ex_save_btn", 0.7);
        assert!(rt.state.custom_ex_error.is_some());
        assert!(rt.find("custom_ex_error").is_some());

        let scroll_and_tap = |rt: &mut Runtime<State>, key: &str, t_sec: f64| {
            for step in 0..20 {
                let r = rect_of(rt, key);
                let cy = r[1] + r[3] * 0.5;
                if cy >= 100.0 && cy <= vh - 120.0 {
                    break;
                }
                let delta = if cy > vh - 120.0 { -220.0 } else { 220.0 };
                rt.wheel(vw * 0.5, vh * 0.45, delta);
                rt.frame(t_sec + (step as f64) * 0.001);
            }
            tap(rt, key, t_sec + 0.03);
        };

        // Fill out Pendulum Squat
        rt.state.custom_ex_name = TextEdit::new("Pendulum Squat");
        rt.frame(0.75);
        scroll_and_tap(&mut rt, "custom_ex_pat_squat", 0.8);
        scroll_and_tap(&mut rt, "custom_ex_primary_quads", 0.85);
        scroll_and_tap(&mut rt, "custom_ex_eq_leg_press", 0.9);
        scroll_and_tap(&mut rt, "custom_ex_load_total", 0.95);
        tap(&mut rt, "custom_ex_save_btn", 1.0);

        assert_eq!(rt.state.overlay, Overlay::ExerciseCatalog);
        assert!(rt.state.catalog.is_custom("custom-pendulum-squat"));
        assert_eq!(rt.state.store.list_custom_exercises().unwrap().len(), 1);

        // Reset filter so Pendulum Squat is visible even at Home Gym (no leg press)
        tap(&mut rt, "catalog_avail_toggle", 1.05);
        tap(&mut rt, "catalog_search_clear", 1.1);
        assert!(rt.find("catalog_ex_custom-pendulum-squat").is_some());

        // 4. Open Info -> Edit Custom Exercise -> Delete with confirmation
        tap(&mut rt, "catalog_ex_custom-pendulum-squat", 1.15);
        assert!(rt.find("info_edit_custom_btn").is_some());
        tap(&mut rt, "info_edit_custom_btn", 1.2);
        assert_eq!(
            rt.state.overlay,
            Overlay::CustomExerciseEditor {
                editing_id: Some("custom-pendulum-squat".into()),
                return_to: CustomEditorReturn::Catalog,
            }
        );
        rt.state.custom_ex_name = TextEdit::new("Pendulum Squat Deep");
        rt.frame(1.25);
        tap(&mut rt, "custom_ex_save_btn", 1.3);
        assert_eq!(
            rt.state.catalog.get("custom-pendulum-squat").unwrap().name,
            "Pendulum Squat Deep"
        );

        tap(&mut rt, "catalog_ex_custom-pendulum-squat", 1.35);
        tap(&mut rt, "info_edit_custom_btn", 1.4);
        tap(&mut rt, "custom_ex_delete_btn", 1.45);
        assert!(matches!(
            rt.state.overlay,
            Overlay::ConfirmDeleteCustomExercise { .. }
        ));
        tap(&mut rt, "confirm_delete_custom_yes", 1.5);
        assert_eq!(rt.state.overlay, Overlay::ExerciseCatalog);
        assert!(!rt.state.catalog.is_custom("custom-pendulum-squat"));
        assert!(rt.state.store.list_custom_exercises().unwrap().is_empty());

        // 5. Verify Settings entry point opens Exercise Library, and + Add Exercise -> + Custom returns to picker
        tap(&mut rt, "overlay_close_btn", 1.55);
        assert_eq!(rt.state.overlay, Overlay::None);
        tap(&mut rt, "sync_settings_btn", 1.6);
        assert_eq!(rt.state.overlay, Overlay::Settings);
        scroll_and_tap(&mut rt, "settings_catalog_btn", 1.65);
        assert_eq!(rt.state.overlay, Overlay::ExerciseCatalog);
        tap(&mut rt, "overlay_close_btn", 1.7);
        assert_eq!(rt.state.overlay, Overlay::None);

        // Open + Add Exercise to Plan -> open Info on a row (returns to picker) -> + Custom (returns to picker)
        scroll_and_tap(&mut rt, "today_add_exercise_btn", 1.75);
        assert_eq!(
            rt.state.overlay,
            Overlay::AddExercisePicker {
                target: AddExerciseTarget::TodayPlan
            }
        );
        let r_custom = rect_of(&rt, "add_ex_new_custom_btn");
        assert!(
            r_custom[0] >= 0.0 && r_custom[0] + r_custom[2] <= vw + 0.5,
            "add_ex_new_custom_btn overflowed 360dp viewport: {r_custom:?}"
        );
        let first_pick_id = rt.state.filtered_add_exercise_candidates(1)[0].0.id.clone();
        tap(&mut rt, &format!("add_ex_info_{first_pick_id}"), 1.8);
        assert!(matches!(
            rt.state.overlay,
            Overlay::Info {
                return_to: InfoReturn::AddExercise(AddExerciseTarget::TodayPlan),
                ..
            }
        ));
        tap(&mut rt, "overlay_close_btn", 1.85);
        assert_eq!(
            rt.state.overlay,
            Overlay::AddExercisePicker {
                target: AddExerciseTarget::TodayPlan
            }
        );

        rt.state.add_exercise_search = TextEdit::new("Belt Squat");
        rt.frame(1.9);
        tap(&mut rt, "add_ex_new_custom_btn", 1.95);
        assert_eq!(
            rt.state.overlay,
            Overlay::CustomExerciseEditor {
                editing_id: None,
                return_to: CustomEditorReturn::AddExercise(AddExerciseTarget::TodayPlan),
            }
        );
        assert_eq!(rt.state.custom_ex_name.text, "Belt Squat");
        scroll_and_tap(&mut rt, "custom_ex_pat_squat", 2.0);
        scroll_and_tap(&mut rt, "custom_ex_primary_quads", 2.05);
        tap(&mut rt, "custom_ex_save_btn", 2.1);
        assert_eq!(
            rt.state.overlay,
            Overlay::AddExercisePicker {
                target: AddExerciseTarget::TodayPlan
            }
        );
        assert!(rt.find("add_ex_pick_custom-belt-squat").is_some());
    }

    #[test]
    fn emom_countdown_fires_rollover_alert_and_logs_minute_sets() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let mut st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));
        st.openset_import_input = TextEdit::new(
            r#"{"openset_version":"1.0","type":"workout","id":"test-emom","name":"3-Min EMOM","blocks":[{"id":"b1","execution_mode":"EMOM","rest_sec":0,"time_cap_sec":180,"sets":[{"id":"s1","exercise_id":"burpees","set_kind":"station","dimensions":["duration","rpe"],"duration_sec":40.0,"rpe":8.0}]}]}"#,
        );
        st.import_and_start_openset(base_ms, &mut Tx::default());
        assert_eq!(st.screen, Screen::Workout);
        assert_eq!(st.active.as_ref().unwrap().blocks[0].block_time_cap_sec, Some(180));
        assert_eq!(st.active.as_ref().unwrap().blocks[0].total_rounds, 3);
        recorder.take_calls();

        // Advance to 61s -> rollover fires ShortPause alert and increments minute to 2 of 3
        assert!(st.poll_timers(base_ms + 61_000, &mut Tx::default()));
        assert_eq!(st.active.as_ref().unwrap().emom_last_rollover_min, 1);
        assert_eq!(st.active.as_ref().unwrap().blocks[0].current_round, 2);
        let calls = recorder.take_calls();
        assert!(calls.iter().any(|c| matches!(
            c,
            RecordedPlatformCall::PlayAlert {
                kind: TimerKind::ShortPause,
                ..
            }
        )));

        // Re-polling in same minute does NOT re-fire alert
        assert!(!st.poll_timers(base_ms + 70_000, &mut Tx::default()));

        // Logging minute 2 does NOT reset station_started_at_ms or enter LongRest
        let mut rt = Runtime::new(
            st,
            view::view,
            (412.0, 915.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 70_000) as u64));
        rt.frame(0.0);
        tap(&mut rt, "log_set_btn", 0.1);
        let active = rt.state.active.as_ref().unwrap();
        assert_eq!(active.phase, WorkoutPhase::ActiveSet);
        assert_eq!(active.station_started_at_ms, base_ms);
        assert_eq!(active.blocks[0].logged_sets.len(), 1);
        assert_eq!(active.blocks[0].logged_sets[0].set_number, 1);
    }

    #[test]
    fn amrap_logs_rounds_without_resetting_clock_and_alerts_at_zero() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let mut st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));
        st.openset_import_input = TextEdit::new(
            r#"{"openset_version":"1.0","type":"workout","id":"test-amrap","name":"2-Min AMRAP","blocks":[{"id":"b1","execution_mode":"AMRAP","rest_sec":0,"time_cap_sec":120,"sets":[{"id":"s1","exercise_id":"burpees","set_kind":"station","dimensions":["duration"],"duration_sec":30.0}]}]}"#,
        );
        st.import_and_start_openset(base_ms, &mut Tx::default());
        recorder.take_calls();

        let mut rt = Runtime::new(
            st,
            view::view,
            (412.0, 915.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 25_000) as u64));
        rt.frame(0.0);
        // Log round 1 at +25s
        tap(&mut rt, "log_set_btn", 0.1);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(rt.state.active.as_ref().unwrap().station_started_at_ms, base_ms);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].logged_sets.len(), 1);

        // Log round 2 after >600ms CTA lock at +55s
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 55_000) as u64));
        rt.frame(0.85);
        tap(&mut rt, "log_set_btn", 0.9);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(rt.state.active.as_ref().unwrap().station_started_at_ms, base_ms);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].logged_sets.len(), 2);

        // Advance past 120s cap -> fires LongRest completion alert once
        assert!(rt.state.poll_timers(base_ms + 121_000, &mut Tx::default()));
        assert!(rt.state.active.as_ref().unwrap().amrap_cap_alert_fired);
        assert!(recorder.take_calls().iter().any(|c| matches!(
            c,
            RecordedPlatformCall::PlayAlert {
                kind: TimerKind::LongRest,
                ..
            }
        )));

        // Tapping CTA after cap finishes AMRAP without adding a phantom 3rd round
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 122_000) as u64));
        rt.frame(2.0);
        tap(&mut rt, "log_set_btn", 2.1);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].logged_sets.len(), 2);
        assert!(rt.state.active.as_ref().unwrap().blocks[0].completed);
    }

    #[test]
    fn sled_push_exposes_both_load_and_distance_and_erg_logs_watts_and_calories() {
        let base_ms: i64 = 1_798_500_000_000;
        let mut st = State::new_in_memory(base_ms);
        st.select_location(crate::seed::GYM_LOC_ID, base_ms, &mut Tx::default());
        st.openset_import_input = TextEdit::new(
            r#"{"openset_version":"1.0","type":"workout","id":"sled-and-erg","name":"Sled + RowErg","blocks":[{"id":"b1","execution_mode":"FOR_TIME","rest_sec":60,"sets":[{"id":"st-1","exercise_id":"sled-push","set_kind":"station","dimensions":["load","distance","duration","rpe"],"load_lb":335.0,"distance_m":50.0,"duration_sec":80.0,"rpe":8.5}]},{"id":"b2","execution_mode":"INTERVAL","rest_sec":60,"sets":[{"id":"erg-1","exercise_id":"rowing-machine","set_kind":"interval","dimensions":["distance","duration"],"distance_m":1000.0,"duration_sec":60.0},{"id":"erg-2","exercise_id":"rowing-machine","set_kind":"interval","dimensions":["distance","duration"],"distance_m":1000.0,"duration_sec":60.0}]}]}"#,
        );
        st.import_and_start_openset(base_ms, &mut Tx::default());

        let mut rt = Runtime::new(
            st,
            view::view,
            (412.0, 915.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 45_000) as u64));
        rt.frame(0.0);

        // Sled Push exposes prescribed Target RPE badge + simultaneous load (weight_inc) & distance (dist_inc)
        assert!(rt.find("cond_target_rpe").is_some());
        assert!(rt.find("rpe_inc").is_none());
        assert!(rt.find("weight_inc").is_some());
        assert!(rt.find("dist_inc").is_some());

        let initial_sled_lb = rt.state.active.as_ref().unwrap().input_weight_lb;
        tap(&mut rt, "weight_inc", 0.1);
        tap(&mut rt, "dist_inc", 0.2);
        let updated_sled_lb = rt.state.active.as_ref().unwrap().input_weight_lb;
        assert!(updated_sled_lb > initial_sled_lb);
        assert_eq!(rt.state.active.as_ref().unwrap().input_distance_m, 60.0);

        tap(&mut rt, "log_set_btn", 0.3);
        let sess_id = rt.state.active.as_ref().unwrap().session_id.clone();
        let sled_blk_id = rt.state.active.as_ref().unwrap().blocks[0].block_id.clone();
        let stored_sled_sets = rt.state.store.list_sets_for_block(&sled_blk_id).unwrap();
        assert_eq!(stored_sled_sets.len(), 1);
        assert_eq!(stored_sled_sets[0].actual_weight_lb, Some(updated_sled_lb));
        assert_eq!(stored_sled_sets[0].actual_distance_m, Some(60.0));

        // Advanced to RowErg INTERVAL block -> toggle Power (W) and Calories, log set
        assert_eq!(
            rt.state.active.as_ref().unwrap().blocks[1].execution_mode,
            ExecutionMode::Interval
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 75_000) as u64));
        rt.frame(1.0);
        tap(&mut rt, "erg_axis_watts", 1.1);
        tap(&mut rt, "watts_inc", 1.2);
        tap(&mut rt, "watts_inc", 1.3);
        tap(&mut rt, "erg_axis_calories", 1.4);
        tap(&mut rt, "cal_inc", 1.5);
        tap(&mut rt, "cal_inc", 1.6);
        tap(&mut rt, "log_set_btn", 1.7);

        let erg_blk_id = rt.state.active.as_ref().unwrap().blocks[1].block_id.clone();
        let stored_erg_sets = rt.state.store.list_sets_for_block(&erg_blk_id).unwrap();
        assert_eq!(stored_erg_sets.len(), 1);
        assert_eq!(stored_erg_sets[0].set_kind, SetKind::Interval);
        assert_eq!(stored_erg_sets[0].actual_watts, Some(20.0));
        assert_eq!(stored_erg_sets[0].actual_calories, Some(10.0));
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);

        // During Interval Rest, post-effort RPE adjustment replaces RIR and persists actual_rpe to SQLite
        assert!(rt.find("rpe_set_9").is_some());
        assert!(rt.find("rir_set_2").is_none());
        tap(&mut rt, "rpe_set_9", 1.8);
        let stored_erg_sets = rt.state.store.list_sets_for_block(&erg_blk_id).unwrap();
        assert_eq!(stored_erg_sets[0].actual_rpe, Some(9.0));
        assert_eq!(
            rt.state.active.as_ref().unwrap().blocks[1].logged_sets[0].rpe,
            Some(9.0)
        );

        // Verify OpenSet v1 export contains watts and calories
        let all_blocks = rt.state.store.list_exercise_blocks(&sess_id).unwrap();
        let mut all_sets = stored_sled_sets;
        all_sets.extend(stored_erg_sets);
        let doc = anyset_openset::export_workout(&sess_id, "Sled + RowErg", None, &all_blocks, &all_sets);
        let json = serde_json::to_string(&doc).unwrap();
        assert!(json.contains("\"watts\":20.0"), "expected watts in OpenSet JSON: {json}");
        assert!(json.contains("\"calories\":10.0"), "expected calories in OpenSet JSON: {json}");
    }

    #[test]
    fn wall_ball_loaded_reps_conditioning_persists_load_and_reps() {
        let base_ms: i64 = 1_798_500_000_000;
        let mut st = State::new_in_memory(base_ms);
        st.select_location(crate::seed::GYM_LOC_ID, base_ms, &mut Tx::default());
        st.openset_import_input = TextEdit::new(
            r#"{"openset_version":"1.0","type":"workout","id":"wall-ball-emom","name":"Wall Ball EMOM","blocks":[{"id":"b1","execution_mode":"EMOM","rest_sec":0,"time_cap_sec":180,"sets":[{"id":"wb-1","exercise_id":"wall-ball","set_kind":"station","dimensions":["load","reps","duration","rpe"],"load_lb":14.0,"reps":15,"duration_sec":40.0,"rpe":8.0}]}]}"#,
        );
        st.import_and_start_openset(base_ms, &mut Tx::default());

        let mut rt = Runtime::new(
            st,
            view::view,
            (412.0, 915.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 35_000) as u64));
        rt.frame(0.0);

        // Wall Ball exposes BOTH load (weight_inc) and reps (reps_inc) simultaneously
        assert!(rt.find("weight_inc").is_some());
        assert!(rt.find("reps_inc").is_some());
        assert!(rt.find("dist_inc").is_none());

        tap(&mut rt, "weight_inc", 0.1);
        tap(&mut rt, "reps_inc", 0.2);
        tap(&mut rt, "log_set_btn", 0.3);

        let wb_blk_id = rt.state.active.as_ref().unwrap().blocks[0].block_id.clone();
        let stored_sets = rt.state.store.list_sets_for_block(&wb_blk_id).unwrap();
        assert_eq!(stored_sets.len(), 1);
        assert_eq!(stored_sets[0].actual_weight_lb, Some(20.0));
        assert_eq!(stored_sets[0].actual_reps, Some(16));
    }

    #[test]
    fn typed_equipment_editors_persist_all_five_variants_and_update_preview() {
        use crate::seed::GYM_LOC_ID;

        let base_ms: i64 = 1_798_500_000_000;
        let vw = 360.0f32;
        let vh = 800.0f32;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(State::new_in_memory(base_ms), view::view, (vw, vh), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        tap(&mut rt, "equipment_btn", 0.05);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);

        // 1. FreeWeight -> Discrete Weight List, add 53 lb, verify SQLite & preview
        tap(&mut rt, "eq_edit_dumbbell_pair", 0.1);
        tap(&mut rt, "fw_mode_discrete", 0.15);
        assert!(rt.find("eq_live_preview").is_some());
        rt.wheel(180.0, 400.0, -240.0);
        rt.frame(0.18);
        rt.state.eq_discrete_input = TextEdit::new("53");
        rt.frame(0.2);
        tap(&mut rt, "fw_discrete_add_btn", 0.25);
        let db = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .unwrap();
        if let EquipmentConstraint::FreeWeight { discrete_lb: Some(list), .. } = db.constraint {
            assert!(list.iter().any(|&w| (w - 53.0).abs() < 0.01));
        } else {
            panic!("expected discrete FreeWeight list");
        }
        tap(&mut rt, "eq_editor_done_btn", 0.3);

        // 2. PlateLoaded -> bar_preset_35 + toggle plate inventory & increment 45 lb pair
        tap(&mut rt, &format!("eq_loc_{GYM_LOC_ID}"), 0.35);
        tap(&mut rt, "eq_edit_olympic_barbell", 0.4);
        tap(&mut rt, "bar_preset_35", 0.45);
        rt.wheel(180.0, 400.0, -320.0);
        rt.frame(0.48);
        tap(&mut rt, "plate_inv_toggle", 0.5);
        assert!(rt.state.eq_show_plate_inventory);
        rt.wheel(180.0, 400.0, -260.0);
        rt.frame(0.52);
        tap(&mut rt, "plate_pair_inc_45", 0.55);
        let bb = rt
            .state
            .store
            .list_location_equipment(GYM_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "olympic_barbell")
            .unwrap();
        if let EquipmentConstraint::PlateLoaded {
            bar_weight_lb,
            plate_pairs: Some(pairs),
            ..
        } = bb.constraint
        {
            assert_eq!(bar_weight_lb, 35.0);
            assert!(pairs.iter().any(|(w, c)| (*w - 45.0).abs() < 0.01 && *c == 5));
        } else {
            panic!("expected PlateLoaded with plate_pairs");
        }
        tap(&mut rt, "eq_editor_done_btn", 0.6);

        // 3. SelectorizedStack -> min_lb, pin_7_5, pulley_2_1
        tap(&mut rt, "eq_edit_cable_stack", 0.65);
        tap(&mut rt, "stack_min_inc", 0.7);
        for _ in 0..6 {
            if let Some((_, y)) = rt.find("pin_7_5") {
                if y >= 120.0 && y <= vh - 160.0 {
                    break;
                }
                rt.wheel(180.0, 400.0, -220.0);
                rt.frame(0.72);
            }
        }
        tap(&mut rt, "pin_7_5", 0.75);
        for _ in 0..4 {
            if let Some((_, y)) = rt.find("pulley_1_1") {
                if y >= 120.0 && y <= vh - 160.0 {
                    break;
                }
                rt.wheel(180.0, 400.0, -180.0);
                rt.frame(0.77);
            }
        }
        tap(&mut rt, "pulley_1_1", 0.8);
        tap(&mut rt, "pulley_2_1", 0.85);
        let cable = rt
            .state
            .store
            .list_location_equipment(GYM_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "cable_stack")
            .unwrap();
        if let EquipmentConstraint::SelectorizedStack {
            min_lb,
            add_on_pin_lb,
            pulley_ratio,
            ..
        } = cable.constraint
        {
            assert_eq!(min_lb, 20.0);
            assert_eq!(add_on_pin_lb, Some(7.5));
            assert_eq!(pulley_ratio, anyset_domain::PulleyRatio::TwoToOne);
        } else {
            panic!("expected SelectorizedStack");
        }
        tap(&mut rt, "eq_editor_done_btn", 0.9);

        // 4. ResistanceBands -> expand band, edit rating + pair + labeled color + all 3 BandUses
        tap(&mut rt, &format!("eq_loc_{HOME_LOC_ID}"), 0.95);
        tap(&mut rt, "eq_edit_resistance_bands", 1.0);
        let first_band_id = rt
            .state
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == "resistance_bands")
            .and_then(|e| match &e.constraint {
                EquipmentConstraint::ResistanceBands { bands, .. } => {
                    bands.first().map(|b| b.id.clone())
                }
                _ => None,
            })
            .expect("seed bands present");
        tap(&mut rt, &format!("band_expand_{first_band_id}"), 1.05);
        tap(&mut rt, "band_eff_inc", 1.1);
        for _ in 0..6 {
            if let Some((_, y)) = rt.find("band_color_red") {
                if y >= 120.0 && y <= vh - 160.0 {
                    break;
                }
                rt.wheel(180.0, 400.0, -220.0);
                rt.frame(1.12);
            }
        }
        tap(&mut rt, "band_color_red", 1.2);
        for key in ["band_use_standalone", "band_use_assistance", "band_use_cap_boost"] {
            for _ in 0..8 {
                if let Some((_, y)) = rt.find(key) {
                    if y >= 120.0 && y <= vh - 160.0 {
                        break;
                    }
                    rt.wheel(180.0, 400.0, -220.0);
                    rt.frame(1.25);
                }
            }
            tap(&mut rt, key, 1.3);
        }
        let bands_after = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "resistance_bands")
            .unwrap();
        if let EquipmentConstraint::ResistanceBands { bands, uses, .. } = bands_after.constraint {
            let b = bands.iter().find(|b| b.id == first_band_id).unwrap();
            assert_eq!(b.effective_lb, 20.0);
            assert_eq!(b.color_tag.as_deref(), Some("Red"));
            assert!(!uses.standalone);
            assert!(!uses.assistance);
            assert!(!uses.cap_boost);
        } else {
            panic!("expected ResistanceBands");
        }
        tap(&mut rt, "eq_editor_done_btn", 1.35);

        // 5. Station -> toggle supports_added_weight off & back on, adjust max_added_weight_lb
        tap(&mut rt, "eq_edit_pullup_bar", 1.4);
        tap(&mut rt, "station_added_toggle", 1.45);
        let pu_off = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "pullup_bar")
            .unwrap();
        if let EquipmentConstraint::Station { supports_added_weight, .. } = pu_off.constraint {
            assert!(!supports_added_weight);
        } else {
            panic!("expected Station");
        }
        tap(&mut rt, "station_added_toggle", 1.5);
        tap(&mut rt, "station_max_inc", 1.55);
        let pu_on = rt
            .state
            .store
            .list_location_equipment(HOME_LOC_ID)
            .unwrap()
            .into_iter()
            .find(|e| e.equipment_id == "pullup_bar")
            .unwrap();
        if let EquipmentConstraint::Station {
            supports_added_weight,
            max_added_weight_lb,
            ..
        } = pu_on.constraint
        {
            assert!(supports_added_weight);
            assert_eq!(max_added_weight_lb, Some(50.0));
        } else {
            panic!("expected Station");
        }
        tap(&mut rt, "eq_editor_done_btn", 1.6);
        assert_eq!(rt.state.overlay, Overlay::None);
    }

    #[test]
    fn active_workout_survives_process_kill_with_logged_sets_swap_and_rest_timer() {
        let base_ms: i64 = 1_798_600_000_000;
        let tmp_db = std::env::temp_dir().join(format!("anyset_pr24_recover_{}.sqlite", Uuid::now_v7()));
        let _ = std::fs::remove_file(&tmp_db);
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };

        let (session_id, block_id, original_ex, swapped_ex) = {
            let store = LocalStore::open(&tmp_db, "test-kill").expect("open temp sqlite");
            let state = State::from_store_with_label_and_platform(
                load_catalog(),
                store,
                base_ms,
                "Temp crash recovery test".into(),
                default_platform_bridge(),
            );
            let mut rt = Runtime::new(state, view::view, (412.0, 915.0), env);
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
            rt.frame(0.0);

            rt.wheel(206.0, 400.0, -300.0);
            rt.frame(0.05);
            tap(&mut rt, "split_push", 0.1);
            tap(&mut rt, "start_workout_btn", 0.2);
            if rt.state.screen == Screen::Warmup {
                tap(&mut rt, "skip_warmup_btn", 0.3);
            }
            assert_eq!(rt.state.screen, Screen::Workout);

            // Log Set 1 -> enters Long Rest
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 2_000) as u64));
            rt.frame(0.4);
            tap(&mut rt, "log_set_btn", 0.5);
            let active = rt.state.active.as_ref().unwrap();
            assert_eq!(active.phase, WorkoutPhase::LongRest);
            assert_eq!(active.all_session_sets.len(), 1);
            let sess_id = active.session_id.clone();
            let blk_id = active.blocks[0].block_id.clone();
            let orig_ex = active.blocks[0].slots[0].exercise_id.clone();

            // Perform a mid-workout swap and normalize rest duration to 120s
            let swap_cands = rt.state.swap_candidates(0, 0);
            let target_swap = swap_cands
                .iter()
                .find(|c| c.exercise_id != orig_ex)
                .expect("at least one swap candidate")
                .exercise_id
                .clone();
            rt.state
                .apply_swap(0, 0, &target_swap, base_ms + 2_000, &mut Tx::default());
            if let Some(a) = &mut rt.state.active {
                a.rest_started_at_ms = base_ms + 2_000;
                a.rest_duration_sec = 120;
            }
            rt.state.persist_active_checkpoint(base_ms + 2_000);

            // Verify exercise_blocks.planned_exercise_id was updated in SQLite immediately
            let blocks = rt.state.store.list_exercise_blocks(&sess_id).unwrap();
            let b0 = blocks.iter().find(|b| b.id == blk_id).unwrap();
            assert_eq!(b0.planned_exercise_id, target_swap);

            (sess_id, blk_id, orig_ex, target_swap)
            // Runtime + State dropped here -> simulates OS process kill!
        };

        // Reopen brand new State 30 seconds later against the SAME SQLite file
        let relaunch_ms = base_ms + 32_000;
        {
            let store = LocalStore::open(&tmp_db, "test-kill").expect("reopen temp sqlite");
            let state = State::from_store_with_label_and_platform(
                load_catalog(),
                store,
                relaunch_ms,
                "Temp crash recovery relaunch".into(),
                default_platform_bridge(),
            );
            let mut rt = Runtime::new(state, view::view, (412.0, 915.0), env);
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(relaunch_ms as u64));
            rt.frame(0.0);

            assert_eq!(rt.state.screen, Screen::Today);
            assert!(rt.state.active.is_some());
            assert!(rt.state.active_recovered);
            assert!(rt.find("today_resume_banner").is_some());
            assert!(rt.find("resume_workout_btn").is_some());

            // SQLite block row still reflects swapped exercise
            let blocks = rt.state.store.list_exercise_blocks(&session_id).unwrap();
            let b0 = blocks.iter().find(|b| b.id == block_id).unwrap();
            assert_eq!(b0.planned_exercise_id, swapped_ex);

            // Tap RESUME -> returns directly to LongRest with ~90s left, Set 1 + swap intact!
            tap(&mut rt, "resume_workout_btn", 0.1);
            assert_eq!(rt.state.screen, Screen::Workout);
            let active = rt.state.active.as_ref().unwrap();
            assert_eq!(active.phase, WorkoutPhase::LongRest);
            assert_eq!(active.blocks[0].slots[0].exercise_id, swapped_ex);
            assert_eq!(active.blocks[0].logged_sets.len(), 1);
            assert_eq!(active.blocks[0].logged_sets[0].exercise_id, original_ex);
            assert!(!active.rest_alert_fired);
            let elapsed_sec = ((relaunch_ms - active.rest_started_at_ms) / 1000) as i32;
            let rem_sec = active.rest_duration_sec - elapsed_sec;
            assert!((88..=92).contains(&rem_sec), "expected ~90s left, got {rem_sec}s");
        }

        // Reopen again well past rest end -> rest_alert_fired suppresses stale alarm blast
        let stale_ms = base_ms + 300_000;
        {
            let store = LocalStore::open(&tmp_db, "test-kill").expect("reopen stale sqlite");
            let state = State::from_store_with_label_and_platform(
                load_catalog(),
                store,
                stale_ms,
                "Temp stale relaunch".into(),
                default_platform_bridge(),
            );
            let active = state.active.as_ref().unwrap();
            assert!(active.rest_alert_fired);
        }

        for suffix in ["", "-wal", "-shm"] {
            let p = PathBuf::from(format!("{}{}", tmp_db.display(), suffix));
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn in_progress_return_to_today_resume_and_discard_flow() {
        let base_ms: i64 = 1_798_600_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (360.0, 800.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        rt.wheel(180.0, 400.0, -500.0);
        rt.frame(0.05);
        tap(&mut rt, "split_push", 0.1);
        tap(&mut rt, "start_workout_btn", 0.2);
        if rt.state.screen == Screen::Warmup {
            tap(&mut rt, "skip_warmup_btn", 0.3);
        }
        assert_eq!(rt.state.screen, Screen::Workout);

        // Verify session_bar controls fit comfortably inside 360dp viewport with zero overlap
        let rect_of = |rt: &Runtime<State>, key: &str| -> [f32; 4] {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("expected rect for key `{key}`"))
        };
        let back_rect = rect_of(&rt, "workout_back_today_btn");
        let end_rect = rect_of(&rt, "end_session_btn");
        assert!(back_rect[0] >= 13.0, "back button clipped left: {back_rect:?}");
        assert!(end_rect[0] + end_rect[2] <= 347.0, "end button clipped right: {end_rect:?}");
        assert!(back_rect[0] + back_rect[2] < end_rect[0], "session bar buttons overlap");

        // Log Set 1, then step back to Today keeping workout alive
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 2_000) as u64));
        rt.frame(0.4);
        tap(&mut rt, "log_set_btn", 0.5);
        let sess_id = rt.state.active.as_ref().unwrap().session_id.clone();

        tap(&mut rt, "workout_back_today_btn", 0.6);
        assert_eq!(rt.state.screen, Screen::Today);
        assert!(rt.state.active.is_some());
        assert!(!rt.state.active_recovered);
        assert!(rt.find("today_resume_banner").is_some());
        assert!(rt.find("resume_workout_btn").is_some());
        assert!(rt.find("start_workout_btn").is_none());

        // Resume restores Workout screen in LongRest seamlessly
        tap(&mut rt, "resume_workout_btn", 0.7);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);

        // Return to Today and test Discard confirmation (cancel preserves, confirm abandons)
        tap(&mut rt, "workout_back_today_btn", 0.8);
        tap(&mut rt, "today_discard_active_btn", 0.9);
        assert_eq!(rt.state.overlay, Overlay::ConfirmDiscardWorkout);

        tap(&mut rt, "cancel_discard_workout_btn", 1.0);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert!(rt.state.active.is_some());

        tap(&mut rt, "today_discard_active_btn", 1.1);
        tap(&mut rt, "confirm_discard_workout_btn", 1.2);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert!(rt.state.active.is_none());
        assert!(rt.state.store.load_active_checkpoint().unwrap().is_none());
        let sess = rt
            .state
            .store
            .list_workout_sessions()
            .unwrap()
            .into_iter()
            .find(|s| s.id == sess_id)
            .unwrap();
        assert_eq!(sess.status, "abandoned");
        assert!(sess.ended_at.is_some());
        assert!(rt.find("start_workout_btn").is_some());
    }

    #[test]
    fn unreadable_checkpoint_rebuilds_workout_from_logged_sets() {
        let base_ms: i64 = 1_798_600_000_000;
        let now_sec = base_ms / 1000;
        let mut store = LocalStore::open_in_memory("test-fallback").unwrap();
        ensure_seeded(&mut store, now_sec);

        store
            .upsert_workout_session(
                &WorkoutSession {
                    id: "sess-orphan".into(),
                    location_id: HOME_LOC_ID.into(),
                    name: None,
                    started_at: now_sec - 600,
                    ended_at: None,
                    target_duration_min: 45,
                    recommended_split: SplitKind::Push,
                    chosen_split: SplitKind::Push,
                    include_warmup: false,
                    include_plyo: false,
                    include_cardio: false,
                    include_stretch: false,
                    status: "active".into(),
                },
                now_sec - 600,
            )
            .unwrap();
        store
            .upsert_exercise_block(
                &ExerciseBlock {
                    id: "blk-orphan-0".into(),
                    session_id: "sess-orphan".into(),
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
                now_sec - 600,
            )
            .unwrap();
        store
            .upsert_workout_set(
                &WorkoutSet {
                    id: "set-orphan-0".into(),
                    block_id: "blk-orphan-0".into(),
                    exercise_id: "db-bench-press".into(),
                    set_index: 0,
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
                    completed_at: Some(now_sec - 500),
                },
                now_sec - 500,
            )
            .unwrap();

        let relaunch = |store: LocalStore| {
            State::from_store_with_label_and_platform(
                load_catalog(),
                store,
                base_ms,
                "Fallback test".into(),
                default_platform_bridge(),
            )
        };

        // Without a checkpoint the session may be running on another synced device, or be an old
        // leftover from before checkpoints existed. It is not offered here.
        let state = relaunch(store);
        assert!(state.active.is_none());

        let mut store = state.store;
        store
            .save_active_checkpoint("sess-orphan", "workout", r#"{"other":"version"}"#, now_sec)
            .unwrap();
        let state = relaunch(store);
        assert_eq!(state.screen, Screen::Today);
        assert!(state.active_recovered);
        let active = state.active.as_ref().expect("recovered fallback active workout");
        assert_eq!(active.session_id, "sess-orphan");
        assert_eq!(active.all_session_sets.len(), 1);
        assert_eq!(active.blocks[0].logged_sets.len(), 1);
        assert_eq!(active.blocks[0].current_round, 2);
    }

    fn started_push_workout(base_ms: i64) -> State {
        let mut tx = Tx::default();
        let mut state = State::new_in_memory(base_ms);
        state.include_warmup = false;
        state.include_stretch = false;
        state.set_split(SplitKind::Push, base_ms, &mut tx);
        state.start_workout(base_ms, &mut tx);
        assert_eq!(state.screen, Screen::Workout);
        state
    }

    fn relaunch(state: State, now_ms: i64) -> State {
        State::from_store_with_label_and_platform(
            load_catalog(),
            state.store,
            now_ms,
            "Relaunch".into(),
            default_platform_bridge(),
        )
    }

    #[test]
    fn abandoned_workout_resumes_at_next_set_and_closes_at_last_logged_set() {
        let base_ms: i64 = 1_798_600_000_000;
        let two_days_ms = base_ms + 2 * 86_400_000;
        let mut tx = Tx::default();
        let mut state = started_push_workout(base_ms);
        state.log_current_set(base_ms + 60_000, &mut tx);
        assert_eq!(state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);

        // The day-old rest is over: go to the next set instead of showing a 48-hour overrun.
        let mut state = relaunch(state, two_days_ms);
        assert!(state.active.as_ref().unwrap().is_stale(two_days_ms));
        state.resume_active_workout(two_days_ms, &mut tx);
        let active = state.active.as_ref().unwrap();
        assert_eq!(active.phase, WorkoutPhase::ActiveSet);
        assert_eq!(active.blocks[0].current_round, 2);
        assert_eq!(active.station_started_at_ms, two_days_ms);

        // Finishing without another set keeps the workout's real length.
        let session_id = active.session_id.clone();
        state.finalize_workout(two_days_ms + 5_000, &mut tx);
        let session = state
            .store
            .list_workout_sessions()
            .unwrap()
            .into_iter()
            .find(|s| s.id == session_id)
            .unwrap();
        assert_eq!(session.status, "completed");
        assert_eq!(session.ended_at, Some((base_ms + 60_000) / 1000));
    }

    #[test]
    fn auto_advanced_rest_survives_relaunch_and_catches_up_on_resume() {
        let base_ms: i64 = 1_798_600_000_000;
        let mut tx = Tx::default();
        let mut state = started_push_workout(base_ms);
        state.toggle_rest_auto_advance(&mut tx);
        state.log_current_set(base_ms + 60_000, &mut tx);
        let a = state.active.as_ref().unwrap();
        let end_ms = a.rest_started_at_ms + (a.rest_duration_sec as i64) * 1000;

        // The rest ends while the app is closed.
        let mut state = relaunch(state, end_ms + 5_000);
        state.resume_active_workout(end_ms + 5_000, &mut tx);
        let check = |state: &State| {
            let a = state.active.as_ref().unwrap();
            assert_eq!(a.phase, WorkoutPhase::ActiveSet);
            assert_eq!(a.blocks[0].current_round, 2);
            assert_eq!(a.rest_overrun_since_ms, Some(end_ms));
        };
        check(&state);

        // Closed again right after advancing: it doesn't fall back into the rest.
        let state = relaunch(state, end_ms + 8_000);
        check(&state);
    }

    #[test]
    fn stepper_changes_survive_relaunch() {
        let base_ms: i64 = 1_798_600_000_000;
        let mut tx = Tx::default();
        let mut state = started_push_workout(base_ms);
        state.dec_weight(&mut tx);
        state.inc_reps(&mut tx);
        let (weight, reps) = {
            let a = state.active.as_ref().unwrap();
            (a.input_weight_lb, a.input_reps)
        };
        let state = relaunch(state, base_ms + 30_000);
        let a = state.active.as_ref().unwrap();
        assert_eq!((a.input_weight_lb, a.input_reps), (weight, reps));
    }

    #[test]
    fn today_preview_and_import_cannot_change_the_running_workout() {
        let base_ms: i64 = 1_798_600_000_000;
        let mut tx = Tx::default();
        let state = started_push_workout(base_ms);
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Android Back leaves the workout running and returns to Today.
        rt.key(rune::Key::Escape.into());
        rt.frame(0.1);
        assert_eq!(rt.state.screen, Screen::Today);
        assert!(rt.find("resume_workout_btn").is_some());
        assert!(rt.find("today_info_0_0").is_some());
        assert!(rt.find("today_swap_0_0").is_none());
        rt.state.open_planned_exercise_info(0, 0, &mut tx);
        rt.invalidate();
        rt.frame(0.2);
        assert!(rt.find("info_sheet").is_some());
        assert!(rt.find("info_swap_btn").is_none());

        let session_id = rt.state.active.as_ref().unwrap().session_id.clone();
        rt.state.load_sample_conditioning_openset(&mut tx);
        rt.state.import_and_start_openset(base_ms + 1_000, &mut tx);
        assert!(rt.state.openset_import_error.is_some());
        assert_eq!(rt.state.active.as_ref().unwrap().session_id, session_id);
    }

    #[test]
    fn discarded_sets_do_not_count_and_session_keeps_its_original_options() {
        let base_ms: i64 = 1_798_600_000_000;
        let mut tx = Tx::default();
        let mut state = started_push_workout(base_ms);
        state.log_current_set(base_ms + 60_000, &mut tx);
        let active = state.active.as_ref().unwrap();
        let session_id = active.session_id.clone();
        let set_id = active.all_session_sets[0].id.clone();

        state.return_to_today_keeping_session(base_ms + 61_000, &mut tx);
        state.toggle_stretch(base_ms + 62_000, &mut tx);
        assert!(state.include_stretch);
        assert!(state.history.iter().any(|s| s.id == set_id));

        state.discard_active_workout(base_ms + 63_000, &mut tx);
        assert!(!state.history.iter().any(|s| s.id == set_id));
        let session = state
            .store
            .list_workout_sessions()
            .unwrap()
            .into_iter()
            .find(|s| s.id == session_id)
            .unwrap();
        assert_eq!(session.status, "abandoned");
        assert!(!session.include_stretch);
        assert!(relaunch(state, base_ms + 64_000).active.is_none());
    }

    #[test]
    fn training_plan_settings_drive_the_recommended_split_and_survive_relaunch() {
        let base_ms: i64 = 1_798_500_000_000;
        let db_path = std::env::temp_dir().join(format!("anyset-plan-{}.sqlite", Uuid::now_v7()));
        let open = || {
            State::from_store_with_label_and_platform(
                load_catalog(),
                LocalStore::open(&db_path, "test-device").expect("open temp sqlite"),
                base_ms,
                "Temp SQLite".into(),
                Box::new(RecordingPlatformBridge::default()),
            )
        };
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(open(), view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);
        assert_eq!(rt.state.training_profile, TrainingProfile::default());

        rt.wheel(200.0, 400.0, -900.0);
        rt.frame(0.05);
        tap_scrolled(&mut rt, "today_training_plan_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::TrainingPlan);
        rt.frame(0.15);
        for key in ["plan_goal_muscle", "plan_goal_mixed", "plan_lifting_auto", "plan_lifting_6"] {
            let (x, _) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!((0.0..350.0).contains(&x), "{key} overflows at x={x}");
        }
        assert!(rt.find("plan_conditioning_2").is_none());
        tap_scrolled(&mut rt, "plan_lifting_5", 0.18);
        assert_ne!(rt.state.plan.recommended_split, SplitKind::FullBody);
        tap_scrolled(&mut rt, "plan_lifting_3", 0.2);
        assert_eq!(rt.state.plan.recommended_split, SplitKind::FullBody);
        assert_eq!(rt.state.plan.chosen_split, SplitKind::FullBody);

        tap_scrolled(&mut rt, "plan_goal_mixed", 0.3);
        tap_scrolled(&mut rt, "plan_conditioning_3", 0.4);
        let expected = TrainingProfile {
            goal: TrainingGoal::Mixed,
            lifting_days: Some(3),
            conditioning_days: 3,
        };
        assert_eq!(rt.state.training_profile, expected);

        // The custom workout library offers the station workout as an unsaved, editable draft
        rt.update(|s, tx| s.open_custom_workouts_library(tx));
        rt.frame(0.5);
        tap_scrolled(&mut rt, "cw_ready_made_open_btn", 0.6);
        assert_eq!(rt.state.overlay, Overlay::CustomWorkoutBuilder);
        assert_eq!(rt.state.cw_draft_name.text, "Station Workout");
        let blocks = &rt.state.cw_draft.blocks;
        assert!(blocks.len() >= 4 && blocks.len() % 2 == 0);
        assert!(blocks.iter().all(|b| b.execution_mode == ExecutionMode::ForTime));
        assert!(rt.state.custom_workouts.is_empty());

        // An override still wins over the plan
        rt.update(|s, _| s.overlay = Overlay::None);
        rt.frame(0.7);
        tap_scrolled(&mut rt, "split_lower", 0.8);
        assert_eq!(rt.state.plan.chosen_split, SplitKind::Lower);

        drop(rt);
        let mut reopened = open();
        assert_eq!(reopened.training_profile, expected);
        reopened.update_training_profile(
            TrainingProfile { goal: TrainingGoal::BuildMuscle, lifting_days: None, ..expected },
            base_ms,
            &mut Tx::default(),
        );
        drop(reopened);
        assert_eq!(open().training_profile.lifting_days, None);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn training_preferences_persist_across_relaunch_and_affect_plan_and_swaps() {
        let base_ms: i64 = 1_798_500_000_000;
        let db_path = std::env::temp_dir().join(format!(
            "anyset-issue-21-{}.sqlite",
            Uuid::now_v7()
        ));
        let _ = std::fs::remove_file(&db_path);

        let store = LocalStore::open(&db_path, "test-device").expect("open temp sqlite");
        let st = State::from_store_with_label_and_platform(
            load_catalog(),
            store,
            base_ms,
            "Temp SQLite".into(),
            Box::new(RecordingPlatformBridge::default()),
        );
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Open Settings, toggle all 5 preferences, close Settings, pick 60m duration on Today
        tap(&mut rt, "sync_settings_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::Settings);
        tap(&mut rt, "pref_supersets_toggle", 0.15);
        tap(&mut rt, "pref_rir_1", 0.2);
        tap(&mut rt, "pref_rest_auto_advance_toggle", 0.25);
        tap(&mut rt, "pref_rest_short", 0.3);
        tap(&mut rt, "pref_hands_free_myo_toggle", 0.35);
        tap(&mut rt, "overlay_close_btn", 0.4);
        assert_eq!(rt.state.overlay, Overlay::None);

        rt.wheel(200.0, 500.0, -900.0);
        rt.frame(0.45);
        tap(&mut rt, "dur_60", 0.5);
        assert_eq!(rt.state.target_duration_min, 60);

        // Verify narrow 360dp width has zero overflow on Settings sheet controls
        let mut rt360 = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (360.0, 800.0),
            env,
        );
        rt360.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt360.frame(0.0);
        tap(&mut rt360, "sync_settings_btn", 0.1);
        for key in [
            "pref_supersets_toggle",
            "pref_rir_3",
            "pref_rest_auto_advance_toggle",
            "pref_rest_ext",
            "pref_hands_free_myo_toggle",
            "pref_advanced_lifts_toggle",
        ] {
            let (kx, _ky) = rt360
                .find(key)
                .unwrap_or_else(|| panic!("expected key `{key}` in 360dp Settings"));
            assert!(kx < 350.0, "key `{key}` overflowed 360dp viewport: x={kx}");
        }

        // Cold relaunch: open a brand-new State against the same temp SQLite file
        drop(rt);
        let reloaded_store = LocalStore::open(&db_path, "test-device").expect("reopen temp sqlite");
        let reloaded = State::from_store_with_label_and_platform(
            load_catalog(),
            reloaded_store,
            base_ms,
            "Reloaded SQLite".into(),
            Box::new(RecordingPlatformBridge::default()),
        );
        assert!(!reloaded.allow_supersets);
        assert_eq!(reloaded.default_target_rir, 1.0);
        assert!(reloaded.rest_auto_advance);
        assert!((reloaded.rest_duration_scale - 0.75).abs() < 0.01);
        assert!(reloaded.default_hands_free_myo_reps);
        assert_eq!(reloaded.target_duration_min, 60);

        assert!(!reloaded.plan.blocks.is_empty());
        assert!(
            reloaded
                .plan
                .blocks
                .iter()
                .all(|b| b.execution_mode != ExecutionMode::Superset),
            "reloaded plan must not contain supersets"
        );
        for blk in &reloaded.plan.blocks {
            for ex in &blk.exercises {
                assert_eq!(ex.target_rir, 1.0);
            }
        }

        // Verify swap candidates and apply_swap inherit default_target_rir = 1.0
        let swaps = reloaded.swap_candidates(0, 0);
        assert!(!swaps.is_empty());
        for cand in &swaps {
            assert_eq!(cand.prescribed.target_rir, 1.0);
        }

        let mut rt2 = Runtime::new(reloaded, view::view, (412.0, 915.0), env);
        rt2.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt2.frame(0.0);
        let swap_id = swaps[0].exercise_id.clone();
        rt2.state.apply_swap(0, 0, &swap_id, base_ms, &mut Tx::default());
        assert_eq!(rt2.state.plan.blocks[0].exercises[0].target_rir, 1.0);

        // Starting workout initializes hands_free_myo_reps from default
        tap(&mut rt2, "start_workout_btn", 0.1);
        assert!(rt2.state.active.as_ref().unwrap().hands_free_myo_reps);

        // Toggling hands-free during workout also persists the default
        rt2.state.toggle_hands_free_myo_reps(base_ms, &mut Tx::default());
        assert!(!rt2.state.default_hands_free_myo_reps);
        assert_eq!(
            rt2.state.store.get_setting("hands_free_myo_reps").unwrap().as_deref(),
            Some("0")
        );

        drop(rt2);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn long_rest_auto_advances_at_zero_and_shows_overrun_in_session_bar() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));
        let _ = recorder.take_calls();
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Enable rest_auto_advance and start Push workout without warm-up
        rt.state.toggle_rest_auto_advance(&mut Tx::default());
        assert!(rt.state.rest_auto_advance);
        rt.wheel(206.0, 400.0, -300.0);
        rt.frame(0.05);
        tap(&mut rt, "split_push", 0.1);
        tap(&mut rt, "toggle_warmup", 0.15);
        tap(&mut rt, "start_workout_btn", 0.2);
        assert_eq!(rt.state.screen, Screen::Workout);
        let _ = recorder.take_calls();

        // Log Set 1 -> enters LongRest
        let log_ms = base_ms + 2_000;
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(log_ms as u64));
        rt.frame(0.25);
        tap(&mut rt, "log_set_btn", 0.3);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].current_round, 1);

        // Advance past rest end by 12s -> poll_timers fires alert, auto-advances to Set 2, cancels timer
        let rest_start_ms = rt.state.active.as_ref().unwrap().rest_started_at_ms;
        let rest_dur_ms = (rt.state.active.as_ref().unwrap().rest_duration_sec as i64) * 1000;
        let end_ms = rest_start_ms + rest_dur_ms;
        let over_ms = end_ms + 12_000;
        let _ = recorder.take_calls();

        assert!(rt.state.poll_timers(over_ms, &mut Tx::default()));
        let active = rt.state.active.as_ref().unwrap();
        assert_eq!(active.phase, WorkoutPhase::ActiveSet);
        assert_eq!(active.blocks[0].current_round, 2);
        assert_eq!(active.rest_overrun_since_ms, Some(end_ms));
        let calls = recorder.take_calls();
        assert!(
            calls.iter().any(|c| matches!(c, RecordedPlatformCall::PlayAlert { kind: TimerKind::LongRest, .. })),
            "expected LongRest alert before auto-advance, got {calls:?}"
        );
        assert!(
            calls.contains(&RecordedPlatformCall::CancelTimer),
            "expected CancelTimer after auto-advance, got {calls:?}"
        );

        // Verify bone-white overrun pill renders in session bar
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(over_ms as u64));
        rt.frame(0.4);
        assert!(rt.find("session_overrun_pill").is_some());

        // Logging Set 2 clears rest_overrun_since_ms and hides the pill
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((over_ms + 2_000) as u64));
        rt.frame(0.5);
        tap(&mut rt, "log_set_btn", 0.6);
        assert_eq!(rt.state.active.as_ref().unwrap().rest_overrun_since_ms, None);
        assert!(rt.find("session_overrun_pill").is_none());
    }

    #[test]
    fn history_shows_more_than_12_sessions_opens_detail_exports_and_deletes_session() {
        let base_ms: i64 = 1_798_500_000_000;
        let now_sec = base_ms / 1000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));

        // Seed 15 completed sessions and 12 distinct real RepDB exercises in SQLite
        let twelve_ex = [
            "db-bench-press",
            "dumbbell-floor-press",
            "single-arm-db-row",
            "dumbbell-shoulder-press",
            "bicep-curl",
            "lateral-raise",
            "romanian-deadlift",
            "goblet-squat",
            "barbell-lunge",
            "incline-db-press",
            "db-skull-crusher",
            "db-shrug",
        ];

        for i in 0..15usize {
            let sid = format!("test-sess-{i:02}");
            let days_ago = i as i64 + 1;
            let started_at = now_sec - days_ago * 86_400 - 2400;
            rt.state
                .store
                .upsert_workout_session(
                    &WorkoutSession {
                        id: sid.clone(),
                        location_id: HOME_LOC_ID.into(),
                        name: None,
                        started_at,
                        ended_at: Some(started_at + 2400),
                        target_duration_min: 45,
                        recommended_split: SplitKind::Lower,
                        chosen_split: if i == 0 {
                            SplitKind::Upper
                        } else {
                            SplitKind::Lower
                        },
                        include_warmup: true,
                        include_plyo: false,
                        include_cardio: false,
                        include_stretch: false,
                        status: "completed".into(),
                    },
                    started_at,
                )
                .unwrap();

            let ex_planned = twelve_ex[i % twelve_ex.len()];
            let bid = format!("test-blk-{i:02}");
            rt.state
                .store
                .upsert_exercise_block(
                    &ExerciseBlock {
                        id: bid.clone(),
                        session_id: sid.clone(),
                        block_order: 0,
                        execution_mode: ExecutionMode::Sequential,
                        group_label: None,
                        group_slot: None,
                        transition_sec: None,
                        planned_exercise_id: ex_planned.into(),
                        cap_adaptation: None,
                        tempo_cue: None,
                        burst_target_count: None,
                        block_time_cap_sec: None,
                        rest_between_sets_sec: 120,
                        intra_set_rest_sec: None,
                    },
                    started_at,
                )
                .unwrap();

            // Session 0 includes a mid-block swap (`db-bench-press` -> `dumbbell-floor-press`)
            for set_idx in 0..2u16 {
                let actual_ex = if i == 0 && set_idx == 1 {
                    "dumbbell-floor-press"
                } else {
                    ex_planned
                };
                rt.state
                    .store
                    .upsert_workout_set(
                        &WorkoutSet {
                            id: format!("test-set-{i:02}-{set_idx}"),
                            block_id: bid.clone(),
                            exercise_id: actual_ex.into(),
                            set_index: set_idx,
                            set_kind: SetKind::Working,
                            target_weight_lb: Some(100.0 + (i as f32) * 5.0),
                            target_reps_min: Some(8),
                            target_reps_max: Some(12),
                            target_rir: Some(2.0),
                            actual_weight_lb: Some(100.0 + (i as f32) * 5.0),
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
                            completed_at: Some(started_at + 300 + set_idx as i64 * 120),
                        },
                        started_at + 300 + set_idx as i64 * 120,
                    )
                    .unwrap();
            }
        }
        rt.state.recompute_plan(base_ms);
        rt.frame(0.0);

        let chest_before = rt.state.recovery.muscles[&MuscleGroup::Chest].weekly_effective_sets;
        assert!(chest_before >= 2.0);

        // Open History -> verify Sessions tab shows >12 sessions (all 15, no truncation)
        tap(&mut rt, "history_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::History);
        assert!(rt.find("history_7d_volume_strip").is_some());
        assert!(rt.find("history_sess_test-sess-00").is_some());
        assert!(rt.find("history_sess_test-sess-14").is_some());

        // Tap most recent session (contains mid-block swap) -> Session Detail
        tap(&mut rt, "history_sess_test-sess-00", 0.2);
        assert_eq!(
            rt.state.overlay,
            Overlay::SessionDetail {
                session_id: "test-sess-00".into()
            }
        );
        assert!(rt.find("session_swap_note_0").is_some());
        assert!(rt.find("session_suggested_split").is_some());

        // Export per-session OpenSet v1 JSON
        tap(&mut rt, "session_share_openset_btn", 0.3);
        let exported = rt
            .state
            .last_openset_export
            .as_deref()
            .expect("per-session openset export");
        assert!(exported.contains("test-sess-00"));

        // Credited volume follows the weekly recovery rules: of these five rows only the opening
        // set counts, not the mini-burst, warm-up, easy set or station work.
        let (_, _, logged) = rt
            .state
            .store
            .get_session_detail("test-sess-00")
            .unwrap()
            .unwrap();
        let variant = |kind: SetKind, rir: f32| WorkoutSet {
            set_kind: kind,
            actual_rir: Some(rir),
            ..logged[0].clone()
        };
        let credited = rt.state.credited_muscle_volume(&[
            variant(SetKind::Working, 1.0),
            variant(SetKind::MyoMini, 1.0),
            variant(SetKind::Warmup, 2.0),
            variant(SetKind::Working, 5.0),
            variant(SetKind::Station, 2.0),
        ]);
        assert_eq!(credited[0], (MuscleGroup::Chest, 1.0));

        // Request delete -> Cancel returns cleanly to Session Detail
        tap(&mut rt, "session_delete_btn", 0.4);
        assert_eq!(
            rt.state.overlay,
            Overlay::ConfirmDeleteSession {
                session_id: "test-sess-00".into()
            }
        );
        tap(&mut rt, "cancel_delete_session_btn", 0.45);
        assert_eq!(
            rt.state.overlay,
            Overlay::SessionDetail {
                session_id: "test-sess-00".into()
            }
        );

        // Confirm delete -> removes session from SQLite, recalculates recovery, returns to History
        tap(&mut rt, "session_delete_btn", 0.5);
        tap(&mut rt, "confirm_delete_session_btn", 0.55);
        assert_eq!(rt.state.overlay, Overlay::History);
        assert!(rt.state.store.get_session_detail("test-sess-00").unwrap().is_none());
        assert_eq!(rt.state.store.list_workout_sessions().unwrap().len(), 14);
        let queued_deletes: Vec<String> = rt
            .state
            .store
            .pending_outbox(1000)
            .unwrap()
            .into_iter()
            .filter(|op| op.action == "delete")
            .map(|op| op.entity_type)
            .collect();
        assert_eq!(
            queued_deletes,
            ["workout_set", "workout_set", "exercise_block", "workout_session"]
        );
        let chest_after = rt.state.recovery.muscles[&MuscleGroup::Chest].weekly_effective_sets;
        assert!(
            chest_after < chest_before,
            "expected chest weekly sets to drop after deleting session ({chest_after} vs {chest_before})"
        );

        // Switch to Exercise PRs tab -> verify >10 exercises, search, and sort
        tap(&mut rt, "history_tab_prs", 0.6);
        assert_eq!(rt.state.history_tab, HistoryTab::ExercisePrs);
        assert!(rt.find("history_ex_0").is_some());
        assert!(rt.find("history_ex_11").is_some());

        tap(&mut rt, "history_sort_best", 0.65);
        assert_eq!(rt.state.history_pr_sort, HistoryPrSort::BestE1rm);

        tap(&mut rt, "history_pr_search_input", 0.68);
        rt.paste("skull");
        rt.frame(0.7);
        assert_eq!(rt.state.history_pr_search.text, "skull");
        assert!(rt.find("history_ex_0").is_some());
        assert!(
            rt.find("history_ex_1").is_none(),
            "expected only db-skull-crusher to match 'skull'"
        );
        tap(&mut rt, "history_pr_search_clear", 0.75);
        assert!(rt.state.history_pr_search.text.is_empty());
        assert!(rt.find("history_ex_11").is_some());
    }

    #[test]
    fn squat_275x6_prescribes_similar_load_at_13_and_15_days_off_never_default() {
        use crate::seed::GYM_LOC_ID;

        let t0_sec: i64 = 1_750_000_000;
        let t0_ms = t0_sec * 1000;
        let mut state = State::new_in_memory(t0_ms);
        state.store.clear_workout_history().unwrap();
        seed_scene_sets(
            &mut state.store,
            &[("sq-275", "squat", 275.0, 6, 2.0, t0_sec)],
        );
        state.active_location_id = GYM_LOC_ID.into();
        state.split_override = Some(SplitKind::Lower);

        let prescribe_squat = |st: &mut State| {
            let mut tx = Tx::default();
            let now_ms = st.now_ms;
            st.apply_swap(0, 0, "squat", now_ms, &mut tx);
            st.plan.blocks[0].exercises[0].clone()
        };

        // At 13 days off: zero detraining decay, full history preserved via list_all_completed_sets
        state.recompute_plan((t0_sec + 13 * 86_400) * 1000);
        assert!(
            state.history.iter().any(|s| s.exercise_id == "squat"),
            "state.history must retain squat set at 13 days"
        );
        let sq_13 = prescribe_squat(&mut state);
        assert!(
            sq_13.working_e1rm_lb.unwrap() > 340.0,
            "expected ~348 lb e1RM at 13d, got {:?}",
            sq_13.working_e1rm_lb
        );
        assert_eq!(sq_13.reacclimation_pct, None);
        assert!(
            sq_13.display_setting_lb >= 245.0,
            "expected squat working load near 260-275 lb at 13d, got {}",
            sq_13.display_setting_lb
        );
        assert!(state.plan.reacclimation_notice.is_none());

        // At 15 days off: previously DROPPED to 135 lb default because of 14-day truncation bug!
        // Now history is loaded in full, load stays similar with modest ~1% re-acclimation.
        state.recompute_plan((t0_sec + 15 * 86_400) * 1000);
        assert!(
            state.history.iter().any(|s| s.exercise_id == "squat"),
            "state.history must retain squat set past 14 days (15d off)"
        );
        let sq_15 = prescribe_squat(&mut state);
        assert!(
            sq_15.working_e1rm_lb.unwrap() > 335.0,
            "expected ~346 lb e1RM at 15d, got {:?}",
            sq_15.working_e1rm_lb
        );
        assert!(
            sq_15.display_setting_lb >= sq_13.display_setting_lb * 0.96
                && sq_15.display_setting_lb <= sq_13.display_setting_lb,
            "expected 15d load {} to be similar to 13d load {} (modest decay, never default!)",
            sq_15.display_setting_lb,
            sq_13.display_setting_lb
        );
        assert_eq!(state.plan.reacclimation_notice.map(|n| n.days_inactive), Some(15));

        // At 28 days off: modest ~7-8% reduction, still way above generic 135 lb default.
        state.recompute_plan((t0_sec + 28 * 86_400) * 1000);
        assert!(
            state.history.iter().any(|s| s.exercise_id == "squat"),
            "state.history must retain squat set at 28 days off"
        );
        let sq_28 = prescribe_squat(&mut state);
        assert!(
            sq_28.display_setting_lb > 225.0 && sq_28.display_setting_lb < sq_13.display_setting_lb,
            "expected modest reduction at 28d (>225 lb), got {} vs 13d {}",
            sq_28.display_setting_lb,
            sq_13.display_setting_lb
        );

        // Also verify weekly recovery volume window stays strictly 7 days (zero fatigue at 15d & 28d).
        assert_eq!(state.recovery.muscles[&MuscleGroup::Quads].weekly_effective_sets, 0.0);

        // User tapping "Use Full Load" clears re-acclimation scaling while keeping history.
        let mut tx = Tx::default();
        state.use_full_load_reacclimation((t0_sec + 28 * 86_400) * 1000, &mut tx);
        let sq_bypass = prescribe_squat(&mut state);
        assert_eq!(sq_bypass.reacclimation_pct, None);
        assert!(
            sq_bypass.display_setting_lb >= sq_28.display_setting_lb,
            "bypassing re-acclimation should restore full working load"
        );
    }

    #[test]
    fn today_reacclimation_banner_keep_reentry_and_full_load_flow() {
        let base_ms: i64 = 1_798_500_000_000;
        let now_sec = base_ms / 1000;
        let returning = |days: i64| {
            let mut state = State::new_in_memory(base_ms);
            state.store.clear_workout_history().unwrap();
            seed_scene_sets(
                &mut state.store,
                &[("bp", "db-bench-press", 100.0, 10, 2.0, now_sec - days * 86_400)],
            );
            state.recompute_plan(base_ms);
            let env = Env {
                system_dark: true,
                scale: 2.0,
            };
            let mut rt = Runtime::new(state, view::view, (412.0, 915.0), env);
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
            rt.frame(0.0);
            rt
        };

        // Trained recently: no banner
        assert!(returning(10).find("today_reacclimation_banner").is_none());

        // "Keep Re-Entry" hides the banner and keeps the lighter loads
        let mut rt = returning(28);
        assert!(rt.find("today_reacclimation_banner").is_some());
        tap(&mut rt, "reacclimation_keep_btn", 0.1);
        assert!(rt.find("today_reacclimation_banner").is_none());
        assert!(!rt.state.bypass_reacclimation);

        // "Use Full Load" hides the banner and removes the reduction
        let mut rt = returning(28);
        tap(&mut rt, "reacclimation_full_load_btn", 0.1);
        assert!(rt.find("today_reacclimation_banner").is_none());
        assert!(rt.state.bypass_reacclimation);
        assert!(rt
            .state
            .plan
            .blocks
            .iter()
            .flat_map(|b| &b.exercises)
            .all(|e| e.reacclimation_pct.is_none()));
    }

    #[test]
    fn info_exclude_and_swap_prefer_mode_persist_preferences_in_sqlite() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Select Push so db-bench-press / horizontal press leads
        rt.wheel(206.0, 400.0, -300.0);
        rt.frame(0.05);
        tap(&mut rt, "split_push", 0.1);
        rt.wheel(206.0, 400.0, 300.0);
        rt.frame(0.15);
        let original_first = rt.state.plan.blocks[0].exercises[0].exercise_id.clone();

        // Open Info on opening lift via real UI keycap and tap Exclude -> immediately removes it from Today plan
        tap(&mut rt, "today_info_0_0", 0.2);
        assert!(matches!(rt.state.overlay, Overlay::Info { .. }));
        tap(&mut rt, "pref_exclude_btn", 0.3);
        assert_eq!(
            rt.state
                .store
                .list_exercise_preferences()
                .unwrap()
                .get(&original_first),
            Some(&ExercisePreference::Excluded)
        );
        assert!(rt.find("pref_excluded_note").is_some());
        let after_first = rt.state.plan.blocks[0].exercises[0].exercise_id.clone();
        assert_ne!(
            after_first, original_first,
            "excluding opening lift must immediately replace it in Today plan"
        );

        // Close Info, open Swap on the replacement slot -> excluded lift sits at the bottom with EXCLUDED badge
        tap(&mut rt, "overlay_close_btn", 0.35);
        tap(&mut rt, "today_swap_0_0", 0.4);
        assert!(matches!(rt.state.overlay, Overlay::Swap { .. }));
        let cands = rt.state.swap_candidates(0, 0);
        let excl_pos = cands
            .iter()
            .position(|c| c.exercise_id == original_first)
            .expect("excluded lift should remain available at the bottom of Swap");
        assert_eq!(
            excl_pos,
            cands.len() - 1,
            "sole excluded lift must sit at the very bottom of Swap"
        );
        assert!(rt.find(&format!("swap_excluded_badge_{excl_pos}")).is_some());
        assert!(rt.find("swap_excluded_footer").is_none());

        // Toggle Prefer From Now On, pick first candidate -> persists Favorite in SQLite
        tap(&mut rt, "swap_mode_prefer", 0.5);
        assert!(rt.state.swap_prefer_mode);
        let picked_id = cands[0].exercise_id.clone();
        tap(&mut rt, "swap_pick_0", 0.6);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert!(!rt.state.swap_prefer_mode);
        assert_eq!(
            rt.state
                .store
                .list_exercise_preferences()
                .unwrap()
                .get(&picked_id),
            Some(&ExercisePreference::Favorite)
        );

        // Settings toggle for Advanced Lifts persists in SQLite sync_state
        rt.state.overlay = Overlay::Settings;
        rt.frame(0.7);
        rt.state.toggle_include_advanced_lifts(base_ms, &mut Tx::default());
        assert!(rt.state.include_advanced_lifts);
        assert_eq!(
            rt.state
                .store
                .get_setting("include_advanced_auto_picks")
                .unwrap()
                .as_deref(),
            Some("1")
        );
    }

    #[test]
    fn history_cannot_delete_the_workout_in_progress() {
        let base_ms: i64 = 1_798_600_000_000;
        let mut tx = Tx::default();
        let mut state = started_push_workout(base_ms);
        state.log_current_set(base_ms + 60_000, &mut tx);
        let session_id = state.active.as_ref().unwrap().session_id.clone();
        state.return_to_today_keeping_session(base_ms + 61_000, &mut tx);
        state.open_session_detail(session_id.clone(), &mut tx);

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 62_000) as u64));
        rt.frame(0.0);
        assert!(rt.find("session_in_progress_note").is_some());
        assert!(rt.find("session_delete_btn").is_none());
        rt.state.confirm_delete_session(&session_id, base_ms + 63_000, &mut tx);
        assert!(rt.state.store.get_session_detail(&session_id).unwrap().is_some());

        // Once finished it can be deleted like any other session.
        rt.state.finalize_workout(base_ms + 64_000, &mut tx);
        rt.state.finish_summary_to_today(base_ms + 65_000, &mut tx);
        rt.state.open_session_detail(session_id.clone(), &mut tx);
        rt.invalidate();
        rt.frame(0.1);
        assert!(rt.find("session_delete_btn").is_some());
        rt.state.confirm_delete_session(&session_id, base_ms + 66_000, &mut tx);
        assert!(rt.state.store.get_session_detail(&session_id).unwrap().is_none());
    }

    #[test]
    fn format_finish_clock_handles_hour_rollover_midnight_and_timezone_offsets() {
        // 2026-01-01 00:00:00 UTC = 1_767_225_600 s
        let midnight_utc_ms = 1_767_225_600_000i64;
        assert_eq!(format_finish_clock(midnight_utc_ms, 0, 0), "12:00");
        assert_eq!(format_finish_clock(midnight_utc_ms, 59, 0), "12:59");
        // Hour rollover past 12:59 + 45m -> 1:44
        assert_eq!(format_finish_clock(midnight_utc_ms + 59 * 60_000, 45, 0), "1:44");
        // Negative UTC offset (-5h EST): 00:00 UTC = 7:00 PM local, +45m = 7:45
        assert_eq!(format_finish_clock(midnight_utc_ms, 45, -5 * 3600), "7:45");
        // Positive UTC offset (+9h JST): 00:00 UTC = 9:00 AM local, +90m = 10:30
        assert_eq!(format_finish_clock(midnight_utc_ms, 90, 9 * 3600), "10:30");
        // Crossing midnight backwards with negative offset (-5h): 03:30 UTC + 45m = 11:15 PM local
        assert_eq!(
            format_finish_clock(midnight_utc_ms + 3 * 3_600_000 + 30 * 60_000, 45, -5 * 3600),
            "11:15"
        );
    }

    #[test]
    fn today_launchpad_supports_90m_more_splits_finish_clock_and_rationale() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };

        for size in [(360.0, 800.0), (412.0, 915.0)] {
            let mut rt = Runtime::new(
                State::new_in_memory(base_ms),
                view::view,
                size,
                env,
            );
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
            rt.frame(0.0);

            assert_eq!(rt.state.screen, Screen::Today);
            assert!(rt.find("today_rationale_line").is_some());
            assert!(rt.find("today_finish_clock").is_some());
            assert!(!rt.state.plan.reason_summary.is_empty());

            // Scroll Today down to bring OVERRIDE SPLIT and TIME BUDGET into viewport
            rt.wheel(size.0 * 0.5, size.1 * 0.45, -1200.0);
            rt.frame(0.05);

            // 90m budget chip is present and interactive
            assert!(rt.find("dur_90").is_some());
            tap(&mut rt, "dur_90", 0.1);
            assert_eq!(rt.state.target_duration_min, 90);
            assert_eq!(rt.state.plan.target_duration_min, 90);

            // All 8 splits (including Arms & Delts and Chest & Back) are directly visible without a toggle
            rt.wheel(size.0 * 0.5, size.1 * 0.45, -1200.0);
            rt.frame(0.15);
            assert!(rt.find("split_more_toggle").is_none());
            assert!(rt.find("split_arms_delts").is_some());
            assert!(rt.find("split_chest_back").is_some());

            tap(&mut rt, "split_arms_delts", 0.25);
            assert_eq!(rt.state.plan.chosen_split, SplitKind::ArmsDelts);
            assert!(!rt.state.plan.blocks.is_empty());
            assert!(!rt.state.plan.reason_summary.is_empty());

            // Switch to Chest & Back
            rt.wheel(size.0 * 0.5, size.1 * 0.45, -1200.0);
            rt.frame(0.35);
            tap(&mut rt, "split_chest_back", 0.4);
            assert_eq!(rt.state.plan.chosen_split, SplitKind::ChestBack);
            assert!(!rt.state.plan.blocks.is_empty());
            assert!(!rt.state.plan.reason_summary.is_empty());
        }
    }

    #[test]
    fn today_recovery_section_renders_heading_and_status_words() {
        use crate::theme::recovery_status_word;

        assert_eq!(recovery_status_word(1.0), "FRESH");
        assert_eq!(recovery_status_word(0.72), "FRESH");
        assert_eq!(recovery_status_word(0.71), "PARTLY");
        assert_eq!(recovery_status_word(0.45), "PARTLY");
        assert_eq!(recovery_status_word(0.44), "TIRED");
        assert_eq!(recovery_status_word(0.10), "TIRED");

        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        for dims in [(360.0, 780.0), (412.0, 915.0)] {
            let mut rt = Runtime::new(
                State::new_in_memory(base_ms),
                view::view,
                dims,
                env,
            );
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
            rt.frame(0.0);

            let heading = rt
                .find("today_recovery_heading")
                .expect("recovery heading must render on Today");
            let card = rt
                .find("today_gauges")
                .expect("recovery card must render on Today");
            assert!(heading.0 > 0.0 && heading.0 < dims.0);
            assert!(card.0 > 0.0 && card.0 < dims.0);
            assert!(heading.1 < card.1, "heading must sit at the top of the recovery card");
        }
    }

    #[test]
    fn today_recovery_card_opens_18_muscle_sheet_and_targets_editor_updates_plan() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Tap Today recovery card -> opens full-screen 18-muscle readiness sheet
        tap(&mut rt, "today_recovery_card", 0.1);
        assert_eq!(
            rt.state.overlay,
            Overlay::MuscleReadiness {
                tab: MuscleSheetTab::Readiness
            }
        );
        assert_eq!(rt.state.recovery.muscles.len(), 18);

        // Verify all 18 muscle readiness rows are accounted for in the rendered view
        for muscle in MuscleGroup::ALL {
            let key = format!("muscle_row_{}", muscle_slug(muscle));
            assert!(rt.find(&key).is_some(), "missing readiness row `{key}`");
        }

        // Switch to Targets & Spec tab
        tap(&mut rt, "muscle_tab_targets", 0.2);
        assert_eq!(
            rt.state.overlay,
            Overlay::MuscleReadiness {
                tab: MuscleSheetTab::Targets
            }
        );

        let initial_chest_due = rt.state.recovery.muscles[&MuscleGroup::Chest].due_score;
        let initial_chest_tgt = rt.state.muscle_target_for(MuscleGroup::Chest);

        let mut t = 0.25f64;
        let mut scroll_and_tap = |rt: &mut Runtime<State>, key: &str| {
            for _ in 0..16 {
                if let Some((_, y)) = rt.find(key) {
                    if (160.0..=850.0).contains(&y) {
                        break;
                    }
                    let delta = if y > 850.0 { -260.0 } else { 260.0 };
                    rt.wheel(200.0, 500.0, delta);
                    t += 0.01;
                    rt.frame(t);
                } else {
                    break;
                }
            }
            t += 0.05;
            tap(rt, key, t);
        };

        // Global Reset All stays hidden when everything is already at defaults
        assert!(rt.find("muscle_targets_reset_btn").is_none());

        // Specialize 3 muscles cleanly (scrolls down to Lats and back up as needed)
        scroll_and_tap(&mut rt, "muscle_spec_chest");
        let chest_target =
            |rt: &Runtime<State>| rt.state.recovery.muscles[&MuscleGroup::Chest].weekly_target_sets;
        assert_eq!(chest_target(&rt), initial_chest_tgt.weekly_target_sets + 4.0);
        scroll_and_tap(&mut rt, "muscle_spec_chest");
        assert_eq!(chest_target(&rt), initial_chest_tgt.weekly_target_sets);
        scroll_and_tap(&mut rt, "muscle_spec_chest");
        scroll_and_tap(&mut rt, "muscle_spec_side_delts");
        scroll_and_tap(&mut rt, "muscle_spec_lats");
        assert_eq!(rt.state.specialized_muscles().len(), 3);
        assert!(rt.state.muscle_editor_note.is_none());
        assert!(rt.find("muscle_targets_reset_btn").is_some());

        // Attempting a 4th triggers the 3-muscle cap + pinned inline note visible without scrolling
        scroll_and_tap(&mut rt, "muscle_spec_biceps");
        assert_eq!(rt.state.specialized_muscles().len(), 3);
        assert!(!rt.state.is_muscle_specialized(MuscleGroup::Biceps));
        assert!(rt.state.muscle_editor_note.is_some());
        let (_, note_y) = rt
            .find("muscle_editor_note")
            .expect("expected pinned muscle_editor_note banner");
        assert!(
            (0.0..=260.0).contains(&note_y),
            "expected note banner pinned near top of viewport, got y={note_y}"
        );

        // Target & recovery steppers stay hidden until user taps a muscle row to expand it
        assert!(rt.find("muscle_tgt_inc_chest").is_none());
        assert!(rt.find("muscle_rec_inc_chest").is_none());

        // Tap Chest row to expand inline custom steppers (no "Use default" button yet while at defaults)
        scroll_and_tap(&mut rt, "muscle_row_toggle_chest");
        assert!(rt.find("muscle_tgt_inc_chest").is_some());
        assert!(rt.find("muscle_use_default_chest").is_none());

        // Increment weekly target and recovery hours -> persists & reveals one-tap Use default button
        scroll_and_tap(&mut rt, "muscle_tgt_inc_chest");
        scroll_and_tap(&mut rt, "muscle_rec_inc_chest");
        assert!(rt.find("muscle_use_default_chest").is_some());

        let persisted = rt.state.store.list_muscle_targets().unwrap();
        let chest_db = persisted
            .iter()
            .find(|t| t.muscle == MuscleGroup::Chest)
            .unwrap();
        assert!((chest_db.priority_weight - SPECIALIZATION_PRIORITY).abs() < 0.001);
        assert!(chest_db.weekly_target_sets > initial_chest_tgt.weekly_target_sets);
        assert!(chest_db.recovery_hours > initial_chest_tgt.recovery_hours);

        let updated_chest_due = rt.state.recovery.muscles[&MuscleGroup::Chest].due_score;
        assert!(
            updated_chest_due > initial_chest_due,
            "expected chest due_score to increase from {initial_chest_due} to > it, got {updated_chest_due}"
        );

        // Collapsing and re-expanding the row preserves custom values
        scroll_and_tap(&mut rt, "muscle_row_toggle_chest");
        assert!(rt.find("muscle_tgt_inc_chest").is_none());
        assert!(rt.state.is_muscle_target_customized(MuscleGroup::Chest));
        scroll_and_tap(&mut rt, "muscle_row_toggle_chest");
        assert!(rt.find("muscle_use_default_chest").is_some());

        // Tapping "Use default" resets sets & recovery, collapses inputs, and keeps Priority untouched
        scroll_and_tap(&mut rt, "muscle_use_default_chest");
        assert!(rt.find("muscle_tgt_inc_chest").is_none());
        assert!(!rt.state.is_muscle_target_customized(MuscleGroup::Chest));
        let reverted_chest = rt
            .state
            .store
            .list_muscle_targets()
            .unwrap()
            .into_iter()
            .find(|t| t.muscle == MuscleGroup::Chest)
            .unwrap();
        assert_eq!(
            reverted_chest.weekly_target_sets,
            MuscleTarget::standard(MuscleGroup::Chest, 0).weekly_target_sets
        );
        assert_eq!(
            reverted_chest.recovery_hours,
            MuscleTarget::standard(MuscleGroup::Chest, 0).recovery_hours
        );
        assert!((reverted_chest.priority_weight - SPECIALIZATION_PRIORITY).abs() < 0.001);

        // Reset all restores all 18 rows including Priority and hides the reset button again
        scroll_and_tap(&mut rt, "muscle_targets_reset_btn");
        assert!(rt.state.specialized_muscles().is_empty());
        assert!(rt.state.muscle_editor_note.is_none());
        assert!(rt.find("muscle_targets_reset_btn").is_none());
        let reset_chest = rt
            .state
            .store
            .list_muscle_targets()
            .unwrap()
            .into_iter()
            .find(|t| t.muscle == MuscleGroup::Chest)
            .unwrap();
        assert_eq!(
            reset_chest.weekly_target_sets,
            MuscleTarget::standard(MuscleGroup::Chest, 0).weekly_target_sets
        );
        assert_eq!(
            reset_chest.recovery_hours,
            MuscleTarget::standard(MuscleGroup::Chest, 0).recovery_hours
        );
        assert!((reset_chest.priority_weight - 1.0).abs() < 0.001);

        // Narrow 360x800 sanity render for Settings entry point (scroll Settings if Training Preferences pushes it down)
        let mut rt_narrow = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (360.0, 800.0),
            env,
        );
        rt_narrow.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt_narrow.frame(0.0);
        tap(&mut rt_narrow, "sync_settings_btn", 0.1);
        let mut nt = 0.15f64;
        for _ in 0..8 {
            if let Some((_, y)) = rt_narrow.find("settings_muscle_targets_btn") {
                if (120.0..=720.0).contains(&y) {
                    break;
                }
                rt_narrow.wheel(180.0, 400.0, -240.0);
                nt += 0.01;
                rt_narrow.frame(nt);
            } else {
                break;
            }
        }
        tap(&mut rt_narrow, "settings_muscle_targets_btn", nt + 0.05);
        assert_eq!(
            rt_narrow.state.overlay,
            Overlay::MuscleReadiness {
                tab: MuscleSheetTab::Targets
            }
        );
    }

    #[test]
    fn lookahead_add_remove_sets_updates_rail_and_respects_logged_floor() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        rt.state.set_split(SplitKind::Push, base_ms, &mut Tx::default());
        rt.state.include_warmup = false;
        rt.state.recompute_plan(base_ms);
        rt.frame(0.05);
        tap(&mut rt, "start_workout_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::Workout);

        let initial_rounds = rt.state.active.as_ref().unwrap().blocks[0].total_rounds;
        tap(&mut rt, "up_next_dock", 0.2);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);

        // Increase sets for block 0
        tap(&mut rt, "la_sets_inc_0", 0.3);
        let after_inc = rt.state.active.as_ref().unwrap().blocks[0].total_rounds;
        assert_eq!(after_inc, initial_rounds + 1);

        // Info icon button opens Exercise Info and returns to Lookahead on Back
        tap(&mut rt, "la_info_0", 0.34);
        assert!(matches!(
            rt.state.overlay,
            Overlay::Info {
                block_idx: Some(0),
                slot_idx: Some(0),
                return_to: InfoReturn::Lookahead,
                ..
            }
        ));
        tap(&mut rt, "overlay_close_btn", 0.37);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);
        assert!(rt.find("la_swap_0").is_some());

        // If a superset block exists in the queue, both A1 (slot 0) and A2 (slot 1) have independent Info + Swap buttons
        if let Some(ss_idx) = rt
            .state
            .active
            .as_ref()
            .unwrap()
            .blocks
            .iter()
            .position(|b| b.slots.len() > 1)
        {
            assert!(rt.find(&format!("la_info_{ss_idx}_0")).is_some());
            assert!(rt.find(&format!("la_swap_{ss_idx}_0")).is_some());
            assert!(rt.find(&format!("la_info_{ss_idx}_1")).is_some());
            assert!(rt.find(&format!("la_swap_{ss_idx}_1")).is_some());

            // Scroll the Lookahead queue slightly if A2 is near the bottom edge
            for step in 0..4 {
                if let Some((_, y)) = rt.find(&format!("la_info_{ss_idx}_1")) {
                    if (380.0..=760.0).contains(&y) {
                        break;
                    }
                }
                rt.wheel(206.0, 560.0, -200.0);
                rt.frame(0.372 + step as f64 * 0.004);
            }
            tap(&mut rt, &format!("la_info_{ss_idx}_1"), 0.39);
            assert!(matches!(
                rt.state.overlay,
                Overlay::Info {
                    block_idx: Some(b),
                    slot_idx: Some(1),
                    return_to: InfoReturn::Lookahead,
                    ..
                } if b == ss_idx
            ));
            tap(&mut rt, "overlay_close_btn", 0.395);
            assert_eq!(rt.state.overlay, Overlay::Lookahead);

            tap(&mut rt, &format!("la_swap_{ss_idx}_1"), 0.398);
            assert_eq!(
                rt.state.overlay,
                Overlay::Swap {
                    block_idx: ss_idx,
                    slot_idx: 1,
                }
            );
            tap(&mut rt, "overlay_close_btn", 0.399);
            tap(&mut rt, "up_next_dock", 0.3995);
            assert_eq!(rt.state.overlay, Overlay::Lookahead);
        }

        // Close Lookahead -> active set still shows updated total_rounds
        tap(&mut rt, "overlay_close_btn", 0.4);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(
            rt.state.active.as_ref().unwrap().blocks[0].total_rounds,
            initial_rounds + 1
        );

        // Log Set 1, then skip rest -> now 1 set logged, current_round = 2
        tap(&mut rt, "log_set_btn", 0.5);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        tap(&mut rt, "skip_rest_btn", 0.6);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].logged_sets.len(), 1);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].current_round, 2);

        // Also log Set 2, skip rest -> now 2 sets logged on block 0
        tap(&mut rt, "log_set_btn", 1.3);
        tap(&mut rt, "skip_rest_btn", 1.4);
        let logged_after_two = rt.state.active.as_ref().unwrap().blocks[0].logged_sets.len();
        assert_eq!(logged_after_two, 2);

        // Open Lookahead and decrement repeatedly on block 0 -> must NEVER drop below 2 logged sets!
        tap(&mut rt, "up_next_dock", 1.5);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);
        // Remember if block 0 was a superset, completed_rounds counts full rounds
        let expected_floor =
            block_min_rounds(&rt.state.active.as_ref().unwrap().blocks[0]);
        for i in 0..5 {
            tap(&mut rt, "la_sets_dec_0", 1.6 + i as f64 * 0.05);
            assert_eq!(rt.state.overlay, Overlay::Lookahead);
        }
        let blk0 = &rt.state.active.as_ref().unwrap().blocks[0];
        assert!(
            blk0.total_rounds >= expected_floor,
            "total_rounds ({}) dropped below logged floor ({expected_floor})",
            blk0.total_rounds
        );
    }

    #[test]
    fn removing_sets_never_finishes_an_exercise_or_the_workout() {
        let base_ms: i64 = 1_798_500_000_000;
        let mut s = State::new_in_memory(base_ms);
        let mut tx = Tx::default();
        s.include_warmup = false;
        s.include_stretch = false;
        s.recompute_plan(base_ms);
        s.plan.blocks.retain(|b| b.execution_mode == ExecutionMode::Sequential);
        s.plan.blocks.truncate(1);
        s.plan.blocks[0].sets = 3;
        s.start_workout(base_ms, &mut tx);

        s.log_current_set(base_ms + 5_000, &mut tx);
        assert_eq!(s.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        for _ in 0..3 {
            s.adjust_active_block_sets(0, -1, base_ms + 6_000, &mut tx);
        }
        let blk = &s.active.as_ref().unwrap().blocks[0];
        assert_eq!((blk.total_rounds, blk.completed), (2, false));
        assert_eq!(s.screen, Screen::Workout);

        // The remaining set can still be logged, and logging it is what finishes the workout.
        s.skip_rest(base_ms + 7_000, &mut tx);
        s.log_current_set(base_ms + 20_000, &mut tx);
        assert_eq!(s.active.as_ref().unwrap().all_session_sets.len(), 2);
        assert_eq!(s.screen, Screen::Summary);

        // Myo-reps: on the last set's short pause every round is already logged. "−" must neither
        // finish the block nor raise the total.
        let mut s = State::new_in_memory(base_ms);
        s.include_warmup = false;
        s.include_stretch = false;
        s.plan.blocks.truncate(1);
        s.plan.blocks[0].execution_mode = ExecutionMode::Cluster;
        s.plan.blocks[0].exercises.truncate(1);
        s.plan.blocks[0].sets = 1;
        s.start_workout(base_ms, &mut tx);
        s.log_current_set(base_ms + 5_000, &mut tx);
        assert_eq!(s.active.as_ref().unwrap().phase, WorkoutPhase::ShortPause);
        s.adjust_active_block_sets(0, -1, base_ms + 6_000, &mut tx);
        let active = s.active.as_ref().unwrap();
        assert_eq!((active.blocks[0].total_rounds, active.blocks[0].completed), (1, false));
        assert_eq!(active.phase, WorkoutPhase::ShortPause);
    }

    #[test]
    fn exercises_added_on_today_survive_plan_rebuilds_until_the_workout_starts() {
        let base_ms: i64 = 1_798_500_000_000;
        let mut s = State::new_in_memory(base_ms);
        let mut tx = Tx::default();
        let tail = |s: &State, n: usize| -> Vec<String> {
            s.plan.blocks[s.plan.blocks.len() - n..]
                .iter()
                .map(|b| b.exercises[0].exercise_id.clone())
                .collect()
        };
        let ids: Vec<String> = s
            .filtered_add_exercise_candidates(4)
            .iter()
            .map(|(ex, _)| ex.id.clone())
            .collect();
        for id in &ids[..2] {
            s.add_exercise_to_session(AddExerciseTarget::TodayPlan, id, base_ms, &mut tx);
        }
        assert_eq!(tail(&s, 2), ids[..2]);

        s.set_split(SplitKind::Push, base_ms, &mut tx);
        assert_eq!(tail(&s, 2), ids[..2]);
        s.set_duration(30, base_ms, &mut tx);
        assert_eq!(tail(&s, 2), ids[..2]);
        s.toggle_warmup(base_ms, &mut tx);
        assert_eq!(tail(&s, 2), ids[..2]);

        // The estimate covers the added blocks after a rebuild, without double counting.
        let with_added = s.plan.estimated_duration_min;
        s.recompute_plan(base_ms);
        assert_eq!(s.plan.estimated_duration_min, with_added);
        let added = std::mem::take(&mut s.added_plan_exercise_ids);
        s.recompute_plan(base_ms);
        assert!(s.plan.estimated_duration_min < with_added);
        s.added_plan_exercise_ids = added;
        s.recompute_plan(base_ms);

        // Swapping an added exercise sticks too; excluding one drops it.
        let last = s.plan.blocks.len() - 1;
        s.apply_swap(last, 0, &ids[2], base_ms, &mut tx);
        s.recompute_plan(base_ms);
        assert_eq!(tail(&s, 2), [ids[0].clone(), ids[2].clone()]);
        s.set_exercise_preference(&ids[0], ExercisePreference::Excluded, base_ms, &mut tx);
        assert_eq!(s.added_plan_exercise_ids, [ids[2].clone()]);
        assert_eq!(tail(&s, 1), [ids[2].clone()]);

        // Starting the workout uses them up, so they don't leak into the next plan.
        s.start_workout(base_ms, &mut tx);
        let active = s.active.as_ref().unwrap();
        assert_eq!(active.blocks.last().unwrap().slots[0].exercise_id, ids[2]);
        assert!(s.added_plan_exercise_ids.is_empty());
    }

    #[test]
    fn add_ad_hoc_exercise_to_today_and_mid_workout_persists_to_sqlite() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // 1. Add an exercise on Today Plan
        let blocks_before = rt.state.plan.blocks.len();
        let est_before = rt.state.plan.estimated_duration_min;
        // Scroll Today down to reach today_add_exercise_btn cleanly
        for step_i in 0..6 {
            if let Some((_, y)) = rt.find("today_add_exercise_btn") {
                if y >= 100.0 && y <= 820.0 {
                    break;
                }
            }
            rt.wheel(200.0, 450.0, -240.0);
            rt.frame(0.05 + step_i as f64 * 0.01);
        }
        tap(&mut rt, "today_add_exercise_btn", 0.2);
        assert_eq!(
            rt.state.overlay,
            Overlay::AddExercisePicker {
                target: AddExerciseTarget::TodayPlan
            }
        );

        let first_today_id = rt
            .state
            .filtered_add_exercise_candidates(1)
            .first()
            .expect("at least one available exercise")
            .0
            .id
            .clone();
        tap(&mut rt, &format!("add_ex_pick_{first_today_id}"), 0.3);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.plan.blocks.len(), blocks_before + 1);
        assert!(rt.state.plan.estimated_duration_min > est_before);

        // Test empty-state recovery button when searching nonsense
        tap(&mut rt, "today_add_exercise_btn", 0.35);
        rt.state.add_exercise_search = TextEdit::new("zzzz-nonexistent-xyz");
        rt.invalidate();
        rt.frame(0.4);
        assert!(rt.state.filtered_add_exercise_candidates(10).is_empty());
        tap(&mut rt, "add_ex_show_all_btn", 0.45);
        assert!(!rt.state.add_exercise_available_only);
        tap(&mut rt, "overlay_close_btn", 0.5);

        // 2. Start workout and add an ad-hoc exercise mid-workout from Lookahead
        rt.state.include_warmup = false;
        rt.frame(0.55);
        tap(&mut rt, "start_workout_btn", 0.6);
        assert_eq!(rt.state.screen, Screen::Workout);
        let session_id = rt.state.active.as_ref().unwrap().session_id.clone();
        let active_blocks_before = rt.state.active.as_ref().unwrap().blocks.len();

        tap(&mut rt, "up_next_dock", 0.7);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);
        tap(&mut rt, "la_add_exercise_btn", 0.8);
        assert_eq!(
            rt.state.overlay,
            Overlay::AddExercisePicker {
                target: AddExerciseTarget::ActiveWorkout
            }
        );

        let added_ex_id = rt
            .state
            .filtered_add_exercise_candidates(5)
            .last()
            .expect("candidate present")
            .0
            .id
            .clone();
        tap(&mut rt, &format!("add_ex_pick_{added_ex_id}"), 0.9);
        assert_eq!(rt.state.overlay, Overlay::Lookahead);

        let active = rt.state.active.as_ref().unwrap();
        assert_eq!(active.blocks.len(), active_blocks_before + 1);
        let added_block_id = active.blocks.last().unwrap().block_id.clone();
        assert_eq!(active.blocks.last().unwrap().slots[0].exercise_id, added_ex_id);

        // Verify persisted in SQLite
        let db_blocks = rt.state.store.list_exercise_blocks(&session_id).unwrap();
        assert!(
            db_blocks
                .iter()
                .any(|b| b.id == added_block_id && b.planned_exercise_id == added_ex_id),
            "newly added block should be persisted in SQLite exercise_blocks"
        );

        // Verify completing all prior blocks reaches the added block and allows logging it
        for step in 0..active_blocks_before {
            if rt.state.overlay != Overlay::Lookahead {
                tap(&mut rt, "up_next_dock", 1.0 + step as f64 * 0.2);
            }
            tap(&mut rt, "complete_early_btn", 1.1 + step as f64 * 0.2);
        }
        assert_eq!(rt.state.screen, Screen::Workout);
        assert_eq!(
            rt.state.active.as_ref().unwrap().blocks[rt.state.active.as_ref().unwrap().block_idx]
                .block_id,
            added_block_id
        );
        let t_log = 1.2 + active_blocks_before as f64 * 0.2 + 0.75;
        tap(&mut rt, "log_set_btn", t_log);
        assert_eq!(
            rt.state.active.as_ref().unwrap().all_session_sets.last().unwrap().exercise_id,
            added_ex_id
        );
    }
    #[test]
    fn equipment_manager_and_add_equipment_support_search_and_category_filtering() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (360.0, 800.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        tap(&mut rt, "equipment_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::EquipmentManager);
        assert!(rt.find("eq_card_dumbbell_pair").is_some());
        assert!(rt.find("eq_card_pullup_bar").is_some());
        assert!(rt.find("eq_card_resistance_bands").is_some());

        // Filter chips fit cleanly inside 360dp narrow viewport
        for cat in EquipmentFilterCategory::ALL {
            let key = format!("eq_cat_{}", cat.key_suffix());
            let (cx, _cy) = rt
                .find(&key)
                .unwrap_or_else(|| panic!("expected category chip `{key}`"));
            assert!(cx < 350.0, "chip `{key}` overflowed 360dp right edge: x={cx}");
        }

        // Category filter: Bands & Gear shows only resistance_bands
        tap(&mut rt, "eq_cat_bands", 0.2);
        assert_eq!(rt.state.eq_category, EquipmentFilterCategory::BandsAndGear);
        assert!(rt.find("eq_card_resistance_bands").is_some());
        assert!(rt.find("eq_card_dumbbell_pair").is_none());
        assert!(rt.find("eq_card_pullup_bar").is_none());

        // Reset to All and search "dumb"
        tap(&mut rt, "eq_cat_all", 0.3);
        rt.state.eq_search = TextEdit::new("dumb");
        rt.invalidate();
        rt.frame(0.35);
        assert!(rt.find("eq_card_dumbbell_pair").is_some());
        assert!(rt.find("eq_card_pullup_bar").is_none());
        assert!(rt.find("eq_card_resistance_bands").is_none());
        assert!(rt.find("eq_search_clear").is_some());

        // Non-matching search shows empty filtered state with Clear Filters button
        rt.state.eq_search = TextEdit::new("nonexistent-machine-xyz");
        rt.invalidate();
        rt.frame(0.4);
        assert!(rt.find("eq_card_dumbbell_pair").is_none());
        assert!(rt.find("eq_clear_filters_btn").is_some());
        tap(&mut rt, "eq_clear_filters_btn", 0.45);
        assert_eq!(rt.state.eq_search.text, "");
        assert_eq!(rt.state.eq_category, EquipmentFilterCategory::All);
        assert!(rt.find("eq_card_dumbbell_pair").is_some());
        assert!(rt.find("eq_card_pullup_bar").is_some());

        // Add Equipment modal filtering: Cardio & Conditioning
        tap(&mut rt, "eq_add_gear_btn", 0.5);
        assert_eq!(rt.state.overlay, Overlay::AddEquipment);
        assert!(rt.find("add_eq_row_olympic_barbell").is_some());
        tap(&mut rt, "add_eq_cat_cardio", 0.6);
        assert_eq!(
            rt.state.add_eq_category,
            EquipmentFilterCategory::CardioAndConditioning
        );
        assert!(rt.find("add_eq_row_ski_erg").is_some());
        assert!(rt.find("add_eq_row_rower").is_some());
        assert!(rt.find("add_eq_row_olympic_barbell").is_none());

        // Empty filter inside Add Equipment + Clear Filters
        rt.state.add_eq_search = TextEdit::new("zzz-not-real");
        rt.invalidate();
        rt.frame(0.65);
        assert!(rt.find("add_eq_row_ski_erg").is_none());
        tap(&mut rt, "add_eq_clear_filters_btn", 0.7);
        assert_eq!(rt.state.add_eq_search.text, "");
        assert_eq!(rt.state.add_eq_category, EquipmentFilterCategory::All);
        assert!(rt.find("add_eq_row_olympic_barbell").is_some());
    }

    #[test]
    fn location_picker_renames_location_and_switches_default_across_relaunch() {
        let base_ms: i64 = 1_798_500_000_000;
        let tmp_db = std::env::temp_dir().join(format!(
            "anyset_issue31_loc_test_{}.sqlite",
            Uuid::now_v7()
        ));
        let _ = std::fs::remove_file(&tmp_db);

        let store = LocalStore::open(&tmp_db, "test-device").unwrap();
        let state = State::from_store_with_label(
            load_catalog(),
            store,
            base_ms,
            "temp test db".into(),
        );
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Initially Home Gym is default & active
        assert_eq!(rt.state.active_location_id, HOME_LOC_ID);
        assert!(
            rt.state
                .locations
                .iter()
                .find(|l| l.id == HOME_LOC_ID)
                .unwrap()
                .is_default
        );

        // Open Location Picker, test clear/empty validation + Back to list, then rename Commercial Gym -> "Lifetime Fitness"
        tap(&mut rt, "location_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::LocationPicker);
        tap(&mut rt, &format!("loc_rename_{}", crate::seed::GYM_LOC_ID), 0.15);
        assert_eq!(
            rt.state.renaming_location_id.as_deref(),
            Some(crate::seed::GYM_LOC_ID)
        );
        assert!(rt.find("loc_rename_input").is_some());
        // Clear button empties the field and surfaces inline validation
        tap(&mut rt, "loc_rename_clear_btn", 0.18);
        assert!(rt.state.rename_location_input.text.is_empty());
        assert!(rt.find("loc_rename_error").is_some());
        // Header Back returns to the Locations list without closing the sheet
        tap(&mut rt, "overlay_close_btn", 0.2);
        assert_eq!(rt.state.overlay, Overlay::LocationPicker);
        assert_eq!(rt.state.renaming_location_id, None);

        // Re-open Rename for Commercial Gym and save "Lifetime Fitness"
        tap(&mut rt, &format!("loc_rename_{}", crate::seed::GYM_LOC_ID), 0.22);
        assert_eq!(
            rt.state.renaming_location_id.as_deref(),
            Some(crate::seed::GYM_LOC_ID)
        );
        rt.state.rename_location_input = TextEdit::new("Lifetime Fitness");
        rt.invalidate();
        rt.frame(0.25);
        tap(&mut rt, "loc_rename_save_btn", 0.3);
        assert_eq!(rt.state.renaming_location_id, None);
        assert_eq!(
            rt.state
                .locations
                .iter()
                .find(|l| l.id == crate::seed::GYM_LOC_ID)
                .unwrap()
                .name,
            "Lifetime Fitness"
        );

        // Set Lifetime Fitness as default location
        tap(
            &mut rt,
            &format!("loc_set_default_{}", crate::seed::GYM_LOC_ID),
            0.4,
        );
        assert!(
            rt.state
                .locations
                .iter()
                .find(|l| l.id == crate::seed::GYM_LOC_ID)
                .unwrap()
                .is_default
        );
        assert!(
            !rt.state
                .locations
                .iter()
                .find(|l| l.id == HOME_LOC_ID)
                .unwrap()
                .is_default
        );
        // Set Default button hides on the active default location
        assert!(rt.find(&format!("loc_set_default_{}", crate::seed::GYM_LOC_ID)).is_none());
        assert!(rt.find(&format!("loc_set_default_{HOME_LOC_ID}")).is_some());

        drop(rt);

        // Reopen fresh State against the same SQLite database — simulates cold launch
        let reopened_store = LocalStore::open(&tmp_db, "test-device").unwrap();
        let reopened = State::from_store_with_label(
            load_catalog(),
            reopened_store,
            base_ms + 5_000,
            "temp test db".into(),
        );
        assert_eq!(reopened.active_location_id, crate::seed::GYM_LOC_ID);
        assert_eq!(
            reopened.active_location().unwrap().name,
            "Lifetime Fitness"
        );
        assert!(reopened.active_location().unwrap().is_default);

        let _ = std::fs::remove_file(&tmp_db);
    }

    #[test]
    fn long_rest_rep_correction_undo_and_ledger_edit_delete_persist_to_sqlite() {
        let base_ms: i64 = 1_798_500_000_000;
        let vw = 360.0f32;
        let vh = 800.0f32;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(State::new_in_memory(base_ms), view::view, (vw, vh), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        let rect_of = |rt: &Runtime<State>, key: &str| -> [f32; 4] {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("expected rect for key `{key}`"))
        };

        // Start Push workout without warmup -> ActiveSet Set 1
        rt.state.set_split(SplitKind::Push, base_ms, &mut Tx::default());
        rt.state.include_warmup = false;
        rt.state.recompute_plan(base_ms);
        rt.frame(0.05);
        tap(&mut rt, "start_workout_btn", 0.1);
        assert_eq!(rt.state.screen, Screen::Workout);

        let orig_reps = rt.state.active.as_ref().unwrap().input_reps;
        let orig_weight = rt.state.active.as_ref().unwrap().input_weight_lb;
        let block_id = rt.state.active.as_ref().unwrap().blocks[0].block_id.clone();

        // Log Set 1 -> enters LongRest
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 1_000) as u64));
        rt.frame(0.15);
        tap(&mut rt, "log_set_btn", 0.2);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        assert_eq!(rt.state.store.list_sets_for_block(&block_id).unwrap().len(), 1);

        // Narrow 360dp bounds check for Long Rest last-set row (Edit icon only — no inline rep/undo controls)
        for key in [
            "rest_last_set_bar",
            "rest_edit_last_set_btn",
            "rir_set_0",
            "rir_set_3",
            "up_next_dock",
        ] {
            let r = rect_of(&rt, key);
            assert!(
                r[0] >= 0.0 && r[0] + r[2] <= vw + 0.5 && r[1] + r[3] <= vh + 0.5,
                "{key} overflowed 360x800 viewport: rect={r:?}"
            );
        }
        assert!(rt.find("rest_reps_dec").is_none());
        assert!(rt.find("rest_reps_inc").is_none());
        assert!(rt.find("rest_undo_set_btn").is_none());

        // Tap Edit icon during Long Rest -> opens the same Edit Logged Set bottom sheet, increments reps & saves
        tap(&mut rt, "rest_edit_last_set_btn", 0.25);
        assert!(matches!(rt.state.overlay, Overlay::EditLoggedSet { .. }));
        tap(&mut rt, "edit_set_reps_inc", 0.3);
        tap(&mut rt, "edit_set_save_btn", 0.35);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        let sets_after_inc = rt.state.store.list_sets_for_block(&block_id).unwrap();
        assert_eq!(sets_after_inc[0].actual_reps, Some(orig_reps + 1));

        // Open Edit sheet again during Long Rest and tap DELETE SET -> cancels rest and restores ActiveSet inputs
        tap(&mut rt, "rest_edit_last_set_btn", 0.38);
        assert!(matches!(rt.state.overlay, Overlay::EditLoggedSet { .. }));
        tap(&mut rt, "edit_set_delete_btn", 0.42);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].current_round, 1);
        assert!(rt.state.active.as_ref().unwrap().blocks[0].logged_sets.is_empty());
        assert_eq!(rt.state.store.list_sets_for_block(&block_id).unwrap().len(), 0);
        assert_eq!(rt.state.active.as_ref().unwrap().input_reps, orig_reps + 1);
        assert!((rt.state.active.as_ref().unwrap().input_weight_lb - orig_weight).abs() < 0.01);

        // Re-log Set 1 and skip rest -> ActiveSet Set 2 with tappable ledger row
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 3_000) as u64));
        rt.frame(0.5);
        tap(&mut rt, "log_set_btn", 0.6);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::LongRest);
        tap(&mut rt, "skip_rest_btn", 0.7);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ActiveSet);
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].current_round, 2);

        let set1_id = rt.state.active.as_ref().unwrap().blocks[0].logged_sets[0]
            .set_id
            .clone();
        let set1_orig_total_lb = rt.state.store.list_sets_for_block(&block_id).unwrap()[0]
            .actual_weight_lb
            .unwrap();
        let set1_row_key = format!("logged_set_row_{set1_id}");
        tap(&mut rt, &set1_row_key, 0.8);
        assert!(matches!(rt.state.overlay, Overlay::EditLoggedSet { .. }));

        // Verify Edit Logged Set bottom sheet fits cleanly at 360x800
        let panel_rect = rect_of(&rt, "edit_logged_set_sheet_panel");
        assert!(
            ((panel_rect[1] + panel_rect[3]) - vh).abs() <= 1.0,
            "edit_logged_set_sheet_panel should sit flush at bottom: panel={panel_rect:?}"
        );

        // Edit weight down, reps up, RIR -> 1, save -> verify SQLite reflects changes
        tap(&mut rt, "edit_set_weight_dec", 0.9);
        tap(&mut rt, "edit_set_reps_inc", 1.0);
        tap(&mut rt, "edit_set_rir_1", 1.1);
        tap(&mut rt, "edit_set_save_btn", 1.2);
        assert_eq!(rt.state.overlay, Overlay::None);

        let edited = rt.state.store.list_sets_for_block(&block_id).unwrap();
        assert_eq!(edited.len(), 1);
        assert!(
            edited[0].actual_weight_lb.unwrap() < set1_orig_total_lb,
            "expected edited weight < {set1_orig_total_lb}, got {:?}",
            edited[0].actual_weight_lb
        );
        assert_eq!(edited[0].actual_reps, Some(orig_reps + 2));
        assert_eq!(edited[0].actual_rir, Some(1.0));

        // Re-open edit sheet -> delete set -> removed from SQLite & round resets to 1
        tap(&mut rt, &set1_row_key, 1.3);
        assert!(matches!(rt.state.overlay, Overlay::EditLoggedSet { .. }));
        tap(&mut rt, "edit_set_delete_btn", 1.4);
        assert_eq!(rt.state.overlay, Overlay::None);
        assert_eq!(rt.state.store.list_sets_for_block(&block_id).unwrap().len(), 0);
        assert!(rt.state.active.as_ref().unwrap().blocks[0].logged_sets.is_empty());
        assert_eq!(rt.state.active.as_ref().unwrap().blocks[0].current_round, 1);
    }

    #[test]
    fn short_pause_burst_rep_picker_logs_custom_myo_mini_reps() {
        let base_ms: i64 = 1_798_500_000_000;
        let vw = 360.0f32;
        let vh = 800.0f32;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(State::new_in_memory(base_ms), view::view, (vw, vh), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        let rect_of = |rt: &Runtime<State>, key: &str| -> [f32; 4] {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("expected rect for key `{key}`"))
        };

        rt.state.set_split(SplitKind::Push, base_ms, &mut Tx::default());
        rt.state.include_warmup = false;
        rt.state.recompute_plan(base_ms);
        rt.frame(0.05);
        tap(&mut rt, "start_workout_btn", 0.1);

        let block_id = {
            let active = rt.state.active.as_mut().unwrap();
            active.blocks[0].execution_mode = ExecutionMode::Cluster;
            active.blocks[0].total_rounds = 3;
            active.input_reps = 17;
            active.blocks[0].block_id.clone()
        };

        // Log opening set -> enters Short Pause Burst 1 defaulting to 4 mini-reps
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 1_000) as u64));
        rt.frame(0.15);
        tap(&mut rt, "log_set_btn", 0.2);
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ShortPause);
        assert_eq!(rt.state.active.as_ref().unwrap().short_pause_burst, 1);
        assert_eq!(rt.state.active.as_ref().unwrap().input_reps, 4);

        // Verify all Short Pause burst picker & dock controls fit cleanly at 360x800
        for key in [
            "short_pause_ledger",
            "end_short_pause_btn",
            "hands_free_myo_toggle",
            "burst_reps_3",
            "burst_reps_4",
            "burst_reps_5",
            "burst_reps_6",
            "burst_reps_7",
            "go_now_btn",
            "up_next_dock",
        ] {
            let r = rect_of(&rt, key);
            assert!(
                r[0] >= 0.0 && r[0] + r[2] <= vw + 0.5 && r[1] + r[3] <= vh + 0.5,
                "{key} overflowed 360x800 viewport: rect={r:?}"
            );
        }

        // Select 6 mini-reps and log Burst 1
        tap(&mut rt, "burst_reps_6", 0.3);
        assert_eq!(rt.state.active.as_ref().unwrap().input_reps, 6);

        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 3_000) as u64));
        rt.frame(0.4);
        tap(&mut rt, "go_now_btn", 0.5);

        // SQLite should contain opening working set (17) + MyoMini burst 1 (6)
        let db_sets = rt.state.store.list_sets_for_block(&block_id).unwrap();
        assert_eq!(db_sets.len(), 2);
        assert_eq!(db_sets[0].set_kind, SetKind::Working);
        assert_eq!(db_sets[0].actual_reps, Some(17));
        assert_eq!(db_sets[1].set_kind, SetKind::MyoMini);
        assert_eq!(db_sets[1].actual_reps, Some(6));

        // Burst 2 preserves user's chosen burst rep count (6) instead of resetting to 4
        assert_eq!(rt.state.active.as_ref().unwrap().phase, WorkoutPhase::ShortPause);
        assert_eq!(rt.state.active.as_ref().unwrap().short_pause_burst, 2);
        assert_eq!(rt.state.active.as_ref().unwrap().input_reps, 6);
    }

    #[test]
    fn warmup_progresses_from_mobility_drills_to_ramps_and_supports_one_tap_skip() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        rt.wheel(206.0, 400.0, -400.0);
        rt.frame(0.05);
        tap(&mut rt, "split_lower", 0.1);
        assert!(
            !rt.state.plan.warmup_drills.is_empty(),
            "expected joint-matched mobility drills on Lower warm-up"
        );
        let drill_count = rt.state.plan.warmup_drills.len();
        let ramp_count = rt.state.plan.warmup_ramp.len();
        assert!(ramp_count > 0, "expected load ramp sets after mobility drills");

        tap(&mut rt, "start_workout_btn", 0.2);
        assert_eq!(rt.state.screen, Screen::Warmup);
        assert_eq!(rt.state.active.as_ref().unwrap().warmup_drill_idx, 0);
        assert!(
            rt.find("warmup_drill_illus_frame").is_some(),
            "mobility drill screen should render RepDB illustration faceplate"
        );

        // Complete all mobility drills -> automatically transitions to Phase 2 (load ramps)
        for i in 0..drill_count {
            tap(&mut rt, "log_warmup_btn", 0.3 + (i as f64) * 0.1);
            if i + 1 < drill_count {
                assert_eq!(rt.state.screen, Screen::Warmup);
                assert_eq!(rt.state.active.as_ref().unwrap().warmup_drill_idx, i + 1);
            }
        }
        assert_eq!(rt.state.screen, Screen::Warmup);
        assert_eq!(
            rt.state.active.as_ref().unwrap().warmup_drill_idx,
            drill_count
        );
        assert_eq!(rt.state.active.as_ref().unwrap().warmup_idx, 0);

        // Complete load ramps -> lands on ActiveSet
        for i in 0..ramp_count {
            tap(&mut rt, "log_warmup_btn", 0.8 + (i as f64) * 0.1);
        }
        assert_eq!(rt.state.screen, Screen::Workout);

        // Start a second session and verify 1-tap Skip still jumps directly to Workout
        let mut rt2 = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt2.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt2.frame(0.0);
        rt2.wheel(206.0, 400.0, -400.0);
        rt2.frame(0.05);
        tap(&mut rt2, "split_lower", 0.1);
        tap(&mut rt2, "start_workout_btn", 0.2);
        assert_eq!(rt2.state.screen, Screen::Warmup);
        tap(&mut rt2, "skip_warmup_btn", 0.3);
        assert_eq!(rt2.state.screen, Screen::Workout);
    }

    #[test]
    fn stretch_timer_persists_45s_fires_alert_and_switches_unilateral_sides() {
        let base_ms: i64 = 1_798_500_000_000;
        let recorder = RecordingPlatformBridge::default();
        let mut st = State::new_in_memory_with_platform(base_ms, Box::new(recorder.clone()));
        st.include_warmup = false;
        st.include_stretch = true;
        st.recompute_plan(base_ms);
        st.start_workout(base_ms, &mut Tx::default());

        let uni_id = st
            .catalog
            .all()
            .find(|e| {
                e.category == anyset_domain::ExerciseCategory::Stretching
                    && e.is_unilateral
                    && anyset_engine::exercise_available(e, &st.location_equipment)
            })
            .expect("unilateral stretch exists in RepDB")
            .id
            .clone();
        let other_id = st
            .catalog
            .all()
            .find(|e| {
                e.category == anyset_domain::ExerciseCategory::Stretching
                    && e.id != uni_id
                    && anyset_engine::exercise_available(e, &st.location_equipment)
            })
            .expect("second stretch exists")
            .id
            .clone();
        if let Some(active) = &mut st.active {
            active.stretch_ids = vec![uni_id, other_id];
            active.stretch_idx = 0;
            active.stretch_side = 0;
            active.stretch_started_at_ms = Some(base_ms);
            active.stretch_alert_fired = false;
        }
        st.screen = Screen::Stretch;
        let _ = recorder.take_calls();

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(st, view::view, (412.0, 915.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        assert!(rt.find("stretch_side_badge").is_some());
        assert!(
            rt.find("stretch_illus_frame").is_some(),
            "stretch screen should render RepDB illustration faceplate"
        );
        tap(&mut rt, "stretch_dur_45", 0.1);
        assert_eq!(rt.state.stretch_hold_sec, 45);
        assert_eq!(
            rt.state
                .store
                .get_setting("stretch_hold_sec")
                .unwrap()
                .as_deref(),
            Some("45")
        );

        tap(&mut rt, "stretch_auto_toggle", 0.2);
        assert!(!rt.state.stretch_auto_advance);
        assert_eq!(
            rt.state
                .store
                .get_setting("stretch_auto_advance")
                .unwrap()
                .as_deref(),
            Some("0")
        );
        tap(&mut rt, "stretch_auto_toggle", 0.3);
        assert!(rt.state.stretch_auto_advance);

        let mut tx = Tx::default();
        let fired = rt.state.poll_timers(base_ms + 46_000, &mut tx);
        assert!(fired);
        let calls = recorder.take_calls();
        assert!(
            calls.iter().any(|c| matches!(
                c,
                RecordedPlatformCall::PlayAlert {
                    kind: TimerKind::ShortPause,
                    ..
                }
            )),
            "expected stretch completion alert via PlatformBridge, got {calls:?}"
        );
        let active = rt.state.active.as_ref().unwrap();
        assert_eq!(active.stretch_idx, 0);
        assert_eq!(active.stretch_side, 1);
        assert!(!active.stretch_alert_fired);

        tap(&mut rt, "prev_stretch_btn", 0.4);
        assert_eq!(rt.state.active.as_ref().unwrap().stretch_side, 0);
        tap(&mut rt, "skip_stretch_btn", 0.5);
        assert_eq!(rt.state.active.as_ref().unwrap().stretch_idx, 1);
        assert_eq!(rt.state.active.as_ref().unwrap().stretch_side, 0);
    }

    #[test]
    fn active_set_displays_visual_tempo_for_high_reps_and_global_setting_toggles_it() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (412.0, 915.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        assert!(
            rt.state.show_high_rep_tempo_cues,
            "high-rep tempo cues should default to ON"
        );

        rt.wheel(206.0, 400.0, -400.0);
        rt.frame(0.05);
        tap(&mut rt, "split_push", 0.1);
        rt.state.include_warmup = false;
        rt.state.recompute_plan(base_ms);
        tap(&mut rt, "start_workout_btn", 0.2);
        assert_eq!(rt.state.screen, Screen::Workout);
        // Standard rep range (<15) has no tempo strip.
        assert!(rt.find("active_tempo_cue").is_none());

        // Exercise Info sheet must NOT show a manual tempo picker.
        tap(&mut rt, "info_btn", 0.3);
        assert!(rt.find("info_tempo_section").is_none());

        // High-rep set (15+ reps) automatically gets the visual tempo strip + Beat toggle.
        {
            let ex_id = rt.state.active.as_ref().unwrap().blocks[0].slots[0]
                .exercise_id
                .clone();
            let spec = rt.state.catalog.get(&ex_id).unwrap().clone();
            let high_rep = prescribe_exercise(
                &rt.state.catalog,
                &spec,
                &rt.state.location_equipment,
                202.0,
                2.0,
            );
            assert!(high_rep.reps_min >= 15);
            assert_eq!(high_rep.tempo_cue.as_deref(), Some("3-1-1-0"));
            rt.state.active.as_mut().unwrap().blocks[0].slots[0] = high_rep;
        }
        tap(&mut rt, "overlay_close_btn", 0.4);

        assert!(rt.find("active_tempo_cue").is_some());
        assert!(rt.find("tempo_metronome_toggle").is_none());

        // Open Settings via Today and toggle global high-rep tempo cues OFF.
        tap(&mut rt, "workout_back_today_btn", 0.7);
        tap(&mut rt, "sync_settings_btn", 0.8);
        rt.wheel(206.0, 500.0, -300.0);
        rt.frame(0.85);
        tap(&mut rt, "pref_high_rep_tempo_toggle", 0.9);
        assert!(!rt.state.show_high_rep_tempo_cues);
        assert_eq!(
            rt.state
                .store
                .get_setting("show_high_rep_tempo_cues")
                .unwrap()
                .as_deref(),
            Some("0")
        );
        tap(&mut rt, "overlay_close_btn", 1.0);
        tap(&mut rt, "resume_workout_btn", 1.1);
        assert!(rt.find("active_tempo_cue").is_none());

        // Toggle global setting back ON and verify the visual tempo strip returns.
        tap(&mut rt, "workout_back_today_btn", 1.2);
        tap(&mut rt, "sync_settings_btn", 1.3);
        rt.wheel(206.0, 500.0, -300.0);
        rt.frame(1.35);
        tap(&mut rt, "pref_high_rep_tempo_toggle", 1.4);
        assert!(rt.state.show_high_rep_tempo_cues);
        tap(&mut rt, "overlay_close_btn", 1.5);
        tap(&mut rt, "resume_workout_btn", 1.6);
        assert!(rt.find("active_tempo_cue").is_some());
    }

    #[test]
    fn settings_global_pre_set_warmups_and_mode_persist_across_restart() {
        let db_path =
            std::env::temp_dir().join(format!("anyset-preset-warmups-{}.sqlite", Uuid::now_v7()));
        let base_ms = 1_798_500_000_000i64;
        let state = State::from_store_with_label(
            load_catalog(),
            LocalStore::open(&db_path, "test-client").unwrap(),
            base_ms,
            "test-db".into(),
        );
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        assert!(!rt.state.default_pre_set_warmups);
        assert!(!rt.state.include_pre_set_warmups);
        assert_eq!(
            rt.state.default_pre_set_warmup_mode,
            PreSetWarmupMode::SmartPerLift
        );

        // Open Settings and enable global Pre-Set Warm-ups + switch mode to PerMovementPattern.
        tap(&mut rt, "sync_settings_btn", 0.1);
        rt.wheel(180.0, 500.0, -420.0);
        rt.frame(0.15);
        tap(&mut rt, "pref_pre_set_warmups_toggle", 0.2);
        assert!(rt.state.default_pre_set_warmups);
        assert!(rt.state.include_pre_set_warmups);
        assert_eq!(
            rt.state
                .store
                .get_setting("pre_set_warmups_enabled")
                .unwrap()
                .as_deref(),
            Some("1")
        );

        // Info icon next to "Pre-Set Warm-up Style" toggles the inline explanation card.
        assert!(rt.find("pre_set_warmup_style_info_card").is_none());
        tap(&mut rt, "pref_pre_set_warmup_style_info", 0.25);
        assert!(rt.state.show_pre_set_warmup_style_info);
        assert!(rt.find("pre_set_warmup_style_info_card").is_some());
        tap(&mut rt, "pref_pre_set_warmup_style_info", 0.28);
        assert!(!rt.state.show_pre_set_warmup_style_info);
        assert!(rt.find("pre_set_warmup_style_info_card").is_none());

        tap(&mut rt, "pref_pre_set_warmup_pattern", 0.3);
        assert_eq!(
            rt.state.default_pre_set_warmup_mode,
            PreSetWarmupMode::PerMovementPattern
        );
        assert_eq!(
            rt.state.pre_set_warmup_mode,
            PreSetWarmupMode::PerMovementPattern
        );
        assert_eq!(
            rt.state
                .store
                .get_setting("pre_set_warmup_mode")
                .unwrap()
                .as_deref(),
            Some("per_movement_pattern")
        );

        // Reloading from SQLite restores both global settings cleanly.
        let reloaded = State::from_store_with_label(
            load_catalog(),
            LocalStore::open(&db_path, "test-client").unwrap(),
            base_ms + 5_000,
            "test-db".into(),
        );
        assert!(reloaded.default_pre_set_warmups);
        assert!(reloaded.include_pre_set_warmups);
        assert_eq!(
            reloaded.default_pre_set_warmup_mode,
            PreSetWarmupMode::PerMovementPattern
        );
        assert_eq!(
            reloaded.pre_set_warmup_mode,
            PreSetWarmupMode::PerMovementPattern
        );
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn today_per_workout_pre_set_warmups_and_active_workout_flow() {
        let base_ms = 1_798_500_000_000i64;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(
            State::new_in_memory(base_ms),
            view::view,
            (360.0, 800.0),
            env,
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Scroll Today down to session toggles and turn OFF single pre-workout warm-up,
        // then turn ON per-workout Pre-Set Warm-ups (without altering the global default).
        rt.wheel(180.0, 450.0, -450.0);
        rt.frame(0.05);
        tap(&mut rt, "toggle_warmup", 0.1);
        assert!(!rt.state.include_warmup);
        assert!(rt.find("today_pre_set_warmup_modes").is_none());

        tap(&mut rt, "toggle_pre_set_warmups", 0.2);
        assert!(rt.state.include_pre_set_warmups);
        assert!(
            !rt.state.default_pre_set_warmups,
            "per-workout toggle must not overwrite global default"
        );
        assert!(rt.find("today_pre_set_warmup_modes").is_some());

        // Switch per-workout mode to Per Pattern and back to Smart Per-Lift without changing global default.
        tap(&mut rt, "today_preset_warmup_pattern", 0.3);
        assert_eq!(
            rt.state.pre_set_warmup_mode,
            PreSetWarmupMode::PerMovementPattern
        );
        assert_eq!(
            rt.state.default_pre_set_warmup_mode,
            PreSetWarmupMode::SmartPerLift
        );
        tap(&mut rt, "today_preset_warmup_smart", 0.4);
        assert_eq!(rt.state.pre_set_warmup_mode, PreSetWarmupMode::SmartPerLift);

        // Start Upper split with supersets off so Block 0 and Block 1 are distinct sequential lifts.
        rt.state.allow_supersets = false;
        rt.state.split_override = Some(SplitKind::Upper);
        rt.state.recompute_plan(base_ms);
        assert!(rt.state.plan.blocks.len() >= 2);
        // Loads for never-logged lifts can be too light to need warm-ups, so give Block 1 the same ones.
        let b0_sets = rt.state.plan.blocks[0].exercises[0].warmup_sets.clone();
        rt.state.plan.blocks[1].exercises[0].warmup_sets = b0_sets;
        let b0_warmups = rt.state.plan.blocks[0].exercises[0].warmup_sets.len();
        assert!(b0_warmups >= 1, "Block 0 should have pre-set warm-ups");

        tap(&mut rt, "start_workout_btn", 0.5);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert_eq!(
            rt.state.active.as_ref().unwrap().phase,
            WorkoutPhase::WarmupSet
        );
        assert!(rt.find("block_warmup_body").is_some());
        assert!(rt.find("log_block_warmup_btn").is_some());
        assert!(rt.find("skip_block_warmup_btn").is_some());

        // Log every warm-up set on Block 0 -> transitions cleanly into Working Set 1.
        let mut t = 1.5;
        for _ in 0..b0_warmups {
            tap(&mut rt, "log_block_warmup_btn", t);
            t += 0.8;
        }
        {
            let active = rt.state.active.as_ref().unwrap();
            assert_eq!(active.phase, WorkoutPhase::ActiveSet);
            assert!(
                active.all_session_sets.is_empty(),
                "warm-up sets must not count as working sets"
            );
        }

        // Complete Block 0 early -> advances to Block 1 and enters its WarmupSet phase.
        let mut tx = Tx::default();
        rt.state
            .complete_current_block_early(base_ms + ((t * 1000.0) as i64), &mut tx);
        rt.frame(t + 0.1);
        assert_eq!(rt.state.active.as_ref().unwrap().block_idx, 1);
        assert_eq!(
            rt.state.active.as_ref().unwrap().phase,
            WorkoutPhase::WarmupSet
        );

        // Skip Block 1's warm-ups in 1 tap -> enters ActiveSet immediately.
        tap(&mut rt, "skip_block_warmup_btn", t + 0.9);
        assert_eq!(
            rt.state.active.as_ref().unwrap().phase,
            WorkoutPhase::ActiveSet
        );

        // Discarding the workout resets per-workout pre-set warm-up override back to global default.
        let mut tx = Tx::default();
        rt.state
            .discard_active_workout(base_ms + (((t + 2.0) * 1000.0) as i64), &mut tx);
        assert!(!rt.state.include_pre_set_warmups);
        assert_eq!(rt.state.pre_set_warmup_mode, PreSetWarmupMode::SmartPerLift);
    }

    #[test]
    fn openset_history_importer_updates_e1rm_and_today_prescriptions_and_dedups_reimport() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut state = State::new_in_memory(base_ms);
        state.store.clear_workout_history().unwrap();
        state.recompute_plan(base_ms);
        assert!(state.history.is_empty());

        // Verify at narrow 360x800 viewport for zero overflow
        let mut rt = Runtime::new(state, view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Open History empty state -> tap Import OpenSet v1 History
        tap(&mut rt, "history_btn", 0.1);
        assert!(rt.find("history_empty_import_btn").is_some());
        tap(&mut rt, "history_empty_import_btn", 0.2);
        assert_eq!(
            rt.state.overlay,
            Overlay::ImportHistory {
                step: HistoryImportStep::Source
            }
        );

        // Step 1 renders only the paste input (no AI prompt or sample JSON buttons)
        assert!(rt.find("hist_share_schema_btn").is_none());
        assert!(rt.find("hist_load_sample_btn").is_none());

        // Paste OpenSet v1 history JSON and advance to Step 2
        rt.state.history_import_input = TextEdit::new(SCENE_HISTORY_JSON);
        rt.frame(0.3);
        tap(&mut rt, "hist_parse_btn", 0.4);
        assert_eq!(
            rt.state.overlay,
            Overlay::ImportHistory {
                step: HistoryImportStep::Mapping
            }
        );
        assert!(rt.find("hist_mapping_summary").is_some());

        // Map the first unmapped exercise via real tap and remaining via action
        let ohp_id = if rt.state.catalog.get("seated-db-press").is_some() {
            "seated-db-press"
        } else {
            "seated-dumbbell-shoulder-press"
        };
        let curl_id = if rt.state.catalog.get("bicep-curl").is_some() {
            "bicep-curl"
        } else {
            "dumbbell-bicep-curl"
        };
        tap(&mut rt, "hist_map_pick_0_0", 0.5);
        {
            let mut tx = Tx::default();
            rt.state.set_history_mapping(
                "Incline DB Bench".into(),
                Some("incline-db-press".into()),
                &mut tx,
            );
            rt.state
                .set_history_mapping("Seated DB OHP".into(), Some(ohp_id.into()), &mut tx);
            rt.state
                .set_history_mapping("DB Curl".into(), Some(curl_id.into()), &mut tx);
        }
        rt.frame(0.55);

        // Advance to Step 3 Preview -> verify 4 sessions, 19 new sets, 0 duplicates, and top e1RM baselines
        tap(&mut rt, "hist_to_preview_btn", 0.6);
        assert_eq!(
            rt.state.overlay,
            Overlay::ImportHistory {
                step: HistoryImportStep::Preview
            }
        );
        let batch = rt
            .state
            .build_history_import_preview()
            .expect("preview batch built");
        assert_eq!(batch.preview.sessions_count, 4);
        assert_eq!(batch.preview.new_sets_count, 19);
        assert_eq!(batch.preview.duplicate_sets_skipped, 0);
        assert!(batch.preview.top_e1rms.iter().any(|(id, _, _)| id == "squat"));
        assert!(rt.find("hist_preview_telemetry").is_some());

        // Commit import -> returns to History with result banner and populates history & e1RMs immediately
        tap(&mut rt, "hist_commit_btn", 0.7);
        assert_eq!(rt.state.overlay, Overlay::History);
        assert!(rt.state.history_import_result.is_some());
        assert_eq!(rt.state.history.len(), 19);
        assert!(
            anyset_engine::best_exercise_e1rm_lb("squat", &rt.state.history)
                .unwrap_or(0.0)
                > 330.0
        );
        assert!(
            anyset_engine::best_exercise_e1rm_lb("romanian-deadlift", &rt.state.history)
                .unwrap_or(0.0)
                > 270.0
        );
        assert!(
            rt.state
                .history
                .iter()
                .any(|s| s.exercise_id == "rowing-machine" && s.actual_watts == Some(215.0))
        );

        // Re-import the exact same OpenSet v1 JSON -> 0 new sets, 19 duplicates skipped!
        let ohp_id = if rt.state.catalog.get("seated-db-press").is_some() {
            "seated-db-press"
        } else {
            "seated-dumbbell-shoulder-press"
        };
        let curl_id = if rt.state.catalog.get("bicep-curl").is_some() {
            "bicep-curl"
        } else {
            "dumbbell-bicep-curl"
        };
        {
            let mut tx = Tx::default();
            rt.state.open_history_importer(&mut tx);
            rt.state.history_import_input = TextEdit::new(SCENE_HISTORY_JSON);
            rt.state.parse_openset_history_and_advance(base_ms, &mut tx);
            rt.state.set_history_mapping(
                "Incline DB Bench".into(),
                Some("incline-db-press".into()),
                &mut tx,
            );
            rt.state
                .set_history_mapping("Seated DB OHP".into(), Some(ohp_id.into()), &mut tx);
            rt.state
                .set_history_mapping("DB Curl".into(), Some(curl_id.into()), &mut tx);
            rt.state
                .go_history_import_step(HistoryImportStep::Preview, &mut tx);
        }
        rt.frame(0.8);
        let re_batch = rt
            .state
            .build_history_import_preview()
            .expect("re-import preview built");
        assert_eq!(re_batch.preview.new_sets_count, 0);
        assert_eq!(re_batch.preview.duplicate_sets_skipped, 19);
        // Zero horizontal overflow at 360dp
        for el in rt.elements() {
            if el.key.as_deref().is_some_and(|k| k.starts_with("hist_")) {
                assert!(
                    el.rect[0] + el.rect[2] <= 361.0,
                    "element {:?} overflowed 360dp: {:?}",
                    el.key,
                    el.rect
                );
            }
        }
    }

    #[test]
    fn openset_history_importer_creates_custom_exercise_inline_and_auto_maps() {
        let base_ms: i64 = 1_798_500_000_000;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut state = State::new_in_memory(base_ms);
        state.store.clear_workout_history().unwrap();
        state.recompute_plan(base_ms);
        let mut rt = Runtime::new(state, view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        let custom_json = r#"{
          "openset_version": "1.0",
          "type": "history",
          "sessions": [
            {
              "name": "Legs",
              "started_at": "2026-12-20T09:00:00Z",
              "blocks": [
                {
                  "execution_mode": "SEQUENTIAL",
                  "sets": [
                    { "exercise_id": "Pendulum Squat", "load_lb": 225, "reps": 8, "rir": 1 },
                    { "exercise_id": "Pendulum Squat", "load_lb": 225, "reps": 8, "rir": 0 }
                  ]
                }
              ]
            }
          ]
        }"#;

        // Open importer from empty History, paste JSON with novel exercise, advance to Step 2
        tap(&mut rt, "history_btn", 0.1);
        tap(&mut rt, "history_empty_import_btn", 0.15);
        rt.state.history_import_input = TextEdit::new(custom_json);
        tap(&mut rt, "hist_parse_btn", 0.2);
        assert_eq!(
            rt.state.overlay,
            Overlay::ImportHistory {
                step: HistoryImportStep::Mapping
            }
        );

        // Tapping + Create Custom Exercise opens the Custom Exercise editor pre-filled with the imported name
        tap(&mut rt, "hist_map_custom_0", 0.3);
        assert_eq!(
            rt.state.overlay,
            Overlay::CustomExerciseEditor {
                editing_id: None,
                return_to: CustomEditorReturn::HistoryImport {
                    raw_name: "Pendulum Squat".into(),
                },
            }
        );
        assert_eq!(rt.state.custom_ex_name.text, "Pendulum Squat");

        // Closing the editor without saving returns cleanly to Step 2 without losing parsed import state
        tap(&mut rt, "overlay_close_btn", 0.4);
        assert_eq!(
            rt.state.overlay,
            Overlay::ImportHistory {
                step: HistoryImportStep::Mapping
            }
        );
        assert!(rt.state.history_import_parsed.is_some());

        // Re-open + Create Custom Exercise, pick Quads, and save -> auto-maps and returns to Step 2
        tap(&mut rt, "hist_map_custom_0", 0.5);
        rt.state.custom_ex_primary_muscle = Some(MuscleGroup::Quads);
        rt.state.custom_ex_pattern = MovementPattern::Squat;
        rt.state.custom_ex_equipment = "leg_press".into();
        tap(&mut rt, "custom_ex_save_btn", 0.6);

        assert_eq!(
            rt.state.overlay,
            Overlay::ImportHistory {
                step: HistoryImportStep::Mapping
            }
        );
        assert_eq!(
            rt.state.history_import_overrides.get("Pendulum Squat"),
            Some(&Some("custom-pendulum-squat".into()))
        );
        assert!(rt.state.catalog.is_custom("custom-pendulum-squat"));

        // Advance to Step 3 Preview -> Pendulum Squat shows computed e1RM -> commit import
        tap(&mut rt, "hist_to_preview_btn", 0.7);
        let batch = rt
            .state
            .build_history_import_preview()
            .expect("preview built");
        assert_eq!(batch.preview.new_sets_count, 2);
        assert!(
            batch
                .preview
                .top_e1rms
                .iter()
                .any(|(id, name, _)| id == "custom-pendulum-squat" && name == "Pendulum Squat")
        );

        tap(&mut rt, "hist_commit_btn", 0.8);
        assert_eq!(rt.state.overlay, Overlay::History);
        assert_eq!(rt.state.history.len(), 2);
        assert!(
            rt.state
                .history
                .iter()
                .all(|s| s.exercise_id == "custom-pendulum-squat")
        );

        // Re-parsing the same JSON now auto-matches "Pendulum Squat" as an exact match against the custom exercise
        let reparsed = parse_openset_history_json(custom_json, &rt.state.catalog, base_ms / 1000)
            .expect("reparsed");
        let (exact_n, needs_n, _) = reparsed.mapping_counts(&HashMap::new());
        assert_eq!(exact_n, 1);
        assert_eq!(needs_n, 0);
    }

    #[test]
    fn unit_system_persists_across_relaunch_and_formats_all_screens_at_360dp() {
        let base_ms: i64 = 1_798_500_000_000;
        let tmp_db = std::env::temp_dir().join(format!(
            "anyset_issue22_units_{}.sqlite",
            Uuid::now_v7()
        ));
        let _ = std::fs::remove_file(&tmp_db);

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        {
            let store = LocalStore::open(&tmp_db, "test-unit-sys").expect("open tmp sqlite");
            let state = State::from_store_with_label(
                load_catalog(),
                store,
                base_ms,
                "Unit test DB".into(),
            );
            let mut rt = Runtime::new(state, view::view, (360.0, 800.0), env);
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
            rt.frame(0.0);

            // Default is Lb / Metric
            assert_eq!(rt.state.units, UnitPrefs::default());

            // Open Settings and switch to KG + MI / FT
            tap(&mut rt, "sync_settings_btn", 0.1);
            tap(&mut rt, "unit_weight_kg", 0.2);
            tap(&mut rt, "unit_dist_imperial", 0.3);
            assert_eq!(
                rt.state.units,
                UnitPrefs {
                    weight: WeightUnit::Kg,
                    distance: DistanceUnit::Imperial,
                }
            );
            tap(&mut rt, "overlay_close_btn", 0.4);
        }

        // Relaunch fresh State against the same SQLite DB -> verify persistence
        let store2 = LocalStore::open(&tmp_db, "test-unit-sys").expect("reopen tmp sqlite");
        let state2 = State::from_store_with_label(
            load_catalog(),
            store2,
            base_ms + 5_000,
            "Unit test DB".into(),
        );
        assert_eq!(
            state2.units,
            UnitPrefs {
                weight: WeightUnit::Kg,
                distance: DistanceUnit::Imperial,
            }
        );

        let mut rt = Runtime::new(state2, view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 5_000) as u64));
        rt.frame(0.0);

        // Canonical Home Gym DB cap must stay untouched at 55 lb despite KG display
        let db_max_lb = rt
            .state
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .and_then(|e| e.constraint.max_setting_lb())
            .expect("dumbbell max");
        assert!((db_max_lb - 55.0).abs() < 0.01);

        // 1. Today at 360dp
        assert!(rt.find("today_screen").is_some());
        rt.state.set_split(SplitKind::Push, base_ms + 5_000, &mut Tx::default());
        rt.frame(0.1);

        // 2. Exercise Info at 360dp
        tap(&mut rt, "today_info_0_0", 0.2);
        assert!(rt.find("info_sheet").is_some());
        tap(&mut rt, "overlay_close_btn", 0.3);

        // 3. History at 360dp
        tap(&mut rt, "history_btn", 0.4);
        assert!(rt.find("history_sheet").is_some());
        tap(&mut rt, "overlay_close_btn", 0.5);

        // 4. Equipment Manager + full-screen Typed Equipment Editor at 360dp:
        //    verify kg cap stepper steps cleanly by 2.5 kg without drift
        tap(&mut rt, "equipment_btn", 0.6);
        assert!(rt.find("equipment_screen").is_some());
        tap(&mut rt, "eq_edit_dumbbell_pair", 0.65);
        assert!(rt.find("equipment_editor_sheet").is_some());
        tap(&mut rt, "fw_max_dec", 0.7);
        let after_dec_lb = rt
            .state
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .and_then(|e| e.constraint.max_setting_lb())
            .expect("db max after dec");
        assert_eq!(rt.state.units.format_weight_value(after_dec_lb), "22.5");
        tap(&mut rt, "fw_max_inc", 0.8);
        let after_inc_lb = rt
            .state
            .location_equipment
            .iter()
            .find(|e| e.equipment_id == "dumbbell_pair")
            .and_then(|e| e.constraint.max_setting_lb())
            .expect("db max after inc");
        assert_eq!(rt.state.units.format_weight_value(after_inc_lb), "25");
        tap(&mut rt, "eq_editor_done_btn", 0.85);
        tap(&mut rt, "eq_back_btn", 0.9);

        // 5. Active Set at 360dp + verify kg stepping
        rt.state.include_warmup = false;
        rt.state.recompute_plan(base_ms + 5_000);
        tap(&mut rt, "start_workout_btn", 1.0);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert!(rt.find("active_set_body").is_some());
        let w_before_kg = rt
            .state
            .units
            .display_weight(rt.state.active.as_ref().unwrap().input_weight_lb);
        tap(&mut rt, "weight_dec", 1.1);
        let w_after_kg = rt
            .state
            .units
            .display_weight(rt.state.active.as_ref().unwrap().input_weight_lb);
        assert!(w_after_kg < w_before_kg);
        assert!(
            (w_before_kg - w_after_kg - 2.5).abs() < 0.01,
            "expected 2.5 kg step, got {w_before_kg} -> {w_after_kg}"
        );

        // 6. Conditioning at 360dp in Imperial (mi/ft)
        rt.state.discard_active_workout(base_ms + 6_000, &mut Tx::default());
        rt.state.overlay = Overlay::ImportOpenSet;
        rt.frame(1.2);
        tap(&mut rt, "openset_load_sample_btn", 1.3);
        rt.wheel(180.0, 400.0, -800.0);
        rt.frame(1.35);
        tap(&mut rt, "openset_import_start_btn", 1.4);
        assert!(rt.find("conditioning_station_body").is_some());
        let before_m = rt.state.active.as_ref().unwrap().input_distance_m;
        tap(&mut rt, "dist_inc", 1.5);
        let after_m = rt.state.active.as_ref().unwrap().input_distance_m;
        assert!(after_m > before_m);

        let _ = std::fs::remove_file(&tmp_db);
    }

    #[test]
    fn per_exercise_weight_override_in_workout_persists_checkpoint_and_stays_session_only() {
        let base_ms: i64 = 1_798_600_000_000;
        let tmp_db = std::env::temp_dir().join(format!(
            "anyset_pr47_ex_weight_override_{}.sqlite",
            Uuid::now_v7()
        ));
        let _ = std::fs::remove_file(&tmp_db);

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let initial_lb: f32;
        {
            let store = LocalStore::open(&tmp_db, "test-ex-unit-ov").expect("open tmp sqlite");
            let mut state = State::from_store_with_label(
                load_catalog(),
                store,
                base_ms,
                "Per-exercise override DB".into(),
            );
            state.include_warmup = false;
            state.set_split(SplitKind::Push, base_ms, &mut Tx::default());
            state.recompute_plan(base_ms);
            let mut rt = Runtime::new(state, view::view, (360.0, 800.0), env);
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
            rt.frame(0.0);

            // Global starts at LB / Metric
            assert_eq!(rt.state.units, UnitPrefs::default());

            tap(&mut rt, "start_workout_btn", 0.1);
            assert_eq!(rt.state.screen, Screen::Workout);
            assert!(rt.find("active_set_body").is_some());
            assert!(rt.find("workout_unit_weight_lb").is_some());
            assert!(rt.find("workout_unit_weight_kg").is_some());
            assert_eq!(rt.state.active_units().weight, WeightUnit::Lb);
            assert!(!rt.state.is_slot_weight_overridden(0, 0));

            initial_lb = rt.state.active.as_ref().unwrap().input_weight_lb;

            // Tap KG on the workout HUD rocker -> overrides only this exercise, zero canonical drift
            tap(&mut rt, "workout_unit_weight_kg", 0.2);
            assert_eq!(rt.state.units.weight, WeightUnit::Lb);
            assert_eq!(rt.state.active_units().weight, WeightUnit::Kg);
            assert!(rt.state.is_slot_weight_overridden(0, 0));
            assert!(
                (rt.state.active.as_ref().unwrap().input_weight_lb - initial_lb).abs() < 0.001,
                "toggling unit must not mutate canonical lb"
            );

            // Stepping down while overridden to KG uses a clean 2.5 kg step
            let before_kg = rt
                .state
                .active_units()
                .display_weight(rt.state.active.as_ref().unwrap().input_weight_lb);
            tap(&mut rt, "weight_dec", 0.3);
            let after_kg = rt
                .state
                .active_units()
                .display_weight(rt.state.active.as_ref().unwrap().input_weight_lb);
            assert!(
                (before_kg - after_kg - 2.5).abs() < 0.01,
                "expected 2.5 kg decrement when overridden, got {before_kg} -> {after_kg}"
            );

            // Log Set 1 -> enter Long Rest -> edit Set 1 -> edit stepper also respects KG override
            rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 2_000) as u64));
            rt.frame(0.4);
            tap(&mut rt, "log_set_btn", 0.5);
            assert_eq!(
                rt.state.active.as_ref().unwrap().phase,
                WorkoutPhase::LongRest
            );
            tap(&mut rt, "rest_edit_last_set_btn", 0.6);
            assert!(rt.find("edit_logged_set_sheet").is_some());
            let edit_before_kg = rt
                .state
                .active_units()
                .display_weight(rt.state.edit_set_weight_lb);
            tap(&mut rt, "edit_set_weight_dec", 0.7);
            let edit_after_kg = rt
                .state
                .active_units()
                .display_weight(rt.state.edit_set_weight_lb);
            assert!(
                (edit_before_kg - edit_after_kg - 2.5).abs() < 0.01,
                "expected 2.5 kg step in Edit Logged Set, got {edit_before_kg} -> {edit_after_kg}"
            );
            tap(&mut rt, "overlay_close_btn", 0.8);
            tap(&mut rt, "skip_rest_btn", 0.9);
        }

        // Relaunch fresh State -> active checkpoint restores Block 0 KG override, global remains LB
        let store2 = LocalStore::open(&tmp_db, "test-ex-unit-ov").expect("reopen tmp sqlite");
        let state2 = State::from_store_with_label(
            load_catalog(),
            store2,
            base_ms + 10_000,
            "Per-exercise override DB".into(),
        );
        assert_eq!(state2.units.weight, WeightUnit::Lb);
        assert_eq!(state2.active_units().weight, WeightUnit::Kg);
        assert!(state2.is_slot_weight_overridden(0, 0));

        let mut rt = Runtime::new(state2, view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis((base_ms + 10_000) as u64));
        rt.frame(0.0);
        // Relaunch lands on Today with Resume banner; tap Resume to return to the active set
        tap(&mut rt, "resume_workout_btn", 0.05);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert!(rt.find("active_set_body").is_some());

        // Open Exercise Info -> toggle back to LB clears override; toggle back to KG restores it
        tap(&mut rt, "info_btn", 0.1);
        assert!(rt.find("info_workout_units_card").is_some());
        tap(&mut rt, "info_unit_weight_lb", 0.2);
        assert_eq!(rt.state.active_units().weight, WeightUnit::Lb);
        assert!(!rt.state.is_slot_weight_overridden(0, 0));
        tap(&mut rt, "info_unit_weight_kg", 0.3);
        assert_eq!(rt.state.active_units().weight, WeightUnit::Kg);
        assert!(rt.state.is_slot_weight_overridden(0, 0));
        tap(&mut rt, "overlay_close_btn", 0.4);

        // Advance to Block 1 -> must default to global LB (does NOT leak Block 0's KG override)
        tap(&mut rt, "up_next_dock", 0.5);
        tap(&mut rt, "complete_early_btn", 0.6);
        assert_eq!(rt.state.active.as_ref().unwrap().block_idx, 1);
        assert_eq!(rt.state.active_units().weight, WeightUnit::Lb);
        assert!(!rt.state.is_slot_weight_overridden(1, 0));

        // Override Block 1 to KG, then swap Block 1 -> swap clears the override cleanly
        tap(&mut rt, "workout_unit_weight_kg", 0.7);
        assert!(rt.state.is_slot_weight_overridden(1, 0));
        let swap_cand = rt
            .state
            .swap_candidates(1, 0)
            .into_iter()
            .next()
            .map(|c| c.exercise_id);
        if let Some(cand_id) = swap_cand {
            rt.state
                .apply_swap(1, 0, &cand_id, base_ms + 12_000, &mut Tx::default());
            assert_eq!(rt.state.active_units().weight, WeightUnit::Lb);
            assert!(!rt.state.is_slot_weight_overridden(1, 0));
        }

        let _ = std::fs::remove_file(&tmp_db);
    }

    #[test]
    fn per_exercise_conditioning_distance_override_stays_scoped_to_station() {
        let base_ms: i64 = 1_798_700_000_000;
        let tmp_db = std::env::temp_dir().join(format!(
            "anyset_pr47_cond_dist_override_{}.sqlite",
            Uuid::now_v7()
        ));
        let _ = std::fs::remove_file(&tmp_db);

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let store = LocalStore::open(&tmp_db, "test-cond-unit-ov").expect("open tmp sqlite");
        let mut state = State::from_store_with_label(
            load_catalog(),
            store,
            base_ms,
            "Cond override DB".into(),
        );

        // Global default is Metric (KM / M)
        assert_eq!(state.units.distance, DistanceUnit::Metric);

        let sample = r#"{
  "openset_version": "1.0",
  "type": "workout",
  "id": "cond-dist-override-test",
  "name": "Run + Row Test",
  "blocks": [
    {
      "id": "blk-run",
      "execution_mode": "FOR_TIME",
      "group_label": "COND",
      "rest_sec": 90,
      "sets": [
        {
          "id": "st-1",
          "exercise_id": "treadmill-running",
          "set_kind": "station",
          "dimensions": ["distance", "duration", "rpe"],
          "distance_m": 1000.0,
          "duration_sec": 240.0,
          "rpe": 8.0
        }
      ]
    },
    {
      "id": "blk-row",
      "execution_mode": "FOR_TIME",
      "group_label": "COND",
      "rest_sec": 90,
      "sets": [
        {
          "id": "st-2",
          "exercise_id": "rowing-erg",
          "set_kind": "station",
          "dimensions": ["distance", "duration", "rpe"],
          "distance_m": 1000.0,
          "duration_sec": 240.0,
          "rpe": 8.0
        }
      ]
    }
  ]
}"#;
        state.openset_import_input = TextEdit::new(sample);
        state.import_and_start_openset(base_ms, &mut Tx::default());
        assert_eq!(
            state.openset_import_error, None,
            "import_and_start_openset failed"
        );
        if let Some(a) = &mut state.active {
            a.input_distance_m = 1000.0;
            a.distance_step_m = 100.0;
        }
        let mut rt = Runtime::new(state, view::view, (360.0, 800.0), env);
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        assert!(rt.find("conditioning_station_body").is_some());
        assert!(rt.find("workout_unit_dist_metric").is_some());
        assert!(rt.find("workout_unit_dist_imperial").is_some());

        // Override only this station to Imperial (MI / FT)
        tap(&mut rt, "workout_unit_dist_imperial", 0.2);
        assert_eq!(rt.state.units.distance, DistanceUnit::Metric);
        assert_eq!(rt.state.active_units().distance, DistanceUnit::Imperial);
        assert!(rt.state.is_slot_distance_overridden(0, 0));

        // Distance stepper increments by 0.1 mi (~160.9344m), not 100m
        let before_m = rt.state.active.as_ref().unwrap().input_distance_m;
        tap(&mut rt, "dist_inc", 0.3);
        let after_m = rt.state.active.as_ref().unwrap().input_distance_m;
        assert!(
            ((after_m - before_m) - 160.9344).abs() < 0.2,
            "expected +0.1 mi (~160.93m) step, got {}",
            after_m - before_m
        );

        // Exercise Info shows distance override and can switch back to Metric
        tap(&mut rt, "info_btn", 0.4);
        assert!(rt.find("info_workout_units_card").is_some());
        assert!(rt.find("info_unit_dist_metric").is_some());
        assert!(rt.find("info_unit_dist_imperial").is_some());
        tap(&mut rt, "info_unit_dist_metric", 0.5);
        assert_eq!(rt.state.active_units().distance, DistanceUnit::Metric);
        assert!(!rt.state.is_slot_distance_overridden(0, 0));
        tap(&mut rt, "overlay_close_btn", 0.6);

        // Re-override Block 0 to Imperial, advance to Block 1 -> Block 1 stays global Metric
        tap(&mut rt, "workout_unit_dist_imperial", 0.7);
        assert!(rt.state.is_slot_distance_overridden(0, 0));
        tap(&mut rt, "up_next_dock", 0.8);
        tap(&mut rt, "complete_early_btn", 0.9);
        assert_eq!(rt.state.active.as_ref().unwrap().block_idx, 1);
        assert_eq!(rt.state.active_units().distance, DistanceUnit::Metric);
        assert!(!rt.state.is_slot_distance_overridden(1, 0));

        let _ = std::fs::remove_file(&tmp_db);
    }

    #[test]
    fn custom_workout_nolocation_scratchpad_logs_2x_dumbbell_load_and_isolates_from_today_gym() {
        let base_ms = 1_799_000_000_000;
        let state = State::new_in_memory(base_ms);
        let mut rt = Runtime::new(
            state,
            view::view,
            (360.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // Today -> Custom Workouts -> + New Workout (scratchpad, never saved)
        tap(&mut rt, "today_custom_workouts_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::CustomWorkouts);
        tap(&mut rt, "cw_lib_new_btn", 0.2);
        assert_eq!(rt.state.overlay, Overlay::CustomWorkoutBuilder);

        // Select No Location and add Dumbbell Bench Press
        tap(&mut rt, "cw_loc_none", 0.3);
        assert_eq!(rt.state.cw_draft.location, CustomWorkoutLocation::NoLocation);
        rt.state.cw_draft_name = TextEdit::new("Hotel Freeform");
        rt.state.cw_add_exercise("db-bench-press", base_ms, &mut Tx::default());
        rt.frame(0.4);
        assert_eq!(rt.state.cw_draft.blocks.len(), 1);
        // Set explicit 110 lb total (55 lb each hand)
        rt.state.cw_draft.blocks[0].slots[0].target_weight_lb = Some(110.0);
        rt.frame(0.5);

        // Start scratchpad without saving template
        assert!(rt.state.custom_workouts.is_empty());
        tap(&mut rt, "cw_start_btn", 0.6);
        assert_eq!(rt.state.screen, Screen::Workout);
        assert!(rt.state.custom_workouts.is_empty(), "scratchpad must not force-save a template");
        let active = rt.state.active.as_ref().expect("active workout");
        assert_eq!(active.location_id, anyset_domain::UNCONSTRAINED_LOCATION_ID);
        assert_eq!(active.custom_workout_name.as_deref(), Some("Hotel Freeform"));
        assert_eq!(active.input_weight_lb, 55.0);
        assert_eq!(active.max_display_weight_lb, None, "NoLocation must have no MAX weight cap");

        // Log set at 55 lb each -> MUST persist 110.0 lb total (not 55.0!)
        rt.state.log_current_set(base_ms + 2_000, &mut Tx::default());
        let logged_ws = rt
            .state
            .active
            .as_ref()
            .unwrap()
            .all_session_sets
            .first()
            .expect("logged set");
        assert_eq!(
            logged_ws.actual_weight_lb,
            Some(110.0),
            "55 lb per-hand dumbbell in NoLocation must store 110 lb total"
        );

        // Pause to Today, verify Today's active_location_id wasn't overwritten, resume -> still unconstrained!
        let today_loc = rt.state.active_location_id.clone();
        assert_ne!(today_loc, anyset_domain::UNCONSTRAINED_LOCATION_ID);
        rt.state.return_to_today_keeping_session(base_ms + 3_000, &mut Tx::default());
        assert_eq!(rt.state.screen, Screen::Today);
        assert_eq!(rt.state.active_location_id, today_loc);
        rt.state.resume_active_workout(base_ms + 4_000, &mut Tx::default());
        assert_eq!(rt.state.active_location_id, today_loc);
        assert_eq!(
            rt.state.active.as_ref().unwrap().max_display_weight_lb,
            None,
            "resuming NoLocation workout must not inherit Today's gym caps"
        );

        // Step weight freely above Home Gym's 55 lb cap
        rt.state.inc_weight(&mut Tx::default());
        assert_eq!(rt.state.active.as_ref().unwrap().input_weight_lb, 60.0);

        // Edit the first logged set to 60 lb each -> MUST store 120.0 lb total
        let set_id = rt.state.active.as_ref().unwrap().all_session_sets[0].id.clone();
        rt.state.open_edit_logged_set(0, set_id, &mut Tx::default());
        assert_eq!(rt.state.edit_set_max_lb, None);
        rt.state.inc_edit_set_weight(&mut Tx::default());
        assert_eq!(rt.state.edit_set_weight_lb, 60.0);
        rt.state.save_edited_logged_set(base_ms + 5_000, &mut Tx::default());
        assert_eq!(
            rt.state.active.as_ref().unwrap().all_session_sets[0].actual_weight_lb,
            Some(120.0),
            "edited 60 lb/hand set in NoLocation must store 120 lb total"
        );

        // Swaps in NoLocation search across the full catalog (never empty)
        let swaps = rt.state.swap_candidates(0, 0);
        assert!(!swaps.is_empty(), "NoLocation swaps must return catalog candidates");

        // Finalize -> Summary -> Save as Custom Workout -> History persists custom session name
        let sid = rt.state.active.as_ref().unwrap().session_id.clone();
        rt.state.finalize_workout(base_ms + 10_000, &mut Tx::default());
        assert_eq!(rt.state.screen, Screen::Summary);
        let (sess, _, _) = rt.state.store.get_session_detail(&sid).unwrap().unwrap();
        assert_eq!(sess.name.as_deref(), Some("Hotel Freeform"));
        assert_eq!(sess.chosen_split, SplitKind::Custom);
        assert_eq!(sess.location_id, anyset_domain::UNCONSTRAINED_LOCATION_ID);

        rt.frame(1.0);
        tap(&mut rt, "summary_save_custom_btn", 1.1);
        assert_eq!(rt.state.overlay, Overlay::CustomWorkoutBuilder);
        assert!(rt.state.cw_save_draft(base_ms + 11_000, &mut Tx::default()));
        assert_eq!(rt.state.custom_workouts.len(), 1);
        assert_eq!(rt.state.custom_workouts[0].name, "Hotel Freeform");
        assert_eq!(rt.state.custom_workouts[0].location, CustomWorkoutLocation::NoLocation);
    }

    #[test]
    fn custom_workout_template_crud_superset_emom_deleted_gym_and_openset_roundtrip() {
        let base_ms = 1_799_100_000_000;
        let state = State::new_in_memory(base_ms);
        let mut rt = Runtime::new(
            state,
            view::view,
            (360.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms as u64));
        rt.frame(0.0);

        // 1. Customize Today's Plan -> dirty discard guard -> Keep Editing -> Save Template
        rt.wheel(180.0, 400.0, -300.0);
        rt.frame(0.05);
        tap(&mut rt, "today_customize_plan_btn", 0.1);
        assert_eq!(rt.state.overlay, Overlay::CustomWorkoutBuilder);
        assert!(!rt.state.cw_draft.blocks.is_empty());
        tap(&mut rt, "overlay_close_btn", 0.2);
        assert_eq!(rt.state.overlay, Overlay::ConfirmDiscardCustomDraft);
        tap(&mut rt, "cw_discard_keep_btn", 0.3);
        assert_eq!(rt.state.overlay, Overlay::CustomWorkoutBuilder);

        // 2. Configure block 0 into Superset, add partner, verify single-slot conditioning guard
        rt.state.cw_draft.blocks.truncate(1);
        rt.state.cw_draft.blocks[0].slots[0].exercise_id = "db-bench-press".into();
        let partner_id = rt
            .state
            .catalog
            .all()
            .find(|e| e.id != "db-bench-press" && e.category == ExerciseCategory::Strength)
            .expect("second strength exercise")
            .id
            .clone();
        rt.state.cw_set_block_mode(0, ExecutionMode::Superset, &mut Tx::default());
        rt.state.cw_add_superset_partner(0, &partner_id, &mut Tx::default());
        assert_eq!(rt.state.cw_draft.blocks[0].slots.len(), 2);

        // Switching 2-slot Superset directly to EMOM must be rejected until split
        rt.state.cw_set_block_mode(0, ExecutionMode::Emom, &mut Tx::default());
        assert_eq!(rt.state.cw_draft.blocks[0].execution_mode, ExecutionMode::Superset);
        assert!(rt.state.cw_feedback.is_some());

        // Split superset -> 2 blocks, set block 1 to 10m EMOM
        rt.state.cw_split_superset(0, &mut Tx::default());
        assert_eq!(rt.state.cw_draft.blocks.len(), 2);
        rt.state.cw_set_block_mode(1, ExecutionMode::Emom, &mut Tx::default());
        assert_eq!(rt.state.cw_draft.blocks[1].sets, 10);
        assert_eq!(rt.state.cw_draft.blocks[1].block_time_cap_sec, Some(600));

        // 3. Save, Duplicate, Export OpenSet v1 JSON, Import via SAVE TO CUSTOM WORKOUTS
        rt.state.cw_draft_name = TextEdit::new("Garage Hybrid");
        assert!(rt.state.cw_save_draft(base_ms, &mut Tx::default()));
        let saved_id = rt.state.custom_workouts[0].id.clone();

        rt.state.export_custom_workout_openset(&saved_id, "cw_export_0", &mut Tx::default());
        let exported_json = rt
            .state
            .last_openset_export
            .clone()
            .expect("exported openset json");
        rt.state.openset_import_input = TextEdit::new(exported_json);
        rt.state.import_openset_to_custom_workout(base_ms + 1_000, &mut Tx::default());
        assert_eq!(rt.state.overlay, Overlay::CustomWorkoutBuilder);
        assert_ne!(rt.state.cw_draft.id, saved_id);
        assert_eq!(rt.state.cw_draft.blocks.len(), 2);
        assert_eq!(rt.state.cw_draft.blocks[1].execution_mode, ExecutionMode::Emom);
        assert_eq!(rt.state.cw_draft.blocks[1].sets, 10);

        // 4. Deleted pinned gym blocks launch cleanly with explicit feedback
        let mut pinned = rt.state.custom_workouts[0].clone();
        pinned.location = CustomWorkoutLocation::FixedLocation {
            location_id: "loc-deleted-gym".into(),
        };
        rt.state.store.upsert_custom_workout(&pinned).unwrap();
        rt.state.custom_workouts = rt.state.store.list_custom_workouts().unwrap();
        rt.state.start_custom_workout_by_id(&saved_id, base_ms + 2_000, &mut Tx::default());
        assert!(rt.state.active.is_none(), "deleted pinned gym must block starting");
        assert!(
            rt.state
                .cw_feedback
                .as_deref()
                .is_some_and(|m| m.contains("Gym deleted"))
        );

        // 5. Switch back to ActiveLocation -> start succeeds and local last_used_at queues ZERO sync ops
        pinned.location = CustomWorkoutLocation::ActiveLocation;
        pinned.updated_at += 1;
        rt.state.store.upsert_custom_workout(&pinned).unwrap();
        rt.state.custom_workouts = rt.state.store.list_custom_workouts().unwrap();
        let outbox_before = rt.state.store.pending_outbox(500).unwrap().len();
        rt.state.start_custom_workout_by_id(&saved_id, base_ms + 3_000, &mut Tx::default());
        assert!(rt.state.active.is_some());
        let launched = rt.state.store.get_custom_workout(&saved_id).unwrap().unwrap();
        assert!(launched.last_used_at.is_some());
        // Session + 2 blocks = 3 sync ops, zero extra custom_workout upsert from last_used_at!
        let new_ops = rt.state.store.pending_outbox(500).unwrap();
        let extra_cw_ops = new_ops[outbox_before..]
            .iter()
            .filter(|o| o.entity_type == "custom_workout")
            .count();
        assert_eq!(extra_cw_ops, 0, "touching last_used_at must not queue a custom_workout sync op");
    }

    #[test]
    fn next_set_starts_from_the_weight_used_on_the_previous_set() {
        let t: i64 = 1_798_500_000_000;
        let mut s = State::new_in_memory(t);
        let mut tx = Tx::default();
        s.set_split(SplitKind::Push, t, &mut tx);
        s.start_workout(t, &mut tx);
        {
            let active = s.active.as_mut().unwrap();
            active.phase = WorkoutPhase::ActiveSet;
            let blk = &mut active.blocks[0];
            blk.execution_mode = ExecutionMode::Sequential;
            blk.slots.truncate(1);
            blk.slots[0].load_basis = LoadBasis::Known;
        }
        let prescribed = s.active.as_ref().unwrap().input_weight_lb;
        let used = prescribed - 10.0;
        s.active.as_mut().unwrap().input_weight_lb = used;
        s.log_current_set(t + 60_000, &mut tx);

        // Correcting the set during the rest changes the weight the rest screen tells you to set up.
        let set_id = s.active.as_ref().unwrap().last_logged_set_id.clone().unwrap();
        s.open_edit_logged_set(0, set_id, &mut tx);
        let used = used - 5.0;
        s.edit_set_weight_lb = used;
        s.save_edited_logged_set(t + 90_000, &mut tx);
        assert_eq!(s.active.as_ref().unwrap().input_weight_lb, used);

        s.skip_rest(t + 120_000, &mut tx);

        let active = s.active.as_ref().unwrap();
        assert_eq!((active.block_idx, active.blocks[0].current_round), (0, 2));
        assert_eq!(active.input_weight_lb, used);

        // The next exercise still starts from its own prescription.
        s.complete_current_block_early(t + 180_000, &mut tx);
        let active = s.active.as_ref().unwrap();
        let blk = &active.blocks[active.block_idx];
        assert_eq!(active.input_weight_lb, blk.slots[blk.active_slot].display_setting_lb);
    }

    #[test]
    fn first_set_of_a_never_logged_lift_replaces_the_starting_guess() {
        let t: i64 = 1_798_500_000_000;
        let mut s = State::new_in_memory(t);
        let mut tx = Tx::default();
        s.set_split(SplitKind::Push, t, &mut tx);
        s.start_workout(t, &mut tx);
        {
            let active = s.active.as_mut().unwrap();
            active.phase = WorkoutPhase::ActiveSet;
            let blk = &mut active.blocks[0];
            blk.execution_mode = ExecutionMode::Sequential;
            blk.total_rounds = 5;
            blk.slots.truncate(1);
            blk.slots[0].load_basis = LoadBasis::StartingGuess;
        }
        // The user picks a heavier weight and has plenty left, so set 2 should go up again.
        let used = s.active.as_ref().unwrap().input_weight_lb + 10.0;
        {
            let active = s.active.as_mut().unwrap();
            active.input_weight_lb = used;
            active.input_reps = active.blocks[0].slots[0].reps_max;
            active.input_rir = 6.0;
        }
        s.log_current_set(t + 60_000, &mut tx);
        let next = |s: &State| {
            let active = s.active.as_ref().unwrap();
            let slot = &active.blocks[0].slots[0];
            // The rest screen shows the weight to set up.
            assert_eq!(active.input_weight_lb, slot.display_setting_lb);
            slot.display_setting_lb
        };
        // Correcting set 1 during the rest works set 2 out again, from the RIR buttons or the editor.
        let easy = next(&s);
        s.adjust_last_logged_rir(0.0, t + 70_000, &mut tx);
        assert!(next(&s) < easy, "{} vs {easy}", next(&s));
        let set_id = s.active.as_ref().unwrap().last_logged_set_id.clone().unwrap();
        s.open_edit_logged_set(0, set_id, &mut tx);
        s.edit_set_rir = 6.0;
        s.save_edited_logged_set(t + 80_000, &mut tx);
        assert_eq!(next(&s), easy);
        // So does undoing it and logging it again.
        s.undo_last_logged_set(t + 90_000, &mut tx);
        s.active.as_mut().unwrap().input_rir = 0.0;
        s.log_current_set(t + 100_000, &mut tx);
        assert!(next(&s) < easy);
        s.adjust_last_logged_rir(6.0, t + 110_000, &mut tx);
        s.skip_rest(t + 120_000, &mut tx);
        // Correcting set 1 once set 2 is on screen updates the weight there too.
        let edit_first = |s: &mut State, rir: f32, tx: &mut Tx| {
            let set_id = s.active.as_ref().unwrap().blocks[0].logged_sets[0].set_id.clone();
            s.open_edit_logged_set(0, set_id, tx);
            s.edit_set_rir = rir;
            s.save_edited_logged_set(t + 130_000, tx);
        };
        edit_first(&mut s, 0.0, &mut tx);
        assert!(next(&s) < easy);
        edit_first(&mut s, 6.0, &mut tx);
        assert_eq!(next(&s), easy);
        let active = s.active.as_ref().unwrap();
        let slot = &active.blocks[0].slots[0];
        assert_eq!(slot.load_basis, LoadBasis::FirstSet);
        assert!(slot.display_setting_lb > used, "{} vs {used}", slot.display_setting_lb);
        assert_eq!(active.input_weight_lb, slot.display_setting_lb);

        // From set 3 on, the weight actually used carries over as usual.
        s.active.as_mut().unwrap().input_weight_lb = used;
        s.log_current_set(t + 180_000, &mut tx);
        s.skip_rest(t + 240_000, &mut tx);
        assert_eq!(s.active.as_ref().unwrap().input_weight_lb, used);

        // Deleting set 1 leaves the weight of the set that remains, not the one set 1 implied.
        s.undo_last_logged_set(t + 250_000, &mut tx);
        s.active.as_mut().unwrap().input_weight_lb = used + 5.0;
        s.log_current_set(t + 260_000, &mut tx);
        let set_id = s.active.as_ref().unwrap().blocks[0].logged_sets[0].set_id.clone();
        s.open_edit_logged_set(0, set_id, &mut tx);
        s.delete_edited_logged_set(t + 270_000, &mut tx);
        s.skip_rest(t + 280_000, &mut tx);
        assert_eq!(s.active.as_ref().unwrap().input_weight_lb, used + 5.0);
    }
}
