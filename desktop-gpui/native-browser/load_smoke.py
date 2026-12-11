#!/usr/bin/env python3
"""Distinguish a server-rendered error page and Stop from a failed connection."""
import http.server
from pathlib import Path
import sys
import tempfile
import threading

from auth_smoke import Browser


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == '/slow':
            self.server.waiting.set()
            self.server.release.wait(timeout=10)
            return
        self.send_response(404 if self.path == '/missing' else 200)
        self.send_header('Content-Type', 'text/html')
        self.end_headers()
        try:
            self.wfile.write(b'<title>Rendered</title><h1>Page not found</h1>')
        except (BrokenPipeError, ConnectionResetError):
            # Chromium can cancel the favicon fetch with the navigation.
            if self.path != '/favicon.ico':
                raise


def main():
    with tempfile.TemporaryDirectory() as directory:
        browser = Browser(sys.argv[1], Path(directory))
        server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        server.waiting, server.release = threading.Event(), threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        origin = f'http://127.0.0.1:{server.server_port}'
        try:
            browser.send(op='create', id=1, url=origin + '/missing')
            browser.send(op='visible', id=1, value=True)
            browser.until(lambda e: e['event'] == 'title' and e['title'] == 'Rendered')
            browser.until(lambda e: e['event'] == 'load' and not e['loading'])
            browser.send(op='load', id=1, url=origin + '/slow')
            assert server.waiting.wait(timeout=5)
            browser.send(op='stop', id=1)
            browser.until(lambda e: e['event'] == 'load' and not e['loading'])
            server.release.set()
            browser.send(op='load', id=1, url=origin + '/ok')
            browser.until(lambda e: e['event'] == 'load' and not e['loading'])
            assert not any('"event":"error"' in line for line in browser.log), browser.log
            server.shutdown()
            server.server_close()
            browser.send(op='load', id=1, url=origin + '/disconnected')
            failure = browser.until(lambda e: e['event'] == 'error')
            assert failure['message'].startswith('Page load failed'), failure
            print('PASS: HTTP document, cancellation, connection failure')
        finally:
            server.release.set()
            server.shutdown()
            server.server_close()
            browser.close()


if __name__ == '__main__':
    main()
