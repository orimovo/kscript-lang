"""The committed docs deploy examples: placeholders only, and they plan cleanly.

Needs a built CLI (KSCRIPT_CLI or target/debug/kscript) and KSCRIPT_CATALOG for
the planning tests. The static checks always run. Standard library only.
"""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "site/deploy/examples"
CLI = Path(os.environ.get("KSCRIPT_CLI", ROOT / "target/debug/kscript"))


def catalogue():
    path = os.environ.get("KSCRIPT_CATALOG")
    try:
        files = json.loads(Path(path).read_bytes())["files"] if path else {}
    except (OSError, ValueError, KeyError):
        files = {}
    return files if CLI.is_file() and "kscript-server/src/index.kscript" in files else None


class Static(unittest.TestCase):
    def test_both_environments_are_present_and_hold_only_placeholders(self):
        self.assertEqual(sorted(p.name for p in EXAMPLES.glob("*")), ["production.kscript", "staging.kscript"])
        for path in EXAMPLES.glob("*"):
            text = path.read_text(encoding="utf-8")
            for token in ("BEGIN OPENSSH", "BEGIN RSA", "ssh-ed25519 ", "ssh-rsa ", "password", "token"):
                self.assertNotIn(token, text, path)
            self.assertNotRegex(text, r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b", path)
            hosts = re.findall(r'(?:host|image):\s*"([^"/@]+)', text)
            self.assertTrue(hosts and all(h.endswith(".invalid") for h in hosts), path)

    def test_nothing_else_under_site_deploy_is_committed(self):
        done = subprocess.run(["git", "ls-files", "site/deploy"], cwd=ROOT, capture_output=True, text=True)
        if done.returncode:
            self.skipTest("not a git checkout")
        self.assertEqual({Path(p).parent.name for p in done.stdout.split()}, {"examples"})

    def test_the_workflow_has_no_secret_or_environment(self):
        text = (ROOT / ".github/workflows/docs.yml").read_text(encoding="utf-8")
        for token in ("secrets.", "environment:", "vars.", "docker login", "ssh-", "id-token"):
            self.assertNotIn(token, text)


@unittest.skipUnless(catalogue(), "needs a CLI and a catalogue that contains kscript/server")
class Plans(unittest.TestCase):
    def project(self, names=("staging", "production")):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name).resolve()
        (root / "environments").mkdir()
        for name in names:
            shutil.copyfile(EXAMPLES / f"{name}.kscript", root / "environments" / f"{name}.kscript")
        for name in ("kscript.json", "src/index.kscript"):
            path = root / "libraries/kscript-server" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(catalogue()[f"kscript-server/{name}"].encode("utf-8"))
        self.run_cli(root, "lib", "add", "kscript/server")
        return root

    def run_cli(self, root, *args):
        env = {**os.environ, "KSCRIPT_ENV": "ci", "KSCRIPT_HOME": str(root / ".home")}
        # A hostile ambient environment must not reach the plan.
        for name in list(env):
            if name.startswith(("KSCRIPT_DOCS", "DOCS_")):
                del env[name]
        return subprocess.run([CLI, *args], cwd=root, env=env, capture_output=True, text=True, timeout=300)

    def test_each_environment_plans_with_ssh_and_no_variables(self):
        root = self.project()
        listed = json.loads(self.run_cli(root, "deploy", "--list").stdout)["result"]["targets"]
        self.assertEqual(sorted(t["name"] for t in listed), ["production", "staging"])
        for name in ("staging", "production"):
            done = self.run_cli(root, "deploy", "--env", name, "--plan")
            self.assertEqual(done.returncode, 0, done.stderr)
            result = json.loads(done.stdout)["result"]
            self.assertEqual((result["program"], result["required"]), ("ssh", []))
            self.assertIn(f"/etc/kscript/ssh/{name}/identity", " ".join(result["args"]))

    def test_a_malformed_or_missing_destination_fails_before_any_connection(self):
        root = self.project(("staging",))
        path = root / "environments/staging.kscript"
        good = path.read_text(encoding="utf-8")
        for bad in (good.replace('"docs"', '"root"'), good.replace('"/srv/docs-staging"', '"relative"'),
                    good.replace("0\"->repeat(64)", "0\"->repeat(63)"), good.replace('registry.example.invalid', 'nodot'),
                    good.replace('    host: "docs-staging.example.invalid",\n', "")):
            path.write_text(bad, encoding="utf-8")
            done = self.run_cli(root, "deploy", "--env", "staging", "--plan")
            self.assertNotEqual(done.returncode, 0, bad)
            self.assertNotIn('"program"', done.stdout)
        path.unlink()
        done = self.run_cli(root, "deploy", "--env", "staging", "--plan")
        self.assertNotEqual(done.returncode, 0)

    def test_execution_without_a_lock_or_grant_is_refused(self):
        root = self.project(("staging",))
        ssh = shutil.which("ssh") or "/usr/bin/ssh"
        done = self.run_cli(root, "deploy", "--env", "staging", "--exec", ssh)
        self.assertNotEqual(done.returncode, 0)
        self.assertNotIn("result", json.loads(done.stdout or "{}"))


if __name__ == "__main__":
    unittest.main()
