use super::*;
use crate::domain::Domain;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern, "").unwrap()
}

fn pattern(pattern: &str) -> Val {
    Val::Native(Domain::Regex(Rc::new(regex(pattern))))
}

#[cfg(feature = "parallel-exec")]
#[test]
fn short_texts_ask_for_the_deadline_between_them() {
    let odd = regex("(?:[a-z]*[0-9]*){100}!");
    let past = std::time::Instant::now();
    crate::system::inherit((Some(past), false));
    let stopped = (0..1000).any(|_| {
        odd.is_match("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", true)
            .is_err()
    });
    crate::system::inherit((None, false));
    spent();
    assert!(stopped);
}

/// A damaged image can name any arguments.
#[test]
fn wrong_rounds_are_refused() {
    let text = "a1b2";
    let digits = pattern("[0-9]");
    let round = |state| method(text, "#round", &[digits.clone(), Val::Int(state)]);
    let Val::List(items) = round(0).unwrap() else {
        panic!()
    };
    assert_eq!(items.len(), 3);
    for state in [-1, i64::MIN, i64::MAX, 8, 9, 10, 11] {
        let _ = round(state);
    }
    let part = || Val::List(Shared::new(vec![Val::Str("x".into()); 2]));
    let done = |items: Val, parts: Val, state| {
        let args = [items, parts, Val::Str("".into()), Val::Int(state)];
        method(text, "#replaced", &args)
    };
    let found = Val::List(items.clone());
    assert_eq!(done(found.clone(), part(), 0), Ok(Val::Str("axbx".into())));
    for state in [-2, 6, 100, i64::MAX, i64::MIN] {
        assert!(done(found.clone(), part(), state).is_err());
    }
    let backwards = vec![items[0].clone(), items[2].clone(), items[1].clone()];
    assert!(done(Val::List(Shared::new(backwards)), part(), 0).is_err());
    assert!(done(found, Val::Null, 0).is_err());
}

#[test]
fn a_literal_is_kept_and_a_made_pattern_is_not() {
    let first = literal("/kept/").unwrap();
    assert!(Rc::ptr_eq(&first, &literal("/kept/").unwrap()));
    for i in 0..2 * CACHED {
        literal(&format!("/{i}/")).unwrap();
    }
    assert!(Rc::ptr_eq(&first, &literal("/kept/").unwrap()));
    assert_eq!(CACHE.with_borrow(Vec::len), CACHED);
    method("made", "toRegex", &[]).unwrap();
    assert!(CACHE.with_borrow(|all| all.iter().all(|(key, _)| key != "/made/")));
}

/// A part that is never used takes no place, however large it is.
#[test]
fn a_part_that_repeats_zero_times_has_no_places() {
    assert!(Regex::new("(?:a{1000}b{1000}){0}c{1000}", "").is_ok());
    assert!(Regex::new("(?:a{0}b{1000}){1}c{1000}", "").is_err());
}

/// A pattern has 1,023 places and one for its end, whatever they are made of.
#[test]
fn the_last_place_is_the_same_for_every_part() {
    for full in [
        "a{1000}b{23}",
        "(?:a*){341}",
        "(?:a{2,}){341}",
        "(a){341}",
        "a{0,511}b",
        "(?:a|b){255}c{3}",
        "(?:a*?|b+){146}c",
        "(?:(?:a|){2}){170}c{3}",
    ] {
        assert!(Regex::new(full, "").is_ok(), "{full}");
        let more = Regex::new(&format!("{full}c"), "");
        assert!(
            more.is_err_and(|fault| matches!(fault.say, Say::Places)),
            "{full}"
        );
    }
}
