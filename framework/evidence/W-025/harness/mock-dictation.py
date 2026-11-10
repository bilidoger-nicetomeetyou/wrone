#!/usr/bin/env python3
"""Send one mock dictation over the Wrone IPC socket.

Prints event names and text lengths only: transcript content must not end up
in the evidence log. Does not send shutdown, so the service stays supervised.
"""
import json
import socket
import sys
import time
import uuid

socket_path = sys.argv[1]
stream = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
stream.settimeout(15)
stream.connect(socket_path)
buffer = b""


def send(request):
    request_id = str(uuid.uuid4())
    envelope = {
        "version": 1,
        "packet": {"kind": "request", "id": request_id, "request": request},
    }
    stream.sendall((json.dumps(envelope) + "\n").encode())
    return request_id


def read_envelope():
    global buffer
    while b"\n" not in buffer:
        chunk = stream.recv(65536)
        if not chunk:
            raise RuntimeError("daemon closed the socket")
        buffer += chunk
    line, _, buffer = buffer.partition(b"\n")
    return json.loads(line)


def note(event):
    print(
        "event",
        event.get("type"),
        "text_len",
        len(event.get("text", "") or ""),
    )


def wait_response(request_id):
    while True:
        packet = read_envelope()["packet"]
        if packet["kind"] == "event":
            note(packet["event"])
            continue
        if packet["kind"] == "response" and packet["id"] == request_id:
            response = packet["response"]
            if response["type"] == "error":
                raise RuntimeError(
                    f"request failed: {response.get('code')}: {response.get('message')}"
                )
            return


def wait_final(deadline):
    while time.monotonic() < deadline:
        packet = read_envelope()["packet"]
        if packet["kind"] == "event":
            event = packet["event"]
            note(event)
            if event.get("type") == "final_text":
                print("final_text_present=yes used_llm=" + str(event.get("used_llm")))
                return
    raise TimeoutError("no final_text event")


wait_response(send({"type": "hello", "client": "w025-systemd-journal"}))
wait_response(send({"type": "start_dictation", "mode": "toggle"}))
time.sleep(0.3)
wait_response(send({"type": "stop_dictation"}))
wait_final(time.monotonic() + 15)
stream.close()
