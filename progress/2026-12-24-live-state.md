# Components keep their own state

The first half of the live components: own state, calls with values, live inputs, every kind of field, and files. Branch `feat/live-state` in kscript-lang and kscript-libraries. It stands on `feat/typed-forms`.

| Before | Now |
| --- | --- |
| A counter needed a store, two routes, a token, a revision and a handler, about 50 lines | `{Counter()}` in a page |
| A form with a hidden input for each button of a row | `on:click={remove(item.id)}` |
| A script of your own to search while typing | `bind.live={query}` |
| `bind` refused tick boxes, radio buttons, files and `multiple`, and did not write the value | Every control, with its value, checked against its type |
| An action got no file | `type="file"` with progress and dropping |

## How it works

1. The changed fields are in the page as one signed text.
2. A press posts to the address of the page, with `?_live=ID`.
3. The page function runs, with its guards. The press counts only if this page offers it.
4. The page is drawn again with fresh data. The script takes the component from it. Without the script the browser shows the page.

The rules are in [components](../docs/components.md), [the language](../docs/language.md#component-actions) and [security](../docs/security.md#live-components).

## What the compiler and host got

| Change | Why a library cannot do it |
| --- | --- |
| `hostSeal`, `hostNote`, for the package `kscript/component` only | No library can hold a key that lasts longer than one request, or see the request from inside a view |
| A function for each component that reads a press, and starts the handler again | Only the compiler knows the fields, actions and types |
| Checks of calls, inputs and controls | The same |

The HTML, the client and the answers are in the libraries.

## Needs both repositories

| Order | What |
| --- | --- |
| 1 | `feat/typed-forms` in both |
| 2 | This branch |
| 3 | kscript-libraries `feat/live-state`, then the catalogue tag |

Until the tag is raised, the pinned `kscript/component` is the old one. `on:` and `bind` are then `KS_VIEW`. `docs_drift::` and `tools/test_site_samples.py` skip the component examples until the pinned package has them.

⚠️ The library tests of CI use kscript-libraries `main`, whose own component examples no longer build with this compiler. So `ci-ok` stays red here until the libraries land. Every other job of [run 51687750203](https://github.com/orimovo/kscript-lang/actions/runs/51687750203) passed, on Linux, Windows and macOS.

## Behaviour changes

| Change |
| --- |
| `view` and `dispatch` of a component take no key. `component.key`, `form`, `declared`, `enhanced`, `region`, `asked`, `partial` and `submission` are gone |
| `Counter(..)` draws. A state value is a literal: `let now: Counter = {count: 1}` |
| `bind` writes the value, so `value=` beside it is `KS_VIEW` |
| An app with `kscript/routes` also lists `kscript/component`, `kscript/view` and `kscript/html` |

## Found on the way

| Defect | Now |
| --- | --- |
| The runtime image did not build with the new file | `image_runtime.rs` names it. Found by clippy over the workspace |
| A component literal lost its defaults, as `Counter(..)` draws now | `live_components::a_literal_is_a_state_with_its_defaults` |
| A component without a field was refused as "Expected int, handle or string" | `live_components::a_component_needs_no_field`. Found by the task board |
| A form took no event besides its own saving, such as Escape | `events_and_drags_reach_the_library_with_what_they_fill`. Found by the task board |

## Checks

| Command | Result |
| --- | --- |
| `cargo test --locked --features host,ide --test it -- live_components:: component_ literal typed_forms::` | Passes on the VM and as built programs |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | Clean |
| `python3 -B tests/live.py CLI --browser` in kscript-libraries | Passes in Chromium on macOS |
| `python3 -B tools/test_site_samples.py` with the new and with the pinned libraries | Passes. The old ones skip one test |
| `docs_drift::` and `issues_starter::` with a catalogue of these libraries | Passes |
| Production command, macOS arm64, against `ce99e992` | 2,411,216 bytes both times. The code in it is 6,268 bytes smaller, as it no longer holds the markup of components |
| Broken on purpose: any press accepted, no signature check, any choice, posts from other sites, focus not restored | Each is caught by `tests/live.py` |

## Second half, 25 December

Components in components, one that hears another, events, dragging, files and links after an action, parts that load later, and the signs for them. The page policy is not in it.

| Change | Why a library cannot do it |
| --- | --- |
| `on:EVENT`, `drag`, `on:done`, `later:` in the markup | Only the compiler knows the actions, their inputs and the other component |
| The IDs of the records that a component got go to the library | It names the component by them, so a moved row stays the same one |
| `hostSeal(text, null, -1)`: a keyed name without a time | A page must not show the ID. A visitor cannot reach this form of the call |

| Command | Result |
| --- | --- |
| `cargo test --locked --features host,ide --test it -- live_components::` | 19 passed, on the VM and as built programs |
| `python3 -B tests/live.py CLI --browser` in kscript-libraries | Passes in Chromium on macOS, with the mouse, the keyboard and without scripts |
| `python3 -B tests/board.py CLI SERVICES --browser`, the task board in `examples/board` | The same |

Production command, Linux x86-64: 2,861,952 bytes at `77196a9a`, 5,984 less than main. The whole library side is in kscript-libraries `847ed71`.

Browser client: 23,995 bytes, 7.6 kB compressed. The part for dragging and links is 7,069 more, and only where a page has them.

## Open

| What | Who |
| --- | --- |
| Independent security review of the seal, the notes and the exported hooks | A reviewer |
| Text that arrives bit by bit in one action (07-061, 06-119) | Needs a step in the host: an answer that stays open. Not started |
| Dragging by touch | Phones start no drag. Items need buttons there |
| `component.policy` has to be copied into `kscript.json` | A decision |
| Firefox and WebKit | Run only in the CI of kscript-libraries. [Run 51689502763](https://github.com/orimovo/kscript-libraries/actions/runs/51689502763) passed in Firefox. In WebKit one case failed, as the text page in the test has a style sheet that the browser adds. The test no longer opens that page, and the next run has to confirm it |
