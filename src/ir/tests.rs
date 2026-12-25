use super::*;
use crate::{
    compiler::Compiled,
    vm::{Fault, Op, Program},
};
use codec::{DIGEST, digest, read, write};
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

fn compiled(source: &str) -> Compiled {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "ks-ir-{}-{}.kscript",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, source).unwrap();
    let modules = crate::modules::load(&path, true);
    fs::remove_file(&path).unwrap();
    crate::compiler::compile(&modules.unwrap()).unwrap()
}

fn lowered(source: &str) -> Checked<Module> {
    lower::lower(&compiled(source), |_| source.len() as u32)
}

fn module(source: &str) -> Module {
    lowered(source).unwrap()
}

/// Bytes changed on purpose, with a digest that matches again.
fn seal(mut bytes: Vec<u8>) -> Vec<u8> {
    let sum = digest(&bytes);
    bytes[DIGEST].copy_from_slice(&sum);
    bytes
}

type Outcome = Result<String, (String, u32, u32)>;

fn direct(compiled: &Compiled) -> Outcome {
    compiled.program.run().map_err(|fault| {
        let code = fault.code.clone();
        let at = compiled.diagnostic(fault);
        let at = |key: &str| at[key].as_u64().unwrap() as u32;
        (code, at("start"), at("end"))
    })
}

fn portable(module: &Module) -> Outcome {
    let (program, origins) = lower::raise(module);
    program.run().map_err(|Fault { code, body, pc, .. }| {
        let map = module.map.as_ref().unwrap();
        let (start, end) = map.functions[body].spans[origins[body][pc]];
        (code, start, end)
    })
}

const FIB: &str = r#"
fn fib(n: int): int {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}
echo fib(12)
"#;
const MIXED: &str = r#"
fn half(x: float): float => x / 2.0
fn pick(ok: bool, a: string, b: string?): string => ok ? a : b ?? "none"
fn show(n: int): int {
    echo "n {n}"
    return n
}
var total = 0
for i in 0..10 { total = total + i * 2 }
for j in 0..=3 {
    if j == 2 { continue }
    total += j
}
let s = "x" + "y"
echo "{s} {total} {half(3.0)}"
echo pick(false, "a", null) + pick(false, "a", "b") + pick(true, "a", null)
echo -total % 7 + show(4)
echo not (total > 3 and s == "xy") or 1.5 <= 2
while total > 90 { total -= 1 }
echo total
"#;
/// Long enough for the VM to fold its loops, which a step budget turns off.
const LOOPS: &str = r#"
var sum = 0
for i in 0..5000 { sum = sum + i * 3 }
echo sum
var x = 1
for i in 0..5000 { x = (x * 7 + 3) % 11 }
echo x
var n = 0
for i in 0..300 {
    for j in 0..300 { n = n + 1 }
}
echo n
var last = ""
for i in 0..=500 { last = "item {i}" }
echo last
"#;
const FAULTS: &[(&str, &str)] = &[
    (
        "var n = 9223372036854775807\necho 1\nn = n + 1\necho n",
        "KS_OVERFLOW",
    ),
    (
        "fn f(a: int, b: int): int => a % b\necho 1\necho f(1, 0)",
        "KS_DIV_ZERO",
    ),
    (
        "fn f(n: int): int => f(n + 1)\necho f(0)",
        "KS_RESOURCE_LIMIT",
    ),
    (
        "fn f(n: float): float => 1.0 / n\necho f(0.0)",
        "KS_DIV_ZERO",
    ),
];

#[test]
fn encoded_programs_run_as_the_checked_program_does() {
    for source in [FIB, MIXED, LOOPS]
        .into_iter()
        .chain(FAULTS.iter().map(|f| f.0))
    {
        let compiled = compiled(source);
        let module = module(source);
        let bytes = write(&module).unwrap();
        let decoded = read(&bytes).unwrap();
        assert_eq!(decoded, module);
        assert_eq!(write(&decoded).unwrap(), bytes);
        assert_eq!(portable(&decoded), direct(&compiled), "{source}");
    }
    for (source, code) in FAULTS {
        assert_eq!(portable(&module(source)).unwrap_err().0, *code);
    }
}

// The same budget must stop both programs at the same instruction.
#[cfg(feature = "host")]
#[test]
fn every_step_budget_gives_the_same_outcome() {
    for source in [MIXED, FAULTS[0].0] {
        let compiled = compiled(source);
        let module = module(source);
        let mut stopped = 0;
        for steps in 1..400 {
            let flags = ["--deadline", "60", "--steps", &steps.to_string()].map(str::to_owned);
            crate::system::configure(&flags).unwrap();
            let expected = direct(&compiled);
            stopped += u32::from(matches!(&expected, Err(e) if e.0 == "KS_STEP_LIMIT"));
            assert_eq!(portable(&module), expected, "{steps}");
        }
        assert!(stopped > 5);
    }
    crate::system::configure(&[]).unwrap();
}

#[test]
fn a_program_outside_the_slice_is_refused_by_name() {
    for (source, what) in [
        ("echo [1, 2]", "instruction"),
        ("fn f(n: any): int => 1\necho f(1)", "signature"),
        ("fn f(n: int = 1): int => n\necho f()", "signature"),
        ("echo 2 ** 3", "operator"),
        ("echo \"a\"->toJson()", "instruction"),
    ] {
        assert_eq!(lowered(source), Err(Reject::Unsupported(what)), "{source}");
    }
}

/// Bytes written by version 1.0. A change here breaks every module already
/// written: add an operation or an optional section instead.
#[test]
fn version_one_bytes_are_the_same_on_every_machine() {
    let recorded: Vec<u8> = include_str!("v1.0.hex")
        .split_whitespace()
        .flat_map(|line| line.as_bytes().chunks(2))
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let bytes = write(&module(MIXED)).unwrap();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert!(bytes == recorded, "{hex}");
    assert_eq!(
        portable(&read(&recorded).unwrap()),
        direct(&compiled(MIXED))
    );
}

#[test]
fn operation_numbers_are_unique_and_never_reused() {
    let mut ids: Vec<u16> = OPERATIONS.iter().map(|&(id, _)| id).collect();
    ids.extend(RETIRED);
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

/// Adds a section after the ones version 1.0 writes.
fn with_section(mut bytes: Vec<u8>, id: u32, flags: u32) -> Vec<u8> {
    bytes[24] += 1;
    for n in [id, flags, 3] {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    bytes.extend_from_slice(b"new");
    seal(bytes)
}

#[test]
fn an_older_reader_takes_only_what_it_understands() {
    let old = write(&module(FIB)).unwrap();
    let with = |at: usize, byte: u8| {
        let mut bytes = old.clone();
        bytes[at] = byte;
        read(&seal(bytes)).map(|_| ())
    };
    assert_eq!(with(8, 2), Err(Reject::Version));
    assert_eq!(with(10, 1), Ok(()));
    assert_eq!(with(12, 1), Err(Reject::HostAbi));
    assert_eq!(with(16, 1), Err(Reject::Feature));
    assert_eq!(with(23, 128), Err(Reject::Feature));
    // Newer output: skipped when it is only extra information.
    assert_eq!(read(&with_section(old.clone(), 9, 0)), Ok(module(FIB)));
    for (id, flags) in [(9, 1), (9, 2), (3, 0), (2, 1)] {
        let bytes = with_section(old.clone(), id, flags);
        assert_eq!(read(&bytes), Err(Reject::Section), "{id} {flags}");
    }
    // An operation from a later minor version.
    let mut bytes = old.clone();
    let halt = bytes.windows(2).position(|w| w == 137u16.to_le_bytes());
    bytes[halt.unwrap()..][..2].copy_from_slice(&500u16.to_le_bytes());
    assert_eq!(read(&seal(bytes)), Err(Reject::Operation(500)));
}

#[test]
fn damage_is_found_before_anything_is_decoded() {
    let bytes = write(&module(FIB)).unwrap();
    for at in 0..bytes.len() {
        let mut changed = bytes.clone();
        changed[at] ^= 1;
        assert!(read(&changed).is_err(), "{at}");
        assert!(read(&bytes[..at]).is_err(), "{at}");
        if at >= DIGEST.end {
            assert!(read(&seal(bytes[..at].to_vec())).is_err(), "{at}");
        }
    }
    let mut longer = bytes;
    longer.push(0);
    assert_eq!(read(&seal(longer)), Err(Reject::Encoding));
    assert_eq!(read(&vec![0; MAX_BYTES + 1]), Err(Reject::Limit));
}

/// Every change to a sealed file is refused or still a well-typed module that
/// reads back the same. The digest does not stop a deliberate change.
#[test]
fn resealed_changes_never_escape_the_verifier() {
    let mut accepted = 0;
    for source in [FIB, MIXED] {
        let bytes = write(&module(source)).unwrap();
        for at in DIGEST.end..bytes.len() {
            for byte in [0, 1, 0xff, bytes[at].wrapping_add(1)] {
                let mut changed = bytes.clone();
                changed[at] = byte;
                let changed = seal(changed);
                let Ok(module) = read(&changed) else {
                    continue;
                };
                accepted += 1;
                let again = write(&module).unwrap();
                assert!(read(&again).as_ref() == Ok(&module), "{at} {byte}");
                // Only a source map renamed to an unknown optional section
                // is skipped.
                assert!(again == changed || module.map.is_none(), "{at} {byte}");
                // Accepted code must not trip the VM's own integrity checks.
                #[cfg(feature = "host")]
                {
                    let flags = ["--deadline", "60", "--steps", "2000"].map(str::to_owned);
                    crate::system::configure(&flags).unwrap();
                    if let Err(Fault { code, .. }) = lower::raise(&module).0.run() {
                        let internal = ["KS_STACK", "KS_INSTRUCTION", "KS_TYPE", "KS_EXPECT_BOOL"];
                        assert!(!internal.contains(&&*code), "{at} {byte}: {code}");
                    }
                }
            }
        }
    }
    assert!(accepted > 100, "{accepted}");
    #[cfg(feature = "host")]
    crate::system::configure(&[]).unwrap();
}

#[test]
fn forged_counts_are_refused_before_allocation() {
    let bytes = write(&module(FIB)).unwrap();
    // Every aligned or unaligned count becomes the largest one.
    for at in DIGEST.end..bytes.len() - 4 {
        let mut changed = bytes.clone();
        changed[at..at + 4].fill(0xff);
        // Constants may hold any value. Everything else is out of range.
        if let Ok(module) = read(&seal(changed)) {
            assert_eq!(module.functions.len(), 2);
        }
    }
    let functions = module(FIB).functions;
    let refused = |change: &dyn Fn(&mut Module)| {
        let mut module = module(FIB);
        change(&mut module);
        write(&module).unwrap_err()
    };
    assert_eq!(
        refused(&|m| m.functions = vec![functions[1].clone(); MAX_FUNCTIONS + 1]),
        Reject::Limit
    );
    assert_eq!(
        refused(&|m| m.functions[0].slots = MAX_SLOTS as u32 + 1),
        Reject::Limit
    );
    assert_eq!(
        refused(&|m| m.functions[0].blocks[0].code = vec![Inst::Null; MAX_STACK + 2]),
        Reject::Limit
    );
    // What the reader would refuse, the writer does not write.
    assert_eq!(
        refused(&|m| m.functions[1].blocks[1].stack = vec![Ty::INT; MAX_STACK + 1]),
        Reject::Limit
    );
    assert_eq!(
        refused(&|m| m.map.as_mut().unwrap().modules = vec![500; MAX_FUNCTIONS + 1]),
        Reject::Limit
    );
    // Small in the file, long to check.
    assert_eq!(
        refused(&|m| {
            let f = &mut m.functions[0];
            f.slots = MAX_SLOTS as u32;
            f.blocks.truncate(1);
            f.blocks[0].locals = vec![Ty::UNSET; MAX_SLOTS];
            f.blocks[0].code = vec![Inst::Clear(0, MAX_SLOTS as u32); 10_000];
        }),
        Reject::Limit
    );
}

fn function(params: &[Ty], result: Ty, slots: u32, code: &[Inst]) -> Function {
    let mut locals = params.to_vec();
    locals.resize(slots as usize, Ty::UNSET);
    Function {
        effects: 0,
        params: params.to_vec(),
        result,
        slots,
        blocks: vec![Block {
            locals,
            stack: vec![],
            code: code.to_vec(),
        }],
    }
}

fn check(functions: Vec<Function>) -> Checked<()> {
    verify::module(&Module {
        strings: vec!["a".into()],
        functions,
        map: None,
    })
}

#[test]
fn ill_formed_code_is_refused() {
    use Inst::*;
    let entry = |code: &[Inst]| check(vec![function(&[], Ty::NULL, 1, code)]);
    for (code, expected) in [
        (&[Halt][..], Ok(())),
        (&[], Err(Reject::Flow)),
        (&[Null], Err(Reject::Flow)),
        (&[Pop, Halt], Err(Reject::Flow)),
        (&[Null, Halt], Err(Reject::Flow)),
        (&[Halt, Halt], Err(Reject::Flow)),
        (&[Null, Return], Err(Reject::Flow)),
        (&[Fall], Err(Reject::Flow)),
        (&[Jump(0)], Ok(())),
        (&[Jump(1)], Err(Reject::Flow)),
        (&[Jump(u32::MAX)], Err(Reject::Flow)),
        (&[Null, Jump(0)], Err(Reject::Flow)),
        (&[RangeEnd(0, 0, 0)], Err(Reject::Type)),
        (&[Load(0), Pop, Halt], Err(Reject::Type)),
        (&[Load(1), Pop, Halt], Err(Reject::Flow)),
        (&[Null, Store(1), Halt], Err(Reject::Flow)),
        (&[Clear(0, 2), Halt], Err(Reject::Flow)),
        (&[Clear(1, 0), Halt], Err(Reject::Flow)),
        (&[Text(1), Pop, Halt], Err(Reject::Flow)),
        (&[Join(1), Pop, Halt], Err(Reject::Flow)),
        (&[Float(f64::NAN), Pop, Halt], Err(Reject::Encoding)),
        (&[Int(1), Null, AddInt, Pop, Halt], Err(Reject::Type)),
        (&[Int(1), Text(0), Add, Pop, Halt], Err(Reject::Type)),
        (&[Int(1), Text(0), Less, Pop, Halt], Err(Reject::Type)),
        (&[Int(1), Not, Pop, Halt], Err(Reject::Type)),
        (&[Int(1), Convert(Ty::TEXT), Pop, Halt], Err(Reject::Type)),
        (&[Int(1), Convert(Ty::UNSET), Pop, Halt], Err(Reject::Type)),
        (&[Call(0), Pop, Halt], Err(Reject::Flow)),
        (&[Call(1), Pop, Halt], Err(Reject::Flow)),
        // A read after the slot was cleared.
        (
            &[Null, Store(0), Clear(0, 1), Load(0), Pop, Halt],
            Err(Reject::Type),
        ),
    ] {
        assert_eq!(entry(code), expected, "{code:?}");
    }
    // A range that ends at or before its own header.
    let range = |exit| {
        let mut f = function(&[], Ty::NULL, 1, &[Int(1), Store(0), Fall]);
        for code in [vec![RangeEnd(0, 0, exit)], vec![Halt]] {
            f.blocks.push(Block {
                locals: vec![Ty::INT],
                stack: vec![],
                code,
            });
        }
        check(vec![f])
    };
    assert_eq!([range(2), range(1)], [Ok(()), Err(Reject::Flow)]);
    // Calls and results keep their declared types.
    let call = |arg: Inst, result: Inst| {
        check(vec![
            function(&[], Ty::NULL, 0, &[arg, Call(1), Pop, Halt]),
            function(&[Ty::INT.nullable()], Ty::TEXT, 1, &[result, Return]),
        ])
    };
    assert_eq!(call(Int(1), Text(0)), Ok(()));
    assert_eq!(call(Null, Text(0)), Ok(()));
    assert_eq!(call(Bool(true), Text(0)), Err(Reject::Type));
    assert_eq!(call(Int(1), Int(1)), Err(Reject::Type));
    // A block may not claim a local its callers do not set.
    let mut forged = function(&[], Ty::NULL, 1, &[Load(0), Pop, Halt]);
    forged.blocks[0].locals[0] = Ty::INT;
    assert_eq!(check(vec![forged]), Err(Reject::Type));
}

#[test]
fn hidden_effects_and_bad_source_maps_are_refused() {
    let refused = |change: &dyn Fn(&mut Module)| {
        let mut module = module(MIXED);
        change(&mut module);
        write(&module)
    };
    let full = module(MIXED);
    // `show` prints, so it and the entry say so. The others stay pure.
    let effects: Vec<u32> = full.functions.iter().map(|f| f.effects).collect();
    assert_eq!(effects, [OUTPUT, 0, 0, OUTPUT]);
    assert_eq!(
        refused(&|m| m.functions[3].effects = 0),
        Err(Reject::Effect)
    );
    assert_eq!(
        refused(&|m| m.functions[1].effects = OUTPUT),
        Err(Reject::Effect)
    );
    assert_eq!(
        refused(&|m| m.functions[0].effects |= 2),
        Err(Reject::Effect)
    );
    // Through a call alone.
    let code = [Inst::Call(1), Inst::Pop, Inst::Halt];
    let mut printing = function(
        &[],
        Ty::NULL,
        0,
        &[Inst::Null, Inst::Echo, Inst::Null, Inst::Return],
    );
    printing.effects = OUTPUT;
    let functions = vec![function(&[], Ty::NULL, 0, &code), printing];
    assert_eq!(check(functions), Err(Reject::Effect));

    let map = |change: &dyn Fn(&mut SourceMap)| refused(&|m| change(m.map.as_mut().unwrap()));
    for refused in [
        map(&|s| s.functions.truncate(1)),
        map(&|s| s.functions[0].module = 1),
        map(&|s| s.functions[0].spans.truncate(1)),
        map(&|s| s.functions[0].spans[0] = (2, 1)),
        map(&|s| s.functions[0].spans[0] = (0, u32::MAX)),
    ] {
        assert_eq!(refused, Err(Reject::SourceMap));
    }
    assert!(refused(&|m| m.map = None).is_ok());
}

/// The raised program is the compiler's own, less code no path reaches.
#[test]
fn raising_gives_back_the_same_instructions() {
    let shape = |program: &Program, op: &Op| match *op {
        Op::String(k) | Op::Binary(k) | Op::Unary(k) | Op::Cast(k) => {
            let name = format!("{op:?}");
            format!("{} {}", name.split('(').next().unwrap(), program.strings[k])
        }
        Op::Jump(_)
        | Op::BranchFalse(_)
        | Op::KeepTrue(_)
        | Op::KeepFalse(_)
        | Op::KeepValue(_)
        | Op::RangeEnd(..)
        | Op::Advance(..)
        | Op::Call(..) => format!("{op:?}").split('(').next().unwrap().to_owned(),
        op => format!("{op:?}"),
    };
    let original = compiled(MIXED).program;
    let (raised, _) = lower::raise(&module(MIXED));
    for (before, after) in original.bodies.iter().zip(&raised.bodies) {
        assert_eq!(before.slots, after.slots);
        let mut before = before.ops.iter().map(|op| shape(&original, op));
        for op in &after.ops {
            let op = shape(&raised, op);
            assert!(before.any(|other| other == op), "{op}");
        }
    }
}

#[test]
fn a_run_does_not_pay_for_the_matching_of_the_one_before() {
    let program = compiled("echo \"a\"->matches(/a/)").program;
    crate::regex::SPENT.set(usize::MAX);
    assert_eq!(program.run().unwrap(), "true\n");
}
