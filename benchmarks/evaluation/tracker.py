"""Check and time the issue tracker example (plan steps 08 to 10) on loopback.

The application, its fixtures and its end-to-end check come from a
kscript-libraries checkout. The check runs first and its result is recorded
either way. Timing then reads one issue as a signed-in editor, through the
hand-written form and through the component, on the VM and standalone.
Local and offline: SQLite stores in a temporary directory, no browser.
"""
import argparse
import json
import math
import os
from pathlib import Path
import statistics
import subprocess as sp
import sys
import tempfile
import time

PAGES = ("/issues/7", "/cards/7")


def summary(data):
    ordered = sorted(data)
    return {"requests": len(ordered), "medianUs": statistics.median(ordered) / 1000,
            "p95Us": ordered[math.ceil(len(ordered) * .95) - 1] / 1000}


def check(libraries, cli, provider):
    result = sp.run([sys.executable, "-B", libraries / "tests/issues_web.py", cli, provider],
                    capture_output=True, text=True, timeout=600)
    return {"passed": result.returncode == 0, "output": (result.stdout + result.stderr)[-3000:]}


def measure(libraries, cli, provider, root, rounds, count):
    sys.path.insert(0, str(libraries / "tests"))
    import issues_web as issues
    from browser_auth import configure
    from web import listening

    web = root / "web"
    issues.prepare(cli, web)
    built = {entry: issues.build(cli, web, entry) for entry in ("migrate", "seed")}
    server = issues.build(cli, web, "main")
    private = root / "private"
    private.mkdir(mode=0o700)
    stores = {name: str(private / (name + ".sqlite")) for name in ("database", "identity")}
    service = configure(provider, private / "app", stores | {"crypto": True})
    background = configure(provider, private / "worker",
                           {"database": stores["database"], "jobs": str(private / "jobs.sqlite")})
    for entry, grant in (("migrate", background), ("seed", service)):
        issues.run([built[entry], "--service", grant], web)
    issues.sql(stores["database"], "INSERT INTO issues (team, id, title, revision) VALUES (7, 7, ?, 12)",
               issues.TITLE)

    flags = ["--service", service, "--workers", "2"]
    commands = {"standalone": [server, "--serve", "--listen", "127.0.0.1:0", *flags],
                "vm": [cli, "serve", "--port", "0", *flags, "--locked"]}
    timings = {(mode, page): [] for mode in commands for page in PAGES}
    loads = []
    for number in range(rounds):
        # Alternate which mode goes first so host drift does not favour one.
        order = list(commands) if number % 2 == 0 else list(commands)[::-1]
        for mode in order:
            with listening(commands[mode], web) as (_, address):
                request = issues.browser(address)
                cookie, _ = issues.sign_in(request, "editor")
                for page in PAGES:
                    for index in range(-5, count):
                        start = time.perf_counter_ns()
                        body = request(page, cookie=cookie)[0]
                        elapsed = time.perf_counter_ns() - start
                        if "&lt;script&gt;" not in body:
                            raise ValueError(f"{mode} {page} returned an unexpected page")
                        if index >= 0:
                            timings[mode, page].append(elapsed)
        loads.append(os.getloadavg())
    return {"rounds": rounds, "requestsPerRound": count, "loadAfterEachRound": loads,
            "pages": [{"mode": mode, "page": page, **summary(data),
                       "roundMedianUs": [statistics.median(data[i:i + count]) / 1000
                                         for i in range(0, len(data), count)]}
                      for (mode, page), data in timings.items()]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--libraries", type=Path, required=True, help="kscript-libraries checkout or export")
    parser.add_argument("--revision", required=True, help="the revision of that checkout")
    parser.add_argument("--kscript", type=Path, required=True, help="release with host features")
    parser.add_argument("--provider", type=Path, required=True, help="release kscript-services")
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--requests", type=int, default=100)
    parser.add_argument("--output", type=Path, required=True, help="new JSON file")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("--output must be a new file")
    if not __debug__:
        parser.error("run Python with assertions enabled")
    libraries, cli, provider = (p.resolve(strict=True) for p in (args.libraries, args.kscript, args.provider))
    report = {"librariesRevision": args.revision, "startUTC": time.strftime("%FT%TZ", time.gmtime()),
              "startLoad": os.getloadavg(), "check": check(libraries, cli, provider)}
    try:
        with tempfile.TemporaryDirectory(prefix="kscript-eval-") as directory:
            report["timing"] = measure(libraries, cli, provider, Path(directory).resolve(),
                                       args.rounds, args.requests)
    except Exception as error:
        report["timing"] = {"error": repr(error)[:3000]}
    report.update(endUTC=time.strftime("%FT%TZ", time.gmtime()), endLoad=os.getloadavg())
    text = json.dumps(report, separators=(",", ":"))
    for folder, alias in ((libraries, "$LIBRARIES"), (cli.parent, "$BIN"), (Path.home(), "$HOME")):
        text = text.replace(str(folder), alias)
    args.output.write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0 if report["check"]["passed"] and "pages" in report["timing"] else 1


if __name__ == "__main__":
    sys.exit(main())
