#!/usr/bin/env python3
"""Unit tests for the shared JSON-lines IPC helper."""

import json
import socket
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from wrone_ipc import IpcClient, IpcError  # noqa: E402


class ScriptedServer:
    """Accept one client and send a fixed sequence of packets."""

    def __init__(self, packets: list[dict], *, hold: float = 0.0) -> None:
        self.tempdir = tempfile.TemporaryDirectory()
        self.path = Path(self.tempdir.name) / "daemon.sock"
        self.packets = packets
        self.hold = hold
        self.received: list[dict] = []
        self._ready = threading.Event()
        self._thread = threading.Thread(target=self._serve, daemon=True)
        self._thread.start()
        self._ready.wait(2)

    def _serve(self) -> None:
        server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        server.bind(str(self.path))
        server.listen(1)
        self._ready.set()
        try:
            conn, _ = server.accept()
        except OSError:
            server.close()
            return
        with conn:
            buffer = b""
            while True:
                while b"\n" not in buffer:
                    chunk = conn.recv(65536)
                    if not chunk:
                        server.close()
                        return
                    buffer += chunk
                line, _, buffer = buffer.partition(b"\n")
                request = json.loads(line)
                self.received.append(request)
                request_id = request["packet"]["id"]
                for packet in self.packets:
                    packet = json.loads(json.dumps(packet).replace("<rid>", request_id))
                    conn.sendall(
                        (json.dumps({"version": 1, "packet": packet}) + "\n").encode()
                    )
                if self.hold:
                    time.sleep(self.hold)
        server.close()

    def close(self) -> None:
        self._thread.join(timeout=3)
        self.tempdir.cleanup()


class RequestTest(unittest.TestCase):
    def test_wait_final_accepts_response_then_event(self) -> None:
        server = ScriptedServer(
            [
                {"kind": "response", "id": "<rid>", "response": {"type": "ok"}},
                {
                    "kind": "event",
                    "event": {"type": "final_text", "text": "hello", "used_llm": False},
                },
            ]
        )
        try:
            with IpcClient(str(server.path), timeout=2) as client:
                response, events = client.request(
                    {"type": "stop_dictation"}, wait_final=True
                )
            self.assertEqual(response["type"], "ok")
            self.assertEqual(events[-1]["type"], "final_text")
        finally:
            server.close()

    def test_wait_final_accepts_event_then_response(self) -> None:
        server = ScriptedServer(
            [
                {
                    "kind": "event",
                    "event": {"type": "final_text", "text": "hello", "used_llm": False},
                },
                {"kind": "response", "id": "<rid>", "response": {"type": "ok"}},
            ]
        )
        try:
            with IpcClient(str(server.path), timeout=2) as client:
                response, events = client.request(
                    {"type": "stop_dictation"}, wait_final=True
                )
            self.assertEqual(response["type"], "ok")
            self.assertEqual(events[0]["type"], "final_text")
        finally:
            server.close()

    def test_wait_final_times_out_without_final_text(self) -> None:
        server = ScriptedServer(
            [{"kind": "response", "id": "<rid>", "response": {"type": "ok"}}],
            hold=1.0,
        )
        try:
            with IpcClient(str(server.path), timeout=2) as client:
                with self.assertRaises(IpcError):
                    client.request({"type": "stop_dictation"}, timeout=0.2, wait_final=True)
        finally:
            server.close()

    def test_error_response_is_returned_and_request_ok_raises(self) -> None:
        server = ScriptedServer(
            [
                {
                    "kind": "response",
                    "id": "<rid>",
                    "response": {
                        "type": "error",
                        "code": "busy",
                        "message": "a configuration update is in progress",
                    },
                }
            ]
        )
        try:
            with IpcClient(str(server.path), timeout=2) as client:
                response, _ = client.request({"type": "start_dictation"})
                self.assertEqual(response["code"], "busy")
                with self.assertRaises(IpcError):
                    client.request_ok({"type": "start_dictation"})
        finally:
            server.close()


class EventTest(unittest.TestCase):
    def test_wait_for_event_skips_unrelated_events(self) -> None:
        server = ScriptedServer(
            [
                {"kind": "response", "id": "<rid>", "response": {"type": "ok"}},
                {
                    "kind": "event",
                    "event": {"type": "state_changed", "state": "listening"},
                },
                {
                    "kind": "event",
                    "event": {"type": "error", "message": "daemon unavailable"},
                },
            ],
            hold=0.5,
        )
        try:
            with IpcClient(str(server.path), timeout=2) as client:
                client.request({"type": "start_dictation"}, timeout=2)
                event = client.wait_for_event("error", timeout=2)
            self.assertEqual(event["message"], "daemon unavailable")
        finally:
            server.close()

    def test_wait_for_event_times_out(self) -> None:
        server = ScriptedServer(
            [{"kind": "response", "id": "<rid>", "response": {"type": "ok"}}],
            hold=1.0,
        )
        try:
            with IpcClient(str(server.path), timeout=2) as client:
                client.request({"type": "get_state"}, timeout=2)
                with self.assertRaises(IpcError):
                    client.wait_for_event("error", timeout=0.2)
        finally:
            server.close()


if __name__ == "__main__":
    unittest.main()
