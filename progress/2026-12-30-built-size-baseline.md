# The size baseline of a `--fast` program, and a warning before the limit

A `--fast` program was at +9.6% of its size baseline, of 10% allowed. Past 10% the deployed check fails, and with it every library release.

| `bytes`, Linux x64 | Old baseline | New baseline |
| --- | ---: | ---: |
| starter fast | 2,005,864 | 2,198,440 |
| issues fast | 2,005,864 | 2,198,440 |

No other figure changes. `tools/deployed.py` now prints a warning for a figure from 5% over its baseline, without failing. On main `abff004` that also names the `request html` (+5.9%) and `request json` (+6.2%) counts of issues fast.

The new figure is what the job printed for main `abff004` (run 52756358057), with this command and Rust 1.95.0:

```sh
python3 -B tools/deployed.py --kscript target/release/kscript --backends fast
```

## Where the size went

Rust 1.95.0 builds the compiler of the old baseline 68,512 bytes smaller than Rust 1.91.1 did (2,005,880 and 1,937,368). The source added about 261 KB, which the old baseline showed as 193 KB.

A `--fast` program is a ready-made runtime with room for the program in it, one for every program with host calls. So it carries each feature, whether the program uses it or not.

Symbol sizes of that runtime with names kept, compiler `133c597b` and main `abff004`, both built with Rust 1.95.0:

| Part | Before | Now | Added |
| --- | ---: | ---: | ---: |
| `system` | 91,025 | 170,632 | 79,607 |
| `vm` | 82,089 | 105,144 | 23,055 |
| `log` | 0 | 22,976 | 22,976 |
| Decoder of the program | 802 | 18,462 | 17,660 |
| `words` | 25,301 | 42,092 | 16,791 |
| `domain` | 18,393 | 33,260 | 14,867 |
| `disk` | 15,029 | 28,171 | 13,142 |
| `ahead` | 4,948 | 17,173 | 12,225 |

The largest function, `Program::execute_in`, did not add its 65 KB: it was `execute_with` with 47,747 bytes, so it added 17,505.

To measure, set `-Cstrip=none` for the templates in `build.rs` and `strip = "none"` for `profile.image`, then:

```sh
cargo build --locked --release --features host,fast-build --bin kscript
nm -C -S --defined-only target/release/build/kscript-*/out/host.exe
```

## Open

The search for code that a built program carries by accident is not finished (owner: Linnet, until 15 January 2027). Looked at so far: the largest new functions of the parts above. They belong to features added since the old baseline, and none was found that only development needs. No speed, feature or check is to be given up.

Not run: macOS, Windows and ARM64 sizes.
