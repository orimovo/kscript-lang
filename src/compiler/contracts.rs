//! Behaviour contracts. `interface Reader { fn read(key: string): string }`
//! declares method signatures only. A struct satisfies it when it can see
//! every method with the same parameter names and types and a compatible
//! result, with no declaration naming the contract. Where a struct value
//! enters a contract slot, the compiler wraps it in a dispatch table of
//! function values that each call the struct's own method. The table holds
//! only the contract's methods, so nothing else of the receiver is
//! reachable, and each method runs the same checked call as a direct one.
use super::*;
use crate::syntax::{CONTRACT, ContractMethod, Generic, Param, signature_types, substitute};

impl Context<'_> {
    /// The declaration id when this kind is a behaviour contract.
    pub(super) fn contract(&self, kind: &str) -> Option<usize> {
        let id = rule_id(kind.trim_end_matches('?'))?;
        self.declarations
            .get(id)
            .filter(|decl| decl.members.iter().any(|(key, _)| key == CONTRACT))
            .map(|_| id)
    }

    /// The kind of each item, when this is a list of a behaviour contract.
    pub(super) fn contract_list(&self, kind: &str) -> Option<String> {
        let kind = format!("#{}", item_rule(kind)?);
        self.contract(&kind).map(|_| kind)
    }

    fn contract_methods(&self, id: usize) -> &[ContractMethod] {
        &self.declarations[id].contract
    }

    /// A diagnostic at a use site that also points at the contract's line.
    fn contract_error(&self, id: usize, method: &str, at: Span, message: &str) -> Value {
        let mut diag = err("KS_CONTRACT", at, message);
        if let Some(sig) = self.contract_methods(id).iter().find(|m| m.name == method) {
            diag["related"] = json!({"start": sig.start, "end": sig.end});
            diag["relatedFile"] = json!(self.modules[self.owner_of(id)].path.to_string_lossy());
        }
        diag["requirement"] = json!(method);
        diag
    }

    /// Why a struct does not satisfy a contract, or nothing when it does.
    pub(super) fn satisfies(
        &self,
        caller: usize,
        record: usize,
        contract: usize,
        at: Span,
    ) -> Result<()> {
        let shape = &self.program.rules[contract];
        let (record_name, contract_name) = (
            &self.declarations[record].name,
            &self.declarations[contract].name,
        );
        for sig in self.contract_methods(contract) {
            let name = sig.name.as_str();
            let missing = |why: &str| {
                self.contract_error(
                    contract,
                    name,
                    at,
                    &format!("{record_name} cannot stand for {contract_name}: {why}"),
                )
            };
            let Some((module, method)) = self.method_of(caller, record, name) else {
                if sig.optional {
                    continue;
                }
                return Err(missing(&format!("it has no method {name}")));
            };
            let function = self.functions[method - 1].1;
            let wanted = shape
                .fields
                .get(name)
                .and_then(|kind| rule_id(kind))
                .map(|id| self.signature_parts(id));
            let Some((wanted_params, wanted_result)) = wanted else {
                return Err(missing(text!("the contract is malformed")));
            };
            let own = &function.params[1..];
            if own.len() != sig.params.len()
                || own.iter().zip(&sig.params).any(|(have, (label, _))| {
                    have.name != *label
                        || have.optional
                        || have.default.is_some()
                        || have.group.is_some()
                })
            {
                return Err(missing(&format!(
                    "{name} needs the same parameter names, in order, all required"
                )));
            }
            // A bare call through the contract would drop the value silently.
            if sig.result.is_none()
                && (function.result.is_some() || self.gives_value(module, function))
            {
                let mut error = missing(&format!(
                    "{name} returns a value, and the contract declares none"
                ));
                error["help"] = json!(
                    "Declare the result type in the contract, or give the method a { } body that returns nothing."
                );
                return Err(error);
            }
            let params: Vec<String> = own.iter().map(|p| self.resolve(module, &p.ty)).collect();
            let result = self.resolve(module, function.result.as_deref().unwrap_or("any"));
            let compatible = params == wanted_params
                && (result == wanted_result
                    || wanted_result == "any"
                    || wanted_result.strip_suffix('?') == Some(result.as_str()));
            if !compatible {
                return Err(missing(&format!(
                    "{name} has another signature: expected {}, got {}",
                    self.spell(&wanted_params, &wanted_result),
                    self.spell(&params, &result)
                )));
            }
        }
        Ok(())
    }
}

impl Compiler<'_, '_> {
    /// A value of `actual` meets a contract slot. The value is on the stack.
    pub(super) fn cast_contract(
        &mut self,
        actual: &str,
        expected: &str,
        contract: usize,
        at: Span,
        internal: bool,
    ) -> Result<()> {
        let nullable = expected.ends_with('?');
        if actual == expected || Some(actual) == expected.strip_suffix('?') {
            return Ok(());
        }
        if actual == "null" && nullable {
            return Ok(());
        }
        // A value the compiler re-checks where a callback takes a contract
        // is already a table, so only its shape is verified. Written source
        // never converts `any` into a contract.
        if internal && matches!(actual, "any" | "null") {
            let pc = self.emit(Op::Refine(contract, nullable, false));
            self.spans[pc] = at;
            return Ok(());
        }
        let name = self.cx.declarations[contract].name.clone();
        let record = rule_id(actual).filter(|&id| {
            !actual.ends_with('?')
                && self
                    .cx
                    .declarations
                    .get(id)
                    .is_some_and(|decl| decl.base == "interface")
                && self.cx.contract(actual).is_none()
        });
        let Some(record) = record else {
            present(actual, at)?;
            return Err(err(
                "KS_TYPE",
                at,
                &format!("Expected a struct with the methods of {name}"),
            ));
        };
        self.cx.satisfies(self.module, record, contract, at)?;
        // The receiver goes to a hidden local, which each method value reads.
        let hidden = format!("#receiver{}", self.live);
        let slot = self.declare(&hidden, actual.to_owned(), false)?;
        self.emit(Op::Store(slot));
        let site = |kind: E| Expr {
            start: at.0,
            end: at.1,
            kind,
        };
        let mut table: Vec<(String, Expr)> = vec![];
        let sigs: Vec<ContractMethod> = self.cx.contract_methods(contract).to_vec();
        for sig in &sigs {
            let params: Vec<Param> = sig
                .params
                .iter()
                .map(|(label, _)| Param {
                    name: label.clone(),
                    ty: "any".into(),
                    optional: false,
                    default: None,
                    group: None,
                    written: false,
                    start: at.0,
                    end: at.1,
                })
                .collect();
            let args = sig
                .params
                .iter()
                .map(|(label, _)| Arg {
                    label: None,
                    value: site(E::Name(label.clone())),
                    start: at.0,
                    end: at.1,
                })
                .collect();
            let call =
                if sig.optional && self.cx.method_of(self.module, record, &sig.name).is_none() {
                    site(E::Null)
                } else {
                    site(E::Method(
                        Box::new(site(E::Name(hidden.clone()))),
                        sig.name.clone(),
                        args,
                        at.0,
                    ))
                };
            let function = Function {
                builder: None,
                generic: None,
                name: String::new(),
                export: false,
                params,
                result: None,
                body: vec![Stmt {
                    start: at.0,
                    end: at.1,
                    kind: S::Return(Some(call)),
                }],
            };
            table.push((sig.name.clone(), site(E::Fn(Box::new(function)))));
        }
        table.push((CONTRACT.into(), site(E::Str(name))));
        let literal = site(E::Map(table, vec![]));
        let saved = self.at;
        self.at = at;
        let kind = format!("#{contract}");
        let built = self.expr_for(&literal, &kind);
        self.at = saved;
        built?;
        self.scopes.last_mut().unwrap().remove(&hidden);
        Ok(())
    }

    /// `list->push(struct)` and `->prepend` on a list of a contract: the item
    /// enters as the contract, as each item of a written list does.
    pub(super) fn contract_item(
        &mut self,
        base: &str,
        name: &str,
        args: &[Arg],
    ) -> Result<Option<String>> {
        let Some(kind) = self.cx.contract_list(base) else {
            return Ok(None);
        };
        match (name, args) {
            ("push" | "prepend", [arg]) if arg.label.is_none() => {
                let given = self.expr_for(&arg.value, &kind)?;
                self.cast(&given, &kind, Some(&arg.value))?;
                let key = self.key(name);
                self.emit(Op::Method(key as u32, 1));
                Ok(Some(base.trim_end_matches('?').to_owned()))
            }
            ("push" | "prepend" | "insert" | "replaceAt", _) => Err(err(
                "KS_CONTRACT",
                self.at,
                text!("Add to a list of a contract with ->push(item) or ->prepend(item)"),
            )),
            _ => Ok(None),
        }
    }

    /// `value->method(args)` on a value held as a contract. The value is on
    /// the stack.
    pub(super) fn contract_call(
        &mut self,
        contract: usize,
        name: &str,
        args: &[Arg],
    ) -> Result<String> {
        let Some(sig) = self
            .cx
            .contract_methods(contract)
            .iter()
            .find(|m| m.name == name)
            .cloned()
        else {
            return Err(err(
                "KS_METHOD",
                self.at,
                &format!(
                    "{} has no method {name}. A contract exposes only its own",
                    self.cx.declarations[contract].name
                ),
            ));
        };
        let mut plain = vec![];
        for (i, arg) in args.iter().enumerate() {
            if let Some(label) = &arg.label
                && sig.params.get(i).is_none_or(|(want, _)| want != label)
            {
                return Err(err(
                    "KS_LABEL",
                    (arg.start, arg.end),
                    text!("Labels follow the contract's parameter names in order"),
                ));
            }
            plain.push(Arg {
                label: None,
                value: arg.value.clone(),
                start: arg.start,
                end: arg.end,
            });
        }
        let kind = self.cx.program.rules[contract].fields[name].clone();
        let key = self.key(name);
        self.emit(Op::Field(key, false));
        let at = self.at;
        let result = self.apply_typed(&kind, &plain, at, at)?;
        if sig.result.is_none() {
            self.returned = (self.body.ops.len(), updates::Back::Nothing);
        }
        Ok(result)
    }
}

impl Compiler<'_, '_> {
    /// A variable bounded by a contract stands for the contract inside the
    /// callee, so its result is the contract and not the struct passed in.
    pub(super) fn hold_contracts(
        &self,
        owner: usize,
        generic: &Generic,
        inferred: &mut [(String, String)],
    ) {
        for (var, kind) in inferred.iter_mut() {
            let bound = generic
                .vars
                .iter()
                .position(|v| v == var)
                .and_then(|at| generic.bounds.get(at))
                .and_then(|bound| bound.as_deref());
            if let Some(bound) = bound {
                let resolved = self.cx.resolve(owner, bound);
                if self.cx.contract(&resolved).is_some() && *kind != "any" {
                    *kind = resolved;
                }
            }
        }
    }

    /// A callback parameter written with type variables, such as
    /// `fn(T): bool`, takes the kinds the earlier arguments gave them. A
    /// variable nothing fixed is `any`. Nothing changes without one.
    pub(super) fn specialise_callback(
        &mut self,
        owner: usize,
        generic: &Generic,
        written: &str,
        inferred: &[(String, String)],
    ) -> Option<String> {
        let nullable = written.ends_with('?');
        let plain = written.trim_end_matches('?');
        let (params, result) = signature_types(plain)?;
        let names = |part: &str| {
            part.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
                .any(|word| generic.vars.iter().any(|v| v == word))
        };
        if !params.iter().chain([&result]).any(|part| names(part)) {
            return None;
        }
        let map: Vec<(String, String)> = generic
            .vars
            .iter()
            .map(|v| {
                let kind = inferred
                    .iter()
                    .find(|(name, _)| name == v)
                    .map_or("any", |(_, kind)| kind.as_str());
                (v.clone(), kind.to_owned())
            })
            .collect();
        let kind = |part: &str| -> String {
            let swapped = substitute(part, &map);
            self.cx.resolve(owner, &swapped)
        };
        let params: Vec<String> = params.iter().map(|part| kind(part)).collect();
        let result = kind(result);
        let spelled = self.cx.spell(&params, &result);
        let id = self.cx.signature(params, result, spelled);
        Some(format!("#{id}{}", if nullable { "?" } else { "" }))
    }
}
