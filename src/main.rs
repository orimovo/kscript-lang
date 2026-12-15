mod backend;
mod compiler;
mod editor;
mod email;
mod frontend;
mod gc;
mod host;
mod mcp;
mod modules;
mod native;
mod refinement;
mod runtime;
mod syntax;
mod values;
mod vm;

use frontend::catalog;
use serde_json::{Value, json};
use std::{env, fs, path::Path, process::ExitCode};

#[cfg(feature = "stats_alloc")]
#[global_allocator]
static HEAP: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;

const COMMANDS: &[&str] = &[
    "context",
    "describe",
    "mcp",
    "check",
    "explain",
    "fmt",
    "complete",
    "run",
    "emit-rust",
    "build",
    "bench",
    "tree",
    "lock",
    "new",
    "bytecode",
];
type Result<T> = std::result::Result<T, Value>;
fn usage() -> Value {
    json!({"code":"KS_USAGE","commands":COMMANDS,"message":"Expected a command and source file. build FILE --out PATH, complete FILE BYTE_OFFSET, tree FILE [--why PACKAGE] [--locked], run FILE [--gc-stats] [--locked] or run FILE --read DIR --write DIR [--timeout-ms N] [--audit]."})
}

fn command(args: &[String]) -> Result<Value> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err(usage());
    };
    let [_, file, extra @ ..] = args else {
        return match action {
            "context" => Ok(
                json!({"version":env!("CARGO_PKG_VERSION"),"schemaVersion":1,"offsets":"zero-based UTF-8 bytes, end exclusive","commands":COMMANDS,"catalog":catalog()}),
            ),
            "describe" => Ok(catalog()),
            _ => Err(usage()),
        };
    };
    if !COMMANDS.contains(&action) {
        return Err(usage());
    }
    if action == "new"
        && file == "--lib"
        && let [name, directory] = extra
    {
        return modules::new_library(name, Path::new(directory));
    }
    let path = Path::new(file);
    if action == "complete" {
        let [offset] = extra else { return Err(usage()) };
        return editor::complete(path, &read(path)?, offset.parse().map_err(|_| usage())?);
    }
    if action == "fmt" && extra.is_empty() {
        let source = read(path)?;
        return Ok(json!({"formatted":syntax::format(&source)?}));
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
        return modules::why(&modules::load(path)?, package);
    }
    if action != "run" && action != "build" && !extra.is_empty() {
        return Err(usage());
    }
    let modules = modules::load(path)?;
    if action == "lock" {
        if locked {
            return Err(usage());
        }
        compiler::compile(&modules)?;
        return modules::lock(&modules, true, false);
    }
    modules::lock(&modules, false, locked)?;
    let module_info = || {
        modules
            .iter()
            .enumerate()
            .map(|(i, m)| json!({"id":i,"file":m.path,"imports":m.imports}))
            .collect::<Vec<_>>()
    };
    if action == "tree" {
        return Ok(json!({"modules":module_info()}));
    }
    // Isolate the existing host-call experiment. It is never available in imported code.
    if modules[0].stmts.len() == 1
        && let syntax::S::Expr(e) = &modules[0].stmts[0].kind
        && (matches!(&e.kind,syntax::E::Method(v,name,_) if matches!(&v.kind,syntax::E::Name(n) if n=="folder") && name=="copy")
            || matches!(&e.kind,syntax::E::Call(v,_) if matches!(&v.kind,syntax::E::Name(n) if n=="change")))
    {
        let call = frontend::parse(&modules[0].source)?;
        return match action {
            "check" => Ok(json!({"diagnostics":[]})),
            "explain" => Ok(call.explain()),
            "run" => backend::run(&call.lower()?.bytecode(), extra)
                .map(|files| json!({"files":files}))
                .map_err(|code| json!({"code":code})),
            "build" | "emit-rust" => emit(action, extra, call.lower()?.rust_source()),
            _ => Err(usage()),
        };
    }
    let compiled = compiler::compile(&modules)?;
    let run = || {
        compiled
            .program
            .run()
            .map_err(|fault| compiled.diagnostic(fault))
    };
    match action {
        "bytecode" => Ok(compiled.disassemble()),
        "run" if extra == ["--gc-stats"] => {
            let (result, stats) = gc::measure(run);
            let gc = json!({
                "strategy":"referenceCounting",
                "created":stats.created, "reclaimed":stats.reclaimed,
                "peakLive":stats.peak_live, "live":stats.live()
            });
            match result {
                Ok(text) => {
                    Ok(json!({"output":text.strip_suffix('\n').unwrap_or_default(),"gc":gc}))
                }
                Err(mut error) => {
                    error["gc"] = gc;
                    Err(error)
                }
            }
        }
        "run" if extra.is_empty() => {
            Ok(json!({"output":run()?.strip_suffix('\n').unwrap_or_default()}))
        }
        "check" => Ok(json!({"diagnostics":[]})),
        "explain" | "describe" => Ok(
            json!({"modules":module_info(),"functions":compiled.symbols,"types":compiled.types,"instructions":compiled.program.bodies.iter().map(|b|b.ops.len()).sum::<usize>()}),
        ),
        "build" | "emit-rust" => emit(action, extra, native::emit(&compiled.program)?),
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
                samples.push(t.elapsed().as_nanos());
                if output != expected {
                    return Err(json!({"code":"KS_NONDETERMINISTIC"}));
                }
            }
            samples.sort_unstable();
            Ok(
                json!({"heap":heap,"medianNs":samples[4],"samplesNs":samples,"output":expected,"modules":modules.len()}),
            )
        }
        _ => Err(usage()),
    }
}
fn emit(action: &str, args: &[String], source: String) -> Result<Value> {
    if action == "emit-rust" {
        return Ok(json!({"source":source}));
    }
    let [flag, out] = args else {
        return Err(usage());
    };
    if flag != "--out" {
        return Err(usage());
    }
    backend::build(&source, Path::new(out))
        .map_err(|message| json!({"code":"KS_BUILD","message":message}))?;
    Ok(json!({"executable":out}))
}

fn read(file: &Path) -> Result<String> {
    use std::io::Read;
    let mut text = String::new();
    fs::File::open(file)
        .and_then(|f| f.take(4 * 1024 * 1024 + 1).read_to_string(&mut text))
        .map_err(|_| json!({"code":"KS_INPUT","message":"Cannot read UTF-8 source"}))?;
    if text.len() > 4 * 1024 * 1024 {
        return Err(json!({"code":"KS_LIMIT"}));
    }
    Ok(text)
}
fn main() -> ExitCode {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if args.last().is_some_and(|s| s == "--json") {
        args.pop();
    }
    if args == ["mcp"] {
        return if mcp::serve(std::io::stdin().lock(), std::io::stdout().lock()).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    match command(&args) {
        Ok(data) => {
            println!("{}", json!({"schemaVersion":1,"result":data}));
            ExitCode::SUCCESS
        }
        Err(error) => {
            let status = if matches!(error["code"].as_str(), Some("KS_INPUT" | "KS_USAGE")) {
                2
            } else {
                3
            };
            println!("{}", json!({"schemaVersion":1,"diagnostics":[error]}));
            ExitCode::from(status)
        }
    }
}
