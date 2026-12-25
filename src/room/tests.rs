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
fn nothing_grows_without_a_run() {
    assert_eq!(room(4 * MAX_BYTES), Ok(()));
    assert_eq!(room(4 * MAX_BYTES + 1), Err(LIMIT));
}
