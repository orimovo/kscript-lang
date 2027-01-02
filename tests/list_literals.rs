//! A list written in the program has the type of its items, where every item
//! has one and the same.
use crate::support::program::Program;

const TAKES: &str = "fn f(self: list<int>, by: int = 1): int => by\n\
fn deep(self: list<list<string>>, by: int = 1): int => by\n";

fn with(rest: &str) -> String {
    format!("{TAKES}{rest}")
}

#[test]
fn a_literal_and_a_let_or_const_of_one_take_named_arguments() {
    Program::new(&with(
        r#"echo [1]->f(by: 2)
let l = [1, 2]
echo l->f(by: 3)
const C = [1]
echo C->f(by: 4)
fn g(): int => C->f(by: 5)
echo g()
let words = [["a"], ["b"]]
echo words->deep(by: 6)"#,
    ))
    .prints("2\n3\n4\n5\n6");
}

#[test]
fn a_var_says_which_list_it_is() {
    let source = with("var l = [1]\necho l->f(by: 2)");
    let failed = Program::new(&source).invoke("check", &[], 1);
    assert_eq!(failed["code"], "KS_TYPE", "{failed}");
    let message = failed["message"].as_str().unwrap();
    assert_eq!(
        message,
        "l has no written item type, and f takes list<int>. If that is what it holds, write `var l: list<int> = ..`"
    );
    Program::new(&with("var l: list<int> = [1]\necho l->f(by: 2)")).prints("2");
    // It can still be given a list of another type.
    Program::new("var l = [1]\nl = [\"a\"]\necho l").prints("[a]");
}

#[test]
fn a_list_of_two_types_or_of_none_has_no_item_type() {
    for source in ["echo [1, \"a\"]->f(by: 2)", "echo []->f(by: 2)"] {
        let failed = Program::new(&with(source)).invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_LABEL", "{source}: {failed}");
    }
}

#[test]
fn a_method_for_a_plain_list_keeps_the_call() {
    // A library that adds a method for `list<int>` takes no call over.
    let typed = "export fn f(self: list<int>, by: int = 1): string => \"EXP\"\n";
    let plain = "export fn f(self: list, by: int = 1): string => \"GEN\"\n";
    let calls = "echo [1]->f()\nlet l = [1]\necho l->f()\nconst C = [1]\necho C->f()";
    let prints = |main: &str, expected: &str| {
        let program = Program::new(main);
        std::fs::write(program.0.join("e.kscript"), typed).unwrap();
        std::fs::write(program.0.join("g.kscript"), plain).unwrap();
        program.prints(expected);
    };
    for own in [
        "fn f(self: list, by: int = 1): string => \"OWN\"",
        "fn f<T>(self: list<T>, by: int = 1): string => \"OWN\"",
    ] {
        let main = format!("import \"./e.kscript\" as e\n{own}\n{calls}");
        prints(&main, "OWN\nOWN\nOWN");
    }
    let both = format!("import \"./e.kscript\" as e\nimport \"./g.kscript\" as g\n{calls}");
    prints(&both, "GEN\nGEN\nGEN");
    let only = format!("import \"./e.kscript\" as e\n{calls}");
    prints(&only, "EXP\nEXP\nEXP");
}

#[test]
fn a_typed_literal_still_goes_where_it_went() {
    Program::new(
        r#"fn half(x: list<float>): float => x[0] / 2
let l = [1]
echo half(l)
let any: list<any> = l
echo any->push("a")
echo l->push("b")
let days = ["2027-01-01"]
let read: list<date> = days
echo read
let mixed = true ? l : ["c"]
echo mixed
var copy = l
copy = ["d"]
echo copy
echo l->also("e")
fn also<T>(self: list<T>, item: any): any => self->push(item)"#,
    )
    .prints("0.5\n[1, a]\n[1, b]\n[2027-01-01]\n[1]\n[d]\n[1, e]");
}
