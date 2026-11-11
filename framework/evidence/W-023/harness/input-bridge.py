#!/usr/bin/env python3
"""Focus/keystroke injection bridge for the W-023 Wayland guest.

GNOME Wayland does not implement the wlr virtual-keyboard protocol, so `wtype`
cannot inject Alt+Tab (or any key) into the session.  QEMU's QMP `sendkey`
injects at the emulated keyboard, which the compositor accepts.

This bridge runs inside the runner container (where /vm/qmp.sock lives) and
listens on 127.0.0.1:8877.  The guest reaches it through QEMU user networking
at 10.0.2.2:8877.  Protocol: one JSON object per line, one reply per line.

  {"cmd": "alt-tab"}                 -> switch focus to the previous window
  {"cmd": "key", "keys": "esc"}      -> sendkey esc
  {"cmd": "keys", "keys": ["h","i"]} -> one sendkey per element
  {"cmd": "ping"}                    -> {"ok": true}

Timing matters: the stress matrix switches focus inside a 0-240 ms window
around the commit candidate, so each request must complete in a few ms.
"""
import json
import socket
import sys
import threading

sys.path.insert(0, "/vm")
import vmctl  # noqa: E402

HOST = "0.0.0.0"
PORT = 8877


def send_keys(sock, keys: list[str]) -> None:
    for key in keys:
        vmctl.hmp(sock, f"sendkey {key}")


def serve_connection(conn: socket.socket) -> None:
    with conn:
        conn.settimeout(10)
        handle = conn.makefile("rwb", buffering=0)
        try:
            line = handle.readline()
        except OSError:
            return
        if not line:
            return
        try:
            request = json.loads(line)
            sock = vmctl.connect()
            try:
                cmd = request.get("cmd")
                if cmd == "alt-tab":
                    send_keys(sock, ["alt-tab"])
                elif cmd == "key":
                    send_keys(sock, [request["keys"]])
                elif cmd == "keys":
                    send_keys(sock, list(request["keys"]))
                elif cmd == "ping":
                    pass
                else:
                    raise ValueError(f"unknown cmd: {cmd!r}")
            finally:
                sock.sock.close()
            reply = {"ok": True}
        except Exception as exc:  # noqa: BLE001 - report every failure to caller
            reply = {"ok": False, "error": str(exc)}
        try:
            handle.write((json.dumps(reply) + "\n").encode())
        except OSError:
            pass


def main() -> int:
    server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind((HOST, PORT))
    server.listen(16)
    print(f"input-bridge listening on {HOST}:{PORT}", flush=True)
    while True:
        conn, _addr = server.accept()
        threading.Thread(target=serve_connection, args=(conn,), daemon=True).start()


if __name__ == "__main__":
    raise SystemExit(main())
