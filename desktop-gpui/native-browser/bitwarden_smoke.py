#!/usr/bin/env python3
"""Check the extension bridge without an account, network service or real vault.

The disposable fixture uses the public manifest key from Chrome's installed
Bitwarden package to exercise the exact ID allowlist. It has only loopback host
access. Both Chromium profiles and the package are generated under a fresh HOME.
"""
import http.server
import json
import os
from pathlib import Path
import sys
import tempfile
import threading
import time

from auth_smoke import Browser

STORE = 'nngceckbapebfimnlniiiahkandclblb'
PACKAGE = Path('google-chrome/Default/Extensions') / STORE


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-type', 'text/html')
        self.end_headers()
        self.wfile.write(b'<title>Local form</title><input id="example" autofocus>')


def fixture(root, public_key):
    folder = root / PACKAGE / '1.0_0'
    folder.mkdir(parents=True)
    (folder / 'manifest.json').write_text(json.dumps({
        'name': 'Monitter tab test', 'version': '1.0', 'manifest_version': 3,
        'key': public_key, 'action': {'default_popup': 'test.html'},
        'permissions': ['tabs', 'scripting', 'storage'],
        'host_permissions': ['http://127.0.0.1/*']
    }))
    (folder / 'test.html').write_text(
        '<body style="background:#9012f5"><input autofocus>'
        '<script src="test.js"></script></body>')
    (folder / 'test.js').write_text("""
      (async () => {
        const [tab] = await chrome.tabs.query({active:true, currentWindow:true});
        const {count=0} = await chrome.storage.local.get("count");
        await chrome.storage.local.set({count:count+1});
        await chrome.scripting.executeScript({
          target:{tabId:tab.id}, args:[count+1],
          func:n => {document.querySelector("#example").value = "filled-"+n;}
        });
      })();
    """)


def field(browser, tab):
    browser.send(op='eval', id=tab, request=tab, script='document.querySelector("#example").value')
    return browser.until(lambda e: e['event'] == 'eval' and e['request'] == tab)['value']


def click(browser, tab, x, y):
    for kind, buttons in [('press', ['left']), ('release', [])]:
        browser.send(op='mouse', id=tab, x=x, y=y, kind=kind, button='left', buttons=buttons)


def pixel(frame, hex_rgba):
    raw = bytes.fromhex(hex_rgba)
    if frame.get('format') == 'bgra':
        return bytes((raw[2], raw[1], raw[0], raw[3]))
    return raw


def enable(browser, tab):
    # Locate the blue button in the actual frame, independently of font metrics.
    frame = browser.until(lambda e: e.get('private') and e['pixels'].count(pixel(e, '2154ceff')) > 400)
    blue = pixel(frame, '2154ceff')
    width = frame['width']
    top = frame['pixels'].find(blue) // (4 * width)
    bottom = frame['pixels'].rfind(blue) // (4 * width)
    click(browser, tab, width // 2, (top + bottom) // 2)


def exercise(binary, root, origin, repeat):
    browser = Browser(binary, root)
    marker = root / 'data/bitwarden-enabled'
    try:
        assert marker.exists() == repeat
        for tab in [1, 2]:
            browser.send(op='create', id=tab, url=origin + '/' + str(tab))
            browser.send(op='resize', id=tab, width=640, height=440, scale=1)
            browser.send(op='visible', id=tab, value=True)
            browser.until(lambda e: e['event'] == 'load' and e['id'] == tab and not e['loading'])
            assert field(browser, tab) == ''
        selected = 2 if repeat else 1
        browser.send(op='focus', id=selected, value=True)
        browser.send(op='bitwarden', id=selected)
        if not repeat:
            enable(browser, selected)
        browser.until(lambda e: e.get('private') and e['pixels'].count(pixel(e, '9012f5ff')) > 500)
        assert marker.exists()
        browser.send(op='text', id=selected, text='popup-only')
        wanted = 'filled-2' if repeat else 'filled-1'
        for _ in range(50):
            if field(browser, selected) == wanted:
                break
            time.sleep(.05)
        assert field(browser, selected) == wanted
        assert field(browser, 3 - selected) == ''
        if repeat:
            click(browser, selected, 525, 416)  # Disable
        else:
            browser.key(selected, 'escape')
        browser.until(lambda e: e['event'] == 'frame' and e['id'] == selected and not e['private'])
        assert marker.exists() != repeat
        browser.send(op='load', id=selected, url=f'chrome-extension://{STORE}/test.html')
        assert browser.until(lambda e: e['event'] == 'error')['message'] == 'Invalid browser URL'
        assert not any('chrome-extension:' in line or 'popup-only' in line for line in browser.log)
    finally:
        browser.close()


def main():
    config = Path(os.environ.get('XDG_CONFIG_HOME') or Path.home() / '.config')
    manifest = next((config / PACKAGE).glob('*/manifest.json'))
    public_key = json.loads(manifest.read_text())['key']
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        os.environ.update(HOME=directory, XDG_CONFIG_HOME=directory,
                          XDG_DATA_HOME=str(root / 'share'), XDG_CACHE_HOME=str(root / 'cache-home'))
        fixture(root, public_key)
        with http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                for repeat in (False, True):
                    exercise(sys.argv[1], root, f'http://127.0.0.1:{server.server_port}', repeat)
            finally:
                server.shutdown()
    print('PASS: opt-in, popup isolation, active-tab filling, persistent extension storage, disable')


if __name__ == '__main__':
    main()
