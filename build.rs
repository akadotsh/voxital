fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let source = "src/push_to_talk/paste.m";
        println!("cargo:rerun-if-changed={source}");
        println!("cargo:rerun-if-changed=src/push_to_talk/option_space.m");
        let plist = format!("{}/src/macos/Info.plist", env!("CARGO_MANIFEST_DIR"));
        println!("cargo:rerun-if-changed={plist}");
        println!("cargo:rustc-link-arg=-Wl,-sectcreate,__TEXT,__info_plist,{plist}");
        println!("cargo:rerun-if-changed=src/macos/permissions.m");
        cc::Build::new()
            .file(source)
            .file("src/macos/permissions.m")
            .file("src/push_to_talk/option_space.m")
            .flag("-fobjc-arc")
            .compile("voxital_paste");
        for framework in ["AVFoundation", "AppKit", "Carbon", "ApplicationServices"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
