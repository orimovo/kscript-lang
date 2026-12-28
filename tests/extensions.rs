use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

impl Project {
    fn new(library: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-extensions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        project.write("tools.kscript", library);
        project
    }

    fn write(&self, file: &str, source: &str) {
        fs::write(self.0.join(file), source).unwrap();
    }

    fn invoke(&self, action: &str, args: &[&str], failure: Option<&str>) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.kscript"])
            .args(args)
            .output()
            .unwrap();
        let mut result: Value = serde_json::from_slice(&output.stdout).unwrap();
        if let Some(code) = failure {
            assert_eq!(
                output.status.code(),
                Some(crate::support::stopped(action)),
                "{result}"
            );
            assert_eq!(result["diagnostics"][0]["code"], code, "{result}");
            result["diagnostics"][0].take()
        } else {
            assert!(output.status.success(), "{result}");
            result["result"].take()
        }
    }

    fn complete(&self, source: &str) -> Value {
        let (prefix, suffix) = source.split_once('▏').unwrap();
        self.write("main.kscript", &format!("{prefix}{suffix}"));
        self.invoke("complete", &[&prefix.len().to_string()], None)
    }

    fn parity(&self, expected: &str) {
        assert_eq!(self.invoke("run", &["--locked"], None)["output"], expected);
        let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
        self.invoke("build", &["--out", &binary, "--locked"], None);
        let output = Command::new(self.0.join(binary)).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const IMPORT: &str = "import './tools.kscript' as tools\n";
const TOOLS: &str = "
export fn decorate(self: string, n: int = 2, (prefix: string | suffix: string)?, loud?: bool): string {
    let word = (prefix ?? '') + self->repeat(n) + (suffix ?? '')
    return (loud ?? false) ? word->upper() : word
}
export fn doubled(self: int): int => self * 2
export fn readable(self: string): string => self
fn hidden(self: string): string => self
export fn ordinary(value: string): string => value";

#[test]
fn extensions_compile_to_direct_calls_and_evaluate_the_receiver_once() {
    let p = Project::new(TOOLS);
    p.write(
        "main.kscript",
        &format!(
            "{IMPORT}fn source(): string {{ echo 'once'; return 'go' }}
             echo source()->decorate(suffix: '!', loud)->readable()
             echo 'hi'->decorate(1, prefix: 'a ', not loud)
             echo 20->doubled() + 2
             echo tools.decorate('hi', 1)"
        ),
    );
    p.invoke("lock", &[], None);
    let code = p.invoke("bytecode", &["--locked"], None);
    let ops = code["bodies"][0]["instructions"].as_array().unwrap();
    assert_eq!(
        ops.iter()
            .filter(|i| i["op"].as_str().unwrap().starts_with("Call("))
            .count(),
        6
    );
    assert!(
        ops.iter()
            .all(|i| !i["op"].as_str().unwrap().starts_with("Method("))
    );
    assert!(
        code["layouts"]
            .as_array()
            .unwrap()
            .contains(&json!([0, 3, 4, 1]))
    );
    p.parity("once\nGOGO!\na hi\n42\nhi");
}

const CONFIG: &str = "
export interface Setup { name: string }
export type Id with [int] { min: 1 }
export enum Mode { dev, prod }
export fn setup(): Setup => {name: 'dev'}
export fn withName(self: Setup, name: string): Setup => {name: name}
export fn label(self: Setup): string => self.name
export fn labelId(self: Id): int => self + 1
export fn labelMode(self: Mode): string => self->upper()
export fn twice(self: int): int => self * 2";

#[test]
fn named_receivers_preserve_type_identity_and_base_methods() {
    let p = Project::new(CONFIG);
    p.write(
        "main.kscript",
        &format!(
            "{IMPORT}echo tools.setup()->withName(name: 'prod')->label()
             let id: tools.Id = 3
             echo id->labelId()
             echo id->twice()
             echo id->abs()
             echo tools.Mode.prod->labelMode()"
        ),
    );
    p.invoke("lock", &[], None);
    p.parity("prod\n4\n6\n3\nPROD");
}

#[test]
fn named_extensions_resolve_in_the_defining_module_for_calls_and_completion() {
    let p = Project::new(CONFIG);
    p.write(
        "extra.kscript",
        "import './tools.kscript' as config
         export interface Setup { name: string }
         export enum Mode { dev, prod }
         export type Id with [int] { min: 1 }
         export fn display(self: config.Setup): string => self.name
         export fn label(self: Setup): string => 'extra'",
    );
    let imports = format!("{IMPORT}import './extra.kscript' as extra\n");
    p.write(
        "main.kscript",
        &format!(
            "{imports}let a = tools.setup()
             let b: extra.Setup = {{name:'dev'}}
             echo a->display()
             echo a->label()
             echo b->label()"
        ),
    );
    assert_eq!(p.invoke("run", &[], None)["output"], "dev\ndev\nextra");
    for (binding, method) in [
        ("let x: extra.Setup = {name:'dev'}", "display"),
        ("let x: extra.Mode = 'dev'", "labelMode"),
        ("let x: extra.Id = 1", "labelId"),
        ("let x = {name:'dev'}", "label"),
        ("let x = 'dev'", "labelMode"),
        ("let x = 1", "labelId"),
    ] {
        let prefix = format!("{imports}{binding}\necho ");
        let expr = format!("x->{method}()");
        p.write("main.kscript", &format!("{prefix}{expr}"));
        let error = p.invoke("check", &[], Some("KS_METHOD"));
        let at = prefix.len() + "x->".len();
        assert_eq!(error["start"], at);
        assert_eq!(error["end"], at + method.len());
        let completion = p.complete(&format!("{prefix}x->{method}▏"));
        assert_eq!(completion["items"], json!([]), "{binding}");
    }
    for (tail, items) in [
        ("let a = tools.setup(); echo a->disp▏", json!(["display()"])),
        ("fn f(x: tools.Setup) => x->withName(▏", json!(["name: "])),
        ("fn f(x: extra.Setup) => x->withName(▏", json!([])),
        ("fn f(x: Setup) => x->withN▏", json!([])),
        ("fn f(x: tools.Mode) => x->label▏", json!(["labelMode()"])),
        ("fn f(x: tools.Id) => x->label▏", json!(["labelId()"])),
        ("fn f(x: tools.Id) => x->twi▏", json!(["twice()"])),
    ] {
        assert_eq!(
            p.complete(&format!("{imports}{tail}"))["items"],
            items,
            "{tail}"
        );
    }
}

#[test]
fn named_extensions_cannot_override_other_visible_methods() {
    let p = Project::new(CONFIG);
    p.write(
        "extra.kscript",
        "import './tools.kscript' as config
         export fn label(self: config.Setup): string => 'extra'
         export fn twice(self: config.Id): int => 42
         export fn abs(self: config.Id): int => 42",
    );
    let prefix = format!(
        "{IMPORT}import './extra.kscript' as extra\nlet a = tools.setup()\nlet n: tools.Id = 1\necho "
    );
    for expr in ["a->label", "n->twice", "n->abs"] {
        p.write("main.kscript", &format!("{prefix}{expr}()"));
        p.invoke("check", &[], Some("KS_METHOD_AMBIGUOUS"));
        assert_eq!(p.complete(&format!("{prefix}{expr}▏"))["items"], json!([]));
    }
}

#[test]
fn extension_eligibility_is_local_to_the_calling_module_and_receiver() {
    let p = Project::new(TOOLS);
    p.write(
        "wrapper.kscript",
        &format!("{IMPORT}export fn local(): int => 2->doubled()"),
    );
    let wrapper = "import './wrapper.kscript' as wrapper\n";
    p.write("main.kscript", &format!("{wrapper}echo wrapper.local()"));
    assert_eq!(p.invoke("run", &[], None)["output"], "4");
    for source in [
        format!("{wrapper}echo 2->doubled()"),
        format!("{IMPORT}echo 'two'->doubled()"),
        format!("{IMPORT}echo 'hello'->hidden()"),
        format!("{IMPORT}echo 'hello'->ordinary()"),
    ] {
        p.write("main.kscript", &source);
        p.invoke("check", &[], Some("KS_METHOD"));
    }
    // A function of the calling file is its own method.
    p.write(
        "main.kscript",
        "fn doubled(self: int): int => self * 2\necho 2->doubled()",
    );
    assert_eq!(p.invoke("run", &[], None)["output"], "4");
    for params in [
        "self?: int",
        "self: int = 3",
        "self|alt: int",
        "self: any",
        "n: int, self: int",
    ] {
        p.write(
            "tools.kscript",
            &format!("export fn test({params}): int => 1"),
        );
        p.write("main.kscript", &format!("{IMPORT}echo 2->test()"));
        p.invoke("check", &[], Some("KS_METHOD"));
    }
}

#[test]
fn conflicting_extensions_need_explicit_qualification() {
    let p = Project::new(TOOLS);
    p.write(
        "more.kscript",
        "export fn doubled(self: int): int => 99\nexport fn trim(self: string): string => 'oops'",
    );
    let imports = format!("{IMPORT}import './more.kscript' as more\n");
    for (expr, other) in [("2->doubled()", "tools"), ("' x '->trim()", "core")] {
        let prefix = format!("{imports}// π\necho ");
        p.write("main.kscript", &format!("{prefix}{expr}"));
        let diagnostic = p.invoke("check", &[], Some("KS_METHOD_AMBIGUOUS"));
        let message = diagnostic["message"].as_str().unwrap();
        assert!(
            message.contains("more") && message.contains(other),
            "{diagnostic}"
        );
        assert_eq!(diagnostic["start"], prefix.len());
        assert_eq!(diagnostic["end"], prefix.len() + expr.len());
    }
    p.write(
        "main.kscript",
        &format!("{imports}echo tools.doubled(2) + more.doubled(2)"),
    );
    assert_eq!(p.invoke("run", &[], None)["output"], "103");
    for expr in ["let x = 2; echo x->dou▏", "let x = 'x'; echo x->tri▏"] {
        assert_eq!(p.complete(&format!("{imports}{expr}"))["items"], json!([]));
    }
}

#[test]
fn dispatch_distinguishes_receiver_types_and_preserves_boolean_arguments() {
    let p = Project::new(
        "export fn tagged(self: bool, other: bool): bool => self and other
         export fn worth(self: list<int>): int => self.length",
    );
    p.write(
        "other.kscript",
        "export fn tagged(self: int): string => 'integer'",
    );
    let imports = format!("{IMPORT}import './other.kscript' as other\n");
    p.write(
        "main.kscript",
        &format!(
            "{imports}fn check(self: bool): bool => true->tagged(self)
             echo check(false)
             echo 2->tagged()
             let xs: list<int> = [1, 2]
             echo xs->worth()"
        ),
    );
    assert_eq!(p.invoke("run", &[], None)["output"], "false\ninteger\n2");
    for (tail, items) in [
        ("echo 2->tag▏", json!(["tagged()"])),
        ("echo true->tagged(▏", json!(["other"])),
        ("echo 'str'->tag▏", json!([])),
        ("fn f(xs: list<int>) => xs->wo▏", json!(["worth()"])),
        ("fn f(xs: list<string>) => xs->wo▏", json!([])),
    ] {
        assert_eq!(
            p.complete(&format!("{imports}{tail}"))["items"],
            items,
            "{tail}"
        );
    }
}

#[test]
fn receiver_occupies_slot_zero_and_argument_errors_keep_source_ranges() {
    let p = Project::new(TOOLS);
    for (arg, code) in [
        ("self: 'again'", "KS_DUPLICATE"),
        ("missing: 1", "KS_LABEL"),
        ("prefix: 'x', suffix: 'y'", "KS_GROUP_CONFLICT"),
        ("n: 'abc'", "KS_TYPE"),
    ] {
        let prefix = format!("{IMPORT}// π\necho 'a'->decorate(");
        p.write("main.kscript", &format!("{prefix}{arg})"));
        let diagnostic = p.invoke("check", &[], Some(code));
        let offending = match code {
            "KS_GROUP_CONFLICT" => "suffix: 'y'",
            "KS_TYPE" => "'abc'",
            _ => arg,
        };
        let end = prefix.len() + arg.len();
        assert_eq!(diagnostic["start"], end - offending.len(), "{diagnostic}");
        assert_eq!(diagnostic["end"], end, "{diagnostic}");
    }
}

#[test]
fn completion_respects_signatures_argument_groups_and_the_graph_lock() {
    let p = Project::new(TOOLS);
    let prefix = format!("{IMPORT}// π\nfn f(word: string) => word->");
    assert_eq!(
        p.complete(&format!("{prefix}dec▏錯()")),
        json!({"start":prefix.len(),"end":prefix.len()+"dec錯".len(),"items":["decorate"]})
    );
    for (tail, items) in [
        ("dec▏", json!(["decorate()"])),
        ("dou▏", json!([])),
        ("hid▏", json!([])),
        ("ord▏", json!([])),
        ("decorate(▏", json!(["n: ", "prefix: ", "suffix: ", "loud"])),
        ("decorate(1, prefix: 'x', ▏", json!(["loud"])),
        ("decorate(not lo▏ud)", json!(["loud"])),
    ] {
        assert_eq!(
            p.complete(&format!("{prefix}{tail}"))["items"],
            items,
            "{tail}"
        );
    }
    p.write("main.kscript", &format!("{prefix}decorate()"));
    p.invoke("lock", &[], None);
    // An edit to the application's own module needs no lock refresh.
    p.write("tools.kscript", &format!("{TOOLS}\n// edit"));
    assert_eq!(
        p.complete(&format!("{prefix}dec▏"))["items"],
        json!(["decorate()"])
    );
    assert_eq!(
        p.complete(&format!("{prefix}upp▏"))["items"],
        json!(["upper()"])
    );
}
