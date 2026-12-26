#!/usr/bin/env python3
"""Make the tables next to this from the files of Unicode and CLDR.

    make.py FOLDER            use the files in FOLDER
    make.py --fetch FOLDER    download them to FOLDER first

They are what `src/data.rs` reads, which also says what is in them. Only the standard library of Python is
needed. Names of entities in HTML come from there, too.
"""

import html.entities
import json
import re
import sys
import urllib.request
from pathlib import Path

VERSION = "17.0.0"
UNICODE = f"https://www.unicode.org/Public/{VERSION}"
CLDR = "https://raw.githubusercontent.com/unicode-org/cldr-json/main/cldr-json"
FILES = {
    "UnicodeData.txt": f"{UNICODE}/ucd/UnicodeData.txt",
    "Blocks.txt": f"{UNICODE}/ucd/Blocks.txt",
    "Scripts.txt": f"{UNICODE}/ucd/Scripts.txt",
    "NamesList.txt": f"{UNICODE}/ucd/NamesList.txt",
    "NameAliases.txt": f"{UNICODE}/ucd/NameAliases.txt",
    "emoji-test.txt": f"{UNICODE}/emoji/emoji-test.txt",
    "annotations.json": f"{CLDR}/cldr-annotations-full/annotations/en/annotations.json",
}
TONE = "\U0001f3fb"
TONES = "\U0001f3fb\U0001f3fc\U0001f3fd\U0001f3fe\U0001f3ff"
SHARED = "0123456789abcdefghijklmnopqrstuvwxyz"
HERE = Path(__file__).parent


def lines(folder, name):
    """Without comments"""
    for line in (folder / name).read_text("utf-8").splitlines():
        line = line.split("#")[0].strip()
        if line:
            yield line


def ranges(folder, name):
    for line in lines(folder, name):
        span, value = (part.strip() for part in line.split(";"))
        first, _, last = span.partition("..")
        yield int(first, 16), int(last or first, 16), value


def write(name, content):
    content = "\n".join(content) + "\n"
    (HERE / name).write_text(content, "utf-8")
    print(f"{name}: {len(content.encode()) // 1024} KB")


def names(folder):
    """The names of all, by their categories. Each starts with how many of its words are those before it."""
    out, expected, category, before = [], None, None, []
    first = None
    for line in (folder / "UnicodeData.txt").read_text("utf-8").splitlines():
        code, name, kind = line.split(";")[:3]
        code = int(code, 16)
        if name.endswith(", First>"):
            first = code
            continue
        if first is not None:
            name = name[1:].removesuffix(", Last>")
            out.append(f"@{first:X}-{code:X} {kind} {name}")
            first, expected = None, None
            continue
        if code != expected or kind != category:
            out.append(f"@{code:X} {kind}")
        words = [] if name == "<control>" else name.split(" ")
        same = 0
        while same < min(len(words), len(before)) and words[same] == before[same]:
            same += 1
        out.append(SHARED[same] + " ".join(words[same:]))
        expected, category, before = code + 1, kind, words
    write("names.txt", out)


def blocks(folder):
    write("blocks.txt", [f"{a:X}-{b:X} {name}" for a, b, name in ranges(folder, "Blocks.txt")])


def scripts(folder):
    """A line for each script, with all that is in it"""
    found = {}
    for first, last, name in sorted(ranges(folder, "Scripts.txt")):
        spans = found.setdefault(name.replace("_", " "), [])
        if spans and spans[-1][1] + 1 == first:
            spans[-1][1] = last
        else:
            spans.append([first, last])
    show = lambda a, b: f"{a:X}" if a == b else f"{a:X}-{b:X}"
    write("scripts.txt", [f"{n}: {' '.join(show(*s) for s in found[n])}" for n in sorted(found)])


def keywords(folder):
    """What people call something, and which words they may look for"""
    data = json.loads((folder / "annotations.json").read_text("utf-8"))
    data = data["annotations"]["annotations"]
    return {text: (one.get("tts", [""])[0], one.get("default", [])) for text, one in data.items()}


def emoji(folder, known):
    """All that people choose from: without those that only differ in their skin"""
    out, all_there = [], []
    group, last = None, None
    for line in (folder / "emoji-test.txt").read_text("utf-8").splitlines():
        if line.startswith("# group:"):
            group = line.split(":")[1].strip()
            if group != "Component":
                out.append(f"@{group}")
            continue
        if line.startswith("#") or ";" not in line or group == "Component":
            continue
        codes, rest = line.split(";", 1)
        if not rest.strip().startswith("fully-qualified"):
            continue
        text = "".join(chr(int(c, 16)) for c in codes.split())
        version, name = re.search(r"E([\d.]+) (.*)", rest).groups()
        if not any(tone in text for tone in TONES):
            _, words = known.get(text.replace("\ufe0f", ""), ("", []))
            # Those that are in the name can be found already.
            words = [w for w in words if w.lower() not in name.lower()]
            last = [text, "", version, name, "|".join(words)]
            all_there.append(last)
            out.append(last)
        elif set(text) & set(TONES) == {TONE} and not last[1]:
            last[1] = text
    # Couples have their first one with two tones in other places.
    write("emoji.txt", [o if isinstance(o, str) else "\t".join(o) for o in out])
    return {e[0].replace("\ufe0f", "") for e in all_there}


def notes(folder, known, emoji):
    """Other names, those that are related, and so on, for those that have any"""
    found = {}

    def note(code):
        return found.setdefault(code, {"short": "", "names": [], "related": [], "words": []})

    for line in lines(folder, "NameAliases.txt"):
        code, alias, kind = line.split(";")
        one = note(int(code, 16))
        if kind == "abbreviation":
            one["short"] = one["short"] or alias
        elif alias not in one["names"]:
            one["names"].append(alias)
    code = None
    for line in (folder / "NamesList.txt").read_text("utf-8").splitlines():
        if match := re.match(r"([0-9A-F]{4,6})\t", line):
            code = int(match[1], 16)
        elif not line.startswith("\t"):
            code = None
        elif code is None or 0x3400 <= code <= 0x9FFF:
            continue
        elif line.startswith("\t= "):
            alias = line[3:].strip()
            if alias not in note(code)["names"]:
                note(code)["names"].append(alias)
        elif match := re.match(r"\tx (?:\(.* - )?([0-9A-F]{4,6})\)?$", line):
            note(code)["related"].append(match[1])
    for text, (name, words) in known.items():
        # Emoji have theirs already.
        if len(text) == 1 and text not in emoji:
            all_words = [w for w in [name, *words] if w]
            note(ord(text))["words"] = list(dict.fromkeys(all_words))
    entities = {}
    for name, text in html.entities.html5.items():
        if name.endswith(";") and len(text) == 1:
            entities.setdefault(ord(text), []).append(name[:-1])
    out = []
    for code in sorted(set(found) | set(entities)):
        one = note(code)
        # The one that people know: from HTML 4 if there is one, and the shortest otherwise
        old = html.entities.codepoint2name.get(code)
        entity = old or min(entities.get(code, [""]), key=lambda e: (len(e), e.swapcase()))
        parts = [f"{code:X}", one["short"], entity]
        parts += ["|".join(one["names"]), " ".join(one["related"]), "|".join(one["words"])]
        if any(parts[1:]):
            out.append("\t".join(parts).rstrip("\t"))
    write("notes.txt", out)


def main():
    *options, folder = sys.argv[1:] or sys.exit(__doc__)
    folder = Path(folder)
    if "--fetch" in options:
        folder.mkdir(parents=True, exist_ok=True)
        for name, url in FILES.items():
            with urllib.request.urlopen(url) as answer:
                (folder / name).write_bytes(answer.read())
    known = keywords(folder)
    names(folder)
    blocks(folder)
    scripts(folder)
    notes(folder, known, emoji(folder, known))


main()
