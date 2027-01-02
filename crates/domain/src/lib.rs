use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("invalid equipment constraint: {0}")]
    InvalidConstraint(String),
    #[error("entity not found: {0}")]
    NotFound(String),
}

/// Canonical 18 muscle groups tracked for local recovery and weekly effective volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MuscleGroup {
    Chest,
    UpperBack,
    Lats,
    FrontDelts,
    SideDelts,
    RearDelts,
    Biceps,
    Triceps,
    Forearms,
    Quads,
    Hamstrings,
    Glutes,
    Calves,
    Adductors,
    Traps,
    Abs,
    Erectors,
    HipFlexors,
}

impl MuscleGroup {
    pub const ALL: [MuscleGroup; 18] = [
        Self::Chest,
        Self::UpperBack,
        Self::Lats,
        Self::FrontDelts,
        Self::SideDelts,
        Self::RearDelts,
        Self::Biceps,
        Self::Triceps,
        Self::Forearms,
        Self::Quads,
        Self::Hamstrings,
        Self::Glutes,
        Self::Calves,
        Self::Adductors,
        Self::Traps,
        Self::Abs,
        Self::Erectors,
        Self::HipFlexors,
    ];

    pub fn default_recovery_hours(self) -> f32 {
        match self {
            Self::SideDelts | Self::RearDelts | Self::Biceps | Self::Forearms | Self::Calves | Self::Abs => 36.0,
            Self::Quads | Self::Hamstrings | Self::Glutes | Self::Erectors => 60.0,
            _ => 48.0,
        }
    }

    pub fn is_lower(self) -> bool {
        matches!(
            self,
            Self::Quads | Self::Hamstrings | Self::Glutes | Self::Calves | Self::Adductors | Self::HipFlexors
        )
    }

    pub fn is_push(self) -> bool {
        matches!(self, Self::Chest | Self::FrontDelts | Self::SideDelts | Self::Triceps)
    }

    pub fn is_pull(self) -> bool {
        matches!(
            self,
            Self::UpperBack | Self::Lats | Self::RearDelts | Self::Biceps | Self::Forearms | Self::Traps
        )
    }
}

/// Movement pattern used for similar-exercise swaps and antagonist superset pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementPattern {
    HorizontalPush,
    VerticalPush,
    HorizontalPull,
    VerticalPull,
    LateralRaise,
    RearDelt,
    ElbowFlexion,
    ElbowExtension,
    Squat,
    Hinge,
    HipThrust,
    CalfRaise,
    Core,
    Carry,
    Conditioning,
    Plyometric,
    Mobility,
}

impl MovementPattern {
    /// Antagonist pairing for time-saving supersets without overlapping local fatigue.
    pub fn antagonist(self) -> Option<Self> {
        match self {
            Self::HorizontalPush => Some(Self::HorizontalPull),
            Self::HorizontalPull => Some(Self::HorizontalPush),
            Self::VerticalPush => Some(Self::VerticalPull),
            Self::VerticalPull => Some(Self::VerticalPush),
            Self::ElbowFlexion => Some(Self::ElbowExtension),
            Self::ElbowExtension => Some(Self::ElbowFlexion),
            Self::Squat => Some(Self::Hinge),
            Self::Hinge => Some(Self::Squat),
            Self::LateralRaise => Some(Self::RearDelt),
            Self::RearDelt => Some(Self::LateralRaise),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExerciseCategory {
    Strength,
    Stretching,
    Cardio,
    Plyometrics,
    Olympic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadDisplayMode {
    /// Dumbbells held in both hands: UI shows per-hand weight (55 lb each), engine stores total (110 lb).
    PerHandPair,
    /// Single dumbbell or kettlebell (e.g., goblet squat, single-arm press).
    SingleImplement,
    /// Barbell + plates or plate-loaded sled (total load).
    TotalLoad,
    /// Selectorized stack (UI shows pin setting; engine accounts for pulley ratio).
    StackSetting,
    /// Resistance bands defined in actual lb.
    BandResistance,
    /// Bodyweight + optional added weight (belt/vest/DB).
    BodyweightPlus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PulleyRatio {
    OneToOne,
    TwoToOne,
}

impl PulleyRatio {
    pub fn factor(self) -> f32 {
        match self {
            Self::OneToOne => 1.0,
            Self::TwoToOne => 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BandSpec {
    pub id: String,
    /// Effective resistance rating in lb (required — bands are never color-only).
    pub effective_lb: f32,
    /// Optional printed stretch range (e.g., 25-50 lb).
    pub min_lb: Option<f32>,
    pub max_lb: Option<f32>,
    /// Optional visual color tag to locate the band on the hook.
    pub color_tag: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BandUses {
    pub standalone: bool,
    pub assistance: bool,
    pub cap_boost: bool,
}

/// Physical load constraints for a piece of equipment at a specific gym location.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "load_model", rename_all = "snake_case")]
pub enum EquipmentConstraint {
    FreeWeight {
        per_hand: bool,
        min_lb: f32,
        max_lb: f32,
        increment_lb: f32,
        discrete_lb: Option<Vec<f32>>,
    },
    PlateLoaded {
        bar_weight_lb: f32,
        max_total_lb: Option<f32>,
        smallest_plate_pair_lb: f32,
        plate_pairs: Option<Vec<(f32, u8)>>,
    },
    SelectorizedStack {
        min_lb: f32,
        max_lb: f32,
        increment_lb: f32,
        add_on_pin_lb: Option<f32>,
        pulley_ratio: PulleyRatio,
    },
    ResistanceBands {
        bands: Vec<BandSpec>,
        allow_stacking: bool,
        uses: BandUses,
    },
    Station {
        supports_added_weight: bool,
        max_added_weight_lb: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        added_weight_increment_lb: Option<f32>,
    },
}

impl EquipmentConstraint {
    pub fn load_model_tag(&self) -> &'static str {
        match self {
            Self::FreeWeight { .. } => "free_weight",
            Self::PlateLoaded { .. } => "plate_loaded",
            Self::SelectorizedStack { .. } => "selectorized_stack",
            Self::ResistanceBands { .. } => "resistance_bands",
            Self::Station { .. } => "station",
        }
    }

    /// Returns every physically achievable display setting in ascending order.
    /// For `FreeWeight { per_hand: true }`, values are **per hand** (what is stamped on the dumbbell).
    /// For `SelectorizedStack`, values are **pin settings** (before dividing by pulley ratio).
    pub fn available_settings_lb(&self) -> Vec<f32> {
        let mut out = Vec::new();
        match self {
            Self::FreeWeight {
                min_lb,
                max_lb,
                increment_lb,
                discrete_lb,
                ..
            } => {
                if let Some(list) = discrete_lb {
                    for &w in list {
                        if w.is_finite() && w > 0.0 {
                            out.push(round2(w));
                        }
                    }
                } else {
                    let step = if increment_lb.is_finite() && *increment_lb > 0.0 {
                        *increment_lb
                    } else {
                        5.0
                    };
                    let lo = min_lb.max(0.25);
                    let hi = max_lb.max(lo);
                    let mut x = lo;
                    let mut guard = 0usize;
                    while x <= hi + 1e-4 && guard < 5000 {
                        out.push(round2(x));
                        x += step;
                        guard += 1;
                    }
                    if out.last().copied().unwrap_or(0.0) < hi - 1e-3 {
                        out.push(round2(hi));
                    }
                }
            }
            Self::PlateLoaded {
                bar_weight_lb,
                max_total_lb,
                smallest_plate_pair_lb,
                plate_pairs,
            } => {
                let bar = bar_weight_lb.max(0.0);
                let valid_pairs: Vec<(i32, u8)> = plate_pairs
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .filter(|(plate_lb, count)| plate_lb.is_finite() && *plate_lb > 0.0 && *count > 0)
                    .map(|(plate_lb, count)| (((*plate_lb * 2.0 * 100.0).round() as i32), (*count).min(20)))
                    .filter(|(pair_units, _)| *pair_units > 0)
                    .collect();

                if !valid_pairs.is_empty() {
                    let bar_units = (bar * 100.0).round() as i32;
                    let cap_units = max_total_lb
                        .filter(|c| c.is_finite())
                        .map(|c| ((c.max(bar) + 1e-4) * 100.0).round() as i32)
                        .unwrap_or(i32::MAX);

                    // Bounded DP in hundredths of a lb so symmetric plate pairs yield exact loads
                    // without floating-point drift or combinatorial blowup.
                    let mut totals = std::collections::BTreeSet::new();
                    totals.insert(bar_units);
                    for (pair_units, count) in valid_pairs {
                        let mut next = totals.clone();
                        for _ in 0..count {
                            let prev_round: Vec<i32> = next.iter().copied().collect();
                            let mut added = false;
                            for t in prev_round {
                                if let Some(sum) = t.checked_add(pair_units) {
                                    if sum <= cap_units && next.len() < 4096 {
                                        added |= next.insert(sum);
                                    }
                                }
                            }
                            if !added || next.len() >= 4096 {
                                break;
                            }
                        }
                        totals = next;
                        if totals.len() >= 4096 {
                            break;
                        }
                    }
                    for t in totals {
                        out.push(round2(t as f32 / 100.0));
                    }
                } else {
                    let step = if smallest_plate_pair_lb.is_finite() && *smallest_plate_pair_lb > 0.0
                    {
                        *smallest_plate_pair_lb
                    } else {
                        5.0
                    };
                    let cap = max_total_lb.unwrap_or(bar + 600.0).max(bar);
                    let mut x = bar;
                    let mut guard = 0usize;
                    while x <= cap + 1e-4 && guard < 5000 {
                        out.push(round2(x));
                        x += step;
                        guard += 1;
                    }
                }
            }
            Self::SelectorizedStack {
                min_lb,
                max_lb,
                increment_lb,
                add_on_pin_lb,
                ..
            } => {
                let step = if increment_lb.is_finite() && *increment_lb > 0.0 {
                    *increment_lb
                } else {
                    10.0
                };
                let lo = min_lb.max(0.0);
                let hi = max_lb.max(lo);
                let pin = add_on_pin_lb
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(0.0);
                let mut x = lo;
                let mut guard = 0usize;
                while x <= hi + 1e-4 && guard < 5000 {
                    out.push(round2(x));
                    if pin > 0.0 && x + pin <= hi + pin + 1e-4 {
                        out.push(round2(x + pin));
                    }
                    x += step;
                    guard += 1;
                }
            }
            Self::ResistanceBands {
                bands,
                allow_stacking,
                ..
            } => {
                let mut expanded = Vec::new();
                for b in bands {
                    if b.effective_lb.is_finite() && b.effective_lb > 0.0 {
                        expanded.push(round2(b.effective_lb));
                    }
                }
                for &w in &expanded {
                    out.push(w);
                }
                if *allow_stacking && expanded.len() >= 2 {
                    // Pairwise and up-to-3 band stacks (capped to avoid combinatorial blowup)
                    let cap_n = expanded.len().min(12);
                    for i in 0..cap_n {
                        for j in (i + 1)..cap_n {
                            out.push(round2(expanded[i] + expanded[j]));
                            for k in (j + 1)..cap_n {
                                out.push(round2(expanded[i] + expanded[j] + expanded[k]));
                            }
                        }
                    }
                }
            }
            Self::Station {
                supports_added_weight,
                max_added_weight_lb,
                added_weight_increment_lb,
            } => {
                out.push(0.0);
                if *supports_added_weight {
                    let hi = max_added_weight_lb.unwrap_or(100.0).max(0.0);
                    let step = added_weight_increment_lb
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .unwrap_or(5.0);
                    let mut x = step;
                    let mut guard = 0usize;
                    while x <= hi + 1e-4 && guard < 5000 {
                        out.push(round2(x));
                        x += step;
                        guard += 1;
                    }
                    if hi > 0.0 && out.last().copied().unwrap_or(0.0) < hi - 1e-3 {
                        out.push(round2(hi));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.total_cmp(b));
        out.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        out
    }

    /// Maximum physically achievable setting in lb (per-hand for paired free weights).
    pub fn max_setting_lb(&self) -> Option<f32> {
        self.available_settings_lb().into_iter().last()
    }

    /// Returns the configured step increment (lb) for any equipment that allows
    /// weight adjustments (`FreeWeight`, `PlateLoaded`, `SelectorizedStack`, or a
    /// weighted `Station`). Returns `None` for unweighted stations and resistance bands.
    pub fn weight_increment_lb(&self) -> Option<f32> {
        match self {
            Self::FreeWeight { increment_lb, .. } => Some(
                if increment_lb.is_finite() && *increment_lb > 0.0 {
                    round2(*increment_lb)
                } else {
                    5.0
                },
            ),
            Self::PlateLoaded {
                smallest_plate_pair_lb,
                ..
            } => Some(
                if smallest_plate_pair_lb.is_finite() && *smallest_plate_pair_lb > 0.0 {
                    round2(*smallest_plate_pair_lb)
                } else {
                    5.0
                },
            ),
            Self::SelectorizedStack { increment_lb, .. } => Some(
                if increment_lb.is_finite() && *increment_lb > 0.0 {
                    round2(*increment_lb)
                } else {
                    10.0
                },
            ),
            Self::Station {
                supports_added_weight: true,
                added_weight_increment_lb,
                ..
            } => Some(
                added_weight_increment_lb
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .map(round2)
                    .unwrap_or(5.0),
            ),
            _ => None,
        }
    }

    /// Smallest achievable setting strictly above `current_lb`.
    pub fn next_setting_lb(&self, current_lb: f32) -> Option<f32> {
        self.available_settings_lb()
            .into_iter()
            .find(|&w| w > current_lb + 1e-3)
    }

    /// Largest achievable setting strictly below `current_lb`.
    pub fn prev_setting_lb(&self, current_lb: f32) -> Option<f32> {
        self.available_settings_lb()
            .into_iter()
            .rev()
            .find(|&w| w < current_lb - 1e-3)
    }

    /// Snaps a target setting to the largest achievable setting `<= target` (or the minimum setting
    /// if `target` is lighter than everything available).
    pub fn snap_setting_lb(&self, target_setting_lb: f32) -> Option<f32> {
        let loads = self.available_settings_lb();
        let first = *loads.first()?;
        let mut best = first;
        for w in loads {
            if w <= target_setting_lb + 1e-4 {
                best = w;
            } else {
                break;
            }
        }
        Some(best)
    }
}

fn round2(x: f32) -> f32 {
    (x * 100.0).round() / 100.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuscleContribution {
    pub muscle: MuscleGroup,
    /// `1.0` for primary, `0.5` (or custom) for secondary synergists.
    pub weight: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoPickTier {
    /// Curated 60-100 mainstream strength lifts eligible for automatic workout picks.
    Mainstream,
    /// High-skill / advanced lifts (e.g., pistol squats, muscle-ups, barbell behind-the-neck,
    /// Olympic lifts, dragon flags) — eligible for auto-pick ONLY when user opts in.
    Advanced,
    /// Default for non-curated RepDB entries, static holds, balance drills, and rehab moves:
    /// excluded from automatic picks, always available via Swap & Search (or if user Favorites).
    #[default]
    ManualOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExercisePreference {
    Favorite,
    Disliked,
    Excluded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExerciseSpec {
    pub id: String,
    pub name: String,
    pub category: ExerciseCategory,
    pub pattern: MovementPattern,
    pub auto_pick_tier: AutoPickTier,
    pub is_compound: bool,
    pub is_unilateral: bool,
    pub is_bodyweight: bool,
    pub load_display: LoadDisplayMode,
    /// Canonical primary equipment required (e.g. "dumbbell_pair", "olympic_barbell", "none").
    pub primary_equipment: String,
    /// Additional station/support equipment required (e.g. "adjustable_bench", "power_rack").
    pub extra_equipment: Vec<String>,
    pub muscles: Vec<MuscleContribution>,
    /// Ordered IDs of harder variations when hitting a weight cap.
    pub cap_escalation_chain: Vec<String>,
    pub default_sets: u8,
    pub default_rep_min: u16,
    pub default_rep_max: u16,
    pub default_rest_sec: u16,
    /// Relative fatigue/CNS cost (`1.0` = standard, `1.3` = heavy axial compound / sled, `0.6` = isolation).
    pub fatigue_cost: f32,
    pub warmup_eligible: bool,
    pub instructions: Vec<String>,
    pub tips: Vec<String>,
    pub image_start: Option<String>,
    pub image_peak: Option<String>,
}

impl ExerciseSpec {
    pub fn primary_muscles(&self) -> impl Iterator<Item = MuscleGroup> + '_ {
        self.muscles
            .iter()
            .filter(|m| m.weight >= 0.99)
            .map(|m| m.muscle)
    }

    pub fn required_equipment(&self) -> Vec<&str> {
        let mut req = Vec::new();
        if self.primary_equipment != "none" && !self.primary_equipment.is_empty() {
            req.push(self.primary_equipment.as_str());
        }
        for e in &self.extra_equipment {
            if !req.contains(&e.as_str()) {
                req.push(e.as_str());
            }
        }
        req
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub is_default: bool,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocationEquipment {
    pub location_id: String,
    pub equipment_id: String,
    pub available: bool,
    pub constraint: EquipmentConstraint,
    pub custom_photo_uri: Option<String>,
    pub notes: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuscleTarget {
    pub muscle: MuscleGroup,
    pub weekly_min_sets: f32,
    pub weekly_target_sets: f32,
    pub priority_weight: f32,
    pub recovery_hours: f32,
    pub updated_at: i64,
}

impl MuscleTarget {
    pub fn standard(muscle: MuscleGroup, now: i64) -> Self {
        let (min_s, tgt_s) = match muscle {
            MuscleGroup::Chest | MuscleGroup::Lats | MuscleGroup::UpperBack | MuscleGroup::Quads => (8.0, 14.0),
            MuscleGroup::Hamstrings | MuscleGroup::Glutes | MuscleGroup::SideDelts | MuscleGroup::Biceps | MuscleGroup::Triceps => (6.0, 12.0),
            _ => (4.0, 8.0),
        };
        Self {
            muscle,
            weekly_min_sets: min_s,
            weekly_target_sets: tgt_s,
            priority_weight: 1.0,
            recovery_hours: muscle.default_recovery_hours(),
            updated_at: now,
        }
    }

    pub fn is_priority(&self) -> bool {
        self.priority_weight >= 1.25
    }

    /// The weekly target to train toward: the chosen target, plus `PRIORITY_EXTRA_SETS` for a
    /// priority muscle. `weekly_target_sets` itself never changes, so turning priority off restores it.
    pub fn effective_weekly_target_sets(&self) -> f32 {
        if self.is_priority() {
            self.weekly_target_sets + PRIORITY_EXTRA_SETS
        } else {
            self.weekly_target_sets
        }
    }
}

/// Extra weekly sets for a muscle the user marked as a priority.
pub const PRIORITY_EXTRA_SETS: f32 = 4.0;

/// Sentinel `location_id` for workouts executed with no bound gym location (unconstrained mode).
pub const UNCONSTRAINED_LOCATION_ID: &str = "none";

pub fn is_unconstrained_location(location_id: &str) -> bool {
    location_id.is_empty() || location_id == UNCONSTRAINED_LOCATION_ID
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitKind {
    Lower,
    Upper,
    FullBody,
    Push,
    Pull,
    ArmsDelts,
    ChestBack,
    Conditioning,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapStrategy {
    RepExpand,
    MyoReps,
    HarderVariation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapAdaptation {
    pub uncapped_setting_lb: f32,
    pub capped_setting_lb: f32,
    pub baseline_reps: (u16, u16),
    pub adapted_reps: (u16, u16),
    pub strategy: CapStrategy,
    pub suggested_variation_id: Option<String>,
}

/// OpenSet-aligned execution modes covering hypertrophy lifting, plyometrics, and cardio/conditioning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    Sequential,
    Superset,
    Cluster,
    Circuit,
    Interval,
    Emom,
    Amrap,
    ForTime,
    Warmup,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetKind {
    Warmup,
    Working,
    Drop,
    MyoMini,
    Cluster,
    Interval,
    Station,
}

impl SetKind {
    /// Whether a row counts as a set of its own in set totals. Warm-ups don't, and neither do
    /// myo-rep mini-bursts, which are logged as rows but belong to their opening set.
    pub fn counts_as_set(self) -> bool {
        !matches!(self, Self::Warmup | Self::MyoMini)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreSetWarmupMode {
    /// Full warm-up sets (2–3 sets) for cold compounds, 1 feeler set for isolations or
    /// exercises whose primary muscles are already warm in this workout.
    #[default]
    SmartPerLift,
    /// Full warm-up sets only before the first warm-up-eligible compound of each new
    /// movement pattern in this workout.
    PerMovementPattern,
}

impl PreSetWarmupMode {
    pub fn as_setting_str(self) -> &'static str {
        match self {
            Self::SmartPerLift => "smart_per_lift",
            Self::PerMovementPattern => "per_movement_pattern",
        }
    }

    pub fn from_setting_str(raw: &str) -> Self {
        match raw.trim() {
            "per_movement_pattern" => Self::PerMovementPattern,
            _ => Self::SmartPerLift,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkoutSession {
    pub id: String,
    pub location_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub target_duration_min: u16,
    pub recommended_split: SplitKind,
    pub chosen_split: SplitKind,
    pub include_warmup: bool,
    pub include_plyo: bool,
    pub include_cardio: bool,
    pub include_stretch: bool,
    pub status: String,
}

/// Location binding strategy for a reusable custom workout template.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum CustomWorkoutLocation {
    /// Use whichever gym is currently selected on Today when the workout starts.
    #[default]
    ActiveLocation,
    /// Pin to a specific gym location (uses that gym's caps & gear without changing Today's gym).
    FixedLocation { location_id: String },
    /// No location assigned — run unconstrained with exact targets and no gym weight caps.
    NoLocation,
}

/// One exercise slot inside a `CustomWorkoutBlock` (1 slot normally, 2 slots for Supersets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomWorkoutSlot {
    pub exercise_id: String,
    /// Optional explicit target load in **canonical total lb** (2× per-hand for dumbbell pairs;
    /// effective resistance for cable stacks). When `None`, Anyset prescribes from history & gym.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_weight_lb: Option<f32>,
    /// Optional rep range floor override. When `None`, uses exercise defaults (or cap adaptation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_reps_min: Option<u16>,
    /// Optional rep range ceiling override. When `None`, uses exercise defaults (or cap adaptation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_reps_max: Option<u16>,
    /// Optional RIR override. When `None`, uses user's default target RIR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_rir: Option<f32>,
}

/// One block inside a `CustomWorkout` template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomWorkoutBlock {
    pub id: String,
    pub execution_mode: ExecutionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_label: Option<String>,
    pub slots: Vec<CustomWorkoutSlot>,
    pub sets: u8,
    pub rest_between_sets_sec: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_time_cap_sec: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_interval_sec: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intra_set_rest_sec: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo_cue: Option<String>,
}

/// A user-authored reusable custom workout template.
///
/// Note: `last_used_at` is intentionally local-only (not serialized into synced payloads) so
/// launching a template on one device never overwrites a template edit made on another device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomWorkout {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub location: CustomWorkoutLocation,
    #[serde(default)]
    pub include_warmup: bool,
    #[serde(default)]
    pub include_stretch: bool,
    pub blocks: Vec<CustomWorkoutBlock>,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default, skip_serializing)]
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExerciseBlock {
    pub id: String,
    pub session_id: String,
    pub block_order: u16,
    pub execution_mode: ExecutionMode,
    pub group_label: Option<String>,
    pub group_slot: Option<u8>,
    pub transition_sec: Option<u16>,
    pub planned_exercise_id: String,
    pub cap_adaptation: Option<CapAdaptation>,
    pub tempo_cue: Option<String>,
    pub burst_target_count: Option<u8>,
    pub block_time_cap_sec: Option<u32>,
    pub rest_between_sets_sec: u16,
    pub intra_set_rest_sec: Option<u16>,
}

/// Logged or prescribed set carrying its own `exercise_id` so mid-block swaps
/// attribute muscle volume and e1RM progression cleanly per set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkoutSet {
    pub id: String,
    pub block_id: String,
    pub exercise_id: String,
    pub set_index: u16,
    pub set_kind: SetKind,
    // Strength targets & actuals (total load stored internally; UI displays per-hand for DB pairs)
    pub target_weight_lb: Option<f32>,
    pub target_reps_min: Option<u16>,
    pub target_reps_max: Option<u16>,
    pub target_rir: Option<f32>,
    pub actual_weight_lb: Option<f32>,
    pub actual_reps: Option<u16>,
    pub actual_rir: Option<f32>,
    // Conditioning / Plyo / Cardio targets & actuals (OpenSet dimensions)
    pub target_distance_m: Option<f32>,
    pub target_duration_sec: Option<f32>,
    pub target_pace_sec_per_km: Option<f32>,
    pub actual_distance_m: Option<f32>,
    pub actual_duration_sec: Option<f32>,
    pub actual_pace_sec_per_km: Option<f32>,
    pub actual_watts: Option<f32>,
    pub actual_calories: Option<f32>,
    pub actual_rpe: Option<f32>,
    pub actual_rest_sec: Option<u32>,
    pub completed_at: Option<i64>,
}

/// Idempotent sync operation appended to the local SQLite outbox and Cloudflare DO op_log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncOp {
    pub op_id: String,
    pub client_id: String,
    pub entity_type: String,
    pub action: String,
    pub payload_json: String,
    pub created_at: i64,
}

impl SyncOp {
    pub fn new(
        client_id: impl Into<String>,
        entity_type: impl Into<String>,
        action: impl Into<String>,
        payload_json: String,
        created_at: i64,
    ) -> Self {
        Self {
            op_id: Uuid::now_v7().to_string(),
            client_id: client_id.into(),
            entity_type: entity_type.into(),
            action: action.into(),
            payload_json,
            created_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_increments_generate_exact_settings_and_step_cleanly() {
        let fw = EquipmentConstraint::FreeWeight {
            per_hand: true,
            min_lb: 5.0,
            max_lb: 10.0,
            increment_lb: 1.25,
            discrete_lb: None,
        };
        assert_eq!(fw.weight_increment_lb(), Some(1.25));
        assert_eq!(fw.available_settings_lb(), vec![5.0, 6.25, 7.5, 8.75, 10.0]);
        assert_eq!(fw.next_setting_lb(5.0), Some(6.25));
        assert_eq!(fw.next_setting_lb(10.0), None);
        assert_eq!(fw.prev_setting_lb(7.5), Some(6.25));
        assert_eq!(fw.prev_setting_lb(5.0), None);

        let plate = EquipmentConstraint::PlateLoaded {
            bar_weight_lb: 45.0,
            max_total_lb: Some(50.0),
            smallest_plate_pair_lb: 1.25,
            plate_pairs: None,
        };
        assert_eq!(plate.weight_increment_lb(), Some(1.25));
        assert_eq!(
            plate.available_settings_lb(),
            vec![45.0, 46.25, 47.5, 48.75, 50.0]
        );

        let stack = EquipmentConstraint::SelectorizedStack {
            min_lb: 10.0,
            max_lb: 40.0,
            increment_lb: 15.0,
            add_on_pin_lb: Some(2.5),
            pulley_ratio: PulleyRatio::OneToOne,
        };
        assert_eq!(stack.weight_increment_lb(), Some(15.0));
        assert_eq!(
            stack.available_settings_lb(),
            vec![10.0, 12.5, 25.0, 27.5, 40.0, 42.5]
        );
        assert_eq!(stack.next_setting_lb(10.0), Some(12.5));
        assert_eq!(stack.next_setting_lb(12.5), Some(25.0));
        assert_eq!(stack.prev_setting_lb(25.0), Some(12.5));

        let station = EquipmentConstraint::Station {
            supports_added_weight: true,
            max_added_weight_lb: Some(10.0),
            added_weight_increment_lb: Some(2.5),
        };
        assert_eq!(station.weight_increment_lb(), Some(2.5));
        assert_eq!(
            station.available_settings_lb(),
            vec![0.0, 2.5, 5.0, 7.5, 10.0]
        );
        assert_eq!(station.next_setting_lb(0.0), Some(2.5));
        assert_eq!(station.prev_setting_lb(2.5), Some(0.0));
    }

    #[test]
    fn legacy_station_json_without_increment_deserializes_with_default_5lb() {
        let json = r#"{"load_model":"station","supports_added_weight":true,"max_added_weight_lb":20.0}"#;
        let parsed: EquipmentConstraint = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.weight_increment_lb(), Some(5.0));
        assert_eq!(
            parsed.available_settings_lb(),
            vec![0.0, 5.0, 10.0, 15.0, 20.0]
        );
    }

    #[test]
    fn plate_pairs_inventory_computes_exact_achievable_barbell_loads() {
        let limited = EquipmentConstraint::PlateLoaded {
            bar_weight_lb: 45.0,
            max_total_lb: Some(405.0),
            smallest_plate_pair_lb: 5.0,
            plate_pairs: Some(vec![(45.0, 1), (10.0, 1)]),
        };
        assert_eq!(
            limited.available_settings_lb(),
            vec![45.0, 65.0, 135.0, 155.0]
        );
        assert_eq!(limited.max_setting_lb(), Some(155.0));
        assert_eq!(limited.snap_setting_lb(120.0), Some(65.0));
        assert_eq!(limited.next_setting_lb(65.0), Some(135.0));

        // Capping below achievable pair sum filters out loads above max_total_lb
        let capped = EquipmentConstraint::PlateLoaded {
            bar_weight_lb: 45.0,
            max_total_lb: Some(140.0),
            smallest_plate_pair_lb: 5.0,
            plate_pairs: Some(vec![(45.0, 1), (10.0, 1)]),
        };
        assert_eq!(capped.available_settings_lb(), vec![45.0, 65.0, 135.0]);

        // Empty plate_pairs falls back cleanly to uniform stepping
        let unlimited = EquipmentConstraint::PlateLoaded {
            bar_weight_lb: 45.0,
            max_total_lb: Some(55.0),
            smallest_plate_pair_lb: 5.0,
            plate_pairs: Some(vec![]),
        };
        assert_eq!(unlimited.available_settings_lb(), vec![45.0, 50.0, 55.0]);
    }
}
