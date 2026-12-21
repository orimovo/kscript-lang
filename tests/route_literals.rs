// Plan step 17: typed route literals and `[guards, handler]` route lists.
// The routes block is a host block library, like the others.
#![cfg(feature = "host")]
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const ROUTES: &str = r#"
export interface State { path: string, url: string, token: string, values: map, body: map?, denied: int, groups: list }
export fn block(url: string, values: map, token: string = "ann", body: map? = null): State => {path: "", url: url, token: token, values: values, body: body, denied: 0, groups: []}
fn at(self: State, path: string, groups: list, denied: int): State => {path: path, url: self.url, token: self.token, values: self.values, body: self.body, denied: denied, groups: groups}
export fn group(self: State, prefix: string): State => at(self, "", self.groups->push(prefix), self.denied)
export fn leaveGroup(self: State): State => at(self, "", self.groups->pop(), self.denied)
export fn get(self: State, path: string): State => at(self, self.groups->join("") + path, self.groups, self.denied)
export fn post(self: State, path: string): State => get(self, path)
export fn matches(self: State): bool => self.path == self.url and self.denied == 0
export fn request(self: State): Request => {token: self.token}
export interface Request { token: string }
export fn input(self: State): map? => self.body
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
export fn pathParam(self: State, name: string): string? => self.path->contains(":" + name) ? param(self, name) : null
export fn guardUse(self: State, allowed: bool, failure: int = 403): State {
    if allowed or not matches(self) { return self }
    return at(self, self.path, self.groups, failure)
}
export fn reject(self: State, name: string): string => "reject " + name
export fn unauthorized(self: State, name: string): string => "401 " + name
export fn invalid(self: State, err: map): string => "422 " + err.path
export fn handle(self: State, value: string): string => value
export fn fail(self: State, err: map): string => err.type == "Forbidden" ? "403" : "500 " + err.type
export fn finish(self: State): string => self.denied > 0 ? "denied {self.denied}" : "miss"
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-literals-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let p = Self(dir.canonicalize().unwrap());
        p.put("routes.kscript", ROUTES);
        p
    }

    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }

    fn invoke(&self, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut data: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            data["result"].take()
        } else {
            data["diagnostics"][0].take()
        }
    }

    // What `source` prints on the VM and as a standalone executable.
    fn both_backends(&self, source: &str) -> String {
        self.put("main.kscript", source);
        let output = self.invoke(&["run", "main.kscript"], 0)["output"]
            .as_str()
            .unwrap()
            .to_owned();
        let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
        self.invoke(&["build", "main.kscript", "--out", &exe], 0);
        let native = Command::new(self.0.join(&exe)).output().unwrap();
        assert!(native.status.success(), "{native:?}");
        assert_eq!(native.stdout, format!("{output}\n").as_bytes());
        output
    }

    // The diagnostic code and the text its span covers.
    fn rejected(&self, source: &str) -> (String, String) {
        self.put("main.kscript", source);
        let d = self.invoke(&["check", "main.kscript"], 3);
        let [start, end] = ["start", "end"].map(|k| d[k].as_u64().unwrap() as usize);
        (
            d["code"].as_str().unwrap().to_owned(),
            source[start..end].to_owned(),
        )
    }
}

const HEAD: &str = "import './routes.kscript' as routes\n";

#[test]
fn a_typed_segment_rejects_bad_input_before_the_handler() {
    let p = Project::new();
    let source = format!(
        r#"{HEAD}type Small with [int] {{ max: 9 }}
fn show(user: int): string {{
    echo "effect"
    return "user " + user->toString()
}}
fn plain(): string {{
    echo "effect"
    return "plain"
}}
fn serve(url: string, values: map): string => routes(url, values) {{
    get(/users/:user<int>, show)
    get(/unread/:n<Small>, plain)
    get(/block/:id<uuid>) {{ return "block" }}
    group(/teams/:team<int>) {{
        get(/members/:user<int>, show)
    }}
    get(/files/:rest*<string>, plain)
    get(/, plain)
}}
echo serve("/users/:user", {{user: "7"}})
echo serve("/users/:user", {{user: "secret-7"}})
echo serve("/unread/:n", {{n: "3"}})
echo serve("/unread/:n", {{n: "30"}})
echo serve("/block/:id", {{id: "nope"}})
echo serve("/teams/:team/members/:user", {{team: "1", user: "2"}})
echo serve("/teams/:team/members/:user", {{team: "x", user: "2"}})
echo serve("/files/:rest*", {{rest: "a/b"}})
echo serve("/", {{}})"#
    );
    assert_eq!(
        p.both_backends(&source),
        "effect\nuser 7\nreject user\neffect\nplain\nreject n\nreject id\n\
         effect\nuser 2\nreject team\neffect\nplain\neffect\nplain"
    );
}

#[test]
fn a_listed_guard_cannot_be_skipped() {
    let p = Project::new();
    let source = format!(
        r#"{HEAD}fn first(): bool {{
    echo "first"
    return true
}}
fn isOne(user: int): bool {{
    echo "second"
    return user == 1
}}
fn never(): bool => false
fn show(user: int): string {{
    echo "effect"
    return "shown"
}}
fn serve(url: string, user: string): string => routes(url, {{user: user}}) {{
    get(/a/:user<int>, [first, isOne, show])
    group(/g) {{ post(/:user<int>, [never, show]) }}
    get(/public/:user<int>, [show])
}}
echo serve("/a/:user", "1")
echo serve("/a/:user", "2")
echo serve("/a/:user", "x")
echo serve("/g/:user", "1")
echo serve("/public/:user", "2")"#
    );
    assert_eq!(
        p.both_backends(&source),
        "first\nsecond\neffect\nshown\n\
         first\nsecond\ndenied 403\n\
         first\nreject user\n\
         denied 403\n\
         effect\nshown"
    );
}

#[test]
fn a_refused_caller_learns_nothing_about_the_body() {
    let p = Project::new();
    let source = format!(
        r#"{HEAD}interface NewNote {{ title: string }}
interface User {{ name: string }}
export fn provide(request: routes.Request): User? => {{name: request.token}}
import './auth.kscript' as auth
fn owns(me: auth.User): bool {{
    echo "asked"
    return me.name == "ann"
}}
fn save(input: NewNote, me: auth.User): string->can(owns) {{
    echo "effect"
    return "saved"
}}
fn serve(token: string, body: map?): string => routes("/n", {{}}, token, body) {{
    post(/n, save)
}}
echo serve("ann", {{title: "t"}})
echo serve("ann", {{}})
echo serve("ann", null)
echo serve("bob", {{title: "t"}})
echo serve("bob", {{}})
echo serve("bob", null)"#
    );
    p.put(
        "auth.kscript",
        "import './routes.kscript' as routes\nexport interface User { name: string }\nexport fn provide(request: routes.Request): User? => {name: request.token}\n",
    );
    let source = source.replace(
        "interface User { name: string }\nexport fn provide(request: routes.Request): User? => {name: request.token}\n",
        "",
    );
    // A valid request asks once. A bad or missing body asks before it answers.
    assert_eq!(
        p.both_backends(&source),
        "asked\neffect\nsaved\nasked\n422 title\nasked\nreject body\n\
         asked\n403\nasked\n403\nasked\n403"
    );
}

#[test]
fn a_refused_caller_learns_nothing_about_a_record() {
    let p = Project::new();
    p.put(
        "orm.kscript",
        r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn bind(self: Model, key: string): Self? => key == "7" ? {id: 7} : null
"#,
    );
    let source = format!(
        r#"{HEAD}import './orm.kscript' as model
model Note(table: "notes") {{ id: int }}
fn isOne(user: int): bool => user == 1
fn show(user: int, note: Note): string->can(isOne) => "shown"
fn never(): bool => false
fn shut(): string->can(never) => "shown"
fn serve(user: string, note: string): string => routes("/:user/:note", {{user: user, note: note}}) {{
    get(/:user<int>/:note<Note>, show)
}}
fn bare(x: string): string => routes("/a/:x", {{x: x}}) {{ get(/a/:x<int>, shut) }}
echo bare("1")
echo bare("zz")
echo serve("1", "7")
echo serve("1", "5")
echo serve("2", "7")
echo serve("2", "5")"#
    );
    assert_eq!(
        p.both_backends(&source),
        "403\n403\nshown\nreject note\n403\n403"
    );
}

#[test]
fn a_mistyped_literal_fails_at_the_literal() {
    let p = Project::new();
    let app = |body: &str| {
        format!(
            "{HEAD}fn show(user: int): string => \"u\"\nfn yes(user: string): bool => true\n\
             fn serve(): string => routes(\"/\", {{}}) {{\n    {body}\n}}\n"
        )
    };
    for (body, code, at) in [
        (
            "get(/u/:user<string>, show)",
            "KS_ROUTE_PARAM",
            ":user<string>",
        ),
        (
            "get(/u/:user<int>, [yes, show])",
            "KS_ROUTE_PARAM",
            ":user<int>",
        ),
        ("get(/u/:user, show)", "KS_ROUTE_PARAM", ":user"),
        ("get(/u/:user<int>c, show)", "KS_SYNTAX", ":user<int>c"),
        ("get(/u/a<b>c, show)", "KS_SYNTAX", "a<b>c"),
        (
            "get(/u/:user<list<int>>, show)",
            "KS_SYNTAX",
            ":user<list<int>>",
        ),
        (
            "get(/u/:x<int>/:x<int>) { return \"x\" }",
            "KS_ROUTE_PARAM",
            ":x<int>",
        ),
        (
            "get(/u/:user<int>, [show]) { return \"x\" }",
            "KS_SIGNATURE",
            "[show]",
        ),
        ("get(/u/:user<int>, [])", "KS_SIGNATURE", "[]"),
    ] {
        assert_eq!(p.rejected(&app(body)), (code.into(), at.into()), "{body}");
    }
    let (code, _) = p.rejected(&app("get(/u/:user<Nope>, show)"));
    assert_eq!(code, "KS_TYPE");
    // Outside a route's path, a literal is nothing.
    let source = "fn f(path: string): string => path\necho f(/users)\n";
    assert_eq!(p.rejected(source), ("KS_SYNTAX".into(), "/users".into()));
}

#[test]
fn a_slash_elsewhere_still_divides_or_comments() {
    let p = Project::new();
    let source = "struct Page<T> { item: T }\n\
        fn f(a: any, b: any): string => \"{a} {b}\"\n\
        let a = 8\nlet b = 2\n\
        echo f(a < b, a / b)\n\
        echo f(/* note */ a, // note\n    b)\n\
        echo f(a,\n    (b)\n    / 2)\n\
        echo f(a > b, a /\n    b)\n";
    assert_eq!(p.both_backends(source), "false 4.0\n8 2\n8 1.0\ntrue 4.0");
    let (code, _) = p.rejected("let a = 1\nlet b = 2\nlet c = 3\necho a<b>c\n");
    assert_eq!(code, "KS_SYNTAX");
}

#[test]
fn a_provided_type_cannot_type_a_segment() {
    let p = Project::new();
    p.put(
        "keys.kscript",
        "import './routes.kscript' as routes\nexport type Key with [string] { min: 3 }\nexport fn provide(request: routes.Request): Key? => request.token\n",
    );
    let app = |path: &str, handler: &str| {
        format!(
            "{HEAD}import './keys.kscript' as keys\n{handler}\nfn serve(): string => routes(\"/k/:key\", {{key: \"x\"}}) {{\n    get({path}, show)\n}}\necho serve()\n"
        )
    };
    for handler in [
        "fn show(key: keys.Key): string => key",
        "fn show(): string => \"read by nobody\"",
    ] {
        let source = app("/k/:key<keys.Key>", handler);
        assert_eq!(
            p.rejected(&source),
            ("KS_ROUTE_PARAM".into(), ":key<keys.Key>".into())
        );
        for args in [
            &["run", "main.kscript"][..],
            &["build", "main.kscript", "--out", "app"],
        ] {
            assert_eq!(p.invoke(args, 3)["code"], "KS_ROUTE_PARAM");
        }
    }
    // A string path keeps its meaning: the provider supplies the value.
    let source = app("\"/k/:key\"", "fn show(key: keys.Key): string => key");
    assert_eq!(p.both_backends(&source), "ann");
}
