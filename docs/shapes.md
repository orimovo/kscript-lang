# Shapes and masks

`kscript/mask` finds patterns in text, rows of values and grids. You draw the pattern, then search for it. It is plain KScript with no permissions.

```sh
kscript lib add kscript/mask
```

## Draw and find

A `mask` block is a drawing. Each character is one cell, and `.` here is set to match anything. The import alias must match the block label.

````kscript
import "kscript/mask" as mask

let corners = ```mask
    #.#
    ...
    #.#
```
let tree = mask.define("Tree", corners, {".": mask.any()})
let found = mask.find("#.#.#\n.#...\n#.#.#", tree)
echo found.length                        // 2
echo found[0].points->pluck("column")    // [0, 2, 0, 2]
````

`find` returns a list. It is empty when nothing matches. Each match has `kind`, `points`, `captures` and `copies`. Each point has `column`, `row`, `layer`, `symbol` and `value`, all counted from 0. Matches may overlap.

The shared leading spaces of a block are removed. Tabs are not allowed.

## Say what a symbol means

Without rules, each character matches itself. `define` can change that.

| Rule | Meaning |
| --- | --- |
| `{t: "taken"}` | The cell must equal this value |
| `{"#": ["#", "@"]}` | Any value in the list |
| `{".": mask.any()}` | Ignore the cell, even past the edge |
| `{x: mask.capture()}` | Remember the value. Every `x` must be equal |
| `{x: mask.capture(["a", "b"])}` | Remember a value from a list |

Different capture symbols must hold different values.

```kscript
import "kscript/mask" as mask

let mirror = mask.define("Mirror", "xyyx", {x: mask.capture(), y: mask.capture()})
let match = mask.find("ioxxoj", mirror)[0]
echo match.captures     // {x: o, y: x}
```

## Search rows of values

The input can be text, a flat list (one row), a list of rows (one grid) or a list of grids (a volume). A string in a list is one whole cell.

```kscript
import "kscript/mask" as mask

let gap = mask.define("Gap", "tfft", {t: "taken", f: "free"})
let seats = ["taken", "free", "free", "taken", "free"]
echo mask.find(seats, gap).length     // 1
```

## Turn, mirror and tile

The `rotated` flag also tries quarter turns of the pattern. `mask.rotate(m, turns: 1)` and `mask.mirror(m)` give a new pattern.

```kscript
import "kscript/mask" as mask

let line = mask.define("Line", "##")
echo mask.find("#.\n#.", line).length            // 0
echo mask.find("#.\n#.", line, rotated).length   // 1
```

`repeated` tiles the pattern from the top left corner. `blank: "?"` treats that input value as unknown.

## Runs of one kind

`mask.run(kind, alphabet)` finds the longest stretches made of the listed characters.

```kscript
import "kscript/mask" as mask

let digits = mask.run("Number", "0123456789")
let numbers = mask.find("12.34", digits)
echo numbers.length      // 2
echo numbers[0].points->pluck("value")->join("")   // 12
```

With `repeated` on a single row, a run finds the shortest repeating start. `mask.find("rgbrgbrgbr", mask.run("Colours", "rgb"), repeated)` gives three points and four copies.

## Several patterns

Pass a list of up to 32 patterns. Results come back in pattern order.

```kscript
import "kscript/mask" as mask

let patterns = [mask.define("A", "ab"), mask.define("B", "bc")]
echo mask.find("abc", patterns)->pluck("kind")    // [A, B]
```

## Errors and limits

Ragged rows, an unused symbol or a pattern where everything is ignored throws `MaskError`.

| Item | Maximum |
| --- | --- |
| Source text | 8,192 characters |
| Input | 4,096 cells |
| Pattern | 256 cells |
| Patterns in one call | 32 |

Cells take no [regular expressions](native-types.md#regular-expressions), predicate functions or built-in named shapes. Draw the shape you want. Cells must be text, numbers or Booleans.

Full list of calls: [mask library page](https://kscript.orimovo.co.uk/docs/lib/mask/).
