"""Exercise the Linux tray with real GUI clients in a private Sway session.

Run with Python 3 and the paths of the GUI and server binaries, in that order.
Requires unprivileged user namespaces, sway, swaymsg and wtype. Only the tray
menu transport is simulated. The fixture never contacts the desktop session.
"""
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

from owner_smoke import HELPER, send, wait_for, wait_ready


def exercise(root, action, clients):
    if os.getpid() != 1 or {line.split(':', 1)[0].strip() for line in Path('/proc/net/dev').read_text().splitlines()[2:]} != {'lo'}:
        raise RuntimeError("Missing isolated PID or network namespace")
    profile = root / 'com.monitter.gpui.experimental'
    profile.mkdir()
    runtime = root / 'runtime'
    runtime.mkdir(mode=0o700)
    env = dict(PATH=os.environ['PATH'], HOME=str(root), SMOKE_DIR=str(root),
               XDG_CURRENT_DESKTOP='sway', XDG_RUNTIME_DIR=str(runtime),
               DBUS_SESSION_BUS_ADDRESS='unix:path=' + str(root / 'nobus'),
               MONITTER_GPUI_PROFILE_DIR=str(profile), WLR_BACKENDS='headless',
               WLR_RENDERER=os.getenv('TEST_RENDERER', 'gles2'),
               WLR_LIBINPUT_NO_DEVICES='1')
    config = root / 'sway.conf'
    config.write_text('output * mode 1440x1100\nxwayland disable\n')

    def launch(label, *args):
        with (root / label).open('w') as log:
            return subprocess.Popen(args, env=env, stdout=log, stderr=subprocess.STDOUT)

    launch('sway.log', 'sway', '-c', config)
    sock = wait_for('private display', lambda: next(
        (p for p in runtime.glob('wayland-*') if p.is_socket()), None), 10)
    env.update(WAYLAND_DISPLAY=sock.name, SWAYSOCK=str(next(runtime.glob('sway-ipc*.sock'))))
    launch('keyboard.log', 'wtype', '-M', 'shift', '-m', 'shift', '-s', '180000')
    server = launch('server.log', root / 'monitter-gpui-server')
    wait_ready(root, server.pid)
    guis = []

    def switch(number):
        subprocess.run(['swaymsg', 'workspace', str(number)], env=env, check=True,
                       stdout=subprocess.DEVNULL, timeout=5)

    for i in range(clients):
        label = f'gui-{i}.log'
        gui = launch(label, root / 'monitter-gpui-desktop')
        guis.append(gui)

        def settled():
            log = (root / label).read_text()
            if gui.poll() is not None:
                raise RuntimeError(log[-800:])
            return 'operation=save' in log and 'result=success' in log.split('operation=save')[-1]

        wait_for('initial workspace save', settled, 20)
        switch(i + 2)

    if clients == 2:
        # Force two writers to edit the same saved layout. The first client
        # has the older SQLite revision and must preserve its own arrangement.
        for number in (1, 2, 1):
            switch(number)
            time.sleep(.5)
            subprocess.run(['wtype', '-M', 'ctrl', '-k', 't', '-m', 'ctrl'],
                           env=env, check=True, timeout=5)
            time.sleep(2)
        wait_for('stale writer', lambda: 'Workspaces changed in another window'
                 in (root / 'gui-0.log').read_text(), 10)
        switch(3)

    send(root, server.pid, action)

    def handed_off():
        # PID 1 must reap the old GUI and backend for the helper's exit checks.
        while os.waitpid(-1, os.WNOHANG)[0]:
            pass
        receipt = next(profile.glob('restart-*.receipt.json'), None)
        if not receipt:
            return False
        state = json.loads(receipt.read_text())
        if state == 'Complete':
            return True
        if isinstance(state, dict) and 'Failed' in state:
            raise RuntimeError(state)
        return False

    wait_for('replacement', handed_off, 80)
    owners = (root / 'helpers').read_text().splitlines()
    assert len(owners) == 2 and int(owners[0]) == server.pid and owners[0] != owners[1]
    wait_ready(root, int(owners[1]))
    for gui in guis:
        assert list(profile.glob(f'restart-close-{gui.pid}-*.ack.json'))
        assert not Path(f'/proc/{gui.pid}').exists()
    log = next(profile.glob('restart-*.log'))
    def restored():
        output = log.read_text()
        if 'panicked' in output:
            raise RuntimeError(output[-800:])
        return 'authoritative-workspace-ready' in output
    wait_for('restored workspace', restored, 20)
    time.sleep(2)
    assert 'panicked' not in log.read_text()
    assert any(p.resolve() == root / 'monitter-gpui-desktop'
               for p in Path('/proc').glob('[0-9]*/exe'))
    if clients == 2:
        with sqlite3.connect(profile / 'named-workspaces.sqlite3') as db:
            assert db.execute("SELECT COUNT(*) FROM saved_layouts WHERE label LIKE 'Recovered on restart %'").fetchone()[0]
    print(f'{clients} GUI clients, {action}, backend {owners[0]} → {owners[1]}, restored workspace')


if __name__ == '__main__':
    os.umask(0o077)
    if sys.argv[1] == '--isolated':
        exercise(Path(sys.argv[2]), sys.argv[3], int(sys.argv[4]))
    else:
        for action, clients in [('request_restart_now', 2), ('restart_when_idle', 1)]:
            with tempfile.TemporaryDirectory(prefix='tray-check-') as folder:
                root = Path(folder)
                for name, source in zip(('desktop', 'server'), sys.argv[1:3]):
                    shutil.copy2(source, root / ('monitter-gpui-' + name))
                helper = root / 'monitter-tray'
                helper.write_text(HELPER)
                helper.chmod(0o700)
                subprocess.run(['unshare', '--user', '--map-current-user', '--net', '--pid',
                                '--fork', '--mount-proc', '--kill-child', sys.executable,
                                __file__, '--isolated', folder, action, str(clients)],
                               check=True, timeout=155)
