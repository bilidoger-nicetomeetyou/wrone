#!/usr/bin/env python3
"""Instrumented GTK4 client for W-023.

Text received through the real IBus commit path lands in a Gtk.TextBuffer or
Gtk.Entry and is logged to `app-insert.jsonl` with monotonic timestamps, so the
stress harness can tell which window received committed text.

  app.py --name A --type text        # editable TextView
  app.py --name PASSWORD --type password
  app.py --name PIN --type pin
  app.py --name TERMINAL --type terminal   # Gtk.Entry reporting TERMINAL purpose
"""
import argparse
import json
import os
import pathlib
import time

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk  # noqa: E402

EVIDENCE = pathlib.Path(os.environ.get("WRONE_EVIDENCE", "/home/user/wrone-evidence"))
LOG = EVIDENCE / "logs" / "app-insert.jsonl"


def log(record: dict) -> None:
    LOG.parent.mkdir(parents=True, exist_ok=True)
    record["ts"] = time.time()
    record["mono"] = time.monotonic()
    # Line buffering keeps the stress harness from reading a stale log while
    # the app is still running.
    with LOG.open("a", buffering=1) as handle:
        handle.write(json.dumps(record, ensure_ascii=False) + "\n")


PURPOSES = {
    "password": Gtk.InputPurpose.PASSWORD,
    "pin": Gtk.InputPurpose.PIN,
    "terminal": Gtk.InputPurpose.TERMINAL,
}


class WroneWindow(Gtk.ApplicationWindow):
    def __init__(self, application: Gtk.Application, name: str, kind: str):
        super().__init__(application=application, title=f"Wrone {name}")
        self.name = name
        self.kind = kind
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        box.set_margin_top(10)
        box.set_margin_bottom(10)
        box.set_margin_start(10)
        box.set_margin_end(10)
        label = Gtk.Label(label=f"{name} ({kind})")
        box.append(label)

        if kind == "text":
            self.view = Gtk.TextView()
            self.view.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
            self.buffer = self.view.get_buffer()
            self.buffer.connect("insert-text", self._on_text_insert)
            box.append(self.view)
        else:
            self.entry = Gtk.Entry()
            self.entry.set_input_purpose(PURPOSES[kind])
            self.entry.connect("insert-text", self._on_entry_insert)
            box.append(self.entry)

        self.set_child(box)
        self.set_default_size(420, 240)
        self.connect("notify::is-active", self._on_active)
        self.connect("destroy", self._on_destroy)

    # GtkTextBuffer: (buffer, iter, text, length)
    def _on_text_insert(self, buffer, _iter, text, _length):
        log({"kind": "insert", "window": self.name, "text": text})

    # GtkEditable: (editable, text, length, position) in GTK4
    def _on_entry_insert(self, _editable, text, _length=None, _position=None):
        log({"kind": "insert", "window": self.name, "text": text})

    def _on_active(self, *_args):
        log({"kind": "active", "window": self.name, "active": self.is_active()})

    def _on_destroy(self, *_args):
        log({"kind": "closed", "window": self.name})


class Application(Gtk.Application):
    def __init__(self, name: str, kind: str):
        super().__init__(application_id=f"dev.wrone.w023.{name.lower()}")
        self.wrone_name = name
        self.wrone_kind = kind
        self.window = None

    def do_activate(self):
        if self.window is None:
            self.window = WroneWindow(self, self.wrone_name, self.wrone_kind)
            self.window.connect("destroy", self._on_window_destroyed)
        self.window.present()
        log({"kind": "started", "window": self.wrone_name})

    def _on_window_destroyed(self, *_args):
        # Gtk.Application keeps the process alive for D-Bus activation; clear the
        # stale window so a later activation creates a fresh one.
        self.window = None


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--name", required=True)
    parser.add_argument(
        "--type", default="text", choices=["text", "password", "pin", "terminal"]
    )
    args = parser.parse_args()
    return Application(args.name, args.type).run([])


if __name__ == "__main__":
    raise SystemExit(main())
