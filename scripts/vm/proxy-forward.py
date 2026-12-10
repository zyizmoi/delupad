#!/usr/bin/env python3
"""Guest-side forwarder for the host dev proxy (live VM runs only).

The app in the guest calls the dev proxy at 127.0.0.1:8830 (its origin is
hardcoded to loopback). This forwarder listens there inside the guest and
pipes each connection to the host's NAT address, where scripts/vm-test.sh
runs delu-dev-proxy bound to that one RFC 1918 address. It holds no key and
logs nothing about payloads: one line per accepted connection.

Env: DELU_VM_PROXY_HOST (default: the default-route gateway),
DELU_VM_PROXY_PORT (default 8830), DELU_VM_FORWARD_PORT (default 8830).
"""
import os
import socket
import subprocess
import threading

LISTEN_PORT = int(os.environ.get("DELU_VM_FORWARD_PORT", "8830"))
PROXY_PORT = int(os.environ.get("DELU_VM_PROXY_PORT", "8830"))


def gateway():
    env = os.environ.get("DELU_VM_PROXY_HOST")
    if env:
        return env
    try:
        out = subprocess.run(
            ["ip", "route"], capture_output=True, text=True, timeout=5
        ).stdout
        for line in out.splitlines():
            parts = line.split()
            if parts[:1] == ["default"] and "via" in parts:
                return parts[parts.index("via") + 1]
    except Exception:
        pass
    try:
        out = subprocess.run(
            ["route", "-n", "get", "default"],
            capture_output=True,
            text=True,
            timeout=5,
        ).stdout
        for line in out.splitlines():
            line = line.strip()
            if line.startswith("gateway:"):
                return line.split(":", 1)[1].strip()
    except Exception:
        pass
    return "192.168.64.1"


TARGET = (gateway(), PROXY_PORT)


def pipe(src, dst):
    try:
        while True:
            data = src.recv(65536)
            if not data:
                break
            dst.sendall(data)
    except OSError:
        pass
    finally:
        try:
            dst.shutdown(socket.SHUT_WR)
        except OSError:
            pass


def handle(client):
    try:
        upstream = socket.create_connection(TARGET, timeout=10)
    except OSError as e:
        print(f"proxy-forward: connect to {TARGET} failed: {e}", flush=True)
        client.close()
        return
    t = threading.Thread(target=pipe, args=(client, upstream), daemon=True)
    t.start()
    pipe(upstream, client)
    client.close()
    upstream.close()


def main():
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", LISTEN_PORT))
    srv.listen(16)
    print(f"proxy-forward: 127.0.0.1:{LISTEN_PORT} -> {TARGET[0]}:{TARGET[1]}", flush=True)
    while True:
        client, _ = srv.accept()
        threading.Thread(target=handle, args=(client,), daemon=True).start()


if __name__ == "__main__":
    main()
