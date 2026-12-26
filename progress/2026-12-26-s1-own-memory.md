# Own memory of the built web starter

The `cost` job of kscript-libraries allows 448 KiB + 10% and read 492 to 496 KiB for group S1. A program built without an address of its own carried the code of `kscript/http` for cookies on `http://localhost`, which it can never run. The compiler now checks that code and drops it (`never` in [compiler.rs](../src/compiler.rs)).

| `starter fast` own memory, Linux arm64 glibc, 41 starts each | median KiB | of which heap |
| --- | ---: | ---: |
| main `c37d409a` | 484 | 240 |
| S1 `8a6b28ea` | 496 | 252 |
| S1 with this change | 488 | 244 |

Reproduce: build each compiler with `fast-build`, make the web starter with each library branch and read it as [deployed.py](../tools/deployed.py) does. Linux x64 is measured by the `cost` job only.

Test: `a_program_without_an_address_carries_no_code_for_localhost`.
