//! The signal that asks a worker to end after the job it has. The first one is
//! only noted, so the job goes on. The next one ends the program as it would
//! have.
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

static ASKED: AtomicBool = AtomicBool::new(false);

/// Whether one of the signals came since `listen`.
pub fn asked() -> bool {
    ASKED.load(SeqCst)
}

/// Takes SIGINT and SIGTERM, on Windows the events of a console. One that the
/// program was started to ignore stays ignored.
pub fn listen() {
    system::listen();
}

#[cfg(unix)]
mod system {
    use std::{ffi::c_int, sync::atomic::Ordering::SeqCst};

    const DEFAULT: usize = 0;
    const IGNORE: usize = 1;
    /// SIGINT and SIGTERM.
    const SIGNALS: [c_int; 2] = [2, 15];

    unsafe extern "C" {
        fn signal(number: c_int, action: usize) -> usize;
    }

    extern "C" fn note(number: c_int) {
        super::ASKED.store(true, SeqCst);
        // SAFETY: `signal` may be called from a signal handler.
        unsafe { signal(number, DEFAULT) };
    }

    pub fn listen() {
        let note = note as extern "C" fn(c_int) as usize;
        for number in SIGNALS {
            // SAFETY: `note` stays valid for the whole run.
            unsafe {
                if signal(number, note) == IGNORE {
                    signal(number, IGNORE);
                }
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use std::sync::atomic::Ordering::SeqCst;

    unsafe extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    // Not handled the second time, so that the system ends the program.
    unsafe extern "system" fn note(_: u32) -> i32 {
        i32::from(!super::ASKED.swap(true, SeqCst))
    }

    pub fn listen() {
        // SAFETY: `note` stays valid for the whole run.
        unsafe { SetConsoleCtrlHandler(Some(note), 1) };
    }
}

#[cfg(not(any(unix, windows)))]
mod system {
    pub fn listen() {}
}
