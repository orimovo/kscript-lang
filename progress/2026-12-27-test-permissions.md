# Test abilities, step 2: tests.json

Milestone 0. Owning rules: [the file of rights](../docs/security.md#the-file-of-rights) and [keep the rights in a file](../docs/testing.md#keep-the-rights-in-a-file). Acceptance cases: [test_permit.rs](../tests/test_permit.rs).

`kscript test --permit` takes the rights of `tests.json`, when `kscript lock --tests` recorded the file. `kscript.dev.lock` may hold `permit`; an earlier release does not take such a lock for a review.

This lets a file of a project ask for rights, so it needs an independent security review before it merges.

```sh
cargo test --features host,mcp,lsp,debug,ide,fmt,fast-build --test it -- test_permit test_ docs help
```
