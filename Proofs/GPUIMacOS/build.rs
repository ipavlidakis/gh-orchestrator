use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=GHO_PROOF_SHARED_DIR");
    let shared = env::var_os("GHO_PROOF_SHARED_DIR")
        .map_or_else(|| PathBuf::from("../RuneMacOS"), PathBuf::from);
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("The fixture targets macOS on Apple Silicon and Intel"),
    };
    assert_eq!(env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let header = shared.join("Mac/ProofPlatform.h");
    println!("cargo:rerun-if-changed={}", header.display());
    for (name, source) in [
        ("ProofPlatform", shared.join("Mac/ProofPlatform.m")),
        ("GPUIPlatform", PathBuf::from("Mac/GPUIPlatform.m")),
    ] {
        println!("cargo:rerun-if-changed={}", source.display());
        let object = out.join(format!("{name}.o"));
        let status = Command::new("xcrun")
            .args([
                "--sdk",
                "macosx",
                "clang",
                "-fobjc-arc",
                "-O2",
                "-mmacosx-version-min=15.0",
                "-arch",
                arch,
                "-I",
            ])
            .arg(shared.join("Mac"))
            .arg("-c")
            .arg(&source)
            .arg("-o")
            .arg(&object)
            .status()
            .expect("Launch the macOS SDK compiler");
        assert!(status.success(), "Compile {}", source.display());
        println!("cargo:rustc-link-arg={}", object.display());
    }
    for framework in ["AppKit", "Metal", "QuartzCore", "WebKit"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
