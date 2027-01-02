use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_bundled_catalog)");
    println!("cargo::rustc-check-cfg=cfg(has_bundled_catalog_json)");
    println!("cargo::rustc-check-cfg=cfg(has_bundled_repdb_assets)");
    println!("cargo::rustc-check-cfg=cfg(has_web_repdb_keys)");
    println!("cargo:rerun-if-env-changed=ANYSET_DEFAULT_API_URL");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir.join("../..");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let is_wasm = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");

    // Optional gitignored local build config (e.g. ANYSET_DEFAULT_API_URL=https://anyset-api.example.com)
    let local_env = repo_root.join("anyset.local.env");
    println!("cargo:rerun-if-changed={}", local_env.display());
    let mut default_api_url = std::env::var("ANYSET_DEFAULT_API_URL").unwrap_or_default();
    if default_api_url.is_empty() && local_env.exists() {
        if let Ok(raw) = std::fs::read_to_string(&local_env) {
            for line in raw.lines() {
                let trimmed = line.trim();
                if let Some(val) = trimmed.strip_prefix("ANYSET_DEFAULT_API_URL=") {
                    default_api_url = val.trim().trim_matches('"').trim_matches('\'').to_string();
                    break;
                }
            }
        }
    }
    println!("cargo:rustc-env=ANYSET_DEFAULT_API_URL={default_api_url}");

    if is_wasm {
        // Optional compiled 708-exercise RepDB JSON seed for zero-SQLite wasm32 PWA builds.
        // Skip embedding the 22 MiB RepDB WebP blobs into app_bg.wasm; instead emit a compact
        // sorted key list so the PWA fetches `./images/{flat,equipment}/*.webp` lazily on demand.
        let json_src = repo_root.join("data/generated/catalog.json");
        println!("cargo:rerun-if-changed={}", json_src.display());
        if json_src.exists() {
            let dst = out_dir.join("catalog.json");
            std::fs::copy(&json_src, &dst).expect("copy catalog.json into OUT_DIR");
            println!("cargo:rustc-cfg=has_bundled_catalog_json");
        }
        let repdb_images_dir = repo_root.join("data/sources/repdb/images");
        println!("cargo:rerun-if-changed={}", repdb_images_dir.display());
        let keys = collect_repdb_webp_keys(&repdb_images_dir);
        if !keys.is_empty() {
            let dst = out_dir.join("repdb_asset_keys.txt");
            std::fs::write(&dst, keys.join("\n")).expect("write repdb_asset_keys.txt into OUT_DIR");
            println!("cargo:rustc-cfg=has_web_repdb_keys");
        }
        return;
    }

    // Optional compiled 708-exercise RepDB SQLite seed
    let seed_src = repo_root.join("data/generated/catalog.sqlite");
    println!("cargo:rerun-if-changed={}", seed_src.display());

    if seed_src.exists() {
        let dst = out_dir.join("catalog.sqlite");
        std::fs::copy(&seed_src, &dst).expect("copy catalog.sqlite into OUT_DIR");
        println!("cargo:rustc-cfg=has_bundled_catalog");
    }

    // Optional local RepDB WebP illustrations & equipment icons (gitignored; gracefully skipped on fresh clones)
    let repdb_images_dir = repo_root.join("data/sources/repdb/images");
    println!("cargo:rerun-if-changed={}", repdb_images_dir.display());
    if let Some(packed) = pack_repdb_webp_assets(&repdb_images_dir) {
        let dst = out_dir.join("repdb_assets.pack");
        std::fs::write(&dst, &packed).expect("write repdb_assets.pack into OUT_DIR");
        println!("cargo:rustc-cfg=has_bundled_repdb_assets");
    }
}

/// Collects sorted relative keys (`images/{equipment,flat}/*.webp`) for lazy URL fetching in wasm32 PWA builds.
fn collect_repdb_webp_keys(images_root: &Path) -> Vec<String> {
    let mut keys = Vec::new();
    for subdir in ["equipment", "flat"] {
        let dir = images_root.join(subdir);
        println!("cargo:rerun-if-changed={}", dir.display());
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_webp = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("webp"));
            if !is_webp {
                continue;
            }
            if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                keys.push(format!("images/{subdir}/{file_name}"));
            }
        }
    }
    keys.sort();
    keys
}

/// Packs local RepDB `.webp` files from `images/flat/` and `images/equipment/` into a compact,
/// sorted binary index (`ASRP` v1) suitable for zero-copy `include_bytes!` lookup.
fn pack_repdb_webp_assets(images_root: &Path) -> Option<Vec<u8>> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();

    for subdir in ["equipment", "flat"] {
        let dir = images_root.join(subdir);
        println!("cargo:rerun-if-changed={}", dir.display());
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_webp = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("webp"));
            if !is_webp {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            println!("cargo:rerun-if-changed={}", path.display());
            if let Ok(bytes) = std::fs::read(&path) {
                if !bytes.is_empty() {
                    entries.push((format!("images/{subdir}/{file_name}"), bytes));
                }
            }
        }
    }

    if entries.is_empty() {
        return None;
    }

    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));

    let count = entries.len() as u32;
    let header_len = 12usize;
    let toc_len = entries.len() * 16;
    let keys_len: usize = entries.iter().map(|(k, _)| k.len()).sum();
    let blobs_len: usize = entries.iter().map(|(_, b)| b.len()).sum();

    let mut out = Vec::with_capacity(header_len + toc_len + keys_len + blobs_len);
    out.extend_from_slice(b"ASRP");
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut key_off = (header_len + toc_len) as u32;
    let mut blob_off = (header_len + toc_len + keys_len) as u32;

    for (key, blob) in &entries {
        let key_len = key.len() as u32;
        let blob_len = blob.len() as u32;
        out.extend_from_slice(&key_off.to_le_bytes());
        out.extend_from_slice(&key_len.to_le_bytes());
        out.extend_from_slice(&blob_off.to_le_bytes());
        out.extend_from_slice(&blob_len.to_le_bytes());
        key_off += key_len;
        blob_off += blob_len;
    }

    for (key, _) in &entries {
        out.extend_from_slice(key.as_bytes());
    }
    for (_, blob) in &entries {
        out.extend_from_slice(blob);
    }

    Some(out)
}
