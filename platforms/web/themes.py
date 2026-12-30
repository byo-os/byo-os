"""Project the desktop theme files into a safe subset of CSS custom properties."""
import re
import tomllib
from pathlib import Path


def skin(tokens, palette):
    """Translate supported skin utilities. Never interpolate unparsed CSS."""
    result = {}
    for token in tokens.split():
        if token.startswith("bg-") and token[3:] in palette:
            result["background"] = f"var(--{token[3:]})"
        elif token.startswith("border-") and token[7:] in palette:
            result["border"] = f"var(--{token[7:]})"
        elif token == "border-black":
            result["border"] = "black"
        elif token in ("rounded-none", "rounded-full"):
            result["radius"] = "0px" if token == "rounded-none" else "999px"
        elif match := re.fullmatch(r"rounded-\[(\d+px)\]", token):
            result["radius"] = match[1]
        elif token.startswith("edge-"):
            sign = "-" if token in ("edge-field", "edge-pressed") else ""
            other = "" if sign else "-"
            result["shadow"] = (f"inset {sign}1px {sign}1px var(--edge-light, #fff),"
                                f"inset {other}1px {other}1px var(--edge-dark, #71717a)")
    return result


def compile_themes(folder: Path):
    rules = []
    names = {"standard": "Standard"}
    for path in sorted(folder.glob("*.toml")):
        if not re.fullmatch("[a-z0-9-]+", path.stem):
            raise ValueError(path)
        theme = tomllib.loads(path.read_text())
        names[path.stem] = theme["name"]
        base = theme["palette"]
        for mode in ("light", "dark"):
            if mode not in base:
                continue
            palette = base | base[mode]
            props = {"color-scheme": mode}
            for key, value in palette.items():
                if not re.fullmatch("[a-z0-9-]+", key):
                    continue
                if isinstance(value, str) and re.fullmatch("#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?", value):
                    props["--" + key] = value
                elif type(value) in (int, float) and key.endswith(("-radius", "-size", "-padding")):
                    props["--" + key] = f"{value}px"
            for part in ("button", "button-pressed", "field", "select", "menu", "checkbox"):
                for key, value in skin(theme.get("skins", {}).get(part, ""), palette).items():
                    props[f"--skin-{part}-{key}"] = value
            body = ";".join(f"{k}:{v}" for k, v in props.items())
            selector = f'[data-theme="{path.stem}"]'
            if mode == "dark":
                rules.append(f'@media(prefers-color-scheme:dark){{{selector}:not([data-mode=light]){{{body}}}}}')
                selector += "[data-mode=dark]"
            rules.append(f"{selector}{{{body}}}")
    return names, "\n".join(rules)
