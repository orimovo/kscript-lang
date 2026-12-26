# Built programs load the maths library only for `**`

Every `--native` program loaded `libm.so.6` for one function, `pow`, behind `**` on fractions.
`**` is now a part of its own (`Part::Power`, `Val::power`), so generated Rust names it only when
the program uses it, and the linker leaves `pow` and the library out otherwise. What `**` gives
does not change.

Startup instructions of built programs on x86-64, `ubuntu-24.04`, against the commit that recorded
the startup baseline (aa410fa9, catalogue 438.1), three runs on each of three runners
(run 51955129434). "Without libm" was a text change in the generated source, to size the saving.

| Build | starter | issues |
| --- | --- | --- |
| aa410fa9 | 516,090 | 521,937 |
| 9a1de9cf | 583,521 to 585,967 | 563,564 to 572,922 |
| 9a1de9cf without libm | 538,159 to 541,439 | 514,837 to 525,698 |

The baseline reproduces, so the rise was in the programs, not the runner. No baseline or limit changed.

Checks: `tests/native_unreachable.rs` (`only_a_program_with_a_power_carries_it`; the check of the
linked library runs on Linux). On Linux ARM64 the starter no longer needs `libm.so.6`, and a
program with `**` still does and prints the same powers.

Left open: the rest of the growth since aa410fa9 (more imported functions, the memory budget) is
not attributed commit by commit.
