import sys
import time

import pyatspi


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


def group(name):
    node = find(app, "grouping", name)
    assert node is not None, f"group {name!r} missing"
    return node


missing = []


def control(group_name, role, name):
    node = find(group(group_name), role, name)
    if node is None:
        missing.append(f"{group_name}/{role}/{name}")
        print(f"MISSING {group_name}/{role}/{name}", flush=True)
    return node


def set_spin(group_name, name, value):
    node = control(group_name, "spin button", name)
    if node is None:
        return
    try:
        node.queryValue().set_currentValue(value)
        time.sleep(0.2)
        print(f"spin {name!r} -> {node.queryValue().currentValue}", flush=True)
    except Exception as exc:
        missing.append(f"{name}: {exc!r}")
        print(f"SPIN ERROR {name!r}: {exc!r}", flush=True)


def select_combo(group_name, name, index):
    node = control(group_name, "combo box", name)
    if node is None:
        return
    try:
        result = node.querySelection().selectChild(index)
        time.sleep(0.2)
        print(f"combo {name!r} select {index} -> {result}", flush=True)
        if not result:
            missing.append(f"{name}: selectChild({index}) returned false")
    except Exception as exc:
        missing.append(f"{name}: {exc!r}")
        print(f"COMBO ERROR {name!r}: {exc!r}", flush=True)


def set_text(group_name, name, value):
    node = control(group_name, "text", name)
    if node is None:
        return
    try:
        node.queryEditableText().setTextContents(value)
        time.sleep(0.2)
        print(f"text {name!r} -> {node.queryEditableText().getText(0, -1)!r}", flush=True)
    except Exception as exc:
        missing.append(f"{name}: {exc!r}")
        print(f"TEXT ERROR {name!r}: {exc!r}", flush=True)


def toggle(group_name, name):
    parent = control(group_name, "switch", name)
    if parent is None:
        return
    node = None
    for candidate in descendants(parent):
        if candidate.getRoleName() != "switch":
            continue
        try:
            if candidate.queryAction().nActions:
                node = candidate
                break
        except Exception:
            pass
    if node is None:
        missing.append(f"{name}: no actionable switch")
        print(f"SWITCH ERROR {name!r}: no actionable switch", flush=True)
        return
    try:
        before = node.getState().contains(pyatspi.STATE_CHECKED)
        node.queryAction().doAction(0)
        time.sleep(0.2)
        after = node.getState().contains(pyatspi.STATE_CHECKED)
        print(f"switch {name!r} {before} -> {after}", flush=True)
    except Exception as exc:
        missing.append(f"{name}: {exc!r}")
        print(f"SWITCH ERROR {name!r}: {exc!r}", flush=True)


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
    print("FAIL: wrone-settings application not found", flush=True)
    sys.exit(2)

print("groups:", [name for name in ("Audio", "Recognition", "Text to speech", "Local polish", "Privacy", "Configuration") if find(app, "grouping", name)], flush=True)

set_text("Audio", "Microphone device", "wrone_virtual_mic_a11y")
set_spin("Audio", "Sample rate (Hz)", 48_000)
set_spin("Audio", "Maximum recording time (s)", 30)
select_combo("Recognition", "Quality", 2)
set_text("Recognition", "Language (auto, zh, en)", "en")
set_spin("Recognition", "Recognition threads", 6)
set_spin("Recognition", "End-of-speech silence (ms)", 2_500)
select_combo("Text to speech", "Quality", 3)
set_text("Text to speech", "Voice (empty uses the backend default)", "bf_emma")
set_spin("Text to speech", "Speed", 1.25)
set_spin("Privacy", "History limit", 250)

save = find(app, "button", "Save")
if save is None:
    missing.append("Save button")
    print("MISSING Save button", flush=True)
else:
    print("click save:", save.queryAction().doAction(0), flush=True)
    time.sleep(2)
    for node in descendants(app):
        if node.getRoleName() != "label":
            continue
        try:
            text = node.queryText().getText(0, -1)
        except Exception:
            continue
        if text.startswith("Saved") or text.startswith("Cannot save"):
            print("status:", repr(text), flush=True)

if missing:
    print("FAIL missing/unusable controls:", len(missing), flush=True)
    for item in missing:
        print(" -", item, flush=True)
    sys.exit(1)
print("PASS accessible controls editable and save clicked", flush=True)
