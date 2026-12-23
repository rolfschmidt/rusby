//! Storage of an array. Like a `Vec`, but taking elements off the front is free, because queues do that all the time.
use crate::value::Value;
use std::ops::{Deref, DerefMut, RangeBounds};

pub struct List { v: Vec<Value>, head: usize, /// see `slice_sum`, null for most lists. Every change of the list has to go through `changed`.
    sums: std::cell::Cell<*mut Sums> }
/// Sum of the first i entries at place i, as soon as that is worth it. `work`: entries that were added up so far, less than 0 if it cannot work.
struct Sums { work: i64, at: Vec<i64> }

impl List {
    pub const VEC: usize = std::mem::offset_of!(List, v); pub const HEAD: usize = std::mem::offset_of!(List, head); pub const SUMS: usize = std::mem::offset_of!(List, sums); pub const AT: usize = std::mem::offset_of!(Sums, at);
    /// Forgets the sums, the list is about to change.
    #[inline(always)] fn changed(&mut self) { if !self.sums.get().is_null() { self.forget(); } }
    #[inline(never)] fn forget(&mut self) { drop(unsafe { Box::from_raw(self.sums.replace(std::ptr::null_mut())) }); }
    /// Sum of `n` integers from `i` on, None if something else is in between or if it might not fit. A list whose slices are added up
    /// several times without a change in between gets sums from the start, then every further one is a subtraction.
    pub fn slice_sum(&self, i: usize, n: usize) -> Option<i64> {
        let part = |l: &List| crate::interp::int_sum(&l[i..i + n]); if n < 16 && self.sums.get().is_null() { return part(self); }
        if self.sums.get().is_null() { self.sums.set(Box::into_raw(Box::new(Sums { work: 0, at: vec![] }))); }
        let s = unsafe { &mut *self.sums.get() };
        if s.at.is_empty() {
            if s.work >= 0 { s.work += n as i64; if s.work > self.len() as i64 * 4 {
                s.work = -1;
                // small enough for all sums to fit
                if self.len() <= 1 << 24 && self.iter().all(|x| matches!(x, Value::Int(x) if x.unsigned_abs() < 1 << 38)) { let mut t = 0; s.at = Vec::with_capacity(self.len() + 1); s.at.push(0); for x in self.iter() { if let Value::Int(x) = x { t += x; } s.at.push(t); } }
            } }
            if s.at.is_empty() { return part(self); }
        }
        Some(s.at[i + n] - s.at[i])
    }
    pub fn to_vec(&self) -> Vec<Value> { crate::value::copy(self) }
    /// The plain `Vec`, for everything that is not worth an own method.
    fn vec(&mut self) -> &mut Vec<Value> { self.changed(); if self.head > 0 { self.v.drain(..self.head); self.head = 0; } &mut self.v }
    pub fn shift(&mut self) -> Option<Value> {
        if self.head == self.v.len() { return None; } self.changed();
        let x = std::mem::replace(&mut self.v[self.head], Value::Nil); self.head += 1;
        // give the memory back when more than half of it is unused
        if self.head >= 32 && self.head * 2 > self.v.len() { self.vec(); }
        Some(x)
    }
    #[inline] pub fn push(&mut self, x: Value) { self.changed(); self.v.push(x) }
    #[inline] pub fn pop(&mut self) -> Option<Value> { if self.head == self.v.len() { None } else { self.changed(); self.v.pop() } }
    pub fn extend(&mut self, i: impl IntoIterator<Item = Value>) { self.changed(); self.v.extend(i) }
    pub fn insert(&mut self, i: usize, x: Value) { self.changed(); if i == 0 && self.head > 0 { self.head -= 1; self.v[self.head] = x; } else { self.vec().insert(i, x) } }
    pub fn remove(&mut self, i: usize) -> Value { 
        // close the gap from the shorter side
        if i < self.len() / 2 { self[..=i].rotate_right(1); return self.shift().unwrap_or(Value::Nil); }
        self.changed(); self.v.remove(self.head + i)
     }
    pub fn clear(&mut self) { self.changed(); self.v.clear(); self.head = 0; }
    pub fn retain(&mut self, f: impl FnMut(&Value) -> bool) { self.vec().retain(f) }
    pub fn drain(&mut self, r: impl RangeBounds<usize>) -> std::vec::Drain<'_, Value> { self.vec().drain(r) }
    pub fn splice(&mut self, r: impl RangeBounds<usize>, x: Vec<Value>) { self.vec().splice(r, x); }
}
/// Numbers need no look at every single entry.
impl Drop for List { fn drop(&mut self) { self.changed(); if crate::value::all_plain(&self.v) { unsafe { self.v.set_len(0) } } } }
impl Deref for List { type Target = [Value]; #[inline(always)] fn deref(&self) -> &[Value] { debug_assert!(self.head <= self.v.len()); unsafe { self.v.get_unchecked(self.head..) } } }
impl DerefMut for List { #[inline(always)] fn deref_mut(&mut self) -> &mut [Value] { self.changed(); &mut self.v[self.head..] } }
impl Default for List { fn default() -> List { vec![].into() } }
impl From<Vec<Value>> for List { fn from(v: Vec<Value>) -> List { List { v, head: 0, sums: std::cell::Cell::new(std::ptr::null_mut()) } } }
impl PartialEq for List { fn eq(&self, o: &List) -> bool { crate::value::same_list(self, o) } }
