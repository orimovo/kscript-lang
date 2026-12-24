//! Calls that belong to a type of the language: `datetime.now()`,
//! `due->isPast()`, `page->with(query: {page: 2})`.
use super::*;

/// The parts of an address that `with` and `without` change.
const PARTS: [(&str, &str); 3] = [
    ("path", "string?"),
    ("query", "map?"),
    ("fragment", "string?"),
];

/// What `datetime.now()` and its like compile to: the operation, whether it
/// takes a value of a type, what it gives, and whether only a test has it.
type Call = (&'static str, Option<&'static str>, &'static str, bool);
fn call_of(kind: &str, name: &str) -> Option<Call> {
    Some(match (kind, name) {
        ("datetime", "now") => ("hostNow", None, "datetime", false),
        ("date", "today") => ("hostNow", None, "date", false),
        ("uuid", "new") => ("hostUuid", None, "uuid", false),
        ("uuid", "v7") => ("hostUuidSorted", None, "uuid", false),
        ("datetime", "fix") => ("hostFixClock", Some("datetime"), "null", true),
        ("datetime", "advance") => ("hostMoveClock", Some("duration"), "null", true),
        _ => return None,
    })
}

/// The calls of a type that every file has, for completion.
#[cfg(feature = "lsp")]
pub(crate) fn type_calls(kind: &str) -> &'static [&'static str] {
    match kind {
        "datetime" => &["now"],
        "date" => &["today"],
        "uuid" => &["new", "v7"],
        _ => &[],
    }
}

impl Compiler<'_, '_> {
    /// `datetime.now()`, where no name of the file hides the type.
    pub(super) fn type_call(&mut self, target: &Expr, args: &[Arg]) -> Result<Option<String>> {
        let E::Property(receiver, name, false, _) = &target.kind else {
            return Ok(None);
        };
        let E::Name(kind) = &receiver.kind else {
            return Ok(None);
        };
        if !matches!(kind.as_str(), "date" | "datetime" | "uuid")
            || self.bound_word(kind)
            || self.cx.modules[self.module].imports.contains_key(kind)
        {
            return Ok(None);
        }
        let at = span(target);
        let Some((operation, takes, result, test)) = call_of(kind, name) else {
            return Err(err("KS_CALL", at, &format!("{kind} has no {name}()")));
        };
        if test && !crate::modules::is_test_source(&self.cx.modules[self.module].path) {
            let message = "Only a test may set the clock";
            return Err(err("KS_TEST_ONLY", at, message));
        }
        if args.len() != usize::from(takes.is_some()) || args.iter().any(|a| a.label.is_some()) {
            return Err(err("KS_ARGUMENT", at, "Wrong number of arguments"));
        }
        if let (Some(ty), [arg]) = (takes, args) {
            let given = self.expr(&arg.value)?;
            self.cast(&given, ty, Some(&arg.value))?;
        }
        self.host_value(operation, at)?;
        if kind == "date" {
            let key = self.key("date");
            self.emit(Op::Field(key, false));
        }
        Ok(Some(result.into()))
    }

    /// Emits an operation that reads the clock or the random source. A package
    /// needs the right, except where a default is read for its caller.
    #[cfg(feature = "host")]
    fn host_value(&mut self, operation: &str, at: Span) -> Result<()> {
        let hidden = |f: &Function| crate::modules::defaults::hidden(&f.name);
        if !self.function.is_some_and(hidden) {
            self.cx.check_value(self.module, operation, at)?;
        }
        let key = self.key(operation);
        self.emit(Op::Host(key));
        Ok(())
    }

    #[cfg(not(feature = "host"))]
    fn host_value(&mut self, _: &str, at: Span) -> Result<()> {
        Err(err("KS_HOST", at, "This program has no clock"))
    }

    /// Methods that take more than their written arguments.
    pub(super) fn typed_method(
        &mut self,
        kind: &str,
        name: &str,
        args: &[Arg],
    ) -> Result<Option<String>> {
        match (receiver(kind), name) {
            ("url", "with") => self.url_with(args)?,
            ("url", "without") => self.url_without(args)?,
            ("date" | "datetime", "isPast" | "isToday" | "isFuture") if args.is_empty() => {
                self.host_value("hostNow", self.at)?;
                let key = self.key(&format!("#{name}"));
                self.emit(Op::Method(key, 1));
                return Ok(Some("bool".into()));
            }
            _ => return Ok(None),
        }
        let key = self.key("with");
        self.emit(Op::Method(key, 1));
        Ok(Some("url".into()))
    }

    fn url_with(&mut self, args: &[Arg]) -> Result<()> {
        let mut seen: Vec<&str> = Vec::new();
        for arg in args {
            let at = (arg.start, arg.end);
            let part = PARTS
                .iter()
                .find(|(part, _)| arg.label.as_deref() == Some(part));
            let Some(&(part, ty)) = part else {
                return Err(err(
                    "KS_LABEL",
                    at,
                    "Name what to change: path, query or fragment",
                ));
            };
            if seen.contains(&part) {
                return Err(err("KS_DUPLICATE", at, "Duplicate method option"));
            }
            seen.push(part);
            let key = self.key(part);
            self.emit(Op::String(key));
            let given = self.expr(&arg.value)?;
            self.cast(&given, ty, Some(&arg.value))?;
        }
        self.changes(args.len())
    }

    fn url_without(&mut self, args: &[Arg]) -> Result<()> {
        let mut seen: Vec<&str> = Vec::new();
        for arg in args {
            let at = (arg.start, arg.end);
            self.refuse_listed(&arg.value, |word| PARTS[1..].iter().any(|p| p.0 == word))?;
            let part = match &arg.value.kind {
                E::Name(word) if arg.label.is_none() => PARTS[1..].iter().find(|p| p.0 == word),
                _ => None,
            };
            let Some(&(part, _)) = part else {
                return Err(err("KS_ARGUMENT", at, "Expected query or fragment"));
            };
            if seen.contains(&part) {
                return Err(err("KS_DUPLICATE", at, "Duplicate method option"));
            }
            seen.push(part);
            let key = self.key(part);
            self.emit(Op::String(key));
            self.emit(Op::Null);
        }
        self.changes(args.len())
    }

    fn changes(&mut self, count: usize) -> Result<()> {
        if count == 0 {
            return Err(err(
                "KS_ARGUMENT",
                self.at,
                "Say which part of the address to change",
            ));
        }
        self.emit(Op::Map(count));
        Ok(())
    }
}
