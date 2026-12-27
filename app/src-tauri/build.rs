fn main() {
    // IOKit is not linked by any crate we use; link it (and CoreFoundation) explicitly.
    println!("cargo:rustc-link-lib=framework=IOKit");
    println!("cargo:rustc-link-lib=framework=CoreFoundation");
    println!("cargo:rustc-link-lib=framework=LocalAuthentication");
    println!("cargo:rerun-if-changed=data/mac_hardware.json");
    tauri_build::build()
}
