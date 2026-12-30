"""Build the standalone demo with no external scripts or network requests."""
import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
from themes import compile_themes

parser = argparse.ArgumentParser()
parser.add_argument("app", nargs="?", choices=["tally", "calculator", "compact", "trails", "gallery", "filepad"], default="tally")
app = parser.parse_args().app
web = Path(__file__).resolve().parent
workspace = web.parents[1]
os.chdir(workspace)
target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
subprocess.run([
    "cargo", "build", "--locked", "--release", "-p", "byo-web",
    "--example", app, "--target", "wasm32-unknown-unknown",
], check=True)
wasm = target / f"wasm32-unknown-unknown/release/examples/{app}.wasm"
page = (web / f"examples/{app}.html").read_text()
styles = (web / "dom.css").read_text()
scripts = ["navigation.js", "services.js", "dom.js"]
if "data-theme=" in page:
    names, palettes = compile_themes(workspace / "assets/themes")
    styles += (web / "controls.css").read_text() + palettes
    scripts.insert(0, "theme.js")
    page = page.replace("/* DOM_JS */", "const themes = " + json.dumps(names).replace("<", r"\u003c") + ";\n/* DOM_JS */")
page = page.replace("/* DOM_CSS */", styles)
page = page.replace("/* DOM_JS */", "\n".join((web / script).read_text() for script in scripts))
page = page.replace("WASM_BASE64", base64.b64encode(wasm.read_bytes()).decode())
output = target / f"{app}.html"
output.write_text(page)
print(output)
