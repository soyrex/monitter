#!/usr/bin/env python3
"""Exercise an isolated helper through the real session tray bus; no backend actions."""
import json
import select
import subprocess
import sys
import time
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)

def call(service, path, method, signature=None, args=()):
    interface, member = method.rsplit('.', 1)
    return bus.call_sync(service, path, interface, member,
        GLib.Variant(signature, args) if signature else None, None,
        Gio.DBusCallFlags.NONE, 3000, None).unpack()

def items():
    return set(call('org.kde.StatusNotifierWatcher', '/StatusNotifierWatcher',
        'org.freedesktop.DBus.Properties.Get', '(ss)',
        ('org.kde.StatusNotifierWatcher', 'RegisteredStatusNotifierItems'))[0])

before = items()
helper = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True)
try:
    deadline = time.monotonic() + 5
    owned = None
    while time.monotonic() < deadline:
        for entry in items() - before:
            service = entry.split('/')[0]
            pid = call('org.freedesktop.DBus', '/org/freedesktop/DBus',
                       'org.freedesktop.DBus.GetConnectionUnixProcessID', '(s)', (service,))[0]
            if pid == helper.pid:
                owned = service
                break
        if owned: break
        time.sleep(.05)
    assert owned, 'helper did not register with tray host'

    def state():
        helper.stdin.write(json.dumps(dict(type='state', status='Isolated tray verification',
            activeAgents=['Fixture & agent'], restartPending=False, busy=False)) + '\n')
        helper.stdin.flush()
        time.sleep(.15)

    def layout():
        return call(owned, '/MenuBar', 'com.canonical.dbusmenu.GetLayout',
                    '(iias)', (0, -1, ['label', 'enabled']))[1]

    def rows(node):
        result = {node[1].get('label', ''): (node[0], node[1])}
        for child in node[2]: result.update(rows(child))
        return result

    initial = rows(layout())
    assert not initial['Open Monitter'][1]['enabled']
    # Bad/oversized messages cannot hide a subsequent valid state or emit an action.
    helper.stdin.write('not json\n' + 'x' * 70000 + '\n')
    helper.stdin.flush()
    state()
    menu = rows(layout())
    expected = ['Open Monitter', 'Restart window', 'Restart Monitter when agents finish',
                'Restart Monitter now…', 'Cancel pending restart', 'Quit Monitter…']
    for label in expected: assert label in menu, label
    assert menu['Open Monitter'][1].get('enabled', True)
    assert not menu['Cancel pending restart'][1]['enabled']
    call(owned, '/MenuBar', 'com.canonical.dbusmenu.Event', '(isvu)',
         (menu['Open Monitter'][0], 'clicked', GLib.Variant('i', 0), 0))
    assert select.select([helper.stdout], [], [], 3)[0]
    assert json.loads(helper.stdout.readline()) == {'action': 'open'}
    helper.stdin.write(json.dumps({'type':'state', 'status':'Busy', 'busy':True})+'\n')
    helper.stdin.flush(); time.sleep(.15)
    menu = rows(layout())
    assert all(not menu[label][1]['enabled'] for label in expected)
    print(json.dumps({'registered':True, 'menuActions':len(expected), 'openProtocol':True,
                      'busyGating':True, 'malformedInputRecovery':True}))
finally:
    helper.stdin.close()
    assert helper.wait(timeout=5) == 0
    time.sleep(.1)
    if owned: assert not any(x.startswith(owned+'/') for x in items())
