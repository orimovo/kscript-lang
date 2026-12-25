# {{Name}}

A window with a counter. Edit `main.kscript` and run it again.

```sh
kscript main.kscript
kscript build --app
```

The second command makes something to open with a double click, in `dist`. Its name, version and rights are under `app` in `kscript.json`.

| Under `app` | Example |
| --- | --- |
| An icon, a PNG of at least 256 x 256 | `"icon": "icon.png"` |
| Files the app starts with | `"files": ["templates"]` |
| May keep files in a folder of its own | `"rights": { "read": "data", "edit": "data" }` |

Check it with `kscript check --locked` and, once you have tests, `kscript test`.
