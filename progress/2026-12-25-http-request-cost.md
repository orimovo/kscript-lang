# A request costs what it did before the HTTP work (25 December)

The third train's `kscript/http` made each request about 100,000 instructions more
than main's. `kscript/http` 0.3.0-rc.11 and one host change take most of that back.

| Cause | Change |
| --- | --- |
| Every answer chose its headers, also with nothing to choose from | The strict values are written first. The rest runs only for a header of the answer, or `headers` or `corsOrigins` in `kscript.json` |
| `merge` and `set` copied the request | `hostPeer(request)` adds `ip`, `scheme` and `visitor` to the request it is given |
| `body` was set to the empty text it already had | Set only for a body with text |
| `bodyLimit` was read before every request | Read for a request with a body |
| `text/plain`, `text/html` and `application/json` were parsed for each answer | Known as they are |
| The status words were a map that every program held | One text |

`hostPeer()` without a request still answers a map, for 0.3.0-rc.10.

## Figures

Instructions for each request, Linux aarch64 under valgrind, `tools/deployed.py`
applications with `--fast`:

| Figure | main | third train before | after |
| --- | ---: | ---: | ---: |
| starter health | 208,737 | 331,381 | 220,744 |
| starter page | 403,818 | 530,802 | 415,271 |
| issues html | 368,647 | 498,701 | 376,913 |
| issues template | 953,487 | 1,059,317 | 955,900 |
| issues json | 288,758 | 406,904 | 297,472 |

## Check

`python3 -B tools/deployed.py --kscript target/release/kscript --backends fast` with the
catalogue of kscript-libraries, or the job `cost` of `libraries.yml`.
