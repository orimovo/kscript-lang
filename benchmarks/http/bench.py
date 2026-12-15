"""Linux, Python 3.11+, Rust/Go/PHP on PATH. Copy kscript and its catalogue next to this file.
Run python3 -B bench.py --build then python3 -B bench.py. No services outside loopback."""
from contextlib import ExitStack, contextmanager
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import platform
import shutil
import socket
from statistics import median
import subprocess as sp
import sys
from tempfile import TemporaryDirectory
import time

ROOT = Path(__file__).resolve().parent
os.chdir(ROOT)
os.environ.update(KSCRIPT_CATALOG=str(ROOT/'kscript-libraries-v1.json'),
                  KSCRIPT_HOME=str(ROOT/'config'), KSCRIPT_ENV='prod',
                  GOPROXY='off', GOENV='off', GOTOOLCHAIN='local')
os.environ.pop('PHP_CLI_SERVER_WORKERS', None)
CLOCK = time.perf_counter_ns
TRIALS, ROUNDS, WARM, COUNT = 4, 8, 250, 250
HOST = '127.0.0.1'
REQUEST = b'GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n'
COMMANDS = {
    'Go': ['./health-go', '{}'],
    'PHP': ['php', '-n', '-S', '{}', 'health.php'],
    'VM': ['./kscript', 'run', 'app/health.kscript', '--serve', '--listen', '{}', '--locked'],
    'standalone': ['./health-native', '--serve', '--listen', '{}'],
}

def build():
    sp.run(['go', 'build', '-o', 'health-go', 'health.go'], check=True)
    if not Path('app').exists():
        sp.run(['./kscript', 'new', '--web', 'app'], check=True)
    shutil.copy('health.kscript', 'app')
    sp.run(['../kscript', 'lock', 'health.kscript'], cwd='app', check=True)
    with TemporaryDirectory(dir=ROOT) as work:
        out = Path(work)/'health-native'
        sp.run(['../kscript', 'build', 'health.kscript', '--out', out, '--locked'], cwd='app', check=True)
        out.replace('health-native')

def request(addr):
    start = CLOCK()
    data = b''
    with socket.socket() as s:
        s.settimeout(3)
        s.connect(addr)
        s.sendall(REQUEST)
        while chunk := s.recv(8192):
            data += chunk
    ns = CLOCK() - start
    head, _, body = data.partition(b'\r\n\r\n')
    lines = head.lower().split(b'\r\n')
    required = [b'connection: close', b'content-length: 2', b'x-content-type-options: nosniff',
                b"content-security-policy: default-src 'none'", b'content-type: text/plain; charset=utf-8']
    if lines[0] != b'http/1.1 200 ok' or body != b'ok' or any(h not in lines for h in required):
        raise RuntimeError(data[:500])
    return ns

def rss(pid):
    return int(next(l.split()[1] for l in Path(f'/proc/{pid}/smaps_rollup').read_text().splitlines()
                    if l.startswith('Rss:')))

@contextmanager
def server(name, info):
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        addr = sock.getsockname()
    cmd = [arg.format(f'{HOST}:{addr[1]}') for arg in COMMANDS[name]]
    with sp.Popen(cmd, stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL) as proc:
        try:
            deadline = time.monotonic()+5
            while True:
                if proc.poll() is not None:
                    raise RuntimeError(f'{cmd} exited {proc.returncode}')
                try:
                    request(addr)
                    break
                except ConnectionRefusedError:
                    if time.monotonic() > deadline:
                        raise
                    time.sleep(.005)
            info['pid'] = proc.pid
            info['readyKiB'] = rss(proc.pid)
            for _ in range(WARM):
                request(addr)
            info['warmKiB'] = rss(proc.pid)
            yield addr
            if proc.poll() is not None:
                raise RuntimeError(f'{cmd} exited during benchmark')
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=2)
                except sp.TimeoutExpired:
                    proc.kill()
                    proc.wait()

def rotate(seq, n):
    n %= len(seq)
    return seq[n:] + seq[:n]

def trial(t):
    order = rotate(list(COMMANDS), t)
    run = {k: dict(samples=[]) for k in order}
    with ExitStack() as stack:
        servers = {k: stack.enter_context(server(k, run[k])) for k in order}
        for r in range(ROUNDS):
            for k in rotate(order, r):
                start = CLOCK()
                timings = [request(servers[k]) for _ in range(COUNT)]
                wall = CLOCK() - start
                run[k]['samples'].append(dict(wallNs=wall, rssKiB=rss(run[k]['pid']), latencyNs=timings))
    return run

def summary(runs, name):
    instances = [t[name] for t in runs]
    rows = [r for i in instances for r in i['samples']]
    ns = sorted(n for r in rows for n in r['latencyNs'])
    def pct(p):
        return round(ns[math.ceil(len(ns)*p/100)-1]/1000, 3)
    return dict(verified=len(ns), errors=0, medianUs=median(ns)/1000, p95Us=pct(95), p99Us=pct(99),
                serialRps=round(len(ns)*1e9/sum(r['wallNs'] for r in rows)),
                readyMedianKiB=median(i['readyKiB'] for i in instances),
                warmMedianKiB=median(i['warmKiB'] for i in instances),
                rssMedianKiB=median(r['rssKiB'] for r in rows),
                rssSampleMaxKiB=max(r['rssKiB'] for r in rows),
                trialMedianUs=[median(n for r in i['samples'] for n in r['latencyNs'])/1000 for i in instances])

if __name__ == '__main__':
    if sys.argv[1:] == ['--build']:
        build()
        sys.exit()
    files = ['bench.py','health.go','health.php','app/health.kscript','app/kscript.lock',
             'app/kscript-http/src/index.kscript','kscript-libraries-v1.json','kscript',
             'health-go','health-native',shutil.which('php')]
    meta = dict(platform=platform.platform(), startUTC=time.strftime('%FT%TZ', time.gmtime()),
                cpu=next(l for l in Path('/proc/cpuinfo').read_text().splitlines() if l.startswith('model name')),
                versions=[platform.python_version()] + [sp.check_output(cmd.split(), text=True).splitlines()[0]
                    for cmd in ['go version', 'php -n -v', './kscript --version', 'rustc -V']],
                artifacts={p:dict(bytes=Path(p).stat().st_size,sha256=sha256(Path(p).read_bytes()).hexdigest())
                           for p in files}, commands=COMMANDS, request=REQUEST.decode(), warmup=WARM,
                rounds=ROUNDS, perBatch=COUNT, concurrency=1, load=os.getloadavg())
    runs = [trial(t) for t in range(TRIALS)]
    results = {k:summary(runs, k) for k in COMMANDS}
    Path('results.json').write_text(json.dumps(dict(meta=meta, results=results, runs=runs))+'\n')
    print(json.dumps(results, indent=2))
