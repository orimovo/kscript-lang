## Removing keys in written order

Main job 161378536184 measured 1.94 for repeated removal of the first key.
Moving every later entry after each deletion made a full drain quadratic.
Large maps now leave gaps until at most half the entries remain. Compaction
keeps the order of survivors. A reinserted key goes to the end. Growth
checks count physical slots and compaction accounts for surviving key bytes.
Copies allocate for live entries. See the written order rule in docs/collections.md.

On macOS ARM with release LTO off and 16 codegen units, compare 2b32466c
and a6062e5a with host,fast-build. Run
`python3 -B tools/growth.py --kscript target/release/kscript --jobs 1 --only 'map.set replace|map.remove|map.equals'`.
The removal order changed from 1.87 to 1.00 on fast and 1.89 to 1.00 on
native. All three backends agreed. The first case (equals) exceeded 1.35
on both revisions. Measuring removal first also gave unstable growth on
macOS. The full Linux Cachegrind gate remains authoritative and unchanged.

Run `cargo test --locked --features ide --test it map_order::` and
`cargo test --locked --bin kscript maps::tests::`. The 8 integration and
12 unit tests passed locally. The tests cover compaction, key accounting,
deleting and reinserting keys, lookup, iteration and independent copies.

Linux job 161386303334 passed all 208 growth measurements on the unchanged gate.
The same run failed the environment reference check for the socket test clock.
The generated debug reference now describes the switch, and the exact drift
test passed locally. Linux job 161386304326 ran eight partial feature checks
sequentially. They now run in three groups. All 12 archive workflow tests and
actionlint passed, including an inventory check for all eight feature sets.
