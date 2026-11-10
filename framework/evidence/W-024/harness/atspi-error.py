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


desktop = pyatspi.Registry.getDesktop(0)
deadline = time.time() + 20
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
assert app is not None, "wrone-settings app not found"

audio = find(app, "grouping", "Audio")
assert audio is not None
entry = find(audio, "text", "Microphone device")
assert entry is not None
edit = entry.queryEditableText()
edit.setTextContents("wrone_must_not_persist")
time.sleep(0.3)
print("device after edit:", repr(edit.getText(0, -1)))

save = find(app, "button", "Save")
assert save is not None
print("click save:", save.queryAction().doAction(0))
time.sleep(2)
for node in descendants(app):
    if node.getRoleName() == "label":
        try:
            text = node.queryText().getText(0, -1)
        except Exception:
            continue
        if text:
            print("label:", repr(text))
