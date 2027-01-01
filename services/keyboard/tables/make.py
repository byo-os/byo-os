#!/usr/bin/env python3
"""Writes src/tables.rs: what is on the keys of computer keyboards, as xkeyboard-config has it.

It needs `xkbcomp` and the packages `xkb-data` and `x11proto-dev` (for keysymdef.h). Run it from any folder.
"""

import os
import re
import subprocess
import tempfile
import unicodedata

# What a layout is called here, what it is called there, and which keys such a keyboard has
TABLES = [
    ("en", "us", "Ansi"),
    ("en-gb", "gb", "Iso"),
    ("de", "de", "Iso"),
    ("de-ch", "ch", "Iso"),
    ("fr", "fr", "Iso"),
    ("fr-ca", "ca", "Ansi"),
    ("fr-ch", "ch(fr)", "Iso"),
    ("nl", "nl", "Iso"),
    ("nl-be", "be", "Iso"),
    ("es", "es", "Iso"),
    ("es-419", "latam", "Iso"),
    ("ca", "es(cat)", "Iso"),
    ("pt", "pt", "Iso"),
    ("pt-br", "br", "Abnt"),
    ("it", "it", "Iso"),
    ("sv", "se", "Iso"),
    ("fi", "fi", "Iso"),
    ("da", "dk", "Iso"),
    ("no", "no", "Iso"),
    ("is", "is", "Iso"),
    ("pl", "pl", "Ansi"),
    ("cs", "cz", "Iso"),
    ("sk", "sk", "Iso"),
    ("hu", "hu", "Iso"),
    ("ro", "ro", "Iso"),
    ("hr", "hr", "Iso"),
    ("sl", "si", "Iso"),
    ("sr-latn", "rs(latin)", "Iso"),
    ("sq", "al", "Iso"),
    ("tr", "tr", "Iso"),
    ("et", "ee", "Iso"),
    ("lv", "lv", "Iso"),
    ("lt", "lt", "Iso"),
    ("ru", "ru", "Iso"),
    ("uk", "ua", "Iso"),
    ("be", "by", "Iso"),
    ("bg", "bg", "Iso"),
    ("bg-phonetic", "bg(phonetic)", "Iso"),
    ("sr", "rs", "Iso"),
    ("mk", "mk", "Iso"),
    ("kk", "kz", "Iso"),
    ("el", "gr", "Iso"),
    ("he", "il", "Ansi"),
    ("ar", "ara", "Ansi"),
    ("fa", "ir", "Ansi"),
    ("ur", "pk", "Ansi"),
    ("hi", "in", "Ansi"),
    ("th", "th", "Ansi"),
    ("ka", "ge", "Ansi"),
    ("hy", "am", "Ansi"),
    ("japanese", "jp", "Jis"),
    ("korean", "us", "Korean"),
    # Other places for the letters of any language
    ("+dvorak", "us(dvorak)", "Ansi"),
    ("+colemak", "us(colemak)", "Ansi"),
    ("+colemak-dh", "us(colemak_dh)", "Ansi"),
    ("+bepo", "fr(bepo)", "Iso"),
]

ROWS = [
    ["TLDE"] + [f"AE{i:02}" for i in range(1, 14)],
    [f"AD{i:02}" for i in range(1, 13)],
    [f"AC{i:02}" for i in range(1, 12)] + ["BKSL"],
    ["LSGT"] + [f"AB{i:02}" for i in range(1, 12)],
]

ACCENTS = {
    "grave": 0x300, "acute": 0x301, "circumflex": 0x302, "tilde": 0x303, "macron": 0x304, "breve": 0x306,
    "abovedot": 0x307, "diaeresis": 0x308, "abovering": 0x30A, "doubleacute": 0x30B, "caron": 0x30C,
    "belowdot": 0x323, "cedilla": 0x327, "ogonek": 0x328,
}


def keysyms():
    names = {}
    pattern = re.compile(r"#define XK_(\w+)\s+0x\w+\s*/\*.?\s*\(?U\+(\w+)")
    for line in open("/usr/include/X11/keysymdef.h", encoding="utf-8"):
        if found := pattern.match(line):
            names.setdefault(found[1], chr(int(found[2], 16)))
    for name, code in ACCENTS.items():
        names[f"dead_{name}"] = chr(code)
    return names


def symbols(layout, names):
    source = (
        'xkb_keymap { xkb_keycodes { include "evdev+aliases(qwerty)" }; xkb_types { include "complete" }; '
        'xkb_compat { include "complete" }; xkb_symbols { include "pc+%s+inet(evdev)" }; };' % layout
    )
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "keymap")
        with open(path, "w") as file:
            file.write(source)
        subprocess.run(["xkbcomp", "-w", "0", "-xkb", path, "-o", path + ".out"], check=True)
        text = open(path + ".out").read()
    keys = {}
    for key in re.finditer(r"key +<(\w+)> \{(.*?)\};", text, re.S):
        found = re.search(r"(?:symbols\[Group1\]= )?\[([^\]]*)\]\s*$", key[2].strip().split("symbols[Group2]")[0].rstrip(", \n\t"))
        if found:
            keys[key[1]] = [char_of(name.strip(), names) for name in found[1].split(",")]
    return keys


def char_of(name, names):
    if name in names:
        return names[name]
    if found := re.fullmatch(r"U([0-9A-Fa-f]{4,6})", name):
        return chr(int(found[1], 16))
    if found := re.fullmatch(r"0x100([0-9A-Fa-f]{4,5})", name):
        return chr(int(found[1], 16))
    return " "


def literal(text):
    shown = "".join(
        f"\\u{{{ord(c):x}}}" if unicodedata.category(c) in ("Mn", "Mc", "Cf", "Zs") and c != " " else c
        for c in text.replace("\\", "\\\\").replace('"', '\\"')
    )
    return f'"{shown}"'


def main():
    names = keysyms()
    out = [
        "//! What is on the keys of computer keyboards. `tables/make.py` has written this from xkeyboard-config.",
        "",
        "use crate::full::{Form, Full};",
        "",
        "#[rustfmt::skip]",
        f"pub static FULL: [Full; {len(TABLES)}] = [",
    ]
    for name, layout, form in TABLES:
        keys = symbols(layout, names)
        out.append(f'    Full {{ id: "{name}", form: Form::{form}, levels: [')
        for level in range(4):
            rows = []
            for row in ROWS:
                text = ""
                for key in row:
                    all_ = keys.get(key, [])
                    sign = all_[level] if level < len(all_) else " "
                    if key == "AB11" and form not in ("Abnt", "Jis") or key == "AE13" and form != "Jis":
                        sign = " "
                    # What is the same without AltGr is nothing of its own.
                    if level == 1 and len(all_) == 1:
                        sign = all_[0]
                    if level >= 2 and sign in all_[:2]:
                        sign = " "
                    # Nobody can see those, but for the two that change how letters are joined.
                    is_hidden = unicodedata.category(sign) in ("Cc", "Cf") and sign not in "\u200c\u200d"
                    text += " " if is_hidden else sign
                rows.append(literal(text))
            out.append(f"        [{', '.join(rows)}],")
        out.append("    ] },")
    out += ["];", ""]
    pairs = []
    letters = [chr(c) for c in range(0x61, 0x530) if chr(c).islower()]
    for accent in sorted(ACCENTS.values()):
        found = ""
        for letter in letters:
            both = unicodedata.normalize("NFC", letter + chr(accent))
            if len(both) == 1:
                found += letter + both
        pairs.append(f"    ('\\u{{{accent:x}}}', \"{found}\"),")
    out += [
        "/// Letters, and what they are with an accent",
        "#[rustfmt::skip]",
        f"pub const COMPOSED: [(char, &str); {len(pairs)}] = [",
        *pairs,
        "];",
        "",
    ]
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../src/tables.rs")
    with open(path, "w", encoding="utf-8") as file:
        file.write("\n".join(out))


if __name__ == "__main__":
    main()
