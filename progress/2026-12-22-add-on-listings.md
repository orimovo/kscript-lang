**22 December · plan step 18, slice 18e: add-ons are listed where they fit (unreleased, every profile; compiler and editor change, security-reviewed).** Completion after `->` in a function's header, `describe FILE` (`addOns`, and `fits` on each function), `describe kscript/NAME` and `kscript agents` now show add-ons ([rules](../docs/language.md#add-ons)). Completion and `fits` ask the checks of the `->` itself. This closes step 18; add-ons on methods and `->alias.name()` stay out of scope until decided.

| Also fixed | Detail |
| --- | --- |
| Editor | A project importing a file with a `modifier` got a false `KS_IMPORT` and lost completion and rename |
| ⚠️ Sealed results | An add-on that keeps results is refused (`KS_ADDON_SLOT`) when the result holds a `sealed` type at any depth. It was stored and never answered |
| ⚠️ Flags | `->tell(loud)` is refused beside `let loud = fn() => ..`, as beside any other `loud` |
| ⚠️ Doc comments | A `- name: text` line above a `modifier` must name an argument (`KS_DOC`), as for `fn` |

Gaps: an add-on that keeps results is still listed for a function whose body reads the request or runs a `->can` further in, and refused when used. No hover, definition or rename on an add-on's name. `@example` and other attributes are not accepted above a `modifier`. An error inside an add-on in a package's `parts` file is reported on the index file.

Check, on macOS arm64: `cargo test --locked --all-features --test add_ons --test add_on_slots --test lsp --test docs --test agents` with `KSCRIPT_CATALOG` set.
