# Test abilities: mocks, simulated time and servers

Milestone 0. Owning rules: [docs/testing.md](../docs/testing.md) and [programs that a test starts](../docs/security.md#programs-that-a-test-starts). Acceptance cases: [test_abilities.rs](../tests/test_abilities.rs).

- `test.replace` and `test.calls`: a function of the application is replaced for one case. A function of a package is refused.
- A clock held by a case is the time of the scripts, commands and sites that it starts. `clock.advance` and `clock.sleep` are in kscript-libraries.
- `test.listen`, `test.mailServer`, `test.heard` and `test.server`, each on the `--listen` address of the run.
- What `process.run` starts in a case ends with the run.

No run gets a right that its flags or tests.json do not give.

For a security review: replacing functions in the VM (test builds only), the listeners, `serve` started by a test, and the guard around `process.run`.

## Left

| Item | State |
| --- | --- |
| `process.start` with `stop`, `kill` and `terminal` | Not built. A new part of the pinned `kscript/process` adapter; a terminal needs pty calls, which are unsafe code |
| A provider's test clock | Not built. Needs a test build of `kscript-services` and a way to give it the time |
| Built programs with the held time | Not built |
| kscript-libraries | The functions wait for a compiler release with these host calls |
| `process.run` with `show` in a case | Is not under the guard |

## Checked

`--test it -- test_ process shell`, clippy with all features, `tools/check.py`. Linux only.
