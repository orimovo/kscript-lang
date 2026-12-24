use super::json;
use serde_json::Value;
use std::{collections, path::Path};

/// Both macros read the same tokens.
macro_rules! same {
    ($($input:tt)+) => {
        assert_eq!(json!($($input)+), serde_json::json!($($input)+));
    };
}

#[test]
fn the_macro_writes_what_the_one_of_serde_json_writes() {
    let (name, count, none) = (String::from("né\n\"x\""), 7usize, None::<i64>);
    let list = vec!["a".to_owned(), String::new()];
    let value = serde_json::json!({"deep":[1, {"b":null}]});
    let map = collections::BTreeMap::from([("z", 1), ("a", 2)]);
    let set = collections::BTreeSet::from([3u64, 1]);
    same!(null);
    same!([]);
    same!({});
    same!("text");
    same!(name);
    same!(-3i64);
    same!(1.5f64);
    same!(f64::NAN);
    same!(count > 3);
    same!([null, [1, 2,], {"a": []}, name, "b", count + 1]);
    same!({
        "null": null, "list": [], "object": {}, "nested": {"list": [null, {"x": true}]},
        "text": name, "slice": &name[..1], "count": count, "none": none, "some": Some("s"),
        "all": list, "value": value, "borrowed": &value["deep"], "map": map, "set": set,
        "pair": ("a", 1usize), "path": Path::new("a/b"), "wide": 9u128,
        "call": list.iter().map(String::len).sum::<usize>(),
    });
    same!({(name.clone()): 1i64, (&name): 2i64, "twice": 1i64, "twice": 2i64});
}

#[test]
fn a_value_goes_in_unchanged() {
    let value = Value::from(u64::MAX);
    assert_eq!(json!({ "n": value })["n"], value);
}
