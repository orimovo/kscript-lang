//! Discover typed project inputs only in the files named by a selected command.
//! Names come from literal fields in the parsed graph. Discovery never runs a plan.
use super::*;
use crate::syntax::{E, Expr};
use crate::vm::Program;

const MAX_TARGETS: usize = 64;

pub(super) struct Target {
    graph: usize,
    owner: usize,
    statement: Option<usize>,
    pub(super) provider: String,
}

pub(super) struct Registry<'a> {
    app: &'a Package,
    specs: &'a BTreeMap<String, Value>,
    graphs: Vec<Vec<Module>>,
    pub(super) targets: BTreeMap<String, Target>,
    legacy: Option<Target>,
}

fn conflict() -> Value {
    error(
        "KS_COMMAND_CONFLICT",
        "Repeated target name or ambiguous command provider",
    )
}

fn target_error() -> Value {
    error(
        "KS_COMMAND_TARGET",
        "Use a unique literal name in each top-level provider block",
    )
}

fn provider_error() -> Value {
    error(
        "KS_IMPORT",
        "The block must be supplied by a direct command provider",
    )
}

fn limit() -> Value {
    error("KS_MODULE_LIMIT", "Too many command inputs or targets")
}

fn files(app: &Package, filename: &str) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let file = resolve_path(app, &app.root, filename, false)?;
    if lock_exists(&file)? {
        paths.push(file);
    }
    let directory = app.root.join(
        filename
            .strip_suffix(".kscript")
            .ok_or_else(manifest_error)?,
    );
    match directory.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Ok(_)
            if regular(&directory)?.is_dir()
                && !has_manifest(&directory)?
                && !app.dependency_roots.contains(&directory) =>
        {
            for (i, item) in fs::read_dir(&directory).map_err(|_| denied())?.enumerate() {
                if i >= 256 {
                    return Err(limit());
                }
                let path = item.map_err(|_| denied())?.path();
                if path.extension().is_none_or(|ext| ext != "kscript") {
                    continue;
                }
                if paths.len() >= MAX_TARGETS {
                    return Err(limit());
                }
                let relative = path
                    .strip_prefix(&app.root)
                    .map_err(|_| denied())?
                    .to_str()
                    .ok_or_else(denied)?;
                let name = relative.replace(std::path::MAIN_SEPARATOR, "/");
                if !regular(&path)?.is_file() || !local_path(&name) {
                    return Err(denied());
                }
                paths.push(resolve_path(app, &app.root, &name, false)?);
            }
        }
        _ => return Err(denied()),
    }
    paths.sort();
    if paths.is_empty() {
        return Err(error(
            "KS_INPUT",
            &format!("Define a target in {filename} or in the adjacent directory of the same name"),
        ));
    }
    Ok(paths)
}

fn registration(expr: &Expr) -> Option<(&str, &str)> {
    let (receiver, args) = match &expr.kind {
        E::Scope(alias, args, _) => (alias.as_ref(), args),
        E::Call(callee, args) => (callee.block_alias()?, args),
        _ => return None,
    };
    let E::Name(alias) = &receiver.kind else {
        return None;
    };
    let mut names = args
        .iter()
        .filter(|arg| arg.label.as_deref() == Some("name"));
    let E::Str(name) = &names.next()?.value.kind else {
        return None;
    };
    (names.next().is_none() && name.len() <= 128 && identifier_part(name)).then_some((alias, name))
}

/// What a plan threw, in the words of whoever refused it. The text comes from
/// a package, so it is one line without control characters.
fn refused(thrown: &Val) -> Value {
    let text = |key: &str| match thrown {
        Val::Map(fields) => match fields.get(key) {
            Some(Val::Str(text)) => &**text,
            _ => "",
        },
        _ => "",
    };
    let (kind, message) = (text("type"), text("message"));
    let code = match kind {
        "Type" => crate::runtime::failure_code(thrown),
        _ => "KS_THROW".into(),
    };
    let line = message.trim().chars();
    let line: String = line
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(1000)
        .collect();
    let line = match line.as_str() {
        "" => "The project or library rejected this command input",
        line => line,
    };
    let mut found = error(&code, line);
    found["error"] = json!(kind);
    found
}

impl<'a> Registry<'a> {
    pub(super) fn discover(
        app: &'a Rc<Package>,
        omit: &Labels,
        specs: &'a BTreeMap<String, Value>,
    ) -> Result<Self> {
        let mut result = Self {
            app,
            specs,
            graphs: vec![],
            targets: BTreeMap::new(),
            legacy: None,
        };
        let filename = specs.values().next().unwrap()["file"]
            .as_str()
            .ok_or_else(manifest_error)?;
        let paths = files(app, filename)?;
        let mut budget = MAX_BYTES;
        for path in paths {
            let mut graph = Graph::new(app, omit.clone(), true, None);
            graph.budget = budget;
            graph.visit(app, path.clone(), 0)?;
            #[cfg(feature = "host")]
            graph.find_blocks()?;
            crate::modules::link_factories(&mut graph.modules)?;
            budget = graph.budget;
            let id = result.graphs.len();
            let entry = &graph.modules[0];
            let providers: BTreeMap<_, _> = entry
                .stmts
                .iter()
                .filter_map(|stmt| {
                    let S::Import { path, alias, .. } = &stmt.kind else {
                        return None;
                    };
                    // A provider is addressed by the alias the file writes.
                    (specs.contains_key(path) && !syntax::is_hidden_alias(alias))
                        .then_some((alias.as_str(), path.as_str()))
                })
                .collect();
            let provider = |alias: &str, owner: usize| {
                let spec = *providers.get(alias)?;
                graph.modules[owner]
                    .manifest
                    .as_ref()
                    .and_then(|m| m["name"].as_str())
                    .filter(|key| *key == spec)
            };
            let mut blocks = false;
            for (index, stmt) in entry.stmts.iter().enumerate() {
                match &stmt.kind {
                    S::Import { .. }
                    | S::Reexport { .. }
                    | S::Type(_)
                    | S::AddOn(_)
                    | S::Constant { .. } => continue,
                    S::Fn(f) if f.builder.is_none() => continue,
                    S::Expr(_) | S::Fn(_) => {
                        let (alias, name) = match &stmt.kind {
                            S::Expr(expr) => registration(expr),
                            S::Fn(f) => f
                                .builder
                                .as_ref()
                                .map(|b| (b.alias.as_str(), b.name.as_str())),
                            _ => None,
                        }
                        .filter(|(_, n)| n.len() <= 128 && identifier_part(n))
                        .ok_or_else(|| at(target_error(), &path, Some(stmt)))?;
                        let owner = *entry.imports.get(alias).ok_or_else(|| {
                            error("KS_IMPORT", "Import the target provider directly")
                        })?;
                        let package = provider(alias, owner).ok_or_else(provider_error)?;
                        // A lowered `to: alias(...)` must name a pinned command provider too.
                        if let S::Fn(f) = &stmt.kind
                            && f.builder.is_some()
                            && f.body.iter().any(|s| match &s.kind {
                                S::Bind { name, .. } => name
                                    .strip_prefix("#to")
                                    .and_then(|n| n.split_once(':'))
                                    .is_some_and(|(_, to)| {
                                        entry
                                            .imports
                                            .get(to)
                                            .and_then(|&o| provider(to, o))
                                            .is_none()
                                    }),
                                _ => false,
                            })
                        {
                            return Err(at(provider_error(), &path, Some(stmt)));
                        }
                        if result.targets.len() >= MAX_TARGETS {
                            return Err(limit());
                        }
                        let target = Target {
                            graph: id,
                            owner,
                            statement: Some(index),
                            provider: package.to_owned(),
                        };
                        if result.targets.insert(name.to_owned(), target).is_some() {
                            return Err(conflict());
                        }
                        blocks = true;
                    }
                    _ => {
                        return Err(at(
                            error(
                                "KS_MODULE_BODY",
                                "Only declarations and named command blocks are allowed",
                            ),
                            &path,
                            Some(stmt),
                        ));
                    }
                }
            }
            let mut owners = entry
                .imports
                .iter()
                .filter_map(|(alias, &owner)| provider(alias, owner).map(|p| (owner, p)));
            if blocks {
                if entry.stmts.iter().any(|stmt| match &stmt.kind {
                    S::Fn(f) if f.export => specs.values().any(|spec| spec["export"] == f.name),
                    _ => false,
                }) {
                    return Err(conflict());
                }
            } else {
                if path != app.root.join(filename) {
                    return Err(target_error());
                }
                let (owner, p) = owners.next().ok_or_else(|| {
                    error(
                        "KS_IMPORT",
                        "The command input must directly import its library",
                    )
                })?;
                if owners.next().is_some() {
                    return Err(conflict());
                }
                result.legacy = Some(Target {
                    graph: id,
                    owner,
                    statement: None,
                    provider: p.to_owned(),
                });
            }
            result.graphs.push(graph.modules);
        }
        if result.legacy.is_some() && !result.targets.is_empty() {
            return Err(conflict());
        }
        let mut defaults = 0;
        for (name, t) in &result.targets {
            if let Some((_, b)) = result.builder(t) {
                if name == "none" {
                    return Err(target_error());
                }
                defaults += usize::from(b.default);
                result.chain(name, t)?;
            }
        }
        if defaults > 1 {
            return Err(conflict());
        }
        Ok(result)
    }

    fn builder(&self, t: &Target) -> Option<(&str, &crate::syntax::Builder)> {
        let S::Fn(f) = &self.graphs[t.graph][0].stmts[t.statement?].kind else {
            return None;
        };
        Some((&f.name, f.builder.as_ref()?))
    }

    fn chain<'b>(&'b self, name: &'b str, t: &'b Target) -> Result<Vec<(&'b str, &'b Target)>> {
        let mut chain = vec![(name, t)];
        let mut current = t;
        while let Some(parent) = self.builder(current).and_then(|(_, b)| b.parent.as_deref()) {
            if chain.len() >= 16 || chain.iter().any(|(n, _)| *n == parent) {
                return Err(error(
                    "KS_ENV_CYCLE",
                    "Circular or excessively deep environment inheritance",
                ));
            }
            current = self
                .targets
                .get(parent)
                .filter(|p| p.provider == t.provider && self.builder(p).is_some())
                .ok_or_else(target_error)?;
            chain.push((parent, current));
        }
        Ok(chain)
    }

    pub(super) fn list(&self, command: &str) -> Value {
        let entries = self.targets.iter().map(|(name,t)| {
            let path = &self.graphs[t.graph][0].path;
            let file = path.strip_prefix(&self.app.root).expect("validated command path");
            let mut entry=json!({"name": name, "provider": t.provider, "file": file.to_string_lossy().replace('\\', "/")})
            ;
            if let Some((_,b))=self.builder(t) {
                entry["default"]=json!(b.default);
                entry["extends"]=json!(b.parent);
            }
            entry
        }).collect::<Vec<_>>();
        json!({"command":command,"targets":entries,"selector":self.legacy.as_ref().map(|t|&t.provider)})
    }

    pub(super) fn select<'b>(
        &'b self,
        name: Option<&'b str>,
        option: &str,
    ) -> Result<(&'b str, &'b Target)> {
        if let Some(t) = &self.legacy {
            return Ok((
                name.ok_or_else(|| {
                    error(
                        "KS_COMMAND_USAGE",
                        &format!("Supply {option} NAME for this project's selector"),
                    )
                })?,
                t,
            ));
        }
        if let Some(name) = name {
            return Ok((
                name,
                self.targets.get(name).ok_or_else(|| {
                    let mut unknown = error(
                        "KS_COMMAND_TARGET",
                        "Unknown target. Use --list to see registered targets.",
                    );
                    unknown["names"] = json!(self.targets.keys().collect::<Vec<_>>());
                    unknown
                })?,
            ));
        }
        if let Some((name, t)) = self
            .targets
            .iter()
            .find(|(_, t)| self.builder(t).is_some_and(|(_, b)| b.default))
        {
            return Ok((name, t));
        }
        if self.targets.len() != 1 {
            let mut unclear = error(
                "KS_COMMAND_AMBIGUOUS",
                &format!("Choose a target with {option} NAME or inspect --list"),
            );
            unclear["names"] = json!(self.targets.keys().collect::<Vec<_>>());
            return Err(unclear);
        }
        let (name, t) = self.targets.first_key_value().unwrap();
        Ok((name, t))
    }

    /// Add names to `env(require:)` of a listed block before its target takes
    /// the setup, so that the target passes them on or refuses them by its own
    /// rule. A block that calls its target itself has no such place.
    #[cfg(feature = "host")]
    pub(super) fn require(&mut self, name: &str, names: &Value) {
        let names: Vec<_> = names.as_array().into_iter().flatten().collect();
        let Some(t) = self.targets.get(name).filter(|_| !names.is_empty()) else {
            return;
        };
        let Some(index) = t.statement else { return };
        let S::Fn(f) = &mut self.graphs[t.graph][0].stmts[index].kind else {
            return;
        };
        let bound = f.body.iter_mut().find_map(|s| match &mut s.kind {
            S::Bind { name, value, .. } if name.starts_with("#to") => Some(value),
            _ => None,
        });
        let Some(setup) = bound else { return };
        let (start, end) = (setup.start, setup.end);
        let expr = |kind| Expr { kind, start, end };
        let names = names.into_iter().filter_map(Value::as_str);
        let names = names.map(|n| expr(E::Str(n.into()))).collect();
        let argument = syntax::Arg {
            label: Some("require".into()),
            value: expr(E::List(names)),
            start,
            end,
        };
        let before = std::mem::replace(setup, expr(E::Null));
        setup.kind = E::Method(Box::new(before), "env".into(), vec![argument], start);
    }

    pub(super) fn evaluate(&self, name: &str, target: &Target, deploy: bool) -> Result<Value> {
        let plan = || self.evaluate_chain(name, target, deploy);
        #[cfg(feature = "host")]
        let plan = || crate::system::with_plan_deadline(plan);
        plan()
    }

    /// Why `select` chose a target nobody named.
    #[cfg(feature = "host")]
    pub(super) fn reason(&self, target: &Target) -> &'static str {
        match self.builder(target) {
            Some((_, b)) if b.default => "default",
            _ => "sole",
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn dotenv_target(&self) -> Result<Option<String>> {
        let mut matched = Vec::new();
        for (name, t) in &self.targets {
            if let Some((_, b)) = self.builder(t)
                && !environment::guarded(name)
                && environment::has_file(&self.app.root, name)?
            {
                matched.push((name, b.default));
            }
        }
        let here: Vec<String> = matched.iter().map(|(name, _)| (*name).clone()).collect();
        match matched.as_slice() {
            [] => Ok(None),
            [(name, _)] => Ok(Some((*name).clone())),
            _ => matched
                .into_iter()
                .find(|(_, default)| *default)
                .map(|(name, _)| Some(name.clone()))
                .ok_or_else(|| environment::undecided(&here)),
        }
    }

    fn evaluate_chain(&self, name: &str, target: &Target, deploy: bool) -> Result<Value> {
        let mut state = stdio::from_json(json!({})).map_err(|_| target_error())?;
        for (selector, t) in self.chain(name, target)?.into_iter().rev() {
            let program = self.compile(t, deploy && selector == name)?;
            let mut locals = vec![Val::Null; program.bodies[0].slots];
            locals[0] = Val::Str(selector.to_owned().into());
            if self.builder(t).is_some() {
                locals[1] = state;
            }
            let plan = || program.call_export(locals);

            state = plan().map_err(|code| {
                error(&code, "The project or library rejected this command input")
            })?;
            if let Val::List(thrown) = &state
                && let [thrown] = thrown.as_slice()
            {
                return Err(refused(thrown));
            }
        }
        stdio::to_json(&state).map_err(|code| error(&code, "Invalid plan"))
    }

    fn compile(&self, target: &Target, deploy: bool) -> Result<Program> {
        let graph = &self.graphs[target.graph];
        let spec = &self.specs[&target.provider];
        if let Some((name, _)) = self.builder(target) {
            let handler = spec["handler"].as_str().ok_or_else(manifest_error)?;
            return compiler::compile_builder(graph, target.owner, name, deploy.then_some(handler));
        }
        if !deploy {
            return Err(target_error());
        }
        let expr = target
            .statement
            .and_then(|i| match &graph[0].stmts[i].kind {
                S::Expr(expr) => Some(expr),
                _ => None,
            });
        compiler::compile_command(
            graph,
            target.owner,
            spec["export"].as_str().ok_or_else(manifest_error)?,
            spec["handler"].as_str().ok_or_else(manifest_error)?,
            expr,
        )
    }

    pub(super) fn verify(&self, command: &str, write: bool, required: bool) -> Result<()> {
        if write {
            for t in self.targets.values().chain(self.legacy.iter()) {
                self.compile(t, true)?;
            }
        }
        if self.legacy.is_some() {
            let graph = &self.graphs[0];
            if write {
                return lock_program(graph).map(|_| ());
            }
            let demand = if required {
                Demand::Always
            } else {
                Demand::Rights
            };
            return verify(graph, false, Mode::Locked, demand).map(|_| ());
        }
        let path = self
            .app
            .root
            .join(format!("kscript.command-{command}.lock"));
        if !lock_exists(&path)? && !write {
            if required {
                return Err(error(
                    "KS_LOCK_MISSING",
                    &format!("Review the plan, then run kscript {command} --lock"),
                ));
            }
            return Ok(());
        }
        let relative = |path: &Path| {
            path.strip_prefix(&self.app.root)
                .ok()
                .and_then(Path::to_str)
                .map(|name| name.replace('\\', "/"))
                .ok_or_else(denied)
        };
        let mut files = BTreeMap::new();
        for graph in &self.graphs {
            for m in graph {
                let name = relative(&m.path)?;
                let mut imports = BTreeMap::new();
                for (alias, id) in &m.imports {
                    imports.insert(alias, relative(&graph[*id].path)?);
                }
                let pin = json!({"sha256":digest(&m.source),"manifest":m.pinned_manifest(),"imports":imports});
                if files
                    .insert(name, pin.clone())
                    .is_some_and(|prev| prev != pin)
                {
                    return Err(conflict());
                }
            }
        }
        let data = json!({"schemaVersion":1,"registry":self.list(command),"files":files});
        let text = serde_json::to_string_pretty(&data).unwrap() + "\n";
        if text.len() > MAX_BYTES as usize {
            return Err(limit());
        }
        let mut budget = MAX_BYTES;
        if write {
            commit_lock(&path, &text)
        } else if read(&path, &mut budget)? != text {
            Err(error(
                "KS_LOCK_DRIFT",
                &format!("Command inputs changed. Review before running kscript {command} --lock"),
            ))
        } else {
            Ok(())
        }
    }
}
