use super::*;
use std::sync::atomic::AtomicUsize;

/// The pool is one for the process, so its tests run one at a time.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(busy(), 0);
    guard
}

/// `count` entries that all read and use slot 0. Entry `n` starts at `n + 1`.
fn layout(count: usize) -> Vec<usize> {
    let entries = (1..=count).flat_map(|pc| [pc, 1, 1, 0]);
    [0, 1, count + 1, count]
        .into_iter()
        .chain(entries)
        .collect()
}

fn args(path: &str) -> [Val; 1] {
    [Val::Str(path.into())]
}

fn ask(path: &str, run: impl FnOnce() -> Checked<Reply>) -> Checked<Reply> {
    let deadline = Instant::now() + Duration::from_secs(5);
    read("hostRead", &args(path), deadline, || true, run)
}

fn text(value: &str) -> Checked<Reply> {
    Ok(Reply::Text(value.into()))
}

/// Runs a block on this thread: `entry` for each, on the caller and helpers.
fn block(
    count: usize,
    local: Val,
    entry: impl Fn(usize) -> Checked<Reply> + Send + Sync + 'static,
) -> Vec<Checked<Reply>> {
    let entry = Arc::new(entry);
    let ahead = entry.clone();
    let run: Arc<Run> = Arc::new(move |_, pc, _| {
        let _ = ahead(pc - 1);
    });
    let layout = layout(count);
    let locals = [local];
    let mut stack = Vec::new();
    let mut all = Vec::new();
    for n in 0..count {
        let key = mark(
            &format!("#block:0:{n}:k{n}"),
            &layout,
            0,
            &locals,
            &mut stack,
            STEPS,
            || Some(run.clone()),
        );
        stack.push(key.unwrap());
        let reply = entry(n);
        stack.push(Val::Int(n as i64));
        all.push(reply);
    }
    let end = format!("#block:0:{count}");
    let record = mark(&end, &layout, 0, &locals, &mut stack, STEPS, || None).unwrap();
    assert!(matches!(record, Val::Map(map) if map.len() == count));
    all
}

fn eventually_idle() {
    for _ in 0..500 {
        if busy() == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("a helper is still at work");
}

#[test]
fn every_read_is_made_once_whoever_makes_it() {
    let _alone = alone();
    static COUNTS: [AtomicUsize; 24] = [const { AtomicUsize::new(0) }; 24];
    static AHEAD: AtomicUsize = AtomicUsize::new(0);
    static LATE: AtomicBool = AtomicBool::new(false);
    for _ in 0..50 {
        let all = block(24, Val::Int(1), |n| {
            ask(&n.to_string(), || {
                COUNTS[n].fetch_add(1, SeqCst);
                if helping() {
                    AHEAD.fetch_add(1, SeqCst);
                    LATE.fetch_or(n >= MAX_ENTRIES, SeqCst);
                }
                std::thread::sleep(Duration::from_micros(200));
                text(&n.to_string())
            })
        });
        for (n, reply) in all.iter().enumerate() {
            assert_eq!(*reply, text(&n.to_string()));
        }
        assert_eq!(busy(), 0);
    }
    assert!(COUNTS.iter().all(|count| count.load(SeqCst) == 50));
    assert!(AHEAD.load(SeqCst) > 0);
    assert!(!LATE.load(SeqCst));
}

#[test]
fn many_callers_share_three_helpers() {
    let _alone = alone();
    static NOW: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                for _ in 0..20 {
                    let all = block(4, Val::Null, |n| {
                        ask(&n.to_string(), || {
                            if helping() {
                                MOST.fetch_max(NOW.fetch_add(1, SeqCst) + 1, SeqCst);
                            }
                            std::thread::sleep(Duration::from_millis(1));
                            if helping() {
                                NOW.fetch_sub(1, SeqCst);
                            }
                            text(&n.to_string())
                        })
                    });
                    assert_eq!(all[3], text("3"));
                }
            });
        }
    });
    assert!((1..=HELPERS).contains(&MOST.load(SeqCst)));
    assert_eq!(busy(), 0);
}

#[test]
fn a_different_question_is_never_answered_with_a_kept_reply() {
    let _alone = alone();
    let all = block(3, Val::Null, |n| {
        let who = if helping() { "helper" } else { "caller" };
        let reply = ask(&format!("{who} {n}"), || text(who));
        if n == 0 {
            // Let the helpers finish first.
            std::thread::sleep(Duration::from_millis(50));
        }
        reply
    });
    assert!(all.iter().all(|reply| *reply == text("caller")));
}

#[test]
fn a_panic_or_a_channel_that_does_not_start_leaves_the_read_to_the_caller() {
    let _alone = alone();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let panicked = block(3, Val::Null, |n| {
        if n == 0 {
            std::thread::sleep(Duration::from_millis(30));
        }
        ask("a", || if helping() { panic!() } else { text("own") })
    });
    std::panic::set_hook(hook);
    assert!(panicked.iter().all(|reply| *reply == text("own")));
    let refused = block(3, Val::Null, |n| {
        if n == 0 {
            std::thread::sleep(Duration::from_millis(30));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let who = helping();
        read(
            "hostRead",
            &args("a"),
            deadline,
            || !who,
            || {
                assert!(!who);
                text("own")
            },
        )
    });
    assert!(refused.iter().all(|reply| *reply == text("own")));
    eventually_idle();
}

#[test]
fn what_cannot_be_copied_is_not_read_ahead() {
    let _alone = alone();
    static HELPED: AtomicBool = AtomicBool::new(false);
    let large = Val::Str("x".repeat(MAX_COPIED + 1).as_str().into());
    let many = Val::List(crate::gc::Shared::new(vec![Val::Null; MAX_NODES + 1]));
    for local in [large, many] {
        block(3, local, |_| {
            HELPED.fetch_or(helping(), SeqCst);
            text("own")
        });
        assert_eq!(busy(), 0);
    }
    assert!(!HELPED.load(SeqCst));
}

#[test]
fn replies_held_for_a_block_are_bounded() {
    let _alone = alone();
    static STARTED: AtomicUsize = AtomicUsize::new(0);
    // Each entry reads up to four large texts. The caller waits in the first.
    block(8, Val::Null, |n| {
        for part in 0..4 {
            if n == 0 {
                std::thread::sleep(Duration::from_millis(50));
            }
            ask(&part.to_string(), || {
                if helping() {
                    STARTED.fetch_add(1, SeqCst);
                }
                text(&"x".repeat(MAX_BYTES))
            })?;
        }
        text("")
    });
    assert!((1..=MAX_ENTRIES).contains(&STARTED.load(SeqCst)));
    assert_eq!(busy(), 0);
}

#[test]
fn leaving_a_block_stops_its_helpers_and_frees_their_places() {
    let _alone = alone();
    let layout = layout(4);
    let run: Arc<Run> = Arc::new(|_, _, _| {
        let _ = ask("a", || {
            while !stopped() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(STOPPED)
        });
    });
    // By its last mark, by a handler outside it, and by the end of the run.
    let leave: [fn(); 3] = [|| caught(0, 99), || caught(0, 0), finish];
    for leave in leave {
        let mut stack = Vec::new();
        let start = Instant::now();
        mark(
            "#block:0:0:a",
            &layout,
            1,
            &[Val::Null],
            &mut stack,
            STEPS,
            || Some(run.clone()),
        )
        .unwrap();
        assert!(busy() > 0);
        // A handler inside the block, or in what it calls, does not end it.
        caught(1, 3);
        caught(2, 0);
        assert!(busy() > 0);
        leave();
        assert_eq!(busy(), 0);
        assert!(start.elapsed() < GRACE);
    }
    // One that does not listen keeps its place, and the caller goes on.
    static HOLD: AtomicBool = AtomicBool::new(true);
    static DEAF: AtomicUsize = AtomicUsize::new(0);
    let deaf: Arc<Run> = Arc::new(|_, _, _| {
        DEAF.fetch_add(1, SeqCst);
        while HOLD.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let start = Instant::now();
    let mut stack = Vec::new();
    mark(
        "#block:0:0:a",
        &layout,
        0,
        &[Val::Null],
        &mut stack,
        STEPS,
        || Some(deaf.clone()),
    )
    .unwrap();
    while DEAF.load(SeqCst) < HELPERS {
        std::thread::sleep(Duration::from_millis(1));
    }
    finish();
    assert!(start.elapsed() < GRACE * 4);
    assert_eq!(busy(), HELPERS);
    assert_eq!(block(3, Val::Null, |_| text("own")).len(), 3);
    HOLD.store(false, SeqCst);
    eventually_idle();
}

#[test]
fn a_helper_is_lent_reads_and_nothing_else() {
    let _alone = alone();
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-ahead-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "a").unwrap();
    let path = dir.to_str().unwrap().to_owned();
    // Everything a plain run can hold, this process's own program included.
    let exec = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(std::env::current_exe().unwrap(), &exec).unwrap();
    let flags = [
        "--read",
        &path,
        "--write",
        &path,
        "--exec",
        exec.to_str().unwrap(),
    ];
    crate::system::configure(&flags.map(str::to_owned)).unwrap();
    type Seen = Vec<(&'static str, Result<String, String>)>;
    static SEEN: Mutex<Seen> = Mutex::new(Vec::new());
    let calls = |_: usize| {
        let text = |s: &str| Val::Str(s.into());
        let list = |s: &str| Val::List(crate::gc::Shared::new(vec![Val::Str(s.into())]));
        for (name, args) in [
            ("hostWrite", vec![text("b.txt"), text("b")]),
            ("hostExchange", vec![text("a"), text("")]),
            ("hostService", vec![list("sql.query")]),
            (
                "hostServiceSave",
                vec![list("http.download"), text("b.txt"), Val::Duration(1000)],
            ),
            ("hostProcess", vec![list("a"), Val::Duration(1000)]),
            ("hostEnv", vec![text("HOME")]),
            ("hostSend", vec![text("a"), text("")]),
            ("hostReceive", vec![text("a")]),
            ("hostClock", vec![]),
            ("hostStat", vec![text("a.txt")]),
            ("hostCopy", vec![text("a.txt"), text("b.txt")]),
            ("hostReplace", vec![text("b.txt"), text("b")]),
            ("hostTerminal", vec![]),
            ("hostAsk", vec![text("?")]),
            ("hostRead", vec![text("a.txt")]),
            ("hostReadBytes", vec![text("a.txt"), Val::Int(0), Val::Null]),
            ("hostByteLength", vec![text("é")]),
            ("hostInRequest", vec![]),
        ] {
            let result = crate::system::call(name, &mut { args }).map(|value| format!("{value:?}"));
            SEEN.lock().unwrap().push((name, result));
        }
    };
    let layout = layout(2);
    let run: Arc<Run> = Arc::new(move |_, _, _| calls(1));
    let mut stack = Vec::new();
    mark(
        "#block:0:0:a",
        &layout,
        0,
        &[Val::Null],
        &mut stack,
        STEPS,
        || Some(run),
    )
    .unwrap();
    for _ in 0..500 {
        if busy() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    finish();
    crate::system::configure(&[]).unwrap();
    let seen = std::mem::take(&mut *SEEN.lock().unwrap());
    assert_eq!(seen.len(), 18);
    for (name, result) in seen {
        match name {
            "hostRead" => assert_eq!(result, Ok(format!("{:?}", Val::Str("a".into())))),
            "hostReadBytes" => assert_eq!(result, Ok(format!("{:?}", Val::Bytes([b'a'].into())))),
            "hostByteLength" => assert_eq!(result, Ok(format!("{:?}", Val::Int(2)))),
            "hostInRequest" => assert_eq!(result, Ok(format!("{:?}", Val::Bool(false)))),
            "hostAsk" => assert_eq!(result, Err("KS_ASK".into())),
            _ => assert_eq!(result, Err("KS_GRANT".into()), "{name}"),
        }
    }
    assert!(!dir.join("b.txt").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

// A stop can land once a helper has connected. The server then sees a
// connection and not one byte of the read.
#[test]
fn a_helper_stopped_before_it_writes_sends_nothing() {
    use std::io::Read;
    let ping = Val::List(crate::gc::Shared::new(vec![Val::Str("PING".into())]));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let block = Arc::new(Block::default());
    block.stop.store(true, SeqCst);
    let place = Place {
        marker: 0,
        depth: 0,
        range: (0, 0),
        entry: 1,
        read: 0,
    };
    ROLE.set(Role::Helper(place, block));
    let deadline = Instant::now() + Duration::from_secs(5);
    let reply = crate::connect::read(addr, &ping, deadline);
    ROLE.set(Role::Idle);
    assert_eq!(reply, Err(STOPPED));
    let mut sent = Vec::new();
    listener.accept().unwrap().0.read_to_end(&mut sent).unwrap();
    assert!(sent.is_empty(), "{sent:?}");
}

/// The loop of a site that `kscript run` manages, which is not `worker`.
#[cfg(feature = "ide")]
#[test]
fn a_managed_site_leaves_no_block_behind_after_a_failed_request() {
    let _alone = alone();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = port.local_addr().unwrap();
    drop(port);
    let flags = ["--serve", "--listen", &addr.to_string()].map(str::to_owned);
    crate::system::configure(&flags).unwrap();
    let client = std::thread::spawn(move || {
        (0..500)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(10));
                std::net::TcpStream::connect(addr).ok()
            })
            .unwrap()
    });
    static DONE: AtomicBool = AtomicBool::new(false);
    let layout = layout(4);
    let result = crate::system::managed(
        || DONE.load(SeqCst),
        || {
            DONE.store(true, SeqCst);
            let run: Arc<Run> = Arc::new(|_, _, _| {
                let _ = ask("a", || text("old"));
            });
            let mut stack = Vec::new();
            mark(
                "#block:0:0:a",
                &layout,
                0,
                &[Val::Null],
                &mut stack,
                STEPS,
                || Some(run),
            )
            .unwrap();
            Err(serde_json::json!({"code": "KS_INDEX"}))
        },
    );
    // The entry never received, which ends the site.
    assert!(result.is_err());
    drop(client.join().unwrap());
    crate::system::configure(&[]).unwrap();
    assert!(ROLE.with_borrow(|role| matches!(role, Role::Idle)));
    assert_eq!(busy(), 0);
    let next = block(4, Val::Null, |_| ask("a", || text("new")));
    assert!(next.iter().all(|reply| *reply == text("new")));
}

#[test]
fn closing_ends_resting_helpers_and_a_later_block_starts_new_ones() {
    let _alone = alone();
    for _ in 0..20 {
        let all = block(4, Val::Null, |n| ask(&n.to_string(), || text("a")));
        assert!(all.iter().all(|reply| *reply == text("a")));
        close();
        assert_eq!(Pool::get().threads, 0);
        assert_eq!(busy(), 0);
    }
}
