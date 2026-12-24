# The homepage shows the original examples again

- `site/examples` holds the examples of the C# site, written in native KScript. The page shows the text of these files, and `tools/test_site_samples.py` runs each one.
- The components section has one card with three looks and three callers. The typed calls, the popup and the typing error work as on the old site.
- A printed document has no tab yet. It comes with `kscript/document`.
- Not possible yet, so written another way:

| Wanted | Today |
| --- | --- |
| `name->title()` | `first()->upper()` and `slice(1)` |
| `owner` from `owner.login` in a `json` mapping | `stars.kscript` shows the name and the stars |
| `client.get` for GitHub | A `User-Agent` header of its own. Library branch `feat/homepage-needs` adds one to every request |
| Windows on Windows and Linux | The page says that they work on macOS |

- The examples need a catalogue with `kscript/terminal` and `kscript/math`. `catalog/476.1` has neither, so `test_site_samples.py` fails until `catalogue.json` is raised. It passes with `catalog/542.1`.
- Checked: all examples with `catalog/542.1`, `stars.kscript` once against GitHub, and the page beside the live one at 1440 and 390 pixels.
