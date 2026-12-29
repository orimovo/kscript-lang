# One place that starts a compiler

29 December · Compiler · `refactor/design-round`. Behaviour is unchanged.

A function value and a block method are compiled by a child `Compiler`. Both
listed about 60 fields that `Compiler::blank` already sets, so each new field had
three places to agree. They now name only what they take from the parent
(`debug`, `expression_types`, `copied`, `lambda_work`, `lambda_depth`, `at`,
two scopes) and take the rest from `blank`.

A new field that a child must inherit has to be named in those two places. The
compiler no longer asks for it.

## Checks

`cargo clippy --locked --all-targets --all-features` and `python3 -B
tools/check.py` on Linux. The Rust tests run in the Branch tests of this branch.
