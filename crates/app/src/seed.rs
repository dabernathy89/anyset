//! Offline catalog loading (708-exercise RepDB SQLite seed with built-in fallback)
//! and first-run location/equipment/history bootstrapping in `LocalStore`.

use std::collections::HashSet;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use anyset_catalog::ExerciseCatalog;
use anyset_domain::{
    AutoPickTier, BandSpec, BandUses, EquipmentConstraint, ExerciseCategory, ExerciseSpec, LoadDisplayMode,
    Location, LocationEquipment, MovementPattern, MuscleContribution, MuscleGroup, MuscleTarget,
    PulleyRatio, SetKind, WorkoutSet,
};
use anyset_storage::LocalStore;

pub const HOME_LOC_ID: &str = "loc-home";
pub const GYM_LOC_ID: &str = "loc-gym";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationPreset {
    Empty,
    HomeBasics,
    HotelTravel,
    Commercial,
    FunctionalGym,
}

impl LocationPreset {
    pub const ALL: [Self; 5] = [
        Self::Empty,
        Self::HomeBasics,
        Self::HotelTravel,
        Self::Commercial,
        Self::FunctionalGym,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::HomeBasics => "Home Basics",
            Self::HotelTravel => "Hotel / Travel",
            Self::Commercial => "Commercial",
            Self::FunctionalGym => "Functional Gym",
        }
    }

    pub fn kind_tag(self) -> &'static str {
        match self {
            Self::Empty => "custom",
            Self::HomeBasics => "home",
            Self::HotelTravel => "travel",
            Self::Commercial => "commercial",
            Self::FunctionalGym => "functional",
        }
    }

    pub fn default_equipment_ids(self) -> &'static [&'static str] {
        match self {
            Self::Empty => &[],
            Self::HomeBasics => &["dumbbell_pair", "adjustable_bench", "pullup_bar", "resistance_bands"],
            Self::HotelTravel => &["dumbbell_pair", "adjustable_bench", "cable_stack", "treadmill"],
            Self::Commercial => &[
                "dumbbell_pair",
                "olympic_barbell",
                "adjustable_bench",
                "power_rack",
                "cable_stack",
                "lat_pulldown",
                "leg_press",
                "pullup_bar",
            ],
            Self::FunctionalGym => &[
                "dumbbell_pair",
                "kettlebells",
                "sled_turf",
                "ski_erg",
                "rower",
                "wall_ball",
                "sandbag",
                "plyo_box",
            ],
        }
    }
}

pub struct EquipmentTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
}

pub const EQUIPMENT_CATALOG: &[EquipmentTemplate] = &[
    EquipmentTemplate { id: "dumbbell_pair", name: "Dumbbells", category: "Free Weights", summary: "Paired dumbbells (per-hand cap)" },
    EquipmentTemplate { id: "olympic_barbell", name: "Barbell & Plates", category: "Free Weights", summary: "45 lb bar + plate pairs" },
    EquipmentTemplate { id: "ez_curl_bar", name: "EZ Curl Bar", category: "Free Weights", summary: "25 lb curl bar + plates" },
    EquipmentTemplate { id: "kettlebells", name: "Kettlebells", category: "Free Weights", summary: "Single/pair kettlebells" },
    EquipmentTemplate { id: "trap_bar", name: "Trap / Hex Bar", category: "Free Weights", summary: "45 lb hex bar + plates" },
    EquipmentTemplate { id: "adjustable_bench", name: "Adjustable Bench", category: "Benches & Racks", summary: "Flat / incline / upright" },
    EquipmentTemplate { id: "power_rack", name: "Power Rack", category: "Benches & Racks", summary: "Squat rack / safeties" },
    EquipmentTemplate { id: "pullup_bar", name: "Pull-Up Bar", category: "Benches & Racks", summary: "Bodyweight or weighted" },
    EquipmentTemplate { id: "dip_station", name: "Dip Station", category: "Benches & Racks", summary: "Parallel bars" },
    EquipmentTemplate { id: "cable_stack", name: "Cable Stack", category: "Cables & Machines", summary: "1:1 or 2:1 pulley stack" },
    EquipmentTemplate { id: "lat_pulldown", name: "Lat Pulldown", category: "Cables & Machines", summary: "Overhead cable stack" },
    EquipmentTemplate { id: "seated_cable_row", name: "Seated Cable Row", category: "Cables & Machines", summary: "Low-row cable stack" },
    EquipmentTemplate { id: "leg_press", name: "Leg Press", category: "Cables & Machines", summary: "Plate-loaded sled" },
    EquipmentTemplate { id: "leg_extension", name: "Leg Extension", category: "Cables & Machines", summary: "Selectorized quad machine" },
    EquipmentTemplate { id: "leg_curl", name: "Leg Curl", category: "Cables & Machines", summary: "Selectorized hamstring machine" },
    EquipmentTemplate { id: "resistance_bands", name: "Weighted Bands", category: "Bands", summary: "Stackable lb-rated bands" },
    EquipmentTemplate { id: "sled_turf", name: "Sled & Turf", category: "Cardio & Conditioning", summary: "Push / pull sled lane" },
    EquipmentTemplate { id: "ski_erg", name: "SkiErg", category: "Cardio & Conditioning", summary: "Concept2 SkiErg" },
    EquipmentTemplate { id: "rower", name: "RowErg", category: "Cardio & Conditioning", summary: "Concept2 Rower" },
    EquipmentTemplate { id: "wall_ball", name: "Wall Balls", category: "Cardio & Conditioning", summary: "10 / 14 / 20 lb balls" },
    EquipmentTemplate { id: "sandbag", name: "Sandbag", category: "Cardio & Conditioning", summary: "Lunge & carry sandbag" },
    EquipmentTemplate { id: "plyo_box", name: "Plyo Box", category: "Cardio & Conditioning", summary: "20 / 24 / 30 in box" },
    EquipmentTemplate { id: "air_bike", name: "Air Bike", category: "Cardio & Conditioning", summary: "Assault / Echo bike" },
    EquipmentTemplate { id: "treadmill", name: "Treadmill", category: "Cardio & Conditioning", summary: "Intervals & incline runs" },
];

pub fn default_equipment_item(
    location_id: &str,
    equipment_id: &str,
    now_sec: i64,
) -> LocationEquipment {
    let (constraint, notes) = match equipment_id {
        "dumbbell_pair" => (
            EquipmentConstraint::FreeWeight {
                per_hand: true,
                min_lb: 5.0,
                max_lb: 55.0,
                increment_lb: 5.0,
                discrete_lb: None,
            },
            Some("Per-hand weight cap".into()),
        ),
        "kettlebells" => (
            EquipmentConstraint::FreeWeight {
                per_hand: false,
                min_lb: 15.0,
                max_lb: 70.0,
                increment_lb: 5.0,
                discrete_lb: None,
            },
            Some("Single kettlebell cap".into()),
        ),
        "wall_ball" => (
            EquipmentConstraint::FreeWeight {
                per_hand: false,
                min_lb: 10.0,
                max_lb: 20.0,
                increment_lb: 2.0,
                discrete_lb: Some(vec![10.0, 14.0, 20.0]),
            },
            Some("10 / 14 / 20 lb".into()),
        ),
        "sandbag" => (
            EquipmentConstraint::FreeWeight {
                per_hand: false,
                min_lb: 22.0,
                max_lb: 66.0,
                increment_lb: 11.0,
                discrete_lb: None,
            },
            Some("Training sandbag".into()),
        ),
        "olympic_barbell" | "trap_bar" => (
            EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 45.0,
                max_total_lb: Some(405.0),
                smallest_plate_pair_lb: 5.0,
                plate_pairs: Some(vec![(45.0, 4), (25.0, 2), (10.0, 2), (5.0, 2), (2.5, 2)]),
            },
            Some("45 lb bar + plates".into()),
        ),
        "ez_curl_bar" => (
            EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 25.0,
                max_total_lb: Some(185.0),
                smallest_plate_pair_lb: 5.0,
                plate_pairs: Some(vec![(25.0, 2), (10.0, 2), (5.0, 2), (2.5, 2)]),
            },
            Some("25 lb bar + plates".into()),
        ),
        "leg_press" => (
            EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 90.0,
                max_total_lb: Some(720.0),
                smallest_plate_pair_lb: 10.0,
                plate_pairs: Some(vec![(45.0, 6), (25.0, 2), (10.0, 2)]),
            },
            Some("Plate-loaded sled".into()),
        ),
        "sled_turf" => (
            EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 90.0,
                max_total_lb: Some(500.0),
                smallest_plate_pair_lb: 10.0,
                plate_pairs: Some(vec![(45.0, 4), (25.0, 2), (10.0, 2)]),
            },
            Some("Turf push/pull lane".into()),
        ),
        "cable_stack" => (
            EquipmentConstraint::SelectorizedStack {
                min_lb: 10.0,
                max_lb: 200.0,
                increment_lb: 10.0,
                add_on_pin_lb: Some(5.0),
                pulley_ratio: PulleyRatio::TwoToOne,
            },
            Some("Functional trainer".into()),
        ),
        "lat_pulldown" | "seated_cable_row" | "leg_extension" | "leg_curl" => (
            EquipmentConstraint::SelectorizedStack {
                min_lb: 20.0,
                max_lb: 220.0,
                increment_lb: 10.0,
                add_on_pin_lb: Some(5.0),
                pulley_ratio: PulleyRatio::OneToOne,
            },
            Some("Selectorized stack".into()),
        ),
        "resistance_bands" => (
            EquipmentConstraint::ResistanceBands {
                bands: vec![
                    BandSpec {
                        id: format!("band-{}", uuid::Uuid::now_v7()),
                        effective_lb: 15.0,
                        min_lb: Some(10.0),
                        max_lb: Some(25.0),
                        color_tag: None,
                    },
                    BandSpec {
                        id: format!("band-{}", uuid::Uuid::now_v7()),
                        effective_lb: 35.0,
                        min_lb: Some(25.0),
                        max_lb: Some(50.0),
                        color_tag: None,
                    },
                ],
                allow_stacking: true,
                uses: BandUses {
                    standalone: true,
                    assistance: true,
                    cap_boost: true,
                },
            },
            Some("Lb-rated bands".into()),
        ),
        "pullup_bar" | "dip_station" => (
            EquipmentConstraint::Station {
                supports_added_weight: true,
                max_added_weight_lb: Some(90.0),
                added_weight_increment_lb: Some(5.0),
            },
            Some("Bodyweight / weighted".into()),
        ),
        _ => (
            EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            None,
        ),
    };

    LocationEquipment {
        location_id: location_id.to_string(),
        equipment_id: equipment_id.to_string(),
        available: true,
        constraint,
        custom_photo_uri: None,
        notes,
        updated_at: now_sec,
    }
}

#[cfg(all(has_bundled_catalog, not(target_arch = "wasm32")))]
const BUNDLED_CATALOG_SQLITE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/catalog.sqlite"));

#[cfg(has_bundled_catalog_json)]
const BUNDLED_CATALOG_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/catalog.json"));

/// Loads the full 708-exercise RepDB seed (SQLite on native/mobile or bundled JSON on
/// `wasm32` PWA builds), falling back to a curated subset only on unseeded builds.
pub fn load_catalog() -> ExerciseCatalog {
    #[cfg(has_bundled_catalog_json)]
    {
        if let Ok(cat) = ExerciseCatalog::from_specs_json(BUNDLED_CATALOG_JSON) {
            if !cat.is_empty() {
                return cat;
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let candidates = [
            PathBuf::from("data/generated/catalog.sqlite"),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/generated/catalog.sqlite"),
        ];
        for p in &candidates {
            if p.exists() {
                if let Ok(cat) = ExerciseCatalog::from_sqlite(p) {
                    if !cat.is_empty() {
                        return cat;
                    }
                }
            }
        }

        #[cfg(has_bundled_catalog)]
        {
            if let Some(target_path) = writable_catalog_path() {
                let needs_write = std::fs::metadata(&target_path)
                    .map(|m| m.len() as usize != BUNDLED_CATALOG_SQLITE.len())
                    .unwrap_or(true);
                if needs_write {
                    if let Some(parent) = target_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(&target_path, BUNDLED_CATALOG_SQLITE);
                }
                if let Ok(cat) = ExerciseCatalog::from_sqlite(&target_path) {
                    if !cat.is_empty() {
                        return cat;
                    }
                }
            }
        }
    }

    ExerciseCatalog::from_specs(builtin_repdb_specs())
}

#[cfg(all(has_bundled_catalog, not(target_arch = "wasm32")))]
fn writable_catalog_path() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        for dir in [
            "/data/user/0/app.anyset.android/files",
            "/data/data/app.anyset.android/files",
        ] {
            let p = PathBuf::from(dir);
            if p.exists() || std::fs::create_dir_all(&p).is_ok() {
                return Some(p.join("catalog.sqlite"));
            }
        }
    }
    Some(std::env::temp_dir().join("anyset_bundled_catalog.sqlite"))
}

/// Ensures first-run Home Gym, Commercial Gym, standard muscle targets, and sample
/// prior-week sets exist so recovery gauges and 55 lb Home Gym cap adaptation work immediately.
///
/// Sample data is not queued for sync, because it would overwrite the real data of the user's other
/// devices. The first sync uploads whatever part of it the server doesn't have.
pub fn ensure_seeded(store: &mut LocalStore, now_sec: i64) {
    if let Ok(locs) = store.list_locations() {
        if !locs.is_empty() {
            unqueue_sample_data(store);
            return;
        }
    }
    let queued_before: HashSet<String> = store
        .pending_outbox(i64::MAX as usize)
        .unwrap_or_default()
        .into_iter()
        .map(|op| op.op_id)
        .collect();
    write_sample_data(store, now_sec);
    let _ = store.discard_unsent_ops(|op| !queued_before.contains(&op.op_id));
    let _ = store.set_setting(SAMPLE_DATA_UNQUEUED_KEY, "1");
}

const SAMPLE_DATA_UNQUEUED_KEY: &str = "sample_data_unqueued";

/// Older versions queued the sample data. Takes it back out of the outbox of a device that has never
/// synced, and leaves anything the user changed since.
fn unqueue_sample_data(store: &mut LocalStore) {
    if !matches!(store.get_setting(SAMPLE_DATA_UNQUEUED_KEY), Ok(None)) {
        return;
    }
    if !matches!(store.last_synced_seq(), Ok(0)) {
        // Switching servers resets the position to 0, so remember that this device has synced.
        let _ = store.set_setting(SAMPLE_DATA_UNQUEUED_KEY, "1");
        return;
    }
    // The Home Gym was the first thing written, and the rest of the sample data has the same
    // timestamp, except for the sample sets.
    let first = store.pending_outbox(1).unwrap_or_default();
    let seeded_at = first
        .first()
        .filter(|op| op.entity_type == "location" && op.payload_json.contains(HOME_LOC_ID))
        .map(|op| op.created_at);
    if let Some(seeded_at) = seeded_at {
        let _ = store.discard_unsent_ops(|op| {
            op.created_at == seeded_at || op.payload_json.contains("\"id\":\"seed-")
        });
    }
    let _ = store.set_setting(SAMPLE_DATA_UNQUEUED_KEY, "1");
}

fn write_sample_data(store: &mut LocalStore, now_sec: i64) {

    let _ = store.upsert_location(&Location {
        id: HOME_LOC_ID.into(),
        name: "Home Gym".into(),
        kind: "home".into(),
        is_default: true,
        updated_at: now_sec,
    });
    let _ = store.upsert_location(&Location {
        id: GYM_LOC_ID.into(),
        name: "Commercial Gym".into(),
        kind: "commercial".into(),
        is_default: false,
        updated_at: now_sec,
    });

    // Home Gym equipment: Dumbbells capped at 55 lb each, Adjustable Bench, Pull-up Bar,
    // and weighted stackable resistance bands (weights explicit, color optional).
    let home_eq = [
        LocationEquipment {
            location_id: HOME_LOC_ID.into(),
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
            notes: Some("Adjustable dumbbells capped at 55 lb each (110 lb total)".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: HOME_LOC_ID.into(),
            equipment_id: "adjustable_bench".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            custom_photo_uri: None,
            notes: Some("Flat / 30° / 45° / Upright".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: HOME_LOC_ID.into(),
            equipment_id: "pullup_bar".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: true,
                max_added_weight_lb: Some(45.0),
                added_weight_increment_lb: Some(5.0),
            },
            custom_photo_uri: None,
            notes: Some("Doorway bar".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: HOME_LOC_ID.into(),
            equipment_id: "resistance_bands".into(),
            available: true,
            constraint: EquipmentConstraint::ResistanceBands {
                bands: vec![
                    BandSpec {
                        id: "band-15".into(),
                        effective_lb: 15.0,
                        min_lb: Some(10.0),
                        max_lb: Some(25.0),
                        color_tag: Some("Red".into()),
                    },
                    BandSpec {
                        id: "band-35".into(),
                        effective_lb: 35.0,
                        min_lb: Some(25.0),
                        max_lb: Some(50.0),
                        color_tag: None,
                    },
                    BandSpec {
                        id: "band-55".into(),
                        effective_lb: 55.0,
                        min_lb: Some(40.0),
                        max_lb: Some(75.0),
                        color_tag: None,
                    },
                ],
                allow_stacking: true,
                uses: BandUses {
                    standalone: true,
                    assistance: true,
                    cap_boost: true,
                },
            },
            custom_photo_uri: None,
            notes: Some("Weighted bands — stackable for cap boost".into()),
            updated_at: now_sec,
        },
    ];
    for eq in &home_eq {
        let _ = store.upsert_location_equipment(eq);
    }

    // Commercial Gym: Heavy dumbbells, barbell + rack, 2:1 cable stack, machines, conditioning stations
    let gym_eq = [
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "dumbbell_pair".into(),
            available: true,
            constraint: EquipmentConstraint::FreeWeight {
                per_hand: true,
                min_lb: 5.0,
                max_lb: 120.0,
                increment_lb: 5.0,
                discrete_lb: None,
            },
            custom_photo_uri: None,
            notes: Some("Full rack 5–120 lb each".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "olympic_barbell".into(),
            available: true,
            constraint: EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 45.0,
                max_total_lb: Some(495.0),
                smallest_plate_pair_lb: 5.0,
                plate_pairs: Some(vec![(45.0, 4), (25.0, 2), (10.0, 2), (5.0, 2), (2.5, 2)]),
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "adjustable_bench".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "power_rack".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "cable_stack".into(),
            available: true,
            constraint: EquipmentConstraint::SelectorizedStack {
                min_lb: 10.0,
                max_lb: 200.0,
                increment_lb: 10.0,
                add_on_pin_lb: Some(5.0),
                pulley_ratio: PulleyRatio::TwoToOne,
            },
            custom_photo_uri: None,
            notes: Some("Dual functional trainer (2:1 ratio)".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "lat_pulldown".into(),
            available: true,
            constraint: EquipmentConstraint::SelectorizedStack {
                min_lb: 20.0,
                max_lb: 250.0,
                increment_lb: 10.0,
                add_on_pin_lb: Some(5.0),
                pulley_ratio: PulleyRatio::OneToOne,
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "pullup_bar".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: true,
                max_added_weight_lb: Some(90.0),
                added_weight_increment_lb: Some(5.0),
            },
            custom_photo_uri: None,
            notes: None,
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "sled_turf".into(),
            available: true,
            constraint: EquipmentConstraint::PlateLoaded {
                bar_weight_lb: 90.0,
                max_total_lb: Some(500.0),
                smallest_plate_pair_lb: 10.0,
                plate_pairs: Some(vec![(45.0, 4), (25.0, 2), (10.0, 2)]),
            },
            custom_photo_uri: None,
            notes: Some("25m turf lane".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "ski_erg".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            custom_photo_uri: None,
            notes: Some("Concept2 SkiErg".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "rower".into(),
            available: true,
            constraint: EquipmentConstraint::Station {
                supports_added_weight: false,
                max_added_weight_lb: None,
                added_weight_increment_lb: None,
            },
            custom_photo_uri: None,
            notes: Some("Concept2 RowErg".into()),
            updated_at: now_sec,
        },
        LocationEquipment {
            location_id: GYM_LOC_ID.into(),
            equipment_id: "wall_ball".into(),
            available: true,
            constraint: EquipmentConstraint::FreeWeight {
                per_hand: false,
                min_lb: 10.0,
                max_lb: 20.0,
                increment_lb: 2.0,
                discrete_lb: Some(vec![10.0, 14.0, 20.0]),
            },
            custom_photo_uri: None,
            notes: Some("10 / 14 / 20 lb wall balls".into()),
            updated_at: now_sec,
        },
    ];
    for eq in &gym_eq {
        let _ = store.upsert_location_equipment(eq);
    }

    for m in MuscleGroup::ALL {
        let _ = store.upsert_muscle_target(&MuscleTarget::standard(m, now_sec));
    }

    // Seed realistic prior strength history:
    // - Chest press at Commercial Gym 4 days ago (65 lb each = 130 lb total x 10 @ 2 RIR -> e1RM ~182 lb,
    //   which hits the 55 lb Home Gym cap and cleanly adapts to 15–17 reps!)
    // - Upper/Back 3 days ago, leaving Lower Body fresh and recommended (while Upper is 1-tap overrideable).
    let four_days_ago = now_sec - 4 * 86_400;
    let two_days_ago = now_sec - 2 * 86_400;
    let seed_sets = [
        ("seed-chest-1", "db-bench-press", 130.0, 10, 2.0, four_days_ago),
        ("seed-chest-2", "db-bench-press", 130.0, 10, 2.0, four_days_ago + 150),
        ("seed-chest-3", "db-bench-press", 130.0, 9, 2.0, four_days_ago + 300),
        ("seed-row-1", "one-arm-dumbbell-row", 55.0, 10, 2.0, two_days_ago),
        ("seed-row-2", "one-arm-dumbbell-row", 55.0, 10, 2.0, two_days_ago + 120),
        ("seed-ohp-1", "seated-dumbbell-shoulder-press", 80.0, 10, 2.0, two_days_ago + 300),
        ("seed-curl-1", "dumbbell-bicep-curl", 60.0, 12, 2.0, two_days_ago + 450),
    ];

    for (i, (id, ex, w, reps, rir, ts)) in seed_sets.iter().enumerate() {
        let _ = store.upsert_workout_set(
            &WorkoutSet {
                id: (*id).into(),
                block_id: "seed-block".into(),
                exercise_id: (*ex).into(),
                set_index: i as u16,
                set_kind: SetKind::Working,
                target_weight_lb: Some(*w),
                target_reps_min: Some(8),
                target_reps_max: Some(12),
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

fn mc(muscle: MuscleGroup, weight: f32) -> MuscleContribution {
    MuscleContribution { muscle, weight }
}

fn builtin_repdb_specs() -> Vec<ExerciseSpec> {
    vec![
        ExerciseSpec {
            id: "db-bench-press".into(),
            name: "Dumbbell Bench Press".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec!["adjustable_bench".into()],
            muscles: vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::Triceps, 0.5), mc(MuscleGroup::FrontDelts, 0.5)],
            cap_escalation_chain: vec![
                "incline-db-press".into(),
                "single-arm-dumbbell-bench-press".into(),
                "deficit-push-up".into(),
            ],
            default_sets: 4,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 120,
            fatigue_cost: 1.1,
            warmup_eligible: true,
            instructions: vec![
                "Lie flat on a bench holding a dumbbell in each hand at chest level.".into(),
                "Press smoothly until elbows lock out over shoulders.".into(),
                "Lower with a controlled 2-second eccentric back to a deep stretch.".into(),
            ],
            tips: vec!["Keep wrists stacked over elbows and shoulder blades pinched.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "incline-db-press".into(),
            name: "Incline Dumbbell Press".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec!["adjustable_bench".into()],
            muscles: vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::FrontDelts, 0.5), mc(MuscleGroup::Triceps, 0.5)],
            cap_escalation_chain: vec!["single-arm-dumbbell-bench-press".into()],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 120,
            fatigue_cost: 1.05,
            warmup_eligible: true,
            instructions: vec![
                "Set bench to 30 degrees and press dumbbells up cleanly.".into(),
                "Lower until dumbbells frame your upper chest.".into(),
            ],
            tips: vec!["Avoid clanking dumbbells together at the top.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "single-arm-dumbbell-bench-press".into(),
            name: "Single-Arm DB Press".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: true,
            is_bodyweight: false,
            load_display: LoadDisplayMode::SingleImplement,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec!["adjustable_bench".into()],
            muscles: vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::Triceps, 0.5), mc(MuscleGroup::Abs, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 0.95,
            warmup_eligible: false,
            instructions: vec![
                "Brace your core and press one dumbbell at a time without rotating torso.".into(),
                "Match reps cleanly on both arms.".into(),
            ],
            tips: vec!["Great cap-escalation lift when both hands exceed your dumbbell rack.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "dumbbell-floor-press".into(),
            name: "Dumbbell Floor Press".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::Triceps, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 0.95,
            warmup_eligible: false,
            instructions: vec!["Lie on the floor with knees bent; pause triceps briefly on the floor each rep.".into()],
            tips: vec!["No bench required — ideal fallback when benches are busy.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "deficit-push-up".into(),
            name: "Deficit Push-Up".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "none".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::Triceps, 0.5), mc(MuscleGroup::FrontDelts, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 10,
            default_rep_max: 15,
            default_rest_sec: 90,
            fatigue_cost: 0.85,
            warmup_eligible: false,
            instructions: vec!["Elevate hands on dumbbells or push-up handles and lower chest below hand level.".into()],
            tips: vec!["Add a resistance band across your upper back to load heavier.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "seated-dumbbell-shoulder-press".into(),
            name: "Seated DB Shoulder Press".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::VerticalPush,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec!["adjustable_bench".into()],
            muscles: vec![mc(MuscleGroup::FrontDelts, 1.0), mc(MuscleGroup::SideDelts, 0.5), mc(MuscleGroup::Triceps, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 0.95,
            warmup_eligible: true,
            instructions: vec!["Set bench upright and press dumbbells overhead in a slight arc.".into()],
            tips: vec!["Keep ribs stacked over pelvis instead of overarching.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "one-arm-dumbbell-row".into(),
            name: "One-Arm DB Row".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::HorizontalPull,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: true,
            is_bodyweight: false,
            load_display: LoadDisplayMode::SingleImplement,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec!["adjustable_bench".into()],
            muscles: vec![mc(MuscleGroup::Lats, 1.0), mc(MuscleGroup::UpperBack, 1.0), mc(MuscleGroup::Biceps, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 90,
            fatigue_cost: 1.0,
            warmup_eligible: true,
            instructions: vec!["Brace one hand on the bench and pull the dumbbell toward your hip.".into()],
            tips: vec!["Think about driving your elbow back, not curling with your bicep.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "pull-up".into(),
            name: "Pull-Up".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::VerticalPull,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "pullup_bar".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Lats, 1.0), mc(MuscleGroup::UpperBack, 0.5), mc(MuscleGroup::Biceps, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 6,
            default_rep_max: 10,
            default_rest_sec: 120,
            fatigue_cost: 1.05,
            warmup_eligible: false,
            instructions: vec!["Start from a dead hang and pull chest toward the bar.".into()],
            tips: vec!["Loop a weighted resistance band for clean assistance if needed.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "dumbbell-bicep-curl".into(),
            name: "Dumbbell Bicep Curl".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::ElbowFlexion,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: false,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Biceps, 1.0), mc(MuscleGroup::Forearms, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 10,
            default_rep_max: 14,
            default_rest_sec: 60,
            fatigue_cost: 0.6,
            warmup_eligible: false,
            instructions: vec!["Keep elbows pinned near your ribs and curl smoothly with supinated wrists.".into()],
            tips: vec!["Control the lowering phase for 2 seconds.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "bulgarian-split-squat".into(),
            name: "Bulgarian Split Squat".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::Squat,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: true,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec!["adjustable_bench".into()],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 1.0)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 120,
            fatigue_cost: 1.25,
            warmup_eligible: true,
            instructions: vec!["Place rear foot on bench and drop straight down until front thigh is parallel.".into()],
            tips: vec!["Slight forward torso lean loads glutes; upright torso biases quads.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "goblet-squat".into(),
            name: "Goblet Squat".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::Squat,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::SingleImplement,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 0.5)],
            cap_escalation_chain: vec!["bulgarian-split-squat".into()],
            default_sets: 3,
            default_rep_min: 10,
            default_rep_max: 15,
            default_rest_sec: 90,
            fatigue_cost: 1.0,
            warmup_eligible: true,
            instructions: vec!["Cup one dumbbell vertically at chest height and squat deep between knees.".into()],
            tips: vec!["Great swap when balance feels off on split squats.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "dumbbell-romanian-deadlift".into(),
            name: "Dumbbell Romanian Deadlift".into(),
            category: ExerciseCategory::Strength,
            pattern: MovementPattern::Hinge,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::PerHandPair,
            primary_equipment: "dumbbell_pair".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Hamstrings, 1.0), mc(MuscleGroup::Glutes, 1.0), mc(MuscleGroup::Erectors, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 8,
            default_rep_max: 12,
            default_rest_sec: 120,
            fatigue_cost: 1.15,
            warmup_eligible: true,
            instructions: vec!["Push hips back with soft knees while keeping dumbbells shaved against thighs.".into()],
            tips: vec!["Stop lowering once hips stop travelling backward to keep tension on hamstrings.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "sled-push".into(),
            name: "Sled Push (50m)".into(),
            category: ExerciseCategory::Cardio,
            pattern: MovementPattern::Conditioning,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "sled_turf".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 1.0), mc(MuscleGroup::Calves, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 4,
            default_rep_min: 1,
            default_rep_max: 1,
            default_rest_sec: 90,
            fatigue_cost: 1.4,
            warmup_eligible: false,
            instructions: vec!["Drive through full foot with arms locked or bent close to ribs across 50m.".into()],
            tips: vec!["Counts toward lower-body fatigue in Anyset's recovery model.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "box-jump".into(),
            name: "Box Jump".into(),
            category: ExerciseCategory::Plyometrics,
            pattern: MovementPattern::Plyometric,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "plyo_box".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 1.0), mc(MuscleGroup::Calves, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 5,
            default_rep_max: 6,
            default_rest_sec: 60,
            fatigue_cost: 0.9,
            warmup_eligible: false,
            instructions: vec!["Load hips back, swing arms powerfully, and land softly on top of the box.".into()],
            tips: vec!["Step down between reps to keep ground-contact impact crisp.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "broad-jump".into(),
            name: "Standing Broad Jump".into(),
            category: ExerciseCategory::Plyometrics,
            pattern: MovementPattern::Plyometric,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "none".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Glutes, 1.0), mc(MuscleGroup::Hamstrings, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 4,
            default_rep_max: 6,
            default_rest_sec: 60,
            fatigue_cost: 0.9,
            warmup_eligible: false,
            instructions: vec!["Hinge back and project horizontally with full triple extension; stick each landing.".into()],
            tips: vec!["Reset briefly between reps so every jump stays maximal.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "plyo-push-up".into(),
            name: "Plyometric Push-Up".into(),
            category: ExerciseCategory::Plyometrics,
            pattern: MovementPattern::Plyometric,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "none".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::Triceps, 0.5), mc(MuscleGroup::FrontDelts, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 5,
            default_rep_max: 8,
            default_rest_sec: 60,
            fatigue_cost: 0.85,
            warmup_eligible: false,
            instructions: vec!["Lower under control and drive explosively so hands clear the floor.".into()],
            tips: vec!["Elevate hands on a bench if needed to keep reps crisp and fast.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "med-ball-slam".into(),
            name: "Medicine Ball Slam".into(),
            category: ExerciseCategory::Plyometrics,
            pattern: MovementPattern::Plyometric,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: false,
            load_display: LoadDisplayMode::SingleImplement,
            primary_equipment: "wall_ball".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Lats, 1.0), mc(MuscleGroup::Abs, 1.0), mc(MuscleGroup::FrontDelts, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 6,
            default_rep_max: 10,
            default_rest_sec: 60,
            fatigue_cost: 0.85,
            warmup_eligible: false,
            instructions: vec!["Reach tall overhead and slam the ball straight down using lats and core.".into()],
            tips: vec!["Keep intent maximal on every rep.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "rowing-intervals".into(),
            name: "RowErg Intervals".into(),
            category: ExerciseCategory::Cardio,
            pattern: MovementPattern::Conditioning,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "rower".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Lats, 1.0), mc(MuscleGroup::Quads, 0.5), mc(MuscleGroup::UpperBack, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 1,
            default_rep_max: 1,
            default_rest_sec: 60,
            fatigue_cost: 1.1,
            warmup_eligible: false,
            instructions: vec!["Drive through legs first, then lean slightly back and pull handle to lower ribs.".into()],
            tips: vec!["Hold a sustainable split across all rounds.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "skierg-intervals".into(),
            name: "SkiErg Intervals".into(),
            category: ExerciseCategory::Cardio,
            pattern: MovementPattern::Conditioning,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "ski_erg".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Lats, 1.0), mc(MuscleGroup::Triceps, 0.5), mc(MuscleGroup::Abs, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 1,
            default_rep_max: 1,
            default_rest_sec: 60,
            fatigue_cost: 1.05,
            warmup_eligible: false,
            instructions: vec!["Hinge through hips and pull handles smoothly past thighs each stroke.".into()],
            tips: vec!["Keep strokes rhythmic rather than rushing recovery.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "treadmill-intervals".into(),
            name: "Treadmill Intervals".into(),
            category: ExerciseCategory::Cardio,
            pattern: MovementPattern::Conditioning,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "treadmill".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Hamstrings, 0.5), mc(MuscleGroup::Calves, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 1,
            default_rep_max: 1,
            default_rest_sec: 60,
            fatigue_cost: 1.1,
            warmup_eligible: false,
            instructions: vec!["Run controlled tempo or incline intervals at target RPE.".into()],
            tips: vec!["Adjust distance and RPE directly in the stopwatch HUD.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "air-bike-intervals".into(),
            name: "Air Bike Intervals".into(),
            category: ExerciseCategory::Cardio,
            pattern: MovementPattern::Conditioning,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::TotalLoad,
            primary_equipment: "air_bike".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Chest, 0.5), mc(MuscleGroup::Lats, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 1,
            default_rep_max: 1,
            default_rest_sec: 60,
            fatigue_cost: 1.1,
            warmup_eligible: false,
            instructions: vec!["Push and pull handles in sync with strong leg drive for each interval.".into()],
            tips: vec!["Pace the first interval to avoid early redline.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "burpee-intervals".into(),
            name: "Bodyweight Conditioning Intervals".into(),
            category: ExerciseCategory::Cardio,
            pattern: MovementPattern::Conditioning,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: true,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "none".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Quads, 1.0), mc(MuscleGroup::Chest, 0.5), mc(MuscleGroup::Abs, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 3,
            default_rep_min: 1,
            default_rep_max: 1,
            default_rest_sec: 60,
            fatigue_cost: 1.0,
            warmup_eligible: false,
            instructions: vec!["Move steadily through crisp burpees or shuttle efforts for each interval.".into()],
            tips: vec!["Equipment-free conditioning finisher that adapts to any space.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "doorway-chest-stretch".into(),
            name: "Doorway Chest Stretch".into(),
            category: ExerciseCategory::Stretching,
            pattern: MovementPattern::Mobility,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: false,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "none".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Chest, 1.0), mc(MuscleGroup::FrontDelts, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 1,
            default_rep_min: 30,
            default_rep_max: 30,
            default_rest_sec: 0,
            fatigue_cost: 0.0,
            warmup_eligible: false,
            instructions: vec!["Place forearms on a doorway frame and lean gently forward for 30s.".into()],
            tips: vec!["Keep ribs down and breathe steadily.".into()],
            image_start: None,
            image_peak: None,
        },
        ExerciseSpec {
            id: "seated-hamstring-stretch".into(),
            name: "Hamstring & Hip Stretch".into(),
            category: ExerciseCategory::Stretching,
            pattern: MovementPattern::Mobility,
            auto_pick_tier: AutoPickTier::Mainstream,
            is_compound: false,
            is_unilateral: false,
            is_bodyweight: true,
            load_display: LoadDisplayMode::BodyweightPlus,
            primary_equipment: "none".into(),
            extra_equipment: vec![],
            muscles: vec![mc(MuscleGroup::Hamstrings, 1.0), mc(MuscleGroup::Glutes, 1.0), mc(MuscleGroup::Quads, 0.5)],
            cap_escalation_chain: vec![],
            default_sets: 1,
            default_rep_min: 30,
            default_rep_max: 30,
            default_rest_sec: 0,
            fatigue_cost: 0.0,
            warmup_eligible: false,
            instructions: vec!["Hinge forward gently with a tall spine and hold 30s per side.".into()],
            tips: vec!["Ease off if you feel sharp pulling behind the knee.".into()],
            image_start: None,
            image_peak: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_data_is_added_without_queuing_it_for_sync() {
        let mut store = LocalStore::open_in_memory("phone").unwrap();
        ensure_seeded(&mut store, 1_000_000);
        assert_eq!(store.list_locations().unwrap().len(), 2);
        assert!(store.pending_outbox(1).unwrap().is_empty());
    }

    #[test]
    fn sample_data_queued_by_an_older_version_is_dropped_but_user_changes_are_kept() {
        let mut store = LocalStore::open_in_memory("phone").unwrap();
        write_sample_data(&mut store, 1_000_000);
        let mut edited = store.list_location_equipment(HOME_LOC_ID).unwrap().remove(0);
        edited.updated_at = 1_000_500;
        let op = store.upsert_location_equipment(&edited).unwrap();

        ensure_seeded(&mut store, 2_000_000);
        let pending = store.pending_outbox(100).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].op_id, op.op_id);
        assert_eq!(store.list_locations().unwrap().len(), 2);
    }

    #[test]
    fn rows_queued_after_switching_servers_are_not_mistaken_for_sample_data() {
        let mut store = LocalStore::open_in_memory("phone").unwrap();
        write_sample_data(&mut store, 1_000_000);
        let sent: Vec<String> =
            store.pending_outbox(1000).unwrap().into_iter().map(|op| op.op_id).collect();
        store.mark_outbox_synced(&sent, 50).unwrap();
        ensure_seeded(&mut store, 2_000_000);

        store.bind_sync_target("new server").unwrap();
        store.commit_join_page(&[], 0).unwrap();
        let queued = store.pending_outbox(1000).unwrap().len();
        assert!(queued > 0);
        ensure_seeded(&mut store, 3_000_000);
        assert_eq!(store.pending_outbox(1000).unwrap().len(), queued);
    }
}
