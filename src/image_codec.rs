// Private compiler/runtime ABI. One table determines both directions. No
// transmute, enum layout assumptions, public bytecode input.
pub const LIMIT: usize = 16 * 1024 * 1024;
#[allow(dead_code)]
pub const MARKER: &[u8; 32] = b"KScript-application-slot-v3-7Lc!";
pub const INLINE: usize = 4096;

/// Whether a decoded struct rule list is one the evaluator can read: every
/// term starts with a known ASCII byte and the last rule is closed. Any other
/// type names functions among `bodies`, or says something.
#[allow(dead_code)]
pub fn checks(base: &str, bodies: usize, terms: &[String]) -> bool {
    if base != "map" {
        return terms
            .iter()
            .all(|term| match term.strip_prefix(['~', '?']) {
                Some(id) => id.parse().is_ok_and(|id: usize| id < bodies),
                None => term.starts_with('"'),
            });
    }
    terms.iter().all(|term| {
        matches!(
            term.as_bytes().first(),
            Some(b'"' | b'.' | b'#' | b'%' | b'\'' | b'+' | b'-' | b'0')
                | Some(b'!' | b'=' | b'<' | b'>' | b'&' | b'|' | b';')
                | Some(b'?' | b',' | b'*' | b'~' | b'^')
        )
    }) && terms.last().is_none_or(|term| term == ";")
}

#[allow(unused_macros)]
macro_rules! instructions {
    ($visitor:ident) => {
        $visitor! {
            0 Int(n:i64), 1 Float(n:f64), 2 Bool(b:bool), 3 Null,
            4 String(k:usize), 5 Literal(k:usize), 6 Load(i:usize), 7 Store(i:usize),
            8 Clear(a:usize,b:usize), 9 Pop, 10 Echo, 11 List(n:usize), 12 Map(n:usize),
            13 Join(n:usize), 14 Index, 15 Field(k:usize,opt:bool),
            16 LocalField(i:usize,k:usize,opt:bool), 17 Method(k:usize,n:usize),
            18 Unary(k:usize), 19 Binary(k:usize), 20 AddInt, 21 SubInt, 22 MulInt,
            23 RangeEnd(a:usize,b:usize,end:usize), 24 Cast(k:usize), 25 CastChoice(k:usize),
            26 Handle(k:usize), 27 Refine(k:usize,opt:bool,choice:bool), 28 Assert,
            29 AssertBool, 30 Advance(a:usize,b:usize,end:usize), 31 Jump(d:usize),
            32 BranchFalse(d:usize), 33 KeepTrue(d:usize), 34 KeepFalse(d:usize),
            35 KeepValue(d:usize), 36 Call(id:usize,layout:usize),
            37 Group(layout:usize,required:bool), 38 Return, 39 Halt, 41 Guard(dest:usize,all:bool), 42 Unguard, 43 Raise,
            44 Attach(id:usize,body:usize,layout:usize), 45 Invoke(id:usize,layout:usize,required:bool),
            46 Closure(body:usize,layout:usize,arity:usize), 47 Apply(n:usize), 48 Boundary(k:usize), 49 Parse(k:usize),
            50 OptionalField(k:usize), 51 SetPath(i:usize,n:usize)
        }
    };
}
#[allow(unused_imports)]
pub(crate) use instructions;

#[cfg(test)]
mod tests {
    #[test]
    fn a_malformed_rule_list_is_refused() {
        let terms = |list: &[&str]| list.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        assert!(super::checks("map", 0, &terms(&[])));
        assert!(super::checks("map", 0, &terms(&[".a", "#1", ">", ";"])));
        assert!(super::checks(
            "map",
            0,
            &terms(&[".a", "#1", "==", "?", "+", "*b", ",", "-", ";"])
        ));
        assert!(super::checks(
            "map",
            0,
            &terms(&["~a", "^b", ".a", ".b", "<", ";"])
        ));
        for bad in [
            &["", ";"][..],
            &["\u{e9}", ";"],
            &["x", ";"],
            &[".a"],
            &["+", ","],
        ] {
            assert!(!super::checks("map", 0, &terms(bad)), "{bad:?}");
        }
        assert!(super::checks(
            "string",
            3,
            &terms(&["~1", "\"min=Short", "?2"])
        ));
        for bad in [&["~3"][..], &["?"], &["?-1"], &["min=Short"], &[";"]] {
            assert!(!super::checks("string", 3, &terms(bad)), "{bad:?}");
        }
    }
}
