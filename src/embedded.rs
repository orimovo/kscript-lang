//! One trusted, self-contained KScript export. Only data crosses the call
//! boundary. Compilation, module lookup and host I/O stay outside the VM call.
use crate::{
    compiler, modules,
    values::{TextOutput, Val},
    vm::{Op, Program},
};

pub(crate) struct Handler {
    program: Program,
}

impl Handler {
    pub(crate) fn compile(source: &str, export: &str) -> Result<Self, String> {
        let code = |e: serde_json::Value| e["code"].as_str().unwrap_or("KS_COMPILE").to_owned();
        let module = modules::embedded(source).map_err(code)?;
        Self::checked(
            compiler::compile_export(std::slice::from_ref(&module), export).map_err(code)?,
        )
    }

    /// A catalogue package with its declared catalogue dependencies. Every
    /// module holds only declarations, and none may reach the host.
    #[cfg(feature = "docs")]
    pub(crate) fn compile_graph(graph: &[modules::Module], export: &str) -> Result<Self, String> {
        use crate::syntax::S;
        let code = |e: serde_json::Value| e["code"].as_str().unwrap_or("KS_COMPILE").to_owned();
        for module in graph {
            #[cfg(feature = "host")]
            if module.host_adapter() {
                return Err("KS_HOST".into());
            }
            if module.stmts.iter().any(|s| {
                !matches!(&s.kind, S::Bind { mode, .. } if mode == "const")
                    && !matches!(
                        s.kind,
                        S::Fn(_)
                            | S::Type(_)
                            | S::AddOn(_)
                            | S::Constant { .. }
                            | S::Import { .. }
                            | S::Reexport { .. }
                    )
            }) {
                return Err("KS_MODULE_BODY".into());
            }
        }
        Self::checked(compiler::compile_export(graph, export).map_err(code)?)
    }

    fn checked(program: Program) -> Result<Self, String> {
        // Disallow output and host calls even in private helpers and
        // conditionally taken paths.
        for op in program.bodies.iter().flat_map(|b| &b.ops) {
            if matches!(op, Op::Echo) {
                return Err("KS_OUTPUT".into());
            }
            #[cfg(feature = "host")]
            if matches!(op, Op::Host(_)) {
                return Err("KS_HOST".into());
            }
        }
        Ok(Self { program })
    }

    pub(crate) fn call(&self, args: Vec<Val>) -> Result<Val, String> {
        for arg in &args {
            crate::room::edge(arg)?;
        }
        let value = self.call_own(args)?;
        crate::room::edge(&value)?;
        Ok(value)
    }

    /// For data that this command made itself, such as the pages of its
    /// documentation. It has the room of any value, not of what comes from
    /// outside.
    pub(crate) fn call_own(&self, args: Vec<Val>) -> Result<Val, String> {
        for arg in &args {
            check_bounds(arg)?;
            check_data(arg)?;
        }
        let value = self.program.call_export(args)?;
        check_bounds(&value)?;
        Ok(value)
    }
}

// Use the VM's depth, item and byte checks without copying potentially large
// strings or serialising the input into script source.
fn check_bounds(value: &Val) -> Result<(), String> {
    struct Sink;
    impl TextOutput for Sink {
        fn push_checked(&mut self, _: &str) -> Result<(), &'static str> {
            Ok(())
        }
    }
    value.append_text(&mut Sink, "KS_VALUE_LIMIT")
}

// Only traverse values after checking their depth. Native representations
// originate in the language's validators, never in unchecked host data.
fn check_data(value: &Val) -> Result<(), String> {
    match value {
        Val::Null | Val::Bool(_) | Val::Int(_) | Val::Str(_) => Ok(()),
        Val::Float(n) if n.is_finite() => Ok(()),
        Val::List(items) => items.iter().try_for_each(check_data),
        Val::Map(items) => items.values().try_for_each(check_data),
        _ => Err("KS_TYPE".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gc::Shared, values::MAX_BYTES};
    use Val::{Bool, Float, Int, List, Map, Null, Str};

    #[test]
    fn reusable_export_calls_helpers_and_checks_typed_arguments() {
        let source = r#"
            type Count with [int] { min: 1 }
            fn double(n: int): int => n * 2
            export fn other(): int => 10
            export fn cost(n: Count, discount: bool): int => double(n) - (discount ? 1 : 0)
        "#;
        let handler = Handler::compile(source, "cost").unwrap();
        assert_eq!(handler.call(vec![Int(4), Bool(true)]), Ok(Int(7)));
        assert_eq!(
            handler.call(vec![Int(0), Bool(false)]),
            Err("KS_REFINEMENT".into())
        );
        assert_eq!(handler.call(vec![Int(2), Int(0)]), Err("KS_TYPE".into()));
        for args in [vec![Int(1)], vec![Int(1), Bool(false), Null]] {
            assert_eq!(handler.call(args), Err("KS_ARGUMENT".into()));
        }
        assert_eq!(handler.call(vec![Int(5), Bool(false)]), Ok(Int(10)));
        assert_eq!(
            Handler::compile(source, "other").unwrap().call(vec![]),
            Ok(Int(10))
        );
    }

    #[test]
    fn only_data_of_the_command_itself_is_larger_than_a_message() {
        let handler = Handler::compile("export fn same(x: string): string => x", "same").unwrap();
        let text = || Str("x".repeat(MAX_BYTES + 1).as_str().into());
        assert_eq!(handler.call(vec![text()]), Err("KS_VALUE_LIMIT".into()));
        assert_eq!(handler.call_own(vec![text()]), Ok(text()));
        let deep = (0..80).fold(Null, |value, _| List(Shared::new(vec![value])));
        let handler = Handler::compile("export fn same(x: any): any => x", "same").unwrap();
        assert_eq!(handler.call_own(vec![deep]), Err("KS_VALUE_LIMIT".into()));
    }

    #[test]
    fn nested_data_and_nullable_results_are_passed_without_source_interpolation() {
        let handler = Handler::compile(
            "export fn item(data: any, keep: bool): map? => keep ? data : null",
            "item",
        )
        .unwrap();
        let text = Str(r#""); echo "{secret}"; assert(false); //"#.into());
        let data = Map(Shared::new(
            [(
                "key".into(),
                List(Shared::new(vec![text, Null, Bool(false)])),
            )]
            .into(),
        ));
        assert_eq!(handler.call(vec![data.clone(), Bool(true)]), Ok(data));
        assert_eq!(
            handler.call(vec![Int(3), Bool(true)]),
            Err("KS_TYPE".into())
        );
        assert_eq!(handler.call(vec![Int(3), Bool(false)]), Ok(Null));
    }

    #[test]
    fn native_and_nullable_arguments_use_normal_runtime_conversions() {
        let handler = Handler::compile(
            "export fn domain(x: email?): string? => x?.domain",
            "domain",
        )
        .unwrap();
        assert_eq!(handler.call(vec![Null]), Ok(Null));
        assert_eq!(
            handler.call(vec![Str("invalid".into())]),
            Err("KS_EMAIL".into())
        );
        assert_eq!(
            handler.call(vec![Str("Joan@Example.COM".into())]),
            Ok(Str("example.com".into()))
        );
    }

    #[test]
    fn no_imports_body_code_output_or_hidden_entries() {
        for (source, name, code) in [
            ("import \"./other.kscript\" as other", "f", "KS_IMPORT"),
            ("let value = 1", "f", "KS_MODULE_BODY"),
            ("echo 1", "f", "KS_MODULE_BODY"),
            ("fn f(): int => 1", "f", "KS_PRIVATE"),
            ("export fn f(): int => 1", "missing", "KS_CALL"),
            ("export fn f(): int => 1", "f(); echo 1", "KS_CALL"),
            ("export fn f(): int { echo 2; return 1 }", "f", "KS_OUTPUT"),
            (
                "fn helper() { echo 1 }\nexport fn f(): int => 2",
                "f",
                "KS_OUTPUT",
            ),
            ("export fn f() => 1", "f", "KS_SIGNATURE"),
            ("export fn f(x?: bool): int => 1", "f", "KS_SIGNATURE"),
            ("export fn f(x: int = 0): int => 1", "f", "KS_SIGNATURE"),
            ("export fn f(a|b: int): int => 1", "f", "KS_SIGNATURE"),
        ] {
            assert_eq!(
                Handler::compile(source, name).err().as_deref(),
                Some(code),
                "{source}"
            );
        }
    }

    #[test]
    fn vm_and_host_limits_apply_on_every_invocation() {
        let handler =
            Handler::compile("export fn f(n: int): int => n == 0 ? 0 : f(n - 1)", "f").unwrap();
        assert_eq!(
            handler.call(vec![Int(1000)]),
            Err("KS_RESOURCE_LIMIT".into())
        );
        assert_eq!(handler.call(vec![Int(999)]), Ok(Int(0)));
        let handler = Handler::compile("export fn f(x: any): any => x", "f").unwrap();
        let mut deep = Null;
        for _ in 0..65 {
            deep = List(Shared::new(vec![deep]));
        }
        for arg in [
            deep,
            Str("a".repeat(MAX_BYTES + 1).into()),
            List(Shared::new(vec![Null; 10_001])),
        ] {
            assert_eq!(handler.call(vec![arg]), Err("KS_VALUE_LIMIT".into()));
        }
        for arg in [
            List(Shared::new(vec![Float(f64::NAN)])),
            Val::Handle("".into()),
        ] {
            assert_eq!(handler.call(vec![arg]), Err("KS_TYPE".into()));
        }
        assert_eq!(handler.call(vec![Float(1.5)]), Ok(Float(1.5)));
    }

    #[test]
    fn source_and_returned_literals_have_independent_limits() {
        let source = " ".repeat(4 * 1024 * 1024 + 1);
        assert_eq!(
            Handler::compile(&source, "f").err().as_deref(),
            Some("KS_MODULE_LIMIT")
        );
        let source = format!("export fn f(): string => '{}'", "a".repeat(MAX_BYTES + 1));
        let handler = Handler::compile(&source, "f").unwrap();
        assert_eq!(handler.call(vec![]), Err("KS_VALUE_LIMIT".into()));
    }
}
