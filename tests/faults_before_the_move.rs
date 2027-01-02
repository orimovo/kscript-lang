//! Faults that converting the C# samples found.
use crate::support::program::Program;

#[test]
fn check_warns_of_a_catch_that_nothing_can_reach() {
    let program = Program::new(
        r#"try { echo 1 } catch QueryError { echo 2 }
error Gone {}
try { throw Gone {message: "m"} } catch Gone | Lost { echo 3 }
echo (1 catch Other => 2)
try { throw Made "m" } catch Made { echo 4 }
try { echo 1 } catch Timeout { echo 5 }
try { echo 1 } catch NotFuond { echo 6 }
"#,
    );
    let checked = program.invoke("check", &[], 0);
    let found: Vec<_> = checked["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let code = d["code"].as_str().unwrap();
            (code.to_owned(), d["span"]["line"].as_u64().unwrap())
        })
        .collect();
    let unused = "KS_CATCH_UNUSED".to_owned();
    assert_eq!(
        found,
        [
            (unused.clone(), 1),
            (unused.clone(), 3),
            (unused, 4),
            ("KS_ERROR_NAME".to_owned(), 7),
        ]
    );
}
