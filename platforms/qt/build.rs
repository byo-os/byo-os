//! Keep the Qt SDK optional. Build a small QObject adapter with the host toolchain.
use std::{env, path::PathBuf, process::Command};

fn run(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(
        output.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn main() {
    if env::var_os("CARGO_FEATURE_QT").is_none() {
        return;
    }
    println!("cargo:rerun-if-changed=src/host.cpp");
    println!("cargo:rerun-if-changed=../native/byo.h");
    for key in [
        "CXX",
        "QT_MOC",
        "AR",
        "PKG_CONFIG_PATH",
        "PKG_CONFIG_SYSROOT_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let moc = env::var_os("QT_MOC").map(PathBuf::from).unwrap_or_else(|| {
        let dir = run(Command::new("pkg-config").args(["--variable=libexecdir", "Qt6Core"]));
        PathBuf::from(dir).join("moc")
    });
    let flags = |arg| run(Command::new("pkg-config").args([arg, "Qt6Gui", "Qt6Qml"]));
    let obj = out.join("host.o");
    run(Command::new(moc)
        .args(["src/host.cpp", "-o"])
        .arg(out.join("host.moc")));
    run(
        Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
            .args(["-std=c++17", "-fPIC", "-O2", "-I"])
            .arg(&out)
            .args(flags("--cflags").split_whitespace())
            .args(["-c", "src/host.cpp", "-o"])
            .arg(&obj),
    );
    run(
        Command::new(env::var_os("AR").unwrap_or_else(|| "ar".into()))
            .arg("crs")
            .arg(out.join("libbyo_qt_host.a"))
            .arg(obj),
    );
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=byo_qt_host");
    for flag in flags("--libs").split_whitespace() {
        if let Some(dir) = flag.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={dir}");
        } else if let Some(lib) = flag.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
    println!("cargo:rustc-link-lib=stdc++");
}
