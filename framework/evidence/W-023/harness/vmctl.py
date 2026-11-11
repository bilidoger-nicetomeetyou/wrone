#!/usr/bin/env python3
"""Minimal QMP client for the W-023 VM.

Usage:
  vmctl.py hmp 'sendkey alt-tab'
  vmctl.py shot /vm/shots/name.ppm
  vmctl.py status

Runs inside the wrone-vm-runner container where the QMP socket lives at
/vm/qmp.sock. Screenshots are QEMU PPM; PNG conversion uses only the stdlib.
"""
import json
import socket
import sys
import time
import zlib
from pathlib import Path

QMP = Path("/vm/qmp.sock")


class Qmp:
    def __init__(self, sock: socket.socket, file):
        self.sock = sock
        self.file = file


def connect() -> Qmp:
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(10)
    sock.connect(str(QMP))
    f = sock.makefile("rwb", buffering=0)

    def recv():
        line = f.readline()
        if not line:
            raise SystemExit("QMP closed the connection")
        return json.loads(line)

    recv()  # greeting
    f.write(b'{"execute":"qmp_capabilities"}\n')
    while True:
        msg = recv()
        if "return" in msg:
            break
    return Qmp(sock, f)


def command(sock: Qmp, name: str, args: dict | None = None):
    payload = {"execute": name}
    if args is not None:
        payload["arguments"] = args
    sock.file.write((json.dumps(payload) + "\n").encode())
    while True:
        msg = json.loads(sock.file.readline())
        if "return" in msg:
            return msg["return"]
        if "error" in msg:
            raise SystemExit(f"QMP error: {msg['error']}")


def hmp(sock: Qmp, line: str) -> str:
    return command(
        sock, "human-monitor-command", {"command-line": line}
    )


def write_png(ppm: bytes, dest: Path) -> None:
    # P6\n<w> <h>\n<max>\n<rgb bytes>
    if not ppm.startswith(b"P6"):
        raise SystemExit("unsupported screenshot format")
    fields = []
    index = 2
    while len(fields) < 3:
        while index < len(ppm) and ppm[index : index + 1].isspace():
            index += 1
        if ppm[index : index + 1] == b"#":
            while ppm[index : index + 1] not in (b"\n", b""):
                index += 1
            continue
        start = index
        while index < len(ppm) and not ppm[index : index + 1].isspace():
            index += 1
        fields.append(int(ppm[start:index]))
    index += 1
    width, height, _maxval = fields
    pixels = ppm[index:]
    stride = width * 3
    raw = b"".join(
        b"\x00" + pixels[row * stride : (row + 1) * stride] for row in range(height)
    )

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (
            len(data).to_bytes(4, "big")
            + kind
            + data
            + zlib.crc32(kind + data).to_bytes(4, "big")
        )

    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", width.to_bytes(4, "big") + height.to_bytes(4, "big") + b"\x08\x02\x00\x00\x00")
        + chunk(b"IDAT", zlib.compress(raw, 6))
        + chunk(b"IEND", b"")
    )
    dest.write_bytes(png)


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    action = sys.argv[1]
    sock = connect()
    try:
        if action == "hmp":
            print(hmp(sock, " ".join(sys.argv[2:])))
        elif action == "shot":
            dest = Path(sys.argv[2])
            dest.parent.mkdir(parents=True, exist_ok=True)
            tmp = dest.with_suffix(".ppm")
            command(sock, "screendump", {"filename": str(tmp)})
            # QEMU writes the file asynchronously; poll briefly.
            for _ in range(50):
                if tmp.exists() and tmp.stat().st_size > 0:
                    break
                time.sleep(0.1)
            write_png(tmp.read_bytes(), dest)
            tmp.unlink(missing_ok=True)
            print(dest)
        elif action == "status":
            print(json.dumps(command(sock, "query-status")))
        else:
            print(f"unknown action: {action}")
            return 2
    finally:
        sock.sock.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
