"""The site's deployment: staging it, and what its workflow job may reach. Nothing is deployed."""
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import unittest

import site_deploy
import site_versions
from test_site_versions import extension, sums

ROOT = site_deploy.ROOT


def catalogue(folder, version):
    path = folder / "catalogue.json"
    files = {f"kscript-server/{name}": json.dumps({"version": version}) for name in site_deploy.PACKAGE}
    path.write_text(json.dumps({"files": files}), encoding="utf-8")
    return path


class SiteDeploy(unittest.TestCase):
    def test_staging_needs_a_built_site_and_a_server_package_that_can_deploy_it(self):
        with TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            pages, output = root / "pages", root / "out"
            pages.mkdir()
            with self.assertRaises(ValueError):
                site_deploy.stage(ROOT, output, catalogue(root, "0.3.0"), pages)
            (pages / "index.html").write_text("home", encoding="utf-8")
            with self.assertRaises(ValueError):
                site_deploy.stage(ROOT, output, catalogue(root, "0.2.2"), pages)
            self.assertFalse(output.exists())
            site_deploy.stage(ROOT, output, catalogue(root, "0.3.0"), pages)
            self.assertEqual({path.name for path in output.iterdir()},
                             {*site_deploy.INPUTS, *site_deploy.PINNED, "nginx.conf", "libraries", "site"})
            # One configuration, the one that tools/test_site_nginx.py runs.
            self.assertEqual((output / "nginx.conf").read_bytes(), (ROOT / site_deploy.NGINX).read_bytes())

    def test_a_cut_stops_for_a_server_that_nobody_has_reviewed(self):
        with TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            (root / "site/deploy").mkdir(parents=True)
            (root / "catalogue.json").write_text('{"tag": "catalog/9.1"}', encoding="utf-8")
            (root / "fetched").mkdir()
            listed = catalogue(root / "fetched", "0.3.0")
            sums = [sha256(text.encode("utf-8")).hexdigest() for text in site_deploy.package(listed).values()]
            def locked(version, manifest, source):
                pin = {"version": version, "manifestSha256": manifest, "sourceSha256": source}
                (root / "site/deploy/kscript.json").write_text(
                    json.dumps({"dependencies": {"kscript/server": {"pin": pin}}}), encoding="utf-8")
            locked("0.3.0", *sums)
            site_deploy.check_server(root, listed)
            locked("0.2.9", "0" * 64, sums[1])
            with self.assertRaisesRegex(ValueError, "0[.]3[.]0.*locks 0[.]2[.]9.*--raise catalog/9[.]1.*pull request"):
                site_deploy.check_server(root, listed)
        cut = (ROOT / ".github/workflows/cut-release.yml").read_text(encoding="utf-8")
        first = cut.split("\n  catalogue:\n")[1].split("\n  plan:\n")[0]
        # In the first job, which a dry run has too, and before anything is built.
        self.assertLess(first.index("tools/catalogue.py release"), first.index("--check-server"))
        self.assertLess(first.index("--check-server"), first.index("cargo build"))
        self.assertNotIn("dry-run", first)

    def test_the_newest_version_has_its_files_and_latest_is_the_same_one(self):
        with TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            pages, source = root / "pages", root / "releases"
            pages.mkdir()
            (pages / "index.html").write_text("home", encoding="utf-8")
            count = iter(range(100))

            def stage(native=True):
                return site_deploy.stage(ROOT, root / f"out{next(count)}", catalogue(root, "0.3.0"), pages, native)

            stage(native=False)
            with self.assertRaises(ValueError):
                stage()
            vsix = extension()
            for name, data in ((site_versions.EXTENSION, vsix), (site_versions.SUMS, sums(vsix))):
                path = source / "0.14.0" / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            for url, data in site_versions.pages(source).items():
                path = pages / url[1:]
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            staged = stage()
            for name in ("v/index.json", "v/0.14.0/SHA256SUMS", "v/latest/kscript-ide.vsix"):
                self.assertEqual((staged / "site" / name).read_bytes(), (pages / name).read_bytes())
            for name in ("v/0.14.0/SHA256SUMS", "v/latest/SHA256SUMS", "v/latest/languages/package.json"):
                kept = (pages / name).read_bytes()
                (pages / name).write_bytes(b"other")
                with self.assertRaises(ValueError, msg=name):
                    stage(native=False)
                (pages / name).unlink()
                with self.assertRaises(OSError, msg=name):
                    stage(native=False)
                (pages / name).write_bytes(kept)
            stage()

    def test_the_image_and_mounts_are_where_nginx_looks(self):
        nginx = (ROOT / site_deploy.NGINX).read_text(encoding="utf-8")
        text = (ROOT / "site/deploy/environments.kscript").read_text(encoding="utf-8")
        roots = set(re.findall(r"^\s*root (/\S+);", nginx, re.M))
        self.assertEqual(len(roots), 2)
        pages = re.search(r'"([^"]+)": "site"', text)[1]
        self.assertIn(pages, roots)
        [served] = roots - {pages}
        mounts = re.findall(r"^    mounts: \{(.*)\}", text, re.M)
        self.assertEqual(len(mounts), 2)
        for line in mounts:
            self.assertEqual(dict(re.findall(r'"([^"]+)": "([^"]+)"', line)), {f"{served}/v": "v", f"{served}/docs": "docs"})
        self.assertIn('"/etc/nginx/conf.d/default.conf": "nginx.conf"', text)
        ports = set(re.findall(r"^    sitePort: (\d+)", text, re.M))
        self.assertEqual(ports, set(re.findall(r"^\s*listen (\d+);", nginx, re.M)))
        for path in re.findall(r'^    health: "([^"]+)"', text, re.M):
            self.assertIn(f"location = {path} ", nginx)

    def test_the_environments_share_no_folder_container_or_repository(self):
        text = (ROOT / "site/deploy/environments.kscript").read_text(encoding="utf-8")
        for setting in ("name", "folder", "container"):
            values = re.findall(rf'^    {setting}: "([^"]+)"', text, re.M)
            self.assertEqual(len(values), 2, setting)
            self.assertEqual(len(set(values)), 2, setting)
        self.assertEqual(len(set(re.findall(r'pages\("([^"]+)"\)', text))), 2)
        self.assertRegex(text, r'base: "[^"]+@sha256:[0-9a-f]{64}"')

    def test_the_job_is_off_by_default_and_holds_its_secrets_in_one_step(self):
        text = (ROOT / ".github/workflows/docs.yml").read_text(encoding="utf-8")
        job = text[text.index("\n  deploy:"):]
        condition = job[:job.index("runs-on:")]
        self.assertIn("github.event_name == 'push'", condition)
        self.assertEqual(condition.count("vars.DOCS_DEPLOY"), 3)
        # A release starts it by a dispatch, on a tag that passed the check. A branch cannot.
        branch, tag = condition.split("|| (needs.released")
        self.assertNotIn("workflow_dispatch", branch)
        for rule in ("outputs.ok == 'true'", "workflow_dispatch", "github.ref_type == 'tag'"):
            self.assertIn(rule, tag)
        self.assertNotIn("needs.released", branch)
        self.assertIn("needs: [site, released, translate]", condition)
        self.assertRegex(job, r"if: github\.ref_type != 'tag'\n        run: git merge-base --is-ancestor")
        [cancelled] = re.findall(r"^  cancel-in-progress: (.*)$", text, re.M)
        self.assertEqual(set(re.findall(r"github\.event_name == '(\w+)'", cancelled)), {"pull_request", "merge_group"})
        self.assertIn("environment:", job)
        self.assertIn('[ "${GITHUB_REF_TYPE}" = tag ] && args+=(--native)', job)
        before, last = job.split("- name: Deploy\n")
        self.assertNotIn("secrets.", before)
        self.assertEqual(set(re.findall(r"secrets\.(\w+)", last)), {"DEPLOY_HOST", "DEPLOY_SSH_KEY", "DEPLOY_KNOWN_HOSTS"})
        self.assertNotIn("secrets.DEPLOY", text[:text.index("\n  deploy:")])

    def test_the_locked_plan_needs_exactly_the_grants_that_the_job_gives(self):
        source, cli = os.environ.get("KSCRIPT_CATALOG"), os.environ.get("KSCRIPT_CLI")
        if not source or not cli:
            self.skipTest("Set KSCRIPT_CATALOG and KSCRIPT_CLI")
        try:
            site_deploy.package(source)
        except ValueError:
            self.skipTest("The pinned catalogue has no kscript/server that deploys the site yet")
        job = (ROOT / ".github/workflows/docs.yml").read_text(encoding="utf-8").split("- name: Deploy\n")[1]
        with TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            (root / "pages").mkdir()
            (root / "pages/index.html").write_text("home", encoding="utf-8")
            project = site_deploy.stage(ROOT, root / "out", source, root / "pages")
            env = dict(os.environ, KSCRIPT_ENV="ci", KSCRIPT_HOME=str(root / "home"))
            for name in ("kscript-lang-staging", "kscript-lang-site"):
                self.assertIn(name, job)
                done = subprocess.run([Path(cli).resolve(), "deploy", "--env", name, "--plan"], cwd=project, env=env,
                                      capture_output=True, timeout=60)
                self.assertEqual(done.returncode, 0, done.stdout)
                plan = json.loads(done.stdout)["result"]
                self.assertEqual(set(plan["passEnv"]), set(re.findall(r"--pass-env (\w+)", job)))
                self.assertEqual({f"/usr/bin/{program}" for program in plan["exec"]}, set(re.findall(r"--exec (\S+)", job)))
            # The lock is the review: another setting stops here.
            text = (project / "environments.kscript").read_text(encoding="utf-8")
            (project / "environments.kscript").write_text(text.replace("orimovo-edge", "another"), encoding="utf-8")
            done = subprocess.run([Path(cli).resolve(), "deploy", "--env", name, "--exec", "/usr/bin/true"], cwd=project,
                                  env=env, capture_output=True, timeout=60)
            self.assertEqual(json.loads(done.stdout)["diagnostics"][0]["code"], "KS_LOCK_DRIFT")


if __name__ == "__main__":
    unittest.main()
