# The oldest release that a project may choose

Area: kept releases (`src/versions.rs`). The floor is now `0.22.1-rc.1`, and raising it is part of [cutting a release](../docs/ci-cd.md#cut-a-release). The installed release and a person's own choice are not held to it.

Regression: `versions::tests::a_project_chooses_from_the_floor_up`, which failed before.

```sh
cargo test --locked --features host,ide --bin kscript -- versions::
cargo test --locked --features host,ide --test it -- versions::
```

Not run: Windows and macOS.
