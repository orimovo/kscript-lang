# How much code does a migration take?

[Migration tests](status.md#reference-inventory-and-migration) · [All pairs and unmatched files](../examples/compatibility/COMPARISON.md) · [Audit tool](../tools/conciseness.py) · [Framework checks](../examples/compatibility/framework/check.py)

**21 of 21 application pairs fit the 110% limit** in the 16 December 2026 Linux run. The first version of `/ping` failed at 353 characters against 55. A typed route block brings the application down to 58. The largest remaining ratio is 108.9% for the two-line email example.

“C#” in this report means KScript written for the [original runtime at 6e7ff412](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38). The native column measures the migrated KScript source. The [16 language pairs](../examples/compatibility/cases.json) extract operations and inputs from tests, guides and the tour. Five more pairs cover email, an imported integer library, HTTP and Markdown.

## Reproduce the comparison

Run the offline check from the language checkout with Python 3.10 or newer. It reads source files without executing them. The Markdown report contains the measured source for every application, the budget and remedial suggestions for each failure, and the unmatched native files.

```sh
python3 -B tools/conciseness.py --check --report target/conciseness.md
python3 -B -m unittest discover -s tools -p test_conciseness.py
```

`--check` returns 1 when any application exceeds its allowance. Omit it for an informational report. Both modes return 2 for incomplete inputs. The strict run writes its report before returning a budget failure.

For the complete file inventory, supply a clean [pinned C# tree](status.md#reference-inventory-and-migration) and the matching [libraries checkout](https://github.com/orimovo/kscript-libraries). Compare behaviour separately with a built reference binary and the host-enabled CLI from this branch. The HTTP comparisons bind temporary loopback listeners. The framework check creates disposable projects with local package copies and generated locks.

```sh
python3 -B tools/conciseness.py --check --report target/conciseness.md \
  --reference-tree ../reference --libraries ../kscript-libraries
python3 -B tools/check.py --reference ../reference/KScriptApp/bin/Release/net11.0/KScript \
  --reference-tree ../reference --kscript target/release/kscript
python3 -B examples/compatibility/framework/check.py \
  --reference ../reference/KScriptApp/bin/Release/net11.0/KScript \
  --kscript target/release/kscript --libraries ../kscript-libraries
```

## How the limit works

Count Unicode characters in the application scripts after removing comments and whitespace outside literal data. Keep punctuation, type declarations, imports, string contents, escapes and raw fenced bodies. Ignore blank lines, a leading byte order mark and differences between CRLF and LF. A change to indentation cannot rescue a failing program. The report also shows source lines for context.

Each pair must satisfy `10 × native ≤ 11 × original`. Compare integers before rounding the displayed ratio. Count each local helper once, including controllers and middleware. A quoted import with no counted file or reviewed package fails the scan. Shared libraries, runtime services, manifests and generated locks sit outside the application budget. Review library costs separately.

| Example | C# characters | Native characters | Native / C# |
| --- | ---: | ---: | ---: |
| addresses | 171 | 165 | 96.5% |
| billing | 254 | 244 | 96.1% |
| hex | 96 | 95 | 99.0% |
| interpolation | 140 | 136 | 97.1% |
| lists | 174 | 174 | 100.0% |
| loops | 172 | 166 | 96.5% |
| native-values | 191 | 190 | 99.5% |
| networks | 166 | 162 | 97.6% |
| one-of | 577 | 561 | 97.2% |
| operators | 139 | 139 | 100.0% |
| recursion | 463 | 435 | 94.0% |
| settings | 357 | 349 | 97.8% |
| text | 300 | 299 | 99.7% |
| tour | 288 | 288 | 100.0% |
| versions | 306 | 302 | 98.7% |
| whole-sum | 52 | 51 | 98.1% |
| email | 56 | 61 | 108.9% |
| integer-math | 422 | 411 | 97.4% |
| ping | 55 | 58 | 105.5% |
| health | 347 | 339 | 97.7% |
| markdown | 161 | 159 | 98.8% |

The application source snapshot in the generated report has SHA-256 `1b0b8751e47315fdffd4d2a277edaa7eb763329989e57802093039ca00e4543f`.

## What changed in the code?

### A route that exceeded its budget

The [original route](../examples/compatibility/framework/ping/original/routes.kscript) comes from the [basic routing guide](https://github.com/orimovo/kscript/blob/6e7ff4127702ed66397373fea0394cd889768e38/docs/http.md#basic-routing).

```kscript fragment
import KScript.Http

Routes {
  Get(path: /ping) {
    return 'pong'
  }
}
```

The first native handler received each request, checked its status, path and method and sent one of four replies. Those branches pushed it 293 characters past its 60-character allowance. The [current application](../examples/compatibility/framework/ping/native/main.kscript) delegates those decisions to the routes package. The short import alias and positional path keep the handler within budget.

```kscript fragment
import "kscript/routes" as api

api {
    get("/ping") { return "pong" }
}
```

The three runtimes returned `pong` on GET and an empty body on HEAD. POST returned 405 and a missing route returned 404. Use a matching build of the [routes package](packages.md#text-routes) and CLI.

### Counting middleware and controller code

The [original API extract](../examples/compatibility/framework/health/original/api.kscript) imports both a [health controller](../examples/compatibility/framework/health/original/controllers/people.kscript) and [response middleware](../examples/compatibility/framework/health/original/middleware/security.kscript). Together they cost 347 characters. In the [native version](../examples/compatibility/framework/health/native/main.kscript), the HTTP adapter sets the two headers by default. The application still owns the route and JSON response.

```kscript fragment
let request = http.receive()
let context = web.dispatch(routes, request)
let reply = context->json('{"ok":true}')
if not http.respond(request, reply.status, reply.body, reply.contentType, reply.allow) => throw HttpWrite "Could not send response"
```

The comparison checks the status, GET body, empty HEAD body, JSON content type, `X-Frame-Options: DENY` and `X-Content-Type-Options: nosniff`. It also checks 404 and 405. The extract omits the original application's other endpoints and configured API group. Its results cover neither CORS nor throttling, identity or storage.

### Where a small caller hides extra work

The [integer-math caller](../examples/mathlib/main.kscript) preserves the original decimal output through 170!. Its [local package](../examples/mathlib/packages/integer-math/src/index.kscript) uses 1,006 characters over 58 lines versus 608 over 29 lines in the [original package](https://github.com/orimovo/kscript/blob/6e7ff4127702ed66397373fea0394cd889768e38/libraries/integer-math/index.kscript). That implementation is **165.5%** of the original. Counting caller and package together gives 1,417 versus 1,030 characters.

```kscript fragment
echo integers.factorial(20)
echo integers.factorialText(21)
echo integers.factorialText(170)
```

Above 20! the package multiplies decimal digits and returns text. The original returned an exact number. Applications doing further arithmetic need a tested large-integer implementation before migrating. Keep the decimal and range tests when evaluating one.

## Remaining migration work

The pinned inventory contains 579 sample scripts. Only 15 supplied extracts, leaving 564 without a comparison. The language checkout had 26 unpaired native script files including benchmarks and application helpers. The library checkout has a separate inventory in the full report. An unmatched file never counts as a pass.

- The [Markdown pair](../examples/compatibility/framework/markdown/native/main.kscript) matched escaped raw markup, bold text and an HTTPS link. Compare rejected links and unsupported constructs before moving a complete renderer.
- The [issue policy](../examples/issues/main.kscript) and [shop](../examples/shop/main.kscript) need equivalent application fixtures with the same inputs, permission denials and outputs. Pair their local helper files with the callers.
- Browser authentication, persistent notes and live components need complete comparisons including ownership, failed requests, session changes and rendered output. A health route exercises none of those flows.

The separate migration run matched 17 registered programs and seven mapped failures across C#, the VM and standalone builds. The 92 tests run only on the pinned C# implementation establish the original behaviour. They provide no additional native matches. The email example and three framework extracts were checked separately on Linux.
