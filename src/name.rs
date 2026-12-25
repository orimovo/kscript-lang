// The texts of a program that is already built.
use std::borrow::Borrow;

/// A text of the program: a constant, or a part of a rule. It lies in the
/// program, so it takes no memory of its own and every thread can read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(pub &'static str);

impl From<&'static str> for Name {
    fn from(text: &'static str) -> Self {
        Self(text)
    }
}

impl From<&Name> for crate::values::Text {
    fn from(name: &Name) -> Self {
        Self::literal(name.0)
    }
}

impl Name {
    pub fn as_str(&self) -> &str {
        self.0
    }
}

impl std::ops::Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        self.0
    }
}

impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        self.0
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

/// The names of a rule in their order. A native program has them in its data,
/// so its start builds nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Names(pub &'static [Name]);

impl Names {
    pub fn contains<Q: Ord + ?Sized>(&self, name: &Q) -> bool
    where
        Name: Borrow<Q>,
    {
        self.0
            .binary_search_by(|own| own.borrow().cmp(name))
            .is_ok()
    }
}

/// The same for its fields: what a map can do of which the checks make use.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fields(pub &'static [(Name, Name)]);

type Field = (&'static Name, &'static Name);

impl Fields {
    pub fn get<Q: Ord + ?Sized>(&self, name: &Q) -> Option<&'static Name>
    where
        Name: Borrow<Q>,
    {
        let at = self.0.binary_search_by(|(own, _)| own.borrow().cmp(name));
        Some(&self.0[at.ok()?].1)
    }

    pub fn contains_key<Q: Ord + ?Sized>(&self, name: &Q) -> bool
    where
        Name: Borrow<Q>,
    {
        self.get(name).is_some()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = Field> + use<> {
        self.0.iter().map(|(name, kind)| (name, kind))
    }

    pub fn keys(&self) -> impl Iterator<Item = &'static Name> + use<> {
        self.0.iter().map(|(name, _)| name)
    }

    pub fn values(&self) -> impl Iterator<Item = &'static Name> + use<> {
        self.0.iter().map(|(_, kind)| kind)
    }
}
