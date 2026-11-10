import time

import pyatspi


def descendants(node):
    yield node
    for child in list(node):
        yield from descendants(child)


def find_name(root, exact):
    for node in descendants(root):
        if (node.name or "") == exact:
            return node
    return None


def dump(node, depth=0):
    try:
        role = node.getRoleName()
        name = node.name or ""
        actions = []
        try:
            act = node.queryAction()
            actions = [act.getName(i) for i in range(act.nActions)]
        except Exception:
            pass
        states = node.getState()
        flags = []
        for flag_name in ("FOCUSED", "ACTIVE", "VISIBLE", "SHOWING", "EXPANDED", "CHECKED"):
            try:
                if states.contains(getattr(pyatspi, f"STATE_{flag_name}")):
                    flags.append(flag_name)
            except Exception:
                pass
        print("  " * depth + f"{role}: {name!r} actions={actions} states={flags}", flush=True)
    except Exception as exc:
        print("  " * depth + f"<error {exc}>", flush=True)
        return
    for child in list(node):
        dump(child, depth + 1)


deadline = time.time() + 30
desktop = pyatspi.Registry.getDesktop(0)
shell = None
while time.time() < deadline:
    for i in range(desktop.childCount):
        app = desktop[i]
        if (app.name or "") == "gnome-shell":
            shell = app
            break
    if shell:
        break
    time.sleep(0.5)
assert shell is not None

menu = find_name(shell, "Wrone")
assert menu is not None, "Wrone tray menu not found"
print("== before ==", flush=True)
dump(menu)
try:
    print("action count:", menu.queryAction().nActions, flush=True)
    for i in range(menu.queryAction().nActions):
        print("action:", i, menu.queryAction().getName(i), flush=True)
    print("activate:", menu.queryAction().doAction(0), flush=True)
except Exception as exc:
    print("action error:", repr(exc), flush=True)
time.sleep(1.5)
print("== after ==", flush=True)
dump(menu)
