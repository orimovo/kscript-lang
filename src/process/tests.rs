#![cfg(unix)]
use super::*;
use crate::{service::Service, system::Reply};
use std::{
    fs,
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    sync::{Barrier, Mutex},
};

/// Takes one request and answers it with the code in `n`.
const REPLY: &str = r#"read -r request
printf "\\00$((4+${#n}))\\000\\000\\000\\00${#n}\\000\\000\\000%s" "$n"
"#;

/// A folder with programs of its own.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(label: &str) -> Self {
        let name = format!("ks-start-{label}-{}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn program(&self, name: &str, script: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }
}

/// One test of this file at a time, also where all share a process: the
/// limit on programs at once is one number for all of them.
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn within(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

/// What the program printed.
fn printed(path: &Path) -> Checked<String> {
    let args = Val::List(Shared::new(vec![]));
    let ended = invoke(path, &args, within(30), Some("x".into()), BTreeMap::new())?;
    let Val::Map(fields) = ended else { panic!() };
    match &fields["output"] {
        Val::Str(text) => Ok(text.trim().to_owned()),
        _ => panic!(),
    }
}

/// The code a new provider answers with.
fn answered(path: &Path) -> Checked<String> {
    let fields = Val::List(Shared::new(vec![Val::Str("x\n".into())]));
    match Service::default().call(path, &fields, false, within(30))? {
        Reply::Provider(code, ..) => Ok(code),
        _ => panic!(),
    }
}

// A program that holds the pipe of another keeps the caller of that one
// waiting, so none may get one: each lists the pipes it was started with.
#[test]
fn programs_started_at_once_hold_no_pipe_of_each_other() {
    let _alone = alone();
    let folder = Folder::new("pipes");
    let count = r#"n=0; f=3
while [ $f -le 40 ]; do [ -p /dev/fd/$f ] && n=$((n+1)); f=$((f+1)); done
"#;
    let plain = folder.program("plain", &format!("{count}read -r request\necho $n\n"));
    let provider = folder.program("provider", &format!("{count}{REPLY}"));
    // What the test itself was started with reaches every program.
    let own = printed(&plain);
    assert!(own.is_ok(), "{own:?}");
    assert_eq!(answered(&provider), own);
    let (others, gate) = (Mutex::new(vec![]), Barrier::new(8));
    thread::scope(|scope| {
        for index in 0..8 {
            let (own, gate, others) = (&own, &gate, &others);
            let (plain, provider) = (&plain, &provider);
            // No panic in here: the rest would wait at the gate for ever.
            scope.spawn(move || {
                for _ in 0..40 {
                    gate.wait();
                    let found = loop {
                        match [printed, answered][index % 2]([plain, provider][index % 2]) {
                            // The one before may still be on its way out.
                            Err(LIMIT) => thread::sleep(Duration::from_millis(1)),
                            found => break found,
                        }
                    };
                    if found != *own {
                        others.lock().unwrap().push(found);
                    }
                }
            });
        }
    });
    assert_eq!(others.into_inner().unwrap(), []);
}

// A program that holds a connection keeps its client waiting after the host has
// closed it, so none started as one is taken may get it.
#[test]
fn a_program_started_as_a_connection_is_taken_does_not_hold_it() {
    let _alone = alone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let mut held = 0;
    for _ in 0..10 {
        thread::scope(|scope| {
            // Each waits for its input, so it keeps what it was started with.
            let starts: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        let cat = || {
                            let mut command = Command::new("/bin/cat");
                            command.stdin(Stdio::piped()).stdout(Stdio::null());
                            start(&mut command).unwrap()
                        };
                        (0..25).map(|_| cat()).collect::<Vec<_>>()
                    })
                })
                .collect();
            while held == 0 && starts.iter().any(|one| !one.is_finished()) {
                let mut client = TcpStream::connect(address).unwrap();
                drop(accept_next(&listener).unwrap());
                let patience = Some(Duration::from_secs(1));
                client.set_read_timeout(patience).unwrap();
                held += usize::from(!matches!(client.read(&mut [0]), Ok(0)));
            }
            for one in starts {
                for mut child in one.join().unwrap() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        });
    }
    assert_eq!(held, 0, "a program holds a connection that the host closed");
}

// Starts can take turns, but only for the start: a program that runs on must
// not keep the next one waiting.
#[test]
fn a_start_does_not_wait_for_a_program_that_runs() {
    let _alone = alone();
    let folder = Folder::new("turns");
    // It ends by itself, so a start that does wait fails here and not never.
    let long = folder.program(
        "long",
        "read -r request; echo > running; n=0\n\
         while [ ! -e go ] && [ $n -lt 300 ]; do sleep 0.02; n=$((n+1)); done\necho done\n",
    );
    let quick = folder.program("quick", "read -r request; echo quick\n");
    let provider = folder.program("provider", &format!("n=q\n{REPLY}"));
    let first = thread::spawn(move || printed(&long));
    while !folder.0.join("running").exists() && !first.is_finished() {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(printed(&quick).as_deref(), Ok("quick"));
    assert_eq!(answered(&provider).as_deref(), Ok("q"));
    assert!(!first.is_finished());
    fs::write(folder.0.join("go"), "").unwrap();
    assert_eq!(first.join().unwrap().as_deref(), Ok("done"));
}

// Each program that runs takes two threads that read what it prints, so eight
// run at once and a ninth is refused until one of them has ended.
#[test]
fn a_ninth_program_at_once_is_refused() {
    let _alone = alone();
    let folder = Folder::new("limit");
    // It ends by itself, so a missed signal fails here and not never.
    let long = folder.program(
        "long",
        "read -r request; echo > running-$$; n=0\n\
         while [ ! -e go ] && [ $n -lt 500 ]; do sleep 0.02; n=$((n+1)); done\necho done\n",
    );
    let quick = folder.program("quick", "read -r request; echo quick\n");
    let running = || fs::read_dir(&folder.0).unwrap().count() - 2;
    thread::scope(|scope| {
        let held: Vec<_> = (0..8).map(|_| scope.spawn(|| printed(&long))).collect();
        while running() < 8 && !held.iter().any(|one| one.is_finished()) {
            thread::sleep(Duration::from_millis(5));
        }
        let ninth = printed(&quick);
        fs::write(folder.0.join("go"), "").unwrap();
        assert_eq!(ninth, Err(LIMIT));
        for one in held {
            assert_eq!(one.join().unwrap().as_deref(), Ok("done"));
        }
    });
    // A place comes free when the threads of an ended program are gone.
    let mut after = printed(&quick);
    for _ in 0..2000 {
        if after != Err(LIMIT) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
        after = printed(&quick);
    }
    assert_eq!(after.as_deref(), Ok("quick"));
}

fn map(fields: &[(&str, Val)]) -> Val {
    let fields = fields
        .iter()
        .map(|(name, value)| ((*name).into(), value.clone()));
    Val::Map(Shared::new(fields.collect()))
}

fn list(items: &[&str]) -> Val {
    Val::List(Shared::new(items.iter().map(|item| text(item)).collect()))
}

fn text(value: &str) -> Val {
    Val::Str(value.into())
}

/// A program run as a script asks for it: `code output`.
fn asked(args: &[&str], how: &[(&str, Val)]) -> Result<String, String> {
    let mut stack = vec![list(args), Val::Duration(30_000), map(how)];
    let ended = crate::system::call("hostProcess", &mut stack)?;
    let field = |name| ended.field(name).unwrap();
    match (field("code"), field("output")) {
        (Val::Int(code), Val::Str(output)) => Ok(format!("{code} {}", output.trim())),
        other => panic!("{other:?}"),
    }
}

fn configured(flags: &[&str]) -> Result<(), String> {
    let flags: Vec<_> = flags.iter().map(|flag| flag.to_string()).collect();
    crate::system::configure(&flags)
}

/// Shows its folder, its variables by name and what it reads.
const LOOK: &str = "echo \"${PWD##*/}|$A|$PRIVATE|$(cat)|$1\"\n";

// Windows is content with any case, and so must the name of a flag be.
#[test]
fn a_file_gives_its_name_without_the_ending_of_the_system() {
    for (file, ending, name) in [
        ("git.exe", ".exe", "git"),
        ("GIT.EXE", ".exe", "GIT"),
        ("git", "", "git"),
        ("git.exe", "", "git.exe"),
        (".exe", ".exe", ".exe"),
        ("é", ".exe", "é"),
        ("aé.ex", ".exe", "aé.ex"),
    ] {
        assert_eq!(named_by(file, ending), name, "{file}");
    }
}

#[test]
fn a_script_names_one_of_the_granted_programs() {
    let _alone = alone();
    let folder = Folder::new("named");
    let one = folder.program("one", "echo first");
    let two = folder.program("Two Words", "echo second");
    let [one, two] = [&one, &two].map(|path| path.to_str().unwrap());
    let named = |name| [("program", text(name))];
    let given = format!("own-1.x_y={two}");
    configured(&["--exec", one, "--exec", two, "--exec", &given]).unwrap();
    assert_eq!(asked(&[], &named("one")).as_deref(), Ok("0 first"));
    assert_eq!(asked(&[], &named("Two Words")).as_deref(), Ok("0 second"));
    assert_eq!(asked(&[], &named("own-1.x_y")).as_deref(), Ok("0 second"));
    for how in [&named("sh")[..], &named("")[..], &named(one)[..], &[]] {
        assert_eq!(asked(&[], how), Err("KS_PROGRAM".into()), "{how:?}");
    }
    // The only one needs no name, and one that is given has to fit.
    configured(&["--exec", &given]).unwrap();
    assert_eq!(asked(&[], &[]).as_deref(), Ok("0 second"));
    assert_eq!(asked(&[], &named("Two Words")), Err("KS_PROGRAM".into()));
    configured(&[]).unwrap();
    for how in [&named("one")[..], &[]] {
        assert_eq!(asked(&[], how), Err(DENIED.into()));
    }
    let twice = format!("one={two}");
    let [capital, none, relative, space] =
        ["Two", "", "x=relative/two", "a b"].map(|name| format!("{name}={two}"));
    for flags in [
        &["--exec", one, "--exec", one][..],
        &["--exec", one, "--exec", &twice],
        &["--exec", &capital],
        &["--exec", &none],
        &["--exec", &relative],
        &["--exec", &space],
        &["--exec", "one=one"],
        &["--exec", "one="],
        &["--exec", "one"],
        &["--exec", &given, "--edit", folder.0.to_str().unwrap()],
    ] {
        assert_eq!(configured(flags), Err(DENIED.into()), "{flags:?}");
    }
    let many: Vec<_> = (0..9).map(|n| format!("n{n}={one}")).collect();
    let flags = |count| {
        let names = many.iter().take(count);
        names.flat_map(|name| ["--exec", name]).collect::<Vec<_>>()
    };
    assert_eq!(configured(&flags(8)), Ok(()));
    assert_eq!(configured(&flags(9)), Err(DENIED.into()));
    configured(&[]).unwrap();
}

#[test]
fn a_program_starts_in_a_granted_folder() {
    let _alone = alone();
    let folder = Folder::new("folder");
    for name in ["bin", "data", "data/site", "new"] {
        fs::create_dir(folder.0.join(name)).unwrap();
    }
    fs::write(folder.0.join("data/file"), "").unwrap();
    std::os::unix::fs::symlink(folder.0.join("bin"), folder.0.join("data/link")).unwrap();
    let look = folder.program("bin/look", LOOK);
    let look = look.to_str().unwrap();
    let path = |name: &str| folder.0.join(name).to_str().unwrap().to_owned();
    let ask = |name: &str| asked(&[], &[("folder", text(name))]);
    configured(&["--exec", look]).unwrap();
    assert_eq!(asked(&[], &[]).as_deref(), Ok("0 bin||||"));
    for name in ["", "site"] {
        assert_eq!(ask(name), Err(DENIED.into()));
    }
    // Below --read, also when there is a folder to write to.
    configured(&[
        "--exec",
        look,
        "--read",
        &path("data"),
        "--write",
        &path("new"),
    ])
    .unwrap();
    assert_eq!(ask("").as_deref(), Ok("0 data||||"));
    assert_eq!(ask("site").as_deref(), Ok("0 site||||"));
    for name in ["..", "../bin", "site/../..", "link", &path("data")] {
        assert_eq!(ask(name), Err(DENIED.into()), "{name}");
    }
    for name in ["none", "file", "none/deep"] {
        assert_eq!(ask(name), Err("KS_FILE_MISSING".into()), "{name}");
    }
    for flag in ["--write", "--edit"] {
        configured(&["--exec", look, flag, &path("new")]).unwrap();
        assert_eq!(ask("").as_deref(), Ok("0 new||||"));
    }
    configured(&[]).unwrap();
}

#[test]
fn a_program_gets_only_the_variables_that_the_script_gives() {
    let _alone = alone();
    let folder = Folder::new("variables");
    let look = folder.program("look", LOOK);
    let look = look.to_str().unwrap();
    let env = |fields: &[(&str, &str)]| {
        let fields: Vec<_> = fields.iter().map(|(n, v)| (*n, text(v))).collect();
        ("env", map(&fields))
    };
    configured(&["--exec", look]).unwrap();
    let own = folder.0.file_name().unwrap().to_str().unwrap();
    let seen = |rest: &str| Ok(format!("0 {own}|{rest}"));
    assert_eq!(asked(&["x"], &[env(&[("A", "b c")])]), seen("b c|||x"));
    for name in [
        "",
        "A=B",
        "A\0",
        "LD_PRELOAD",
        "ld_library_path",
        "DYLD_INSERT_LIBRARIES",
        "__XPC_DYLD_X",
        "KSCRIPT_HOME",
        "Kscript_x",
        "GCONV_PATH",
        "gconv_path",
    ] {
        let given = asked(&[], &[env(&[(name, "x")])]);
        assert_eq!(given, Err("KS_ARGUMENT".into()), "{name:?}");
    }
    assert_eq!(
        asked(&[], &[env(&[("A", "x\0")])]),
        Err("KS_ARGUMENT".into())
    );
    let number = ("env", map(&[("A", Val::Int(1))]));
    assert_eq!(asked(&[], &[number]), Err("KS_TYPE".into()));
    let names: Vec<_> = (0..65).map(|n| format!("N{n}")).collect();
    let many = |count| {
        let fields: Vec<_> = names[..count].iter().map(|n| (n.as_str(), "")).collect();
        asked(&[], &[env(&fields)]).map(drop)
    };
    assert_eq!((many(64), many(65)), (Ok(()), Err(LIMIT.into())));
    let long = |size| asked(&[], &[env(&[("L", &"x".repeat(size))])]).map(drop);
    let most = MAX_VARIABLE_BYTES - 1;
    assert_eq!((long(most), long(most + 1)), (Ok(()), Err(LIMIT.into())));

    // One of this process is passed on by name and never seen by the script.
    let keep = |names: &[&str]| ("keep", list(names));
    assert_eq!(asked(&[], &[keep(&["PATH"])]), Err(DENIED.into()));
    configured(&[
        "--exec",
        look,
        "--read-env",
        "PATH",
        "--read-env",
        "NOT_SET_HERE",
    ])
    .unwrap();
    assert!(asked(&[], &[keep(&["PATH", "NOT_SET_HERE"])]).is_ok());
    assert_eq!(asked(&[], &[keep(&["PATH", "HOME"])]), Err(DENIED.into()));
    let both = [keep(&["PATH"]), env(&[("PATH", "/")])];
    assert_eq!(asked(&[], &both), Err("KS_ARGUMENT".into()));
    configured(&[
        "--exec",
        look,
        "--read-env",
        "KSCRIPT_ENV",
        "--read-env",
        "LD_X",
    ])
    .unwrap();
    for name in ["KSCRIPT_ENV", "LD_X"] {
        assert_eq!(asked(&[], &[keep(&[name])]), Err("KS_ARGUMENT".into()));
    }
    configured(&[]).unwrap();
}

#[test]
fn a_program_reads_its_input_or_leaves_it() {
    let _alone = alone();
    let folder = Folder::new("input");
    let count = folder.program("count", "/usr/bin/wc -c | /usr/bin/tr -d ' '");
    let leaves = folder.program("leaves", "exit 3");
    let flags = [&count, &leaves].map(|path| path.to_str().unwrap());
    configured(&["--exec", flags[0], "--exec", flags[1]]).unwrap();
    let most = "x".repeat(MAX_BYTES);
    let input = |name, value| [("program", text(name)), ("input", value)];
    assert_eq!(
        asked(&[], &input("count", text(&most))),
        Ok(format!("0 {MAX_BYTES}"))
    );
    assert_eq!(asked(&[], &input("count", Val::Null)).as_deref(), Ok("0 0"));
    assert_eq!(
        asked(&[], &input("leaves", text(&most))).as_deref(),
        Ok("3 ")
    );
    assert_eq!(
        asked(&[], &input("count", Val::Int(1))),
        Err("KS_TYPE".into())
    );
    let hidden = Val::Hidden(std::rc::Rc::new(text("x")));
    assert_eq!(asked(&[], &input("count", hidden)), Err("KS_HIDDEN".into()));
    configured(&[]).unwrap();
}

#[test]
fn a_name_is_found_on_path_and_a_link_is_followed_once() {
    let folder = Folder::new("resolve");
    let program = folder.program("tool-1.2", "exit 0\n");
    let link = folder.0.join("tool");
    std::os::unix::fs::symlink(&program, &link).unwrap();
    let typed = link.to_str().unwrap();
    assert_eq!(named(typed), Ok(("tool".to_owned(), program.clone())));
    let given = named(&format!("mine={typed}"));
    assert_eq!(given, Ok(("mine".to_owned(), program)));
    let (name, shell) = named("sh").unwrap();
    assert_eq!(name, "sh");
    assert_eq!(shell, shell.canonicalize().unwrap());
    for refused in ["./tool", "no-program-of-this-name", "x=sub/tool", "UP=sh"] {
        assert!(named(refused).is_err(), "{refused}");
    }
}

/// A run says which file `--exec` starts only when PATH or a link chose it.
#[test]
fn only_path_or_a_link_choose_another_file() {
    let dir = std::env::temp_dir().join(format!("ks-led-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The system's own folder for such files can be behind a link, as on macOS.
    #[cfg(unix)]
    let dir = dir.canonicalize().unwrap();
    let file = dir.join("tool");
    std::fs::write(&file, "").unwrap();
    assert!(!led_elsewhere(file.to_str().unwrap()));
    assert!(led_elsewhere("tool"));
    #[cfg(unix)]
    {
        let link = dir.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(led_elsewhere(link.to_str().unwrap()));
    }
    std::fs::remove_dir_all(dir).unwrap();
}
