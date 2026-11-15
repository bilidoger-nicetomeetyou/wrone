#!/usr/bin/env python3
"""Minimal daemon stand-in for the W-037 tray failure-path test.

The tray opens one long-lived connection for `GetState` events and one
short-lived connection per menu action. This fake answers `speak` with the
same `ipc` error the real daemon returns before the first committed
transcript, and every other action with `Ok`, so the test can assert which
actions produce a visible notification.
"""

from __future__ import annotations

import json
import os
import socket
import threading
import time

SOCKET = os.environ["WRONE_SOCKET"]


def respond(request_id: str, response: dict) -> bytes:
    return (
        json.dumps(
            {
                "version": 1,
                "packet": {
                    "kind": "response",
                    "id": request_id,
                    "response": response,
                },
            }
        )
        + "\n"
    ).encode()


def handle(conn: socket.socket) -> None:
    with conn:
        reader = conn.makefile("rb")
        try:
            while True:
                line = reader.readline()
                if not line:
                    return
                request = json.loads(line)["packet"]
                request_id = request["id"]
                kind = (request.get("request") or {}).get("type")
                if kind == "get_state":
                    conn.sendall(
                        respond(
                            request_id,
                            {"type": "state", "state": "idle", "playback": "idle"},
                        )
                    )
                    # Keep the event stream open like the real daemon.
                    time.sleep(30)
                    return
                if kind == "speak":
                    conn.sendall(
                        respond(
                            request_id,
                            {
                                "type": "error",
                                "code": "ipc",
                                "message": (
                                    "no committed transcript is available yet"
                                ),
                            },
                        )
                    )
                    return
                conn.sendall(respond(request_id, {"type": "ok"}))
                return
        except (BrokenPipeError, ConnectionResetError):
            return


if os.path.exists(SOCKET):
    os.unlink(SOCKET)
listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
listener.bind(SOCKET)
os.chmod(SOCKET, 0o600)
listener.listen(8)
print(f"fake daemon listening on {SOCKET}", flush=True)
while True:
    conn, _ = listener.accept()
    threading.Thread(target=handle, args=(conn,), daemon=True).start()
