//! The long texts of the command, such as its messages, stand packed in the
//! binary and are unpacked when the first one is shown. `text!("…")` is such a
//! text: the words stay where they are said, `build.rs` packs them, and the
//! number of each is found while compiling.

// `LIST` is every text that `build.rs` found. Only `index` reads it, and that
// runs while compiling, so the words are not in the binary a second time.
include!(concat!(env!("OUT_DIR"), "/texts.rs"));

macro_rules! text {
    ($words:literal $(,)?) => {{
        const AT: usize = $crate::texts::index($words);
        $crate::texts::get(AT)
    }};
}

/// The number of a text. A build that did not pack it stops here.
pub const fn index(words: &str) -> usize {
    let words = words.as_bytes();
    let mut at = 0;
    while at < LIST.len() {
        let held = LIST[at].as_bytes();
        if held.len() == words.len() {
            let mut same = 0;
            while same < held.len() && held[same] == words[same] {
                same += 1;
            }
            if same == held.len() {
                return at;
            }
        }
        at += 1;
    }
    panic!("build.rs did not pack this text");
}

#[cold]
#[inline(never)]
pub fn get(at: usize) -> &'static str {
    static ALL: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| {
        let packed = include_bytes!(concat!(env!("OUT_DIR"), "/texts.pack"));
        let text = crate::pack_codec::decode(packed).expect("compiler-owned texts");
        let text = String::from_utf8(text).expect("compiler-owned texts");
        text.leak().split('\0').collect()
    });
    all[at]
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_text_unpacks_as_written() {
        for (at, words) in super::LIST.iter().enumerate() {
            assert_eq!(super::get(at), *words);
        }
    }
}
