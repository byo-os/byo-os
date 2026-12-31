"""Build the orchestrator, our daemons and an app for WASIX, and the page that is their compositor."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib

here = Path(__file__).resolve().parent
web = here.parent
root = web.parents[1]
sys.path.insert(0, str(web))
from classes import compile_classes
from icons import publish

target = root / os.environ.get("CARGO_TARGET_DIR", "target")
site = target / "web-desktop"
# In the order in which they start. All else that is in system.toml isn't there.
daemons = ["controls", "text", "windows", "popups"]


def config(app):
    """What each of them may do is as on a computer."""
    boot = tomllib.loads((root / "system/boot/system.toml").read_text())["process"]
    known = {p["name"]: p for p in boot}
    # The page has text fields of its own.
    commands = {"compositor": "-", "text": "text --native-text"}
    lines = []
    for name in ["compositor", *daemons]:
        keep = {k: known.get(name, {}).get(k) for k in ("rules", "profile")}
        if name == "compositor":
            # There are no settings here. Whether it is dark is up to the browser.
            keep["rules"] = [*(keep["rules"] or []), "allow make appearance"]
        command = commands.get(name, name)
        lines += ["[[process]]", f"name = {json.dumps(name)}", f"command = {json.dumps(command)}"]
        lines += [f"{k} = {json.dumps(v)}" for k, v in keep.items() if v]
    lines += ["[[process]]", f'name = "app-{app}"', f"command = {json.dumps(app)}", "essential = true"]
    return "\n".join(lines) + "\n"


def page(app):
    title = app.replace("-", " ").title()
    return f'''<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · BYO/OS</title>
<link rel="stylesheet" href="desktop.css">
<main id="desktop" data-app="{app}" data-screen="desktop" data-icon-base="./icons"></main>
<script type="importmap">{{"imports":{{"@wasmer/sdk":"./sdk/dist/index.js"}}}}</script>
<script src="assets.js"></script>
<script src="compositor.js"></script>
<script type="module" src="start.js"></script>
</html>
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apps", nargs="*", default=["calculator"], help="directory names under apps/")
    parser.add_argument("--page-only", action="store_true", help="Don't build the programs again")
    args = parser.parse_args()
    os.chdir(root)
    (site / "bin").mkdir(parents=True, exist_ok=True)
    sdk = web / "node_modules/@wasmer/sdk"
    if not sdk.exists():
        raise SystemExit("Run npm ci --prefix platforms/web first")
    for folder in ("dist", "pkg"):
        shutil.copytree(sdk / folder, site / "sdk" / folder, dirs_exist_ok=True,
                        ignore=shutil.ignore_patterns("*.map", "*.d.ts"))
    shutil.copyfile(sdk / "LICENSE", site / "sdk/LICENSE")
    tsc = ["node", web / "node_modules/typescript/bin/tsc"]
    subprocess.run([*tsc, "-p", here / "tsconfig.json", "--outFile", site / "compositor.js"], check=True)
    subprocess.run([*tsc, "-p", here / "tsconfig.start.json", "--outDir", site / "modules"], check=True)
    shutil.copyfile(next((site / "modules").rglob("start.js")), site / "start.js")
    shutil.copyfile(here / "desktop.css", site / "desktop.css")
    for font in ("Inter.ttf", "Inter-Italic.ttf"):
        shutil.copyfile(root / "assets/fonts" / font, site / font)
    notice = (web / "icons/LICENSE").read_text()
    classes = json.dumps(compile_classes(root), separators=(",", ":"))
    core = (web / "icons/core.json").read_text()
    (site / "assets.js").write_text(
        f"/* Nudge control icons\n{notice}*/\nconst bundledIcons = {core};\nconst compositorClasses = {classes};\n")

    names = ["orchestrator", *daemons]
    if not args.page_only:
        flags = "CARGO_TARGET_WASM32_WASMER_WASI_RUSTFLAGS"
        os.environ[flags] = os.environ.get(flags, "") + ' --cfg getrandom_backend="custom"'
        packages = {n: f"byo-{n}" for n in names}
        for app in args.apps:
            packages[app] = tomllib.loads((root / f"apps/{app}/Cargo.toml").read_text())["package"]["name"]
        for name, package in packages.items():
            subprocess.run(["cargo", "+wasix", "build", "--locked", "--release", "--target", "wasm32-wasmer-wasi",
                            "-p", package, "--bin", package], check=True)
            shutil.copyfile(target / f"wasm32-wasmer-wasi/release/{package}.wasm", site / f"bin/{name}.wasm")
        subprocess.run(["cargo", "build", "--locked", "--release", "-p", "byo-web",
                        "--target", "wasm32-unknown-unknown", "--example", "pipe"], check=True)
        shutil.copyfile(target / "wasm32-unknown-unknown/release/examples/pipe.wasm", site / "bin/icons.wasm")
    if not (site / "icons").is_dir():
        publish(site / "icons", False)
    (site / "programs.json").write_text(json.dumps({"programs": names, "icons": "bin/icons.wasm"}))
    for app in args.apps:
        (site / f"{app}.toml").write_text(config(app))
        (site / f"{app}.html").write_text(page(app))
    print(site)


if __name__ == "__main__":
    main()
