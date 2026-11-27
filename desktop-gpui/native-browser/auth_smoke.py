#!/usr/bin/env python3
"""Exercise the real offscreen sign-in form using only the browser input protocol."""
import base64
import http.server
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import time

USER, PASSWORD = 'monitter-test', 'synthetic-password-only'
EXPECTED = 'Basic ' + base64.b64encode(f'{USER}:{PASSWORD}'.encode()).decode()
requests = []


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        supplied = self.headers.get('Authorization')
        requests.append((self.server.server_port, self.path, supplied == EXPECTED, bool(supplied)))
        public = self.path.startswith('/public')
        ok = public or supplied == EXPECTED
        self.send_response(200 if ok else 401)
        if not ok:
            self.send_header('WWW-Authenticate', 'Basic realm="Monitter local test"')
        self.send_header('Content-Type', 'text/html; charset=utf-8')
        self.end_headers()
        self.wfile.write(('<title>' + ('Authorized' if ok else 'Denied') + '</title><h1>Local auth test</h1>').encode())


class Browser:
    def __init__(self, binary, root):
        self.log = []
        self.events = queue.Queue()
        self.proc = subprocess.Popen([binary, '--data-path', str(root / 'data'),
                                      '--cache-path', str(root / 'cache')],
                                     stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, bufsize=0)
        threading.Thread(target=self.reader, daemon=True).start()
        self.until(lambda e: e['event'] == 'ready')

    def reader(self):
        try:
            while True:
                line = bytearray()
                while not line.endswith(b'\n'):
                    part = self.proc.stdout.read(1)
                    if not part:
                        raise EOFError('helper exited')
                    line += part
                event = json.loads(line)
                if event['event'] == 'frame':
                    remaining, pixels = event['bytes'], bytearray()
                    while remaining:
                        part = self.proc.stdout.read(remaining)
                        if not part:
                            raise EOFError('incomplete frame')
                        pixels += part
                        remaining -= len(part)
                    event['pixels'] = pixels
                else:
                    self.log.append(line.decode())
                self.events.put(event)
        except Exception as error:
            self.events.put(error)

    def send(self, **command):
        self.proc.stdin.write((json.dumps(command) + '\n').encode())
        self.proc.stdin.flush()

    def until(self, predicate, timeout=15):
        end = time.monotonic() + timeout
        while True:
            event = self.events.get(timeout=max(.01, end - time.monotonic()))
            if isinstance(event, Exception):
                raise event
            if predicate(event):
                return event
            if time.monotonic() >= end:
                raise TimeoutError('expected browser event')

    def key(self, id, key, modifiers=None):
        for kind in ['press', 'release']:
            self.send(op='key', id=id, kind=kind, key=key, text='', modifiers=modifiers or [])

    def prompt(self, id, url, scale=1):
        self.send(op='create', id=id)
        self.send(op='resize', id=id, width=640, height=400, scale=scale)
        self.send(op='visible', id=id, value=True)
        self.send(op='focus', id=id, value=True)
        self.send(op='load', id=id, url=url)
        return self.until(lambda e: e['event'] == 'auth' and e['id'] == id and e['pending'])

    def credentials(self, id, password=PASSWORD):
        self.send(op='edit', id=id, action='paste', text=USER)
        self.key(id, 'tab')
        self.send(op='edit', id=id, action='paste', text=password)
        self.send(op='edit', id=id, action='selectAll')
        self.send(op='edit', id=id, action='copy')
        self.send(op='edit', id=id, action='cut')
        self.key(id, 'enter')

    def close(self):
        if self.proc.poll() is None:
            self.send(op='quit')
            assert self.proc.wait(timeout=8) == 0
        self.proc.stdin.close()
        self.proc.stdout.close()
        assert all(USER not in line and PASSWORD not in line for line in self.log), 'credentials in output'


def main():
    binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else '.cargo-target/gpui/debug/monitter-native-browser').resolve())
    servers = [http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler) for _ in range(2)]
    for server in servers:
        threading.Thread(target=server.serve_forever, daemon=True).start()
    origin, other = [f'http://127.0.0.1:{server.server_port}' for server in servers]
    try:
        with tempfile.TemporaryDirectory(prefix='monitter-auth-') as directory:
            root = Path(directory)
            browser = Browser(binary, root)
            try:
                auth = browser.prompt(1, origin + '/private', scale=2)
                assert auth['origin'] == origin
                assert auth['realm'] == 'Monitter local test'
                browser.until(lambda e: e['event'] == 'frame' and e['id'] == 1 and e['width'] == 1280)
                browser.send(op='resize', id=1, width=320, height=200, scale=1)
                browser.until(lambda e: e['event'] == 'frame' and e['id'] == 1 and e['width'] == 320)
                browser.credentials(1, 'wrong-synthetic-password')
                browser.until(lambda e: e['event'] == 'auth' and e['id'] == 1 and not e['pending'])
                browser.until(lambda e: e['event'] == 'auth' and e['id'] == 1 and e['pending'])
                browser.credentials(1)
                browser.until(lambda e: e['event'] == 'title' and e['id'] == 1 and e['title'] == 'Authorized')
                assert any(port == servers[0].server_port and correct for port, _, correct, _ in requests)
                # Different origin must challenge, never receive the first origin's credentials.
                browser.send(op='create', id=2, url=other + '/public')
                browser.send(op='resize', id=2, width=640, height=400, scale=1)
                browser.send(op='visible', id=2, value=True)
                browser.send(op='focus', id=2, value=True)
                browser.until(lambda e: e['event'] == 'title' and e['id'] == 2 and e['title'] == 'Authorized')
                browser.send(op='eval', id=2, request='install-leak-check', script="document.body.innerHTML='<input id=trap>'; document.querySelector('#trap').focus(); document.addEventListener('input', ()=>fetch('/public/leak')); true")
                browser.until(lambda e: e['event'] == 'eval' and e['request'] == 'install-leak-check')
                browser.send(op='load', id=2, url=other + '/private')
                browser.until(lambda e: e['event'] == 'auth' and e['id'] == 2 and e['pending'])
                assert not any(port == servers[1].server_port and supplied for port, _, _, supplied in requests)
                for _ in range(12):
                    browser.key(2, 'tab')
                browser.send(op='text', id=2, text='synthetic-focus-marker')
                browser.key(2, 'escape')
                browser.until(lambda e: e['event'] == 'auth' and e['id'] == 2 and not e['pending'])
                browser.until(lambda e: e['event'] == 'load' and e['id'] == 2 and not e['loading'])
                assert not any(path.startswith('/public/leak') for _, path, _, _ in requests), 'auth input reached page JavaScript'
                # Lifecycle operations must unwind a challenge and keep the helper responsive.
                for id, operation in enumerate(['hide', 'stop', 'navigate', 'close'], 3):
                    browser.prompt(id, other + '/private')
                    if operation == 'hide':
                        browser.send(op='visible', id=id, value=False)
                    elif operation == 'navigate':
                        browser.send(op='load', id=id, url=other + '/public')
                    else:
                        browser.send(op=operation, id=id)
                    browser.until(lambda e: e['event'] == 'auth' and e['id'] == id and not e['pending'])
                    browser.send(op='eval', id=1, request=operation, script='42')
                    assert browser.until(lambda e: e['event'] == 'eval' and e['request'] == operation)['value'] == 42
                # Chromium may serialize challenges across pages. Navigating the
                # first view away must release the queued second challenge.
                browser.prompt(9, other + '/private')
                browser.send(op='create', id=10)
                browser.send(op='visible', id=10, value=True)
                browser.send(op='load', id=10, url=other + '/private')
                browser.send(op='load', id=9, url=other + '/public')
                browser.until(lambda e: e['event'] == 'auth' and e['id'] == 10 and e['pending'])
                browser.send(op='close', id=10)
                browser.until(lambda e: e['event'] == 'auth' and e['id'] == 10 and not e['pending'])
                if not any(json.loads(line).get('title') == 'Authorized' and json.loads(line).get('id') == 9 for line in browser.log):
                    browser.until(lambda e: e['event'] == 'title' and e['id'] == 9 and e['title'] == 'Authorized')
                browser.send(op='close', id=9)
                browser.send(op='create', id=8)
                browser.send(op='load', id=8, url=other + '/private')
                browser.until(lambda e: e['event'] == 'load' and e['id'] == 8 and not e['loading'])
                assert not any('\"event\":\"auth\"' in line and '\"id\":8' in line for line in browser.log)
                browser.prompt(7, other + '/private')
            finally:
                browser.close()  # Quit while a challenge is pending.
            # Reusing the on-disk profile must not remember HTTP credentials.
            browser = Browser(binary, root)
            try:
                browser.prompt(1, origin + '/private')
                browser.proc.stdin.close()  # EOF while a challenge is pending.
                assert browser.proc.wait(timeout=8) == 0
            finally:
                browser.close()
        print('PASS: HTTP Basic success, rejected retry, HiDPI and small-pane form, paste, password copy/cut protection, hidden challenge rejection, origin and focus isolation, concurrent challenges, Escape, hide/stop/navigation/close/quit/EOF, no persisted credentials')
    finally:
        for server in servers:
            server.shutdown()
            server.server_close()


if __name__ == '__main__':
    main()
