//! Lazy, cached RepDB illustration & equipment icon loader backed by a build-time
//! packed binary WebP bundle (`OUT_DIR/repdb_assets.pack`).
//!
//! When local RepDB WebPs are absent (e.g. on a fresh clone of the public repo),
//! `AssetLoader::bundled()` starts with an empty pack and every lookup returns `None`
//! so the UI renders graceful Field Instrument Warm Bone fallback faceplates.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use anyset_domain::ExerciseSpec;
use rune::{Image, ImageCache, Waker};

const MAGIC: &[u8; 4] = b"ASRP";
const FORMAT_VERSION: u32 = 1;
const HEADER_LEN: usize = 12;
const TOC_ENTRY_LEN: usize = 16;
const MAX_CACHED_IMAGES: usize = 96;

#[cfg(has_bundled_repdb_assets)]
const BUNDLED_REPDB_PACK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/repdb_assets.pack"));
#[cfg(not(has_bundled_repdb_assets))]
const BUNDLED_REPDB_PACK: &[u8] = &[];

#[cfg(all(target_arch = "wasm32", has_web_repdb_keys))]
const BUNDLED_WEB_ASSET_KEYS: &str = include_str!(concat!(env!("OUT_DIR"), "/repdb_asset_keys.txt"));

#[cfg(target_arch = "wasm32")]
fn has_web_asset_key(target: &str) -> bool {
    #[cfg(has_web_repdb_keys)]
    {
        static KEYS: OnceLock<Vec<&'static str>> = OnceLock::new();
        let list = KEYS.get_or_init(|| BUNDLED_WEB_ASSET_KEYS.lines().collect());
        list.binary_search(&target).is_ok()
    }
    #[cfg(not(has_web_repdb_keys))]
    {
        let _ = target;
        false
    }
}

/// Zero-copy reader for the build-time packed RepDB WebP binary archive (`ASRP` v1).
#[derive(Clone, Copy, Debug)]
pub struct AssetPack {
    data: &'static [u8],
    count: usize,
}

impl AssetPack {
    pub const fn empty() -> Self {
        Self {
            data: &[],
            count: 0,
        }
    }

    pub fn bundled() -> Self {
        Self::from_bytes(BUNDLED_REPDB_PACK)
    }

    pub fn from_bytes(data: &'static [u8]) -> Self {
        if data.len() < HEADER_LEN || &data[0..4] != MAGIC {
            return Self::empty();
        }
        let version = read_u32_le(data, 4);
        let count = read_u32_le(data, 8) as usize;
        if version != FORMAT_VERSION {
            return Self::empty();
        }
        let Some(toc_bytes) = count.checked_mul(TOC_ENTRY_LEN) else {
            return Self::empty();
        };
        let Some(min_len) = HEADER_LEN.checked_add(toc_bytes) else {
            return Self::empty();
        };
        if data.len() < min_len {
            return Self::empty();
        }
        Self { data, count }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.count
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn entry(&self, idx: usize) -> Option<(&'static str, &'static [u8])> {
        if idx >= self.count {
            return None;
        }
        let base = HEADER_LEN + idx * TOC_ENTRY_LEN;
        let key_off = read_u32_le(self.data, base) as usize;
        let key_len = read_u32_le(self.data, base + 4) as usize;
        let blob_off = read_u32_le(self.data, base + 8) as usize;
        let blob_len = read_u32_le(self.data, base + 12) as usize;

        let key_end = key_off.checked_add(key_len)?;
        let blob_end = blob_off.checked_add(blob_len)?;
        if key_end > self.data.len() || blob_end > self.data.len() {
            return None;
        }
        let key = std::str::from_utf8(&self.data[key_off..key_end]).ok()?;
        let blob = &self.data[blob_off..blob_end];
        Some((key, blob))
    }

    /// O(log N) binary search lookup by normalized key (e.g. `images/flat/db-bench-press-start.webp`).
    pub fn get(&self, target: &str) -> Option<&'static [u8]> {
        let mut lo = 0usize;
        let mut hi = self.count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let (key, blob) = self.entry(mid)?;
            match key.as_bytes().cmp(target.as_bytes()) {
                std::cmp::Ordering::Equal => return Some(blob),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }
}

fn read_u32_le(buf: &[u8], offset: usize) -> u32 {
    let bytes: [u8; 4] = [
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ];
    u32::from_le_bytes(bytes)
}

#[derive(Default)]
struct DecodedCache {
    map: HashMap<(String, u32), Image>,
    order: VecDeque<(String, u32)>,
}

impl DecodedCache {
    fn get(&self, key: &str, max_px: u32) -> Option<Image> {
        self.map.get(&(key.to_string(), max_px)).cloned()
    }

    fn insert(&mut self, key: String, max_px: u32, image: Image) {
        let cache_key = (key, max_px);
        if self.map.contains_key(&cache_key) {
            return;
        }
        if self.map.len() >= MAX_CACHED_IMAGES {
            while let Some(oldest) = self.order.pop_front() {
                if self.map.remove(&oldest).is_some() {
                    break;
                }
            }
        }
        self.order.push_back(cache_key.clone());
        self.map.insert(cache_key, image);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }
}

/// Lazy, thread-safe image asset loader shared by the Rune view layer.
///
/// Decodes requested WebP blobs off the UI thread via [`rune::ImageCache::load_scaled`] and
/// retains a bounded LRU cache of `Image` handles so 120Hz redraws stay O(1).
pub struct AssetLoader {
    pack: AssetPack,
    waker_slot: Arc<OnceLock<Waker>>,
    image_cache: ImageCache,
    decoded: Mutex<DecodedCache>,
}

impl AssetLoader {
    pub fn bundled() -> Self {
        Self::with_pack(AssetPack::bundled())
    }

    #[cfg(test)]
    pub fn empty() -> Self {
        Self::with_pack(AssetPack::empty())
    }

    fn with_pack(pack: AssetPack) -> Self {
        let waker_slot: Arc<OnceLock<Waker>> = Arc::new(OnceLock::new());
        let slot_for_cache = Arc::clone(&waker_slot);
        let image_cache = ImageCache::new(Arc::new(move || {
            if let Some(waker) = slot_for_cache.get() {
                waker();
            }
        }));
        Self {
            pack,
            waker_slot,
            image_cache,
            decoded: Mutex::new(DecodedCache::default()),
        }
    }

    /// Attaches the live Rune window waker once `AppSpec::setup` runs so async WebP decodes
    /// automatically trigger a repaint when ready.
    pub fn attach_waker(&self, waker: Waker) {
        let _ = self.waker_slot.set(waker);
    }

    #[cfg(test)]
    pub fn has_bundled_assets(&self) -> bool {
        !self.pack.is_empty()
    }

    #[cfg(test)]
    pub fn bundled_count(&self) -> usize {
        self.pack.len()
    }

    #[cfg(test)]
    pub fn cached_decode_count(&self) -> usize {
        self.decoded.lock().map(|g| g.len()).unwrap_or(0)
    }

    #[cfg(test)]
    pub fn raw_bytes(&self, key: &str) -> Option<&'static [u8]> {
        self.pack.get(key)
    }

    /// Resolves and lazily decodes the RepDB Start (or Main) illustration for an exercise.
    pub fn exercise_start_image(
        &self,
        spec: Option<&ExerciseSpec>,
        fallback_id: &str,
        size_pt: f32,
        scale: f32,
    ) -> Option<Image> {
        let key = self.resolve_exercise_start_key(spec, fallback_id)?;
        self.load_packed_scaled(&key, size_pt, scale)
    }

    /// Resolves and lazily decodes the RepDB Peak illustration for an exercise.
    pub fn exercise_peak_image(
        &self,
        spec: Option<&ExerciseSpec>,
        fallback_id: &str,
        size_pt: f32,
        scale: f32,
    ) -> Option<Image> {
        let key = self.resolve_exercise_peak_key(spec, fallback_id)?;
        self.load_packed_scaled(&key, size_pt, scale)
    }

    /// Resolves and lazily decodes a RepDB equipment icon for a canonical Anyset equipment ID.
    pub fn equipment_image(
        &self,
        equipment_id: &str,
        size_pt: f32,
        scale: f32,
    ) -> Option<Image> {
        let key = equipment_asset_key(equipment_id)?;
        self.load_packed_scaled(key, size_pt, scale)
    }

    fn has_asset(&self, key: &str) -> bool {
        if self.pack.get(key).is_some() {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        {
            if has_web_asset_key(key) {
                return true;
            }
        }
        false
    }

    pub fn resolve_exercise_start_key(
        &self,
        spec: Option<&ExerciseSpec>,
        fallback_id: &str,
    ) -> Option<String> {
        if let Some(raw) = spec.and_then(|s| s.image_start.as_deref()) {
            let norm = normalize_flat_key(raw);
            if self.has_asset(&norm) {
                return Some(norm);
            }
        }
        let slug = spec.map(|s| s.id.as_str()).unwrap_or(fallback_id);
        let mapped = exercise_slug_alias(slug);
        for candidate in [
            format!("images/flat/{mapped}-start.webp"),
            format!("images/flat/{mapped}-main.webp"),
        ] {
            if self.has_asset(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    pub fn resolve_exercise_peak_key(
        &self,
        spec: Option<&ExerciseSpec>,
        fallback_id: &str,
    ) -> Option<String> {
        if let Some(raw) = spec.and_then(|s| s.image_peak.as_deref()) {
            let norm = normalize_flat_key(raw);
            if self.has_asset(&norm) {
                return Some(norm);
            }
        }
        let slug = spec.map(|s| s.id.as_str()).unwrap_or(fallback_id);
        let mapped = exercise_slug_alias(slug);
        let candidate = format!("images/flat/{mapped}-peak.webp");
        if self.has_asset(&candidate) {
            return Some(candidate);
        }
        None
    }

    fn load_packed_scaled(&self, key: &str, size_pt: f32, scale: f32) -> Option<Image> {
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            2.0
        };
        let safe_pt = if size_pt.is_finite() && size_pt > 0.0 {
            size_pt
        } else {
            64.0
        };
        let target_px = ((safe_pt * safe_scale).ceil() as u32).clamp(32, 512);

        if let Ok(guard) = self.decoded.lock() {
            if let Some(existing) = guard.get(key, target_px) {
                return Some(existing);
            }
        }

        let img = if let Some(bytes) = self.pack.get(key) {
            self.image_cache.load_scaled(bytes, target_px as f32, 1.0)
        } else {
            #[cfg(target_arch = "wasm32")]
            {
                if !has_web_asset_key(key) {
                    return None;
                }
                self.image_cache
                    .url(&format!("./{key}"), safe_pt, safe_scale)
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                return None;
            }
        };

        if let Ok(mut guard) = self.decoded.lock() {
            guard.insert(key.to_string(), target_px, img.clone());
        }
        Some(img)
    }
}

fn normalize_flat_key(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches("./").trim_start_matches('/');
    if trimmed.starts_with("images/") {
        trimmed.to_string()
    } else if trimmed.starts_with("flat/") || trimmed.starts_with("equipment/") {
        format!("images/{trimmed}")
    } else if trimmed.ends_with(".webp") {
        format!("images/flat/{trimmed}")
    } else {
        format!("images/flat/{trimmed}.webp")
    }
}

fn exercise_slug_alias(slug: &str) -> &str {
    match slug {
        "seated-dumbbell-shoulder-press" => "seated-db-press",
        "one-arm-dumbbell-row" => "single-arm-db-row",
        "goblet-squat" => "db-goblet-squat",
        _ => slug,
    }
}

/// Maps Anyset canonical equipment IDs to RepDB equipment WebP asset keys.
pub fn equipment_asset_key(equipment_id: &str) -> Option<&'static str> {
    match equipment_id {
        "dumbbell_pair" => Some("images/equipment/dumbbell.webp"),
        "olympic_barbell" => Some("images/equipment/barbell.webp"),
        "ez_curl_bar" => Some("images/equipment/ez-bar.webp"),
        "trap_bar" => Some("images/equipment/trap-bar.webp"),
        "kettlebells" => Some("images/equipment/kettlebell.webp"),
        "adjustable_bench" => Some("images/equipment/flat-bench.webp"),
        "smith_machine" => Some("images/equipment/smith-machine.webp"),
        "pullup_bar" => Some("images/equipment/pull-up-bar.webp"),
        "dip_station" => Some("images/equipment/dip-station.webp"),
        "preacher_bench" => Some("images/equipment/preacher-curl-machine.webp"),
        "back_extension" => Some("images/equipment/back-extension-machine.webp"),
        "cable_stack" => Some("images/equipment/cable.webp"),
        "lat_pulldown" => Some("images/equipment/lat-pulldown-machine.webp"),
        "seated_cable_row" => Some("images/equipment/seated-row-machine.webp"),
        "leg_press" => Some("images/equipment/leg-press.webp"),
        "hack_squat" => Some("images/equipment/hack-squat.webp"),
        "leg_extension" => Some("images/equipment/leg-extension.webp"),
        "leg_curl" => Some("images/equipment/leg-curl.webp"),
        "chest_press_machine" => Some("images/equipment/chest-press-machine.webp"),
        "pec_deck" => Some("images/equipment/pec-deck.webp"),
        "calf_raise_machine" => Some("images/equipment/standing-calf-raise-machine.webp"),
        "selectorized_machine" => Some("images/equipment/shoulder-press-machine.webp"),
        "plate_loaded_machine" => Some("images/equipment/plate-loaded-dip-machine.webp"),
        "resistance_bands" => Some("images/equipment/resistance-band.webp"),
        "suspension_trainer" => Some("images/equipment/suspension-trainer.webp"),
        "sled_turf" => Some("images/equipment/sled.webp"),
        "ski_erg" => Some("images/equipment/ski-erg.webp"),
        "rower" => Some("images/equipment/rower.webp"),
        "wall_ball" => Some("images/equipment/wall-ball.webp"),
        "sandbag" => Some("images/equipment/sandbag.webp"),
        "plyo_box" => Some("images/equipment/plyo-box.webp"),
        "air_bike" => Some("images/equipment/air-bike.webp"),
        "treadmill" => Some("images/equipment/treadmill.webp"),
        "accessories" => Some("images/equipment/ab-wheel.webp"),
        _ => None,
    }
}

/// Compact Field Instrument fallback monogram for equipment cards without a bundled RepDB WebP.
pub fn equipment_fallback_code(equipment_id: &str) -> &'static str {
    match equipment_id {
        "dumbbell_pair" => "DB",
        "olympic_barbell" => "BB",
        "ez_curl_bar" => "EZ",
        "trap_bar" => "TRAP",
        "kettlebells" => "KB",
        "adjustable_bench" => "BNCH",
        "power_rack" => "RACK",
        "smith_machine" => "SMTH",
        "pullup_bar" => "BAR",
        "dip_station" => "DIP",
        "preacher_bench" => "PRCH",
        "back_extension" => "BACK",
        "cable_stack" => "CBL",
        "lat_pulldown" => "LAT",
        "seated_cable_row" => "ROW",
        "leg_press" => "LPRS",
        "hack_squat" => "HACK",
        "leg_extension" => "LEXT",
        "leg_curl" => "LCRL",
        "chest_press_machine" => "CHST",
        "pec_deck" => "PEC",
        "calf_raise_machine" => "CALF",
        "resistance_bands" => "BAND",
        "suspension_trainer" => "TRX",
        "sled_turf" => "SLED",
        "ski_erg" => "SKI",
        "rower" => "ERG",
        "wall_ball" => "BALL",
        "sandbag" => "BAG",
        "plyo_box" => "BOX",
        "air_bike" => "BIKE",
        "treadmill" => "RUN",
        _ => "GEAR",
    }
}

/// Compact uppercase monogram fallback for exercises without a bundled RepDB illustration.
pub fn exercise_fallback_code(name: &str) -> String {
    let mut code = String::new();
    for word in name.split(|c: char| !c.is_ascii_alphanumeric()) {
        if let Some(ch) = word.chars().next() {
            code.push(ch.to_ascii_uppercase());
            if code.len() == 3 {
                break;
            }
        }
    }
    if code.is_empty() {
        "EX".to_string()
    } else {
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed::load_catalog;

    #[test]
    fn empty_asset_loader_falls_back_gracefully_for_all_lookups() {
        let loader = AssetLoader::empty();
        assert!(!loader.has_bundled_assets());
        assert_eq!(loader.bundled_count(), 0);
        assert_eq!(loader.cached_decode_count(), 0);

        let catalog = load_catalog();
        let bench = catalog.get("db-bench-press");
        assert!(loader.exercise_start_image(bench, "db-bench-press", 180.0, 2.0).is_none());
        assert!(loader.exercise_peak_image(bench, "db-bench-press", 180.0, 2.0).is_none());
        assert!(loader.equipment_image("dumbbell_pair", 44.0, 2.0).is_none());
        assert_eq!(loader.cached_decode_count(), 0);

        assert_eq!(equipment_fallback_code("dumbbell_pair"), "DB");
        assert_eq!(equipment_fallback_code("sled_turf"), "SLED");
        assert_eq!(equipment_fallback_code("ski_erg"), "SKI");
        assert_eq!(equipment_fallback_code("rower"), "ERG");
        assert_eq!(exercise_fallback_code("Dumbbell Bench Press"), "DBP");
    }

    #[test]
    fn malformed_asset_pack_bytes_fail_safe_to_empty() {
        assert!(AssetPack::from_bytes(b"").is_empty());
        assert!(AssetPack::from_bytes(b"NOPE00010000").is_empty());
        assert!(AssetPack::from_bytes(b"ASRP\x02\x00\x00\x00\x01\x00\x00\x00").is_empty());
        // Truncated TOC for count = 10
        assert!(AssetPack::from_bytes(b"ASRP\x01\x00\x00\x00\x0a\x00\x00\x00").is_empty());
    }

    #[test]
    fn bundled_asset_loader_decodes_repdb_webps_lazily_and_caches() {
        let loader = AssetLoader::bundled();
        if !loader.has_bundled_assets() {
            // Fresh clone without local gitignored RepDB WebPs: fallback already covered above.
            return;
        }

        assert!(loader.bundled_count() >= 100, "expected 101 local RepDB WebPs");
        assert_eq!(loader.cached_decode_count(), 0, "loader must stay lazy before first access");

        let catalog = load_catalog();
        let bench = catalog.get("db-bench-press").expect("db-bench-press present");

        // Exercise start & peak illustrations (512x512 VP8 WebP) decode cleanly
        let start = loader
            .exercise_start_image(Some(bench), "db-bench-press", 180.0, 2.0)
            .expect("bundled db-bench-press start illustration");
        let peak = loader
            .exercise_peak_image(Some(bench), "db-bench-press", 180.0, 2.0)
            .expect("bundled db-bench-press peak illustration");
        let start_dims = start.wait().expect("decode start WebP");
        let peak_dims = peak.wait().expect("decode peak WebP");
        assert_eq!(start_dims, [360, 360]);
        assert_eq!(peak_dims, [360, 360]);
        assert!(start.error().is_none());
        assert!(peak.error().is_none());
        assert_eq!(loader.cached_decode_count(), 2);

        // Cache hit reuses exact same ImageId without increasing cached count
        let start_again = loader
            .exercise_start_image(Some(bench), "db-bench-press", 180.0, 2.0)
            .expect("cached start illustration");
        assert_eq!(start.id(), start_again.id());
        assert_eq!(loader.cached_decode_count(), 2);

        // Stretch single-image (-main.webp) resolves start and returns None for peak
        let stretch = catalog.get("doorway-chest-stretch");
        let stretch_img = loader
            .exercise_start_image(stretch, "doorway-chest-stretch", 180.0, 2.0)
            .expect("doorway-chest-stretch main illustration");
        assert_eq!(stretch_img.wait().expect("decode stretch WebP"), [360, 360]);
        assert!(
            loader
                .exercise_peak_image(stretch, "doorway-chest-stretch", 180.0, 2.0)
                .is_none()
        );

        // Equipment icons (128x128 VP8X WebP) decode cleanly for bundled items
        for eq_id in [
            "dumbbell_pair",
            "olympic_barbell",
            "adjustable_bench",
            "cable_stack",
            "resistance_bands",
        ] {
            let icon = loader
                .equipment_image(eq_id, 44.0, 2.0)
                .unwrap_or_else(|| panic!("expected bundled equipment icon for {eq_id}"));
            let dims = icon.wait().expect("decode equipment VP8X WebP");
            assert_eq!(dims, [88, 88]);
            assert!(icon.error().is_none());
        }

        // Equipment without a RepDB photo (e.g. power_rack) gracefully returns None + fallback badge
        assert!(loader.equipment_image("power_rack", 44.0, 2.0).is_none());
        assert_eq!(equipment_fallback_code("power_rack"), "RACK");

        // When the full 708-exercise RepDB dataset is present, verify 100% exercise & Hyrox coverage
        if loader.bundled_count() >= 1200 {
            let bw_squat = catalog
                .get("bodyweight-squat")
                .expect("bodyweight-squat present");
            let bw_start = loader
                .exercise_start_image(Some(bw_squat), "bodyweight-squat", 180.0, 2.0)
                .expect("bundled bodyweight-squat start illustration");
            let bw_peak = loader
                .exercise_peak_image(Some(bw_squat), "bodyweight-squat", 180.0, 2.0)
                .expect("bundled bodyweight-squat peak illustration");
            assert_eq!(bw_start.wait().expect("decode bodyweight-squat start"), [360, 360]);
            assert_eq!(bw_peak.wait().expect("decode bodyweight-squat peak"), [360, 360]);

            for hyrox_id in [
                "sled_turf",
                "ski_erg",
                "rower",
                "wall_ball",
                "sandbag",
                "plyo_box",
                "air_bike",
                "treadmill",
                "seated_cable_row",
            ] {
                let icon = loader
                    .equipment_image(hyrox_id, 44.0, 2.0)
                    .unwrap_or_else(|| panic!("expected full-pack equipment icon for {hyrox_id}"));
                assert_eq!(icon.wait().expect("decode hyrox equipment WebP"), [88, 88]);
            }

            let missing: Vec<&str> = catalog
                .all()
                .filter(|spec| loader.resolve_exercise_start_key(Some(spec), &spec.id).is_none())
                .map(|spec| spec.id.as_str())
                .collect();
            assert!(
                missing.is_empty(),
                "expected all 708 RepDB exercises to resolve bundled illustrations, missing: {missing:?}"
            );
        }

        // Raw WebP header sanity check
        let raw = loader
            .raw_bytes("images/flat/db-bench-press-start.webp")
            .expect("raw start bytes");
        assert_eq!(&raw[0..4], b"RIFF");
        assert_eq!(&raw[8..12], b"WEBP");
    }
}
