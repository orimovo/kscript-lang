# Binary budget and one memory test

28 December 2026. No language change.

`memory::service::calls_without_end_fail_only_their_request` failed on main: the
interpreter grew by 6,260 KiB over its limit of 6,144. A failing request now
holds more values than before, because calls may go deeper, and the allocator
kept them after the run ended. A run that answered requests now trims the
allocator when it ends, which is when a request failed and never after one that
succeeded. Growth in the same test: about 5,900 KiB before, 172 to 236 after.

Checked on Linux x64: the memory tests (26 passed) and clippy. Not checked:
CI, other systems (the trim does nothing there).

## Open

The production command is still over its 3,000,000 byte budget: 3,109,960 bytes
for glibc and 3,063,808 for static musl on main. This change does not reduce it.
