# LaTeX into a document (25 December)

Rows 04-040, 04-041, 04-042, 12-011, 12-046 and 02-008 of [plans/parity](../plans/parity/README.md). The code is in kscript-libraries (`kscript/document` 0.2.0, branch `feat/latex-documents`). No compiler change.

| Change | Where |
| --- | --- |
| `->latex(text, pictures:, down:)` reads LaTeX into parts | libraries/kscript-document |
| `->words()` | libraries/kscript-document |
| A numbered equation without a label keeps its number in every format | libraries/kscript-document |

## Row 02-008

The row asked for a value that opens Word, PDF and slide files. The old `document` value never did: it was made from parts, Markdown or LaTeX (`KScript.Document/DocumentValue.cs`). No reader was built. A docx or PDF reader is a possible later feature; it would parse untrusted files and needs inflate, which the host does not have.

## Differences from the old reader

| Old | Native |
| --- | --- |
| A label such as `eq:area` is an id | It becomes `eq-area` |
| Sections number by default | `numbered: true`, or `article` and `report` |
| A figure reads its file | The script passes the bytes in `pictures:` |
| `\cite` reads a source of the bibliography | A `DocumentError` |
| A `\label` in a paragraph can be referred to | It is passed over, so a `\ref` to it is a `DocumentError` |
| Other content of a figure, and a second image, are dropped | A `DocumentError` |

## Review

An independent review found that a few thousand letters of LaTeX could stop the program past any catch, in five ways: a long list, a `$` in a comment or address that hid formulas from the count, `\\[` in many groups, many openers that nothing closes, and a long link over many pieces. `->words()` stopped it too, on a long run of spaces. All are fixed in kscript-libraries#186, with tests/documents-latex-limits.test.kscript; link addresses now have a limit of 200,000 bytes. A writer can still meet the step limit on formulas close to 40,000 letters, as it can for `->formula` and `->markdown` (seen with `->toHtml`, not changed).

## Checks

| Command | Result |
| --- | --- |
| `tests/documents.py` (VM and standalone) | passed |
| `tests/office.py`, `tests/latex.py`, `tests/docs.py` | passed |
| `tests/library_examples.py` | 230 passed |
| 6,000 random hostile inputs | only `DocumentError` or `TooLarge` |

Run on macOS with the compiler of main at 1bd8994c. Not checked: Linux and Windows (CI), the PDF and Word files by eye.
