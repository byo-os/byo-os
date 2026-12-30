"""Build a native example pack for one Linux toolkit. Run with --help for usage."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
APPS = ("calculator", "tally", "trails", "gallery")


def build(host, folder):
    # Cargo reports artifacts even on a warm build. Use the actual executable
    # paths so a custom target directory works without guessing its layout.
    args = [
        "cargo", "build", "--release", "--locked", "--message-format=json-render-diagnostics",
        "-p", f"byo-{host}", "--features", host, "--examples",
    ]
    result = subprocess.run(args, cwd=ROOT, stdout=subprocess.PIPE, check=True)
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if item["reason"] != "compiler-artifact":
            continue
        source = Path(item["manifest_path"]).parent
        if not source.is_relative_to(ROOT):
            for notice in source.iterdir():
                if notice.is_file() and notice.name.upper().startswith(("LICENSE", "COPYING", "COPYRIGHT", "NOTICE")):
                    dest = folder / "notices" / source.name / notice.name
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(notice, dest)
        if "example" in item["target"]["kind"] and item["executable"]:
            executable = Path(item["executable"])
            dest = folder / executable.name
            shutil.copyfile(executable, dest)
            dest.chmod(0o755)
    for app in APPS:
        if not (folder / f"{app}-{host}").is_file():
            raise RuntimeError(f"Missing {app}-{host}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", choices=("gtk", "qt"))
    parser.add_argument("--out", type=Path, default=ROOT / "target")
    args = parser.parse_args()
    if platform.system() != "Linux" or os.environ.get("CARGO_BUILD_TARGET"):
        parser.error("Use a native Linux build without CARGO_BUILD_TARGET")
    host = args.host
    args.out.mkdir(parents=True, exist_ok=True)
    name = f"byo-{host}-linux-{platform.machine()}"
    archive = args.out / f"{name}.tar.gz"
    with TemporaryDirectory(dir=args.out) as tmp:
        folder = Path(tmp) / name
        folder.mkdir()
        build(host, folder)
        for filename in ("LICENSE-MIT", "LICENSE-APACHE"):
            shutil.copyfile(ROOT / filename, folder / filename)
        instructions = (ROOT / "platforms" / host / "README.md").read_text()
        (folder / "README.md").write_text(f"""# BYO Linux examples

These executables include the BYO runtime. Install the toolkit libraries
and runtime modules described below. No Rust compiler or BYO desktop is
needed to run the examples. From this extracted directory run

```sh
./tally-{host}
./gallery-{host}
./calculator-{host} --web
./trails-{host} '--route=/ridge?tips=gear'
```

The --web flag requests fullscreen. Omit it for desktop windows.
Use `sha256sum -c SHA256SUMS` to check the files after extraction.

---

{instructions}""")
        with (folder / "SHA256SUMS").open("w") as sums:
            for path in sorted(folder.rglob("*")):
                if path.is_file() and path.name != "SHA256SUMS":
                    digest = hashlib.sha256(path.read_bytes()).hexdigest()
                    print(digest, path.relative_to(folder), sep="  ", file=sums)
        pack = Path(tmp) / archive.name
        with tarfile.open(pack, "w:gz") as output:
            output.add(folder, arcname=name)
        pack.replace(archive)
    print(archive)


if __name__ == "__main__":
    main()
