# Stylesheets

`kscript css` fills named slots in your CSS or Sass files and writes plain stylesheets. The separate `kscript/style` library builds a small piece of CSS from values while your program runs.

| You want to | Use |
| --- | --- |
| Set colours and sizes when you build a site | `kscript css` |
| Make a small stylesheet inside a script | `kscript/style` |

## Smallest example

Save this as `styles/theme.ks.css`.

```css
.button { color: {$brand}; padding: {$pad}; }
```

```sh
kscript css styles --out public --var brand=#3355ff --var pad=12px
```

This writes `public/theme.css`. A `.ks.scss` file becomes `.scss` and a `.ks.sass` file, in the indented syntax, `.sass`; KScript does not compile Sass, so run your Sass tool afterwards.

## Common tasks

### Define theme properties

A slot alone in a rule expands every `theme.` value into a custom property.

```css
:root { {$theme} }
a { color: var(--color-primary); }
```

```sh
kscript css styles --out public --var theme.color.primary=#3355ff
```

The value is written as `--color-primary: #3355ff;`.

### Use slots in names and breakpoints

```css
.p-{$size} { margin: calc({$pad} / 2); }
@media {$md} { .grid { display: grid; } }
```

```sh
kscript css styles --out public --var size=4 --var pad=12px --var 'md=(min-width: 768px)'
```

### Choose what to compile

Give files or folders. With none, the current folder is searched. The search skips `node_modules`, `.git`, linked folders and files starting with `_`. Without `--out`, output goes beside each source.

### Calculate and choose

A slot can hold a small expression. It starts with a value of `--var`, or with brackets around one.

```css
.card { margin: {$gap * 2}; color: {$dark ? white : #222}; }
.grid { gap: {$size == large ? 2rem : $gap}; }
```

| Written | Meaning |
| --- | --- |
| `+` `-` `*` `/` | On numbers with a unit. Put spaces around `+` and `-`. `+` and `-` take the same unit on both sides, `*` one unit, `/` a plain number or the same unit |
| `==` `!=` | The same text or not, as `true` or `false` |
| `a ? b : c` | `a` is `true` or `false` |
| `( )` | What comes first |
| A word, `#222`, `'Open Sans'` | As written |

The result is checked like any value. A value is never read as an expression.

## Slots and values

`{$name}` and `{$vars.name}` mean the same. Values come only from `--var`.

| Where the slot is | Accepted value |
| --- | --- |
| A property value | Colour, word, number with unit, list, quoted font name, or `var`, `calc`, `clamp`, `min`, `max`, `rgb`, `rgba`, `hsl`, `hsla` or a gradient |
| Alone in a rule, `{$theme}` | All `theme.a.b=value` entries |
| In a selector after `.`, `-` or `_`, or in an `@keyframes` name | A name |
| In a property name after `--` | A name |
| In `@media` or `@container` | `(min-width: Npx)` or `(max-width: Npx)`, joined with `and` |

A missing value, or a slot inside a string, comment or `url()`, is an error. Nothing is written when any file fails. See [what is checked](security.md#stylesheet-values).

There are no functions or loops in the stylesheet. Calculate anything else before you call the command, or use CSS `calc`.

## Serve the result

Put the CSS in a public folder and let `kscript/http` serve it. This program also sends a page that uses it.

```kscript
import "kscript/http" as http

let request = http.receive()
if not http.serveFile(request) {
    let headers = {"content-security-policy": "default-src 'none'; style-src 'self'"}
    let page = "<!doctype html><link rel=\"stylesheet\" href=\"/static/theme.css\"><p>Hello</p>"
    if not http.respond(request, 200, page, contentType: "text/html", headers: headers) {
        throw HttpWrite "Could not send response"
    }
}
```

HTML responses block stylesheets by default. With `kscript/routes`, [one line in kscript.json](http.md#the-same-headers-on-every-answer) allows your own on every page. In a script that calls `http.respond` itself, allow them in `kscript.json` with exactly the same text as the header. Also set `"listen": true` on the `kscript/http` dependency.

```json
{
  "http": {
    "contentSecurityPolicy": ["default-src 'none'; style-src 'self'"]
  }
}
```

```sh
kscript lib add kscript/http@rc
# Edit kscript.json as above, then:
kscript lib get
kscript lock main.kscript
kscript serve --public public
```

`public/theme.css` is served at `/static/theme.css`.

## Build CSS in a script

Run `kscript lib add kscript/style@rc`.

```kscript
import "kscript/style" as style

let theme = {ink: "#164054", gap: style.rem(24)}
let sheet = style.compile('.card { color: $ink; padding: $gap 8px; }', theme)
if sheet.error != null => throw Style "Could not compile the card styles"
echo sheet.css
```

Use single quotes, so that `$ink` and the braces reach the library. `rem(24)` gives `1.5rem`. On failure `css` is empty and `error` is `limit`, `rule`, `selector`, `property`, `variable` or `value`.

This library accepts a much smaller language than `kscript css`.

| Allowed | Not allowed |
| --- | --- |
| Element, class and ID selectors, groups and descendants | Other combinators |
| `:hover`, `:focus`, `:active`, `:disabled` | Other pseudo-classes |
| Up to four keywords, hex colours or sizes per declaration | Functions, URLs, comments, at-rules |

Limits are 8,192 source characters, 64 variables, 64 rules, 8 selectors in a group and 32 declarations in a rule.

## Permissions and safety

`kscript css` runs no code and reads only stylesheets. It is a developer tool and refuses `--env prod`. It is a separate program, `kscript-css`, installed beside `kscript`; if it is missing you get `KS_CSS_UNAVAILABLE`.

`kscript/style` needs no permissions. Valid CSS can still hide or cover controls, so decide which values a user may set.

## Reference

See [`kscript css`](language.md#stylesheets-kscript-css), [kscript/style](https://kscript.orimovo.co.uk/docs/lib/style/) and [kscript/http](https://kscript.orimovo.co.uk/docs/lib/http/).

## Styles beside a view, and while serving

A view or component may hold a ```` ```css ```` block beside its markup. The program ignores it. `kscript css --components public/components.css` writes the blocks of all `.kscript` files to one file, which the page links. It writes only a new file or one that starts with its own marker line, so a file of yours is never replaced or emptied: remove such a file to have it written. The rules are not scoped to the view.

`kscript serve --public public` compiles the stylesheets of that folder, and the blocks into `components.css`, again on each change. It does so only in development, without `--locked` and not for a public site. It writes only new files and files that it made, which start with a comment that says so. A file of your own, such as a hand-written `theme.css` beside `theme.ks.css`, is left alone: delete it to have it compiled.

