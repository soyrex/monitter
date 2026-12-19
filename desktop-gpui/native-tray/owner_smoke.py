#!/usr/bin/env python3
"""Isolated Linux owner smoke: owner_smoke.py /absolute/path/to/monitter-gpui-server.

Requires cc and Python 3. Copies the executable to a temporary installation and
never reads or alters the user's Monitter profile. No real GUI is started.
"""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def wait_for(label, predicate, timeout=35):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = predicate()
        if value:
            return value
        time.sleep(.1)
    raise RuntimeError(f"Timed out: {label}")


def lines(path):
    try:
        return path.read_text().splitlines()
    except FileNotFoundError:
        return []


def live(pid):
    try:
        os.kill(pid, 0)
        stat = Path(f'/proc/{pid}/stat').read_text()
        return stat.rsplit(')', 1)[1].strip().split()[0] != 'Z'
    except (ProcessLookupError, FileNotFoundError):
        return False


HELPER = r'''#!/usr/bin/env python3
import json, os, select, sys, time
from pathlib import Path
p = Path(os.environ['SMOKE_DIR'])
with (p/'helpers').open('a') as f: f.write(str(os.getppid())+'\n')
commands = p / ('commands-' + str(os.getppid()))
commands.touch()
with commands.open() as c:
    pending = b''
    while True:
        ready, _, _ = select.select([sys.stdin.fileno()], [], [], .05)
        if ready:
            data = os.read(sys.stdin.fileno(), 65536)
            if not data: break
            pending += data
            while b'\n' in pending:
                line, pending = pending.split(b'\n', 1)
                # Simulate a menu event already in flight at the first poll.
                # Consume it once so the replacement cannot restart itself.
                initial = p / 'initial-command'
                if initial.exists():
                    action = initial.read_text()
                    initial.unlink()
                    print(json.dumps({'action': action}), flush=True)
                with (p/'states').open('ab') as f:
                    f.write(str(os.getppid()).encode() + b' ' + line + b'\n')
        command = c.readline().strip()
        if command == 'exit': break
        if command:
            print(json.dumps({'action': command}), flush=True)
'''

# A real executable is required: /proc/PID/exe must identify the exact GUI.
GUI = r'''
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/stat.h>
int main(void) {
    const char *profile = getenv("MONITTER_GPUI_PROFILE_DIR");
    const char *root = getenv("SMOKE_DIR");
    if (!profile || !root) return 2;
    char file[4096]; snprintf(file, sizeof(file), "%s/guis", root);
    FILE *f = fopen(file, "a"); if (!f) return 3;
    fprintf(f, "%ld\n", (long)getpid()); fclose(f);
    snprintf(file, sizeof(file), "%s/restart-close-%ld.json", profile, (long)getpid());
    char hold[4096]; snprintf(hold, sizeof(hold), "%s/hold-close", root);
    for (;;) {
        if (access(hold, F_OK) == 0) { usleep(50000); continue; }
        f = fopen(file, "r");
        if (f) {
            char data[4096] = {0}; size_t n = fread(data, 1, sizeof(data)-1, f); fclose(f);
            char *token = strstr(data, "\"token\":\"");
            if (!token) return 4; token += strlen("\"token\":\"");
            char *end = strchr(token, '"'); if (!end) return 5;
            char uuid[80]; size_t len = end-token; if (len >= sizeof(uuid)) return 6;
            memcpy(uuid, token, len); uuid[len] = 0;
            char ack[4096]; snprintf(ack, sizeof(ack), "%s/restart-close-%ld-%s.ack.json", profile, (long)getpid(), uuid);
            f = fopen(ack, "w"); if (!f) return 7;
            chmod(ack, 0600); fwrite(data, 1, n, f); fflush(f); fsync(fileno(f)); fclose(f);
            return 0;
        }
        usleep(50000);
    }
}
'''


def send(root, pid, action):
    with (root / f"commands-{pid}").open('a') as f:
        f.write(action + '\n')
        f.flush()


def wait_ready(root, pid, after=0):
    def ready():
        matches = [line for line in lines(root/'states') if line.startswith(f"{pid} ")]
        if len(matches) <= after:
            return False
        state = json.loads(matches[-1].split(' ', 1)[1])
        return not state.get('busy', True)
    wait_for(f'helper {pid} ready', ready)


def assert_owned(pid, server, profile):
    # Cleanup only a process proved to be this test's temporary installation.
    proc = Path('/proc') / str(pid)
    try:
        image = os.readlink(proc / 'exe').removesuffix(' (deleted)')
        env = (proc / 'environ').read_bytes().split(b'\0')
    except FileNotFoundError:
        return False
    return image == str(server) and os.fsencode('MONITTER_GPUI_PROFILE_DIR=' + str(profile)) in env


def main():
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    source = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix='monitter-owner-smoke-') as tmp:
        root = Path(tmp)
        profile = root / 'com.monitter.gpui.experimental'
        profile.mkdir(mode=0o700)
        server = root / 'monitter-gpui-server'
        gui = root / 'monitter-gpui-desktop'
        helper = root / 'monitter-tray'
        shutil.copy2(source, server)
        (root/'gui.c').write_text(GUI)
        subprocess.run(['cc', '-O2', '-o', str(gui), str(root/'gui.c')], check=True)
        env = dict(os.environ, MONITTER_GPUI_PROFILE_DIR=str(profile), SMOKE_DIR=str(root))
        log = (root/'server.log').open('w+')
        proc = None
        try:
            # Missing helper must not stop the backend.
            proc = subprocess.Popen([str(server), '--gui-app', str(gui)], env=env, stdout=log, stderr=log)
            wait_for('headless backend startup', lambda: 'backend server ready:' in (root/'server.log').read_text())
            time.sleep(.5)
            assert proc.poll() is None, 'backend exited without helper'
            proc.terminate(); proc.wait(timeout=20); proc = None
            print('PASS: missing helper leaves backend running')

            helper.write_text(HELPER); helper.chmod(0o755)
            proc = subprocess.Popen([str(server), '--gui-app', str(gui)], env=env, stdout=log, stderr=log)
            pid = proc.pid
            wait_for('helper startup', lambda: str(pid) in lines(root/'helpers'))
            wait_ready(root, pid)
            # Initial state, immediate activity poll and next five-second poll.
            # Idle sampling must never flash busy or publish duplicate frames.
            time.sleep(5.5)
            idle = [json.loads(line.split(' ', 1)[1]) for line in lines(root/'states')
                    if line.startswith(f'{pid} ')]
            assert len(idle) == 1 and not idle[0]['busy'], idle
            print('PASS: idle activity polling sends no redundant tray states')
            send(root, pid, 'exit')
            time.sleep(.5)
            assert proc.poll() is None, 'backend exited when helper exited'
            proc.terminate(); proc.wait(timeout=20); proc = None
            print('PASS: helper EOF leaves backend running')

            proc = subprocess.Popen([str(server), '--gui-app', str(gui)], env=env, stdout=log, stderr=log)
            pid = proc.pid
            wait_for('second helper startup', lambda: str(pid) in lines(root/'helpers'))
            wait_ready(root, pid)
            send(root, pid, 'open')
            wait_for('GUI opened', lambda: len(lines(root/'guis')) == 1)
            first_gui = int(lines(root/'guis')[0])
            wait_ready(root, pid)
            state_count = len([x for x in lines(root/'states') if x.startswith(f'{pid} ')])
            send(root, pid, 'restart_gui')
            wait_for('GUI restarted', lambda: len(lines(root/'guis')) >= 2)
            assert proc.poll() is None and not live(first_gui), 'GUI restart affected backend or retained old GUI'
            print('PASS: GUI restart preserves backend')
            wait_ready(root, pid, state_count)
            before_helpers = set(lines(root/'helpers'))
            restarted_window = int(lines(root/'guis')[-1])
            hold = root/'hold-close'
            hold.touch()
            send(root, pid, 'request_restart_now')
            def retry_available():
                states = [json.loads(line.split(' ', 1)[1]) for line in lines(root/'states')
                          if line.startswith(f"{pid} ")]
                return states and states[-1].get('restartRetryable', False)
            wait_for('retry enabled after close timeout', retry_available, 35)
            assert proc.poll() is None, 'backend exited without an acknowledged GUI close'
            close_request = profile / f'restart-close-{restarted_window}.json'
            first_request = close_request.read_bytes()
            send(root, pid, 'retry_restart')
            wait_for('fresh GUI close request', lambda: close_request.read_bytes() != first_request)
            hold.unlink()
            # Leave the exited backend unreaped until its replacement is ready.
            # A zombie has released its resources even though its PID still exists.
            wait_for('old backend coordinated exit after retry', lambda: not live(pid), 45)
            replacement = int(wait_for('replacement helper', lambda: next((x for x in lines(root/'helpers') if x not in before_helpers and assert_owned(int(x), server, profile)), None), 45))
            assert replacement != pid and assert_owned(replacement, server, profile)
            wait_for('restart completion receipt', lambda: any('"Complete"' in p.read_text() for p in profile.glob('restart-*.receipt.json')), 45)
            assert proc.wait(timeout=5) == 0
            print('PASS: Restart Monitter now on an idle backend completes without confirmation')
            restarted_gui = int(lines(root/'guis')[-1])
            wait_ready(root, replacement)
            send(root, replacement, 'quit')
            wait_for('replacement shutdown', lambda: not live(replacement), 35)
            assert not live(restarted_gui), 'confirmed quit left test GUI alive'
            proc = None
            print('PASS: confirmed quit closes GUI and backend')

            # A background poll used to set busy and silently discard both
            # commands before the next iteration processed the poll result.
            for action in ('restart_when_idle', 'request_restart_now'):
                before = set(profile.glob('restart-*.receipt.json'))
                before_guis = len(lines(root/'guis'))
                (root/'initial-command').write_text(action)
                proc = subprocess.Popen([str(server), '--gui-app', str(gui)], env=env, stdout=log, stderr=log)
                pid = proc.pid
                wait_for(f'{action} accepted at startup', lambda: not live(pid), 35)
                assert proc.wait(timeout=5) == 0
                wait_for(f'{action} handoff', lambda: any(
                    path not in before and '"Complete"' in path.read_text()
                    for path in profile.glob('restart-*.receipt.json')), 45)
                replacement = int(lines(root/'helpers')[-1])
                assert replacement != pid and assert_owned(replacement, server, profile)
                assert len(lines(root/'guis')) == before_guis + 1
                reopened = int(lines(root/'guis')[-1])
                assert assert_owned(reopened, gui, profile)
                wait_ready(root, replacement)
                send(root, replacement, 'quit')
                wait_for('test replacement shutdown', lambda: not live(replacement), 35)
                assert not live(reopened)
                proc = None
                print(f'PASS: {action} survives the initial activity poll')
        except Exception:
            log.flush()
            print('--- isolated backend log ---', file=sys.stderr)
            print((root/'server.log').read_text(), file=sys.stderr)
            for restart_log in profile.glob('restart-*.log'):
                print(f'--- {restart_log.name} ---', file=sys.stderr)
                print(restart_log.read_text(), file=sys.stderr)
            print('--- tray states ---', file=sys.stderr)
            print('\n'.join(lines(root/'states')), file=sys.stderr)
            raise
        finally:
            # Only the test's exact executable and profile may be signalled.
            for value in lines(root/'helpers'):
                pid = int(value)
                if assert_owned(pid, server, profile):
                    os.kill(pid, signal.SIGTERM)
            for value in lines(root/'guis'):
                pid = int(value)
                if assert_owned(pid, gui, profile):
                    os.kill(pid, signal.SIGTERM)
            if proc is not None and proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=20)
            def all_stopped():
                for value in lines(root/'helpers'):
                    if assert_owned(int(value), server, profile) and live(int(value)):
                        return False
                for value in lines(root/'guis'):
                    if assert_owned(int(value), gui, profile) and live(int(value)):
                        return False
                return True
            wait_for('owned test processes to stop', all_stopped, 20)
            log.close()


if __name__ == '__main__':
    main()
