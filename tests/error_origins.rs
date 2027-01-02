//! `err->where()`: where a caught error came from.
use crate::support::program::{Program, documented};
use std::process::Command;

/// Every line of `expected` in the VM and in both built programs.
fn prints(source: &str, expected: &str) {
    let program = Program::new(source);
    program.prints(expected);
    assert_eq!(built(&program, &["--native"]), expected);
}

/// What the program prints that was built with `flags`.
fn built(program: &Program, flags: &[&str]) -> String {
    let name = format!("built{}{}", flags.len(), std::env::consts::EXE_SUFFIX);
    let binary = program.0.join(name);
    let args = [&["--out", binary.to_str().unwrap()], flags].concat();
    program.invoke("build", &args, 0);
    let output = Command::new(&binary).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

const AT: &str = "fn at(w: any): string => w == null ? \"none\" : \"{w.file}:{w.line}:{w.column} {w.calls->map(fn(c) => \"{c.function}:{c.line}:{c.column}\")}\"\n";

#[test]
fn every_kind_of_failure_says_where_it_came_from() {
    for (inner, column) in [
        // A mistake, an error thrown here, a refused value, one of a built-in
        // method and one of the world outside.
        ("return [1][n]", 12),
        ("throw {type: \"Full\", message: \"no\"}", 5),
        ("let word = \"x{n}\"\n    return word->toInt()", 12),
    ] {
        let inner_lines = inner.matches('\n').count();
        let line = 3 + inner_lines;
        let source = format!(
            "{AT}fn deep(n: int): any {{\n    {inner}\n}}\nfn walk(n: int): any => n == 0 ? deep(9) : walk(n - 1)\n\
             fn safe(): any {{\n    try {{ return walk(1) }} catch Index | Full | Type as e {{ return at(e->where()) }}\n}}\necho safe()"
        );
        let walk = 5 + inner_lines;
        prints(
            &source,
            &format!(
                "main.kscript:{line}:{column} [walk:{walk}:34, walk:{walk}:44, safe:{}:18]",
                walk + 2
            ),
        );
    }
}

#[test]
fn a_catch_without_braces_and_a_function_in_it_can_ask() {
    prints(
        &format!(
            "{AT}fn bad(): int => [1][4 + 0]\n\
             echo (bad() catch Index => at(err->where()))\n\
             try {{ echo bad() }} catch Index as e {{\n    let tell = fn(): string => at(e->where())\n    echo tell()\n}}"
        ),
        "main.kscript:2:18 [:3:7]\nmain.kscript:2:18 [:4:12]",
    );
}

#[test]
fn an_error_that_goes_on_keeps_its_first_place() {
    prints(
        &format!(
            "{AT}fn bad() {{\n    throw {{type: \"Full\", message: \"no\"}}\n}}\n\
             fn passes() {{\n    try {{ bad() }} catch Full as e {{ throw e }}\n}}\n\
             try {{ passes() }} catch Full as e {{ echo at(e->where()) }}\n\
             try {{\n    try {{ bad() }} catch {{ echo 1 }}\n    bad()\n}} catch Full as e {{ echo at(e->where()) }}"
        ),
        "main.kscript:3:5 [passes:6:11, :8:7]\n1\nmain.kscript:3:5 [:11:5]",
    );
}

#[test]
fn a_failure_inside_the_handler_does_not_change_the_answer() {
    prints(
        &format!(
            "{AT}try {{ echo [1][4 + 0] }} catch Index as e {{\n    let n = 1 / (1 - 1) catch Math => 2\n    \
             try {{ echo [1][5 + 0] }} catch Index as inner {{ echo at(inner->where()) }}\n    echo at(e->where())\n}}"
        ),
        "main.kscript:4:16 []\nmain.kscript:2:12 []",
    );
}

/// What an error holds reaches JSON and visitors, so the place stays outside.
#[test]
fn the_error_itself_names_no_place() {
    prints(
        "try { throw {type: \"Full\", message: \"no\"} } catch Full as e {\n    echo e->toJson()\n    echo e->where()?.line\n}",
        "{\"type\":\"Full\",\"message\":\"no\"}\n1",
    );
}

#[test]
fn a_program_without_places_answers_null() {
    let program =
        Program::new("try { echo [1][4 + 0] } catch Index as e { echo e->where() == null }");
    for flags in [&["--no-places"][..], &["--no-places", "--native"]] {
        assert_eq!(built(&program, flags), "true");
    }
}

#[test]
fn only_the_name_of_a_catch_can_be_asked() {
    for source in [
        "let row = {a: 1}\necho row->where()",
        "try { echo 1 } catch err {\n    let other = {a: 1}\n    echo other->where()\n}",
        "try { echo 1 } catch err {\n    echo [1]->map(fn(err: map) => err->where())\n}",
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_METHOD", "{failed}");
    }
}

#[test]
fn a_function_of_the_file_wins() {
    prints(
        "error Lost(status: 404) { place: string }\nfn where(self: Lost): string => self.place\n\
         try { throw Lost {message: \"no\", place: \"attic\"} } catch Lost as e { echo e->where() }",
        "attic",
    );
}

#[test]
fn the_documented_example_runs() {
    documented("errors.md", "## Where an error came from");
}
