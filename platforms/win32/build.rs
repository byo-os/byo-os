// Apply visual styles to the example binaries only. Embedders own their manifest.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        let manifest =
            PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("app.manifest");
        println!("cargo:rustc-link-arg-examples=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-examples=/MANIFESTINPUT:{}",
            manifest.display()
        );
    } else {
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        let rc = out.join("app.rc");
        std::fs::write(&rc, "1 24 \"app.manifest\"\n").unwrap();
        let object = out.join("manifest.o");
        let tool = env::var_os("WINDRES").unwrap_or_else(|| {
            if cfg!(windows) {
                "windres"
            } else {
                "x86_64-w64-mingw32-windres"
            }
            .into()
        });
        let status = Command::new(tool)
            .arg(&rc)
            .args(["-O", "coff", "-o"])
            .arg(&object)
            .status()
            .expect("MinGW windres");
        assert!(status.success(), "windres failed");
        println!("cargo:rustc-link-arg-examples={}", object.display());
    }
}
