#!/usr/bin/env python3
"""Exercise the launcher against an ephemeral stdio-only OpenSSH server on Linux."""

import hashlib
import os
from pathlib import Path
import runpy
import json
import time
import shutil
import socket
import stat
import subprocess
import sys
import tempfile


def smoke():
    launcher = runpy.run_path(str(Path(__file__).with_name("monitter-share")))
    sshd = shutil.which("sshd")
    if not sshd:
        raise SystemExit("Install OpenSSH server tools to run this local test.")
    # Use a private directory under HOME for sshd's StrictModes checks.
    with tempfile.TemporaryDirectory(dir=Path.home()) as root:
        directory = Path(root)
        if len(sys.argv) == 1:
            profile = directory / "com.monitter.gpui.experimental"
            profile.mkdir(mode=0o700)
        else:
            profile = Path(sys.argv[1])
        for key in ["host", "login"]:
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "",
                            "-f", str(directory / key)], check=True)
        (directory / "known").write_text("peer " + (directory / "host.pub").read_text())
        (directory / "server").write_text(f"""HostKey {directory}/host
AuthorizedKeysFile {directory}/login.pub
PasswordAuthentication no
KbdInteractiveAuthentication no
AllowTcpForwarding yes
AllowStreamLocalForwarding yes
SetEnv MONITTER_GPUI_PROFILE_DIR={profile}
LogLevel QUIET
""")
        (directory / "client").write_text(f"""Host peer
    ProxyCommand {sshd} -i -e -f {directory}/server
    UserKnownHostsFile {directory}/known
    IdentityFile {directory}/login
    IdentitiesOnly yes
""")
        launcher["SSH"].extend(["-F", str(directory / "client")])
        if len(sys.argv) > 1:
            # The Rust integration test supplies its isolated owner and an
            # exact child test command in place of a windowed desktop.
            # These programs only check transport framing and CLI arguments.
            # No real model, login or session files are touched.
            for provider in ("codex", "hermes"):
                cli = directory / provider
                cli.write_text(r"""#!/usr/bin/env python3
import os, sys, socket
from urllib.parse import urlparse
if sys.argv[0].endswith("codex"):
    assert sys.argv[1:] == ["app-server", "--listen", "stdio://"]
    assert os.environ["MONITTER_TOKEN"] == "transport-test"
    endpoint = urlparse(os.environ["MONITTER_ENDPOINT"])
    assert endpoint.hostname == "127.0.0.1"
    with socket.create_connection((endpoint.hostname, endpoint.port), timeout=3) as sock:
        sock.sendall(b"GET /mcp HTTP/1.1\r\nHost: localhost\r\n\r\n")
        assert sock.recv(32).startswith(b"HTTP/")
else:
    assert sys.argv[1:] == ["acp"]
    assert "MONITTER_TOKEN" not in os.environ
assert sys.stdin.readline().rstrip() == "ping"
print(os.getcwd())
""")
                cli.chmod(0o700)
            os.environ["PATH"] = str(directory) + os.pathsep + os.environ["PATH"]
            found, remote = launcher["discover"]("peer")
            forward = directory / "owner.sock"
            control = directory / "master"
            config = json.dumps(dict(socket=str(forward), host="peer", profile=found))
            with launcher["tunnel"]("peer", forward, remote, control):
                with launcher["linked_agents"].execution("peer", found, remote, forward, control):
                    with launcher["publish"](config):
                        subprocess.run(sys.argv[2:], check=True, timeout=25)
                        deadline = time.monotonic() + 15
                        while not (profile.parent / "probed").exists():
                            if time.monotonic() >= deadline:
                                raise TimeoutError("Provider probe timed out.")
                            time.sleep(0.05)
                    assert not (Path(os.environ["MONITTER_GPUI_PROFILE_DIR"]) / "linked-desktop.json").exists()
            return
        key = hashlib.sha256(os.fsencode(profile)).hexdigest()[:16]
        base = Path("/tmp") / f"monitter-gpui-{os.geteuid()}-{key}"
        base.mkdir(mode=0o700)
        backend = base / "backend.sock"
        try:
            with socket.socket(socket.AF_UNIX) as server:
                server.bind(str(backend))
                backend.chmod(0o600)
                server.listen()
                server.settimeout(8)
                found, remote = launcher["discover"]("peer")
                assert found == str(profile) and remote == str(backend)
                forward = directory / "owner.sock"
                with launcher["tunnel"]("peer", forward, remote) as process:
                    assert stat.S_IMODE(forward.stat().st_mode) == 0o600
                    with socket.socket(socket.AF_UNIX) as client:
                        client.settimeout(8)
                        client.connect(str(forward))
                        client.sendall(b"hello")
                        conn, _ = server.accept()
                        with conn:
                            conn.settimeout(8)
                            assert conn.recv(5, socket.MSG_WAITALL) == b"hello"
                            conn.sendall(b"world")
                            assert client.recv(5, socket.MSG_WAITALL) == b"world"
                assert process.poll() is not None
        finally:
            backend.unlink(missing_ok=True)
            base.rmdir()
    print("SSH discovery, private forward, round-trip and shutdown passed.")


if __name__ == "__main__":
    smoke()
