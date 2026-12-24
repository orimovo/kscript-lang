# A small request does less

"starter fast / request health" stood at 224,820 instructions with typed forms, 1,008 below its limit of 225,828. The regular expressions went over it.

## Where it came from

Figures of the CI runs on main, x86-64. [All of them](../evidence/2026-12-24/request-instructions.json).

| Commit | Health | Change |
| --- | ---: | ---: |
| `aa410fa9` #260 | 201,608 | |
| `7660d733` #263 | 197,357 | −4,251 |
| `85aa0316` #259 and #266, memory budget | 204,970 | +7,613 |
| `962f77f5` #281, just before #267 | 204,969 | −1 |
| `bbd2956b` #267, the host reads requests | 222,774 | +17,805 |
| `56678a44` #343, main | 224,103 | +1,329 over 24 December |

A profile of one request on x86-64 has 20,550 of its instructions in `memset`. The processor clears large buffers with one repeated instruction, and Valgrind counts each byte. On arm64 the same buffers cost about 1,700.

Of the 17,805, a second clear of 8,192 bytes for each request is certain: the read that learns that nothing is left. On arm64, where clearing is cheap, #267 added 6,707: its two new threads take 9,422 and the worker lost the rest.

## What changed

Health on arm64, in the order of the commits.

| Commit | Change | Health |
| --- | --- | ---: |
| `ce99e992` | Typed forms, before | 200,936 |
| `cb4b4063` | `containsOnly` has a place for every byte, so none needs a check | 195,139 |
| `2a9b2672` | Reads of requests share one buffer. Closing looks with 64 bytes first | 192,651 |
| `4ec769be` | The end of a head is searched by its first byte | 191,848 |
| `06271283` | Plain values are compared without a search for hidden ones | 187,838 |
| `81f6e60d` | A size check of text does not decode it | 185,031 |

| Request, arm64 | Before | After |
| --- | ---: | ---: |
| health | 200,936 | 185,031 |
| page | 373,609 | 355,279 |
| html | 347,368 | 328,378 |
| template | 880,733 | 855,997 |
| json | 273,755 | 255,824 |
| 64 KiB echo | 2,150,843 | 2,050,253 |

| Also | Before | After |
| --- | ---: | ---: |
| Built program, arm64, stripped | 1,643,672 | 1,643,672 |
| Start, three more counts | 721,523 to 723,312 | 723,291 to 736,987 |

A start is counted while threads wait for each other. The same program jumps by about 18,000.

## Measured on GitHub

The `package-growth` job on x86-64: typed forms in run 51670736006, this change in run 51678173691.

| Request | Before | After | Change | Baseline today |
| --- | ---: | ---: | ---: | ---: |
| health | 224,820 | 185,849 | −17.3% | 205,299 |
| page | 402,203 | 361,276 | −10.2% | 439,837 |
| html | 370,808 | 330,203 | −11.0% | 339,959 |
| template | 903,325 | 854,865 | −5.4% | 1,013,297 |
| json | 292,160 | 251,121 | −14.0% | 275,565 |

| Also | Before | After |
| --- | ---: | ---: |
| Start, starter and issues | 895,202 and 865,815 | 904,679 and 871,989 |
| Peak memory, starter and issues | 4,036 and 4,100 KiB | 4,024 and 4,064 KiB |
| Built program | 1,900,624 | 1,900,760 |
| Production command, glibc | 2,579,216 | 2,579,736 |
| Production command, musl | 2,623,408 | 2,623,888 |

`baseline.json` is unchanged. All five request figures are below it, so it can go down to the column "After".

## What stays the same

| Rule | Why |
| --- | --- |
| Limits of a request, its deadline and the order of answers | No line of them changed. One read still takes at most 8,192 bytes |
| Nothing of one request reaches the next | Only the bytes that a read returned are copied out. `heads::a_request_has_nothing_of_the_one_before_it` |
| Bytes that a client sends after its request are read away before the close | `system::tests::finishing_a_reply_does_not_wait_for_the_peer_to_close`, now with up to 20,000 bytes |
| Hidden values are refused in the same comparisons | A search of a plain value always answered no |
| Size of text | `values::tests::a_size_counts_the_bytes_that_text_renders_to` |

The shared buffer keeps the bytes of the last read until the next one. Before, the next read cleared them, often in the same request. No program can reach them: only the bytes that a read returned are copied out.

## Looked at and left

| Idea | Why not |
| --- | --- |
| Remember the alphabets of `containsOnly` between calls | State for each thread, to save a loop over a short text |
| Short text without a UTF-8 check at each read, about 5,600 | Needs `unsafe` or another way to store it |
| Fewer instructions for each step of the VM: 751 steps, about 28 before the work of a step starts | Other branches change the same loop |
| The memory budget, 7,613 | It counts every allocation. That is its job |

## Time

No gain in time is proven. The review measured the processor time of the server for one request three times, before and after in turns, arm64 in Docker on a busy computer.

| Health, median and lowest round | Before | After |
| --- | ---: | ---: |
| First, 14 rounds | 43.9 and 36.4 µs | 53.9 and 33.7 µs |
| Second, 30 rounds | 56.5 and 36.8 µs | 54.1 and 37.8 µs |
| Third, 30 rounds | 59.9 and 35.0 µs | 58.8 and 37.5 µs |

The other requests differ as little and in both directions. The latency of the two GitHub runs (health p50 111.9 and 127.1 µs) comes from two different machines.

## Checks

| Command | Result |
| --- | --- |
| `cargo test --locked --features host,lsp,mcp,fmt --bin kscript -- sockets:: system:: values:: connect::` | 154 passed on macOS |
| `cargo clippy --locked --all-features --bin kscript --tests -- -D warnings` | Passed |
| `python3 -B tools/check.py` | Passed |
| Linux, Windows, integration tests | CI only, all passed in run 51678173691 except `libraries / ecosystem` |

The figures of CI are in the `growth` artifact of each run. For arm64, `kscript build` made both applications in a Linux container with Valgrind, and `counted` of [the deployed check](../tools/deployed.py) counted 5 and 25 requests:

```sh
cargo build --release --locked --features host,mcp,fmt,fast-build --bin kscript
python3 -B tools/deployed.py --kscript target/release/kscript
```

### The red library job

`kscript-routes/tests/plans.py` of libraries main (`46fc0c2`) fails with typed forms, with and without this change. Typed forms names a missing list `list<string>` and no longer `string[]`. The same test passes with the libraries branch of typed forms (`d7991ac`). It ends when that branch merges.

## Security review

An independent review read every changed line and attacked programs built from `ce99e992` and from this change. It found no fault, so the code did not change.

| Attack | Result |
| --- | --- |
| 1,025 answers on Linux: broken heads, every split of a small request, 700 damaged requests, sizes around each 8,192 bytes, bytes after a request, uploads, parts of files, deadlines, a small memory budget, workers that fail, web sockets | The same answer from both |
| 2,400 requests from 40 clients at once, each with its own mark, some with 21,000 or more bytes after the request | Every client got its own answer |
| The same on macOS | The same answers. Both reset some large answers when the client had sent much more than its request: 72 of 24,000 before, 80 after. Older than this change, still open |
| 500 comparisons of hidden values and a table of plain ones | The same from both |
| `http_policy`, `router`, `web`, `socket_server`, `static_files`, `file_uploads`, `file_answers` and `plans` of the libraries | Passed |
