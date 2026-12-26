//! Bounded newline-delimited JSON for host-supplied streams and handlers.
#[cfg(any(feature = "mcp", test))]
use crate::values::MAX_BYTES;
use crate::{gc::Shared, values::Val};
use serde_json::Value;
#[cfg(any(feature = "mcp", test))]
use std::io::{self, BufRead, Read, Write};

#[cfg(any(feature = "mcp", test))]
pub(crate) const REQUEST_BYTES: usize = 256 * 1024;

pub(crate) fn from_json(value: Value) -> Result<Val, String> {
    let value = own_json(value)?;
    crate::room::edge(&value)?;
    Ok(value)
}

/// Data that this command made itself, which has the room of any value.
pub(crate) fn own_json(value: Value) -> Result<Val, String> {
    fn decode(value: Value, depth: usize) -> Result<Val, String> {
        if depth > 64 {
            return Err("KS_VALUE_LIMIT".into());
        }
        Ok(match value {
            Value::Null => Val::Null,
            Value::Bool(b) => Val::Bool(b),
            Value::String(s) => Val::Str(s.into()),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Val::Int(i)
                } else if n.is_f64()
                    && let Some(f) = n.as_f64()
                    && f.abs() < i64::MAX as f64
                {
                    Val::Float(f)
                } else {
                    // serde_json can fall back to a rounded float for integers
                    // outside i64/u64. Never pass those on as a different number.
                    return Err("KS_OVERFLOW".into());
                }
            }
            Value::Array(items) => Val::List(Shared::new(
                items
                    .into_iter()
                    .map(|v| decode(v, depth + 1))
                    .collect::<Result<_, _>>()?,
            )),
            Value::Object(items) => Val::Map(Shared::new(
                items
                    .into_iter()
                    .map(|(k, v)| Ok((k, decode(v, depth + 1)?)))
                    .collect::<Result<_, String>>()?,
            )),
        })
    }
    let value = decode(value, 0)?;
    value.checked_text()?;
    Ok(value)
}

pub(crate) fn to_json(value: &Val) -> Result<Value, String> {
    fn encode(value: &Val) -> Result<Value, String> {
        let Some(value) = value.json_view() else {
            return Ok(Value::Null);
        };
        Ok(match value {
            Val::Null => Value::Null,
            Val::Bool(b) => Value::Bool(*b),
            Val::Int(i) => Value::from(*i),
            Val::Float(f) => Value::Number(serde_json::Number::from_f64(*f).ok_or("KS_OVERFLOW")?),
            // As the built-in `toJson`: a hidden entry is left out and a
            // hidden element is `null`.
            Val::List(items) => Value::Array(
                items
                    .iter()
                    .map(|v| match v.json_view() {
                        Some(Val::Hidden(_)) => Ok(Value::Null),
                        _ => encode(v),
                    })
                    .collect::<Result<_, _>>()?,
            ),
            Val::Hidden(_) => return Err("KS_HIDDEN".into()),
            Val::Map(items) => Value::Object(
                items
                    .iter()
                    .filter_map(|(k, v)| Some((k, v.json_view()?)))
                    .filter(|(_, v)| !matches!(v, Val::Hidden(_)))
                    .map(|(k, v)| Ok((k.clone(), encode(v)?)))
                    .collect::<Result<_, String>>()?,
            ),
            Val::Str(_)
            | Val::Money(..)
            | Val::Duration(_)
            | Val::Handle(_)
            | Val::Email(_)
            | Val::Uuid(_)
            | Val::Native(_)
            | Val::Path(_) => Value::String(value.checked_text()?),
            // A function has no data form.
            Val::Function(_) | Val::Bytes(_) => return Err("KS_TYPE".into()),
        })
    }
    // Validate depth, item count and aggregate size before expanding shared subtrees.
    crate::room::edge(value)?;
    encode(value)
}

/// Pass malformed frames as None and JSON null as Some(Val::Null).
/// An empty line is no frame. A null return suppresses the reply. Both byte limits include the newline.
#[cfg(any(feature = "mcp", test))]
pub(crate) fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    mut handler: impl FnMut(Option<Val>) -> Result<Val, String>,
) -> io::Result<()> {
    let mut line = Vec::new();
    let mut frame = vec![0; MAX_BYTES];
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take(REQUEST_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(());
        }
        if size > REQUEST_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        let request = serde_json::from_slice(&line)
            .ok()
            .and_then(|v| from_json(v).ok());
        let reply = handler(request).map_err(io::Error::other)?;
        if matches!(reply, Val::Null) {
            continue;
        }
        let json = to_json(&reply).map_err(|_| io::ErrorKind::InvalidData)?;
        // Escape into a bounded buffer so a rejected reply cannot corrupt the stream.
        let mut rest = &mut frame[..MAX_BYTES - 1];
        serde_json::to_writer(&mut rest, &json).map_err(|_| io::ErrorKind::InvalidData)?;
        let end = MAX_BYTES - 1 - rest.len();
        frame[end] = b'\n';
        output.write_all(&frame[..=end])?;
        output.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::json;
    use std::io::BufReader;

    #[test]
    fn round_trip_preserves_numbers_strings_and_nested_data() {
        let value = json!({
            "id": 9_007_199_254_740_993_i64,
            "values": [i64::MIN, i64::MAX, 2.5, true, null, {"x\n": "🦀\n\""}]
        });
        let line = value.to_string();
        let input = BufReader::with_capacity(1, line.as_bytes());
        let mut output = vec![];
        serve(input, &mut output, |request| {
            let request = request.unwrap();
            assert_eq!(request.field("id"), Ok(Val::Int(9_007_199_254_740_993)));
            Ok(request)
        })
        .unwrap();
        assert_eq!(output, format!("{line}\n").as_bytes());
    }

    #[test]
    fn json_as_shapes_protocol_replies_too() {
        let map = |items: Vec<(&str, Val)>| {
            let items = items.into_iter().map(|(k, v)| (k.to_owned(), v));
            Shared::new(items.collect::<std::collections::BTreeMap<_, _>>())
        };
        let loaded = map(vec![("items", Val::Int(1))]).with_written(Some("items".into()));
        let unloaded = map(vec![]).with_written(Some("".into()));
        let value = Val::Map(map(vec![
            ("a", Val::Map(loaded)),
            ("b", Val::Map(unloaded.clone())),
            ("c", Val::List(Shared::new(vec![Val::Map(unloaded)]))),
        ]));
        assert_eq!(to_json(&value).unwrap(), json!({"a": 1, "c": [null]}));
    }

    #[test]
    fn corrupt_lines_recover_and_null_is_distinct_from_a_suppressed_reply() {
        let mut output = vec![];
        serve(
            &b"bad json\n\xff\nnull\n{}\ntrue\r\n"[..],
            &mut output,
            |request| {
                Ok(match request {
                    None => Val::Int(-1),
                    Some(Val::Null) => Val::Int(0),
                    Some(Val::Map(_)) => Val::Null,
                    Some(other) => other,
                })
            },
        )
        .unwrap();
        assert_eq!(output, b"-1\n-1\n0\ntrue\n");
    }

    #[test]
    fn oversized_integers_cannot_be_rounded_to_floats() {
        for id in [
            "9223372036854775808",
            "18446744073709551616",
            "-9223372036854775809",
        ] {
            let input = format!("{{\"id\":{id}}}\n");
            let mut output = vec![];
            serve(input.as_bytes(), &mut output, |request| {
                assert_eq!(request, None);
                Ok(Val::Bool(false))
            })
            .unwrap();
            assert_eq!(output, b"false\n");
        }
    }

    #[test]
    fn oversized_line_stops_before_dispatch_and_before_reading_its_tail() {
        let line = format!("{}1\n", " ".repeat(REQUEST_BYTES - 2));
        let input = format!("{line}  {line}2\n");
        let mut rest = input.as_bytes();
        let mut output = vec![];
        let error = serve(&mut rest, &mut output, |v| Ok(v.unwrap())).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(rest, b"\n2\n");
        assert_eq!(output, b"1\n");
    }

    #[test]
    fn runtime_depth_and_item_limits_apply_in_both_directions() {
        let nested = |depth| format!("{}0{}", "[".repeat(depth), "]".repeat(depth));
        let input = format!(
            "{}\n{}\n[{}0]\n",
            nested(64),
            nested(65),
            "0,".repeat(10_000)
        );
        let mut output = vec![];
        serve(input.as_bytes(), &mut output, |v| {
            Ok(v.unwrap_or(Val::Bool(false)))
        })
        .unwrap();
        assert_eq!(output, format!("{}\nfalse\nfalse\n", nested(64)).as_bytes());
        let mut value = Val::Null;
        for _ in 0..65 {
            value = Val::List(Shared::new(vec![value]));
        }
        assert_eq!(to_json(&value), Err("KS_VALUE_LIMIT".into()));
        let wide = Val::List(Shared::new(vec![Val::Null; 10_001]));
        assert_eq!(to_json(&wide), Err("KS_VALUE_LIMIT".into()));
    }

    #[test]
    fn native_values_use_checked_text() {
        let native = Val::List(Shared::new(vec![
            Val::literal("GBP1.25").unwrap(),
            Val::literal("90s").unwrap(),
            Val::literal("@Joan").unwrap(),
            Val::Str("Joan@EXAMPLE.com".into()).coerce("email").unwrap(),
            Val::Str("192.168.0.1/24".into()).coerce("cidr").unwrap(),
            Val::Path("a\nb".into()),
        ]));
        assert_eq!(
            to_json(&native).unwrap(),
            json!([
                "GBP1.25",
                "1m30s",
                "@joan",
                "Joan@example.com",
                "192.168.0.0/24",
                "a\nb"
            ])
        );
        assert_eq!(
            to_json(&Val::Money("BAD".into(), 1)),
            Err("KS_CURRENCY".into())
        );
        assert_eq!(to_json(&Val::Float(f64::NAN)), Err("KS_OVERFLOW".into()));
    }

    #[test]
    fn encoded_bytes_include_newline_and_oversize_never_writes_a_prefix() {
        let mut output = vec![];
        let error = serve(&b"1\n2\n"[..], &mut output, |v| {
            let text = match v {
                Some(Val::Int(1)) => "a".repeat(MAX_BYTES - 3),
                _ => "\n".repeat(MAX_BYTES / 2),
            };
            Ok(Val::Str(text.into()))
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(output.len(), MAX_BYTES);
        assert!(output.ends_with(b"\"\n"));
    }

    #[test]
    fn handler_errors_stop_without_writing_diagnostics_to_the_stream() {
        let mut output = vec![];
        let error = serve(&b"0\n"[..], &mut output, |_| Err("KS_TEST".into())).unwrap_err();
        assert_eq!(error.to_string(), "KS_TEST");
        assert!(output.is_empty());
    }
}
