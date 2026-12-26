# Size of programs built with `--native`

The nightly `growth` job went red on main `bd80185f` (run 51935173568): the starter was 13.5% larger than its baseline, the issues program 13.1%, and the starter took 10.6% more instructions to start. No baseline or limit is changed.

## Where the bytes came from

The compiler of `bd80185f` with the catalogue of the baseline (576.1) makes a smaller program than the baseline compiler did. The growth is `kscript/http`, which each catalogue brought in.

| Starter, Linux x64 musl, local builds | Bytes |
| --- | ---: |
| Baseline: compiler `133c597b`, catalogue 576.1 | 2,651,664 |
| Compiler `bd80185f`, catalogue 576.1 | 2,627,600 |
| Catalogue 606.1 to 622.1 (#361, #375), libraries up to `49967b55` | +26,272 |
| Catalogue 724.2 (#398), live components and sessions, libraries `d9f79df6` | +259,456 |
| Catalogue 750.1 (#404), starters and accounts, libraries `53c682ae` | +79,008 |
| Compiler and catalogue of `bd80185f` | 2,992,336 |

## Repair

| Change | Starter, x64 musl | Why |
| --- | ---: | --- |
| A test of `kscript/http` that is always false in the program is checked, and the code behind it dropped (`never` in [compiler.rs](../src/compiler.rs)) | −71,456 | A program built without an address carried the code for cookies on `http://localhost` |
| `State::push` has one copy in the program ([standalone.in](../src/standalone.in)) | the rest | A copy at each call took about a tenth of the file |
| Both | 2,693,360 (+1.6% on the baseline); issues +1.0% | |

⚠️ One copy of `push` costs instructions per request: about 2.5% on Linux arm64 (health 210,349 to 215,667, page 381,420 to 392,401).

## What stays

A program carries these although it does not use them, because only running the library tells the compiler so.

| Part of `kscript/http` | Bytes, x64 musl | Why it stays |
| --- | ---: | --- |
| Origins of other sites (`trusted`, `listed`) | about 54,000 | `listed` reads the settings while the program runs |
| `options`, header checks, the cross-site check | the rest of the growth | A program can reach them, and they protect it |

## Start and body order

Counts on Linux arm64 do not show the start that failed on x64 (arm64: baseline 502,274, `bd80185f` 410,067, repaired 409,919). The x64 start was already 9% over its baseline after the start repair of 25 December, and the larger program took it over 10%. Only the x64 job can tell.

The body order of one and the same binary read 1.10 and 1.24 on arm64 in two counts. The limit is 1.35 and the failed run read 1.39.

## Checks

`a_program_without_an_address_carries_no_code_for_localhost` in [native_unreachable.rs](../tests/native_unreachable.rs): the released `kscript/http`, built without and with an address. Figures are macOS builds for Linux x64 musl and Cachegrind on Linux arm64. The job itself measures x64 glibc.
