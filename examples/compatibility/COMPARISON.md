# KScript source length audit

21/21 application pairs within 110%. 0 over budget.

Measured application source snapshot (SHA-256) `1de4dd4f5682ef1e84548309f8d8df35edac47d5ab57fb49cb235a2f9f37e9f2`.

C# means KScript for the original runtime at `6e7ff4127702ed66397373fea0394cd889768e38`. The comparisons use selected extracts, including their imports and local helpers. The count excludes comments and whitespace outside literal text. An exact 110% passes. Source lines excluding blank and comment lines are context only. This scan executes no code.

| Example | C# chars | Native chars | Native / C# | Lines C# → native | Result |
| --- | ---: | ---: | ---: | ---: | --- |
| addresses | 171 | 165 | 96.5% | 7 → 7 | pass |
| billing | 254 | 244 | 96.1% | 8 → 8 | pass |
| hex | 96 | 95 | 99.0% | 5 → 5 | pass |
| interpolation | 140 | 136 | 97.1% | 13 → 13 | pass |
| lists | 174 | 174 | 100.0% | 4 → 4 | pass |
| loops | 172 | 166 | 96.5% | 14 → 14 | pass |
| native-values | 191 | 190 | 99.5% | 6 → 6 | pass |
| networks | 166 | 162 | 97.6% | 7 → 7 | pass |
| one-of | 577 | 561 | 97.2% | 17 → 17 | pass |
| operators | 139 | 139 | 100.0% | 9 → 9 | pass |
| recursion | 463 | 435 | 94.0% | 22 → 22 | pass |
| settings | 357 | 349 | 97.8% | 13 → 13 | pass |
| text | 300 | 299 | 99.7% | 8 → 8 | pass |
| tour | 288 | 288 | 100.0% | 17 → 17 | pass |
| versions | 306 | 302 | 98.7% | 10 → 10 | pass |
| whole-sum | 52 | 51 | 98.1% | 5 → 5 | pass |
| email | 56 | 61 | 108.9% | 2 → 2 | pass |
| integer-math | 422 | 411 | 97.4% | 14 → 14 | pass |
| ping | 55 | 58 | 105.5% | 6 → 4 | pass |
| health | 347 | 375 | 108.1% | 15 → 10 | pass |
| markdown | 161 | 159 | 98.8% | 3 → 3 | pass |

## Gaps and remediation

No application pair exceeds the allowance.

The first native ping handler used 353 characters against 55 on C#. The routes package now handles dispatch, error responses and HEAD. Before adding full applications, compare authentication, persistence, rejected requests and rendered responses under the same fixtures.

## Package cost

Reusable libraries are separate from the application budget. Both integer-math callers include the import. The native implementation works around the signed 64-bit limit by multiplying decimal digits above 20!. The original supports large integer products.

- Native integer-math package uses 1213 characters on 58 lines.
- Original integer-math package uses 608 characters on 29 lines.
- The implementation alone is 199.5% of the original.

## Coverage limits

15 of 579 pinned sample scripts supply extracts. 564 supply none. Extracts do not establish whole-application equivalence. No framework implementation, dependency manifest, generated lock, benchmark outside examples or external app is scored.

### Native example files without a paired case (33)

- `examples/bench/aliases.kscript`
- `examples/bench/blocks/main.kscript`
- `examples/bench/blocks/measure.kscript`
- `examples/bench/gc.kscript`
- `examples/bench/imported.kscript`
- `examples/bench/inline.kscript`
- `examples/bench/interpolate.kscript`
- `examples/bench/local.kscript`
- `examples/bench/math.kscript`
- `examples/bench/mixed.kscript`
- `examples/bench/text.kscript`
- `examples/blocks/main.kscript`
- `examples/blocks/model.kscript`
- `examples/blocks/model.test.kscript`
- `examples/convert/main.kscript`
- `examples/copy.kscript`
- `examples/deploy/environments.kscript`
- `examples/deploy/legacy.kscript`
- `examples/helpers.kscript`
- `examples/helpers.test.kscript`
- `examples/issues/main.kscript`
- `examples/issues/packages/issues/src/index.kscript`
- `examples/issues/packages/issues/src/policy.kscript`
- `examples/language.kscript`
- `examples/loop.kscript`
- `examples/refinements.kscript`
- `examples/run/checks.kscript`
- `examples/run/environments.kscript`
- `examples/run/main.kscript`
- `examples/run/managed/environments.kscript`
- `examples/shop/main.kscript`
- `examples/shop/packages/pricing/src/index.kscript`
- `examples/starter/main.kscript`

### Unpaired kscript-libraries example files (26)

| File | Characters | Source lines |
| --- | ---: | ---: |
| `examples/browser-auth/deliver.kscript` | 1073 | 19 |
| `examples/browser-auth/forms.kscript` | 2377 | 65 |
| `examples/browser-auth/main.kscript` | 3865 | 94 |
| `examples/calendar/main.kscript` | 630 | 14 |
| `examples/codecs/main.kscript` | 698 | 20 |
| `examples/counter-model/src/index.kscript` | 2551 | 54 |
| `examples/deploy/environments.kscript` | 447 | 18 |
| `examples/fullstack/books.kscript` | 416 | 10 |
| `examples/fullstack/card/src/index.kscript` | 195 | 6 |
| `examples/fullstack/compact/src/index.kscript` | 187 | 6 |
| `examples/fullstack/main.kscript` | 4871 | 120 |
| `examples/fullstack/migrate.kscript` | 472 | 7 |
| `examples/fullstack/page.kscript` | 3585 | 92 |
| `examples/fullstack/policies.kscript` | 159 | 5 |
| `examples/fullstack/worker.kscript` | 525 | 15 |
| `examples/latex/main.kscript` | 439 | 17 |
| `examples/localized/_components/page.kscript` | 328 | 9 |
| `examples/localized/main.kscript` | 1027 | 25 |
| `examples/notebook/main.kscript` | 3748 | 97 |
| `examples/notebook/migrate.kscript` | 264 | 7 |
| `examples/notebook/note.kscript` | 271 | 7 |
| `examples/notebook/rollback.kscript` | 312 | 7 |
| `examples/notebook/schema.kscript` | 137 | 7 |
| `examples/providers/plans.kscript` | 722 | 22 |
| `examples/route-groups/main.kscript` | 531 | 17 |
| `examples/route-groups/policies.kscript` | 168 | 5 |

## Matched source files

### addresses

Exact output of the adapted example (6 lines). Reference source `docs/methods/ip.md`.

**C#** · `examples/compatibility/original/addresses.kscript`

```kscript
// Adapted from docs/methods/ip.md
$visitor: ip = '192.168.0.12'
echo $visitor->in('192.168.0.0/16')
echo $visitor->in('10.0.0.0/8')
echo $visitor.is_private
echo $visitor.is_loopback
echo $visitor.version
echo $visitor + 3
```

**Native** · `examples/compatibility/addresses.kscript`

```kscript
let visitor: ip = '192.168.0.12'
echo visitor->in('192.168.0.0/16')
echo visitor->in('10.0.0.0/8')
echo visitor.isPrivate
echo visitor.isLoopback
echo visitor.version
echo visitor + 3
```

### billing

Exact output of the adapted example (6 lines). Reference source `samples/scripts/tests/language/money-literals.test.kscript`.

**C#** · `examples/compatibility/original/billing.kscript`

```kscript
// Adapted from samples/scripts/tests/language/money-literals.test.kscript
fn credit_amount(balance: money, amount: money) => $balance + $amount
$price = GBP1.0
echo $price->to_string()
echo $price.currency->to_string()
echo GBP12.amount
echo (GBP1.0 + GBP0.25)->to_string()
echo (-JPY3)->to_string()
echo @credit_amount(GBP4, amount: GBP0.05)->to_string()
```

**Native** · `examples/compatibility/billing.kscript`

```kscript
fn creditAmount(balance: money, amount: money) => balance + amount
let price = GBP1.0
echo price->toString()
echo price.currency->toString()
echo GBP12.amount
echo (GBP1.0 + GBP0.25)->toString()
echo (-JPY3)->toString()
echo creditAmount(GBP4, amount: GBP0.05)->toString()
```

### hex

Exact output of the adapted example (3 lines). Reference source `docs/methods/hex.md`.

**C#** · `examples/compatibility/original/hex.kscript`

```kscript
// Adapted from docs/methods/hex.md
$flag: hex = '0xFF80'
echo $flag->to_number()
$small: hex = 'ff'
echo $small->to_number() + 1
echo $small.bytes
```

**Native** · `examples/compatibility/hex.kscript`

```kscript
let flag: hex = '0xFF80'
echo flag->toNumber()
let small: hex = 'ff'
echo small->toNumber() + 1
echo small.bytes
```

### interpolation

Exact output of the adapted example (3 lines). Reference source `samples/scripts/tests/language/fast-loops.test.kscript`.

**C#** · `examples/compatibility/original/interpolation.kscript`

```kscript
// Adapted from samples/scripts/tests/language/fast-loops.test.kscript
$label = 'start'
for i in 0..3 {
  $label = "{ $label }-{ $i * 2 }"
}

$total = 0
$parts = 'x'
for i in 0..4 {
  $total += $i % 3
  $parts += "{ $total }"
}

echo $label
echo $total
echo $parts
```

**Native** · `examples/compatibility/interpolation.kscript`

```kscript
var label = 'start'
for i in 0..3 {
  label = "{ label }-{ i * 2 }"
}

var total = 0
var parts = 'x'
for i in 0..4 {
  total += i % 3
  parts += "{ total }"
}

echo label
echo total
echo parts
```

### lists

Exact output of the adapted example (4 lines). Reference source `samples/scripts/tests/language/text-and-collection-helpers.test.kscript`.

**C#** · `examples/compatibility/original/lists.kscript`

```kscript
// Adapted from samples/scripts/tests/language/text-and-collection-helpers.test.kscript
echo [3, 7, 7, 9, 9, 9, 12]->common(2)->join(',')
echo [3, 7, 7, 9, 9]->common()->join(',')
echo [1, 2, 3, 4]->window(2)->flatten()->join(',')
echo [1, 2, 3, 4, 5]->window(2, 2)->flatten()->join(',')
```

**Native** · `examples/compatibility/lists.kscript`

```kscript
echo [3, 7, 7, 9, 9, 9, 12]->common(2)->join(',')
echo [3, 7, 7, 9, 9]->common()->join(',')
echo [1, 2, 3, 4]->window(2)->flatten()->join(',')
echo [1, 2, 3, 4, 5]->window(2, 2)->flatten()->join(',')
```

### loops

Exact output of the adapted example (2 lines). Reference source `samples/scripts/tests/language/control-flow.test.kscript`.

**C#** · `examples/compatibility/original/loops.kscript`

```kscript
// Adapted from samples/scripts/tests/language/control-flow.test.kscript
$kept = []
for n in 0..10 {
  if $n == 6 => break
  if $n % 2 == 0 => continue
  $kept = $kept->push($n)
}
echo $kept->join(',')
$n = 3
$visits = []
while $n > 0 {
  $visits = $visits->push($n)
  $n -= 1
}
echo $visits->join(',')
```

**Native** · `examples/compatibility/loops.kscript`

```kscript
var kept = []
for n in 0..10 {
  if n == 6 => break
  if n % 2 == 0 => continue
  kept = kept->push(n)
}
echo kept->join(',')
var n = 3
var visits = []
while n > 0 {
  visits = visits->push(n)
  n -= 1
}
echo visits->join(',')
```

### native-values

Exact output of the adapted example (4 lines). Reference source `samples/scripts/tests/language/native-values.test.kscript`.

**C#** · `examples/compatibility/original/native-values.kscript`

```kscript
// Adapted from samples/scripts/tests/language/native-values.test.kscript
$address: email = ' Jo@EXAMPLE.com '
echo $address.local
echo $address.domain
echo $address->lower()->split('@')->join(' at ')
$amounts: money[] = ['GBP 9.50', 'GBP 0.50']
echo $amounts->total()->to_string()
```

**Native** · `examples/compatibility/native-values.kscript`

```kscript
let address: email = ' Jo@EXAMPLE.com '
echo address.local
echo address.domain
echo address->lower()->split('@')->join(' at ')
let amounts: money[] = ['GBP 9.50', 'GBP 0.50']
echo amounts->total()->toString()
```

### networks

Exact output of the adapted example (6 lines). Reference source `docs/methods/cidr.md`.

**C#** · `examples/compatibility/original/networks.kscript`

```kscript
// Adapted from docs/methods/cidr.md
$office: cidr = '10.0.0.0/8'
echo $office->contains('10.20.30.40')
echo $office->contains('192.168.0.1')
echo $office.network
echo $office.last
echo $office.prefix
echo $office.size
```

**Native** · `examples/compatibility/networks.kscript`

```kscript
let office: cidr = '10.0.0.0/8'
echo office->contains('10.20.30.40')
echo office->contains('192.168.0.1')
echo office.network
echo office.last
echo office.prefix
echo office.size
```

### one-of

Exact output of the adapted example (7 lines). Reference source `samples/scripts/tests/language/one-of-parameters.test.kscript`.

**C#** · `examples/compatibility/original/one-of.kscript`

```kscript
// Adapted from samples/scripts/tests/language/one-of-parameters.test.kscript
// One-of groups: a call passes exactly one of add: and remove:, and at most
// one of at: and after:. The members it doesn't pass are null.
fn file(note_id: int, add|remove: string, notify: bool = true) {
  $change = $add != null ? "added { $add }" : "removed { $remove }"
  $told = $notify ? ', told' : ''
  return "{ $note_id }: { $change }{ $told }"
}

fn remind(who: string, (text: string | minutes: int), at|after?: string) {
  $what = $text ?? "{ $minutes } minutes"
  $when = $at ?? $after ?? 'now'
  return "{ $who }: { $what }, { $when }"
}


echo @file(4, add: 'plan.png')
echo @file(4, remove: 'old.png', not notify)
echo @file(remove: 'old.png', note_id: 5)
echo @file(6, add: null, remove: 'x.png')
echo @remind('ada', text: 'stand up')
echo @remind('ben', minutes: 5, after: 'lunch')
echo @remind('cy', text: 'call', at: '9am')
```

**Native** · `examples/compatibility/one-of.kscript`

```kscript
// One-of groups: a call passes exactly one of add: and remove:, and at most
// one of at: and after:. The members it doesn't pass are null.
fn file(noteId: int, add|remove: string, notify: bool = true) {
  let change = add != null ? "added { add }" : "removed { remove }"
  let told = notify ? ', told' : ''
  return "{ noteId }: { change }{ told }"
}

fn remind(who: string, (text: string | minutes: int), at|after?: string) {
  let what = text ?? "{ minutes } minutes"
  let when = at ?? after ?? 'now'
  return "{ who }: { what }, { when }"
}


echo file(4, add: 'plan.png')
echo file(4, remove: 'old.png', not notify)
echo file(remove: 'old.png', noteId: 5)
echo file(6, add: null, remove: 'x.png')
echo remind('ada', text: 'stand up')
echo remind('ben', minutes: 5, after: 'lunch')
echo remind('cy', text: 'call', at: '9am')
```

### operators

Exact output of the adapted example (6 lines). Reference source `samples/scripts/tests/language/expression-operators.test.kscript`.

**C#** · `examples/compatibility/original/operators.kscript`

```kscript
// Adapted from samples/scripts/tests/language/expression-operators.test.kscript
$price = 12
$quantity = 3
$delivery = 4
echo $delivery + $quantity * $price
echo ($delivery + $price) * $quantity
echo 2 ** 3 ** 2
echo (2 ** 3) ** 2
echo -(2 ** 2)
echo (-2) ** 2
```

**Native** · `examples/compatibility/operators.kscript`

```kscript
let price = 12
let quantity = 3
let delivery = 4
echo delivery + quantity * price
echo (delivery + price) * quantity
echo 2 ** 3 ** 2
echo (2 ** 3) ** 2
echo -(2 ** 2)
echo (-2) ** 2
```

### recursion

Exact output of the adapted example (6 lines). Reference source `samples/scripts/tests/language/recursion-and-scope.test.kscript`.

**C#** · `examples/compatibility/original/recursion.kscript`

```kscript
// Adapted from samples/scripts/tests/language/recursion-and-scope.test.kscript
fn total_branch(branch: map) {
  $total = $branch.hours
  for child in $branch.children {
    $total += @total_branch($child)
  }
  return $total
}

fn even_count(n: int) {
  if $n == 0 => return true
  return @odd_count($n - 1)
}

fn odd_count(n: int) {
  if $n == 0 => return false
  return @even_count($n - 1)
}


$tree = { hours: 1, children: [{ hours: 4, children: [{ hours: 2, children: [] }] }, { hours: 3, children: [] }] }
echo @total_branch($tree)
echo @total_branch($tree.children[0])
echo @even_count(0)
echo @odd_count(0)
echo @even_count(3)
echo @odd_count(5)
```

**Native** · `examples/compatibility/recursion.kscript`

```kscript
fn totalBranch(branch: map) {
  var total = branch.hours
  for child in branch.children {
    total += totalBranch(child)
  }
  return total
}

fn evenCount(n: int) {
  if n == 0 => return true
  return oddCount(n - 1)
}

fn oddCount(n: int) {
  if n == 0 => return false
  return evenCount(n - 1)
}


let tree = { hours: 1, children: [{ hours: 4, children: [{ hours: 2, children: [] }] }, { hours: 3, children: [] }] }
echo totalBranch(tree)
echo totalBranch(tree.children[0])
echo evenCount(0)
echo oddCount(0)
echo evenCount(3)
echo oddCount(5)
```

### settings

Exact output of the adapted example (9 lines). Reference source `samples/scripts/tests/language/map-updates.test.kscript`.

**C#** · `examples/compatibility/original/settings.kscript`

```kscript
// Adapted from samples/scripts/tests/language/map-updates.test.kscript
$settings = { retries: null, alerts: false }
echo $settings->get('retries', 3) == null
echo $settings->get('alerts', true)
echo $settings->get('limit', 10)
echo $settings->has('retries')
echo $settings->has('limit')
$labels = { team: 'support' }
$key = 'after-hours'
$shift = $labels->set($key, true)
echo $shift[$key]
echo $labels->has($key)
echo $shift->remove($key) == $labels
echo $shift->has($key)
```

**Native** · `examples/compatibility/settings.kscript`

```kscript
let settings = { retries: null, alerts: false }
echo settings->get('retries', 3) == null
echo settings->get('alerts', true)
echo settings->get('limit', 10)
echo settings->has('retries')
echo settings->has('limit')
let labels = { team: 'support' }
let key = 'after-hours'
let shift = labels->set(key, true)
echo shift[key]
echo labels->has(key)
echo shift->remove(key) == labels
echo shift->has(key)
```

### text

Exact output of the adapted example (8 lines). Reference source `samples/scripts/tests/language/text-and-collection-helpers.test.kscript`.

**C#** · `examples/compatibility/original/text.kscript`

```kscript
// Adapted from samples/scripts/tests/language/text-and-collection-helpers.test.kscript
echo 'joan@example.com'->before('@')
echo 'joan@example.com'->after('@')
echo 'archive.tar.gz'->before('.', last)
echo 'archive.tar.gz'->after('.', last)
echo 'no match'->after('#')
echo 'a/b/c'->index_of('/', last)
echo '  too   many    spaces '->squish()
echo 'Hello, world! A well-known phrase.'->words()->join('|')
```

**Native** · `examples/compatibility/text.kscript`

```kscript
echo 'joan@example.com'->before('@')
echo 'joan@example.com'->after('@')
echo 'archive.tar.gz'->before('.', last)
echo 'archive.tar.gz'->after('.', last)
echo 'no match'->after('#')
echo 'a/b/c'->indexOf('/', last)
echo '  too   many    spaces '->squish()
echo 'Hello, world! A well-known phrase.'->words()->join('|')
```

### tour

Exact output of the adapted example (4 lines). Reference source `samples/scripts/tour.kscript`.

**C#** · `examples/compatibility/original/tour.kscript`

```kscript
// Adapted from samples/scripts/tour.kscript
$n = 3
$name = 'Kyle'
if $n < 10 and $name != '' => echo "{ $n == 1 ? 'item' : 'items' }"
$price = 2.5
$qty = 4
$total = 0
$total = $total + $price * $qty
$total += 1
$x = 3
$x += 1
$x = 3
$total += $price * $qty
echo "{ $x } { $total }"
$colours = ['red', 'green', 'blue']
echo $colours[1]
$person = { name: 'Joan', age: 82 }
echo "{ $person.name } is { $person['age'] }"
```

**Native** · `examples/compatibility/tour.kscript`

```kscript
let n = 3
let name = 'Kyle'
if n < 10 and name != '' { echo "{ n == 1 ? 'item' : 'items' }" }
let price = 2.5
let qty = 4
var total = 0.0
total = total + price * qty
total += 1
var x = 3
x += 1
x = 3
total += price * qty
echo "{ x } { total }"
let colours = ['red', 'green', 'blue']
echo colours[1]
let person = { name: 'Joan', age: 82 }
echo "{ person.name } is { person['age'] }"
```

### versions

Exact output of the adapted example (8 lines). Reference source `docs/methods/semver.md`.

**C#** · `examples/compatibility/original/versions.kscript`

```kscript
// Adapted from docs/methods/semver.md
$current: semver = '1.4.2-beta.1'
echo $current->bump('minor')
echo $current->bump('major')
echo $current->bump('patch')
echo $current->compare('1.4.2')
echo $current->compare('1.3.9')
$installed: semver = '1.4.2'
echo $installed->satisfies('^1.2.0')
echo $installed->satisfies('~1.2')
echo $installed->satisfies('<1.0.0 || 1.x')
```

**Native** · `examples/compatibility/versions.kscript`

```kscript
let current: semver = '1.4.2-beta.1'
echo current->bump('minor')
echo current->bump('major')
echo current->bump('patch')
echo current->compare('1.4.2')
echo current->compare('1.3.9')
let installed: semver = '1.4.2'
echo installed->satisfies('^1.2.0')
echo installed->satisfies('~1.2')
echo installed->satisfies('<1.0.0 || 1.x')
```

### whole-sum

Exact output of the adapted example (1 lines). Reference source `samples/scripts/tests/language/typed-loops.test.kscript`.

**C#** · `examples/compatibility/original/whole-sum.kscript`

```kscript
// Adapted from samples/scripts/tests/language/typed-loops.test.kscript
$big = 9007199254740000
for i in 0..2000 {
  $big += $i
}
echo $big
```

**Native** · `examples/compatibility/whole-sum.kscript`

```kscript
var big = 9007199254740000
for i in 0..2000 {
  big += i
}
echo big
```

### email

Trim the address and print the lowercase domain example.com. Reference source `tests/reference/email.kscript`.

**C#** · `tests/reference/email.kscript`

```kscript
$email: email = ' Joan.Smith@Example.COM '
echo $email.domain
```

**Native** · `examples/email.kscript`

```kscript
let contact: email = " Joan.Smith@Example.COM "
echo contact.domain
```

### integer-math

13 calls including 170! as decimal output. The caller imports a reusable library. Reference source `libraries/integer-math/index.kscript`.

**C#** · `examples/mathlib/reference/main.kscript`

```kscript
import "integer-math/index.kscript" as integers

echo @integers.gcd(b: -84, a: 30)
echo @integers.gcd(0, 0)
echo @integers.gcd(9007199254740991, 0)
echo @integers.gcd(12.9, -18.4)
echo @integers.lcm(-84, 30)
echo @integers.lcm(0, -9)
echo @integers.lcm(9007199254740991, 9007199254740991)
echo @integers.factorial(0)
echo @integers.factorial(5)
echo @integers.factorial(18)
echo @integers.factorial(20)
echo @integers.factorial(21)
echo @integers.factorial(170)
```

**Native** · `examples/mathlib/main.kscript`

```kscript
import "orimovo/integer-math" as integers

echo integers.gcd(b: -84, a: 30)
echo integers.gcd(0, 0)
echo integers.gcd(9007199254740991, 0)
echo integers.gcd(12.9, -18.4)
echo integers.lcm(-84, 30)
echo integers.lcm(0, -9)
echo integers.lcm(9007199254740991, 9007199254740991)
echo integers.factorial(0)
echo integers.factorial(5)
echo integers.factorial(18)

// Switch to decimal text when the result outgrows the numeric type.
echo integers.factorial(20)
echo integers.factorialText(21)
echo integers.factorialText(170)
```

### ping

GET /ping returns pong. HEAD omits the body. POST returns 405. Missing routes return 404. Reference source `docs/http.md`.

**C#** · `examples/compatibility/framework/ping/original/routes.kscript`

```kscript
// From docs/http.md, Basic routing.
import KScript.Http

Routes {
  Get(path: /ping) {
    return 'pong'
  }
}
```

**Native** · `examples/compatibility/framework/ping/native/main.kscript`

```kscript
import "kscript/routes" as api

api {
    get("/ping") { return "pong" }
}
```

### health

GET and HEAD /api/health return JSON metadata, DENY and nosniff. POST returns 405. Missing routes return 404. Only the health route and header policy are extracted. Reference source `samples/http-app/api.kscript`.

**C#** · `examples/compatibility/framework/health/original/api.kscript`

```kscript
// Extracted from samples/http-app/api.kscript. Keep just the health route and its header middleware.
import KScript.Http
import "controllers/people.kscript" as people
import "middleware/security.kscript"

Routes {
  Middleware(use: [secure_headers])

  Get(path: /health, to: @people.health)
}
```

**C#** · `examples/compatibility/framework/health/original/controllers/people.kscript`

```kscript
fn health() => { ok: true }
```

**C#** · `examples/compatibility/framework/health/original/middleware/security.kscript`

```kscript
import KScript.Http

/// Adds headers that stop other sites framing these pages or browsers guessing
/// content types.
fn secure_headers(request: map, next: fn) {
  return $next($request)->with(headers: {
    'X-Frame-Options': 'DENY',
    'X-Content-Type-Options': 'nosniff',
  })
}
```

**Native** · `examples/compatibility/framework/health/native/main.kscript`

```kscript
import "kscript/http" as http
import "kscript/router" as router
import "kscript/web" as web

let routes = router.table([
    web.route(http.Method.GET, "/api/health", "health")
])
let request = http.receive()
let context = web.dispatch(routes, request)
// The HTTP adapter sets X-Frame-Options and X-Content-Type-Options.
let reply = context->json('{"ok":true}')
if not http.respond(request, reply.status, reply.body, reply.contentType, reply.allow) => throw Network "Failed to send response"
```

### markdown

Escape raw script markup and render a bold label and HTTPS link. Reference source `samples/scripts/tests/language/safe-markdown.test.kscript`.

**C#** · `examples/compatibility/framework/markdown/original/main.kscript`

```kscript
// Adapted from samples/scripts/tests/language/safe-markdown.test.kscript
import KScript.Markdown

echo @markdown('Nice post <script>steal()</script>').html->trim()
echo @markdown('**Bold** and [docs](https://example.com/docs)').html->trim()
```

**Native** · `examples/compatibility/framework/markdown/native/main.kscript`

```kscript
import "kscript/markdown" as markdown

echo markdown.render('Nice post <script>steal()</script>')
echo markdown.render('**Bold** and [docs](https://example.com/docs)')
```


## Pinned sample scripts without an extract (564)

- `samples/auth-app/_components/account-details.kscript`
- `samples/auth-app/_components/api-tokens.kscript`
- `samples/auth-app/_components/forgot-password-form.kscript`
- `samples/auth-app/_components/passkey-list.kscript`
- `samples/auth-app/_components/profile-editor.kscript`
- `samples/auth-app/_components/reset-password-form.kscript`
- `samples/auth-app/_components/sign-in-form.kscript`
- `samples/auth-app/_components/sign-up-form.kscript`
- `samples/auth-app/_components/status-message.kscript`
- `samples/auth-app/controllers/accounts.kscript`
- `samples/auth-app/controllers/notes.kscript`
- `samples/auth-app/database/migrations/2026_11_22_185206_create_profiles.kscript`
- `samples/auth-app/database/migrations/2026_11_27_174401_create_notes.kscript`
- `samples/auth-app/database/migrations/2026_11_28_102922_ownable_relations.kscript`
- `samples/auth-app/models/guest.kscript`
- `samples/auth-app/models/note.kscript`
- `samples/auth-app/models/profile.kscript`
- `samples/auth-app/models/user.kscript`
- `samples/auth-app/requests/sign-up.kscript`
- `samples/auth-app/routes/api.kscript`
- `samples/auth-app/routes/web.kscript`
- `samples/auth-app/tests/notes.test.kscript`
- `samples/auth-app/tests/pages.test.kscript`
- `samples/chat/controllers/chat.kscript`
- `samples/chat/controllers/echo.kscript`
- `samples/chat/middleware/invited.kscript`
- `samples/chat/routes.kscript`
- `samples/chat/tests/chat.test.kscript`
- `samples/chat/types/reaction.kscript`
- `samples/components/_components/recipe-card.kscript`
- `samples/components/book.kscript`
- `samples/components/desktop.kscript`
- `samples/components/lib/recipes.kscript`
- `samples/components/print.kscript`
- `samples/components/tests/recipe-card.test.kscript`
- `samples/data/database/migrations/2026_11_22_114149_create_shop.kscript`
- `samples/data/database/seeders/products.kscript`
- `samples/data/models/order.kscript`
- `samples/data/models/product.kscript`
- `samples/data/models/stocked.kscript`
- `samples/data/shop.kscript`
- `samples/data/tests/product.test.kscript`
- `samples/data/types/order-status.kscript`
- `samples/documents/invoice.kscript`
- `samples/documents/letter.kscript`
- `samples/documents/paper.kscript`
- `samples/documents/report.kscript`
- `samples/http-app/requests/new-person.kscript`
- `samples/http-app/requests/people-query.kscript`
- `samples/http-app/routes.kscript`
- `samples/http-app/types/person.kscript`
- `samples/life-lab/components/stat.kscript`
- `samples/life-lab/desktop.kscript`
- `samples/life-lab/lib/life.kscript`
- `samples/life-lab/life.kscript`
- `samples/life-lab/tests/life.test.kscript`
- `samples/programs/calculator/evaluator.kscript`
- `samples/programs/calculator/main.kscript`
- `samples/programs/calculator/parser.kscript`
- `samples/programs/calculator/types/node-kind.kscript`
- `samples/programs/calculator/types/node.kscript`
- `samples/programs/diff/distance.kscript`
- `samples/programs/diff/lines.kscript`
- `samples/programs/diff/main.kscript`
- `samples/programs/diff/packing.kscript`
- `samples/programs/diff/types/change-kind.kscript`
- `samples/programs/diff/types/change.kscript`
- `samples/programs/diff/types/parcel.kscript`
- `samples/programs/ledger/ledger.kscript`
- `samples/programs/ledger/main.kscript`
- `samples/programs/ledger/types/category.kscript`
- `samples/programs/ledger/types/payment.kscript`
- `samples/programs/ledger/types/summary.kscript`
- `samples/programs/library/desk.kscript`
- `samples/programs/library/main.kscript`
- `samples/programs/library/types/genre.kscript`
- `samples/programs/models/author.kscript`
- `samples/programs/models/book.kscript`
- `samples/programs/models/loan.kscript`
- `samples/programs/natives/cell.kscript`
- `samples/programs/natives/copy-cell.kscript`
- `samples/programs/natives/mark-token.kscript`
- `samples/programs/natives/name-token.kscript`
- `samples/programs/natives/number-cell.kscript`
- `samples/programs/natives/number-token.kscript`
- `samples/programs/natives/operator-token.kscript`
- `samples/programs/natives/range-cell.kscript`
- `samples/programs/natives/sum-cell.kscript`
- `samples/programs/natives/token.kscript`
- `samples/programs/pathfinder/main.kscript`
- `samples/programs/pathfinder/search.kscript`
- `samples/programs/pathfinder/types/heap.kscript`
- `samples/programs/pathfinder/types/terrain.kscript`
- `samples/programs/planner/main.kscript`
- `samples/programs/planner/order.kscript`
- `samples/programs/planner/types/groups.kscript`
- `samples/programs/planner/types/step.kscript`
- `samples/programs/routes/main.kscript`
- `samples/programs/routes/network.kscript`
- `samples/programs/routes/rounds.kscript`
- `samples/programs/routes/types/drop.kscript`
- `samples/programs/routes/types/road.kscript`
- `samples/programs/routes/types/stop.kscript`
- `samples/programs/spreadsheet/main.kscript`
- `samples/programs/spreadsheet/sheet.kscript`
- `samples/programs/spreadsheet/types/address.kscript`
- `samples/programs/spreadsheet/types/tally.kscript`
- `samples/programs/sudoku/main.kscript`
- `samples/programs/sudoku/reader.kscript`
- `samples/programs/sudoku/solver.kscript`
- `samples/programs/sudoku/types/board.kscript`
- `samples/programs/sudoku/types/solution.kscript`
- `samples/programs/tests/calculator.test.kscript`
- `samples/programs/tests/diff.test.kscript`
- `samples/programs/tests/ledger.test.kscript`
- `samples/programs/tests/library.test.kscript`
- `samples/programs/tests/pathfinder.test.kscript`
- `samples/programs/tests/planner.test.kscript`
- `samples/programs/tests/routes.test.kscript`
- `samples/programs/tests/spreadsheet.test.kscript`
- `samples/programs/tests/sudoku.test.kscript`
- `samples/programs/tests/warehouse.test.kscript`
- `samples/programs/warehouse/main.kscript`
- `samples/programs/warehouse/types/floor.kscript`
- `samples/programs/warehouse/types/heading.kscript`
- `samples/programs/warehouse/types/move.kscript`
- `samples/programs/warehouse/types/point.kscript`
- `samples/programs/warehouse/types/robot.kscript`
- `samples/queue-app/jobs/orders.kscript`
- `samples/queue-app/jobs/send-welcome.kscript`
- `samples/queue-app/signup.kscript`
- `samples/queue-app/tests/jobs.test.kscript`
- `samples/scripts/counter.kscript`
- `samples/scripts/errors.kscript`
- `samples/scripts/errors/order-not-found.kscript`
- `samples/scripts/errors/out-of-stock.kscript`
- `samples/scripts/imports.kscript`
- `samples/scripts/lib/awards.kscript`
- `samples/scripts/lib/bookmarks.kscript`
- `samples/scripts/lib/limits.kscript`
- `samples/scripts/lib/strings.kscript`
- `samples/scripts/move-files.kscript`
- `samples/scripts/natives/any-reply.kscript`
- `samples/scripts/natives/backspace-entry.kscript`
- `samples/scripts/natives/division-entry.kscript`
- `samples/scripts/natives/long-tile.kscript`
- `samples/scripts/natives/microwave-button.kscript`
- `samples/scripts/natives/multiplier-entry.kscript`
- `samples/scripts/natives/number-entry.kscript`
- `samples/scripts/natives/number-setting.kscript`
- `samples/scripts/natives/replacement-entry.kscript`
- `samples/scripts/natives/reply.kscript`
- `samples/scripts/natives/setting.kscript`
- `samples/scripts/natives/short-reply.kscript`
- `samples/scripts/natives/square-tile.kscript`
- `samples/scripts/natives/tile.kscript`
- `samples/scripts/oldest.kscript`
- `samples/scripts/repos.kscript`
- `samples/scripts/tests/highlight.test.kscript`
- `samples/scripts/tests/language/block-functions.test.kscript`
- `samples/scripts/tests/language/boolean-negation.test.kscript`
- `samples/scripts/tests/language/builtin-api.test.kscript`
- `samples/scripts/tests/language/calendar-helpers.test.kscript`
- `samples/scripts/tests/language/call-binding.test.kscript`
- `samples/scripts/tests/language/catch-propagation.test.kscript`
- `samples/scripts/tests/language/checkout-workflow.test.kscript`
- `samples/scripts/tests/language/collections.test.kscript`
- `samples/scripts/tests/language/computed-keys.test.kscript`
- `samples/scripts/tests/language/computed-values.test.kscript`
- `samples/scripts/tests/language/convert.test.kscript`
- `samples/scripts/tests/language/csv-values.test.kscript`
- `samples/scripts/tests/language/dates-and-durations.test.kscript`
- `samples/scripts/tests/language/declaration-blocks.test.kscript`
- `samples/scripts/tests/language/declaration-catches.test.kscript`
- `samples/scripts/tests/language/dispatch-workflow.test.kscript`
- `samples/scripts/tests/language/documented-constants.test.kscript`
- `samples/scripts/tests/language/dynamic-dispatch.test.kscript`
- `samples/scripts/tests/language/entry-function.test.kscript`
- `samples/scripts/tests/language/entry/greet.kscript`
- `samples/scripts/tests/language/entry/no-parameters.kscript`
- `samples/scripts/tests/language/entry/renamed/start.kscript`
- `samples/scripts/tests/language/entry/tools.kscript`
- `samples/scripts/tests/language/entry/uses-tools.kscript`
- `samples/scripts/tests/language/enum-words-and-fields.test.kscript`
- `samples/scripts/tests/language/enums-and-flags.test.kscript`
- `samples/scripts/tests/language/error-fields.test.kscript`
- `samples/scripts/tests/language/errors-and-imports.test.kscript`
- `samples/scripts/tests/language/errors/too-long.kscript`
- `samples/scripts/tests/language/extension-methods.test.kscript`
- `samples/scripts/tests/language/extensions/calendar.kscript`
- `samples/scripts/tests/language/fast-calls.test.kscript`
- `samples/scripts/tests/language/fast-numbers.test.kscript`
- `samples/scripts/tests/language/fast-record-reads.test.kscript`
- `samples/scripts/tests/language/file-paths.test.kscript`
- `samples/scripts/tests/language/functions.test.kscript`
- `samples/scripts/tests/language/graphs.test.kscript`
- `samples/scripts/tests/language/grid-cells.test.kscript`
- `samples/scripts/tests/language/grid-shapes.test.kscript`
- `samples/scripts/tests/language/guarded-errors.test.kscript`
- `samples/scripts/tests/language/guards-and-inline-catch.test.kscript`
- `samples/scripts/tests/language/imported-records.test.kscript`
- `samples/scripts/tests/language/inventory-catch-filters.test.kscript`
- `samples/scripts/tests/language/iteration-boundaries.test.kscript`
- `samples/scripts/tests/language/joined-types.test.kscript`
- `samples/scripts/tests/language/keyword-enum-values.test.kscript`
- `samples/scripts/tests/language/lazy-sequences.test.kscript`
- `samples/scripts/tests/language/license-issuer-guards.test.kscript`
- `samples/scripts/tests/language/list-transformations.test.kscript`
- `samples/scripts/tests/language/logging-levels.test.kscript`
- `samples/scripts/tests/language/mail-routing.test.kscript`
- `samples/scripts/tests/language/manifest-error-recovery.test.kscript`
- `samples/scripts/tests/language/masks.test.kscript`
- `samples/scripts/tests/language/methods-through-imports.test.kscript`
- `samples/scripts/tests/language/money-arithmetic.test.kscript`
- `samples/scripts/tests/language/money-conversion.test.kscript`
- `samples/scripts/tests/language/money-settings.test.kscript`
- `samples/scripts/tests/language/nested-strings.test.kscript`
- `samples/scripts/tests/language/normalizers.test.kscript`
- `samples/scripts/tests/language/one-line-fields.test.kscript`
- `samples/scripts/tests/language/one-line-if.test.kscript`
- `samples/scripts/tests/language/parsed-records.test.kscript`
- `samples/scripts/tests/language/pattern-groups.test.kscript`
- `samples/scripts/tests/language/pattern-literals.test.kscript`
- `samples/scripts/tests/language/piped-callbacks.test.kscript`
- `samples/scripts/tests/language/record-methods.test.kscript`
- `samples/scripts/tests/language/records.test.kscript`
- `samples/scripts/tests/language/refined-string-values.test.kscript`
- `samples/scripts/tests/language/regex-transformations.test.kscript`
- `samples/scripts/tests/language/reservation-cleanup.test.kscript`
- `samples/scripts/tests/language/retention-periods.test.kscript`
- `samples/scripts/tests/language/review-scores.test.kscript`
- `samples/scripts/tests/language/rule-constants.test.kscript`
- `samples/scripts/tests/language/safe-calls.test.kscript`
- `samples/scripts/tests/language/sets.test.kscript`
- `samples/scripts/tests/language/signing-keys.test.kscript`
- `samples/scripts/tests/language/size-limits.test.kscript`
- `samples/scripts/tests/language/string-blocks.test.kscript`
- `samples/scripts/tests/language/test-checks-and-fakes.test.kscript`
- `samples/scripts/tests/language/throw-values.test.kscript`
- `samples/scripts/tests/language/trailing-commas.test.kscript`
- `samples/scripts/tests/language/type-factories.test.kscript`
- `samples/scripts/tests/language/type-neighbours.test.kscript`
- `samples/scripts/tests/language/type-operators.test.kscript`
- `samples/scripts/tests/language/typed-key-records.test.kscript`
- `samples/scripts/tests/language/types/account.kscript`
- `samples/scripts/tests/language/types/big-multiplier.kscript`
- `samples/scripts/tests/language/types/block.kscript`
- `samples/scripts/tests/language/types/board.kscript`
- `samples/scripts/tests/language/types/checker.kscript`
- `samples/scripts/tests/language/types/directory.kscript`
- `samples/scripts/tests/language/types/dispatch-policy.kscript`
- `samples/scripts/tests/language/types/dispatch-team.kscript`
- `samples/scripts/tests/language/types/dispatch-ticket.kscript`
- `samples/scripts/tests/language/types/ell.kscript`
- `samples/scripts/tests/language/types/entry.kscript`
- `samples/scripts/tests/language/types/fork.kscript`
- `samples/scripts/tests/language/types/gap.kscript`
- `samples/scripts/tests/language/types/instructions.kscript`
- `samples/scripts/tests/language/types/key-batch.kscript`
- `samples/scripts/tests/language/types/line-values.kscript`
- `samples/scripts/tests/language/types/login-name.kscript`
- `samples/scripts/tests/language/types/mirror.kscript`
- `samples/scripts/tests/language/types/move.kscript`
- `samples/scripts/tests/language/types/multiplier-entry.kscript`
- `samples/scripts/tests/language/types/name-line.kscript`
- `samples/scripts/tests/language/types/node-kind.kscript`
- `samples/scripts/tests/language/types/node.kscript`
- `samples/scripts/tests/language/types/office.kscript`
- `samples/scripts/tests/language/types/part-number.kscript`
- `samples/scripts/tests/language/types/person-name.kscript`
- `samples/scripts/tests/language/types/plain-shape.kscript`
- `samples/scripts/tests/language/types/point.kscript`
- `samples/scripts/tests/language/types/prefixed-key.kscript`
- `samples/scripts/tests/language/types/quiet-pair.kscript`
- `samples/scripts/tests/language/types/review-score.kscript`
- `samples/scripts/tests/language/types/road.kscript`
- `samples/scripts/tests/language/types/rule.kscript`
- `samples/scripts/tests/language/types/seat-allocation.kscript`
- `samples/scripts/tests/language/types/shirt-size.kscript`
- `samples/scripts/tests/language/types/shouted.kscript`
- `samples/scripts/tests/language/types/staff.kscript`
- `samples/scripts/tests/language/types/status-reader.kscript`
- `samples/scripts/tests/language/types/step.kscript`
- `samples/scripts/tests/language/types/stripe.kscript`
- `samples/scripts/tests/language/types/team-address.kscript`
- `samples/scripts/tests/language/types/timer-step.kscript`
- `samples/scripts/tests/language/types/tree.kscript`
- `samples/scripts/tests/language/types/triangle.kscript`
- `samples/scripts/tests/language/types/work-order.kscript`
- `samples/scripts/tests/language/value-copies.test.kscript`
- `samples/scripts/tests/language/variables-and-functions.test.kscript`
- `samples/scripts/tests/language/variables.test.kscript`
- `samples/scripts/tests/language/whole-numbers.test.kscript`
- `samples/scripts/tests/mistakes/argument-kinds.test.kscript`
- `samples/scripts/tests/mistakes/convert.test.kscript`
- `samples/scripts/tests/mistakes/csv-values.test.kscript`
- `samples/scripts/tests/mistakes/grid-shapes.test.kscript`
- `samples/scripts/tests/mistakes/sad-path.test.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/arith-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/assign-typed-var.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/bad-word-value.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/builtin-too-few.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/builtin-too-many.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/call-variable-not-fn.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/callback-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/count-as-command.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/divide-by-zero.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/email-invalid.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/empty-block-fn.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/field-on-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/field-typo-map.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/field-unknown-record.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/flag-map.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/flag-on-non-bool.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/index-on-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/lambda-call-method-too-many.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/lambda-too-many.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/list-plus-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/map-on-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/method-on-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/missing-return.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/named-twice.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/null-field.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/null-method.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/null-to-fn-param.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/one-of-both.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/one-of-neither.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/positional-and-named-same.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/range-rule.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/reassign-typed-var-list.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/reassign-typed-var.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/record-missing-field.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/record-unknown-named.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/record-wrong-field-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/repeat-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/return-type-block.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/return-type-mismatch.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/set-unknown-field.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/string-min.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/too-few-args.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/too-many-args.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/unknown-command.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/unknown-method-list.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/unknown-method.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/unknown-named-arg-builtin.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/unknown-named-arg.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/wrong-type-arg.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/wrong-type-int.kscript`
- `samples/scripts/tests/mistakes/sad-path/calls/wrong-type-list.kscript`
- `samples/scripts/tests/mistakes/sad-path/dot-members/in-loop-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/dot-members/in-method-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/dot-members/outside-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/dot-members/set-in-method-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/durations/bare-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/durations/date-minus-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/durations/date-plus-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/durations/quoted.kscript`
- `samples/scripts/tests/mistakes/sad-path/durations/unknown-unit.kscript`
- `samples/scripts/tests/mistakes/sad-path/elements/no-content.kscript`
- `samples/scripts/tests/mistakes/sad-path/entry/main-called-at-top.kscript`
- `samples/scripts/tests/mistakes/sad-path/entry/main-two-parameters.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/arg-bad-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/assign-enum-var.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/compare-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/default-bad.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/dot-no-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/dot-wrong-value.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/empty.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/field-default-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/match-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/enums/unknown-member.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/catch-without-try.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/err-field-typo.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/error-decl-dup-field.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/finally-alone.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/renamed.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/throw-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/try-no-catch.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/unhandled.kscript`
- `samples/scripts/tests/mistakes/sad-path/errors/unknown-error-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/factory-calls-itself.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/factory-dot-value.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/factory-gives-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/factory-not-a-child.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/factory-on-record.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/factory-two-parameters.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/signature-not-written.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/signature-without-factory.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/signature-wrong-return.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/try-each-empty.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/try-each-fallback-not-last.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/try-each-missing-pipe.kscript`
- `samples/scripts/tests/mistakes/sad-path/factories/variants-retired.kscript`
- `samples/scripts/tests/mistakes/sad-path/flags/bool-param-number.kscript`
- `samples/scripts/tests/mistakes/sad-path/flags/bool-param-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/flags/flag-twice.kscript`
- `samples/scripts/tests/mistakes/sad-path/flags/flag-unknown-word.kscript`
- `samples/scripts/tests/mistakes/sad-path/flags/not-on-non-flag.kscript`
- `samples/scripts/tests/mistakes/sad-path/flags/old-method-family.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-alias-missing-member.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-cycle-a.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-cycle-b.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-file-not-found.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-lib.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-missing-import.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-twice.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-unknown-package.kscript`
- `samples/scripts/tests/mistakes/sad-path/imports/im-unused.kscript`
- `samples/scripts/tests/mistakes/sad-path/lists/string-list.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/assign-const.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/block-var-leaks.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/const-plus-equals.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/deprecated.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/doc-param.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/duplicate-enum-value.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/duplicate-field.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/duplicate-fn.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/duplicate-param.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/duplicate-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/field-and-method.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/loop-var-after-loop.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/param-typo.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/pascal-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/plus-equals-undeclared.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/snake-case-fn.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/undefined-fn.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/undefined-var.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/used-before-declared.kscript`
- `samples/scripts/tests/mistakes/sad-path/names/var-out-of-scope.kscript`
- `samples/scripts/tests/mistakes/sad-path/neighbours/in-loop.kscript`
- `samples/scripts/tests/mistakes/sad-path/neighbours/made-alone.kscript`
- `samples/scripts/tests/mistakes/sad-path/neighbours/other-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/neighbours/outside-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/statements/break-with-body.kscript`
- `samples/scripts/tests/mistakes/sad-path/statements/dropped-graph-result.kscript`
- `samples/scripts/tests/mistakes/sad-path/statements/extend-non-fn.kscript`
- `samples/scripts/tests/mistakes/sad-path/statements/extend-unknown-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/statements/planned-feature.kscript`
- `samples/scripts/tests/mistakes/sad-path/statements/retired-command.kscript`
- `samples/scripts/tests/mistakes/sad-path/statements/unknown-stmt-arg.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/ampamp.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/arrow-before-block.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/arrow-no-method.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/assign-in-if.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/assign-no-dollar.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/bare-word.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/break-outside-loop.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/call-double-comma.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/catch-comma.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/comment-division.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/continue-outside-loop.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/double-comma.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/double-operator.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/elif-without-if.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/else-alone.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/elseif.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/empty-interp.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/extra-close-brace.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/flag-true.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/fn-no-body.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/fn-no-name.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/fn-printed.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/for-missing-in.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/for-missing-source.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/foreach.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/function-keyword.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/identifier-starting-digit.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/if-missing-arrow.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/if-no-cond.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/if-then.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/key-equals-arg.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/lambda-no-body.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/leading-comma.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/let.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/match-arm-no-arrow.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/match-no-arms.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/member-trailing-dot.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/method-no-parens.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/missing-colon-map.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/missing-comma-list.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/needless-double.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/number-two-dots.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/param-with-dollar.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/pipepipe.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/plusplus.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/power-negative.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/print.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/return-outside-fn.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/single-quote-var.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/switch.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/trailing-comma.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/trailing-operator.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/triple-equals-assign.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/two-statements.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unbraced-interp.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-block.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-comment.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-interp.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-list.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-map.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-paren.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-single.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/unclosed-string.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/useless-expr.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/var.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/while-no-cond.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/wrap-mod.kscript`
- `samples/scripts/tests/mistakes/sad-path/syntax/yes-no.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/as-unknown-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/convert-unknown-format.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/dollar-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/extends-missing-method.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/extends-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/extends-wrong-sig.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/extra-error-option.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/field-type-lowercase-typo.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/fields-typo.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/new-method.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/optional-on-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/private-access.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/rule-const-not-pattern.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/rule-const-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/rule-const-variable.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/rule-unknown.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/two-types-file.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/union-wrong.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/unknown-field-type.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/unknown-type-param.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/value-callback-two-params.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/value-on-record.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/value-pattern-still-checks.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/value-text-method.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/value-twice.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/value-typed-param-takes-text.kscript`
- `samples/scripts/tests/mistakes/sad-path/types/word-union-typo.kscript`
- `samples/scripts/tests/mistakes/text-arguments.test.kscript`
- `samples/scripts/tests/mistakes/trailing-commas-wrapped.kscript`
- `samples/scripts/tests/mistakes/trailing-commas.kscript`
- `samples/scripts/tests/performance/cache.test.kscript`
- `samples/scripts/tests/performance/errors/too-big.kscript`
- `samples/scripts/tests/performance/graphs.test.kscript`
- `samples/scripts/tests/performance/syntax.test.kscript`
- `samples/scripts/tests/performance/types/box.kscript`
- `samples/scripts/tests/random-bytes.test.kscript`
- `samples/scripts/tests/run/setup-handle.test.kscript`
- `samples/scripts/tests/scripts.test.kscript`
- `samples/scripts/tests/strings.test.kscript`
- `samples/scripts/tests/types.test.kscript`
- `samples/scripts/types/bookmark.kscript`
- `samples/scripts/types/link.kscript`
- `samples/scripts/types/medal.kscript`
- `samples/scripts/types/owner.kscript`
- `samples/scripts/types/repo.kscript`
- `samples/scripts/types/visibility.kscript`
- `samples/search/catalogue.kscript`
- `samples/search/database/migrations/2026_12_10_011517_create_books.kscript`
- `samples/search/models/book.kscript`
- `samples/search/tests/book.test.kscript`
- `samples/storage/notes.kscript`
- `samples/task-board/_components/finished-count.kscript`
- `samples/task-board/_components/task-board.kscript`
- `samples/task-board/tests/board.test.kscript`
- `samples/types/accounts.kscript`
- `samples/types/dimensions.kscript`