"""Run checked one- and eight-client HTTP trials after bench.py --build."""
import argparse
from contextlib import ExitStack
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import platform
import shutil
from statistics import median
import subprocess as sp
import time

from bench import COMMANDS, REQUEST, WARM, rotate, rss, server

TRIALS, ROUNDS, COUNT = 4, 4, 512


def period(trial, clients):
    order = rotate(list(COMMANDS), trial)
    run = {name: dict(samples=[]) for name in order}
    with ExitStack() as stack:
        servers = {k: stack.enter_context(server(k, run[k])) for k in order}
        for r in range(ROUNDS):
            for k in rotate(order, r):
                cmd = ['./client', '%s:%d' % servers[k], str(clients), str(COUNT)]
                sample = json.loads(sp.check_output(cmd, timeout=15))
                if (sample['errors'] or len(sample['latencyNs']) != COUNT
                        or any(ns <= 0 for ns in sample['latencyNs']) or sample['wallNs'] <= 0):
                    raise ValueError(f"Invalid {k} trial {trial} round {r}: {sample['errors'][:2]}")
                sample.update(rssKiB=rss(run[k]['pid']), round=r)
                run[k]['samples'].append(sample)
    return run


def summary(runs, name):
    engines = [r[name] for r in runs]
    batches = [b for e in engines for b in e['samples']]
    ns = sorted(n for b in batches for n in b['latencyNs'])

    def pct(p):
        return ns[math.ceil(len(ns) * p / 100) - 1] / 1000

    def rps(rows):
        return round(sum(len(b['latencyNs']) for b in rows) * 1e9 / sum(b['wallNs'] for b in rows))

    return dict(verified=len(ns), errors=0, medianUs=median(ns) / 1000, p95Us=pct(95), p99Us=pct(99),
                rps=rps(batches), readyKiB=median(e['readyKiB'] for e in engines),
                warmKiB=median(e['warmKiB'] for e in engines),
                rssMedianKiB=median(b['rssKiB'] for b in batches),
                rssSampleMaxKiB=max(b['rssKiB'] for b in batches),
                trialRps=[rps(e['samples']) for e in engines])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--workers', type=int, default=1, choices=range(1, 33))
    parser.add_argument('--output', type=Path, default=Path('load.json'))
    args = parser.parse_args()
    if args.workers > 1:
        for name in ('VM', 'standalone'):
            # The CLI expects --locked after the service grants.
            pos = COMMANDS[name].index('--serve') + 1
            COMMANDS[name][pos:pos] = ['--workers', str(args.workers)]
    sp.run(['go', 'build', '-o', 'client', 'client.go'], check=True)
    files = ['bench.py', 'load.py', 'client.go', 'client', 'health.go', 'health.php',
             'app/health.kscript', 'app/kscript.lock', 'app/kscript-http/src/index.kscript',
             'kscript-libraries-v1.json', 'kscript', 'health-go', 'health-native', shutil.which('php')]
    meta = dict(platform=platform.platform(), startUTC=time.strftime('%FT%TZ', time.gmtime()),
                cpus=os.cpu_count(), cpu=next(l for l in Path('/proc/cpuinfo').read_text().splitlines()
                                                if l.startswith('model name')),
                versions=[platform.python_version()] + [sp.check_output(cmd.split(), text=True).splitlines()[0]
                    for cmd in ['go version', 'php -n -v', './kscript --version', 'rustc -V']],
                artifacts={p: dict(bytes=Path(p).stat().st_size, sha256=sha256(Path(p).read_bytes()).hexdigest())
                           for p in files}, commands=COMMANDS, request=REQUEST.decode(), warmup=WARM,
                rounds=ROUNDS, perBatch=COUNT, load=os.getloadavg())
    runs = {1: [], 8: []}
    for trial in range(TRIALS):
        for clients in rotate([1, 8], trial):
            runs[clients].append(period(trial, clients))
    results = {c: {k: summary(runs[c], k) for k in COMMANDS} for c in runs}
    meta.update(endUTC=time.strftime('%FT%TZ', time.gmtime()), endLoad=os.getloadavg())
    args.output.write_text(json.dumps(dict(meta=meta, results=results, runs=runs)) + '\n')
    print(json.dumps(results, indent=2))


if __name__ == '__main__':
    main()
