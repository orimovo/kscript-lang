#![forbid(unsafe_code)]
#![allow(dead_code)]
// The publisher produces separate pure and host-enabled runtimes. Neither
// accepts external instruction files. Host permissions are always explicit.
#[cfg(feature = "host")]
mod ahead;
#[cfg(feature = "host")]
mod asking;
mod assign;
#[cfg(feature = "host")]
mod bodies;
/// An image holds no comparison to report: `image.rs` writes a plain one.
mod checked {
    use crate::values::Val;
    pub fn compare(left: Val, operator: &str, right: Val) -> Result<Val, String> {
        left.binary(operator, right)
    }
}
mod calendar;
mod codec;
#[cfg(feature = "host")]
mod connect;
mod currencies;
mod dates;
#[cfg(feature = "host")]
mod disk;
mod domain;
mod email;
#[cfg(feature = "host")]
mod entropy;
mod faults;
#[cfg(feature = "host")]
mod files;
mod form;
mod gc;
mod host;
#[cfg(feature = "host")]
mod log;
mod mapped;
mod memory;
#[cfg(feature = "host")]
mod packed;
mod problems;
#[cfg(feature = "host")]
mod process;
mod refinement;
mod room;
mod runtime;
#[cfg(feature = "host")]
mod service;
mod sha256;
mod slots;
#[cfg(feature = "host")]
mod sockets;
#[cfg(feature = "host")]
mod system;
mod title;
mod values;
mod version;
mod vetting;
mod vm;
mod web_address;
mod words;
#[cfg(feature = "host")]
mod zone;

mod image_codec;
use image_codec::instructions;
use kscript_meter as meter;
use refinement::Rule;
use vm::{Body, Op, Program};

#[global_allocator]
static HEAP: meter::Meter = meter::Meter;

struct Input(&'static [u8]);
impl Input {
    fn take(&mut self, len: usize) -> Option<&'static [u8]> {
        let (head, tail) = self.0.split_at_checked(len)?;
        self.0 = tail;
        Some(head)
    }
    fn usize(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }
    fn bool(&mut self) -> Option<bool> {
        match self.take(1)?[0] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn bound(&mut self) -> Option<Option<i64>> {
        if self.bool()? {
            Some(Some(self.i64()?))
        } else {
            Some(None)
        }
    }
    fn text(&mut self) -> Option<&'static str> {
        let len = self.usize()?;
        std::str::from_utf8(self.take(len)?).ok()
    }
    fn list<T>(&mut self, f: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.usize()?;
        if n > self.0.len() {
            return None;
        }
        // An iterator that can fail has no size, so collecting would leave each
        // list with room for up to as much again. The program stays for good.
        let mut list = Vec::with_capacity(n);
        for _ in 0..n {
            list.push(f(self)?);
        }
        Some(list)
    }
    fn op(&mut self) -> Option<Op> {
        macro_rules! read_ops {
            ($($tag:literal $op:ident $(($($arg:ident:$kind:ident),+))?),*) => {
                match self.take(1)?[0] {
                    $($tag => Some(Op::$op $(($(self.$kind()?),+))?),)*
                    #[cfg(feature="host")]
                    40=>Some(Op::Host(self.usize()?)),
                    _ => None,
                }
            }
        }
        instructions!(read_ops)
    }
    fn program(mut self) -> Option<Program> {
        let bodies = self.list(|r| {
            Some(Body {
                slots: r.usize()?,
                ops: r.list(Self::op)?,
                #[cfg(any(feature = "host", feature = "parallel-exec"))]
                joins: Default::default(),
            })
        })?;
        let strings = self.list(|r| Some(r.text()?.into()))?;
        let slots = self.list(|r| r.list(Self::usize))?;
        let rules = self.list(|r| {
            let base = r.text()?;
            Some(Rule {
                base,
                min: r.bound()?,
                max: r.bound()?,
                one_of: r.bool()?,
                fold: u8::try_from(r.usize()?)
                    .ok()
                    .filter(|f| f & 6 != 6 && *f < 8)?,
                pattern: if r.bool()? {
                    Some(Box::new(refinement::Pat::new(r.text()?).ok()?))
                } else {
                    None
                },
                numbers: r.list(Self::i64)?,
                text: r.list(|r| Some(r.text()?.to_owned()))?,
                variants: r.list(|r| Some(r.text()?.to_owned()))?,
                fields: r
                    .list(|r| Some((r.text()?.to_owned(), r.text()?.to_owned())))?
                    .into_iter()
                    .collect(),
                optional: r
                    .list(|r| Some(r.text()?.to_owned()))?
                    .into_iter()
                    .collect(),
                name: r.text()?.to_owned(),
                hidden: r.bool()?,
                checks: Some(r.list(|r| Some(r.text()?.to_owned()))?)
                    .filter(|terms| image_codec::checks(base, bodies.len(), terms))?,
            })
        })?;
        let places = self.text()?;
        // A mapping flag needs a string base and normalised rule values.
        let mapped = rules.iter().all(|r: &Rule| {
            r.fold == 0 && r.pattern.is_none()
                || r.base == "string" && r.text.iter().all(|t| refinement::fold(r.fold, t) == *t)
        });
        (mapped && self.0.is_empty() && !bodies.is_empty()).then_some(Program {
            bodies,
            strings,
            slots,
            rules,
            places: places.into(),
            #[cfg(feature = "host")]
            ahead: Default::default(),
            vetted: Default::default(),
        })
    }
}

pub fn start(bytes: &'static [u8]) {
    #[cfg(not(feature = "host"))]
    let program = Input(bytes).program().unwrap_or_else(|| invalid());
    #[cfg(feature = "host")]
    let program = lent(bytes);
    let options = words::begin::<{ words::ANYTHING }>(&program.rules);
    #[cfg(not(feature = "host"))]
    launch(&options, &program.places, || {
        memory::arguments(&options).map_err(|code| fault(code.into(), 0))?;
        program.run()
    });
    #[cfg(feature = "host")]
    {
        if let Err(code) = system::configure(&options) {
            eprintln!("{code}");
            std::process::exit(3);
        }
        launch(&options, &program.places, || {
            system::run(
                || program.run(),
                || {
                    let local = lent(bytes);
                    move || local.run()
                },
                |fault| &fault.code,
            )
        });
    }
}

fn fault(code: String, pc: usize) -> vm::Fault {
    vm::Fault {
        code,
        body: 0,
        pc,
        callers: Vec::new(),
        message: None,
        problems: Default::default(),
    }
}

// A program whose blocks helper threads can read ahead for. Each decodes its
// own copy, once.
#[cfg(feature = "host")]
fn lent(bytes: &'static [u8]) -> Program {
    use std::{cell::OnceCell, sync::Arc};
    thread_local! {
        static OWN: OnceCell<Option<Program>> = const { OnceCell::new() };
    }
    let mut program = Input(bytes).program().unwrap_or_else(|| invalid());
    program.ahead.0 = Some(Arc::new(move |body, pc, locals| {
        OWN.with(|own| {
            if let Some(program) = own.get_or_init(|| Input(bytes).program()) {
                program.run_entry(body, pc, locals);
            }
        });
    }));
    program
}

pub fn copy(bytes: &[u8]) {
    let recursive = match bytes {
        [0] => false,
        [1] => true,
        _ => invalid(),
    };
    match host::execute(recursive, &std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(files) => println!("{files}"),
        Err(code) => {
            eprintln!("{code}");
            std::process::exit(3)
        }
    }
}

fn invalid() -> ! {
    eprintln!("KS_IMAGE");
    std::process::exit(3)
}

// A program of primitive literal outputs needs no frames or value stack.
// The compiler proves the full instruction and depth bound before selecting it.
pub fn print_scalars(bytes: &'static [u8]) {
    use values::{Text, Val};
    let mut input = Input(bytes);
    let options = words::begin::<{ words::NOTHING }>(&[]);
    launch(&options, "", || {
        let mut output = runtime::Output::new();
        let mut i = 0;
        while !input.0.is_empty() {
            let value = match input.take(1).unwrap()[0] {
                0 => Val::Int(input.i64().unwrap()),
                1 => Val::Float(input.f64().unwrap()),
                2 => Val::Bool(input.bool().unwrap()),
                3 => Val::Null,
                4 => Val::Str(Text::literal(input.text().unwrap())),
                5 => Val::Handle(Text::literal(input.text().unwrap())),
                _ => invalid(),
            };
            output.echo(value).map_err(|code| fault(code, 2 * i + 1))?;
            i += 1;
        }
        output.send().map_err(|code| fault(code, 2 * i))?;
        Ok(String::new())
    })
}

fn launch(options: &[String], table: &str, run: impl FnOnce() -> Result<String, vm::Fault>) {
    runtime::printing(runtime::Printing::Live);
    // Match standalone.in, including collection telemetry on failed runs.
    let result = if options.first().is_some_and(|flag| flag == "--gc-stats") {
        let (result, stats) = gc::measure(run);
        eprintln!(
            r#"{{"gc":{{"strategy":"referenceCounting","created":{},"reclaimed":{},"peakLive":{},"live":{}}}}}"#,
            stats.created,
            stats.reclaimed,
            stats.peak_live,
            stats.live()
        );
        result
    } else {
        run()
    };
    let code = match result {
        Ok(_) => runtime::exit_code().into(),
        Err(e) => {
            let mut places = vec![(e.body, e.pc)];
            places.extend(e.callers.iter().rev());
            let text = words::stopped(&e.code, e.message.as_deref(), &places, table, &e.problems);
            eprintln!("{text}");
            3
        }
    };
    if code != 0 {
        std::process::exit(code)
    }
}
