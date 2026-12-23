//! Free lists for small blocks. Scripts create millions of tiny objects, this is much cheaper than malloc.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const STEP: usize = 16;
const CLASSES: usize = 16; // blocks up to 256 bytes
const CHUNK: usize = 1 << 18;

struct Lists { free: [Cell<*mut u8>; CLASSES], cur: Cell<*mut u8>, end: Cell<*mut u8> }
thread_local! { static L: Lists = const { Lists { free: [const { Cell::new(std::ptr::null_mut()) }; CLASSES], cur: Cell::new(std::ptr::null_mut()), end: Cell::new(std::ptr::null_mut()) } }; }

pub struct Pool;

// Every thread only touches its own lists. A block freed by another thread just moves to that thread's list.
unsafe impl GlobalAlloc for Pool {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.size() > STEP * CLASSES || l.align() > STEP || l.size() == 0 { return System.alloc(l); }
        let c = (l.size() - 1) / STEP;
        L.with(|t| {
            let p = t.free[c].get();
            if !p.is_null() { t.free[c].set(*(p as *mut *mut u8)); return p; }
            let n = (c + 1) * STEP;
            if (t.end.get() as usize) - (t.cur.get() as usize) < n {
                let b = System.alloc(Layout::from_size_align_unchecked(CHUNK, STEP));
                if b.is_null() { return b; }
                t.cur.set(b); t.end.set(b.add(CHUNK));
            }
            let p = t.cur.get(); t.cur.set(p.add(n)); p
        })
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if l.size() > STEP * CLASSES || l.align() > STEP || l.size() == 0 { return System.dealloc(p, l); }
        let c = (l.size() - 1) / STEP;
        L.with(|t| { *(p as *mut *mut u8) = t.free[c].get(); t.free[c].set(p); })
    }
}
