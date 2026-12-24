# Converting formats

`kscript/convert` reads JSON, YAML and CSV text into maps and lists. JSON writing is built in and CSV writing is in `kscript/csv`.

```sh
kscript lib add kscript/csv
kscript lib add kscript/convert
```

`convert` uses `csv`, so add both and import both. Neither needs a permission. To read a file first, see the [environment and file grants](security.md).

## Read text

Call `convert` with `from:` set to `json`, `yaml` or `csv`. A fenced block keeps its text exactly as written. Give the import an alias that differs from the block labels.

````kscript
import "kscript/csv" as records
import "kscript/convert" as formats

let settings = ```yaml
theme: dark
size: 12
services:
  - name: web
    port: 8080
```
let config = settings->convert(from: yaml)
echo config.size                  // 12
echo config.services[0].port      // 8080

let order = '{"fruit": "apple", "count": 3}'->convert(from: json)
echo order.count                  // 3
````

For JSON only, the built-in `->parseJson()` needs no library.

## CSV

The first row names the columns. Every cell stays text. Add `not header` to get each row as a list.

````kscript
import "kscript/csv" as records
import "kscript/convert" as formats

let prices = ```csv
fruit,price
apple,3
plum,5
```
let rows = prices->convert(from: csv)
echo rows[0].fruit                        // apple
echo rows[1].price->toInt() + 1           // 6
echo prices->convert(from: csv, not header)[0]   // [fruit, price]
````

## Check the shape

Give the result a type. A wrong or missing field then fails where it was read. See [types and validation](types.md).

````kscript
import "kscript/csv" as records
import "kscript/convert" as formats

struct Settings { theme: string, size: int with { min: 8 } }

let text = ```yaml
theme: dark
size: 12
```
let settings: Settings = text->convert(from: yaml)
echo settings.size     // 12
````

CSV cells are text, so a numeric field needs `toInt` before the check.

## Write JSON and CSV

`->toJson()` works on any value and needs no library. `records.encode` takes rows of text and returns `{text, error}`.

```kscript
import "kscript/csv" as records

let basket = [{fruit: "apple", count: 3}]
echo basket->toJson()      // [{"count":3,"fruit":"apple"}]

let written = records.encode([["fruit", "count"], ["apple", "3"]])
echo written.error == null
echo written.text
```

`records.decode` is the lower level reader. It returns `{rows, error}` rather than throwing.

## Handle bad input

`convert` throws `Json`, `Yaml`, `Csv` or `Limit`. Catch the one you expect, or all of them with `catch`.

```kscript
import "kscript/csv" as records
import "kscript/convert" as formats

echo "bad input"->convert(from: json) catch Json => err.type     // Json
```

## What each reader accepts

| Format | Accepts | Not supported |
| --- | --- | --- |
| JSON | Objects and arrays to depth 32. Duplicate keys are refused | |
| YAML | Block maps and lists to depth 32, spaces for indenting, plain or double-quoted values, whole-line `#` comments | Inline `[..]` and `{..}`, anchors, multiline text |
| CSV | Commas, quoted fields, equal column counts, 256 rows and 64 columns | Other separators |

Text is limited to 8,192 characters. Quote YAML text that holds a colon and a space.

There is no `to:` option, so `convert` does not write YAML. XML, Markdown, HTML and LaTeX are handled by other libraries, not by `convert`.

Full details: [convert library page](https://kscript.orimovo.co.uk/docs/lib/convert/) and [CSV library page](https://kscript.orimovo.co.uk/docs/lib/csv/).
