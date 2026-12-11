#!/usr/bin/env python3
"""Exercise external MCP follow-up hints against a disposable local backend.

Usage: python3 scripts/test-external-mcp-follow-up.py BACKEND GUI
The backend and GUI must be built separately. This script never uses the active profile.
"""

import hashlib
import http.client
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]


def wait_for(label, predicate, timeout=15):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if predicate():
            return
        time.sleep(0.05)
    raise RuntimeError(f"timed out waiting for {label}")


def invoke(path, profile, pid, command, args=None):
    with socket.socket(socket.AF_UNIX) as conn:
        conn.settimeout(10)
        conn.connect(str(path))
        peer = struct.unpack(
            "iii", conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)
        )
        assert peer[:2] == (pid, os.getuid()), "unexpected IPC peer"
        with conn.makefile("rwb") as stream:

            def send(obj):
                b = json.dumps(obj).encode()
                stream.write(struct.pack("!I", len(b)) + b)
                stream.flush()

            def receive():
                header = stream.read(4)
                assert len(header) == 4
                (size,) = struct.unpack("!I", header)
                assert 0 < size < 32 * 1024 * 1024
                return json.loads(stream.read(size))

            send({"version": 1, "profile": str(profile)})
            hello = receive()
            assert hello["pid"] == pid and hello["version"] == 1
            request_id = str(uuid.uuid4())
            send(
                {
                    "id": request_id,
                    "method": "invoke",
                    "args": {"command": command, "args": args or {}},
                }
            )
            reply = receive()
            assert reply["id"] == request_id
            if reply["error"] is not None:
                raise RuntimeError(f"{command}: {reply['error']}")
            return reply["result"]


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def listening(port):
    with socket.socket() as sock:
        sock.settimeout(0.2)
        return sock.connect_ex(("127.0.0.1", port)) == 0


class Client:
    def __init__(self, port, token):
        self.port, self.token, self.seq = port, token, 0

    def rpc(self, method, params):
        self.seq += 1
        req = {"jsonrpc": "2.0", "id": self.seq, "method": method, "params": params}
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=15)
        try:
            conn.request(
                "POST",
                "/mcp",
                json.dumps(req),
                {
                    "Authorization": f"Bearer {self.token}",
                    "Content-Type": "application/json",
                    "Accept": "application/json, text/event-stream",
                    "MCP-Protocol-Version": "2025-06-18",
                },
            )
            response = conn.getresponse()
            body = response.read()
            assert response.status == 200, (response.status, body)
            result = json.loads(body)
            assert result["id"] == self.seq and "error" not in result, result
            return result["result"]
        finally:
            conn.close()

    def tool(self, name, args):
        result = self.rpc("tools/call", {"name": name, "arguments": args})
        assert not result.get("isError"), result
        structured = result["structuredContent"]
        legacy = json.loads(result["content"][0]["text"])
        expected = {
            key: value for key, value in structured.items() if key != "follow_up"
        }
        assert legacy == expected, (name, legacy, expected)

        def redact(value):
            if isinstance(value, dict):
                return {
                    k: ("[redacted]" if k == "text" else redact(v))
                    for k, v in value.items()
                }
            if isinstance(value, list):
                return [redact(v) for v in value]
            return value

        print(
            json.dumps({"tool": name, "response": redact(structured)}, sort_keys=True),
            flush=True,
        )
        return structured


def run(backend, gui, root):
    profile = root / "com.monitter.gpui.experimental"
    profile.mkdir(mode=0o700)
    key = hashlib.sha256(os.fsencode(profile)).hexdigest()[:16]
    path = Path(f"/tmp/monitter-gpui-{os.getuid()}-{key}/backend.sock")
    env = {k: v for k, v in os.environ.items() if not k.startswith("MONITTER_")}
    for name in ("CONFIG", "DATA", "CACHE", "STATE"):
        env[f"XDG_{name}_HOME"] = str(root / name.lower())
    env.update(
        MONITTER_GPUI_PROFILE_DIR=str(profile),
        MONITTER_FIXTURE_UNIQUE_IDS="1",
        MONITTER_FIXTURE_SKIP_INTERACTIONS="1",
        MONITTER_FIXTURE_DELTA_TICKS="60",
        MONITTER_FIXTURE_DELTA_INTERVAL_MS="100",
    )
    with (
        (root / "backend.log").open("w") as log,
        subprocess.Popen(
            [str(backend), "--gui-app", str(gui)], env=env, stdout=log, stderr=log
        ) as server,
    ):
        try:
            try:
                wait_for("private backend", path.is_socket)
            except Exception:
                log.flush()
                print((root / "backend.log").read_text(), file=sys.stderr)
                raise
            call = lambda name, args=None: invoke(path, profile, server.pid, name, args)
            snapshot = call("get_snapshot")
            agent = next(
                a
                for a in snapshot["agents"]
                if a["provider"] == "codex" and not a.get("internal")
            )
            host = next(h for h in snapshot["hosts"] if h["id"] == agent["hostId"])
            host["codexPath"] = str(ROOT / "scripts/fixtures/codex-app-server/mock.mjs")
            call("save_host", {"host": host})
            agent["cwd"] = str(root)
            agent["sandbox"] = "read-only"
            call("save_agent", {"agent": agent})
            project_id = str(uuid.uuid4())
            call(
                "save_project",
                {
                    "project": {
                        "id": project_id,
                        "name": "Follow-up fixture",
                        "description": "",
                    }
                },
            )
            config = call("external_mcp_get_config")
            port = free_port()
            grant = call(
                "external_mcp_create_client",
                {
                    "expectedRevision": config["settings"]["revision"],
                    "input": {
                        "name": "Follow-up fixture",
                        "enabled": True,
                        "projectScope": {
                            "mode": "allow_list",
                            "project_ids": [project_id],
                        },
                        "preset": "task_runner",
                        "canAnswerQuestions": False,
                        "canResolveApprovals": False,
                        "allowPermanentRules": False,
                        "maxConcurrentTasks": 3,
                    },
                },
            )
            config = call("external_mcp_get_config")
            call(
                "external_mcp_save_settings",
                {
                    "expectedRevision": config["settings"]["revision"],
                    "patch": {
                        "enabled": True,
                        "port": port,
                        "relayRendezvousEnabled": False,
                    },
                },
            )
            wait_for("loopback listener", lambda: listening(port))
            c = Client(port, grant["token"])
            c.rpc(
                "initialize",
                {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "follow-up-fixture", "version": "1"},
                },
            )
            create = {
                "project_id": project_id,
                "agent_id": agent["id"],
                "title": "Follow-up fixture",
                "request_id": "create-prompt",
                "prompt": "Fixture initial prompt",
            }
            first = c.tool("monitter_create_task", create)
            replay = c.tool("monitter_create_task", create)
            assert (
                first["follow_up"] == replay["follow_up"]
                and replay["idempotent_replay"]
            )
            task = first["task"]["id"]
            assert replay["task"]["id"] == task
            idle = c.tool(
                "monitter_create_task",
                {
                    "project_id": project_id,
                    "agent_id": agent["id"],
                    "title": "Idle fixture",
                    "request_id": "create-idle",
                },
            )
            assert "follow_up" not in idle
            idle_send = {
                "task_id": idle["task"]["id"],
                "text": "Fixture idle send",
                "request_id": "idle-send",
            }
            accepted = c.tool("monitter_send_task_message", idle_send)
            accepted_replay = c.tool("monitter_send_task_message", idle_send)
            assert accepted["status"] == "accepted", accepted
            assert (
                accepted["follow_up"] == accepted_replay["follow_up"]
                and accepted_replay["idempotent_replay"]
            )
            assert accepted["follow_up"]["task_id"] == idle["task"]["id"]
            idle_page = c.tool(
                "monitter_get_task_messages", {"task_id": idle["task"]["id"]}
            )
            assert any(
                m["id"] == accepted["follow_up"]["message_id"]
                for m in idle_page["messages"]
            )
            send = {
                "task_id": task,
                "text": "Fixture queued prompt",
                "request_id": "queued-send",
                "delivery_mode": "queue",
            }
            queued = c.tool("monitter_send_task_message", send)
            queued_replay = c.tool("monitter_send_task_message", send)
            assert queued["status"] == "queued", queued
            assert (
                queued["follow_up"] == queued_replay["follow_up"]
                and queued_replay["idempotent_replay"]
            )
            for response in (first, queued):
                follow = response["follow_up"]
                message_id = follow["message_id"]
                assert (
                    message_id
                    and follow["task_id"] == task
                    and follow["check_after_s"] == 600
                )
                detail = c.tool("monitter_get_task", {"task_id": task})
                page = c.tool("monitter_get_task_messages", {"task_id": task})
                assert any(
                    m["id"] == message_id
                    for m in page["messages"] + detail["queuedMessages"]
                ), (message_id, detail, page)
                wait = c.tool(
                    "monitter_wait_for_task", {"task_id": task, "timeout_seconds": 5}
                )
                assert isinstance(detail, dict) and isinstance(wait, dict)
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                wait = c.tool(
                    "monitter_wait_for_task", {"task_id": task, "timeout_seconds": 5}
                )
                page = c.tool("monitter_get_task_messages", {"task_id": task})
                if wait["outcome"] == "completed" and any(
                    m["id"] == queued["follow_up"]["message_id"]
                    for m in page["messages"]
                ):
                    break
            else:
                raise AssertionError(
                    "queued message did not reach completed transcript"
                )
            for tool, args in [
                ("monitter_create_task", create),
                ("monitter_send_task_message", send),
            ]:
                receipt = c.tool(tool, args)
                assert receipt["idempotent_replay"] and "follow_up" not in receipt
            print(
                "PASS: isolated HTTP follow-up acceptance, queue, replay, idle and task-wide reads",
                flush=True,
            )
        finally:
            if server.poll() is None:
                assert Path(f"/proc/{server.pid}/exe").samefile(backend)
                server.terminate()
                server.wait(timeout=20)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    with tempfile.TemporaryDirectory(prefix="monitter-follow-up-http-") as tmp:
        run(
            Path(sys.argv[1]).resolve(strict=True),
            Path(sys.argv[2]).resolve(strict=True),
            Path(tmp).resolve(),
        )
