"""Opt-in execution of fixed resident providers on this desktop.

Only the existing trusted SSH master can reach the private worker socket.
There is no shell endpoint or caller-supplied executable, environment or argv.
"""
import contextlib
import json
import os
from pathlib import Path
import pwd
import secrets
import signal
import socket
import socketserver
import struct
import subprocess
import threading
import uuid


def receive(stream):
    header = stream.read(4)
    if len(header) != 4:
        raise ConnectionError("Linked host handshake failed. Check both backend versions.")
    size, = struct.unpack("!I", header)
    if not 0 < size <= 65536:
        raise ValueError("Invalid linked host message length.")
    return json.loads(stream.read(size))


def send(sock, data):
    raw = json.dumps(data).encode()
    sock.sendall(struct.pack("!I", len(raw)) + raw)


def request(sock, profile, method, args):
    sock.settimeout(10)
    with sock.makefile("rb") as stream:
        send(sock, dict(profile=profile, version=1))
        welcome = receive(stream)
        if welcome["version"] != 1:
            raise ConnectionError("Incompatible owner backend.")
        request_id = str(uuid.uuid4())
        send(sock, dict(id=request_id, method=method, args=args))
        result = receive(stream)
        if result["id"] != request_id:
            raise ConnectionError("Mismatched owner response.")
        if result["error"]:
            raise ConnectionError(result["error"])
        return welcome["instanceId"], result["result"]


def provider_request(stream, broker):
    job = receive(stream)
    raw = job["cwd"]
    if not raw.startswith(("/", "~/")) and raw != "~":
        raise ValueError("Invalid working directory.")
    cwd = Path(raw).expanduser().resolve(strict=True)
    if not cwd.is_absolute() or not cwd.is_dir():
        raise ValueError("Missing working directory.")
    env = os.environ.copy()
    # Do not resolve the CLI relative to an owner-selected working directory.
    paths = [p for p in os.get_exec_path() if os.path.isabs(p)]
    env["PATH"] = os.pathsep.join(paths + [str(Path.home() / ".local/bin")])
    for key in ("MONITTER_ENDPOINT", "MONITTER_TOKEN", "MONITTER_DESKTOP_PEER",
                "CODEX_THREAD_ID", "CODEX_SESSION_ID", "MONITTER_JEV_DECISIONS_TOKEN"):
        env.pop(key, None)
    if job["provider"] == "codex":
        header = stream.readline(257)
        prefix = b"MONITTER/CODEX-APP-SERVER/1 "
        if not header.startswith(prefix) or not header.endswith(b"\n"):
            raise ValueError("Invalid app-server bootstrap.")
        size = int(header[len(prefix):])
        if not 2 <= size <= 65536:
            raise ValueError("Invalid bootstrap length.")
        config = json.loads(stream.read(size))
        if config["endpoint"] is not None or config["token"] is not None:
            if (not broker or config["endpoint"] != f"http://127.0.0.1:{broker}/mcp"
                    or not isinstance(config["token"], str) or not config["token"]):
                raise ValueError("Invalid collaboration endpoint.")
            env.update(MONITTER_ENDPOINT=config["endpoint"], MONITTER_TOKEN=config["token"])
        ready = "__MONITTER_APP_SERVER_CWD__" + json.dumps(str(cwd)) + "\n"
        return ["codex", "app-server", "--listen", "stdio://"], cwd, env, 2, ready
    if job["provider"] == "hermes-acp":
        ready = json.dumps(dict(jsonrpc="2.0", method="_monitter/acp_transport_ready",
                                params=dict(cwd=str(cwd)))) + "\n"
        return ["hermes", "acp"], cwd, env, 1, ready
    raise ValueError("Unsupported linked provider.")


def retire(process):
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(process.pid, sig)
        except ProcessLookupError:
            break
        try:
            process.wait(timeout=1)
        except subprocess.TimeoutExpired:
            continue
    process.wait()


class Worker(socketserver.StreamRequestHandler):
    def handle(self):
        lock = threading.Lock()

        def output(channel, data):
            with lock:
                self.connection.sendall(struct.pack("!BI", channel, len(data)) + data)

        def copy(pipe, channel):
            try:
                while data := os.read(pipe.fileno(), 32768):
                    output(channel, data)
            except OSError:
                with contextlib.suppress(OSError):
                    self.connection.shutdown(socket.SHUT_RDWR)

        self.connection.settimeout(12)
        try:
            argv, cwd, env, channel, ready = provider_request(self.rfile, self.server.broker)
            process = subprocess.Popen(argv, cwd=cwd, env=env, start_new_session=True,
                                       stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                       stderr=subprocess.PIPE)
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            output(2, b"Linked provider could not start. Check the local CLI and folder.\n")
            return
        self.connection.settimeout(None)
        try:
            output(channel, ready.encode())

            disconnected = threading.Event()

            def input_loop():
                try:
                    while data := self.rfile.read1(32768):
                        process.stdin.write(data)
                        process.stdin.flush()
                except OSError:
                    pass
                finally:
                    disconnected.set()

            readers = [threading.Thread(target=copy, args=(pipe, fd), daemon=True)
                       for fd, pipe in [(1, process.stdout), (2, process.stderr)]]
            for reader in readers:
                reader.start()
            writer = threading.Thread(target=input_loop, daemon=True)
            writer.start()
            while process.poll() is None:
                if self.server.stopping.is_set() or disconnected.wait(0.1):
                    return
            status = process.returncode
            for reader in readers:
                reader.join(timeout=1)
            if any(reader.is_alive() for reader in readers):
                return
            with lock:
                self.connection.sendall(struct.pack("!BI", 0, status if status >= 0 else 1))
        except OSError:
            pass
        finally:
            with contextlib.suppress(OSError):
                self.connection.shutdown(socket.SHUT_RDWR)
            retire(process)
            for pipe in (process.stdin, process.stdout, process.stderr):
                with contextlib.suppress(OSError):
                    pipe.close()


class Providers(socketserver.ThreadingUnixStreamServer):
    def __init__(self, path, handler):
        super().__init__(path, handler)
        self.stopping = threading.Event()
        self.active = set()
        self.lock = threading.Lock()

    def process_request(self, request, address):
        with self.lock:
            self.active.add(request)
        super().process_request(request, address)

    def shutdown_request(self, request):
        with self.lock:
            self.active.discard(request)
        super().shutdown_request(request)

    def shutdown(self):
        self.stopping.set()
        super().shutdown()
        with self.lock:
            for request in self.active:
                with contextlib.suppress(OSError):
                    request.shutdown(socket.SHUT_RDWR)

    def handle_error(self, request, client_address):
        # Never log provider bootstrap data.
        pass


@contextlib.contextmanager
def execution(host, profile, remote, sock, control):
    identity = dict(machine=socket.gethostname(), account=pwd.getpwuid(os.geteuid()).pw_name)
    with socket.socket(socket.AF_UNIX) as lookup:
        lookup.connect(str(sock))
        instance, info = request(lookup, profile, "linked_host_info", identity)
    local = sock.with_name("providers.sock")
    local.unlink(missing_ok=True)
    name = "exec-" + secrets.token_hex(12) + ".sock"
    target = Path(remote).with_name(name)
    forward = ["ssh", "-S", str(control), "-O", "forward", "-R", f"{target}:{local}"]
    with Providers(str(local), Worker) as providers:
        local.chmod(0o600)
        providers.broker = None
        if info["brokerPort"] is not None:
            port = int(info["brokerPort"])
            if not 0 < port <= 65535:
                raise ValueError("Invalid owner collaboration port.")
            with socket.socket() as reserve:
                reserve.bind(("127.0.0.1", 0))
                providers.broker = reserve.getsockname()[1]
            forward.extend(["-L", f"127.0.0.1:{providers.broker}:127.0.0.1:{port}"])
        subprocess.run([*forward, "--", host], check=True, timeout=12, stdin=subprocess.DEVNULL)
        thread = threading.Thread(target=providers.serve_forever, daemon=True)
        thread.start()
        try:
            with socket.socket(socket.AF_UNIX) as lease:
                lease.connect(str(sock))
                request(lease, profile, "bind_linked_host", dict(
                    **identity, hostId=info["hostId"], instanceId=instance,
                    workerPort=providers.broker, socketName=name))
                yield lease
        finally:
            providers.shutdown()
            thread.join()
