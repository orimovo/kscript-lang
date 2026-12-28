# Windows host and package scheduling

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time). In
[52325851022](https://github.com/orimovo/kscript-lang/actions/runs/52325851022)
the Windows package HTTP job waited 295 seconds for binaries and spent
179 seconds on the suite. Run the build and VM targets concurrently on
separate Windows workers with the same two binaries. Each runs the compiler
and minimal checks. The baseline had 39 build cases and 38 VM cases plus
these two shared checks. Target failures still gate CI. The per-process
difference summary no longer spans both Windows workers.

Host shard 1 waited 257 seconds for its archive and spent 177 seconds on
the tests. One test took 102 seconds for 34 requests. The add-on and large
request clients now ask for closure because they read through EOF. The
keep-alive tests remain separate. For the Windows timing table, sum the
PASS milliseconds by name in the host section on each of the eight workers
and add previously missing cases taking at least two seconds. Leave out
the client changed here. Replaying the new partition covered all 3,010
binary and test pairs once.

Local checks passed on macOS. Hosted timings need a new run.

- `cargo test --locked --features host,fast-build,lsp --test it -- add_on_slots:: large_requests::` with the pinned catalogue, four tests in 8.42 seconds.
- `python3 -B -m unittest discover -s tools -p 'test_host_shards.py'` ran eight tests.
- `actionlint .github/workflows/ci-package-x64.yml`.
