# Documents and LaTeX

KScript can keep LaTeX fragments in your source and check their structure with `kscript/latex`. It can also render LaTeX itself, with no TeX tool, through `kscript/document`.

## PDF, Word, Markdown and HTML from LaTeX

From `kscript/document` 0.2.0, `->latex(text)` reads LaTeX into a document. A `.tex` file is its text from `io.readText`.

| To get | Call | Package |
| --- | --- | --- |
| HTML | `->toHtml()` | `kscript/document` |
| Markdown | `->toMarkdown()` | `kscript/document` |
| PDF, and its page count | `pdf.bytes(doc)`, `pdf.pages(doc)` | `kscript/pdf` |
| Word | `word.bytes(doc)` | `kscript/word` |
| Words without formulas and code | `->words()` | `kscript/document` |

It reads the common commands of a paper. Any other command is a `DocumentError` with its line, so nothing is dropped without a word. The [package guide](https://kscript.orimovo.co.uk/docs/lib/document/) lists them. Save the bytes with `io.writeBytes`.

## Smallest example

Add the package.

```sh
kscript lib add kscript/latex
```

Then save this as `main.kscript` and run `kscript main.kscript`.

````kscript
import "kscript/latex" as latex

let formula: string = ```latex
\[
  \frac{1}{2} + \frac{1}{3} = \frac{5}{6}
\]
```
echo formula
````

The block's label matches the import name, so KScript passes the text to `latex.docblock`. Backslashes, braces and quotes stay as written. The result is the same text, unchanged.

## Check text you already have

Call `latex.docblock` on any string. A problem throws `LatexError`, which you can catch. Single-quoted strings are useful here because braces in double quotes start a `{...}` slot.

```kscript
import "kscript/latex" as latex

try {
    echo latex.docblock('\\begin{itemize} \\item One')
} catch problem {
    echo problem.message
}
```

This prints `Unclosed delimiter or environment`.

## What is checked

| Checked | Not checked |
| --- | --- |
| Braces close in order | Whether a command exists |
| `\( \)` and `\[ \]` pair up | Command arguments |
| `\begin{name}` matches `\end{name}` | Dollar signs |
| No control characters except tab and line breaks | Macros or verbatim text |

An escaped brace such as `\{` is literal. An unescaped `%` starts a comment to the end of the line.

## Write a `.tex` file from data

Build the text in KScript, check it, then save it with `kscript/io`. Run `kscript lib add kscript/io` first.

```kscript
import "kscript/latex" as latex
import "kscript/io" as io

let items = [{name: "Design", hours: 6}, {name: "Testing", hours: 3}]

var lines = ['\\documentclass{article}', '\\begin{document}', '\\begin{tabular}{lr}']
for item in items {
    let row: string = item.name + " & {item.hours} " + '\\\\'
    lines = lines->push(row)
}
lines = lines->push('\\end{tabular}')->push('\\end{document}')->push("")

let document = latex.docblock(lines->join("\n"))

if not io.writeText("invoice.tex", document) => throw Invoice "Could not write invoice.tex"
echo "Wrote invoice.tex"
```

```sh
mkdir out
kscript run main.kscript --write out
```

`--write` names the folder the script may create files in. The file is written to `out/invoice.tex`. It only creates new files. To write the invoice again, call `io.replaceText` and run with `--edit out`. Turn it into a PDF with a tool you installed, such as `pdflatex`.

## Text from other people

⚠️ `kscript/latex` has no escaping function. Passing the check does not make text safe to compile. A name containing `&`, `%` or `\input` changes the document.

Put only values you have limited into LaTeX. For example, allow plain letters, digits and spaces.

```kscript
fn plain(value: string): string {
    let allowed = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 "
    if not value->containsOnly(allowed) => throw Invoice "Unsupported character in a name"
    return value
}

echo plain("Design work")
```

Compile documents built from outside input in an isolated place, with shell escape turned off in your TeX tool.

## Limits and permissions

| Item | Limit |
| --- | --- |
| Source length | 8,192 characters |
| Open groups | 64 |
| Environment names | ASCII letters, with an optional final `*` |
| Permissions | None for the check. It reads no files and never runs TeX |

For longer documents, check each section separately and join the results. The joined text is not checked again.

## Other formats

For web pages, [kscript/markdown](https://kscript.orimovo.co.uk/docs/lib/markdown/) turns a small Markdown subset into HTML. To style those pages, see [stylesheets](stylesheets.md).

## Reference

See [kscript/latex](https://kscript.orimovo.co.uk/docs/lib/latex/) and [reading text blocks](language.md#reading-text-blocks).
