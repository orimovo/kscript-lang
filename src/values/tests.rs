use super::*;

#[test]
fn money_keeps_minor_units() {
    let price = Val::literal("GBP19.99").unwrap();
    assert_eq!(
        price.clone().binary("*", Int(3)).unwrap().text(),
        "GBP59.97"
    );
    let half = price
        .clone()
        .unary("-")
        .unwrap()
        .binary("/", Int(2))
        .unwrap();
    assert_eq!(half.text(), "-GBP10.00");
    let shares = price.clone().method("split", &[Int(3)]).unwrap();
    assert_eq!(shares.method("sum", &[]).unwrap(), price);
    assert!(price.binary("+", Val::literal("EUR1").unwrap()).is_err());
    assert_eq!(Val::literal("JPY124").unwrap().text(), "JPY124");
    for invalid in [
        "JPY1.2",
        "BAD1",
        "GBP1.005",
        "GBP1.",
        "GBP92233720368547758.08",
    ] {
        assert!(Val::literal(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn durations_normalize_and_check_precision() {
    let total = Val::literal("5m")
        .unwrap()
        .binary("+", Val::literal("30s").unwrap())
        .unwrap();
    assert_eq!(total.text(), "5m30s");
    assert_eq!(total.field("minutes"), Ok(Float(5.5)));
    assert_eq!(total.binary("==", Str("330s".into())), Ok(Bool(true)));
    assert_eq!(
        Val::literal("1h30m").unwrap().field("seconds"),
        Ok(Float(5400.0))
    );
    for invalid in ["1xs", "0.0001s", "9223372036854775808ms", "1.2.3s"] {
        assert!(Val::literal(invalid).is_err());
    }
}

#[test]
fn a_size_counts_the_bytes_that_text_renders_to() {
    for text in ["", "a", "é猫🎸", &"é".repeat(40), &"x".repeat(MAX_BYTES)] {
        assert_eq!(Str(text.into()).measure(3), Ok((text.len(), 0)));
        assert_eq!(Str(text.into()).hide().measure(0).unwrap().0, text.len());
    }
    // A program can make a larger one, but none over the most of one value.
    let large = Str("x".repeat(MAX_BYTES + 1).as_str().into());
    assert_eq!(large.measure(0), Ok((MAX_BYTES + 1, 0)));
    let over = vec![large; room::MOST / MAX_BYTES + 1];
    assert_eq!(List(Shared::new(over)).measure(0), Err(LIMIT.into()));
}

#[test]
fn contains_only_checks_unicode_scalars_without_case_folding() {
    for (input, alphabet, ok) in [
        ("", "", true),
        ("a", "", false),
        ("a-2", "2-a", true),
        ("aaA", "a", false),
        ("ö", "o", false),
        ("💡ö", "ö💡", true),
        ("e\u{301}", "é", false),
        ("a\0", "ab", false),
    ] {
        assert_eq!(
            Str(input.into()).method("containsOnly", &[Str(alphabet.into())]),
            Ok(Bool(ok))
        );
    }
    assert!(Str("a".into()).method("containsOnly", &[Int(1)]).is_err());
}

#[test]
fn normalized_names_compare_as_text() {
    let address = Str(" Joan@ExAmple.com ".into()).coerce("email").unwrap();
    assert_eq!(address.field("local"), Ok(Str("Joan".into())));
    assert_eq!(address.field("domain"), Ok(Str("example.com".into())));
    assert_eq!(
        address.binary("==", Str("Joan@EXAMPLE.com".into())),
        Ok(Bool(true))
    );
    let h = Val::literal("@Joan").unwrap();
    assert_eq!(h.field("name"), Ok(Str("joan".into())));
    assert_eq!(h.clone().method("upper", &[]), Ok(Str("@JOAN".into())));
    assert!(h.method("trim", &[]).is_err());
    for len in [1, INLINE - 1, INLINE, 30] {
        let raw = format!("  @{}  ", "X".repeat(len));
        let h = Str(raw.into()).coerce("handle").unwrap();
        assert_eq!(h.field("name"), Ok(Str("x".repeat(len).into())));
        assert_eq!(
            h.clone().coerce("string"),
            Ok(Str(format!("@{}", "x".repeat(len)).into()))
        );
        assert!(matches!(h, Handle(Text(Storage::Inline(..)))) == (len < INLINE));
    }
    assert!(Val::literal(&format!("@{}", "x".repeat(31))).is_err());
    for invalid in ["@-joan", "@a..b", "@", "@bad#", "@猫"] {
        assert!(Val::literal(invalid).is_err());
    }
}

#[test]
fn uuid_checks_version_and_variant_and_reuses_canonical_text() {
    #[cfg(target_arch = "x86_64")]
    assert!(size_of::<Val>() <= 32);
    for version in 1..=8 {
        for variant in ["8", "9", "a", "b"] {
            let canonical = format!("3f2a8c1e-9b7d-{version}c2a-{variant}e1f-0a9b8c7d6e5f");
            let raw = Text::from(canonical.as_str());
            let id = Str(raw.clone()).coerce("uuid").unwrap();
            assert_eq!(id.field("version"), Ok(Int(version)));
            let urn = format!(" urn:uuid:{{{canonical}}} ");
            assert_eq!(Str(urn.into()).coerce("uuid"), Ok(id.clone()));
            let Str(text) = id.coerce("string").unwrap() else {
                panic!("expected string");
            };
            assert_eq!(text.as_ptr(), raw.as_ptr());
        }
    }
    let nil = Str("00000000000000000000000000000000".into())
        .coerce("uuid")
        .unwrap();
    assert_eq!(nil.binary("<", Str("bad".into())), Err("KS_COMPARE".into()));
    assert_eq!(Int(0).coerce("uuid"), Err("KS_TYPE".into()));
}

#[test]
fn arithmetic_errors_are_checked() {
    for result in [
        Int(i64::MAX).binary("+", Int(1)),
        Int(i64::MIN).binary("%", Int(-1)),
        Int(i64::MIN).unary("-"),
        Int(1).binary("/", Int(0)),
        Int(2).binary("**", Int(100)),
        Float(f64::MAX).binary("*", Float(2.0)),
        Duration(i64::MIN).binary("/", Int(-1)),
        Duration(i64::MAX).binary("*", Int(2)),
    ] {
        assert!(result.is_err());
    }
    assert_eq!(
        Int(9007199254740993).binary(">", Float(9007199254740992.)),
        Ok(Bool(true))
    );
}

#[test]
fn short_copies_cover_every_byte_without_touching_surrounding_text() {
    let source = std::array::from_fn::<_, JOIN_BYTES, _>(|i| i as u8);
    for n in 0..=JOIN_BYTES {
        let mut dst = [255; JOIN_BYTES + 2];
        copy_fragment(&mut dst[1..], &source[..n]);
        assert_eq!(&dst[1..1 + n], &source[..n]);
        assert_eq!(dst[0], 255);
        assert!(dst[1 + n..].iter().all(|&b| b == 255));
    }
}

#[test]
fn only_the_last_join_alias_releases_a_cleared_short_buffer() {
    SPARE.set(None);
    for len in [INLINE, INLINE + 1, JOIN_BYTES, JOIN_BYTES + 1] {
        let source = "x".repeat(len - 4) + "🦀";
        let text = Text::joined(&source);
        let copy = text.clone();
        drop(text);
        assert!(SPARE.take().is_none());
        assert_eq!(copy.as_str(), source);
        drop(copy);
        let spare = SPARE.take();
        assert_eq!(spare.is_some(), (INLINE + 1..=JOIN_BYTES).contains(&len));
        if let Some(bytes) = spare {
            assert_eq!(bytes.len(), len);
            assert!(bytes.iter().all(|&b| b == 0));
            let address = bytes.as_ptr();
            SPARE.set(Some(bytes));
            let next = Text::joined(&"y".repeat(len));
            assert_eq!(next.as_ptr(), address);
            drop(next);
            SPARE.set(None);
        }
    }
}

#[test]
fn immutable_text_preserves_unicode_and_shares_large_copies() {
    let raw = "🦀 a sufficiently long shared literal with Unicode";
    let pooled: std::rc::Rc<str> = raw.into();
    let vm = Text::from(&pooled);
    let native = Text::literal(raw);
    assert_eq!(vm, native);
    assert_eq!(vm.as_ptr(), pooled.as_ptr());
    assert_eq!(native.as_ptr(), raw.as_ptr());
    for len in [INLINE - 1, INLINE, INLINE + 1, 128, 129, 8192] {
        let source = "x".repeat(len - 4) + "🦀";
        let text = Text::from(source.as_str());
        let copy = text.clone();
        assert_eq!(text, Text::from(source.clone()));
        assert_eq!(copy.as_str(), source);
        if len > INLINE {
            assert_eq!(text.as_ptr(), copy.as_ptr());
        }
        assert_eq!(Str(text).field("length"), Ok(Int((len - 3) as i64)));
    }
    assert_eq!(
        Str("a".into()).binary("<", Str("z".repeat(50).into())),
        Ok(Bool(true))
    );
}

#[test]
fn inline_parts_match_the_text_search_without_decoding() {
    // Cover both sides of the inline limit, multibyte text and separators,
    // repeated and overlapping matches, and absent or empty separators.
    let texts = [
        "",
        "a",
        "task|ok|73",
        "||",
        "aaa",
        "é|ü|é",
        "日本語日本",
        "🧭a🧭b🧭",
        "abababab",
        "twenty-two bytes here!",
        "twenty-three bytes here",
        "x".repeat(40).as_str(),
    ]
    .map(str::to_owned);
    let separators = [
        "",
        "|",
        "a",
        "é",
        "本",
        "🧭",
        "ab",
        "aa",
        "||",
        "bytes here!",
        "zz",
    ];
    for text in &texts {
        for separator in separators {
            for before in [false, true] {
                for last in [false, true] {
                    let expected = Text::segment(text, separator, before, last);
                    let actual =
                        Text::from(text.as_str()).part(&Text::from(separator), before, last);
                    assert_eq!(
                        actual.as_str(),
                        expected,
                        "{text:?} {separator:?} {before} {last}"
                    );
                }
            }
        }
    }
}

#[test]
fn counts_and_address_parts_of_short_and_long_text() {
    for text in ["", "a", "é🧭", "twenty-two bytes here!", &"é".repeat(40)] {
        let stored = Text::from(text);
        assert_eq!(
            (stored.len(), stored.count_chars()),
            (text.len(), text.chars().count()),
            "{text:?}"
        );
    }
    for domain in ["b.co", "a-much-longer-domain.example"] {
        let mail = Email(format!("ann@{domain}").into());
        assert_eq!(mail.field("local"), Ok(Str("ann".into())));
        assert_eq!(mail.field("domain"), Ok(Str(domain.into())));
    }
    for name in ["kim", "a-handle-of-thirty-characters1"] {
        let handle = Handle(format!("@{name}").into());
        assert_eq!(handle.field("name"), Ok(Str(name.into())));
    }
}

#[test]
fn a_cast_copies_a_list_only_when_an_element_changes() {
    let (_, stats) = crate::gc::measure::<Result<String, ()>>(|| {
        let list = List(Shared::new(vec![Int(1), Int(2)]));
        for ty in ["int[]", "any[]", "int[]?"] {
            assert_eq!(list.clone().coerce(ty).unwrap(), list, "{ty}");
        }
        let floats = list.clone().coerce("float[]").unwrap();
        assert_eq!(floats.index(&Int(1)).unwrap(), Float(2.0));
        assert_eq!(floats.clone().coerce("float[]").unwrap(), floats);
        let mixed = List(Shared::new(vec![Int(1), Str("x".into())]));
        assert_eq!(mixed.clone().coerce("int[]").unwrap_err(), "KS_TYPE");
        Err(())
    });
    // The two sources and the converted floats.
    assert_eq!(stats.created, 3);
}

#[test]
fn length_is_the_entry_count_even_with_a_length_key() {
    let map = |keys: &[&str]| {
        Map(Shared::new(
            keys.iter().map(|k| (k.to_string(), Int(7))).collect(),
        ))
    };
    assert_eq!(map(&["a", "b"]).field("length").unwrap(), Int(2));
    assert_eq!(map(&["a", "length"]).field("length").unwrap(), Int(2));
    assert_eq!(map(&["a"]).field("a").unwrap(), Int(7));
    assert_eq!(map(&["a"]).field("b").unwrap_err(), "KS_KEY");
}

#[test]
fn validation_matches_rendering_at_collection_limits() {
    let check = |value: Val, expected: Result<(), String>| {
        assert_eq!(value.checked_text().map(drop), expected);
        assert_eq!(value.check_text_limits(), expected);
    };
    check(List(Shared::new(vec![Null; 3 * MAX_ITEMS])), Ok(()));
    let mut nested = Money("XXX".into(), 0);
    for _ in 0..64 {
        nested = List(Shared::new(vec![nested]));
    }
    check(nested.clone(), Err("KS_CURRENCY".into()));
    check(List(Shared::new(vec![nested])), Err(LIMIT.into()));
}

#[test]
fn unicode_and_limits() {
    let s = Str("a🧭".into());
    assert_eq!(s.field("length"), Ok(Int(2)));
    assert_eq!(s.index(&Int(1)), Ok(Str("🧭".into())));
    assert!(s.index(&Int(-1)).is_err());
    assert!(Int(i64::MIN).binary("..=", Int(i64::MAX)).is_err());
    assert!(
        Str("aa".into())
            .method(
                "replace",
                &[Str("a".into()), Str("x".repeat(3 * MAX_BYTES).into())]
            )
            .is_err()
    );
    let mut nested = Null;
    for _ in 0..65 {
        nested = List(Shared::new(vec![nested]));
    }
    assert_eq!(nested.checked_text(), Err(LIMIT.into()));
}

#[test]
fn attached_methods_are_private_and_execution_local() {
    use crate::runtime::MethodScope;
    let scope = MethodScope::default();
    let mut receiver = Map(Shared::new(crate::values::Entries::new()));
    let before = receiver.clone();
    scope
        .attach(&mut receiver, 2, 7, &[Str("secret".into())], &[0, 1])
        .unwrap();
    assert_eq!(receiver.text(), "{}");
    assert_eq!(receiver.field("length").unwrap(), Int(0));
    assert!(!format!("{receiver:?}").contains("secret"));
    let stack = [receiver, Int(4)];
    let method = scope.resolve(&stack, 2, 2, true).unwrap().unwrap();
    assert_eq!(method.body, 7);
    assert_eq!(method.restore(&mut [Null]), Err("KS_STACK".into()));
    let mut frame = [Int(42), Null];
    method.restore(&mut frame).unwrap();
    assert_eq!(frame, [Int(42), Str("secret".into())]);
    assert_eq!(
        MethodScope::default()
            .resolve(&stack, 2, 2, false)
            .err()
            .as_deref(),
        Some("KS_BLOCK_METHOD")
    );
    assert_eq!(
        scope.resolve(&[before], 1, 2, true).err().as_deref(),
        Some("KS_BLOCK_METHOD")
    );
    assert!(scope.resolve(&stack, 2, 3, false).unwrap().is_none());
    assert!(scope.resolve(&stack, usize::MAX, 2, true).is_err());
}

#[test]
fn hidden_capture_chains_obey_value_depth_limits() {
    let scope = crate::runtime::MethodScope::default();
    let mut value = Null;
    for _ in 0..64 {
        let mut next = Map(Shared::new(crate::values::Entries::new()));
        scope.attach(&mut next, 1, 2, &[value], &[0, 1]).unwrap();
        value = next;
    }
    let mut last = Map(Shared::new(crate::values::Entries::new()));
    assert_eq!(
        scope.attach(&mut last, 1, 2, &[value], &[0, 1]),
        Err(crate::runtime::LIMIT.into())
    );
    assert_eq!(
        scope.attach(&mut last, 1, 2, &[], &[0]),
        Err(crate::runtime::LIMIT.into())
    );
    assert_eq!(
        scope.attach(&mut last, 1, 2, &[], &[0, 1]),
        Err("KS_STACK".into())
    );
}

#[test]
fn ordered_sorts_keys_and_keeps_the_last_duplicate() {
    let pairs = [("b", 1), ("a", 2), ("b", 3)];
    assert_eq!(ordered(pairs), pairs.into_iter().collect());
    assert_eq!(ordered(pairs)["b"], 3);
}

/// The documentation makes an anchor of each.
#[test]
fn a_method_is_listed_once() {
    use crate::{codec, domain};
    let mut seen = std::collections::BTreeSet::new();
    let twice: Vec<_> = METHODS
        .iter()
        .chain(domain::METHODS)
        .chain(codec::METHODS)
        .filter(|(kind, name, count, _)| !seen.insert((*kind, *name, *count)))
        .collect();
    assert!(twice.is_empty(), "{twice:?}");
}

#[test]
fn packed_methods_equal_their_plain_tables() {
    use crate::{codec, domain};
    let plain = || [METHODS, domain::METHODS, codec::METHODS];
    let packed = domain::methods().take(plain().iter().map(|table| table.len()).sum());
    assert!(packed.eq(plain().concat()));
    assert!(domain::CODEC.iter().eq(codec::METHODS.iter().copied()));
    assert!(fields().eq(FIELDS.iter().copied()));
}

/// Short ASCII text takes a way of its own.
#[test]
fn upper_and_lower_are_the_same_for_short_and_long_text() {
    let ascii: String = (0u8..128).map(char::from).collect();
    let mut texts: Vec<String> = (0..=ascii.len() - INLINE - 1)
        .flat_map(|at| [0, 1, INLINE, INLINE + 1].map(|size| ascii[at..at + size].into()))
        .collect();
    texts.extend(["Content-Length", "É", "ΟΔΟΣ", "straße", "İ"].map(String::from));
    for text in texts {
        for (name, expected) in [
            ("lower", text.to_lowercase()),
            ("upper", text.to_uppercase()),
        ] {
            let got = Str(text.as_str().into()).method(name, &[]);
            assert_eq!(got, Ok(Str(expected.into())), "{name} {text:?}");
        }
    }
}

#[test]
fn a_method_is_found_by_type_name_and_count_together() {
    let kinds = || METHODS.iter().map(|m| m.0).chain(["", "é", "lis"]);
    let names = || METHODS.iter().map(|m| m.1).chain(["", "é", "#own", "tri"]);
    for kind in kinds() {
        for name in names() {
            for count in [0, 1, 2, 3, 256, usize::MAX] {
                let known = METHODS.iter().any(|&(ty, n, takes, _)| {
                    let same = ty == kind || (ty == "money[]" && kind == "list");
                    same && n == name && takes == count
                });
                assert_eq!(accepts_method(kind, name, count), known);
            }
        }
    }
}

/// A program reaches these through `any`, where the compiler checks nothing.
#[test]
fn a_method_of_no_table_is_refused_by_type_name_and_count() {
    let text = || Str("a".into());
    for (value, name, args) in [
        (text(), "nothing", vec![]),
        (text(), "toJson", vec![Null]),
        (text(), "exp", vec![]),
        (text(), "jsonAs", vec![Null]),
        (Null, "parseJson", vec![]),
        (Int(1), "exp", vec![]),
        (Int(1), "min", vec![]),
        (Int(1), "", vec![]),
        (Bytes(vec![1].into()), "toJson", vec![]),
    ] {
        let found = value.method(name, &args);
        assert!(found == Err("KS_METHOD".into()), "{name} {}", args.len());
    }
    assert!(text().method("toJson", &[]).is_ok());
}

#[test]
fn a_table_keeps_every_text_and_number() {
    // Longer than one letter each, empty, equal and at the limit of a length.
    const LONG: &str = match std::str::from_utf8(&[b'x'; 255]) {
        Ok(text) => text,
        Err(_) => panic!(),
    };
    const ODD: &[Method] = &[
        ("", "", 0, ""),
        ("é", "日本", 255, "😀"),
        (LONG, LONG, 1, LONG),
        ("a", "", 2, "b"),
        ("", "", 0, ""),
    ];
    table!(PACKED = ODD);
    assert!(PACKED.iter().eq(ODD.iter().copied()));
}

/// Each of these makes a value for each item.
#[test]
fn lists_of_new_values_hold_every_item() {
    let list = |items: Vec<Val>| List(Shared::new(items));
    for size in [0, 1, 2, 7, 5000] {
        let ints = || (0..size as i64).map(Int);
        let names = || (0..size).map(|at| format!("{at:06}"));
        let all = list(ints().collect());
        let map = Map(Shared::new(names().zip(ints()).collect()));
        let ones = || ints().map(|n| list(vec![n]));
        let pair = |a, b| list(vec![a, b]);
        let entry = |(k, v): (String, Val)| {
            let parts = [("key".into(), Str(k.into())), ("value".into(), v)];
            Map(Shared::new(entries(parts)))
        };
        let texts = || names().map(|name| Str(name.into()));
        let cases: Vec<(ValueResult, Vec<Val>)> = vec![
            (all.clone().method("chunk", &[Int(1)]), ones().collect()),
            (all.clone().method("window", &[Int(1)]), ones().collect()),
            (
                all.clone().method("zip", std::slice::from_ref(&all)),
                ints().zip(ints()).map(|(a, b)| pair(a, b)).collect(),
            ),
            (map.clone().method("keys", &[]), texts().collect()),
            (
                map.clone().method("entries", &[]),
                names().zip(ints()).map(entry).collect(),
            ),
            (map.clone().internal("#items", &[]), texts().collect()),
            (
                map.internal("#pairs", &[]),
                texts().zip(ints()).map(|(a, b)| pair(a, b)).collect(),
            ),
            (
                Str("é".repeat(size).into()).internal("#items", &[]),
                (0..size).map(|_| Str("é".into())).collect(),
            ),
        ];
        for (at, (found, expected)) in cases.into_iter().enumerate() {
            assert!(found == Ok(list(expected)), "{at}");
        }
        // One more part than there are places to split at.
        let split = list(vec![Null; size]).method("split", &[Null]);
        assert!(split == Ok(list(vec![list(vec![]); size + 1])));
    }
}

/// Outside a run, where no budget counts, a list that is made keeps to a few MiB.
#[test]
fn a_list_of_new_values_stops_at_the_limit() {
    let most = 4 * MAX_BYTES / size_of::<Val>();
    let nulls = |size| List(Shared::new(vec![Null; size]));
    let text = |size| Str("é".repeat(size).into());
    for (size, whole) in [(3 * MAX_ITEMS, true), (most + 1, false)] {
        let results = [
            text(size).internal("#items", &[]),
            text(size).method("chars", &[]),
            nulls(size - 1).method("split", &[Null]),
        ];
        for (at, found) in results.into_iter().enumerate() {
            let expected = if whole { None } else { Some(LIMIT.into()) };
            assert!(found.err() == expected, "{at} {size}");
        }
    }
}

/// A comparison that the deadline stops answers "equal" from then on, against
/// what it said before. The sort must end all the same and keep every item.
#[test]
fn a_sort_whose_answers_change_ends_and_keeps_every_item() {
    let count = 2000;
    for turn in (0..30_000).step_by(97).chain(0..200) {
        let mut asked = 0;
        let mut places: Vec<usize> = (0..count).map(|n| n * 7919 % count).collect();
        arrange(&mut places, &mut |a, b| {
            asked += 1;
            if asked > turn {
                Ordering::Equal
            } else {
                a.cmp(&b)
            }
        });
        places.sort_unstable();
        assert!(places.into_iter().eq(0..count), "{turn}");
    }
}

#[test]
fn a_sort_is_stable_and_stops_where_it_is_told() {
    for count in [0, 1, 2, 3, 63, 64, 65, 1000] {
        let keys: Vec<usize> = (0..count).map(|n| n * 7919 % 13).collect();
        let mut places: Vec<usize> = (0..count).collect();
        arrange(&mut places, &mut |a, b| keys[a].cmp(&keys[b]));
        let mut expected: Vec<usize> = (0..count).collect();
        expected.sort_by_key(|&at| keys[at]);
        assert_eq!(places, expected, "{count}");
    }
    for turn in 0..300 {
        let mut asked = 0;
        let mut places: Vec<usize> = (0..200).rev().collect();
        let done = merge(&mut places, &mut |a, b| {
            asked += 1;
            (asked <= turn).then(|| a.cmp(&b))
        });
        assert!(!done && asked == turn + 1, "{turn} {asked}");
    }
}
