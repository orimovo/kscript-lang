use super::*;
use crate::system::configure;
use std::time::Duration;

/// A folder of this test's own, with the grants of each flag on it.
struct Temp(PathBuf);

impl Temp {
    fn new(flags: &[&str]) -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "kdisk-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let dir = Self(root);
        dir.grant(flags, "");
        dir
    }

    fn grant(&self, flags: &[&str], below: &str) {
        let folder = self.0.join(below).to_str().unwrap().to_owned();
        let flags: Vec<_> = flags
            .iter()
            .flat_map(|flag| [flag.to_string(), folder.clone()])
            .collect();
        configure(&flags).unwrap();
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        configure(&[]).unwrap();
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn text(value: &str) -> Val {
    Val::Str(value.into())
}

fn run(name: &str, args: &[Val]) -> Result<Val, String> {
    crate::system::call(name, &mut args.to_vec())
}

/// One call of each operation that reaches `name`, which must not be there to
/// be created.
fn reaching(name: &str) -> Vec<(&'static str, Vec<Val>)> {
    vec![
        ("hostRead", vec![text(name)]),
        ("hostReadBytes", vec![text(name), Val::Int(0), Val::Null]),
        ("hostStat", vec![text(name)]),
        ("hostReadOrNull", vec![text(name), Val::Bool(false)]),
        (
            "hostReadLines",
            vec![text(name), Val::Int(0), Val::Null, Val::Null],
        ),
        ("hostList", vec![text(name), Val::Bool(true)]),
        ("hostCopy", vec![text(name), text("new")]),
        ("hostReplace", vec![text(name), text("x")]),
        ("hostAppend", vec![text(name), text("x")]),
        ("hostMove", vec![text(name), text("new")]),
        ("hostDelete", vec![text(name), Val::Bool(true)]),
    ]
}

fn field(value: &Val, name: &str) -> Val {
    value.field(name).unwrap()
}

fn listed(value: &Val) -> Vec<String> {
    let Val::List(items) = field(value, "items") else {
        panic!("{value:?}")
    };
    let name = |item: &Val| match field(item, "name") {
        Val::Str(name) => name.to_string(),
        other => panic!("{other:?}"),
    };
    items.iter().map(name).collect()
}

#[cfg(unix)]
#[test]
fn links_and_special_files_are_refused_and_left_alone() {
    use std::os::unix::{fs::symlink, net::UnixListener};
    let dir = Temp::new(&["--read"]);
    fs::write(dir.0.join("outside"), "x").unwrap();
    fs::create_dir(dir.0.join("in")).unwrap();
    let inside = dir.0.join("in");
    symlink("../outside", inside.join("link")).unwrap();
    symlink("../nothing", inside.join("dangling")).unwrap();
    symlink("..", inside.join("alias")).unwrap();
    fs::hard_link(dir.0.join("outside"), inside.join("hard")).unwrap();
    let _socket = UnixListener::bind(inside.join("socket")).unwrap();
    dir.grant(&["--read", "--edit"], "in");
    for name in [
        "link",
        "dangling",
        "alias",
        "alias/outside",
        "alias/nothing",
        "hard",
        "socket",
    ] {
        for (call, args) in reaching(name) {
            assert_eq!(run(call, &args), Err(DENIED.into()), "{call} {name}");
        }
    }
    // As the other end of a call as well.
    fs::write(inside.join("own"), "own").unwrap();
    for name in ["alias/new", "alias/outside"] {
        for call in ["hostCopy", "hostMove"] {
            assert_eq!(run(call, &[text("own"), text(name)]), Err(DENIED.into()));
        }
        assert_eq!(run("hostCreateFolder", &[text(name)]), Err(DENIED.into()));
    }
    for name in ["link", "dangling", "hard"] {
        for call in ["hostCopy", "hostMove"] {
            assert!(
                run(call, &[text("own"), text(name)]).is_err(),
                "{call} {name}"
            );
        }
    }
    let listing = run("hostList", &[text(""), Val::Bool(true)]).unwrap();
    assert_eq!(listed(&listing), ["own"]);
    assert_eq!(field(&listing, "skipped"), Val::Int(5));
    assert_eq!(fs::read(dir.0.join("outside")).unwrap(), b"x");
    assert_eq!(dir.names(), ["in", "outside"]);
    assert_eq!(fs::read_dir(&inside).unwrap().count(), 6);
}

/// The test above refuses what is there at the check. Here a link takes the
/// place of the file between the check and the use.
#[cfg(unix)]
#[test]
fn a_link_that_takes_the_place_of_a_checked_file_is_not_followed() {
    let dir = Temp::new(&[]);
    let [inside, outside] = ["in", "outside"].map(|name| dir.0.join(name));
    fs::create_dir(&inside).unwrap();
    fs::write(&outside, "outside").unwrap();
    dir.grant(&["--read", "--write", "--edit"], "in");
    for (name, args) in reaching("name") {
        for left in ["name", "link", "new"] {
            let _ = fs::remove_file(inside.join(left));
        }
        fs::write(inside.join("name"), "inside").unwrap();
        std::os::unix::fs::symlink("../outside", inside.join("link")).unwrap();
        crate::system::CHECKED.set(|path| {
            if path.ends_with("name") {
                let _ = fs::rename(path.with_file_name("link"), path);
            }
        });
        let result = run(name, &args);
        crate::system::CHECKED.set(|_| {});
        assert!(!inside.join("link").exists(), "{name}");
        if [
            "hostRead",
            "hostReadBytes",
            "hostCopy",
            "hostReplace",
            "hostAppend",
        ]
        .contains(&name)
        {
            assert_eq!(result, Err(DENIED.into()), "{name}");
        }
        assert_eq!(fs::read(&outside).unwrap(), b"outside", "{name}");
    }
}

/// A pipe takes the place of the file between the check and the use. Opening one
/// waits for its other end, which nobody opens.
#[cfg(unix)]
#[test]
fn a_pipe_that_takes_the_place_of_a_checked_file_stops_nobody() {
    let dir = Temp::new(&[]);
    let mkfifo = std::process::Command::new("mkfifo")
        .arg(dir.0.join("pipe"))
        .status();
    assert!(mkfifo.unwrap().success());
    for (number, (name, _)) in reaching("name").into_iter().enumerate() {
        let _ = fs::remove_file(dir.0.join("new"));
        fs::write(dir.0.join("next"), "text").unwrap();
        fs::rename(dir.0.join("next"), dir.0.join("name")).unwrap();
        let folder = dir.0.to_str().unwrap().to_owned();
        let (told, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            configure(&["--read".into(), folder.clone(), "--edit".into(), folder]).unwrap();
            crate::system::CHECKED.set(|path| {
                if path.ends_with("name") {
                    let _ = fs::hard_link(path.with_file_name("pipe"), path.with_file_name("put"));
                    let _ = fs::rename(path.with_file_name("put"), path);
                }
            });
            let (name, args) = reaching("name").swap_remove(number);
            let _ = told.send(run(name, &args).map(drop));
        });
        let result = ended.recv_timeout(Duration::from_secs(30));
        let result = result.unwrap_or_else(|_| panic!("{name} waits for the pipe"));
        // The others do not open what they found.
        if !["hostStat", "hostMove", "hostDelete", "hostList"].contains(&name) {
            assert_eq!(result, Err(DENIED.into()), "{name}");
        }
        let _ = fs::remove_file(dir.0.join("put"));
    }
}

#[cfg(unix)]
thread_local! {
    /// The folder that a hook works in, and the folders that it swaps there.
    static SWAP: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) };
}

/// The folder on the way is swapped for a link to one outside, which has files
/// of the same names, at each moment that a call leaves for it.
#[cfg(unix)]
#[test]
fn a_folder_that_is_swapped_for_a_link_leads_nowhere_else() {
    let dir = Temp::new(&[]);
    let [inside, outside] = ["in", "outside"].map(|name| dir.0.join(name));
    fs::create_dir(&inside).unwrap();
    dir.grant(&["--read", "--write", "--edit"], "in");
    fn swap() {
        SWAP.with_borrow(|inside| {
            let _ = fs::rename(inside.join("dir"), inside.join("away"));
            let _ = std::os::unix::fs::symlink("../outside", inside.join("dir"));
        });
    }
    SWAP.set(inside.clone());
    let fill = |folder: &Path, content: &str| {
        let _ = fs::remove_dir_all(folder);
        fs::create_dir_all(folder.join("sub")).unwrap();
        for name in ["name", "own", "sub/deep"] {
            fs::write(folder.join(name), content).unwrap();
        }
    };
    let state = |folder: &Path| {
        let names = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = names.map(|name| name.unwrap().path()).collect();
        names.sort();
        let read = |path: PathBuf| (fs::read(&path).ok(), path);
        names.into_iter().map(read).collect::<Vec<_>>()
    };
    let calls = reaching("dir/name").into_iter().chain([
        ("hostList", vec![text("dir"), Val::Bool(true)]),
        ("hostList", vec![text(""), Val::Bool(true)]),
        ("hostWrite", vec![text("dir/new"), text("x")]),
        ("hostReplace", vec![text("dir/new"), text("x")]),
        ("hostAppend", vec![text("dir/new"), text("x")]),
        ("hostCreateFolder", vec![text("dir/new")]),
        ("hostCopy", vec![text("own"), text("dir/new")]),
        ("hostMove", vec![text("own"), text("dir/new")]),
        ("hostDelete", vec![text("dir/sub"), Val::Bool(true)]),
        ("hostDelete", vec![text("dir"), Val::Bool(true)]),
    ]);
    for (name, args) in calls {
        for moment in 0..4 {
            let _ = fs::remove_file(inside.join("dir"));
            fill(&inside.join("dir"), "inside");
            for left in ["away", "new"] {
                let _ = fs::remove_dir_all(inside.join(left));
                let _ = fs::remove_file(inside.join(left));
            }
            fs::write(inside.join("own"), "inside").unwrap();
            fill(&outside, "outside, and longer");
            let before = state(&outside);
            match moment {
                // Seen, but not opened yet.
                0 => crate::system::CHECKED.set(|path| {
                    if path.ends_with("dir") {
                        swap();
                    }
                }),
                // Opened, and not compared yet.
                1 => crate::system::ENTERED.set(|_| swap()),
                // Before and after the look at what is in it.
                2 => crate::system::CHECKED.set(|path| {
                    if !path.ends_with("dir") {
                        swap();
                    }
                }),
                _ => {}
            }
            let result = run(name, &args);
            crate::system::CHECKED.set(|_| {});
            crate::system::ENTERED.set(|_| {});
            assert_eq!(state(&outside), before, "{name} {args:?} {moment}");
            let shown = match result {
                Ok(Val::Bytes(found)) => String::from_utf8_lossy(&found).into_owned(),
                Ok(found @ Val::Map(_)) => match crate::domain::call(found, "toJson", &[]) {
                    Ok(Val::Str(json)) => json.to_string(),
                    other => panic!("{other:?}"),
                },
                Ok(Val::Str(found)) => found.to_string(),
                _ => String::new(),
            };
            let size = format!("\"size\":{}", "outside, and longer".len());
            assert!(
                !shown.contains("outside") && !shown.contains(&size),
                "{name} {args:?} {moment}: {shown}"
            );
            for made in ["new", "away/new"] {
                let copied = fs::read_to_string(inside.join(made)).unwrap_or_default();
                assert!(!copied.contains("outside"), "{name} {args:?} {moment}");
            }
        }
    }
}

/// A file outside has a second name here, which somebody moves to and fro
/// between the name of the call and the one that the host gives a new file.
#[cfg(unix)]
#[test]
fn a_second_name_that_moves_is_not_one_of_the_host() {
    use std::os::unix::fs::MetadataExt;
    fn own(path: &Path) -> PathBuf {
        let outside = fs::metadata(path.with_file_name("../outside")).unwrap();
        path.with_file_name(format!(".kscript-{}.tmp", outside.ino()))
    }
    let dir = Temp::new(&[]);
    fs::write(dir.0.join("outside"), "outside").unwrap();
    fs::create_dir(dir.0.join("in")).unwrap();
    dir.grant(&["--read"], "in");
    let name = dir.0.join("in/name");
    fs::hard_link(dir.0.join("outside"), &name).unwrap();
    // The time of that change is over.
    std::thread::sleep(Duration::from_millis(200));
    crate::system::CHECKED.set(|path| {
        if path.ends_with("name") {
            let _ = fs::rename(path, own(path));
        }
    });
    let result = run("hostStat", &[text("name")]);
    crate::system::CHECKED.set(|_| {});
    assert_eq!(result, Ok(Val::Null));
    // Two changes can have one time when they come close together, so a name
    // that is this new says nothing yet, also with the other one in its place.
    let file = dir.0.join("in/file");
    fs::write(&file, "text").unwrap();
    let number = fs::metadata(&file).unwrap().ino();
    let other = dir.0.join(format!("in/.kscript-{number}.tmp"));
    let new = (0..1000).any(|_| {
        let _ = fs::remove_file(&other);
        fs::hard_link(&file, &other).unwrap();
        let began = Instant::now();
        let found = look(&file).map(drop);
        // On a slow computer its time can be over by now.
        let soon = began.elapsed() < Duration::from_millis(20);
        assert!(!soon || found == Err(MOVED));
        soon
    });
    assert!(new);
    assert!(settled(|| look(&file)).unwrap().regular());
}

/// A file outside gets a second name here after the check, and that name is gone
/// or is one of the host as soon as the file is open. The open file alone does
/// not tell that it was found under another name.
#[cfg(unix)]
#[test]
fn a_second_name_that_goes_once_the_file_is_open_is_noticed() {
    use std::os::unix::fs::MetadataExt;
    let dir = Temp::new(&[]);
    let outside = dir.0.join("outside");
    fs::create_dir(dir.0.join("in")).unwrap();
    dir.grant(&["--read", "--write", "--edit"], "in");
    let moments: [fn(&Path); 2] = [
        |path| fs::remove_file(path).unwrap(),
        |path| {
            let number = fs::metadata(path).unwrap().ino();
            let _ = fs::rename(path, path.with_file_name(format!(".kscript-{number}.tmp")));
            // The time of that change is over when the host goes on.
            std::thread::sleep(Duration::from_millis(100));
        },
    ];
    for moment in moments {
        for (name, args) in reaching("name") {
            let _ = fs::remove_dir_all(dir.0.join("in"));
            fs::create_dir(dir.0.join("in")).unwrap();
            fs::write(&outside, "outside").unwrap();
            fs::write(dir.0.join("in/name"), "inside").unwrap();
            crate::system::CHECKED.set(|path| {
                if path.ends_with("name") {
                    let put = path.with_file_name("put");
                    fs::hard_link(path.with_file_name("../outside"), &put).unwrap();
                    fs::rename(put, path).unwrap();
                    crate::system::CHECKED.set(|_| {});
                }
            });
            crate::system::OPENED.set(moment);
            let result = run(name, &args);
            crate::system::CHECKED.set(|_| {});
            crate::system::OPENED.set(|_| {});
            match name {
                "hostRead" | "hostReadBytes" | "hostReadLines" | "hostCopy" => {
                    assert_eq!(result, Err(MISSING.into()), "{name}");
                }
                "hostReadOrNull" => assert_eq!(result, Ok(Val::Null)),
                _ => {}
            }
            assert_eq!(fs::read(&outside).unwrap(), b"outside", "{name}");
            let copied = fs::read(dir.0.join("in/new")).unwrap_or_default();
            // A move gives the second name another name, and reads nothing.
            assert!(name == "hostMove" || copied.is_empty(), "{name}");
        }
    }
}

/// The host stood still after its look, and the time of the last change is over
/// when it asks for the name of its own. By then the first one is gone.
#[cfg(unix)]
#[test]
fn a_look_that_took_long_does_not_count_a_name_that_moved() {
    use std::os::unix::fs::MetadataExt;
    let dir = Temp::new(&["--read"]);
    let outside = dir.0.join("outside");
    fs::write(&outside, "outside").unwrap();
    let number = fs::metadata(&outside).unwrap().ino();
    let own = dir.0.join(format!(".kscript-{number}.tmp"));
    fs::hard_link(&outside, &own).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // As found under a name that had the same time.
    let seen = fs::symlink_metadata(&own).unwrap();
    crate::system::SEEN.set(vec![seen]);
    assert_eq!(look(&dir.0.join("name")).map(drop), Err(MOVED));
}

/// A folder takes the place of a file that is being deleted. It keeps its name.
#[test]
fn a_folder_that_takes_the_place_of_a_deleted_file_keeps_its_name() {
    let dir = Temp::new(&["--edit"]);
    fs::write(dir.0.join("name"), "text").unwrap();
    fs::create_dir(dir.0.join("next")).unwrap();
    fs::write(dir.0.join("next/file"), "text").unwrap();
    crate::system::CHECKED.set(|path| {
        // Windows looks once more when it has its turn.
        let turn = fs::read_dir(path.parent().unwrap()).unwrap().any(|name| {
            let name = name.unwrap().file_name();
            name.to_string_lossy().starts_with(".kscript-turn-")
        });
        if path.with_file_name("next").exists() && (turn || !cfg!(windows)) {
            fs::remove_file(path).unwrap();
            fs::rename(path.with_file_name("next"), path).unwrap();
        }
    });
    let result = run("hostDelete", &[text("name"), Val::Bool(false)]);
    crate::system::CHECKED.set(|_| {});
    assert_eq!(result, Err("KS_NOT_EMPTY".into()));
    assert_eq!(dir.names(), ["name"]);
    assert_eq!(fs::read(dir.0.join("name/file")).unwrap(), b"text");
}

/// Disks that do not tell capitals apart take some other characters for the same
/// letters too, and an old one of macOS leaves some out.
#[test]
fn no_other_spelling_reaches_a_file_of_the_host() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    for own in [".kscript-app", ".kscript-1.tmp"] {
        fs::write(dir.0.join(own), "own").unwrap();
        for name in [
            own.to_uppercase(),
            own.replace('k', "\u{212a}"),
            own.replace('s', "\u{17f}"),
            own.replace('-', "\u{200c}-"),
            format!("\u{feff}{own}"),
        ] {
            for (call, args) in reaching(&name) {
                assert_eq!(run(call, &args), Err(DENIED.into()), "{call} {name:?}");
            }
            assert_eq!(
                run("hostWrite", &[text(&name), text("x")]),
                Err(DENIED.into())
            );
        }
    }
    assert_eq!(dir.names(), [".kscript-1.tmp", ".kscript-app"]);
}

/// A program that was killed left the host's own name for a file. It goes with
/// the first change, and does not keep the contents after the file is gone.
#[cfg(unix)]
#[test]
fn a_name_that_a_killed_program_left_goes_with_the_file() {
    use std::os::unix::fs::MetadataExt;
    let dir = Temp::new(&["--read", "--edit"]);
    fs::create_dir(dir.0.join("sub")).unwrap();
    for (name, args) in [
        ("hostReplace", vec![text("name"), text("x")]),
        ("hostAppend", vec![text("name"), text("x")]),
        ("hostMove", vec![text("name"), text("sub/name")]),
        ("hostDelete", vec![text("name"), Val::Bool(false)]),
    ] {
        let path = dir.0.join("name");
        fs::write(&path, "text").unwrap();
        let number = fs::metadata(&path).unwrap().ino();
        fs::hard_link(&path, dir.0.join(format!(".kscript-{number}.tmp"))).unwrap();
        assert_eq!(run(name, &args), Ok(Val::Bool(true)), "{name}");
        assert!(dir.names().iter().all(|name| !unfinished(name)), "{name}");
    }
    assert_eq!(run("hostRead", &[text("sub/name")]), Ok(text("text")));
}

/// Names that never settle keep a listing for one second in all, not each.
#[cfg(unix)]
#[test]
fn many_names_that_never_settle_do_not_stop_a_listing() {
    let dir = Temp::new(&["--read", "--edit"]);
    fs::create_dir(dir.0.join("sub")).unwrap();
    for number in 0..20 {
        let name = dir.0.join(format!("sub/{number}"));
        std::os::unix::fs::symlink(".kscript-1.tmp", name).unwrap();
    }
    let root = Some(dir.0.clone());
    // What a program has for one call.
    let deadline = Instant::now() + Duration::from_secs(5);
    let found = list(&root, "", true, deadline).unwrap();
    assert_eq!(listed(&found), ["sub"]);
    assert_eq!(field(&found, "skipped"), Val::Int(20));
}

/// Another program replaces the file in one step between the check and the use,
/// as two that run the same script do. Once is no reason to stop.
#[test]
fn a_file_that_is_replaced_at_that_moment_is_looked_at_again() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    let calls = [
        "hostRead",
        "hostReadBytes",
        "hostReadOrNull",
        "hostReadLines",
        "hostCopy",
        "hostReplace",
        "hostAppend",
    ];
    for (name, args) in reaching("name") {
        if !calls.contains(&name) {
            continue;
        }
        let _ = fs::remove_file(dir.0.join("new"));
        fs::write(dir.0.join("name"), "old").unwrap();
        fs::write(dir.0.join("next"), "the newer text").unwrap();
        crate::system::CHECKED.set(|path| {
            if path.ends_with("name") {
                let _ = fs::rename(path.with_file_name("next"), path);
            }
        });
        let result = run(name, &args);
        crate::system::CHECKED.set(|_| {});
        let read = |name: &str| fs::read_to_string(dir.0.join(name)).unwrap();
        match name {
            "hostRead" | "hostReadOrNull" => assert_eq!(result, Ok(text("the newer text"))),
            "hostReadBytes" => assert_eq!(result, Ok(Val::Bytes(b"the newer text"[..].into()))),
            "hostReadLines" => {
                let items = field(&result.unwrap(), "items");
                assert_eq!(items, Val::List(Shared::new(vec![text("the newer text")])));
            }
            "hostCopy" => assert_eq!((result.is_ok(), &*read("new")), (true, "the newer text")),
            "hostReplace" => assert_eq!((result.is_ok(), &*read("name")), (true, "x")),
            _ => assert_eq!((result.is_ok(), &*read("name")), (true, "the newer textx")),
        }
    }
}

/// Two texts that several programs add at once never mix, also long ones.
#[test]
fn long_texts_that_are_added_at_once_stay_whole() {
    let dir = Temp::new(&[]);
    let root = Some(dir.0.clone());
    let add = |letter: &str| {
        let line = letter.repeat(300_000) + "\n";
        let deadline = Instant::now() + Duration::from_secs(60);
        (0..10).all(|_| append(&root, "log", line.as_bytes(), deadline).is_ok())
    };
    let done = std::thread::scope(|scope| {
        let all = ["a", "b", "c", "d"].map(|letter| scope.spawn(move || add(letter)));
        all.map(|one| one.join().unwrap())
    });
    assert_eq!(done, [true; 4]);
    let log = fs::read_to_string(dir.0.join("log")).unwrap();
    assert_eq!(log.lines().count(), 40);
    for line in log.lines() {
        assert!(line.len() == 300_000 && line.bytes().all(|byte| byte == line.as_bytes()[0]));
    }
}

/// Several starts of one script find no file and create it, and read and
/// replace another. Each does what it does alone.
#[test]
fn programs_that_share_a_folder_do_not_stop_each_other() {
    const MANY: usize = 8;
    let dir = Temp::new(&[]);
    fs::write(dir.0.join("one"), "new").unwrap();
    let together = std::sync::Barrier::new(MANY);
    // Nothing panics in here: the others would wait for it without an end.
    let work = || {
        let (root, none) = (Some(dir.0.clone()), None);
        let folders = Folders {
            read: &root,
            write: &root,
            edit: &root,
            public: &none,
            others: &[],
        };
        let mut failed = vec![];
        for round in 0..20 {
            together.wait();
            let deadline = Instant::now() + Duration::from_secs(60);
            let call = |name, args: [Val; 2]| call(name, &args, &folders, deadline).err();
            let log = text(&format!("log-{round}"));
            failed.extend(call("hostAppend", [log, text("x")]));
            failed.extend(call("hostReplace", [text("one"), text("new")]));
            failed.extend(crate::system::open_text(&root, "one", deadline).err());
        }
        failed
    };
    let failed: Vec<_> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..MANY).map(|_| scope.spawn(work)).collect();
        all.into_iter()
            .flat_map(|one| one.join().unwrap())
            .collect()
    });
    assert_eq!(failed, Vec::<&str>::new());
    for round in 0..20 {
        let log = fs::read(dir.0.join(format!("log-{round}"))).unwrap();
        assert_eq!(log.len(), MANY);
    }
}

/// What each call of `reaching` gives when all is well with the name.
#[cfg(unix)]
fn each_call_works(dir: &Temp, prepare: impl Fn(&Path)) {
    let path = dir.0.join("name");
    for (name, args) in reaching("name") {
        // It lists folders only.
        if name == "hostList" {
            continue;
        }
        for left in ["name", "new"] {
            let _ = fs::remove_file(dir.0.join(left));
        }
        fs::write(&path, "text").unwrap();
        prepare(&path);
        assert!(run(name, &args).is_ok(), "{name}: {:?}", run(name, &args));
    }
}

/// Another program just gave the file its name, and the host's own for it is
/// still there. A second name in any other place is one for good.
#[cfg(unix)]
#[test]
fn a_file_that_gets_its_name_right_now_is_not_refused() {
    use std::os::unix::fs::MetadataExt;
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    let other = |path: &Path| {
        let number = fs::metadata(path).unwrap().ino();
        dir.0.join(format!(".kscript-{number}.tmp"))
    };
    each_call_works(&dir, |path| fs::hard_link(path, other(path)).unwrap());
    // The number of another file, or a third name, says nothing.
    let path = dir.0.join("name");
    let _ = fs::remove_file(&path);
    fs::write(&path, "text").unwrap();
    fs::hard_link(&path, dir.0.join(".kscript-1.tmp")).unwrap();
    let began = Instant::now();
    assert_eq!(run("hostRead", &[text("name")]), Err(DENIED.into()));
    fs::hard_link(&path, other(&path)).unwrap();
    assert_eq!(run("hostRead", &[text("name")]), Err(DENIED.into()));
    assert!(began.elapsed() < Duration::from_millis(500));
}

/// On Linux a look can find a file that another one is just replacing. It has
/// no name any more.
#[cfg(unix)]
#[test]
fn a_file_without_a_name_is_looked_at_again() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    each_call_works(&dir, |path| {
        let old = path.with_file_name("old");
        fs::write(&old, "old").unwrap();
        let file = fs::File::open(&old).unwrap();
        fs::remove_file(&old).unwrap();
        // More than one look, as when the other program has to wait just then.
        crate::system::SEEN.set(vec![file.metadata().unwrap(); 3]);
    });
}

/// Another program holds the name for a file that it moves there, which comes
/// at the next moment. A link for good is refused by the tests above.
#[cfg(unix)]
#[test]
fn a_name_that_is_held_for_a_file_is_looked_at_again() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    each_call_works(&dir, |path| {
        fs::rename(path, path.with_file_name("next")).unwrap();
        std::os::unix::fs::symlink(crate::system::temporary(), path).unwrap();
        crate::system::CHECKED.set(|path| {
            if path.ends_with("name") {
                let _ = fs::rename(path.with_file_name("next"), path);
            }
        });
    });
    crate::system::CHECKED.set(|_| {});
}

/// Windows: another program holds the name for a file that it moves there, with
/// an empty one, after the look and before the use.
#[cfg(windows)]
#[test]
fn a_name_that_is_held_after_the_look_is_not_read_as_empty() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    for (name, args) in reaching("name") {
        if !["hostRead", "hostReadBytes", "hostReadOrNull"].contains(&name) {
            continue;
        }
        fs::write(dir.0.join("name"), "old").unwrap();
        fs::write(dir.0.join("first"), "").unwrap();
        fs::write(dir.0.join("next"), "the newer text").unwrap();
        crate::system::CHECKED.set(|path| {
            if !path.ends_with("name") {
            } else if fs::remove_file(path.with_file_name("first")).is_ok() {
                fs::remove_file(path).unwrap();
                crate::system::hold(path).unwrap();
            } else {
                let _ = fs::rename(path.with_file_name("next"), path);
            }
        });
        let result = run(name, &args);
        crate::system::CHECKED.set(|_| {});
        match name {
            "hostReadBytes" => assert_eq!(result, Ok(Val::Bytes(b"the newer text"[..].into()))),
            _ => assert_eq!(result, Ok(text("the newer text")), "{name}"),
        }
    }
}

/// Windows: opens a folder so that nobody else can read its names, which is
/// refused as for one that is being deleted. With `delete`, it goes on close.
#[cfg(windows)]
fn keep(path: &Path, delete: bool) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    let mut options = fs::OpenOptions::new();
    // Lists the folder, and may delete it. Shares with nobody.
    options.read(true).access_mode(0x0001_0001).share_mode(0);
    options.custom_flags(0x0200_0000 | if delete { 0x0400_0000 } else { 0 });
    options.open(path).unwrap()
}

/// Makes a call while the folder "name" is kept, then lets it go.
#[cfg(windows)]
fn while_kept(dir: &Temp, delete: bool, call: &str, folder: &str) -> Result<Val, String> {
    let kept = keep(&dir.0.join("name"), delete);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(kept);
    });
    let done = run(call, &[text(folder), Val::Bool(true)]);
    release.join().unwrap();
    done
}

#[cfg(windows)]
#[test]
fn a_folder_that_is_deleted_while_it_is_listed_is_missing() {
    let dir = Temp::new(&["--read"]);
    fs::create_dir(dir.0.join("name")).unwrap();
    let inside = while_kept(&dir, true, "hostList", "name");
    assert_eq!(inside, Err(MISSING.into()));
    fs::create_dir(dir.0.join("name")).unwrap();
    let above = while_kept(&dir, true, "hostList", "");
    assert!(above.is_ok(), "{above:?}");
}

#[cfg(windows)]
#[test]
fn a_folder_that_is_busy_for_a_moment_is_listed_and_deleted() {
    let dir = Temp::new(&["--read", "--edit"]);
    fs::create_dir(dir.0.join("name")).unwrap();
    fs::write(dir.0.join("name/a"), "a").unwrap();
    let inside = while_kept(&dir, false, "hostList", "name").unwrap();
    assert_eq!(listed(&inside), ["name/a"]);
    let above = while_kept(&dir, false, "hostList", "").unwrap();
    assert_eq!(listed(&above), ["name", "name/a"]);
    let deleted = while_kept(&dir, false, "hostDelete", "name");
    assert_eq!(deleted, Ok(Val::Bool(true)));
    assert!(dir.names().is_empty());
}

#[cfg(windows)]
thread_local! {
    /// The hold on the target of the junction above, which a hook lets go.
    static ABOVE: std::cell::RefCell<Option<fs::File>> = const { std::cell::RefCell::new(None) };
}

/// Windows follows a junction. One that takes the place of a folder, or of the
/// one above, while the folder is busy must not be read. The targets are kept,
/// so nothing here depends on time. The one reached through the folder above is
/// let go when the folder is looked at again: a call that does so reads it.
#[cfg(windows)]
#[test]
fn a_junction_that_comes_while_a_folder_is_read_is_not_followed() {
    let dir = Temp::new(&[]);
    for folder in ["in/sub", "in/a/sub", "direct", "above/sub"] {
        fs::create_dir_all(dir.0.join(folder)).unwrap();
    }
    fs::write(dir.0.join("above/sub/secret"), "s").unwrap();
    dir.grant(&["--read"], "in");
    let _direct = keep(&dir.0.join("direct"), false);
    ABOVE.set(Some(keep(&dir.0.join("above/sub"), false)));
    crate::system::CHECKED.set(|path| {
        if !path.ends_with("sub") {
            return;
        }
        // The folder itself, or the one above it.
        let parent = path.parent().unwrap();
        let (folder, grant, target) = match parent.ends_with("a") {
            true => (parent, parent.parent().unwrap(), "above"),
            false => (path, parent, "direct"),
        };
        let was = grant.join(format!("was-{target}"));
        if !was.exists() {
            fs::rename(folder, was).unwrap();
            // `mklink` knows no `\\?\` before a path.
            let plain = |path: &Path| path.to_str().unwrap().replace(r"\\?\", "");
            let target = grant.with_file_name(target);
            let mut make = std::process::Command::new("cmd");
            make.args(["/d", "/c", "mklink", "/J", &plain(folder), &plain(&target)]);
            assert!(make.output().unwrap().status.success());
        } else if target == "above" {
            ABOVE.set(None);
        }
    });
    let list = |folder: &str| run("hostList", &[text(folder), Val::Bool(true)]);
    let (direct, above) = (list("sub"), list("a/sub"));
    crate::system::CHECKED.set(|_| {});
    ABOVE.set(None);
    assert_eq!(direct, Err(DENIED.into()));
    assert_eq!(above, Err(IO.into()));
}

/// Runs `icacls` on a folder, and says whether it did it.
#[cfg(windows)]
fn rights(path: &Path, args: [&str; 2]) -> bool {
    let mut command = std::process::Command::new("icacls");
    let done = command.arg(path).args(args).output();
    done.is_ok_and(|done| done.status.success())
}

/// Takes a denial away again, also when the test fails.
#[cfg(windows)]
struct Denied(PathBuf);

#[cfg(windows)]
impl Drop for Denied {
    fn drop(&mut self) {
        rights(&self.0, ["/remove:d", "*S-1-1-0"]);
    }
}

/// A refusal that stays is no missing folder: access that is denied, or a
/// folder that another program keeps.
#[cfg(windows)]
#[test]
fn a_folder_that_stays_refused_is_not_called_missing() {
    let dir = Temp::new(&["--read"]);
    let name = dir.0.join("name");
    fs::create_dir(&name).unwrap();
    let refused = |folder: &str| {
        let listed = run("hostList", &[text(folder), Val::Bool(true)]);
        assert_eq!(listed, Err(IO.into()), "{folder:?}");
    };
    let kept = keep(&name, false);
    refused("name");
    refused("");
    drop(kept);
    // Everyone may not list it.
    let _denied = Denied(name.clone());
    assert!(rights(&name, ["/deny", "*S-1-1-0:(RD)"]));
    assert!(fs::read_dir(&name).is_err());
    refused("name");
    refused("");
}

/// Both programs found no file. The first line must not go where the second is.
#[test]
fn two_that_create_a_file_to_add_to_it_keep_both_lines() {
    let dir = Temp::new(&[]);
    let root = Some(dir.0.clone());
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut one = end(&root, "log", deadline).unwrap();
    let mut other = end(&root, "log", deadline).unwrap();
    other.write_all(b"other\n").unwrap();
    one.write_all(b"one\n").unwrap();
    assert_eq!(fs::read(dir.0.join("log")).unwrap(), b"other\none\n");
}

/// Something takes the free name after the look at it.
#[test]
fn a_name_that_is_taken_at_that_moment_is_never_replaced() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    for (name, first) in [
        ("hostWrite", None),
        ("hostCopy", Some("from")),
        ("hostMove", Some("from")),
    ] {
        fs::write(dir.0.join("from"), "ours").unwrap();
        let _ = fs::remove_file(dir.0.join("to"));
        crate::system::CHECKED.set(|path| {
            if path.ends_with("to") && !path.exists() {
                fs::write(path, "theirs").unwrap();
            }
        });
        let args = match first {
            Some(from) => [text(from), text("to")],
            None => [text("to"), text("ours")],
        };
        let result = run(name, &args);
        crate::system::CHECKED.set(|_| {});
        assert_eq!(result, Err(EXISTS.into()), "{name}");
        assert_eq!(fs::read(dir.0.join("to")).unwrap(), b"theirs", "{name}");
        assert_eq!(fs::read(dir.0.join("from")).unwrap(), b"ours", "{name}");
    }
    assert_eq!(dir.names(), ["from", "to"]);
}

/// A code that says nothing about this moment is asked about again, but not for
/// long: a full disk stays full.
#[test]
fn a_code_without_a_known_reason_is_not_the_last_word() {
    let other = || Err(since(io::Error::other("such as EINVAL")));
    let mut tries = 0;
    let done = settled(|| {
        tries += 1;
        if tries == 1 { other() } else { Ok(()) }
    });
    assert_eq!((done, tries), (Ok(()), 2));
    tries = 0;
    let done: Checked<()> = settled(|| {
        tries += 1;
        other()
    });
    assert_eq!((done, tries), (Err(IO), 4));
}

/// The folder of a new file is gone just when the file gets its name. Holding
/// the name could leave something behind in a folder that was moved.
#[test]
fn a_file_whose_folder_is_gone_does_not_hold_its_name() {
    let dir = Temp::new(&[]);
    // Something that has the name while it is held changes the time of this.
    let before = fs::metadata(&dir.0).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let done = place(&dir.0.join("gone"), &dir.0.join("name"));
    assert_eq!(done.map_err(since), Err(MOVED));
    let after = fs::metadata(&dir.0).unwrap().modified().unwrap();
    assert_eq!(after, before);
}

/// Another program deletes what the look has found.
#[test]
fn what_is_gone_at_that_moment_is_missing() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    for (name, args) in reaching("name")
        .into_iter()
        .chain([("hostList", vec![text(""), Val::Bool(true)])])
    {
        let _ = fs::remove_file(dir.0.join("new"));
        fs::write(dir.0.join("name"), "x").unwrap();
        crate::system::CHECKED.set(|path| {
            if path.ends_with("name") {
                let _ = fs::remove_file(path);
            }
        });
        let result = run(name, &args);
        crate::system::CHECKED.set(|_| {});
        match name {
            // One step: it was there when it was looked at.
            "hostStat" => assert!(result.is_ok()),
            "hostReadOrNull" => assert_eq!(result, Ok(Val::Null)),
            "hostDelete" => assert_eq!(result, Ok(Val::Bool(false))),
            "hostReplace" | "hostAppend" => {
                assert_eq!(result, Ok(Val::Bool(true)), "{name}");
                assert_eq!(fs::read(dir.0.join("name")).unwrap(), b"x");
            }
            "hostList" => assert!(result.is_ok() || result == Err(MISSING.into())),
            _ => assert_eq!(result, Err(MISSING.into()), "{name}"),
        }
    }
    // A listing leaves out what is gone, and does not count it.
    fs::write(dir.0.join("a"), "").unwrap();
    fs::write(dir.0.join("b"), "").unwrap();
    let _ = fs::remove_file(dir.0.join("name"));
    crate::system::CHECKED.set(|path| {
        if path.ends_with("a") {
            let _ = fs::remove_file(path.with_file_name("b"));
        }
    });
    let found = run("hostList", &[text(""), Val::Bool(true)]).unwrap();
    crate::system::CHECKED.set(|_| {});
    assert_eq!(listed(&found), ["a"]);
    assert_eq!(field(&found, "skipped"), Val::Int(0));
}

/// A call that deletes the folder holds the unfinished file for a moment.
#[cfg(windows)]
#[test]
fn an_unfinished_file_that_is_held_is_taken_away_once_it_is_let_go() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = Temp::new(&[]);
    let path = dir.0.join("unfinished");
    // Shares reading only, so nobody can delete the file meanwhile.
    let hold = || {
        fs::write(&path, "part").unwrap();
        fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap()
    };
    let clear = || crate::system::clear::<()>(Err("KS_MISSING"), &path);
    let held = hold();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(held);
    });
    // The call keeps its own answer.
    assert_eq!(clear(), Err("KS_MISSING"));
    assert!(!path.exists());
    release.join().unwrap();
    // One that is never let go is told.
    let held = hold();
    assert_eq!(clear(), Err("KS_CLEANUP"));
    assert!(path.exists());
    drop(held);
}

/// Two calls at once on one name end as one after the other would, in one order
/// or the other: what each is told, and what is there afterwards. No reader sees
/// half a file, only the start of what is being added, and a code says why.
#[test]
fn two_calls_at_once_end_like_one_after_the_other() {
    // More than one frame.
    const SIZE: usize = 70_000;
    let dir = Temp::new(&[]);
    let (root, none) = (Some(dir.0.clone()), None);
    let calls = [
        ("hostStat", ["name", ""]),
        ("hostList", ["", ""]),
        ("hostRead", ["name", ""]),
        ("hostCreateFolder", ["name", ""]),
        ("hostCopy", ["name", "other"]),
        ("hostCopy", ["from", "name"]),
        ("hostWrite", ["name", "w"]),
        ("hostWrite", ["name/new", "w"]),
        ("hostReplace", ["name", "r"]),
        ("hostAppend", ["name", "a"]),
        ("hostMove", ["name", "other"]),
        ("hostMove", ["from", "name"]),
        ("hostDelete", ["name", "all"]),
    ];
    // The letters of a file, each for one whole text, and `?` for a part of one.
    let brief = |text: &[u8]| -> String {
        let whole = |part: &[u8]| part == vec![part[0]; SIZE];
        let letter = |part: &[u8]| if whole(part) { part[0].into() } else { '?' };
        text.chunks(SIZE).map(letter).collect()
    };
    let once = |(name, [first, second]): (&str, [&str; 2])| -> Checked<String> {
        let folders = Folders {
            read: &root,
            write: &root,
            edit: &root,
            public: &none,
            others: &[],
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        let data = second.repeat(SIZE);
        let args = match name {
            "hostWrite" => {
                let write = |file: &fs::File| send(file, data.as_bytes(), deadline);
                return whole(&root, first, deadline, false, write).map(|()| "true".into());
            }
            "hostRead" => {
                let mut found = vec![];
                crate::system::open_text(&root, first, deadline)?
                    .read_to_end(&mut found)
                    .map_err(|_| IO)?;
                return Ok(brief(&found));
            }
            "hostStat" | "hostCreateFolder" => vec![text(first)],
            "hostList" | "hostDelete" => vec![text(first), Val::Bool(true)],
            "hostReplace" | "hostAppend" => vec![text(first), text(&data)],
            _ => vec![text(first), text(second)],
        };
        Ok(match call(name, &args, &folders, deadline)? {
            Val::Map(found) if name == "hostStat" => format!("{:?}", found["size"]),
            found @ Val::Map(_) => format!("{:?} {:?}", listed(&found), field(&found, "skipped")),
            found => format!("{found:?}"),
        })
    };
    let clear = || {
        for name in dir.names() {
            let path = dir.0.join(name);
            let _ = fs::remove_file(&path);
            let _ = fs::remove_dir_all(&path);
        }
    };
    let begin = |state: &str| {
        clear();
        fs::write(dir.0.join("from"), "f".repeat(SIZE)).unwrap();
        match state {
            "file" => fs::write(dir.0.join("name"), "n".repeat(SIZE)).unwrap(),
            "folder" => fs::create_dir(dir.0.join("name")).unwrap(),
            _ => {}
        }
    };
    let left = || {
        let mut found = vec![];
        for name in dir.names() {
            match fs::read_dir(dir.0.join(&name)) {
                Ok(inside) => {
                    let inside = inside.map(|entry| entry.unwrap().file_name());
                    // A folder that was moved takes an unfinished file along.
                    let inside = inside.map(|name| name.into_string().unwrap());
                    let inside: Vec<_> = inside.filter(|name| !unfinished(name)).collect();
                    found.push(format!("{name}: {inside:?}"));
                }
                Err(_) => {
                    let text = fs::read(dir.0.join(&name)).unwrap();
                    found.push(format!("{name}: {}", brief(&text)));
                }
            }
        }
        found
    };
    // These look or work in two steps, so a third order is no fault: a copy
    // reads one name and then takes another, and a listing goes name by name.
    let steps = |(name, _): (&str, [&str; 2])| ["hostCopy", "hostList"].contains(&name);
    let mut wrong = vec![];
    for (at, one) in calls.iter().enumerate() {
        for other in &calls[at..] {
            let (one, other) = (*one, *other);
            for state in ["file", "folder", "nothing"] {
                begin(state);
                let first = (once(one), once(other), left());
                begin(state);
                let second = once(other);
                let orders = [first, (once(one), second, left())];
                for _ in 0..3 {
                    begin(state);
                    let together = std::sync::Barrier::new(2);
                    let start = |call| {
                        together.wait();
                        once(call)
                    };
                    let (first, second) = std::thread::scope(|scope| {
                        let first = scope.spawn(|| start(one));
                        let second = start(other);
                        (first.join().unwrap(), second)
                    });
                    let found = (first, second, left());
                    let codes = [&found.0, &found.1].map(|done| done.as_ref().err().copied());
                    let known = codes.iter().flatten().all(|code| {
                        [EXISTS, MISSING].contains(code)
                            // The name is a folder, in one of the two orders.
                            || orders.iter().any(|(first, second, _)| {
                                [first, second].contains(&&Err(*code))
                            })
                    });
                    // Deleting a full folder is not one step either.
                    let folder = state == "folder" && other.0 == "hostDelete";
                    // A reader can see the start of what is being added.
                    let grows =
                        ["hostRead", "hostStat"].contains(&one.0) && other.0 == "hostAppend";
                    let cut = grows
                        && (one.0, state) == ("hostRead", "file")
                        && !found.0.as_ref().is_ok_and(|text| text.starts_with('n'));
                    let free = steps(one) || steps(other) || folder || grows;
                    if !known || cut || !free && !orders.contains(&found) {
                        wrong.push((state, one, other, found));
                    }
                }
            }
        }
    }
    clear();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[cfg(unix)]
#[test]
fn a_folder_with_a_link_in_it_stays_whole() {
    let dir = Temp::new(&["--edit"]);
    fs::create_dir_all(dir.0.join("old/deep")).unwrap();
    fs::write(dir.0.join("old/a"), "a").unwrap();
    std::os::unix::fs::symlink("/", dir.0.join("old/deep/link")).unwrap();
    let delete = [text("old"), Val::Bool(true)];
    assert_eq!(run("hostDelete", &delete), Err(DENIED.into()));
    assert!(dir.0.join("old/a").exists());
    fs::remove_file(dir.0.join("old/deep/link")).unwrap();
    assert_eq!(run("hostDelete", &delete), Ok(Val::Bool(true)));
    assert!(dir.names().is_empty());
}

#[cfg(unix)]
#[test]
fn a_replacement_keeps_permissions_and_leaves_nothing_behind() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = Temp::new(&["--read", "--edit"]);
    let mode = |name: &str| fs::metadata(dir.0.join(name)).unwrap().mode() & 0o7777;
    let set = |name: &str, mode| {
        fs::set_permissions(dir.0.join(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    fs::write(dir.0.join("tool"), "old").unwrap();
    set("tool", 0o4751);
    let before = fs::metadata(dir.0.join("tool")).unwrap().ino();
    let replace = [text("tool"), text("new")];
    assert_eq!(run("hostReplace", &replace), Ok(Val::Bool(true)));
    // Another file under the same name. The right to run as its owner is gone.
    assert_ne!(fs::metadata(dir.0.join("tool")).unwrap().ino(), before);
    assert_eq!(mode("tool"), 0o751);
    assert_eq!(
        run("hostCopy", &[text("tool"), text("copy")]),
        Ok(Val::Bool(true))
    );
    assert_eq!(mode("copy"), 0o751);
    // A file nobody may write is not replaced by way of its folder.
    set("copy", 0o444);
    for call in ["hostReplace", "hostAppend"] {
        assert_eq!(run(call, &[text("copy"), text("x")]), Err(IO.into()));
    }
    // Without room for the new file beside it the old one stays.
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o555)).unwrap();
    let refused = run("hostReplace", &replace);
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(refused, Err(IO.into()));
    assert_eq!(dir.names(), ["copy", "tool"]);
    assert_eq!(fs::read(dir.0.join("tool")).unwrap(), b"new");
}

/// A folder without the right to see or look up what is in it is listed, and counted as
/// one that no call can use.
#[cfg(unix)]
#[test]
fn a_folder_that_may_not_be_entered_does_not_stop_a_listing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new(&["--read"]);
    fs::create_dir(dir.0.join("closed")).unwrap();
    fs::write(dir.0.join("closed/file"), "x").unwrap();
    fs::write(dir.0.join("open"), "x").unwrap();
    let set = |mode| {
        fs::set_permissions(dir.0.join("closed"), fs::Permissions::from_mode(mode)).unwrap();
    };
    // Without the right to look up a name, to see the names, or both.
    for mode in [0o600, 0o300, 0o000] {
        set(mode);
        let closed = dir.0.join("closed");
        let refused = fs::read_dir(&closed).is_err() || closed.join("file").metadata().is_err();
        let found = run("hostList", &[text(""), Val::Bool(true)]);
        set(0o700);
        // The system administrator may enter all of them.
        if refused {
            let found = found.unwrap_or_else(|code| panic!("{mode:o}: {code}"));
            assert_eq!(listed(&found), ["closed", "open"]);
            assert_eq!(field(&found, "skipped"), Val::Int(1));
        }
    }
}

#[test]
fn a_call_past_its_deadline_changes_nothing() {
    let dir = Temp::new(&[]);
    for name in ["a", "b"] {
        fs::create_dir(dir.0.join(name)).unwrap();
        fs::write(dir.0.join(name).join("file"), name).unwrap();
    }
    let root = Some(dir.0.clone());
    let none = None;
    let folders = Folders {
        read: &root,
        write: &root,
        edit: &root,
        public: &none,
        others: &[],
    };
    let past = Instant::now();
    std::thread::sleep(Duration::from_millis(1));
    // The first two and these are not in this file.
    for (name, args) in reaching("a/file")
        .into_iter()
        .skip(2)
        .chain(reaching("a").into_iter().skip(2))
        .chain([
            ("hostList", vec![text(""), Val::Bool(true)]),
            ("hostCreateFolder", vec![text("new")]),
        ])
        .filter(|(name, _)| !["hostReadLines", "hostReadOrNull"].contains(name))
    {
        let result = call(name, &args, &folders, past);
        assert_eq!(result, Err("KS_TIMEOUT"), "{name}");
    }
    assert_eq!(dir.names(), ["a", "b"]);
    assert_eq!(fs::read(dir.0.join("a/file")).unwrap(), b"a");
}

#[test]
fn a_long_listing_says_that_it_ends_early() {
    let dir = Temp::new(&["--read"]);
    let list = || run("hostList", &[text(""), Val::Bool(true)]).unwrap();
    fs::create_dir(dir.0.join("m")).unwrap();
    // Long names reach the limit on text before the one on items.
    let long = |n: usize| format!("m/{n:05}{}", "x".repeat(200));
    for n in 0..3000 {
        fs::write(dir.0.join(long(n)), "").unwrap();
    }
    fs::write(dir.0.join("z"), "").unwrap();
    let found = list();
    let names = listed(&found);
    assert_eq!(field(&found, "more"), Val::Bool(true));
    assert_eq!(names[..2], ["m".to_owned(), long(0)]);
    assert_eq!(names[names.len() - 1], long(names.len() - 2));
    assert!(names.is_sorted() && names.len() < 3000);
    // The value is one that a program can hold and print.
    let json = crate::domain::call(found.clone(), "toJson", &[]).unwrap();
    assert!(matches!(json, Val::Str(json) if json.len() > TEXT / 2));
    assert_eq!(found, list());
    fs::remove_dir_all(dir.0.join("m")).unwrap();
    let found = list();
    assert_eq!(field(&found, "more"), Val::Bool(false));
    assert_eq!(listed(&found), ["z"]);
}

#[test]
fn a_deep_tree_is_listed_and_deleted_up_to_a_limit() {
    let dir = Temp::new(&["--read", "--edit"]);
    let deep = |levels: usize| vec!["d"; levels].join("/");
    fs::create_dir_all(dir.0.join(deep(DEPTH + 1))).unwrap();
    let found = run("hostList", &[text(""), Val::Bool(true)]).unwrap();
    assert_eq!(listed(&found).len(), DEPTH);
    assert_eq!(field(&found, "more"), Val::Bool(true));
    let delete = [text("d"), Val::Bool(true)];
    assert_eq!(run("hostDelete", &delete), Err(LIMIT.into()));
    assert!(dir.0.join(deep(DEPTH + 1)).exists());
    fs::remove_dir(dir.0.join(deep(DEPTH + 1))).unwrap();
    assert_eq!(run("hostDelete", &delete), Ok(Val::Bool(true)));
}

#[test]
fn a_granted_program_cannot_be_replaced_and_run() {
    let dir = Temp::new(&[]);
    let program = dir.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let folder = dir.0.to_str().unwrap();
    for flag in ["--exec", "--service"] {
        let flags = [flag, program.to_str().unwrap(), "--edit", folder];
        let flags = flags.map(str::to_owned);
        configure(&flags[..2]).unwrap();
        assert_eq!(configure(&flags), Err(DENIED.into()));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_granted_folder_stays_under_any_spelling() {
    let dir = Temp::new(&[]);
    fs::create_dir_all(dir.0.join("Data/In")).unwrap();
    if !dir.0.join("data").exists() {
        return; // The disk tells the two apart, and so does the check.
    }
    let folder = |name: &str| dir.0.join(name).to_str().unwrap().to_owned();
    configure(&[
        "--edit".into(),
        folder(""),
        "--read".into(),
        folder("data/in"),
    ])
    .unwrap();
    for name in ["Data", "DATA", "data/in", "DATA/IN"] {
        assert_eq!(
            run("hostDelete", &[text(name), Val::Bool(true)]),
            Err(DENIED.into()),
            "{name}"
        );
        assert_eq!(
            run("hostMove", &[text(name), text("new")]),
            Err(DENIED.into())
        );
    }
}
