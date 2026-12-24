//! `check:` and `tidy:` of a type: functions of the same file that say what
//! is wrong with a value, or give it a better spelling.
use super::*;
use crate::syntax::StructRule;

impl Context<'_> {
    /// Whether only a run can say if a literal is a value of this type.
    pub(super) fn vetted(&self, id: usize) -> bool {
        self.vet_lines(id).next().is_some()
    }

    fn tidied(&self, id: usize) -> bool {
        self.vet_lines(id).any(|(word, _)| word == "tidy")
    }

    fn vet_lines(&self, id: usize) -> impl Iterator<Item = (&'static str, &(String, Span))> {
        let lines = self.declarations.get(id).map_or(&[][..], |d| &d.rules);
        lines.iter().filter_map(|line| match line {
            StructRule::Vet(word, name) => Some((*word, name)),
            _ => None,
        })
    }

    /// The functions that a type names, and what its rules say.
    pub(super) fn describe_vets(&self, id: usize, descriptor: &mut Value) {
        for line in &self.declarations[id].rules {
            match line {
                StructRule::Vet(word, (name, _)) => descriptor[*word] = json!(name),
                StructRule::Said(rule, text) => descriptor["messages"][rule] = json!(text),
                _ => {}
            }
        }
    }

    /// What can be said of a literal before the program runs.
    pub(super) fn literal_fails(&self, id: usize, value: Val, nullable: bool) -> Option<String> {
        let rule = &self.program.rules[id];
        if self.tidied(id) {
            return None;
        }
        rule.check(value, nullable, false, &self.program.rules)
            .err()
    }

    /// Gives each type the functions it names, once every body is there.
    pub(super) fn finish_vets(&mut self) -> Result<()> {
        let mut found: Vec<(usize, Vec<String>)> = vec![];
        for id in 0..self.declarations.len() {
            let declaration = self.declarations[id];
            if matches!(declaration.base.as_str(), "interface" | "enum") {
                continue;
            }
            let owner = self.owner_of(id);
            let mut terms = vec![];
            for line in &declaration.rules {
                match line {
                    StructRule::Said(rule, text) => terms.push(format!("\"{rule}={text}")),
                    StructRule::Vet(word, (name, at)) => {
                        let function = self
                            .vet(owner, id, word, name, *at)
                            .map_err(|e| in_module(&self.modules[owner], e))?;
                        terms.push(format!(
                            "{}{function}",
                            if *word == "tidy" { '~' } else { '?' }
                        ));
                    }
                    _ => {}
                }
            }
            if !terms.is_empty() {
                found.push((id, terms));
            }
        }
        for (id, terms) in found {
            self.program.rules[id].checks = terms;
        }
        Ok(())
    }

    fn vet(&self, owner: usize, id: usize, word: &str, name: &str, at: Span) -> Result<usize> {
        let base = self.program.rules[id].base;
        let wrong = |text: &str| Err(err("KS_TYPE", at, text));
        let Some(&function) = self.names[owner].get(name) else {
            return Err(err("KS_NAME", at, "Expected a function of this file"));
        };
        let f = self.functions[function - 1].1;
        let result = match word {
            "tidy" => base.to_owned(),
            _ => "string?".to_owned(),
        };
        let takes = match f.params.as_slice() {
            [p] => !p.optional && p.default.is_none() && self.param_kind(owner, &p.ty) == base,
            _ => false,
        };
        let gives = f.result.as_deref().map(|ty| self.resolve(owner, ty));
        if !takes || gives.as_deref() != Some(&*result) {
            return wrong(&format!(
                "{word} takes a function (value: {base}): {result}"
            ));
        }
        let mut seen = HashSet::new();
        let mut pending = vec![function];
        while let Some(next) = pending.pop() {
            if !seen.insert(next) {
                continue;
            }
            for op in &self.program.bodies[next].ops {
                match *op {
                    #[cfg(feature = "host")]
                    Op::Host(_) => {
                        return wrong(&format!(
                            "{word} reads no file, clock, random value or service"
                        ));
                    }
                    Op::Echo => return wrong(&format!("{word} prints nothing")),
                    Op::Raise | Op::Assert | Op::AssertBool => {
                        return wrong(&format!("{word} gives its answer and throws nothing"));
                    }
                    Op::Refine(rule, ..) if rule == id => {
                        return Err(err(
                            "KS_CYCLE",
                            at,
                            "This function checks the type that it is part of",
                        ));
                    }
                    _ => pending.extend(scoped::reached(op)),
                }
            }
        }
        Ok(function)
    }
}
