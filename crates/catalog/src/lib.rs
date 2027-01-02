//! Build-time ETL and query layer for the RepDB exercise & equipment catalog.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyset_domain::{
    AutoPickTier, ExerciseCategory, ExerciseSpec, LoadDisplayMode, MovementPattern,
    MuscleContribution, MuscleGroup,
};
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("toml parse error: {0}")]
    Toml(#[from] toml::de::Error),
    #[cfg(not(target_arch = "wasm32"))]
    #[error("sqlite error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("invalid catalog reference: {0}")]
    InvalidReference(String),
}

#[derive(Debug, Deserialize)]
struct RepDbRoot {
    exercises: Vec<RepDbExercise>,
}

#[derive(Debug, Deserialize)]
struct RepDbExercise {
    id: String,
    name_en: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    mechanic: String,
    #[serde(default)]
    body_part: String,
    #[serde(default)]
    equipment: Option<String>,
    #[serde(default)]
    primary_muscles: Vec<String>,
    #[serde(default)]
    secondary_muscles: Vec<String>,
    #[serde(default)]
    is_unilateral: bool,
    #[serde(default)]
    is_bodyweight: bool,
    #[serde(default)]
    instructions_en: Vec<String>,
    #[serde(default)]
    tips_en: Vec<String>,
    #[serde(default)]
    images: Option<RepDbImages>,
}

#[derive(Debug, Deserialize)]
struct RepDbImages {
    #[serde(default)]
    flat: Option<RepDbFlatImages>,
}

#[derive(Debug, Deserialize)]
struct RepDbFlatImages {
    start: Option<String>,
    peak: Option<String>,
    main: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct EnrichmentFile {
    #[serde(default)]
    exercises: HashMap<String, ExerciseOverride>,
}

#[derive(Debug, Default, Deserialize)]
struct ExerciseOverride {
    auto_pick_tier: Option<AutoPickTier>,
    extra_equipment: Option<Vec<String>>,
    cap_escalation_chain: Option<Vec<String>>,
    load_display: Option<LoadDisplayMode>,
    default_sets: Option<u8>,
    default_rep_min: Option<u16>,
    default_rep_max: Option<u16>,
    default_rest_sec: Option<u16>,
    fatigue_cost: Option<f32>,
    warmup_eligible: Option<bool>,
}

/// Canonical, queryable exercise catalog built from RepDB + curated enrichment overrides.
#[derive(Debug, Clone)]
pub struct ExerciseCatalog {
    by_id: HashMap<String, ExerciseSpec>,
    ordered_ids: Vec<String>,
    custom_ids: HashSet<String>,
}

impl ExerciseCatalog {
    pub fn from_files(repdb_json_path: &Path, enrichment_toml_path: Option<&Path>) -> Result<Self, CatalogError> {
        let raw_json = std::fs::read_to_string(repdb_json_path)?;
        let raw_toml = match enrichment_toml_path {
            Some(p) if p.exists() => Some(std::fs::read_to_string(p)?),
            _ => None,
        };
        Self::from_str(&raw_json, raw_toml.as_deref())
    }

    pub fn from_str(repdb_json: &str, enrichment_toml: Option<&str>) -> Result<Self, CatalogError> {
        let root: RepDbRoot = serde_json::from_str(repdb_json)?;
        let overrides: EnrichmentFile = match enrichment_toml {
            Some(raw) => toml::from_str(raw)?,
            None => EnrichmentFile::default(),
        };

        let mut by_id = HashMap::with_capacity(root.exercises.len());
        let mut ordered_ids = Vec::with_capacity(root.exercises.len());

        for ex in root.exercises {
            let ov = overrides.exercises.get(&ex.id);
            let spec = normalize_exercise(ex, ov);
            ordered_ids.push(spec.id.clone());
            by_id.insert(spec.id.clone(), spec);
        }

        let catalog = Self {
            by_id,
            ordered_ids,
            custom_ids: HashSet::new(),
        };
        catalog.validate()?;
        Ok(catalog)
    }

    /// Builds a catalog directly from pre-normalized [`ExerciseSpec`] values (used for
    /// embedded offline fallback catalogs and unit tests).
    pub fn from_specs(specs: Vec<ExerciseSpec>) -> Self {
        let mut by_id = HashMap::with_capacity(specs.len());
        let mut ordered_ids = Vec::with_capacity(specs.len());
        for spec in specs {
            ordered_ids.push(spec.id.clone());
            by_id.insert(spec.id.clone(), spec);
        }
        Self {
            by_id,
            ordered_ids,
            custom_ids: HashSet::new(),
        }
    }

    pub fn validate(&self) -> Result<(), CatalogError> {
        for ex in self.all() {
            if ex.muscles.is_empty() && ex.category == ExerciseCategory::Strength {
                return Err(CatalogError::InvalidReference(format!(
                    "strength exercise {} has no mapped muscles",
                    ex.id
                )));
            }
            for alt_id in &ex.cap_escalation_chain {
                if !self.by_id.contains_key(alt_id) {
                    return Err(CatalogError::InvalidReference(format!(
                        "exercise {} cap_escalation_chain references unknown slug {}",
                        ex.id, alt_id
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.ordered_ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ordered_ids.is_empty()
    }

    pub fn is_custom(&self, id: &str) -> bool {
        self.custom_ids.contains(id)
    }

    pub fn custom_count(&self) -> usize {
        self.custom_ids.len()
    }

    pub fn upsert_custom(&mut self, spec: ExerciseSpec) {
        let id = spec.id.clone();
        if !self.by_id.contains_key(&id) {
            self.ordered_ids.push(id.clone());
        }
        self.by_id.insert(id.clone(), spec);
        self.custom_ids.insert(id);
    }

    pub fn remove_custom(&mut self, id: &str) -> bool {
        if !self.custom_ids.remove(id) {
            return false;
        }
        self.by_id.remove(id);
        self.ordered_ids.retain(|existing| existing != id);
        true
    }

    pub fn merge_custom_exercises(&mut self, specs: Vec<ExerciseSpec>) {
        for spec in specs {
            self.upsert_custom(spec);
        }
    }

    pub fn get(&self, id: &str) -> Option<&ExerciseSpec> {
        self.by_id.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &ExerciseSpec> {
        self.ordered_ids.iter().filter_map(|id| self.by_id.get(id))
    }

    pub fn by_pattern(&self, pattern: MovementPattern) -> Vec<&ExerciseSpec> {
        self.all().filter(|e| e.pattern == pattern).collect()
    }

    pub fn stretches_for_muscles(&self, muscles: &[MuscleGroup]) -> Vec<&ExerciseSpec> {
        self.all()
            .filter(|e| {
                e.category == ExerciseCategory::Stretching
                    && e.muscles.iter().any(|m| muscles.contains(&m.muscle))
            })
            .collect()
    }

    /// Serializes all exercises in display order as a compact JSON array for `wasm32` builds
    /// that embed the full catalog without native SQLite.
    pub fn to_specs_json(&self) -> Result<String, CatalogError> {
        let specs: Vec<&ExerciseSpec> = self.all().collect();
        Ok(serde_json::to_string(&specs)?)
    }

    /// Deserializes a catalog produced by [`Self::to_specs_json`].
    pub fn from_specs_json(raw: &str) -> Result<Self, CatalogError> {
        let specs: Vec<ExerciseSpec> = serde_json::from_str(raw)?;
        Ok(Self::from_specs(specs))
    }

    /// Writes the compiled, validated catalog into a compact SQLite seed database
    /// for sub-20ms offline startup on Android.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write_sqlite(&self, path: &Path) -> Result<(), CatalogError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        let mut conn = rusqlite::Connection::open(path)?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = OFF;
            PRAGMA synchronous = OFF;
            CREATE TABLE catalog_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE catalog_exercises (
                sort_order INTEGER NOT NULL,
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                primary_equipment TEXT NOT NULL,
                category TEXT NOT NULL,
                spec_json TEXT NOT NULL
            );
            CREATE INDEX idx_catalog_equipment ON catalog_exercises(primary_equipment);
            "#,
        )?;

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO catalog_meta (key, value) VALUES ('attribution', 'Exercise data by RepDB (repdb.co)')",
            [],
        )?;
        tx.execute(
            "INSERT INTO catalog_meta (key, value) VALUES ('schema_version', '1')",
            [],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO catalog_exercises (sort_order, id, name, primary_equipment, category, spec_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (idx, spec) in self.all().enumerate() {
                let category = serde_json::to_value(spec.category)?
                    .as_str()
                    .unwrap_or("strength")
                    .to_string();
                let spec_json = serde_json::to_string(spec)?;
                stmt.execute(rusqlite::params![
                    idx as i64,
                    spec.id,
                    spec.name,
                    spec.primary_equipment,
                    category,
                    spec_json
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Loads a compiled catalog seed from SQLite.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_sqlite(path: &Path) -> Result<Self, CatalogError> {
        let conn = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut stmt = conn.prepare(
            "SELECT spec_json FROM catalog_exercises ORDER BY sort_order ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut by_id = HashMap::new();
        let mut ordered_ids = Vec::new();
        for r in rows {
            let raw = r?;
            let spec: ExerciseSpec = serde_json::from_str(&raw)?;
            ordered_ids.push(spec.id.clone());
            by_id.insert(spec.id.clone(), spec);
        }
        Ok(Self {
            by_id,
            ordered_ids,
            custom_ids: HashSet::new(),
        })
    }
}

pub fn map_repdb_muscle(raw: &str) -> Option<MuscleGroup> {
    match raw {
        "pectoralis_major" | "serratus_anterior" => Some(MuscleGroup::Chest),
        "rhomboids" | "infraspinatus_teres_minor" => Some(MuscleGroup::UpperBack),
        "latissimus_dorsi" => Some(MuscleGroup::Lats),
        "anterior_deltoid" => Some(MuscleGroup::FrontDelts),
        "lateral_deltoid" | "supraspinatus" => Some(MuscleGroup::SideDelts),
        "posterior_deltoid" => Some(MuscleGroup::RearDelts),
        "biceps_brachii" | "brachialis" => Some(MuscleGroup::Biceps),
        "triceps_brachii" => Some(MuscleGroup::Triceps),
        "brachioradialis" | "forearm_extensors" | "forearm_flexors" | "forearms" => {
            Some(MuscleGroup::Forearms)
        }
        "quadriceps" => Some(MuscleGroup::Quads),
        "hamstrings" => Some(MuscleGroup::Hamstrings),
        "gluteus_maximus" | "gluteus_medius" | "abductors" => Some(MuscleGroup::Glutes),
        "gastrocnemius" | "soleus" | "tibialis_anterior" => Some(MuscleGroup::Calves),
        "adductors" => Some(MuscleGroup::Adductors),
        "trapezius" => Some(MuscleGroup::Traps),
        "rectus_abdominis" | "obliques" | "transverse_abdominis" => Some(MuscleGroup::Abs),
        "erector_spinae" | "quadratus_lumborum" => Some(MuscleGroup::Erectors),
        "hip_flexors" => Some(MuscleGroup::HipFlexors),
        _ => None,
    }
}

pub fn map_repdb_equipment(raw: Option<&str>) -> (&'static str, LoadDisplayMode) {
    match raw.unwrap_or("none") {
        "dumbbell" => ("dumbbell_pair", LoadDisplayMode::PerHandPair),
        "barbell" => ("olympic_barbell", LoadDisplayMode::TotalLoad),
        "ez_bar" => ("ez_curl_bar", LoadDisplayMode::TotalLoad),
        "trap_bar" => ("trap_bar", LoadDisplayMode::TotalLoad),
        "kettlebell" => ("kettlebells", LoadDisplayMode::SingleImplement),
        "flat_bench" => ("adjustable_bench", LoadDisplayMode::BodyweightPlus),
        "smith_machine" => ("smith_machine", LoadDisplayMode::TotalLoad),
        "pull_up_bar" => ("pullup_bar", LoadDisplayMode::BodyweightPlus),
        "dip_station" => ("dip_station", LoadDisplayMode::BodyweightPlus),
        "preacher_curl_machine" => ("preacher_bench", LoadDisplayMode::StackSetting),
        "back_extension_machine" | "glute_ham_developer" => ("back_extension", LoadDisplayMode::BodyweightPlus),
        "cable" => ("cable_stack", LoadDisplayMode::StackSetting),
        "lat_pulldown_machine" => ("lat_pulldown", LoadDisplayMode::StackSetting),
        "seated_row_machine" => ("seated_cable_row", LoadDisplayMode::StackSetting),
        "leg_press" => ("leg_press", LoadDisplayMode::TotalLoad),
        "hack_squat" => ("hack_squat", LoadDisplayMode::TotalLoad),
        "leg_extension" => ("leg_extension", LoadDisplayMode::StackSetting),
        "leg_curl" => ("leg_curl", LoadDisplayMode::StackSetting),
        "chest_press_machine" => ("chest_press_machine", LoadDisplayMode::StackSetting),
        "pec_deck" | "chest_fly_machine" | "reverse_fly_machine" => ("pec_deck", LoadDisplayMode::StackSetting),
        "standing_calf_raise_machine" | "seated_calf_raise_machine" | "donkey_calf_raise_machine" => {
            ("calf_raise_machine", LoadDisplayMode::StackSetting)
        }
        "assisted_pullup_machine" | "dip_machine" | "bicep_curl_machine" | "tricep_extension_machine"
        | "shoulder_press_machine" | "ab_crunch_machine" | "hip_abduction_machine" | "hip_adduction_machine"
        | "hip_thrust_machine" | "shrug_machine" => ("selectorized_machine", LoadDisplayMode::StackSetting),
        "plate_loaded_dip_machine" | "plate_loaded_lateral_raise_machine" => {
            ("plate_loaded_machine", LoadDisplayMode::TotalLoad)
        }
        "sled" => ("sled_turf", LoadDisplayMode::TotalLoad),
        "ski_erg" => ("ski_erg", LoadDisplayMode::TotalLoad),
        "rower" => ("rower", LoadDisplayMode::TotalLoad),
        "air_bike" | "stationary_bike" | "bicycle" => ("air_bike", LoadDisplayMode::TotalLoad),
        "treadmill" | "stair_climber" | "elliptical" => ("treadmill", LoadDisplayMode::TotalLoad),
        "wall_ball" | "medicine_ball" | "slam_ball" => ("wall_ball", LoadDisplayMode::SingleImplement),
        "sandbag" => ("sandbag", LoadDisplayMode::SingleImplement),
        "plyo_box" => ("plyo_box", LoadDisplayMode::BodyweightPlus),
        "resistance_band" | "loop_band" => ("resistance_bands", LoadDisplayMode::BandResistance),
        "suspension_trainer" | "rings" => ("suspension_trainer", LoadDisplayMode::BodyweightPlus),
        "plates" => ("olympic_barbell", LoadDisplayMode::SingleImplement),
        "battle_rope" | "jump_rope" | "climbing_rope" | "ab_wheel" | "bosu_ball" | "stability_ball"
        | "wrist_roller" => ("accessories", LoadDisplayMode::BodyweightPlus),
        _ => ("none", LoadDisplayMode::BodyweightPlus),
    }
}

fn infer_pattern(ex: &RepDbExercise, muscles: &[MuscleContribution], category: ExerciseCategory) -> MovementPattern {
    if category == ExerciseCategory::Stretching {
        return MovementPattern::Mobility;
    }
    if category == ExerciseCategory::Cardio {
        return MovementPattern::Conditioning;
    }
    if category == ExerciseCategory::Plyometrics {
        return MovementPattern::Plyometric;
    }

    let id = ex.id.as_str();
    if id.contains("carry") || id.contains("farmer") {
        return MovementPattern::Carry;
    }
    if id.contains("sled") || id.contains("ski-erg") || id.contains("row-erg") {
        return MovementPattern::Conditioning;
    }
    if id.contains("lateral-raise") {
        return MovementPattern::LateralRaise;
    }
    if id.contains("face-pull") || id.contains("reverse-fly") || id.contains("rear-delt") {
        return MovementPattern::RearDelt;
    }
    if id.contains("hip-thrust") || id.contains("glute-bridge") {
        return MovementPattern::HipThrust;
    }
    if id.contains("calf") {
        return MovementPattern::CalfRaise;
    }

    let primary = muscles.first().map(|m| m.muscle);
    match primary {
        Some(MuscleGroup::Chest) => MovementPattern::HorizontalPush,
        Some(MuscleGroup::FrontDelts) => MovementPattern::VerticalPush,
        Some(MuscleGroup::SideDelts) => MovementPattern::LateralRaise,
        Some(MuscleGroup::RearDelts) => MovementPattern::RearDelt,
        Some(MuscleGroup::Lats) => {
            if id.contains("row") {
                MovementPattern::HorizontalPull
            } else {
                MovementPattern::VerticalPull
            }
        }
        Some(MuscleGroup::UpperBack | MuscleGroup::Traps) => MovementPattern::HorizontalPull,
        Some(MuscleGroup::Biceps | MuscleGroup::Forearms) => MovementPattern::ElbowFlexion,
        Some(MuscleGroup::Triceps) => MovementPattern::ElbowExtension,
        Some(MuscleGroup::Quads) => MovementPattern::Squat,
        Some(MuscleGroup::Hamstrings | MuscleGroup::Erectors) => MovementPattern::Hinge,
        Some(MuscleGroup::Glutes) => {
            if id.contains("squat") || id.contains("lunge") || id.contains("step") {
                MovementPattern::Squat
            } else if id.contains("thrust") || id.contains("bridge") {
                MovementPattern::HipThrust
            } else {
                MovementPattern::Hinge
            }
        }
        Some(MuscleGroup::Calves) => MovementPattern::CalfRaise,
        Some(MuscleGroup::Abs | MuscleGroup::HipFlexors) => MovementPattern::Core,
        Some(MuscleGroup::Adductors) => MovementPattern::Squat,
        None => match ex.body_part.as_str() {
            "chest" => MovementPattern::HorizontalPush,
            "back" => MovementPattern::HorizontalPull,
            "shoulders" => MovementPattern::VerticalPush,
            _ => MovementPattern::Core,
        },
    }
}

/// Hard exclusion guard for static holds, balance drills, and rehab/micro-isolation moves.
/// Exercises matching this predicate must never be assigned `AutoPickTier::Mainstream`.
pub fn is_excluded_auto_pick_slug_or_name(id: &str, name: &str) -> bool {
    let id_l = id.to_ascii_lowercase();
    let name_l = name.to_ascii_lowercase();
    let tokens = [
        "-hold",
        "isometric",
        "plank",
        "crow-pose",
        "wall-sit",
        "balance-dome",
        "bosu",
        "stability-ball",
        "-to-balance",
        "chin-tuck",
        "clamshell",
        "bird-dog",
        "dead-bug",
        "wrist-curl",
        "shoulderstand",
    ];
    if tokens.iter().any(|t| id_l.contains(t)) {
        return true;
    }
    if id_l.ends_with("-stand") || id_l.starts_with("neck-") {
        return true;
    }
    let name_tokens = [
        "isometric",
        "plank",
        "crow pose",
        "wall sit",
        "balance dome",
        "bosu",
        "stability ball",
        "chin tuck",
        "clamshell",
        "bird dog",
        "dead bug",
        "wrist curl",
    ];
    name_tokens.iter().any(|t| name_l.contains(t))
}

fn is_advanced_lift(id: &str, category: ExerciseCategory) -> bool {
    if category == ExerciseCategory::Olympic {
        return true;
    }
    matches!(
        id,
        "pistol-squat"
            | "dumbbell-pistol-squat"
            | "kettlebell-pistol-squat"
            | "trx-pistol-squat"
            | "muscle-up"
            | "muscle-ups"
            | "ring-muscle-up"
            | "archer-pull-ups"
            | "archer-push-ups"
            | "behind-the-neck-press"
            | "behind-the-neck-pull-ups"
            | "behind-the-neck-lat-pulldown"
            | "somersault-squat"
            | "db-somersault-squat"
            | "dragon-flag"
            | "cossack-squat"
    ) || id.starts_with("handstand-")
}

fn normalize_exercise(ex: RepDbExercise, ov: Option<&ExerciseOverride>) -> ExerciseSpec {
    let category = match ex.category.as_str() {
        "stretching" => ExerciseCategory::Stretching,
        "cardio" => ExerciseCategory::Cardio,
        "plyometrics" => ExerciseCategory::Plyometrics,
        "olympic" => ExerciseCategory::Olympic,
        _ => ExerciseCategory::Strength,
    };

    let mut seen: HashMap<MuscleGroup, f32> = HashMap::new();
    for m in &ex.primary_muscles {
        if let Some(mg) = map_repdb_muscle(m) {
            seen.insert(mg, 1.0);
        }
    }
    for m in &ex.secondary_muscles {
        if let Some(mg) = map_repdb_muscle(m) {
            seen.entry(mg).or_insert(0.5);
        }
    }
    let mut muscles: Vec<MuscleContribution> = seen
        .into_iter()
        .map(|(muscle, weight)| MuscleContribution { muscle, weight })
        .collect();
    muscles.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.muscle.cmp(&b.muscle))
    });

    let (primary_eq, default_load_display) = map_repdb_equipment(ex.equipment.as_deref());
    let is_compound = ex.mechanic == "compound";
    let pattern = infer_pattern(&ex, &muscles, category);

    let default_load_display = if ex.is_bodyweight && primary_eq == "none" {
        LoadDisplayMode::BodyweightPlus
    } else if ex.is_unilateral && default_load_display == LoadDisplayMode::PerHandPair {
        LoadDisplayMode::SingleImplement
    } else {
        default_load_display
    };

    let load_display = ov.and_then(|o| o.load_display).unwrap_or(default_load_display);
    let default_sets = ov
        .and_then(|o| o.default_sets)
        .unwrap_or(if is_compound { 3 } else { 3 });
    let (default_rep_min, default_rep_max) = (
        ov.and_then(|o| o.default_rep_min)
            .unwrap_or(if is_compound { 8 } else { 12 }),
        ov.and_then(|o| o.default_rep_max)
            .unwrap_or(if is_compound { 12 } else { 15 }),
    );
    let default_rest_sec = ov
        .and_then(|o| o.default_rest_sec)
        .unwrap_or(if is_compound { 90 } else { 60 });
    let fatigue_cost = ov.and_then(|o| o.fatigue_cost).unwrap_or(if is_compound {
        1.1
    } else {
        0.65
    });
    let warmup_eligible = ov
        .and_then(|o| o.warmup_eligible)
        .unwrap_or(is_compound && category == ExerciseCategory::Strength);

    let flat = ex.images.and_then(|i| i.flat);
    let image_start = flat.as_ref().and_then(|f| f.start.clone().or_else(|| f.main.clone()));
    let image_peak = flat.and_then(|f| f.peak);

    let auto_pick_tier = if is_excluded_auto_pick_slug_or_name(&ex.id, &ex.name_en) {
        AutoPickTier::ManualOnly
    } else if let Some(tier) = ov.and_then(|o| o.auto_pick_tier) {
        tier
    } else if is_advanced_lift(&ex.id, category) {
        AutoPickTier::Advanced
    } else {
        AutoPickTier::ManualOnly
    };

    ExerciseSpec {
        id: ex.id,
        name: ex.name_en,
        category,
        pattern,
        auto_pick_tier,
        is_compound,
        is_unilateral: ex.is_unilateral,
        is_bodyweight: ex.is_bodyweight,
        load_display,
        primary_equipment: primary_eq.to_string(),
        extra_equipment: ov.and_then(|o| o.extra_equipment.clone()).unwrap_or_default(),
        muscles,
        cap_escalation_chain: ov
            .and_then(|o| o.cap_escalation_chain.clone())
            .unwrap_or_default(),
        default_sets,
        default_rep_min,
        default_rep_max,
        default_rest_sec,
        fatigue_cost,
        warmup_eligible,
        instructions: ex.instructions_en,
        tips: ex.tips_en,
        image_start,
        image_peak,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[test]
    fn loads_and_validates_all_708_repdb_exercises() {
        let root = repo_root();
        let repdb = root.join("data/sources/repdb/exercises.json");
        let enrich = root.join("data/overrides/enrichment.toml");
        if !repdb.exists() {
            return;
        }
        let cat = ExerciseCatalog::from_files(&repdb, Some(&enrich))
            .expect("RepDB catalog + enrichment must validate cleanly");
        assert_eq!(cat.len(), 708);

        let press = cat.get("db-bench-press").expect("db-bench-press present");
        assert_eq!(press.primary_equipment, "dumbbell_pair");
        assert_eq!(press.extra_equipment, vec!["adjustable_bench"]);
        assert_eq!(press.load_display, LoadDisplayMode::PerHandPair);
        assert!(press.cap_escalation_chain.contains(&"single-arm-dumbbell-bench-press".to_string()));
        assert!(press.image_start.is_some() && press.image_peak.is_some());

        // Verify cardio / conditioning & stretching coverage
        assert!(cat.all().any(|e| e.primary_equipment == "sled_turf"));
        assert!(cat.all().any(|e| e.primary_equipment == "ski_erg"));
        assert!(cat.all().any(|e| e.primary_equipment == "rower"));
        assert!(cat.stretches_for_muscles(&[MuscleGroup::Chest]).len() >= 2);

        // Verify SQLite seed export + reload round-trip
        let tmp = std::env::temp_dir().join("anyset_catalog_test.sqlite");
        cat.write_sqlite(&tmp).expect("write sqlite seed");
        let reloaded = ExerciseCatalog::from_sqlite(&tmp).expect("reload sqlite seed");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(reloaded.len(), cat.len());
        assert_eq!(reloaded.get("db-bench-press"), cat.get("db-bench-press"));
    }

    #[test]
    fn custom_exercises_upsert_merge_and_protect_builtin_entries() {
        let mut cat = ExerciseCatalog::from_specs(vec![ExerciseSpec {
            id: "builtin-squat".into(),
            name: "Builtin Squat".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::Squat,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "olympic_barbell".into(),
            extra_equipment: vec![],
            muscles: vec![MuscleContribution {
                muscle: MuscleGroup::Quads,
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
        }]);
        assert_eq!(cat.custom_count(), 0);
        assert!(!cat.remove_custom("builtin-squat"));
        assert!(cat.get("builtin-squat").is_some());

        let mut custom = ExerciseSpec {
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
            instructions: vec!["Control the eccentric.".into()],
            tips: vec![],
            image_start: None,
            image_peak: None,
        };
        cat.upsert_custom(custom.clone());
        assert_eq!(cat.len(), 2);
        assert_eq!(cat.custom_count(), 1);
        assert!(cat.is_custom("custom-pendulum-squat"));

        custom.name = "Pendulum Squat (Slow)".into();
        cat.upsert_custom(custom);
        assert_eq!(cat.len(), 2);
        assert_eq!(
            cat.get("custom-pendulum-squat").unwrap().name,
            "Pendulum Squat (Slow)"
        );

        assert!(cat.remove_custom("custom-pendulum-squat"));
        assert_eq!(cat.len(), 1);
        assert_eq!(cat.custom_count(), 0);
        assert!(cat.get("custom-pendulum-squat").is_none());
    }

    #[test]
    fn curated_mainstream_allowlist_has_60_to_100_valid_lifts_and_excludes_holds_balance_rehab() {
        let root = repo_root();
        let repdb = root.join("data/sources/repdb/exercises.json");
        let enrich = root.join("data/overrides/enrichment.toml");
        if !repdb.exists() {
            return;
        }
        // Also ensure every enrichment.toml key corresponds to a real RepDB slug
        let raw_toml = std::fs::read_to_string(&enrich).expect("read enrichment.toml");
        let parsed_toml: EnrichmentFile = toml::from_str(&raw_toml).expect("parse enrichment.toml");

        let cat = ExerciseCatalog::from_files(&repdb, Some(&enrich))
            .expect("RepDB catalog + enrichment must validate cleanly");

        let mut missing_keys = Vec::new();
        for key in parsed_toml.exercises.keys() {
            if cat.get(key).is_none() {
                missing_keys.push(key.clone());
            }
        }
        assert!(
            missing_keys.is_empty(),
            "enrichment.toml references unknown RepDB slugs: {missing_keys:?}"
        );

        let mainstream: Vec<&ExerciseSpec> = cat
            .all()
            .filter(|e| e.auto_pick_tier == AutoPickTier::Mainstream)
            .collect();
        assert!(
            (60..=100).contains(&mainstream.len()),
            "expected 60..=100 mainstream lifts, got {}",
            mainstream.len()
        );

        let required_patterns = [
            MovementPattern::HorizontalPush,
            MovementPattern::VerticalPush,
            MovementPattern::HorizontalPull,
            MovementPattern::VerticalPull,
            MovementPattern::Squat,
            MovementPattern::Hinge,
            MovementPattern::ElbowFlexion,
            MovementPattern::ElbowExtension,
            MovementPattern::LateralRaise,
            MovementPattern::CalfRaise,
            MovementPattern::Core,
        ];
        for pat in required_patterns {
            assert!(
                mainstream.iter().any(|e| e.pattern == pat),
                "missing mainstream coverage for pattern {pat:?}"
            );
        }

        let forbidden = [
            "-hold",
            "balance-dome",
            "bosu",
            "clamshell",
            "chin-tuck",
            "crow-pose",
            "pistol-squat",
            "isometric",
            "plank",
            "wall-sit",
            "bird-dog",
            "dead-bug",
            "wrist-curl",
            "neck-",
        ];
        for ex in &mainstream {
            for bad in forbidden {
                assert!(
                    !ex.id.contains(bad),
                    "mainstream exercise {} contains forbidden token {bad}",
                    ex.id
                );
            }
            assert!(
                !is_excluded_auto_pick_slug_or_name(&ex.id, &ex.name),
                "mainstream exercise {} triggered exclusion guard",
                ex.id
            );
        }

        // Verify advanced lifts are tagged Advanced (opt-in) rather than Mainstream
        assert_eq!(cat.get("pistol-squat").unwrap().auto_pick_tier, AutoPickTier::Advanced);
        assert_eq!(cat.get("clean").unwrap().auto_pick_tier, AutoPickTier::Advanced);
        assert_eq!(cat.get("muscle-ups").unwrap().auto_pick_tier, AutoPickTier::Advanced);
        assert_eq!(cat.get("behind-the-neck-press").unwrap().auto_pick_tier, AutoPickTier::Advanced);
        // Static holds are strictly ManualOnly
        if let Some(hold) = cat.get("handstand-hold") {
            assert_eq!(hold.auto_pick_tier, AutoPickTier::ManualOnly);
        }
    }
}
