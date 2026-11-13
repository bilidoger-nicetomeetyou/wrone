#!/usr/bin/env python3
"""Minimal JSON-lines IPC client for the Wrone daemon.

Protocol v1: one JSON object per line, tagged by `packet.kind`. This helper is
shared by the soak and fault-injection scripts. It deliberately never prints
transcript text: evidence logs must not contain user content (F-03).
"""

from __future__ import annotations

import argparse
import json
import os
import socket
import sys
import time
import uuid

PROTOCOL_VERSION = 1


class IpcError(RuntimeError):
    """Connection, protocol or timeout failure."""


def default_socket() -> str:
    explicit = os.environ.get("WRONE_SOCKET")
    if explicit:
        return explicit
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    if not runtime:
        raise SystemExit("XDG_RUNTIME_DIR is not set and WRONE_SOCKET is empty")
    return os.path.join(runtime, "wrone", "daemon.sock")


class IpcClient:
    """One persistent connection.

    `request` waits for the matching response and returns every event seen
    meanwhile. Callers decide which events matter; the helper keeps no state.
    """

    def __init__(self, socket_path: str, timeout: float = 15.0) -> None:
        self.socket_path = socket_path
        self.timeout = timeout
        self._sock: socket.socket | None = None
        self._buffer = b""

    def connect(self) -> "IpcClient":
        sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        sock.settimeout(self.timeout)
        try:
            sock.connect(self.socket_path)
        except OSError as err:
            raise IpcError(f"cannot connect {self.socket_path}: {err}") from err
        self._sock = sock
        self._buffer = b""
        return self

    def close(self) -> None:
        if self._sock is not None:
            try:
                self._sock.close()
            finally:
                self._sock = None

    def __enter__(self) -> "IpcClient":
        return self.connect()

    def __exit__(self, *_exc: object) -> None:
        self.close()

    def _read_line(self, deadline: float) -> dict:
        assert self._sock is not None, "client is not connected"
        while b"\n" not in self._buffer:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise IpcError("timed out waiting for a daemon packet")
            self._sock.settimeout(remaining)
            try:
                chunk = self._sock.recv(65536)
            except socket.timeout as err:
                raise IpcError("timed out waiting for a daemon packet") from err
            if not chunk:
                raise IpcError("the daemon closed the connection")
            self._buffer += chunk
        line, _, self._buffer = self._buffer.partition(b"\n")
        try:
            envelope = json.loads(line)
        except json.JSONDecodeError as err:
            raise IpcError(f"invalid JSON from the daemon: {err}") from err
        if envelope.get("version") != PROTOCOL_VERSION:
            raise IpcError(f"unexpected protocol version {envelope.get('version')}")
        packet = envelope.get("packet")
        if not isinstance(packet, dict):
            raise IpcError("daemon packet has no body")
        return packet

    def request(
        self,
        request: dict,
        *,
        timeout: float | None = None,
        wait_final: bool = False,
    ) -> tuple[dict, list[dict]]:
        """Send one request and return `(response, events)`.

        With `wait_final`, keep reading after the response until a
        `final_text` event arrives (or the deadline expires). This covers both
        orderings: the daemon may answer `stop_dictation` before finalization
        finishes.
        """
        if self._sock is None:
            raise IpcError("client is not connected")
        request_id = str(uuid.uuid4())
        envelope = {
            "version": PROTOCOL_VERSION,
            "packet": {
                "kind": "request",
                "id": request_id,
                "request": request,
            },
        }
        deadline = time.monotonic() + (timeout if timeout is not None else self.timeout)
        try:
            self._sock.settimeout(max(0.001, deadline - time.monotonic()))
            self._sock.sendall((json.dumps(envelope) + "\n").encode())
        except OSError as err:
            raise IpcError(f"cannot send the request: {err}") from err

        events: list[dict] = []
        response: dict | None = None
        final_seen = False
        while time.monotonic() < deadline:
            packet = self._read_line(deadline)
            kind = packet.get("kind")
            if kind == "event":
                event = packet.get("event") or {}
                events.append(event)
                if event.get("type") == "final_text":
                    final_seen = True
                    # The daemon usually answers `stop_dictation` first and
                    # emits `final_text` from the audio worker afterwards, but
                    # the opposite order is legal too. Return as soon as both
                    # have been observed.
                    if response is not None:
                        return response, events
                continue
            if kind == "response" and packet.get("id") == request_id:
                response = packet.get("response") or {}
                if not wait_final or final_seen:
                    return response, events
                continue
        if response is not None:
            raise IpcError(
                "the daemon answered but no final_text event arrived "
                f"within {timeout if timeout is not None else self.timeout}s"
            )
        raise IpcError("timed out waiting for the daemon response")

    def wait_for_event(self, event_type: str, timeout: float = 15.0) -> dict:
        """Read packets until an event of `event_type` arrives.

        Responses to earlier requests are ignored; the caller already has them.
        """
        deadline = time.monotonic() + timeout
        while True:
            packet = self._read_line(deadline)
            if packet.get("kind") != "event":
                continue
            event = packet.get("event") or {}
            if event.get("type") == event_type:
                return event

    def request_ok(
        self,
        request: dict,
        *,
        timeout: float | None = None,
        wait_final: bool = False,
    ) -> tuple[dict, list[dict]]:
        response, events = self.request(
            request, timeout=timeout, wait_final=wait_final
        )
        if response.get("type") == "error":
            code = response.get("code", "?")
            message = response.get("message", "")
            raise IpcError(f"request rejected: {code}: {message}")
        return response, events


def _print_response(response: dict, events: list[dict]) -> None:
    """Print metadata only; never echo request text or transcripts."""
    print("response " + response.get("type", "<unknown>"), end="")
    if response.get("type") == "error":
        print(f" code={response.get('code', '?')} message={response.get('message', '')}")
    elif response.get("type") == "config_applied":
        print(
            " applied=" + ",".join(response.get("applied", []))
            + " restart_required=" + ",".join(response.get("restart_required", []))
        )
    else:
        print()
    for event in events:
        kind = event.get("type", "<unknown>")
        if kind in ("partial_text", "final_text"):
            text = event.get("text") or ""
            print(f"event {kind} text_len={len(text)}")
        else:
            print(f"event {kind}")


def _request_for(name: str, args: argparse.Namespace) -> dict:
    if name == "hello":
        return {"type": "hello", "client": "wrone-script"}
    if name == "state":
        return {"type": "get_state"}
    if name == "config":
        return {"type": "get_config"}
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
    if name == "shutdown":
        return {"type": "shutdown"}
    raise SystemExit(f"unknown request: {name}")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Wrone IPC client")
    parser.add_argument("name", choices=[
        "hello", "state", "config", "start", "stop", "cancel",
        "speak", "stop-speaking", "shutdown",
    ])
    parser.add_argument("--socket", default=default_socket())
    parser.add_argument("--mode", default="toggle", choices=["toggle", "push_to_talk", "focus"])
    parser.add_argument("--text", default="wrone-ipc-test")
    parser.add_argument("--timeout", type=float, default=15.0)
    parser.add_argument("--wait-final", action="store_true")
    args = parser.parse_args(argv)

    try:
        with IpcClient(args.socket, timeout=args.timeout) as client:
            response, events = client.request(
                _request_for(args.name, args),
                wait_final=args.wait_final,
            )
    except IpcError as err:
        print(f"IPC error: {err}", file=sys.stderr)
        return 1
    _print_response(response, events)
    return 0 if response.get("type") != "error" else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
