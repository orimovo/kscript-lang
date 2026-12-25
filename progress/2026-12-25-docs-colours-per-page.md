# `kscript docs` with a catalogue that grows

`kscript docs` gave its renderer the coloured examples of every page with every page, inside one value. A value holds 1 MiB. With `kscript/orm`, `kscript/database` and the five document packages in the catalogue, the command stopped with `KS_VALUE_LIMIT` and showed no page at all.

A page now gets the colours of its own examples only. The renderer reads them from `site.highlight` as before, so `kscript/docs` needs no change.

| Check | Result |
| --- | --- |
| All 86 packages of libraries `645dc34` in one catalogue, `kscript docs --export` | 168 pages. `KS_VALUE_LIMIT` before |
| The same catalogue without `orm`, without `document`, and without all seven | Every file the same, byte for byte |
| Descriptions of 86 libraries and the reference together | 675,953 of 1,048,576 bytes |
| `each_page_gets_the_colours_of_its_own_examples` in `tests/docs.rs` | Fails without the change, passes with it |

The descriptions of all libraries still go to every page. Together with the reference they take 64% of what one value can hold, without the list of chapters, so that is the next limit.
