// F20 phase 1a: `interface` declares fields, optional fields, defaults,
// methods, a constructor and shared handlers.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
    let mut doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    if status == 0 {
        doc["result"].take()
    } else {
        doc["diagnostics"][0].take()
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-records-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.test.kscript"), source).unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }
    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let path = self.0.join("main.test.kscript");
        cli(&[&[action, path.to_str().unwrap()], args].concat(), status)
    }
    fn native(&self) -> Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        // `--native` keeps the generated-Rust backend covered in fast-build runs.
        self.invoke("build", &["--out", binary.to_str().unwrap(), "--native"], 0);
        Command::new(binary).output().unwrap()
    }
}

fn parity(source: &str, expected: &str) {
    let script = Script::new(source);
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), expected);
}

fn fails(source: &str, code: &str) -> Value {
    let error = Script::new(source).invoke("check", &[], 3);
    assert_eq!(error["code"], code, "{error}");
    error
}

#[test]
fn defaults_optional_fields_methods_and_structural_literals() {
    parity(
        r#"
interface Vehicle {
    name: string
    wheels: int = 4
    note?: string
    fn describe(): string => "{this.name} on {this.wheels}"
    fn noted(): bool => this.note != null
}
let van = Vehicle(name: "van")
let bike = Vehicle(name: "bike", wheels: 2, note: "fast")
echo van->describe()
echo bike->describe()
echo van->noted()
echo bike->noted()
let literal: Vehicle = {name: "cart", wheels: 1}
echo literal.name
"#,
        "van on 4\nbike on 2\nfalse\ntrue\ncart",
    );
}

#[test]
fn a_plain_data_interface_still_has_a_constructor() {
    parity(
        "interface Point { x: int, y: int }\nlet p = Point(x: 1, y: 2)\necho p.x + p.y",
        "3",
    );
}

#[test]
fn every_catch_level_works_in_an_interface() {
    parity(
        r#"
fn risky(mode: string) {
    if mode == "net" => throw Network "net"
    if mode == "missing" => throw NotFound "missing"
    if mode == "bad" => throw Validation "bad"
    return "ok"
}
interface Reader {
    fallback: string
    fn read(mode: string) => risky(mode)
    catch NotFound { return "method" }
    fn plain(mode: string) => risky(mode)
} catch Network as err {
    return this.fallback + ":" + err.message
}
fn load(mode: string) {
    return risky(mode)
} catch NotFound { return "function" }
let reader = Reader(fallback: "cached")
echo reader->read("net")
echo reader->read("missing")
echo reader->plain("net")
echo load("missing")
try { echo risky("bad") } catch Validation { echo "block" }
echo risky("bad") catch Validation => "expression"
let lambda = fn(x) => (throw Validation "x") catch Validation => "lambda"
echo lambda(1)
let raw: any = "x"
let boundary: int = raw catch Type => 7
echo boundary
"#,
        "cached:net\nmethod\ncached:net\nfunction\nblock\nexpression\nlambda\n7",
    );
}

#[test]
fn retired_spellings_and_malformed_records_report_codes() {
    fails("type Point { x: int }", "KS_RENAMED");
    fails("class Point { x: int }", "KS_RENAMED");
    fails("interface Point { x: int, x: int }", "KS_SYNTAX");
    fails("interface Point { x: int\nfn x() => 1 }", "KS_SYNTAX");
    fails("interface Empty {}", "KS_SYNTAX");
    fails("interface point { x: int }", "KS_NAMING");
    fails(
        "interface Point { x: int = \"no\" }\necho Point()",
        "KS_TYPE",
    );
    fails(
        "interface Point { x: int }\necho Point(x: 1, z: 2)",
        "KS_LABEL",
    );
}

const AUTH: &str = r#"
export interface Authable {
    passwordHash: string
    fn verify(pw: string): bool => this.passwordHash == pw
    fn label(): string => "user {this.passwordHash}"
}
"#;

#[test]
fn composed_interfaces_gain_fields_and_methods_across_modules() {
    let script = Script::new(
        r#"
import "./auth.kscript" as auth
interface User with [auth.Authable] {
    name: string
    fn label(): string => "own {this.name}"
}
let user: User = {name: "ann", passwordHash: "x"}
echo user->verify("x")
echo user->verify("y")
echo user->label()
fn describe(a: auth.Authable): string => a->label()
echo describe(user)
"#,
    );
    script.write("auth.kscript", AUTH);
    assert_eq!(
        script.invoke("run", &[], 0)["output"],
        "true\nfalse\nown ann\nuser x"
    );
    let native = script.native();
    assert_eq!(
        String::from_utf8_lossy(&native.stdout).trim_end(),
        "true\nfalse\nown ann\nuser x"
    );
}

#[test]
fn a_composed_interface_needs_the_composed_fields() {
    let script = Script::new(
        "import \"./auth.kscript\" as auth\ninterface User with [auth.Authable] { name: string }\nlet user: User = {name: \"ann\"}\necho user.name",
    );
    script.write("auth.kscript", AUTH);
    assert_eq!(script.invoke("check", &[], 3)["code"], "KS_FIELD");
}

#[test]
fn composition_conflicts_and_unknown_names_are_declaration_errors() {
    let shared = "interface A { fn hi() => 1 }\ninterface B { fn hi() => 2 }\n";
    fails(
        &format!("{shared}interface C with [A, B] {{ x: int }}"),
        "KS_DUPLICATE",
    );
    // An own method settles the conflict.
    parity(
        &format!(
            "{shared}interface C with [A, B] {{ x: int\nfn hi() => 3 }}\nlet c: C = {{x: 1}}\necho c->hi()"
        ),
        "3",
    );
    fails(
        "interface A { x: int }\ninterface B { x: string }\ninterface C with [A, B] { y: int }",
        "KS_DUPLICATE",
    );
    fails("interface C with [Missing] { y: int }", "KS_TYPE");
    fails(
        "enum Mode { a }\ninterface C with [Mode] { y: int }",
        "KS_TYPE",
    );
    fails(
        "interface A with [B] { x: int }\ninterface B with [A] { y: int }",
        "KS_TYPE",
    );
}

#[cfg(all(feature = "host", feature = "lsp"))]
#[test]
fn completion_offers_methods_from_composed_interfaces() {
    let script = Script::new("");
    script.write("auth.kscript", AUTH);
    let head = "import \"./auth.kscript\" as auth\ninterface User with [auth.Authable] { name: string\nfn rename() => 1 }\nfn f(user: User) { echo user->";
    script.write("main.test.kscript", head);
    let result = script.invoke("complete", &[&head.len().to_string()], 0);
    let items: Vec<&str> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for method in ["rename()", "verify()", "label()"] {
        assert!(items.contains(&method), "{method} in {items:?}");
    }
}

#[test]
fn methods_of_imported_types_respect_imports_and_builtins() {
    // A method of an imported type works through a direct import.
    let script = Script::new(
        "import \"./shapes.kscript\" as shapes\nlet s: shapes.Shape = {side: 3}\necho s->area()",
    );
    script.write(
        "shapes.kscript",
        "export interface Shape { side: int\nfn area() => this.side * this.side }",
    );
    assert_eq!(script.invoke("run", &[], 0)["output"], "9");
    // A built-in operation keeps priority over an imported type's method.
    let script = Script::new(
        "import \"./shapes.kscript\" as shapes\nlet s: shapes.Shape = {side: 3}\necho s->keys()",
    );
    script.write(
        "shapes.kscript",
        "export interface Shape { side: int\nfn keys() => 0 }",
    );
    assert_eq!(script.invoke("run", &[], 0)["output"], "[side]");
    // A type from a module the caller does not import cannot be called into.
    let script = Script::new("import \"./mid.kscript\" as mid\nlet s = mid.make()\necho s->area()");
    script.write(
        "mid.kscript",
        "import \"./shapes.kscript\" as shapes\nexport fn make(): shapes.Shape => {side: 2}",
    );
    script.write(
        "shapes.kscript",
        "export interface Shape { side: int\nfn area() => this.side * this.side }",
    );
    assert_eq!(script.invoke("check", &[], 3)["code"], "KS_METHOD");
}

const SIGNED_IN: &str = r#"
export interface Authable {
    token: string = "none"
    fn signedIn(): bool => this.token != "none"
    fn greeting(): string => "hi {this.name}"
}
"#;

#[cfg(feature = "host")]
#[test]
fn a_trait_method_sees_the_fields_of_the_composing_type() {
    let script = Script::new(
        r#"
import "./auth.kscript" as auth
interface User with [auth.Authable] {
    name: string
}
let anon = User(name: "ann")
let user = User(name: "bob", token: "t")
echo anon->signedIn()
echo user->signedIn()
echo user->greeting()
"#,
    );
    script.write("auth.kscript", SIGNED_IN);
    let expected = "false\ntrue\nhi bob";
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), expected);
}

#[test]
fn a_trait_method_that_needs_a_missing_field_is_rejected_for_that_type() {
    // `Authable` reads `this.name`, which this type does not have.
    let script = Script::new(
        r#"
import "./auth.kscript" as auth
interface Guest with [auth.Authable] {
    id: int
}
echo Guest(id: 1)->signedIn()
"#,
    );
    script.write("auth.kscript", SIGNED_IN);
    assert_eq!(script.invoke("check", &[], 3)["code"], "KS_FIELD");
}

#[test]
fn a_composed_type_has_a_constructor_with_all_fields() {
    parity(
        r#"
interface A { a: int = 1 }
interface B with [A] { b: string }
let x = B(b: "q")
echo x.a
echo x.b
echo B(a: 5, b: "z").a
"#,
        "1\nq\n5",
    );
}

#[test]
fn a_self_typed_trait_method_is_callable_on_composing_types_only() {
    let script = Script::new(
        r#"
import "./auth.kscript" as auth
interface User with [auth.Authable] {
    name: string
}
fn bare(a: auth.Authable): string => a->greeting()
echo bare(User(name: "ann"))
"#,
    );
    script.write("auth.kscript", SIGNED_IN);
    assert_eq!(script.invoke("check", &[], 3)["code"], "KS_METHOD");
}

#[test]
fn a_trait_method_can_call_a_sibling_on_this() {
    let script = Script::new(
        r#"
import "./auth.kscript" as auth
interface User with [auth.Authable] {
    name: string
}
echo User(name: "ann", token: "t")->welcome()
"#,
    );
    script.write(
        "auth.kscript",
        r#"
export interface Authable {
    token: string = "none"
    fn signedIn(): bool => this.token != "none"
    fn welcome(): string => "{this.name} {this->signedIn()}"
}
"#,
    );
    assert_eq!(script.invoke("run", &[], 0)["output"], "ann true");
}

#[test]
fn a_trial_compile_leaves_no_closure_behind_and_composed_defaults_stay_literal() {
    let script = Script::new(
        r#"
import "./auth.kscript" as auth
interface User with [auth.Authable] {
    n: int
}
fn keep(f: function): function => f
let z = keep(fn(x: int) => x - 1)
echo z(5)
echo User(n: 5)->apply()(5)
"#,
    );
    script.write(
        "auth.kscript",
        r#"
export fn twice(x: int): int => x * 2
export interface Authable {
    token: string = "none"
    fn apply(): function => twice
    fn label(): string => "{this.n}"
}
"#,
    );
    let expected = "4\n10";
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
}

// Step 01 baseline (plan-index): what constructors, projection, callbacks and
// dispatch do before the record changes. A later step that changes one of
// these changes its assertion here.
#[test]
fn baseline_constructor_defaults_and_labels() {
    parity(
        r#"
interface Price { rate: float = 1.5, count: int = 2 }
echo Price().rate
echo Price(count: 3).count
"#,
        "1.5\n3",
    );
    fails(
        "interface S { title: string }\necho S(title: 'x', nope: 1).title",
        "KS_LABEL",
    );
    // It fills a source literal too. `tests/literal_defaults.rs` has the rest.
    parity(
        "interface S { closed: bool = false }\nlet s: S = {}\necho s.closed",
        "false",
    );
}

#[test]
fn baseline_callbacks_are_untyped() {
    // Neither the parameters nor the result of a `function` value is checked.
    parity(
        "fn keep(f: function): any => f(1)\necho keep(fn(a: int) => 's')",
        "s",
    );
    let arity = Script::new("fn keep(f: function): any => f(1, 2)\necho keep(fn(a: int) => a)");
    arity.invoke("check", &[], 0);
    assert_eq!(arity.invoke("run", &[], 3)["code"], "KS_ARGUMENT");
}

#[test]
fn baseline_methods_dispatch_on_the_declared_type() {
    // Records with the same fields substitute for each other, and the method
    // comes from the type the value is held as, not the one that built it.
    parity(
        r#"
interface A { n: int = 1, fn name(): string => "a{this.n}" }
interface B { n: int = 2, fn name(): string => "b{this.n}" }
fn take(a: A): string => a->name()
echo take(B())
echo B()->name()
"#,
        "a2\nb2",
    );
}

// Step 02: a composed default means what it meant where it was written.
#[test]
fn composed_defaults_keep_their_value_whatever_their_kind() {
    parity(
        r#"
export const limit: int = 7
enum Colour { red, green }
type Pages with [int] { min: 1 }
interface Price {
    rate: float = 1.5
    floor: int = -3
    cap: int = limit
    colour: Colour = green
    pages: Pages = 2
    wait: duration = 5s
    fee: money = GBP1.50
    note: string? = null
}
interface Item with [Price] { name: string }
let item = Item(name: "a")
echo item.rate
echo item.floor
echo item.cap
echo item.colour
echo item.pages
echo item.wait
echo item.fee
echo item.note
echo Item(name: "b", rate: 2.5).rate
"#,
        "1.5\n-3\n7\ngreen\n2\n5s\nGBP1.50\nnull\n2.5",
    );
}

// A composed field is the same whatever order the interfaces are listed in.
#[test]
fn a_composed_field_does_not_depend_on_the_order_of_with() {
    for order in ["A, B", "B, A"] {
        let source = format!(
            "interface A {{ n: int }}\ninterface B {{ n: int = 5 }}\ninterface C with [{order}] {{ name: string }}\necho C(name: 'x').n"
        );
        fails(&source, "KS_MISSING");
    }
    for order in ["Low, Mid", "Mid, Low"] {
        parity(
            &format!(
                "interface Low {{ m: int }}\ninterface Mid with [Low] {{ m: int = 5 }}\ninterface Top with [{order}] {{ name: string }}\necho Top(name: 'x').m"
            ),
            "5",
        );
    }
}

#[test]
fn an_imported_composed_default_resolves_in_its_own_module() {
    let script = Script::new(
        r#"
import "./price.kscript" as price
export const limit: int = 100
enum Colour { blue }
interface Item with [price.Priced] { name: string }
fn make(limit: int): Item => Item(name: "a")
let item = make(9)
echo item.rate
echo item.cap
echo item.colour
echo Item(name: "b", cap: 1).cap
"#,
    );
    script.write(
        "price.kscript",
        r#"
export const limit: int = 7
export enum Colour { red, green }
export interface Priced { rate: float = 1.5, cap: int = limit, colour: Colour = Colour.green }
"#,
    );
    let expected = "1.5\n7\ngreen\n1";
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), expected);
}

#[test]
fn an_invalid_composed_override_or_default_is_rejected() {
    let source = "type Pages with [int] { min: 1 }\ninterface Price { pages: Pages = 2 }\ninterface Item with [Price] { name: string }\necho Item(name: 'a', pages: 0).pages";
    let error = fails(source, "KS_REFINEMENT");
    assert_eq!(
        error["start"].as_u64().unwrap() as usize,
        source.rfind('0').unwrap()
    );
    // A default the declaring module cannot resolve never becomes a required
    // argument instead.
    fails(
        "interface Price { rate: float = 1.0 + 0.5 }\ninterface Item with [Price] { name: string }\necho Item(name: 'a').rate",
        "KS_DEFAULT",
    );
}

// Step 02: a key a source literal cannot use is a mistake, not a projection.
#[test]
fn a_misspelt_literal_key_fails_at_the_key_with_a_suggestion() {
    let typed = "interface User { name: string, active?: bool }\n";
    for literal in [
        "let u: User = {name: 'Ann', actve: false}",
        "let u: User = {name: 'Ann', 'actve': false}",
        "var u: User = {name: 'Ann'}\nu = {name: 'Ann', actve: false}",
        "let l: list<User> = [{name: 'Ann'}, {name: 'Bo', actve: false}]",
        "fn take(u: User): string => u.name\necho take({name: 'Ann', actve: false})",
        "fn make(): User => {name: 'Ann', actve: false}\necho make().name",
        "interface Box { user: User }\nlet b: Box = {user: {name: 'Ann', actve: false}}",
        "let c = true\nlet u: User = c ? {name: 'Ann', actve: false} : {name: 'Bo'}",
        "let c = true\nlet u: User = c ? {name: 'Bo'} : {name: 'Ann', actve: false}",
        "let a: User? = null\nlet u = a ?? {name: 'Ann', actve: false}",
    ] {
        let source = format!("{typed}{literal}");
        let error = fails(&source, "KS_FIELD");
        let at = source.rfind("actve").unwrap();
        let at = at - usize::from(source[..at].ends_with('\''));
        assert_eq!(error["start"].as_u64().unwrap() as usize, at, "{literal}");
        assert_eq!(error["fix"], "active", "{literal}");
    }
    // A changed letter and a swapped pair are near misses too.
    for key in ["actove", "atcive"] {
        let error = fails(
            &format!("{typed}let u: User = {{name: 'Ann', {key}: false}}"),
            "KS_FIELD",
        );
        assert_eq!(error["fix"], "active", "{key}");
    }
    // Nothing close: no replacement is offered.
    let error = fails(
        "interface User { name: string }\nlet u: User = {name: 'Ann', zebra: 1}",
        "KS_FIELD",
    );
    assert!(error.get("fix").is_none(), "{error}");
}

#[test]
fn a_literal_still_needs_every_required_field() {
    // `tests/literal_defaults.rs` covers the ones with a default.
    for literal in ["let s: S = {title: 't'}", "let l: list<S> = [{title: 't'}]"] {
        fails(
            &format!("interface S {{ title: string, closed: bool }}\n{literal}"),
            "KS_FIELD",
        );
    }
}

#[test]
fn narrowing_and_dynamic_data_still_drop_undeclared_keys() {
    parity(
        r#"
interface S { title: string }
interface Wide { title: string, secret: string }
let wide: Wide = {title: "w", secret: "s"}
let narrow: S = wide
let wider = {title: "m", extra: 1}
let fromMap: S = wider
let dynamic: S = '{"title":"j","extra":1}'->parseJson()
let listed: list<S> = [wide, wider]
echo narrow->toJson()
echo fromMap->toJson()
echo dynamic->toJson()
echo listed->toJson()
"#,
        r#"{"title":"w"}
{"title":"m"}
{"title":"j"}
[{"title":"w"},{"title":"m"}]"#,
    );
}

#[test]
fn a_large_nested_literal_checks_in_linear_time() {
    // 8193 composed fields inside 40 records. Comparing every field with every
    // key, again at every level, took 44 s on a debug build.
    let mut source = String::new();
    let mut fields = vec!["z".to_owned()];
    for t in 0..32 {
        let own: Vec<String> = (0..256).map(|i| format!("a{t}_{i}")).collect();
        let kids: Vec<String> = (8 + t * 3..11 + t * 3)
            .filter(|&c| t < 8 && c < 32)
            .map(|c| format!("T{c}"))
            .collect();
        let with = if kids.is_empty() {
            String::new()
        } else {
            format!(" with [{}]", kids.join(","))
        };
        source += &format!("interface T{t}{with} {{ {}: int }}\n", own.join(": int, "));
        fields.extend(own);
    }
    source += "interface N0 with [T0,T1,T2,T3,T4,T5,T6,T7] { z: int }\n";
    let pairs: Vec<String> = fields.iter().map(|f| format!("{f}:1")).collect();
    let mut literal = format!("{{{}}}", pairs.join(","));
    for level in 1..=40 {
        source += &format!("interface N{level} {{ u: N{} }}\n", level - 1);
        literal = format!("{{u: {literal}}}");
    }
    source += &format!("let n: N40 = {literal}\n");
    let script = Script::new(&source);
    let started = std::time::Instant::now();
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args([
            "check",
            script.0.join("main.test.kscript").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

#[test]
fn two_composed_interfaces_cannot_disagree_on_a_default() {
    let error = fails(
        "interface A { n: int = 1 }\ninterface B { n: int = 2 }\ninterface C with [A, B] { s: string }\necho C(s: 'x').n",
        "KS_DUPLICATE",
    );
    assert_eq!(error["span"]["line"], 3, "{error}");
    // Unused types are checked too.
    fails(
        "interface A { n: int = 1 }\ninterface B { n: int = 2 }\ninterface C with [A, B] { s: string }",
        "KS_DUPLICATE",
    );
    parity(
        r#"
export const two: int = 2
interface A { n: int = 2 }
interface B { n: int = two }
interface Same with [A, B] { s: string }
interface Low { m: int = 1 }
interface Mid with [Low] { m: int = 5 }
interface Own with [A, Mid] { s: string }
interface Before with [Low, Mid] { s: string }
interface After with [Mid, Low] { s: string }
interface Wins with [Low, Other] { m: int = 9 }
interface Other { m: int = 3 }
echo Same(s: "x").n
echo Before(s: "x").m
echo After(s: "x").m
echo Wins().m
"#,
        "2\n5\n5\n9",
    );
}

// Plan step 04: `struct` and `interface` are two spellings of one record.
#[test]
fn struct_and_interface_declare_the_same_record() {
    parity(
        r#"
struct Vehicle {
    name: string
    wheels: int = 4
    fn describe(): string => "{this.name} on {this.wheels}"
}
interface Boat { name: string, sails: int = 1 }
struct Both with [Boat] { crew: int }
let literal: Vehicle = {name: "cart", wheels: 1}
echo Vehicle(name: "van")->describe()
echo literal->describe()
echo Both(crew: 2, name: "ark").sails
let shared: Boat = Both(crew: 1, name: "x")
echo shared.name
"#,
        "van on 4\ncart on 1\n1\nx",
    );
    // Source spans and strict literals are the same under both keywords.
    for keyword in ["struct", "interface"] {
        let error = fails(
            &format!("{keyword} U {{ name: string }}\nlet u: U = {{nmae: 'x'}}"),
            "KS_FIELD",
        );
        assert_eq!(error["span"]["line"], 2, "{error}");
    }
    fails("struct P { x: int\nfn x() => 1 }", "KS_SYNTAX");
    // A plain name is still a name.
    parity("let struct = 3\necho struct", "3");
}

#[test]
fn a_struct_imports_and_exports_like_an_interface() {
    let script = Script::new(
        "import \"./a.kscript\" as a\nlet v: a.Seat = a.Seat(row: 2)\necho v->label()\nlet w: a.Seat = {row: 3, col: 1}\necho w.col",
    );
    script.write(
        "a.kscript",
        "export struct Seat { row: int, col: int = 7\nfn label(): string => \"r{this.row}c{this.col}\" }",
    );
    assert_eq!(script.invoke("run", &[], 0)["output"], "r2c7\n1");
}

#[test]
fn requirements_are_checked_on_the_composing_type() {
    let label = "struct Label {\n  requires title: string\n  fn label(): string => this.title\n}\n";
    parity(
        &format!(
            "{label}struct Ticket with [Label] {{ title: string }}\necho Ticket(title: \"hi\")->label()"
        ),
        "hi",
    );
    // A requirement adds no storage and no constructor parameter.
    parity(
        &format!(
            "{label}struct Ticket with [Label] {{ title: string }}\nlet t: Ticket = {{title: 't'}}\necho t->toJson()"
        ),
        "{\"title\":\"t\"}",
    );
    // A field another composed interface supplies satisfies it.
    parity(
        &format!(
            "{label}struct Named {{ title: string }}\nstruct Ticket with [Label, Named] {{ id: int = 1 }}\necho Ticket(title: \"n\")->label()"
        ),
        "n",
    );
    let missing = fails(
        &format!("{label}struct Ticket with [Label] {{ id: int }}"),
        "KS_FIELD",
    );
    assert_eq!(missing["requirement"], "title", "{missing}");
    assert!(missing["related"]["start"].is_u64(), "{missing}");
    let wrong = fails(
        &format!("{label}struct Ticket with [Label] {{ title: int }}"),
        "KS_FIELD",
    );
    assert_eq!(wrong["requirement"], "title", "{wrong}");
    // An unsatisfied contributor cannot be constructed alone.
    let alone = Script::new(&format!("{label}echo Label(title: 'x')")).invoke("check", &[], 3);
    assert_ne!(alone["code"], "", "{alone}");
    // A composing type's own requirement is checked against itself.
    fails(
        &format!("{label}struct Own with [Label] {{ requires id: int, title: string }}"),
        "KS_FIELD",
    );
    // A requirement may not repeat a field.
    fails("struct L { requires a: int\na: int }", "KS_SYNTAX");
    // Requirements cross modules and nest.
    let script = Script::new(
        "import \"./l.kscript\" as l\nstruct Mid with [l.Label] { note: string }\nstruct Top with [Mid] { title: string }\necho Top(title: 'deep', note: 'n')->label()",
    );
    script.write(
        "l.kscript",
        "export struct Label {\n  requires title: string\n  fn label(): string => this.title\n}",
    );
    let error = script.invoke("check", &[], 3);
    assert_eq!(error["code"], "KS_FIELD", "{error}");
}

#[test]
fn a_composed_type_with_only_composed_defaults_exports_its_constructor() {
    let script = Script::new(
        "import \"./a.kscript\" as a\necho a.Car().wheels\necho a.Car(wheels: 6).wheels",
    );
    script.write(
        "a.kscript",
        "struct Base { wheels: int = 4 }\nexport struct Car with [Base] { }\n",
    );
    // Composition resolves Base locally; the constructor is importable.
    let result = script.invoke("run", &[], 0);
    assert_eq!(result["output"], "4\n6", "{result}");
}

// The preview proposes keyword edits. Reviewed edits, applied once, leave
// nothing to propose.
#[test]
fn migrate_preview_is_reproducible_and_idempotent() {
    let script = Script::new(
        "import \"./a.kscript\" as a\nexport interface Seat { row: int }\ninterface Both with [a.Base] { }\nstruct Done { n: int }\nlet s: a.Base = {x: 1}\necho s.x",
    );
    script.write(
        "a.kscript",
        "export interface Base { x: int\nfn f() => this.x }\n",
    );
    let report = script.invoke("migrate", &["--dry-run"], 0);
    assert_eq!(report["dryRun"], true, "{report}");
    assert_eq!(report["edits"], 2, "{report}");
    assert_eq!(report["blocked"].as_array().unwrap().len(), 1, "{report}");
    assert_eq!(report["blocked"][0]["name"], "Both", "{report}");
    // Apply the reviewed edits, last first, to the files they name.
    for file in report["files"].as_array().unwrap() {
        let path = file["file"].as_str().unwrap();
        let mut text = std::fs::read_to_string(path).unwrap();
        assert_eq!(file["sha256"].as_str().unwrap().len(), 64);
        let mut edits: Vec<_> = file["edits"].as_array().unwrap().clone();
        edits.sort_by_key(|e| std::cmp::Reverse(e["start"].as_u64().unwrap()));
        for edit in edits {
            let (s, e) = (
                edit["start"].as_u64().unwrap() as usize,
                edit["end"].as_u64().unwrap() as usize,
            );
            assert_eq!(&text[s..e], "interface");
            text.replace_range(s..e, edit["replace"].as_str().unwrap());
        }
        std::fs::write(path, text).unwrap();
    }
    let again = script.invoke("migrate", &["--dry-run"], 0);
    assert_eq!(again["edits"], 0, "{again}");
    assert_eq!(again["files"].as_array().unwrap().len(), 0, "{again}");
    // Both grammars still run the same graph.
    assert_eq!(script.invoke("run", &[], 0)["output"], "1");
}

#[test]
fn migrate_requires_the_dry_run_flag() {
    let script = Script::new("struct A { n: int }");
    assert_eq!(script.invoke("migrate", &[], 2)["code"], "KS_USAGE");
}

const STORE: &str = "interface Store {\n    fn read(key: string): string\n    fn write(key: string, value: string): bool\n}\nstruct Real {\n    prefix: string\n    fn read(key: string): string => \"{this.prefix}{key}\"\n    fn write(key: string, value: string): bool => true\n}\nstruct Fake {\n    log: list<string>\n    fn read(key: string): string => \"fake {key}\"\n    fn write(key: string, value: string): bool => false\n    fn extra(): int => 1\n}\nfn use(store: Store): string => \"{store->read(\"a\")} {store->write(key: \"k\", value: \"v\")}\"\n";

#[test]
fn a_real_and_a_fake_struct_satisfy_one_contract() {
    parity(
        &format!(
            "{STORE}let held: Store = Fake(log: [])\nfn make(): Store => Real(prefix: \"m:\")\nstruct App {{ store: Store }}\necho use(Real(prefix: \"r:\"))\necho use(Fake(log: []))\necho held->read(\"z\")\necho make()->read(\"1\")\nlet app = App(store: Fake(log: []))\necho app.store->read(\"q\")\nvar swap: Store = Real(prefix: \"s:\")\nswap = Fake(log: [])\necho swap->read(\"x\")"
        ),
        "r:a true\nfake a false\nfake z\nm:1\nfake q\nfake x",
    );
}

#[test]
fn a_contract_matches_methods_composed_from_another_struct() {
    parity(
        "interface Labelled { fn label(): string }\nstruct Label {\n    requires title: string\n    fn label(): string => this.title\n}\nstruct Ticket with [Label] { title: string }\nfn caption(item: Labelled): string => item->label()\necho caption(Ticket(title: \"Broken link\"))",
        "Broken link",
    );
}

#[test]
fn a_contract_imported_from_another_module_binds_the_same_way() {
    let script = Script::new(
        "import \"./ports.kscript\" as ports\nstruct Mine { fn read(key: string): string => \"mine {key}\" }\nfn go(reader: ports.Reader): string => reader->read(\"k\")\necho go(Mine())\n",
    );
    script.write(
        "ports.kscript",
        "export interface Reader { fn read(key: string): string }\n",
    );
    assert_eq!(script.invoke("run", &[], 0)["output"], "mine k");
}

#[test]
fn an_incompatible_method_fails_at_the_use_with_the_contract_line() {
    let wrong = |method: &str| {
        let error = fails(
            &format!(
                "{STORE}struct Bad {{\n    {method}\n    fn write(key: string, value: string): bool => true\n}}\necho use(Bad())"
            ),
            "KS_CONTRACT",
        );
        assert_eq!(error["requirement"], "read", "{error}");
        assert!(error["related"]["start"].is_u64(), "{error}");
        assert!(error["relatedFile"].is_string(), "{error}");
        assert!(error["start"].as_u64() > error["related"]["start"].as_u64());
    };
    wrong("fn read(key: int): string => \"x\"");
    wrong("fn read(key: string): int => 1");
    wrong("fn read(name: string): string => \"x\"");
    wrong("fn read(key: string, more: int): string => \"x\"");
    wrong("fn read(key?: string): string => \"x\"");
    let missing = fails(
        &format!(
            "{STORE}struct Bad {{ fn read(key: string): string => \"x\" }}\nlet held: Store = Bad()"
        ),
        "KS_CONTRACT",
    );
    assert_eq!(missing["requirement"], "write", "{missing}");
}

#[test]
fn a_contract_exposes_only_its_methods_and_cannot_be_forged() {
    fails(
        &format!("{STORE}let held: Store = Fake(log: [])\necho held->extra()"),
        "KS_METHOD",
    );
    fails(
        &format!("{STORE}let held: Store = Fake(log: [])\necho held->toJson()"),
        "KS_METHOD",
    );
    fails(
        &format!("{STORE}let held: Store = Fake(log: [])\necho held.log"),
        "KS_FIELD",
    );
    fails(&format!("{STORE}echo Store()"), "KS_CALL");
    fails(
        &format!("{STORE}echo use({{read: fn(key) => \"x\", write: fn(key, value) => true}})"),
        "KS_FIELD",
    );
    fails(
        &format!("{STORE}fn raw(): any => 1\necho use(raw())"),
        "KS_TYPE",
    );
    fails(&format!("{STORE}echo use(null)"), "KS_NULLABLE");
    fails(
        &format!("{STORE}let xs: list<Store> = [Real(prefix: \"a\")]"),
        "KS_CONTRACT",
    );
}

#[test]
fn a_contract_holds_signatures_only() {
    fails("interface A { fn f(): int\n name: string }", "KS_SYNTAX");
    fails(
        "interface A { fn f(): int\n fn g(): int => 1 }",
        "KS_SYNTAX",
    );
    fails("struct A { fn f(): int }", "KS_SYNTAX");
    fails("interface A { fn f(x?: int): int }", "KS_SYNTAX");
    fails("interface A { fn f(x: Missing): int }", "KS_TYPE");
}

#[test]
fn migrate_leaves_a_contract_spelled_interface() {
    let script = Script::new(&format!("{STORE}echo 1"));
    let report = script.invoke("migrate", &["--dry-run"], 0);
    assert_eq!(report["edits"], 0, "{report}");
    assert_eq!(report["blocked"].as_array().unwrap().len(), 0, "{report}");
}
