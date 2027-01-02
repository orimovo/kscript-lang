//! A bare call that gives back its receiver's type updates its `var`, on every
//! backend, and is refused where nothing can keep the result.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Script(PathBuf);
impl Script {
    fn new(source: &str) -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ks-bare-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.test.kscript"), source).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, source: &str) -> &Self {
        fs::write(self.0.join(name), source).unwrap();
        self
    }
    fn cli(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
    /// The first diagnostic, and the source it points at.
    fn fails(&self, command: &str) -> (Value, String) {
        let out = self.cli(&[command, "main.test.kscript"]);
        assert!(!out.status.success(), "{out:?}");
        let text = if out.stdout.is_empty() {
            out.stderr
        } else {
            out.stdout
        };
        let v: Value = serde_json::from_slice(&text).unwrap();
        let error = v["diagnostics"][0].clone();
        let source = fs::read_to_string(self.0.join("main.test.kscript")).unwrap();
        let at = |key: &str| error[key].as_u64().unwrap() as usize;
        let shown = source[at("start")..at("end")].to_owned();
        (error, shown)
    }
    fn stops(&self, code: &str) {
        let (error, _) = self.fails("run");
        assert_eq!(error["code"], code, "{error}");
    }
    fn passes(&self) {
        let vm = self.cli(&["run", "main.test.kscript"]);
        assert!(vm.status.success(), "{vm:?}");
        let mut modes = vec!["--native"];
        if cfg!(feature = "fast-build") {
            modes.push("--fast");
        }
        for mode in modes {
            let app = format!("app{mode}{}", std::env::consts::EXE_SUFFIX);
            let built = self.cli(&["build", "main.test.kscript", "--out", &app, mode]);
            assert!(built.status.success(), "{mode} {built:?}");
            let ran = Command::new(self.0.join(&app)).output().unwrap();
            assert!(ran.status.success(), "{mode} {ran:?}");
            assert_eq!(String::from_utf8_lossy(&ran.stdout).trim_end(), "ok");
        }
    }
}
impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn passes(source: &str) {
    Script::new(&format!("{source}\necho 'ok'\n")).passes();
}
fn fails(source: &str, code: &str) -> (Value, String) {
    let found = Script::new(source).fails("check");
    assert_eq!(found.0["code"], code, "{source}\n{}", found.0);
    found
}

#[test]
fn every_updating_method_matches_its_assignment() {
    // Each line runs once alone and once written out. Both must agree.
    let mut source = String::new();
    for (start, calls) in [
        (
            "[3, 1, 2, 1]",
            &[
                "push(9)",
                "push(8, 9)",
                "prepend(0)",
                "insert(1, 7)",
                "remove(1)",
                "removeAt(0)",
                "replaceAt(0, 5)",
                "take(2)",
                "skip(1)",
                "slice(1)",
                "slice(1, 2)",
                "reverse()",
                "rotate(1)",
                "sortBy(fn(x) => x)",
                "sortBy(fn(x) => x, descending)",
                "filter(fn(x) => x > 1)",
                "unique()",
                "common()",
                "common(1)",
                "difference([1])",
                "intersect([1])",
                "union([4])",
            ][..],
        ),
        (
            "{a: 1, b: 2}",
            &["set('c', 3)", "remove('a')", "merge({b: 5, d: 6})"][..],
        ),
    ] {
        for call in calls {
            source += &format!(
                "if true {{\n  var x = {start}\n  let old = x\n  x->{call}\n  assert(x == old->{call} and x != old and old == {start})\n}}\n"
            );
        }
    }
    passes(&source);
}

#[test]
fn paths_copies_and_order_follow_the_assignment() {
    passes(
        r#"
var rows: list<list<int>> = [[1], [2]]
let copy = rows
var calls: list<string> = []
let grow = fn(): int {
  calls->push('key')
  rows->push([9])
  return rows.length - 1
}
let item = fn(): int {
  calls->push('item')
  return 7
}
// The key runs once and before the receiver is read, so it sees the new row.
rows[grow()]->push(item())
assert(rows == [[1], [2], [9, 7]] and calls == ['key', 'item'])
assert(copy == [[1], [2]])
var i = 0
let step = fn(): int {
  i += 1
  return i
}
// A later key cannot change an earlier one.
var deep: list<list<list<int>>> = [[[0], [1]], [[2], [3]]]
deep[i][step()]->push(5)
assert(deep == [[[0], [1, 5]], [[2], [3]]])
var words = 'a -b '->split('-')
words[1]->trim()
assert(words == ['a ', 'b'])
var own = [1]
own->push(own)
assert(own == [1, [1]])
"#,
    );
}

#[test]
fn text_and_number_methods_update_too() {
    passes(
        r#"
var line = ' a '
line->trim()
line->upper()
var n = -4
n->abs()
var held = 5s
// A result of another type leaves the receiver alone.
line->isBlank()
n->toString()
assert(line == 'A' and n == 4 and held == 5s)
fn tidy(raw: string?): string {
  var text = raw
  if text == null { return '' }
  text->trim()
  text->upper()
  return text
}
assert(tidy(' q ') == 'Q' and tidy(null) == '')
"#,
    );
}

#[test]
fn local_functions_loops_and_narrowing_keep_working() {
    passes(
        r#"
fn collect(from: list<int>): list<int> {
  var out: list<int> = []
  for n in from {
    if n > 1 { out->push(n) }
  }
  return out
}
assert(collect([1, 2, 3]) == [2, 3])
fn maybe(xs: list?): list {
  var held = xs
  if held == null { return [] }
  for n in 0..3 {
    held->push(n)
  }
  while held.length < 5 {
    held->push(0)
    held->push(0)
  }
  return held
}
assert(maybe(null) == [] and maybe([]) == [0, 1, 2, 0, 0])
var seen = []
let same = [1, 2]->map(fn(v: int) {
  seen->push(v)
  return v
})
assert(seen == same)
// A callback in the arguments has bare calls of its own.
var outer = [[1]]
outer->push([2]->map(fn(v) {
  seen->push(v)
  return v
}))
assert(outer == [[1], [2]] and seen == [1, 2, 2])
let total = parallel {
  a: collect([5]),
  b: collect([6])
}
assert(total.a == [5] and total.b == [6])
"#,
    );
}

/// A library whose verbs return a new page, as `kscript/web` does.
const PAGES: &str = "export struct Page { allowed: bool, headers: map }
export fn page(): Page => Page(allowed: true, headers: {})
export fn authorize(self: Page, permitted: bool): Page => Page(allowed: self.allowed and permitted, headers: self.headers)
export fn through(self: Page, guard: function): Page => Page(allowed: self.allowed, headers: self.headers)
export fn withHeader(self: Page, name: string, value: string): Page => Page(allowed: self.allowed, headers: self.headers->set(name, value))
export fn note(self: Page) { let seen = self.allowed }
export fn untyped(self: Page) => self
export fn size(self: Page): int => self.headers.length
export fn next(self: Page): Page? => null
export fn sizes(self: list<string>): list<int> => []
";

fn paged(body: &str) -> Script {
    let script = Script::new(&format!("import './pages.kscript' as pages\n{body}\n"));
    script.file("pages.kscript", PAGES);
    script
}

#[test]
fn own_and_library_methods_update_their_var() {
    paged(
        r#"
struct Box {
  n: int
  fn add(by: int): Box => Box(n: this.n + by)
}
var box = Box(n: 1)
box->add(5)
assert(box.n == 6)
var page = pages.page()
let before = page
page->withHeader('a', 'b')
page->authorize(false)
page->withHeader('c', 'd')
assert(not page.allowed and page.headers == { a: 'b', c: 'd' })
var armed = pages.page()
match 1 { 1 => armed->authorize(false), any => armed->withHeader('a', 'b') }
match 2 { 1 => armed->authorize(true), any => armed->withHeader('e', 'f') }
assert(not armed.allowed and armed.headers == { e: 'f' })
assert(before.allowed and before.headers == {})
// Nothing to store: no result, or another type.
before->note()
before->size()
echo 'ok'
"#,
    )
    .passes();
}

#[test]
fn a_dropped_security_verb_never_passes_silently() {
    for call in [
        "authorize(false)",
        "through(fn() => true)",
        "withHeader('a', 'b')",
    ] {
        for body in [
            format!("let page = pages.page()\npage->{call}"),
            format!(
                "fn show(page: pages.Page): bool {{\n  page->{call}\n  return page.allowed\n}}\necho show(pages.page())"
            ),
            format!("pages.page()->{call}"),
            format!(
                "var page = pages.page()\nlet later = [fn(): int {{\n  page->{call}\n  return 1\n}}]"
            ),
            format!("var page = pages.page()\npage->{call}->{call}"),
        ] {
            let (error, _) = paged(&body).fails("check");
            assert_eq!(error["code"], "KS_IMMUTABLE", "{body}\n{error}");
        }
        for body in [
            format!("var page = pages.page()\ntrue ? page->{call} : page->{call}"),
            format!("var held = {{ page: pages.page() }}\nheld.page->{call}"),
        ] {
            let (error, _) = paged(&body).fails("check");
            assert_eq!(error["code"], "KS_UNUSED_RESULT", "{body}\n{error}");
        }
    }
}

#[test]
fn a_result_nothing_can_keep_is_refused() {
    for source in [
        "let xs = [1]\nxs->push(2)",
        "let text = ' a'\ntext->trim()",
        "let rows: list<list<int>> = [[1]]\nrows[0]->reverse()",
        "fn f(xs: list) {\n  xs->push(1)\n}\nf([1])",
        "for text in 'a b'->split(' ') { text->trim() }",
        "[1]->push(2)",
        "fn make(): list => [1]\nmake()->push(2)",
        "var xs = [1]\nxs->push(2)->push(3)",
        "var xs = [1]\nxs->map(fn(x) => x)->push(3)",
        "var xs = [1]\nlet put = fn(): int {\n  xs->push(2)\n  return 0\n}\nlet held = [put]",
        "const XS = [1]\nXS->push(2)",
        "struct Box {\n  n: int\n  fn add(): Box => Box(n: this.n + 1)\n}\nlet box = Box(n: 1)\nbox->add()",
    ] {
        let (error, _) = fails(source, "KS_IMMUTABLE");
        assert!(error["method"].is_string(), "{source}\n{error}");
    }
    for source in [
        // Other items, so not a new version of the receiver.
        "var xs = [1]\nxs->map(fn(x) => 'a')",
        "var xs = [[1]]\nxs->flatten()",
        "var xs = [1]\nxs->chunk(1)",
        // Nothing says what an untyped value is.
        "var data = '[1]'->parseJson()\ndata->push(2)",
        "var tree = { nodes: [1] }\ntree.nodes->push(2)",
        "var rows = [[1]]\nrows[0]->push(2)",
        "fn f(x: any) {\n  x->trim()\n}\nf('a')",
        // No place of its own.
        "var xs = [1]\nmatch 1 { 1 => true ? xs->push(2) : xs, any => xs }",
        // A function changes nothing by itself.
        "fn twice(n: int): int => n * 2\ntwice(2)",
        "fn more(xs: list<int>): list<int> => xs->push(1)\nvar xs = [1]\nmore(xs)",
        "fn same<T>(value: T): T => value\nsame(1)",
        "let twice = fn(n: int): int => n * 2\ntwice(2)",
    ] {
        fails(source, "KS_UNUSED_RESULT");
    }
    for body in [
        "var page = pages.page()\npage->untyped()",
        "var page = pages.page()\npage->next()",
        "var names = 'a b'->split(' ')\nnames->sizes()",
    ] {
        let (error, _) = paged(body).fails("check");
        assert_eq!(error["code"], "KS_UNUSED_RESULT", "{body}\n{error}");
    }
    // Functions that give back something else, or say so, may be called.
    passes(
        "fn log(n: int) { let seen = n }\nfn label(n: int): string => 'a'\nfn twice(n: int): int => n * 2\nlog(1)\nlabel(1)\nlet _ = twice(1)",
    );
}

/// The changed value comes back as a type that can stand for the receiver's,
/// or the other way round.
#[test]
fn a_changed_value_under_another_type_is_not_dropped() {
    let page = "struct Page {\n  ok: bool\n  fn show(): bool => this.ok\n";
    for source in [
        "struct Auth {\n  ok: bool\n  fn deny(): Auth => Auth(ok: false)\n}\nstruct Page with [Auth] { name: string }\nvar page = Page(ok: true, name: 'a')\npage->deny()".to_owned(),
        format!("interface Shown {{ fn show(): bool }}\n{page}  fn deny(): Shown => Page(ok: false)\n}}\nvar page = Page(ok: true)\npage->deny()"),
        format!("{page}  fn deny(): any => Page(ok: false)\n}}\nvar page = Page(ok: true)\npage->deny()"),
        format!("struct Other {{ n: int }}\ntype Both = Page | Other\n{page}  fn deny(): Both => Page(ok: false)\n}}\nvar page = Page(ok: true)\npage->deny()"),
        "struct Box<T> {\n  item: T\n  fn text(): Box<string> => Box(item: 'a')\n}\nvar box: Box<int> = Box(item: 1)\nbox->text()".to_owned(),
        format!("{page}}}\nfn deny(page: Page): Page => Page(ok: false)\nfn go(change: fn(Page): Page): bool {{\n  var page = Page(ok: true)\n  change(page)\n  return page.ok\n}}\necho go(deny)"),
        format!("interface Shown {{\n  fn deny(): Page\n  fn show(): bool\n}}\n{page}  fn deny(): Page => Page(ok: false)\n}}\nvar shown: Shown = Page(ok: true)\nshown->deny()"),
        format!("{page}}}\nfn deny(page: Page?): Page => Page(ok: false)\nvar page = Page(ok: true)\ndeny(page)"),
    ] {
        fails(&source, "KS_UNUSED_RESULT");
    }
}

/// Each of these is dropped although `x = x->change()` stores it.
#[test]
fn a_result_the_receiver_could_store_is_not_dropped() {
    let library = "export interface Rec { ok: bool }
export interface Wide { ok: bool }
export fn deny(self: Wide): Rec => {ok: false}
export type Few with [int] { max: 10 }
export type Code with [string] { max: 5 }
export fn cap(self: int): Few => 10
export fn loose(self: Few): int => 1
export fn code(self: string): Code => 'a'
export fn grow(self: list<int>): list<int>? => [1, 2]
export fn record(self: map): Rec => {ok: false}
export fn count(self: Rec): int => 1
export fn mail(self: string): email => 'z@b.co'
export fn id(self: string): uuid => '00000000-0000-4000-8000-000000000000'
export fn wait(self: string): duration => '5m'
export fn sender(self: Code): email => 'z@b.co'
";
    let mut accepted = String::from("import './lib.kscript' as lib\n");
    for (start, call) in [
        ("var x: lib.Wide = {ok: true}", "deny()"),
        ("var x: int = 50", "cap()"),
        ("var x = 'abc'", "code()"),
        ("var x: list<int> = [1]", "grow()"),
        ("var x: map = {ok: true}", "record()"),
        ("var x = 'abc'", "hide()"),
        ("var x = 2.5", "round()"),
        ("var x: email = 'A@b.co'", "lower()"),
        ("var x: hidden string = 'abc'", "reveal()"),
        ("var x = 'a@b.co'", "mail()"),
        ("var x = 'abc'", "id()"),
        ("var x = '1m'", "wait()"),
        ("var x: lib.Code = 'a@b.c'", "sender()"),
    ] {
        let script = Script::new(&format!(
            "import './lib.kscript' as lib\n{start}\nx->{call}\necho 'ok'"
        ));
        script.file("lib.kscript", library);
        assert_eq!(
            script.fails("check").0["code"],
            "KS_UNUSED_RESULT",
            "{start} {call}"
        );
        accepted += &format!("if true {{\n{start}\nlet _ = x->{call}\n}}\n");
    }
    accepted += "echo 'ok'";
    Script::new(&accepted).file("lib.kscript", library).passes();
    let script = Script::new(
        "import './lib.kscript' as lib\nlet x: lib.Rec = {ok: true}\nx->count()\n// The base type is stored, and checked again.\nvar n: lib.Few = 5\nn->loose()\nassert(n == 1)\necho 'ok'",
    );
    script.file("lib.kscript", library);
    script.passes();
}

/// A record of its own is not a changed receiver, so the call runs for its effect.
#[test]
fn a_result_that_could_not_be_the_receiver_is_dropped() {
    let order = "struct Order {\n  id: string\n  total: int\n}\n";
    for (fields, value) in [("", ""), ("from?: string", ""), ("id: int", "id: 1")] {
        passes(&format!(
            "{order}struct Shop {{\n  {fields}\n  fn buy(): Order => Order(id: 'a', total: 1)\n}}\nlet shop = Shop({value})\nshop->buy()"
        ));
    }
    // The same fields with the same types could be.
    fails(
        &format!(
            "{order}struct Shop {{\n  id: string\n  fn buy(): Order => Order(id: 'a', total: 1)\n}}\nvar shop = Shop(id: 'b')\nshop->buy()"
        ),
        "KS_UNUSED_RESULT",
    );
    // So could fields an assignment converts.
    for (own, given) in [("float", "int"), ("email", "string"), ("string", "email")] {
        let script = Script::new("import './lib.kscript' as lib\nfn go(x: lib.A) { x->next() }");
        script.file(
            "lib.kscript",
            &format!("export interface A {{ x: {own} }}\nexport interface B {{ x: {given} }}\nexport fn next(self: A): B => next(self)\n"),
        );
        assert_eq!(
            script.fails("check").0["code"],
            "KS_UNUSED_RESULT",
            "{own} {given}"
        );
    }
}

/// Only running could check plain data against the record.
#[test]
fn a_plain_map_from_a_record_s_own_method_is_refused() {
    let user =
        "struct User {\n  id: int\n  fn save(): map => {ok: true}\n}\nvar user = User(id: 1)\n";
    fails(&format!("{user}user->save()"), "KS_UNUSED_RESULT");
    passes(&format!(
        "{user}let _ = user->save()\nuser->set('id', 2)\nassert(user.id == 2)"
    ));
    // A contract holds a struct, so a map cannot be its changed value.
    for result in ["map", "map?"] {
        passes(&format!(
            "interface Store {{ fn save(): {result} }}\nstruct Db {{\n  n: int\n  fn save(): map => {{ok: true}}\n}}\nfn go(s: Store) {{ s->save() }}\ngo(Db(n: 1))"
        ));
    }
    // An interface of fields does hold plain data.
    let script =
        Script::new("import './lib.kscript' as lib\nvar x: lib.Rec = {ok: true}\nx->deny()");
    script.file(
        "lib.kscript",
        "export interface Rec { ok: bool }\nexport fn deny(self: Rec): map => {ok: false}\n",
    );
    assert_eq!(script.fails("check").0["code"], "KS_UNUSED_RESULT");
}

#[test]
fn a_contract_method_without_a_result_may_be_called_alone() {
    let log = "interface Log { fn log(n: int) }\n";
    passes(&format!(
        r#"{log}struct Sink {{
  name: string
  fn log(n: int) {{ assert(n > 0) }}
}}
fn direct(l: Log) {{ l->log(2) }}
fn bound<T: Log>(l: T) {{ l->log(3) }}
let l: Log = Sink(name: 'a')
l->log(1)
direct(l)
bound(Sink(name: 'b'))
"#
    ));
    let puts = "fn put(n: int) { assert(n > 0) }\nfn twice(n: int) => n * 2\n";
    passes(&format!(
        "{log}{puts}struct Sink {{\n  name: string\n  fn log(n: int) => put(n)\n}}\nlet own = Sink(name: 'a')\nown->log(1)\nlet l: Log = own\nl->log(2)"
    ));
    fails(
        &format!(
            "{log}{puts}struct Sink {{\n  name: string\n  fn log(n: int) => twice(n)\n}}\nlet l: Log = Sink(name: 'a')"
        ),
        "KS_CONTRACT",
    );
    // The value would be dropped through the contract, so it must declare one.
    for method in [
        "fn log(n: int): int => n",
        "fn log(n: int): Sink => Sink(name: 'b')",
        "fn log(n: int) => n",
        "fn log(n: int) {\n    if n > 1 { return n }\n  }",
    ] {
        fails(
            &format!(
                "{log}struct Sink {{\n  name: string\n  {method}\n}}\nlet l: Log = Sink(name: 'a')"
            ),
            "KS_CONTRACT",
        );
    }
    // Declared, it follows the rule for any method.
    fails(
        "interface Chain { fn next(): Chain }\nstruct Link {\n  n: int\n  fn next(): Chain => Link(n: 2)\n}\nlet c: Chain = Link(n: 1)\nc->next()",
        "KS_IMMUTABLE",
    );
}

#[test]
fn nested_updates_compile_once() {
    // Each call used to compile its keys twice, so 20 levels took 20 seconds.
    let mut path = "0".to_owned();
    for _ in 0..20 {
        path = format!("xs[{path}]->pop()");
    }
    let start = "var xs: list<list<int>> = [[0, 0], [0, 0]]\n";
    for source in [
        format!("{start}echo {path}"),
        format!("{start}xs[{path}]->push(1)"),
    ] {
        let begun = std::time::Instant::now();
        let out = Script::new(&source).cli(&["check", "main.test.kscript"]);
        assert!(out.status.success(), "{out:?}");
        assert!(begun.elapsed().as_secs() < 8);
    }
}

#[test]
fn a_bare_call_of_an_imported_own_method_runs_it_not_the_built_in() {
    let script = Script::new(
        "import './shelf.kscript' as shelf\nvar kept = shelf.make('a')\nkept->remove('b')\necho kept.name",
    );
    script.file(
        "shelf.kscript",
        "export struct Shelf {\n  name: string\n  fn remove(with: string): Shelf => Shelf(name: with)\n}\nexport fn make(name: string): Shelf => Shelf(name: name)\n",
    );
    let out = script.cli(&["run", "main.test.kscript"]);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains(r#""output":"b""#),
        "{out:?}"
    );
}

#[test]
fn pop_gives_the_last_item_and_shortens_its_var() {
    passes(
        r#"
var xs: list<int> = [1, 2, 3, 4]
let copy = xs
let last: int = xs->pop()
xs->pop()
assert(last == 4 and xs == [1, 2] and copy == [1, 2, 3, 4])
assert(xs->pop() - xs->pop() == 1 and xs == [])
var stack = ['a', 'b']
var seen = ''
while stack.length > 0 { seen += stack->pop() }
assert(seen == 'ba')
var rows: list<list<int>> = [[1], [2, 3]]
var at = [0, 1]
assert(rows[at->pop()]->pop() == 3 and rows == [[1], [2]] and at == [0])
var held: list<int>? = [5]
if held != null {
  assert(held->pop() == 5)
  held->push(6)
  assert(held == [6])
}
"#,
    );
    let (error, _) = Script::new("var xs = []\nxs->pop()").fails("run");
    assert_eq!(error["code"], "KS_INDEX", "{error}");
    for source in [
        "let xs = [1]\necho xs->pop()",
        "fn f(xs: list): any => xs->pop()\necho f([1])",
        "echo [1]->pop()",
        "var xs = [1]\nlet held = [fn() => xs->pop()]",
    ] {
        fails(source, "KS_IMMUTABLE");
    }
    for source in [
        "var data = '[1]'->parseJson()\necho data->pop()",
        "var tree = { nodes: [1] }\necho tree.nodes->pop()",
    ] {
        fails(source, "KS_TYPE");
    }
    fails(
        "var xs = [1, 2]\nlet r = parallel { a: xs->pop(), b: 1 }",
        "KS_PARALLEL",
    );
}

#[test]
fn updates_keep_the_checks_of_an_assignment() {
    // Refused while compiling.
    for (source, code) in [
        // A field of a struct is written as `u.tags = u.tags->push(2)` is, so
        // only a `var` takes it.
        (
            "struct User { tags: list }\nlet u = User(tags: [1])\nu.tags->push(2)",
            "KS_IMMUTABLE",
        ),
        (
            "struct User { tags: list? = null }\nvar u = User()\nu.tags->push(2)",
            "KS_NULLABLE",
        ),
        ("var xs: list? = null\nxs->push(1)", "KS_NULLABLE"),
        (
            "var n = []\nlet r = parallel { a: [1]->map(fn(v) {\n  n->push(v)\n  return v\n}) }",
            "KS_PARALLEL",
        ),
        // `remove` can make a field null again.
        (
            "struct U { name?: string }\nvar u = U(name: 'a')\nif u.name != null {\n  u->remove('name')\n  echo u.name->upper()\n}",
            "KS_NULLABLE",
        ),
        (
            "struct U { name?: string }\nvar u = U(name: 'a')\nif u.name != null {\n  for i in 0..2 {\n    echo u.name->upper()\n    u->remove('name')\n  }\n}",
            "KS_NULLABLE",
        ),
    ] {
        fails(source, code);
    }
    passes(
        "struct User { tags: list }\nvar u = User(tags: [1])\nu.tags->push(2)\nassert(u.tags == [1, 2])",
    );
    // The checks of the field's type run on the list that the update gives.
    let few = "type Few with [list<int>] { max: 1 }\nstruct R { xs: Few = [] }\nvar r = R()";
    passes(&format!("{few}\nr.xs->push(1)\nassert(r.xs == [1])"));
    Script::new(&format!("{few}\nr.xs->push(1)\nr.xs->push(2)")).stops("KS_REFINEMENT");
    // Refused when run, with the same code as the written assignment.
    for (start, target, call, code) in [
        ("var x: list<int> = [1]", "x", "push('a')", "KS_TYPE"),
        (
            "var x: list<list<int>> = [[1]]",
            "x[0]",
            "push('a')",
            "KS_TYPE",
        ),
        (
            "type Few with [int] { max: 3 }\nstruct S { n: Few }\nvar x = S(n: 1)",
            "x",
            "set('n', 9)",
            "KS_REFINEMENT",
        ),
        (
            "type Few with [int] { max: 3 }\nvar x: Few = 2",
            "x",
            "max(9)",
            "KS_REFINEMENT",
        ),
        (
            "var x: list<list<int>> = [[1]]",
            "x[4]",
            "push(1)",
            "KS_INDEX",
        ),
        (
            "var x = [0]->push(1)",
            "x",
            "replaceAt(9, 1)",
            "KS_ARGUMENT",
        ),
    ] {
        let written = format!("{start}\n{target} = {target}->{call}");
        let bare = format!("{start}\n{target}->{call}");
        for source in [written, bare] {
            let (error, _) = Script::new(&source).fails("run");
            assert_eq!(error["code"], code, "{source}\n{error}");
        }
    }
}

#[test]
fn a_failed_update_changes_nothing() {
    passes(
        r#"
var xs = [1]
try { xs->push('x'->toInt()) } catch { }
var rows: list<list<int>> = [[1]]
try { rows[0]->push('x'->toInt()) } catch { }
assert(xs == [1] and rows == [[1]])
"#,
    );
}

#[test]
fn hidden_values_stay_hidden_through_an_update() {
    passes(
        r#"
struct User { name: string, token: hidden string }
var u = User(name: 'a', token: 's')
u->set('token', 'plain')
assert(u.token->isHidden())
"#,
    );
}

#[test]
fn unknown_methods_name_the_closest_real_one() {
    for (source, method, suggestion, fix, at) in [
        (
            "var xs = [1]\nxs->append(2)",
            "append",
            "->push",
            "push",
            "append",
        ),
        (
            "let xs = [1]\necho xs->length()",
            "length",
            ".length",
            ".length",
            "->length()",
        ),
        ("echo 'a'->uper()", "uper", "->upper", "upper", "uper"),
        (
            "echo {a: 1}->size()",
            "size",
            ".length",
            ".length",
            "->size()",
        ),
        (
            "struct U {\n  name: string\n  fn shout(): string => this.name\n}\necho U(name: 'a')->shuot()",
            "shuot",
            "->shout",
            "shout",
            "shuot",
        ),
        (
            "struct U { name: string }\necho U(name: 'a')->name()",
            "name",
            ".name",
            ".name",
            "->name()",
        ),
    ] {
        let (error, shown) = fails(source, "KS_METHOD");
        assert_eq!(error["method"], method, "{error}");
        assert_eq!(error["suggestion"], suggestion, "{error}");
        assert_eq!(error["fix"], fix, "{error}");
        assert_eq!(shown, at, "{error}");
    }
    // Nothing close, or no edit that is certain to be right.
    let (error, _) = fails("echo [1]->zebra()", "KS_METHOD");
    assert!(error.get("suggestion").is_none(), "{error}");
    let (error, _) = fails("echo [1]\n  ->length()", "KS_METHOD");
    assert!(error.get("fix").is_none(), "{error}");
    let (error, _) = fails("echo [1]->insert(1)", "KS_METHOD");
    assert_eq!(error["arguments"], serde_json::json!([2]), "{error}");
    let long = "z".repeat(5000);
    for source in [
        format!("let data = '[1]'->parseJson()\ndata->{long}()"),
        format!(
            "struct S {{\n  n: int\n  fn {long}(): S => this\n}}\nlet s = S(n: 1)\ns->{long}()"
        ),
    ] {
        let (error, _) = Script::new(&source).fails("check");
        assert!(error.to_string().len() < 2000, "{error}");
    }
    let (error, _) = fails("let xs = {a: 1}\ndelete(xs)", "KS_CALL");
    assert!(error.get("fix").is_none(), "{error}");
    let (error, _) = fails(&format!("echo [1]->{long}()"), "KS_METHOD");
    assert!(error.to_string().len() < 2000, "{error}");
    // An untyped receiver is only known when run.
    let (error, _) = Script::new("let x = '[1]'->parseJson()\necho x->nope()").fails("run");
    assert_eq!(
        (&error["code"], &error["method"]),
        (&"KS_METHOD".into(), &"nope".into())
    );
}

#[test]
fn unknown_functions_name_what_to_call() {
    for (source, suggestion, fix, at) in [
        (
            "let n = '5'\necho int(n)",
            "->toInt()",
            Some("n->toInt()"),
            "int(n)",
        ),
        (
            "let m = {a: [1]}\necho len(m.a)",
            ".length",
            Some("m.a.length"),
            "len(m.a)",
        ),
        ("echo int('5')", "->toInt()", None, "int"),
        ("echo trim('5')", "->trim()", None, "trim"),
        (
            "fn total(): int => 1\necho totl()",
            "total",
            Some("total"),
            "totl",
        ),
    ] {
        let (error, shown) = fails(source, "KS_CALL");
        assert_eq!(error["suggestion"], suggestion, "{error}");
        assert_eq!(error.get("fix").and_then(Value::as_str), fix, "{error}");
        assert_eq!(shown, at, "{error}");
    }
    let (error, _) = fails("zebra(1)", "KS_CALL");
    assert_eq!(error["function"], "zebra", "{error}");
    assert!(error.get("suggestion").is_none(), "{error}");
    // Another file's private function is never offered.
    let script = Script::new("import './lib.kscript' as lib\necho lib.secrt()");
    script.file(
        "lib.kscript",
        "fn secret(): int => 1\nexport fn other(): int => secret()\n",
    );
    let (error, _) = script.fails("check");
    assert_eq!(error["code"], "KS_CALL", "{error}");
    assert!(error.get("suggestion").is_none(), "{error}");
}

#[test]
fn split_results_are_text() {
    for call in ["'a b'->split(' ')", "'a b'->split()"] {
        let (error, _) = fails(&format!("let p = {call}\necho p[0]->length()"), "KS_METHOD");
        assert_eq!(error["fix"], ".length", "{error}");
    }
    fails("let p = 'a,b'->split(',')\necho p[0] * 2", "KS_OPERATOR");
    fails("let p = 'a,b'->split(',')\nlet n: int = p[0]", "KS_TYPE");
    passes(
        r#"
let p = '4,b'->split(',')
assert(p[0]->toInt() + 1 == 5 and p[1].length == 1)
let all: list = p
let named: list<string> = p
assert(all == named)
var more = p
more->push('c')
more = []
assert(more == [])
let mail: email = 'x a@b.co'->split(' ')[1]
assert(mail.domain == 'b.co')
"#,
    );
}
