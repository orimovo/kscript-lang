# Linux ARM64 developer packaging

Milestone 6. In [job 161694801788](https://github.com/orimovo/kscript-lang/actions/runs/52285160966/job/161694801788), the production restoration succeeded but main deliberately rebuilt the developer CLI because its optimisation settings differed. Cargo took 256 seconds.

The PR now uses the same full release settings. Main can restore this exact build, still packages both profiles and runs both Debian 12 installer checks. A successful main CI run provides a two-day seed for identical inputs. A missing or rejected seed builds locally. Cold builds still pay the full compilation cost on the PR. Release candidates build separately.

The new recipe comparison failed before the change. All 13 tests passed with `python3 -B -m unittest tools.test_ci_profile`. `actionlint` and `git diff --check` passed. Hosted ARM64 timings, first seed and its subsequent restoration still require verification.
