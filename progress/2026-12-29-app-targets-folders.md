# Each system gets a folder of its own

`kscript build --app --target` with several names wrote every app into `dist`. Two systems give an app the same name, so a later one replaced an earlier one: six names left two apps, both of them for the systems built last. With several names each now goes to `dist/SYSTEM`, or `OUT/SYSTEM` with `--out`. One name still writes into `dist` itself.

Seen with the released 0.20.0, with `catalog/1253.1` and `catalog/1262.1`, on Linux, which did fetch the programs for all six systems from the releases. Checked with this change on Linux: the `app_build` unit tests, and a build for macos-arm64, windows-x64 and linux-x64 that left the three apps. The apps were not opened.
