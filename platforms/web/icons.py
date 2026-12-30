"""Publish Nudge as static files. Resolve aliases here so hosts need no symlinks."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import shutil

web = Path(__file__).resolve().parent
source = web.parents[1] / "assets/nudge"
# The standalone controls and sample apps have a small built-in set. This
# list doesn't restrict which names can be looked up in a published set.
core = {
    "sf": set("chevron.left chevron.right chevron.down chevron.up sidebar.left star star.fill "
              "doc.on.doc doc.on.clipboard info.circle clock plus minus xmark ellipsis".split()),
    "fd": set("folder text-x-generic image-x-generic audio-x-generic video-x-generic".split()),
}


def publish(output, embedded):
    if not (source / "symbols/Nudge").is_dir():
        raise SystemExit("Run assets/nudge/fetch.sh first.")
    output.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source / "LICENSE", output / "LICENSE")
    if not embedded:
        shutil.copyfile(source / "symbols/Nudge/LICENSE.flag-icons", output / "LICENSE.flag-icons")
    bundled = {}
    for group, pattern in [
        ("Nudge/sf", "symbols/Nudge/64/*.png"),
        ("Nudge/fd", "icons/Nudge/64x64/*/*.png"),
        ("NudgeFlat/sf", "flat/symbols/NudgeFlat/scalable/*.svg"),
        ("NudgeFlat/fd", "flat/icons/NudgeFlat/scalable/*/*.svg"),
        ("NudgeMonochrome/sf", "flat/symbols/NudgeMonochrome/symbolic/*.svg"),
    ]:
        namespace = group.split("/")[1]
        directory = output / group
        index = {}
        if not embedded:
            directory.mkdir(parents=True, exist_ok=True)
        for path in sorted(source.glob(pattern)):
            if path.parent.name == "pictures" or path.stem in index:
                continue
            if embedded and path.stem not in core[namespace]:
                continue
            data = path.read_bytes()
            if embedded:
                mime = "png" if path.suffix == ".png" else "svg+xml"
                index[path.stem] = f"data:image/{mime};base64," + base64.b64encode(data).decode()
            else:
                name = hashlib.sha256(data).hexdigest()[:24] + path.suffix
                index[path.stem] = name
                if not (directory / name).exists():
                    (directory / name).write_bytes(data)
        if not index:
            raise SystemExit(f"Missing assets for {group}. Run assets/nudge/fetch.sh.")
        if embedded:
            bundled[group] = index
        else:
            (directory / "index.json").write_text(json.dumps(index, sort_keys=True))
        print(group, len(index))
    if embedded:
        (output / "core.json").write_text(json.dumps(bundled, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, nargs="?")
    parser.add_argument("--refresh-core", action="store_true", help="regenerate bundled control assets")
    args = parser.parse_args()
    if bool(args.directory) == args.refresh_core:
        parser.error("specify either a directory to publish or --refresh-core")
    publish(args.directory or web / "icons", args.refresh_core)
