//! `text->title()` in the VM and in built programs.
use crate::support::program::Program;
use serde_json::json;

#[test]
fn each_word_starts_with_a_capital() {
    let cases = [
        ("the TEA party", "The Tea Party"),
        ("NASA report", "Nasa Report"),
        ("mary-jane o'brien", "Mary-Jane O'brien"),
        (
            "don't don’t 'quoted' rock 'n' roll",
            "Don't Don’t 'Quoted' Rock 'N' Roll",
        ),
        ("the 1960's, 3rd place", "The 1960's, 3rd Place"),
        ("snake_case  two\tspaces", "Snake_Case  Two\tSpaces"),
        ("élan e\u{301}lan", "Élan E\u{301}lan"),
        ("straße ßa ﬁsh", "Straße ßa ﬁsh"),
        ("ǆep Ǆep", "ǅep ǅep"),
        ("ημέρα ΟΔΟΣ", "Ημέρα Οδος"),
        ("საქართველო", "საქართველო"),
        ("مرحبا 你好", "مرحبا 你好"),
    ];
    let source: String = (cases.iter())
        .map(|(from, _)| format!("echo t({})\n", json!(from)))
        .collect();
    let expected: String = cases.iter().map(|(_, to)| format!("{to}\n")).collect();
    let program = Program::new(&format!("fn t(s: string): string => s->title()\n{source}"));
    program.prints(expected.trim_end());
}

#[test]
fn its_type_completion_and_other_names_are_known() {
    let source = "let a = 'x'\necho a->tit";
    let found = Program::new(source).invoke("complete", &[&source.len().to_string()], 0);
    assert_eq!(found["items"], json!(["title()"]));
    for name in ["titleCase", "title_case", "ucwords"] {
        let source = format!("echo 'a b'->{name}()");
        let error = Program::new(&source).invoke("check", &[], 3);
        assert_eq!(error["code"], "KS_METHOD");
        assert!(error["suggestion"].to_string().contains("title"), "{error}");
    }
    let number = Program::new("let n: int = 'a'->title()").invoke("check", &[], 3);
    assert_eq!(number["code"], "KS_TYPE");
    let email = Program::new("let a: email = 'a@b.co'\necho a->title()").invoke("check", &[], 3);
    assert_eq!(email["code"], "KS_METHOD");
}
