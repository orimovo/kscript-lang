// Lower the same checked operations as the VM into ordinary Rust functions.
// Branches target basic blocks. Program data is emitted only as quoted
// literals, numeric IDs and compiler-owned instructions.
use crate::maps::{BTreeSet, distinct};
use crate::vm::{Op, Program};
use std::fmt::Write;
mod scalar_text;

pub fn emit(program: &Program) -> crate::Result<String> {
    generate(program, &mut Operands::default())
}

// Only actual operands go in the link unit. Guards, unrolling decisions,
// refinements, instruction ordering and host policy stay in the image.
// Never parse or rewrite arbitrary generated Rust to discover constants.
#[derive(Default)]
struct Operands {
    separate: bool,
    ints: Vec<i64>,
    strings: Vec<usize>,
}

impl Operands {
    fn int(&mut self, n: i64) -> String {
        if !self.separate {
            return format!("{n}i64");
        }
        let slot = self.ints.len();
        self.ints.push(n);
        format!("integers[{slot}]")
    }

    fn text(&mut self, p: &Program, k: usize) -> String {
        if !self.separate {
            return format!("{:?}", p.strings[k]);
        }
        let slot = self.strings.len();
        self.strings.push(k);
        format!("strings[{slot}]")
    }

    // Discard operands produced by unsuccessful speculative lowerings.
    fn attempt<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let sizes = (self.ints.len(), self.strings.len());
        let result = f(self);
        if result.is_none() {
            self.ints.truncate(sizes.0);
            self.strings.truncate(sizes.1);
        }
        result
    }
}

pub fn split(program: &Program) -> crate::Result<(String, String)> {
    let mut operands = Operands {
        separate: true,
        ..Default::default()
    };
    let mut image = generate(program, &mut operands)?;
    let (n, m) = (operands.ints.len(), operands.strings.len());
    writeln!(
        image,
        r#"
type Numbers = &'static [i64; {n}];
type Strings = &'static [&'static str; {m}];
static INPUTS: std::sync::OnceLock<(Numbers, Strings)> = std::sync::OnceLock::new();
pub fn start(numbers: Numbers, strings: Strings) {{
    assert!(INPUTS.set((numbers,strings)).is_ok());
    main();
}}"#
    )
    .unwrap();
    let mut entry = format!(
        "#![forbid(unsafe_code)]\nfn main() {{ kscript_image::start(&{:?}, &[",
        operands.ints
    );
    for k in operands.strings {
        write!(entry, "{:?},", program.strings[k]).unwrap();
        if entry.len() + image.len() > 16 * 1024 * 1024 {
            return Err(crate::diagnostic(
                "KS_NATIVE_LIMIT",
                text!("Generated program too large"),
            ));
        }
    }
    entry.push_str("]); }\n");
    Ok((image, entry))
}

// An emitted program is a single file, even when compiled with rustc --test.
// Omit only the trailing reference to our separate unit test module.
fn runtime_source(source: &str) -> &str {
    match source.rsplit_once("#[cfg(test)]") {
        Some((code, tests)) => {
            let mut tests = tests.trim_start();
            // A module in a file of its own may name the file first.
            if tests.starts_with("#[path") {
                tests = tests
                    .split_once('\n')
                    .map_or("", |(_, rest)| rest.trim_start());
            }
            if tests.starts_with("mod tests") {
                code
            } else {
                source
            }
        }
        None => source,
    }
}

// Inverse of `pack` in build.rs: `values`, then the other runtime sources.
fn packed_sources() -> Vec<String> {
    unpack(include_bytes!(concat!(env!("OUT_DIR"), "/runtime.pack")))
}

/// Those that only a program with a host needs: `sockets`, then `system`.
#[cfg(any(feature = "host", test))]
fn packed_host() -> Vec<String> {
    unpack(include_bytes!(concat!(env!("OUT_DIR"), "/host.pack")))
}

fn unpack(bytes: &[u8]) -> Vec<String> {
    let bytes = crate::pack_codec::decode(bytes).expect("compiler-owned runtime source");
    String::from_utf8(bytes)
        .expect("compiler-owned runtime source")
        .split('\0')
        .map(str::to_owned)
        .collect()
}

#[test]
fn standalone_runtime_sources_match_the_stripped_files() {
    let packed = packed_sources();
    for (packed, file) in packed.iter().zip([
        include_str!("values.rs"),
        include_str!("domain.rs"),
        include_str!("version.rs"),
        include_str!("email.rs"),
        include_str!("gc.rs"),
        include_str!("refinement.rs"),
        include_str!("name.rs"),
        include_str!("form.rs"),
        include_str!("mapped.rs"),
        include_str!("problems.rs"),
        include_str!("faults.rs"),
        include_str!("room.rs"),
        include_str!("title.rs"),
        include_str!("currencies.rs"),
        include_str!("maps.rs"),
        include_str!("runtime.rs"),
        include_str!("codec.rs"),
        include_str!("assign.rs"),
        include_str!("sha256.rs"),
        include_str!("slots.rs"),
        include_str!("memory.rs"),
        include_str!("words.rs"),
        include_str!("regex.rs"),
        include_str!("../meter/src/lib.rs"),
        include_str!("vm/cycle.rs"),
        include_str!("standalone.in"),
    ]) {
        assert_eq!(*packed, crate::pack_codec::strip(file));
        // The blanks before a line are gone, so no text may go over one.
        // Windows has checked it out with its own line ends.
        assert_eq!(text_over_a_line(&file.replace('\r', "")), None);
    }
    assert_eq!(packed.len(), 26);
    let host = [include_str!("sockets.rs"), include_str!("system.rs")];
    assert_eq!(packed_host(), host.map(crate::pack_codec::strip));
    assert_eq!(host.map(text_over_a_line), [None, None]);
}

/// The line where a text starts that ends on a later one without a backslash.
#[cfg(test)]
fn text_over_a_line(source: &str) -> Option<usize> {
    let mut rest = source;
    while let Some(at) = rest.find(['"', '\'', '/', 'r']) {
        let (start, found) = (source.len() - rest.len() + at, &rest[at..]);
        let marks = found[1..].bytes().take_while(|b| *b == b'#').count();
        let raw = found.starts_with('r') && found[1 + marks..].starts_with('"');
        let length = if raw {
            let end = format!("\"{}", "#".repeat(marks));
            2 + marks + found[2 + marks..].find(&end)? + end.len()
        } else if found.starts_with("//") {
            found.find('\n').unwrap_or(found.len())
        } else if found.starts_with('"') {
            let mut chars = found.char_indices().skip(1);
            while let Some((_, c)) = chars.next() {
                match c {
                    // Windows has two characters at the end of a line.
                    '\\' => {
                        if let Some((_, '\r')) = chars.next() {
                            chars.next();
                        }
                    }
                    '"' => break,
                    '\n' => return Some(source[..start].lines().count()),
                    _ => {}
                }
            }
            chars.next().map_or(found.len(), |(end, _)| end)
        } else if found.starts_with("'\\") {
            3 + found[3..].find('\'')? + 1
        } else if let Some(rest) = found.strip_prefix('\'') {
            // A character, or a lifetime.
            let one = rest.chars().next().map_or(1, char::len_utf8);
            if rest[one..].starts_with('\'') {
                one + 2
            } else {
                1
            }
        } else {
            1
        };
        if raw && found[..length].contains('\n') {
            return Some(source[..start].lines().count());
        }
        rest = &found[length..];
    }
    None
}

#[cfg(test)]
#[path = "name.rs"]
#[allow(dead_code)]
mod name;

/// The fields of a rule are searched in the order in which they are written.
#[test]
fn fields_in_the_data_of_a_program_are_found_as_in_a_map() {
    use name::{Fields, Name, Names};
    let texts = [
        "",
        "#item",
        "#tag",
        "#tag2",
        "Zebra",
        "a",
        "aB",
        "ab",
        "z",
        "\u{e9}t\u{e9}",
    ];
    for count in 0..=texts.len() {
        let map: std::collections::BTreeMap<String, String> = texts[..count]
            .iter()
            .rev()
            .map(|text| ((*text).to_owned(), format!("{text}?")))
            .collect();
        let written: Vec<_> = map
            .iter()
            .map(|(key, kind)| {
                let text = |text: &str| Name(String::leak(text.to_owned()));
                (text(key), text(kind))
            })
            .collect();
        let names = Names(Vec::leak(written.iter().map(|(key, _)| *key).collect()));
        let fields = Fields(Vec::leak(written));
        assert_eq!(
            (fields.len(), fields.is_empty()),
            (map.len(), map.is_empty())
        );
        assert!(fields.keys().map(Name::as_str).eq(map.keys()));
        assert!(fields.values().map(Name::as_str).eq(map.values()));
        for text in texts.iter().chain(&["#", "A", "b", "zz"]) {
            assert_eq!(
                fields.get(*text).map(Name::as_str),
                map.get(*text).map(String::as_str)
            );
            assert_eq!(fields.contains_key(*text), map.contains_key(*text));
            assert_eq!(names.contains(*text), map.contains_key(*text));
        }
    }
}

#[test]
fn a_text_over_a_line_is_found() {
    assert_eq!(text_over_a_line("a\nlet b = \"c\n  d\";"), Some(2));
    assert_eq!(text_over_a_line("let b = r#\"c\n  d\"#;"), Some(1));
    let fine =
        "// don't \"\nlet c = ('\"', '\\'', 'a', b\"\\\"\", \"a\\\n  b\", r\"/\");\nfn f<'a>() {}";
    assert_eq!(text_over_a_line(fine), None);
    assert_eq!(text_over_a_line(&fine.replace('\n', "\r\n")), None);
}

/// The operations of service.rs.
#[cfg(feature = "host")]
const SERVICE: [&str; 5] = [
    "hostService",
    "hostServiceRead",
    "hostServiceBytes",
    "hostServiceSave",
    "hostServiceReplace",
];

/// The operations of disk.rs, and one that writes with it.
#[cfg(feature = "host")]
const DISK: [&str; 10] = [
    "hostStat",
    "hostCreated",
    "hostList",
    "hostCreateFolder",
    "hostCopy",
    "hostReplace",
    "hostAppend",
    "hostMove",
    "hostDelete",
    "hostServiceReplace",
];

/// The operations of bodies.rs.
#[cfg(feature = "host")]
const BODIES: [&str; 5] = [
    "hostReceiveRaw",
    "hostBodyParts",
    "hostBodyBytes",
    "hostBodySave",
    "hostBodyAccept",
];

/// Whether a program has this host operation at all, used or not.
#[cfg(feature = "host")]
fn calls(program: &Program, name: &str) -> bool {
    let mut ops = program.bodies.iter().flat_map(|b| &b.ops);
    ops.any(|op| matches!(*op, Op::Host(k) if program.strings[k].as_ref() == name))
}

/// Whether a program has a pattern, or a way to make one.
fn patterns(program: &Program) -> bool {
    program.rules.iter().any(|rule| {
        // The steps of a `check:` are paid where those of a pattern are.
        !rule.hooks.is_empty()
            || rule.pattern.is_some()
            || rule.base == "regex"
            || rule.fields.values().any(|kind| kind.contains("regex"))
    }) || program.strings.iter().any(|text| {
        text.starts_with('/')
            || text.contains("regex")
            || matches!(&**text, "toRegex" | "escapeRegex")
    })
}

const NO_REGEX: &str = r#"#[derive(Clone, Debug, PartialEq)]
            pub struct Regex { pub pattern: String, pub flags: String }
            impl Regex {
                pub fn text(&self) -> String { String::new() }
                pub fn is_match(&self, _: &str, _: bool) -> Result<bool, &'static str> { Err("KS_METHOD") }
            }
            pub fn spent() -> usize { 0 }
            pub fn cost(_: usize) -> Result<(), &'static str> { Ok(()) }
            pub fn owe(_: usize) -> usize { 0 }
            pub fn parse(_: &str) -> Option<Regex> { None }
            pub fn literal(_: &str) -> Option<std::rc::Rc<Regex>> { None }
            pub fn method(_: &str, _: &str, _: &[crate::values::Val]) -> Result<crate::values::Val, String> {
                Err("KS_METHOD".into())
            }"#;

fn generate(program: &Program, operands: &mut Operands) -> crate::Result<String> {
    let mut source = String::from(
        "#![deny(unsafe_code)]\n#![allow(unused_imports,unused_variables,unused_mut,dead_code,unreachable_code)]\n",
    );
    let packed = packed_sources();
    let [
        values,
        domain,
        version,
        email,
        gc,
        refinement,
        name,
        form,
        mapped,
        problems,
        faults,
        room,
        title,
        currencies,
        maps,
        runtime,
        codec_source,
        assign,
        sha256,
        slots,
        memory,
        words,
        regex,
        meter,
        cycle,
        standalone,
    ] = <[&str; 26]>::try_from(packed.iter().map(String::as_str).collect::<Vec<_>>())
        .expect("the packed runtime sources");
    // A function nothing calls is not written out. The others keep their
    // numbers, which a failure prints.
    let entered = program.reachable();
    let reached = || {
        let all = program.bodies.iter().enumerate();
        all.filter(|(id, _)| entered[*id])
    };
    let reads_ahead = reached()
        .flat_map(|(_, b)| &b.ops)
        .any(|op| layout(program, *op).is_some());
    // Only programs that assign under a binding carry the code for it.
    if reached().any(|(_, b)| b.ops.iter().any(|op| matches!(op, Op::SetPath(..)))) {
        writeln!(source, "mod assign {{\n{assign}\n}}").unwrap();
    }
    for (name, code) in [
        ("memory", runtime_source(memory)),
        ("domain", domain),
        ("version", version),
        ("email", email),
        ("sha256", sha256),
        ("gc", gc),
        ("refinement", refinement),
        ("name", name),
        ("form", form),
        ("mapped", mapped),
        ("problems", problems),
        ("faults", faults),
        ("room", runtime_source(room)),
        ("title", title),
        ("currencies", currencies),
        ("maps", runtime_source(maps)),
        ("values", runtime_source(values)),
        ("runtime", runtime),
        ("words", words),
    ] {
        writeln!(source, "pub mod {name} {{\n{code}\n}}").unwrap();
    }
    // regex.rs ships only with programs that use a pattern.
    let patterns = patterns(program);
    let regex = if patterns {
        runtime_source(regex)
    } else {
        NO_REGEX
    };
    writeln!(source, "pub mod regex {{\n{regex}\n}}").unwrap();
    // The one module with unsafe code: the audited allocator, as it is, and
    // the terminal calls for a program that asks a person.
    let meter = runtime_source(meter);
    #[cfg(feature = "host")]
    let asks = ["hostAsk", "hostAskHidden", "hostAskKey", "hostTerminal"]
        .iter()
        .any(|name| calls(program, name));
    // A service writes a line for a request that fails.
    #[cfg(feature = "host")]
    let logs = crate::receives(program)
        || ["hostLog", "hostLogs", "hostRunning", "hostSinkLine"]
            .iter()
            .any(|name| calls(program, name));
    #[cfg(feature = "host")]
    let terminal = format!(
        "{meter}\npub mod terminal {{\n{}\n}}",
        include_str!("../meter/src/terminal.rs")
    );
    #[cfg(feature = "host")]
    let meter = if asks { &terminal[..] } else { meter };
    writeln!(
        source,
        "#[allow(unsafe_code)]\nmod meter {{\n{}\n}}\n#[global_allocator]\nstatic HEAP: meter::Meter = meter::Meter;",
        meter
    )
    .unwrap();
    let stub = r#"pub const METHODS: &[(&str, &str, usize, &str)] = &[];
            pub fn shown(_: &crate::values::Val, _: &[crate::values::Val]) -> Result<crate::values::Val, String> {
                Err("KS_METHOD".into())
            }
            pub fn method(_: &crate::values::Val, _: &str, _: &[crate::values::Val]) -> Result<crate::values::Val, String> {
                Err("KS_METHOD".into())
            }"#;
    // codec.rs ships only with programs that call one of its methods.
    let codec = if reached().flat_map(|(_, b)| &b.ops).any(|op| {
        matches!(*op, Op::Method(k, _) if matches!(
            program.strings[k as usize].as_ref(),
            "parseJson"
                | "toJson"
                | "jsonAs"
                | "#toJsonShown"
                | "toBase64Url"
                | "fromBase64Url"
                | "randomGenerator"
                | "randomNext"
                | "randomFloat"
                | "randomInt"
                | "randomPick"
                | "randomShuffle"
                | "exp"
                | "atan2"
                | "min"
                | "max"
        ))
    }) {
        codec_source
    } else {
        stub
    };
    writeln!(source, "pub mod codec {{\n{codec}\n}}").unwrap();
    // As does slots.rs, only with an add-on that uses `call.key` or `slot`.
    let slots = if reached().flat_map(|(_, b)| &b.ops).any(
        |op| matches!(*op, Op::Method(k, _) if program.strings[k as usize].starts_with("#slot")),
    ) {
        runtime_source(slots)
    } else {
        r#"pub fn call(_: &crate::values::Val, _: &str, _: &[crate::values::Val]) -> Result<crate::values::Val, String> {
                Err("KS_METHOD".into())
            }
            pub fn evict() {}"#
    };
    writeln!(source, "pub mod slots {{\n{slots}\n}}").unwrap();
    #[cfg(feature = "host")]
    let serves = crate::receives(program);
    #[cfg(not(feature = "host"))]
    let serves = false;
    #[cfg(not(feature = "host"))]
    let setup = "";
    #[cfg(feature = "host")]
    let mut setup = "";
    #[cfg(feature = "host")]
    if program
        .bodies
        .iter()
        .any(|body| body.ops.iter().any(|op| matches!(op, Op::Host(_))))
    {
        let uses = |name: &str| {
            reached()
                .flat_map(|(_, b)| &b.ops)
                .any(|op| matches!(*op,Op::Host(k) if program.strings[k].as_ref()==name))
        };
        // Start-up reads the flags these two grant. An unused call still
        // decides whether a program takes them, as it does `setup` itself.
        let holds = |name: &str| calls(program, name);
        let connect = if holds("hostExchange") || holds("hostRedisRead") {
            include_str!("connect.rs")
        } else {
            r#"pub fn grant(_: &str) -> Result<std::net::SocketAddr,&'static str> {Err("KS_GRANT")}
            pub fn exchange(_: std::net::SocketAddr,_:&str,_:&str,_:std::time::Instant)->Result<String,&'static str>{Err("KS_GRANT")}
            pub fn read(_: std::net::SocketAddr,_:&crate::values::Val,_:std::time::Instant)->Result<String,&'static str>{Err("KS_GRANT")}"#
        };
        writeln!(source, "mod connect {{\n{connect}\n}}").unwrap();
        // Threads only for a program with a block worth reading ahead for.
        let ahead = if reads_ahead {
            writeln!(source, "mod packed {{\n{}\n}}", include_str!("packed.rs")).unwrap();
            runtime_source(include_str!("ahead.rs"))
        } else {
            r#"use crate::system::{Checked,Reply};
            pub fn helping() -> bool { false }
            pub fn stopped() -> bool { false }
            pub fn finish() {}
            pub fn close() {}
            pub fn read(_:&str,_:&[crate::values::Val],_:std::time::Instant,_:impl FnOnce()->bool,run:impl FnOnce()->Checked<Reply>)->Checked<Reply>{run()}"#
        };
        writeln!(source, "mod ahead {{\n{ahead}\n}}").unwrap();
        let owns = program.owns();
        let own = if owns {
            runtime_source(include_str!("own.rs"))
        } else {
            include_str!("own/none.rs")
        };
        writeln!(source, "pub mod own {{\n{own}\n}}").unwrap();
        let provider = owns || SERVICE.map(uses).contains(&true);
        let service = if provider {
            include_str!("service.rs")
        } else {
            r#"#[derive(Default)] pub struct Service;
                pub fn notices(_:&std::path::Path)->Option<Vec<String>>{Some(Vec::new())}
                pub fn printable(_:&str)->String{String::new()}
                pub fn serving(_:usize){}
                pub static APART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                pub fn allow_plain(_:Option<String>){}
                impl Service {
                    pub fn help(&mut self,_:usize){}
                    pub fn list(&mut self,_:&str){}
                    pub fn done(&mut self){}
                    pub fn ready(&mut self,_:&std::path::Path,_:&[crate::values::Val],_:std::time::Instant)->bool{true}
                    pub fn call(&mut self,_:&std::path::Path,_:&crate::values::Val,_:bool,_:std::time::Instant)->Result<crate::system::Reply,&'static str>{Err("KS_GRANT")}
                    pub fn call_bytes(&mut self,_:&std::path::Path,_:&crate::values::Val,_:&[u8],_:std::time::Instant)->Result<crate::system::Reply,&'static str>{Err("KS_GRANT")}
                    pub fn fetch(&mut self,_:&std::path::Path,_:&crate::values::Val,_:std::time::Instant,_:&mut dyn FnMut(&[u8])->Result<(),&'static str>)->Result<(crate::system::Reply,bool),&'static str>{Err("KS_GRANT")}
                }"#
        };
        writeln!(source, "mod service {{\n{service}\n}}").unwrap();
        let process = if owns || holds("hostProcess") || SERVICE.map(holds).contains(&true) {
            include_str!("process.rs")
        } else {
            r#"use std::{net::{SocketAddr,TcpListener,TcpStream},path::PathBuf};
            // This program starts none, so a connection needs no turn.
            pub fn accept(listener: &TcpListener) -> std::io::Result<(TcpStream,SocketAddr)> {listener.accept()}
            pub fn accept_next(listener: &TcpListener) -> std::io::Result<(TcpStream,SocketAddr)> {listener.accept()}
            pub type Programs = Vec<(String, PathBuf)>;
            pub const MAX_PROGRAMS: usize = 0;
            pub fn grant(_: &str) -> Result<PathBuf,&'static str> {Err("KS_GRANT")}
            pub fn named(_: &str) -> Result<(String, PathBuf),&'static str> {Err("KS_GRANT")}
            pub fn end_all() {}
            pub fn run(_: &Programs, _: &Option<PathBuf>, _: impl Fn(&str)->Result<Option<std::ffi::OsString>,&'static str>, _: &crate::values::Val, _: &crate::values::Val, _:std::time::Instant)->Result<crate::values::Val,&'static str>{Err("KS_GRANT")}"#
        };
        writeln!(source, "mod process {{\n{process}\n}}").unwrap();
        let files = if [
            "hostFileInfo",
            "hostSendFile",
            "hostSendRange",
            "hostSendPublic",
        ]
        .map(uses)
        .contains(&true)
        {
            runtime_source(include_str!("files.rs"))
        } else {
            r#"use std::{fs::File, path::Path, time::{Duration, Instant}};
            #[derive(Default)] pub struct Files;
            impl Files {
                pub fn info(&mut self,_:&Path,_:&str,_:Instant,_:impl Fn(&str))->Result<crate::values::Val,&'static str>{Err("KS_GRANT")}
                pub fn unchanged(&self,_:&Path,_:&str,_:&str,_:Instant)->Option<(File,())>{None}
            }
            pub const STALL: Duration = Duration::from_secs(5);
            pub const MIN_RATE: u64 = 128 * 1024;
            pub fn allowance(bytes: u64) -> Duration { STALL + Duration::from_secs(bytes / MIN_RATE) }
            pub fn public(_:&Path,_:&str,_:Instant)->Option<File>{None}
            pub fn chosen(_:&Option<std::path::PathBuf>,_:&str,_:Instant)->Result<Option<File>,&'static str>{Ok(None)}
            pub fn part(_:File,_:(i64,i64),_:(i64,i64))->Option<Rest>{None}
            pub fn below(_:&std::path::Path,_:&str,_:&Option<std::path::PathBuf>)->bool{false}
            pub struct Rest;
            impl Rest {
                pub fn new(_: File, _: ()) -> Self { Rest }
                pub fn left(&self) -> u64 { 0 }
                pub fn steady(&self) -> bool { false }
                pub fn allowance(&self, _: u64) -> Duration { STALL }
                pub fn next(&mut self, _: &mut Vec<u8>) -> Result<bool, &'static str> { Ok(false) }
            }"#
        };
        writeln!(source, "mod files {{\n{files}\n}}").unwrap();
        // `hostReceiveRaw` keeps what it received for the others.
        let bodies = if BODIES.iter().any(|name| uses(name)) {
            runtime_source(include_str!("bodies.rs"))
        } else {
            r#"pub enum Spool {}
            impl Spool { pub fn holds(&mut self, _: std::sync::Arc<()>) {} }
            pub struct Part { pub head: String, pub size: u64, pub text: bool }
            pub struct Body;
            pub const LARGEST: u64 = 0;
            pub fn nameless(_:&std::path::Path)->Result<std::fs::File,&'static str>{Err("KS_GRANT")}
            impl From<std::rc::Rc<[u8]>> for Body { fn from(_: std::rc::Rc<[u8]>) -> Self { Body } }
            impl From<Spool> for Body { fn from(_: Spool) -> Self { Body } }
            impl Body {
                pub fn waited(&self) -> bool { false }
                pub fn parts(&mut self,_:&str)->Result<Option<&[Part]>,&'static str>{Err("KS_GRANT")}
                pub fn bytes(&mut self,_:i64,_:i64,_:i64,_:std::time::Instant)->Result<std::rc::Rc<[u8]>,&'static str>{Err("KS_GRANT")}
                pub fn copy(&mut self,_:i64,_:&std::fs::File,_:std::time::Instant)->Result<(),&'static str>{Err("KS_GRANT")}
            }
            pub struct Incoming { pub file: std::fs::File, pub size: u64, pub boundary: String, pub begun: Vec<u8> }
            impl Incoming {
                pub fn receive(self,_:&std::net::TcpStream)->Result<Spool,&'static str>{Err("KS_GRANT")}
                pub fn wait(self,_:&std::net::TcpStream,_:std::time::Instant)->Result<Spool,&'static str>{Err("KS_GRANT")}
            }"#
        };
        writeln!(source, "mod bodies {{\n{bodies}\n}}").unwrap();
        let disk = if uses("hostApp") || DISK.iter().any(|name| uses(name)) {
            runtime_source(include_str!("disk.rs"))
        } else {
            r#"pub fn call(_:&str,_:&[crate::values::Val],_:&crate::system::Folders,_:std::time::Instant)->Result<crate::values::Val,&'static str>{Err("KS_TYPE")}
            pub fn replace_by(_:&Option<std::path::PathBuf>,_:&str,_:std::time::Instant,_:impl FnOnce(&std::fs::File)->Result<(),&'static str>)->Result<crate::values::Val,&'static str>{Err("KS_GRANT")}"#
        };
        writeln!(source, "mod disk {{\n{disk}\n}}").unwrap();
        let seal = if uses("hostSeal") {
            runtime_source(include_str!("seal.rs"))
        } else {
            r#"pub fn check()->Result<(),&'static str>{Ok(())}
            pub fn sign(_:&str,_:u64)->String{String::new()}
            pub fn name(_:&str)->String{String::new()}
            pub fn holds(_:&str,_:&str,_:u64,_:i64)->bool{false}"#
        };
        writeln!(source, "mod seal {{\n{seal}\n}}").unwrap();
        let apps = if uses("hostApp") {
            runtime_source(include_str!("app_folders.rs"))
        } else {
            r#"pub fn folder(_:&str,_:&str,_:Option<&std::path::Path>)->Result<std::path::PathBuf,&'static str>{Err("KS_GRANT")}"#
        };
        writeln!(source, "mod app_folders {{\n{apps}\n}}").unwrap();
        let lines = if uses("hostApp") || uses("hostReadLines") {
            runtime_source(include_str!("lines.rs"))
        } else {
            r#"pub fn call(_:&Option<std::path::PathBuf>,_:&[crate::values::Val],_:std::time::Instant)->Result<crate::values::Val,&'static str>{Err("KS_GRANT")}
            pub fn carried(_:&[u8],_:&[crate::values::Val])->Result<crate::values::Val,&'static str>{Err("KS_GRANT")}"#
        };
        writeln!(source, "mod lines {{\n{lines}\n}}").unwrap();
        let asking = if asks {
            include_str!("asking.rs")
        } else {
            r#"pub fn ask(_:&str,_:bool,_:Option<std::time::Instant>)->Result<crate::values::Val,&'static str>{Err("KS_ASK")}
            pub fn key(_:&str,_:Option<std::time::Instant>)->Result<crate::values::Val,&'static str>{Err("KS_ASK")}
            pub fn screen(_:bool)->crate::values::Val{crate::values::Val::Null}"#
        };
        writeln!(source, "mod asking {{\n{asking}\n}}").unwrap();
        let log = if logs {
            runtime_source(include_str!("log.rs"))
        } else {
            r#"use crate::values::Val;
            pub fn set(_:&str,_:&str)->Option<()>{None}
            pub fn sending(){}
            pub fn send_to(_:Option<std::sync::mpsc::SyncSender<String>>){}
            pub fn file(_:&str)->Option<()>{None}
            pub fn call(_:&str,_:&[Val])->Result<Val,&'static str>{Err("KS_TYPE")}
            #[derive(Default)]
            pub struct Request<'a>{pub failed:bool,pub error:&'a str,pub places:&'a [String],pub ms:Option<u64>}
            pub fn ready(){}
            pub fn ran_out(_:&str,_:&str,_:&str){}
            pub fn request(_:&Request){}
            pub fn places(_:&[crate::runtime::Place],_:&str)->Vec<String>{Vec::new()}"#
        };
        writeln!(source, "mod log {{\n{log}\n}}").unwrap();
        let settings = if uses("hostSetting") || uses("hostSettingKeep") {
            include_str!("settings.rs")
        } else {
            r#"pub fn line(_:&str)->Option<(String,String)>{None}
            pub fn call(_:&str,_:&[crate::values::Val],_:impl Fn(&str)->Option<std::ffi::OsString>)->Result<crate::values::Val,String>{Err("KS_GRANT".into())}"#
        };
        writeln!(source, "mod settings {{\n{settings}\n}}").unwrap();
        let host = packed_host();
        let sockets = if uses("hostSocket") || uses("hostReceive") {
            runtime_source(&host[0])
        } else {
            r#"use std::{collections::BTreeMap, net::{TcpListener, TcpStream}, time::Duration};
            use crate::values::Val;
            #[derive(Clone, Default)] pub struct Sockets;
            pub struct Claim;
            #[derive(Clone, Copy)] pub struct Kept;
            pub struct Unsent { pub again: Option<Kept>, pub stream: TcpStream, pub claim: Option<Claim>, pub bytes: Vec<u8>, pub rest: Option<crate::files::Rest> }
            pub struct Ready { pub keep: Option<Kept>, pub stream: TcpStream, pub head: String, pub remainder: Vec<u8>, pub claim: Option<Claim>, pub unread: bool, pub body: Option<crate::bodies::Spool>, pub seen: Option<crate::proxy::Seen> }
            pub struct Upload { pub stream: TcpStream, pub head: String, pub claim: Option<Claim>, pub incoming: crate::bodies::Incoming, pub seen: Option<crate::proxy::Seen> }
            pub enum Next { Socket(u64, Val), Http(Ready) }
            pub fn http(head: Val) -> Val { head }
            pub fn persistent(_: [&[u8]; 2], _: u64, _: bool) -> Option<Vec<u8>> { None }
            pub struct Long;
            impl Sockets {
                pub fn room(&self, _: usize) {}
                pub fn long(&self) -> Option<Long> { None }
                pub fn event(&self) -> Option<(u64, Val)> { None }
                pub fn next(&self, _: Duration, _: bool) -> Option<Next> { None }
                pub fn attach(&self, _: &TcpListener, _: bool, _: &str) -> Result<(), &'static str> { Err("KS_GRANT") }
                pub fn attached(&self) -> bool { false }
                pub fn reply(&self, unsent: Unsent) -> Option<Unsent> { Some(unsent) }
                pub fn receive(&self, _: Upload) -> Result<Option<Upload>, &'static str> { Err("KS_GRANT") }
                pub fn linger(&self, _: TcpStream) {}
                pub fn again(&self, _: TcpStream, _: Option<Claim>, _: Kept) {}
                pub fn configure(&self, _: Option<u64>, _: Option<u64>, _: Option<u64>) {}
                pub fn trust(&self, _: crate::proxy::Trust) {}
                pub fn release(&self, _: u64) {}
                pub fn fail(&self, _: u64) {}
                pub fn wait(&self, _: Duration) {}
                pub fn upgrade(&self,_:&TcpStream,_:Option<crate::proxy::Seen>,_:Vec<u8>,_:&str,_:&crate::values::Entries)->Result<Val,&'static str>{Err("KS_GRANT")}
                pub fn command(&self,_:&str,_:&crate::values::Entries,_:std::time::Instant)->Result<Val,&'static str>{Err("KS_GRANT")}
            }"#
        };
        writeln!(source, "mod sockets {{\n{sockets}\n}}").unwrap();
        let proxy = if uses("hostSocket") || uses("hostReceive") {
            runtime_source(include_str!("proxy.rs"))
        } else {
            r#"use std::net::IpAddr;
            #[derive(Clone, Default)] pub struct Trust;
            #[derive(Clone, Copy)] pub struct Seen { pub ip: IpAddr, pub https: bool, pub proxied: bool, pub forwarded: bool }
            impl Seen { pub fn network(&self) -> String { String::new() } }
            impl Trust {
                pub fn add(&mut self, _: &str) -> Result<(), &'static str> { Err("KS_GRANT") }
                pub fn is_empty(&self) -> bool { true }
                pub fn read(&self, ip: IpAddr, _: &mut String) -> Seen { Seen { ip, https: false, proxied: false, forwarded: false } }
            }"#
        };
        writeln!(source, "mod proxy {{\n{proxy}\n}}").unwrap();
        let failures = if serves {
            include_str!("failures.rs")
        } else {
            r#"use crate::{refinement::Rule, runtime::Failed};
            pub fn watch(_: &str, _: &[Rule]) {}
            pub fn places(_: &Failed) -> Vec<String> { Vec::new() }
            pub struct Told<'a> { pub asked: &'a str, pub route: &'a str, pub status: Option<u16>, pub took: std::time::Duration, pub near: bool }
            impl Told<'_> { pub fn tell(&self, _: Option<&Failed>) {} }
            pub static PAGE: std::sync::OnceLock<fn(&Told, &Failed) -> String> = std::sync::OnceLock::new();"#
        };
        writeln!(source, "mod failures {{\n{failures}\n}}").unwrap();
        writeln!(
            source,
            "pub mod system {{\n{}\n}}",
            runtime_source(&host[1])
        )
        .unwrap();
        setup = r#"if let Err(code) = system::configure(&options) { runtime::refuse(true, 3, format_args!("{code}")) } failures::watch(PLACES, RULES.get_or_init(rules));"#;
    }
    if setup.is_empty() {
        writeln!(source, "mod cycle {{\n{cycle}\n}}").unwrap();
        source.push_str("fn dispatch(slots: usize, options: &[String]) -> Execution { memory::arguments(options).map_err(|code| (code.into(), None, Vec::new(), Default::default()))?; execute(slots) }\nfn check_deadline() -> Result<(), &'static str> { Ok(()) }\nfn check_run() -> Result<(), &'static str> { Ok(()) }\nfn answering() -> bool { false }\nfn step_budget() -> usize { runtime::steps() }\n");
    } else {
        source.push_str("use system::{answering, check_deadline, check_run, steps as step_budget};\nfn run(slots: usize) -> Execution { execute(slots).map_err(|(code, said, places, found)| { let said = system::told(&code, said, &places); (code, said, places, found) }) }\n");
        let once = "system::run(|| run(slots), || || run(slots), |error| &error.0)";
        let turns = program
            .rules
            .iter()
            .any(|r| r.name == crate::words::TURNS || r.base == crate::words::ROUNDS);
        let once = if turns {
            let worker = "words::Worker { watch: || { service::APART.store(true, std::sync::atomic::Ordering::Relaxed); meter::stop::watch(); }, stopped: meter::stop::asked, code: |e: &Stopped| &e.0, say: |e: &Stopped| runtime::last(format_args!(\"{}\", words::stopped::<CALLS, LISTS>(&e.0, e.1.as_deref(), &e.2, PLACES, &e.3))) }";
            format!(
                "words::turns(RULES.get_or_init(rules), {worker}, || {{ system::renew(); {once} }})"
            )
        } else {
            once.to_owned()
        };
        writeln!(
            source,
            "fn dispatch(slots: usize, _: &[String]) -> Execution {{ {once} }}"
        )
        .unwrap();
    }
    let throws = serves || reached().any(|(_, b)| b.ops.iter().any(|op| matches!(op, Op::Raise)));
    // With places every failure names its callers.
    let traced = !program.places.is_empty();
    let guards = |all: bool| {
        let held = move |op: &Op| matches!(op, Op::Guard(_, with) if *with || !all);
        reached().any(|(_, b)| b.ops.iter().any(held))
    };
    let (catches, mistakes) = (guards(false), guards(true));
    // A handler can take what a method would add to a typed list.
    let handled = program
        .bodies
        .iter()
        .any(|body| body.ops.iter().any(|op| matches!(op, Op::Guard(..))));
    // Only these fail with a list of what is wrong.
    let lists = handled
        || throws
        || reached().any(|(_, b)| {
            let listed =
                |op: &Op| matches!(op, Op::Boundary(_) | Op::Unwritten(..) | Op::CastOwn(..));
            b.ops.iter().any(listed)
        });
    // What the program does not use is then not in its executable.
    let wants = crate::words::wants(&program.rules);
    writeln!(
        source,
        "const WANTS: u8 = {wants};\nconst THROWS: bool = {};\nconst LISTS: bool = {lists};\nconst PLACES: &str = {:?};",
        lists || mistakes,
        program.places
    )
    .unwrap();
    source.push_str(standalone);
    let start = source.len();
    source.push_str("fn rules() -> Vec<refinement::Rule> { vec![");
    for rule in &program.rules {
        write!(
            source,
            "refinement::Rule{{base:{:?},min:{:?},max:{:?},one_of:{},fold:{},pattern:{},numbers:vec!{:?},text:vec![",
            rule.base,
            rule.min,
            rule.max,
            rule.one_of,
            rule.fold,
            rule.pattern.as_ref().map_or("None".to_owned(), |p| format!(
                "regex::parse({:?}).map(std::sync::Arc::new)",
                p.text()
            )),
            rule.numbers
        )
        .unwrap();
        for item in &rule.text {
            write!(source, "Name({item:?}),").unwrap();
        }
        source.push_str("],variants:vec![");
        for member in &rule.variants {
            write!(source, "Name({member:?}),").unwrap();
        }
        source.push_str("],fields:");
        // An empty one needs no code that fills a map.
        if rule.fields.is_empty() {
            source.push_str("Default::default()");
        } else {
            source.push_str("Fields(&[");
            for (key, kind) in &rule.fields {
                write!(source, "(Name({key:?}),Name({kind:?})),").unwrap();
            }
            source.push_str("])");
        }
        source.push_str(",optional:");
        if rule.optional.is_empty() {
            source.push_str("Default::default()");
        } else {
            source.push_str("Names(&[");
            for key in &rule.optional {
                write!(source, "Name({key:?}),").unwrap();
            }
            source.push_str("])");
        }
        source.push_str(",checks:vec![");
        for term in &rule.checks {
            write!(source, "Name({term:?}),").unwrap();
        }
        source.push_str("],hooks:vec![");
        for hook in &rule.hooks {
            write!(
                source,
                "refinement::Hook{{tidy:{},body:{1},run:Some(std::sync::Arc::new(check{1}))}},",
                hook.tidy, hook.body
            )
            .unwrap();
        }
        write!(
            source,
            "],name:Name({:?}),hidden:{},shape:{}}},",
            rule.name, rule.hidden, rule.shape
        )
        .unwrap();
    }
    source.push_str("] }\n");
    // Each check runs on a state of its own, with a budget of its own.
    let hooks = program.rules.iter().flat_map(|rule| &rule.hooks);
    for body in distinct(hooks.map(|hook| hook.body)) {
        writeln!(
            source,
            "fn check{body}(value:Val)->Result<Val,String>{{\
             let mut s=State::new(vec![Val::Null;{}]);\
             s.locals[0]=value;\
             s.remaining=refinement::CHECK_STEPS;\
             s.next_check=State::next_check(s.remaining);\
             let result=f{body}(&mut s,0).and_then(|()|s.pop());\
             refinement::left(s.remaining);\
             result}}",
            program.bodies[body].slots
        )
        .unwrap();
    }
    let ops = || reached().flat_map(|(_, b)| &b.ops);
    let targets = distinct(ops().filter_map(|op| match op {
        Op::Attach(_, body, _) | Op::Invoke(body, _, _) => Some(*body),
        _ => None,
    }));
    if !targets.is_empty() {
        source.push_str("fn invoke(s:&mut State,id:usize,args:&[usize],required:bool)->Result<(),String>{
            let method=s.methods.resolve(&s.stack,args.len(),id,required)?;
            let (slots,run):(usize,fn(&mut State,usize)->Result<(),String>)=match method.as_ref().map_or(id,|m|m.body){");
        for id in targets {
            writeln!(
                source,
                "{id}=>({},f{id}),",
                program.bodies[id as usize].slots
            )
            .unwrap();
        }
        source.push_str(
            "_=>return Err(\"KS_BLOCK_METHOD\".into())};
            let next=s.enter(slots,args)?;
            if let Some(m)=method { m.restore(&mut s.locals[next..])?; }
            let result=run(s,next);s.leave(next);result
        }\n",
        );
    }
    let closures = distinct(ops().filter_map(|op| match op {
        Op::Closure(body, _, _) => Some(*body),
        _ => None,
    }));
    #[cfg(feature = "host")]
    let guards = program.owns();
    #[cfg(not(feature = "host"))]
    let guards = false;
    if guards {
        // As the VM does: steps, frames and operands of its own.
        source.push_str(
            "fn guard(s:&mut State)->Result<(),String>{
            s.output.send()?;
            let _level=own::enter()?;
            let callee=s.pop()?;
            let locals=std::mem::take(&mut s.locals);
            let stack=std::mem::replace(&mut s.stack,vec![callee]);
            let (depth,remaining,next)=(s.depth,s.remaining,s.next_check);
            let _event=runtime::bounded();
            s.depth=0; s.remaining=step_budget(); s.next_check=State::next_check(s.remaining);
            let _allowed=room::allow(s.remaining,check_deadline,answering);
            let result=apply(s,0).and_then(|()|s.pop());
            s.locals=locals; s.stack=stack;
            s.depth=depth; s.remaining=remaining; s.next_check=next;
            let value=match result {
                Ok(value)=>own::worked(value),
                Err(code)=>{
                    let code=memory::cause(code);
                    ahead::finish(); regex::spent();
                    if LISTS && let Some(failure)=&s.thrown { problems::note(failure,&code) }
                    s.thrown=None;
                    if own::fatal(&code) { return Err(code) }
                    let at=s.location;
                    let (message,places)=if THROWS { runtime::uncaught(&code,Some(at)) } else { (None,runtime::stood(at)) };
                    let problems=if LISTS { runtime::problems(&code) } else { Default::default() };
                    own::failed(&code,message,&places,problems,PLACES)
                }
            };
            s.stack.push(value); Ok(())
        }\n",
        );
    }
    let gives = reached().any(|(_, b)| b.ops.iter().any(|op| matches!(op, Op::Back(_))));
    if gives {
        // What the next call of a function value gives back to its caller.
        source.push_str(
            "thread_local! { static BACK: std::cell::Cell<(usize,&'static [usize])> = Default::default(); }\n",
        );
    }
    if guards || reached().any(|(_, b)| b.ops.iter().any(|op| matches!(op, Op::Apply(_)))) {
        // The function value sits below its arguments. Bind the arguments to
        // the first slots, drop the function, then restore its captures.
        source.push_str("fn apply(s:&mut State,count:usize)->Result<(),String>{\n");
        // Taken before anything of the call can fail, so that a call that is
        // refused leaves nothing for the next one.
        if gives {
            source.push_str("let (at,pairs)=BACK.take();\n");
        }
        source.push_str(
            "
            let callee=s.methods.function(&s.stack,count)?;
            let (slots,run):(usize,fn(&mut State,usize)->Result<(),String>)=match callee.body{",
        );
        for id in &closures {
            writeln!(
                source,
                "{id}=>({},f{id}),",
                program.bodies[*id as usize].slots
            )
            .unwrap();
        }
        source.push_str(
            "_=>return Err(\"KS_CALL\".into())};
            if slots<count { return Err(LIMIT.into()) }
            let args:Vec<usize>=(0..count).collect();
            let next=s.enter(slots,&args)?;
            if let Err(e)=s.pop().and_then(|_|callee.restore(&mut s.locals[next..])) { s.leave(next); return Err(e) }
\n",
        );
        if gives {
            source.push_str(
                "for pair in pairs.chunks_exact(2) { s.locals[next+pair[0]]=s.locals[at+pair[1]].clone(); }\n",
            );
        }
        source.push_str("let result=run(s,next);\n");
        if gives {
            source.push_str(
                "for pair in pairs.chunks_exact(2) { s.locals[at+pair[1]]=std::mem::replace(&mut s.locals[next+pair[0]],Val::Null); }\n",
            );
        }
        source.push_str(
            "s.leave(next);result
        }\n",
        );
    }
    for (id, body) in reached() {
        let begin = source.len();
        let mut blocks = BTreeSet::from([0]);
        for (i, op) in body.ops.iter().enumerate() {
            match *op {
                Op::Guard(d, _)
                | Op::BranchFalse(d)
                | Op::Jump(d)
                | Op::KeepTrue(d)
                | Op::KeepFalse(d)
                | Op::KeepValue(d) => {
                    blocks.insert(d);
                }
                Op::RangeEnd(_, _, d) | Op::Advance(_, _, d) | Op::Cached(_, d) => {
                    blocks.insert(d as usize);
                }
                _ => {}
            }
            if matches!(op, Op::Raise | Op::Return | Op::Halt | Op::Jump(_))
                && i + 1 < body.ops.len()
            {
                blocks.insert(i + 1);
            }
        }
        // A helper thread enters a marked body at one of its entries.
        let entries = marked(program, id);
        if entries.is_empty() {
            writeln!(
                source,
                "fn f{id}(s:&mut State,base:usize)->Result<(),String>{{ let mut block=0usize;"
            )
            .unwrap();
        } else {
            blocks.extend(entries);
            writeln!(source, "fn f{id}(s:&mut State,base:usize)->Result<(),String>{{e{id}(s,base,0)}}\nfn e{id}(s:&mut State,base:usize,mut block:usize)->Result<(),String>{{").unwrap();
        }
        if operands.separate {
            source.push_str("let &(integers,strings)=INPUTS.get().unwrap();\n");
        }
        // Consider complete basic blocks only. A deadline or a jump into the
        // middle of the loop disallows reusing earlier iterations.
        let mut periodic = crate::maps::BTreeMap::new();
        if setup.is_empty() {
            for (pc, op) in body.ops.iter().enumerate() {
                if let Op::Jump(start) = *op
                    && start < pc
                    && blocks.range(start + 1..=pc).next().is_none()
                    && let Some(plan) = crate::vm::periodic::analyze(program, &body.ops[start..=pc])
                {
                    periodic.insert(start, plan);
                }
            }
            if !periodic.is_empty() {
                source.push_str("let mut cycles=cycle::Cycle::default();\n");
            }
        }
        let guarded = body.ops.iter().any(|op| matches!(op, Op::Guard(..)));
        if guarded {
            source.push_str("let mut guards:Vec<((usize,usize),bool)>=Vec::new(); loop { let result=(||->Result<(),String>{");
        }
        source.push_str("loop { match block {\n");
        let mut terminates = true;
        let mut pc = 0;
        while pc < body.ops.len() {
            let op = body.ops[pc];
            if blocks.contains(&pc) {
                if !terminates {
                    writeln!(source, "block={pc};").unwrap();
                }
                if pc != 0 {
                    source.push_str("}\n")
                }
                writeln!(source, "{pc}=>{{").unwrap();
                if let Some(p) = periodic.get(&pc) {
                    writeln!(source, "cycles.observe(cycle::Plan{{counter:{},bound:{},acc:{},steps:{},period:{},slope:{},subtract:{}}},&mut s.locals[base..],&mut s.remaining);",
                        p.counter, p.bound, p.acc, p.steps, p.period, p.slope, p.subtract).unwrap();
                }
                let pure = setup.is_empty();
                if let Some(batch) =
                    operands.attempt(|o| range_batch(program, id, pc, &blocks, pure, o))
                {
                    source.push_str(&batch);
                } else if !periodic.contains_key(&pc)
                    && let Some(batch) =
                        operands.attempt(|o| scalar_text::emit(program, id, pc, &blocks, pure, o))
                {
                    source.push_str(&batch);
                }
            }
            terminates = matches!(op, Op::Raise | Op::Return | Op::Jump(_) | Op::Halt);
            if let Some((code, end)) =
                operands.attempt(|o| scalar_assignment(program, id, pc, &blocks, o))
            {
                source.push_str(&code);
                pc = end + 1;
            } else if let [Op::Load(receiver), Op::Load(index), Op::Index, ..] = &body.ops[pc..]
                && blocks.range(pc + 1..=pc + 2).next().is_none()
            {
                // Index only borrows its operands. Keep both virtual loads
                // visible to the fuel, deadline and stack checks.
                writeln!(source, "s.tick({id},{pc})?;").unwrap();
                writeln!(source, "s.tick_at({id},{},1)?;", pc + 1).unwrap();
                writeln!(source, "s.tick_at({id},{},2)?;", pc + 2).unwrap();
                if mistakes {
                    writeln!(
                        source,
                        "s.null(matches!(local(&s.locals,base,{receiver}),Val::Null));"
                    )
                    .unwrap();
                }
                writeln!(source, "{{let value=local(&s.locals,base,{receiver}).index(local(&s.locals,base,{index}))?; s.push(value);}}").unwrap();
                pc += 3;
            } else {
                writeln!(source, "s.tick({id},{pc})?;").unwrap();
                if matches!(op, Op::LocalField(..)) {
                    writeln!(source, "s.tick({id},{pc})?;").unwrap();
                }
                if handled
                    && let Op::Method(k, n) = op
                    && let Some(ty) = crate::vm::checked_next(&body.ops[pc + 1..], &program.strings)
                    && crate::values::updates(&program.strings[k as usize], n as usize)
                {
                    writeln!(
                        source,
                        "if let Some(e)=runtime::refused_addition(&s.stack,{n},{:?},{:?},&s.rules)?{{let code=runtime::failure_code(&e);s.threw(e);return Err(code)}}",
                        program.strings[k as usize],
                        &*ty
                    )
                    .unwrap();
                }
                if let Op::Method(k, n) = op
                    && let Some((slot, keys)) = crate::vm::destination(&body.ops[pc + 1..])
                    && crate::values::updates(&program.strings[k as usize], n as usize)
                {
                    // As the VM does before the call.
                    match keys {
                        0 => writeln!(
                            source,
                            "runtime::release(&s.stack,{n},{:?},local_mut(&mut s.locals,base,{slot}));",
                            program.strings[k as usize]
                        ),
                        _ => writeln!(
                            source,
                            "local_mut(&mut s.locals,base,{slot}).release_path(&s.stack,{n},{:?},{keys});",
                            program.strings[k as usize]
                        ),
                    }
                    .unwrap();
                }
                if mistakes && let Some(null) = null(op) {
                    writeln!(source, "s.null({null});").unwrap();
                }
                // On its way out a failure notes who called.
                let passed = match throws || traced {
                    true => format!(".map_err(|e|runtime::called(e,({id},{pc}),s.depth))"),
                    false => String::new(),
                };
                let last = matches!(op, Op::Refine(..) | Op::Cast(_))
                    && crate::vm::follows_update(&body.ops, pc, &program.strings);
                if last {
                    source.push_str("s.updated=true;\n");
                }
                instruction(&mut source, program, op, operands, &passed, catches);
                if last {
                    source.push_str("s.updated=false;\n");
                }
                if patterns
                    && matches!(
                        op,
                        Op::Method(..)
                            | Op::Refine(..)
                            | Op::Boundary(_)
                            | Op::Parse(_)
                            | Op::Cast(_)
                            | Op::CastOwn(..)
                    )
                {
                    source.push_str("s.charge(regex::spent())?;\n");
                }
                pc += 1;
            }
            // What a function takes of the stack grows with its size. It is
            // called with half of the stack left, far more than this can take.
            if source.len() > 16 * 1024 * 1024 || source.len() - begin > 8 * 1024 * 1024 {
                return Err(crate::diagnostic(
                    "KS_NATIVE_LIMIT",
                    text!("Generated program too large"),
                ));
            }
        }
        // A reserved body, such as an interface method only its composing types
        // can call, has no instructions and so opened no arm.
        if !body.ops.is_empty() {
            source.push_str("}\n");
        }
        source.push_str("_=>return Err(\"KS_BRANCH\".into())}}");
        if guarded {
            // The handler may re-enter a loop this exception interrupted.
            let reset = if periodic.is_empty() {
                ""
            } else {
                "cycles=cycle::Cycle::default();"
            };
            let caught = if reads_ahead {
                "ahead::caught(s.depth,dest);"
            } else {
                ""
            };
            let spent = if patterns {
                "s.remaining=s.remaining.saturating_sub(regex::spent());"
            } else {
                ""
            };
            // A mistake in a value becomes one only for a handler that names
            // it. Two currencies are caught by any handler.
            let named = body.ops.iter().any(|op| matches!(op, Op::Guard(_, true)));
            let made = match named {
                true => {
                    "if let Err(code)=&result && s.thrown.is_none() && (guards.iter().any(|(_,all)|*all) || !guards.is_empty() && faults::any_catch(code)) {match s.mistake(code){Ok(value)=>s.thrown=value,Err(stop)=>return Err(stop.into())}}"
                }
                false => {
                    "if let Err(code)=&result && s.thrown.is_none() && !guards.is_empty() && faults::any_catch(code) {match s.mistake(code){Ok(value)=>s.thrown=value,Err(stop)=>return Err(stop.into())}}"
                }
            };
            write!(source, "}})(); {made} if let Some(value)=s.thrown.take(){{if let Some((height,dest))=faults::landing(&mut guards,&value){{{reset}{caught}{spent}runtime::handled();s.stack.truncate(height);s.stack.push(value);block=dest;continue}} s.thrown=Some(value);}}return result;}}").unwrap();
        }
        source.push_str("}\n");
    }
    if reads_ahead {
        source.push_str("fn resume(body:usize,pc:usize,locals:Vec<Val>){ let _memory=memory::enter(true); let mut state=State::new(locals); let _allowed=room::allow(state.remaining,check_deadline,answering); let s=&mut state; let _=match body {");
        for (id, _) in reached() {
            if !marked(program, id).is_empty() {
                write!(source, "{id}=>e{id}(s,0,pc),").unwrap();
            }
        }
        source.push_str("_=>Ok(())}; if THROWS { runtime::uncaught(\"\", None); } else { runtime::stood((0, 0)); } }\n");
    }
    // What a service of this program says when it starts.
    #[cfg(feature = "host")]
    let setup = match program.ahead.1 {
        0 => setup.to_owned(),
        seen => format!("system::at_start({seen}); {setup}"),
    };
    // The function of `log.send` has a thread that runs the program again.
    #[cfg(feature = "host")]
    let sends = program
        .bodies
        .iter()
        .flat_map(|b| &b.ops)
        .any(|op| matches!(*op, Op::Host(k) if program.strings[k].as_ref() == "hostSinkLine"));
    #[cfg(feature = "host")]
    let setup = match sends {
        true => format!(
            "{setup} system::sink(|| || dispatch({}, &[]).map_err(|e| e.0.to_string()));",
            program.bodies[0].slots
        ),
        false => setup.to_string(),
    };
    // A script with a `finally` tidies up when Ctrl+C stops it. A site does not.
    let setup = match mistakes {
        true => format!(
            "if !options.iter().any(|option| option == \"--serve\") {{ meter::tidy::watch(); }} {setup}"
        ),
        false => setup.to_string(),
    };
    // Without a call that can fail nothing has a caller to name.
    let calls = source[start..].contains("runtime::called(");
    writeln!(source, "const CALLS: bool = {calls};").unwrap();
    writeln!(
        source,
        // The first thread has whatever stack the system gives it.
        "fn main() {{ let run=std::thread::Builder::new().stack_size(runtime::STACK).spawn(||{{ let options=words::begin::<WANTS>(RULES.get_or_init(rules), {}); {setup} launch({},&options); }}); match run.map(std::thread::JoinHandle::join) {{ Ok(Ok(()))=>(), Ok(Err(_))=>std::process::exit(101), Err(_)=>{{ eprintln!(\"{{}}\", runtime::LIMIT); std::process::exit(3) }} }} }}",
        !setup.is_empty(),
        program.bodies[0].slots
    )
    .unwrap();
    Ok(source)
}

/// The layout of the `parallel` block this instruction marks (`arm.rs`).
fn layout(program: &Program, op: Op) -> Option<&[usize]> {
    #[cfg(feature = "host")]
    if let Op::Host(k) = op
        && let Some(marker) = program.strings[k].strip_prefix("#block:")
    {
        let id: usize = marker.split(':').next()?.parse().ok()?;
        return program.slots.get(id).map(Vec::as_slice);
    }
    let _ = (program, op);
    None
}

/// Where the entries of a body's marked blocks start: after each key.
fn marked(program: &Program, id: usize) -> BTreeSet<usize> {
    let ops = &program.bodies[id].ops;
    let after = |(pc, op): (usize, &Op)| layout(program, *op).map(|_| pc + 1);
    let starts = ops.iter().enumerate().filter_map(after);
    distinct(starts.filter(|pc| *pc < ops.len()))
}

// Bound speculative work and generated code growth. Larger assignments or
// callees, incoming branches and non-arithmetic effects keep the stack path.
const ASSIGNMENT_OPS: usize = 24;
const LEAF_OPS: usize = 8;

fn scalar_assignment(
    p: &Program,
    id: usize,
    pc: usize,
    blocks: &BTreeSet<usize>,
    operands: &mut Operands,
) -> Option<(String, usize)> {
    use Op::*;
    let ops = &p.bodies[id].ops;
    if !matches!(ops[pc], Load(_) | Int(_)) {
        return None;
    }
    let end = pc
        + ops[pc..]
            .iter()
            .take(ASSIGNMENT_OPS)
            .position(|op| matches!(op, Store(_)))?;
    if !matches!(ops[end - 1], AddInt | SubInt | MulInt | Call(..))
        || blocks.range(pc + 1..=end).next().is_some()
    {
        return None;
    }
    let mut run = Scalars {
        operands,
        code: "{\n".into(),
        depth: 0,
        batch: None,
        call: None,
    };
    run.expression(p, id, pc..end + 1, false)?;
    run.code.push_str("}\n");
    Some((run.code, end))
}

struct Scalars<'a> {
    operands: &'a mut Operands,
    code: String,
    depth: usize,
    batch: Option<Batch>,
    /// Where the function that is written out here was called.
    call: Option<(usize, usize)>,
}

// An effect-free range body can run in unboxed locals between deadline
// polls. Only complete iterations are committed. The original instructions
// still run at the first failing operation, inclusive endpoint or poll.
#[derive(Default)]
struct Batch {
    slots: BTreeSet<usize>,
    writes: BTreeSet<usize>,
    steps: usize,
    peak: usize,
    frame: Option<usize>,
}

fn range_batch(
    p: &Program,
    id: usize,
    pc: usize,
    blocks: &BTreeSet<usize>,
    no_host: bool,
    operands: &mut Operands,
) -> Option<String> {
    use Op::*;
    let ops = &p.bodies[id].ops;
    let advance = pc
        + ops[pc..]
            .iter()
            .take(ASSIGNMENT_OPS + 2)
            .position(|op| matches!(op, Advance(..)))?;
    let Advance(counter, bound, exit) = ops[advance] else {
        return None;
    };
    if exit != (advance + 2) as u32
        || !matches!(ops.get(advance + 1), Some(Jump(back)) if *back == pc)
        || blocks.range(pc + 1..exit as usize).next().is_some()
    {
        return None;
    }
    let mut begin = pc;
    if let RangeEnd(a, b, end) = ops[pc] {
        if (a, b, end) != (counter, bound, exit) {
            return None;
        }
        begin += 1;
    }
    let mut run = Scalars {
        operands,
        code: std::string::String::new(),
        depth: 0,
        batch: Some(Batch {
            slots: BTreeSet::from([counter as usize, bound as usize]),
            steps: begin - pc + 2, // optional RangeEnd, Advance and Jump
            ..Batch::default()
        }),
        call: None,
    };
    while begin < advance {
        let end = begin
            + ops[begin..advance]
                .iter()
                .position(|op| matches!(op, Store(_)))?;
        run.expression(p, id, begin..end + 1, false)?;
        begin = end + 1;
    }
    let batch = run.batch?;
    if batch.writes.is_empty()
        || batch.writes.contains(&(counter as usize))
        || batch.writes.contains(&(bound as usize))
    {
        return None;
    }

    let mut out = format!("if s.stack.len() + {} <= 65536", batch.peak);
    if let Some(slots) = batch.frame {
        write!(out, " && s.frame_fits({slots})").unwrap();
    }
    // Recent literal stores are candidates only. Guard *every* input in
    // case a branch or slot reuse changed it. Host code must keep polling.
    let literal = |slot| {
        ops[..pc]
            .windows(2)
            .rev()
            .take(ASSIGNMENT_OPS)
            .find_map(|pair| match pair {
                [Int(n), Store(i)] if *i == slot => Some(*n),
                _ => None,
            })
    };
    if no_host
        && batch.slots.iter().all(|&i| literal(i).is_some())
        && let Some((acc, value, cost)) =
            crate::vm::reduction::fold(p, &ops[pc..exit as usize], literal, crate::runtime::STEPS)
    {
        write!(out, " && s.remaining >= {cost}").unwrap();
        for &slot in &batch.slots {
            write!(
                out,
                " && matches!(s.locals[base+{slot}],Val::Int({}))",
                literal(slot)?
            )
            .unwrap();
        }
        writeln!(out, " {{s.remaining-={cost}; s.store_int(base+{acc},{value}); s.store_int(base+{counter},{});}}", literal(bound as usize)?).unwrap();
        return Some(out);
    }
    out.push_str(" && let (");
    for slot in &batch.slots {
        write!(out, "&Val::Int(mut r{slot}),").unwrap();
    }
    out.push_str(") = (");
    for slot in &batch.slots {
        write!(out, "&s.locals[base+{slot}],").unwrap();
    }
    // The distance is a u64 even for MIN..MAX. The smaller fuel budget
    // bounds the count on every platform and excludes the endpoint.
    let cost = batch.steps;
    writeln!(
        out,
        ") {{\nlet count = r{counter}.abs_diff(r{bound}).min((s.batch_steps()/{cost}) as u64);"
    )
    .unwrap();
    writeln!(out, "let delta = if r{counter}<r{bound} {{1}} else {{-1}};").unwrap();
    out.push_str("let mut done=0;\nwhile done<count {\n");
    for slot in &batch.slots {
        writeln!(out, "let v{slot}=r{slot};").unwrap();
    }
    out.push_str(&run.code);
    for slot in &batch.writes {
        writeln!(out, "r{slot}=v{slot};").unwrap();
    }
    writeln!(
        out,
        "r{counter}+=delta; done+=1;\n}}\ns.remaining-=done as usize*{cost};"
    )
    .unwrap();
    for slot in batch.writes.iter().chain([&(counter as usize)]) {
        writeln!(out, "s.store_int(base+{slot},r{slot});").unwrap();
    }
    out.push_str("}\n");
    Some(out)
}

impl Scalars<'_> {
    // t0, t1, ... are virtual stack entries. A failed integer extraction is
    // reported at the consuming operator, just as for a normal Load.
    fn expression(
        &mut self,
        p: &Program,
        id: usize,
        range: std::ops::Range<usize>,
        leaf: bool,
    ) -> Option<()> {
        use Op::*;
        let entry = self.depth;
        let ops = &p.bodies[id].ops;
        for pc in range {
            let d = self.depth;
            if let Some(batch) = &mut self.batch {
                batch.steps += 1;
                batch.peak = batch.peak.max(d);
            } else {
                writeln!(self.code, "s.tick_at({id},{pc},{d})?;").unwrap();
            }
            let rhs = match ops[pc] {
                Int(n) if self.batch.is_some() => self.operands.int(n),
                Int(n) => format!("Some({})", self.operands.int(n)),
                Load(i) if leaf => format!("arg{i}"),
                Load(i) => {
                    if let Some(batch) = &mut self.batch {
                        batch.slots.insert(i);
                        format!("v{i}")
                    } else {
                        format!(
                            "match local(&s.locals,base,{i}){{ Val::Int(n)=>Some(*n), _=>None }}"
                        )
                    }
                }
                Binary(k) if self.batch.is_some() && d >= entry + 2 && &*p.strings[k] == "%" => {
                    // Only integer operands reach a batch. On zero or MIN % -1
                    // replay the iteration to preserve the exact diagnostic.
                    writeln!(
                        self.code,
                        "let Some(t{0}) = t{0}.checked_rem(t{1}) else {{break}};",
                        d - 2,
                        d - 1
                    )
                    .unwrap();
                    self.depth -= 1;
                    continue;
                }
                AddInt | SubInt | MulInt if d >= entry + 2 => {
                    self.depth -= 2;
                    let method = checked_method(ops[pc]);
                    if self.batch.is_some() {
                        // A failed operation abandons this iteration before
                        // any writes, even if an earlier assignment succeeded.
                        let left = self.depth;
                        writeln!(
                            self.code,
                            "let Some(t{left}) = t{left}.{method}(t{}) else {{break}};",
                            left + 1
                        )
                        .unwrap();
                        self.depth += 1;
                        continue;
                    }
                    // The function that is written out here has a caller.
                    let failed = match self.call {
                        Some((id, pc)) => format!(
                            "ok_or_else(||runtime::called(\"KS_OVERFLOW\".into(),({id},{pc}),s.depth))"
                        ),
                        None => "ok_or(\"KS_OVERFLOW\")".into(),
                    };
                    format!(
                        "Some(t{}.ok_or(\"KS_TYPE\")?.{method}(t{}.ok_or(\"KS_TYPE\")?).{failed}?)",
                        d - 2,
                        d - 1
                    )
                }
                Call(target, layout) if !leaf => {
                    let callee = &p.bodies[target as usize];
                    let args = &p.slots[layout as usize];
                    if args.len() != callee.slots || args.len() > LEAF_OPS {
                        return None;
                    }
                    self.depth = d.checked_sub(args.len())?;
                    if let Some(batch) = &mut self.batch {
                        batch.frame = batch.frame.max(Some(callee.slots));
                    } else {
                        writeln!(self.code, "s.check_frame({})?;", callee.slots).unwrap();
                    }
                    for (index, slot) in args.iter().enumerate() {
                        writeln!(self.code, "let arg{slot}=t{};", self.depth + index).unwrap();
                    }
                    // A leaf cannot enter another frame, mutate locals, or
                    // observe the frame other than by loading its arguments.
                    self.call = (!p.places.is_empty()).then_some((id, pc));
                    self.expression(p, target as usize, 0..callee.ops.len().min(LEAF_OPS), true)?;
                    self.call = None;
                    continue;
                }
                Return
                    if leaf
                        && d == entry + 1
                        && matches!(ops[pc - 1], AddInt | SubInt | MulInt) =>
                {
                    return Some(());
                }
                Store(slot) if !leaf && d == 1 => {
                    if let Some(batch) = &mut self.batch {
                        batch.slots.insert(slot);
                        batch.writes.insert(slot);
                        writeln!(self.code, "let v{slot}=t0;").unwrap();
                        self.depth = 0;
                    } else {
                        writeln!(
                            self.code,
                            "s.store_int(base+{slot},t0.ok_or(\"KS_TYPE\")?);"
                        )
                        .unwrap();
                    }
                    return Some(());
                }
                _ => return None,
            };
            writeln!(self.code, "let t{}={rhs};", self.depth).unwrap();
            self.depth += 1;
        }
        None
    }
}

/// Whether an operand of `op` is null, for the handler of a mistake.
fn null(op: Op) -> Option<String> {
    let below = |n: usize| format!("s.holds_null({n})");
    Some(match op {
        Op::Field(..) | Op::Unary(_) => below(0),
        Op::Index => below(1),
        Op::Binary(_) | Op::Compare(_) => format!("{}||{}", below(0), below(1)),
        Op::Method(_, n) => below(n as usize),
        Op::LocalField(slot, ..) => format!("matches!(local(&s.locals,base,{slot}),Val::Null)"),
        _ => return None,
    })
}

fn checked_method(op: Op) -> &'static str {
    match op {
        Op::AddInt => "checked_add",
        Op::SubInt => "checked_sub",
        Op::MulInt => "checked_mul",
        _ => unreachable!(),
    }
}

#[cfg_attr(not(feature = "host"), allow(unused_variables))] // Only a host call asks `catches`.
fn instruction(
    code: &mut String,
    p: &Program,
    op: Op,
    operands: &mut Operands,
    passed: &str,
    catches: bool,
) {
    use Op::*;
    // A service knows where every failure began.
    let string = |i: usize| format!("{:?}", p.strings[i]);
    let text = match op {
        Int(n) if operands.separate => format!("Val::Int({})", operands.int(n)),
        Int(n) => format!("Val::Int({n})"),
        Float(n) => format!("Val::Float({n:?})"),
        Null => "Val::Null".into(),
        Bool(b) => format!("Val::Bool({b})"),
        String(i) => format!("Val::Str(values::Text::literal({}))", operands.text(p, i)),
        Literal(i) => format!("Val::literal({})?", string(i)),
        Load(i) => format!("local(&s.locals,base,{i}).clone()"),
        List(n) => format!("runtime::list(&mut s.stack,{n})?"),
        Map(n) => format!("runtime::map(&mut s.stack,{n})?"),
        MapAs(n, k) => format!("runtime::map_as(&mut s.stack,{n},s.rules[{k}].shape)?"),
        Mark => "{let v=s.pop()?;Val::Int(v.mark())}".into(),
        Where => "runtime::came(0,PLACES)".into(),
        Join(n) => format!("runtime::join(&mut s.stack,{n})?"),
        LocalField(slot, k, optional) => format!(
            "runtime::local_field(local(&s.locals,base,{slot}), {}, {optional}, s.stack.len())?",
            string(k as usize)
        ),
        Field(k, optional) => format!(
            "{{let v=s.pop()?; if {optional} && v==Val::Null{{v}}else{{v.field({})?}}}}",
            string(k)
        ),
        Index => "{let i=s.pop()?;s.pop()?.index(&i)?}".into(),
        #[cfg(feature = "host")]
        Host(k) if layout(p, op).is_some() => format!(
            "ahead::mark({},&{:?},s.depth,&s.locals[base..],&mut s.stack,s.remaining,||Some(std::sync::Arc::new(resume)))?",
            string(k),
            layout(p, op).unwrap()
        ),
        #[cfg(feature = "host")]
        Host(k) if &*p.strings[k] == "hostGuard" => {
            code.push_str("guard(s)?;\n");
            return;
        }
        #[cfg(feature = "host")]
        Host(k) => {
            // Random bytes are paid for before they are drawn.
            let pay = match &*p.strings[k] {
                "hostRandom" => "s.charge(system::random_steps(&s.stack))?;",
                _ => "",
            };
            // What came before the wait is over: a window may stay open.
            let renew = match &*p.strings[k] {
                "hostExtend" => {
                    "s.remaining=s.remaining.saturating_add_signed(system::gained_steps());s.next_check=State::next_check(s.remaining);room::renew(s.remaining);"
                }
                "hostOwnWait" => {
                    "s.remaining=step_budget();s.next_check=State::next_check(s.remaining);room::renew(s.remaining);"
                }
                _ => "",
            };
            let call = match catches {
                true => format!(
                    "match faults::outside({0},&mut s.stack,|stack|system::call({0},stack)){{Ok(v)=>v,Err((code,failure))=>{{if let Some(value)=&failure{{runtime::first(value,std::iter::once(s.location));}}s.thrown=failure;return Err(code)}}}}",
                    string(k)
                ),
                false => format!("system::call({}, &mut s.stack)?", string(k)),
            };
            format!("{{s.output.send()?;{pay}let value={call};{renew}value}}")
        }
        Method(k, n) => format!(
            "runtime::method(&mut s.stack,{}, {n}).inspect_err(|code|{{if code==\"KS_TYPE\"{{s.threw(runtime::type_error())}}}})?",
            string(k as usize)
        ),
        Handle(k) => format!("Val::Handle({}.into())", string(k)),
        IsStruct(k) => format!("{{let v=s.pop()?;Val::Bool(s.rules[{k}].holds(&v,&s.rules))}}"),
        Reproof(k, n) => format!(
            "{{let mut keys=Vec::new();for _ in 0..{n}{{keys.push(s.pop()?)}}keys.reverse();\
             let after=s.pop()?;let before=s.pop()?;refinement::reproof(&s.rules,{k},&before,after,&keys)}}"
        ),
        Refine(k, nullable, choice) => {
            format!(
                "{{let input=s.pop()?;refinement::refine(&s.rules,{k},input,{nullable},{choice})?}}"
            )
        }
        Boundary(k) => format!(
            "match runtime::boundary(s.pop()?,{},&s.rules)?{{Ok(v)=>v,Err(e)=>{{let code=runtime::failure_code(&e);s.threw(e);return Err(code)}}}}",
            string(k)
        ),
        CastChoice(k) => format!("runtime::choice(s.pop()?,{})?", string(k)),
        Parse(k) => format!("runtime::parse_op(s.pop()?,{},&s.rules)?", string(k)),
        OptionalField(k) => format!("runtime::optional_field(s.pop()?,{})?", string(k)),
        Cast(k) => format!("runtime::cast(s.pop()?,{},&s.rules)?", string(k)),
        CastOwn(k, words) => format!(
            "runtime::cast_own(s.pop()?,{},&s.rules,{})?",
            string(k as usize),
            string(words as usize)
        ),
        Unary(k) => format!("s.pop()?.unary({})?", string(k)),
        Binary(k) | Compare(k) => {
            use crate::values::Part;
            let name = match Part::of(&p.strings[k]) {
                Part::Equality => "equality",
                Part::Order => "order",
                Part::Member => "member",
                Part::Power => "power",
                Part::Arithmetic => "arithmetic",
            };
            format!("{{let r=s.pop()?;s.pop()?.{name}({},r)?}}", string(k))
        }
        AddInt | SubInt | MulInt => {
            let method = checked_method(op);
            format!(
                "{{let (Val::Int(r),Val::Int(l))=(s.pop()?,s.pop()?) else{{return Err(\"KS_TYPE\".into())}};Val::Int(l.{method}(r).ok_or(\"KS_OVERFLOW\")?)}}"
            )
        }
        Assert => "{if !boolean(&s.pop()?)?{return Err(\"KS_ASSERT\".into())}Val::Null}".into(),
        Closure(body, layout, signature) => format!(
            "{{let (v,cost)=s.methods.closure({body},{signature},s.rules.get({signature}).ok_or(\"KS_INSTRUCTION\")?,&s.locals[base..],&{:?})?;s.charge(cost)?;v}}",
            p.slots[layout as usize]
        ),
        _ => {
            let stmt = match op {
                Store(i) => format!("*local_mut(&mut s.locals,base,{i})=s.pop()?;"),
                Append(i) => format!(
                    "{{let more=s.pop()?;let held=s.pop()?;let null=matches!(held,Val::Null)||matches!(more,Val::Null);if let Err(code)=values::grow(local_mut(&mut s.locals,base,{i}),held,more){{s.null(null);Err(code)?;}}}}"
                ),
                SetPath(i, n) => {
                    let written = n & crate::values::WRITTEN != 0;
                    let n = n & !crate::values::WRITTEN;
                    format!(
                    "{{let v=s.pop()?;let at=s.stack.len().checked_sub({n}).ok_or(\"KS_STACK\")?;let mut cost=0;let done=local_mut(&mut s.locals,base,{i}).set_path(&s.stack[at..],v,&mut cost,{written});if done.is_err(){{let null=local_mut(&mut s.locals,base,{i}).null_on(&s.stack[at..]);s.null(null);}}s.stack.truncate(at);s.charge(cost)?;done?;}}"
                )
                }
                Clear(start, end) => {
                    format!("s.locals[base+{start}..base+{end}].fill(Val::Null);")
                }
                Pop => "s.pop()?;".into(),
                Echo => "let v=s.pop()?;s.output.echo(v)?;".into(),
                Jump(d) => format!("block={d};continue;"),
                Cached(slot, end) => format!(
                    "if let Some(Some(v))=s.constants.get({slot}){{s.stack.push(v.clone());block={end};continue}}"
                ),
                Keep(slot) => format!(
                    "{{if s.constants.len()<={slot}{{s.constants.resize({slot}+1,None);}}s.constants[{slot}]=s.stack.last().cloned();}}"
                ),
                BranchFalse(d) => format!("if !boolean(&s.pop()?)?{{block={d};continue}}"),
                KeepTrue(d) | KeepFalse(d) | KeepValue(d) => {
                    let cond = match op {
                        KeepTrue(_) => "boolean(s.top()?)?",
                        KeepFalse(_) => "!boolean(s.top()?)?",
                        _ => "!matches!(s.top()?,Val::Null)",
                    };
                    format!("if {cond}{{block={d};continue}}s.pop()?;")
                }
                RangeEnd(a, b, d) => {
                    format!("if local(&s.locals,base,{a})==local(&s.locals,base,{b}){{block={d};continue}}")
                }
                Advance(a, b, d) => format!(
                    "if !runtime::advance(&mut s.locals[base..],{a},{b})?{{block={d};continue}}"
                ),
                Group(layout, required) => format!(
                    "runtime::group(&mut s.locals[base..],&{:?},{required})?;",
                    p.slots[layout]
                ),
                AssertBool => "boolean(s.top()?)?;".into(),
                Attach(id, body, layout) => format!(
                    "{{let cost=s.methods.attach(s.stack.last_mut().ok_or(\"KS_STACK\")?,{id},{body},&s.locals[base..],&{:?})?;s.charge(cost)?;}}",
                    p.slots[layout as usize]
                ),
                Apply(count) => format!("apply(s,{count}){passed}?;"),
                Back(layout) => format!("BACK.set((base,&{:?}));", p.slots[layout]),
                Invoke(id, layout, required) => {
                    format!("invoke(s,{id},&{:?},{required}){passed}?;", p.slots[layout as usize])
                }
                Call(id, layout) => format!(
                    "{{let next=s.enter({}, &{:?})?;let result=f{id}(s,next);s.leave(next);result{passed}?;}}",
                    p.bodies[id as usize].slots, p.slots[layout as usize]
                ),
                Guard(d, all) => format!("guards.push(((s.stack.len(),{d}),{all}));"),
                Unguard => "guards.pop().ok_or(\"KS_STACK\")?;".into(),
                NotSql => "s.stack.last().ok_or(\"KS_STACK\")?.not_sql()?;".into(),
                Unwritten(_, name) => format!("return Err(problems::untyped({}).into());", string(name as usize)),
                Fail(k) => format!("return Err({}.to_string().into());", string(k)),
                Raise => {
                    "let (value,code)=runtime::raise(s.pop()?,std::iter::once(s.location))?;s.thrown=Some(value);return Err(code);"
                        .into()
                }
                Return | Halt => "return Ok(());".into(),
                _ => unreachable!(),
            };
            writeln!(code, "{stmt}").unwrap();
            return;
        }
    };
    writeln!(code, "{{let value={text}; s.push(value);}}").unwrap();
}
