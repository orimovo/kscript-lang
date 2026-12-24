# The homepage shows the original examples again

- `site/examples` holds the examples of the C# site, written in native KScript. The page shows the text of these files, and `tools/test_site_samples.py` runs each one.
- The components section has one card with three looks and three callers. The typed calls, the popup and the typing error work as on the old site.
- The other languages also take the old site's words inside a link or a tab (`tools/site_locale_import.py`): 100 pieces for German instead of 65.
- ⚠️ The hero, scripts and components examples need a `kscript` newer than 0.16.0. Production changes only with a release tag, so they go live with that release.

| Wanted | Today |
| --- | --- |
| `name->title()` | `slice(0, 1)->upper()` and `slice(1)` |
| `owner` from `owner.login` in a `json` mapping | `stars.kscript` shows the name and the stars |
| `client.get` for GitHub | A `User-Agent` header of its own. kscript-libraries 161 adds one to every request, so the example loses its header line with the next catalogue |
| An uncaught `Validation` that prints its `errors` | It prints one general message, so the page says that the error lists them |
| A component that `kscript serve` runs by itself | `todos-page.kscript` keeps the list, and the page links to it |
| A download of the window program | The page says to build it from source |
| A printed document | No tab yet. It comes with `kscript/document` |

## The window needs a current `kscript-desktop`

The first tries used an older build of the program, which names only the place of a click. The library of `catalog/542.1` also wants the kind and the label, and drops the rest without a word: the number stays 0. With the program of kscript-libraries `ce6e4f2`, five presses through macOS accessibility counted 1 to 5, and Method hid the steps of the recipe.

## Checked

All examples with `catalog/542.1`, both windows with the real program, and the page beside the live one at 1440, 1024, 768 and 390 pixels.
