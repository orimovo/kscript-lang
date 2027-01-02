//! Functions of one name for several receiver types, chosen by the type that
//! `check` knows.
use crate::support::program::Program;

const CLAMP: &str = "fn clamp(self: int, top: int): int => self > top ? top : self\n\
fn clamp(self: float, top: float): float => self > top ? top : self\n";

fn refused(source: &str, code: &str, message: &str, at: &str) {
    let failed = Program::new(source).invoke("check", &[], 1);
    assert_eq!(failed["code"], code, "{source}: {failed}");
    assert_eq!(failed["message"], message, "{source}");
    let place = |key: &str| failed[key].as_u64().unwrap() as usize;
    assert!(
        source[place("start")..place("end")].contains(at),
        "{source}: {failed}"
    );
}

#[test]
fn the_type_of_the_receiver_chooses() {
    let source = format!(
        "{CLAMP}echo 5->clamp(3)
echo 2.5->clamp(1.5)
echo clamp(9, 4)
echo clamp(9.5, 4.0)
type Small with [int] {{ max: 9 }}
let small: Small = 7
echo small->clamp(3)"
    );
    Program::new(&source).prints("3\n1.5\n4\n4.0\n3");
    Program::new(
        r#"struct A { n: int }
struct B { n: int }
fn show(self: A): string => "A{self.n}"
fn show(self: B): string => "B{self.n}"
echo A(n: 1)->show()
echo show(B(n: 2))"#,
    )
    .prints("A1\nB2");
}

#[test]
fn a_value_of_no_known_type_or_of_another_is_told() {
    let untyped = "clamp has a form for each of int, float, and the type of this value is not known here; give it its type";
    let other = "No form of clamp takes string. Its forms take int, float";
    for (rest, message, at) in [
        (
            "fn f(x: any): any => x->clamp(1)\necho f(1)",
            untyped,
            "x->clamp(1)",
        ),
        ("echo \"a\"->clamp(1)", other, "\"a\"->clamp(1)"),
        ("echo clamp(\"a\", 1)", other, "\"a\""),
        (
            "let g = clamp\necho g(1, 2)",
            "clamp has several forms, so it is no value. Write fn(x) => x->clamp()",
            "clamp",
        ),
    ] {
        refused(&format!("{CLAMP}{rest}"), "KS_TYPE", message, at);
    }
}

#[test]
fn types_that_a_value_can_have_both_of_are_a_duplicate() {
    for source in [
        "fn f(self: int): int => 1\nfn f(self: int): int => 2",
        "fn f(self: int): int => 1\nfn f(self: int?): int => 2",
        "type Small with [int] { max: 9 }\nfn f(self: int): int => 1\nfn f(self: Small): int => 2",
        "fn f(self: list<int>): int => 1\nfn f(self: list<string>): int => 2",
        "interface L { n: int }\nstruct A { n: int = 1 }\nfn f(self: L): int => 1\nfn f(self: A): int => 2",
        "fn f(self: int): int => 1\nfn f(x: float): int => 2",
        "fn f(x: int): int => 1\nfn f(self: float): int => 2",
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_DUPLICATE", "{source}: {failed}");
    }
}

#[test]
fn another_file_reaches_only_the_exported_forms() {
    let lib = "export fn twice(self: int): string => \"int {self}\"
fn twice(self: float): string => \"private\"
export fn half(self: int): int => self - 1
export fn half(self: float): float => self / 2.0
";
    let with_lib = |main: &str| {
        let program = Program::new(&format!("import \"./lib.kscript\" as lib\n{main}"));
        std::fs::write(program.0.join("lib.kscript"), lib).unwrap();
        program
    };
    with_lib(
        "echo 1->twice()
echo lib.twice(1)
echo 4->half()
echo 5.0->half()
echo lib.half(5.0)
fn twice(self: string): string => \"own\"
echo \"s\"->twice()",
    )
    .prints("int 1\nint 1\n3\n2.5\n2.5\nown");
    for (main, code) in [
        ("echo 1.5->twice()", "KS_METHOD"),
        ("echo lib.twice(1.5)", "KS_PRIVATE"),
    ] {
        let failed = with_lib(main).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{main}: {failed}");
    }
}

#[test]
fn a_file_with_a_block_has_one_function_of_a_name() {
    let lib = "struct State { n: int }
struct A { n: int = 0 }
export fn block(): State => {n: 0}
export fn requiredRun(self: State, x: int): string => \"\"
export fn requiredRun(self: A, x: int): string => \"\"
";
    let program = Program::new("import \"./lib.kscript\" as lib\necho 1");
    std::fs::write(program.0.join("lib.kscript"), lib).unwrap();
    let failed = program.invoke("check", &[], 1);
    assert_eq!(failed["code"], "KS_DUPLICATE", "{failed}");
    assert_eq!(
        failed["message"],
        "A file with a block cannot give one name several forms"
    );
}

#[test]
fn an_interface_and_a_built_in_type_are_apart() {
    Program::new(
        r#"interface Date { day: int }
struct Day { day: int }
fn next(self: Date): string => "ours {self.day + 1}"
fn next(self: date): string => "theirs {self}"
let native: date = "2027-01-02"
let ours: Date = Day(day: 4)
echo native->next()
echo ours->next()
echo next(Day(day: 7))
echo next(native)"#,
    )
    .prints("theirs 2027-01-02\nours 5\nours 8\ntheirs 2027-01-02");
}

#[test]
fn optional_receivers_of_two_types_are_apart() {
    Program::new(
        r#"interface Date { day: int }
struct Day { day: int }
fn shown(self: Date?): string => self == null ? "no Date" : "Date {self.day}"
fn shown(self: date?): string => self == null ? "no date" : "date {self}"
let a: date? = null
let b: date = "2027-01-02"
let c: Date? = Day(day: 4)
echo shown(a)
echo shown(b)
echo shown(c)
echo shown(Day(day: 5))"#,
    )
    .prints("no date\ndate 2027-01-02\nDate 4\nDate 5");
    Program::new(
        "fn f(self: int?): string => 'i'\nfn f(self: float): string => 'f'\nlet n: int? = 1\necho f(n)\necho f(1.5)",
    )
    .prints("i\nf");
}

#[test]
fn a_bare_null_does_not_say_which_form() {
    refused(
        "fn f(self: int?): int => 1\nfn f(self: date?): int => 2\necho f(null)",
        "KS_TYPE",
        "null does not say which form of f to call, of int?, date?. Give the value its type",
        "null",
    );
}

#[test]
fn forms_that_one_value_could_reach_both_of_stay_a_duplicate() {
    for source in [
        "fn f(self: int): int => 1\nfn f(self: int?): int => 2",
        "interface L { n: int }\ninterface M { m: int }\nfn f(self: L): int => 1\nfn f(self: M): int => 2",
        "interface L { n: int }\nstruct A { n: int = 1 }\nfn f(self: A?): int => 1\nfn f(self: L): int => 2",
        "interface L { n: int }\nfn f(self: L): int => 1\nfn f(self: L?): int => 2",
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_DUPLICATE", "{source}: {failed}");
    }
    let source = "struct B { m: int = 1 }\ninterface L { n: int }\nfn f(self: B): int => 1\nfn f(self: L): int => 2";
    let failed = Program::new(source).invoke("check", &[], 1);
    assert_eq!(
        failed["message"],
        "A struct and an interface cannot each have a form of one name yet"
    );
}
