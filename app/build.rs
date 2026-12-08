//! Embeds the cat icon and version info into rustpaw.exe when a resource compiler is available
//! (windres from MinGW for the GNU toolchain, rc.exe from the Windows SDK for MSVC). Without
//! one, the build still succeeds.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/rustpaw.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest.join("assets").join("rustpaw.ico");
    if !ico.exists() {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = out.join("rustpaw.rc");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let parts: Vec<&str> = version.split('.').collect();
    let v = format!("{},{},{},0", parts[0], parts.get(1).unwrap_or(&"0"), parts.get(2).unwrap_or(&"0"));
    let body = format!(
        "1 ICON \"{}\"\n\
1 VERSIONINFO FILEVERSION {v} PRODUCTVERSION {v}\n\
BEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n  BLOCK \"040904B0\"\n  BEGIN\n\
   VALUE \"FileDescription\", \"Rustpaw - Rusty the desktop cat\"\n\
   VALUE \"ProductName\", \"Rustpaw\"\n\
   VALUE \"FileVersion\", \"{version}\"\n\
   VALUE \"ProductVersion\", \"{version}\"\n\
   VALUE \"OriginalFilename\", \"rustpaw.exe\"\n\
  END\n END\n BLOCK \"VarFileInfo\"\n BEGIN\n  VALUE \"Translation\", 0x409, 1200\n END\nEND\n",
        ico.display().to_string().replace('\\', "/")
    );
    std::fs::write(&rc, body).unwrap();
    if target.contains("msvc") {
        if embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().is_err() {
            println!("cargo:warning=rc.exe not found; rustpaw.exe will use the default icon");
        }
        return;
    }
    let obj = out.join("rustpaw_res.o");
    let ok = Command::new("windres").arg("-i").arg(&rc).arg("-o").arg(&obj).arg("-O").arg("coff").status().map(|s| s.success()).unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    } else {
        println!("cargo:warning=windres not found; rustpaw.exe will use the default icon");
    }
}
