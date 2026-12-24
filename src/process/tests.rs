#![cfg(unix)]
use super::*;
use crate::{service::Service, system::Reply};
use std::{
    fs,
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
