use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_bundled_catalog)");
    println!("cargo:rerun-if-env-changed=ANYSET_DEFAULT_API_URL");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir.join("../..");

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

    // Optional compiled 708-exercise RepDB SQLite seed
    let seed_src = repo_root.join("data/generated/catalog.sqlite");
    println!("cargo:rerun-if-changed={}", seed_src.display());

    if seed_src.exists() {
        let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let dst = out_dir.join("catalog.sqlite");
        std::fs::copy(&seed_src, &dst).expect("copy catalog.sqlite into OUT_DIR");
        println!("cargo:rustc-cfg=has_bundled_catalog");
    }
}
