#!/usr/bin/env python3
"""W-040 focus/keystroke/screenshot bridge for the GNOME Wayland guest.

Same protocol as W-023's input-bridge.py, plus `shot`:

  {"cmd": "alt-tab"}
  {"cmd": "key", "keys": "esc"}
  {"cmd": "keys", "keys": ["h","i"]}
  {"cmd": "shot", "name": "w040-s1-mic"}  -> {"ok": true, "path": "/vm/shots/....png"}
  {"cmd": "ping"}

Runs inside the wrone-vm-w040 runner container where /vm/qmp.sock lives.
"""
import json
import pathlib
import socket
import sys
import threading
import time

sys.path.insert(0, "/vm")
import vmctl  # noqa: E402

HOST = "0.0.0.0"
PORT = 8877
SHOTS = pathlib.Path("/vm/shots")


def send_keys(sock, keys: list[str]) -> None:
    for key in keys:
        vmctl.hmp(sock, f"sendkey {key}")


def screenshot(sock, name: str) -> str:
    SHOTS.mkdir(parents=True, exist_ok=True)
    stem = name or f"shot-{int(time.time())}"
    tmp = SHOTS / f"{stem}.ppm"
    dest = SHOTS / f"{stem}.png"
    vmctl.command(sock, "screendump", {"filename": str(tmp)})
    for _ in range(50):
        if tmp.exists() and tmp.stat().st_size > 0:
            break
        time.sleep(0.1)
    vmctl.write_png(tmp.read_bytes(), dest)
    tmp.unlink(missing_ok=True)
    return str(dest)


def serve_connection(conn: socket.socket) -> None:
    with conn:
        conn.settimeout(15)
        handle = conn.makefile("rwb", buffering=0)
        try:
            line = handle.readline()
        except OSError:
            return
        if not line:
            return
        extra = {}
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
                elif cmd == "shot":
                    extra["path"] = screenshot(sock, request.get("name", ""))
                elif cmd == "ping":
                    pass
                else:
                    raise ValueError(f"unknown cmd: {cmd!r}")
            finally:
                sock.sock.close()
            reply = {"ok": True, **extra}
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
