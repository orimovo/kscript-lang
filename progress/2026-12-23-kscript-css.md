# `kscript css` compiles `.ks.css` and `.ks.scss`

Unreleased, developer profile; security-relevant (input parsing and file writes). `{$name}` slots are filled from `--var`, each value checked for its place ([syntax](../docs/language.md#stylesheets-kscript-css), [checks](../docs/security.md#stylesheet-values)).

| Part | Owner |
| --- | --- |
| Dispatch | The CLI, `css` feature (part of `ide`). It starts only its sibling |
| Scanning, checking, writing | `kscript-css`, shipped, installed and uninstalled like `kscript-fmt` |

Size, x64 musl production CLI built on macOS: 2,981,528 on `6db49c78` to 2,982,712 bytes (+1,184). The cap stays 3,000,000.

Differences from C#: `--var` is the only source of values; no expressions, helpers or control tags; no `.ks.sass`, `make css`, `@stylesheet()` or compiling in `serve`; nothing is written if any stylesheet fails.

Checks: `cargo test --locked --all-features --test stylesheets` and `--test formatter`; `cargo test --locked --test stylesheets` without the feature.

Reviewed independently; four findings fixed (CSS-1 in the [scratch pad](../SCRATCHPAD.md)).
