# Parity marks: live components

Live components landed on 25 December, and their rows were never marked. 37 rows of bunch A8 are now done, each with the test that shows it. No code changes. The totals in `plans/parity/README.md` are not changed here.

| Ran | Result |
| --- | --- |
| kscript-libraries `2b95bcc`, KScript 0.17.0 (release trial of `251cc215`), macOS arm64 | |
| `tests/live.py CLI --browser` (also runs `live_parts.py`, `live_browser.js`, `live_parts_browser.js`) | Passes, Chromium only |
| `tests/board.py CLI SERVICES --browser` | Passes |

| Still open | Why |
| --- | --- |
| 06-119, 07-061 | Needs an answer that stays open: a host change |
| 06-118, 07-042 | A press always draws the component again |
| 06-121 | `make component --model` writes no edit form |
| 07-013 | A component takes no `css` fence |

Phones do not drag: 06-111, 07-034 and 07-035 are done with a mouse or a keyboard.
