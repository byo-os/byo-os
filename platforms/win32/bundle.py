"""Package the x64 MinGW examples, including licenses and integrity checks."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import zipfile

ROOT = Path(__file__).resolve().parents[2]
TARGET = "x86_64-pc-windows-gnu"


def main():
    os.chdir(ROOT)
    build = subprocess.run([
        "cargo", "build", "--locked", "--release", "--target", TARGET,
        "-p", "byo-win32", "--examples", "--message-format=json-render-diagnostics",
    ], stdout=subprocess.PIPE, check=True)
    tests = subprocess.run([
        "cargo", "test", "--locked", "--release", "--target", TARGET,
        "-p", "byo-win32", "--lib", "--no-run", "--message-format=json-render-diagnostics",
    ], stdout=subprocess.PIPE, check=True)
    files = {name: ROOT / name for name in ("LICENSE-MIT", "LICENSE-APACHE")}
    files["README.md"] = Path(__file__).with_name("README.md")
    for line in (build.stdout + tests.stdout).splitlines():
        item = json.loads(line)
        if item["reason"] != "compiler-artifact":
            continue
        if "example" in item["target"]["kind"] and item["executable"]:
            exe = Path(item["executable"])
            files[exe.name] = exe
        if item["profile"]["test"] and item["executable"] and item["target"]["name"] == "byo_win32":
            files["check-win32.exe"] = Path(item["executable"])
        source = Path(item["manifest_path"]).parent
        if not source.is_relative_to(ROOT):
            for path in source.iterdir():
                if path.is_file() and path.name.upper().startswith(("LICENSE", "NOTICE", "COPYING", "COPYRIGHT")):
                    files[f"notices/{source.name}/{path.name}"] = path
    for name in ("gallery", "calculator", "tally", "trails", "lines", "check"):
        if f"{name}-win32.exe" not in files:
            raise RuntimeError(f"Missing {name}")
    archive = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "byo-win32-x64.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as output:
        checksums = []
        for name, path in sorted(files.items()):
            data = path.read_bytes()
            output.writestr(name, data)
            checksums.append(f"{hashlib.sha256(data).hexdigest()}  {name}\n")
        output.writestr("SHA256SUMS", "".join(checksums))
    print(archive)


if __name__ == "__main__":
    main()
