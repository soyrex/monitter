#!/usr/bin/env python3
"""Launch the real GUI in an empty temporary profile and verify durable close."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import uuid

from owner_smoke import assert_owned, wait_for

server = Path(sys.argv[1]).resolve(strict=True)
gui = Path(sys.argv[2]).resolve(strict=True)
with tempfile.TemporaryDirectory(prefix='monitter-gui-close-') as tmp:
    profile = Path(tmp) / 'com.monitter.gpui.experimental'
    profile.mkdir(mode=0o700)
    env = dict(os.environ, MONITTER_GPUI_PROFILE_DIR=str(profile))
    with (profile/'preview.log').open('w+') as log:
        backend = subprocess.Popen([str(server), '--gui-app', str(gui)], env=env, stdout=log, stderr=log)
        window = None
        try:
            wait_for('isolated backend', lambda: 'backend server ready:' in (profile/'preview.log').read_text())
            window = subprocess.Popen([str(gui)], env=env, stdout=log, stderr=log)
            time.sleep(8)
            assert window.poll() is None, 'preview GUI exited during startup'
            assert assert_owned(window.pid, gui, profile)
            token = str(uuid.uuid4())
            request = dict(token=token, pid=window.pid, deadline_ms=int(time.time()*1000)+20000)
            path = profile/f'restart-close-{window.pid}.json'
            fd = os.open(path, os.O_WRONLY|os.O_CREAT|os.O_EXCL, 0o600)
            with os.fdopen(fd, 'w') as out:
                json.dump(request, out); out.flush(); os.fsync(out.fileno())
            ack = profile/f'restart-close-{window.pid}-{token}.ack.json'
            wait_for('actual GUI durable-close acknowledgment', ack.exists, 22)
            assert json.loads(ack.read_text()) == request
            assert window.wait(timeout=5) == 0
            assert backend.poll() is None, 'GUI close stopped backend'
            print('PASS: real Linux GUI acknowledged durable close, exited 0, backend remained running')
        except Exception:
            print((profile/'preview.log').read_text(), file=sys.stderr)
            raise
        finally:
            for proc, image in [(window, gui), (backend, server)]:
                if proc is not None and proc.poll() is None:
                    assert assert_owned(proc.pid, image, profile), 'refusing to stop unverified process'
                    proc.terminate(); proc.wait(timeout=20)
