fn main() {
    ensure_sidecar_is_optional();
    tauri_build::build()
}

/// Tauri validates `bundle.externalBin` during the build. Cargo builds,
/// `tauri dev`, and `cargo test` run without the release sidecar, so remove
/// the entry from the merged config when the file is absent. The release
/// workflow builds the static sidecar first (`scripts/openmpt-sidecar.sh`),
/// and then the file exists and stays in the bundle (D-091).
fn ensure_sidecar_is_optional() {
    let target = std::env::var("TARGET").unwrap_or_default();
    let mut sidecar = std::path::Path::new("binaries").join(format!("openmpt123-{target}"));
    if target.contains("windows") {
        sidecar.set_extension("exe");
    }
    if sidecar.is_file() {
        return;
    }
    println!("cargo:rerun-if-changed=binaries");
    println!(
        "cargo:warning=the openmpt123 sidecar is missing; run scripts/openmpt-sidecar.sh before you build an installer"
    );
    let mut config: serde_json::Value = std::env::var("TAURI_CONFIG")
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    config["bundle"]["externalBin"] = serde_json::json!([]);
    // SAFETY: the build script is single threaded.
    // D-082: this process-wide environment write is the crate's only
    // unsafe block; the allow stays here instead of the whole crate.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("TAURI_CONFIG", config.to_string());
    }
}
