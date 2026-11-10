import time

import pyatspi


def descendants(node):
    yield node
    for child in list(node):
        yield from descendants(child)


deadline = time.time() + 30
desktop = pyatspi.Registry.getDesktop(0)
apps = []
while time.time() < deadline:
    apps = [desktop[i] for i in range(desktop.childCount)]
    if any("gnome-shell" in (app.name or "").lower() for app in apps):
        break
    time.sleep(0.5)
print("apps:", [(app.name, app.getRoleName()) for app in apps], flush=True)

hits = []
for app in apps:
    for node in descendants(app):
        try:
            name = node.name or ""
            text = ""
            try:
                text = node.queryText().getText(0, -1)
            except Exception:
                pass
        except Exception:
            continue
        haystack = f"{name} {text}"
        if "Wrone" in haystack or "Listening" in haystack or "Idle" in haystack:
            hits.append((app.name, node.getRoleName(), name, text))
for hit in hits[:50]:
    print("hit:", hit, flush=True)
print("hit_count:", len(hits), flush=True)
