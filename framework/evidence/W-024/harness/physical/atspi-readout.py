#!/usr/bin/env python3
"""Screen-reader-style readout of the live wrone-settings window."""
import sys
import pyatspi


def find_window():
    for app in pyatspi.Registry.getDesktop(0):
        for win in app:
            if win.name == "Wrone Settings":
                yield app, win


def walk(node):
    yield node
    try:
        for child in node:
            yield from walk(child)
    except Exception:
        return


def state_names(node):
    try:
        state = node.getState()
    except Exception:
        return ""
    names = []
    for name in ("focused", "showing", "sensitive", "enabled"):
        if state.contains(getattr(pyatspi, "STATE_" + name.upper())):
            names.append(name)
    return ",".join(names)


def main():
    found = list(find_window())
    if not found:
        print("FAIL wrone-settings window not found")
        return 2
    app, win = found[0]
    print(f"app={app.name!r} window={win.name!r} role={win.getRoleName()!r}")
    save_seen = False
    for node in walk(win):
        try:
            role = node.getRoleName()
            name = node.name or ""
        except Exception:
            continue
        if role in ("spin button", "text", "combo box", "push button", "button", "toggle button", "check box", "switch"):
            parts = [f"role={role!r}", f"name={name!r}"]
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
            parts.append(f"states={state_names(node)}")
            print("CONTROL " + " ".join(parts))
            if role in ("push button", "button") and name == "Save":
                save_seen = True
    print(f"save_button_seen={save_seen}")
    return 0 if save_seen else 3


if __name__ == "__main__":
    sys.exit(main())
