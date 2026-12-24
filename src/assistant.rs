//! `kscript mcp`: the host of the assistant server. The kscript/mcp library
//! speaks the protocol and ranks. It returns `{reply}` or `{asks: [...]}`,
//! and the host does what is asked from the fixed list below, then calls it
//! again with the answers. Only data crosses, so no package can add an ask.
mod http;
mod library;
mod sandbox;

use crate::{Result, catalogue::Catalogue, diagnostic, embedded::Handler, failure, modules};
use crate::{stdio, values::Val};
use serde_json::{Value, json};
use std::{env, path::Path, process::ExitCode};

const PORT: u16 = 4181;
/// Docs asks can depend on each other: a search, then a page.
const ROUNDS: usize = 4;
const ASKS: usize = 64;

/// What to do next with a request.
pub(super) enum Step {
    Done(Val),
    /// Asks that start a program. They may run beside other requests.
    Work(Vec<Value>),
}

pub(super) struct Server {
    handler: Handler,
    context: Val,
    library: library::Library,
}

/// An error for a request that the library could not answer. A batch gets one for each.
fn internal(request: Option<&Val>) -> Val {
    let error = |id: Value| {
        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Internal error"}})
    };
    let one = |request: &Val| match request {
        Val::Map(fields) => fields
            .get("id")
            .map(|id| error(stdio::to_json(id).unwrap_or(Value::Null))),
        _ => Some(error(Value::Null)),
    };
    let reply = match request {
        Some(Val::List(items)) => {
            let all = items.iter().filter_map(one).collect::<Vec<_>>();
            (!all.is_empty()).then(|| json!(all))
        }
        Some(request) => one(request),
        None => Some(error(Value::Null)),
    };
    reply.map_or(Val::Null, |r| stdio::from_json(r).unwrap_or(Val::Null))
}

impl Server {
    fn start(catalogue: &'static Catalogue, project: bool) -> Result<Self> {
        let handler = Handler::compile(catalogue.package("kscript/mcp")?.1, "reply")
            .map_err(|code| failure(&code))?;
        let library = library::Library::new(catalogue);
        let context = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "catalog": crate::catalog().to_string(),
            "pages": library.pages()?,
            "make": crate::make::run(&[])?["templates"],
            "project": project,
        });
        let context = stdio::from_json(context).map_err(|code| failure(&code))?;
        let server = Self {
            handler,
            context,
            library,
        };
        // An older library takes other arguments. Say so now, not per request.
        let ping = json!({"jsonrpc":"2.0","id":0,"method":"ping"});
        match server.ask(Some(&ping), &[]) {
            Ok(Step::Done(Val::Map(_))) => Ok(server),
            _ => Err(diagnostic(
                "KS_CATALOG",
                "This CLI needs a newer kscript/mcp. Run kscript update",
            )),
        }
    }

    fn ask(&self, request: Option<&Value>, answers: &[Value]) -> std::result::Result<Step, String> {
        let request = request.map(|r| stdio::from_json(r.clone())).transpose()?;
        self.step(request.as_ref(), &mut answers.to_vec())
    }

    /// Calls the library until it replies or asks for a program to run. It
    /// keeps the docs answers it added, so the caller can go on from there.
    fn step(
        &self,
        request: Option<&Val>,
        answers: &mut Vec<Value>,
    ) -> std::result::Result<Step, String> {
        for _ in 0..ROUNDS {
            let result = self.handler.call(vec![
                request.cloned().unwrap_or(Val::Null),
                Val::Bool(request.is_none()),
                self.context.clone(),
                stdio::from_json(json!(answers))?,
            ])?;
            let Val::Map(fields) = result else {
                return Ok(Step::Done(Val::Null));
            };
            let Some(asks) = fields.get("asks") else {
                return Ok(Step::Done(
                    fields.get("reply").cloned().unwrap_or(Val::Null),
                ));
            };
            let Value::Array(asks) = stdio::to_json(asks)? else {
                return Err("KS_TYPE".into());
            };
            if asks.is_empty() || asks.len() + answers.len() > ASKS {
                return Err("KS_LIMIT".into());
            }
            let (work, docs): (Vec<_>, Vec<_>) = asks
                .into_iter()
                .partition(|ask| matches!(ask["op"].as_str(), Some("check" | "format" | "run")));
            for ask in docs {
                let value = self.library.answer(&ask);
                answers.push(answered(ask, value));
            }
            if !work.is_empty() {
                return Ok(Step::Work(work));
            }
        }
        Err("KS_LIMIT".into())
    }

    /// A reply that cannot be sent becomes an error, so it never ends the session.
    fn settle(
        &self,
        request: Option<&Val>,
        step: std::result::Result<Step, String>,
    ) -> Step {
        let fits = |v: &Val| {
            stdio::to_json(v).is_ok_and(|v| v.to_string().len() < crate::values::MAX_BYTES)
        };
        match step {
            Ok(Step::Done(reply)) if !fits(&reply) => Step::Done(internal(request)),
            Ok(step) => step,
            Err(_) => Step::Done(internal(request)),
        }
    }

    fn reply(&self, catalogue: &Catalogue, project: bool, request: Option<Val>) -> Val {
        let mut answers = Vec::new();
        for _ in 0..ROUNDS {
            let step = self.step(request.as_ref(), &mut answers);
            match self.settle(request.as_ref(), step) {
                Step::Done(reply) => return reply,
                Step::Work(asks) => {
                    for ask in asks {
                        let value = sandbox::perform(catalogue, project, &ask);
                        answers.push(answered(ask, value));
                    }
                }
            }
        }
        internal(request.as_ref())
    }
}

pub(super) fn answered(ask: Value, result: Result<Value>) -> Value {
    // The library must be able to hold it, and to answer with it.
    let result = match result {
        Ok(value) if value.to_string().len() > crate::values::MAX_BYTES / 2 => {
            Err(failure("KS_LIMIT"))
        }
        result => result,
    };
    match result {
        Ok(value) => json!({"ask":ask,"value":value}),
        Err(mut error) => {
            crate::codes::enrich(&mut error);
            json!({"ask":ask,"error":error})
        }
    }
}

/// `--http`, `--port N` and `--dir FOLDER`, each once.
fn options(args: &[String]) -> Result<Option<u16>> {
    let (mut http, mut port, mut dir) = (false, None, None);
    let mut rest = args.iter().map(String::as_str);
    while let Some(flag) = rest.next() {
        match flag {
            "--http" if !http => http = true,
            "--port" if port.is_none() => {
                let value = rest.next().and_then(|v| v.parse::<u16>().ok());
                port = Some(value.ok_or_else(crate::usage)?);
            }
            "--dir" if dir.is_none() => dir = Some(rest.next().ok_or_else(crate::usage)?),
            _ => return Err(crate::usage()),
        }
    }
    if port.is_some() && !http {
        return Err(crate::usage());
    }
    if let Some(dir) = dir {
        // `components` drops a trailing separator, which would follow a link.
        let path: std::path::PathBuf = Path::new(dir).components().collect();
        let folder = modules::regular(&path).is_ok_and(|meta| meta.is_dir());
        if !folder || env::set_current_dir(&path).is_err() {
            return Err(diagnostic("KS_USAGE", "--dir needs a folder that is no link"));
        }
    }
    Ok(http.then_some(port.unwrap_or(PORT)))
}

pub(crate) fn run(args: &[String]) -> Result<ExitCode> {
    // The server starts itself this way to check or format code.
    if args == [sandbox::WORK] {
        return sandbox::work();
    }
    let http = options(args)?;
    modules::require_mcp(&crate::tool_root()?)?;
    let project = modules::has_manifest(Path::new("."))?;
    let catalogue: &'static Catalogue = Box::leak(Box::new(Catalogue::load()?));
    let server = Server::start(catalogue, project)?;
    if let Some(port) = http {
        return http::serve(&server, catalogue, project, port);
    }
    stdio::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        |request| Ok(server.reply(catalogue, project, request)),
    )
    .map_err(|_| failure("KS_MCP_IO"))?;
    Ok(ExitCode::SUCCESS)
}
