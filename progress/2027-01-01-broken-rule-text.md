# A broken `rule` line keeps its meaning when formatted

A `rule` of a struct keeps its source text, which `describe` shows. The text held the line breaks, so when `kscript fmt` indented a rule broken over lines, the program changed. The text now leaves out comments and the space around a line break (`written` in [rules.rs](../src/syntax/rules.rs)). A rule on one line is as before.

A converted sample showed it: `syntax::tests::formatting_never_changes_a_program` failed on `samples/scripts/tests/language/types/seat-allocation.kscript`.

## Checked

`cargo test --bin kscript -- rules::tests formatting_never_changes_a_program` on Linux, with the host features. The two new tests are `formatting_a_broken_rule_changes_neither_text_nor_meaning` and `a_rule_reads_the_same_on_one_line_and_on_several`.

Not checked: Windows and macOS. No security review yet.
