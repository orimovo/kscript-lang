use super::*;

#[test]
fn a_size_is_a_whole_number_of_units() {
    assert_eq!(size("64MB"), Some(64 * MB));
    assert_eq!(size("2GB"), Some(2048 * MB));
    for bad in [
        "",
        "MB",
        "64",
        "64mb",
        "064MB",
        "+1MB",
        "1.5GB",
        "-1MB",
        "64 MB",
        "99999999999999999GB",
    ] {
        assert_eq!(size(bad), None, "{bad}");
    }
}

#[test]
fn a_cgroup_line_names_its_limit_file() {
    assert_eq!(
        group("0::/a/b"),
        Some(("/sys/fs/cgroup", "/a/b", "memory.max"))
    );
    let old = Some((
        "/sys/fs/cgroup/memory",
        "/docker/x",
        "memory.limit_in_bytes",
    ));
    assert_eq!(group("4:memory:/docker/x"), old);
    assert_eq!(group("4:cpu,memory:/docker/x"), old);
    assert_eq!(group("3:cpuset:/docker/x"), None);
    assert_eq!(group("nonsense"), None);
}

#[test]
fn the_lowest_limit_on_the_way_up_counts() {
    let root = std::env::temp_dir().join(format!("ks-memory-{}", std::process::id()));
    let deep = root.join("a/b");
    std::fs::create_dir_all(&deep).unwrap();
    let write = |at: &std::path::Path, text: &str| std::fs::write(at.join("max"), text).unwrap();
    write(&root, "max\n");
    write(&root.join("a"), "1000\n");
    write(&deep, "5000\n");
    let text = root.to_str().unwrap();
    assert_eq!(lowest(text, "/a/b", "max"), Some(1000));
    assert_eq!(lowest(text, "/", "max"), None);
    // A path outside this view of the tree leaves the root's own limit.
    write(&root, "70\n");
    assert_eq!(lowest(text, "/../../x", "max"), Some(70));
    std::fs::remove_dir_all(&root).unwrap();
}

fn pool_of(budget: usize, workers: usize) -> Pool {
    Pool {
        budget,
        workers,
        running: 0,
        promised: 0,
        lent: 0,
        slack: 0,
        turns: Vec::new(),
        turn: 0,
        stuck: None,
        pressed: false,
    }
}

#[test]
fn every_part_comes_from_the_budget_and_they_never_exceed_it() {
    for budget in [MIN, 102 * MB, DEFAULT, 8192 * MB] {
        for workers in [1, 2, 4, 32] {
            for beside in [0, 3 * MB as isize, budget as isize] {
                let pool = pool_of(budget, workers);
                let (share, free) = (pool.share(beside), pool.free(beside));
                let all = share * workers as isize
                    + pool.lane(beside)
                    + free
                    + (RESERVE * workers) as isize
                    + beside;
                // Nothing is lent once the guaranteed parts take it all.
                assert_eq!(all, budget as isize, "{budget} {workers} {beside}");
                assert!(share >= SHARE as isize);
            }
        }
    }
    // Room for real work on a small server.
    assert!(pool_of(102 * MB, 4).share(3 * MB as isize) > 8 * MB as isize);
}

// Shares are promised before a cache or another worker grows. What is lent
// afterwards makes up for it.
#[test]
fn a_promise_is_kept_when_less_is_left() {
    let mut pool = pool_of(64 * MB, 2);
    pool.running = 1;
    pool.promised = pool.share(0);
    let promised = pool.promised;
    let later = 20 * MB as isize;
    let all = promised + pool.share(later) + pool.free(later) + pool.lane(later) + later;
    assert_eq!(all, 56 * MB as isize);
}

#[test]
fn a_run_is_charged_for_what_it_holds_and_nothing_beside_it() {
    let _run = enter(false).unwrap();
    let took = || OWN.get().took();
    let mut cache = Vec::<Vec<u8>>::with_capacity(1);
    let before = took();
    for _ in 0..100 {
        // Kept, then replaced: neither is the run's.
        let bytes = vec![1u8; 200_000];
        sent(bytes.capacity());
        aside(|| {
            cache.clear();
            cache.push(bytes);
        });
    }
    // Of 20 MB, no more than what the allocator rounds up.
    let rounded = 100 * 64 * 1024;
    assert!((took() - before).abs() <= rounded);
    let before = took();
    for _ in 0..100 {
        let reply = std::thread::spawn(|| vec![1u8; 200_000]).join().unwrap();
        received(reply.capacity());
        drop(reply);
    }
    // Starting a thread leaves a few bytes of its own.
    assert!((took() - before).abs() < rounded + 100_000);
}

#[test]
fn a_container_keeps_a_part_for_what_is_not_counted() {
    assert_eq!(within(1000 * MB), 800 * MB);
    assert_eq!(within(28 * MB), MIN);
    assert!(within(27 * MB) < MIN);
    assert_eq!(within(MB), 0);
}

#[test]
fn no_request_is_taken_while_the_shares_are_not_there() {
    let mut pool = pool_of(64 * MB, 4);
    pool.running = 4;
    pool.promised = 4 * pool.share(0);
    assert!(!pool.short(0));
    // The other half is there to be used by what is kept beside the runs.
    assert!(!pool.short(24 * MB as isize));
    assert!(pool.short(25 * MB as isize));
    pool.workers = 1;
    assert!(!pool.short(25 * MB as isize));
}

#[test]
fn the_youngest_that_borrowed_gives_way_when_all_would_wait() {
    let mut pool = pool_of(64 * MB, 4);
    pool.turns = (1..=4).map(|turn| (turn, State::Runs)).collect();
    assert!(pool.wait(2, 5));
    assert!(pool.wait(3, 5));
    assert!(pool.wait(1, 0));
    assert!(pool.wait(4, 0));
    // Only when that lasts.
    assert!(!pool.turns.iter().any(|other| other.1 == State::Leaves));
    pool.stuck = Instant::now().checked_sub(STUCK);
    assert!(pool.wait(4, 0));
    // The fourth has nothing to give back.
    assert_eq!(pool.turns[2], (3, State::Leaves));
    assert!(!pool.wait(3, 5));
    // While that one ends, nobody else has to.
    assert!(pool.wait(1, 0));
    assert_eq!(pool.turns[1], (2, State::Waits(5)));
    pool.turns = vec![(1, State::Runs)];
    pool.stuck = Instant::now().checked_sub(STUCK);
    assert!(!pool.wait(1, 5));
}

#[test]
fn memory_the_allocator_keeps_leaves_less_to_borrow() {
    let mut pool = pool_of(128 * MB, 4);
    let (share, free) = (pool.share(0), pool.free(0));
    pool.slack = 40 * MB as isize;
    assert_eq!(pool.free(0), free - 40 * MB as isize);
    // What is guaranteed stays.
    assert_eq!(pool.share(0), share);
}

#[test]
fn stacks_take_a_small_part_of_a_small_budget() {
    for (budget, workers, each) in [
        (16, 1, 1),
        (64, 4, 1),
        (128, 2, 4),
        (512, 4, 8),
        (4096, 1, 8),
    ] {
        assert_eq!(pool_of(budget * MB, workers).stack(), each * MB);
    }
}

/// Those that give way when another request waits for a worker.
fn given(pool: &mut Pool) -> Vec<u64> {
    pool.pressed = true;
    (1..=4).filter(|turn| pool.gives_way(*turn)).collect()
}

#[test]
fn the_youngest_that_waits_gives_its_worker_away() {
    let mut pool = pool_of(64 * MB, 4);
    pool.turns = (1..=4).map(|turn| (turn, State::Waits(0))).collect();
    // One has ended. Whoever looks first is not the youngest for that.
    pool.turns.remove(0);
    pool.wake();
    assert!(pool.wait(3, 0));
    assert_eq!(given(&mut pool), [4]);
    // One is enough: nobody is asked again, and not while that one ends.
    assert!(!pool.pressed);
    pool.mark(4, State::Leaves);
    assert!(given(&mut pool).is_empty());
}

#[test]
fn a_worker_is_only_asked_for_when_waits_for_memory_hold_them() {
    let mut pool = pool_of(64 * MB, 4);
    pool.turns = (1..=4).map(|turn| (turn, State::Waits(0))).collect();
    pool.mark(1, State::Runs);
    assert_eq!(given(&mut pool), [4]);
    // Two at work end by themselves.
    pool.mark(2, State::Runs);
    assert!(given(&mut pool).is_empty());
    // The oldest never has to.
    let mut pool = pool_of(64 * MB, 2);
    pool.turns = vec![(1, State::Waits(0)), (2, State::Runs)];
    assert!(given(&mut pool).is_empty());
}
