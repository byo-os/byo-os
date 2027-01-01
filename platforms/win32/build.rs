//! Puts the manifest into the program, which visual styles and sharp windows need. With mingw, `windres` does it, also on
//! other systems. The host for WinUI uses this file, too, with a manifest of its own.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

fn var(name: &str) -> String {
    env::var(name).unwrap_or_default()
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if var("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    let manifest = PathBuf::from(var("CARGO_MANIFEST_DIR")).join("app.manifest");
    if var("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        return;
    }
    let out = PathBuf::from(var("OUT_DIR"));
    let (script, object) = (out.join("app.rc"), out.join("manifest.o"));
    // 24 is what Windows calls a manifest.
    let path = manifest.display().to_string().replace('\\', "/");
    fs::write(&script, format!("1 24 \"{path}\"\n")).expect("can’t write app.rc");
    let tool = env::var("WINDRES").unwrap_or_else(|_| match cfg!(windows) {
        true => "windres".to_owned(),
        false => format!("{}-w64-mingw32-windres", var("CARGO_CFG_TARGET_ARCH")),
    });
    let done = Command::new(&tool)
        .arg(&script)
        .args(["-O", "coff", "-o"])
        .arg(&object)
        .status();
    match done {
        Ok(status) if status.success() => {}
        Ok(status) => panic!("{tool} failed: {status}"),
        Err(e) => panic!("{tool} is needed, which is part of MinGW, or set WINDRES: {e}"),
    }
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
