fn main() {
    println!("cargo:rerun-if-changed=../app.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref()==Ok("msvc") {
        // Use Explorer's common controls and DPI settings for the companion only.
        let dir=std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bin=winrust-picker=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=winrust-picker=/MANIFESTINPUT:{dir}/../app.manifest");
    }
}
