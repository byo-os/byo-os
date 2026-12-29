"""Build the standalone Tally demo with no external scripts or network requests."""
import base64
import os
from pathlib import Path
import subprocess

web = Path(__file__).resolve().parent
workspace = web.parents[1]
os.chdir(workspace)
target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
subprocess.run([
    "cargo", "build", "--locked", "--release", "-p", "byo-web",
    "--example", "tally", "--target", "wasm32-unknown-unknown",
], check=True)
wasm = target / "wasm32-unknown-unknown/release/examples/tally.wasm"
page = (web / "examples/tally.html").read_text()
page = page.replace("/* DOM_CSS */", (web / "dom.css").read_text())
page = page.replace("/* DOM_JS */", (web / "dom.js").read_text())
page = page.replace("WASM_BASE64", base64.b64encode(wasm.read_bytes()).decode())
output = target / "tally.html"
output.write_text(page)
print(output)
