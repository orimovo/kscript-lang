use super::*;
use std::{
    fs,
    sync::{Barrier, mpsc},
    time::Duration,
};

static NEVER: AtomicBool = AtomicBool::new(false);

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

/// Runs a step for each transfer, then ends the text.
struct Steps<F>(F, usize);
impl<F: FnMut(usize) -> io::Result<usize>> Read for Steps<F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.1 += 1;
        let size = (self.0)(self.1)?;
        buffer[..size].fill(b'x');
        Ok(size)
    }
}

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let path = root.join(format!("ks-reads-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Folder(path)
    }
    fn grant(&self) -> Option<PathBuf> {
        Some(crate::system::root(self.0.to_str().unwrap()).unwrap())
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn texts_come_back_in_the_order_written() {
    let folder = Folder::new("order");
    let names: Vec<String> = (0..MAX_ENTRIES).map(|n| format!("f{n}")).collect();
    for name in &names {
        fs::write(folder.0.join(name), name).unwrap();
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let pool = Pool::default();
    let read = |names: &[&str]| files(&pool, &folder.grant(), true, names, &NEVER, soon());
    assert_eq!(read(&names).unwrap(), names);
    assert_eq!(read(&[]).unwrap(), [""; 0]);
    // Finishing in reverse changes nothing.
    let finished = AtomicUsize::new(4);
    let open = |entry: usize| {
        let finished = &finished;
        Ok(Steps(
            move |step| {
                if step <= entry + 1 {
                    return Ok(1);
                }
                while finished.load(SeqCst) != entry + 1 {
                    std::thread::yield_now();
                }
                finished.store(entry, SeqCst);
                Ok(0)
            },
            0,
        ))
    };
    let texts = group(&pool, 4, open, &NEVER, soon()).unwrap();
    assert_eq!(texts, ["x", "xx", "xxx", "xxxx"]);
    assert_eq!(pool.in_use(), (0, 0));
}

#[test]
fn a_denied_read_stays_denied() {
    let folder = Folder::new("denied");
    fs::write(folder.0.join("ok"), "ok").unwrap();
    fs::write(
        folder.0.join("large"),
        vec![b'x'; crate::values::MAX_BYTES + 1],
    )
    .unwrap();
    fs::write(folder.0.join("binary"), [255]).unwrap();
    fs::create_dir(folder.0.join("sub")).unwrap();
    let pool = Pool::default();
    let read = |root: &Option<PathBuf>, allowed, names: &[&str]| {
        files(&pool, root, allowed, names, &NEVER, soon())
    };
    let grant = folder.grant();
    let first = |result: Result<Vec<String>, Failure>| {
        let failure = result.unwrap_err();
        (failure.entry, failure.code)
    };
    // The operator's grant and the package's permission are both needed.
    assert_eq!(first(read(&None, true, &["ok"])), (Some(0), "KS_GRANT"));
    assert_eq!(first(read(&grant, false, &["ok"])), (Some(0), "KS_GRANT"));
    for (name, code) in [
        ("../ok", "KS_GRANT"),
        ("/etc/hosts", "KS_GRANT"),
        ("sub", "KS_GRANT"),
        ("missing", "KS_GRANT"),
        ("large", "KS_VALUE_LIMIT"),
        ("binary", "KS_UTF8"),
    ] {
        // One refusal, no partial result.
        let result = read(&grant, true, &["ok", name, "ok"]);
        assert_eq!(first(result), (Some(1), code), "{name}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(folder.0.join("ok"), folder.0.join("link")).unwrap();
        assert_eq!(first(read(&grant, true, &["link"])), (Some(0), "KS_GRANT"));
    }
    assert_eq!(pool.in_use(), (0, 0));
}

#[test]
fn a_helper_thread_holds_no_grants() {
    let folder = Folder::new("helper");
    fs::write(folder.0.join("ok"), "ok").unwrap();
    crate::system::configure(&["--read".into(), folder.0.to_str().unwrap().into()]).unwrap();
    let caller = std::thread::current().id();
    let both = Barrier::new(2);
    let open = |_: usize| {
        both.wait();
        let mut stack = vec![crate::values::Val::Str("ok".into())];
        let alone = crate::system::call("hostRead", &mut stack);
        assert_eq!(alone.is_ok(), std::thread::current().id() == caller);
        Ok(io::empty())
    };
    assert!(group(&Pool::default(), 2, open, &NEVER, soon()).is_ok());
    crate::system::configure(&[]).unwrap();
}

#[test]
fn too_many_entries_open_nothing() {
    let open = |_: usize| -> Checked<io::Empty> { panic!("opened") };
    let result = group(&Pool::default(), MAX_ENTRIES + 1, open, &NEVER, soon());
    assert_eq!(result.unwrap_err().code, crate::runtime::LIMIT);
}

#[test]
fn a_busy_pool_reads_in_order_on_the_caller() {
    let pool = Pool::default();
    let held: Vec<_> = std::iter::from_fn(|| pool.helper()).collect();
    assert_eq!(held.len(), MAX_HELPERS);
    let caller = std::thread::current().id();
    let order = std::sync::Mutex::new(Vec::new());
    let open = |entry: usize| {
        assert_eq!(std::thread::current().id(), caller);
        order.lock().unwrap().push(entry);
        Ok(io::empty())
    };
    assert_eq!(group(&pool, 5, open, &NEVER, soon()).unwrap().len(), 5);
    assert_eq!(*order.lock().unwrap(), [0, 1, 2, 3, 4]);
    drop(held);
    assert_eq!(pool.in_use(), (0, 0));
}

/// A later entry fails first, and the earlier failure is still the answer.
#[test]
fn the_first_failure_in_order_is_reported() {
    let pool = Pool::default();
    let later = AtomicBool::new(false);
    let open = |entry: usize| {
        if entry == 1 {
            later.store(true, SeqCst);
            return Err("KS_GRANT");
        }
        let later = &later;
        Ok(Steps(
            move |step| {
                while !later.load(SeqCst) {
                    std::thread::yield_now();
                }
                // Keeps reading: a later failure does not stop this one.
                std::thread::sleep(Duration::from_millis(5));
                if step < 4 {
                    Ok(1)
                } else {
                    Err(io::Error::other("disk"))
                }
            },
            0,
        ))
    };
    let failure = group(&pool, 2, open, &NEVER, soon()).unwrap_err();
    assert_eq!((failure.entry, failure.code), (Some(0), "KS_IO"));
    assert_eq!(failure.others, [(1, "KS_GRANT")]);
    assert_eq!(pool.in_use(), (0, 0));
}

/// An endless input ends only because its sibling failed.
#[test]
fn a_failure_stops_the_entries_after_it() {
    let pool = Pool::default();
    let running = Barrier::new(2);
    let opened = AtomicUsize::new(0);
    let open = |entry: usize| {
        opened.fetch_add(1, SeqCst);
        running.wait();
        if entry == 0 {
            return Err("KS_GRANT");
        }
        Ok(Steps(
            |_| Err(io::Error::from(io::ErrorKind::Interrupted)),
            0,
        ))
    };
    // One helper, so nothing else starts before the failure.
    let held = [pool.helper().unwrap(), pool.helper().unwrap()];
    let failure = group(&pool, 9, open, &NEVER, soon()).unwrap_err();
    let expected = Failure {
        code: "KS_GRANT",
        entry: Some(0),
        others: vec![],
    };
    assert_eq!(failure, expected);
    assert_eq!(opened.load(SeqCst), 2);
    drop(held);
    assert_eq!(pool.in_use(), (0, 0));
}

#[test]
fn cancelling_stops_every_read_and_closes_it() {
    let pool = Pool::default();
    let cancelled = AtomicBool::new(true);
    let never = |_: usize| -> Checked<io::Empty> { panic!("opened") };
    let refused = Failure {
        code: CANCELLED,
        entry: None,
        others: vec![],
    };
    // Before the first read.
    assert_eq!(group(&pool, 4, never, &cancelled, soon()), Err(refused));

    // While all four are reading. Dropping an input closes it.
    let cancelled = AtomicBool::new(false);
    let (reading, started) = mpsc::channel();
    let closed = AtomicUsize::new(0);
    struct Input<'a>(mpsc::Sender<()>, &'a AtomicUsize);
    impl Read for Input<'_> {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            let _ = self.0.send(());
            Err(io::ErrorKind::Interrupted.into())
        }
    }
    impl Drop for Input<'_> {
        fn drop(&mut self) {
            self.1.fetch_add(1, SeqCst);
        }
    }
    std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            let reading = std::sync::Mutex::new(reading);
            let open = |_: usize| Ok(Input(reading.lock().unwrap().clone(), &closed));
            group(&pool, 4, open, &cancelled, soon())
        });
        started.recv().unwrap();
        while pool.in_use() != (3, 4) {
            std::thread::yield_now();
        }
        cancelled.store(true, SeqCst);
        assert_eq!(run.join().unwrap().unwrap_err().code, CANCELLED);
    });
    assert_eq!(closed.load(SeqCst), 4);
    assert_eq!(pool.in_use(), (0, 0));
    // The next group is unaffected.
    let open = |_: usize| Ok(io::empty());
    assert_eq!(group(&pool, 4, open, &NEVER, soon()).unwrap().len(), 4);
}

/// The flag is cleared while one read has stopped and one still runs.
#[test]
fn a_cleared_flag_still_cancels_the_group() {
    let cancelled = AtomicBool::new(false);
    let pool = Pool::default();
    let open = |entry: usize| {
        let (cancelled, pool) = (&cancelled, &pool);
        Ok(Steps(
            move |step| {
                if entry == 0 && step == 1 {
                    // Inside one transfer, the other entry sees the flag.
                    // Wait on the pool, not on time: a slow runner may
                    // not have started the other read yet.
                    let patience = soon();
                    while pool.in_use().1 < 2 && Instant::now() < patience {
                        std::thread::yield_now();
                    }
                    cancelled.store(true, SeqCst);
                    while pool.in_use().1 > 1 && Instant::now() < patience {
                        std::thread::yield_now();
                    }
                    cancelled.store(false, SeqCst);
                    return Ok(0);
                }
                Err(io::ErrorKind::Interrupted.into())
            },
            0,
        ))
    };
    let failure = group(&pool, 2, open, &cancelled, soon()).unwrap_err();
    assert_eq!((failure.entry, failure.code), (None, CANCELLED));
}

#[test]
fn the_callers_deadline_ends_an_endless_read() {
    let pool = Pool::default();
    let open = |_: usize| {
        Ok(Steps(
            |_| Err(io::Error::from(io::ErrorKind::Interrupted)),
            0,
        ))
    };
    let deadline = Instant::now() + Duration::from_millis(20);
    let failure = group(&pool, 3, open, &NEVER, deadline).unwrap_err();
    assert_eq!((failure.entry, failure.code), (Some(0), "KS_TIMEOUT"));
    assert_eq!(pool.in_use(), (0, 0));
}
