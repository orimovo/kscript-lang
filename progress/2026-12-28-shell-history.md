# History and Tab in the shell (05-071)

- At a terminal on macOS and Linux `kscript shell` edits the line, recalls earlier lines, also of earlier shells, and completes with Tab: names and keywords, and members after `.`. Piped input is read as before.
- It writes `shell_history` (mode 600, at most 2000 lines before it is cut to 1000), nothing else. Lines that start with a space stay out.
- In the compiler because the shell is. It is part of developer builds only.
- Left: wide characters are counted as one column; macOS not run.

Checks: `cargo test --test it -- shell::`, clippy, `tools/check.py`.
