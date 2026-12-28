# Cost limits for keep-alive and the cookie name

`benchmarks/growth/baseline.json` is unchanged, so the old and new limits are the same. Both changes together fit them. No check was changed.

## What each costs

CI, fast backend, from the `package-growth` job of each branch with main merged in:

| Figure | Limit | Keep-alive | Cookie name |
| --- | ---: | ---: | ---: |
| Program size, bytes | 2,206,450 | 2,131,488 | 2,122,224 |
| `starter` health, instructions | 225,828 | 222,020 | 216,255 |
| `starter` page, instructions | 483,820 | 403,355 | 396,050 |
| `issues` html, instructions | 373,954 | 355,150 | 349,966 |

Measured locally against main, the cookie name adds nothing measurable to built programs. Keep-alive adds about 9,000 bytes and about 6,000 instructions to a `health` request (3%). With both merged the local figures match keep-alive alone.

## To trim later

- `starter` health has under 2% left. Look at the work keep-alive does between requests first.
- The nightly native comparison already fails on main (`starter native body order 1.46`), before either change.
