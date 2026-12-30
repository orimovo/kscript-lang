# Ctrl+C stops `make app`, and its placing is all or nothing

- `make app --api` or `--fullstack` could not be stopped after its first file: it builds in a temporary copy with the function that writes the real project, which said "writing" there too. A plan for a copy now does not.
- A copy of a copy was not removed by Ctrl+C. The handler now removes every copy that is there, and a command whose step ended with the same Ctrl+C waits for the handler, so the status is 130.
- The final placing of `make app` now says "writing", also for `--template` and the kinds without a server, which had no handler. It is not taken back: a command that has written its files did not stop.

```sh
cargo test --locked --features host,debug,ide,mcp,fast-build --test it -- make
```

Run on Linux. The two new tests send Ctrl+C to the command and what it started once a chosen file is there. Both failed before the change and passed 15 times after, 8 more with the processors busy. The placing test uses a template of 1,900 files: the other ways to make an application share that placing but have no test of their own. Not run: macOS and Windows outside CI.
