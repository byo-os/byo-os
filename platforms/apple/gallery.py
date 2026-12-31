"""Index only local captures. Pass --since UNIX_SECONDS to reject stale images."""
import argparse
from html import escape
from pathlib import Path
import plistlib
import struct

# The folders are those in README.md for the captures of check.py.
DEVICES = [("iPhone", "phone/ios-"), ("iPad", "pad/ios-"), ("macOS", "mac/mac-")]
OUT = Path("target/apple")
HEADER = """<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>BYO on Apple platforms</title>
<style>
:root{color-scheme:light dark;font:16px system-ui;--line:color-mix(in srgb,CanvasText 16%,transparent)}
body{margin:0 auto;padding:0 4vw;max-width:1500px}
header{position:sticky;top:0;background:Canvas;padding:1rem 0;border-bottom:1px solid var(--line);z-index:1}
h1{font-size:1.65rem;margin:.8em 0 .3em}h2{font-size:1.25rem;margin:0 0 1em}
p{max-width:78ch;line-height:1.5;margin:.4em 0}input,select{font:inherit;padding:.4em;max-width:100%}
header,form{display:flex;align-items:center;flex-wrap:wrap;gap:.8rem}
section{scroll-margin-top:6em;padding:1.5rem 0;border-bottom:1px solid var(--line)}
aside{font-size:.9rem;opacity:.72}figure{margin:0;min-width:0}
article{display:grid;grid-template-columns:1fr 1.5fr 2.35fr;gap:1.2rem}
figcaption{font-size:.9rem;font-weight:500;margin:0 0 .5em}
img{display:block;width:100%;height:auto;max-height:72vh;object-fit:contain;object-position:top left}
a{color:inherit}small{font-weight:400;opacity:.68}output{margin-left:auto;font-variant-numeric:tabular-nums}
body.single article{grid-template-columns:1fr}body.single img{width:auto;max-width:100%;max-height:78vh}
@media(max-width:670px){article{grid-template-columns:1fr 1.5fr}figure:last-child{grid-column:1/-1}header{position:static}}
</style>
<h1>BYO on Apple platforms</h1>
<p>Choose an image for full resolution. These are launch captures. They do not verify workflows or service availability.</p>
<aside>iPhone and iPad use simulators. macOS renders offscreen with a temporary home and can omit the title bar, sheets and glass effects. Some apps may still be loading. The macOS camera uses a test pattern.</aside>
<header><form onsubmit="return false">
<input type="search" id="query" placeholder="Filter apps" aria-label="Filter apps">
<select id="device" aria-label="Device"><option value="">All devices</option><option>iPhone</option><option>iPad</option><option>macOS</option></select>
<label><input type="checkbox" id="missing"> Missing captures</label>
</form><output id="total"></output></header><main>
"""
FOOTER = """</main><script>
const form=document.querySelector('form');
function refresh(){
  let count=0;
  const term=form.query.value.toLowerCase().trim(), device=form.device.value;
  document.body.classList.toggle('single', Boolean(device));
  for(const section of document.querySelectorAll('section')){
    let missing=false;
    for(const image of section.querySelectorAll('figure')){
      image.hidden=Boolean(device && image.dataset.device!==device);
      if(!image.hidden && image.dataset.missing) missing=true;
    }
    section.hidden=(!missing && form.missing.checked)||!section.querySelector('h2').textContent.toLowerCase().includes(term);
    if(!section.hidden) count++;
  }
  document.querySelector('output').value=count+(count===1?' app':' apps');
}
form.addEventListener('input',refresh);refresh();
</script></html>"""


def png(path, since):
    if not path.is_file() or path.stat().st_mtime < since:
        return None
    with path.open("rb") as file:
        header = file.read(24)
        if len(header) < 24 or header[:8] != b"\x89PNG\r\n\x1a\n":
            return None
        file.seek(-12, 2)
        if file.read()[4:8] != b"IEND":
            return None
    width, height = struct.unpack(">II", header[16:])
    return (width, height) if width and height else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--since", type=int, default=0)
    args = parser.parse_args()
    catalog = {}
    info = OUT / "macosx/BYOHost.framework/Resources/Info.plist"
    if info.exists():
        catalog = plistlib.loads(info.read_bytes()).get("Applications", {})
    parts = [HEADER]
    missing = []
    apps = sorted(path.parent.name for path in Path("apps").glob("*/Cargo.toml"))
    for app in apps:
        title = catalog.get(app, {}).get("Name") or app.replace("-", " ").title()
        parts.append(f'<section id="{escape(app)}"><h2>{escape(title)} <small>{escape(app)}</small></h2><article>')
        for device, prefix in DEVICES:
            file = OUT / f"{prefix}{app}.png"
            size = png(file, args.since)
            attr = "" if size else ' data-missing="yes"'
            parts.append(f'<figure data-device="{device}"{attr}><figcaption>{device}</figcaption>')
            if size:
                width, height = size
                name = escape(f"{prefix}{app}.png")
                parts.append(f'<a href="{name}"><img loading="lazy" decoding="async" src="{name}" width="{width}" height="{height}" alt="{escape(title)} on {device}"></a>')
            else:
                missing.append(file.name)
                parts.append("<p>No current capture</p>")
            parts.append("</figure>")
        parts.append("</article></section>")
    parts.append(FOOTER)
    OUT.mkdir(exist_ok=True, parents=True)
    (OUT / "screens.html").write_text("\n".join(parts), encoding="utf-8")
    total = len(apps) * len(DEVICES)
    print(f"{total-len(missing)}/{total} captures for {len(apps)} apps")
    if missing:
        print("Missing or stale", *missing)
        raise SystemExit(1)


if __name__ == "__main__":
    main()
