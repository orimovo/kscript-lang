"""Run the published quick start in an empty project without a Rust toolchain."""

import argparse
from pathlib import Path
import re
import subprocess
import tempfile
import os


def verify(cli):
    guide = Path(__file__).resolve().parents[2] / "docs" / "guide.md"
    pricing, main, test, price = re.findall(r"```kscript(?: fragment)?\n(.*?)\n```", guide.read_text(encoding="utf-8"), re.S)
    with tempfile.TemporaryDirectory() as temp:
        home = Path(temp).resolve()
        app = home / "invoice"
        env = dict(os.environ, PATH="", KSCRIPT_HOME=str(home / "state"))
        env.pop("KSCRIPT_ENV", None)

        def run(*args, cwd=app):
            command = subprocess.run(args, cwd=cwd, capture_output=True, env=env, timeout=40)
            if command.returncode != 0:
                raise AssertionError((command.args, command.stdout, command.stderr))
            return command.stdout.decode().strip()

        run(cli, "make", "app", "invoice", cwd=home)
        assert run(cli, "main.kscript") == "Hello joan"
        for name, source in (("pricing", pricing), ("main", main), ("pricing.test", test)):
            (app / (name + ".kscript")).write_text(source + "\n", encoding="utf-8")
        run(cli, "lock", "main.kscript")
        run(cli, "check", "main.kscript", "--locked")
        expected = "example.com owes GBP37.50"
        assert run(cli, "main.kscript") == expected
        run(cli, "test")
        binary = app / ("invoice.exe" if os.name == "nt" else "invoice")
        run(cli, "build", "main.kscript", "--out", binary, "--locked")
        assert run(binary) == expected
        (app / "price.kscript").write_text(price + "\n", encoding="utf-8")
        assert run(cli, "price.kscript", "3") == "GBP37.50"
        assert run(cli, "price.kscript", "3", "--yearly") == "GBP450.00"
        refused = subprocess.run((cli, "price.kscript", "0"), cwd=app, capture_output=True, env=env, timeout=40)
        assert refused.returncode == 2 and b"KS_USAGE" in refused.stdout + refused.stderr, refused
        print("Invoice guide passed on VM and standalone with empty PATH")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=Path)
    verify(parser.parse_args().cli.resolve(strict=True))
