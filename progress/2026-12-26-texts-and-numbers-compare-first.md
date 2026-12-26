# Texts and numbers compare first

#464 counts large values as steps. Its check ran before every `==`, method and ordering, and took the starter's health request from 218,782 to 224,603 instructions (+9.4% on the baseline, limit 10%).

## Change

- `==`, `!=`, `===` and `!==` on two texts or two integers answer before the general path: nothing to hide, nothing to read as another type.
- Two texts longer than 1 MiB still count as steps, as before. No limit or baseline changes.

## x64, one health request, libraries catalogue of run 51985808630

| Build | Instructions |
| --- | ---: |
| 1d85e9f5, before #464 | 218,243 |
| 16fc5a46 | 223,919 |
| 16fc5a46 with every new check removed | 219,587 |
| 16fc5a46 with this change | 218,114 |

## Checks

- `cargo test --features host,ide --bin kscript`, with a new test for the four operators on long texts.
