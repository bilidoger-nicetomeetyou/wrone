#!/usr/bin/env python3
import sys
import pyatspi

def nodes():
    desk = pyatspi.Registry.getDesktop(0)
    for app in desk:
        for child in app:
            if child.name in ("Wrone Settings", "wrone-settings"):
                return app, child
    return None, None

def walk(node):
    yield node
    try:
        for child in node:
            yield from walk(child)
    except Exception:
        return

def focused(node, acc):
    try:
        if node.getState().contains(pyatspi.STATE_FOCUSED):
            acc.append(node)
    except Exception:
        pass
    try:
        for child in node:
            focused(child, acc)
    except Exception:
        pass
    return acc

def find(node, name, acc):
    try:
        if (node.name or "") == name:
            acc.append(node)
    except Exception:
        pass
    for child in node:
        find(child, name, acc)
    return acc

def values(node):
    parts = []
    try:
        parts.append(f"text={node.queryEditableText().getText(0, -1)!r}")
    except Exception:
        pass
    try:
        parts.append(f"value={node.queryValue().currentValue}")
    except Exception:
        pass
    try:
        sel = node.querySelection()
        parts.append(f"selected={sel.nSelectedChildren}")
        if sel.nSelectedChildren:
            parts.append(f"selected_name={sel.getSelectedChild(0).name!r}")
    except Exception:
        pass
    return parts

app, win = nodes()
if win is None:
    print("FAIL window not found")
    sys.exit(2)
cmd = sys.argv[1] if len(sys.argv) > 1 else "focused"
if cmd == "focused":
    for n in focused(win, []):
        print(f"FOCUS role={n.getRoleName()!r} name={n.name!r}")
elif cmd == "focus":
    hits = find(win, sys.argv[2], [])
    if not hits:
        print("FAIL not found", sys.argv[2])
        sys.exit(3)
    hits[0].queryComponent().grabFocus()
    print("focused", sys.argv[2])
elif cmd == "read":
    for name in sys.argv[2:]:
        hits = find(win, name, [])
        printed = False
        for n in hits:
            parts = values(n)
            if parts:
                print(f"READ {name}: role={n.getRoleName()!r} " + " ".join(parts))
                printed = True
        if not printed:
            print(f"READ {name}: no value interface ({len(hits)} name matches)")
elif cmd == "spins":
    for n in walk(win):
        try:
            if n.getRoleName() != "spin button":
                continue
        except Exception:
            continue
        parts = values(n)
        print(f"SPIN {n.name!r} " + " ".join(parts))
