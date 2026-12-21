fn main() {
    // Export the dinput8 API as forwarders so that the game's DirectInput calls continue to work
    // through the real dinput8.
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let def = std::path::Path::new(&manifest).join("exports.def");
    println!("cargo::rustc-cdylib-link-arg=/DEF:{}", def.display());
    println!("cargo::rerun-if-changed=exports.def");
}
