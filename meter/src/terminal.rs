//! What the standard library cannot ask of a terminal: to stop showing what is
//! typed, and how wide it is. The calls are the system's own, from the library
//! every Rust program links already. The host decides when to make them
//! (docs/security.md, "Asking a person").
#[cfg(all(
    any(target_os = "linux", target_os = "macos"),
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod system {
    use std::{
        cell::UnsafeCell,
        ffi::{c_int, c_ulong},
        sync::atomic::{AtomicBool, Ordering::SeqCst},
    };

    #[cfg(target_os = "linux")]
    type Flag = u32;
    #[cfg(target_os = "macos")]
    type Flag = c_ulong;
    #[cfg(target_os = "linux")]
    const WIDTH: c_ulong = 0x5413;
    #[cfg(target_os = "macos")]
    const WIDTH: c_ulong = 0x4008_7468;
    #[cfg(target_os = "linux")]
    const STOP: c_int = 20;
    #[cfg(target_os = "macos")]
    const STOP: c_int = 18;
    const ECHO: Flag = 8;
    /// Input comes a line at a time.
    #[cfg(target_os = "linux")]
    const LINES: Flag = 2;
    #[cfg(target_os = "macos")]
    const LINES: Flag = 0x100;
    const NOW: c_int = 0;
    const FLUSH: c_int = 2;
    const DEFAULT: usize = 0;
    const IGNORE: usize = 1;
    const FAILED: usize = usize::MAX;
    /// SIGHUP, SIGINT, SIGQUIT and SIGTERM end a program that does not handle
    /// them. SIGTSTP would leave the terminal to a shell without its echo.
    const SIGNALS: [c_int; 5] = [1, 2, 3, 15, STOP];

    /// `struct termios`: input, output, control and local flags, then what
    /// this module only hands back. The room is more than either system needs.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct State {
        flags: [Flag; 4],
        rest: [u64; 16],
    }

    #[repr(C)]
    #[derive(Default)]
    struct Size {
        rows: u16,
        columns: u16,
        pixels: [u16; 2],
    }

    unsafe extern "C" {
        fn tcgetattr(file: c_int, state: *mut State) -> c_int;
        fn tcsetattr(file: c_int, when: c_int, state: *const State) -> c_int;
        fn ioctl(file: c_int, request: c_ulong, ...) -> c_int;
        fn signal(number: c_int, action: usize) -> usize;
        fn raise(number: c_int) -> c_int;
    }

    struct Saved(UnsafeCell<State>);
    // SAFETY: written only by the one holder of `BUSY`, before a handler that
    // reads it is in place.
    unsafe impl Sync for Saved {}
    static SAVED: Saved = Saved(UnsafeCell::new(State {
        flags: [0; 4],
        rest: [0; 16],
    }));
    static BUSY: AtomicBool = AtomicBool::new(false);

    /// Shows typing again, then lets the signal end the program as it would
    /// have. Each call here may be made from a signal handler.
    extern "C" fn restore(number: c_int) {
        // SAFETY: `SAVED` was written before this handler was installed.
        unsafe {
            tcsetattr(0, NOW, SAVED.0.get());
            signal(number, DEFAULT);
            raise(number);
        }
    }

    /// Typing at standard input is not shown until this is dropped.
    pub struct Quiet([usize; SIGNALS.len()]);

    pub fn quiet() -> Option<Quiet> {
        without(ECHO, FLUSH)
    }

    /// Also gives each key as it is pressed, without waiting for its line.
    pub fn one_key() -> Option<Quiet> {
        without(ECHO | LINES, FLUSH)
    }

    /// The same for a line the program edits itself. What was typed ahead stays.
    pub fn editing() -> Option<Quiet> {
        without(ECHO | LINES, NOW)
    }

    fn without(flags: Flag, when: c_int) -> Option<Quiet> {
        if BUSY.swap(true, SeqCst) {
            return None;
        }
        // SAFETY: this thread holds `BUSY`, and no handler reads `SAVED` yet.
        let state = unsafe {
            if tcgetattr(0, SAVED.0.get()) != 0 {
                BUSY.store(false, SeqCst);
                return None;
            }
            *SAVED.0.get()
        };
        let handler = restore as extern "C" fn(c_int) as usize;
        let quiet = Quiet(SIGNALS.map(|number| {
            let action = if number == STOP { IGNORE } else { handler };
            // SAFETY: `restore` stays valid, and `old` is what was found.
            unsafe {
                let old = signal(number, action);
                // One that the program ignores or handles does not end it
                // here. Whoever handles it ends the question.
                if old != DEFAULT && old != FAILED {
                    signal(number, old);
                }
                old
            }
        }));
        let mut silent = state;
        silent.flags[3] &= !flags;
        // Typing from before the question is thrown away: it was shown.
        // SAFETY: `silent` is what the system gave, with one flag cleared.
        // Dropping `quiet` undoes the rest when this fails.
        (unsafe { tcsetattr(0, when, &silent) } == 0).then_some(quiet)
    }

    impl Drop for Quiet {
        fn drop(&mut self) {
            // SAFETY: the state and the handlers are those found by `quiet`.
            unsafe {
                tcsetattr(0, NOW, SAVED.0.get());
                for (number, old) in SIGNALS.into_iter().zip(self.0) {
                    if old != FAILED {
                        signal(number, old);
                    }
                }
            }
            BUSY.store(false, SeqCst);
        }
    }

    /// How many characters fit on a line of standard output.
    pub fn columns() -> Option<u16> {
        let mut size = Size::default();
        // SAFETY: the request writes one `struct winsize`.
        let answer = unsafe { ioctl(1, WIDTH, &mut size as *mut Size) };
        (answer == 0 && size.columns > 0).then_some(size.columns)
    }
}

// Never run: no Windows machine has tested this.
#[cfg(windows)]
mod system {
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicU32, Ordering::SeqCst},
    };

    const INPUT: u32 = -10i32 as u32;
    const OUTPUT: u32 = -11i32 as u32;
    const ECHO: u32 = 4;
    const LINES: u32 = 2;
    /// No console has this mode.
    const NONE: u32 = u32::MAX;

    #[repr(C)]
    #[derive(Default)]
    struct Screen {
        size: [i16; 2],
        cursor: [i16; 2],
        colours: u16,
        /// Left, top, right and bottom.
        window: [i16; 4],
        largest: [i16; 2],
    }

    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn GetConsoleMode(console: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(console: *mut c_void, mode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(console: *mut c_void, screen: *mut Screen) -> i32;
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    static SAVED: AtomicU32 = AtomicU32::new(NONE);

    /// Shows typing again before Ctrl-C or a closed window ends the program.
    unsafe extern "system" fn restore(_: u32) -> i32 {
        let mode = SAVED.load(SeqCst);
        if mode != NONE {
            // SAFETY: the mode is the one the console had.
            unsafe { SetConsoleMode(GetStdHandle(INPUT), mode) };
        }
        0
    }

    pub struct Quiet(u32);

    pub fn quiet() -> Option<Quiet> {
        without(ECHO)
    }

    /// Also gives each key as it is pressed. An arrow sends nothing here.
    pub fn one_key() -> Option<Quiet> {
        without(ECHO | LINES)
    }

    pub fn editing() -> Option<Quiet> {
        None
    }

    fn without(flags: u32) -> Option<Quiet> {
        let mut mode = 0;
        // SAFETY: a handle that is no console fails here.
        if unsafe { GetConsoleMode(GetStdHandle(INPUT), &mut mode) } == 0
            || SAVED.compare_exchange(NONE, mode, SeqCst, SeqCst).is_err()
        {
            return None;
        }
        let quiet = Quiet(mode);
        // SAFETY: `restore` stays valid. Dropping `quiet` undoes both.
        let done = unsafe {
            SetConsoleCtrlHandler(Some(restore), 1) != 0
                && SetConsoleMode(GetStdHandle(INPUT), mode & !flags) != 0
        };
        done.then_some(quiet)
    }

    impl Drop for Quiet {
        fn drop(&mut self) {
            // SAFETY: the mode is the one the console had.
            unsafe {
                SetConsoleMode(GetStdHandle(INPUT), self.0);
                SetConsoleCtrlHandler(Some(restore), 0);
            }
            SAVED.store(NONE, SeqCst);
        }
    }

    pub fn columns() -> Option<u16> {
        let mut screen = Screen::default();
        // SAFETY: the call writes one `CONSOLE_SCREEN_BUFFER_INFO`.
        let done = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(OUTPUT), &mut screen) } != 0;
        let [left, _, right, _] = screen.window;
        done.then(|| u16::try_from(i32::from(right) - i32::from(left) + 1).ok())
            .flatten()
    }
}

/// On any other system a password is refused rather than shown.
#[cfg(not(any(
    windows,
    all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
mod system {
    pub struct Quiet;
    pub fn quiet() -> Option<Quiet> {
        None
    }
    pub fn one_key() -> Option<Quiet> {
        None
    }
    pub fn editing() -> Option<Quiet> {
        None
    }
    pub fn columns() -> Option<u16> {
        None
    }
}

pub use system::{Quiet, columns, editing, one_key, quiet};
