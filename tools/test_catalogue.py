"""Tag-and-digest catalogue selection refuses every mismatch offline."""
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import catalogue as c  # noqa: E402

TAG = "catalog/45.1"


def release(tag=TAG, signed=False, index_tag=None, listed=()):
    editor = b"vsix"
    data = {"schemaVersion": 1, "ideSha256": sha256(editor).hexdigest(), "files": {"a": "b"},
            "artifacts": {"chrome": {"tag": tag}}}
    payload = json.dumps(data).encode()
    files = {c.CATALOG: payload, c.EDITOR: editor}
    if signed:
        index = {"schemaVersion": 1, "registry": c.REGISTRY, "channel": "stable", "tag": index_tag or tag,
                 "sha256": {c.CATALOG: sha256(payload).hexdigest(),
                            **{k: sha256(v).hexdigest() for k, v in listed}}}
        files[c.INDEX] = json.dumps(index).encode()
        files[c.SIGNATURE] = bytes(64)
    files["SHA256SUMS"] = "".join(
        f"{sha256(v).hexdigest()}  {k}\n" for k, v in files.items()).encode()
    return {"tag": tag, "sha256": sha256(payload).hexdigest()}, files


class Response:
    def __init__(self, data, url="https://github.com/x"):
        self.data, self.url = data, url

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False

    def read(self, limit):
        return self.data[:limit]

    def geturl(self):
        return self.url


class Publisher:
    """An Ed25519 key of its own, as OpenSSL makes one."""

    def __init__(self, folder):
        self.path = folder / "publisher.pem"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", self.path], check=True)
        der = subprocess.run(["openssl", "pkey", "-in", self.path, "-pubout", "-outform", "DER"],
                             check=True, capture_output=True).stdout
        self.key = der[-32:].hex()

    def sign(self, data):
        with tempfile.NamedTemporaryFile() as file:
            file.write(data)
            file.flush()
            return subprocess.run(["openssl", "pkeyutl", "-sign", "-inkey", self.path, "-rawin", "-in",
                                   file.name], check=True, capture_output=True).stdout

    def release(self, tag, signed=True):
        _, files = release(tag, signed=signed)
        if signed:
            files[c.SIGNATURE] = self.sign(files[c.INDEX])
            files["SHA256SUMS"] = "".join(f"{sha256(v).hexdigest()}  {k}\n" for k, v in files.items()
                                          if k != "SHA256SUMS").encode()
        return files


@unittest.skipUnless(sys.platform.startswith("linux"), "OpenSSL 3 of the release job")
class SelectTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.publisher = Publisher(Path(temp.name))
        self.releases = {tag: self.publisher.release(tag) for tag in ("catalog/45.1", "catalog/46.1")}
        current = self.releases["catalog/45.1"][c.CATALOG]
        self.current = {"tag": "catalog/45.1", "sha256": sha256(current).hexdigest()}

    def select(self, key=None):
        def opener(request, **_):
            tag, asset = request.full_url.rsplit("/download/", 1)[1].rsplit("/", 1)
            return Response(self.releases[tag][asset])
        with mock.patch.dict(os.environ, KSCRIPT_CATALOGUE_PUBLIC_KEY=key or self.publisher.key):
            return c.select(list(self.releases) + ["not-a-catalogue", "catalog/1.1"], self.current,
                            key or self.publisher.key, opener)["tag"]

    def test_takes_the_newest_signed_release(self):
        self.assertEqual(self.select(), "catalog/46.1")
        self.releases["catalog/47.1"] = self.publisher.release("catalog/47.1", signed=False)
        self.assertEqual(self.select(), "catalog/46.1")

    def test_a_signature_that_does_not_verify_stops_the_choice(self):
        forged = self.releases["catalog/46.1"]
        forged[c.SIGNATURE] = bytes(64)
        forged["SHA256SUMS"] = "".join(f"{sha256(v).hexdigest()}  {k}\n" for k, v in forged.items()
                                       if k != "SHA256SUMS").encode()
        with self.assertRaisesRegex(ValueError, "did not sign"):
            self.select()
        with self.assertRaisesRegex(ValueError, "PUBLIC_KEY"):
            self.select(key="not a key")

    def test_never_goes_back(self):
        del self.releases["catalog/46.1"]
        self.releases["catalog/44.1"] = self.publisher.release("catalog/44.1")
        self.assertEqual(self.select(), "catalog/45.1")
        self.releases["catalog/45.1"] = self.publisher.release("catalog/45.1", signed=False)
        with self.assertRaisesRegex(ValueError, "No signed catalogue"):
            self.select()


class CatalogueTest(unittest.TestCase):
    def test_accepts_the_pinned_release_signed_or_not(self):
        for signed in (False, True):
            pin, files = release(signed=signed)
            self.assertEqual(set(c.verify(pin, files)) >= {c.CATALOG, c.EDITOR}, True)

    def test_services_are_only_what_the_signed_index_names(self):
        name = c.services_asset()
        pin, files = release(signed=True, listed=((name, b"program"),))
        for data, wanted in ((b"program", True), (b"another", False)):
            def opener(request, **_):
                asset = request.full_url.rsplit("/", 1)[1]
                return Response({**files, name: data}[asset])
            with tempfile.TemporaryDirectory() as d:
                if wanted:
                    c.fetch(pin, Path(d), opener, with_services=True)
                    self.assertEqual((Path(d) / c.SERVICES).read_bytes(), b"program")
                    c.fetch(pin, Path(d), opener)
                    self.assertFalse((Path(d) / c.SERVICES).exists())
                else:
                    with self.assertRaises(ValueError):
                        c.fetch(pin, Path(d), opener, with_services=True)
                    self.assertEqual(list(Path(d).iterdir()), [])

    def test_fetch_takes_the_bundle_that_the_signed_index_names(self):
        pin, files = release(signed=True, listed=((c.BUNDLE, b"libraries"),))
        for data, wanted in ((b"libraries", True), (b"another", False)):
            def opener(request, **_):
                asset = request.full_url.rsplit("/", 1)[1]
                return Response({**files, c.BUNDLE: data}[asset])
            with tempfile.TemporaryDirectory() as d:
                if wanted:
                    c.fetch(pin, Path(d), opener)
                    self.assertEqual((Path(d) / c.BUNDLE).read_bytes(), b"libraries")
                else:
                    with self.assertRaisesRegex(ValueError, "does not match"):
                        c.fetch(pin, Path(d), opener)
                    self.assertEqual(list(Path(d).iterdir()), [])

    def test_pin_takes_a_release_that_names_a_list_of_rights(self):
        pin, files = release(signed=True, listed=((c.RIGHTS, b"rights"),))
        files[c.RIGHTS] = b"rights"
        older = {"tag": "catalog/44.1", "sha256": "0" * 64}
        with mock.patch.object(c, "download", side_effect=lambda tag, name, *_: files[name]), \
                mock.patch.object(c, "load_pin", return_value=older), \
                mock.patch.object(c, "write_pin") as written:
            c.main(["pin", pin["tag"]])
        written.assert_called_once_with(pin["tag"], pin["sha256"])

    def test_every_list_of_the_signed_index_is_fetched_and_checked(self):
        listed = tuple((name, name.encode()) for name in c.LISTS)
        pin, files = release(signed=True, listed=listed)
        files.update(listed)
        with tempfile.TemporaryDirectory() as d, \
                mock.patch.object(c, "download", side_effect=lambda tag, name, *_: files[name]):
            c.fetch(pin, Path(d))
            self.assertLessEqual(set(c.LISTS), {path.name for path in Path(d).iterdir()})
        for name in c.LISTS:
            with self.subTest(name), self.assertRaisesRegex(ValueError, "does not match"):
                c.verify(pin, files | {name: b"other"})

    def test_everything_that_installs_or_reads_a_list_knows_all_of_them(self):
        """A list that the index names and one of these passes over reads as damaged."""
        root = Path(__file__).resolve().parents[1]
        for path in ("src/newest.rs", "tools/setup.rs", "install.sh", "install.ps1"):
            text = (root / path).read_text(encoding="utf-8")
            for name in c.LISTS:
                short = name.removeprefix("kscript-").removesuffix(".json")
                with self.subTest(path=path, name=name):
                    self.assertTrue(name in text or f"{short}:{c.LIMITS[name]}" in text)

    def test_cached_catalogue_still_checks_the_publisher_and_pin(self):
        pin, files = release(signed=True)
        requests = []

        def opener(request, **_):
            asset = request.full_url.rsplit("/", 1)[1]
            requests.append(asset)
            return Response(files[asset])

        with tempfile.TemporaryDirectory() as tmp, mock.patch.dict(os.environ, RUNNER_TEMP=tmp):
            cache = Path(tmp) / "kscript-test-downloads"
            cold = c.fetch(pin, Path(tmp) / "cold", opener, cache="write")
            self.assertCountEqual(requests, files)
            self.assertEqual({p.name for p in cache.iterdir()}, set(cold))
            requests.clear()
            self.assertEqual(c.fetch(pin, Path(tmp) / "warm", opener, cache="read"), cold)
            self.assertEqual(requests, ["SHA256SUMS"])
            (cache / c.EDITOR).unlink()
            requests.clear()
            self.assertEqual(c.fetch(pin, Path(tmp) / "partial", opener, cache="read"), cold)
            self.assertEqual(requests, ["SHA256SUMS", c.EDITOR])
            for name, bad in [(c.CATALOG, b"changed"), (c.SIGNATURE, b"x" * 64),
                              (c.SIGNATURE, bytes(65)), (c.INDEX, b"changed")]:
                (cache / name).write_bytes(bad)
                with self.subTest(name), self.assertRaises(ValueError):
                    c.fetch(pin, Path(tmp) / "bad", opener, cache="read")
                self.assertFalse((Path(tmp) / "bad").exists())
                (cache / name).write_bytes(files[name])
            if os.name != "nt":
                (cache / c.INDEX).unlink()
                (cache / c.INDEX).symlink_to(Path(tmp) / "warm" / c.INDEX)
                with self.assertRaises(ValueError):
                    c.fetch(pin, Path(tmp) / "bad", opener, cache="read")

    def test_service_and_unpinned_downloads_never_use_the_test_cache(self):
        pin, files = release(signed=True)
        with mock.patch.dict(os.environ, KSCRIPT_TEST_DOWNLOADS="read"), \
                mock.patch.object(c, "load_pin", return_value=pin), \
                mock.patch.object(c, "download", return_value=files["SHA256SUMS"]), \
                mock.patch.object(c, "fetch") as fetch:
            for args in (["--services"], ["--tag", TAG]):
                c.main(["fetch", "--output", "target", *args])
                self.assertIsNone(fetch.call_args.kwargs["cache"])

    def test_refuses_mismatches(self):
        pin, files = release()
        cases = {
            "digest": ({**pin, "sha256": "0" * 64}, files),
            "editor": (pin, {**files, c.EDITOR: b"other"}),
            "sums": (pin, {**files, "SHA256SUMS": files["SHA256SUMS"].replace(b"  kscript-ide", b"  other")}),
        }
        moved, moved_files = release(tag="catalog/46.1")
        cases["artifact tag"] = ({**moved, "tag": TAG}, moved_files)
        spin, sfiles = release(signed=True, index_tag="catalog/46.1")
        cases["tampered signed tag"] = (spin, sfiles)
        spin, sfiles = release(signed=True)
        cases["missing signature"] = (spin, {k: v for k, v in sfiles.items() if k != c.SIGNATURE})
        cases["short signature"] = (spin, {**sfiles, c.SIGNATURE: bytes(63)})
        for name, (p, f) in cases.items():
            with self.subTest(name), self.assertRaises((ValueError, KeyError)):
                c.verify(p, f)

    def test_a_signing_build_refuses_an_unsigned_release(self):
        pin, files = release()
        with mock.patch.dict(os.environ, {"KSCRIPT_CATALOGUE_PUBLIC_KEY": "ab" * 32}):
            with self.assertRaises(ValueError):
                c.verify(pin, files)

    def test_pins_only_move_forward(self):
        old = {"tag": "catalog/45.1", "sha256": "a" * 64}
        c.check_not_older({"tag": "catalog/45.2", "sha256": "b" * 64}, old)
        c.check_not_older(old, old)
        for new in ({"tag": "catalog/44.9", "sha256": "b" * 64}, {"tag": "catalog/45.1", "sha256": "b" * 64}):
            with self.assertRaises(ValueError):
                c.check_not_older(new, old)

    def test_pin_file_schema(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "catalogue.json"
            for bad in ({"tag": "catalog/01.1", "sha256": "a" * 64}, {"tag": TAG, "sha256": "A" * 64},
                        {"tag": TAG, "sha256": "a" * 64, "ref": "main"}, {"tag": "main", "sha256": "a" * 64}):
                path.write_text(json.dumps(bad))
                with self.subTest(bad), self.assertRaises(ValueError):
                    c.load_pin(path)
            c.write_pin(TAG, "a" * 64, path)
            self.assertEqual(c.load_pin(path)["tag"], TAG)

    def test_only_a_lost_connection_a_server_fault_or_a_404_is_tried_again(self):
        waits = []

        def tries(*answers):
            waits.clear()
            left = list(answers)

            def opener(*_a, **_k):
                answer = left.pop(0)
                if isinstance(answer, Exception):
                    raise answer
                return answer
            with mock.patch.object(c.time, "sleep", waits.append):
                try:
                    got = c.download(TAG, c.CATALOG, opener)
                except (OSError, ValueError, c.http.client.HTTPException) as error:
                    got = type(error)
            return got, len(answers) - len(left)

        def status(code):
            return c.urllib.error.HTTPError("https://github.com/x", code, "", {}, None)
        lost, good = ConnectionResetError(), Response(b"x")
        self.assertEqual(tries(lost, status(502), good), (b"x", 3))
        self.assertEqual(tries(lost, c.http.client.IncompleteRead(b""), status(404), good), (b"x", 4))
        self.assertEqual(waits, [2, 5, 15])
        self.assertEqual(tries(lost, lost, lost, lost, good), (ConnectionResetError, 4))
        self.assertEqual(tries(*[status(404)] * 4, good), (c.urllib.error.HTTPError, 4))
        self.assertEqual(tries(status(403), good), (c.urllib.error.HTTPError, 1))
        self.assertEqual(tries(Response(b"x", "http://evil"), good), (ValueError, 1))

    def test_fetch_refuses_redirects_off_https_and_oversized_files(self):
        pin, files = release()
        with self.assertRaises(ValueError):
            c.download(TAG, c.CATALOG, lambda *_a, **_k: Response(b"x", "http://evil"))
        with self.assertRaises(ValueError):
            c.download(TAG, c.SIGNATURE, lambda *_a, **_k: Response(bytes(65)))

        def opener(request, timeout):
            return Response(files[request.full_url.rsplit("/", 1)[1]])
        with tempfile.TemporaryDirectory() as d:
            out = Path(d)
            (out / c.SIGNATURE).write_bytes(bytes(64))  # stale from an older signed pin
            c.fetch(pin, out, opener)
            self.assertFalse((out / c.SIGNATURE).exists())
            self.assertEqual((out / c.CATALOG).read_bytes(), files[c.CATALOG])

    def test_repository_pin_is_valid(self):
        c.load_pin()

    def test_no_job_fetches_the_catalogue_before_restoring_a_build_cache(self):
        # rust-cache empties target/ after a partial restore, catalogue included.
        root = Path(__file__).resolve().parents[1]
        for workflow in sorted((root / ".github/workflows").glob("*.yml")):
            for job in re.split(r"(?m)^(?=  [\w-]+:$)", workflow.read_text(encoding="utf-8")):
                fetch = job.find("catalogue.py fetch")
                if fetch >= 0:
                    with self.subTest(workflow=workflow.name, job=job.split(":", 1)[0].strip()):
                        self.assertNotIn("Swatinem/rust-cache@", job[fetch:])


if __name__ == "__main__":
    unittest.main()
