import json
import os
import socket
import threading
import time
import uuid

SOCKET = os.environ["WRONE_SOCKET"]
STATES = ["idle", "listening", "finalizing", "rewriting", "committing", "speaking", "error", "idle"]


def encode_response(request_id, state):
    return (
        json.dumps(
            {
                "version": 1,
                "packet": {
                    "kind": "response",
                    "id": request_id,
                    "response": {"type": "state", "state": state, "playback": "idle"},
                },
            }
        )
        + "\n"
    ).encode()


def encode_event(state):
    return (
        json.dumps(
            {
                "version": 1,
                "packet": {
                    "kind": "event",
                    "event": {"type": "state_changed", "state": state},
                },
            }
        )
        + "\n"
    ).encode()


def handle(conn):
    with conn:
        reader = conn.makefile("rb")
        try:
            line = reader.readline()
            if not line:
                return
            request = json.loads(line)["packet"]
            request_id = request["id"]
            if request["request"].get("type") != "get_state":
                return
            conn.sendall(encode_response(request_id, "idle"))
            for state in STATES:
                time.sleep(0.7)
                conn.sendall(encode_event(state))
            time.sleep(30)
        except (BrokenPipeError, ConnectionResetError):
            pass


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
