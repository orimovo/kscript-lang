use super::*;
use crate::domain::Domain;

fn text(s: &str) -> Val {
    Val::Str(s.into())
}
fn map(items: &[(&str, Val)]) -> Shared<BTreeMap<String, Val>, crate::runtime::Methods> {
    Shared::new(
        items
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}
fn list(items: &[Val]) -> Val {
    Val::List(Shared::new(items.to_vec()))
}
fn bytes(value: &Val) -> Vec<u8> {
    let mut out = vec![];
    encode(value, &mut out, 0, MAX_BYTES).unwrap();
    out
}
fn key(id: &str, args: &[Val]) -> Result<Val, String> {
    call(&text(id), "#slotKey", args)
}

fn samples() -> Vec<Val> {
    let native = |kind: &str, s: &str| Val::Native(Domain::parse(kind, s).unwrap());
    vec![
        Val::Null,
        Val::Bool(false),
        Val::Bool(true),
        Val::Int(0),
        Val::Int(1),
        Val::Float(0.0),
        Val::Float(-0.0),
        Val::Float(1.0),
        Val::Duration(1),
        Val::Duration(-90_001),
        Val::Money("GBP".into(), 1),
        Val::Money("USD".into(), 1),
        text(""),
        text("1"),
        text("ann@example.com"),
        Val::Email("ann@example.com".into()),
        text("@ann"),
        Val::Handle("@ann".into()),
        Val::Path("a/b".into()),
        text("a/b"),
        text("true"),
        text("null"),
        Val::Uuid("7d444840-9dc0-11d1-b245-5ffdce74fad2".into()),
        Val::Bytes((*b"1").into()),
        native("ip", "10.0.0.1"),
        native("cidr", "10.0.0.0/8"),
        native("port", "80"),
        native("semver", "1.2.3-rc.1"),
        native("regex", "/a+/i"),
        native("slug", "a-b"),
        native("hex", "0a"),
        list(&[]),
        list(&[Val::Null]),
        list(&[text("a"), text("b")]),
        list(&[text("ab")]),
        list(&[text("a, b")]),
        list(&[list(&[text("a")]), text("b")]),
        list(&[list(&[text("a"), text("b")])]),
        Val::Map(map(&[])),
        Val::Map(map(&[("a", Val::Null)])),
        Val::Map(map(&[("a", text("b"))])),
        Val::Map(map(&[("#tag", text("b"))])),
        Val::Map(map(&[("#tag", text("b"))]).with_mark(TAGGED)),
        // What `jsonAs` asked for is kept with the value.
        Val::Map(map(&[("a", text("b"))]).with_written(Some("a".into()))),
        Val::Map(map(&[("a", text("b"))]).with_written(Some("".into()))),
    ]
}

#[test]
fn every_value_has_its_own_encoding_and_comes_back_the_same() {
    let samples = samples();
    let encoded: Vec<_> = samples.iter().map(bytes).collect();
    for (i, value) in samples.iter().enumerate() {
        let back = decode(&encoded[i]).unwrap();
        assert_eq!(back, *value);
        // Equality alone takes both zeros as one.
        assert_eq!(bytes(&back), encoded[i]);
        for (j, other) in encoded.iter().enumerate() {
            assert_eq!(i == j, encoded[i] == *other, "{value:?} {:?}", samples[j]);
        }
    }
}

#[test]
fn a_key_separates_functions_and_argument_boundaries() {
    let keys = [
        key("a", &[]),
        key("b", &[]),
        key("a", &[text("")]),
        key("a", &[text("x"), text("y")]),
        key("a", &[text("xy")]),
        key("a", &[text("xy"), text("")]),
        key("a", &[text(""), text("xy")]),
        key("a", &[text("x"), Val::Null, text("y")]),
        key("a", &[list(&[text("x"), text("y")])]),
        key("ax", &[text("y")]),
    ];
    for (i, a) in keys.iter().enumerate() {
        assert!(matches!(a, Ok(Val::Str(s)) if s.len() == 64));
        for (j, b) in keys.iter().enumerate() {
            assert_eq!(i == j, a == b, "{i} {j}");
        }
    }
}

#[test]
fn what_cannot_be_compared_gets_no_key_and_is_not_kept() {
    let hidden = text("secret").hide();
    let marked = Val::Map(map(&[("a", Val::Null)]).with_mark(TAGGED + 1));
    let mut deep = Val::Null;
    for _ in 0..70 {
        deep = list(&[deep]);
    }
    for (value, code) in [
        (hidden.clone(), "KS_HIDDEN"),
        (hidden.clone().seal(), "KS_HIDDEN"),
        (list(&[Val::Int(1), hidden.clone()]), "KS_HIDDEN"),
        (Val::Map(map(&[("a", hidden)])), "KS_HIDDEN"),
        (marked, "KS_HIDDEN"),
        (deep, LIMIT),
    ] {
        assert_eq!(key("f", std::slice::from_ref(&value)), Err(code.into()));
        let put = call(
            &text("refused"),
            "#slotPut",
            &[text("k"), value, Val::Duration(1000), Val::Int(i64::MAX)],
        );
        assert_eq!(put.is_ok(), code == LIMIT);
        assert_eq!(
            call(&text("refused"), "#slotGet", &[text("k")]),
            Ok(Val::Null)
        );
    }
    for age in [0, -1, MAX_AGE + 1, i64::MAX, i64::MIN] {
        let args = [text("k"), Val::Int(1), Val::Duration(age), Val::Int(0)];
        assert_eq!(
            call(&text("refused"), "#slotPut", &args),
            Err("KS_ADDON_SLOT".into())
        );
    }
}

#[test]
fn a_value_computed_across_its_clear_is_not_kept() {
    let mut clears = Clears::default();
    let ticket = clears.last;
    clears.add("a", Some("k"));
    assert!(clears.since(ticket, "a", "k"));
    // Another call of the function, and another function, keep theirs.
    assert!(!clears.since(ticket, "a", "j"));
    assert!(!clears.since(ticket, "b", "k"));
    // What started after the clear is kept.
    assert!(!clears.since(clears.last, "a", "k"));
    clears.add("a", None);
    assert!(clears.since(ticket, "a", "j"));
    // Past what is remembered, everything that old counts as cleared.
    for _ in 0..MAX_CLEARS {
        clears.add("c", None);
    }
    assert_eq!(clears.list.len(), MAX_CLEARS);
    assert!(clears.since(ticket, "b", "k"));
    assert!(!clears.since(clears.last, "b", "k"));
}

#[test]
fn a_clear_drops_one_call_or_the_slot() {
    let mut store = Store::new();
    let (now, age) = (Instant::now(), Duration::from_secs(5));
    for (slot, key) in [("a", "k"), ("a", "j"), ("b", "k")] {
        store.put(slot, key, bytes(&Val::Int(1)), age, now);
    }
    store.forget("a", Some("k"));
    assert_eq!(store.get("a", "k", now), None);
    assert_eq!(store.get("a", "j", now), Some(Val::Int(1)));
    store.forget("a", None);
    assert_eq!(store.get("a", "j", now), None);
    assert_eq!(store.get("b", "k", now), Some(Val::Int(1)));
    // What is not there is no mistake, and the count stays right.
    store.forget("a", None);
    store.forget("none", Some("k"));
    store.forget("b", None);
    assert_eq!(store.size, 0);
}

#[test]
fn a_stale_or_damaged_value_is_a_miss_and_is_dropped() {
    let mut store = Store::new();
    let (now, age) = (Instant::now(), Duration::from_secs(5));
    let one = bytes(&Val::Int(1));
    store.put("a", "k", one.clone(), age, now);
    assert_eq!(store.get("a", "k", now), Some(Val::Int(1)));
    // Neither another slot nor another key sees it.
    assert_eq!(store.get("b", "k", now), None);
    assert_eq!(store.get("a", "j", now), None);
    assert_eq!(store.get("a", "k", now + age), None);
    assert_eq!(store.size, 0);
    // It stays gone, even for a clock read earlier.
    assert_eq!(store.get("a", "k", now), None);
    for damaged in [
        vec![],
        vec![b'?'],
        one[..one.len() - 1].to_vec(),
        [one.clone(), vec![0]].concat(),
        [vec![b'l'], u64::MAX.to_le_bytes().to_vec()].concat(),
        [vec![b's'], u64::MAX.to_le_bytes().to_vec()].concat(),
        {
            let mut email = bytes(&Val::Email("ann@example.com".into()));
            let at = email.iter().rposition(|b| *b == b'@').unwrap();
            email[at] = b' ';
            email
        },
    ] {
        store.put("a", "k", damaged, age, now);
        assert_eq!(store.get("a", "k", now), None);
        assert_eq!(store.size, 0);
    }
}

#[test]
fn a_slot_is_bounded_and_never_pushes_out_another() {
    let mut store = Store::new();
    let now = Instant::now();
    let age = |n: usize| Duration::from_secs(60 + n as u64);
    store.put("other", "k", bytes(&Val::Int(7)), age(0), now);
    for i in 0..MAX_ENTRIES + 10 {
        store.put("a", &i.to_string(), bytes(&Val::Int(1)), age(i), now);
    }
    assert_eq!(store.slots["a"].entries.len(), MAX_ENTRIES);
    // The ones that would end first went first.
    assert_eq!(store.get("a", "9", now), None);
    assert_eq!(store.get("a", "10", now), Some(Val::Int(1)));
    let large = bytes(&text(&"x".repeat(MAX_BYTES - 100)));
    for slot in 0..40 {
        for i in 0..8 {
            store.put(
                &format!("s{slot}"),
                &i.to_string(),
                large.clone(),
                age(1),
                now,
            );
        }
        assert!(store.size <= MAX_TOTAL);
    }
    let total: usize = store.slots.values().map(|s| s.size).sum();
    assert_eq!(store.size, total);
    assert!(store.slots.values().all(|s| s.size <= MAX_SLOT));
    assert_eq!(store.get("other", "k", now), Some(Val::Int(7)));
    assert_eq!(store.get("s39", "7", now), None);
    // Once the kept ones end, there is room again.
    let later = now + Duration::from_secs(3600);
    store.put("s39", "7", large, age(0), later);
    assert!(store.get("s39", "7", later).is_some());
    assert_eq!(store.slots.len(), 1);
}
