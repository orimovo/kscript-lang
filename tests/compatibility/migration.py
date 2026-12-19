"""Exercise synthetic site contracts without opening or running either site."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve().parent
SCANNER = HERE.parents[1] / "tools" / "site_parity.py"


def check_scanner(cli, project):
    """Check blockers, incomplete scans and a clean scan with the real compiler."""
    script = project / "probe.test.kscript"
    page = project / "page.html"

    def scan(code):
        run = subprocess.run(
            [sys.executable, "-B", SCANNER, "--kscript", cli, project],
            capture_output=True, timeout=30,
        )
        if run.returncode != code or run.stderr or b"private_marker" in run.stdout:
            raise AssertionError("Unexpected scanner result or unredacted output")
        return json.loads(run.stdout)

    script.write_text('assert(false)\necho "private_marker"\n', encoding="utf-8")
    clean = scan(0)
    if clean["accepted"] != 1 or clean["behaviourParity"] != "unverified":
        raise AssertionError("A static check cannot establish runtime behaviour")
    page.write_text("<p>@display($private_marker)</p>", encoding="utf-8")
    script.write_text("$private_marker = @query()\n", encoding="utf-8")
    blocked = scan(1)
    if (blocked["rejected"], blocked["legacyViews"], blocked["serviceHints"]["database"]) != (1, 1, 1):
        raise AssertionError("Expected script, view and service blockers")
    script.write_bytes(b"\xff")
    if scan(2) != {"error": "incomplete site check"}:
        raise AssertionError("An incomplete scan must fail closed")


def fixture(cli, project, name, packages, expected):
    # No inherited provider configuration, application data or host grants.
    env = {key: os.environ[key] for key in ("SystemRoot", "WINDIR") if key in os.environ}
    env.update(PATH="", HOME=str(project), KSCRIPT_HOME=str(project / "state"),
               TMPDIR=str(project), TEMP=str(project), TMP=str(project))
    if "KSCRIPT_CATALOG" in os.environ:
        env["KSCRIPT_CATALOG"] = str(Path(os.environ["KSCRIPT_CATALOG"]).resolve(strict=True))

    def run(*args, code=0):
        result = subprocess.run(args, cwd=project, env=env, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=40)
        if result.returncode != code:
            raise AssertionError((name, args[1:], result.returncode, result.stdout, result.stderr))
        return result

    source = name + ".test.kscript"
    (project / source).write_bytes((HERE / source).read_bytes())
    for package in packages:
        run(cli, "lib", "add", "kscript/" + package)
    run(cli, "lock", source)
    run(cli, "check", source, "--locked")
    vm = run(cli, source, "--locked").stdout
    binary = project / ("app.exe" if os.name == "nt" else "app")
    run(cli, "build", source, "--out", binary, "--fast", "--locked")
    standalone = run(binary).stdout
    if vm != expected or standalone != expected:
        raise AssertionError((name, vm, standalone))
    print(f"{name} passed on the locked VM and standalone")

    if name == "outcoded":
        check_routes(cli, project, run)


# `:name*` takes the rest of a path, including none of it. A literal wins over a
# capture, a capture over the end of a path, and the end of a path over `:name*`.
ROUTES = """import "kscript/router" as router
let routes = router.table([
    router.get("/tasks/:id/:rest*", "tail"),
    router.get("/tasks/:id", "show"),
    router.get("/tasks/new", "form"),
    router.get("/tasks/:id/edit", "edit"),
    router.post("/files/:path*", "store"),
    router.get("/files/index", "index")
])
fn seen(routes: router.Router, method: string, path: string): string {
    let found = router.match(routes, method: method, path: path)
    return "{found.status} {found.name} {found.params->get('id', '-')} [{found.params->get('rest', '-')}] {found.allow}"
}
assert(seen(routes, 'GET', '/tasks/7') == '200 show 7 [-] ')
assert(seen(routes, 'GET', '/tasks/new') == '200 form - [-] ')
assert(seen(routes, 'GET', '/tasks/7/edit') == '200 edit 7 [-] ')
assert(seen(routes, 'GET', '/tasks/7/a') == '200 tail 7 [a] ')
assert(seen(routes, 'GET', '/tasks/7/edit/a') == '200 tail 7 [edit/a] ')
assert(seen(routes, 'GET', '/tasks/7/a/b') == '200 tail 7 [a/b] ')
assert(seen(routes, 'POST', '/tasks/7/a') == '405  - [-] GET')
assert(seen(routes, 'GET', '/tasks/7/') == '400  - [-] ')
assert(seen(routes, 'GET', '/tasks/7/../8') == '400  - [-] ')
assert(seen(routes, 'GET', '/tasks') == '404  - [-] ')
assert(router.match(routes, method: 'POST', path: '/files')->parameter('path') == '')
assert(seen(routes, 'GET', '/files/index') == '200 index - [-] ')
assert(seen(routes, 'POST', '/files/index') == '405  - [-] GET')
let tail = router.table([router.get("/tasks/:id/:rest*", "tail")])
let empty = router.match(tail, method: 'GET', path: '/tasks/7')
assert(empty.status == 200 and empty->parameter('rest') == '')
echo "routes matched"
"""


def check_routes(cli, project, run):
    """Check tail precedence and that wildcard methods stay rejected."""
    def compiled(label, source, code=0):
        probe = label + ".test.kscript"
        (project / probe).write_text(source, encoding="utf-8")
        binary = project / (label + ".exe" if os.name == "nt" else label)
        run(cli, "lock", probe)
        run(cli, "build", probe, "--out", binary, "--fast", "--locked")
        return run(cli, probe, "--locked", code=code), run(binary, code=code)

    for result in compiled("tail", ROUTES):
        if result.stdout != b"routes matched\n":
            raise AssertionError(("tail", result.stdout, result.stderr))
    # A package that starts accepting ANY needs its precedence reviewed first.
    for label, method, path in (("wildcard", "ANY", "/tasks/:id"),
                                ("inner_tail", "GET", "/tasks/:rest*/edit")):
        source = ('import "kscript/router" as router\n'
                  f'let routes = router.table([router.route("{method}", "{path}", "task")])\n')
        rejected, built = compiled(label, source, code=3)
        if (json.loads(rejected.stdout)["diagnostics"][0]["code"] != "KS_THROW"
                or not built.stderr.startswith(b"KS_THROW")):
            raise AssertionError(f"Review {label} route support")
    print("Router tail routes match; wildcard methods stay rejected")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", required=True, type=Path)
    cli = parser.parse_args().kscript.resolve(strict=True)
    with tempfile.TemporaryDirectory() as temp:
        check_scanner(cli, Path(temp).resolve())
    with tempfile.TemporaryDirectory() as temp:
        fixture(cli, Path(temp).resolve(), "outcoded",
                ("http@rc", "query@rc", "router@rc", "web@rc", "middleware@rc", "policy@rc"),
                b"answer accepted\n")
    with tempfile.TemporaryDirectory() as temp:
        fixture(cli, Path(temp).resolve(), "language_site", ("i18n", "html"),
                b'<a href="/fr/download#linux">Bonjour &lt;Ada&gt; &amp; Co</a>\n')
    print("Synthetic preflight passed. Site behaviour remains unverified.")


if __name__ == "__main__":
    main()
