"""Make the files of the page, which are the same for every app. `byo-native build web <app>` puts the app next to them."""
import json
from pathlib import Path
import shutil
import subprocess
import sys

here = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
from names import compile_classes, compile_icons  # noqa: E402

root = here.parents[1]


def main():
    if len(sys.argv) != 2:
        raise SystemExit("Say in which folder they belong.")
    output = Path(sys.argv[1]).resolve()
    modules = here / "node_modules"
    sdk = modules / "@wasmer/sdk"
    if not sdk.is_dir():
        raise SystemExit("Run “npm ci --prefix platforms/web” first.")
    # Nothing of an older version stays.
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    tsc = ["node", modules / "typescript/bin/tsc"]
    subprocess.run([*tsc, "-p", here / "tsconfig.json", "--outFile", output / "compositor.js"], check=True)
    subprocess.run([*tsc, "-p", here / "tsconfig.start.json", "--outDir", output / "modules"], check=True)
    shutil.move(output / "modules/start.js", output / "start.js")
    shutil.rmtree(output / "modules")
    for name in ("index.html", "page.css"):
        shutil.copyfile(here / name, output / name)
    for folder in ("dist", "pkg"):
        shutil.copytree(sdk / folder, output / "sdk" / folder, ignore=shutil.ignore_patterns("*.map", "*.d.ts"))
    shutil.copyfile(sdk / "LICENSE", output / "sdk/LICENSE")
    names = {"compositorClasses": compile_classes(root), "iconNames": compile_icons(root)}
    lines = [f"const {name} = {json.dumps(value, separators=(',', ':'))};\n" for name, value in names.items()]
    (output / "names.js").write_text("".join(lines))


if __name__ == "__main__":
    main()
