//! `kscript worker`: a program of the application that takes one job from its
//! queues and calls the handler. The application makes that call, so the
//! handler has its rights and no library ever holds it.
use super::*;
use std::fmt::Write;
use syntax::E;

const WORKER: &str = "kscript/worker";
/// Where the generated file says it is.
pub(crate) const WORK: &str = "kscript worker";
/// How the entry names the worker. A file that has this name gets another.
const NAME: &str = "kscriptWorker";

pub(crate) struct Worker {
    pub(crate) graph: Vec<Module>,
    pub(crate) jobs: Vec<String>,
}

/// The library and the block, if a statement declares one.
pub(super) fn block<'a>(
    imports: &BTreeMap<String, usize>,
    stmt: &'a Stmt,
) -> Option<(usize, &'a String)> {
    let (_, name, value) = named_block(stmt)?;
    let E::Scope(target, args, _) = &value.kind else {
        return None;
    };
    let E::Name(alias) = &target.kind else {
        return None;
    };
    let named = args.first().and_then(syntax::Arg::implicit_name) == Some(name);
    named.then(|| Some((*imports.get(alias)?, name)))?
}

fn exports(module: &Module, name: &str) -> bool {
    let named = |s: &Stmt| matches!(&s.kind, S::Fn(f) if f.export && f.name == name);
    module.stmts.iter().any(named)
}

/// Whether the block has this function.
fn hook(stmt: &Stmt, name: &str) -> bool {
    let Some((.., value)) = named_block(stmt) else {
        return false;
    };
    let E::Scope(_, _, members) = &value.kind else {
        return false;
    };
    let written = |m: &syntax::Child| m.method.is_some() && m.name == name;
    members.iter().any(written)
}

fn missing(what: &str, message: &str, help: &str) -> Value {
    let mut error = error(what, message);
    error["help"] = json!(help);
    error
}

impl Graph<'_> {
    /// Where a library of the project is, once something imports it.
    fn library_module(&self, name: &str) -> Option<usize> {
        let package = self.packages.get(name)?;
        self.seen.get(&package.entry).copied().flatten()
    }

    /// Makes the entry's blocks of these libraries functions, as those of an
    /// imported file are, so that another file can name them.
    pub(super) fn export_blocks(&self, entry: &mut [Stmt], libraries: &[Option<usize>]) {
        let imports = &self.modules[0].imports;
        for stmt in entry {
            let Some((library, name)) = block(imports, stmt) else {
                continue;
            };
            if let S::Bind { value, .. } = &stmt.kind
                && libraries.contains(&Some(library))
            {
                *stmt = blocks::factory(name.clone(), value);
            }
        }
    }

    /// Puts the worker in place of what the entry does, and names the jobs.
    fn only_work(&mut self) -> Result<Vec<String>> {
        let owner = self.library_module("kscript/job");
        let queues = self.library_module("kscript/queue");
        let mut entry = self.declared();
        self.export_blocks(&mut entry, &[owner, queues]);
        self.modules[0].stmts = entry;
        // The handler has its time only with a library that says how long.
        let timed = self
            .library_module(WORKER)
            .is_some_and(|id| exports(&self.modules[id], "timeLimit"));
        let mut aliases = BTreeMap::new();
        let mut jobs: Vec<String> = vec![];
        let (mut calls, mut turns, mut specs) = (String::new(), String::new(), String::new());
        for (id, module) in self.modules.iter().enumerate() {
            if module.package || !module.local {
                continue;
            }
            for stmt in &module.stmts {
                let Some((library, name)) = block(&module.imports, stmt) else {
                    continue;
                };
                if Some(library) != owner {
                    continue;
                }
                if jobs.contains(name) {
                    let e = missing(
                        "KS_DUPLICATE",
                        &format!("Two jobs have the name {name}"),
                        "A queue keeps a job under its name. Rename one of them.",
                    );
                    return Err(at(e, &module.path, Some(stmt)));
                }
                let n = jobs.len();
                let place = format!("m{id}.{name}");
                // `fn failed(item)` runs here, so it has the rights of the
                // application, as the handler has.
                let told = hook(stmt, "failed");
                write!(specs, "{place}(), ").unwrap();
                write!(
                    calls,
                    "fn call{n}(data: any): q.Answer {{\n\
                     let item: {place} = data catch Type => return w.refused()\n\
                     try {{ return w.answered({place}->handle(item)) }} catch err {{ return w.threw(err) }}\n}}\n"
                )
                .unwrap();
                let handled = match timed {
                    true => format!(
                        "let began = hostRunning(\"{name}\", w.timeLimit(turn))\n\
                         let answer = call{n}(turn.data)\n\
                         let ended = hostRunning(\"\", 0s)\n"
                    ),
                    false => format!("let answer = call{n}(turn.data)\n"),
                };
                if told {
                    write!(
                        calls,
                        "fn failed{n}(turn: any, data: any, log: string) {{\n\
                         let item: {place} = data catch Type => return null\n\
                         try {{ {place}->failed(item) }} catch err {{ w.hookThrew(turn, err, log) }}\n}}\n"
                    )
                    .unwrap();
                    writeln!(
                        turns,
                        "if turn.job == \"{name}\" {{\n\
                         {handled}\
                         let end = w.close(turn, answer, log)\n\
                         if end.failed {{ failed{n}(turn, turn.data, log) }}\n\
                         return end.code\n}}"
                    )
                    .unwrap();
                } else {
                    writeln!(
                        turns,
                        "if turn.job == \"{name}\" {{\n{handled}return w.settle(turn, answer, log)\n}}"
                    )
                    .unwrap();
                }
                aliases.insert(format!("m{id}"), id);
                jobs.push(name.clone());
            }
        }
        if jobs.is_empty() {
            return Err(missing(
                "KS_WORKER",
                "This program has no job",
                "Import the file with your jobs from the main program, such as import \"./jobs.kscript\" as jobs.",
            ));
        }
        let libraries = [
            ("w", self.library_module(WORKER)),
            ("q", queues),
            ("j", owner),
        ];
        aliases.extend(libraries.map(|(name, id)| (name.to_owned(), id.unwrap_or_default())));
        let source = format!(
            "{calls}export fn run(command: string?, queue: string?, log: string): int {{\n\
             let turn = w.take([{specs}], command, queue, log)\n{turns}return turn.code\n}}\n"
        );
        let mut name = NAME.to_owned();
        while self.modules[0].source.contains(&name) {
            name.push('_');
        }
        let main = format!(
            "fn main({name}Word?: string, {name}Queue?: string, {name}Log: string = \"text\"): int => {name}.run({name}Word, {name}Queue, {name}Log)"
        );
        let id = self.modules.len();
        let first = &self.modules[0];
        let work = Module {
            project: Rc::clone(&first.project),
            path: WORK.into(),
            #[cfg(feature = "lsp")]
            parts: vec![],
            #[cfg(feature = "lsp")]
            pinned: false,
            #[cfg(feature = "lsp")]
            listed: vec![],
            manifest: first.manifest.clone(),
            local: true,
            package: false,
            builds_sql: false,
            dev: first.dev,
            stmts: syntax::parse_source(&source, false)?,
            source: source.into(),
            imports: aliases,
            named: BTreeMap::new(),
            members: vec![],
            brought: vec![],
            part_starts: vec![],
            service_access: false,
            listen_access: false,
            write_access: false,
            edit_access: false,
            handlers: false,
            chosen: false,
            grants: Grants::default(),
        };
        self.modules.push(work);
        self.modules[0].imports.insert(name, id);
        let main = syntax::parse_source(&main, false)?;
        self.modules[0].stmts.extend(main);
        Ok(jobs)
    }
}

/// The worker of the project whose main program is `entry`.
pub(crate) fn load_worker(entry: &Path, dev: bool) -> Result<Worker> {
    let (app, _) = application(entry)?;
    if !app.dependencies.contains_key(WORKER) {
        return Err(missing(
            "KS_WORKER",
            "This project has no kscript/worker",
            "Run kscript lib add kscript/worker, and give it \"service\": true in kscript.json.",
        ));
    }
    let stmts = blocks::with_import(&app.entry, WORKER)?;
    let mut graph = Graph::new(&app, app.selection(false)?, dev, Some(stmts));
    graph.visit(&app, app.entry.clone(), 0)?;
    let jobs = graph.only_work()?;
    graph.find_blocks()?;
    link_factories(&mut graph.modules)?;
    session_policy(&graph.modules)?;
    Ok(Worker {
        graph: graph.modules,
        jobs,
    })
}
