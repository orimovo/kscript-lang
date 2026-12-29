# The production CLI ceiling has headroom again

**Change.** `cli_bytes` goes from 2,971,888 to 2,976,000, by decision of the user. Main went 608 bytes over the ceiling that was set to the measured size: [CI measured](https://github.com/orimovo/kscript-lang/actions/runs/52461371867) 2,972,496 bytes for glibc on `e57d5877`. The figure also covers [the Windows forced stop](https://github.com/orimovo/kscript-lang/pull/738).

**Trim later.** The 3,504 bytes to spare are not a new size to fill. [The trim of 29 December](2026-12-29-cli-sorts-trim.md) set the ceiling to the measured size; bring it back to that after the next trim.
