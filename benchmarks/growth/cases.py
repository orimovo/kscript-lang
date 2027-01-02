"""Every operation whose cost must stay in proportion to its input.

A case is the body of `fn case(n: int): any`. It returns its result, so the VM and both
kinds of compiled application can be compared as well as measured. `ONCE` calls an
operation one time on an input of size n. `LOOP` calls it n times, so a step that should
be constant shows up as quadratic when it is not.
"""

PRELUDE = """
struct Row { id: int, name: string, even: bool }
type Word with [string] { pattern: '[a-z0-9]+' }
error Odd { at: int }
type Few with [list<int>] { max: 100000000 }
struct Holder { tags: set<int>
    n: int = 0
}
fn counted(s: set<int>): int => s.length
fn texts(n: int): list<string> {
    var xs = []
    for i in 0..n { xs[i] = "item{i}" }
    return xs
}
fn table(n: int): map {
    var m = {}
    for i in 0..n { m["k{i}"] = i }
    return m
}
fn rows(n: int): list<Row> {
    var xs = []
    for i in 0..n { xs[i] = {id: i, name: "n{i}", even: i % 2 == 0} }
    return xs
}
fn prose(n: int): string => "Ab 12, c-d\\n"->repeat(n)
fn untyped(xs: any): int => xs[0]
fn typed(xs: list<int>): int => xs[0]
fn records(xs: list<Row>): int => xs[0].id
fn add(xs: any, x: int): any => xs->push(x)
fn odd(i: int): int {
    if i % 2 == 1 => throw Odd(message: "odd", at: i)
    return i
}
"""


def once(setup, call):
    return f"{setup}\nreturn {call}"


def loop(setup, step, result="t"):
    return f"{setup}\nvar t = 0\nfor i in 0..n {{ {step} }}\nreturn {result}"


INTS = "let xs = 0..n"
TEXT = "let s = prose(n)"
MAP = "let m = table(n)"
ROWS = "let xs = rows(n)"
BYTES = "let b = prose(n)->toBytes()"

CASES = {
    # Lists, one call.
    "list.contains/1": once(INTS, "xs->contains(-1)"),
    "list.countOf/1": once(INTS, "xs->countOf(3)"),
    "list.indexOf/1": once(INTS, "xs->indexOf(-1)"),
    "list.indexOf/2": once(INTS, "xs->indexOf(-1, true)"),
    "list.join/0": once(INTS, "xs->join()"),
    "list.join/1": once("let xs = texts(n)", 'xs->join("-")'),
    "list.sum/0": once(INTS, "xs->sum()"),
    "list.product/0": once("var xs = []\nfor i in 0..n { xs[i] = 1 }", "xs->product()"),
    "list.average/0": once(INTS, "xs->average()"),
    "list.reverse/0": once(INTS, "xs->reverse()"),
    "list.remove/1": once(INTS, "xs->remove(3)"),
    "list.take/1": once(INTS, "xs->take(n - 1)"),
    "list.skip/1": once(INTS, "xs->skip(1)"),
    "list.slice/1": once(INTS, "xs->slice(1)"),
    "list.slice/2": once(INTS, "xs->slice(1, -1)"),
    "list.rotate/1": once(INTS, "xs->rotate(3)"),
    "list.chunk/1": once(INTS, "xs->chunk(10)"),
    "list.window/1": once("let xs = 0..n", "xs->window(2)"),
    "list.window/2": once(INTS, "xs->window(5, 5)"),
    "list.flatten/0": once(INTS, "xs->chunk(10)->flatten()"),
    "list.zip/1": once(INTS, "xs->zip(xs)"),
    "list.split/1": once(INTS, "xs->split(3)"),
    "list.pluck/1": once(ROWS, 'xs->pluck("id")'),
    "list.unique/0": once(INTS, "xs->unique()"),
    "list.common/0": once(INTS, "xs->common()"),
    "list.common/1": once(INTS, "xs->common(3)"),
    "list.difference/1": once(INTS, "xs->difference(xs->reverse())"),
    "list.intersect/1": once(INTS, "xs->intersect(xs->reverse())"),
    "list.union/1": once(INTS, "xs->union(xs->reverse())"),
    "list.difference maps": once(ROWS, "xs->difference(xs->reverse())"),
    "list.union maps": once(ROWS, "xs->union(xs->reverse())"),
    "list.unique text": once("let xs = texts(n)", "xs->unique()"),
    "list.map/1": once(INTS, "xs->map(fn(x) => x + 1)"),
    "list.filter/1": once(INTS, "xs->filter(fn(x) => x % 2 == 0)"),
    "list.count/1": once(INTS, "xs->count(fn(x) => x % 2 == 0)"),
    "list.sortBy/1": once(INTS, "xs->sortBy(fn(x) => 0 - x)"),
    "list.sortBy/2": once(ROWS, "xs->sortBy(.name, descending)"),
    "list.sortBy list key": once(ROWS, "xs->sortBy(fn(x) => [x.name, x.name])"),
    # Adding checks what is added, not what was there (tests/checked_once.rs).
    # Each key sorts after the one before: one that goes in the middle also
    # moves the items after it.
    "set.add": loop("var s: set<int> = []", "s->add(i)", "s.length"),
    "set.add text": loop("var s: set<string> = []", 's->add("k{1000000 + i}")', "s.length"),
    "set.add present": loop("var s: set<int> = []\nfor i in 0..n { s->add(i) }", "s->add(0)", "s.length"),
    "list.push email": loop("var l: list<email> = []", 'l->push("a{i}@b.co")', "l.length"),
    "set param": loop("var s: set<int> = []\nfor i in 0..n { s->add(i) }", "t += counted(s)"),
    "struct.set beside a set": loop("var s: set<int> = []\nfor i in 0..n { s->add(i) }\nvar h = Holder(tags: s)",
                                    'h->set("n", i)', "h.n"),
    "list.push sized": loop("var l: Few = [0]", "l->push(i)", "l.length"),
    "list.max/0": once(INTS, "xs->max()"),
    "list.max/1": once(ROWS, "xs->max(.name)"),
    "list.min/0": once(INTS, "xs->min()"),
    "list.min/1": once(ROWS, "xs->min(fn(x) => [x.name])"),
    "list.map value": once("let f = [fn(x) => x + 1]\n" + INTS, "xs->map(f[0])"),
    "list.toString/0": once(INTS, "xs->toString()"),
    "list.toJson/0": once(INTS, "xs->toJson()"),
    "list.toJson/1": once(INTS, "xs->toJson(pretty: true)"),
    "list.toJson rows": once(ROWS, "xs->toJson()"),
    "list.utf8Text/0": once("var xs = []\nfor i in 0..n { xs[i] = 65 }", "xs->utf8Text()"),
    "list.range": once("", "0..n"),
    "list.equals": once(INTS + "\nlet ys = 0..n", "xs == ys"),
    "list.cast": once("let xs: any = 0..n\nlet ys: list<float> = xs", "ys"),
    "money[].total/0": once('let p: money = "GBP1.50"\nvar xs: list<money> = []\nfor i in 0..n { xs[i] = p }',
                            "xs->total()"),
    "money.split/1": once('let p: money = "GBP100.00"', "p->split(n)"),
    # Lists, n calls.
    "list.first/0": loop(INTS, "t += xs->first()"),
    "list.last/0": loop(INTS, "t += xs->last()"),
    "list.isEmpty/0": loop(INTS, "if not xs->isEmpty() => t += 1"),
    "list.type/0": loop(INTS, "if xs->type() == \"list\" => t += 1"),
    "list.length": loop(INTS, "t += xs.length"),
    "list.index": loop(INTS, "t += xs[i]"),
    "list.iterate": "let xs = 0..n\nvar t = 0\nfor x in xs { t += x }\nreturn t",
    "list.assign end": loop("var xs = []", "xs[i] = i", "xs"),
    "list.assign": loop("var xs = 0..n", "xs[i] = 1", "xs"),
    "list.assign nested": loop("var r = {xs: 0..n}", "r.xs[i] = 1", "r"),
    "list.push/0": loop("var xs = 0..n", "xs = xs->push()", "xs"),
    "list.push/1": loop("var xs = []", "xs = xs->push(i)", "xs"),
    "list.push/2": loop("var xs = []", "if i % 2 == 0 => xs = xs->push(i, i)", "xs"),
    "list.push typed": loop("var xs: list<int> = []", "xs = xs->push(i)", "xs"),
    "list.push rows": loop("var xs: list<Row> = []",
                           'xs = xs->push({id: i, name: "n", even: true})', "xs"),
    "list.push field": loop("var r = {xs: []}", "r.xs = r.xs->push(i)", "r"),
    "list.push grouped": loop("var m = {a: [], b: []}",
                              'let k = i % 2 == 0 ? "a" : "b"\nm[k] = m[k]->push(i)', "m"),
    "list.push function": loop("var xs = []", "xs = add(xs, i)", "xs"),
    "list.prepend/0": loop("var xs = 0..n", "xs = xs->prepend()", "xs"),
    "list.prepend/1": loop("var xs = []", "xs = xs->prepend(i)", "xs"),
    "list.prepend/2": loop("var xs = []", "if i % 2 == 0 => xs = xs->prepend(i, i)", "xs"),
    "list.insert/2": loop("var xs = []", "xs = xs->insert(i, i)", "xs"),
    "list.pop/0": loop("var xs = 0..n", "t += xs->pop()", "xs"),
    "list.pop dropped": loop("var xs = 0..n", "xs->pop()", "xs"),
    "list.push bare": loop("var xs = []", "xs->push(i)", "xs"),
    "map.set bare": loop("var m = {}", 'm->set("k{i}", i)', "m"),
    "list.removeAt/1": loop("var xs = 0..n", "xs = xs->removeAt(-1)", "xs"),
    "list.replaceAt/2": loop("var xs = 0..n", "xs = xs->replaceAt(i, 1)", "xs"),
    # Maps.
    "map.keys/0": once(MAP, "m->keys()"),
    "map.values/0": once(MAP, "m->values()"),
    "map.entries/0": once(MAP, "m->entries()"),
    "map.toString/0": once(MAP, "m->toString()"),
    "map.toJson/0": once(MAP, "m->toJson()"),
    "map.toJson/1": once(MAP, "m->toJson(pretty: true)"),
    "map.equals": once(MAP + "\nlet o = table(n)", "m == o"),
    "map.merge/1": once(MAP, "m->merge({k0: 5})->merge(m)"),
    "map.sortKeys/0": once(MAP, "m->sortKeys()"),
    "map.iterate": MAP + "\nvar t = 0\nfor k, v in m { t += v }\nreturn t",
    "map.jsonAs/1": loop(MAP, 'if m->jsonAs("k0") != null => t += 1'),
    "map.isEmpty/0": loop(MAP, "if not m->isEmpty() => t += 1"),
    "map.type/0": loop(MAP, 'if m->type() == "map" => t += 1'),
    "map.length": loop(MAP, "t += m.length"),
    "map.has/1": loop(MAP, 'if m->has("k{i}") => t += 1'),
    "map.contains/1": loop(MAP, 'if m->contains("k{i}") => t += 1'),
    "map.get/1": loop(MAP, 't += m->get("k{i}")'),
    "map.get/2": loop(MAP, 't += m->get("x{i}", 1)'),
    "map.index": loop(MAP, 't += m["k{i}"]'),
    "map.assign": loop("var m = {}", 'm["k{i}"] = i', "m"),
    "map.set/2": loop("var m = {}", 'm = m->set("k{i}", i)', "m"),
    "map.set replace": loop("var m = table(n)", 'm = m->set("k{i}", 1)', "m"),
    "map.remove/1": loop("var m = table(n)", 'm = m->remove("k{i}")', "m"),
    "map.merge small": loop("var m = {}", 'var one = {}\none["k{i}"] = i\nm = m->merge(one)', "m"),
    # Text, one call.
    **{f"string.{name}": once(TEXT, f"s->{call}") for name, call in {
        "trim/0": "trim()", "upper/0": "upper()", "lower/0": "lower()", "title/0": "title()",
        "contains/1": 'contains("zz")', "contains/2": 'contains("ZZ", true)',
        "containsOnly/1": 'containsOnly("Ab 12,c-d\\n")',
        "split/1": 'split(",")', "replace/2": 'replace("12", "345")',
        "replace/3": 'replace("AB", "xyz", true)', "countOf/1": 'countOf("b")',
        "isNumeric/0": "isNumeric()", "before/1": 'before("zz")', "before/2": 'before(",", true)',
        "after/1": 'after(",")', "after/2": 'after("zz", true)', "indexOf/1": 'indexOf("zz")',
        "indexOf/2": 'indexOf("ZZ", true)', "indexOf/3": 'indexOf("Ab", false, true)',
        "reverse/0": "reverse()", "slice/1": "slice(3)", "slice/2": "slice(3, -3)",
        "lines/0": "lines()", "squish/0": "squish()", "words/0": "slice(0, n)->words()",
        "numbers/0": "numbers()", "wrap/1": "wrap(20)", "mask/0": "mask()", "mask/1": 'mask("#")',
        "mask/2": 'mask("#", 4)', "toBytes/0": "toBytes()->toBase64()", "toJson/0": "toJson()",
        "toBase64Url/0": "toBase64Url()", "toString/0": "toString()",
        "fromBase64Url/0": "toBase64Url()->fromBase64Url()",
        "fromBase64/0": "toBytes()->toBase64()->fromBase64()?.length",
        "matches/1": "matches(/zz/)", "find/1": "find(/zz/)?.start ?? -1",
        "findAll/1": r"findAll(/\d+/)",
        "escapeRegex/0": "escapeRegex()", "split pattern": r"split(/\s*,\s*/)",
        "replace pattern": r'replace(/\d+/, "345")',
        "replace function": r'replace(/\d+/, fn(m) => "{m.start}")',
    }.items()},
    "string.blocks/0": once('let s = "a\\n\\n"->repeat(n)', "s->blocks()"),
    "string.split/0": once("let s = prose(n->divFloor(4))", "s->split()"),
    "string.chars/0": once('let s = "a"->repeat(n)', "s->chars()"),
    "string.grid/0": once('let s = "abcd\\n"->repeat(n)->slice(0, n)', "s->grid()"),
    "string.utf8Bytes/0": once('let s = "a"->repeat(n)', "s->utf8Bytes()"),
    "string.repeat/1": once("", '"abc"->repeat(n)'),
    "string.isBlank/0": once('let s = " "->repeat(n * 10)', "s->isBlank()"),
    "string.toBool/0": once('let s = " "->repeat(n * 10) + "yes"', "s->toBool()"),
    "string.toInt/0": once('let s = " "->repeat(n * 10) + "7"', "s->toInt()"),
    "string.toInt/1": once(TEXT, "s->toInt(1)"),
    # The text around the date is trimmed, so the length of the input counts.
    "string.toDate/0": once('let s = " "->repeat(n * 10) + "2026-12-25"', "s->toDate()"),
    "string.toDateTime/0": once('let s = " "->repeat(n * 10) + "2026-12-25T10:00:00Z"', "s->toDateTime()"),
    "string.toNumber/0": once('let s = " "->repeat(n * 10) + "7.5"', "s->toNumber()"),
    "string.toNumber/1": once(TEXT, "s->toNumber(1)"),
    "string.iterate": 'let s = "a"->repeat(n)\nvar t = 0\nfor c in s { if c == "a" => t += 1 }\nreturn t',
    "string.equals": once(TEXT + "\nlet o = prose(n)", "s == o"),
    "string.pattern": once('let s = "a1"->repeat(100)\nvar t = 0\n'
                           "for i in 0..n { let w: Word = s\nt += 1 }", "t"),
    # An engine that goes back never finishes these. A shorter text costs less
    # than starting the program varies.
    **{f"string.pattern {name}": once('let s = "a"->repeat(n * 80)', f"s->{call}") for name, call in {
        "nested": "matches(/^(a+)+$b/)", "empty": "matches(/(a*)*b/)",
        "choice": "find(/(a|aa)+$b/)?.start ?? -1",
        "lazy": "find(/(.*?a){9}b/)?.start ?? -1",
        "far": "slice(0, n)->findAll(/a(?:.*b)?/)",
    }.items()},
    "string.randomPick/1": once(INTS + '\nlet g = "ab"->repeat(16)->randomGenerator()',
                                "g->randomPick(xs)"),
    "string.randomShuffle/1": once(INTS + '\nlet g = "ab"->repeat(16)->randomGenerator()',
                                   "g->randomShuffle(xs)"),
    # Text, n calls.
    "string.first/0": loop(TEXT, 'if s->first() == "A" => t += 1'),
    "string.last/0": loop(TEXT, 'if s->last() == "A" => t += 1'),
    "string.isEmpty/0": loop(TEXT, "if not s->isEmpty() => t += 1"),
    "string.type/0": loop(TEXT, 'if s->type() == "string" => t += 1'),
    "string.startsWith/1": loop(TEXT, 'if s->startsWith("Ab") => t += 1'),
    "string.endsWith/1": loop(TEXT, 'if s->endsWith("d\\n") => t += 1'),
    "string.startsWith/2": loop(TEXT, 'if s->startsWith("AB", true) => t += 1'),
    "string.endsWith/2": loop(TEXT, 'if s->endsWith("D\\n", true) => t += 1'),
    "string.length": loop(TEXT, "t += s.length"),
    "string.index": loop(TEXT, 'if s[i] == "b" => t += 1'),
    "string.append": loop('var s = ""', 's = s + "abcdefgh"', "s"),
    "string.append text": loop('var s = ""', 's = "{s}abcdefgh"', "s"),
    # Bytes.
    "bytes.toBase64/0": once(BYTES, "b->toBase64()"),
    "bytes.utf8Text/0": once(BYTES, "b->utf8Text()"),
    "bytes.slice/1": once(BYTES, "b->slice(1)->toBase64()"),
    "bytes.slice/2": once(BYTES, "b->slice(1, -1)->toBase64()"),
    "bytes.length": loop(BYTES, "t += b.length"),
    "bytes.type/0": loop(BYTES, 'if b->type() == "bytes" => t += 1'),
    "bytes.join/1": loop('var b = ""->toBytes()\nlet p = "abcdefgh"->toBytes()', "b = b->join(p)",
                         "b->toBase64()"),
    # JSON.
    "json.parse numbers": once("let s = (0..n)->toJson()", "s->parseJson()"),
    "json.parse rows": once("let s = rows(n)->toJson()", "s->parseJson()"),
    "json.parse map": once("let s = table(n)->toJson()", "s->parseJson()"),
    "json.parse text": once("let s = prose(n)->toJson()", "s->parseJson()"),
    "json.parse typed": once("let s = rows(n)->toJson()\nlet xs: list<Row> = s->parseJson()", "xs"),
    "json.parse failed": once("let s = (0..n)->toJson() + \"x\"",
                              "s->parseJson() catch Type => \"failed\""),
    # The language itself.
    "language.while": "var t = 0\nvar i = 0\nwhile i < n { i += 1\nt += i % 7 }\nreturn t",
    "language.call": loop("", "t += odd(i * 2)"),
    "language.catch": loop("", "t += odd(i) catch Odd => err.at"),
    "language.struct": loop("", 'let r: Row = {id: i, name: "n{i}", even: true}\nt += r.id'),
    "language.closure": loop("let k = 2", "let f = [fn(x) => x * k]\nt += f[0](i)"),
    "language.closure list": loop(INTS, "let f = [fn(k) => xs[k]]\nt += f[0](i)"),
    "language.parallel": loop("let k = n", "let r = parallel { a: k + 1, b: k + 2 }\nt += r.a"),
    "language.pass untyped": loop(INTS, "t += untyped(xs)"),
    "language.pass typed": loop(INTS, "t += typed(xs)"),
    "language.pass records": loop(ROWS, "t += records(xs)"),
}

# Copying text is cheap for each byte, so it takes more of it to stand out.
SIZES = {name: 2000 for name in ("string.append", "string.append text", "string.length",
                                 "string.index", "bytes.join/1")}

# A receiver of these types has a fixed or small maximum size, so its cost cannot grow.
BOUNDED = {"int", "float", "bool", "null", "duration", "handle", "email", "uuid", "ip", "cidr",
           "mac", "port", "hex", "slug", "semver", "date", "datetime", "function", "any", "money",
           "filePath", "decimal"}
# The receiver is a generator state of fixed length, or a pattern of limited length.
FIXED = {"string.toRegex/0", "string.toRegex/1",
         "string.randomGenerator/0", "string.randomNext/0", "string.randomFloat/0",
         "string.randomInt/2", "regex.toJson/0"}
# Measured under other names.
ALIASES = {"string.parseJson/0": "json.parse rows"}


def source():
    """One application holding every case. The environment picks the case and its size."""
    parts = ['import "bench/input" as input', PRELUDE]
    for i, body in enumerate(CASES.values()):
        parts.append(f"fn case{i}(n: int): any {{\n{body}\n}}")
    # Dispatch in groups: one arm per case would nest too deeply.
    names = list(CASES)
    groups = range(0, len(names), 20)
    for g in groups:
        arms = "\n".join(f'"{names[i]}" => case{i}(n)' for i in range(g, min(g + 20, len(names))))
        parts.append(f"fn group{g}(name: string, n: int): any => match name {{\n{arms}\nany => null\n}}")
    parts.append("let name = input.name()\nlet n = input.size()\nvar result: any = null")
    for g in groups:
        listed = ", ".join(f'"{name}"' for name in names[g:g + 20])
        parts.append(f"if name in [{listed}] => result = group{g}(name, n)")
    parts.append('if input.shown() => echo result\nif not input.shown() => echo "ok"')
    return "\n".join(parts) + "\n"
