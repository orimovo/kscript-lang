# Linux test distribution experiment

Disposable branch only. Start from c5654aa6. Compare four nextest partitions
with four Maelstrom workers on GitHub-hosted Ubuntu for the Linux host suite.
Keep all normal branch checks and the existing merge workflows. Compare
per-test outcomes and elapsed time including setup and shutdown. The
sandbox needs explicit files, tools and loopback networking. Count missing
inputs as trial failures. Results pending the first push.

Run 52130777308 matched all 3,022 host names. Nextest passed all in
366 seconds end to end. Maelstrom failed 334 and ran another seven meter
cases. Its workers lacked rustc, Python, core utilities and local lookup.
The second trial supplies those tools, selects the host package and starts
the workers after the shared archive. Check worker disconnects against
administrative stop and compare every name and outcome again.

Run 52131893526 passed all 3,022 nextest cases in 366 seconds. Maelstrom
could not assemble the tar layer. Its database marked every case new.
Restoring the shared archive rebuilt the host CLI. Try a path manifest,
a separate native smoke test and eight workers, preserve source directory
timestamps and measure fetch and execution events. The compiler trial times
the host wrapper settings separately on three Ubuntu VMs with identical
checks. Neither experiment gates merges.

Run 52133413735 restored the compiled suite in one second. The native
probe ran in 1.896 seconds after nearly 79 seconds of staging. The linker
needed /lib/x86_64-linux-gnu/libmvec.so.1. Include both library paths,
check the linker scripts and required file before distributing, and run
the native test in its normal place in the complete suite. Compare by
name with the four nextest reports before interpreting the timing.
