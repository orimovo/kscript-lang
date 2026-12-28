# Line rules of a library's block (04-007)

A library returns the rules from a private `fn docblockLines(): string` as a fence, one rule a line, and `kscript check` reads them from the source (`src/lint/lookalike.rs`). No library code runs and the program is unchanged, so only `kscript check` and the editor see it (`KS_BAD_BLOCK`, a warning). kscript/graph 0.4.0 declares them.

The rules see one line at a time and whether a block mixes two kinds. They do not see the values after `:`, a name used twice on an edge or anything a number or name means. The rest of 01-116, rules that are code of one's own, stays as decided: `check` runs no package code.
