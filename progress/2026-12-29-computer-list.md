# The computer's list of repositories

Area: `kscript lib`. Rule: [a package from git](../docs/packages.md#a-package-from-git). Two follow-ups of the security review.

A `lib add` whose package is in the project succeeds also when the list cannot be written, and the reply has `notRemembered`. Changes of the list wait for one another.

Regressions, which failed before: `git_packages::a_list_that_cannot_be_written_leaves_the_add_done`, `a_change_of_the_computers_list_waits_for_another_one`.

```sh
cargo test --locked --features host,ide --test it -- git_packages::
```

Not run: Windows and macOS.
