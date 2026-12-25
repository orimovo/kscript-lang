//! Every mistake that one reading of a program can tell. The list is only
//! asked for after a first mistake, and no program comes of it.
//! [mistakes.rs](../modules/mistakes.rs) takes out what is wrong and reads on.
use super::*;
use crate::syntax::Word;

/// How many mistakes one body tells before the next reading.
const BODY: usize = 50;

/// The name a statement gives a value to.
fn given(stmt: &Stmt) -> Option<&str> {
    match &stmt.kind {
        S::Bind { name, .. } | S::Lambda(name, _) | S::Assign { name, .. } => Some(name),
        _ => None,
    }
}

impl Context<'_> {
    /// Notes a mistake and goes on, when all of them are wanted.
    pub(super) fn keep(&mut self, checked: Result<()>) -> Result<()> {
        match (&mut self.further, checked) {
            (Some(further), Err(mistake)) => {
                further.push(mistake);
                Ok(())
            }
            (_, checked) => checked,
        }
    }

    /// The end of a part that the next one builds on.
    pub(super) fn kept(&mut self) -> Result<()> {
        let further = self.further.as_mut().map(std::mem::take);
        further
            .and_then(crate::modules::mistakes::joined)
            .map_or(Ok(()), Err)
    }
}

type Words<'s> = [(usize, &'s str, Word)];

/// The names that are written in a statement.
fn names<'w, 's>(words: &'w Words<'s>, stmt: &Stmt) -> impl Iterator<Item = &'s str> + 'w {
    let from = words.partition_point(|&(at, ..)| at < stmt.start);
    let to = words.partition_point(|&(at, ..)| at < stmt.end);
    let named = words[from..to].iter();
    named
        .filter(|(.., kind)| *kind == Word::Name)
        .map(|&(_, word, _)| word)
}

impl<'a> Compiler<'a, '_> {
    /// The statements of a body. One that fails is left out, and so is every
    /// later one that has a variable in common with it: what is wrong there
    /// may only follow from it.
    pub(super) fn whole_body(&mut self, body: &[Stmt]) -> Result<()> {
        if self.kept.is_none() {
            return self.statements(body);
        }
        let modules: &'a [Module] = self.cx.modules;
        let start = body.first().map_or(0, |stmt| stmt.start);
        let module = self.module;
        let mut words = vec![];
        let mut lost: HashSet<&str> = HashSet::new();
        let mut scope = self.scopes[0].clone();
        let mut found = vec![];
        for stmt in body {
            let declares = matches!(
                stmt.kind,
                S::Import { .. }
                    | S::Reexport { .. }
                    | S::Fn(_)
                    | S::Type(_)
                    | S::AddOn(_)
                    | S::Constant { .. }
            );
            let follows = !declares && names(&words, stmt).any(|word| lost.contains(word));
            if !follows {
                let (live, facts) = (self.live, self.facts.clone());
                let Err(mistake) = self.statements(std::slice::from_ref(stmt)) else {
                    if matches!(stmt.kind, S::Apply(..)) {
                        break;
                    }
                    if let Some(name) = given(stmt)
                        && let Some(binding) = self.scopes[0].get(name)
                    {
                        scope.insert(name.to_owned(), binding.clone());
                    }
                    continue;
                };
                // A body that is too large is so in each line that follows.
                let last = mistake["code"] == "KS_LIMIT" || found.len() + 1 == BODY;
                found.push(mistake);
                if last {
                    break;
                }
                self.module = module;
                self.scopes = vec![scope.clone()];
                self.live = live;
                self.facts = facts;
                self.forget_work();
                if words.is_empty() {
                    let end = body.last().map_or(0, |stmt| stmt.end);
                    let text = modules[module].source.get(start..end);
                    words = crate::syntax::words(text.unwrap_or_default());
                    words.iter_mut().for_each(|word| word.0 += start);
                }
            }
            let own = names(&words, stmt)
                .filter(|&word| scope.contains_key(word) || given(stmt) == Some(word));
            lost.extend(own);
        }
        if found.is_empty() {
            return Ok(());
        }
        let first = found.remove(0);
        self.kept = Some(found);
        Err(first)
    }

    /// What a statement that failed left half done.
    fn forget_work(&mut self) {
        self.model = None;
        self.receiver_model = None;
        self.result_model = None;
        self.self_checks.clear();
        self.catching = false;
        self.lambda_depth = 0;
        self.expanding = 0;
        self.regions.clear();
        self.caught.clear();
        self.loops.clear();
        self.handler = None;
        self.wanted = None;
        self.dropped = Default::default();
        self.updating = None;
    }
}
