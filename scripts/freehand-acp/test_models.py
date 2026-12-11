"""Run with the Freehand interpreter. No model calls or credentials required."""
import fcntl
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

LAUNCHER = Path(__file__).with_name("freehand").resolve()


class ModelTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.settings = self.root / "config.json"
        config = {"provider": "openai-chat", "api_base": "http://127.0.0.1:1/v1",
                  "model": "first", "auth": "none"}
        self.settings.write_text(json.dumps({**config, "active_connection": "fixture",
            "connections": {"fixture": {"config": config, "models": ["first", "second"]}}}))
        self.start()

    def start(self):
        self.server = subprocess.Popen(
            [sys.executable, "-IB", LAUNCHER, "acp"], cwd=self.root, text=True,
            env={**os.environ, "FREEHAND_HOME": str(self.root)}, stdin=subprocess.PIPE,
            stdout=subprocess.PIPE)
        self.addCleanup(self.stop, self.server)
        self.rpc("initialize", {"protocolVersion": 1})

    @staticmethod
    def stop(server):
        if server.poll() is None:
            server.stdin.close()
            server.wait(timeout=10)
        server.stdout.close()

    def rpc(self, method, params):
        self.server.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1,
                                           "method": method, "params": params}) + "\n")
        self.server.stdin.flush()
        for line in self.server.stdout:
            reply = json.loads(line)
            if reply.get("id") == 1:
                return reply
        self.fail("Freehand exited before replying")

    def test_fast_round_trip(self):
        self.stop(self.server)
        model = "gpt-6.2-astra"
        config = {"provider": "openai-responses", "auth": "chatgpt", "model": model,
                  "reasoning_effort": "high"}
        self.settings.write_text(json.dumps({**config, "active_connection": "fixture",
            "connections": {"fixture": {"config": config, "models": [model]}}}))
        before = self.settings.read_bytes()
        self.start()
        params = {"cwd": str(self.root), "mcpServers": []}
        sid = self.rpc("session/new", params)["result"]["sessionId"]
        for mode, tier in (("fast", "priority"), ("effort", None)):
            chosen = f"freehand-acp/{mode}/high/{model}"
            result = self.rpc("session/set_config_option",
                              {"sessionId": sid, "configId": "model", "value": chosen})["result"]
            self.assertEqual(result["configOptions"][0]["currentValue"], chosen)
            saved = json.loads((self.root / "sessions" / sid / "config.json").read_text())
            self.assertEqual((saved["model"], saved["reasoning_effort"], saved.get("service_tier")),
                             (model, "high", tier))
            self.stop(self.server)
            self.start()
            loaded = self.rpc("session/load", {**params, "sessionId": sid})["result"]
            self.assertEqual(loaded["configOptions"][0]["currentValue"], chosen)
        self.assertEqual(self.settings.read_bytes(), before)

    def test_select_and_resume(self):
        params = {"cwd": str(self.root), "mcpServers": []}
        new = self.rpc("session/new", params)["result"]
        sid = new["sessionId"]
        option, effort = new["configOptions"]
        self.assertEqual(option["currentValue"], f"freehand-acp/effort/{effort['currentValue']}/first")
        self.assertEqual([o["value"] for o in option["options"][:2]], ["first", "second"])
        def select(model):
            return self.rpc("session/set_config_option",
                            {"sessionId": sid, "configId": "model", "value": model})
        self.assertEqual(select("unknown")["error"]["code"], -32602)
        before = self.settings.read_bytes()
        folder = self.root / "sessions" / sid
        lock = folder / ".state" / "session.lock"
        lock.parent.mkdir(exist_ok=True)
        with lock.open("a+") as stream:
            fcntl.flock(stream, fcntl.LOCK_EX)
            self.assertEqual(select("second")["error"]["code"], -32000)
        chosen = "freehand-acp/effort/max/second"
        self.assertIn(chosen, [o["value"] for o in option["options"]])
        self.assertEqual(select(chosen)["result"]["configOptions"][1]["currentValue"], "max")
        self.assertEqual(json.loads((folder / "config.json").read_text())["reasoning_effort"], "max")
        self.assertEqual(json.loads((folder / "config.json").read_text())["model"], "second")
        self.assertEqual(self.settings.read_bytes(), before)
        self.stop(self.server)
        self.start()
        loaded = self.rpc("session/load", {**params, "sessionId": sid})["result"]
        self.assertEqual(loaded["configOptions"][0]["currentValue"], chosen)
        self.assertEqual(self.rpc("session/new", params)["result"]["configOptions"][0]["currentValue"], option["currentValue"])


if __name__ == "__main__":
    unittest.main()
