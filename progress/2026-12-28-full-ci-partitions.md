# Full-suite scheduling trial

On run 52329752742 all 22 sampled Preflight restores succeeded. Windows
HTTP workers finished at 148 and 164 seconds. The combined Linux worker
finished at 256 seconds. Split its three ordinary targets while keeping the
two native entry points. Each invocation keeps its shared checks. As on
Windows, the informational summary now covers one target per worker.

The last default Linux and Windows workers finished at 216 and 220 seconds.
Test 11/13/16 default partitions on Linux/macOS/Windows and ten Scurry
workers for each of Linux and macOS. This adds 16 jobs in full CI.
Measure queue time and runner minutes alongside elapsed time. All the
original binaries, fallback partitions and inventory checks remain.

Local regression checks: run unittest discovery in tools for
test_host_shards.py and test_archives.py, and run actionlint on tests.yml
and ci-package-x64.yml. Hosted timing and total runner cost are pending.
