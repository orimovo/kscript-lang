#![forbid(unsafe_code)]
#![allow(dead_code)]
// The publisher produces separate pure and host-enabled runtimes. Neither
// accepts external instruction files. Host permissions are always explicit.
#[cfg(feature = "host")]
mod ahead;
#[cfg(feature = "host")]
mod app_folders;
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
mod codec;
#[cfg(feature = "host")]
mod connect;
mod currencies;
#[cfg(feature = "host")]
mod disk;
mod domain;
mod email;
#[cfg(feature = "host")]
mod failures;
mod faults;
#[cfg(feature = "host")]
mod files;
mod form;
mod gc;
mod host;
#[cfg(feature = "host")]
mod lines;
#[cfg(feature = "host")]
mod log;
mod mapped;
// The maps of values; the compiler's own two kinds stand unused here.
#[allow(dead_code)]
mod maps;
mod memory;
mod name;
#[cfg(feature = "own")]
mod own;
#[cfg(all(feature = "host", not(feature = "own")))]
#[path = "own/none.rs"]
mod own;
#[cfg(feature = "host")]
mod packed;
mod problems;
#[cfg(feature = "host")]
mod process;
#[cfg(feature = "host")]
mod proxy;
mod refinement;
mod regex;
mod room;
mod runtime;
#[cfg(feature = "host")]
mod seal;
#[cfg(feature = "host")]
mod service;
#[cfg(feature = "host")]
mod settings;
mod sha256;
mod slots;
#[cfg(feature = "host")]
mod sockets;
#[cfg(feature = "host")]
mod system;
mod title;
mod values;
mod version;
mod vm;
mod words;

mod image_codec;
use image_codec::instructions;
use kscript_meter as meter;
use name::Name;
use refinement::Rule;
use vm::{Body, Op, Program};

type Constant = Name;
/// A constant of a program as data that every thread can read.
type Stored = Name;
fn stored(constant: &Constant) -> Stored {
    *constant
}
type Names = std::collections::BTreeSet<Name>;
type Fields = std::collections::BTreeMap<Name, Name>;

#[global_allocator]
static HEAP: meter::Meter = meter::Meter;

/// The lists of locals in one piece, and where each lies in it.
#[derive(Clone, Debug, Default)]
pub struct Layouts {
    all: Vec<usize>,
    each: Vec<std::ops::Range<usize>>,
}
impl Layouts {
    fn get(&self, layout: usize) -> Option<&[usize]> {
        self.all.get(self.each.get(layout)?.clone())
    }
}
#[cfg(test)]
impl FromIterator<Vec<usize>> for Layouts {
    fn from_iter<I: IntoIterator<Item = Vec<usize>>>(lists: I) -> Self {
        let mut slots = Self::default();
        for list in lists {
            let start = slots.all.len();
            slots.all.extend(list);
            slots.each.push(start..slots.all.len());
        }
        slots
    }
}
impl std::ops::Index<usize> for Layouts {
    type Output = [usize];
    fn index(&self, layout: usize) -> &[usize] {
        &self.all[self.each[layout].clone()]
    }
}

// The text of the image, checked once, and its words. The words say how much
// text each constant takes, in the order it is written.
struct Input {
    text: &'static str,
    words: std::slice::Iter<'static, [u8; 4]>,
}
impl Input {
    fn new(bytes: &'static [u8]) -> Option<Self> {
        let (length, rest) = bytes.split_first_chunk()?;
        let (text, words) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        let (words, []) = words.as_chunks() else {
            return None;
        };
        Some(Self {
            text: std::str::from_utf8(text).ok()?,
            words: words.iter(),
        })
    }
    fn end(&self) -> bool {
        self.text.is_empty() && self.words.len() == 0
    }
    #[inline(always)]
    fn word(&mut self) -> Option<u32> {
        self.words.next().map(|word| u32::from_le_bytes(*word))
    }
    #[inline(always)]
    fn usize(&mut self) -> Option<usize> {
        self.word().map(|n| n as usize)
    }
    #[inline(always)]
    fn bool(&mut self) -> Option<bool> {
        match self.word()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn i64(&mut self) -> Option<i64> {
        let low = u64::from(self.word()?);
        Some((u64::from(self.word()?) << 32 | low).cast_signed())
    }
    fn f64(&mut self) -> Option<f64> {
        self.i64().map(|n| f64::from_bits(n.cast_unsigned()))
    }
    fn bound(&mut self) -> Option<Option<i64>> {
        if self.bool()? {
            Some(Some(self.i64()?))
        } else {
            Some(None)
        }
    }
    #[inline(always)]
    fn text(&mut self) -> Option<&'static str> {
        let length = self.usize()?;
        let (head, tail) = self.text.split_at_checked(length)?;
        self.text = tail;
        Some(head)
    }
    fn name(&mut self) -> Option<Name> {
        self.text().map(Name::from)
    }
    #[inline(always)]
    fn list<T>(&mut self, f: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.usize()?;
        // Every item takes a word at least.
        if n > self.words.len() {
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
    fn layouts(&mut self) -> Option<Layouts> {
        let (count, total) = (self.usize()?, self.usize()?);
        // Each list takes a word for its length and one for each item.
        if count.checked_add(total)? > self.words.len() {
            return None;
        }
        let mut slots = Layouts {
            all: Vec::with_capacity(total),
            each: Vec::with_capacity(count),
        };
        for _ in 0..count {
            let start = slots.all.len();
            for _ in 0..self.usize()? {
                slots.all.push(self.usize()?);
            }
            slots.each.push(start..slots.all.len());
        }
        (slots.all.len() == total).then_some(slots)
    }
    #[inline(always)]
    fn op(&mut self) -> Option<Op> {
        let word = self.word()?;
        let mut index = (word >> 8) as usize;
        macro_rules! operand {
            (at) => {
                std::mem::take(&mut index).try_into().ok()?
            };
            (usize) => {
                self.word()?.try_into().ok()?
            };
            ($kind:ident) => {
                self.$kind()?
            };
        }
        macro_rules! read_ops {
            ($($tag:literal $op:ident $(($($arg:ident:$kind:ident),+))?),*) => {
                match word as u8 {
                    $($tag => Op::$op $(($(operand!($kind)),+))?,)*
                    #[cfg(feature="host")]
                    40 => Op::Host(operand!(at)),
                    _ => return None,
                }
            }
        }
        let op = instructions!(read_ops);
        // Only an instruction that has an index may bring one.
        (index == 0).then_some(op)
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
        let strings = self.list(Self::name)?;
        let slots = self.layouts()?;
        let seen = u8::try_from(self.usize()?).ok()?;
        #[cfg(not(feature = "host"))]
        let _ = seen;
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
                    Some(std::sync::Arc::new(regex::parse(r.text()?)?))
                } else {
                    None
                },
                numbers: r.list(Self::i64)?,
                text: r.list(Self::name)?,
                variants: r.list(Self::name)?,
                fields: values::ordered(r.list(|r| Some((r.name()?, r.name()?)))?),
                optional: r.list(Self::name)?.into_iter().collect(),
                name: r.name()?,
                hidden: r.bool()?,
                shape: u32::try_from(r.usize()?).ok()?,
                checks: Some(r.list(Self::name)?).filter(|terms| image_codec::checks(terms))?,
                hooks: r.list(|r| {
                    let (tidy, reads) = (r.bool()?, r.name()?);
                    let body = r.usize()?;
                    Some(refinement::Hook {
                        tidy,
                        reads: Some(reads).filter(|field| !field.is_empty()),
                        body,
                        run: None,
                    })
                })?,
            })
        })?;
        let places = self.text()?;
        // A mapping flag needs a string base and normalised rule values. A
        // pattern is also a setting of an email or a uuid.
        let mapped = rules.iter().all(|r: &Rule| {
            let set = r.fold == 0 && matches!(r.base, "email" | "uuid");
            r.fold == 0 && r.pattern.is_none()
                || set
                || r.base == "string" && r.text.iter().all(|t| refinement::fold(r.fold, t) == **t)
        });
        (mapped && self.end() && !bodies.is_empty()).then(|| {
            let mut program = Program {
                bodies,
                strings,
                slots,
                rules,
                places: places.into(),
                #[cfg(feature = "host")]
                ahead: crate::vm::Ahead(None, seen),
            };
            program.link_checks();
            program
        })
    }
}

fn check_deadline() -> Result<(), &'static str> {
    #[cfg(feature = "host")]
    system::check_deadline()?;
    Ok(())
}

pub fn start(bytes: &'static [u8], files: &'static [u8]) {
    #[cfg(feature = "host")]
    system::carry(files);
    #[cfg(not(feature = "host"))]
    let _ = files;
    let program = shared(bytes);
    #[cfg(feature = "host")]
    site_help(program);
    let options = words::begin::<{ words::ANYTHING }>(&program.rules, cfg!(feature = "host"));
    // A site ends at once: it has no one run to tidy up after.
    if program.finishes() && !options.iter().any(|option| option == "--serve") {
        meter::tidy::watch();
    }
    #[cfg(not(feature = "host"))]
    launch(&options, &program.places, || {
        memory::arguments(&options).map_err(|code| fault(code.into(), 0))?;
        program.run()
    });
    #[cfg(feature = "host")]
    {
        if let Err(code) = system::configure(&options) {
            runtime::refuse(true, 3, format_args!("{code}"))
        }
        failures::watch(&*program.places, &program.rules);
        system::at_start(program.ahead.1);
        if calls_log_send(program) {
            system::sink(move || {
                move || {
                    program
                        .run()
                        .map(|_| ())
                        .map_err(|fault| fault.code.to_string())
                }
            });
        }
        let worker = words::Worker {
            watch: || {
                // A signal to the whole group would end the provider too.
                service::APART.store(true, std::sync::atomic::Ordering::Relaxed);
                meter::stop::watch();
            },
            stopped: meter::stop::asked,
            code: |fault: &vm::Fault| &fault.code,
            say: |fault| say(fault, &program.places),
        };
        launch(&options, &program.places, || {
            words::turns(&program.rules, worker, || {
                system::renew();
                system::run(|| program.run(), || || program.run(), |fault| &fault.code)
            })
        });
    }
}

/// Whether the program asks for a line of `log.send`.
#[cfg(feature = "host")]
fn calls_log_send(program: &Program) -> bool {
    let mut ops = program.bodies.iter().flat_map(|body| &body.ops);
    ops.any(|op| matches!(op, Op::Host(name) if &*program.strings[*name] == "hostSinkLine"))
}

/// A site started without a word, or with `--help`, says what it needs.
#[cfg(feature = "host")]
fn site_help(program: &Program) {
    let mut words = std::env::args_os().skip(1);
    let first = words.next();
    let help = first.as_ref().is_some_and(|word| word == "--help") && words.next().is_none();
    let listens = program
        .bodies
        .iter()
        .flat_map(|body| &body.ops)
        .any(|op| matches!(op, Op::Host(name) if &*program.strings[*name] == "hostReceive"));
    if !listens || first.is_some() && !help {
        return;
    }
    let text = "This program is a site. Start it with --serve, for 127.0.0.1:8080, or with \
                --serve --listen 127.0.0.1:PORT.\nEach flag is a right that you give it: \
                --read DIR, --write DIR, --edit DIR, --read-env NAME, --connect IP:PORT, \
                --service PATH, --exec NAME=PATH.";
    if help {
        println!("{text}");
        std::process::exit(0)
    }
    eprintln!("{text}");
    std::process::exit(3)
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

fn decoded(bytes: &'static [u8]) -> Program {
    Input::new(bytes)
        .and_then(Input::program)
        .unwrap_or_else(|| invalid())
}

// The one copy that every worker runs, the helper threads that read ahead for
// their blocks, and the functions of its types. It is complete and checked
// before any of them starts.
static PROGRAM: std::sync::OnceLock<Program> = std::sync::OnceLock::new();

fn shared(bytes: &'static [u8]) -> &'static Program {
    PROGRAM.get_or_init(|| {
        #[allow(unused_mut)]
        let mut program = decoded(bytes);
        #[cfg(feature = "host")]
        {
            program.ahead.0 = Some(std::sync::Arc::new(|body, pc, locals| {
                if let Some(program) = PROGRAM.get() {
                    program.run_entry(body, pc, locals);
                }
            }));
        }
        program
    })
}

/// The program that a type runs its functions in.
type Held = &'static Program;
type Vetted = ();
fn held(_: &Program) -> Option<Held> {
    PROGRAM.get()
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
    fn next(input: &mut Input) -> Option<Val> {
        Some(match input.word()? {
            0 => Val::Int(input.i64()?),
            1 => Val::Float(input.f64()?),
            2 => Val::Bool(input.bool()?),
            3 => Val::Null,
            4 => Val::Str(Text::literal(input.text()?)),
            5 => Val::Handle(Text::literal(input.text()?)),
            _ => return None,
        })
    }
    let mut input = Input::new(bytes).unwrap_or_else(|| invalid());
    // All of them are read before the first is printed.
    let mut values = Vec::new();
    while !input.end() {
        values.push(next(&mut input).unwrap_or_else(|| invalid()));
    }
    let options = words::begin::<{ words::NOTHING }>(&[], false);
    launch(&options, "", || {
        let mut output = runtime::Output::new();
        let end = 2 * values.len();
        for (i, value) in values.into_iter().enumerate() {
            output.echo(value).map_err(|code| fault(code, 2 * i + 1))?;
        }
        output.send().map_err(|code| fault(code, end))?;
        Ok(String::new())
    })
}

fn say(e: &vm::Fault, table: &str) {
    let mut places = vec![(e.body, e.pc)];
    places.extend(e.callers.iter().rev());
    let text =
        words::stopped::<true, true>(&e.code, e.message.as_deref(), &places, table, &e.problems);
    runtime::last(format_args!("{text}"));
}

fn launch(options: &[String], table: &str, run: impl FnOnce() -> Result<String, vm::Fault>) {
    runtime::watch_crashes();
    runtime::printing(runtime::Printing::Live);
    // Match standalone.in, including collection telemetry on failed runs.
    let result = if options.first().is_some_and(|flag| flag == "--gc-stats") {
        let (result, stats) = gc::measure(run);
        runtime::last(format_args!(
            r#"{{"gc":{{"strategy":"referenceCounting","created":{},"reclaimed":{},"peakLive":{},"live":{}}}}}"#,
            stats.created,
            stats.reclaimed,
            stats.peak_live,
            stats.live()
        ));
        result
    } else {
        run()
    };
    let code = match result {
        Ok(_) => runtime::exit_code().into(),
        Err(_) if meter::tidy::came() => meter::tidy::STATUS,
        Err(e) => {
            say(&e, table);
            3
        }
    };
    runtime::at_end();
    let code = match meter::tidy::came() {
        true => meter::tidy::STATUS,
        false => code,
    };
    runtime::remove_scratch();
    if code != 0 {
        std::process::exit(code)
    }
}
