//! A `type` block may hold methods after its rules. They mean what methods of
//! an interface mean, and go wherever the type is imported.
use crate::support::program::Program;

const STEPS: &str = r#"export type Step with [string] {
    pattern: /^[a-z]+$/

    /// Loud.
    fn shout(): string => this->upper()
    fn reverse(): string => "mine"
    fn again(times: int = 2): string => this->repeat(times)
    fn twice(): string => this->again(2)
}
export type Long with [Step] {
    min: 2
    fn whisper(): string => this->shout()->lower()
}
"#;

#[test]
fn a_method_of_a_type_goes_with_the_type() {
    let main = r#"import "./steps.kscript" as steps
struct Job { step: steps.Step, next?: steps.Step }
let job = Job(step: "go")
echo job.step->shout()
echo job.step->twice()
echo job.step->again(times: 3)
echo job.step->upper()
echo job.next?->shout()
"#;
    Program::new(main)
        .file("steps.kscript", STEPS)
        .prints("GO\ngogo\ngogogo\nGO\nnull");
}

#[test]
fn a_method_of_the_type_wins_over_a_built_in_one() {
    let main = r#"import "./steps.kscript" as steps
let step: steps.Step = "go"
echo step->reverse()
let plain = "go"
echo plain->reverse()
"#;
    Program::new(main)
        .file("steps.kscript", STEPS)
        .prints("mine\nog");
}

#[test]
fn a_type_made_on_a_type_has_its_methods() {
    let main = r#"import "./steps.kscript" as steps
let long: steps.Long = "ok"
echo long->whisper()
echo long->shout()
"#;
    Program::new(main)
        .file("steps.kscript", STEPS)
        .prints("ok\nOK");
}

#[test]
fn every_base_of_a_type_takes_methods() {
    let main = r#"type Small with [int] { max: 9, fn twice(): int => this * 2 }
type Rate with [float] { fn half(): float => this / 2.0 }
type Price with [money] { min: GBP0.00, fn doubled(): money => this + this }
type Wait with [duration] { fn twice(): duration => this + this }
type Names with [list<string>] {
    max: 3
    fn head(): string => this[0]
}
let small: Small = 4
echo small->twice()
let rate: Rate = 3.0
echo rate->half()
let price: Price = GBP2.50
echo price->doubled()
let wait: Wait = 2s
echo wait->twice()
let names: Names = ["a", "b"]
echo names->head()
"#;
    Program::new(main).prints("8\n1.5\nGBP5.00\n4s\na");
}

#[test]
fn writing_this_follows_the_rules_of_the_type_and_of_the_binding() {
    let grows = r#"type Step with [string] {
    pattern: /^[a-z]+$/
    fn grow(by: string) { this = this + by }
}
var step: Step = "a"
step->grow("b")
echo step
"#;
    Program::new(grows).prints("ab");
    let (failed, _) = Program::new(&grows.replace("\"b\"", "\"b\" + \"1\"")).stops("KS_REFINEMENT");
    assert_eq!(failed["span"]["line"], 3, "{failed}");
    let fixed = grows.replace("var step", "let step");
    let refused = Program::new(&fixed).invoke("check", &[], 1);
    assert_eq!(refused["code"], "KS_IMMUTABLE", "{refused}");
}

#[test]
fn what_a_type_block_refuses() {
    let cases = [
        ("fn min(): int => 1", "KS_SYNTAX", "name of a type rule"),
        (
            "fn a(): int => 1\n    fn a(): int => 2",
            "KS_SYNTAX",
            "Duplicate",
        ),
        ("fn a(): int => 1\n    max: 2", "KS_SYNTAX", "rules first"),
        ("shout: 1", "KS_SYNTAX", "rules and then methods"),
        ("fn a(): string;", "KS_SYNTAX", "rules and then methods"),
        ("fn a(): int => this", "KS_TYPE", ""),
        (
            "fn a(): int => 1\n}\nfn a(self: T): int => 2\nfn z() {",
            "KS_DUPLICATE",
            "method a",
        ),
    ];
    for (body, code, says) in cases {
        let source = format!("type T with [string] {{\n    {body}\n}}\necho 1\n");
        let refused = Program::new(&source).invoke("check", &[], 1);
        assert_eq!(refused["code"], code, "{body}: {refused}");
        assert!(
            refused["message"].as_str().unwrap().contains(says),
            "{refused}"
        );
    }
    let field = "struct S { a: string with { max: 3, fn f(): int => 1 } }\necho 1\n";
    let refused = Program::new(field).invoke("check", &[], 1);
    assert_eq!(refused["code"], "KS_SYNTAX", "{refused}");
}

#[test]
fn a_value_that_is_not_of_the_type_has_no_such_method() {
    let main = "import \"./steps.kscript\" as steps\nlet plain = \"go\"\necho plain->shout()\n";
    let project = Program::new(main).file("steps.kscript", STEPS);
    let refused = project.invoke("check", &[], 1);
    assert_eq!(refused["code"], "KS_METHOD", "{refused}");
    assert_eq!(refused["span"]["line"], 3, "{refused}");
}

#[cfg(feature = "ide")]
#[test]
fn completion_offers_the_methods_of_an_imported_type() {
    for (kind, value) in [("Step", "go"), ("Long", "go")] {
        let main = format!(
            "import \"./steps.kscript\" as steps\nlet step: steps.{kind} = \"{value}\"\necho step->"
        );
        let project = Program::new(&main).file("steps.kscript", STEPS);
        let at = main.len().to_string();
        let items = project.run(&["complete", "main.kscript", &at])["result"]["items"].take();
        let items = items.as_array().unwrap();
        for name in ["shout", "again", "reverse"] {
            assert!(
                items.iter().any(|item| item == &format!("{name}()")),
                "{kind}: {items:?}"
            );
        }
    }
}

#[test]
fn a_value_that_lost_its_type_says_why_the_method_fails() {
    let main = "import \"./steps.kscript\" as steps\nlet job: steps.Step = \"go\"\nlet many = [job]\necho many[0]->shout()\n";
    let project = Program::new(main).file("steps.kscript", STEPS);
    let failed = project.invoke("run", &[], 3);
    assert_eq!(failed["code"], "KS_METHOD", "{failed}");
    let said = failed["message"].as_str().unwrap();
    assert!(said.contains("`shout` of `Step`"), "{failed}");
}

/// A build with the editor tools reports every warning.
#[cfg(feature = "lsp")]
#[test]
fn check_warns_of_a_value_that_lost_its_type() {
    let main = "import \"./steps.kscript\" as steps\nlet job: steps.Step = \"go\"\nlet many = [job]\necho many[0]->shout()\n";
    let project = Program::new(main).file("steps.kscript", STEPS);
    let warned = project.invoke("check", &[], 0)["diagnostics"][0].take();
    assert_eq!(warned["code"], "KS_TYPE_LOST", "{warned}");
    assert_eq!(warned["severity"], "warning", "{warned}");
    assert_eq!(warned["span"]["line"], 4, "{warned}");
    let failed = project.invoke("run", &[], 3);
    assert_eq!(failed["message"], warned["message"], "{failed}");
    // A struct's method is found when the call runs, so there is nothing to
    // warn of, unless a type has the name too.
    let other = "struct Z { n: int = 1\n fn foo(): int => 2 }\nlet x: any = Z()\necho x->foo()\n";
    let found = Program::new(other).invoke("check", &[], 0)["diagnostics"].take();
    assert!(!found.to_string().contains("KS_TYPE_LOST"), "{found}");
    let both = format!("struct Z {{ fn shout(): int => 2 }}\n{main}");
    let both = both.replacen("import \"./steps.kscript\" as steps\n", "", 1);
    let both = format!("import \"./steps.kscript\" as steps\n{both}");
    let project = Program::new(&both).file("steps.kscript", STEPS);
    let found = project.invoke("check", &[], 0)["diagnostics"].take();
    assert!(found.to_string().contains("may not be found"), "{found}");
    // A line may allow it, as any warning.
    let allowed = main.replace("echo many", "// kscript: allow KS_TYPE_LOST\necho many");
    let project = Program::new(&allowed).file("steps.kscript", STEPS);
    let found = project.invoke("check", &[], 0)["diagnostics"].take();
    assert!(!found.to_string().contains("KS_TYPE_LOST"), "{found}");
    // A built-in that no type has a method of the name of is no sign.
    let built_in = main.replace("->shout()", "->upper()");
    let quiet = Program::new(&built_in).file("steps.kscript", STEPS);
    let found = quiet.invoke("check", &[], 0)["diagnostics"].take();
    assert!(!found.to_string().contains("KS_TYPE_LOST"), "{found}");
}

#[cfg(feature = "lsp")]
#[test]
fn check_tells_where_a_built_in_answers_for_a_lost_type() {
    let main = r#"type Step with [string] {
    fn reverse(): string => "mine"
    fn indexOf(x: string): int => 7
}
let step: Step = "ab"
let many = [step]
echo step->reverse()
echo many[0]->reverse()
echo many[0]->indexOf("a")
let untyped: any = step
echo untyped->reverse()
fn turned(value: any): any => value->reverse()
echo turned(step)
let typed: Step = untyped
echo typed->reverse()
echo many[0]->upper()
"#;
    let found = Program::new(main).invoke("check", &[], 0)["diagnostics"].take();
    let lines: Vec<_> = found
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "KS_TYPE_LOST")
        .map(|d| d["span"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [8, 9, 11, 12], "{found}");
    assert!(
        found
            .to_string()
            .contains("`Step` has its own `reverse`. The type of this value is not known"),
        "{found}"
    );
}

#[cfg(feature = "lsp")]
#[test]
fn a_struct_read_from_a_list_is_not_warned_of() {
    let main = r#"struct Z { n: int = 1
    fn foo(): int => 2 }
let l = [Z()]
echo l[0]->foo()
echo l->map(fn(z) => z->foo())
"#;
    let found = Program::new(main).invoke("check", &[], 0)["diagnostics"].take();
    assert!(!found.to_string().contains("KS_TYPE_LOST"), "{found}");
    Program::new(main).prints("2\n[2]");
}
