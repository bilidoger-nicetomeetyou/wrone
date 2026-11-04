#!/usr/bin/env python3
"""Daemon IPC smoke test for W-015.

Exercises the real Unix-socket JSON-Lines surface against `wrone daemon`:
handshake, start, stop, FinalText event, idle state, and clean shutdown.

Usage: smoke_mock.py <socket-path> [--timeout 8] [--hold 0.2]
                      [--expect TEXT] [--keep-running]
"""

import json
import socket
import sys
import time
import uuid


def send(sock, request, stream):
    envelope = {
        "version": 1,
        "packet": {
            "kind": "request",
            "id": str(uuid.uuid4()),
            "request": request,
        },
    }
    sock.sendall((json.dumps(envelope) + "\n").encode())
    return read_response(sock, stream)


def read_response(sock, stream):
    while True:
        line = stream.readline()
        if not line:
            raise RuntimeError("daemon closed the connection")
        envelope = json.loads(line)
        packet = envelope["packet"]
        if packet["kind"] == "response":
            return packet["response"]
        if packet["kind"] == "event":
            event = packet["event"]
            if event["type"] == "error":
                raise RuntimeError(f"daemon event error: {event['message']}")
            # Events may arrive while waiting for a response; keep reading.


def wait_final_text(sock, stream, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        line = stream.readline()
        if not line:
            raise RuntimeError("daemon closed the connection before FinalText")
        envelope = json.loads(line)
        packet = envelope["packet"]
        if packet["kind"] != "event":
            continue
        event = packet["event"]
        if event["type"] == "final_text":
            return event
        if event["type"] == "error":
            raise RuntimeError(f"daemon event error: {event['message']}")
    raise TimeoutError("timed out waiting for FinalText")


def main():
    if len(sys.argv) < 2:
        print("usage: smoke_mock.py <socket-path> [--timeout SECONDS]", file=sys.stderr)
        return 2
    socket_path = sys.argv[1]
    timeout = 8.0
    if "--timeout" in sys.argv:
        timeout = float(sys.argv[sys.argv.index("--timeout") + 1])
    hold = 0.2
    if "--hold" in sys.argv:
        hold = float(sys.argv[sys.argv.index("--hold") + 1])
    expect = None
    if "--expect" in sys.argv:
        expect = sys.argv[sys.argv.index("--expect") + 1]
    keep_running = "--keep-running" in sys.argv

    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(timeout)
    sock.connect(socket_path)
    stream = sock.makefile("r", encoding="utf-8")

    hello = send(sock, {"type": "hello", "client": "w015-smoke"}, stream)
    assert hello["type"] == "hello", hello
    assert hello["protocol_version"] == 1, hello
    print(f"hello: {hello['server']} protocol v{hello['protocol_version']}")

    state = send(sock, {"type": "get_state"}, stream)
    assert state["type"] == "state" and state["state"] == "idle", state
    print(f"state: {state['state']}")

    started = send(sock, {"type": "start_dictation", "mode": "toggle"}, stream)
    assert started["type"] == "ok", started
    print("start: ok")

    # Let the capture backend deliver audio, then stop by IPC.
    time.sleep(hold)
    stopped = send(sock, {"type": "stop_dictation"}, stream)
    assert stopped["type"] == "ok", stopped
    print("stop: ok")

    final = wait_final_text(sock, stream, timeout)
    assert final["text"], "FinalText must not be empty"
    if expect:
        assert expect in final["text"], f"{expect!r} not in {final['text']!r}"
    print(f"final_text: {final['text']} (used_llm={final['used_llm']})")

    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        state = send(sock, {"type": "get_state"}, stream)
        if state["type"] == "state" and state["state"] == "idle":
            break
        time.sleep(0.05)
    else:
        raise TimeoutError("pipeline did not return to idle after FinalText")
    print(f"state: {state['state']}")

    if keep_running:
        print("keep-running: leaving the daemon up for signal tests")
        sock.close()
        return 0

    shutdown = send(sock, {"type": "shutdown"}, stream)
    assert shutdown["type"] == "ok", shutdown
    print("shutdown: ok")
    sock.close()
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as err:  # noqa: BLE001 - smoke script reports and exits
        print(f"SMOKE FAILED: {err}", file=sys.stderr)
        sys.exit(1)
