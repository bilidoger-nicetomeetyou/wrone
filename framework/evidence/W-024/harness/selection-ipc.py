import json
import os
import socket
import time
import uuid

SOCKET = os.environ["WRONE_SOCKET"]


def encode(request):
    return (
        json.dumps(
            {
                "version": 1,
                "packet": {
                    "kind": "request",
                    "id": str(uuid.uuid4()),
                    "request": request,
                },
            }
        )
        + "\n"
    ).encode()


def read_until_idle(sock, seconds=1.0):
    sock.settimeout(0.2)
    deadline = time.time() + seconds
    buffer = b""
    while time.time() < deadline:
        try:
            chunk = sock.recv(65536)
        except socket.timeout:
            continue
        if not chunk:
            print("connection closed", flush=True)
            return
        buffer += chunk
        while b"\n" in buffer:
            line, buffer = buffer.split(b"\n", 1)
            if not line.strip():
                continue
            packet = json.loads(line)["packet"]
            print(packet.get("kind"), packet.get("response", packet.get("event")), flush=True)


with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
    sock.settimeout(5)
    sock.connect(SOCKET)
    sock.sendall(encode({"type": "hello", "client": "w024-selection"}))
    read_until_idle(sock)
    sock.sendall(encode({"type": "speak", "text": None, "source": "selection"}))
    read_until_idle(sock, 1.5)
    sock.sendall(encode({"type": "speak", "text": None, "source": "last_transcript"}))
    read_until_idle(sock, 1.5)
    sock.sendall(encode({"type": "stop_speaking"}))
    read_until_idle(sock, 1.5)
    sock.sendall(encode({"type": "shutdown"}))
    time.sleep(0.3)
