// Plan step 17: `->can(policy)` on a function guards every way of calling it.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const LIB: &str = r#"
export struct User { name: string, admin: bool }
export fn isAdmin(me: User): bool => me.admin
export fn selfAdmin(self: User): bool => self.admin
export fn remove(me: User): string->can(isAdmin) {
    echo "effect"
    return "removed"
}
export fn purge(self: User): string->can(selfAdmin) {
    echo "effect"
    return "purged"
}
export struct Door {
    label: string
    fn open(me: User): string->can(isAdmin) {
        echo "effect"
        return "opened"
    }
} catch => "swallowed"
export struct Gate {
    fn enter(me: User): string->can(isAdmin) => "entered"
}
"#;

// Each attempt is one way of calling a guarded function. Its own `catch` and
// `finally` sit inside the guard, so neither answers a refusal.
const MAIN: &str = r#"import './lib.kscript' as lib { User }
fn allow(me: User): bool => me.admin
fn drop(me: User): string->can(allow) {
    echo "effect"
    return "dropped"
} catch => "swallowed" finally { echo "effect" }
fn both(me: User): string->can(allow)->can(lib.isAdmin) => "both"
fn run(act: fn(User): string, me: User): string => act(me)
interface Opens { fn enter(me: User): string }
fn through(gate: Opens, me: User): string => gate->enter(me)
fn attempt(act: fn(): any) {
    try { echo act() } catch Forbidden as e { echo "refused" }
}
fn every(me: User) {
    attempt(fn() => drop(me))
    attempt(fn() => run(drop, me))
    let held = drop
    attempt(fn() => held(me))
    let dynamic: any = drop
    attempt(fn() => dynamic(me))
    attempt(fn() => [me]->map(drop))
    attempt(fn() => both(me))
    attempt(fn() => lib.remove(me))
    attempt(fn() => me->purge())
    let door = lib.Door(label: "d")
    attempt(fn() => door->open(me))
    attempt(fn() => through(lib.Gate(), me))
    fn inner(me: User): string->can(allow) => "inner"
    attempt(fn() => inner(me))
    let anon = fn(me: User)->can(allow) => "anon"
    attempt(fn() => anon(me))
}
every({name: "private-name", admin: false})
echo "--"
every({name: "ann", admin: true})"#;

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
            "ks-guards-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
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
        assert_eq!(
            output.status.code(),
            Some(if status == 3 {
                crate::support::stopped(args[0])
            } else {
                status
            }),
            "{output:?}"
        );
        let mut data: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            data["result"].take()
        } else {
            data["diagnostics"][0].take()
        }
    }

    // What `main.kscript` prints on the VM and as a standalone executable.
    fn both_backends(&self) -> String {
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
}

#[test]
fn every_way_of_calling_asks_the_policy() {
    let p = Project::new();
    p.put("lib.kscript", LIB);
    p.put("main.kscript", MAIN);
    let output = p.both_backends();
    let (refused, allowed) = output.split_once("\n--\n").unwrap();
    // Twelve ways, no body, catch or finally ran.
    assert_eq!(refused.lines().collect::<Vec<_>>(), vec!["refused"; 12]);
    assert!(!allowed.contains("refused"), "{allowed}");
    assert!(!allowed.contains("swallowed"), "{allowed}");
    for result in [
        "dropped",
        "[dropped]",
        "both",
        "removed",
        "purged",
        "opened",
        "entered",
        "inner",
        "anon",
    ] {
        assert!(allowed.lines().any(|l| l == result), "{result}: {allowed}");
    }
}

#[test]
fn a_composed_method_keeps_the_policy_of_its_own_module() {
    let p = Project::new();
    p.put(
        "trait.kscript",
        "fn allow(x: int): bool => false\nexport interface Gate { n: int, fn open(x: int): string->can(allow) => \"open\" }\n",
    );
    p.put(
        "main.kscript",
        r#"import './trait.kscript' { Gate }
fn allow(x: int): bool => true
struct Door with [Gate] {}
echo Door(n: 1)->open(1) catch Forbidden => "no""#,
    );
    assert_eq!(p.both_backends(), "no");
}

#[test]
fn an_uncaught_refusal_fails_without_the_values() {
    let p = Project::new();
    p.put(
        "main.kscript",
        "fn p(key: string): bool => false\nfn f(key: string)->can(p) { echo \"effect\" }\nf(\"s3cret\")",
    );
    let failure = p.invoke(&["run", "main.kscript"], 3);
    assert_eq!(failure["code"], "KS_THROW", "{failure}");
    assert!(!failure.to_string().contains("s3cret"), "{failure}");
}

#[test]
fn a_guard_that_cannot_be_trusted_does_not_compile() {
    let p = Project::new();
    let body = "fn f(x: int): int->can(p) => x";
    for (source, code) in [
        // The caller would choose the policy.
        (
            "fn p(x: int): bool => true\nfn f(p: any, x: int): int->can(p) => x".to_owned(),
            "KS_NAME",
        ),
        (body.to_owned(), "KS_CALL"),
        (format!("fn p(x: int): any => true\n{body}"), "KS_SIGNATURE"),
        (
            format!("fn p(x: int): bool? => true\n{body}"),
            "KS_SIGNATURE",
        ),
        (
            format!("fn p(y: int): bool => true\n{body}"),
            "KS_SIGNATURE",
        ),
        (format!("fn p(x: string): bool => true\n{body}"), "KS_TYPE"),
        (
            "fn p(x: int): bool => true\nfn f(x?: int)->can(p) { echo x }".to_owned(),
            "KS_NULLABLE",
        ),
        (
            "interface S { fn open(x: int): string->can(p) }".to_owned(),
            "KS_SYNTAX",
        ),
        (
            "interface S { fn open(x: int)->can(p) }".to_owned(),
            "KS_SYNTAX",
        ),
        (
            format!("{body}\nfn q(x: int): int->can(fn() => true) => x"),
            "KS_SYNTAX",
        ),
        (
            format!("{body}\nfn q(x: int): int->can(p, x) => x"),
            "KS_SYNTAX",
        ),
    ] {
        p.put("main.kscript", &source);
        let diagnostic = p.invoke(&["check", "main.kscript"], 3);
        assert_eq!(diagnostic["code"], json!(code), "{source}: {diagnostic}");
    }
}

// A route asks the same policy as a direct call, and a query value never
// reaches a guarded handler.
#[test]
fn a_route_and_a_direct_call_refuse_the_same_user() {
    let p = Project::new();
    p.put(
        "routes.kscript",
        r#"
export interface State { path: string, url: string, values: map }
export fn block(url: string, values: map): State => {path: "", url: url, values: values}
export fn get(self: State, path: string): State => {path: path, url: self.url, values: self.values}
export fn matches(self: State): bool => self.path == self.url
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
export fn pathParam(self: State, name: string): string? => self.path->contains(":" + name) ? param(self, name) : null
export fn reject(self: State, name: string): string => "reject " + name
export fn handle(self: State, value: string): string => value
export fn fail(self: State, err: map): string => err.type == "Forbidden" ? "403" : "500"
export fn finish(self: State): string => "miss"
"#,
    );
    p.put(
        "main.kscript",
        r#"import './routes.kscript' as routes
fn isOne(id: int): bool => id == 1
fn show(id: int): string->can(isOne) {
    echo "effect " + id->toString()
    return "shown"
}
fn serve(values: map): string {
    return routes("/t/:id", values) { get("/t/:id", show) }
}
echo serve({id: "2"})
echo show(2) catch Forbidden => "403"
echo serve({id: "x"})
echo serve({id: "1"})"#,
    );
    assert_eq!(p.both_backends(), "403\n403\nreject id\neffect 1\nshown");

    // A leaf that is not a route path answers `param` from the client, so
    // the policy may not read it.
    p.put(
        "main.kscript",
        "import './routes.kscript' as routes\nfn isAnn(name: string): bool => name == \"ann\"\nfn show(name: string = \"nobody\"): string->can(isAnn) => \"shown\"\nfn serve(): string {\n    return routes(\"secret\", {name: \"ann\"}) { get(\"secret\", show) }\n}",
    );
    let diagnostic = p.invoke(&["check", "main.kscript"], 3);
    assert_eq!(diagnostic["code"], "KS_ROUTE_PARAM", "{diagnostic}");

    let route =
        "fn serve(): string {\n    return routes(\"/t\", {id: \"1\"}) { get(\"/t\", show) }\n}";
    p.put(
        "main.kscript",
        &format!(
            "import './routes.kscript' as routes\nfn isOne(id: int): bool => id == 1\nfn show(id: int): string->can(isOne) => \"shown\"\n{route}"
        ),
    );
    let diagnostic = p.invoke(&["check", "main.kscript"], 3);
    assert_eq!(diagnostic["code"], "KS_ROUTE_PARAM", "{diagnostic}");
}
