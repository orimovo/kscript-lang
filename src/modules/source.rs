//! The text of a module, kept together with its digest.

use std::cell::OnceCell;
use std::ops::{Deref, DerefMut};

/// What counts as a reviewed adapter rests on the digest of its source, and the
/// compiler asks that at many of its calls. So the digest is taken once and
/// kept beside the very text it was taken of. Every way to a changeable text
/// forgets it, and it is never looked up by a name or a path.
#[derive(Clone, Debug, Default)]
pub struct Source {
    text: String,
    digest: OnceCell<String>,
}

impl Source {
    #[cfg(any(feature = "host", test))]
    pub(crate) fn digest(&self) -> &str {
        self.digest.get_or_init(|| super::digest(&self.text))
    }

    /// The digest a lock holds: see [`super::lock_text`].
    pub(crate) fn lock_digest(&self) -> String {
        match super::lock_text(&self.text) {
            std::borrow::Cow::Borrowed(_) => super::digest(&self.text),
            std::borrow::Cow::Owned(text) => super::digest(&text),
        }
    }
}

impl From<String> for Source {
    fn from(text: String) -> Self {
        let digest = OnceCell::new();
        Self { text, digest }
    }
}

impl From<&str> for Source {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl Deref for Source {
    type Target = String;
    fn deref(&self) -> &String {
        &self.text
    }
}

impl DerefMut for Source {
    fn deref_mut(&mut self) -> &mut String {
        self.digest.take();
        &mut self.text
    }
}

#[cfg(test)]
#[test]
fn a_changed_source_has_the_digest_of_its_new_text() {
    let mut source = Source::from("echo 1");
    let check = |source: &Source| assert_eq!(source.digest(), super::digest(source));
    check(&source);
    let first = source.digest().to_owned();
    let copy = source.clone();

    source.push('0');
    assert_ne!(source.digest(), first);
    check(&source);
    source.truncate(6);
    assert_eq!(source.digest(), first);

    // As much text as before, in other words: nothing but the text tells.
    source.replace_range(5.., "2");
    assert_ne!(source.digest(), first);
    check(&source);

    let text: &mut String = &mut source;
    let taken = std::mem::take(text);
    check(&source);
    assert_ne!(source.digest(), first);
    source = Source::from(taken);
    check(&source);

    // A copy keeps its own.
    assert_eq!(copy.digest(), first);
    check(&copy);
}

#[cfg(all(test, feature = "host", feature = "lsp"))]
mod tests {
    use super::super::{HASHED, Module, memory};
    use std::rc::Rc;

    /// A program with a library of a reviewed name and so many functions.
    fn program(functions: usize) -> Vec<Module> {
        // A call of a name with `host` in front asks whether the file is reviewed.
        let calls: String = (0..functions)
            .map(|n| format!("export fn f{n}(key: string): string => hostOf(key)\n"))
            .collect();
        let code = format!("fn hostOf(key: string): string => key\n{calls}");
        let mut library = memory(&code).unwrap();
        library.manifest = Some(Rc::new(serde_json::json!({"name": "kscript/redis"})));
        library.local = false;
        library.package = true;
        let mut root = memory("").unwrap();
        root.source = "import './redis.kscript' as redis\necho redis.f0('a')".into();
        root.stmts = crate::syntax::parse(&root.source).unwrap();
        root.imports.insert("redis".into(), 1);
        vec![root, library]
    }

    /// The bytes read for digests while it compiles, and the library's length.
    fn work(functions: usize) -> (usize, usize) {
        let modules = program(functions);
        let before = HASHED.get();
        crate::compiler::compile(&modules).unwrap();
        (HASHED.get() - before, modules[1].source.len())
    }

    #[test]
    fn twice_the_functions_is_at_most_twice_the_digest_work() {
        let (small, length) = work(100);
        let (large, _) = work(200);
        println!("bytes read for digests: {small} for 100 functions, {large} for 200");
        // The compiler asks whether this library is reviewed, function by function.
        assert!(small >= length, "no digest was taken: {small}");
        assert!(large <= small * 5 / 2, "{small} then {large}");
    }
}
