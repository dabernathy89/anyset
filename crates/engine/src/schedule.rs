//! Which kind of workout to recommend today, from recovery and the user's optional training plan.

use anyset_domain::{MuscleGroup, SplitKind};
use serde::{Deserialize, Serialize};

use crate::recovery::RecoverySnapshot;

/// What the user mainly trains for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingGoal {
    #[default]
    BuildMuscle,
    /// Lifting plus dedicated conditioning days.
    Mixed,
}

impl TrainingGoal {
    pub fn as_setting_str(self) -> &'static str {
        match self {
            Self::BuildMuscle => "build_muscle",
            Self::Mixed => "mixed",
        }
    }

    pub fn from_setting_str(raw: &str) -> Self {
        match raw.trim() {
            "mixed" => Self::Mixed,
            _ => Self::BuildMuscle,
        }
    }
}

/// The user's optional training plan. With nothing set, lifting days are read from the past week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingProfile {
    pub goal: TrainingGoal,
    /// Lifting days per week, or `None` if the user hasn't said.
    pub lifting_days: Option<u8>,
    /// Conditioning days per week. Only used with [`TrainingGoal::Mixed`].
    pub conditioning_days: u8,
}

impl Default for TrainingProfile {
    fn default() -> Self {
        Self {
            goal: TrainingGoal::BuildMuscle,
            lifting_days: None,
            conditioning_days: Self::DEFAULT_CONDITIONING_DAYS,
        }
    }
}

impl TrainingProfile {
    pub const DEFAULT_CONDITIONING_DAYS: u8 = 2;
    /// Lifting days assumed for the mixed goal when the user hasn't said.
    const MIXED_LIFTING_DAYS: u8 = 3;
    /// Up to this many lifting days, every lifting day trains the whole body.
    const MAX_FULL_BODY_DAYS: u8 = 3;

    /// Lifting days a week: what the user said, or for the mixed goal a default. Otherwise it is
    /// today plus the lifting days already in the past week, so someone who trains more often moves
    /// from Full Body to splits without setting anything.
    fn planned_lifting_days(&self, recovery: &RecoverySnapshot) -> u8 {
        self.lifting_days.unwrap_or(match self.goal {
            TrainingGoal::Mixed => Self::MIXED_LIFTING_DAYS,
            TrainingGoal::BuildMuscle => recovery.lifting_days_this_week.saturating_add(1),
        })
    }
}

/// Muscles that decide which split is due. The rest (calves, forearms, traps and so on) get most of
/// their work as helpers, so their direct sets rarely reach target and would always look overdue.
fn drives_split(m: MuscleGroup) -> bool {
    matches!(
        m,
        MuscleGroup::Quads
            | MuscleGroup::Hamstrings
            | MuscleGroup::Glutes
            | MuscleGroup::Chest
            | MuscleGroup::SideDelts
            | MuscleGroup::Triceps
            | MuscleGroup::Lats
            | MuscleGroup::UpperBack
            | MuscleGroup::Biceps
    )
}

/// Recommends today's workout. With a mixed goal, conditioning days are spread between lifting days.
/// Lifting days are Full Body at three or fewer a week, and otherwise the split most due.
pub fn recommend_split(recovery: &RecoverySnapshot, profile: &TrainingProfile) -> SplitKind {
    if profile.goal == TrainingGoal::Mixed && conditioning_is_due(recovery, profile) {
        return SplitKind::Conditioning;
    }
    if profile.planned_lifting_days(recovery) <= TrainingProfile::MAX_FULL_BODY_DAYS {
        return SplitKind::FullBody;
    }
    most_due_split(recovery)
}

fn conditioning_is_due(recovery: &RecoverySnapshot, profile: &TrainingProfile) -> bool {
    let lifting = u32::from(profile.planned_lifting_days(recovery).max(1));
    let conditioning = u32::from(profile.conditioning_days);
    let lifted = u32::from(recovery.lifting_days_this_week);
    let conditioned = u32::from(recovery.conditioning_days_this_week);
    // Due halfway to the point where the next conditioning day would fall if spread evenly.
    conditioned < conditioning && 2 * lifted * conditioning >= (2 * conditioned + 1) * lifting
}

fn most_due_split(recovery: &RecoverySnapshot) -> SplitKind {
    let sum_due = |pred: fn(MuscleGroup) -> bool| -> f32 {
        recovery
            .muscles
            .values()
            .filter(|m| pred(m.muscle))
            .map(|m| m.due_score * if drives_split(m.muscle) { 1.0 } else { 0.25 })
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
