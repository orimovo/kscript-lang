# A site without an address is refused before it runs

A new `--fullstack` app without `http.origin` built and deployed, and then every
page answered 500. The advice after adding it was a circle: `kscript lock` alone
stops with `KS_LOCK_DRIFT`.

- The messages that follow a change of kscript.json name `kscript lib get`, then
  `kscript lock`.
- `kscript build` for production and `kscript deploy` refuse a program that
  starts browser sessions and has no address (`KS_ORIGIN`). `deploy --plan`
  names it under `blockers`; `--exec` stops. `--lock` locks every environment at
  once, so it stops only when none that can be deployed has an address. The check is the one
  that already wrote the note at `serve` (`src/modules/site.rs`). An origin of
  the environment counts.
- `make app` locks the new project without this early word, because nobody has
  named the address yet (`deploy --lock --new-project`, which only it passes).

Only run environments are asked at `deploy`, as only they name a program. A
target of another provider is stopped when its program is built.

Regressions: `tests/make_auth.rs` follows the named commands;
`tools/fresh_install.py` refuses, then follows the refusal to a build.
