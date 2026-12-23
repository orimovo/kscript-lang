"""Writes the program with small freed blocks kept per thread. A trial, not a design."""
import sys
t = open(sys.argv[1]).read()
LARGE = len(sys.argv) > 3
CACHE = '''
// Size classes of 16 bytes up to 1 KiB. Each thread keeps at most 32 freed
// blocks of each, linked through the blocks themselves.
const CLASSES: usize = 69;
const LARGEST: usize = 1024;
struct Kept { head: Cell<[*mut u8; CLASSES]>, count: Cell<[u16; CLASSES]> }
thread_local! {
    static KEPT: Kept = const { Kept { head: Cell::new([std::ptr::null_mut(); CLASSES]), count: Cell::new([0; CLASSES]) } };
}
struct Small;
#[inline(always)]
fn class(l: Layout) -> Option<usize> {
    if l.align() > 16 || l.size() == 0 || l.size() > LARGEST { None }
    else if l.size() <= 1024 { Some((l.size() - 1) / 16) }
    else { Some(64 + (l.size() - 1).ilog2() as usize - 10) }
}
#[inline(always)]
fn bytes(c: usize) -> usize { if c < 64 { (c + 1) * 16 } else { 2048 << (c - 64) } }
#[inline(always)]
fn keep(c: usize) -> u16 { if c < 64 { 32 } else { 2 } }
#[inline(always)]
fn rounded(l: Layout) -> Layout {
    match class(l) { Some(c) => unsafe { Layout::from_size_align_unchecked(bytes(c), l.align()) }, None => l }
}
impl Small {
    #[inline(always)]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if let Some(c) = class(l) {
            let got = KEPT.with(|k| {
                let heads = unsafe { &mut *k.head.as_ptr() };
                let block = heads[c];
                if !block.is_null() {
                    heads[c] = unsafe { *(block as *mut *mut u8) };
                    unsafe { (*k.count.as_ptr())[c] -= 1 };
                }
                block
            });
            if !got.is_null() { return got; }
        }
        unsafe { System.alloc(rounded(l)) }
    }
    #[inline(always)]
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 { unsafe { System.alloc_zeroed(rounded(l)) } }
    #[inline(always)]
    unsafe fn dealloc(&self, old: *mut u8, l: Layout) {
        if let Some(c) = class(l) {
            let kept = KEPT.with(|k| {
                let counts = unsafe { &mut *k.count.as_ptr() };
                if counts[c] >= keep(c) { return false; }
                counts[c] += 1;
                let heads = unsafe { &mut *k.head.as_ptr() };
                unsafe { *(old as *mut *mut u8) = heads[c] };
                heads[c] = old;
                true
            });
            if kept { return; }
        }
        unsafe { System.dealloc(old, rounded(l)) }
    }
    #[inline(always)]
    unsafe fn realloc(&self, old: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let next = rounded(unsafe { Layout::from_size_align_unchecked(size, l.align()) });
        unsafe { System.realloc(old, rounded(l), next.size()) }
    }
}
'''
if LARGE: CACHE = CACHE.replace('LARGEST: usize = 1024', 'LARGEST: usize = 32768')
i = t.index("pub struct Meter;")
j = t.index("#[global_allocator]")
body = t[i:j]
for call in ("alloc(", "alloc_zeroed(", "dealloc(", "realloc("):
    assert body.count("System." + call) == 1
    body = body.replace("System." + call, "Small." + call)
open(sys.argv[2], "w").write(t[:i] + CACHE + body + t[j:])
