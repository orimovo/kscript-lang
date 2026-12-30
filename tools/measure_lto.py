"""TEMPORARY: size, build time, repeated builds and error positions, before and after."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
EXE = ".exe" if os.name == "nt" else ""
FAILING = '''fn pick(items: list<int>, at: int): int => items[at]
fn deep(at: int): string => "{pick([1], at)}"
fn big(seed: int): int => seed * 9223372036854775807

fn handle(request: http.Request): bool {
    if request.path == "/index" { return http.respond(request, http.ok, deep(5)) }
    if request.path == "/math" { return http.respond(request, http.ok, "{big(3)}") }
    if request.path == "/throw" { throw HttpWrite "on purpose" }
'''


def run(*command, cwd=ROOT, env=None):
    done = subprocess.run([str(c) for c in command], cwd=cwd, env={**os.environ, **(env or {})},
                          capture_output=True, text=True, encoding="utf-8", errors="replace")
    if done.returncode:
        sys.exit(f"{command}: {done.stdout[-4000:]}{done.stderr[-4000:]}")
    return done.stdout


def compiler(source, target, out):
    started = time.monotonic()
    run("cargo", "build", "--locked", "--release", "--features", "host,fast-build", "--bin", "kscript",
        "--target-dir", target, cwd=source)
    seconds = time.monotonic() - started
    shutil.copy2(target / "release" / f"kscript{EXE}", out)
    shutil.rmtree(target, ignore_errors=True)
    return seconds


def failures(app, folder):
    with subprocess.Popen([str(app), "--serve", "--listen", "127.0.0.1:0", "--read", "data"], cwd=folder,
                          stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True) as server:
        line = server.stderr.readline()
        while line and not line.startswith("LISTENING"):
            line = server.stderr.readline()
        address = line.split()[1]
        for path in ("index", "math", "throw"):
            try:
                urllib.request.urlopen(f"http://{address}/{path}", timeout=30).read()
            except (urllib.error.URLError, ConnectionError):
                pass
        time.sleep(1)
        server.kill()
        return re.sub(r'"time":"[^"]*",|"ms":\d+', "", server.stderr.read())


def main():
    name, work = sys.argv[1], ROOT.parent / "measure"
    work.mkdir()
    run("git", "worktree", "add", "--detach", work / "before", "origin/main")
    run(sys.executable, "-B", "tools/catalogue.py", "fetch", "--output", "target")
    catalogue = {"KSCRIPT_CATALOG": str(ROOT / "target/kscript-libraries-v1.json")}
    results = {}
    for label, source in (("before", work / "before"), ("after", ROOT)):
        sizes, apps = [], []
        for turn in (1, 2):
            cli = work / f"kscript-{label}-{turn}{EXE}"
            # The same target folder each time, as a release has.
            sizes.append(compiler(source, work / "target", cli))
            folder = work / f"{label}-{turn}"
            folder.mkdir()
            run(cli, "make", "app", "w", "--web", cwd=folder, env=catalogue)
            folder /= "w"
            if turn == 2:
                shutil.rmtree(folder)
                shutil.copytree(work / f"{label}-1" / "w", folder,
                                ignore=shutil.ignore_patterns(f"app{EXE}", f"again{EXE}"))
            app = folder / f"app{EXE}"
            run(cli, "build", "web.kscript", "--out", app, "--fast", "--locked", cwd=folder, env=catalogue)
            apps.append(app.read_bytes())
            again = folder / f"again{EXE}"
            run(cli, "build", "web.kscript", "--out", again, "--fast", "--locked", cwd=folder, env=catalogue)
            print(f"{label}: compiler {turn}: same program built twice gives same bytes: "
                  f"{apps[-1] == again.read_bytes()}", flush=True)
        print(f"{label}: two builds of the compiler give the same built program: {apps[0] == apps[1]}", flush=True)
        folder = work / f"{label}-1" / "w"
        program = (folder / "web.kscript").read_text(encoding="utf-8")
        head = "fn handle(request: http.Request): bool {\n"
        assert head in program
        (folder / "web.kscript").write_text(program.replace(head, FAILING), encoding="utf-8")
        cli = work / f"kscript-{label}-1{EXE}"
        run(cli, "lock", "web.kscript", cwd=folder, env=catalogue)
        app = folder / f"failing{EXE}"
        run(cli, "build", "web.kscript", "--out", app, "--fast", "--locked", cwd=folder, env=catalogue)
        said = failures(app, folder)
        results[label] = (len(apps[0]), sizes, said)
        print(f"{label}: built program {len(apps[0])} bytes; compiler build {sizes[0]:.0f} s and {sizes[1]:.0f} s")
        print(f"{label}: errors:\n{said}", flush=True)
    (old, was, before), (new, now, after) = results["before"], results["after"]
    text = (f"| {name} | {old:,} | {new:,} | {(new / old - 1) * 100:+.1f}% | {min(was):.0f} s | {min(now):.0f} s | "
            f"{'same' if before == after else 'DIFFERENT'} |")
    print("RESULT " + text)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
        summary.write(text + "\n")


if __name__ == "__main__":
    main()
