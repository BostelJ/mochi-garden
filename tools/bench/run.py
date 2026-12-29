#!/usr/bin/env python3
"""Measures one build of Mochi Garden with real windows: CPU, memory and time to start, each app on
its own scratch garden with the stand-in claude. Opens windows, so ask before using someone's screen.
  tools/bench/run.py <App.app> <garden.json> [seconds] [garden|terminal] [idle|work]
Only the app it opened is measured and closed."""
import json, os, re, shutil, subprocess, sys, tempfile, time

here = os.path.dirname(os.path.abspath(__file__))
app, garden = os.path.abspath(sys.argv[1]), sys.argv[2]
secs = float(sys.argv[3]) if len(sys.argv) > 3 else 12
view = sys.argv[4] if len(sys.argv) > 4 else 'garden'
mode = sys.argv[5] if len(sys.argv) > 5 else 'work'
sh = lambda *a: subprocess.run(a, capture_output=True, text=True).stdout
binary = os.path.join(app, 'Contents/MacOS', os.listdir(os.path.join(app, 'Contents/MacOS'))[0])

data = tempfile.mkdtemp(prefix='mochi-bench-')
g = json.load(open(garden))
for p in g['plots']:
    p['cwd'] = '/tmp'
json.dump(g, open(f'{data}/garden.json', 'w'))
json.dump({'terminal_only': view == 'terminal'}, open(f'{data}/prefs.json', 'w'))
# both apps look for claude on the login shell's PATH: give them a shell that knows only ours
shell = f'{data}/shell'
open(shell, 'w').write(f'#!/bin/sh\nPATH={here}:/usr/bin:/bin exec /bin/sh -c "$2"\n')
os.chmod(shell, 0o755)

def pids(pattern):
    return set(sh('pgrep', '-f', pattern).split())
def cpu(ps):
    total = 0.0
    for line in sh('ps', '-o', 'cputime=', '-p', ','.join(ps)).split('\n'):
        t = 0.0
        for part in filter(None, line.strip().split(':')):
            t = t * 60 + float(part)
        total += t
    return total
def memory(p):
    m = re.search(r'Footprint: ([\d.]+) (KB|MB|GB)', sh('footprint', '-p', p))
    return float(m[1]) * {'KB': 1 / 1024, 'MB': 1, 'GB': 1024}[m[2]] if m else 0.0

webkit = r'com\.apple\.WebKit\.(WebContent|GPU|Networking)'
before, had = pids(webkit), pids(re.escape(binary))
env = {'MOCHI_DATA_DIR': data, 'SHELL': shell, 'MOCHI_BENCH': mode, 'MOCHI_BENCH_VIEW': view, 'MOCHI_DEMO_ONLY': view}
began = time.time()
# -g: opens behind whatever is in front, and leaves the keyboard where it is
subprocess.run(['open', '-g', '-n', '-a', app] + [x for k, v in env.items() for x in ('--env', f'{k}={v}')], check=True)
main = set()
try:
    want = len(g['open'])
    while time.time() - began < 20:
        main = main or pids(re.escape(binary)) - had
        try:
            log = open(f'{data}/started.log').read().split()
        except OSError:
            log = []
        if main and len(log) >= want:
            break
        time.sleep(0.05)
    if not main or len(log) < want:
        sys.exit(f'only {len(log)} of {want} sessions started')
    ready = max(map(float, log)) - began
    time.sleep(6)  # let everyone walk in and sit down
    ours = main | (pids(webkit) - before)
    a, t = cpu(ours), time.time()
    time.sleep(secs)
    used, took = cpu(ours) - a, time.time() - t
    print(json.dumps({'app': os.path.basename(app), 'view': view, 'mode': mode, 'cpu_percent': round(used / took * 100, 2), 'memory_mb': round(sum(map(memory, ours))), 'processes': len(ours), 'start_s': round(ready, 2)}))
finally:
    for p in main:
        subprocess.run(['kill', p])
    time.sleep(1)
    shutil.rmtree(data, ignore_errors=True)
