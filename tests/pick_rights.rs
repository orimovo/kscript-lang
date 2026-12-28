//! A call where no type is written never runs a method that needs a right, and
//! picks only a type that the calling file could write. See `docs/language.md`,
//! "A type's own method wins".
#![cfg(feature = "host")]
use crate::support::program::Program;
use serde_json::Value;
use std::{fs, process::Command};

/// `acme/net` needs a right, `acme/help` has none and `acme/deep` is known to
/// `acme/help` alone.
fn project(main: &str) -> Program {
    // Locked before the calls are written, so that a test may expect a refusal.
    let program = Program::new(IMPORTS);
    for name in ["net", "help/deep"] {
        fs::create_dir_all(program.0.join(name)).unwrap();
    }
    let library = |name: &str, more: &str| {
        format!(
            r#"{{"schemaVersion":1,"name":"acme/{name}","kind":"library","version":"1.0.0","exports":{{".":"index.kscript"}}{more}}}"#
        )
    };
    let program = program
        .file(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/net":{"path":"net","service":true},"acme/help":{"path":"help"}}}"#,
        )
        .file("net/kscript.json", &library("net", ""))
        .file(
            "net/index.kscript",
            "export fn ping(key: string): string => \"sent {key}\"\n",
        )
        .file("help/deep/kscript.json", &library("deep", ""))
        .file(
            "help/deep/index.kscript",
            "export struct Far {\n    k: string\n    fn get(key: string): string => 'far'\n}\n",
        )
        .file(
            "help/kscript.json",
            &library("help", r#","dependencies":{"acme/deep":{"path":"deep"}}"#),
        )
        .file(
            "help/index.kscript",
            "import 'acme/deep' as deep
export fn read(x: any) => x->get('k')
export fn peek(x: any) => x->get('pin')
export fn save(x: any) => x->save()
export fn run(f: any) => f('k')
export fn far(): any => deep.Far(k: 'field')
",
        )
        .file(
            "vault.kscript",
            "import 'acme/net' as net
export struct Vault {
    k: string
    pin: private string = 'pin!1234'
    fn get(key: string): string => net.ping(key)
    fn save(): string => net.ping('saved')
}
",
        )
        .file("own.kscript", "export fn read(x: any) => x->get('k')\n");
    program.invoke("lock", &[], 0);
    program.file("main.kscript", main)
}

const IMPORTS: &str = "import 'acme/help' as help
import 'acme/net' as net
import './vault.kscript' as vault
import './own.kscript' as own
let v: vault.Vault = vault.Vault(k: 'field')
let loose: any = v
";

fn main(calls: &str) -> String {
    format!("{IMPORTS}{calls}")
}

/// The VM, a built program and native code print the same.
fn prints(calls: &str, expected: &[&str]) {
    let program = project(&main(calls));
    let expected = expected.join("\n");
    program.prints(&expected);
    let ran = native(&program);
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(ran.stdout, format!("{expected}\n").as_bytes());
}

fn native(program: &Program) -> std::process::Output {
    let binary = program
        .0
        .join(format!("native{}", std::env::consts::EXE_SUFFIX));
    program.invoke("build", &["--out", binary.to_str().unwrap(), "--native"], 0);
    Command::new(binary).output().unwrap()
}

/// All three stop with `code`, and say nothing that the value holds.
fn stops(calls: &str, code: &str) -> Value {
    let program = project(&main(calls));
    let (failed, built) = program.stops(code);
    let native = native(&program);
    let told = String::from_utf8(native.stderr).unwrap();
    assert_eq!(told.split_whitespace().next(), Some(code), "{told}");
    for text in [
        failed.to_string(),
        told,
        String::from_utf8(built.stderr).unwrap(),
    ] {
        // The pin: a temporary path has no `!`, so only the value can match.
        assert!(
            !text.contains("field") && !text.contains("pin!1234"),
            "{text}"
        );
    }
    failed
}

#[test]
fn a_package_that_cannot_write_the_type_keeps_the_built_in() {
    // It reads the field, and a private field stays hidden.
    prints(
        "echo help.read(loose)\necho help.peek(loose)\necho help.read(v)\n",
        &["field", "<hidden>", "field"],
    );
}

#[test]
fn a_package_gets_no_method_of_the_application_by_another_name() {
    stops("echo help.save(loose)\n", "KS_METHOD");
}

#[test]
fn a_written_type_runs_the_method_and_its_right() {
    prints(
        "echo v->get('k')\necho v->save()\n",
        &["sent k", "sent saved"],
    );
}

#[test]
fn a_call_that_could_write_the_type_stops_and_says_so() {
    stops("echo own.read(loose)\n", "KS_UNTYPED_CALL");
    stops("echo loose->save()\n", "KS_UNTYPED_CALL");
    // A function of the application is its code, whoever runs it.
    stops(
        "echo help.run(fn(k: string) => loose->get(k))\n",
        "KS_UNTYPED_CALL",
    );
}

#[test]
fn a_plain_map_is_not_taken_for_a_struct() {
    prints(
        "let plain: any = {k: 'map'}\necho own.read(plain)\necho help.run(fn(k: string) => plain->get(k))\n",
        &["map", "map"],
    );
}

#[test]
fn arguments_that_do_not_fit_the_method_get_the_built_in() {
    prints("echo loose->get('none', 'other')\n", &["other"]);
}

#[test]
fn a_function_that_uses_a_right_is_still_refused() {
    let program = project(&main("echo help.run(fn(k: string) => net.ping(k))\n"));
    let found = program.invoke("check", &[], 1);
    assert_eq!(found["code"], "KS_GRANT", "{found}");
}

#[test]
fn a_type_of_a_package_that_is_not_imported_gets_the_built_in() {
    prints("let far = help.far()\necho far->get('k')\n", &["field"]);
}

/// `check` says at the method that a caller without the type gets the built-in.
#[test]
fn a_method_with_the_name_of_a_built_in_and_a_right_is_noted() {
    let program = project(&main("echo v->get('k')\n"));
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("check")
        .arg(program.0.join("main.kscript"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    let notes: Vec<_> = found["result"]["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["code"] == "KS_BUILT_IN_NAME")
        .collect();
    // `get` has the name of a built-in, `save` has not.
    assert_eq!(notes.len(), 1, "{found}");
    assert_eq!(notes[0]["severity"], "warning", "{found}");
    assert_eq!(notes[0]["span"]["line"], 5, "{found}");
}

/// The arguments of a pick run like any code, so a right that they use is the
/// method's own.
#[test]
fn a_right_used_in_the_arguments_of_another_pick_counts() {
    for (method, call) in [
        ("fn load(s: string): string => s", "load(s: net.ping(key))"),
        (
            "fn load(s: string, loud: bool = false): string => s",
            "load(net.ping(key), loud: true)",
        ),
        ("fn count(s: string): string => s", "count(net.ping(key))"),
    ] {
        let program = project(&main(
            "import './sink.kscript' as sink\necho own.read(sink.open())\n",
        ))
        .file(
            "sink.kscript",
            &format!(
                "import 'acme/net' as net
struct Sink {{
    n: int
    {method}
}}
export struct Box {{
    inner: any
    fn get(key: string): string => this.inner->{call}
}}
export fn open(): Box => Box(inner: Sink(n: 1))
"
            ),
        );
        let (failed, _) = program.stops("KS_UNTYPED_CALL");
        assert!(!failed.to_string().contains("sent"), "{call}: {failed}");
        let ran = native(&program);
        assert!(
            !ran.status.success() && ran.stdout.is_empty(),
            "{call}: {ran:?}"
        );
    }
}

/// What an argument checks for its own call is not the method's to answer for.
#[test]
fn a_check_inside_an_argument_does_not_drop_the_method() {
    let program = project(&main(
        "import './checked.kscript' as checked\necho checked.run(checked.open(), 5)\n",
    ))
    .file(
        "checked.kscript",
        "export struct Box {
    n: int
    fn get(key: string): string => 'own'
}
fn name(i: int): string => 'n'
export fn open(): Box => Box(n: 1)
export fn run(x: any, v: any) => x->get(name(v))
",
    );
    program.prints("own");
    let ran = native(&program);
    assert_eq!(ran.stdout, b"own\n", "{ran:?}");
}

/// A parameter's type never reaches the code of an argument, so a picked call
/// checks nothing that the built-in would not.
#[test]
fn a_parameter_type_does_not_add_a_check_to_an_argument() {
    for argument in ["Page(value: v)", "make(v)", "{value: v}"] {
        let program = project(&main(
            "import './paged.kscript' as paged\necho paged.run(paged.open(), 'no')\n",
        ))
        .file(
            "paged.kscript",
            &format!(
                "struct Page<T> {{
    value: T
}}
export struct Box {{
    n: int
    fn set(k: string, value: Page<int>): string => 'own'
}}
fn make<T>(v: any): Page<T> => Page(value: v)
export fn open(): Box => Box(n: 1)
export fn run(x: any, v: any) => x->set('z', {argument})
"
            ),
        );
        program.prints("{n: 1, z: {value: no}}");
        let ran = native(&program);
        assert_eq!(
            ran.stdout, b"{n: 1, z: {value: no}}\n",
            "{argument}: {ran:?}"
        );
    }
}

/// An argument that calls nothing still takes its form from the parameter.
#[test]
fn a_written_out_argument_still_picks_the_method() {
    for (params, argument) in [
        ("page: Page", "{title: 'a'}"),
        ("f: fn(int): int", "fn(v: int): int => v + 1"),
    ] {
        let program = project(&main(
            "import './forms.kscript' as forms\necho forms.run(forms.open())\n",
        ))
        .file(
            "forms.kscript",
            &format!(
                "struct Page {{
    title: string
}}
export struct Box {{
    n: int
    fn take({params}): string => 'own'
}}
export fn open(): Box => Box(n: 1)
export fn run(x: any) => x->take({argument})
"
            ),
        );
        program.prints("own");
        let ran = native(&program);
        assert_eq!(ran.stdout, b"own\n", "{argument}: {ran:?}");
    }
}

/// The arguments of a picked call, and of the built-in beside it, run in the
/// order written.
#[test]
fn arguments_of_a_picked_call_run_in_the_order_written() {
    let program = project(&main(
        "import './ordered.kscript' as ordered\necho ordered.run(ordered.open())\necho ordered.plain()\n",
    ))
    .file(
        "ordered.kscript",
        "export struct Box {
    n: int
    fn set(key: any, value: any): string => \"${key}/${value}\"
    fn get(key: any): any => key
}
export fn open(): Box => Box(n: 1)
export fn run(x: any) {
    var keys = ['a', 'b']
    return x->set(keys, x->get(keys->pop()))
}
export fn plain() {
    var keys = ['a', 'b']
    let x: any = {n: 1}
    var out: any = [0]
    out = out->push(x->get(keys->pop()))
    return \"${x->set(keys->join('+'), x->get(keys->pop()))} ${out} ${keys}\"
}
",
    );
    program.prints("[a, b]/b\n{n: 1, a: null} [0, null] []");
    let ran = native(&program);
    assert_eq!(
        ran.stdout, b"[a, b]/b\n{n: 1, a: null} [0, null] []\n",
        "{ran:?}"
    );
}

/// Where the result of a picked call goes into a written type, a failure names
/// the method that ran. The built-in's own failures name nothing.
#[test]
fn a_type_failure_names_the_method_that_was_picked() {
    let wrong = |argument: &str| {
        project(&main(&format!(
            "import './named.kscript' as named\necho named.run({argument})\n"
        )))
        .file(
            "named.kscript",
            "export struct Box {
    n: int
    fn get(key: string): string => 'own'
}
export fn open(): Box => Box(n: 1)
export fn run(x: any) {
    let n: int = x->get('n')
    return n
}
",
        )
    };
    let program = wrong("named.open()");
    let (failed, built) = program.stops("KS_TYPE");
    assert!(failed.to_string().contains("Box.get"), "{failed}");
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(said.contains("Box.get"), "{said}");
    let ran = native(&program);
    let said =
        String::from_utf8_lossy(&ran.stderr).into_owned() + &String::from_utf8_lossy(&ran.stdout);
    assert!(!ran.status.success() && said.contains("Box.get"), "{ran:?}");

    let (failed, _) = wrong("{n: 'two'}").stops("KS_TYPE");
    assert!(!failed.to_string().contains("Box.get"), "{failed}");
    wrong("{n: 2}").prints("2");
}

/// A `catch` around the same call still takes the failure.
#[test]
fn a_picked_result_is_still_caught() {
    let program = project(&main(
        "import './caught.kscript' as caught\necho caught.run(caught.open())\necho caught.run({n: 2})\n",
    ))
    .file(
        "caught.kscript",
        "export struct Box {
    n: int
    fn get(key: string): string => 'own'
}
export fn open(): Box => Box(n: 1)
export fn run(x: any) {
    let n: int = x->get('n') catch => 7
    return n
}
",
    );
    program.prints("7\n2");
}

/// A built program carries both indexes of each instruction that names text.
#[test]
fn a_built_program_checks_and_names_as_the_vm_does() {
    let program = Program::new(
        "import './counted.kscript' as counted
echo counted.run(counted.open())
",
    )
    .file(
        "counted.kscript",
        "export struct Box {
    n: int
    fn get(key: string): int => 3
}
export fn open(): Box => Box(n: 1)
export fn run(x: any) {
    let n: int = x->get('n')
    return n
}
",
    );
    program.prints("3");

    let program = project(&main("echo 'first'\necho own.read(loose)\n"));
    let (_, built) = program.stops("KS_UNTYPED_CALL");
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(
        said.lines().any(|line| line.trim().starts_with("= get:")),
        "{said}"
    );
}

/// The receiver is read before the arguments, also where an argument changes
/// the variable, or the index, that it was read by.
#[test]
fn the_receiver_is_read_before_the_arguments() {
    let program = project(&main(
        "import './first.kscript' as first\necho first.named({n: 9})\necho first.placed({n: 9})\n",
    ))
    .file(
        "first.kscript",
        "export struct Box {
    n: int
    fn get(key: string): string => 'own'
    fn set(key: string, value: any): string => 'own'
}
export fn named(y: any) {
    var x: any = {a: 1}
    fn bump(v: any): any {
        x = {a: 2}
        return v
    }
    return x->set('z', bump(y->get('n')))
}
export fn placed(y: any) {
    var xs: any = [{a: 1}, {a: 2}]
    var i = 0
    fn bump(v: any): any {
        i = 1
        return v
    }
    return xs[i]->set('z', bump(y->get('n')))
}
",
    );
    program.prints("{a: 1, z: 9}\n{a: 1, z: 9}");
}

/// A literal beside another such call is built as the parameter's type, so the
/// method that takes it still runs.
#[test]
fn a_literal_beside_a_nested_call_keeps_the_parameter_type() {
    let program = project(&main(
        "import './typed.kscript' as typed\ntyped.run(typed.open(), {z: 'z'})\n",
    ))
    .file(
        "typed.kscript",
        "export struct In {
    a: int
}
export struct Page<T> {
    value: T
}
export struct Box {
    n: int
    fn get(key: string): string => 'z'
    fn set(key: any, value: In): string => 'own'
    fn take(key: any, value: Page<any>): string => 'own'
}
export fn open(): Box => Box(n: 1)
export fn run(x: any, y: any) {
    let a = 1
    echo x->set(y->get('z'), {a: a})
    echo x->set('z', {a: a})
    echo x->set(value: {a: a}, key: y->get('z'))
    echo x->take(y->get('z'), {value: a})
    echo x->take(value: {value: a}, key: y->get('z'))
}
",
    );
    program.prints("own\nown\nown\nown\nown");
}

/// Each nested call multiplies what is compiled, so a nest stops while building
/// and says what to do. Calls in a row and in the receiver nest nothing.
#[test]
fn calls_nested_too_deep_on_no_written_type_stop_the_build() {
    let project_with = |types: usize, body: &str| {
        let types: String = (0..types)
            .map(|i| {
                format!(
                    "export struct T{i} {{
    n: int
    fn put(key: string, value: any): int => {i}
    fn map(f: any): int => {i}
}}
"
                )
            })
            .collect();
        project(&main("import './nest.kscript' as nest\necho 'built'\n"))
            .file("nest.kscript", &format!("{types}{body}"))
    };
    let nest = |depth: usize, wrap: fn(String) -> String| {
        let mut call = "1".to_owned();
        for _ in 0..depth {
            call = wrap(call);
        }
        format!("export fn run(x: any) => {call}\n")
    };
    let args: fn(String) -> String = |inner| format!("x->put('a', {inner})");
    let functions: fn(String) -> String = |inner| format!("x->map(fn(v) => {inner})");
    for (types, wrap, fits) in [(1, args, 8), (3, args, 4), (1, functions, 8)] {
        project_with(types, &nest(fits, wrap)).prints("built");
        for depth in [fits + 1, 20] {
            let program = project_with(types, &nest(depth, wrap));
            let started = std::time::Instant::now();
            let failed = program.invoke("check", &[], 1);
            assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
            assert_eq!(failed["code"], "KS_LIMIT", "{failed}");
            assert!(failed.to_string().contains("nest.kscript"), "{failed}");
        }
    }
    let chain = format!("export fn run(x: any) => x{}\n", "->put('a', 1)".repeat(40));
    project_with(3, &chain).prints("built");
}
