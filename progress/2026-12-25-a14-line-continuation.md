# A next line with `+ ` or `- ` goes on, and a line that does nothing is refused

Unreleased. Parser changed, so it needs an independent reader of `src/syntax.rs`. Robin's decision, A14.

| ⚠️ Change | Before |
| --- | --- |
| A next line `+ 2` or `- 2`, with the space, continues the line before | It was a statement of its own that did nothing, and `check` said nothing |
| A statement that is only a value is `KS_NO_EFFECT` | It passed |
| `try { f() } catch => 6` is `KS_NO_EFFECT`. Write `catch { }` to ignore a failure | The `6` was dropped |

| Check | How |
| --- | --- |
| New tests | `tests/no_effect.rs`: lists, match arms, after a comment line, the last line of a function |
| Formatter | A continued script formats and prints the same |
| Existing scripts | A parse of every `.kscript` file and example of this repository and kscript-libraries found no line that is newly refused |
| Full suite and libraries | On the pull request |
