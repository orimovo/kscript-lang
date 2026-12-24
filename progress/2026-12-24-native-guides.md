# Task guides for native KScript

- The native docs sent most old guide addresses to short generated library pages.
- Added 27 guides under `docs/`, listed them in the sidebar and the README, and pointed the old addresses at them.
- Gaps: features the old guides describe that native KScript lacks have no section. Examples that need a service grant are not tagged `kscript`, so `tests/docs_drift.rs` does not check them.
- Seen while writing, not fixed: `view` declarations warn `KS_NAMING`; an uncaught `throw` does not print its message; `kscript fmt` removes blank lines.
- Checks: `cargo test --features ide --test it -- docs_drift`, `python3 -B tools/check.py`, `python3 -B tools/test_docs_site.py`.
