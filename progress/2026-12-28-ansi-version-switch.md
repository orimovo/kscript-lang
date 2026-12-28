# --ansi does not hide a command from the version switch

`kscript --ansi version`, `update` and `lib update --global` run in the installed release even where a project pins another. A kept release gets the command without the switch, and `NO_COLOR` or `FORCE_COLOR` carries the choice.

Checks: `cargo test --test it -- versions::`, clippy, `tools/check.py`. Not run: Windows.
