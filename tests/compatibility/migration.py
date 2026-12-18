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
        # If a package starts accepting either spelling, review dispatch
        # precedence and empty-tail behaviour before removing the blocker.
        for label, method, path in (("tail", "GET", "/tasks/:id/:rest*"),
                                    ("wildcard", "ANY", "/tasks/:id")):
            probe = label + ".kscript"
            (project / probe).write_text(
                'import "kscript/router" as router\n'
                f'let routes = router.table([router.route("{method}", "{path}", "task")])\n',
                encoding="utf-8",
            )
            binary = project / (label + ".exe" if os.name == "nt" else label)
            run(cli, "lock", probe)
            run(cli, "build", probe, "--out", binary, "--fast", "--locked")
            rejected = run(cli, probe, "--locked", code=3)
            if (json.loads(rejected.stdout)["diagnostics"][0]["code"] != "KS_THROW"
                    or not run(binary, code=3).stderr.startswith(b"KS_THROW")):
                raise AssertionError(f"Review {label} route support")
        print("Router still rejects multi-segment captures and wildcard methods")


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
