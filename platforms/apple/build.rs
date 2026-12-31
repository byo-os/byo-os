//! Has `build.sh` make a library of what is in Swift, and says what it needs.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

const FOLDERS: [&str; 5] = ["Engine", "Drawing", "Widgets", "Mac", "Phone"];

fn var(name: &str) -> String {
    env::var(name).unwrap_or_default()
}

fn output(program: &str, args: &[&str]) -> String {
    let done = Command::new(program).args(args).output();
    let done = done.unwrap_or_else(|e| panic!("{program} is needed, which is part of Xcode: {e}"));
    let error = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{program} {args:?} failed: {error}");
    String::from_utf8_lossy(&done.stdout).trim().to_owned()
}

fn main() {
    for file in [
        "build.rs",
        "build.sh",
        "App.swift",
        "Host.h",
        "../engine-c/byo_engine.h",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    for folder in FOLDERS {
        println!("cargo:rerun-if-changed={folder}");
    }
    // These are the names of its SDKs, and of the folders with what Swift needs.
    let (kind, sdk) = match (
        var("CARGO_CFG_TARGET_OS").as_str(),
        var("CARGO_CFG_TARGET_ABI").as_str(),
    ) {
        ("macos", _) => ("macos", "macosx"),
        ("ios", "sim") => ("ios-simulator", "iphonesimulator"),
        ("ios", _) => ("ios", "iphoneos"),
        _ => return,
    };
    let arch = match var("CARGO_CFG_TARGET_ARCH").as_str() {
        "aarch64" => "arm64",
        _ => "x86_64",
    };
    let out = PathBuf::from(var("OUT_DIR"));
    let folder = PathBuf::from(var("CARGO_MANIFEST_DIR"));
    fs::create_dir_all(&out).expect("can’t make OUT_DIR");
    let done = Command::new("sh")
        .arg(folder.join("build.sh"))
        .arg(kind)
        .arg(out.join("libbyo_host.a"))
        .arg(arch)
        .arg(if var("OPT_LEVEL") == "0" {
            "debug"
        } else {
            "release"
        })
        .status()
        .expect("can’t run build.sh");
    assert!(done.success(), "build.sh failed: {done}");

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=byo_host");
    // Swift says in its code which libraries and frameworks it needs, but not where they are.
    let system = output("xcrun", &["--sdk", sdk, "--show-sdk-path"]);
    println!("cargo:rustc-link-search=native={system}/usr/lib/swift");
    let swiftc = PathBuf::from(output("xcrun", &["--sdk", sdk, "--find", "swiftc"]));
    if let Some(tools) = swiftc.parent().and_then(|bin| bin.parent()) {
        println!(
            "cargo:rustc-link-search=native={}/lib/swift/{sdk}",
            tools.display()
        );
    }
    // `if #available` calls something in what comes with clang, which rustc doesn't link.
    let clang = output("xcrun", &["--sdk", sdk, "clang", "--print-runtime-dir"]);
    println!("cargo:rustc-link-search=native={clang}");
    let runtime = match kind {
        "macos" => "osx",
        "ios" => "ios",
        _ => "iossim",
    };
    println!("cargo:rustc-link-lib=clang_rt.{runtime}");
}
