//! Faults that converting the C# samples found.
use crate::support::program::Program;

// Only a command with the host reports warnings.
#[cfg(feature = "host")]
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
let made = {type: "Wrapped", message: "m"}
try { throw made } catch Wrapped { echo 7 }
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
    let unused = "KS_CATCH_UNKNOWN".to_owned();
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

#[cfg(feature = "host")]
#[test]
fn a_project_can_switch_that_warning_off() {
    let program = Program::new("try { echo 1 } catch QueryError { echo 2 }");
    let config = r#"{"schemaVersion": 1, "check": {"KS_CATCH_UNKNOWN": "off"}}"#;
    std::fs::write(program.0.join("kscript.json"), config).unwrap();
    let checked = program.invoke("check", &[], 0);
    assert_eq!(checked["diagnostics"], serde_json::json!([]));
}

#[test]
fn a_retired_way_to_write_says_the_one_there_is() {
    for (source, said) in [
        ("echo '[1]'->json()", "Use ->parseJson"),
        ("echo [1]->json()", "Use ->toJson"),
        ("echo [1]->to_csv()", "encode of kscript/convert"),
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_METHOD", "{source}");
        let message = failed["message"].as_str().unwrap();
        assert!(message.contains(said), "{message}");
    }
}
