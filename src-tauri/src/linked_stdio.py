"""Owner-side stdio adapter for one linked resident provider."""
import json
import os
import socket
import struct
import sys
import threading

sock = socket.socket(socket.AF_UNIX)
sock.settimeout(8)
sock.connect(sys.argv[1])
request = json.dumps({"provider": sys.argv[2], "cwd": sys.argv[3]}).encode()
sock.sendall(struct.pack("!I", len(request)) + request)
sock.settimeout(None)


def send_input():
    try:
        while chunk := os.read(0, 32768):
            sock.sendall(chunk)
        sock.shutdown(socket.SHUT_WR)
    except OSError:
        pass


threading.Thread(target=send_input, daemon=True).start()
with sock.makefile("rb") as reader:
    while True:
        header = reader.read(5)
        if len(header) != 5:
            sys.exit("Linked execution host disconnected.")
        channel, size = struct.unpack("!BI", header)
        if channel == 0:
            sys.exit(size if size < 256 else 1)
        if channel not in (1, 2) or not 0 < size <= 65536:
            sys.exit("Invalid linked provider frame.")
        data = memoryview(reader.read(size))
        if len(data) != size:
            sys.exit("Incomplete linked provider output.")
        while data:
            data = data[os.write(channel, data):]
