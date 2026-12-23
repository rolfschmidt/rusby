//! Free lists for small blocks. Scripts create millions of tiny objects, this is much cheaper than malloc.
//! As soon as a script needs more memory it gets pages of 2 MB instead of 4 KB. Big tables are read all over the place, and with small pages the
//! processor spends a lot of time on finding out where a page is.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const STEP: usize = 16;
const CLASSES: usize = 16; // blocks up to 256 bytes
const CHUNK: usize = 1 << 18;
const FEW: usize = 8; // chunks of that size, then bigger ones with huge pages
const BIG: usize = 1 << 23;
const PAGE: usize = 1 << 21;
const GROW: usize = 1 << 15; // from here on it is worth to ask the system for more room at the same place

extern "C" { fn mmap(a: *mut u8, n: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8; fn munmap(a: *mut u8, n: usize) -> i32; fn madvise(a: *mut u8, n: usize, advice: i32) -> i32; }
/// Asks for huge pages for the part of a block that can have them. If the system has none, everything stays as it is.
unsafe fn advise(p: *mut u8, n: usize) { let a = (p as usize + PAGE - 1) & !(PAGE - 1); let e = (p as usize + n) & !(PAGE - 1); if !p.is_null() && e > a { madvise(a as *mut u8, e - a, 14); } }
/// New memory for small blocks.
#[cold] unsafe fn chunk(t: &Lists) -> bool {
    let n = t.chunks.get(); t.chunks.set(n + 1);
    if n < FEW { let b = System.alloc(Layout::from_size_align_unchecked(CHUNK, STEP)); if b.is_null() { return false; } t.cur.set(b); t.end.set(b.add(CHUNK)); return true; }
    let m = mmap(std::ptr::null_mut(), BIG + PAGE, 3, 0x22, -1, 0); if m as usize == usize::MAX { return false; }
    let b = ((m as usize + PAGE - 1) & !(PAGE - 1)) as *mut u8; let before = b as usize - m as usize;
    if before > 0 { munmap(m, before); } if before < PAGE { munmap(b.add(BIG), PAGE - before); }
    madvise(b, BIG, 14); t.cur.set(b); t.end.set(b.add(BIG)); true
}
#[inline(always)] fn small(l: &Layout) -> bool { l.size() <= STEP * CLASSES && l.align() <= STEP && l.size() != 0 }

struct Lists { free: [Cell<*mut u8>; CLASSES], cur: Cell<*mut u8>, end: Cell<*mut u8>, chunks: Cell<usize> }
thread_local! { static L: Lists = const { Lists { free: [const { Cell::new(std::ptr::null_mut()) }; CLASSES], cur: Cell::new(std::ptr::null_mut()), end: Cell::new(std::ptr::null_mut()), chunks: Cell::new(0) } }; }

pub struct Pool;

// Every thread only touches its own lists. A block freed by another thread just moves to that thread's list.
unsafe impl GlobalAlloc for Pool {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !small(&l) { let p = System.alloc(l); if l.size() >= PAGE { advise(p, l.size()); } return p; }
        let c = (l.size() - 1) / STEP;
        L.with(|t| {
            let p = t.free[c].get();
            if !p.is_null() { t.free[c].set(*(p as *mut *mut u8)); return p; }
            let n = (c + 1) * STEP;
            if (t.end.get() as usize) - (t.cur.get() as usize) < n {
                if !chunk(t) { return std::ptr::null_mut(); }
            }
            let p = t.cur.get(); t.cur.set(p.add(n)); p
        })
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if !small(&l) { return System.dealloc(p, l); }
        let c = (l.size() - 1) / STEP;
        L.with(|t| { *(p as *mut *mut u8) = t.free[c].get(); t.free[c].set(p); })
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if !small(&l) { let p = System.alloc_zeroed(l); if l.size() >= PAGE { advise(p, l.size()); } return p; }
        let p = self.alloc(l); if !p.is_null() { p.write_bytes(0, l.size()); } p
    }
    /// A block of medium size may grow where it is. Smaller ones have faster ways in `alloc`. Really big ones are copied to a new place, because moving one splits its huge pages.
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let n = Layout::from_size_align_unchecked(size, l.align());
        if l.size() >= GROW && size >= GROW && size < PAGE { return System.realloc(p, l, size); }
        let q = self.alloc(n); if !q.is_null() { std::ptr::copy_nonoverlapping(p, q, l.size().min(size)); self.dealloc(p, l); } q
    }
}
