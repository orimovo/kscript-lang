// The modules that follow use its macro.
#[macro_use]
mod texts;
#[cfg(feature = "host")]
mod agents;
#[cfg(feature = "host")]
mod ahead;
#[cfg(all(feature = "host", feature = "fast-build"))]
mod app_build;
#[cfg(feature = "host")]
mod app_folders;
#[cfg(any(feature = "host", feature = "parallel-exec"))]
mod arm;
#[cfg(feature = "host")]
mod asking;
mod assign;
#[cfg(feature = "mcp")]
mod assistant;
mod backend;
#[cfg(feature = "host")]
mod bodies;
#[cfg(feature = "host")]
mod built_files;
#[cfg(any(feature = "lsp", feature = "mcp", feature = "host"))]
mod catalogue;
mod check_many;
mod checked;
#[cfg(feature = "ide")]
mod chrome;
mod codec;
mod codes;
mod compiler;
#[cfg(feature = "host")]
mod connect;
#[cfg(all(feature = "lsp", feature = "css"))]
#[allow(dead_code)] // The command that compiles them is `kscript-css`.
mod css;
#[cfg(feature = "host")]
mod curl;
mod currencies;
#[cfg(feature = "debug")]
mod debug;
#[cfg(all(feature = "host", feature = "ide"))]
mod details;
#[cfg(all(feature = "host", feature = "ide"))]
mod dev_run;
#[cfg(feature = "host")]
mod disk;
#[cfg_attr(not(feature = "lsp"), allow(dead_code))]
mod doc;
#[cfg(feature = "docs")]
mod docs;
#[cfg(feature = "docs")]
mod docs_guide;
mod domain;
#[cfg(feature = "host")]
mod download;
mod editor;
mod email;
#[cfg(any(feature = "mcp", feature = "lsp"))]
mod embedded;
#[cfg(feature = "host")]
mod entry;
#[cfg(feature = "host")]
mod failures;
mod faults;
#[cfg(feature = "host")]
mod files;
mod fixes;
mod fmt_settings;
mod form;
mod frontend;
mod gc;
mod help;
#[cfg(feature = "docs")]
mod highlight;
mod host;
#[cfg(feature = "fast-build")]
mod image;
#[cfg(feature = "fast-build")]
mod image_codec;
#[cfg(feature = "docs")]
mod project_docs;
// The editor alone reads the publisher's lists to refuse, and gives no rights.
#[cfg(any(feature = "host", feature = "lsp"))]
#[cfg_attr(not(feature = "host"), allow(dead_code))]
mod rights;
mod room;
#[cfg(any(feature = "fast-build", test))]
mod template_delta;
// Plan step 11 prototype. No build can read or write one yet.
#[cfg(feature = "lsp")]
mod in_place;
#[cfg(test)]
mod ir;
#[cfg(feature = "host")]
mod issues_starter;
mod json;
mod jsonc;
#[cfg(feature = "host")]
mod lines;
mod lint;
#[cfg(any(feature = "host", feature = "lsp"))]
#[cfg_attr(not(feature = "host"), allow(dead_code))]
mod listed;
#[cfg(all(feature = "host", feature = "ide"))]
mod local_service;
#[cfg(feature = "host")]
mod log;
#[cfg(feature = "lsp")]
mod lsp;
#[cfg(feature = "host")]
mod make;
mod mapped;
mod maps;
mod memory;
#[cfg(feature = "lsp")]
mod mend;
#[cfg(feature = "lsp")]
mod method_docs;
mod modules;
mod naming;
mod native;
// The commands that use it come next: `lib add`, `lib update` and `update`.
mod named;
#[cfg(any(feature = "host", feature = "lsp"))]
#[allow(dead_code, unused_imports)]
mod newest;
#[cfg(feature = "ide")]
mod open_browser;
#[cfg(feature = "host")]
mod own;
mod pack_codec;
#[cfg(any(feature = "host", feature = "lsp"))]
mod package_file;
#[cfg(any(feature = "host", feature = "parallel-exec"))]
mod packed;
mod problems;
#[cfg(feature = "host")]
mod process;
#[cfg(all(feature = "host", feature = "ide"))]
mod program_command;
#[cfg(feature = "host")]
mod programs;
#[cfg(feature = "host")]
mod proxy;
mod prune;
mod refinement;
mod regex;
#[cfg(feature = "host")]
mod releases;
#[cfg(all(feature = "host", feature = "ide"))]
mod reload;
mod runtime;
#[cfg(all(feature = "host", feature = "ide"))]
mod schedule;
#[cfg(feature = "host")]
mod seal;
#[cfg(feature = "host")]
mod service;
#[cfg(feature = "host")]
mod settings;
mod sha256;
#[cfg(all(feature = "host", feature = "ide"))]
mod shell;
mod slots;
#[cfg(feature = "host")]
mod sockets;
#[cfg(feature = "host")]
mod starters;
#[cfg(any(feature = "mcp", feature = "lsp"))]
mod stdio;
#[cfg(any(feature = "host", feature = "lsp"))]
// `put` is for the download, which comes with `lib get`.
#[cfg_attr(not(test), allow(dead_code))]
mod store;
mod syntax;
#[cfg(feature = "host")]
mod system;
mod terminal;
#[cfg(all(feature = "testing", feature = "host"))]
mod test_app;
#[cfg(all(feature = "testing", feature = "host"))]
mod test_data;
#[cfg(feature = "testing")]
mod test_runner;
#[cfg(feature = "debug")]
mod timings;
mod title;
#[cfg(all(feature = "host", feature = "ide"))]
mod tls;
#[cfg(all(feature = "host", feature = "ide"))]
mod tls_key;
mod update;
mod values;
mod version;
#[cfg(all(feature = "host", feature = "ide"))]
mod versions;
mod view_html;
mod views;
mod vm;
#[cfg(feature = "host")]
mod web_starter;
mod words;
#[cfg(all(feature = "host", feature = "ide"))]
mod worker;

use crate::json::json;
use frontend::catalog;
use kscript_meter as meter;
use serde_json::Value;
use std::{env, fs, path::Path, process::ExitCode};
use syntax::read;

/// Whether the command is `check`.
static CHECKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How a command that found mistakes ends: `check` with 1, so that a build can
/// tell them from a script that failed, which is 3.
fn found_status() -> u8 {
    if CHECKING.load(std::sync::atomic::Ordering::Relaxed) {
        1
    } else {
        3
    }
}

#[cfg(not(feature = "stats_alloc"))]
#[global_allocator]
static HEAP: meter::Meter = meter::Meter;
#[cfg(feature = "stats_alloc")]
#[global_allocator]
static HEAP: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;

/// A text constant of a program. The compiler adds them one at a time.
type Constant = std::rc::Rc<str>;
/// A text of a rule.
type Name = String;
/// A constant of a program as data that every thread can read.
pub(crate) type Stored = String;
pub(crate) fn stored(constant: &Constant) -> Stored {
    constant.to_string()
}
type Names = std::collections::BTreeSet<Name>;
type Fields = std::collections::BTreeMap<Name, Name>;
/// The locals that a call fills or a function value keeps, one list for each.
type Layouts = Vec<Vec<usize>>;

const COMMANDS: &[&str] = &[
    "help",
    "update",
    #[cfg(feature = "ide")]
    "version",
    "context",
    "describe",
    #[cfg(feature = "docs")]
    "docs",
    "mcp",
    "lsp",
    "debug",
    "test",
    "check",
    "css",
    "explain",
    #[cfg(not(feature = "ide"))]
    "fmt",
    "complete",
    "run",
    #[cfg(feature = "host")]
    "serve",
    #[cfg(all(feature = "host", feature = "ide"))]
    "schedule",
    #[cfg(all(feature = "host", feature = "ide"))]
    "worker",
    #[cfg(all(feature = "host", feature = "ide"))]
    "shell",
    #[cfg(feature = "host")]
    "env",
    "emit-rust",
    "build",
    "bench",
    "tree",
    #[cfg(feature = "ide")]
    "routes",
    "lock",
    "lib",
    "make",
    #[cfg(feature = "host")]
    "agents",
    "bytecode",
];
type Result<T> = std::result::Result<T, Value>;
// Keep structured failures out of the hot path and share the object
// construction across command and package diagnostics.
#[cold]
#[inline(never)]
fn diagnostic(code: &str, message: &str) -> Value {
    json!({"code":code,"message":message})
}

#[cold]
#[inline(never)]
fn failure(code: &str) -> Value {
    json!({ "code": code })
}

/// Says what is wrong with a `--deadline` or a `--steps` value, such as `3s`.
/// The code stays the one of a right that was not granted.
#[cfg(feature = "host")]
#[cold]
fn bad_budget(flags: &[String]) -> Option<Value> {
    let number =
        |value: &String| matches!(value.parse::<u64>(), Ok(n) if n > 0 && n.to_string() == *value);
    flags.windows(2).find_map(|pair| {
        let takes = match pair[0].as_str() {
            "--deadline" => "whole seconds, such as --deadline 3",
            "--steps" => "a whole number, such as --steps 1000000",
            _ => return None,
        };
        let message = format!("{} takes {takes}", pair[0]);
        (!number(&pair[1])).then(|| diagnostic("KS_GRANT", &message))
    })
}

#[cold]
fn usage() -> Value {
    json!({"code":"KS_USAGE","commands":COMMANDS,"message":text!("Run 'kscript help' or 'kscript help COMMAND' for usage.")})
}

/// Whether a test started this program with words of its own.
#[cfg(feature = "host")]
fn test_child() -> bool {
    #[cfg(feature = "testing")]
    return env::var_os(test_runner::calls::CHILD).is_some();
    #[cfg(not(feature = "testing"))]
    false
}

/// A plain run may listen only for the project's own web entry: the file is
/// the manifest `main`, and the application manifest (the only place a
/// delegation is read from) gives `listen` to a package the entry imports
/// directly. Any other file runs as a plain script.
#[cfg(feature = "host")]
fn web_entry(modules: &[modules::Module]) -> bool {
    let entry = &modules[0];
    let root = &entry.project.root;
    let main = fs::read_to_string(root.join("kscript.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&jsonc::plain(raw)).ok())
        .and_then(|m| m["main"].as_str().map(str::to_owned));
    main.is_some_and(|m| root.join(m) == entry.path)
        && entry
            .imports
            .values()
            .any(|&id| modules.get(id).is_some_and(modules::Module::may_listen))
}

/// Long work inside one operation asks this, in every backend.
fn check_deadline() -> std::result::Result<(), &'static str> {
    #[cfg(feature = "host")]
    system::check_deadline()?;
    Ok(())
}

/// Whether the program waits for an incoming connection.
#[cfg(feature = "host")]
fn receives(program: &vm::Program) -> bool {
    program
        .bodies
        .iter()
        .flat_map(|b| &b.ops)
        .any(|op| matches!(*op, vm::Op::Host(k) if matches!(program.strings[k].as_ref(), "hostReceive" | "hostSocket")))
}

fn host_call(module: &modules::Module) -> bool {
    let [stmt] = module.stmts.as_slice() else {
        return false;
    };
    let syntax::S::Expr(e) = &stmt.kind else {
        return false;
    };
    matches!(&e.kind,syntax::E::Method(v,name,_,_) if matches!(&v.kind,syntax::E::Name(n) if n=="folder") && name=="copy")
        || matches!(&e.kind,syntax::E::Call(v,_) if matches!(&v.kind,syntax::E::Name(n) if n=="change"))
}

fn command(
    args: &[String],
    environment: &str,
    plain: bool,
    #[cfg(all(feature = "host", feature = "ide"))] lifecycle: Option<modules::commands::Lifecycle>,
) -> Result<Value> {
    let dev = environment != "prod";
    let Some(action) = args.first().map(String::as_str) else {
        return Err(usage());
    };
    let [_, file, extra @ ..] = args else {
        return match action {
            "context" => {
                let result = json!({"version":env!("CARGO_PKG_VERSION"),"schemaVersion":1,"offsets":text!("zero-based UTF-8 bytes, end exclusive"),"commands":help::listed(),"environment":environment,"host":cfg!(feature="host"),"toolLibraries":{"kscript/debug":{"linked":cfg!(feature="debug")},"kscript/ide":{"linked":cfg!(feature="ide")},"kscript/lsp":{"linked":cfg!(feature="lsp")},"kscript/mcp":{"linked":cfg!(feature="mcp")},"kscript/fmt":{"dispatch":cfg!(feature="fmt")}},"catalog":catalog()});
                #[cfg(feature = "ide")]
                let result = {
                    let mut value = result;
                    value["libraryCommands"] = json!(modules::commands::discovery());
                    value
                };
                Ok(result)
            }
            "describe" => Ok(catalog()),
            _ => Err(usage()),
        };
    };
    if !COMMANDS.contains(&action) {
        return Err(usage());
    }
    if action == "lib" {
        if matches!(file.as_str(), "list" | "ls") {
            let global = match extra {
                [] => false,
                [a] if a == "--global" => true,
                _ => return Err(usage()),
            };
            let root = if global { global_root()? } else { ".".into() };
            return modules::lib_list(&root, global);
        }
        if file != "get" {
            return Err(usage());
        }
        // `--locked` changes no file of the project.
        let locked = extra.iter().filter(|flag| *flag == "--locked").count();
        if locked > 1 {
            return Err(usage());
        }
        let extra: Vec<&String> = extra.iter().filter(|flag| *flag != "--locked").collect();
        #[cfg(feature = "ide")]
        if !extra.iter().any(|flag| *flag == "--global") {
            modules::commands::recover()?;
        }
        let mut omit = Vec::new();
        let mut global = false;
        for flag in extra {
            if flag == "--global" && !global {
                global = true;
            } else if let Some(items) = flag.strip_prefix("--omit=") {
                omit.extend(items.split(',').map(str::to_owned));
            } else {
                return Err(usage());
            }
        }
        let root = if global { global_root()? } else { ".".into() };
        #[cfg(all(feature = "host", feature = "ide"))]
        if !global {
            return modules::fetch_libraries(&root, &omit, locked > 0);
        }
        return modules::lib_get(&root, &omit);
    }
    #[cfg(not(feature = "host"))]
    if action == "make" && file == "app" {
        use std::io::Write;
        let [directory] = extra else {
            return Err(usage());
        };
        if directory.starts_with('-') {
            return Err(usage());
        }
        let root = Path::new(directory);
        modules::directory(root.parent().ok_or_else(usage)?)?;
        let fail = |_| diagnostic("KS_CREATE", text!("Use a fresh application directory."));
        fs::create_dir(root).map_err(fail)?;
        for (file, contents) in [
            (
                "kscript.json",
                include_str!("../examples/starter/kscript.json"),
            ),
            (
                "main.kscript",
                include_str!("../examples/starter/main.kscript"),
            ),
        ] {
            fs::File::create_new(root.join(file))
                .and_then(|mut f| f.write_all(contents.as_bytes()))
                .map_err(fail)?;
        }
        return Ok(json!({"directory":root,"entry":"main.kscript"}));
    }
    if action == "make"
        && file == "lib"
        && let [name, directory] = extra
        && !directory.starts_with('-')
    {
        return modules::new_library(name, Path::new(directory));
    }
    if action == "make" {
        return Err(usage());
    }
    let path = Path::new(file);
    if action == "complete" {
        let [offset] = extra else { return Err(usage()) };
        return editor::complete(
            path,
            &read(path)?,
            offset.parse().map_err(|_| usage())?,
            dev,
        );
    }
    let locked = extra.last().is_some_and(|s| s == "--locked");
    let extra = if locked {
        &extra[..extra.len() - 1]
    } else {
        extra
    };
    if action == "tree"
        && let [flag, package] = extra
        && flag == "--why"
    {
        return modules::why(&modules::load(path, dev)?, package);
    }
    let runnable = action == "run" || cfg!(feature = "host") && matches!(action, "serve" | "env");
    let print_config = action == "check" && matches!(extra, [flag] if flag == "--print-config");
    if !runnable && !print_config && !extra.is_empty() {
        return Err(usage());
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    let loaded =
        modules::shell::command_line(path, dev).unwrap_or_else(|| modules::load(path, dev));
    #[cfg(not(all(feature = "host", feature = "ide")))]
    let loaded = modules::load(path, dev);
    let modules = modules::mistakes::of(loaded, path, dev)?;
    #[cfg(feature = "debug")]
    timings::phase("load");
    if print_config {
        return Ok(json!({"config": lint::config(&modules[0])?}));
    }
    #[cfg(feature = "host")]
    if runnable {
        use modules::environment;
        environment::mode(environment::Mode::Run);
        modules[0].start_environment()?;
        // Before the flags, which say it last and so win.
        let chosen = environment::chosen();
        let chosen = chosen.as_ref().map(|(name, _)| name.as_str());
        for (flag, value) in modules[0].log(chosen) {
            let _ = log::set(flag, value);
        }
    }
    if action == "lock" {
        if locked {
            return Err(usage());
        }
        modules::mistakes::of(compiler::compile(&modules), path, dev)?;
        return modules::lock_program(&modules);
    }
    modules::mistakes::of(modules::lock_auto(&modules, locked), path, dev)?;
    let module_info = || {
        modules
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let mut info = json!({"id":i,"file":m.path,"imports":m.imports});
                if !m.named.is_empty() {
                    info["names"] = json!(m.named);
                }
                if !m.members.is_empty() {
                    info["members"] = m.offers();
                }
                info
            })
            .collect::<Vec<_>>()
    };
    if action == "tree" {
        return Ok(json!({"modules":module_info()}));
    }
    #[cfg(feature = "ide")]
    if action == "routes" {
        modules::mistakes::of(compiler::compile(&modules), path, dev)?;
        let routes = modules::route_table::all(&modules);
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let line = |route: &Value| {
            let guards = route["guards"].as_array().into_iter().flatten();
            let guards = guards.map(text).collect::<Vec<_>>().join(", ");
            let mut line = format!("{} {}", text(&route["method"]), text(&route["path"]));
            for (mark, value) in [("", &route["handler"]), ("name ", &route["name"])] {
                if value.is_string() {
                    line = format!("{line}  {mark}{}", text(value));
                }
            }
            if !guards.is_empty() {
                line = format!("{line}  guards {guards}");
            }
            line
        };
        let lines: Vec<String> = routes.iter().map(line).collect();
        return Ok(json!({"lines":lines,"routes":routes}));
    }
    #[cfg(feature = "host")]
    if action == "env" {
        return compiler::settings_report(&modules, extra);
    }
    // Isolate the existing host-call experiment. It is never available in imported code.
    if host_call(&modules[0]) {
        let extra = &[extra, &words::given()].concat();
        let call = frontend::parse(&modules[0].source)?;
        return match action {
            "check" => Ok(json!({"diagnostics":[]})),
            "explain" => Ok(call.explain()),
            "run" => backend::run(&call.lower()?.bytecode(), extra)
                .map(|files| json!({"files":files}))
                .map_err(failure),
            "emit-rust" => Ok(json!({"source":call.lower()?.rust_source()})),
            _ => Err(usage()),
        };
    }
    let mut compiled = modules::mistakes::of(compiler::compile(&modules), path, dev)?;
    #[cfg(feature = "debug")]
    timings::phase("compile");
    #[cfg(feature = "host")]
    system::script_at(&modules[0].path);
    #[cfg(all(feature = "host", feature = "ide"))]
    if runnable {
        development()?;
    }
    #[cfg(feature = "parallel-exec")]
    if action == "run" {
        compiled.program.arm();
    }
    #[cfg(feature = "host")]
    if matches!(action, "run" | "serve" | "bench" | "emit-rust") {
        compiled.program.arm_reads();
        compiled.program.lend();
    }
    #[cfg(feature = "host")]
    let service = matches!(action, "run" | "serve") && receives(&compiled.program);
    #[cfg(not(feature = "host"))]
    let service = false;
    // The log of a service names where a request failed.
    if action == "emit-rust" || service {
        compiled.trace(&modules[0].path, false);
    }
    #[cfg(feature = "host")]
    failures::watch(compiled.program.places.clone(), &compiled.program.rules);
    if matches!(action, "check" | "explain" | "describe")
        && let Some(error) = modules::mistakes::joined(doc::errors(&modules[0], &modules))
    {
        return Err(error);
    }
    #[cfg(feature = "debug")]
    if action == "check" {
        timings::checked(path);
    }
    #[cfg(feature = "host")]
    let still = action == "serve" && extra.iter().any(|flag| flag == "--no-reload");
    // Opening a browser is for somebody who develops.
    #[cfg(feature = "ide")]
    let open = action == "serve" && extra.iter().any(|flag| flag == "--open-browser");
    // Without it, `--open` is a flag like any other that serve does not take.
    #[cfg(all(feature = "host", not(feature = "ide")))]
    let open = false;
    #[cfg(feature = "ide")]
    if open {
        if !modules::environment::developing(modules[0].root()) {
            return Err(diagnostic(
                "KS_TOOL_ENVIRONMENT",
                "--open-browser is for development",
            ));
        }
        open_browser::ask();
    }
    // The port kscript.json gives, where no flag says another.
    #[cfg(feature = "host")]
    let placed: Vec<String> = {
        let chosen = modules::environment::chosen();
        let chosen = chosen.as_ref().map(|(name, _)| name.as_str());
        let flags = ["--port", "--listen", "--listen-public"];
        let own = extra.iter().any(|flag| flags.contains(&flag.as_str()));
        let port = modules[0].port(chosen).filter(|_| !own);
        let port = port.into_iter();
        // Somebody who watches a terminal develops, unless they run production.
        let shown = modules::environment::developing(modules[0].root());
        let watched = std::io::IsTerminal::is_terminal(&std::io::stderr());
        let dev = shown && (watched || extra.iter().any(|flag| flag == "--dev"));
        port.flat_map(|port| ["--port".to_owned(), port.to_string()])
            .chain(
                extra
                    .iter()
                    .filter(|flag| {
                        *flag != "--dev"
                            && !(still && *flag == "--no-reload")
                            && !(open && *flag == "--open-browser")
                    })
                    .cloned(),
            )
            .chain(dev.then(|| "--dev".to_owned()))
            .collect()
    };
    if action == "run" && extra.iter().any(|flag| flag == "--help" || flag == "-h") {
        let text =
            words::help::<{ words::ANYTHING }>(&compiled.program.rules, &format!("kscript {file}"));
        return Ok(match plain {
            true => Value::String(text),
            false => json!({"help":text}),
        });
    }
    if runnable || action == "bench" {
        words::check::<{ words::ANYTHING }>(&compiled.program.rules).map_err(misfit)?;
    }
    // A web entry whose manifest delegates `listen` runs like `kscript serve`:
    // the same loopback listener and announcement, no wider grant. A program
    // that never calls receive still runs and exits as before.
    #[cfg(not(feature = "host"))]
    let mut extra = extra;
    #[cfg(not(feature = "host"))]
    while action == "run"
        && let [flag, value, rest @ ..] = extra
        && !rest.contains(flag)
    {
        match flag.as_str() {
            "--memory" => memory::configure(Some(value)).map_err(failure)?,
            "--steps" => vm::limit(value).ok_or_else(usage)?,
            _ => break,
        }
        extra = rest;
    }
    #[cfg(feature = "host")]
    let serves = action == "run"
        // A program that a test started takes no listener by itself.
        && !test_child()
        && !extra
            .iter()
            .any(|s| {
            s == "--serve" || s.starts_with("--listen") || s == "--gc-stats" || s == "--timings"
        })
        && service
        && web_entry(&modules);
    #[cfg(feature = "debug")]
    let timed = action == "run" && timings::asked();
    // A measured run ends by itself.
    #[cfg(all(feature = "host", feature = "debug"))]
    let serves = serves && !timed;
    #[cfg(all(feature = "host", feature = "ide"))]
    if serves && modules::at_once() {
        return Err(diagnostic(
            "KS_JOBS_NOW",
            "A web program does not take --jobs now",
        ));
    }
    #[cfg(feature = "host")]
    let compiled = std::rc::Rc::new(compiled);
    // A program with a window needs the window program, and no flag for it.
    #[cfg(feature = "host")]
    let with_program;
    #[cfg(feature = "host")]
    let extra = if action == "run" && compiled.program.owns() {
        programs::explain(&compiled);
        with_program = programs::with_program(&compiled, extra)?;
        &with_program[..]
    } else {
        extra
    };
    #[cfg(feature = "host")]
    let extra = if action == "run"
        && extra != ["--gc-stats"]
        && extra != ["--timings"]
        && (extra.iter().any(|flag| system::budget_flag(flag))
            || compiled
                .program
                .bodies
                .iter()
                .any(|body| body.ops.iter().any(|op| matches!(op, vm::Op::Host(_)))))
    {
        if serves {
            system::configure_serve(&placed)
        } else {
            system::configure(extra)
        }
        .map_err(|code| bad_budget(extra).unwrap_or_else(|| failure(&code)))?;
        &extra[..0]
    } else {
        extra
    };
    // A person or a script reads it as it comes. JSON is one document.
    let live = action == "run" && plain && extra.is_empty();
    // The report of a measured run comes with its result.
    #[cfg(feature = "debug")]
    let live = live && !timed;
    #[cfg(feature = "host")]
    if (live || plain && action == "serve") && std::io::IsTerminal::is_terminal(&std::io::stderr())
    {
        modules::environment::announce();
    }
    #[cfg(feature = "host")]
    if (serves || action == "serve") && modules::site::missing(&modules, &compiled.program) {
        runtime::report(format_args!(
            "NOTE Sign-in needs the address of the site. Start with --env local to use http://localhost, or add \"http\": {{\"origin\": \"https://shop.example\"}} to kscript.json, then run kscript lib get and kscript lock"
        ));
    }
    if live {
        runtime::printing(runtime::Printing::Live);
    } else if action == "run" {
        runtime::printing(runtime::Printing::Last);
    }
    #[cfg(feature = "host")]
    system::at_start(compiled.program.ahead.1);
    #[cfg(all(feature = "testing", feature = "host"))]
    if matches!(action, "run" | "serve") {
        process::end_with_run();
    }
    // A script with a `finally` tidies up when Ctrl+C stops it.
    #[cfg(feature = "host")]
    let site = serves;
    #[cfg(not(feature = "host"))]
    let site = false;
    if action == "run" && !site && compiled.program.finishes() {
        meter::tidy::watch();
    }
    // A server starts it once its rights are set.
    #[cfg(feature = "host")]
    if action == "run" {
        log_sink(&compiled.program);
    }
    let omitted = std::cell::Cell::new(0);
    let run = || {
        let execute = || {
            #[cfg(feature = "debug")]
            if timed {
                let (text, missing) = timings::run(&compiled.program, &compiled.symbols)?;
                omitted.set(missing);
                return Ok(text);
            }
            #[cfg(all(feature = "host", feature = "ide"))]
            if let Some(ran) = reload::run() {
                return ran;
            }
            let (text, missing) = compiled.program.run_all()?;
            omitted.set(missing);
            Ok(text)
        };
        #[cfg(feature = "host")]
        let result = {
            let vm::Program {
                bodies,
                strings,
                slots,
                rules,
                places,
                ahead,
                ..
            } = &compiled.program;
            // Rc literals belong to one thread. Borrow their immutable text
            // across the scope and materialize a local pool once per worker.
            let literals: Vec<&str> = if system::parallel() {
                strings.iter().map(|s| &**s).collect()
            } else {
                Vec::new()
            };
            system::run(
                execute,
                || {
                    let program = vm::Program {
                        bodies: bodies.clone(),
                        slots: slots.clone(),
                        rules: rules.clone(),
                        places: places.clone(),
                        strings: literals.iter().map(|s| (*s).into()).collect(),
                        ahead: ahead.clone(),
                    };
                    move || {
                        #[cfg(feature = "ide")]
                        if let Some(ran) = reload::run() {
                            return ran;
                        }
                        program.run()
                    }
                },
                |fault| &fault.code,
            )
        };
        #[cfg(not(feature = "host"))]
        let result = execute();
        result.map_err(|fault| compiled.report(fault))
    };
    #[cfg(all(feature = "host", feature = "ide"))]
    let run = || match lifecycle.as_ref() {
        Some(plan) => {
            compiled.check_settings()?;
            plan.execute(run)
        }
        None => run(),
    };
    let printed = |text: String| {
        let mut result = json!({"output":text.strip_suffix('\n').unwrap_or_default()});
        if omitted.get() > 0 {
            result["omittedBytes"] = json!(omitted.get());
        }
        #[cfg(feature = "host")]
        if let Some((name, reason)) = modules::environment::chosen() {
            result["environment"] = json!(name);
            result["reason"] = json!(reason);
        }
        if runtime::exit_code() != 0 {
            result["exitCode"] = json!(runtime::exit_code());
        }
        result
    };
    match action {
        "bytecode" => Ok(compiled.disassemble()),
        #[cfg(feature = "host")]
        "serve" => {
            #[cfg(feature = "ide")]
            let (placed, front) = {
                let mut placed = placed.to_vec();
                let developing = modules::environment::developing(modules[0].root());
                // The `.env` files, read as the settings of a program read
                // them. A failure or a bad line is said, never the line itself.
                let dotenv = |name: &str| {
                    modules::environment::sources(&modules[0]).map_err(|why| {
                        why["message"]
                            .as_str()
                            .unwrap_or("The .env files cannot be read")
                            .to_owned()
                    })?;
                    match modules::environment::unreadable(name) {
                        Some((file, line)) => Err(format!(
                            "Line {line} of {file} gives {name} a value that cannot be read"
                        )),
                        None => Ok(()),
                    }
                };
                let front = tls::start(&mut placed, developing, &dotenv)
                    .map_err(|why| diagnostic("KS_USAGE", &why))?;
                (placed, front)
            };
            system::configure_serve(&placed).map_err(|code| {
                if code == memory::SETTING {
                    return failure(&code);
                }
                diagnostic(
                    &code,
                    "Check the listener and permissions with 'kscript help serve'.",
                )
            })?;
            // A name that is nowhere would leave a server telling nobody.
            if sends(&modules) && !calls_log_send(&compiled.program) {
                return Err(diagnostic(
                    "KS_MANIFEST",
                    "log.send in kscript.json names no function of the entry file",
                ));
            }
            log_sink(&compiled.program);
            #[cfg(feature = "ide")]
            if let Some(front) = front {
                system::behind_front(front.secret, front.public)
                    .map_err(|why| diagnostic("KS_USAGE", &why))?;
            }
            #[cfg(feature = "ide")]
            if !locked
                && system::local()
                && modules::environment::developing(modules[0].root())
                && let Some(public) = placed.windows(2).find(|w| w[0] == "--public")
            {
                stylesheet_watch(modules[0].root().to_owned(), public[1].clone().into());
            }
            // Checked and locked, and nothing listens yet.
            #[cfg(feature = "ide")]
            local_service::migrate_as_asked(modules[0].root(), locked, dev)?;
            #[cfg(feature = "ide")]
            {
                dev_run::beside(modules[0].root(), extra, locked)?;
                // An environment starts it after its services.
                if lifecycle.is_none() {
                    dev_run::start();
                }
            }
            // The page shows lines of the project. `--locked` is how a site in
            // use starts, so it never has one.
            #[cfg(feature = "ide")]
            if !locked {
                details::show(path);
            }
            // Avoid starting an unrelated entry. Even when a receive exists
            // in the graph, the application can exit before calling it.
            let program = &compiled.program;
            if program.bodies.iter().flat_map(|b| &b.ops).any(
                |op| matches!(*op, vm::Op::Host(k) if matches!(program.strings[k].as_ref(), "hostReceive" | "hostSocket")),
            ) {
                #[cfg(feature = "ide")]
                {
                    let plan = lifecycle.as_ref();
                    let ours = system::local() && modules::environment::developing(modules[0].root());
                    let saves = match plan {
                        Some(plan) => plan.reload,
                        None => system::developing() && !locked,
                    };
                    let site = reload::Site {
                        path,
                        dev,
                        locked,
                        reload: ours && saves && !still,
                        modules: &modules,
                        rules: &compiled.program.rules,
                        places: &compiled.program.places,
                        stopped: plan.map(|_| modules::commands::Lifecycle::stopped as fn() -> bool),
                    };
                    if site.reload || plan.is_some() {
                        reload::watch(site)?;
                    }
                    let ended = run();
                    if plan.is_some() && modules::commands::Lifecycle::stopped() {
                        return Ok(Value::String(String::new()));
                    }
                    ended?;
                }
                #[cfg(not(feature = "ide"))]
                run()?;
            }
            Err(diagnostic(
                "KS_SERVE",
                "The entry did not listen. Use an HTTP handler that calls http.receive().",
            ))
        }
        #[cfg(feature = "debug")]
        #[cfg(feature = "debug")]
        "run" if timed && extra.is_empty() => Ok(printed(run()?)),
        "run" if extra == ["--timings"] => Ok(printed(run()?)),
        "run" if extra == ["--gc-stats"] => {
            let (result, stats) = gc::measure(run);
            let gc = json!({
                "strategy":"referenceCounting",
                "created":stats.created, "reclaimed":stats.reclaimed,
                "peakLive":stats.peak_live, "live":stats.live()
            });
            match result {
                Ok(text) => {
                    let mut result = printed(text);
                    result["gc"] = gc;
                    Ok(result)
                }
                Err(mut error) => {
                    error["gc"] = gc;
                    Err(error)
                }
            }
        }
        "run" if live => Ok(Value::String(run()?)),
        "run" if extra.is_empty() => Ok(printed(run()?)),
        "check" => {
            #[cfg(feature = "lsp")]
            let found = lint::warnings(&modules, &compiled.notes)?;
            // Warnings are for whoever writes the program: this build lists
            // mistakes, and never passes where a warning was to fail.
            #[cfg(not(feature = "lsp"))]
            let found: Vec<Value> = match lint::asks_to_fail(&modules[0]) {
                true => return Err(diagnostic("KS_LINT_UNAVAILABLE", NO_WARNINGS)),
                false => lint::guarding(&modules, &compiled.notes),
            };
            // F23: the files folders and the bootstrap block loaded.
            let loaded: Vec<_> = modules[0]
                .imports
                .iter()
                .filter_map(|(a, &m)| {
                    let folder = a
                        .strip_prefix("#folder:")
                        .or_else(|| a.strip_prefix("#listed:"))?
                        .split(':')
                        .next()?;
                    Some(json!({"folder":folder,"file":modules[m].path}))
                })
                .collect();
            let mut result = json!({"diagnostics":found});
            if let Some(warnings) = result["diagnostics"].as_array_mut() {
                codes::enrich_all(warnings);
            }
            if !loaded.is_empty() {
                result["loaded"] = json!(loaded);
            }
            Ok(result)
        }
        "explain" | "describe" => {
            let mut types = compiled.types.clone();
            types
                .as_array_mut()
                .into_iter()
                .flatten()
                .for_each(omit_hidden);
            let mut functions = compiled.symbols.clone();
            if let Some(all) = functions.as_array_mut() {
                all.retain(|f| !f["name"].as_str().is_some_and(modules::defaults::hidden));
            }
            let add_ons = compiler::list_add_ons(&modules, &mut functions)?;
            #[allow(unused_mut)]
            let mut result = json!({"modules":module_info(),"functions":functions,"addOns":add_ons,"types":types,"instructions":compiled.program.bodies.iter().map(|b|b.ops.len()).sum::<usize>()});
            #[cfg(feature = "lsp")]
            {
                result["docs"] = doc::describe(&modules);
            }
            Ok(result)
        }
        "emit-rust" => Ok(json!({"source":native::emit(&compiled.program)?})),
        "bench" => {
            #[cfg(feature = "stats_alloc")]
            let region = stats_alloc::Region::new(HEAP);
            let expected = run()?;
            #[cfg(feature = "stats_alloc")]
            let heap = {
                let stats = region.change();
                json!({"allocations":stats.allocations,"reallocations":stats.reallocations,"bytes":stats.bytes_allocated})
            };
            #[cfg(not(feature = "stats_alloc"))]
            let heap = Value::Null;
            let mut samples = vec![];
            for _ in 0..9 {
                let t = std::time::Instant::now();
                let output = run()?;
                samples.push(t.elapsed().as_nanos() as i64);
                if output != expected {
                    return Err(failure("KS_NONDETERMINISTIC"));
                }
            }
            maps::sort(&mut samples);
            // The program's own code is not what became of the benchmark.
            runtime::exit(None).map_err(|code| failure(&code))?;
            Ok(
                json!({"heap":heap,"medianNs":samples[4],"samplesNs":samples,"output":expected,"modules":modules.len()}),
            )
        }
        _ => Err(usage()),
    }
}
// A request is a single JSON object with only an output path. The caller
// controls the input module and deployment policy once on the command line.
fn build_session(
    file: &str,
    environment: &str,
    locked: bool,
    musl: bool,
    fast: bool,
) -> Result<ExitCode> {
    use std::io::{BufRead, Read, Write};
    let mut session = backend::Session::new(musl);
    #[cfg(feature = "fast-build")]
    let mut runtime = backend::Fast::default();
    let mut request = |line: &str| -> Result<Value> {
        let payload: Value = serde_json::from_str(line).map_err(|_| usage())?;
        let out = payload
            .as_object()
            .filter(|m| m.len() == 1)
            .and_then(|m| m.get("out"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(usage)?;
        let dev = environment != "prod";
        let all = |first| modules::mistakes::program(first, Path::new(file), dev);
        let modules = modules::load(Path::new(file), dev).map_err(all)?;
        modules::lock_auto(&modules, locked)?;
        let error = |message: String| diagnostic("KS_BUILD", &message);
        let target = Path::new(out);
        #[cfg_attr(not(feature = "fast-build"), allow(unused_mut))]
        let mut result = json!({"executable":out});
        #[cfg(feature = "host")]
        if !fast {
            built_files::none(&modules[0].project.root)?;
        }
        let reused = if fast {
            #[cfg(feature = "fast-build")]
            {
                fast_build(&modules, target, musl, &mut runtime, &all, &mut result)?
            }
            #[cfg(not(feature = "fast-build"))]
            return Err(usage());
        } else if host_call(&modules[0]) {
            let source = frontend::parse(&modules[0].source)?.lower()?.rust_source();
            backend::build(&source, target, musl, false).map_err(error)?;
            false
        } else {
            let mut compiled = compiler::compile(&modules).map_err(all)?;
            #[cfg(feature = "host")]
            modules::site::check(&modules, &compiled.program)?;
            #[cfg(feature = "host")]
            compiled.program.arm_reads();
            compiled.trace(&modules[0].path, false);
            let (image, entry) = native::split(&compiled.program)?;
            session.build(&image, &entry, target).map_err(error)?
        };
        result["reused"] = reused.into();
        Ok(result)
    };
    let mut input = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    let io_error = |_| failure("KS_BUILD_IO");
    loop {
        let mut line = String::new();
        let bytes = input
            .by_ref()
            .take(65537)
            .read_line(&mut line)
            .map_err(io_error)?;
        if bytes == 0 {
            return Ok(ExitCode::SUCCESS);
        }
        if bytes > 65536 {
            return Err(usage());
        }
        let reply = match request(&line) {
            Ok(data) => json!({"schemaVersion":1,"result":data}),
            Err(first) => report(first),
        };
        writeln!(stdout, "{reply}")
            .and_then(|_| stdout.flush())
            .map_err(io_error)?;
    }
}

#[cfg(feature = "fast-build")]
fn image(
    modules: &[modules::Module],
    all: &dyn Fn(Value) -> Value,
    beside: usize,
) -> Result<image::Image> {
    Ok(if host_call(&modules[0]) {
        let copy = frontend::parse(&modules[0].source)?.lower()?;
        image::Image {
            kind: image::Kind::Copy,
            bytes: vec![copy.recursive.into()],
        }
    } else {
        let mut compiled = compiler::compile(modules).map_err(all)?;
        #[cfg(feature = "host")]
        modules::site::check(modules, &compiled.program)?;
        #[cfg(all(feature = "host", feature = "ide"))]
        if worker::made(modules) {
            repeat(&mut compiled.program.rules);
        }
        compiled.trace(&modules[0].path, true);
        let mut program = compiled.program;
        program.prune();
        #[cfg(feature = "host")]
        program.arm_reads();
        image::emit(&program, beside)?
    })
}

#[cfg(feature = "fast-build")]
fn fast_build(
    modules: &[modules::Module],
    target: &Path,
    musl: bool,
    runtime: &mut backend::Fast,
    all: &dyn Fn(Value) -> Value,
    #[cfg_attr(not(feature = "host"), allow(unused_variables))] result: &mut Value,
) -> Result<bool> {
    #[cfg(feature = "host")]
    let carried = built_files::carried(&modules[0].project.root)?;
    #[cfg(feature = "host")]
    carried.tell(result);
    #[cfg(feature = "host")]
    let files = &carried.pack[..];
    // Without host calls kscript.json has no `build`.
    #[cfg(not(feature = "host"))]
    let files: &[u8] = &[];
    let source = image(modules, all, files.len())?;
    runtime
        .link(&source, files, target, musl)
        .map_err(|message| diagnostic("KS_BUILD", &message))
}

/// `--out PATH --target SYSTEM [--parts DIR]`, for one of the systems that have
/// a runtime in each release.
#[cfg(all(feature = "host", feature = "fast-build"))]
fn cross_target(args: &[String]) -> Option<(&str, &str, Option<std::path::PathBuf>)> {
    let (args, parts) = match args {
        [rest @ .., flag, folder] if flag == "--parts" => {
            (rest, Some(std::path::PathBuf::from(folder)))
        }
        _ => (args, None),
    };
    let [out_flag, out, flag, system] = args else {
        return None;
    };
    let known = [
        "macos-arm64",
        "macos-x64",
        "windows-x64",
        "windows-arm64",
        "linux-x64",
        "linux-arm64",
    ];
    (out_flag == "--out" && flag == "--target" && known.contains(&system.as_str()))
        .then_some((out, system, parts))
}

fn build_target(args: &[String]) -> (&[String], bool) {
    if let [rest @ .., flag, target] = args
        && flag == "--target"
        && target == "x86_64-unknown-linux-musl"
        && cfg!(all(target_os = "linux", target_arch = "x86_64"))
    {
        (rest, true)
    } else {
        (args, false)
    }
}

// Only explicitly requested global tool management and tool commands outside
// a project consult the user installation. Script imports always stay local.
fn global_root() -> Result<std::path::PathBuf> {
    env::var_os("KSCRIPT_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let exe = env::current_exe().ok()?;
            let bin = exe.parent()?;
            if bin.file_name()? == "bin" && bin.join(".kscript-install").is_file() {
                Some(bin.parent()?.to_owned())
            } else {
                None
            }
        })
        .or_else(|| env::home_dir().map(|home| home.join(".kscript")))
        .filter(|home| home.is_absolute())
        .ok_or_else(|| failure("KS_HOME"))
}

fn tool_root() -> Result<std::path::PathBuf> {
    match fs::symlink_metadata("kscript.json") {
        Ok(_) => Ok(".".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => global_root(),
        Err(_) => Err(failure("KS_IMPORT_PATH")),
    }
}

fn environment(args: &mut Vec<String>) -> Result<&'static str> {
    // The rights of a debugger may stand around its environment.
    #[cfg(feature = "debug")]
    if args.first().is_some_and(|first| first == "debug")
        && let Some(at) = args.iter().position(|arg| arg == "--env")
        && at + 2 < args.len()
    {
        args[at..].rotate_left(2);
    }
    let invalid = || {
        diagnostic(
            "KS_ENVIRONMENT",
            text!(
                "Use prod, dev, local or ci. An explicit production environment cannot be promoted."
            ),
        )
    };
    let parse = |value: &str| match value {
        "prod" => Ok("prod"),
        "local" => Ok("local"),
        "ci" => Ok("ci"),
        "dev" => Ok("dev"),
        _ => Err(invalid()),
    };
    let ambient = match env::var("KSCRIPT_ENV") {
        Ok(value) => Some(parse(&value)?),
        Err(env::VarError::NotPresent) => None,
        Err(_) => return Err(invalid()),
    };
    let end = args.len() - usize::from(args.last().is_some_and(|flag| flag == "--locked"));
    if let [_, .., flag, value] = &args[..end]
        && flag == "--env"
    {
        let explicit = parse(value)?;
        if ambient == Some("prod") && explicit != "prod" {
            return Err(invalid());
        }
        args.drain(end - 2..end);
        return Ok(explicit);
    }
    // An interactive shell setting must not accidentally ship developer code.
    if matches!(
        args.first().map(String::as_str),
        Some("build" | "emit-rust")
    ) {
        return Ok("prod");
    }
    // A debugger ships nothing, and only works while developing.
    if ambient.is_none() && args.first().is_some_and(|first| first == "debug") {
        return Ok("dev");
    }
    Ok(ambient.unwrap_or("prod"))
}

fn formatter(args: &[String], environment: Option<&str>, json_mode: bool) -> Result<ExitCode> {
    modules::check_fmt(&tool_root()?)?;
    let unavailable = || {
        diagnostic(
            "KS_FMT_UNAVAILABLE",
            text!("Install the CLI and kscript-fmt together with the fmt feature."),
        )
    };
    #[cfg(feature = "fmt")]
    {
        sibling("kscript-fmt", args, environment, json_mode).ok_or_else(unavailable)
    }
    #[cfg(not(feature = "fmt"))]
    {
        let _ = (args, environment, json_mode);
        Err(unavailable())
    }
}

/// Run a tool installed beside this CLI, or nothing when it is missing.
#[cfg(any(feature = "fmt", feature = "css"))]
fn sibling(
    name: &str,
    args: &[String],
    environment: Option<&str>,
    json_mode: bool,
) -> Option<ExitCode> {
    // Never search the working directory, package paths or PATH for executable code.
    let cli = env::current_exe().ok()?;
    let helper = cli.with_file_name(format!("{name}{}", env::consts::EXE_SUFFIX));
    if !helper.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let status = std::process::Command::new(helper)
        .args(args)
        .args(json_mode.then_some("--json"))
        .envs(environment.map(|name| ("KSCRIPT_ENV", name)))
        .status()
        .ok()?;
    Some(ExitCode::from(
        status.code().and_then(|n| n.try_into().ok()).unwrap_or(1),
    ))
}

/// While a site is developed, `kscript css` runs again when a stylesheet of
/// `--public` or a file with a ```css block changes.
#[cfg(all(feature = "host", feature = "ide"))]
fn stylesheet_watch(root: std::path::PathBuf, public: std::path::PathBuf) {
    fn newest(folder: &Path, ends: &[&str], depth: usize, seen: &mut (u64, std::time::SystemTime)) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten().take(10_000) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if depth < 8 && !name.starts_with('.') && name != "node_modules" {
                    newest(&entry.path(), ends, depth + 1, seen);
                }
            } else if ends.iter().any(|end| name.ends_with(end)) {
                seen.0 += 1;
                seen.1 = meta.modified().map_or(seen.1, |at| at.max(seen.1));
            }
        }
    }
    // What the command said last, so that one file is named once.
    let mut told = String::new();
    let mut run = move |args: &[&std::ffi::OsStr]| {
        if let Ok(mut command) = this_program(false) {
            // What is wrong in a stylesheet is printed by the command itself.
            let done = command
                .args(["css", "--keep-others"])
                .args(args)
                .stdin(std::process::Stdio::null())
                .output();
            if let Ok(done) = done {
                let mut said = String::from_utf8_lossy(&done.stderr).into_owned();
                if !done.status.success() {
                    said.push_str(&String::from_utf8_lossy(&done.stdout));
                }
                for line in said.lines() {
                    if !line.is_empty() && !told.contains(line) {
                        runtime::report(format_args!("{line}"));
                        told.push_str(line);
                        told.push('\n');
                    }
                }
            }
        }
    };
    std::thread::spawn(move || {
        let never = (0, std::time::SystemTime::UNIX_EPOCH);
        let (mut sheets, mut blocks) = (never, never);
        loop {
            let mut found = never;
            newest(&public, &[".ks.css", ".ks.scss", ".ks.sass"], 0, &mut found);
            if found != std::mem::replace(&mut sheets, found) {
                run(&[public.as_os_str()]);
            }
            let mut found = never;
            newest(&root, &[".kscript"], 0, &mut found);
            if found != std::mem::replace(&mut blocks, found) {
                let target = public.join("components.css");
                run(&[
                    "--components".as_ref(),
                    target.as_os_str(),
                    root.as_os_str(),
                ]);
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

fn stylesheets(args: &[String], json_mode: bool) -> Result<ExitCode> {
    let unavailable = || {
        diagnostic(
            "KS_CSS_UNAVAILABLE",
            text!("Install the CLI and kscript-css together with the css feature."),
        )
    };
    #[cfg(feature = "css")]
    {
        sibling("kscript-css", args, None, json_mode).ok_or_else(unavailable)
    }
    #[cfg(not(feature = "css"))]
    {
        let _ = (args, json_mode);
        Err(unavailable())
    }
}

/// The last step of a developer setup, which hands the bundle over on the
/// standard input. A store that cannot be written, as in
/// some sandboxes, leaves the install as it is: the libraries come on first use.
#[cfg(all(feature = "host", feature = "ide"))]
fn fill_store() -> Result<ExitCode> {
    use std::io::Read;
    let Some(key) = catalogue::PUBLISHER else {
        return Ok(ExitCode::SUCCESS);
    };
    let folder = catalogue::Catalogue::path()?;
    let folder = folder.parent().unwrap_or(&folder);
    let named = env::var_os(store::VARIABLE);
    let store = store::Store::at(named, &global_root()?)?;
    let version = env!("CARGO_PKG_VERSION");
    let mut bundle = Vec::new();
    // One byte more than a bundle may have, which the check then refuses.
    std::io::stdin()
        .lock()
        .take(newest::BUNDLE_MOST + 1)
        .read_to_end(&mut bundle)
        .map_err(|_| failure("KS_USAGE"))?;
    match newest::fill(folder, &bundle, &store, key, version) {
        Ok(said) => println!("{said}"),
        Err(e) if e["code"] == "KS_UPDATE_WRITE" => println!(
            "Libraries come on first use or with kscript update: {}",
            e["message"].as_str().unwrap_or_default()
        ),
        Err(e) => return Err(e),
    }
    Ok(ExitCode::SUCCESS)
}

fn dispatch(mut args: Vec<String>) -> Result<ExitCode> {
    #[cfg(feature = "ide")]
    if args == ["--install-default-tools"] && env::var("KSCRIPT_ENV").as_deref() == Ok("dev") {
        modules::commands::add("kscript/chrome", true, &[])?;
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if args == ["--fill-store"] && env::var("KSCRIPT_ENV").as_deref() == Ok("dev") {
        return fill_store();
    }
    #[cfg(feature = "ide")]
    if args == ["--verify-libraries"] {
        let libraries = catalogue::Catalogue::load()?;
        libraries.verify()?;
        // Setup compares this tag with the installed one to refuse a rollback.
        if let Some(tag) = libraries.signed() {
            println!("{tag}");
        }
        return Ok(ExitCode::SUCCESS);
    }
    // `--json` and `--env NAME` may end a command in either order.
    if let [.., json, flag, _] = args.as_slice()
        && json == "--json"
        && flag == "--env"
    {
        let at = args.len() - 3;
        args[at..].rotate_left(1);
    }
    // Said before anything reads the project: reading its environments loads
    // libraries. `--offline` forbids the network for this command, wherever it
    // stands before the words of a script.
    #[cfg(all(feature = "host", feature = "ide"))]
    modules::allow_download(downloads(&args));
    // What a test starts with its own words is never a command of production.
    #[cfg(all(feature = "host", feature = "ide"))]
    if test_child() && modules::environment::heads_for_production(&args)? {
        return Err(failure("KS_TEST_ENVIRONMENT"));
    }
    let human = terminal::interactive(&args);
    let json_mode = args.last().is_some_and(|s| s == "--json");
    if json_mode {
        args.pop();
    }
    if matches!(args.as_slice(), [s] if s == "--version" || s == "-V") {
        let version = env!("CARGO_PKG_VERSION");
        if json_mode {
            println!(
                "{}",
                json!({"schemaVersion":1,"result":{"version":version}})
            );
        } else if human && version.contains('-') {
            // Only a person is told: a script reads the line as it is.
            println!("kscript {version} (release candidate)");
        } else {
            println!("kscript {version}");
        }
        return Ok(ExitCode::SUCCESS);
    }
    // `kscript explain KS_GRANT` explains a code. `explain FILE` explains a file.
    if let [cmd, code] = args.as_slice()
        && cmd == "explain"
        && code.starts_with("KS")
        && code.as_bytes().get(2) == Some(&b'_')
    {
        let entry = codes::explain(code)?;
        if human {
            println!(
                "{code}: {}\n  why: {}\n  help: {}",
                entry["title"].as_str().unwrap_or_default(),
                entry["why"].as_str().unwrap_or_default(),
                entry["help"].as_str().unwrap_or_default()
            );
        } else {
            println!("{}", json!({"schemaVersion":1,"result":entry}));
        }
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    let mut named = false;
    #[cfg(all(feature = "host", feature = "ide"))]
    let mut lifecycle = None;
    #[cfg(not(all(feature = "host", feature = "ide")))]
    let named = false;
    #[cfg(all(feature = "host", feature = "ide"))]
    if let Some(result) = modules::commands::launch(&mut args, &mut named, &mut lifecycle)? {
        terminal::result(&args, &result, human);
        return Ok(ExitCode::SUCCESS);
    }
    let many = check_many::targets(&mut args)?;
    #[cfg(feature = "host")]
    entry::expand(&mut args)?;
    // The library knows what its command takes.
    #[cfg(all(feature = "host", feature = "ide"))]
    if let [help, name] = args.as_slice()
        && help == "help"
        && modules::commands::valid(name)
        && modules::commands::programs()
            .iter()
            .any(|(command, _)| command == name)
    {
        args = vec![name.clone(), "--help".to_owned()];
    }
    if help::show(&args, json_mode)? {
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    {
        if modules::at_once() || args.iter().any(|arg| arg == "--jobs") {
            runs_jobs(&args)?;
        }
        let asked = local_service::migrate_flag(&mut args)?;
        let local = local_service::expand(&mut args)?;
        local_service::connect_hosts(&mut args)?;
        if asked && local.is_none() {
            local_service::ask_to_migrate(&args)?;
        }
        if let Some(migrate) = local {
            match &mut lifecycle {
                Some(plan) => plan.migrate = Some(migrate),
                None => migrate(&[])?,
            }
        }
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if let [name, rest @ ..] = args.as_slice()
        && name == "schedule"
    {
        return schedule::run(rest, json_mode);
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if let [name, rest @ ..] = args.as_slice()
        && name == "worker"
    {
        return worker::run(rest, json_mode, human);
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if let [name, rest @ ..] = args.as_slice()
        && name == "shell"
    {
        return shell::run(rest, human);
    }
    if let [name, rest @ ..] = args.as_slice()
        && name == "update"
    {
        return update::run(rest, human);
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if let [name, rest @ ..] = args.as_slice()
        && name == "version"
    {
        let value = versions::command(rest)?;
        match human {
            true => versions::display(&value),
            false => terminal::result(&args, &value, human),
        }
        return Ok(ExitCode::SUCCESS);
    }
    let script = args
        .first()
        .is_some_and(|s| s.ends_with(".kscript") && !s.starts_with('-'));
    if script {
        args.insert(0, "run".to_owned());
    }
    // The docs run beside the server, as a process of their own.
    #[cfg(feature = "docs")]
    let _docs = match args.first().map(String::as_str) {
        Some("serve") => docs_beside(&mut args)?,
        _ => None,
    };
    #[cfg(all(feature = "host", feature = "ide"))]
    {
        let mut words = false;
        args.retain(|arg| {
            words |= arg == "--";
            words || arg != "--offline"
        });
    }
    // Each command looks for `--locked` at the end, and it counts wherever it stands.
    if let Some("run" | "serve" | "build" | "deploy") = args.first().map(String::as_str)
        && let Some(at) = args
            .iter()
            .take_while(|arg| *arg != "--")
            .position(|arg| arg == "--locked")
        && !args.iter().any(|arg| arg == "--")
    {
        let flag = args.remove(at);
        args.push(flag);
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if let [name, rest @ ..] = args.as_slice()
        && modules::commands::candidate(name)
        && let Some(status) = program_command::run(name, rest, human)?
    {
        return Ok(status);
    }
    // A project's command can own --env as a target selector. Check the
    // ambient runtime policy separately and never promote a production CLI.
    #[cfg(feature = "ide")]
    if let [name, rest @ ..] = args.as_slice()
        && !matches!(
            name.as_str(),
            "ide" | "kscript/ide" | "kscript/chrome" | "fmt"
        )
        && modules::commands::candidate(name)
        && let Some(value) = modules::commands::dispatch(name, rest)?
    {
        terminal::result(&args, &value, human);
        return Ok(ExitCode::SUCCESS);
    }
    let implicit = env::var_os("KSCRIPT_ENV").is_none() && !args.iter().any(|s| s == "--env");
    #[cfg(all(feature = "host", not(feature = "ide")))]
    let mut named = named;
    #[cfg(feature = "host")]
    modules::environment::ask(&mut args, &mut named)?;
    let environment = if named {
        "prod"
    } else {
        environment(&mut args)?
    };
    #[cfg(feature = "host")]
    if environment == "prod" && !implicit {
        programs::offline();
    }
    #[cfg(feature = "host")]
    if let [name, rest @ ..] = args.as_slice()
        && matches!(name.as_str(), "make" | "agents")
        && !(name == "make" && rest.first().is_some_and(|s| s == "lib"))
    {
        // A new project belongs to no environment yet.
        let new = rest.first().is_some_and(|s| s == "app");
        if !new && !implicit && environment == "prod" {
            return Err(
                json!({"code":"KS_TOOL_ENVIRONMENT","message":format!("Use a development environment for {name}.")}),
            );
        }
        if name == "agents" {
            #[cfg(feature = "testing")]
            if let Some(at) = args.iter().position(|flag| flag == "--watch") {
                let mut args = args.clone();
                args.remove(at);
                return test_runner::watch_check(&args, human, environment);
            }
            return agents::run(rest, environment != "prod", json_mode, human);
        }
        #[cfg(feature = "ide")]
        if let [kind, flags @ ..] = rest
            && kind == "auth"
        {
            let made = modules::commands::auth::make(flags, human)?;
            match human {
                true => modules::commands::auth::display(&made),
                false => terminal::result(&args, &made, human),
            }
            return Ok(ExitCode::SUCCESS);
        }
        terminal::result(&args, &make::run(rest, human)?, human);
        return Ok(ExitCode::SUCCESS);
    }
    if let [action, file, options @ ..] = args.as_slice()
        && action == "build"
    {
        let mut options = options.to_vec();
        options.retain(|flag| {
            let hide = flag == "--no-places";
            if hide {
                compiler::hide_places();
            }
            !hide
        });
        #[cfg(feature = "host")]
        modules::environment::mode(modules::environment::Mode::Build);
        #[cfg(feature = "host")]
        if environment == "prod" {
            modules::site::require();
        }
        #[cfg(all(feature = "host", feature = "fast-build"))]
        if options.iter().any(|option| option == "--app") {
            app_build::run(file, &options, environment != "prod", human)?;
            return Ok(ExitCode::SUCCESS);
        }
        let locked = options.last().is_some_and(|s| s == "--locked");
        #[cfg(all(feature = "host", feature = "fast-build"))]
        if let Some((out, system, parts)) =
            cross_target(&options[..options.len() - usize::from(locked)])
        {
            let dev = environment != "prod";
            let all = |first| modules::mistakes::program(first, Path::new(file), dev);
            let loaded = modules::load(Path::new(file), dev).map_err(all)?;
            modules::lock_auto(&loaded, locked)?;
            let carried = built_files::carried(&loaded[0].project.root)?;
            // The runtime reads one form of a program, and no shortcut of it.
            let mut compiled = compiler::compile(&loaded).map_err(all)?;
            compiled.trace(&loaded[0].path, true);
            modules::site::check(&loaded, &compiled.program)?;
            let mut program = compiled.program;
            program.prune();
            program.arm_reads();
            let program = image::whole(&program)?;
            app_build::cross(&program, &carried.pack, Path::new(out), system, parts)?;
            let mut result = json!({"executable":out,"target":system});
            carried.tell(&mut result);
            // Apple silicon starts no program whose signature does not fit it.
            if system.starts_with("macos-") {
                result["next"] = json!(format!("On the Mac: codesign --force --sign - {out}"));
            }
            terminal::result(&args, &result, human);
            return Ok(ExitCode::SUCCESS);
        }
        let (flags, musl) = build_target(&options[..options.len() - usize::from(locked)]);
        // Only the final executable of a one-shot native build.
        let (flags, release) = match flags {
            [base @ .., last]
                if last == "--release"
                    && matches!(base, [flag, _, mode] if flag == "--out" && mode == "--native") =>
            {
                (base, true)
            }
            _ => (flags, false),
        };
        let (flags, fast) = match flags {
            [base @ .., mode]
                if matches!(mode.as_str(), "--native" | "--fast")
                    && (base == ["--session"] || matches!(base, [flag,_] if flag=="--out")) =>
            {
                (base, mode == "--fast")
            }
            _ => (flags, cfg!(feature = "fast-build")),
        };
        if fast && !cfg!(feature = "fast-build") {
            return Err(diagnostic(
                "KS_FAST_UNAVAILABLE",
                text!("Install the developer CLI to build without Rust."),
            ));
        }
        if flags == ["--session"] {
            return build_session(file, environment, locked, musl, fast);
        }
        let dev = environment != "prod";
        #[cfg(all(feature = "host", feature = "ide"))]
        let made = file == "worker";
        #[cfg(not(all(feature = "host", feature = "ide")))]
        let made = false;
        let all = |first| match made {
            true => first,
            false => modules::mistakes::program(first, Path::new(file), dev),
        };
        let loaded = if made {
            #[cfg(all(feature = "host", feature = "ide"))]
            let graph = worker::graph(dev, locked)?;
            #[cfg(not(all(feature = "host", feature = "ide")))]
            let graph = vec![];
            graph
        } else {
            let loaded = modules::load(Path::new(file), dev).map_err(all)?;
            modules::lock_auto(&loaded, locked)?;
            loaded
        };
        if let [flag, out] = flags
            && flag == "--out"
        {
            #[cfg(feature = "fast-build")]
            if fast {
                let mut runtime = backend::Fast::default();
                let mut result = json!({"executable":out});
                let out = Path::new(out);
                fast_build(&loaded, out, musl, &mut runtime, &all, &mut result)?;
                terminal::result(&args, &result, human);
                return Ok(ExitCode::SUCCESS);
            }
            #[cfg(feature = "host")]
            built_files::none(&loaded[0].project.root)?;
            let code = if host_call(&loaded[0]) {
                frontend::parse(&loaded[0].source)?.lower()?.rust_source()
            } else {
                {
                    let mut compiled = compiler::compile(&loaded).map_err(all)?;
                    if made {
                        repeat(&mut compiled.program.rules);
                    }
                    #[cfg(feature = "host")]
                    modules::site::check(&loaded, &compiled.program)?;
                    #[cfg(feature = "host")]
                    compiled.program.arm_reads();
                    compiled.trace(&loaded[0].path, false);
                    native::emit(&compiled.program)?
                }
            };
            backend::build(&code, Path::new(out), musl, release)
                .map_err(|message| diagnostic("KS_BUILD", &message))?;
            terminal::result(&args, &json!({"executable":out}), human);
            return Ok(ExitCode::SUCCESS);
        }
        return Err(usage());
    }
    #[cfg(feature = "testing")]
    if args == ["lock", "--tests"] {
        if environment == "prod" && !implicit {
            return Err(failure("KS_TEST_ENVIRONMENT"));
        }
        terminal::result(&args, &modules::lock_tests(Path::new("."))?, human);
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(feature = "testing")]
    if args.first().is_some_and(|s| s == "test") {
        if environment == "prod" && !implicit {
            return Err(failure("KS_TEST_ENVIRONMENT"));
        }
        modules::check_tool(&tool_root()?, "kscript/test", "KS_TEST_OMITTED")?;
        #[cfg(feature = "host")]
        modules::environment::mode(modules::environment::Mode::Test);
        return test_runner::dispatch(&args[1..], human, environment);
    }
    if args
        .first()
        .is_some_and(|s| matches!(s.as_str(), "fmt" | "kscript/fmt"))
    {
        #[cfg(feature = "ide")]
        if args[0] == "fmt" {
            modules::commands::ensure_formatter()?;
        }
        if environment == "prod" && !implicit {
            return Err(diagnostic(
                "KS_FMT_ENVIRONMENT",
                text!("Formatting is available in dev, local and ci."),
            ));
        }
        let chosen = (!implicit).then_some(environment);
        return formatter(&args[1..], chosen, json_mode);
    }
    if let [name, rest @ ..] = args.as_slice()
        && name == "css"
    {
        // As make and test: only a chosen production environment is refused.
        if environment == "prod" && !implicit {
            return Err(failure("KS_TOOL_ENVIRONMENT"));
        }
        #[cfg(feature = "testing")]
        if let Some(at) = args.iter().position(|flag| flag == "--watch") {
            let mut args = args.clone();
            args.remove(at);
            return test_runner::watch_check(&args, human, environment);
        }
        return stylesheets(rest, json_mode);
    }
    #[cfg(feature = "docs")]
    if let [name, rest @ ..] = args.as_slice() {
        if name == "docs" {
            if environment == "prod" && !implicit {
                return Err(failure("KS_TOOL_ENVIRONMENT"));
            }
            return docs::run(rest, json_mode, human);
        }
        if let [library] = rest
            && name == "describe"
            && library.starts_with("kscript/")
        {
            let value = docs::describe(&catalogue::Catalogue::load()?, library)?;
            terminal::result(&args, &value, human);
            return Ok(ExitCode::SUCCESS);
        }
    }
    if args.first().is_some_and(|s| s == "debug") {
        if args.len() != 1 && !cfg!(feature = "debug") {
            return Err(usage());
        }
        if !matches!(environment, "dev" | "local") {
            return Err(diagnostic(
                "KS_DEBUG_ENVIRONMENT",
                text!("Debugging requires dev or local."),
            ));
        }
        modules::check_tool(&tool_root()?, "kscript/debug", "KS_DEBUG_OMITTED")?;
        #[cfg(feature = "debug")]
        {
            let file = args.get(1).filter(|file| !file.starts_with('-'));
            let mut flags = args[1 + usize::from(file.is_some())..].to_vec();
            let mut stops = vec![];
            while let Some(at) = flags.iter().position(|flag| flag == "--break")
                && file.is_some()
                && at + 1 < flags.len()
            {
                stops.push(flags.remove(at + 1));
                flags.remove(at);
            }
            let count = flags.len();
            if file.is_some() {
                flags.retain(|flag| flag != "--locked");
            }
            let locked = flags.len() < count;
            let flags = &flags[..];
            debug::rights(flags).map_err(|code| {
                let mut error = failure(&code);
                error["help"] = json!("The debugger takes the rights of 'kscript run' and a listener on this machine, for one worker. See 'kscript help debug'.");
                error
            })?;
            let given = debug::Given { flags, environment };
            let broken = |_| {
                eprintln!("KS_DEBUG_IO");
                ExitCode::from(3)
            };
            if let Some(file) = file {
                let path = Path::new(file).canonicalize().map_err(|_| {
                    diagnostic("KS_INPUT", "Cannot read this file. Name a .kscript file.")
                })?;
                // As for `kscript run`, every mistake of the program is told.
                let modules = modules::mistakes::of(modules::load(&path, true), &path, true)?;
                modules::mistakes::of(compiler::compile(&modules), &path, true)?;
                // Without it the server stops, and says so to an editor only.
                catalogue::Catalogue::load()?.package("kscript/debug")?;
                let done = debug::talk::run(given, &path, words::given(), locked, stops);
                return Ok(done.map_or_else(broken, ExitCode::from));
            }
            return Ok(debug::serve(
                given,
                std::io::BufReader::new(std::io::stdin()),
                std::io::stdout(),
            )
            .map_or_else(broken, |()| ExitCode::SUCCESS));
        }
        #[cfg(not(feature = "debug"))]
        return Err(diagnostic(
            "KS_DEBUG_UNAVAILABLE",
            text!("Install the development CLI."),
        ));
    }
    if args.first().is_some_and(|s| s == "lsp") {
        #[cfg(not(feature = "lsp"))]
        if !matches!(args.len(), 1 | 3) {
            return Err(usage());
        }
        #[cfg(feature = "lsp")]
        let mut folders = vec![];
        #[cfg(feature = "lsp")]
        for pair in args[1..].chunks(2) {
            match pair {
                [flag, dir] if flag == "--workspace" && !dir.is_empty() => {
                    folders.push(std::path::PathBuf::from(dir));
                }
                _ => return Err(usage()),
            }
        }
        if !matches!(environment, "dev" | "local") {
            return Err(diagnostic(
                "KS_LSP_ENVIRONMENT",
                text!("LSP requires dev or local."),
            ));
        }
        modules::check_tool(&tool_root()?, "kscript/lsp", "KS_LSP_OMITTED")?;
        #[cfg(feature = "lsp")]
        if folders.len() > lsp::FOLDERS {
            return Err(usage());
        }
        #[cfg(feature = "lsp")]
        let workspace = lsp::Workspace::load(&folders)?;
        #[cfg(feature = "lsp")]
        return Ok(
            match lsp::serve(
                std::io::BufReader::new(std::io::stdin()),
                std::io::stdout().lock(),
                workspace,
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => {
                    eprintln!("KS_LSP_IO");
                    ExitCode::FAILURE
                }
            },
        );
        #[cfg(not(feature = "lsp"))]
        return Err(diagnostic(
            "KS_LSP_UNAVAILABLE",
            text!("Install the development CLI with LSP support."),
        ));
    }
    if args.first().is_some_and(|s| s == "mcp") {
        if !cfg!(feature = "mcp") && args.len() != 1 {
            return Err(usage());
        }
        if !matches!(environment, "dev" | "local") {
            return Err(diagnostic(
                "KS_MCP_ENVIRONMENT",
                text!("MCP requires the dev or local environment."),
            ));
        }
        #[cfg(feature = "mcp")]
        return assistant::run(&args[1..]);
        #[cfg(not(feature = "mcp"))]
        modules::require_mcp(&tool_root()?)?;
        #[cfg(not(feature = "mcp"))]
        return Err(diagnostic(
            "KS_MCP_UNAVAILABLE",
            text!("Install a development CLI built with the mcp feature."),
        ));
    }
    #[cfg(feature = "ide")]
    if let [first, rest @ ..] = args.as_slice() {
        // `list` and `get` work in every build. These change packages.
        let library = first == "lib"
            && rest.first().is_some_and(|s| {
                matches!(
                    s.as_str(),
                    "add" | "remove" | "why" | "update" | "repo" | "vendor"
                )
            });
        if library || !COMMANDS.contains(&first.as_str()) && modules::commands::candidate(first) {
            if environment == "prod" && !implicit {
                return Err(failure("KS_TOOL_ENVIRONMENT"));
            }
            let value = if library {
                match rest {
                    [verb, ids @ ..] if verb == "remove" && !ids.is_empty() => {
                        modules::commands::remove(ids)?
                    }
                    [verb, name] if verb == "why" => modules::commands::why(name)?,
                    [verb, more @ ..] if verb == "repo" => modules::commands::repo(more)?,
                    #[cfg(feature = "host")]
                    [verb, more @ ..] if verb == "vendor" => {
                        let has = |flag: &str| more.iter().any(|arg| arg == flag);
                        let (back, discard) = (has("--undo"), has("--discard-changes"));
                        let names: Vec<String> = more
                            .iter()
                            .filter(|arg| !matches!(arg.as_str(), "--undo" | "--discard-changes"))
                            .cloned()
                            .collect();
                        if names.iter().any(|name| name.starts_with('-')) || discard && !back {
                            return Err(usage());
                        }
                        match back {
                            true => modules::commands::undo(Path::new("."), &names, discard)?,
                            false => modules::commands::vendor(Path::new("."), &names)?,
                        }
                    }
                    [verb, more @ ..] if verb == "add" => {
                        let (name, global, allow) = added(more)?;
                        modules::commands::add(name, global, &allow)?
                    }
                    [verb, more @ ..] if verb == "update" => {
                        let has = |flag: &str| more.iter().any(|arg| arg == flag);
                        let names: Vec<_> = more
                            .iter()
                            .filter(|arg| {
                                !matches!(arg.as_str(), "--dry-run" | "--anyway" | "--global")
                            })
                            .cloned()
                            .collect();
                        if names.iter().any(|name| name.starts_with('-')) {
                            return Err(usage());
                        }
                        match (has("--global"), has("--anyway")) {
                            // There is no program to compile.
                            (true, true) => return Err(usage()),
                            (true, false) => {
                                modules::commands::update_global(&names, has("--dry-run"))?
                            }
                            (false, anyway) => {
                                modules::commands::update(&names, has("--dry-run"), anyway)?
                            }
                        }
                    }
                    _ => return Err(usage()),
                }
            } else {
                modules::commands::invoke(first, rest)?
            };
            terminal::result(&args, &value, human);
            return Ok(ExitCode::SUCCESS);
        }
    }
    // A service has no result to keep, but JSON is all there is with `--json`.
    if args.first().is_some_and(|action| action == "serve") {
        runtime::printing(if json_mode {
            runtime::Printing::Last
        } else {
            runtime::Printing::Live
        });
    }
    #[cfg(feature = "testing")]
    if args.first().is_some_and(|action| action == "check")
        && let Some(at) = args.iter().position(|flag| flag == "--watch")
    {
        args.remove(at);
        return test_runner::watch_check(&args, human, environment);
    }
    let (mut fix, mut strict) = (false, false);
    if args.first().is_some_and(|action| action == "check") {
        CHECKING.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut taken = |wanted: &str| {
            let count = args.len();
            args.retain(|flag| flag != wanted);
            args.len() < count
        };
        fix = taken("--fix");
        strict = taken("--warnings-as-errors");
    }
    #[cfg(not(feature = "lsp"))]
    if strict {
        return Err(diagnostic("KS_LINT_UNAVAILABLE", NO_WARNINGS));
    }
    if fix && !implicit && environment == "prod" {
        return Err(diagnostic(
            "KS_TOOL_ENVIRONMENT",
            text!("Fix mistakes with --env dev, before the program is released."),
        ));
    }
    #[allow(unused_mut)] // Without tools there is nothing to take.
    let mut run = |args: &[String]| {
        command(
            args,
            environment,
            script && !json_mode || human,
            #[cfg(all(feature = "host", feature = "ide"))]
            lifecycle.take(),
        )
    };
    #[allow(unused_mut)] // As for `run`.
    let mut one = |args: &[String]| -> Result<Value> {
        #[cfg(feature = "lsp")]
        let data = match args.get(1) {
            Some(file) if fix => mend::run(Path::new(file), &mut || run(args)),
            _ => run(args),
        };
        #[cfg(not(feature = "lsp"))]
        let data = match fix {
            true => Err(diagnostic(
                "KS_FIX_UNAVAILABLE",
                text!("Fix mistakes with the developer CLI. This one lists them."),
            )),
            false => run(args),
        };
        data
    };
    let data = match &many {
        Some(files) => check_many::run(files, environment != "prod", &mut |file| {
            let mut words = args.clone();
            words[1] = file.to_owned();
            one(&words)
        }),
        None => one(&args),
    }?;
    if let Value::String(output) = &data {
        // With nothing to add it does not wait for whoever reads the rest.
        if !output.is_empty() && !runtime::stuck() {
            print!("{output}");
        }
    } else {
        terminal::result(&args, &data, human);
    }
    // The report is the same: only the exit code says that a build should stop.
    // A rule that kscript.json makes an error stops it without the flag.
    let has = |severity: &str| {
        let found = data["diagnostics"].as_array().into_iter().flatten();
        found.into_iter().any(|one| one["severity"] == severity)
    };
    Ok(ExitCode::from(
        if has("error") || strict && has("warning") {
            found_status()
        } else {
            runtime::exit_code()
        },
    ))
}

/// What follows `lib add`: a package, `--global`, and rights to allow.
#[cfg(feature = "ide")]
fn added(words: &[String]) -> Result<(&str, bool, Vec<String>)> {
    let (mut name, mut global, mut allow) = (None, false, vec![]);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--global" if !global => global = true,
            "--allow" => {
                let rights = words.next().ok_or_else(usage)?;
                for right in rights.split(',') {
                    if !matches!(right, "service" | "listen" | "write" | "edit") {
                        return Err(
                            json!({"code":"KS_USAGE","message":"--allow takes service, listen, write or edit","argument":right}),
                        );
                    }
                    if !allow.iter().any(|known| known == right) {
                        allow.push(right.to_owned());
                    }
                }
            }
            word if name.is_none() && !word.starts_with('-') => name = Some(word),
            _ => return Err(usage()),
        }
    }
    Ok((name.ok_or_else(usage)?, global, allow))
}

// A description never shows a hidden field, or the values a hidden type lists.
fn omit_hidden(descriptor: &mut Value) {
    let mut omitted = Vec::new();
    // `get_mut`, not indexing: indexing adds a null entry to types without one.
    if let Some(fields) = descriptor.get_mut("fields").and_then(Value::as_object_mut) {
        fields.retain(|name, kind| {
            let hidden = kind.as_str().is_some_and(|k| k.starts_with("hidden "));
            if hidden {
                omitted.push(name.clone());
            }
            !hidden
        });
    }
    if let Some(optional) = descriptor.get_mut("optional").and_then(Value::as_array_mut) {
        optional.retain(|name| !omitted.iter().any(|o| name == o.as_str()));
    }
    if descriptor["hidden"] == true
        && let Some(map) = descriptor.as_object_mut()
    {
        map.remove("oneOf");
        map.remove("not");
    }
}

/// Why the words after a script's name do not fit it.
#[cold]
fn misfit(problem: words::Problem) -> Value {
    let mut error = json!({"code":"KS_USAGE","message":problem.to_string(),"reason":problem.reason,"help":text!("Add --help after the file's name to see what the script takes.")});
    #[cfg(feature = "host")]
    if words::from_setup() {
        error["help"] = json!(
            "These words come from run(args:) of the environment, not from the command line: change them there. A right such as --read is typed on the command line."
        );
    }
    for (key, text) in [("argument", problem.argument), ("needs", problem.needs)] {
        if !text.is_empty() {
            error[key] = json!(text);
        }
    }
    error
}

/// Whether the command may download a library that is not on the computer.
/// Only those named here may: what reads a project for an editor or an
/// assistant, or only shows it, does not.
#[cfg(all(feature = "host", feature = "ide"))]
fn downloads(args: &[String]) -> bool {
    let mut options = args.iter().take_while(|arg| *arg != "--");
    if options.any(|arg| arg == "--offline") {
        return false;
    }
    // No word, a script or `--env` first is a run.
    let first = match args.first().map(String::as_str) {
        None | Some("--env") => "run",
        Some(script) if script.ends_with(".kscript") && !script.starts_with('-') => "run",
        Some(word) => word,
    };
    let may = [
        "run", "serve", "check", "build", "test", "deploy", "lock", "tree", "env", "worker",
        "schedule",
    ];
    // `lib update --global` moves the tools of this computer to what it has.
    let global = args.iter().any(|arg| arg == "--global");
    let fetches = |verb: &String| verb == "get" || verb == "vendor" || verb == "update" && !global;
    may.contains(&first) || first == "lib" && args.get(1).is_some_and(fetches)
}

/// `--jobs now` runs jobs in the program that dispatches them, which only a
/// run in development is meant to do.
#[cfg(all(feature = "host", feature = "ide"))]
fn runs_jobs(args: &[String]) -> Result<()> {
    let first = args.first().map_or("", String::as_str);
    let program = matches!(first, "run" | "test") || first.ends_with(".kscript");
    let error = if !modules::at_once() {
        // Another command says itself what it takes.
        if !program {
            return Ok(());
        }
        let help = "Write --jobs now, or leave it out to use the queue.";
        json!({"code":"KS_USAGE","message":"--jobs takes one value: now","help":help})
    } else if !program {
        diagnostic(
            "KS_JOBS_NOW",
            "Only kscript run and kscript test take --jobs now",
        )
    } else if modules::environment::heads_for_production(args)? {
        jobs_in_production()
    } else {
        return Ok(());
    };
    Err(error)
}

/// Refuses a developer command in production, with what to do there.
#[cfg(all(feature = "host", feature = "ide"))]
fn while_developing(args: &[String], elsewhere: &str) -> Result<()> {
    if !modules::environment::heads_for_production(args)? {
        return Ok(());
    }
    let mut error = diagnostic(
        "KS_TOOL_ENVIRONMENT",
        "Developer commands are disabled in production",
    );
    error["help"] = json!(elsewhere);
    Err(error)
}

/// Takes the environment out of the words of a developer command and chooses
/// it as `kscript run` of the main program does, without its steps and
/// services. The answer is the words that named it, and whether packages for
/// development may be there.
#[cfg(all(feature = "host", feature = "ide"))]
fn chosen(args: &mut Vec<String>, elsewhere: &str) -> Result<(Vec<String>, bool)> {
    let mut named = vec![];
    // Wherever it stands among the rights. Behind `--` it is only a word.
    let mut options = args.iter().take_while(|arg| *arg != "--");
    if let Some(at) = options.position(|arg| arg == "--env") {
        if at + 1 == args.len() {
            return Err(usage());
        }
        named = args.drain(at..at + 2).collect();
    }
    while_developing(&named, elsewhere)?;
    let main = ["run", "main.kscript"].map(str::to_owned);
    let mut run = [&main[..], &named].concat();
    let mut taken = false;
    modules::commands::launch(&mut run, &mut taken, &mut None)?;
    modules::environment::ask(&mut run, &mut taken)?;
    let dev = !taken && environment(&mut run)? != "prod";
    Ok((named, dev))
}

/// Refuses such a command once its program is compiled: a `.env` file can
/// choose production too, and is read when the program needs it.
#[cfg(all(feature = "host", feature = "ide"))]
fn not_in_production() -> Result<()> {
    match modules::environment::production() {
        true => Err(diagnostic(
            "KS_TOOL_ENVIRONMENT",
            "Developer commands are disabled in production",
        )),
        false => Ok(()),
    }
}

#[cfg(all(feature = "host", feature = "ide"))]
fn jobs_in_production() -> Value {
    diagnostic(
        "KS_JOBS_NOW",
        "A production program does not run jobs at once",
    )
}

/// Asked once the environment is known, which a `.env` file can choose: what
/// is for development only does not run in production.
#[cfg(all(feature = "host", feature = "ide"))]
fn development() -> Result<()> {
    if modules::at_once() && modules::environment::production() {
        return Err(jobs_in_production());
    }
    local_service::check()
}

/// Puts the words of a script aside, so that all that follows sees only
/// options of KScript: `kscript FILE`, `kscript run FILE` and `kscript debug
/// FILE` take them.
fn script_words(mut args: Vec<String>) -> std::result::Result<Vec<String>, words::Problem> {
    let debug = args.first().is_some_and(|first| first == "debug");
    let run = debug || args.first().is_some_and(|first| first == "run");
    // `kscript run --env NAME FILE` is the same as with the file first.
    let env = run && args.get(1).is_some_and(|flag| flag == "--env");
    let at = if env { 3 } else { usize::from(run) };
    let named = |file: &String| !file.starts_with('-') && (run || file.ends_with(".kscript"));
    let file = args.get(at).is_some_and(named);
    if !file && (debug || !run) {
        return Ok(args);
    }
    if file {
        args[usize::from(run)..=at].rotate_right(1);
    }
    #[allow(unused_mut)]
    let mut rest = args.split_off(usize::from(run) + usize::from(file));
    // Only the debugger knows this option, so other scripts can have their own.
    #[cfg(feature = "debug")]
    while debug
        && let Some(at) = rest
            .iter()
            .take_while(|arg| *arg != "--")
            .position(|arg| arg == "--break")
        && at + 1 < rest.len()
    {
        args.extend(rest.splice(at..at + 2, None));
    }
    let (options, words) = words::split(rest)?;
    if !file && !words.is_empty() {
        return Err(words::Problem {
            reason: "file",
            ..Default::default()
        });
    }
    words::give(words);
    args.extend(options);
    Ok(args)
}

/// The document of a failure, with everything else that is wrong.
fn report(first: Value) -> Value {
    let (mut mistakes, more) = modules::mistakes::split(first);
    let fixed = mistakes[0].as_object_mut().and_then(|e| e.remove("fixed"));
    mistakes.iter_mut().for_each(codes::enrich);
    let mut report = json!({"schemaVersion":1,"diagnostics":mistakes});
    if !more.is_null() {
        report["more"] = more;
    }
    if let Some(fixed) = fixed {
        report["fixed"] = fixed;
    }
    report
}

/// Makes a program one that is run again. Its parameters get the names that a
/// person types, which in the source could be those of an import. Only a build
/// does this: a native program has its rules as data and cannot.
#[allow(dead_code)]
fn repeat(rules: &mut [refinement::Rule]) {
    for rule in rules.iter_mut().filter(|rule| rule.base == words::MAIN) {
        rule.name = words::TURNS.into();
        let kinds = std::mem::take(&mut rule.fields).into_values();
        rule.fields = kinds.map(|kind| ("log".into(), kind)).collect();
        rule.text = ["command", "queue", "log", words::MAX_TIME]
            .map(Into::into)
            .to_vec();
    }
}

/// This program again, without the environment if `clear`. A process that
/// KScript starts of itself runs this release, whatever chose this one.
#[allow(dead_code)] // Not every build starts one.
pub(crate) fn this_program(clear: bool) -> std::io::Result<std::process::Command> {
    let mut command = std::process::Command::new(env::current_exe()?);
    if clear {
        command.env_clear();
    }
    command.env("KSCRIPT_USE", env!("CARGO_PKG_VERSION"));
    Ok(command)
}

#[cfg(feature = "docs")]
struct Beside(std::process::Child);

#[cfg(feature = "docs")]
impl Drop for Beside {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Takes `--with-docs` and `--docs-port N` out of the arguments of `serve`, and
/// gives the port of the docs when they were asked for.
#[cfg(feature = "docs")]
fn docs_flags(args: &mut Vec<String>) -> Result<Option<String>> {
    // What follows `--` is the program's own, whatever it looks like.
    let own = args.iter().take_while(|arg| *arg != "--").count();
    let Some(at) = args[..own].iter().position(|arg| arg == "--with-docs") else {
        return Ok(None);
    };
    args.remove(at);
    let own = own - 1;
    let Some(at) = args[..own].iter().position(|arg| arg == "--docs-port") else {
        return Ok(Some("4180".to_owned()));
    };
    if at + 1 >= own {
        return Err(usage());
    }
    args.remove(at);
    Ok(Some(args.remove(at)))
}

/// Starts the docs that `serve --with-docs` asked for.
#[cfg(feature = "docs")]
fn docs_beside(args: &mut Vec<String>) -> Result<Option<Beside>> {
    let Some(port) = docs_flags(args)? else {
        return Ok(None);
    };
    // The docs hold one end of a pipe and end when it closes, so they also
    // end when this process is killed.
    let child = this_program(false)
        .and_then(|mut command| {
            command
                .args(["docs", "--port", &port])
                .env(docs::BESIDE, "1")
                .stdin(std::process::Stdio::piped())
                .spawn()
        })
        .map_err(|_| diagnostic("KS_DOCS_IO", "The docs could not be started"))?;
    Ok(Some(Beside(child)))
}

#[cfg(not(feature = "lsp"))]
const NO_WARNINGS: &str = "Warnings need the developer CLI. This one lists mistakes.";

/// Whether kscript.json names a `log.send` function.
#[cfg(feature = "host")]
fn sends(modules: &[modules::Module]) -> bool {
    let chosen = modules::environment::chosen();
    let chosen = chosen.as_ref().map(|(name, _)| name.as_str());
    modules[0].log_send(chosen).is_some()
}

/// Whether the program has the function, which its first instructions call.
#[cfg(feature = "host")]
fn calls_log_send(program: &vm::Program) -> bool {
    let mut ops = program.bodies.iter().flat_map(|body| &body.ops);
    ops.any(|op| matches!(op, vm::Op::Host(name) if &*program.strings[*name] == "hostSinkLine"))
}

/// Starts the thread that gives the function of `log.send` its lines.
#[cfg(feature = "host")]
fn log_sink(program: &vm::Program) {
    if !calls_log_send(program) {
        return;
    }
    let vm::Program {
        bodies,
        strings,
        slots,
        rules,
        places,
        ahead,
        ..
    } = program;
    let (bodies, slots, rules) = (bodies.clone(), slots.clone(), rules.clone());
    let (places, ahead) = (places.clone(), ahead.clone());
    // Each thread has texts of its own.
    let literals: Vec<String> = strings.iter().map(|s| s.to_string()).collect();
    system::sink(move || {
        let program = vm::Program {
            bodies,
            slots,
            rules,
            places,
            strings: literals.iter().map(|s| s.as_str().into()).collect(),
            ahead,
        };
        move || {
            program
                .run()
                .map(|_| ())
                .map_err(|fault| fault.code.to_string())
        }
    });
}

fn main() -> ExitCode {
    runtime::watch_crashes();
    // Before anything reads the words: they are those of another program.
    #[cfg(all(feature = "testing", feature = "host"))]
    if let Some(folder) = env::var_os(test_runner::guard::GUARD) {
        test_runner::guard::watch_over(folder);
    }
    let mut human = env::args_os()
        .next_back()
        .is_none_or(|last| last != "--json")
        && terminal::interactive(&[]);
    let args = words::typed();
    #[cfg(all(feature = "host", feature = "ide"))]
    let args = args.map(|mut args| {
        if args.first().is_some_and(|arg| arg == versions::GET) {
            args.remove(0);
        }
        modules::take_at_once(&mut args);
        args
    });
    // Only before the command: later words belong to it or to the program.
    let args = args.map(|mut args| {
        if let Some(ansi @ ("--ansi" | "--no-ansi")) = args.first().map(String::as_str) {
            terminal::choose(ansi == "--ansi");
            args.remove(0);
        }
        args
    });
    let run = || {
        #[cfg(all(feature = "host", feature = "ide"))]
        let args = args.map(modules::shell::from_command_line);
        #[cfg(all(feature = "host", feature = "ide"))]
        let args = match args {
            Ok(mut args) => {
                dev_run::end_with_starter();
                if let Some(ran) = dev_run::switches(&mut args)? {
                    return Ok(ran);
                }
                Ok(args)
            }
            other => other,
        };
        #[cfg(feature = "debug")]
        let args = match args {
            Ok(mut args) => {
                timings::switches(&mut args)?;
                Ok(args)
            }
            other => other,
        };
        let args = args.and_then(script_words).map_err(misfit);
        #[cfg(all(feature = "host", feature = "ide"))]
        let _round = env::var_os(schedule::ROUND)
            .is_some()
            .then(runtime::bounded);
        args.and_then(|args| {
            human = terminal::interactive(&args);
            dispatch(args)
        })
    };
    // Another release of KScript takes over before this one reads anything.
    #[cfg(all(feature = "host", feature = "ide"))]
    let result = versions::switch().and_then(|ran| ran.map_or_else(run, Ok));
    #[cfg(not(all(feature = "host", feature = "ide")))]
    let result = run();
    runtime::at_end();
    runtime::remove_scratch();
    let stopped = meter::tidy::came().then(|| ExitCode::from(meter::tidy::STATUS as u8));
    match result {
        Ok(status) => stopped.unwrap_or(status),
        // Where a person or a script reads the output, Ctrl+C says no more.
        Err(_) if stopped.is_some() && (human || runtime::printed()) => {
            ExitCode::from(meter::tidy::STATUS as u8)
        }
        Err(error) => {
            let status = match error["code"].as_str() {
                // `update --check` could not check.
                Some("KS_INPUT" | "KS_USAGE" | "KS_UPDATE_CHECK") => 2,
                #[cfg(all(feature = "host", feature = "ide"))]
                Some("KS_STEP_LIMIT") if env::var_os(schedule::ROUND).is_some() => {
                    schedule::RAN_OUT
                }
                // The same for a task that had no time left.
                #[cfg(all(feature = "host", feature = "ide"))]
                Some("KS_TIMEOUT")
                    if env::var_os(schedule::ROUND).is_some() && runtime::tasked(false) =>
                {
                    schedule::RAN_OUT
                }
                // A limit, or a check that was not done at all, is no mistake of
                // the source.
                Some(
                    "KS_MEMORY"
                    | "KS_STEP_LIMIT"
                    | "KS_TIMEOUT"
                    | "KS_TOOL_ENVIRONMENT"
                    | "KS_FIX_UNAVAILABLE"
                    | "KS_LINT_UNAVAILABLE"
                    | "KS_JOBS_NOW",
                ) => 3,
                _ => found_status(),
            };
            let report = report(error);
            if human {
                terminal::diagnostics(&report);
            } else {
                // Whoever read the output may be gone, which can be the error.
                let line = format!("{report}\n");
                // What a program printed is not cut short by a document.
                let _ = if runtime::printed() {
                    std::io::Write::write_all(&mut std::io::stderr(), line.as_bytes())
                } else {
                    std::io::Write::write_all(&mut std::io::stdout(), line.as_bytes())
                };
            }
            stopped.unwrap_or(ExitCode::from(status))
        }
    }
}

#[cfg(all(test, feature = "docs"))]
mod docs_flags_tests {
    #[test]
    fn what_follows_the_separator_stays_with_the_program() {
        let found = |given: &str| {
            let mut args: Vec<String> = given.split(' ').map(str::to_owned).collect();
            let port = super::docs_flags(&mut args).map_err(|_| ());
            (port, args.join(" "))
        };
        let port = |port: &str| Ok(Some(port.to_owned()));
        assert_eq!(
            found("a --with-docs --docs-port 9 b"),
            (port("9"), "a b".into())
        );
        let kept = "a -- --docs-port 7 --with-docs";
        assert_eq!(found(kept), (Ok(None), kept.into()));
        let own = "--with-docs a -- --docs-port 7";
        assert_eq!(found(own), (port("4180"), "a -- --docs-port 7".into()));
        let both = "--with-docs --docs-port 9 -- x";
        assert_eq!(found(both), (port("9"), "-- x".into()));
        // The separator is no port.
        assert_eq!(found("--with-docs --docs-port -- 7").0, Err(()));
    }
}
