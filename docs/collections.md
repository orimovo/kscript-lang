# Lists, maps, sets, grids and sequences

A list holds values in order and a map holds values under text keys. Sets, grids and sequences are not separate types: you use lists, ranges and nested lists for them.

```kscript
var basket = ["apple", "plum"]
basket->push("pear")
echo basket                  // [apple, plum, pear]
echo basket[0]               // apple

var prices = {apple: 3, plum: 5}
prices["pear"] = 4
echo prices.apple            // 3
```

## Change a list

Use `var` for a list you want to change. A method such as `->push` on its own line updates that variable. On a `let` it is `KS_IMMUTABLE`. Inside an expression it returns a new list and leaves the original alone.

```kscript
var queue = [1, 2, 3]
let copy = queue
queue->push(4)
let first = queue->pop()
echo "{first} {queue}"       // 4 [1, 2, 3]
echo copy                    // [1, 2, 3]
queue->prepend(0)
queue->insert(2, 9)
queue->removeAt(0)
queue[0] = 7
echo queue                   // [7, 9, 2, 3]
```

`pop` takes the last item and returns it. `remove(value)` takes a value out, `removeAt(index)` takes a position and `replaceAt(index, value)` swaps one item. An index starts at 0. An index outside the list, including a negative one, is `KS_INDEX`.

## Filter, sort and summarise

A dot reads a property and an arrow calls a method. The [language reference](language.md) covers the function forms.

```kscript
let fruit = [
    {name: "plum", price: 5, ripe: true},
    {name: "apple", price: 3, ripe: true},
    {name: "fig", price: 9, ripe: false},
]
echo fruit->filter(.ripe)->sortBy(.price)->map(.name)   // [apple, plum]
echo fruit->sortBy(.price, descending)->pluck("name")   // [fig, plum, apple]
echo fruit->map(.price)->sum()                          // 17
echo fruit->count(fn(f) => f.price > 4)                 // 2
echo fruit->sortBy(.price)->first()->get("name")        // apple
```

`min` and `max` give the smallest and largest item. Give them the function that `sortBy` takes to compare by a key: the answer is the item, not its key. Of equal items the first one wins, and an empty list gives `null`.

```kscript
let stock = [{name: "plum", price: 5}, {name: "fig", price: 9}, {name: "date", price: 9}]
echo stock->max(.price)->get("name")        // fig
echo stock->min(.price)->get("name")        // plum
echo [3, 9, 2]->max()                       // 9
```

A list as the key sorts by several keys at once. The first items that differ decide, and a list that runs out first is smaller. `descending` reverses the whole comparison. `<` and `>` still take no lists.

```kscript
let scores = [{name: "Bo", points: 7}, {name: "Al", points: 7}, {name: "Cy", points: 2}]
echo scores->sortBy(fn(s) => [s.points, s.name])->map(.name)   // [Cy, Al, Bo]
```

Decision, 1 January 2027: a list has `min` and `max`, and a list is a key of `sortBy`, `min` and `max`. This replaces the earlier rule that a list has no `min` or `max` (parity 03-049). There is still no `sort`: use `sortBy`. Other useful methods are `contains`, `indexOf` (-1 when absent), `countOf`, `join`, `reverse`, `take`, `skip`, `slice`, `average`, `product` and `flatten`. `first` and `last` return `null` for an empty list.

`countOf`, `indexOf` and `split` take a value, or a check that they run on each item, as `filter` does.

```kscript
let ages = [15, 34, 8, 61]
echo ages->countOf(fn(age) => age >= 18)     // 2
echo ages->indexOf(fn(age) => age < 10)      // 2
echo [1, 2, 3, 4]->split(fn(n) => n == 2)    // [[1], [3, 4]]
```

## Maps

Map keys are text. Reading a missing key with `map.key` or `map["key"]` is `KS_KEY`, so use `get` with a fallback or check with `has`.

A map keeps its keys in the order they were written, in `echo`, `for`, `toJson` and `parseJson`. Writing to a key that is there leaves it in its place, and a new key goes to the end. `==` does not look at the order. `->sortKeys()` gives the map with its keys sorted.

```kscript
var stock = {pear: 0, apple: 3}
echo stock->get("fig", 0)            // 0
echo stock->has("pear")              // true
echo stock->keys()                   // [pear, apple]
echo stock->sortKeys()->keys()       // [apple, pear]
echo stock == {apple: 3, pear: 0}    // true
echo stock->merge({apple: 5}).apple  // 5
stock->set("plum", 2)
stock->remove("pear")
for name, count in stock { echo "{name}: {count}" }
// apple: 3
// plum: 2
```

Write [`map<V>`](language.md#typed-maps) to say what the values are, as in `map<int>`.

`values` and `entries` return lists. `entries` gives `{key, value}` records. For records with fixed fields, use a [struct](types.md).

## Sets

Use a list without repeats. `unique` removes repeats, and `union`, `intersect` and `difference` combine two lists. Test membership with `in`.

```kscript
let mine = ["read", "write", "read"]->unique()
let yours = ["write", "admin"]
echo mine->union(yours)        // [read, write, admin]
echo mine->intersect(yours)    // [write]
echo mine->difference(yours)   // [read]
echo "admin" in mine           // false
```

`common` lists items from most to least frequent. `common(2)` keeps the top two.

## Ranges and sequences

`0..5` is 0 to 4. `0..=5` includes 5. A range also works as a list. Count down or skip with `by` in a `for` loop.

```kscript
for i in 10..0 by -3 { echo i }          // 10, 7, 4, 1
echo (0..4)->map(fn(x) => x * x)         // [0, 1, 4, 9]
echo [1, 2, 3, 4, 5]->chunk(2)           // [[1, 2], [3, 4], [5]]
echo [1, 2, 3]->window(2)                // [[1, 2], [2, 3]]
echo [1, 2]->zip(["a", "b"])             // [[1, a], [2, b]]
echo [1, 2, 3]->rotate(1)                // [2, 3, 1]
```

Put a range in brackets before calling a method on it. `0..3->map(...)` calls `map` on `3`.

## Grids

A grid is a list of rows. `->grid()` turns drawn text into rows of characters.

```kscript
var board = "#..\n.#.\n..#"->grid()
board[0][1] = "#"
for row in board { echo row->join("") }
for r in 0..board.length {
    for c in 0..board[r].length {
        if board[r][c] == "#" => echo "{r},{c}"
    }
}
```

To find shapes in a grid, see [shapes and masks](shapes.md). For routes, see [graphs](graphs.md).

## More helpers

`kscript/collections` adds `reduce`, `flatMap`, `find`, `any`, `all` and `sortWith` for lists, and padding helpers for text. It needs no permissions. Add it with `kscript lib add kscript/collections`.

```kscript
import "kscript/collections" as collections

let numbers = [3, 1, 2]
echo numbers->reduce(fn(total, x) => total + x, 0)   // 6
echo numbers->sortWith(fn(a, b) => a - b)            // [1, 2, 3]
echo numbers->find(fn(x) => x > 1)                   // 3
```

To find, replace or split text by a pattern, see [regular expressions](native-types.md#regular-expressions).

## Limits

```kscript
var squares: list<int> = []
for i in 0..200000 { squares->push(i * i) }
echo squares.length // 200000

let lines = squares->map(fn(n) => "{n}")->join("\n")
echo lines.length // 2253750
```

| Limit | Rule |
| --- | --- |
| A list, map or text that a program makes | As large as the [memory budget](security.md#memory-budget) allows, then `KS_MEMORY`. A single value over 2 GB is `KS_VALUE_LIMIT` |
| What a [pattern](native-types.md#regular-expressions) makes | `replace` gives at most 1 MiB, `split` and `findAll` at most 10,000 items, then `KS_VALUE_LIMIT` |
| Nesting | 64 levels |
| What comes in or goes out at once | 1 MiB for a file, a request body or a reply. [Read a larger file in parts](storage.md) |
| JSON in a request | 10,000 items in a list or map, 100,000 values in all |

To make a long text, collect its parts in a list and `join` them. `text += part` copies all of the text each time.

Full list of methods: run `kscript describe`, or see the [collections library page](https://kscript.orimovo.co.uk/docs/lib/collections/).
