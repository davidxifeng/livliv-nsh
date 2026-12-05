fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_CAMERA");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let has_camera = std::env::var_os("CARGO_FEATURE_CAMERA").is_some();
    if target_os == "macos" && has_camera {
        println!("cargo:rustc-link-lib=framework=Vision");
    }
}
