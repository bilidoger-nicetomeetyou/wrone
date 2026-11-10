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


def read_spin(group_name, name):
    node = find(group(group_name), "spin button", name)
    assert node is not None, f"spin button {name!r} missing"
    return node.queryValue().currentValue


def read_text(group_name, name):
    node = find(group(group_name), "text", name)
    assert node is not None, f"text {name!r} missing"
    return node.queryEditableText().getText(0, -1)


def switch_state(group_name, name):
    parent = find(group(group_name), "switch", name)
    assert parent is not None, f"switch {name!r} missing"
    for node in descendants(parent):
        if node.getRoleName() != "switch":
            continue
        try:
            if node.queryAction().nActions:
                return node.getState().contains(pyatspi.STATE_CHECKED)
        except Exception:
            pass
    raise AssertionError(f"switch {name!r} has no actionable child")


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
values = {
    "device": read_text("Audio", "Microphone device"),
    "sample_rate": read_spin("Audio", "Sample rate (Hz)"),
    "max_recording_seconds": read_spin("Audio", "Maximum recording time (s)"),
    "language": read_text("Recognition", "Language (auto, zh, en)"),
    "num_threads": read_spin("Recognition", "Recognition threads"),
    "endpoint_silence_ms": read_spin("Recognition", "End-of-speech silence (ms)"),
    "voice": read_text("Text to speech", "Voice (empty uses the backend default)"),
    "speed": read_spin("Text to speech", "Speed"),
    "history_limit": read_spin("Privacy", "History limit"),
}
for key, value in values.items():
    print(f"{key}: {value!r}", flush=True)

expected = {
    "device": "wrone_virtual_mic_a11y",
    "sample_rate": 48000.0,
    "max_recording_seconds": 30.0,
    "language": "en",
    "num_threads": 6.0,
    "endpoint_silence_ms": 2500.0,
    "voice": "bf_emma",
    "speed": 1.25,
    "history_limit": 250.0,
}
bad = {key: (value, expected[key]) for key, value in values.items() if value != expected[key]}
if bad:
    print("FAIL mismatched reopened values:", bad, flush=True)
    sys.exit(1)
print("PASS reopened values match saved draft", flush=True)
