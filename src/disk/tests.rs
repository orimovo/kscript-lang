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

/// Another program replaces the file in one step between the check and the use,
/// as two that run the same script do. Once is no reason to stop.
#[test]
fn a_file_that_is_replaced_at_that_moment_is_looked_at_again() {
    let dir = Temp::new(&["--read", "--write", "--edit"]);
    let calls = [
        "hostRead",
        "hostReadBytes",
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
            "hostRead" => assert_eq!(result, Ok(text("the newer text"))),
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
    };
    let past = Instant::now();
    std::thread::sleep(Duration::from_millis(1));
    // The first two and the one that reads lines are not in this file.
    for (name, args) in reaching("a/file")
        .into_iter()
        .skip(2)
        .chain(reaching("a").into_iter().skip(2))
        .chain([
            ("hostList", vec![text(""), Val::Bool(true)]),
            ("hostCreateFolder", vec![text("new")]),
        ])
        .filter(|(name, _)| *name != "hostReadLines")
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
