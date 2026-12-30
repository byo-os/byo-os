"""Find source evidence of BYO host requirements. Python 3.11+, standard library."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parents[2]
REPORT = Path(__file__).with_name("apps.md")
FLOWS = Path(__file__).with_name("flows.md")
NAME = r'[a-z][a-z0-9-]*'
LITERAL = re.compile(r'"(' + NAME + r'(?:, *' + NAME + r')*)"')
ARRAY = re.compile(r'const (OBSERVED|TYPES):\s*(?:\[&str;\s*\d+\]|&str)\s*=\s*(\[.*?\]|"[^"]*")\s*;', re.S)
CONST = re.compile(r'const (\w+):\s*&str\s*=\s*"([\w:/.-]+)"')
CLAIM = re.compile(r'^\s*#claim ([a-z0-9, -]+)$|\.claim(?:_many)?\(([^)]+)\)', re.M)
OBJECT = re.compile(r'(?:\.(?:put|put_with|patch|patch_with|upsert|update_in)|Part::new)\(\s*"(' + NAME + r')"\s*,')
CALL = re.compile(r'\.(request|ask|message)\(\s*(?:"(' + NAME + r')"|\w+)\s*,')
WATCH = re.compile(r'\.observe(?:_many)?\(\s*("[^"]+"|&?\[.*?\])\s*\)', re.S)
PROGRAM = re.compile(r'\b(?:Command::new|program::find|component::program|(?<!\.)(?<!fn )program)\(\s*(?:"([\w/.-]+)"|([A-Z_]+)\b|([^\n,)]*))')
HELPERS = {
    "alert": r'\bAlert::new\(',
    "popup": r'\bcontext::open(?:_with)?\(',
    "scroll-view": r'\bpage\.scroll\(',
    "form-row": r'\bform::(?:wide_|plain_|stacked_|movable_)?row(?:_with_icon)?\(',
    "form-group": r'\bform::card(?:_with_note|_in_order)?\(',
    "select": r'\bform::select_as_wide\(',
    "switch": r'\bform::switch\(',
    "share": r'\bshare::ask\(',
    "clipboard": r'\b[Cc]opied\.(?:put|drop)\(',
    "menu-item": r'\bmenus::(?:draw|items)\(',
}
SIGNALS = {
    "files": r'\b(?:std::fs|fs::(?:read|write|remove|rename|copy|create)|File::(?:open|create)|files::store)',
    "process": r'\b(?:Command::new|Installer::new|program::find|component::program)\(',
    "threads": r'\b(?:thread::(?:spawn|Builder|scope)|std::thread\b)',
    "sockets": r'\b(?:TcpStream|TcpListener|UnixStream|UnixListener|UdpSocket)\b',
    "gpu": r'\b(?:wgpu|glow|vulkano)::',
    "images": r'\.(?:upload|kitty_gfx_frame)\(',
}
EXTRA = {"menu", "menu-item", "popup", "clipboard", "drag", "notification", "setting",
         "layer", "buffer", "timer", "shortcut", "task", "tty", "media-player", "state"}
DYNAMIC = "(dynamic)"


def source(path, *, claims_only=False):
    # Most tests are trailing modules. Preserve offsets and any later production code.
    text = path.read_text(encoding="utf-8")
    if claims_only and "claim" not in text:
        return ""

    def mask(match):
        return "\n" * match[0].count("\n")
    text = re.sub(r'^#\[cfg\(test\)\]\s*mod \w+\s*\{.*?^\}', mask, text, flags=re.M | re.S)
    return re.sub(r'^[ \t]*//.*$', '', text, flags=re.M)


def files(directory):
    return (p for p in sorted(directory.rglob("*.rs"))
            if not set(p.relative_to(directory).parts) & {"tests", "tests.rs", "bin"}
            and not p.stem.endswith("_tests"))


def names(text):
    for group in LITERAL.findall(text):
        yield from (name.strip() for name in group.split(","))


def providers():
    """Read daemon registrations rather than assuming every kind is a widget."""
    result = {}
    for service in sorted((ROOT / "services").iterdir()):
        for path in files(service / "src"):
            text = source(path, claims_only=True)
            if "claim" not in text:
                continue
            for direct, args in CLAIM.findall(text):
                if direct:
                    kinds = direct.replace(" ", "").split(",")
                else:
                    if args == "&TYPES":
                        args = dict(ARRAY.findall(text)).get("TYPES", "")
                    kinds = list(names(args))
                    for module in re.findall(r'(\w+)::KIND', args):
                        declarations = path.with_name(module + ".rs").read_text(encoding="utf-8")
                        kinds.append(dict(CONST.findall(declarations))["KIND"])
                for kind in kinds:
                    if kind:
                        result[kind] = service.name
    return result


def scan(text, kinds):
    """Yield (category, name, byte-independent character offset)."""
    const = dict(CONST.findall(text))
    for m in OBJECT.finditer(text):
        if m[1] in kinds or m[1] in EXTRA:
            yield "objects", m[1], m.start()
    for kind, pattern in HELPERS.items():
        if m := re.search(pattern, text):
            yield "objects", kind, m.start()
    for m in CALL.finditer(text):
        # An app wrapper called ask can also be a local UI operation.
        if m[1] == "ask" and not m[2]:
            continue
        yield m[1], m[2] or DYNAMIC, m.start()
    for m in WATCH.finditer(text):
        for name in names(m[1]):
            yield "observes", name, m.start()
    for m in ARRAY.finditer(text):
        if m[1] == "OBSERVED":
            for name in names(m[2]):
                yield "observes", name, m.start()
    for m in CONST.finditer(text):
        if m[1] in {"SERVICE", "SESSION", "MESSAGES", "LINK"} and ":" in m[2]:
            yield "targets", m[2], m.start()
    for m in re.finditer(r'\bInstaller::new\(&program::FFMPEG,', text):
        yield "tools", "ffmpeg", m.start()
    for m in PROGRAM.finditer(text):
        label = m[1] or const.get(m[2], DYNAMIC)
        if m[3] and m[3].startswith('&format!("qemu-system-'):
            label = "qemu-system-*"
        yield "tools", label, m.start()
    for m in re.finditer(r'\b(?:tools::)?command\("(ffmpeg|ffprobe)"\)', text):
        yield "tools", m[1], m.start()
    for name, pattern in SIGNALS.items():
        if m := re.search(pattern, text):
            yield "signals", name, m.start()


def inventory(only=None):
    kinds = providers()
    apps = {}
    for manifest in sorted((ROOT / "apps").glob("*/Cargo.toml")):
        app = manifest.parent
        if only and only != app.name:
            continue
        evidence = defaultdict(dict)
        for path in files(app / "src"):
            text = source(path)
            for group, name, offset in sorted(scan(text, kinds), key=lambda hit: hit[2]):
                if name not in evidence[group]:
                    line = text.count("\n", 0, offset) + 1
                    evidence[group][name] = f"{path.relative_to(ROOT).as_posix()}#L{line}"
        package = tomllib.loads(manifest.read_text())["package"]["name"]
        apps[app.name] = {"package": package, "evidence": dict(evidence)}
    return {"providers": kinds, "apps": apps}


def report(data):
    apps = data["apps"]
    lines = ["# BYO application requirements", "",
             f"Static evidence from **{len(apps)} app crates**. See the [method and browser fallback plan](README.md).",
             "A match means the app mentions a capability. A blank means no match. Neither represents a passing test.",
             "Run `python3 platforms/compatibility/inventory.py --app editor` for source locations and message names.",
             "", "## Controls and other daemon expansions", "",
             "Counts are distinct app crates. No credit is assigned for rendering a placeholder.",
             "", "| Kind | Daemon | Apps |", "| --- | --- | ---: |"]
    counts = Counter(name for a in apps.values() for name in a["evidence"].get("objects", {}))
    for name, provider in sorted(data["providers"].items(), key=lambda pair: (-counts[pair[0]], pair[0])):
        lines.append(f"| {name} | {provider} | {counts[name]} |")
    lines.extend(["", "## App inventory", "",
                  "Requests include literal `ask` wrapper candidates. Dynamic names need manual tracing.",
                  "The JSON output separates wrapper calls, requests, messages, observations and named targets.",
                  "", "| App | Objects | Requests | Observes or targets | Tools | Host signals |",
                  "| --- | --- | --- | --- | --- | --- |"])
    for app, details in apps.items():
        evidence = details["evidence"]
        def cell(*groups):
            values = set().union(*(evidence.get(group, {}) for group in groups))
            return ", ".join(sorted(values))
        cells = [f"[{app}](../../apps/{app})", cell("objects"), cell("request", "ask"),
                 cell("observes", "targets"), cell("tools"), cell("signals")]
        lines.append("| " + " | ".join(cells) + " |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--app", help="show first source evidence per finding for one app")
    mode.add_argument("--check", action="store_true", help="fail if apps.md is stale")
    mode.add_argument("--write", action="store_true", help="refresh apps.md")
    args = parser.parse_args()
    data = inventory(args.app)
    if args.app:
        if args.app not in data["apps"]:
            parser.error(f"unknown app {args.app}")
        data = data["apps"][args.app]
    if args.write:
        REPORT.write_text(report(data), encoding="utf-8")
    elif args.check:
        targets = re.findall(r"^\| ([a-z0-9][a-z0-9-]*) \|", FLOWS.read_text(encoding="utf-8"), re.M)
        if sorted(targets) != sorted(data["apps"]):
            parser.error("flows.md must have one row for each app")
        if not REPORT.exists() or REPORT.read_text(encoding="utf-8") != report(data):
            parser.error("stale apps.md, run with --write")
    else:
        print(json.dumps(data, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
