"""Run under dbus-run-session with a private bus and an absolute monitter-tray path.

Exercise the actual Qt D-Bus menu, since QAction::trigger bypasses the ID map
used by tray hosts. This helper has no connection to a Monitter backend.
"""
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time


def bus(*args):
    return json.loads(subprocess.check_output(
        ['busctl', '--user', '--timeout=3', '--json=short', '--', *args],
        stderr=subprocess.DEVNULL, text=True, timeout=5))


def menu(dest, method, *args):
    command = ['call', dest, '/MenuBar', 'com.canonical.dbusmenu', method, *args]
    if method == 'Event':
        subprocess.run(['busctl', '--user', '--timeout=3', '--', *command], check=True, timeout=5)
        return
    return bus(*command)['data'][1][2]


def actions(pid, expected):
    end = time.monotonic() + 8
    while time.monotonic() < end:
        for connection in bus('list'):
            if connection.get('pid') != pid:
                continue
            dest = connection['name']
            try:
                items = menu(dest, 'GetLayout', 'iias', '0', '1', '2', 'label', 'enabled')
            except subprocess.CalledProcessError:
                continue
            entries = {item['data'][1]['label']['data']: item['data'][0]
                       for item in items if 'label' in item['data'][1]}
            if 'Status: ' + expected in entries:
                return dest, entries
        time.sleep(.05)
    raise RuntimeError('Test tray did not publish ' + expected)


def exercise(tray):
    for seq in range(701):
        # Cross the 16-bit menu ID boundary with both label and size changes.
        agents = [f'Agent {i} round {seq}' for i in range(100 if seq % 2 else 99)]
        state = dict(type='state', activeAgents=agents, status=str(seq), busy=False)
        tray.stdin.write((json.dumps(state) + '\n').encode())
        if seq not in (0, 700):
            continue
        tray.stdin.flush()
        dest, entries = actions(tray.pid, str(seq))
        for label, action in [('Restart Monitter when agents finish', 'restart_when_idle'),
                              ('Restart Monitter now…', 'request_restart_now'),
                              ('Restart window', 'restart_gui')]:
            menu(dest, 'Event', 'isvu', str(entries[label]), 'clicked', 'i', '0', '0')
            assert select.select([tray.stdout], [], [], 3)[0], f'{label} lost at round {seq}'
            assert json.loads(tray.stdout.readline())['action'] == action
    print('PASS: all restart actions survived 69,749 changing agent labels')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as root:
        env = dict(os.environ, HOME=root, XDG_RUNTIME_DIR=root, QT_QPA_PLATFORM='offscreen')
        with subprocess.Popen([Path(sys.argv[1]).resolve(strict=True)], env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as tray:
            try:
                exercise(tray)
            finally:
                tray.stdin.close()
                tray.wait(timeout=10)
            assert tray.returncode == 0
