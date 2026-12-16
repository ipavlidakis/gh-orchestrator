use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=Mac/ProofPlatform.h");
    println!("cargo:rerun-if-changed=Mac/ProofPlatform.m");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("The fixture targets macOS on Apple Silicon and Intel"),
    };
    assert_eq!(env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos"));
    let object =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("ProofPlatform.o");
    let result = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-fobjc-arc",
            "-O2",
            "-mmacosx-version-min=15.0",
            "-arch",
            arch,
            "-c",
            "Mac/ProofPlatform.m",
            "-o",
        ])
        .arg(&object)
        .status()
        .expect("Launch the macOS SDK compiler");
    assert!(result.success(), "Compile the AppKit and WebKit adapter");
    println!("cargo:rustc-link-arg={}", object.display());
    for framework in ["AppKit", "WebKit"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
