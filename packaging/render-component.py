#!/usr/bin/env python3
"""Render the Wrone IBus component with an absolute wrone-ibus path.

IBus executes <exec> without a shell, so the installed component must contain
an absolute path and no environment expansion. Rendering is done with an XML
parser instead of string concatenation so paths with XML metacharacters stay
valid and the result is checked before it is installed.
"""

import os
import sys
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape


def main() -> int:
    if len(sys.argv) != 4:
        print(
            "usage: render-component.py TEMPLATE TARGET WRONE_IBUS_BIN",
            file=sys.stderr,
        )
        return 2

    template, target, binary = sys.argv[1:]
    if not os.path.isabs(binary):
        print(f"render-component: binary path must be absolute: {binary}", file=sys.stderr)
        return 2

    with open(template, encoding="utf-8") as source:
        text = source.read()
    if "@WRONE_IBUS_BIN@" not in text:
        print(
            f"render-component: {template} has no @WRONE_IBUS_BIN@ placeholder",
            file=sys.stderr,
        )
        return 2

    rendered = text.replace("@WRONE_IBUS_BIN@", escape(binary, {'"': "&quot;"}))
    root = ET.fromstring(rendered)
    exec_line = root.findtext("exec")
    expected = f"{binary} --ibus"
    if exec_line != expected:
        print(
            f"render-component: rendered exec is {exec_line!r}, expected {expected!r}",
            file=sys.stderr,
        )
        return 2

    with open(target, "w", encoding="utf-8") as destination:
        destination.write(rendered)
    os.chmod(target, 0o644)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
