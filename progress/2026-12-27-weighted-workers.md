# Linux host scheduling experiment

Trial branch only. Compare four count partitions with four weighted partitions
and four prewarmed weighted workers. Each uses the same nextest host archive.
The verify job compares the complete binary and test inventory with all three
JUnit sets. Do not promote this workflow until the measured time and idle cost
are known. Existing branch, merge queue and release gates remain unchanged.

Reproduce by pushing a change to the trial files on perf/weighted-workers-trial.
Run the entire workflow for each attempt. The artifact names isolate attempts.
