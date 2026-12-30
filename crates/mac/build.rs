fn main() {
    // The shared sources find development models and test fixtures from the repository root.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    println!("cargo:rustc-env=CARGO_MANIFEST_DIR={}", root.display());
    #[cfg(target_os = "macos")]
    media();
}

#[cfg(target_os = "macos")]
fn media() {
    println!("cargo:rerun-if-changed=../../src/macos/media.m");
    cc::Build::new()
        .file("../../src/macos/media.m")
        .flag("-fobjc-arc")
        .compile("studypal_media");
    for framework in [
        "AppKit",
        "AVFoundation",
        "CoreMedia",
        "CoreVideo",
        "PDFKit",
        "CoreGraphics",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
