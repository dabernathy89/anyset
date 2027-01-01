//! Central unit system preferences and drift-free formatting / stepping helpers.
//!
//! Canonical storage in SQLite and OpenSet v1 remains `lb` and `meters`.
//! Toggling `LB <-> KG` or `KM/M <-> MI/FT` NEVER mutates persisted loads or distances;
//! it only converts display values and provides natural metric/imperial UI steps.

use anyset_domain::{ExerciseSpec, LoadDisplayMode};
use serde::{Deserialize, Serialize};

pub const LB_PER_KG: f32 = 2.204_622_6;
pub const METERS_PER_MILE: f32 = 1609.344;
pub const FEET_PER_METER: f32 = 3.280_84;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeightUnit {
    #[default]
    Lb,
    Kg,
}

impl WeightUnit {
    pub fn as_setting_str(self) -> &'static str {
        match self {
            Self::Lb => "lb",
            Self::Kg => "kg",
        }
    }

    pub fn from_setting_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "kg" | "metric" => Self::Kg,
            _ => Self::Lb,
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Lb => "lb",
            Self::Kg => "kg",
        }
    }

    pub fn upper(self) -> &'static str {
        match self {
            Self::Lb => "LB",
            Self::Kg => "KG",
        }
    }

    /// Valid custom increment input range in the active display unit.
    pub fn increment_bounds(self) -> (f32, f32) {
        match self {
            Self::Lb => (0.25, 100.0),
            Self::Kg => (0.125, 50.0),
        }
    }

    /// Valid stack add-on pin input range in the active display unit.
    pub fn pin_bounds(self) -> (f32, f32) {
        match self {
            Self::Lb => (0.25, 50.0),
            Self::Kg => (0.125, 25.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistanceUnit {
    #[default]
    Metric, // m / km, pace /km
    Imperial, // ft / mi, pace /mi
}

impl DistanceUnit {
    pub fn as_setting_str(self) -> &'static str {
        match self {
            Self::Metric => "metric",
            Self::Imperial => "imperial",
        }
    }

    pub fn from_setting_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "imperial" | "mi" | "ft" => Self::Imperial,
            _ => Self::Metric,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UnitPrefs {
    pub weight: WeightUnit,
    pub distance: DistanceUnit,
}

/// Optional per-exercise session-only unit override inside an active workout.
/// `None` inherits the global `UnitPrefs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UnitOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<WeightUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<DistanceUnit>,
}

impl UnitOverride {
    pub fn resolve(self, global: UnitPrefs) -> UnitPrefs {
        UnitPrefs {
            weight: self.weight.unwrap_or(global.weight),
            distance: self.distance.unwrap_or(global.distance),
        }
    }

    pub fn is_weight_overridden(self, global: UnitPrefs) -> bool {
        self.weight.is_some_and(|w| w != global.weight)
    }

    pub fn is_distance_overridden(self, global: UnitPrefs) -> bool {
        self.distance.is_some_and(|d| d != global.distance)
    }
}

impl UnitPrefs {
    pub fn weight_short(&self) -> &'static str {
        self.weight.short()
    }

    pub fn weight_upper(&self) -> &'static str {
        self.weight.upper()
    }

    pub fn format_weight_value(&self, lb: f32) -> String {
        format_weight_value(lb, self.weight)
    }

    pub fn format_weight_with_unit(&self, lb: f32) -> String {
        format_weight_with_unit(lb, self.weight)
    }

    pub fn format_e1rm(&self, e1rm_lb: f32) -> String {
        match self.weight {
            WeightUnit::Lb => format!("{} lb", e1rm_lb.round().max(0.0) as i32),
            WeightUnit::Kg => format_weight_with_unit(e1rm_lb.max(0.0), WeightUnit::Kg),
        }
    }

    pub fn format_delta(&self, delta_lb: f32) -> String {
        match self.weight {
            WeightUnit::Lb => {
                let r = delta_lb.round() as i32;
                if r == 0 {
                    "0 lb".into()
                } else if r > 0 {
                    format!("+{r} lb")
                } else {
                    format!("\u{2212}{} lb", -r)
                }
            }
            WeightUnit::Kg => {
                let kg = ((delta_lb / LB_PER_KG) * 2.0).round() / 2.0;
                if kg.abs() < 0.05 {
                    "0 kg".into()
                } else if kg > 0.0 {
                    format!("+{} kg", format_clean_num(kg))
                } else {
                    format!("\u{2212}{} kg", format_clean_num(-kg))
                }
            }
        }
    }

    pub fn display_weight(&self, lb: f32) -> f32 {
        display_weight(lb, self.weight)
    }

    pub fn to_canonical_lb(&self, display_val: f32) -> f32 {
        to_canonical_lb(display_val, self.weight)
    }

    pub fn format_distance(&self, meters: f32) -> String {
        format_distance(meters, self.distance)
    }

    pub fn format_pace(&self, sec_per_1000m: f32, is_erg: bool) -> String {
        format_pace(sec_per_1000m, is_erg, self.distance)
    }

    pub fn load_unit_label(&self, spec: Option<&ExerciseSpec>) -> &'static str {
        match (self.weight, spec.map(|s| s.load_display)) {
            (WeightUnit::Lb, Some(LoadDisplayMode::PerHandPair)) => "LB EACH HAND",
            (WeightUnit::Lb, Some(LoadDisplayMode::SingleImplement)) => "LB IMPLEMENT",
            (WeightUnit::Lb, Some(LoadDisplayMode::StackSetting)) => "LB STACK PIN",
            (WeightUnit::Lb, Some(LoadDisplayMode::BandResistance)) => "LB BAND",
            (WeightUnit::Lb, Some(LoadDisplayMode::BodyweightPlus)) => "LB ADDED",
            (WeightUnit::Lb, _) => "LB TOTAL",
            (WeightUnit::Kg, Some(LoadDisplayMode::PerHandPair)) => "KG EACH HAND",
            (WeightUnit::Kg, Some(LoadDisplayMode::SingleImplement)) => "KG IMPLEMENT",
            (WeightUnit::Kg, Some(LoadDisplayMode::StackSetting)) => "KG STACK PIN",
            (WeightUnit::Kg, Some(LoadDisplayMode::BandResistance)) => "KG BAND",
            (WeightUnit::Kg, Some(LoadDisplayMode::BodyweightPlus)) => "KG ADDED",
            (WeightUnit::Kg, _) => "KG TOTAL",
        }
    }

    pub fn short_unit_label(&self, spec: Option<&ExerciseSpec>) -> &'static str {
        match (self.weight, spec.map(|s| s.load_display)) {
            (WeightUnit::Lb, Some(LoadDisplayMode::PerHandPair)) => "lb each",
            (WeightUnit::Lb, Some(LoadDisplayMode::StackSetting)) => "lb pin",
            (WeightUnit::Lb, Some(LoadDisplayMode::BandResistance)) => "lb band",
            (WeightUnit::Lb, Some(LoadDisplayMode::BodyweightPlus)) => "lb +BW",
            (WeightUnit::Lb, _) => "lb",
            (WeightUnit::Kg, Some(LoadDisplayMode::PerHandPair)) => "kg each",
            (WeightUnit::Kg, Some(LoadDisplayMode::StackSetting)) => "kg pin",
            (WeightUnit::Kg, Some(LoadDisplayMode::BandResistance)) => "kg band",
            (WeightUnit::Kg, Some(LoadDisplayMode::BodyweightPlus)) => "kg +BW",
            (WeightUnit::Kg, _) => "kg",
        }
    }

    pub fn history_unit_tag(&self, spec: Option<&ExerciseSpec>) -> &'static str {
        match (self.weight, spec.map(|s| s.load_display)) {
            (WeightUnit::Lb, Some(LoadDisplayMode::PerHandPair)) => "LB EACH",
            (WeightUnit::Lb, Some(LoadDisplayMode::BandResistance)) => "LB BAND",
            (WeightUnit::Lb, Some(LoadDisplayMode::BodyweightPlus)) => "LB +BW",
            (WeightUnit::Lb, _) => "LB",
            (WeightUnit::Kg, Some(LoadDisplayMode::PerHandPair)) => "KG EACH",
            (WeightUnit::Kg, Some(LoadDisplayMode::BandResistance)) => "KG BAND",
            (WeightUnit::Kg, Some(LoadDisplayMode::BodyweightPlus)) => "KG +BW",
            (WeightUnit::Kg, _) => "KG",
        }
    }
}

pub fn round2(v: f32) -> f32 {
    let r = (v * 100.0).round() / 100.0;
    if r.abs() < 0.005 { 0.0 } else { r }
}

pub fn format_clean_num(v: f32) -> String {
    let r = round2(v);
    if (r - r.round()).abs() < 0.005 {
        format!("{}", r.round() as i32)
    } else if ((r * 10.0) - (r * 10.0).round()).abs() < 0.05 {
        format!("{r:.1}")
    } else {
        format!("{r:.2}")
    }
}

pub fn format_lb(v: f32) -> String {
    format_clean_num(v)
}

pub fn kg_to_lb(kg: f32) -> f32 {
    round2(kg * LB_PER_KG)
}

pub fn lb_to_kg_display(lb: f32) -> f32 {
    let kg = lb / LB_PER_KG;
    let snapped = (kg * 4.0).round() / 4.0;
    if snapped.abs() < 0.005 { 0.0 } else { snapped }
}

pub fn display_weight(lb: f32, unit: WeightUnit) -> f32 {
    match unit {
        WeightUnit::Lb => round2(lb),
        WeightUnit::Kg => lb_to_kg_display(lb),
    }
}

pub fn to_canonical_lb(display_val: f32, unit: WeightUnit) -> f32 {
    match unit {
        WeightUnit::Lb => round2(display_val),
        WeightUnit::Kg => kg_to_lb(display_val),
    }
}

pub fn format_weight_value(lb: f32, unit: WeightUnit) -> String {
    format_clean_num(display_weight(lb, unit))
}

pub fn format_weight_with_unit(lb: f32, unit: WeightUnit) -> String {
    format!("{} {}", format_weight_value(lb, unit), unit.short())
}

/// Natural gym-plate metric step corresponding to a canonical `step_lb` increment.
pub fn natural_metric_step_kg(step_lb: f32) -> f32 {
    if step_lb <= 1.5 {
        0.5
    } else if step_lb <= 3.0 {
        1.25
    } else if step_lb <= 6.0 {
        2.5
    } else if step_lb <= 12.0 {
        5.0
    } else if step_lb <= 17.5 {
        7.5
    } else {
        ((step_lb / LB_PER_KG) / 2.5).round().max(1.0) * 2.5
    }
}

/// Step size expressed in the active display unit (`lb` or natural `kg` jump).
pub fn step_in_display_unit(step_lb: f32, unit: WeightUnit) -> f32 {
    match unit {
        WeightUnit::Lb => round2(step_lb.max(0.25)),
        WeightUnit::Kg => natural_metric_step_kg(step_lb),
    }
}

/// Displayed step value that maps classic imperial jumps (`5 lb`, `10 lb`, ...)
/// to natural gym-plate metric steps (`2.5 kg`, `5 kg`, ...) while preserving
/// explicit custom metric entries (`2 kg`, `3 kg`, ...).
pub fn display_step_in_unit(step_lb: f32, unit: WeightUnit) -> f32 {
    match unit {
        WeightUnit::Lb => round2(step_lb.max(0.25)),
        WeightUnit::Kg => {
            const STANDARD_LB_STEPS: [f32; 6] = [1.0, 2.5, 5.0, 10.0, 15.0, 20.0];
            if STANDARD_LB_STEPS
                .iter()
                .any(|&s| (step_lb - s).abs() < 0.15)
            {
                natural_metric_step_kg(step_lb)
            } else {
                lb_to_kg_display(step_lb)
            }
        }
    }
}

/// Adjust a canonical `lb` load by a display-unit delta without cumulative rounding drift.
pub fn step_canonical_lb_by_display_delta(
    current_lb: f32,
    delta_display: f32,
    unit: WeightUnit,
) -> f32 {
    match unit {
        WeightUnit::Lb => round2(current_lb + delta_display),
        WeightUnit::Kg => {
            let next_kg = (lb_to_kg_display(current_lb) + delta_display).max(0.0);
            kg_to_lb(next_kg)
        }
    }
}

/// Preset chip values (in the active display unit) for FreeWeight / PlateLoaded / Station steps.
pub fn equipment_step_presets(unit: WeightUnit, is_stack: bool) -> &'static [f32] {
    match (unit, is_stack) {
        (WeightUnit::Lb, false) => &[1.0, 2.5, 5.0, 10.0],
        (WeightUnit::Lb, true) => &[5.0, 10.0, 15.0, 20.0],
        (WeightUnit::Kg, false) => &[0.5, 1.25, 2.5, 5.0],
        (WeightUnit::Kg, true) => &[2.5, 5.0, 7.5, 10.0],
    }
}

/// Extended quick-pick preset chips (in active display unit) for the Edit Weight Increment sheet.
pub fn sheet_step_presets(unit: WeightUnit, is_stack: bool) -> &'static [f32] {
    match (unit, is_stack) {
        (WeightUnit::Lb, false) => &[0.5, 1.0, 1.25, 2.5, 5.0, 10.0],
        (WeightUnit::Lb, true) => &[5.0, 7.5, 10.0, 12.5, 15.0, 20.0],
        (WeightUnit::Kg, false) => &[0.25, 0.5, 1.25, 2.5, 5.0, 10.0],
        (WeightUnit::Kg, true) => &[2.5, 5.0, 7.5, 10.0, 12.5, 15.0],
    }
}

/// Quick-pick preset chips (in active display unit) for stack add-on pins.
pub fn sheet_pin_presets(unit: WeightUnit) -> &'static [f32] {
    match unit {
        WeightUnit::Lb => &[2.5, 5.0, 7.5],
        WeightUnit::Kg => &[1.25, 2.5, 5.0],
    }
}

/// Default PlateLoaded max-cap adjustment delta (in active display unit).
pub fn plate_max_delta_display(step_lb: f32, unit: WeightUnit) -> f32 {
    match unit {
        WeightUnit::Lb => round2(step_lb.max(25.0)),
        WeightUnit::Kg => natural_metric_step_kg(step_lb).max(10.0),
    }
}

/// Smallest per-hand/band UI step (`5 lb` vs `2.5 kg`) in active display unit.
pub fn default_coarse_delta_display(unit: WeightUnit) -> f32 {
    match unit {
        WeightUnit::Lb => 5.0,
        WeightUnit::Kg => 2.5,
    }
}

pub fn format_mmss(total_secs: i64) -> String {
    let s = total_secs.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn format_distance(meters: f32, unit: DistanceUnit) -> String {
    let m = meters.max(0.0);
    match unit {
        DistanceUnit::Metric => {
            if m >= 1000.0 && (m % 1000.0).abs() < 1.0 {
                format!("{:.0} km", m / 1000.0)
            } else {
                format!("{} m", format_clean_num(m))
            }
        }
        DistanceUnit::Imperial => {
            if m < 400.0 {
                format!("{} ft", (m * FEET_PER_METER).round() as i32)
            } else {
                format!("{:.2} mi", m / METERS_PER_MILE)
            }
        }
    }
}

/// Format pace from seconds per 1000m.
/// SkiErg & RowErg (`is_erg == true`) ALWAYS display `/500m` regardless of `DistanceUnit`.
pub fn format_pace(sec_per_1000m: f32, is_erg: bool, unit: DistanceUnit) -> String {
    if is_erg {
        let sec_per_500m = (sec_per_1000m * 0.5).round() as i64;
        format!("{} /500m", format_mmss(sec_per_500m))
    } else {
        match unit {
            DistanceUnit::Metric => format!("{} /km", format_mmss(sec_per_1000m.round() as i64)),
            DistanceUnit::Imperial => {
                let sec_per_mile = (sec_per_1000m * (METERS_PER_MILE / 1000.0)).round() as i64;
                format!("{} /mi", format_mmss(sec_per_mile))
            }
        }
    }
}

/// Conditioning distance stepper delta in canonical meters + crisp button label.
pub fn distance_step_for_ui(
    current_m: f32,
    metric_step_m: f32,
    unit: DistanceUnit,
) -> (f32, String) {
    match unit {
        DistanceUnit::Metric => (metric_step_m, format!("{} m", format_clean_num(metric_step_m))),
        DistanceUnit::Imperial => {
            if current_m < 400.0 {
                (25.0 / FEET_PER_METER, "25 ft".to_string())
            } else {
                (0.1 * METERS_PER_MILE, "0.1 mi".to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lb_kg_toggle_preserves_canonical_load_with_zero_drift() {
        let canonical_db_lb = 55.0_f32;
        let canonical_bar_lb = 45.0_f32;
        let canonical_plate_lb = 2.5_f32;

        // Clean gym-plate quarter-kg formatting (no float noise like 24.94758)
        assert_eq!(format_weight_value(canonical_db_lb, WeightUnit::Lb), "55");
        assert_eq!(format_weight_value(canonical_db_lb, WeightUnit::Kg), "25");
        assert_eq!(format_weight_value(canonical_bar_lb, WeightUnit::Kg), "20.5");
        assert_eq!(format_weight_value(canonical_plate_lb, WeightUnit::Kg), "1.25");
        assert_eq!(format_weight_value(225.0, WeightUnit::Kg), "102");
        assert_eq!(format_weight_value(135.0, WeightUnit::Kg), "61.25");

        // Metric preset round-trip displays exact entered value without drift
        for kg in [0.5_f32, 1.25, 2.5, 5.0, 7.5, 10.0, 20.0, 25.0] {
            let stored_lb = kg_to_lb(kg);
            assert_eq!(
                lb_to_kg_display(stored_lb),
                kg,
                "metric preset {kg} kg drifted through {stored_lb} lb"
            );
        }

        // Repeated UI toggles never mutate canonical lb
        let mut prefs = UnitPrefs::default();
        for _ in 0..20 {
            prefs.weight = WeightUnit::Kg;
            assert_eq!(prefs.format_weight_value(canonical_db_lb), "25");
            prefs.weight = WeightUnit::Lb;
            assert_eq!(prefs.format_weight_value(canonical_db_lb), "55");
        }
        assert!((canonical_db_lb - 55.0).abs() < f32::EPSILON);

        // Repeated metric stepping stays drift-free on crisp 2.5 kg boundaries
        let mut w = 55.0_f32; // displays 25 kg
        w = step_canonical_lb_by_display_delta(w, -2.5, WeightUnit::Kg);
        assert_eq!(format_weight_value(w, WeightUnit::Kg), "22.5");
        w = step_canonical_lb_by_display_delta(w, -2.5, WeightUnit::Kg);
        assert_eq!(format_weight_value(w, WeightUnit::Kg), "20");
        w = step_canonical_lb_by_display_delta(w, 2.5, WeightUnit::Kg);
        assert_eq!(format_weight_value(w, WeightUnit::Kg), "22.5");
        w = step_canonical_lb_by_display_delta(w, 2.5, WeightUnit::Kg);
        assert_eq!(format_weight_value(w, WeightUnit::Kg), "25");
    }

    #[test]
    fn distance_and_pace_respect_imperial_while_ergs_stay_per_500m() {
        // 1000m in 240s -> 240 sec/km
        let sec_per_1000m = 240.0_f32;
        assert_eq!(format_pace(sec_per_1000m, false, DistanceUnit::Metric), "4:00 /km");
        assert_eq!(format_pace(sec_per_1000m, false, DistanceUnit::Imperial), "6:26 /mi");
        // Ergs always /500m regardless of DistanceUnit
        assert_eq!(format_pace(sec_per_1000m, true, DistanceUnit::Metric), "2:00 /500m");
        assert_eq!(format_pace(sec_per_1000m, true, DistanceUnit::Imperial), "2:00 /500m");

        // Distance formatting
        assert_eq!(format_distance(50.0, DistanceUnit::Metric), "50 m");
        assert_eq!(format_distance(50.0, DistanceUnit::Imperial), "164 ft");
        assert_eq!(format_distance(1000.0, DistanceUnit::Metric), "1 km");
        assert_eq!(format_distance(1000.0, DistanceUnit::Imperial), "0.62 mi");
        assert_eq!(format_distance(1609.344, DistanceUnit::Imperial), "1.00 mi");
    }

    #[test]
    fn unit_labels_match_load_display_modes() {
        let prefs_lb = UnitPrefs {
            weight: WeightUnit::Lb,
            distance: DistanceUnit::Metric,
        };
        let prefs_kg = UnitPrefs {
            weight: WeightUnit::Kg,
            distance: DistanceUnit::Imperial,
        };
        assert_eq!(prefs_lb.load_unit_label(None), "LB TOTAL");
        assert_eq!(prefs_kg.load_unit_label(None), "KG TOTAL");
        assert_eq!(prefs_lb.short_unit_label(None), "lb");
        assert_eq!(prefs_kg.short_unit_label(None), "kg");
        assert_eq!(prefs_lb.history_unit_tag(None), "LB");
        assert_eq!(prefs_kg.history_unit_tag(None), "KG");
    }

    #[test]
    fn unit_override_resolves_and_roundtrips_json() {
        let global = UnitPrefs {
            weight: WeightUnit::Lb,
            distance: DistanceUnit::Metric,
        };
        let empty = UnitOverride::default();
        assert_eq!(empty.resolve(global), global);
        assert!(!empty.is_weight_overridden(global));
        assert!(!empty.is_distance_overridden(global));
        assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");

        let kg_only = UnitOverride {
            weight: Some(WeightUnit::Kg),
            distance: None,
        };
        assert_eq!(
            kg_only.resolve(global),
            UnitPrefs {
                weight: WeightUnit::Kg,
                distance: DistanceUnit::Metric,
            }
        );
        assert!(kg_only.is_weight_overridden(global));
        assert!(!kg_only.is_distance_overridden(global));
        let json = serde_json::to_string(&kg_only).unwrap();
        assert_eq!(json, r#"{"weight":"kg"}"#);
        let parsed: UnitOverride = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, kg_only);

        // If global later changes to match override, override is no longer considered divergent
        let global_kg = UnitPrefs {
            weight: WeightUnit::Kg,
            distance: DistanceUnit::Metric,
        };
        assert!(!kg_only.is_weight_overridden(global_kg));
    }
}
