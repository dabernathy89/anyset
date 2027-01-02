//! Build-time seed compiler: turns `data/sources/repdb/exercises.json` +
//! `data/overrides/enrichment.toml` into `data/generated/catalog.sqlite`.

use std::path::PathBuf;
use std::time::Instant;

use anyset_catalog::ExerciseCatalog;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();

    let repdb_path = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("data/sources/repdb/exercises.json"));
    let enrichment_path = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("data/overrides/enrichment.toml"));
    let out_path = args
        .get(3)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("data/generated/catalog.sqlite"));

    let t0 = Instant::now();
    let catalog = ExerciseCatalog::from_files(&repdb_path, Some(&enrichment_path))?;
    catalog.write_sqlite(&out_path)?;
    let json_path = out_path.with_extension("json");
    let specs_json = catalog.to_specs_json()?;
    std::fs::write(&json_path, &specs_json)?;
    let elapsed_ms = t0.elapsed().as_millis();

    let t1 = Instant::now();
    let verified = ExerciseCatalog::from_sqlite(&out_path)?;
    let verified_json = ExerciseCatalog::from_specs_json(&specs_json)?;
    assert_eq!(verified.len(), verified_json.len());
    let reload_ms = t1.elapsed().as_millis();
    let size_kb = std::fs::metadata(&out_path)?.len() / 1024;
    let json_kb = std::fs::metadata(&json_path)?.len() / 1024;

    println!(
        "Built {} ({} exercises, {} KiB) and {} ({} KiB) in {} ms; verified reload in {} ms.",
        out_path.display(),
        verified.len(),
        size_kb,
        json_path.display(),
        json_kb,
        elapsed_ms,
        reload_ms
    );
    Ok(())
}
