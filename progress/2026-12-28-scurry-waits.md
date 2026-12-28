# Scurry artifact waits

The grouped manual CI run 52284308063 spent 425 aggregate worker seconds in
56 wait-artifacts steps, including producer time. Use beta 8 for shorter
poll intervals during the first three minutes and overlapping merge lookups.
Keep immutable identities, receipt checks and local fallback. Recheck with
actionlint and python3 -B tools/check.py. Hosted timing and the first ARM
seed require separate verification.
