//! `json!` as `serde_json` has it, for the same input and with the same result.
//!
//! The macro of `serde_json` writes the whole way from a value to its JSON at
//! every key: a copy of the name, the insertion, the freeing of what the name
//! held before, and a serializer for each type. Here each of them is one
//! function that every place calls (docs/performance.md, "Trimming the CLI
//! without slowing it").
use serde_json::{Map, Value};
use std::{borrow::Cow, collections, path};

macro_rules! json {
    (@put $object:ident) => {};
    (@put $object:ident $key:tt : null $(, $($rest:tt)*)?) => {
        $crate::json::Key::insert($key, &mut $object, serde_json::Value::Null);
        $crate::json::json!(@put $object $($($rest)*)?);
    };
    (@put $object:ident $key:tt : [$($items:tt)*] $(, $($rest:tt)*)?) => {
        $crate::json::Key::insert($key, &mut $object, $crate::json::json!([$($items)*]));
        $crate::json::json!(@put $object $($($rest)*)?);
    };
    (@put $object:ident $key:tt : {$($items:tt)*} $(, $($rest:tt)*)?) => {
        $crate::json::Key::insert($key, &mut $object, $crate::json::json!({$($items)*}));
        $crate::json::json!(@put $object $($($rest)*)?);
    };
    (@put $object:ident $key:tt : $value:expr $(, $($rest:tt)*)?) => {
        $crate::json::Json::put(&$value, &mut $object, $key);
        $crate::json::json!(@put $object $($($rest)*)?);
    };

    (@push $list:ident) => {};
    (@push $list:ident null $(, $($rest:tt)*)?) => {
        $list.push(serde_json::Value::Null);
        $crate::json::json!(@push $list $($($rest)*)?);
    };
    (@push $list:ident [$($items:tt)*] $(, $($rest:tt)*)?) => {
        $list.push($crate::json::json!([$($items)*]));
        $crate::json::json!(@push $list $($($rest)*)?);
    };
    (@push $list:ident {$($items:tt)*} $(, $($rest:tt)*)?) => {
        $list.push($crate::json::json!({$($items)*}));
        $crate::json::json!(@push $list $($($rest)*)?);
    };
    (@push $list:ident $value:expr $(, $($rest:tt)*)?) => {
        $list.push($crate::json::Json::json(&$value));
        $crate::json::json!(@push $list $($($rest)*)?);
    };

    (null) => { serde_json::Value::Null };
    ([]) => { serde_json::Value::Array(Vec::new()) };
    ([$($items:tt)+]) => {{
        let mut list = $crate::json::nothing();
        $crate::json::json!(@push list $($items)+);
        serde_json::Value::Array(list)
    }};
    ({}) => { serde_json::Value::Object(serde_json::Map::new()) };
    ({$($items:tt)+}) => {{
        let mut object = serde_json::Map::new();
        $crate::json::json!(@put object $($items)+);
        serde_json::Value::Object(object)
    }};
    ($value:expr) => { $crate::json::Json::json(&$value) };
}
pub(crate) use json;

/// What `json!` writes for a value.
pub trait Json {
    fn json(&self) -> Value;

    fn put(&self, object: &mut Map<String, Value>, key: impl Key) {
        key.insert(object, self.json());
    }
}

/// The name of an entry.
pub trait Key {
    fn insert(self, object: &mut Map<String, Value>, value: Value);

    fn text(self, object: &mut Map<String, Value>, value: &str)
    where
        Self: Sized,
    {
        self.insert(object, value.json());
    }
}

impl Key for &str {
    #[inline(never)]
    fn insert(self, object: &mut Map<String, Value>, value: Value) {
        object.insert(self.to_owned(), value);
    }

    #[inline(never)]
    fn text(self, object: &mut Map<String, Value>, value: &str) {
        object.insert(self.to_owned(), value.json());
    }
}

impl Key for String {
    #[inline(never)]
    fn insert(self, object: &mut Map<String, Value>, value: Value) {
        object.insert(self, value);
    }
}

impl Key for &String {
    fn insert(self, object: &mut Map<String, Value>, value: Value) {
        self.as_str().insert(object, value);
    }
}

impl Json for str {
    #[inline(never)]
    fn json(&self) -> Value {
        Value::String(self.to_owned())
    }

    fn put(&self, object: &mut Map<String, Value>, key: impl Key) {
        key.text(object, self);
    }
}

impl Json for String {
    fn json(&self) -> Value {
        self.as_str().json()
    }

    fn put(&self, object: &mut Map<String, Value>, key: impl Key) {
        self.as_str().put(object, key);
    }
}

impl Json for Cow<'_, str> {
    fn json(&self) -> Value {
        self.as_ref().json()
    }

    fn put(&self, object: &mut Map<String, Value>, key: impl Key) {
        self.as_ref().put(object, key);
    }
}

impl<T: Json + ?Sized> Json for &T {
    fn json(&self) -> Value {
        (**self).json()
    }

    fn put(&self, object: &mut Map<String, Value>, key: impl Key) {
        (**self).put(object, key);
    }
}

macro_rules! same {
    ($($kind:ty),+) => {$(
        impl Json for $kind {
            fn json(&self) -> Value {
                Value::from(*self)
            }
        }
    )+};
}
same!(bool, u8, u16, u32, u64, usize, i32, i64, f64);

impl Json for Value {
    fn json(&self) -> Value {
        self.clone()
    }
}

impl Json for Map<String, Value> {
    fn json(&self) -> Value {
        Value::Object(self.clone())
    }
}

impl<T: Json> Json for Option<T> {
    fn json(&self) -> Value {
        self.as_ref().map_or(Value::Null, Json::json)
    }
}

impl<T: Json> Json for [T] {
    fn json(&self) -> Value {
        list(self)
    }
}

impl<T: Json, const N: usize> Json for [T; N] {
    fn json(&self) -> Value {
        list(self)
    }
}

impl<T: Json> Json for Vec<T> {
    fn json(&self) -> Value {
        list(self)
    }
}

impl<T: Json> Json for collections::BTreeSet<T> {
    fn json(&self) -> Value {
        list(self)
    }
}

impl<K: AsRef<str>, V: Json> Json for collections::BTreeMap<K, V> {
    fn json(&self) -> Value {
        entries(self)
    }
}

impl<T: Json> Json for crate::maps::BTreeSet<T> {
    fn json(&self) -> Value {
        list(self)
    }
}

impl<K: AsRef<str>, V: Json> Json for crate::maps::BTreeMap<K, V> {
    fn json(&self) -> Value {
        entries(self)
    }
}

macro_rules! tuple {
    ($($kind:ident $at:tt),+) => {
        impl<$($kind: Json),+> Json for ($($kind,)+) {
            fn json(&self) -> Value {
                json!([$(self.$at),+])
            }
        }
    };
}
tuple!(A 0, B 1);
tuple!(A 0, B 1, C 2);
tuple!(A 0, B 1, C 2, D 3);

// `serde_json` stops at a path that is not UTF-8 and at a number that JSON
// readers cannot hold, and so do these.
impl Json for path::Path {
    fn json(&self) -> Value {
        serde_json::json!(self)
    }
}

impl Json for u128 {
    fn json(&self) -> Value {
        serde_json::json!(self)
    }
}

impl Json for path::PathBuf {
    fn json(&self) -> Value {
        self.as_path().json()
    }
}

/// The start of a list that `json!` fills.
pub fn nothing() -> Vec<Value> {
    Vec::new()
}

/// A list of anything that has items.
pub fn list(items: impl IntoIterator<Item: Json>) -> Value {
    let mut list = Vec::new();
    for item in items {
        list.push(item.json());
    }
    Value::Array(list)
}

/// An object of anything that has names and values.
pub fn entries<K: AsRef<str>, V: Json>(items: impl IntoIterator<Item = (K, V)>) -> Value {
    let mut object = Map::new();
    for (key, value) in items {
        value.put(&mut object, key.as_ref());
    }
    Value::Object(object)
}

#[cfg(test)]
#[path = "json/tests.rs"]
mod tests;
