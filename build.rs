fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=src/macos/media.m");
        cc::Build::new()
            .file("src/macos/media.m")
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
}
