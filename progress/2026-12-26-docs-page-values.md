# `kscript docs`: a page gets the library descriptions it shows

The docs command handed every page all library descriptions and the page's code colours in one value. With the current library catalogue `/language/` no longer fitted, and the export stopped with `KS_VALUE_LIMIT`.

| Page | `site.libraries` |
| --- | --- |
| Guide chapter | empty |
| `/lib/NAME/` | that library |
| `/lib/`, search index, quickstart, `/reference/` pages, the route list | all of them |

No limit changed.

## Still open

The route list, the search index and the library index still take all descriptions in one value. They grow with the catalogue.

## Checks

- Regression: `tests/docs.rs::each_page_gets_the_library_descriptions_it_shows`.
