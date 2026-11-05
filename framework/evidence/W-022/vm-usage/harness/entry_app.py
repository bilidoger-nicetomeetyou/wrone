#!/usr/bin/env python3
"""Minimal GTK4 entry used to observe real IBus commits inside the test VM."""

import os
import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk  # noqa: E402

OUT = os.environ.get("WRONE_ENTRY_OUT", "/tmp/wrone-entry.txt")


class EntryApp(Gtk.Application):
    def __init__(self) -> None:
        super().__init__(application_id="dev.wrone.ImeTest")

    def do_activate(self) -> None:  # noqa: N802 (GTK override name)
        window = Gtk.ApplicationWindow(application=self, title="Wrone IBus Test")
        window.set_default_size(900, 180)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        box.set_margin_top(16)
        box.set_margin_bottom(16)
        box.set_margin_start(16)
        box.set_margin_end(16)

        label = Gtk.Label(label="Focus this entry; Wrone should commit the transcript here.")
        label.set_xalign(0.0)

        self.entry = Gtk.Entry()
        self.entry.set_hexpand(True)
        self.entry.set_placeholder_text("Waiting for dictation...")
        self.entry.connect("changed", self._on_changed)

        box.append(label)
        box.append(self.entry)
        window.set_child(box)
        window.present()
        self.entry.grab_focus()
        GLib.timeout_add(300, self._focus_entry)
        print("entry-app: presented", flush=True)

    def _focus_entry(self) -> bool:
        self.entry.grab_focus()
        return False

    def _on_changed(self, entry: Gtk.Entry) -> None:
        text = entry.get_text()
        with open(OUT, "w", encoding="utf-8") as handle:
            handle.write(text)
        print(f"entry-app: {text!r}", flush=True)


def main() -> int:
    app = EntryApp()
    return app.run(sys.argv)


if __name__ == "__main__":
    raise SystemExit(main())
