# Views fill `meta`, `link`, `script src` and `hreflang`

Unreleased, every profile; compiler change, security-relevant (output escaping and URLs). A typed view takes slots in a page's head and gradients in `style` ([rules](../docs/language.md#typed-views), [security](../docs/security.md#html-from-view-declarations)). Views kept as source are unchanged.

| Slot | Accepts |
| --- | --- |
| `meta content` | Escaped text, or a checked URL for `og:url`, `og:image` and the like. The literal `name` or `property` must be a listed one |
| `link href` | A checked URL for `canonical`, `alternate` and icons |
| `script src`, stylesheets | One file name after a literal `/` |
| `hreflang` | Escaped text |
| `style` | Gradient functions around slots, and a whole gradient as a value |

⚠️ `script src` and stylesheet slots need `escapeAsset` from `kscript/view`, which the pinned catalogue does not have yet: until then they are `KS_SIGNATURE`. Gradient values need the same release.

Checked: `cargo test --locked --all-features --test view_html` (VM and standalone, hostile input included). A copy of the Orimovo site port builds its 288 pages with no `unsafeRaw`.

Open: a list of structs that hold `view.Html` passes `check` and fails with `KS_REFINEMENT` when it runs, and `list<view.Html> = []` is `KS_SEALED`.
