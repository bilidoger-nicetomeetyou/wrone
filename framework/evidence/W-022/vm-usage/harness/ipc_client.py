#!/usr/bin/env python3
"""Small IPC client for the wrone daemon (protocol v1, JSON lines)."""

import argparse
import json
import os
import socket
import sys
import time
import uuid


def socket_path() -> str:
    explicit = os.environ.get("WRONE_SOCKET")
    if explicit:
        return explicit
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    if not runtime:
        raise SystemExit("XDG_RUNTIME_DIR is not set and WRONE_SOCKET is empty")
    return os.path.join(runtime, "wrone", "daemon.sock")


def make_request(name: str, args: argparse.Namespace) -> dict:
    if name == "hello":
        return {"type": "hello", "client": "vm-usage-test"}
    if name == "state":
        return {"type": "get_state"}
    if name == "start":
        return {"type": "start_dictation", "mode": args.mode}
    if name == "stop":
        return {"type": "stop_dictation"}
    if name == "cancel":
        return {"type": "cancel"}
    if name == "speak":
        return {"type": "speak", "text": args.text, "source": "explicit"}
    if name == "stop-speaking":
        return {"type": "stop_speaking"}
    raise SystemExit(f"unknown request: {name}")


def run(args: argparse.Namespace) -> int:
    request = make_request(args.name, args)
    request_id = str(uuid.uuid4())
    envelope = {
        "version": 1,
        "packet": {"kind": "request", "id": request_id, "request": request},
    }

    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(0.5)
    sock.connect(socket_path())
    sock.sendall((json.dumps(envelope) + "\n").encode())

    deadline = time.time() + args.timeout
    response_seen = False
    final_text = None
    buffer = b""
    while time.time() < deadline:
        try:
            chunk = sock.recv(65536)
        except socket.timeout:
            if response_seen and not args.wait_final:
                break
            continue
        if not chunk:
            break
        buffer += chunk
        while b"\n" in buffer:
            line, buffer = buffer.split(b"\n", 1)
            if not line.strip():
                continue
            packet = json.loads(line)
            body = packet.get("packet", {})
            kind = body.get("kind")
            if kind == "response" and body.get("id") == request_id:
                response_seen = True
                print(
                    "RESPONSE "
                    + json.dumps(body.get("response"), ensure_ascii=False, sort_keys=True),
                    flush=True,
                )
            elif kind == "event":
                event = body.get("event", {})
                print("EVENT " + json.dumps(event, ensure_ascii=False, sort_keys=True), flush=True)
                if event.get("type") == "final_text":
                    final_text = event.get("text")
            elif kind == "response":
                print(
                    "OTHER "
                    + json.dumps(body.get("response"), ensure_ascii=False, sort_keys=True),
                    flush=True,
                )
        if response_seen and not args.wait_final:
            break
        if final_text is not None:
            break

    sock.close()
    if args.wait_final:
        if final_text is None:
            print("TIMEOUT waiting for final_text", file=sys.stderr)
            return 1
        print("FINAL " + json.dumps(final_text, ensure_ascii=False), flush=True)
    return 0 if response_seen else 1


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "name",
        choices=["hello", "state", "start", "stop", "cancel", "speak", "stop-speaking"],
    )
    parser.add_argument("--mode", default="toggle", choices=["toggle", "push_to_talk"])
    parser.add_argument("--text", default="你好，世界。")
    parser.add_argument("--timeout", type=float, default=2.0)
    parser.add_argument("--wait-final", action="store_true")
    return parser.parse_args()


if __name__ == "__main__":
    raise SystemExit(run(parse_args()))
