# Four versus eight Linux host workers

Trial only, based on 07d7f944. Compare four weighted workers, eight weighted
workers, and eight prewarmed weighted workers on one shared archive. Test the
previously sampled local LTO change for the host test CLI across the whole
host suite. Debug assertions and overflow checks remain enabled. The compiler
wrapper and existing CI and release workflows are unchanged.

Compare JUnit identities against nextest discovery in the verify job. Keep
the results separate from the stock profile trial in run 52144837296.
Push trial files on perf/weighted-eight-trial and run the entire workflow.
