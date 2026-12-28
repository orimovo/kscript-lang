# Two more files start the library service tests

A pull request that changes `src/system.rs` or `src/sockets.rs` now runs them
too: `tools/service_touched.py` lists both.

Checks: `python3 -B tools/check.py`.
