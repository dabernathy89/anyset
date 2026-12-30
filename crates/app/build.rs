use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_bundled_catalog)");
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let seed_src = manifest_dir.join("../../data/generated/catalog.sqlite");
    println!("cargo:rerun-if-changed={}", seed_src.display());

    if seed_src.exists() {
        let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let dst = out_dir.join("catalog.sqlite");
        std::fs::copy(&seed_src, &dst).expect("copy catalog.sqlite into OUT_DIR");
        println!("cargo:rustc-cfg=has_bundled_catalog");
    }
}
