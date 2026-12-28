import datetime
from pathlib import Path
import shutil
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]

NOW = datetime.datetime(2026, 1, 10, tzinfo=datetime.timezone.utc)


def cache(number, key, day, ref="refs/heads/main", version="one"):
    stamp = f"2026-01-{day:02}T00:00:00.000Z"
    return {"id": number, "key": key, "ref": ref, "version": version, "created_at": stamp, "last_accessed_at": stamp}


def stale(caches, now):
    """What tools/cache_cleanup.kscript prints for these."""
    fields = ("id", "ref", "key", "version", "created_at", "last_accessed_at")
    words = [now.strftime("%Y-%m-%dT%H:%M:%SZ")]
    for one in caches:
        words += ["--caches", "\t".join(str(one[name]) for name in fields)]
    done = subprocess.run([shutil.which("bash"), "tools/kscript_tool.sh", "cache_cleanup", *words],
                          cwd=ROOT, check=True, capture_output=True, text=True)
    return [int(number) for number in done.stdout.split()]


class Stale(unittest.TestCase):
    def test_older_copies_and_old_keys_go(self):
        caches = [
            cache(1, "v0-rust-a-Linux-x64-aaaaaaaa-11111111", 9),
            cache(2, "v0-rust-a-Linux-x64-aaaaaaaa-11111111", 8),
            cache(3, "v0-rust-a-Linux-x64-aaaaaaaa-22222222", 7),
            cache(4, "v0-rust-a-Linux-x64-aaaaaaaa-33333333", 6),
            cache(5, "v0-rust-a-macOS-arm64-aaaaaaaa-33333333", 1),
        ]
        self.assertEqual(stale(caches, NOW), [2, 4])

    def test_each_version_of_a_key_is_kept(self):
        caches = [
            cache(1, "a-aaaaaaaa", 9),
            cache(2, "a-aaaaaaaa", 8, version="two"),
        ]
        self.assertEqual(stale(caches, NOW), [])

    def test_an_unused_version_goes_once_a_newer_entry_exists(self):
        caches = [
            cache(1, "a-aaaaaaaa", 9),
            cache(2, "a-aaaaaaaa", 2, version="two"),
            cache(3, "b-aaaaaaaa", 2),
        ]
        self.assertEqual(stale(caches, NOW), [2])

    def test_pull_request_caches_go_only_when_unused(self):
        caches = [
            cache(1, "x-1234567", 9, "refs/pull/1/merge"),
            cache(2, "x-1234567", 2, "refs/pull/2/merge"),
        ]
        self.assertEqual(stale(caches, NOW), [2])


if __name__ == "__main__":
    unittest.main()
