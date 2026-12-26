# The cookie attack case and encoded values

`request_text_cannot_add_a_header` was red against the libraries of `main`. Since libraries #240, `addCookie` sends other text percent-encoded instead of refusing it, and the case still expected a refusal.

| Text | Case now expects |
| --- | --- |
| Line break, other control character | Refused, as before |
| `;` `,` `"`, other characters | No cookie (older library), or one `theme=` value that decodes to the text, with the same flags |
| `/header` and `/go` | Refused, as before |

```sh
python3 -B tests/attacks/attacks.py target/debug/kscript --catalog CATALOGUE --targets vm,build
```

macOS arm64: 82 passed with a catalogue built from libraries `main`; the case also passed with one built from `catalog/755.1`.
