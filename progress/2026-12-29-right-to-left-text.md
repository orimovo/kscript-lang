# Right-to-left text in desktop windows

Parity 13-071. The window program of kscript-libraries (`kscript/desktop` 0.3.0-rc.4, not released) orders Arabic and Hebrew text. The `kscript` command is unchanged.

epaint 0.38.1, the newest release, shaped each run of one font as left to right: pure right-to-left words got extra glyphs of no width, a mixed line could read backwards and Arabic after Latin was not joined. `desktop/vendor/epaint` is a copy with a patch that follows UAX #9, and adds `unicode-bidi` (MIT or Apache-2.0). `desktop/vendor/epaint/KSCRIPT.md` lists the changes.

Chosen over reordering strings before the toolkit, which breaks joining, wrapping and editing, and over another layout engine, which needs our own text field, input methods and accessibility.

Checked on Linux x64: `cargo test` and `cargo clippy --all-targets -- -D warnings` in `desktop`, the 104 tests of epaint against the patched sources, and a rendered window with the fonts of the machine. The layout tests are in `desktop/tests/rtl/mod.rs`.

The branch tests of kscript-libraries ([run 52486553466](https://github.com/orimovo/kscript-libraries/actions/runs/52486553466)) passed the layout tests on macOS 15 arm64, Windows 2022 x64 and Ubuntu 24.04 x64.

Not checked: a window on a macOS or Windows screen by a person, a real input method, a screen reader. Not covered: a mirrored window, the highlight of a selection over both directions or several rows, one of two places where the direction changes for the arrows, kashida justification.
