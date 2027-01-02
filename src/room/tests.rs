use super::*;
use crate::{domain::call, values::MAX_ITEMS};

#[test]
fn json_in_a_request_keeps_to_smaller_limits() {
    let text = |n: usize| Val::Str(format!("[{}1]", "1,".repeat(n - 1)).into());
    let _run = memory::enter(false);
    assert!(call(text(150_000), "parseJson", &[]).is_ok());
    let _allowed = allow(usize::MAX, || Ok(()), || true);
    assert!(call(text(MAX_ITEMS), "parseJson", &[]).is_ok());
    assert!(call(text(MAX_ITEMS + 1), "parseJson", &[]).is_err());
}

#[test]
fn a_long_operation_looks_at_the_deadline_first() {
    let _run = memory::enter(false);
    let large = Val::Str("a".repeat(3 << 20).into());
    {
        let _allowed = allow(usize::MAX, || Err("KS_TIMEOUT"), || true);
        let found = call(large.clone(), "upper", &[]);
        assert_eq!(found, Err("KS_TIMEOUT".into()));
        assert!(worked() > 0 && worked() == 0);
    }
    let _allowed = allow(1000, || Ok(()), || true);
    let found = call(large, "upper", &[]);
    assert_eq!(found, Err("KS_STEP_LIMIT".into()));
}

#[test]
fn long_texts_that_are_compared_count_as_steps() {
    let _run = memory::enter(false);
    let large = Val::Str("a".repeat(3 << 20).into());
    let _allowed = allow(usize::MAX, || Ok(()), || true);
    for (op, equal) in [("==", true), ("===", true), ("!=", false), ("!==", false)] {
        let found = large.clone().equality(op, large.clone());
        assert_eq!(found, Ok(Val::Bool(equal)));
        assert_eq!(worked(), (3 << 20) / COPIED);
    }
}

#[test]
fn nothing_grows_without_a_run() {
    assert_eq!(room(4 * MAX_BYTES), Ok(()));
    assert_eq!(room(4 * MAX_BYTES + 1), Err(LIMIT));
}

/// Text looks at the deadline as it grows. Whoever builds it knows only that
/// it did not fit, and the run still ends for its true reason.
#[test]
fn text_that_grows_past_the_deadline_ends_as_a_timeout() {
    let run = memory::enter(false);
    let parts = vec![Val::Str("a".repeat(3 << 20).into()); 2];
    let found = {
        let _allowed = allow(usize::MAX, || Err("KS_TIMEOUT"), || true);
        Val::List(crate::gc::Shared::new(parts)).append_text(&mut String::new(), LIMIT)
    };
    assert_eq!(found.map_err(memory::cause), Err("KS_TIMEOUT".into()));
    // What tidies up after the run is not late.
    drop(run);
    assert_eq!(late(), Ok(()));
    assert_eq!(memory::cause(LIMIT.into()), LIMIT);
}
