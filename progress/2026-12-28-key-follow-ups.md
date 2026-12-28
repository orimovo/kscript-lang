# Follow-ups to the key press and creation time (#675)

- A key that sends an escape sequence with no name, such as F5, gives "" as documented, not "[".
- Regressions for `hostCreated` and `hostAskKey`: without the grant, on a link, under `--listen`, from a pipe, and the terminal restored (Linux, through `script`).
