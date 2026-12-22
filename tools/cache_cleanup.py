#!/usr/bin/env python3
"""Delete Actions caches that no later job will restore. Every cache can be rebuilt."""
import datetime
import json
import os
import re
import subprocess

KEEP = 2  # newest distinct keys kept per cache family on main
PULL_AGE = datetime.timedelta(days=2)
MAIN_AGE = datetime.timedelta(days=3)  # for a version that a newer one may have replaced
# Lockfile and environment hashes, commit ids and run numbers at the end of a key.
VARYING = re.compile(r"(?:-(?:[0-9a-f]{7,}|[0-9]+))+$")


def stale(caches, now):
    """Return the ids to delete from the objects the cache list API returns."""
    delete, kept, families = [], {}, set()
    for cache in sorted(caches, key=lambda c: c["created_at"], reverse=True):
        used = datetime.datetime.fromisoformat(cache["last_accessed_at"][:19] + "+00:00")
        if cache["ref"].startswith("refs/pull/"):
            if now - used > PULL_AGE:
                delete.append(cache["id"])
            continue
        family = (cache["ref"], VARYING.sub("", cache["key"]))
        newer, families = family in families, families | {family}
        # A restore matches the version (paths and compression) as well as the key,
        # so each version is retained on its own.
        keys = kept.setdefault((*family, cache["version"]), [])
        unused = newer and now - used > MAIN_AGE
        if cache["key"] in keys or len(keys) >= KEEP or unused:
            delete.append(cache["id"])
        else:
            keys.append(cache["key"])
    return delete


def gh(*args):
    return subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True).stdout


def main():
    repo = os.environ["REPO"]
    lines = gh("--paginate", f"repos/{repo}/actions/caches?per_page=100", "--jq", ".actions_caches[] | @json")
    caches = [json.loads(line) for line in lines.splitlines()]
    ids = stale(caches, datetime.datetime.now(datetime.timezone.utc))
    failed = 0
    for cache_id in ids:
        try:
            gh("-X", "DELETE", f"repos/{repo}/actions/caches/{cache_id}")
        except subprocess.CalledProcessError:
            failed += 1  # Already evicted, or removed by another run.
    print(f"listed={len(caches)} stale={len(ids)} failed={failed}")


if __name__ == "__main__":
    main()
