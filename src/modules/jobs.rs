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

/// What the block of a job says that the generated file has to act on.
struct Has {
    /// `timeout:` in its header.
    limit: bool,
    /// Its own `fn failed`.
    hook: bool,
}

fn has(stmt: &Stmt) -> Has {
    let nothing = Has {
        limit: false,
        hook: false,
    };
    let Some((_, _, value)) = named_block(stmt) else {
        return nothing;
    };
    let E::Scope(_, args, children) = &value.kind else {
        return nothing;
    };
    Has {
        limit: args
            .iter()
            .any(|arg| arg.label.as_deref() == Some("timeout")),
        hook: children.iter().any(|child| {
            let method = child.method.as_ref();
            method.is_some_and(|method| method.name == "failed")
        }),
    }
}

/// The lines of the generated file that run the handler of job `n` and settle
/// it. A time limit holds for the handler alone.
fn turn(n: usize, name: &str, has: &Has) -> String {
    let handled = format!("call{n}(turn.data)");
    let (begin, end) = match has.limit {
        true => (
            // The second line stays in this process: see `system::told`.
            "hostRunning(turn.task == \"\" ? \"\" : \"{turn.task}\\n{turn.held}\", turn.limit ?? 0s)\n",
            "hostRunning(\"\", 0s)\n",
        ),
        false => ("", ""),
    };
    if !has.hook {
        return format!(
            "if turn.job == \"{name}\" {{\n{begin}let answer = {handled}\n{end}\
             return w.settle(turn, answer, log)\n}}\n"
        );
    }
    // A job that ran out of time and has failed for good comes with `why`.
    format!(
        "if turn.job == \"{name}\" {{\nvar done = turn\nif turn.why == null {{\n\
         {begin}let answer = {handled}\n{end}done = w.closing(turn, answer, log)\n}}\n\
         let why = done.why\nif why != null {{ failed{n}(done.data, why) }}\n\
         return done.code\n}}\n"
    )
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
        let mut aliases = BTreeMap::new();
        let mut jobs: Vec<String> = vec![];
        let (mut calls, mut turns, mut specs) = (String::new(), String::new(), String::new());
        let mut hooks: Vec<String> = vec![];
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
                write!(specs, "{place}(), ").unwrap();
                write!(
                    calls,
                    "fn call{n}(data: any): q.Answer {{\n\
                     let item: {place} = data catch Type => return w.refused()\n\
                     try {{ return w.answered({place}->handle(item)) }} catch err {{ return w.threw(err) }}\n}}\n"
                )
                .unwrap();
                let has = has(stmt);
                if has.hook {
                    write!(
                        calls,
                        "fn failed{n}(data: any, why: q.Reason) {{\n\
                         let item: {place} = data catch Type => return null\n\
                         try {{ {place}->failed(item, why) }} catch err {{ w.hookThrew(\"{name}\", err) }}\n}}\n"
                    )
                    .unwrap();
                    hooks.push(format!("\"{name}\""));
                }
                turns.push_str(&turn(n, name, &has));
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
        // An older library takes no list of the jobs that have a hook.
        let hooks = match hooks.is_empty() {
            true => String::new(),
            false => format!(", [{}]", hooks.join(", ")),
        };
        let source = format!(
            "{calls}export fn run(command: string?, queue: string?, log: string): int {{\n\
             let turn = w.take([{specs}], command, queue, log{hooks})\n{turns}return turn.code\n}}\n"
        );
        let mut name = NAME.to_owned();
        while self.modules[0].source.contains(&name) {
            name.push('_');
        }
        let main = format!(
            "fn main({name}Word?: string, {name}Queue?: string, {name}Log: string = \"text\", {name}MaxTime?: int): int => {name}.run({name}Word, {name}Queue, {name}Log)"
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
