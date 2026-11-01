#!/usr/bin/env bash
# W-004 acceptance gate: component XML + no-sudo install/uninstall.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

TMP="$(mktemp -d /tmp/opencode/wrone-w004.XXXXXX)"
trap 'rm -rf "$TMP"' EXIT

echo "== XML parses and required fields =="
python3 - packaging/wrone-ibus.component.xml <<'PY'
import sys
import xml.etree.ElementTree as ET

root = ET.parse(sys.argv[1]).getroot()
assert root.tag == "component", root.tag
component_name = root.findtext("name")
exec_line = root.findtext("exec") or ""
assert component_name == "org.freedesktop.IBus.wrone", component_name
assert "@WRONE_IBUS_BIN@" in exec_line, exec_line
assert exec_line.endswith(" --ibus"), exec_line

engine = root.find("engines/engine")
assert engine is not None, "missing <engine>"
for field in (
    "name",
    "language",
    "license",
    "author",
    "layout",
    "longname",
    "description",
    "rank",
    "icon",
):
    value = engine.findtext(field)
    assert value not in (None, ""), f"missing engine field: {field}"

assert engine.findtext("name") == "wrone"
assert engine.findtext("language") == "zh"
assert engine.findtext("layout") == "us"
assert engine.findtext("rank") == "50"
assert root.findtext("license"), "missing component license"
assert root.findtext("author"), "missing component author"
names = [e.findtext("name") for e in root.findall("engines/engine")]
assert names == ["wrone"], f"engine names must be unique to wrone: {names}"
print("component:", component_name)
print("engine:", engine.findtext("name"), engine.findtext("language"),
      engine.findtext("layout"), "rank", engine.findtext("rank"))
PY

echo "== shell syntax =="
bash -n packaging/install-ime.sh
bash -n packaging/uninstall-ime.sh

echo "== dry-run writes nothing =="
bash packaging/install-ime.sh --bin /bin/true --data-home "$TMP/dry" --dry-run
[[ ! -e "$TMP/dry/ibus/component/wrone-ibus.component.xml" ]]

echo "== install into isolated data home =="
mkdir -p "$TMP/data/ibus/component"
cat >"$TMP/data/ibus/component/other-engine.component.xml" <<'XML'
<?xml version="1.0" encoding="utf-8"?>
<component><name>org.example.Other</name><exec>/bin/false</exec><engines/></component>
XML
bash packaging/install-ime.sh --bin /bin/true --data-home "$TMP/data"
INSTALLED="$TMP/data/ibus/component/wrone-ibus.component.xml"
[[ -f "$INSTALLED" ]]
[[ "$(stat -c '%a' "$INSTALLED")" == "644" ]]
grep -q '<exec>/bin/true --ibus</exec>' "$INSTALLED"
python3 -c "import xml.etree.ElementTree as ET, sys; ET.parse(sys.argv[1])" "$INSTALLED"
ls -l "$TMP/data/ibus/component"

echo "== reinstall is idempotent =="
cp "$INSTALLED" "$TMP/first.xml"
bash packaging/install-ime.sh --bin /bin/true --data-home "$TMP/data"
cmp "$TMP/first.xml" "$INSTALLED"

echo "== uninstall removes only our component =="
bash packaging/uninstall-ime.sh --data-home "$TMP/data"
[[ ! -e "$INSTALLED" ]]
[[ -f "$TMP/data/ibus/component/other-engine.component.xml" ]]
find "$TMP/data/ibus/component" -type f -printf '%f\n'

echo "== uninstall is safe when nothing is installed =="
bash packaging/uninstall-ime.sh --data-home "$TMP/data"

echo "== systemd drop-in path is rendered without touching the session =="
mkdir -p "$TMP/bin"
cat >"$TMP/bin/ibus" <<'SH'
#!/usr/bin/env bash
echo "ibus $*" >>"$WRONE_TEST_LOG"
exit 0
SH
cat >"$TMP/bin/systemctl" <<'SH'
#!/usr/bin/env bash
echo "systemctl $*" >>"$WRONE_TEST_LOG"
exit 0
SH
chmod +x "$TMP/bin/ibus" "$TMP/bin/systemctl"
export WRONE_TEST_LOG="$TMP/calls.log"
PATH="$TMP/bin:$PATH" XDG_CONFIG_HOME="$TMP/config" \
  bash packaging/install-ime.sh --bin /bin/true --data-home "$TMP/data2" --systemd-dropin
DROPIN="$TMP/config/systemd/user/org.freedesktop.IBus.session.GNOME.service.d/wrone-component.conf"
[[ -f "$DROPIN" ]]
grep -q "Environment=IBUS_COMPONENT_PATH=$TMP/data2/ibus/component:/usr/share/ibus/component" "$DROPIN"
grep -q "ibus write-cache" "$TMP/calls.log"
grep -q "systemctl --user try-restart org.freedesktop.IBus.session.GNOME.service" "$TMP/calls.log"
grep -q "systemctl --user daemon-reload" "$TMP/calls.log"

PATH="$TMP/bin:$PATH" XDG_CONFIG_HOME="$TMP/config" \
  bash packaging/uninstall-ime.sh --data-home "$TMP/data2" --systemd-dropin
[[ ! -e "$DROPIN" ]]
[[ ! -e "$TMP/data2/ibus/component/wrone-ibus.component.xml" ]]

echo "W-004 PASS"
