"""Whether a change touches what runs the services of the libraries.

    git diff --name-only --no-renames BASE HEAD | python3 -B tools/service_touched.py

Prints `true` or `false`. quick.yml runs the library tests with their service
on a pull request only for `true`. The merge queue runs them for more changes.
"""
import sys

# The host's side of a service, a worker and a job, and what runs these tests.
FILES = {
    "src/host.rs", "src/local_service.rs", "src/service.rs", "src/worker.rs",
    "src/modules/grants.rs", "src/modules/jobs.rs", "src/test_runner/servers.rs",
    "src/sockets.rs", "src/system.rs",
    ".github/workflows/quick.yml", ".github/workflows/compatibility.yml",
    ".github/workflows/library-service.yml",
    "tools/ecosystem.py", "tools/service_inputs.py", "tools/service_touched.py",
}


def touched(changed):
    return any(path in FILES for path in changed)


if __name__ == "__main__":
    print("true" if touched(sys.stdin.read().splitlines()) else "false")
