// Plan step 14 (part 2): `private set` and `private` struct fields. Only the
// declaring file sets them, data never does, and a `private` value never
// leaves its cover.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const SECRET: &str = "sk-zq9-never-shown";

const MODELS: &str = r#"export struct User {
    owner: string
    balance: private set int = 0
    secret?: private string
    fn deposit(amount: int): User => User(owner: this.owner, balance: this.balance + amount, secret: this.secret->reveal())
    fn check(guess: string): bool => (this.secret->reveal() ?? "") == guess
}
export fn open(owner: string): User => User(owner: owner, balance: 5, secret: "sk-zq9-never-shown")
export fn literal(owner: string): User => {owner: owner, balance: 7}
export struct Account { user: User, count: int = 0 }
"#;

const HEAD: &str = "import './models.kscript' as m\nlet u = m.open(\"ann\")\n";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-private-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        project.put("models.kscript", MODELS);
        project.put("main.kscript", source);
        project
    }

    // `main.kscript` importing the models, with an opened user `u`.
    fn using(body: &str) -> Self {
        Self::new(&format!("{HEAD}{body}\n"))
    }

    fn put(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    fn invoke(&self, command: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(command)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            json["result"].take()
        } else {
            json["diagnostics"][0].take()
        }
    }

    fn invoke_status(&self, command: &str) -> Option<i32> {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(command)
            .arg(self.0.join("main.kscript"))
            .output()
            .unwrap()
            .status
            .code()
    }

    fn binary(&self) -> PathBuf {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let _ = fs::remove_file(&binary);
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        binary
    }

    fn native(&self) -> std::process::Output {
        Command::new(self.binary()).output().unwrap()
    }

    // The VM and the standalone executable print the same lines.
    fn parity(&self, expected: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let native = self.native();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }

    // A failure at run time has the same code in both, and no value in it.
    fn vm_fails(&self, code: &str) {
        self.invoke("check", &[], 0);
        let failed = self.invoke("run", &[], 3);
        assert_eq!(failed["code"], code, "{failed}");
        assert!(!failed.to_string().contains(SECRET), "{failed}");
    }

    fn parity_fails(&self, code: &str) {
        self.vm_fails(code);
        let native = self.native();
        let stderr = String::from_utf8(native.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
        assert!(!stderr.contains(SECRET), "{stderr}");
    }

    // The diagnostic covers the last `offending` text of `source`.
    fn rejects(source: &str, code: &str, offending: &str) {
        let project = Self::new(source);
        let found = project.invoke("check", &[], 3);
        assert_eq!(found["code"], code, "{source}\n{found}");
        let start = source.rfind(offending).unwrap();
        assert_eq!(found["start"], start, "{source}\n{found}");
        assert_eq!(found["end"], start + offending.len(), "{source}\n{found}");
        assert!(!found.to_string().contains(SECRET), "{found}");
    }
}

#[test]
fn the_declaring_file_sets_them_and_others_read_private_set() {
    Project::using(
        r#"let rich = u->deposit(10)
echo rich.balance
echo rich->check("sk-zq9-never-shown")
echo m.literal("bo").balance
echo m.User(owner: "cy").balance
let same: m.User = rich
fn read(user: m.User) => user.balance
echo read(same)
let a = m.Account(user: rich)
echo a.user.balance
let copy: any = rich
echo read(copy)"#,
    )
    .parity("15\ntrue\n7\n0\n15\n15\n15");
}

#[test]
fn no_other_output_shows_a_private_value() {
    let app = Project::using(
        r#"echo u
echo u->toJson()
echo u->withHidden()->toJson()
echo u->withHidden([.owner])->toJson()
echo [u]->withHidden()->toJson()
let a: any = u
echo a->toJson()
echo a.secret
echo a->withHidden()->toJson()"#,
    );
    let shown = r#"{"balance":5,"owner":"ann"}"#;
    app.parity(&format!(
        "{{balance: 5, owner: ann, secret: <hidden>}}\n{shown}\n{shown}\n{shown}\n[{shown}]\n{shown}\n<hidden>\n{shown}"
    ));
}

#[test]
fn dynamic_paths_cannot_reveal_a_private_value() {
    let mut cases = Cases::default();
    for body in [
        "let a: any = u\necho a.secret->reveal()",
        "let a: any = u\nlet k = \"secret\"\necho a[k]->reveal()",
        "let a: any = u\nlet s: any = a.secret\necho s->reveal()",
        "let a: any = u\nlet copy: any = a->merge({balance: 1})\necho copy.secret->reveal()",
        "let a: any = u\nfor k, v in a {\n    if k == \"secret\" => echo v->reveal()\n}",
    ] {
        cases.rejects_private("", body);
    }
    cases.rejects_private("fn id(v: any) => v\n", "echo id(u).secret->reveal()");
    cases.verify_models();
    // Every other way out refuses a hidden value already.
    for body in [
        "let a: any = u\nlet s: string = a.secret",
        "let a: any = u\necho \"{a.secret}\"",
        "let a: any = u\necho a.secret == \"x\"",
        "let a: any = u\necho a.secret->toJson()",
        "let a: any = u\necho a.secret->hide()->reveal()",
    ] {
        let project = Project::using(body);
        let failed = project.invoke("run", &[], 3);
        assert!(!failed.to_string().contains(SECRET), "{failed}");
    }
}

#[test]
fn input_supplying_a_private_field_is_rejected_at_every_boundary() {
    const HOSTILE: &str = r#"'{"owner":"eve","balance":999999}'->parseJson()"#;
    const SECRET_INPUT: &str = r#"'{"owner":"eve","secret":"sk-zq9-never-shown"}'->parseJson()"#;
    let mut cases = Cases::default();
    for input in [HOSTILE, SECRET_INPUT] {
        cases.rejects_private("", &format!("let x: m.User = {input}"));
        cases.rejects_private(
            "fn use(x: m.User) => x.owner\n",
            &format!("echo use({input})"),
        );
        cases.rejects_private(
            "fn make(v: any): m.User => v\n",
            &format!("echo make({input})"),
        );
        cases.rejects_private("", &format!("let xs: list<m.User> = [{input}]"));
        cases.rejects_private(
            "",
            &format!("let a: m.Account = {{user: {input}, count: 0}}"),
        );
        cases.rejects_private("", &format!("let a = m.Account(user: {input})"));
        cases.rejects_private(
            &format!("struct Box {{ inner: m.User }}\nfn raw(): any => {{inner: {input}}}\n"),
            "let b: Box = raw()",
        );
    }
    cases.verify_models();
}

#[test]
fn a_write_outside_the_file_fails_the_next_check() {
    let mut cases = Cases::default();
    for copy in [
        "a->merge({balance: 9})",
        "a->set(key, 9)",
        "a->merge({owner: \"eve\"})",
        "a->merge({})->set(\"owner\", \"eve\")",
    ] {
        cases.rejects_private(
            "",
            &format!("let a: any = u\nlet key = \"balance\"\nlet x: m.User = {copy}"),
        );
    }
    cases.rejects_private(
        "",
        "var a: any = u\nlet k = \"balance\"\na[k] = 9\nlet x: m.User = a",
    );
    cases.rejects_private("", "var a: any = u\na.balance += 9\nlet x: m.User = a");
    cases.verify_models();
}

#[test]
fn a_caught_failure_names_the_field_and_not_its_value() {
    Project::using(
        r#"fn report(e: any): m.User? {
    echo e
    echo e.code
    for f in e.errors {
        echo "{f.path} {f.code}"
    }
    return null
}
let x: m.User? = '{"owner":"eve","balance":999999,"secret":"sk-zq9-never-shown"}'->parseJson() catch Type => report(err)
"#,
    )
    .parity(
        "{code: KS_PRIVATE, errors: [{code: KS_PRIVATE, expected: int, path: balance}, {code: KS_PRIVATE, expected: hidden string?, path: secret}], expected: int, message: Invalid value type, path: balance, type: Type}\nKS_PRIVATE\nbalance KS_PRIVATE\nsecret KS_PRIVATE",
    );
}

#[test]
fn a_lookalike_struct_never_passes_for_the_real_one() {
    let lookalike = r#"export struct User {
    owner: string
    balance: private set int = 0
}
export fn forge(): User => User(owner: "eve", balance: 999999)
"#;
    for body in [
        "let x: m.User = fake.forge()",
        "let a: any = fake.forge()\nlet x: m.User = a",
        "fn raw(): any => fake.forge()\nlet x: list<m.User> = [raw()]",
        "let a: any = fake.forge()\nlet x = m.Account(user: a)",
    ] {
        let app = Project::new(&format!(
            "import './models.kscript' as m\nimport './fake.kscript' as fake\n{body}\n"
        ));
        app.put("fake.kscript", lookalike);
        app.parity_fails("KS_PRIVATE");
    }
    // Composing the type gives none of its private fields a value.
    let app = Project::new(
        "import './models.kscript' as m\nstruct Mine with [m.User] {}\nfn raw(): any => Mine(owner: \"eve\", secret: null)\nlet x: m.User = raw()\n",
    );
    let failed = app.invoke("run", &[], 3);
    assert_eq!(failed["code"], "KS_PRIVATE", "{failed}");
}

#[test]
fn a_value_becomes_a_struct_that_composes_its_type() {
    let ticket = "export struct Ticket {\n    row: private set int\n    seat: private set int\n    fn label(): string => \"{this.row}-{this.seat}\"\n}\nexport fn sell(row: int): Ticket => Ticket(row: row, seat: 4)\n";
    let app = |body: &str| {
        let project = Project::new(&format!("import './ticket.kscript' as t\n{body}\n"));
        project.put("ticket.kscript", ticket);
        project
    };
    let front = "struct Front with [t.Ticket] { rule row <= 3 }\nstruct Order { seat: Front, name: string }\n";
    // Data keeps its own check, and the value its file made passes it.
    app(&format!(
        "{front}let sent: map = \\{{seat: t.sell(2), name: \"ann\"\\}}\nlet order: Order = sent\necho order.seat->label()\necho order.seat.row"
    ).replace("\\", ""))
    .parity("2-4\n2");
    let refused = |value: &str| {
        app(&format!("{front}fn raw(): any => {value}\nfn report(e: any): Front? {{\n    echo \"{{e.errors->map(.path)->join(\",\")}}/{{e.errors->map(.code)->join(\",\")}}\"\n    return null\n}}\nlet seat: Front? = raw() catch Type => report(err)"))
            .invoke("run", &[], 0)["output"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(refused("t.sell(9)"), "/KS_REFINEMENT");
    // Data, a changed copy and a type that only looks the same do not pass.
    assert_eq!(
        refused("{row: 2, seat: 4}"),
        "row,seat/KS_PRIVATE,KS_PRIVATE"
    );
    assert_eq!(
        refused("t.sell(2)->set(\"ro\" + \"w\", 1)"),
        "row,seat/KS_PRIVATE,KS_PRIVATE"
    );
    // The other way, and a type with a private field of its own, stay refused.
    for body in [
        "struct Front with [t.Ticket] {}\nlet seat: Front = t.sell(2)\nlet raw: any = seat\nlet back: t.Ticket = raw",
        "struct Front with [t.Ticket] { mine?: private set int }\nfn raw(): any => t.sell(2)\nlet seat: Front = raw()",
    ] {
        app(body).parity_fails("KS_PRIVATE");
    }
}

#[test]
fn tagged_enum_marks_are_unchanged_and_a_struct_is_no_variant() {
    Project::using(
        r##"enum Event { joined(who: m.User) }
let e = Event.joined(who: u)
fn name(v: Event) => match v {
    Event.joined(who) => who.owner
}
let a: any = e
echo name(a)
enum Other { tagged(note: Note) }
struct Note { id: int, stamp?: private set int }
enum Third { made(note: Note) }
echo Third.decode('{"#tag":"made","note":{"id":1}}'->parseJson()) != null"##,
    )
    .parity("ann\ntrue");
    Project::using(
        r##"enum Event { joined(who: m.User) }
let x = Event.decode('{"#tag":"joined","who":{"owner":"eve","balance":9}}'->parseJson())"##,
    )
    .parity_fails("KS_PRIVATE");
    Project::using("enum Event { joined(who: m.User) }\nlet a: any = u\nlet e: Event = a")
        .parity_fails("KS_TYPE");
}

#[test]
fn naming_a_private_field_elsewhere_is_a_compile_error() {
    for (body, offending) in [
        ("let x = m.User(owner: \"a\", balance: 9)", "balance: 9"),
        (
            "let x = m.User(owner: \"a\", secret: \"b\")",
            "secret: \"b\"",
        ),
        ("let x = m.User(\"a\", 9)", "9"),
        ("let x: m.User = {owner: \"a\", balance: 9}", "balance"),
        (
            "fn f(x: m.User) => x.owner\necho f({owner: \"a\", balance: 9})",
            "balance",
        ),
        ("echo u.secret", "secret"),
        ("echo u?.secret", "secret"),
        ("echo u[\"secret\"]", "\"secret\""),
        ("echo u->get(\"secret\")", "\"secret\""),
        ("echo u->set(\"balance\", 9)", "\"balance\""),
        ("var x = u\nx.balance = 9", "\"balance\""),
        ("echo u->withHidden([.secret])->toJson()", ".secret"),
    ] {
        // An assignment has no key expression, so only its code is compared.
        if body.starts_with("var x") {
            let found = Project::using(body).invoke("check", &[], 3);
            assert_eq!(found["code"], "KS_PRIVATE", "{found}");
            continue;
        }
        Project::rejects(&format!("{HEAD}{body}\n"), "KS_PRIVATE", offending);
    }
    for body in ["let f = m.User", "let f = [\"a\"]->map(m.User)"] {
        let found = Project::using(body).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_PRIVATE", "{found}");
    }
}

#[test]
fn a_constructor_with_private_fields_is_not_a_value_in_its_own_file() {
    let found = Project::new(
        "struct S { a: private set int = 0, fn get() => this.a }\nlet f = S\necho f(9)\n",
    )
    .invoke("check", &[], 3);
    assert_eq!(found["code"], "KS_PRIVATE", "{found}");
}

#[test]
fn data_in_the_declaring_file_is_no_more_trusted() {
    for input in [
        "let x: S = '{\"a\":9}'->parseJson()",
        "fn raw(): any => {a: 9}\nlet x: S = raw()",
    ] {
        Project::new(&format!("struct S {{ a: private set int = 0 }}\n{input}\n"))
            .parity_fails("KS_PRIVATE");
    }
    // Saying the field in a literal is the file setting it.
    Project::new(
        "struct S { a: private set int = 0 }\nfn raw(): any => 9\nlet x: S = {a: raw()}\necho x.a\n",
    )
    .parity("9");
}

#[test]
fn composed_and_generic_structs_keep_the_marks() {
    let base = "export struct Owned {\n    by: string\n    seq: private set int = 1\n    token: private string = \"sk-zq9-never-shown\"\n    fn peek(): bool => this.token->reveal() != \"\"\n}\n";
    let app = Project::new(
        "import './b.kscript' as b\nstruct Note with [b.Owned] { text: string }\nlet n = Note(by: \"ann\", text: \"hi\")\necho n.seq\necho n->peek()\necho n\n",
    );
    app.put("b.kscript", base);
    app.parity("1\ntrue\n{by: ann, seq: 1, text: hi, token: <hidden>}");
    for body in [
        "let n = Note(by: \"a\", text: \"h\", seq: 9)",
        "let n: Note = {by: \"a\", text: \"h\", seq: 9, token: \"t\"}",
        "let n = Note(by: \"a\", text: \"h\")\necho n.token",
    ] {
        let app = Project::new(&format!(
            "import './b.kscript' as b\nstruct Note with [b.Owned] {{ text: string }}\n{body}\n"
        ));
        app.put("b.kscript", base);
        let found = app.invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_PRIVATE", "{body} {found}");
    }
    let generic = "export struct Box<T> {\n    value: T\n    reads: private set int = 0\n    fn touch(): Box<T> => {value: this.value, reads: this.reads + 1}\n}\n";
    let app = Project::new(
        "import './g.kscript' as g\nlet b = g.Box(value: 4)\necho b->touch().reads\nlet c: g.Box<int> = b\necho c.reads\n",
    );
    app.put("g.kscript", generic);
    app.parity("1\n0");
    let app = Project::new(
        "import './g.kscript' as g\nlet b = g.Box(value: 4)\nlet c: g.Box<int> = '{\"value\":1,\"reads\":9}'->parseJson()\n",
    );
    app.put("g.kscript", generic);
    app.parity_fails("KS_PRIVATE");
}

#[test]
fn private_hidden_is_a_syntax_error() {
    for (field, offending) in [
        ("private hidden string", "private hidden"),
        ("hidden private string", "hidden private"),
    ] {
        let source = format!("struct S {{ a: {field} }}\n");
        let found = Project::new(&source).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_SYNTAX", "{found}");
        assert_eq!(found["start"], source.find(offending).unwrap(), "{found}");
    }
    // `private` stays an ordinary field name, and `set` an ordinary word.
    Project::new("struct S { private: int, set: int }\necho S(private: 1, set: 2).set\n")
        .parity("2");
}

#[test]
fn spans_count_bytes_over_multibyte_and_crlf_text() {
    let source = "import './models.kscript' as m\r\nlet café = \"né → ☕\"\r\nlet u = m.open(café)\r\necho u.secret\r\n";
    Project::rejects(source, "KS_PRIVATE", "secret");
    let source = "import './models.kscript' as m\r\n// ☕ né\r\nlet x = m.User(owner: \"né\", balance: 9)\r\n";
    Project::rejects(source, "KS_PRIVATE", "balance: 9");
}

#[test]
fn field_rules_still_apply() {
    Project::new(
        "struct S { n: private set int with { min: 3 } = 3, p: private string with { min: 2 } = \"ok\" }\nfn run(v: any) => S(n: v)\necho run(5).n\necho run(1).n\n",
    )
    .parity_fails("KS_REFINEMENT");
    let found = Project::new(
        "struct S { p: private string with { min: 2 } = \"ok\" }\nfn run(v: any) => S(p: v)\necho run(\"a\")\n",
    )
    .invoke("run", &[], 3);
    assert_eq!(found["code"], "KS_REFINEMENT", "{found}");
}

#[test]
fn discovery_leaves_private_fields_out() {
    let app = Project::new("import './models.kscript' as m\necho 1\n");
    let found = app.invoke("describe", &[], 0);
    let types = found["types"].as_array().unwrap();
    let user = types.iter().find(|t| t["name"] == "User").unwrap();
    assert!(user["fields"].get("secret").is_none(), "{user}");
    assert_eq!(user["access"]["balance"], "privateSet", "{user}");
    assert!(!found.to_string().contains(SECRET), "{found}");
}

// A private value is never looked at by anything another file writes, so the
// same program behaves the same whatever the value is.
fn vault(secret: &str, pin: i64) -> String {
    format!(
        "export struct User {{\n    owner: string\n    secret?: private string\n    pin?: private int\n}}\nexport struct Holder {{ user: User, n: int = 0 }}\nexport fn open(): User => User(owner: \"ann\", secret: \"{secret}\", pin: {pin})\n"
    )
}

// Compare exit status and either the output or the diagnostic code.
#[derive(Debug, PartialEq, Eq)]
struct Observation {
    status: Option<i32>,
    text: String,
}

fn observed(body: &str, secret: &str, pin: i64) -> (Project, Observation) {
    let app = Project::new(&format!(
        "import './vault.kscript' as m\nlet a: any = m.open()\n{body}\n"
    ));
    app.put("vault.kscript", &vault(secret, pin));
    let run = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("run")
        .arg(app.0.join("main.kscript"))
        .output()
        .unwrap();
    let json: Value = serde_json::from_slice(&run.stdout).unwrap();
    let vm = json["result"]["output"]
        .as_str()
        .or(json["diagnostics"][0]["code"].as_str())
        .unwrap()
        .to_owned();
    assert!(!json.to_string().contains(secret), "{json}");
    if json["diagnostics"][0]["code"].is_string() && run.status.code() != Some(3) {
        panic!("{body}\n{json}");
    }
    (
        app,
        Observation {
            status: run.status.code(),
            text: vm,
        },
    )
}

fn compare(body: &str) -> (Project, Observation) {
    let (_, low) = observed(body, "aaaa-first-value", 1);
    let (app, high) = observed(body, SECRET, 4321);
    assert_eq!(low, high, "{body}");
    (app, high)
}

fn blind(body: &str) -> String {
    let (app, vm) = compare(body);
    // A program that does not compile has no standalone form.
    if app.invoke_status("check") == Some(0) {
        verify(app.native(), &vm, body);
    }
    vm.text
}

fn verify(native: std::process::Output, vm: &Observation, body: &str) {
    assert_eq!(native.status.code(), vm.status, "{body}");
    let text = if native.status.success() {
        String::from_utf8(native.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    } else {
        let stderr = String::from_utf8(native.stderr).unwrap();
        assert!(!stderr.contains(SECRET), "{stderr}");
        stderr.split_whitespace().next().unwrap().to_owned()
    };
    assert_eq!(text, vm.text, "{body}");
}

// Keep each top-level script for both VM inputs and the compiler check.
// Each probe still starts a new process when sharing the native build.
// Fast builds, optimised runs and Linux on main build the original scripts.
#[derive(Default)]
struct Cases(Vec<(String, String, Observation)>);

impl Cases {
    fn check(&mut self, declarations: &str, body: &str, standalone: bool) -> String {
        let source = format!("{declarations}{body}");
        let (app, vm) = compare(&source);
        if standalone {
            app.invoke("check", &[], 0);
            if crate::support::batch_native() {
                let text = vm.text.clone();
                self.0.push((declarations.to_owned(), body.to_owned(), vm));
                return text;
            }
            verify(app.native(), &vm, &source);
        }
        vm.text
    }

    fn rejects_private(&mut self, declarations: &str, body: &str) {
        let app = Project::using(&format!("{declarations}{body}"));
        if !crate::support::batch_native() {
            app.parity_fails("KS_PRIVATE");
            return;
        }
        app.vm_fails("KS_PRIVATE");
        self.0.push((
            declarations.to_owned(),
            body.to_owned(),
            Observation {
                status: Some(3),
                text: "KS_PRIVATE".to_owned(),
            },
        ));
    }

    fn verify_models(self) {
        self.verify_with("models.kscript", "let u = m.open(\"ann\")");
    }

    fn verify(self) {
        self.verify_with("vault.kscript", "let a: any = m.open()");
    }

    fn verify_with(self, model_file: &str, setup: &str) {
        if self.0.is_empty() {
            return;
        }
        // Modules isolate repeated type and function names. Start a fresh
        // process per case so a failing probe cannot suppress later probes.
        let app = Project::new("");
        app.put("vault.kscript", &vault(SECRET, 4321));
        let mut imports = String::new();
        let mut calls = String::new();
        for (i, (decl, body, _)) in self.0.iter().enumerate() {
            let module = format!(
                "import './{model_file}' as m\n{decl}export fn probe() {{\n{setup}\n{body}\n}}\n"
            );
            app.put(&format!("case{i}.kscript"), &module);
            imports += &format!("import './case{i}.kscript' as c{i}\n");
            calls += &format!("if pick == {i} {{ c{i}.probe() }}\n");
        }
        app.put(
            "main.kscript",
            &format!("{imports}fn main(pick: int) {{\n{calls}}}\n"),
        );
        let program = app.binary();
        for (i, (decl, body, vm)) in self.0.iter().enumerate() {
            let out = Command::new(&program).arg(i.to_string()).output().unwrap();
            verify(out, vm, &format!("{decl}{body}"));
        }
    }
}

#[test]
fn another_structs_rules_never_see_a_private_value() {
    let mut cases = Cases::default();
    for rules in [
        "pin?: int with { min: 4000 }",
        "pin?: int with { max: 4000 }",
        "pin?: hidden int with { min: 4000 }",
        "secret?: string with { pattern: \"sk-zq.*\" }",
        "secret?: hidden string with { pattern: \"sk-zq.*\" }",
        "secret?: string with { min: 17 }",
        "secret?: int",
        "pin?: string",
        "pin?: int",
        "secret?: hidden any",
        "pin?: private int with { min: 4000 }",
    ] {
        let decl = format!("struct P {{ {rules} }}\n");
        for use_it in [
            "let x: P = a",
            "fn f(x: P) => 1\necho f(a)",
            "let x: list<P> = [a]",
            "struct W { inner: P }\nlet x: W = {inner: a}",
            "fn f(v: any): P => v\nlet x = f(a)",
        ] {
            // One form per rule is also built, which covers both checkers.
            let got = cases.check(
                &decl,
                &format!("{use_it}\necho \"passed\""),
                use_it == "let x: P = a",
            );
            assert_eq!(got, "KS_PRIVATE", "{rules} {use_it}");
        }
        let got = cases.check(
            &format!("{decl}fn report(e: any): P? {{\n    echo e\n    return null\n}}\n"),
            "let x: P? = a catch Type => report(err)",
            true,
        );
        assert!(got.contains("KS_PRIVATE"), "{rules} {got}");
    }
    cases.verify();
}

#[test]
fn a_private_value_taken_out_of_its_struct_passes_no_rule() {
    for body in [
        "type Big with [int] { min: 4000 }\nlet x: Big = a.pin",
        "type Sk with [string] { pattern: \"sk-.*\" }\nlet x: Sk = a.secret",
        "type Sk with [string] { pattern: \"sk-.*\" }\nlet x: list<Sk> = [a.secret]",
        "struct P { v: int with { min: 4000 } }\nlet x: P = {v: a.pin}",
        "struct P { v: int with { min: 4000 } }\nlet x = P(v: a.pin)",
        "struct P { v?: private int with { min: 4000 } }\nlet x: P = {v: a.pin}",
        "struct P { v?: private int with { min: 4000 } }\nlet x = P(v: a.pin)",
        "struct P { v?: private set string with { pattern: \"sk-.*\" } }\nlet x: P = {v: a.secret}",
        "enum E { one(v: int) }\nlet x = E.one(v: a.pin)",
    ] {
        let got = blind(&format!("{body}\necho \"passed\""));
        assert!(got == "KS_PRIVATE" || got == "KS_HIDDEN", "{body} {got}");
    }
}

#[test]
fn nothing_else_tells_private_values_apart() {
    let mut cases = Cases::default();
    for body in [
        "echo a.pin == 4321",
        "echo a.pin == null",
        "echo a.pin < 10",
        "echo [a.pin, 1]->sortBy(fn(v: any) => v)",
        "echo [a.pin]->contains(4321)",
        "echo [1, 2]->contains(a.pin)",
        "echo [a.pin, 1]->unique()",
        "let k = {}->set(a.secret, 1)",
        "echo {\"aaaa-first-value\": 1}[a.secret]",
        "echo [1, 2][a.pin]",
        "if a.pin { echo \"yes\" }",
        "echo a.pin ?? 0",
        "echo match a.pin {\n    4321 => \"hit\"\n    _ => \"miss\"\n}",
        "for i in 0..a.pin { echo i }",
        "echo a.pin + 1",
        "echo a.secret->startsWith(\"sk\")",
        "echo \"sk-zq9-never-shown\"->startsWith(a.secret)",
        "echo a.secret->type()",
        "echo a.secret->isHidden()",
        "let s: string = a.secret",
        "let s: hidden string = a.secret\necho s->reveal()",
        "echo a->withHidden()->toJson()",
        "echo a->toJson()",
        "echo a",
        "echo a == m.open()",
    ] {
        cases.check("", body, true);
    }
    for decl in [
        "struct K { secret?: any, pin?: any }\n",
        "struct K { owner: string }\n",
    ] {
        cases.check(decl, "let x: K = a\necho x", true);
    }
    cases.verify();
}

#[test]
fn a_private_value_still_serves_its_own_type() {
    let got = blind(
        "let u: m.User = a\nlet again: any = u\nlet v: m.User = again\nlet h = m.Holder(user: v)\nlet w: any = h\nlet x: m.Holder = w\necho x.user",
    );
    assert_eq!(got, "{owner: ann, pin: <hidden>, secret: <hidden>}");
    // Looking at it as an unrelated struct leaves the real type intact.
    let got = blind(
        "struct Other { owner: string, mine?: private set int }\nlet o: Other = a\nlet u: m.User = o\nlet v: m.User = a\necho v.owner",
    );
    assert!(got == "ann" || got == "KS_PRIVATE", "{got}");
    let got = blind(
        "struct Other { owner: string, secret?: any, pin?: any, mine?: private set int }\nlet o: Other = a\nlet u: m.User = o\necho u.owner",
    );
    assert_eq!(got, "ann");
    // The every-field report skips the owner's covered fields.
    let got = blind(
        "let u = a->set(\"owner\", 5)\nfn report(e: any): m.User? {\n    echo e.errors\n    return null\n}\nlet x: m.User? = u catch Type => report(err)",
    );
    assert!(got.contains("KS_PRIVATE"), "{got}");
}

#[test]
fn a_private_field_cannot_be_a_type_parameter() {
    for field in ["private T", "private list<T>"] {
        let found =
            Project::new(&format!("struct Box<T> {{ value?: {field} }}\n")).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_TYPE", "{found}");
    }
    Project::new("struct Box<T> { value: private set T }\necho Box(value: 4).value\n").parity("4");
}
