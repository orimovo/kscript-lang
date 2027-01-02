# A minus apart from its number, and `throw if name {`

2027-01-01. Rulings A-5 and A-66.

* `- 5->abs()` is `-(5->abs())`. `-5->abs()` is still 5. The formatter keeps the space.
  `check` warns (`KS_MINUS`) at `-5->abs()` and `-2 ** 2`.
* `throw if cond {…}` parses when the condition is a bare name or a call: its first `{` outside
  brackets opens the fields. Before, `name { type: …` was read as a call of `name`.

No library of kscript-libraries writes a minus with a space before a number that a method follows.
Tests: `tests/parser_rulings.rs`.
