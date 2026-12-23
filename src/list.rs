//! Storage of an array. Like a `Vec`, but taking elements off the front is free, because queues do that all the time.
use crate::value::Value;
use std::ops::{Deref, DerefMut, RangeBounds};

#[derive(Default)]
pub struct List { v: Vec<Value>, head: usize }

impl List {
    pub const VEC: usize = std::mem::offset_of!(List, v); pub const HEAD: usize = std::mem::offset_of!(List, head);
    pub fn to_vec(&self) -> Vec<Value> { crate::value::copy(self) }
    /// The plain `Vec`, for everything that is not worth an own method.
    fn vec(&mut self) -> &mut Vec<Value> { if self.head > 0 { self.v.drain(..self.head); self.head = 0; } &mut self.v }
    pub fn shift(&mut self) -> Option<Value> {
        if self.head == self.v.len() { return None; }
        let x = std::mem::replace(&mut self.v[self.head], Value::Nil); self.head += 1;
        // give the memory back when more than half of it is unused
        if self.head >= 32 && self.head * 2 > self.v.len() { self.vec(); }
        Some(x)
    }
    #[inline] pub fn push(&mut self, x: Value) { self.v.push(x) }
    #[inline] pub fn pop(&mut self) -> Option<Value> { if self.head == self.v.len() { None } else { self.v.pop() } }
    pub fn extend(&mut self, i: impl IntoIterator<Item = Value>) { self.v.extend(i) }
    pub fn insert(&mut self, i: usize, x: Value) { if i == 0 && self.head > 0 { self.head -= 1; self.v[self.head] = x; } else { self.vec().insert(i, x) } }
    pub fn remove(&mut self, i: usize) -> Value { 
        // close the gap from the shorter side
        if i < self.len() / 2 { self[..=i].rotate_right(1); return self.shift().unwrap_or(Value::Nil); }
        self.v.remove(self.head + i)
     }
    pub fn clear(&mut self) { self.v.clear(); self.head = 0; }
    pub fn retain(&mut self, f: impl FnMut(&Value) -> bool) { self.vec().retain(f) }
    pub fn drain(&mut self, r: impl RangeBounds<usize>) -> std::vec::Drain<'_, Value> { self.vec().drain(r) }
    pub fn splice(&mut self, r: impl RangeBounds<usize>, x: Vec<Value>) { self.vec().splice(r, x); }
}
/// Numbers need no look at every single entry.
impl Drop for List { fn drop(&mut self) { if crate::value::all_plain(&self.v) { unsafe { self.v.set_len(0) } } } }
impl Deref for List { type Target = [Value]; #[inline(always)] fn deref(&self) -> &[Value] { debug_assert!(self.head <= self.v.len()); unsafe { self.v.get_unchecked(self.head..) } } }
impl DerefMut for List { #[inline(always)] fn deref_mut(&mut self) -> &mut [Value] { &mut self.v[self.head..] } }
impl From<Vec<Value>> for List { fn from(v: Vec<Value>) -> List { List { v, head: 0 } } }
impl PartialEq for List { fn eq(&self, o: &List) -> bool { **self == **o } }
