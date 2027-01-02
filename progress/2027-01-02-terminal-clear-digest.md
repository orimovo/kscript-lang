# Review the terminal library that clears the screen

`kscript/terminal` 0.1.0-rc.8 adds `clear()` and gives a piped progress bar one line. It calls host functions, so the compiler accepts it by the digest of its entry file. The digest is added to `REVIEWED` in `src/modules.rs`; the earlier digests stay, because released libraries need them.

- `clear()` writes one fixed sequence and takes no text.
- Nothing else lets control characters through. A progress label is cleaned as before.
- Piped output gets no control characters.

Check: with a compiler built from this change, `python3 -B tests/terminal.py KSCRIPT` of kscript-libraries on the branch `fix/terminal-progress-clear` passes. Not checked: Windows and macOS.
