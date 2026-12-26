# A next line with `+ ` or `- ` goes on, and a line that does nothing is refused

Unreleased. Parser changed, so it needs an independent reader of `src/syntax.rs`. Robin's decision, A14.

| ⚠️ Change | Before |
| --- | --- |
| A next line `+ 2` or `- 2`, with the space, continues the line before | It was a statement of its own that did nothing, and `check` said nothing |
| A statement that is only a value, and cannot stop the run, is `KS_NO_EFFECT` | It passed |
| `try { f() } catch => 6` is `KS_NO_EFFECT`, as are `c ? 1 : 2` and `a ?? ""` alone on a line. `catch => null` stays | The value was dropped |
| A match arm that starts `- 1 =>`, with the space, is `KS_SYNTAX` on its own line. Write `-1 =>` | It was an arm |

| Check | How |
| --- | --- |
| New tests | `tests/no_effect.rs`: lists, match arms, after a comment line, the last line of a function |
| Formatter | A continued script formats and prints the same |
| Existing scripts | A parse of every `.kscript` file and example of this repository and kscript-libraries found no line that is newly refused |
| Full suite and libraries | On the pull request |
