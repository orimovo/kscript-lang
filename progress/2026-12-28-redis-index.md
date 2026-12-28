# Refresh Redis indexes directly on Ubuntu Noble

The Linux deaths integration worker in [job 161692250910](https://github.com/orimovo/kscript-lang/actions/runs/52284308063/job/161692250910)
spent about 81 seconds preparing Redis despite a download cache hit. About
60 seconds passed before the download began. Two missing packages took
another 10 seconds through the runner mirror list.

Keep the runner's signed plan first. On stale or unavailable indexes, try
the signed Ubuntu Noble x64 main and universe indexes directly, including
updates and security, with the same sources for planning, verification,
download and installation. Retry the original mirrors on fetch failure.
Start a new Redis download cache so incomplete entries can be replaced.
Keep the Valgrind cache key and all Redis integration checks.

Run `python3 -B -m unittest tools.test_ci_apt` (8 passed). A disposable
Ubuntu 24.04 x64 container with Python, sudo and CA roots ran
`direct_redis(Path("/tmp/apt-redis-server"))` in 8 seconds and reported
Redis 7.0.15, Ubuntu revision .6. This measures a local installation.
Hosted mirror timings and stopping the systemd service remain CI checks.
