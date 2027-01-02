# `--service local` hashes passwords

A program with `kscript/crypto` stopped with "Expected one cryptographic result" under `run` and `serve` with `--service local`, while `kscript test` hashed. The settings that `--service local` writes never turned the service's `crypto` on; `kscript test` does. They now do for a project with `kscript/crypto` or `kscript/orm`, whose hidden columns are hashed the same way. Milestone: the C# sample conversion. Rule: [the local queue](../docs/queues.md#the-local-queue).

Regression: `local_service::a_project_that_hashes_gets_the_crypto_of_the_service`, which failed before.

Checked on Linux x64 with catalog/1408.1: `run` and `serve` hash and verify. `kscript/auth` register and login worked before and does not use this key. A built program takes no `--service local`, and with a configuration file it hashed before.

A hidden column of `kscript/orm` threw `Unavailable` before and is written and verified after.

Not checked: Windows and macOS.
