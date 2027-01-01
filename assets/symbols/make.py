#!/usr/bin/env python3
"""Make the folder `Material` from `material.txt`, and the Material Symbols of Google (Apache license), which are in
`outlined`, `rounded` and `sharp` of the package `@material-symbols/svg-400` on npm.

    assets/symbols/make.py <folder of the package>
"""

import re
import shutil
import sys
from pathlib import Path

here = Path(__file__).parent
package = Path(sys.argv[1])
to = here / "Material" / "symbolic"
if to.is_dir():
    shutil.rmtree(to)
to.mkdir(parents=True)
shutil.copy(package / "LICENSE", to.parent / "LICENSE")
seen = set()
for line in (here / "material.txt").read_text().splitlines():
    if not line or line.startswith("#"):
        continue
    theirs, *ours = line.split()
    theirs, _, always = theirs.partition(":")
    for name in ours:
        if name in seen:
            sys.exit(f"{name} is there twice")
        seen.add(name)
        for end in ("", ".fill"):
            file = package / "rounded" / f"{theirs}{'-fill' if end or always else ''}.svg"
            if not file.is_file():
                sys.exit(f"there is no {file.name}")
            (to / f"{name}{end}.svg").write_text(file.read_text().strip() + "\n")
print(len(seen), "symbols")
