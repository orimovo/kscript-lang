//! The minus on a number, a check given to a list search, letters outside A to
//! Z in `ignoreCase`, and text added to a typed value.
use crate::support::program::Program;

#[test]
fn a_minus_written_onto_a_number_belongs_to_it() {
    Program::new(
        r#"let x = 3
echo [-5->abs(), -2.5->floor(), -5->abs() * -2, 1 - 5->abs()]
echo [- 5->abs(), -x->abs(), -(5)->abs(), -5]
for i in -2..0 {
  echo i
}
echo -9223372036854775807->abs()"#,
    )
    // Ruling A-5: a minus apart from its number is the operator.
    .prints("[5, -3, -10, -4]\n[-5, -3, -5, -5]\n-2\n-1\n9223372036854775807");
}

#[test]
fn a_power_binds_tighter_than_the_minus_before_it() {
    Program::new(
        r#"let x = 3
echo [-2 ** 2, -x ** 2, (-2) ** 2, 2 ** 3 ** 2, -2 * 3]
echo [-2.0 ** 2, 4.0 ** -1 ** 2]"#,
    )
    .prints("[-4, -9, 4, 512, -6]\n[-4.0, 0.25]");
}

#[test]
fn a_list_search_runs_the_check_that_it_is_given() {
    Program::new(
        r#"fn even(n: int): bool => n % 2 == 0
let items = [1, 2, 3, 4]
let large = fn(n: int): bool => n > 2
echo [items->countOf(fn(n) => n > 1), items->countOf(even), items->countOf(large), items->countOf(2)]
echo [items->indexOf(even), items->indexOf(even, last), items->indexOf(fn(n) => n > 9), items->indexOf(3)]
echo items->split(even)
echo items->split(3)"#,
    )
    .prints("[3, 2, 2, 1]\n[1, 3, -1, 2]\n[[1], [3], []]\n[[1, 2], [4]]");
}

#[test]
fn a_check_in_a_value_of_unknown_type_is_refused() {
    for name in ["countOf", "indexOf", "split"] {
        Program::new(&format!(
            "let check: any = fn(n: int) => true\necho [1]->{name}(check)"
        ))
        .stops("KS_ARGUMENT");
    }
}

#[test]
fn a_check_of_a_list_search_answers_with_a_bool() {
    // As `filter` does.
    for name in ["countOf", "indexOf", "split"] {
        Program::new(&format!("echo [1]->{name}(fn(n) => n)")).stops("KS_TYPE");
    }
}

#[test]
fn ignore_case_folds_letters_outside_a_to_z() {
    Program::new(
        r#"echo ["é É"->contains("é é", ignoreCase), "ÅNGSTRÖM"->startsWith("ång", ignoreCase)]
echo ["straßE"->endsWith("SSE", ignoreCase), "ΟΔΟΣ"->contains("οδος", ignoreCase)]
echo ["xÉé"->indexOf("é", ignoreCase), "xÉé"->indexOf("É", ignoreCase, last)]
echo "Ébc éBC"->replace("é", "e", ignoreCase)
echo "K-k-ık"->replace("K", "q", ignoreCase)"#,
    )
    .prints("[true, true]\n[false, true]\n[1, 2]\nebc eBC\nq-q-ıq");
}

#[test]
fn text_added_to_money_or_a_duration_is_read_as_one() {
    Program::new(
        r#"let price = GBP9.50
let wait = 1h
echo [price + "GBP 0.50", wait + "45m"]
echo [price > "GBP 5", price <= "GBP9", wait < "90m", "2h" > wait]
echo "Total: " + price
var sum = GBP1
sum += "GBP2"
echo sum"#,
    )
    .prints("[GBP10.00, 1h45m]\n[true, false, true, true]\nTotal: GBP9.50\nGBP3.00");
    Program::new("var left = \" left\"\necho GBP1 + left").stops("KS_CURRENCY");
}

#[test]
fn text_added_to_a_path_is_a_name_under_it() {
    Program::new(
        r#"let folder: filePath = "reports"
let ended: filePath = "reports/"
echo [folder + "may", ended + "may", folder + "/may", folder + ".bak", folder + ""]
echo [folder + "2026", folder + "_old", folder + "-old"]"#,
    )
    .prints(
        "[reports/may, reports/may, reports/may, reports.bak, reports]\n[reports/2026, reports_old, reports-old]",
    );
}

#[test]
fn text_added_to_a_path_never_adds_a_parent_part() {
    for text in [
        "\"may/../../x\"",
        "'may\\..\\x'",
        "\"may/..\"",
        "\"/../x\"",
        "\"/..\"",
    ] {
        Program::new(&format!(
            "let folder: filePath = \"reports\"\necho folder + {text}"
        ))
        .stops("KS_ARGUMENT");
    }
    Program::new("let folder: filePath = \"reports/\"\necho folder + \"..\"").stops("KS_ARGUMENT");
    // Two dots inside a name are no parent, and a path may hold its own.
    Program::new(
        r#"let folder: filePath = "reports"
let up: filePath = "../shared"
echo [folder + "a..b", folder + "..b", folder + "..", up + "may"]"#,
    )
    .prints("[reports/a..b, reports..b, reports.., ../shared/may]");
}

#[test]
fn text_added_to_a_drive_stays_on_that_drive_folder() {
    // `C:data` is under the folder in use on the drive. `C:/data` is its root.
    Program::new("let drive: filePath = \"C:\"\necho drive + \"data\"").prints("C:data");
}

#[test]
fn ignore_case_matches_only_what_lower_makes_the_same() {
    Program::new(
        r#"echo ["admİn"->contains("admin", ignoreCase), "İ"->startsWith("i", ignoreCase)]
echo ["admİn"->contains("ADMİN", ignoreCase), "admİn"->indexOf("admin", ignoreCase)]
echo "admİn"->replace("admin", "root", ignoreCase)"#,
    )
    .prints("[false, false]\n[true, -1]\nadmİn");
}

#[test]
fn a_value_that_may_be_money_is_not_typed_as_text_after_adding_text() {
    Program::new(
        r#"let price: money | string = GBP1
let wait: duration | string = 1h
echo (price + "GBP2").amount
echo wait + "1m""#,
    )
    .prints("3.0\n1h1m");
}
