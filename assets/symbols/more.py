#!/usr/bin/env python3
"""Make `more.txt` from what the symbols of Nudge know about names of others (`names-material.json` and `names-fluent.json`), after
`assets/nudge/fetch.sh` has got another version of them.

    assets/symbols/more.py
"""

import json
from pathlib import Path

here = Path(__file__).parent
nudge = here.parent / "nudge" / "symbols" / "Nudge"
text = """# More names of Material Symbols (`md:`) and Segoe Fluent Icons (`fluent:`), and those of ours that mean the same. Made by `more.py`.
# What is in `material.txt` and `fluent.txt` counts more. Names with `.fill` are only here if they aren't that of the other with `.fill`.
"""
for prefix, library in (("md", "material"), ("fluent", "fluent")):
    lines = (here / f"{library}.txt").read_text().splitlines()
    known = {line.split(" ")[0].replace(":fill", ".fill") for line in lines if line and not line.startswith("#")}
    names = json.loads((nudge / f"names-{library}.json").read_text())
    for name, ours in sorted(names.items()):
        # Those with a folder are pictures that only this library has a name for.
        if name in known or "/" in ours:
            continue
        plain = name.removesuffix(".fill")
        if plain != name and (plain in known or names.get(plain, "") + ".fill" == ours):
            continue
        text += f"{prefix}:{name} {ours}\n"
(here / "more.txt").write_text(text)
