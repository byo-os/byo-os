"""Build desktop binaries as isolated WASIX processes and a shared web host."""
import argparse
import html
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
from themes import compile_themes
from icons import publish
from catalog import entry, index, limits, providers

target = root / os.environ.get("CARGO_TARGET_DIR", "target")
site = target / "web-wasix"
daemons = {
    "agenda": "calendar",
    "reminders": "calendar",
    "contacts": "contacts",
    "preferences": "settings",
    "config-editor": "settings",
    "font-book": "fonts",
    "clipboard-history": "clipboard",
    "lexicon": "dictionary",
}
packages = {
    path.parent.name: tomllib.loads(path.read_text())["package"]["name"]
    for path in sorted((root / "apps").glob("*/Cargo.toml"))
}


def host():
    sdk = web / "node_modules/@wasmer/sdk"
    if not sdk.exists():
        raise SystemExit("Run npm ci --prefix platforms/web first")
    site.mkdir(parents=True, exist_ok=True)
    (site / "apps").mkdir(exist_ok=True)
    for folder in ("dist", "pkg"):
        shutil.copytree(sdk / folder, site / "sdk" / folder, dirs_exist_ok=True,
                        ignore=shutil.ignore_patterns("*.map", "*.d.ts"))
    shutil.copyfile(sdk / "LICENSE", site / "sdk/LICENSE")
    for project, flag, file in [(web, "--outFile", site / "runtime.js"), (here, "--outDir", site)]:
        subprocess.run(["node", web / "node_modules/typescript/bin/tsc", "-p", project, flag, file], check=True)
    # Only pages with editable rich text load this bundle.
    modules = web / "node_modules"
    licenses = [p / "LICENSE" for p in sorted(modules.glob("prosemirror-*"))]
    licenses.extend(modules / name / "LICENSE" for name in ("orderedmap", "rope-sequence", "w3c-keyname"))
    (site / "rich.LICENSE.txt").write_text("\n".join(f"{p.parent.name}\n{p.read_text()}" for p in licenses))
    subprocess.run(["node", "-e", """require('esbuild').buildSync({
        entryPoints:['wasix/rich.ts'],bundle:true,minify:true,outfile:process.argv[1],
        banner:{js:'/*! ProseMirror and dependencies: see rich.LICENSE.txt */'}
    })""", site / "rich.js"], cwd=web, check=True)
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "byo-web",
                    "--target", "wasm32-unknown-unknown", "--example", "pipe"], check=True)
    shutil.copyfile(target / "wasm32-unknown-unknown/release/examples/pipe.wasm", site / "pipe.wasm")
    names, palettes = compile_themes(root / "assets/themes")
    css = (web / "dom.css").read_text() + (web / "controls.css").read_text() + palettes
    (site / "host.css").write_text(css)
    core = (web / "icons/core.json").read_text()
    notice = (web / "icons/LICENSE").read_text()
    (site / "assets.js").write_text(f"/* Nudge control icons\n{notice}*/\nconst bundledIcons = {core};\nconst compositorClasses = {json.dumps(compile_classes(root), separators=(',', ':'))};\nconst themes = {json.dumps(names)};\n")


def page(name, icon_base):
    example = {"character-map":"characters","calculator":"calculator"}.get(name)
    if example:
        source = (web / f"examples/{example}.html").read_text().split('<script type="module">')[0]
        if example == "characters":
            source = source.replace("UNICODE_NOTICE", (root / "services/characters/data/LICENSE.txt").read_text())
        source = source.replace("/* DOM_CSS */","")
    else:
        title = name.replace("-", " ").title()
        source = f'''<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · BYO/OS</title>
<main aria-label="{title}" data-theme="standard" data-screen="web" data-allow-files data-allow-clipboard></main>
'''
    if name in ("notes", "editor", "mail"):
        source += '<script src="rich.js"></script>\n'
    if name in daemons:
        source = source.replace("<main ", f'<main data-daemon="{daemons[name]}" ')
    # Only HTTP and HTTPS, in a tab of its own, and only if someone has just pressed something
    source = source.replace("<main ", "<main data-allow-links ")
    source = source.replace("<title>",'<link rel="stylesheet" href="host.css">\n<title>')
    base = f' data-icon-base="{html.escape(icon_base)}"' if icon_base else ""
    source = source.replace("<main ",f'<main data-app="{name}"{base} ')
    note = providers.get(name, limits.get(name, ""))
    bar = '<header class="wasix-bar"><a href="./">Applications</a>' + html.escape(note) + '</header>'
    source = source.replace('<main ',bar+'<main ',1)
    (site / f"{name}.html").write_text(source + '''<script type="importmap">{"imports":{"@wasmer/sdk":"./sdk/dist/index.js"}}</script>
<script src="assets.js"></script>
<script src="runtime.js"></script>
<script type="module" src="host.js"></script>
</html>
''')


def glossary():
    """Write a small dictd dictionary. Offsets are byte counts in base 64."""
    digits = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

    def number(n):
        return (number(n // 64) if n >= 64 else "") + digits[n % 64]

    data, index = bytearray(), []
    for word, definition in sorted(json.loads((here / "glossary.json").read_text()).items()):
        text = definition.encode()
        index.append(f"{word}\t{number(len(data))}\t{number(len(text))}\n")
        data.extend(text)
    (site / "computing.dict").write_bytes(data)
    (site / "computing.index").write_text("".join(index))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apps", nargs="*", help="directory names under apps/")
    parser.add_argument("--all", action="store_true")
    parser.add_argument("--host-only", action="store_true")
    icons = parser.add_mutually_exclusive_group()
    icons.add_argument("--icon-base", help="Publish pages using a custom icon directory")
    icons.add_argument("--bundle-icons", action="store_true", help="Include the local Nudge sets")
    args = parser.parse_args()
    os.chdir(root)
    names = list(packages) if args.all else args.apps or ["calculator"]
    if set(names) - packages.keys():
        parser.error("Unknown apps: " + ", ".join(sorted(set(names) - packages.keys())))
    host()
    if args.bundle_icons:
        publish(site / "icons", False)
        args.icon_base = "./icons"
    if any(daemons.get(n) == "settings" for n in names):
        themes = {p.stem: p.read_text() for p in sorted((root / "assets/themes").glob("*.toml"))}
        (site / "themes.json").write_text(json.dumps(themes))
    if "lexicon" in names:
        glossary()
    if "help" in names:
        guides = {p.parent.name: p.read_text() for p in sorted((root / "apps").glob("*/HELP.md"))}
        guides.update({p.stem: p.read_text() for p in sorted((root / "apps/help/pages").glob("*.md"))})
        (site / "help.json").write_text(json.dumps(guides))
    if "licenses" in names and (not args.host_only or not (site / "licenses.json").exists()):
        subprocess.run(["cargo", "build", "--locked", "-p", "byo-licenses",
                        "--bin", "byo-licenses-collect"], check=True)
        rustc = subprocess.check_output(
            ["rustup", "which", "--toolchain", "wasix", "rustc"], text=True
        ).strip()
        collector = "byo-licenses-collect.exe" if os.name == "nt" else "byo-licenses-collect"
        subprocess.run(
            [target / "debug" / collector, "--root", root, "--target", "wasm32-wasmer-wasi",
             site / "licenses.json"],
            env={**os.environ, "RUSTC": rustc}, check=True,
        )
    logs = target / "wasix-logs"
    logs.mkdir(exist_ok=True)
    results = {}
    flags = "CARGO_TARGET_WASM32_WASMER_WASI_RUSTFLAGS"
    os.environ[flags] = os.environ.get(flags, "") + ' --cfg getrandom_backend="custom"'

    def build(pkg, destination):
        binary = target / f"wasm32-wasmer-wasi/release/{pkg}.wasm"
        if not args.host_only:
            print(f"Building {pkg}", flush=True)
            log = logs / f"{pkg}.log"
            with log.open("w") as stream:
                proc = subprocess.run(
                    ["cargo", "+wasix", "build", "--target", "wasm32-wasmer-wasi",
                     "--locked", "--release", "-p", pkg, "--bin", pkg],
                    stdout=stream, stderr=subprocess.STDOUT,
                )
            if proc.returncode or not binary.exists():
                print(f"Failed to build {pkg}. See {log}", file=sys.stderr)
                destination.unlink(missing_ok=True)
                return False
            shutil.copyfile(binary, destination)
        return destination.exists()

    services = site / "services"
    services.mkdir(exist_ok=True)
    needed = {daemons[n] for n in names if n in daemons}
    ready = {d: build("byo-" + d, services / f"{d}.wasm") for d in sorted(needed)}
    for name in names:
        daemon = daemons.get(name)
        results[name] = (not daemon or ready[daemon]) and build(packages[name], site / "apps" / f"{name}.wasm")
        if not results[name]:
            (site / f"{name}.html").unlink(missing_ok=True)
            continue
        page(name, args.icon_base)
    (logs / "build.json").write_text(json.dumps(results, indent=2) + "\n")
    available = [name for name, built in results.items() if built]
    (site / "applications.json").write_text(json.dumps([entry(name) for name in available]))
    (site / "index.html").write_text(index(results))
    print(site, sum(results.values()), "apps exported")
    if not all(results.values()):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
