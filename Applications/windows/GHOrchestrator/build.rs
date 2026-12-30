//! Gives the Windows program file its icon and version.

use std::{env, fs, path::PathBuf};

/// The PNGs of the app icon, by their size in pixels.
const ICONS: [(u32, &str); 5] = [
    (16, "icon_16x16.png"),
    (32, "icon_16x16@2x.png"),
    (64, "icon_32x32@2x.png"),
    (128, "icon_128x128.png"),
    (256, "icon_128x128@2x.png"),
];

fn main() {
    println!("cargo:rerun-if-env-changed=GHO_VERSION");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("GHOrchestrator.ico"), icon()).expect("the icon");
    let version = env::var("GHO_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let script = out.join("GHOrchestrator.rc");
    fs::write(&script, resources(&version)).expect("the resource script");
    // The resource compiler is part of the Windows SDK.
    #[cfg(windows)]
    embed_resource::compile(script, embed_resource::NONE)
        .manifest_required()
        .expect("the icon and version resources");
}

/// An icon file that holds the PNGs as they are.
fn icon() -> Vec<u8> {
    let folder = PathBuf::from("../../../App/Resources/Assets.xcassets/AppIcon.appiconset");
    let images = ICONS.map(|(size, name)| {
        let path = folder.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        (size, fs::read(path).expect("a PNG of the app icon"))
    });
    let mut file = [0u16, 1, images.len() as u16]
        .map(u16::to_le_bytes)
        .concat();
    let mut offset = file.len() + 16 * images.len();
    for (size, image) in &images {
        // A width or height of 0 stands for 256.
        let side = (size % 256) as u8;
        file.extend([side, side, 0, 0]);
        file.extend([1u16, 32].map(u16::to_le_bytes).concat());
        file.extend((image.len() as u32).to_le_bytes());
        file.extend((offset as u32).to_le_bytes());
        offset += image.len();
    }
    for (_, image) in images {
        file.extend(image);
    }
    file
}

/// GPUI takes the icon with the ID 1 for its windows.
fn resources(version: &str) -> String {
    let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0u16));
    let [major, minor, patch] = [(); 3].map(|()| parts.next().unwrap_or(0));
    format!(
        r#"1 ICON "GHOrchestrator.ico"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "GHOrchestrator"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "GHOrchestrator"
      VALUE "OriginalFilename", "GHOrchestrator.exe"
      VALUE "ProductName", "GHOrchestrator (preview)"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}
