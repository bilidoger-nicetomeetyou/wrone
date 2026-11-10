import sys
import time

import pyatspi


def descendants(node):
    yield node
    for child in list(node):
        yield from descendants(child)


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

texts = []
buttons = []
for node in descendants(app):
    role = node.getRoleName()
    if role == "label":
        try:
            texts.append(node.queryText().getText(0, -1))
        except Exception:
            pass
    if role in ("button", "push button"):
        buttons.append((node, node.name or ""))

print("texts:", texts, flush=True)
print("buttons:", [name for (_, name) in buttons], flush=True)
joined = "\n".join(texts)
if "Cannot load configuration" not in joined:
    print("FAIL: error title missing", flush=True)
    sys.exit(1)
if "audio.sample_rate" not in joined:
    print("FAIL: validation detail missing", flush=True)
    sys.exit(1)
close = next((node for (node, name) in buttons if name == "Close"), None)
if close is None:
    print("FAIL: Close button missing", flush=True)
    sys.exit(1)
print("close:", close.queryAction().doAction(0), flush=True)
time.sleep(1)
print("PASS load error page readable and closable", flush=True)
