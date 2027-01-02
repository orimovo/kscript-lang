# A syntax error is on the line that stops short

A line that ends after an operator, a dot or an open bracket, or a file that ends
early, is reported at that line's last word, not at the next line's first. A
missing `}` at the end of a file stays where it was. Four sample differences are
closed (B-14); C# still points elsewhere for the others.

Checked: `tests/unfinished_lines.rs`, sample parity. Not checked: the full run.
