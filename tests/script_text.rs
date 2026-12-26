//! What a script file may hold: a byte order mark, long fences and every
//! enum member name.
use crate::support::program::{Program, rejects};

#[test]
fn a_byte_order_mark_is_no_part_of_the_script() {
    Program::new("\u{feff}echo \"a\"\r\necho 2\r\n").prints("a\n2");
    Program::new("\u{feff}// note\nlet a = 1\necho a").prints("1");
    Program::new("\u{feff}import \"./other.kscript\" as o\necho o.one()")
        .file("other.kscript", "\u{feff}export fn one(): int => 1\n")
        .prints("1");
    // Only the first character of a file is a mark.
    rejects("echo 1\n\u{feff}", "KS_SYNTAX", "\u{feff}");
}

#[test]
fn a_longer_fence_holds_a_shorter_one() {
    Program::new("let t = ````md\nRun:\n```sh\nls\n```\n````\necho t\necho `````\n````\n`````")
        .prints("Run:\n```sh\nls\n```\n````");
}

#[test]
fn a_long_fence_ends_with_as_many_marks() {
    rejects("let t = ````\n```", "KS_SYNTAX", "````\n");
}

#[test]
fn words_of_the_language_are_member_names() {
    Program::new(
        "enum Word { and, or, not, for }
let w: Word = Word.not
echo [Word.and, Word.or, w, Word.for]
echo match w { Word.and => 1, Word.or => 2, Word.not => 3, Word.for => 4 }",
    )
    .prints("[and, or, not, for]\n3");
}

#[test]
fn a_reserved_word_is_named_as_one() {
    let program = Program::new("let for = 1");
    let found = program.invoke("check", &[], 3);
    assert_eq!(found["reserved"], "for", "{found}");
    assert_eq!(found["code"], "KS_SYNTAX", "{found}");
}

#[test]
fn an_enum_holds_a_list_of_countries() {
    let members: Vec<String> = (0..300).map(|i| format!("m{i}")).collect();
    Program::new(&format!(
        "enum Code {{ {} }}\nlet c: Code = \"m299\"\necho c == Code.m299",
        members.join(", ")
    ))
    .prints("true");
}

#[test]
fn a_limit_is_named() {
    let members: Vec<String> = (0..4097).map(|i| format!("m{i}")).collect();
    let fields: Vec<String> = (0..257).map(|i| format!("f{i}: int")).collect();
    for (source, most) in [
        (format!("enum Code {{ {} }}", members.join(", ")), 4096),
        (format!("struct Row {{ {} }}", fields.join(", ")), 256),
    ] {
        let found = Program::new(&source).invoke("check", &[], 3);
        assert_eq!(found["code"], "KS_SYNTAX", "{found}");
        assert_eq!(found["limit"], most, "{found}");
    }
}
