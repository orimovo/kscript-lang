//! A misspelt error name is a warning at its place.
use crate::support::program::Program;
use serde_json::Value;

fn warned(source: &str) -> Vec<(String, String)> {
    let found = Program::new(source).invoke("check", &[], 0);
    let all: Vec<Value> = found["diagnostics"].as_array().unwrap().clone();
    let named = all.iter().filter(|w| w["code"] == "KS_ERROR_NAME");
    let text = |w: &Value| {
        assert_eq!(w["severity"], "warning");
        let at = |key: &str| w[key].as_u64().unwrap() as usize;
        source[at("start")..at("end")].to_owned()
    };
    named
        .map(|w| (text(w), w["fix"].as_str().unwrap().to_owned()))
        .collect()
}

#[cfg(feature = "lsp")]
#[test]
fn a_slip_in_an_error_name_is_a_warning() {
    for (source, wrong, right) in [
        ("throw NotFuond \"No page\"", "NotFuond", "NotFound"),
        (
            "fn f() { throw Forbiden(message: \"No\") }\nf()",
            "Forbiden",
            "Forbidden",
        ),
        (
            "try { echo 1 } catch Type | Confilct as e { echo 2 }",
            "Confilct",
            "Conflict",
        ),
        ("echo \"x\"->toInt() catch Tpye => 0", "Tpye", "Type"),
        (
            "error SeatTaken { seat: string }\ntry { echo 1 } catch SeatTakn { echo 2 }",
            "SeatTakn",
            "SeatTaken",
        ),
    ] {
        assert_eq!(warned(source), [(wrong.into(), right.into())], "{source}");
    }
}

#[test]
fn a_right_or_an_own_name_is_not_questioned() {
    for source in [
        "throw NotFound \"No page\"",
        "throw Offline \"No line\"",
        "error NotFounds { id: int }\nthrow NotFounds \"No\" { id: 1 }",
        "try { echo 1 } catch Network | Offline as e { echo 2 }",
    ] {
        assert!(warned(source).is_empty(), "{source}");
    }
}
