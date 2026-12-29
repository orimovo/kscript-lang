//! The system allocator, counting what the process holds and what each run may
//! still take. With the calls in `orphan`, `terminal` and `links` this is the only unsafe
//! code of KScript (docs/security.md, "Memory budget"): it forwards every call
//! unchanged, decides nothing and never refuses an allocation. The runtime
//! asks `left` between operations and stops there. `unwind` below only names
//! functions for the linker.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::atomic::{AtomicIsize, Ordering::Relaxed},
};

/// Charged for each block beside its size: the allocator's own header and
/// rounding.
pub const HEADER: usize = 16;
/// Taken from a run when the process passes its ceiling, so its next look at
/// `left` finds nothing.
const TRIP: isize = isize::MAX / 8;
/// A run that lets go of more than this has to ask again before it grows back:
/// what it freed can still be the process's memory.
const LOOK: isize = 1 << 20;

/// What the process holds. Exact whenever no run is under way, and otherwise
/// off by at most one batch for each run.
static HELD: AtomicIsize = AtomicIsize::new(0);
/// The part of it that runs under way took since they began.
static RUNS: AtomicIsize = AtomicIsize::new(0);
static CEILING: AtomicIsize = AtomicIsize::new(isize::MAX);

struct Count {
    left: Cell<isize>,
    pending: Cell<isize>,
    /// Zero outside a run: every change goes to the total at once, so a
    /// thread leaves nothing uncounted when it ends.
    batch: Cell<usize>,
    /// Taken from `left` for a reason above, and given back by `settle`.
    withheld: Cell<isize>,
}

thread_local! {
    // Constant and without a destructor, so reading it never allocates and it
    // stays readable while a thread ends.
    static COUNT: Count = const {
        Count {
            left: Cell::new(0),
            pending: Cell::new(0),
            batch: Cell::new(0),
            withheld: Cell::new(0),
        }
    };
}

impl Count {
    #[inline(always)]
    fn add(&self, bytes: isize) {
        self.left.set(self.left.get().wrapping_sub(bytes));
        let pending = self.pending.get().wrapping_add(bytes);
        self.pending.set(pending);
        if pending.unsigned_abs() > self.batch.get() {
            self.flush();
        }
    }

    #[cold]
    fn flush(&self) {
        let bytes = self.pending.replace(0);
        let held = HELD.fetch_add(bytes, Relaxed).wrapping_add(bytes);
        if self.batch.get() == 0 {
            return;
        }
        RUNS.fetch_add(bytes, Relaxed);
        if held > CEILING.load(Relaxed) && self.withheld.get() < TRIP {
            self.withhold(TRIP);
        } else if bytes < 0 && self.left.get() > LOOK {
            self.withhold(self.left.get() - LOOK);
        }
    }

    fn withhold(&self, bytes: isize) {
        self.left.set(self.left.get().wrapping_sub(bytes));
        self.withheld.set(self.withheld.get().wrapping_add(bytes));
    }
}

/// Bytes this run may still take. Below zero it has taken too much, or the
/// process has.
#[inline(always)]
pub fn left() -> isize {
    COUNT.with(|count| count.left.get())
}

/// What this run was granted and has not taken, whatever is withheld from it
/// until its next look.
pub fn unspent() -> isize {
    COUNT.with(|count| count.left.get().wrapping_add(count.withheld.get()))
}

/// Lets this run take `bytes` more, or fewer when negative.
pub fn grant(bytes: isize) {
    COUNT.with(|count| count.left.set(count.left.get().wrapping_add(bytes)));
}

/// A run begins on this thread and may take `bytes`. The total learns of its
/// changes once they pass `batch`.
pub fn begin(bytes: isize, batch: usize) {
    COUNT.with(|count| {
        count.left.set(bytes);
        count.batch.set(batch);
    });
}

/// The run ends. `net` is what it took and did not give back.
pub fn end(net: isize) {
    COUNT.with(|count| {
        count.flush();
        count.batch.set(0);
        count.withheld.set(0);
    });
    RUNS.fetch_sub(net, Relaxed);
}

/// This run now holds `bytes` another thread made, or with a negative number
/// gave them away. The process holds as much as before.
pub fn adopt(bytes: isize) {
    COUNT.with(|count| {
        if count.batch.get() > 0 {
            count.left.set(count.left.get().wrapping_sub(bytes));
            RUNS.fetch_add(bytes, Relaxed);
        }
    });
}

/// Undoes what the total took from `left`, so that it shows what the run may
/// really take. Whoever calls this looks at the whole process next.
pub fn settle() {
    COUNT.with(|count| {
        let withheld = count.withheld.take();
        count.left.set(count.left.get().wrapping_add(withheld));
    });
}

/// Runs are told once the process holds more than this.
pub fn ceiling(bytes: isize) {
    CEILING.store(bytes, Relaxed);
}

/// What the process holds, and how much of it belongs to runs under way.
pub fn held() -> (isize, isize) {
    (HELD.load(Relaxed), RUNS.load(Relaxed))
}

/// Gives pages of freed blocks back to the system. glibc keeps them for each
/// thread otherwise, and they are the process's memory all the same.
pub fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: glibc's own function, safe to call from any thread at any
        // time. It touches only blocks that are already free.
        unsafe { malloc_trim(0) };
    }
}

/// Lets glibc keep at most `count` pools of blocks. By default nearly every new
/// thread gets its own, which then keeps what that thread freed.
pub fn pools(count: usize) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const ARENA_MAX: i32 = -8;
        unsafe extern "C" {
            fn mallopt(option: i32, value: i32) -> i32;
        }
        // SAFETY: glibc's own function, which takes two numbers and locks what
        // it changes.
        unsafe { mallopt(ARENA_MAX, i32::try_from(count).unwrap_or(1).max(1)) };
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = count;
}

/// Sets how much the system buffers in each direction for a socket, and for
/// every connection it accepts later. It keeps up to twice this, and up to
/// several megabytes for a slow client when nobody says.
///
/// Only where these numbers are known to mean that. Elsewhere the system's own
/// sizes stay.
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "arm",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )
))]
pub fn buffers(socket: i32, bytes: usize) {
    const SOL_SOCKET: i32 = 1;
    const SO_SNDBUF: i32 = 7;
    const SO_RCVBUF: i32 = 8;
    unsafe extern "C" {
        fn setsockopt(socket: i32, level: i32, name: i32, value: *const i32, size: u32) -> i32;
    }
    let value = i32::try_from(bytes).unwrap_or(i32::MAX);
    for name in [SO_SNDBUF, SO_RCVBUF] {
        // SAFETY: `value` is a live integer of the size given, which the call
        // only reads. A descriptor that is no socket is an error, and a missed
        // setting only leaves the default.
        unsafe { setsockopt(socket, SOL_SOCKET, name, &value, size_of::<i32>() as u32) };
    }
}

#[cfg(all(
    target_os = "linux",
    not(any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "arm",
        target_arch = "aarch64",
        target_arch = "riscv64"
    ))
))]
pub fn buffers(_: i32, _: usize) {}

/// Waits until a listener has a connection to take, or for one that is no
/// listener any more. The caller then takes it without waiting.
#[cfg(target_vendor = "apple")]
pub fn readable(socket: i32) {
    #[repr(C)]
    struct Waited {
        socket: i32,
        events: i16,
        found: i16,
    }
    const POLLIN: i16 = 1;
    unsafe extern "C" {
        fn poll(all: *mut Waited, count: u32, milliseconds: i32) -> i32;
    }
    let mut one = Waited {
        socket,
        events: POLLIN,
        found: 0,
    };
    // SAFETY: `one` is a live `pollfd`, and the count is one. An interrupted
    // wait returns early, which the caller takes as nothing to accept.
    unsafe { poll(&mut one, 1, -1) };
}

/// Release builds for Linux abort on a panic and carry no unwind tables
/// (build.rs), so no stack can be walked. The standard library still links a
/// reader of debug information to print one, and for musl an unwinder too: 200
/// to 265 KB of the CLI. These answer that there are no frames, which leaves
/// both out. The panic message, its place and the exit status stay the same.
///
/// The list has what the standard library names on x86-64 and ARM64, and the
/// two that only `panic_unwind` adds. With one missing, the linker takes the
/// original file and stops at names it finds twice, which are all in the list
/// already. docs/performance.md shows how to find the missing one.
#[cfg(all(target_os = "linux", panic = "abort", not(debug_assertions)))]
mod unwind {
    use std::ffi::{c_int, c_void};

    /// `_URC_END_OF_STACK`.
    const END: c_int = 5;

    macro_rules! nothing {
        ($($name:ident($($arg:ident),+) $(-> $out:ty = $value:expr)?;)+) => {$(
            // SAFETY: the name and the arguments are those of the C++ ABI, and
            // the body reads none of them. Nothing else in the program has it.
            #[unsafe(no_mangle)]
            extern "C" fn $name($($arg: *mut c_void),+) $(-> $out)? {
                let _ = ($($arg),+);
                $($value)?
            }
        )+};
    }

    nothing! {
        _Unwind_Backtrace(trace, argument) -> c_int = END;
        _Unwind_GetIP(context) -> usize = 0;
        _Unwind_GetIPInfo(context, before) -> usize = 0;
        _Unwind_GetCFA(context) -> usize = 0;
        _Unwind_FindEnclosingFunction(place) -> usize = 0;
        _Unwind_GetLanguageSpecificData(context) -> usize = 0;
        _Unwind_GetRegionStart(context) -> usize = 0;
        _Unwind_GetTextRelBase(context) -> usize = 0;
        _Unwind_GetDataRelBase(context) -> usize = 0;
        _Unwind_SetGR(context, register, value);
        _Unwind_SetIP(context, value);
        _Unwind_DeleteException(exception);
        _Unwind_RaiseException(exception) -> c_int = END;
    }

    /// Only code that unwinds ends here, and none is built.
    // SAFETY: as above. It never returns, as its callers expect.
    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_Resume(_: *mut c_void) -> ! {
        std::process::abort()
    }
}

/// What a block takes, with its header. The allocator knows, so whoever frees
/// one need not say: that alone makes a program much smaller.
#[inline(always)]
fn block(block: *mut u8, layout: usize) -> isize {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        unsafe extern "C" {
            #[cfg_attr(target_os = "macos", link_name = "malloc_size")]
            fn malloc_usable_size(block: *mut u8) -> usize;
        }
        let _ = layout;
        // SAFETY: `block` is one of the system allocator's that is not freed
        // yet, and the function only reads what the allocator noted about it.
        unsafe { malloc_usable_size(block) }.wrapping_add(HEADER) as isize
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = block;
        layout.wrapping_add(HEADER) as isize
    }
}

pub struct Meter;

impl Meter {
    // Wrapping keeps even a wrong size from panicking inside the allocator.
    #[inline(always)]
    fn took(new: *mut u8, size: usize) -> *mut u8 {
        if !new.is_null() {
            COUNT.with(|count| count.add(block(new, size)));
        }
        new
    }
}

// SAFETY: every method passes its arguments to `System` unchanged and returns
// its result unchanged, so `System` upholds the contract of `GlobalAlloc` as
// long as the caller does. Counting touches one thread-local without a
// destructor and three atomics: it neither allocates nor panics.
//
// None is inlined: each is used in thousands of places.
unsafe impl GlobalAlloc for Meter {
    #[inline(never)]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's guarantees for `layout` are those of `System`.
        Self::took(unsafe { System.alloc(layout) }, layout.size())
    }

    #[inline(never)]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as in `alloc`.
        Self::took(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }

    #[inline(never)]
    unsafe fn dealloc(&self, old: *mut u8, layout: Layout) {
        COUNT.with(|count| count.add(block(old, layout.size()).wrapping_neg()));
        // SAFETY: `old` came from `System`, through this type, with `layout`.
        unsafe { System.dealloc(old, layout) };
    }

    #[inline(never)]
    unsafe fn realloc(&self, old: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let before = block(old, layout.size());
        // SAFETY: as in `dealloc`, and the caller vouches for `size`.
        let new = unsafe { System.realloc(old, layout, size) };
        // On failure the old block is still there.
        if !new.is_null() {
            COUNT.with(|count| count.add(block(new, size).wrapping_sub(before)));
        }
        new
    }
}

/// Ends one process that the host started when the host stops. The provider that
/// a site asks at its start may ignore its signals and the end of its input, and
/// would stay. Unix and Windows: elsewhere nothing is done.
pub mod orphan {
    #[cfg(unix)]
    mod system {
        use std::{
            ffi::c_int,
            sync::atomic::{AtomicI32, Ordering::SeqCst},
        };

        /// SIGHUP, SIGINT, SIGQUIT and SIGTERM.
        const SIGNALS: [c_int; 4] = [1, 2, 3, 15];
        const KILL: c_int = 9;
        const DEFAULT: usize = 0;
        const FAILED: usize = usize::MAX;
        static CHILD: AtomicI32 = AtomicI32::new(0);
        /// The programs that a script started and that run now. No more than
        /// these run at once.
        static STARTED: [AtomicI32; 8] = [const { AtomicI32::new(0) }; 8];

        unsafe extern "C" {
            fn signal(number: c_int, action: usize) -> usize;
            fn raise(number: c_int) -> c_int;
            fn kill(process: c_int, number: c_int) -> c_int;
        }

        /// Kills the process that is tied, if any, without waiting for it.
        pub fn end() {
            let child = CHILD.swap(0, SeqCst);
            if child > 0 {
                // SAFETY: the number of a child that was not yet waited for.
                unsafe { kill(child, KILL) };
            }
        }

        /// Kills the programs that the script started. Only for a signal that
        /// ends the process: the end of a run does not end them.
        pub fn end_started() {
            for slot in &STARTED {
                let child = slot.swap(0, SeqCst);
                if child > 0 {
                    // SAFETY: the number of a child that was not yet waited for.
                    unsafe { kill(child, KILL) };
                }
            }
        }

        /// Ends the children, then lets the signal stop the host as it would
        /// have. Each call here may be made from a signal handler.
        extern "C" fn stop(number: c_int) {
            end();
            end_started();
            // SAFETY: both may be called from a signal handler.
            unsafe {
                signal(number, DEFAULT);
                raise(number);
            }
        }

        fn handler() -> usize {
            stop as extern "C" fn(c_int) as usize
        }

        /// Until this is dropped, a stop of the host ends the child first. Drop
        /// it before the child is waited for, while its number is still its own.
        pub struct Tied;

        pub fn tie(child: u32) -> Tied {
            CHILD.store(i32::try_from(child).unwrap_or(0), SeqCst);
            handle();
            Tied
        }

        /// Puts `stop` where a signal would end the host.
        fn handle() {
            for number in SIGNALS {
                // SAFETY: `stop` stays valid, and `old` is what was found.
                unsafe {
                    let old = signal(number, handler());
                    // One that the program ignores or handles does not stop it
                    // here. Whoever handles it calls `end`.
                    if old != DEFAULT && old != FAILED {
                        signal(number, old);
                    }
                }
            }
        }

        /// Until this is dropped, a signal that ends the host ends the program
        /// first. Drop it before the program is waited for.
        pub struct Started(Option<usize>);

        pub fn started(child: u32) -> Started {
            let child = i32::try_from(child).unwrap_or(0);
            let free = |slot: &AtomicI32| slot.compare_exchange(0, child, SeqCst, SeqCst).is_ok();
            let slot = STARTED.iter().position(free);
            handle();
            Started(slot)
        }

        impl Drop for Started {
            fn drop(&mut self) {
                if let Some(slot) = self.0 {
                    STARTED[slot].store(0, SeqCst);
                }
            }
        }

        impl Drop for Tied {
            fn drop(&mut self) {
                CHILD.store(0, SeqCst);
                // A started program still wants the handler.
                if STARTED.iter().any(|slot| slot.load(SeqCst) != 0) {
                    return;
                }
                for number in SIGNALS {
                    // SAFETY: gives back only what `tie` put in place.
                    unsafe {
                        let old = signal(number, DEFAULT);
                        if old != handler() && old != FAILED {
                            signal(number, old);
                        }
                    }
                }
            }
        }
    }

    /// Windows keeps a handle of its own for each program: a handle stays with
    /// one process, where its number may go to another.
    #[cfg(windows)]
    mod system {
        use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};

        const TERMINATE: u32 = 1;
        /// What a program that was ended this way tells.
        const ENDED: u32 = 1;
        static CHILD: AtomicIsize = AtomicIsize::new(0);
        /// The programs that a script started and that run now. No more than
        /// these run at once.
        static STARTED: [AtomicIsize; 8] = [const { AtomicIsize::new(0) }; 8];

        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, id: u32) -> isize;
            fn TerminateProcess(process: isize, status: u32) -> i32;
            fn CloseHandle(handle: isize) -> i32;
        }

        /// A handle that can only end `child`, or 0.
        fn open(child: u32) -> isize {
            // SAFETY: it takes three numbers. The caller still holds the child,
            // so its number is its own.
            unsafe { OpenProcess(TERMINATE, 0, child) }
        }

        fn close(process: isize) {
            // SAFETY: a handle that `open` gave and that its slot let go of,
            // so nothing else closes or uses it.
            unsafe { CloseHandle(process) };
        }

        /// Ends the process in `slot`, if any, and empties it. The handle stays
        /// open: the process that asked is about to end.
        fn terminate(slot: &AtomicIsize) {
            let process = slot.swap(0, SeqCst);
            if process != 0 {
                // SAFETY: a handle that `open` gave. One that has ended is refused.
                unsafe { TerminateProcess(process, ENDED) };
            }
        }

        /// Ends the process that is tied, if any, without waiting for it.
        pub fn end() {
            terminate(&CHILD);
        }

        /// Ends the programs that the script started. Only for a stop that ends
        /// the process: the end of a run does not end them.
        pub fn end_started() {
            STARTED.iter().for_each(terminate);
        }

        /// Until this is dropped, a stop of the host ends the child first.
        pub struct Tied(isize);

        pub fn tie(child: u32) -> Tied {
            let process = open(child);
            CHILD.store(process, SeqCst);
            Tied(process)
        }

        impl Drop for Tied {
            fn drop(&mut self) {
                if self.0 != 0 && CHILD.compare_exchange(self.0, 0, SeqCst, SeqCst).is_ok() {
                    close(self.0);
                }
            }
        }

        /// Until this is dropped, a stop that ends the host ends the program
        /// first.
        pub struct Started(Option<(usize, isize)>);

        pub fn started(child: u32) -> Started {
            let process = open(child);
            if process == 0 {
                return Started(None);
            }
            let free =
                |slot: &AtomicIsize| slot.compare_exchange(0, process, SeqCst, SeqCst).is_ok();
            let slot = STARTED.iter().position(free);
            if slot.is_none() {
                close(process);
            }
            Started(slot.map(|slot| (slot, process)))
        }

        impl Drop for Started {
            fn drop(&mut self) {
                if let Some((slot, process)) = self.0
                    && STARTED[slot]
                        .compare_exchange(process, 0, SeqCst, SeqCst)
                        .is_ok()
                {
                    close(process);
                }
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    mod system {
        pub struct Tied;
        pub fn tie(_: u32) -> Tied {
            Tied
        }
        pub fn end() {}
        pub struct Started;
        pub fn started(_: u32) -> Started {
            Started
        }
        pub fn end_started() {}
    }

    pub use system::{Started, Tied, end, end_started, started, tie};
}

/// Lets a script tidy up when Ctrl+C stops it. The first one is only noted: the
/// runtime then runs each `finally` on its way out. A second one ends the
/// process at once, and so does the end of `CAP` seconds. Each way the exit
/// status is `STATUS`.
pub mod tidy {
    use std::{
        sync::{
            OnceLock,
            atomic::{AtomicU8, Ordering::SeqCst},
        },
        time::{Duration, Instant},
    };

    /// What a shell tells of a command that Ctrl-C ended.
    pub const STATUS: i32 = 130;
    const CAP: u32 = 5;
    const PENDING: u8 = 1;
    const TAKEN: u8 = 2;
    const WATCHED: u8 = 4;
    static STATE: AtomicU8 = AtomicU8::new(0);
    /// How often a thread of its own looks for the signal, to note its time.
    const LOOK: Duration = Duration::from_millis(50);
    /// Kept of `CAP` for what follows a program that had to be stopped, and for
    /// the time it took to notice the signal.
    const MARGIN: Duration = Duration::from_millis(500);
    static SINCE: OnceLock<Instant> = OnceLock::new();
    thread_local! {
        /// Set on a thread that runs beside the script, which the stop is not for.
        static ASIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// This thread is not the script's: it neither takes the stop nor ends a
    /// wait for it.
    pub fn aside() {
        ASIDE.set(true);
    }

    /// After a Ctrl+C, when a program that the script started has to be done:
    /// none may run on once the process has ended.
    pub fn ends() -> Option<Instant> {
        came().then(|| *SINCE.get_or_init(Instant::now) + Duration::from_secs(CAP.into()) - MARGIN)
    }

    pub fn watching() -> bool {
        STATE.load(SeqCst) & WATCHED != 0
    }

    /// Whether a Ctrl+C waits for the program to take it.
    pub fn pending() -> bool {
        STATE.load(std::sync::atomic::Ordering::Relaxed) & PENDING != 0 && !ASIDE.get()
    }

    /// Gives a waiting Ctrl+C to one caller.
    pub fn take() -> bool {
        !ASIDE.get()
            && STATE
                .compare_exchange(WATCHED | PENDING, WATCHED | TAKEN, SeqCst, SeqCst)
                .is_ok()
    }

    /// Whether the run was stopped.
    pub fn came() -> bool {
        STATE.load(SeqCst) & (PENDING | TAKEN) != 0
    }

    #[cfg(unix)]
    mod system {
        use super::{CAP, PENDING, STATE, STATUS, SeqCst, WATCHED};
        use std::ffi::{c_int, c_uint};

        const INTERRUPT: c_int = 2;
        const ALARM: c_int = 14;
        const DEFAULT: usize = 0;
        const FAILED: usize = usize::MAX;

        unsafe extern "C" {
            fn signal(number: c_int, action: usize) -> usize;
            fn alarm(seconds: c_uint) -> c_uint;
            fn _exit(status: c_int) -> !;
        }

        /// Each call here may be made from a signal handler.
        extern "C" fn end(_: c_int) {
            super::super::orphan::end();
            super::super::orphan::end_started();
            // SAFETY: it ends the process and takes a number.
            unsafe { _exit(STATUS) }
        }

        extern "C" fn first(number: c_int) {
            if STATE.fetch_or(PENDING, SeqCst) != WATCHED {
                end(number);
            }
            // SAFETY: it may be called from a signal handler.
            unsafe { alarm(CAP) };
        }

        pub fn watch() {
            let (first, end) = (
                first as extern "C" fn(c_int) as usize,
                end as extern "C" fn(c_int) as usize,
            );
            // SAFETY: the handlers stay valid, and `old` is what was found.
            unsafe {
                signal(ALARM, end);
                let old = signal(INTERRUPT, first);
                // One that the program ignores or handles already stays so.
                if old != DEFAULT && old != FAILED {
                    signal(INTERRUPT, old);
                }
            }
        }
    }

    #[cfg(windows)]
    mod system {
        use super::{CAP, PENDING, STATE, STATUS, SeqCst, WATCHED};

        const CTRL_C: u32 = 0;

        unsafe extern "system" {
            fn SetConsoleCtrlHandler(
                handler: Option<unsafe extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }

        /// A program that the script started may ignore the event.
        fn end_programs() {
            super::super::orphan::end();
            super::super::orphan::end_started();
        }

        fn end() -> ! {
            end_programs();
            std::process::exit(STATUS)
        }

        /// Windows runs this on a thread of its own.
        unsafe extern "system" fn first(event: u32) -> i32 {
            // Ctrl+Break or a closed console: the system ends this process.
            if event != CTRL_C {
                end_programs();
                return 0;
            }
            if STATE.fetch_or(PENDING, SeqCst) != WATCHED {
                end();
            }
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(CAP.into()));
                end();
            });
            1
        }

        pub fn watch() {
            // SAFETY: `first` stays valid for the whole process.
            unsafe { SetConsoleCtrlHandler(Some(first), 1) };
        }
    }

    #[cfg(not(any(unix, windows)))]
    mod system {
        pub fn watch() {}
    }

    /// Note a first Ctrl+C from now on instead of ending by it.
    pub fn watch() {
        if STATE.fetch_or(WATCHED, SeqCst) == 0 {
            system::watch();
            // Without the thread, the time is noted when it is first asked for.
            let _ = std::thread::Builder::new().spawn(|| {
                while !came() {
                    std::thread::sleep(LOOK);
                }
                SINCE.get_or_init(Instant::now);
            });
        }
    }
}

/// Lets a built worker end its job before it ends itself. The first SIGINT or
/// SIGTERM, or Ctrl-C on Windows, is only noted. The second ends the process at
/// once with 130.
pub mod stop {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    static ASKED: AtomicBool = AtomicBool::new(false);
    const INTERRUPTED: i32 = 130;

    #[cfg(unix)]
    mod system {
        use super::{ASKED, INTERRUPTED, SeqCst};
        use std::ffi::c_int;

        unsafe extern "C" {
            fn signal(number: c_int, action: usize) -> usize;
            fn write(file: c_int, from: *const std::ffi::c_void, length: usize) -> isize;
            fn _exit(code: c_int) -> !;
            /// Where this thread's `errno` is.
            #[cfg_attr(
                any(target_os = "linux", target_os = "emscripten"),
                link_name = "__errno_location"
            )]
            #[cfg_attr(
                any(target_vendor = "apple", target_os = "freebsd"),
                link_name = "__error"
            )]
            #[cfg_attr(
                any(target_os = "android", target_os = "netbsd", target_os = "openbsd"),
                link_name = "__errno"
            )]
            fn errno() -> *mut c_int;
        }

        extern "C" fn ask(_: c_int) {
            if ASKED.swap(true, SeqCst) {
                // SAFETY: may be called from a signal handler.
                unsafe { _exit(INTERRUPTED) };
            }
            let said = b"Finishing the job that runs. Send the signal again to stop now.\n";
            // SAFETY: may be called from a signal handler, on text that lives
            // as long as the program. What was interrupted may be about to
            // read `errno`, so it gets back what it had.
            unsafe {
                let before = *errno();
                write(2, said.as_ptr().cast(), said.len());
                *errno() = before;
            }
        }

        pub fn watch() {
            // SIGINT and SIGTERM.
            for number in [2, 15] {
                // SAFETY: `ask` stays valid and calls only what a handler may.
                unsafe { signal(number, ask as extern "C" fn(c_int) as usize) };
            }
        }
    }

    #[cfg(windows)]
    mod system {
        use super::{ASKED, INTERRUPTED, SeqCst};
        use std::io::Write;

        unsafe extern "system" {
            // As `terminal` declares it.
            fn SetConsoleCtrlHandler(
                handler: Option<unsafe extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }

        unsafe extern "system" fn ask(_: u32) -> i32 {
            if ASKED.swap(true, SeqCst) {
                std::process::exit(INTERRUPTED);
            }
            // A panic here would end the job: a closed stream is no reason.
            let _ = writeln!(
                std::io::stderr(),
                "Finishing the job that runs. Press Ctrl-C again to stop now."
            );
            1
        }

        pub fn watch() {
            // SAFETY: `ask` stays valid for as long as the process runs.
            unsafe { SetConsoleCtrlHandler(Some(ask), 1) };
        }
    }

    #[cfg(not(any(unix, windows)))]
    mod system {
        pub fn watch() {}
    }

    pub use system::watch;

    /// Whether a stop was asked for.
    pub fn asked() -> bool {
        ASKED.load(SeqCst)
    }
}

/// The name the computer gives itself. Empty when the system does not say.
pub mod machine {
    #[cfg(unix)]
    pub fn name() -> String {
        unsafe extern "C" {
            fn gethostname(to: *mut u8, room: usize) -> std::ffi::c_int;
        }
        let mut to = [0_u8; 256];
        // SAFETY: the call writes at most the length it is told, into `to`,
        // and keeps no pointer to it.
        if unsafe { gethostname(to.as_mut_ptr(), to.len()) } != 0 {
            return String::new();
        }
        let end = to.iter().position(|byte| *byte == 0).unwrap_or(to.len());
        String::from_utf8_lossy(&to[..end]).into_owned()
    }

    #[cfg(not(unix))]
    pub fn name() -> String {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;

// Last, because a generated program carries the text above and adds this file
// only when it needs it.
#[cfg(windows)]
pub mod links;
pub mod terminal;
