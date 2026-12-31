"""Typecheck the browser host and bundle it with a WASM app."""
import argparse
import base64
import html
import json
import os
from pathlib import Path
import subprocess
from classes import compile_classes
from themes import compile_themes

parser = argparse.ArgumentParser()
parser.add_argument("app", nargs="?", choices=["tally", "calculator", "compact", "trails", "gallery", "filepad", "characters"], default="tally")
parser.add_argument("--icon-base", help="HTTP(S) or relative directory published by icons.py")
args = parser.parse_args()
app = args.app
web = Path(__file__).resolve().parent
workspace = web.parents[1]
os.chdir(workspace)
target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
runtime = target / "web-runtime.js"
compiled = target / "web-host.js"
if not (web / "node_modules/typescript/bin/tsc").exists():
    raise SystemExit("Install TypeScript first with npm ci --prefix platforms/web")
subprocess.run(["node", web / "node_modules/typescript/bin/tsc", "--project", web,
                "--outFile", compiled], check=True)
notice = (web / "icons/LICENSE").read_text()
core = (web / "icons/core.json").read_text().replace("<", r"\u003c")
runtime.write_text(f"/* Nudge control icons\n{notice}*/\nconst bundledIcons = {core};\nconst compositorClasses = {json.dumps(compile_classes(workspace), separators=(',', ':'))};\n" + compiled.read_text())
subprocess.run([
    "cargo", "build", "--locked", "--release", "-p", "byo-web",
    "--example", app, "--target", "wasm32-unknown-unknown",
], check=True)
wasm = target / f"wasm32-unknown-unknown/release/examples/{app}.wasm"
page = (web / f"examples/{app}.html").read_text()
if args.icon_base:
    page = page.replace("<main ", f'<main data-icon-base="{html.escape(args.icon_base)}" ', 1)
if app == "characters":
    notice = (workspace / "services/characters/data/LICENSE.txt").read_text()
    page = page.replace("UNICODE_NOTICE", notice)
styles = (web / "dom.css").read_text()
if "data-theme=" in page:
    names, palettes = compile_themes(workspace / "assets/themes")
    styles += (web / "controls.css").read_text() + palettes
    page = page.replace("/* DOM_JS */", "const themes = " + json.dumps(names).replace("<", r"\u003c") + ";\n/* DOM_JS */")
page = page.replace("/* DOM_CSS */", styles)
page = page.replace("/* DOM_JS */", runtime.read_text())
page = page.replace("WASM_BASE64", base64.b64encode(wasm.read_bytes()).decode())
output = target / f"{app}.html"
output.write_text(page)
print(output)
