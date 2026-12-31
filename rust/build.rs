fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        println!("cargo:rerun-if-changed=session.m");
        println!("cargo:rerun-if-changed=person.m");
        println!("cargo:rustc-link-lib=framework=AVFoundation");
        println!("cargo:rustc-link-lib=framework=Carbon");
        println!("cargo:rustc-link-lib=framework=IOKit");
        cc::Build::new()
            .file("session.m")
            .file("person.m")
            .flag("-fobjc-arc")
            .compile("session");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        println!("cargo:rerun-if-changed=overlay.c");
        println!("cargo:rustc-link-lib=uuid");
        cc::Build::new().file("overlay.c").compile("overlay");
    }
    tauri_build::build()
}
