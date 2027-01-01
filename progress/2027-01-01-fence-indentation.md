# A block is without the indentation of its closing fence

2027-01-01. As C# KScript (`KScript.Syntax/Text/StringBlocks.cs`, 0.72.0).

⚠️ Change of behaviour, for the release note:

* The value of a fenced block, and what a view writes, lose the indentation of the closing fence.
* A line indented less than that fence is refused (`KS_SYNTAX`).
* A block in a file with Windows line ends has LF line ends.
* Update the libraries: `kscript update`, then `kscript lib update` in a project. A library written
  before this rule can keep markup left of an indented closing fence and then does not compile.
  `kscript-component` 0.1.0-rc.20 and later are written for it.

Checkers and completion read the lines as the file has them, so positions are the file's. Only the
value is stripped: `syntax::block_text`, and the text pieces of a view.

Two `kscript make` templates wrote blocks that the rule refuses. Fixed in `src/make/kinds.rs`.

The catalogue pin is raised to `catalog/1408.1`, the first with those libraries: with the earlier
one, `kscript make app --fullstack` did not compile.

Also: a file with Windows line ends has LF in block values (one test in `tests/blocks.rs` expected
the `\r` and now does not), and tag completion in an `html` block works in such a file, which it
did not.
