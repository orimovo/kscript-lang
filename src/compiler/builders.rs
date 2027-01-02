//! A named builder is a private function. Resolve its library contract even
//! when checking an ordinary script, without evaluating any declarations.
use super::*;

impl Compiler<'_, '_> {
    pub(super) fn builder_block(&self, f: &Function, alias: &str) -> Result<(usize, usize)> {
        let at = f.params.first().map_or(self.at, |p| (p.start, p.end));
        let owner = *self.cx.modules[self.module]
            .imports
            .get(alias)
            .ok_or_else(|| {
                err(
                    "KS_IMPORT",
                    at,
                    text!("Import the builder library directly"),
                )
            })?;
        let id = *self.cx.names[owner]
            .get("block")
            .ok_or_else(|| err("KS_CALL", at, text!("Missing builder export block")))?;
        self.check_access(owner, id, at)?;
        let block = self.cx.functions[id - 1].1;
        if !block.export
            || !matches!(&block.params[..], [name, parent]
                if name.name == "name" && name.ty == "string"
                && parent.name == "parent" && parent.ty == "map")
            || block
                .params
                .iter()
                .any(|p| p.optional || p.group.is_some() || p.default.is_some())
            || !block.result.as_deref().is_some_and(|kind| {
                self.cx.type_ids[owner].get(kind).is_some_and(|&id| {
                    let decl = self.cx.declarations[id];
                    decl.export && decl.base == "interface"
                })
            })
        {
            return Err(err(
                "KS_SIGNATURE",
                at,
                text!(
                    "Expected export fn block(name: string, parent: map) returning a public interface"
                ),
            ));
        }
        let state = self.cx.resolve(owner, block.result.as_deref().unwrap());
        if f.export
            || !matches!(&f.params[..], [p] if !p.optional && p.default.is_none()
            && p.group.is_none() && self.cx.resolve(self.module, &p.ty) == state)
            || f.result
                .as_ref()
                .is_none_or(|t| self.cx.resolve(self.module, t) != state)
        {
            return Err(err(
                "KS_SIGNATURE",
                at,
                text!("A builder must take and return its library's block interface"),
            ));
        }
        Ok((owner, id))
    }
}

/// The caller supplies the selector and parent map as data. Intermediate
/// builders return their state directly, so only the leaf calls the handler.
#[cfg(feature = "ide")]
pub(crate) fn compile_builder(
    modules: &[Module],
    owner: usize,
    builder: &str,
    handler: Option<&str>,
) -> Result<Program> {
    command_input(&modules[0], false)?;
    let compiled = compile_with_root(
        modules,
        #[cfg(feature = "debug")]
        None,
        None,
        false,
        |c| {
            let id = *c.cx.names[0]
                .get(builder)
                .ok_or_else(|| err("KS_CALL", c.at, "Unknown builder"))?;
            let f = c.cx.functions[id - 1].1;
            let declaration = f
                .builder
                .as_ref()
                .ok_or_else(|| err("KS_SIGNATURE", c.at, "Expected a named builder"))?;
            let (library, block) = c.builder_block(f, &declaration.alias)?;
            if library != owner {
                return Err(err(
                    "KS_IMPORT",
                    c.at,
                    "Builder belongs to a different library",
                ));
            }
            c.cx.plans = true;
            let selector = c.slot()?;
            let parent = c.slot()?;
            let guard = c.emit(Op::Guard(0, false));
            if handler.is_some() {
                c.emit(Op::Load(selector));
                c.cast("any", "string", None)?;
            }
            c.emit(Op::Load(selector));
            c.cast("any", "string", None)?;
            c.emit(Op::Load(parent));
            c.cast("any", "map", None)?;
            let pair = c.layout(vec![0, 1]);
            let single = c.layout(vec![0]);
            c.emit(Op::Call(block as u32, pair as u32));
            c.emit(Op::Call(id as u32, single as u32));
            if let Some(name) = handler {
                let (command, g) = c.command_export(owner, name, 2)?;
                if c.cx.resolve(owner, &g.params[1].ty) != c.cx.resolve(0, &f.params[0].ty) {
                    return Err(err(
                        "KS_SIGNATURE",
                        c.at,
                        "Handler must take the builder interface",
                    ));
                }
                c.emit(Op::Call(command as u32, pair as u32));
            }
            c.end_plan(guard);
            Ok(())
        },
    )?;
    command_program(compiled)
}

#[cfg(all(test, feature = "ide"))]
mod tests {
    use super::*;
    use crate::{gc::Shared, modules::memory};

    const LIB: &str = "
export interface Card { title: string }
export interface Other { title: string }
export fn block(name: string, parent: map): Card {
    return {title: parent.length == 0 ? name : 'nested'}
}
export fn mark(self: Card): Card { return {title: self.title + '!'} }
export fn render(key: string, value: Card): string => key + value.title
";
    const BASE: &str = "tag base(default) { fn build(item: Card) => item->mark() }";

    fn graph(body: &str, library: &str) -> Vec<Module> {
        let mut root = crate::modules::memory_source("", true).unwrap();
        root.source = format!("import './cards.kscript' as tag\n{body}").into();
        root.stmts = crate::syntax::parse(&root.source).unwrap();
        root.imports.insert("tag".into(), 1);
        vec![root, memory(library).unwrap()]
    }

    #[test]
    fn parent_is_data_and_only_the_selected_builder_runs() {
        let modules = graph(
            &format!(
                "{BASE}
tag child(extends: base) {{ fn build(item: Card) {{ return item }} }}
tag unused {{ fn build(item: Card) {{ assert(false); return item }} }}"
            ),
            LIB,
        );
        compile(&modules).unwrap().program.run().unwrap();
        let base = compile_builder(&modules, 1, "#tag:base", None).unwrap();
        let data = base
            .call_export(vec![
                Val::Str("base".into()),
                Val::Map(Shared::new(crate::values::Entries::new())),
            ])
            .unwrap();
        assert_eq!(data.field("title").unwrap().text(), "base!");
        let leaf = compile_builder(&modules, 1, "#tag:child", Some("render")).unwrap();
        let result = leaf
            .call_export(vec![Val::Str("child".into()), data])
            .unwrap();
        assert_eq!(result.text(), "childnested");
        assert_eq!(
            leaf.call_export(vec![Val::Str("child".into()), Val::Null])
                .unwrap_err(),
            "KS_TYPE"
        );
    }

    fn plan(body: &str, builder: &str, parent: Val) -> Result<Val> {
        let mut modules = graph(body, LIB);
        crate::modules::link_factories(&mut modules)?;
        compile(&modules)?;
        let name = builder.rsplit(':').next().unwrap();
        let program = compile_builder(&modules, 1, builder, None)?;
        program
            .call_export(vec![Val::Str(name.into()), parent])
            .map_err(|code| crate::json::json!({ "code": code }))
    }

    #[test]
    fn children_lower_to_the_same_builder() {
        let empty = || Val::Map(Shared::new(crate::values::Entries::new()));
        let built = plan(BASE, "#tag:base", empty()).unwrap();
        let listed = plan("tag base(default) { mark() }", "#tag:base", empty()).unwrap();
        assert_eq!(built, listed);
        assert_eq!(listed.field("title").unwrap().text(), "base!");
        let twice = plan("tag base { mark(); mark() }", "#tag:base", empty()).unwrap();
        assert_eq!(twice.field("title").unwrap().text(), "base!!");
        let mut modules = graph(
            "tag base(default) { mark() }\ntag child(extends: base) {}",
            LIB,
        );
        crate::modules::link_factories(&mut modules).unwrap();
        let S::Fn(f) = &modules[0].stmts[2].kind else {
            panic!("expected a builder")
        };
        let b = f.builder.as_ref().unwrap();
        assert_eq!((b.default, b.parent.as_deref()), (false, Some("base")));
        let inherited = plan(
            "tag base(default) { mark() }\ntag child(extends: base) {}",
            "#tag:child",
            listed,
        )
        .unwrap();
        assert_eq!(inherited.field("title").unwrap().text(), "nested");
        let limit = format!("tag base {{ {} }}", "mark(); ".repeat(crate::syntax::LIMIT));
        assert!(plan(&limit, "#tag:base", empty()).is_ok());
        let too_long = format!(
            "tag base {{ {} }}",
            "mark(); ".repeat(crate::syntax::LIMIT + 1)
        );
        for (source, code) in [
            ("tag base(default, default) { mark() }", "KS_SYNTAX"),
            ("tag base(port: 1) { mark() }", "KS_SYNTAX"),
            ("tag base { mark() { return 1 } }", "KS_SYNTAX"),
            ("tag base { mark()->use(1) }", "KS_SYNTAX"),
            ("tag base { missing() }", "KS_METHOD"),
            (too_long.as_str(), "KS_SYNTAX"),
        ] {
            let diagnostic = plan(source, "#tag:base", empty()).unwrap_err();
            assert_eq!(diagnostic["code"], code, "{source} {diagnostic}");
        }
    }

    #[test]
    fn ordinary_check_requires_the_library_contract_and_lexical_scope() {
        for (source, library, code) in [
            (
                BASE.into(),
                LIB.replace("parent: map", "parent: any"),
                "KS_SIGNATURE",
            ),
            (
                BASE.into(),
                LIB.replace("export fn block", "fn block"),
                "KS_PRIVATE",
            ),
            (
                BASE.replace("item: Card", "item: Other"),
                LIB.into(),
                "KS_SIGNATURE",
            ),
            (
                BASE.replace(") =>", "): Other =>"),
                LIB.into(),
                "KS_SIGNATURE",
            ),
            (format!("{BASE}\necho item"), LIB.into(), "KS_NAME"),
            (
                BASE.replace("=> item->mark()", "{ break; return item }"),
                LIB.into(),
                "KS_LOOP",
            ),
            (
                BASE.replace("=> item->mark()", "{ continue; return item }"),
                LIB.into(),
                "KS_LOOP",
            ),
            (
                BASE.replace("=> item->mark()", "{ if false { return item } }"),
                LIB.into(),
                "KS_RETURN",
            ),
        ] {
            let modules = graph(&source, &library);
            let diagnostic = compile(&modules).err().expect("invalid builder");
            assert_eq!(diagnostic["code"], code, "{source} {diagnostic}");
            assert!(diagnostic["end"].as_u64().unwrap() as usize <= modules[0].source.len());
        }
    }

    #[test]
    fn command_is_bound_to_the_owner_and_exact_interface_without_output() {
        for (owner, library, code) in [
            (0, LIB.into(), "KS_IMPORT"),
            (
                1,
                LIB.replace("value: Card", "value: Other"),
                "KS_SIGNATURE",
            ),
            (1, LIB.replace("value: Card", "value: any"), "KS_SIGNATURE"),
            (
                1,
                LIB.replace("export fn render", "fn render"),
                "KS_SIGNATURE",
            ),
            (1, format!("{LIB}\nfn hidden() {{ echo 1 }}"), "KS_OUTPUT"),
        ] {
            let modules = graph(BASE, &library);
            let diagnostic =
                compile_builder(&modules, owner, "#tag:base", Some("render")).unwrap_err();
            assert_eq!(diagnostic["code"], code, "{diagnostic}");
        }
    }
}
