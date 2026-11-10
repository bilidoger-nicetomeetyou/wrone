import os
import sys
import time

import pyatspi

MODE = os.environ.get("W024_MODE", "normal")


def descendants(node):
    yield node
    for child in list(node):
        yield from descendants(child)


def find(root, role=None, name=None):
    for node in descendants(root):
        if role is not None and node.getRoleName() != role:
            continue
        if name is not None and (node.name or "") != name:
            continue
        return node
    return None


deadline = time.time() + 20
desktop = pyatspi.Registry.getDesktop(0)
app = None
while time.time() < deadline:
    for i in range(desktop.childCount):
        candidate = desktop[i]
        if "wrone" in (candidate.name or "").lower():
            app = candidate
            break
    if app:
        break
    time.sleep(0.5)
if app is None:
    print(f"{MODE}: FAIL wrone-settings not found", flush=True)
    sys.exit(2)

frame = find(app, "frame", "Wrone Settings")
extents = None
if frame is not None:
    try:
        ext = frame.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        extents = (ext.x, ext.y, ext.width, ext.height)
    except Exception as exc:
        extents = repr(exc)
groups = [name for name in ("Audio", "Recognition", "Text to speech", "Local polish", "Privacy", "Configuration") if find(app, "grouping", name)]
expected = {
    ("Audio", "text", "Microphone device"),
    ("Audio", "spin button", "Sample rate (Hz)"),
    ("Recognition", "combo box", "Quality"),
    ("Recognition", "spin button", "End-of-speech silence (ms)"),
    ("Text to speech", "combo box", "Quality"),
    ("Text to speech", "spin button", "Speed"),
    ("Privacy", "switch", "Log transcripts (not recommended)"),
}
missing = []
for group_name, role, name in expected:
    group = find(app, "grouping", group_name)
    if group is None or find(group, role, name) is None:
        missing.append(f"{group_name}/{role}/{name}")

print(f"{MODE}: frame={extents} groups={groups} missing={missing}", flush=True)
if len(groups) != 6 or missing:
    print(f"{MODE}: FAIL", flush=True)
    sys.exit(1)
print(f"{MODE}: PASS all groups and key controls present", flush=True)
