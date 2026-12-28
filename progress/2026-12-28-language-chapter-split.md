# The library blocks have a chapter of their own

**Change.** "Typed blocks from libraries" moved from `docs/language.md` to `docs/blocks.md`, with a pointer left behind and links updated. The text is otherwise unchanged. The docs library's limit of 262,144 characters is not raised.

**Sizes.** `language.md` 181,705 characters (was 260,804), `blocks.md` 79,350.

**Check.** `kscript docs --export` with every document in CRLF: 195 pages, and no link into either chapter points at a missing heading. `tests/language.rs` reads the new chapter too.

**Gap.** Published links to `/language/#...` of a moved heading now land at the top of that page.
