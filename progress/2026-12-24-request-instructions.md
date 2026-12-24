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

## What stays the same

| Rule | Why |
| --- | --- |
| Limits of a request, its deadline and the order of answers | No line of them changed. One read still takes at most 8,192 bytes |
| Nothing of one request reaches the next | Only the bytes that a read returned are copied out. `heads::a_request_has_nothing_of_the_one_before_it` |
| Bytes that a client sends after its request are read away before the close | `system::tests::finishing_a_reply_does_not_wait_for_the_peer_to_close`, now with up to 20,000 bytes |
| Hidden values are refused in the same comparisons | A search of a plain value always answered no |
| Size of text | `values::tests::a_size_counts_the_bytes_that_text_renders_to` |

The shared buffer is not cleared after a request. The one on the stack was not either.

## Looked at and left

| Idea | Why not |
| --- | --- |
| Remember the alphabets of `containsOnly` between calls | State for each thread, to save a loop over a short text |
| Short text without a UTF-8 check at each read, about 5,600 | Needs `unsafe` or another way to store it |
| Fewer instructions for each step of the VM: 751 steps, about 28 before the work of a step starts | Other branches change the same loop |
| The memory budget, 7,613 | It counts every allocation. That is its job |

## Not measured

| What | Where it comes from |
| --- | --- |
| x86-64 after the change | The `package-growth` job of this branch. Less clearing alone should give about 203,700 |
| Peak memory | The same job. The buffer is 8 KiB, once |
| Production command | The `package` jobs |
| Time of a request | Nobody measured it. Clearing 20 KB takes far less than the rest |

`baseline.json` is unchanged. If CI confirms it, health can go down from 205,299 to the figure of that run, and the other requests likewise.

## Checks

| Command | Result |
| --- | --- |
| `cargo test --locked --features host,lsp,mcp,fmt --bin kscript -- sockets:: system:: values:: connect::` | 154 passed on macOS |
| `cargo clippy --locked --all-features --bin kscript --tests -- -D warnings` | Passed |
| `python3 -B tools/check.py` | Passed |
| Linux, Windows, integration tests | CI only |

The figures of CI are in the `growth` artifact of each run. For arm64, `kscript build` made both applications in a Linux container with Valgrind, and `counted` of [the deployed check](../tools/deployed.py) counted 5 and 25 requests:

```sh
cargo build --release --locked --features host,mcp,fmt,fast-build --bin kscript
python3 -B tools/deployed.py --kscript target/release/kscript
```

An independent security review of the host part, `src/sockets.rs` and `src/system.rs`, is owed.
