"""Linux integration test. Usage: python3 scripts/test-external-mcp-uptime.py BACKEND GUI BRIDGE"""

import hashlib
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time

# Use the same authenticated local IPC and MCP client as the delegation fixture.
fixture = runpy.run_path(str(Path(__file__).with_name("test-external-mcp-follow-up.py")))
TOOL = "monitter_get_uptime"
INIT = {"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "uptime-test", "version": "1"}}


def read_seconds(result):
    assert set(result) == {"uptime_seconds"}
    value = result["uptime_seconds"]
    assert type(value) is int and value >= 0
    return value


def via_bridge(bridge, env, port, token):
    requests = [("initialize", INIT), ("tools/list", {}),
                ("tools/call", {"name": TOOL, "arguments": {}})]
    lines = [json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
             for i, (method, params) in enumerate(requests, 1)]
    process = subprocess.run(
        [bridge], env=dict(env, MONITTER_MCP_URL=f"http://127.0.0.1:{port}/mcp",
                           MONITTER_MCP_TOKEN=token),
        input="\n".join(lines) + "\n", text=True, capture_output=True, timeout=20, check=True)
    replies = {r["id"]: r["result"] for r in map(json.loads, process.stdout.splitlines())}
    assert TOOL in [t["name"] for t in replies[2]["tools"]]
    return read_seconds(replies[3]["structuredContent"])


def test_restart(backend, gui, bridge, root):
    profile = root / "com.monitter.gpui.experimental"
    profile.mkdir(mode=0o700)
    key = hashlib.sha256(os.fsencode(profile)).hexdigest()[:16]
    socket = Path(f"/tmp/monitter-gpui-{os.getuid()}-{key}/backend.sock")
    env = {k: v for k, v in os.environ.items() if not k.startswith("MONITTER_")}
    for name in ("CONFIG", "DATA", "CACHE", "STATE"):
        env[f"XDG_{name}_HOME"] = str(root / name.lower())
    env["MONITTER_GPUI_PROFILE_DIR"] = str(profile)
    port = fixture["free_port"]()
    for launch in range(2):
        with subprocess.Popen([backend, "--gui-app", gui], env=env) as server:
            try:
                def invoke(cmd, args=None):
                    return fixture["invoke"](socket, profile, server.pid, cmd, args)

                if launch == 0:
                    fixture["wait_for"]("private backend socket", socket.is_socket)
                    rev = invoke("external_mcp_get_config")["settings"]["revision"]
                    client = invoke("external_mcp_create_client", {"expectedRevision": rev, "input": {
                        "name": "Uptime test", "enabled": True, "preset": "read_only",
                        "projectScope": {"mode": "all_projects"}, "maxConcurrentTasks": 1,
                        "canAnswerQuestions": False, "canResolveApprovals": False,
                        "allowPermanentRules": False}})
                    token = client["token"]
                    rev = invoke("external_mcp_get_config")["settings"]["revision"]
                    invoke("external_mcp_save_settings", {"expectedRevision": rev, "patch": {
                        "enabled": True, "port": port, "relayRendezvousEnabled": False}})
                fixture["wait_for"]("fixture listener", lambda: fixture["listening"](port))
                invoke("external_mcp_get_config")  # Check the backend peer after each launch.
                http = fixture["Client"](port, token)
                http.rpc("initialize", INIT)
                assert TOOL in [t["name"] for t in http.rpc("tools/list", {})["tools"]]
                current = read_seconds(http.tool(TOOL, {}))
                if launch == 0:
                    initial = current
                    conn = HTTPConnection("127.0.0.1", port, timeout=5)
                    try:
                        conn.request("POST", "/mcp", "{}", {"Content-Type": "application/json"})
                        assert conn.getresponse().status == 401
                    finally:
                        conn.close()
                    time.sleep(2.1)
                    later = via_bridge(bridge, env, port, token)
                    assert later >= current + 2, (current, later)
                else:
                    assert current < later, (current, later)
                    print(f"PASS: initial HTTP {initial}s, fresh stdio {later}s, restarted HTTP {current}s")
            finally:
                server.terminate()
                server.wait(timeout=15)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="monitter-uptime-") as tmp:
        test_restart(*(Path(p).resolve(strict=True) for p in sys.argv[1:]), Path(tmp))
