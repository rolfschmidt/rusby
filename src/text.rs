//! Content of a text. Up to 23 bytes fit right into it, so the many small texts of a puzzle need no memory of their own.
use std::ops::Deref;

/// Short: the bytes, the rest is zero, and the length in the last byte. Long: address, length, and capacity with `LONG` in the
/// last byte. A text is long if and only if it does not fit, so a short and a long one are never equal.
pub struct Text { w: [u64; 3] }
pub const FIT: usize = 23;
const LONG: u64 = 0xff << 56;

impl Text {
    #[inline(always)] fn is_long(&self) -> bool { self.w[2] >= LONG }
    #[inline(always)] pub fn new(b: &str) -> Text {
        if b.len() > FIT { return Text::long(b.to_string()); }
        let mut w = [0u64; 3]; unsafe { put(b.as_ptr(), w.as_mut_ptr() as *mut u8, b.len()); } w[2] |= (b.len() as u64) << 56; Text { w }
    }
    #[inline(never)] fn long(s: String) -> Text { let mut s = std::mem::ManuallyDrop::new(s); Text { w: [s.as_mut_ptr() as u64, s.len() as u64, s.capacity() as u64 | LONG] } }
    /// Gives the memory away.
    fn take(&mut self) -> String { let w = std::mem::replace(&mut self.w, [0; 3]); let t = Text { w }; if t.is_long() { let t = std::mem::ManuallyDrop::new(t); unsafe { String::from_raw_parts(t.w[0] as *mut u8, t.w[1] as usize, (t.w[2] & !LONG) as usize) } } else { t.string() } }
    pub fn push_str(&mut self, x: &str) {
        let n = self.len();
        if !self.is_long() && n + x.len() <= FIT { unsafe { std::ptr::copy_nonoverlapping(x.as_ptr(), (self.w.as_mut_ptr() as *mut u8).add(n), x.len()); } self.w[2] += (x.len() as u64) << 56; return; }
        // enough room left
        if self.is_long() && (self.w[2] & !LONG) as usize >= n + x.len() { unsafe { std::ptr::copy_nonoverlapping(x.as_ptr(), (self.w[0] as *mut u8).add(n), x.len()); } self.w[1] += x.len() as u64; return; }
        let mut s = self.take(); s.push_str(x); *self = Text::from(s);
    }
    /// Replaces the first match in place, only what stands behind it moves.
    pub fn replace_first(&mut self, n: &str, r: &str) {
        let Some(p) = crate::find::find(self, n) else { return }; let mut s = self.take();
        unsafe {
            let v = s.as_mut_vec(); let (a, b, l) = (n.len(), r.len(), v.len()); if b > a { v.reserve(b - a); }
            let q = v.as_mut_ptr().add(p); if a != b { std::ptr::copy(q.add(a), q.add(b), l - p - a); } std::ptr::copy_nonoverlapping(r.as_ptr(), q, b); v.set_len(l - a + b);
        }
        *self = Text::from(s);
    }
    /// A copy as `String`. `to_string` would take the slow way through the formatting of Rust.
    #[inline] pub fn string(&self) -> String { String::from(&**self) }
    pub fn clear(&mut self) { *self = Text { w: [0; 3] }; }
    #[inline(always)] pub fn same(&self, o: &Text) -> bool { if self.is_long() { o.is_long() && self.w[1] == o.w[1] && self.same_long(o) } else { self.w == o.w } }
    /// Long texts that differ mostly do so at the start, at the end or in the middle, that is cheaper than to compare all of them.
    #[inline] fn same_long(&self, o: &Text) -> bool { let n = self.w[1] as usize; let f = |t: &Text, i: usize| unsafe { ((t.w[0] as *const u8).add(i) as *const u64).read_unaligned() }; [n - 8, n / 2, n / 4, 0].iter().all(|i| f(self, *i) == f(o, *i)) && **self == **o }
    /// The words of a short text, they are different for different texts.
    /// A number that sorts like the text, for up to 7 bytes: the first byte is the highest one, the length decides between equal ones.
    #[inline(always)] pub fn order(&self) -> Option<u64> { let n = self.len(); if self.is_long() || n > 7 { None } else { Some(self.w[0].swap_bytes() | n as u64) } }
    #[inline(always)] pub fn short(&self) -> Option<[u64; 3]> { if self.is_long() { None } else { Some(self.w) } }
}
impl PartialEq for Text { fn eq(&self, o: &Text) -> bool { self.same(o) } }
impl Eq for Text {}
impl PartialOrd for Text { fn partial_cmp(&self, o: &Text) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) } }
/// By bytes. Two short ones are compared as numbers whose highest byte comes first, equal bytes leave it to the length.
impl Ord for Text { #[inline] fn cmp(&self, o: &Text) -> std::cmp::Ordering { if self.is_long() || o.is_long() { return (**self).cmp(&**o); } let f = |t: &Text| t.w.map(|x| x.swap_bytes()); f(self).cmp(&f(o)) } }
/// Adds a text to one that is put together. Short ones without calling the C library.
#[inline(always)] pub fn add(o: &mut String, x: &str) { let n = x.len(); if n > FIT { o.push_str(x); return; } unsafe { let v = o.as_mut_vec(); v.reserve(FIT + 1); let k = v.len(); put(x.as_ptr(), v.as_mut_ptr().add(k), n); v.set_len(k + n); } }
/// Adds a text of up to 23 bytes to a buffer with enough room behind it.
#[inline(always)] pub fn add_to(b: &mut [u8; 72], n: &mut usize, x: &str) { if x.len() <= FIT && *n <= 48 { unsafe { put(x.as_ptr(), b.as_mut_ptr().add(*n), x.len()); } *n += x.len(); } }
/// Copies up to 23 bytes without calling the C library.
#[inline(always)] unsafe fn put(p: *const u8, q: *mut u8, n: usize) {
    if n >= 8 { if n > 16 { (q.add(8) as *mut u64).write_unaligned((p.add(8) as *const u64).read_unaligned()); } (q as *mut u64).write_unaligned((p as *const u64).read_unaligned()); (q.add(n - 8) as *mut u64).write_unaligned((p.add(n - 8) as *const u64).read_unaligned()); }
    else if n >= 4 { (q as *mut u32).write_unaligned((p as *const u32).read_unaligned()); (q.add(n - 4) as *mut u32).write_unaligned((p.add(n - 4) as *const u32).read_unaligned()); }
    else if n > 0 { *q = *p; *q.add(n / 2) = *p.add(n / 2); *q.add(n - 1) = *p.add(n - 1); }
}
impl Deref for Text { type Target = str; #[inline(always)] fn deref(&self) -> &str { unsafe { let (p, n) = if self.is_long() { (self.w[0] as *const u8, self.w[1] as usize) } else { (self.w.as_ptr() as *const u8, (self.w[2] >> 56) as usize) }; std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, n)) } } }
impl Drop for Text { #[inline(always)] fn drop(&mut self) { if self.is_long() { drop(self.take()); } } }
impl From<String> for Text { #[inline] fn from(s: String) -> Text { if s.len() > FIT { Text::long(s) } else { Text::new(&s) } } }
/// Both together, without a `String` in between if the result is short.
pub fn join(a: &str, b: &str) -> Text { if a.len() + b.len() <= FIT { let mut t = Text::new(a); t.push_str(b); t } else { let mut s = String::with_capacity(a.len() + b.len()); s.push_str(a); s.push_str(b); Text::from(s) } }
impl From<&str> for Text { #[inline(always)] fn from(s: &str) -> Text { Text::new(s) } }
impl std::fmt::Display for Text { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.pad(self) } }
impl std::fmt::Debug for Text { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { std::fmt::Debug::fmt(&**self, f) } }
