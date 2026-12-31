"""Read what names stand for from our Rust code, the only place that says it: classes, and some names of icons."""
import re
from pathlib import Path


def compile_classes(root: Path):
    style = root / "system/compositor/src/style"
    skins = {}
    for name, value in re.findall(r'\(\s*"([a-z0-9-]+)",\s*"((?:[^"\\]|\\.)*)",?\s*\)',
                                  (style / "skins.rs").read_text().split("static ALL")[0], re.S):
        value = " ".join(re.sub(r"\\\n\s*", "", value).split())
        if value:
            skins[name] = value
    colors = {}
    pattern = (r'\("([a-z]+)", (\d+)\) => Some\(Color::srgba_u8\('
               r'0x([0-9a-f]{2}), 0x([0-9a-f]{2}), 0x([0-9a-f]{2}), 255\)\)')
    for family, shade, *parts in re.findall(pattern, (style / "palette.rs").read_text()):
        colors[f"{family}-{shade}"] = "#" + "".join(parts)
    theme = (style / "theme.rs").read_text()

    def lengths(constant):
        body = theme.split(f"const {constant}:")[1].split("];")[0]
        return {n: float(v) for n, v in re.findall(r'\("([a-z0-9-]+)", ([\d.]+)\)', body)}

    grays = {}
    body = theme.split("const GRAYS:")[1].split("];")[0]
    for name, dark, light in re.findall(r'\("([a-z-]+)", \[(\d+), (\d+),', body):
        grays[name] = [{"0": "#ffffff", "1000": "#000000"}.get(n) or colors["zinc-" + n] for n in (light, dark)]
    result = {"skins": skins, "colors": colors, "grays": grays, "radius": lengths("CORNERS"),
              "size": lengths("SIZES") | lengths("HEIGHTS"), "padding": lengths("PADDINGS"), "phone": lengths("PHONE")}
    # A change to how the compositor writes these must not silently empty them.
    if len(skins) < 100 or len(colors) != 242 or len(grays) != 17 or not all(result.values()):
        raise SystemExit("Could not read the class names of the compositor")
    return result


def pairs(file: Path, constant: str):
    """A table of two names in Rust"""
    body = file.read_text().split(f"const {constant}:")[1].split("];")[0]
    found = dict(re.findall(r'\("([^"]+)",\s*"([^"]+)"\)', body))
    if not found:
        raise SystemExit(f"{constant} in {file} can’t be read")
    return found


def compile_icons(root: Path):
    kit = root / "libs/kit/src"
    return {"roles": pairs(kit / "types.rs", "ROLES"), "apps": pairs(kit / "icons.rs", "APPS")}
