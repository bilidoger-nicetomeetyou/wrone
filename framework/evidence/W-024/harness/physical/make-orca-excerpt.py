#!/usr/bin/env python3
import pathlib
import re

src = pathlib.Path("/tmp/w024-physical/orca-debug.log")
out = pathlib.Path("/tmp/w024-physical/orca-focus.log")
lines = src.read_text(errors="replace").splitlines()
keep = []
patterns = [
    r"Preparing to launch",
    r"About to launch Orca",
    r"Accessibility enabled",
    r"wrone-settings \(GTK",
    r"VISIBLE:  'Sample rate \(Hz\)'",
    r"FOCUS MANAGER: Locus of focus is \[list item: 'Sample rate \(Hz\)'\]",
    r"SPEECH OUTPUT: 'tab'",
]
for i, line in enumerate(lines):
    if any(re.search(p, line) for p in patterns):
        keep.append(line)
out.write_text(
    "Orca 50.3 physical Wayland debug excerpt (wrone-settings focus)\n"
    + "\n".join(keep)
    + "\n"
)
print(f"wrote {out} with {len(keep)} lines")
