# Views fill `style`, svg attributes and JSON scripts

Unreleased, every profile; compiler change, security-relevant (output escaping). A typed view takes slots in `style`, svg geometry and colours, `url(#id)` and `<script type="application/json">` ([rules](../docs/language.md#typed-views), [security](../docs/security.md#html-from-view-declarations)). Views kept as source are unchanged, and every other position is still refused.

| Slot | Accepts |
| --- | --- |
| svg numbers | `int` or `float` by static type |
| `style`, `fill`, `stroke`, `stop-color` | A number, or text that is one colour or word |
| `url(#a-{id})` | An id on the same page |
| JSON script | A typed value. Hidden and private fields and unexposed models stay out |

⚠️ Text in `style` and colours needs `escapeCss` from `kscript/view`, which the pinned catalogue does not have yet. Until then such a slot is `KS_SIGNATURE`. The other slots work with the current catalogue.

Checks: `cargo test --locked --all-features --test view_html --test model_exposure` (VM and standalone, hostile input included).
