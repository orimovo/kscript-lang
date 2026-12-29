use super::*;
use std::sync::{Mutex, MutexGuard};

#[global_allocator]
static METER: Meter = Meter;

// The totals belong to the process, so one test at a time.
static ONE: Mutex<()> = Mutex::new(());
fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn taken<T>(work: impl FnOnce() -> T) -> (T, isize) {
    let before = left();
    let value = work();
    (value, before - left())
}

/// The allocator rounds a block up.
fn about(cost: isize, bytes: isize) -> bool {
    (bytes + HEADER as isize..bytes + HEADER as isize + 1024).contains(&cost)
}

#[test]
fn a_block_is_charged_while_it_lives() {
    let _alone = alone();
    let (block, cost) = taken(|| Vec::<u8>::with_capacity(1000));
    assert!(about(cost, 1000), "{cost}");
    assert_eq!(taken(|| drop(block)).1, -cost);
    let (block, cost) = taken(|| vec![0u64; 100]);
    assert!(about(cost, 800), "{cost}");
    assert_eq!(taken(|| drop(block)).1, -cost);
}

#[test]
fn a_resized_block_is_charged_its_new_size() {
    let _alone = alone();
    let (mut block, first) = taken(|| Vec::<u8>::with_capacity(100));
    let (_, more) = taken(|| block.reserve_exact(5000));
    assert!(about(first + more, 5000), "{first} {more}");
    block.push(1);
    let (_, less) = taken(|| block.shrink_to_fit());
    assert!(about(first + more + less, 1), "{less}");
    assert_eq!(taken(|| drop(block)).1, -(first + more + less));
}

const BIG: isize = 1 << 24;

#[test]
fn the_total_is_right_whichever_thread_frees() {
    let _alone = alone();
    let (before, _) = held();
    for _ in 0..20 {
        let block = std::thread::spawn(|| Vec::<u8>::with_capacity(BIG as usize))
            .join()
            .unwrap();
        assert!(held().0 - before > BIG / 2);
        drop(block);
    }
    assert!((held().0 - before).abs() < 1 << 20);
}

#[test]
fn a_run_is_told_when_the_process_holds_too_much() {
    let _alone = alone();
    ceiling(held().0 + BIG);
    begin(8 * BIG, 1024);
    let start = left();
    let small = vec![1u8; 4096];
    assert!(left() > 0);
    let large = vec![1u8; 2 * BIG as usize];
    assert!(left() < 0);
    settle();
    assert!(left() > 0);
    // Only what it took is gone. glibc rounds the large block up to whole pages.
    let (net, took) = (start - left(), 4096 + 2 * BIG + 32);
    assert!((took..took + (1 << 16)).contains(&net), "{net}");
    assert_eq!(held().1, net, "flushed");
    drop((small, large));
    ceiling(isize::MAX);
    settle();
    end(start - left());
    assert_eq!(held().1, 0);
}

#[test]
fn adopted_bytes_belong_to_the_run_alone() {
    let _alone = alone();
    begin(0, 1024);
    let before = held().0;
    adopt(100);
    assert_eq!((left(), held().1), (-100, 100));
    adopt(-100);
    assert_eq!(left(), 0);
    assert!((held().0 - before).abs() < 1 << 16);
    end(0);
    // Outside a run there is nothing to move.
    assert_eq!(taken(|| adopt(5)).1, 0);
}

#[test]
fn a_run_that_frees_much_asks_again() {
    let _alone = alone();
    ceiling(isize::MAX);
    begin(8 * BIG, 1024);
    let start = left();
    drop(vec![1u8; BIG as usize]);
    assert!(left() <= LOOK);
    settle();
    assert_eq!(left(), start);
    end(0);
}

#[cfg(unix)]
#[test]
fn only_a_tied_process_is_ended() {
    use std::process::Command;
    let start = || Command::new("sleep").arg("60").spawn().unwrap();
    let mut freed = start();
    drop(crate::orphan::tie(freed.id()));
    crate::orphan::end();
    assert!(freed.try_wait().unwrap().is_none());
    let _ = freed.kill();
    let _ = freed.wait();
    let mut tied = start();
    let _tie = crate::orphan::tie(tied.id());
    crate::orphan::end();
    assert!(!tied.wait().unwrap().success());
}

/// Each program that a script started has its own place: the end of a run
/// leaves them, and a stop of the process ends every one.
#[cfg(unix)]
#[test]
fn every_started_program_is_ended_by_a_stop_only() {
    use std::process::Command;
    let start = || Command::new("sleep").arg("60").spawn().unwrap();
    let (mut one, mut two) = (start(), start());
    let _one = crate::orphan::started(one.id());
    let _two = crate::orphan::started(two.id());
    crate::orphan::end();
    assert!(one.try_wait().unwrap().is_none());
    assert!(two.try_wait().unwrap().is_none());
    crate::orphan::end_started();
    assert!(!one.wait().unwrap().success());
    assert!(!two.wait().unwrap().success());
}

/// As on Unix: the end of a run leaves a started program, a stop ends it, and a
/// program that is let go of is left alone.
#[cfg(windows)]
#[test]
fn a_started_program_is_ended_by_a_stop_only() {
    use std::process::{Command, Stdio};
    let start = || {
        Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    };
    let (mut one, mut freed) = (start(), start());
    let _one = crate::orphan::started(one.id());
    drop(crate::orphan::started(freed.id()));
    crate::orphan::end();
    assert!(one.try_wait().unwrap().is_none());
    crate::orphan::end_started();
    assert!(!one.wait().unwrap().success());
    assert!(freed.try_wait().unwrap().is_none());
    let mut tied = start();
    let _tie = crate::orphan::tie(tied.id());
    crate::orphan::end();
    assert!(!tied.wait().unwrap().success());
    let _ = freed.kill();
    let _ = freed.wait();
}
