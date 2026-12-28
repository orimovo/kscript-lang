# Calls of function values while paused (14-047)

28 December, branch `feat/k2-debug-calls`. Decided by the user: allow it, only for what a person types.

The debug console (`repl`) calls function values of the program and functions written inside the paused one. A watch, a hover, a condition and a log line do not. A call still only reads: what a function value does is looked at instruction by instruction, under the same step, time and memory limits, so it reaches no host and no right.

Checks: `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- debug::`.

Follow-up: of two local functions with one name in one function, the first is taken.
