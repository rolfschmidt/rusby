//! Machine code for blocks, methods and loops that run often.
//!
//! The compiler walks the syntax tree once and writes the steps one after the other. Calculations with integers, conditions,
//! local variables and jumps become machine code, everything else calls the interpreter for that one node. So every script
//! still works, and there is no way back to think about: variables always stay in their `Env`, any node can be left to the
//! interpreter at any time.
//!
//! Registers: rbx interpreter, r12 `&Rc<Env>`, r13 `&Rc<Frame>`, r14 variables, r15 variables one level further out.
//! A value travels in rax (kind) and rdx (content). Values that have to wait lie in slots on the stack.
use crate::ast::*;
use crate::hot::pure_;
use crate::interp::Interp;
use crate::value::{Value::*, *};
use crate::list::List;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// How often a piece of code ran, and its machine code: 0 for not yet, 1 for not worth it.
#[derive(Default)]
pub struct Unit { runs: Cell<u32>, code: Cell<usize>, /// how often it was translated again
    again: Cell<u8> }
pub type Fun = extern "C" fn(&Interp, &Rc<Env>, &Rc<Frame>) -> Two;
#[repr(C)] #[derive(Clone, Copy)] pub struct Two(u64, u64);
#[inline(always)] pub fn res(t: Two) -> Res { unsafe { std::mem::transmute(t) } }
#[inline(always)] fn two(r: Res) -> Two { unsafe { std::mem::transmute::<Raw, Two>(to_raw(r)) } }
#[inline(always)] unsafe fn val(t: u64, p: u64) -> Value { std::mem::transmute(Two(t, p)) }
/// What surrounds the code: it decides where `next` and `return` go.
#[derive(Clone, Copy, PartialEq)] pub enum Kind { Block, Method, Loop }

/// Runs before the code is translated. `RUSBY_JIT=0` never does it, `RUSBY_JIT=1` at once, both are for tests.
pub fn limit() -> u32 { match std::env::var("RUSBY_JIT").as_deref() { Ok("0") => u32::MAX, Ok("1") => 1, _ => 300 } }
impl Unit {
    #[inline(always)] pub fn ready(&self) -> bool { self.code.get() > 1 }
    /// Counts a run that did not come here. True if the next `get` translates it.
    pub fn soon(&self, it: &Interp) -> bool { if self.code.get() != 0 { return false; } let r = self.runs.get().saturating_add(1); self.runs.set(r); r.saturating_add(1) >= it.jit.get() }
    /// The machine code, if there is some. Counts the call and compiles when it is time.
    #[inline(always)] pub fn get(&self, it: &Interp, n: &Node, kind: Kind, void: bool, me: &Value) -> Option<Fun> {
        let c = self.code.get(); if c > 1 { return Some(unsafe { std::mem::transmute::<usize, Fun>(c) }); }
        if c == 1 { return None; }
        let r = self.runs.get().saturating_add(1); self.runs.set(r); if r < it.jit.get() { return None; }
        self.build(it, n, kind, void, me)
    }
    #[inline(never)] fn build(&self, it: &Interp, n: &Node, kind: Kind, void: bool, me: &Value) -> Option<Fun> {
        self.code.set(1); if it.redef.get() { return None; }
        let c = compile(it, n, kind, void, me, if kind != Kind::Loop && self.again.get() < 20 { Some(self) } else { None })?; self.code.set(c); Some(unsafe { std::mem::transmute::<usize, Fun>(c) })
    }
}

/// Machine code for the rest of an iterator that already runs: a loop that is only started once gets fast in the middle.
/// It belongs to one name, one kind of receiver and one state of all methods.
#[derive(Default)]
pub struct Rest { code: Cell<usize>, key: Cell<(u32, u32, u8)>, tries: Cell<u8> }
/// What an iterator walks through: a list, integers, a hash with key and value, a set.
pub const LIST: u8 = 0; pub const STEP: u8 = 1; pub const PAIRS: u8 = 2; pub const ITEMS: u8 = 3;
impl Rest {
    pub fn ready(&self, it: &Interp, name: Id, kind: u8) -> bool { self.code.get() != 0 && self.key.get() == (name.0, it.ver.get(), kind) }
    pub fn get(&self, it: &Interp, b: &Rc<Code>, name: Id, kind: u8, me: &Value) -> Option<Fun> {
        if !self.ready(it, name, kind) {
            if self.tries.get() > 3 || it.redef.get() || b.nslots > 24 || !match name.0 { s::each_with_index => b.params.plain == Some(2), s::loop_ => b.params.plain == Some(0), _ => b.params.plain.map_or(false, |n| n <= 8) } { return None; }
            self.tries.set(self.tries.get() + 1);
            self.code.set(assemble(it, Kind::Loop, false, me, |j| j.iterate(b, name.0, kind, false, None), None)?); self.key.set((name.0, it.ver.get(), kind));
        }
        Some(unsafe { std::mem::transmute::<usize, Fun>(self.code.get()) })
    }
}

// ---- memory for the code
extern "C" { fn mmap(a: *mut u8, n: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8; }
const CHUNK: usize = 1 << 20;
thread_local! { static MEM: Cell<(usize, usize)> = const { Cell::new((0, 0)) }; }
fn place(b: &[u8]) -> Option<usize> {
    let (mut at, mut end) = MEM.get();
    if at + b.len() + 16 > end { let n = CHUNK.max(b.len() + 16); let p = unsafe { mmap(std::ptr::null_mut(), n, 7, 0x22, -1, 0) } as usize; if p == usize::MAX { return None; } at = p; end = p + n; }
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), at as *mut u8, b.len()); }
    MEM.set(((at + b.len() + 15) & !15, end)); Some(at)
}

// ---- assembler
type R = u8; type L = usize;
const RAX: R = 0; const RCX: R = 1; const RDX: R = 2; const RBX: R = 3; const RSP: R = 4; const RSI: R = 6; const RDI: R = 7; const R8: R = 8; const R9: R = 9; const R12: R = 12; const R13: R = 13; const R14: R = 14; const R15: R = 15;
const JO: u8 = 0x80; const JE: u8 = 0x84; const JNE: u8 = 0x85; const JBE: u8 = 0x86; const JA: u8 = 0x87; const JNS: u8 = 0x89; const JS: u8 = 0x88; const JAE: u8 = 0x83; const JL: u8 = 0x8c; const JGE: u8 = 0x8d; const JLE: u8 = 0x8e; const JG: u8 = 0x8f;
#[derive(Default)] struct Asm { b: Vec<u8>, at: Vec<usize>, fix: Vec<(usize, L)> }
impl Asm {
    fn label(&mut self) -> L { self.at.push(usize::MAX); self.at.len() - 1 }
    fn bind(&mut self, l: L) { self.at[l] = self.b.len(); }
    fn i32(&mut self, x: i32) { self.b.extend(x.to_le_bytes()); }
    /// op reg, rm (both registers)
    fn rr(&mut self, op: &[u8], reg: R, rm: R) { self.b.push(0x48 | (reg >> 3) << 2 | rm >> 3); self.b.extend(op); self.b.push(0xc0 | (reg & 7) << 3 | rm & 7); }
    /// op reg, [base + disp]
    fn rm(&mut self, op: u8, reg: R, base: R, disp: i32) { self.b.push(0x48 | (reg >> 3) << 2 | base >> 3); self.b.push(op); self.b.push(0x80 | (reg & 7) << 3 | base & 7); if base & 7 == 4 { self.b.push(0x24); } self.i32(disp); }
    fn mov(&mut self, to: R, from: R) { if to != from { self.rr(&[0x89], from, to); } }
    fn load(&mut self, to: R, base: R, d: i32) { self.rm(0x8b, to, base, d); }
    fn store(&mut self, base: R, d: i32, from: R) { self.rm(0x89, from, base, d); }
    fn lea(&mut self, to: R, base: R, d: i32) { self.rm(0x8d, to, base, d); }
    fn imm(&mut self, to: R, x: i64) {
        if x >= 0 && x <= u32::MAX as i64 { if to > 7 { self.b.push(0x41); } self.b.push(0xb8 | to & 7); self.i32(x as u32 as i32); }
        else { self.b.push(0x48 | to >> 3); self.b.push(0xb8 | to & 7); self.b.extend(x.to_le_bytes()); }
    }
    fn cmp_imm(&mut self, r: R, x: i32) { self.b.push(0x48 | r >> 3); self.b.push(0x81); self.b.push(0xf8 | r & 7); self.i32(x); }
    fn cmp_mem(&mut self, base: R, d: i32, x: i32) { self.rm(0x81, 7, base, d); self.i32(x); }
    /// cmp dword [base + disp], x
    fn cmp_mem32(&mut self, base: R, d: i32, x: u32) { if base > 7 { self.b.push(0x41); } self.b.push(0x81); self.b.push(0xb8 | base & 7); if base & 7 == 4 { self.b.push(0x24); } self.i32(d); self.i32(x as i32); }
    fn cmp_mem8(&mut self, base: R, d: i32, x: u8) { if base > 7 { self.b.push(0x41); } self.b.push(0x80); self.b.push(0xb8 | base & 7); if base & 7 == 4 { self.b.push(0x24); } self.i32(d); self.b.push(x); }
    fn shl(&mut self, r: R, n: u8) { self.b.extend([0x48 | r >> 3, 0xc1, 0xe0 | r & 7, n]); }
    fn jcc(&mut self, c: u8, l: L) { self.b.extend([0x0f, c]); self.fix.push((self.b.len(), l)); self.i32(0); }
    fn jmp(&mut self, l: L) { self.b.push(0xe9); self.fix.push((self.b.len(), l)); self.i32(0); }
    fn call(&mut self, f: usize) { self.imm(RAX, f as i64); self.b.extend([0xff, 0xd0]); }
    fn finish(mut self) -> Vec<u8> { for (p, l) in &self.fix { let d = self.at[*l] as i64 - (*p as i64 + 4); self.b[*p..*p + 4].copy_from_slice(&(d as i32).to_le_bytes()); } self.b }
}

// ---- what the machine code calls. Pointers to nodes stay valid as long as the code is used.
type P = *const Value;
macro_rules! f { ($x:expr, ($($t:ty),*)) => { $x as extern "C" fn($($t),*) -> Two as usize } }
extern "C" fn h_eval(it: &Interp, n: &Node, env: &Rc<Env>, fr: &Rc<Frame>) -> Two { two(it.eval(n, env, fr)) }
extern "C" fn h_exec(it: &Interp, n: &Node, env: &Rc<Env>, fr: &Rc<Frame>) -> Two { two(it.exec(n, env, fr).map(|_| Nil)) }
/// Both sides of an operator, takes over the values.
extern "C" fn h_bin(it: &Interp, n: &Node, l: *mut Value, t: u64, p: u64) -> Two {
    if let (Vec2(a), Vec2(b), N::Bin(op @ (Op::Add | Op::Sub), ..), false) = unsafe { (&*l, &*std::mem::ManuallyDrop::new(val(t, p)), &n.k, it.redef.get()) } { if let (Num::I(ax), Num::I(ay), Num::I(bx), Num::I(by)) = (a.x.get(), a.y.get(), b.x.get(), b.y.get()) {
        let r = if *op == Op::Add { ax.checked_add(bx).zip(ay.checked_add(by)) } else { ax.checked_sub(bx).zip(ay.checked_sub(by)) }; if let Some((x, y)) = r { unsafe { l.read().discard(); val(t, p).discard(); } return two(Ok(Value::vi(x, y))); }
    } }
    if let (Str(a), Str(b), N::Bin(Op::Add, ..), false) = unsafe { (&*l, &*std::mem::ManuallyDrop::new(val(t, p)), &n.k, it.redef.get()) } { let r = Value::string(crate::text::join(&a.s.borrow(), &b.s.borrow())); unsafe { l.read().discard(); val(t, p).discard(); } return two(Ok(r)); }
    if let N::Bin(op @ (Op::Eq | Op::Ne), ..) = &n.k { let (a, b) = unsafe { (&*l, &*std::mem::ManuallyDrop::new(val(t, p))) }; if !matches!(a, Obj(_) | Z3(_)) && !matches!(b, Obj(_) | Z3(_)) && !it.redef.get() { let e = a == b; unsafe { l.read().discard(); val(t, p).discard(); } return two(Ok(Bool(e == (*op == Op::Eq)))); } }
    // two objects of a class without an own `==`
    if let (N::Bin(op @ (Op::Eq | Op::Ne), _, s), Obj(a), Obj(b)) = (&n.k, unsafe { &*l }, unsafe { &*std::mem::ManuallyDrop::new(val(t, p)) }) { if s.key.get() == (a.class.id, it.ver.get()) && s.core.get() && !it.redef.get() {
        let e = Rc::ptr_eq(a, b) || a.class.id == b.class.id && a.class.is_struct() && unsafe { &*l } == &Obj(b.clone()); unsafe { l.read().discard(); val(t, p).discard(); } return two(Ok(Bool(e == (*op == Op::Eq))));
    } }
    let (l, r) = unsafe { (l.read(), val(t, p)) }; let dummy; let (op, site) = match &n.k { N::Bin(op, _, s) => (*op, s), N::OpAsgn(_, op) => { dummy = Site::default(); (op_of(*op).unwrap(), &dummy) } _ => unreachable!() };
    if let (Int(x), Int(y)) = (&l, &r) { if let Some(v) = Interp::int_op(op, *x, *y) { return two(Ok(v)); } }
    it.mark(n); two(it.bin(op, l, r, site))
}
/// `list.include?(x)` and `exclude?`. `nil` for what the general way has to do.
extern "C" fn h_has(l: &Value, x: &Value, want: u64) -> Two { let Arr(l) = l else { return Two(0, 0) }; if let Obj(_) = x { return Two(0, 0); } two(Ok(Bool(Value::position(&l.borrow(), x).is_some() == (want != 0)))) }
/// `x == 'text'`
extern "C" fn h_eq_str(it: &Interp, n: &Node, l: &Value) -> Two {
    let N::Bin(op, b, site) = &n.k else { unreachable!() }; let N::Str(_, v) = &b.1.k else { unreachable!() };
    if it.redef.get() || matches!(l, Obj(_) | Z3(_)) { it.mark(n); return two(it.bin(*op, l.clone(), Value::frozen(&v.to_text()), site)); }
    two(Ok(Bool((l == v) == (*op == Op::Eq))))
}
extern "C" fn h_minmax(it: &Interp, n: &Node, l: *mut Value, t: u64, p: u64) -> Two { let N::MinMax(max, _, site) = &n.k else { unreachable!() }; let (l, r) = unsafe { (l.read(), val(t, p)) }; two(it.minmax(n, *max, l, r, site)) }
extern "C" fn h_index(it: &Interp, n: &Node, l: &Value, k: &Value) -> Two {
    let N::Idx(_, site) = &n.k else { unreachable!() };
    if !it.redef.get() { match (l, k) {
        (Arr(a), Int(i)) => { let a = a.borrow(); let j = if *i < 0 { *i + a.len() as i64 } else { *i }; return two(Ok(a.get(j as usize).cloned().unwrap_or(Nil))); }
        (Hash(h), k) => if let Some(v) = h.m.borrow().get(k) { return two(Ok(v.clone())); }
        _ => {}
    } }
    it.mark(n); let l = l.clone(); two(it.index(&l, k.clone(), site))
}
/// `text.chars.ints`
extern "C" fn h_digits(it: &Interp, n: &Node, l: &Value) -> Two {
    let N::Call(c) = &n.k else { unreachable!() }; let Some(Node { k: N::Call(k), .. }) = &c.recv else { unreachable!() };
    if let (Str(t), false) = (l, it.redef.get()) { if t.is_ascii() && it.core_only(l, k.name, &k.site) && it.core_only(&it.empty, c.name, &c.site) && it.find(l, Id(s::to_i)).is_none() {
        // a character that is no digit counts as 0, like in `to_i`
        return two(Ok(Value::arr(t.s.borrow().bytes().map(|b| Int(if b.is_ascii_digit() { (b - b'0') as i64 } else { 0 })).collect())));
    } }
    it.mark(n); let l = l.clone(); two(it.send(&l, k.name, &[], None).and_then(|x| it.send(&x, c.name, &[], None)))
}
/// `text.chars[i]`
extern "C" fn h_char(it: &Interp, n: &Node, l: &Value, k: &Value) -> Two {
    let N::Idx(b, site) = &n.k else { unreachable!() }; let N::Call(c) = &b.0.k else { unreachable!() };
    if let (Str(t), Int(i), false) = (l, k, it.redef.get()) { if it.core_only(l, c.name, &c.site) {
        let x = t.s.borrow(); if t.is_ascii() { let i = if *i < 0 { *i + x.len() as i64 } else { *i }; return two(Ok(if i < 0 || i >= x.len() as i64 { Nil } else { Value::ascii(&x[i as usize..i as usize + 1]) })); }
        let i = if *i < 0 { *i + x.chars().count() as i64 } else { *i }; return two(Ok(if i < 0 { Nil } else { x.chars().nth(i as usize).map_or(Nil, |c| Value::str(c.encode_utf8(&mut [0; 4]))) }));
    } }
    it.mark(n); let l = l.clone(); two(it.send(&l, c.name, &[], None).and_then(|x| it.index(&x, k.clone(), site)))
}
/// `number.to_s[i]`, `number.to_s(2)[-16..]`: only the digits that are asked for become a text. Without `k` it is a range of literals.
extern "C" fn h_digit(it: &Interp, n: &Node, l: &Value, k: Option<&Value>) -> Two {
    let N::Idx(b, site) = &n.k else { unreachable!() }; let N::Call(c) = &b.0.k else { unreachable!() };
    let end = |x: &Option<Box<Node>>| if let Some(Node { k: N::Lit(v), .. }) = x.as_deref() { Value::clone(v) } else { Nil };
    let q = if let N::Range(x, y, open) = &b.1.k { (end(x), end(y), *open) } else { (Nil, Nil, false) };
    let base = match c.args.first() { Some(Node { k: N::Lit(v), .. }) => Value::clone(v), _ => Int(10) };
    if !it.redef.get() && it.core_only(l, c.name, &c.site) { if let (Int(x), Int(base @ 2..=36)) = (l, &base) {
        let cut = |t: &str| -> Option<Value> { let w = t.len() as i64; Some(match k {
            Some(Int(i)) => { let i = if *i < 0 { *i + w } else { *i }; if i < 0 || i >= w { Nil } else { Value::ascii(&t[i as usize..i as usize + 1]) } }
            Some(_) => return None,
            None => match it.span(&q, w).ok()? { Some((a, w)) => Value::ascii(&t[a as usize..(a + w) as usize]), None => Nil } }) };
        if let Some(v) = if *base == 10 { crate::builtins::digits(*x, cut) } else { crate::builtins::radix_as(*x, *base, cut) } { return two(Ok(v)); }
    } }
    it.mark(n); let l = l.clone(); let a = if c.args.is_empty() { vec![] } else { vec![base] };
    two(it.send(&l, c.name, &a, None).and_then(|x| it.index(&x, k.cloned().unwrap_or_else(|| Range(Rc::new(q))), site)))
}
/// `hash[:name]`: `at` remembers where the key was the last time. Hashes that are filled in the same way have it at the same place.
extern "C" fn h_key(it: &Interp, n: &Node, l: &Value, k: &Value, at: &Cell<u32>) -> Two {
    if let (Hash(h), false) = (l, it.redef.get()) { let m = h.m.borrow();
        if let Some(Some(x)) = m.e.get(at.get() as usize) { if same_key(&x.0, k) { return two(Ok(x.1.clone())); } }
        if let Some(i) = m.place(k) { at.set(i as u32); return two(Ok(m.e[i].as_ref().unwrap().1.clone())); }
    }
    h_index(it, n, l, k)
}
extern "C" fn h_put(it: &Interp, n: &Node, l: &Value, k: *mut Value, t: u64, p: u64) -> Two { let (k, v) = unsafe { (k.read(), val(t, p)) }; it.mark(n); let l = l.clone(); two(it.put(&l, k, v).map(|_| Nil)) }
extern "C" fn h_hot(it: &Interp, n: &Node, env: &Rc<Env>, fr: &Rc<Frame>, l: &Value, a: Option<&Value>) -> Two { let N::Call(c) = &n.k else { unreachable!() }; let r = it.hot_vals(c, n.line, env, fr, l, a); if r.is_err() { it.mark_err(n, &r); } two(r) }
/// A method call, receiver and arguments are ready.
extern "C" fn h_call(it: &Interp, n: &Node, fr: &Rc<Frame>, l: Option<&Value>, a: *mut Value, env: &Rc<Env>) -> Two { let N::Call(c) = &n.k else { unreachable!() }; let r = it.call_vals(c, n.line, env, fr, l.unwrap_or(&fr.self_), unsafe { std::slice::from_raw_parts_mut(a, c.args.len()) }); if r.is_err() { it.mark_err(n, &r); } two(r) }
/// `x = x.sub(old, new)`: if the variable has the only reference to a long text it is changed in place. 0 if not, then nothing has happened. Takes over
/// the arguments otherwise.
extern "C" fn h_sub(it: &Interp, n: &Node, l: &Value, a: *mut Value) -> Two {
    let N::Call(c) = &n.k else { unreachable!() };
    if let (Str(t), Str(p), Str(q), false) = (l, unsafe { &*a }, unsafe { &*a.add(1) }, it.redef.get()) {
        if Rc::strong_count(t) == 1 && !t.frozen.get() && t.s.borrow().len() > crate::text::FIT && !q.s.borrow().contains('\\') && it.core_only(l, c.name, &c.site) {
            t.replace_first(p, q); unsafe { a.read().discard(); a.add(1).read().discard(); } return Two(1, 0);
        }
    }
    Two(0, 0)
}
/// `l << x` and `l >> x`, takes over the right side.
extern "C" fn h_shift(it: &Interp, n: &Node, l: &Value, t: u64, p: u64, void: u64) -> Two {
    let N::Bin(op, _, site) = &n.k else { unreachable!() }; let r = unsafe { val(t, p) };
    match (l, &r) { (Str(a), Str(b)) if *op == Op::Shl && !it.redef.get() && !a.frozen.get() => { a.append(b); r.discard(); return two(Ok(if void != 0 { Nil } else { l.clone() })); }
        (Arr(a), _) if *op == Op::Shl && !it.redef.get() => { a.borrow_mut().push(r); return two(Ok(if void != 0 { Nil } else { l.clone() })); } (Int(x), Int(y)) => if let Some(v) = Interp::int_op(*op, *x, *y) { return two(Ok(v)); }, _ => {} }
    it.mark(n); two(it.bin(*op, l.clone(), r, site))
}
/// A new text for every run, the script may change it.
extern "C" fn h_str(v: &Value) -> Two { let Str(s) = v else { unreachable!() }; two(Ok(Value::part(&**s.s.borrow(), s))) }
/// Takes over both ends.
extern "C" fn h_range_new(a: *mut Value, t: u64, p: u64, open: u64) -> Two { two(Ok(Range(Rc::new(unsafe { (a.read(), val(t, p), open != 0) })))) }
/// Sum of `l[a..b]` for integers, the first value is 0 if the general way has to do it. Changes nothing, so it may run twice.
extern "C" fn h_sum(it: &Interp, l: &Value, a: i64, b: i64, open: u64) -> Two {
    if let Arr(x) = l { let x = x.borrow(); if let Ok(Some((i, w))) = it.span(&(Int(a), Int(b), open != 0), x.len() as i64) { if let Some(t) = x.slice_sum(i as usize, w as usize) { return Two(1, t as u64); } } } Two(0, 0)
}
/// `l[a..b].sum`, `size` and `length` without the list in between. Takes over both ends.
extern "C" fn h_slice(it: &Interp, n: &Node, l: &Value, a: *mut Value, t: u64, p: u64) -> Two {
    let N::Call(c) = &n.k else { unreachable!() }; let Some(Node { k: N::Idx(b, site), .. }) = &c.recv else { unreachable!() }; let N::Range(_, _, open) = &b.1.k else { unreachable!() };
    let q = unsafe { (a.read(), val(t, p), *open) };
    if let (Arr(x), Int(_), Int(_) | Nil, false) = (l, &q.0, &q.1, it.redef.get()) { if it.core_only(&it.empty, c.name, &c.site) {
        let x = x.borrow(); if let Ok(Some((i, w))) = it.span(&q, x.len() as i64) { if c.name.0 != s::sum { return two(Ok(Int(w))); } if let Some(t) = x.slice_sum(i as usize, w as usize) { return two(Ok(Int(t))); } }
    } }
    it.mark(n); let l = l.clone(); two(it.index(&l, Range(Rc::new(q)), site).and_then(|v| it.send(&v, c.name, &[], None)))
}
/// Entry `i` of what stands on the right of `a, b = x`.
extern "C" fn h_nth(v: &Value, i: usize) -> Two { two(Ok(match v { Arr(a) => a.borrow().get(i).cloned().unwrap_or(Nil), v => if i == 0 { v.clone() } else { Nil } })) }
/// `"a#{b}c"`, takes over the values.
extern "C" fn h_text(it: &Interp, n: &Node, a: *mut Value) -> Two {
    let N::DStr(l) = &n.k else { unreachable!() }; let mut o = it.scratch.take(); o.clear(); let mut i = 0; let mut r = Ok(());
    for x in l { if let N::Str(t, _) = &x.k { o.push_str(t); } else { let v = unsafe { a.add(i).read() }; i += 1; if r.is_ok() { r = it.to_s_into(&v, &mut o); } v.discard(); } }
    two(r.map(|_| if o.len() <= 256 { let v = Value::str(&o); it.scratch.set(o); v } else { Value::string(o) }))
}
/// Variables for a block that is part of the code around it.
extern "C" fn h_env(c: &Code, env: &Rc<Env>) -> Two { Two(unsafe { std::mem::transmute::<Rc<Env>, usize>(Env::new(c.nslots, Some(env.clone()))) } as u64, 0) }
/// New ones, because somebody still holds those of the last round.
extern "C" fn h_env_new(c: &Code, env: &mut Rc<Env>) { let p = env.parent.clone(); *env = Env::new(c.nslots, p); }
extern "C" fn h_env_clear(env: &Rc<Env>, n: usize) { env.clear_from(n); }
extern "C" fn h_env_drop(env: *mut Rc<Env>) { drop(unsafe { env.read() }) }
/// First and last + 1 of a range that goes upwards, both as integers in the two slots. 0 if it is something else.
extern "C" fn h_range(r: &Value, out: *mut Value) -> Two {
    if let Range(q) = r { if let (Int(a), Int(b)) = (&q.0, &q.1) { if a < b { if let Some(e) = b.checked_add(!q.2 as i64) { unsafe { out.write(Int(*a)); out.add(1).write(Int(e)); } return Two(1, 0); } } } } Two(0, 0)
}
/// The next pair of a hash or entry of a set at or after position `i` goes to the first variables. 0 at the end.
extern "C" fn h_next(r: &Value, i: &mut Value, env: &Rc<Env>) -> Two {
    let (Hash(h) | Set(h), Int(i)) = (r, i) else { return Two(0, 0) };
    loop { match h.entry(*i as usize) { None => return Two(0, 0), Some(None) => *i += 1, Some(Some((a, b))) => { env.set(0, a); if let Hash(_) = r { env.set(1, b); } return Two(1, 0); } } }
}
/// Is it exactly this class? A map is a hash, but it may have methods of its own.
extern "C" fn h_is(it: &Interp, r: &Value, key: u64) -> Two { Two((it.key_of(r) as u64 == key) as u64, 0) }
/// Adds a value to the sum so far, for everything that is not two integers.
extern "C" fn h_add(it: &Interp, sum: &mut Value, t: u64, p: u64) -> Two { let x = unsafe { val(t, p) }; let r = it.add(sum, &x); x.discard(); two(r.map(|v| { sum.assign(v); Nil })) }
extern "C" fn h_push(l: &Value, t: u64, p: u64) { if let Arr(l) = l { l.borrow_mut().push(unsafe { val(t, p) }); } }
/// Something left a block through the interpreter. The value goes to `out`: 1 `next`, 2 `break`, 3 `redo`, 0 everything else.
extern "C" fn h_left(t: u64, p: u64, out: *mut Two) -> Two { let Err(e) = res(Two(t, p)) else { unreachable!() }; let (k, r) = match *e { Ctrl::Next(v) => (1, Ok(v)), Ctrl::Break(0, v) => (2, Ok(v)), Ctrl::Redo => (3, Ok(Nil)), x => (0, Err(Box::new(x))) }; unsafe { out.write(two(r)); } Two(k, 0) }
/// The same for the rest of an iterator: whoever started it takes care of `break`.
extern "C" fn h_left_rest(t: u64, p: u64, out: *mut Two) -> Two { let Err(e) = res(Two(t, p)) else { unreachable!() }; let (k, r) = match *e { Ctrl::Next(v) => (1, Ok(v)), Ctrl::Redo => (3, Ok(Nil)), x => (0, Err(Box::new(x))) }; unsafe { out.write(two(r)); } Two(k, 0) }
/// `StopIteration` ends a `loop`.
extern "C" fn h_left_loop(t: u64, p: u64, out: *mut Two) -> Two { let Err(e) = res(Two(t, p)) else { unreachable!() }; if e.is_stop() { unsafe { out.write(two(Ok(Nil))); } return Two(2, 0); } let Two(t, p) = two(Err(e)); h_left(t, p, out) }
/// Does `self` still have the class for which a call without receiver was looked up?
extern "C" fn h_same(it: &Interp, fr: &Rc<Frame>, key: u64) -> Two { Two((it.key_of(&fr.self_) as u64 == key) as u64, 0) }
/// A call whose method is known, the code has checked that it still is the right one.
extern "C" fn h_direct(it: &Interp, n: &Node, m: &Rc<Method>, l: &Value, a: *mut Value) -> Two { let N::Call(c) = &n.k else { unreachable!() }; let r = it.call_known(m, n.line, l, unsafe { std::slice::from_raw_parts_mut(a, c.args.len()) }); if r.is_err() { it.mark_err(n, &r); } two(r) }
/// Frame and variables for a call from machine code if none are waiting, and both back again. What is handed over is the address in an `Rc`.
extern "C" fn h_frame(it: &Interp, m: &Rc<Method>, l: &Value) -> Two { let MBody::Code(c) = &m.body else { unreachable!() }; Two(to_addr(it.frame(m, c, l, &[], None)) as u64, 0) }
extern "C" fn h_vars(m: &Rc<Method>) -> Two { let MBody::Code(c) = &m.body else { unreachable!() }; Two(to_addr(Interp::vars(m, c)) as u64, 0) }
extern "C" fn h_frame_back(f: usize) { drop(unsafe { from_addr::<Frame>(f) }) }
extern "C" fn h_vars_back(m: &Rc<Method>, e: usize) { Interp::store(m, unsafe { from_addr(e) }) }
/// A method that was called by machine code did not end with a value.
extern "C" fn h_failed(it: &Interp, n: &Node, m: &Rc<Method>, fr: &Rc<Frame>, t: u64, p: u64) -> Two { let MBody::Code(c) = &m.body else { unreachable!() }; let Err(e) = res(Two(t, p)) else { unreachable!() }; let r = it.left(m, c, &fr.self_, fr.id, e); if r.is_err() { it.mark_err(n, &r); } two(r) }
/// `yield`, takes over the arguments.
extern "C" fn h_yield(it: &Interp, n: &Node, fr: &Rc<Frame>, a: *mut Value) -> Two { let N::Yield(l) = &n.k else { unreachable!() }; two(it.yield_vals(n, fr, unsafe { std::slice::from_raw_parts_mut(a, l.len()) })) }
/// A list of values that wait on the stack.
extern "C" fn h_list(a: *const Value, n: usize) -> Two { two(Ok(Value::arr((0..n).map(|i| unsafe { a.add(i).read() }).collect()))) }
/// The current value for `l[k] += x` and `l[k] ||= x`.
extern "C" fn h_entry(it: &Interp, n: &Node, l: &Value, k: &Value) -> Two {
    if !it.redef.get() { match (l, k) { (Arr(a), Int(i)) => { let a = a.borrow(); let j = if *i < 0 { *i + a.len() as i64 } else { *i }; return two(Ok(a.get(j as usize).cloned().unwrap_or(Nil))); } (Hash(h), k) => if let Some(v) = h.m.borrow().get(k) { return two(Ok(v.clone())); } _ => {} } }
    it.mark(n); let l = l.clone(); two(it.index(&l, k.clone(), &Site::default()))
}
extern "C" fn h_ivar(it: &Interp, fr: &Rc<Frame>, s: u64) -> Two { two(Ok(match &fr.self_ { Obj(o) => o.get(Id(s as u32)), x => it.iv_get(x, Id(s as u32)) })) }
extern "C" fn h_iset(it: &Interp, fr: &Rc<Frame>, s: u64, t: u64, p: u64) -> Two { two(it.iv_set(&fr.self_, Id(s as u32), unsafe { val(t, p) }).map(|_| Nil)) }
/// `x.name = v`, takes over the value.
extern "C" fn h_attr_set(it: &Interp, n: &Node, l: &Value, t: u64, p: u64) -> Two { let N::AttrAsgn(b, name, _) = &(if let N::OpAsgn(b, _) | N::OrAsgn(b) = &n.k { &b.0 } else { n }).k else { unreachable!() }; it.mark(n); let l = l.clone(); two(it.attr_set(&l, b, *name, unsafe { val(t, p) }).map(|_| Nil)) }
/// The current value for `x.name op= v`.
extern "C" fn h_attr(it: &Interp, n: &Node, l: &Value, site: &Site) -> Two {
    let (N::OpAsgn(b, _) | N::OrAsgn(b)) = &n.k else { unreachable!() }; let N::AttrAsgn(b, ..) = &b.0.k else { unreachable!() };
    if let Obj(o) = l { match it.find_site(l, b.3, site) { Some(m) => if let MBody::Get(s) = &m.body { return two(Ok(o.get(*s))); }, None => if o.class.has_field(b.3) { return two(Ok(o.get(b.3))); } } }
    it.mark(n); let l = l.clone(); two(it.send(&l, b.3, &[], None))
}
/// A call with keywords, receiver and values are ready.
extern "C" fn h_kw(it: &Interp, n: &Node, fr: &Rc<Frame>, l: Option<&Value>, a: *mut Value, env: &Rc<Env>) -> Two { let N::Call(c) = &n.k else { unreachable!() }; let r = it.kw_vals(c, n.line, env, fr, l.unwrap_or(&fr.self_), unsafe { std::slice::from_raw_parts_mut(a, kw_count(c)) }); if r.is_err() { it.mark_err(n, &r); } two(r) }
fn kw_count(c: &Call) -> usize { match c.args.last() { Some(Node { k: N::Kwargs(k), .. }) => c.args.len() - 1 + k.len(), _ => 0 } }
/// `part2?` as long as nobody defines a method with this name.
extern "C" fn h_part2(it: &Interp, fr: &Rc<Frame>, site: &Site) -> Two { if it.core_only(&fr.self_, Id(s::part2_q), site) { two(Ok(Bool(it.part2.get()))) } else { Two(0, 0) } }
/// The next run translates the code again. This one goes on with the old code, which stays where it is.
extern "C" fn h_again(u: &Unit) { if u.code.get() > 1 { u.again.set(u.again.get() + 1); u.code.set(0); u.runs.set(u32::MAX - 1); } }
extern "C" fn h_when(it: &Interp, pat: &Value, v: &Value) -> Two { two(it.case_eq(pat, v).map(Bool)) }
extern "C" fn h_assign(to: &mut Value, t: u64, p: u64) { to.assign(unsafe { val(t, p) }) }
extern "C" fn h_drop(t: u64, p: u64) { unsafe { val(t, p) }.discard() }
/// Drops a waiting value and hands the current one through.
extern "C" fn h_drop_keep(p: *mut Value, a: u64, b: u64) -> Two { unsafe { p.read() }.discard(); Two(a, b) }
/// An error inside of a loop: `next` and `break` that came through the interpreter, everything else goes on.
const NEXT: u64 = 1000;
extern "C" fn h_loop(t: u64, p: u64) -> Two { let Err(e) = res(Two(t, p)) else { unreachable!() }; match *e { Ctrl::LoopNext => Two(NEXT, 0), Ctrl::LoopBreak(v) => two(Ok(v)), x => two(Err(Box::new(x))) } }
fn op_of(n: Id) -> Option<Op> { Some(match n.0 { s::op_add => Op::Add, s::op_sub => Op::Sub, s::op_mul => Op::Mul, s::op_mod => Op::Mod, s::op_div => Op::Div, s::op_xor => Op::Xor, s::op_and => Op::And, s::op_or => Op::Or, s::op_shl => Op::Shl, s::op_shr => Op::Shr, _ => return None }) }

/// Where things are inside of a list or an object, seen from the pointer in a value. The order of the fields is up to the
/// compiler, so it is looked up once.
#[derive(Clone, Copy)] struct Lay { ptr: i32, len: i32, head: i32, iv_ptr: i32, iv_len: i32, class: i32, id: i32, plain: i32, val: i32, size: i32, arr: i32, obj: i32, vec: i32, hash: i32, set: i32, sums: i32, /// address and length of the sums from the start, see `List::slice_sum`
    at: i32, at_len: i32, str: i32, text: i32, z3: i32, x: i32, y: i32 }
fn lay(it: &Interp) -> Lay {
    thread_local! { static L: std::cell::OnceCell<Lay> = const { std::cell::OnceCell::new() }; }
    L.with(|l| *l.get_or_init(|| {
        // position of pointer and length in a Vec
        let mut v: Vec<Value> = Vec::with_capacity(7); v.extend([Nil, Nil, Nil]); let w: [usize; 3] = unsafe { std::ptr::read(&v as *const _ as *const _) };
        let at = |x: usize| w.iter().position(|y| *y == x).unwrap() * 8; let (p, n) = (at(v.as_ptr() as usize), at(3));
        let kind = |v: &Value| unsafe { *(v as *const Value as *const u64) } as i32; let start = |v: &Value| unsafe { *(v as *const Value as *const usize).add(1) };
        let a = Value::arr(vec![Nil]); let Arr(r) = &a else { unreachable!() }; let list = r.as_ptr() as usize - start(&a);
        let c = Value::vec2(Num::I(1), Num::I(2)); let Vec2(q) = &c else { unreachable!() }; let base = start(&c);
        let cell: RefCell<Vec<(Id, Value)>> = RefCell::new(vec![]); let inner = cell.as_ptr() as usize - &cell as *const _ as usize; let iv = 16 + ObjT::IV + inner;
        let obj = kind(&it.main); let t = Value::str("a");
        Lay { ptr: (list + List::VEC + p) as i32, len: (list + List::VEC + n) as i32, head: (list + List::HEAD) as i32, sums: (list + List::SUMS) as i32, at: (List::AT + p) as i32, at_len: (List::AT + n) as i32, iv_ptr: (iv + p) as i32, iv_len: (iv + n) as i32, class: (16 + ObjT::CLASS) as i32, id: (16 + ClassT::ID) as i32, plain: (16 + ClassT::PLAIN) as i32,
            val: std::mem::offset_of!((Id, Value), 1) as i32, size: std::mem::size_of::<(Id, Value)>() as i32, arr: kind(&a), obj, vec: kind(&c), str: kind(&t), text: (match &t { Str(s) => s.s.as_ptr() as usize, _ => unreachable!() } - start(&t)) as i32, z3: Value::Z3_KIND, hash: kind(&Value::hash(OMap::default())), set: kind(&Value::set(OMap::default())), x: (&q.x as *const _ as usize - base) as i32, y: (&q.y as *const _ as usize - base) as i32 }
    }))
}

// ---- compiler
const NIL: i32 = 0; const BOOL: i32 = 1; const INT: i32 = 2; const PLAIN: i32 = 4; // kinds up to here have no reference counter
struct Loop { next: L, brk: L, live: usize }
/// A block inside of the code. `want`: its value is needed.
struct Block { next: L, brk: L, live: usize, want: bool, /// `break` is not for this code
    rest: bool }
/// The receiver of a known call: an object of this class, or exactly this class.
enum Me { Class(u32), Is(usize) }
struct Jit { a: Asm, live: usize, max: usize, native: usize, errs: Vec<HashMap<usize, L>>, loops: Vec<Loop>, blocks: Vec<Block>, exit: L, kind: Kind, void: bool, unit: Option<*const Unit>, /// no `quick` inside of the way that is taken after it has failed
    slow: bool, /// for every loop around this place: slots with the places of the variables two and more levels further out, and which of them are used
    outer: Vec<(usize, u8)>, err: i32, y: Lay, it: *const Interp, me: Option<Rc<ObjT>>, /// pointer and number of the class if the code belongs to a method of a class itself
    owner: Option<(usize, u32)> }
enum Arg { Slot(usize), Var(u16, u16), Fix(P) }
/// Where a value is that a small method works with: in a slot, in a variable of the code around it, or `self`.
#[derive(Clone, Copy)] enum Place { Slot(usize), Var(u16, u16), Me }
/// A method that becomes a part of the code. `seen` is an object of its class, `bail` leads to the real call.
struct Calc { me: Place, class: u32, seen: Option<Rc<ObjT>>, vars: Vec<Place>, done: L, bail: L, kind: i32, above: Vec<*const Code>, /// not a method but an expression right here: variables come from the code around it and nothing has been checked yet
    here: bool }
/// An integer that stands in the script.
fn whole(n: &Node) -> bool { matches!(&n.k, N::Lit(v) if matches!(v, Int(_))) }
/// Does it give a new value to this variable?
fn writes(n: &Node, i: u16) -> bool { match &n.k { N::LAsgn(0, j, v) => *j == i || writes(v, i), N::OpAsgn(b, _) => writes(&b.0, i), N::If(b) => writes(&b.1, i) || writes(&b.2, i), N::Seq(l) => l.iter().any(|x| writes(x, i)), _ => false } }

/// `unit` is where the code belongs to, if it can be exchanged later.
fn compile(it: &Interp, n: &Node, kind: Kind, void: bool, me: &Value, unit: Option<&Unit>) -> Option<usize> { assemble(it, kind, void, me, |j| if void { j.stmt(n); j.nil(); } else { j.expr(n); }, unit) }
fn assemble(it: &Interp, kind: Kind, void: bool, me: &Value, body: impl FnOnce(&mut Jit), unit: Option<&Unit>) -> Option<usize> {
    let err = { let t = two(Err(Box::new(Ctrl::Redo))); let k = t.0; drop(res(t)); k as i32 };
    let mut a = Asm::default(); let exit = a.label();
    let mut j = Jit { a, live: 0, max: 0, native: 0, errs: vec![HashMap::new()], loops: vec![], blocks: vec![], exit, kind, void, unit: unit.map(|u| u as *const Unit), slow: false, outer: vec![], err, y: lay(it), it, me: if let Obj(o) = me { Some(o.clone()) } else { None }, owner: if let Class(c) = me { Some((unsafe { *(me as *const Value as *const usize).add(1) }, c.id)) } else { None } };
    j.a.b.extend([0x55, 0x53, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57]); // push rbp rbx r12 r13 r14 r15
    j.a.b.extend([0x48, 0x81, 0xec]); let frame = j.a.b.len(); j.a.i32(0);
    j.a.mov(RBX, RDI); j.a.mov(R12, RSI); j.a.mov(R13, RDX);
    j.levels();
    body(&mut j);
    let done = j.exit; j.a.jmp(done);
    let l = j.errs.pop().unwrap(); j.unwind(l, 0, done);
    j.a.bind(done);
    j.a.b.extend([0x48, 0x81, 0xc4]); let back = j.a.b.len(); j.a.i32(0);
    j.a.b.extend([0x41, 0x5f, 0x41, 0x5e, 0x41, 0x5d, 0x41, 0x5c, 0x5b, 0x5d, 0xc3]);
    if j.native < 1 { return None; }
    let size = (j.max * 16 + 8) as i32; let mut b = j.a.finish();
    for p in [frame, back] { b[p..p + 4].copy_from_slice(&size.to_le_bytes()); }
    place(&b)
}
/// Offset of a slot.
fn slot(k: usize) -> i32 { k as i32 * 16 }
impl Jit {
    /// Loads the places of the variables for the `Env` in r12.
    fn levels(&mut self) {
        self.a.load(RAX, R12, 0); self.a.load(R14, RAX, 16 + Env::PTR); self.a.load(RAX, RAX, 16 + Env::PARENT);
        let top = self.a.label(); self.a.rr(&[0x85], RAX, RAX); self.a.jcc(JE, top); self.a.load(R15, RAX, 16 + Env::PTR); self.a.bind(top);
    }
    fn nil(&mut self) { self.a.imm(RAX, NIL as i64); }
    fn err_label(&mut self) -> L { let k = self.live; if let Some(l) = self.errs.last().unwrap().get(&k) { return *l; } let l = self.a.label(); self.errs.last_mut().unwrap().insert(k, l); l }
    fn check(&mut self) { let l = self.err_label(); self.a.cmp_imm(RAX, self.err); self.a.jcc(JE, l); }
    /// Error exits: drop what is still waiting down to slot `base`, then go to `to`.
    fn unwind(&mut self, l: HashMap<usize, L>, base: usize, to: L) {
        let top = l.keys().copied().max().unwrap_or(base);
        for k in (base..=top).rev() { if let Some(x) = l.get(&k) { self.a.bind(*x); } if k > base { self.drop_keep(k - 1); } }
        self.a.jmp(to);
    }
    /// Takes one reference away and goes to `done`. The last one is left for the code behind.
    fn less(&mut self, r: R, done: L) { let last = self.a.label(); self.a.cmp_mem(r, 0, 1); self.a.jcc(JBE, last); self.a.rm(0xff, 1, r, 0); self.a.jmp(done); self.a.bind(last); }
    /// Drops the value in a slot, rax and rdx survive.
    fn drop_keep(&mut self, k: usize) { let l = self.a.label(); self.a.cmp_mem(RSP, slot(k), PLAIN); self.a.jcc(JBE, l); self.a.load(RDI, RSP, slot(k) + 8); self.less(RDI, l); self.a.mov(RSI, RAX); self.a.lea(RDI, RSP, slot(k)); self.a.call(h_drop_keep as extern "C" fn(*mut Value, u64, u64) -> Two as usize); self.a.bind(l); }
    fn push(&mut self) -> usize { let k = self.live; self.a.store(RSP, slot(k), RAX); self.a.store(RSP, slot(k) + 8, RDX); self.live += 1; self.max = self.max.max(self.live); k }
    /// Register and offset of a variable. Uses rsi for the outer levels.
    fn var(&mut self, d: u16, i: u16) -> (R, i32) {
        let o = i as i32 * 16;
        if let (2..=7, Some((k, used))) = (d, self.outer.last_mut()) { *used |= 1 << d; let at = slot(*k) + (d as i32 - 2) * 8; self.a.load(RSI, RSP, at); return (RSI, o); }
        match d { 0 => (R14, o), 1 => (R15, o), _ => { self.a.load(RSI, R12, 0); for _ in 0..d { self.a.load(RSI, RSI, 16 + Env::PARENT); } self.a.load(RSI, RSI, 16 + Env::PTR); (RSI, o) } }
    }
    fn node(&mut self, r: R, n: &Node) { self.a.imm(r, n as *const Node as i64); }
    /// Leaves a node to the interpreter.
    fn other(&mut self, n: &Node, void: bool) {
        self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R12); self.a.mov(RCX, R13);
        self.a.call(if void { f!(h_exec, (&Interp, &Node, &Rc<Env>, &Rc<Frame>)) } else { f!(h_eval, (&Interp, &Node, &Rc<Env>, &Rc<Frame>)) }); self.check();
    }
    /// A copy of a value needs one more reference.
    fn count(&mut self) { let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.a.rm(0xff, 0, RDX, 0); self.a.bind(l); }
    /// Code for an expression that only calculates with integers: every value is checked and loaded once and stays in a register. As soon as something is
    /// not an integer it goes to the label that is returned, there the general way starts from the beginning. None if the
    /// expression has other parts, then nothing was written.
    fn quick(&mut self, f: impl FnOnce(&mut Jit, &Calc) -> Option<()>) -> Option<L> {
        if self.slow { return None; } let (size, fixes, live) = (self.a.b.len(), self.a.fix.len(), self.live); let (bail, done) = (self.a.label(), self.a.label());
        let c = Calc { me: Place::Me, class: u32::MAX, seen: self.me.clone(), vars: vec![], done, bail, kind: INT, above: vec![], here: true };
        let r = f(self, &c); self.live = live; if r.is_some() { self.a.bind(done); self.native += 1; Some(bail) } else { self.a.b.truncate(size); self.a.fix.truncate(fixes); self.a.at[bail] = size; None }
    }
    /// Writes the general way behind a `quick` one.
    fn behind(&mut self, bail: L, f: impl FnOnce(&mut Jit)) { let end = self.a.label(); self.a.jmp(end); self.a.bind(bail); self.slow = true; f(self); self.slow = false; self.a.bind(end); }
    /// Address of `a[i]`, `a[i][j]` and so on in r8, for lists and indexes that are not negative. Nothing is copied on the way, so no reference
    /// is counted. The lists stay where they are, because the indexes only calculate.
    fn deep(&mut self, b: &(Node, Node), c: &Calc) -> Option<()> {
        let simple = matches!(b.1.k, N::LVar(..) | N::Lit(Int(_))); let key = if simple { None } else { self.num(&b.1, c)?; Some(self.hold()) }; let y = self.y;
        match &b.0.k {
            N::LVar(d, i) => { let p = self.place_at(*d, *i, c)?; let (r, o) = self.at_place(p); self.a.cmp_mem(r, o, y.arr); self.a.jcc(JNE, c.bail); self.a.load(RDI, r, o + 8); }
            N::Idx(b, _) => { self.deep(b, c)?; self.a.cmp_mem(R8, 0, y.arr); self.a.jcc(JNE, c.bail); self.a.load(RDI, R8, 8); }
            _ => return None,
        }
        match (&b.1.k, key) {
            (_, Some(k)) => { self.a.load(R8, RSP, slot(k) + 8); self.live = k; } (N::Lit(Int(i)), _) => { if *i < 0 || *i > 1 << 30 { return None; } self.a.imm(R8, *i); }
            (N::LVar(d, i), _) => { let p = self.place_at(*d, *i, c)?; self.int_at(R8, p, c); } _ => return None,
        }
        self.a.rr(&[0x85], R8, R8); self.a.jcc(JS, c.bail); self.a.rm(0x03, R8, RDI, y.head); self.a.rm(0x3b, R8, RDI, y.len); self.a.jcc(JAE, c.bail); self.a.shl(R8, 4); self.a.rm(0x03, R8, RDI, y.ptr); Some(())
    }
    fn unchanged(&mut self, c: &Calc) { self.a.cmp_mem8(RBX, Interp::REDEF as i32, 0); self.a.jcc(JNE, c.bail); }
    fn place_at(&self, d: u16, i: u16, c: &Calc) -> Option<Place> { if c.here { Some(Place::Var(d, i)) } else if d == 0 { c.vars.get(i as usize).copied() } else { None } }
    /// Methods and constants are still the ones that were known during the translation. Inside of a method that is checked once at its start.
    fn same_version(&mut self, c: &Calc) { if c.here { let v = unsafe { &*self.it }.ver.get(); self.a.cmp_mem32(RBX, Interp::VER as i32, v); self.a.jcc(JNE, c.bail); } }
    /// Nothing is known about a place that has not run yet, so its code is the general one. It counts how often it runs after all, then the
    /// whole code is translated again with what is known by then.
    fn never_ran(&mut self) {
        let Some(u) = self.unit else { return }; let left: &'static Cell<u32> = Box::leak(Box::new(Cell::new(if unsafe { &*self.it }.jit.get() == 1 { 2 } else { 100 })));
        let ok = self.a.label(); self.a.imm(RAX, left.as_ptr() as i64); self.a.b.extend([0x83, 0x28, 0x01]); self.a.jcc(JNE, ok); self.a.imm(RDI, u as i64); self.a.call(h_again as extern "C" fn(&Unit) as usize); self.a.bind(ok); // sub dword [rax], 1
    }
    fn expr(&mut self, n: &Node) {
        match &n.k { N::Call(c) if c.site.key.get().1 == 0 => self.never_ran(), N::Const(None, _, ver, _) if ver.get() == 0 => self.never_ran(), _ => {} }
        match &n.k {
            N::Call(c) if self.can_inline(c) => self.block_loop(n, c, false),
            N::Call(c) if self.direct(c).is_some() => { let (m, class) = self.direct(c).unwrap(); self.direct_call(n, c, m, class); }
            N::Nil => self.nil(), N::True => { self.a.imm(RAX, BOOL as i64); self.a.imm(RDX, 1); } N::False => { self.a.imm(RAX, BOOL as i64); self.a.imm(RDX, 0); }
            N::Lit(Int(i)) => { self.a.imm(RAX, INT as i64); self.a.imm(RDX, *i); }
            N::LVar(d, i) => { self.native += 1; let (r, o) = self.var(*d, *i); self.a.load(RAX, r, o); self.a.load(RDX, r, o + 8); self.count(); }
            N::LAsgn(d, i, v) => { self.expr(v); self.count(); self.set(*d, *i, true); }
            N::Seq(l) => { let (last, init) = l.split_last().unwrap(); for x in init { self.stmt(x); } self.expr(last); }
            N::If(b) => { let (no, end) = (self.a.label(), self.a.label()); self.cond(&b.0, false, no); self.expr(&b.1); self.a.jmp(end); self.a.bind(no); self.expr(&b.2); self.a.bind(end); }
            N::And(b) | N::Or(b) => {
                let end = self.a.label(); let go = self.a.label(); self.expr(&b.0); let and = matches!(n.k, N::And(_));
                // kind 0 is nil, kind 1 a truth value, everything else counts as true
                self.a.cmp_imm(RAX, BOOL); if and { self.a.jcc(JA, go); self.a.jcc(JNE, end); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JE, end); self.a.bind(go); let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); }
                else { self.a.jcc(JA, end); self.a.jcc(JNE, go); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JNE, end); self.a.bind(go); }
                self.expr(&b.1); self.a.bind(end);
            }
            N::Not(_) => self.truth(n), N::Bin(Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne, b, _) if !matches!(b.1.k, N::Str(..)) => self.bin(n, None),
            N::Bin(op, b, _) if !matches!(op, Op::Shl | Op::Shr) && !matches!(b.1.k, N::Str(..)) => {
                if let Some(bail) = self.quick(|j, c| j.num(n, c)) { self.a.imm(RAX, INT as i64); self.behind(bail, |j| j.bin(n, None)); } else { self.bin(n, None) }
            }
            N::Bin(Op::Eq | Op::Ne, b, _) => {
                self.native += 1; let l = self.arg(&b.0, true); let (yes, no, slow, end) = (self.a.label(), self.a.label(), self.a.label(), self.a.label());
                if self.eq_str(n, &l, yes, no, slow) {
                    let eq = matches!(n.k, N::Bin(Op::Eq, ..)); self.a.bind(yes); self.a.imm(RDX, eq as i64); self.a.imm(RAX, BOOL as i64); self.a.jmp(end); self.a.bind(no); self.a.imm(RDX, !eq as i64); self.a.imm(RAX, BOOL as i64); self.a.jmp(end); self.a.bind(slow);
                }
                self.addr(RDX, &l); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_eq_str, (&Interp, &Node, &Value))); self.a.bind(end); self.release(&[l]); self.check();
            }
            N::SelfV => { self.a.load(RSI, R13, 0); self.a.load(RAX, RSI, 16 + Frame::SELF); self.a.load(RDX, RSI, 16 + Frame::SELF + 8); self.count(); }
            N::Str(_, v) => { self.a.imm(RDI, v as P as i64); self.a.call(f!(h_str, (&Value))); }
            N::Const(None, _, ver, cell) if ver.get() == unsafe { &*self.it }.ver.get() => {
                // the value stays the same as long as no method and no constant changes
                self.native += 1; let (long, end) = (self.a.label(), self.a.label()); self.a.cmp_mem32(RBX, Interp::VER as i32, ver.get()); self.a.jcc(JNE, long);
                self.a.imm(RSI, cell.as_ptr() as i64); self.a.load(RAX, RSI, 0); self.a.load(RDX, RSI, 8); self.count(); self.a.jmp(end); self.a.bind(long); self.other(n, false); self.a.bind(end);
            }
            N::Range(a, b, open) => {
                let fix = |x: &Option<Box<Node>>| match x { None => Some(Nil), Some(x) => if let N::Lit(v) = &x.k { Some(v.clone()) } else { None } };
                if let (Some(a), Some(b)) = (fix(a), fix(b)) { let v: &'static Value = Box::leak(Box::new(Range(Rc::new((a, b, *open))))); self.a.imm(RSI, v as P as i64); self.a.load(RAX, RSI, 0); self.a.load(RDX, RSI, 8); self.count(); return; }
                let k = self.ends(a, b); self.a.mov(RSI, RAX); self.a.lea(RDI, RSP, slot(k)); self.a.imm(RCX, *open as i64); self.a.call(f!(h_range_new, (*mut Value, u64, u64, u64)));
            }
            N::Bin(Op::Shl | Op::Shr, ..) => self.shift(n, false),
            N::Call(c) if c.name.0 == s::sum && !self.slow && matches!(&c.recv, Some(Node { k: N::Idx(b, _), .. }) if matches!(b.1.k, N::Range(..))) && {
                let bail = self.quick(|j, c| j.num(n, c)); if let Some(bail) = bail { self.a.imm(RAX, INT as i64); self.behind(bail, |j| j.expr(n)); } bail.is_some()
            } => {}
            N::Call(c) if matches!(c.name.0, s::sum | s::size | s::length) && c.simple && !c.safe && c.args.is_empty() && matches!(c.blk, BlockArg::None) && matches!(&c.recv, Some(Node { k: N::Idx(b, _), .. }) if matches!(b.1.k, N::Range(..))) => {
                let Some(Node { k: N::Idx(b, _), .. }) = &c.recv else { unreachable!() }; let N::Range(x, y, _) = &b.1.k else { unreachable!() };
                self.native += 1; let stay = |x: &Option<Box<Node>>| x.as_ref().map_or(true, |x| pure_(x)); let l = self.arg(&b.0, stay(x) && stay(y)); let k = self.ends(x, y);
                self.a.mov(R8, RAX); self.a.mov(R9, RDX); self.addr(RDX, &l); self.a.lea(RCX, RSP, slot(k)); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_slice, (&Interp, &Node, &Value, *mut Value, u64, u64))); self.release(&[l]); self.check();
            }
            N::MinMax(..) if !self.slow && { let bail = self.quick(|j, c| j.num(n, c)); if let Some(bail) = bail { self.a.imm(RAX, INT as i64); self.behind(bail, |j| j.expr(n)); } bail.is_some() } => {}
            N::MinMax(max, b, site) if { let it = unsafe { &*self.it }; it.core_only(&it.empty, Id(if *max { s::max } else { s::min }), site) } => {
                self.native += 1; let (long, end) = (self.a.label(), self.a.label()); self.expr(&b.0); let k = self.push(); self.expr(&b.1); self.live -= 1;
                self.a.cmp_imm(RAX, INT); self.a.jcc(JNE, long); self.a.cmp_mem(RSP, slot(k), INT); self.a.jcc(JNE, long); self.a.cmp_mem32(RBX, Interp::VER as i32, unsafe { &*self.it }.ver.get()); self.a.jcc(JNE, long);
                self.a.load(RCX, RSP, slot(k) + 8); self.better(*max); self.a.jmp(end);
                self.a.bind(long); self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.lea(RDX, RSP, slot(k)); self.a.call(f!(h_minmax, (&Interp, &Node, *mut Value, u64, u64))); self.check(); self.a.bind(end);
            }
            N::MinMax(_, b, _) => { self.native += 1; self.expr(&b.0); let k = self.push(); self.expr(&b.1); self.live -= 1; self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.lea(RDX, RSP, slot(k)); self.a.call(f!(h_minmax, (&Interp, &Node, *mut Value, u64, u64))); self.check(); }
            N::IVar(s) => self.ivar(*s),
            N::OrAsgn(b) if matches!(b.0.k, N::IAsgn(..)) => {
                let N::IAsgn(s, _) = b.0.k else { unreachable!() }; let (go, end) = (self.a.label(), self.a.label()); self.ivar(s);
                self.a.cmp_imm(RAX, BOOL); self.a.jcc(JA, end); self.a.jcc(JNE, go); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JNE, end); self.a.bind(go);
                self.expr(&b.1); self.count(); let k = self.push(); self.iset(s); self.live -= 1; self.a.load(RAX, RSP, slot(k)); self.a.load(RDX, RSP, slot(k) + 8); self.a.bind(end);
            }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(b.0.k, N::LAsgn(..)) => { let N::LAsgn(d, i, _) = b.0.k else { unreachable!() }; self.bin(n, Some((d, i))); self.count(); self.set(d, i, true); }
            // `text.chars.ints`: the digits without a text for each of them
            N::Call(c) if c.name.0 == s::ints && c.hot && c.args.is_empty() && matches!(&c.recv, Some(Node { k: N::Call(k), .. }) if k.name.0 == s::chars && k.recv.is_some() && k.args.is_empty() && !k.safe && matches!(k.blk, BlockArg::None)) => {
                let Some(Node { k: N::Call(k), .. }) = &c.recv else { unreachable!() }; self.native += 1; let l = self.arg(k.recv.as_ref().unwrap(), true); self.addr(RDX, &l);
                self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_digits, (&Interp, &Node, &Value))); self.release(&[l]); self.check();
            }
            // `text.chars[i]` without the list of all characters
            N::Idx(b, _) if matches!(&b.0.k, N::Call(c) if c.name.0 == s::chars && c.recv.is_some() && c.args.is_empty() && !c.safe && matches!(c.blk, BlockArg::None)) => {
                let N::Call(c) = &b.0.k else { unreachable!() }; self.native += 1; let l = self.arg(c.recv.as_ref().unwrap(), pure_(&b.1)); let k = self.arg(&b.1, true); self.addr(R9, &l); self.a.mov(R8, R9); self.addr(RCX, &k); self.a.mov(RDX, R8);
                self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_char, (&Interp, &Node, &Value, &Value))); self.release(&[k, l]); self.check();
            }
            // `number.to_s[i]` without the whole text
            N::Idx(b, _) if matches!(&b.0.k, N::Call(c) if c.name.0 == s::to_s && c.recv.is_some() && !c.safe && matches!(c.blk, BlockArg::None) && (c.args.is_empty() || c.args.len() == 1 && whole(&c.args[0]))) && match &b.1.k { N::Range(x, y, _) => x.as_deref().map_or(true, whole) && y.as_deref().map_or(true, whole), _ => true } => {
                let N::Call(c) = &b.0.k else { unreachable!() }; self.native += 1; let fixed = matches!(b.1.k, N::Range(..)); let l = self.arg(c.recv.as_ref().unwrap(), fixed || pure_(&b.1)); let mut used = vec![];
                if fixed { self.a.imm(RCX, 0); } else { let k = self.arg(&b.1, true); self.addr(RCX, &k); used.push(k); }
                self.a.mov(R9, RCX); self.addr(RDX, &l); self.a.mov(RCX, R9); used.push(l);
                self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_digit, (&Interp, &Node, &Value, Option<&Value>))); self.release(&used); self.check();
            }
            N::Idx(b, _) if matches!(&b.1.k, N::Lit(v) if matches!(v, Sym(_))) || matches!(b.1.k, N::Str(..)) => {
                self.native += 1; let l = self.arg(&b.0, true); let k = self.arg(&b.1, true); let at: &'static Cell<u32> = Box::leak(Box::default());
                self.addr(RDX, &l); self.addr(RCX, &k); self.a.imm(R8, at as *const Cell<u32> as i64); self.a.mov(RDI, RBX); self.node(RSI, n);
                self.a.call(f!(h_key, (&Interp, &Node, &Value, &Value, &Cell<u32>))); self.release(&[k, l]); self.check();
            }
            N::Idx(b, _) if !self.slow && matches!(b.0.k, N::Idx(..)) && {
                let bail = self.quick(|j, c| { j.unchanged(c); j.deep(b, c)?; j.a.load(RAX, R8, 0); j.a.load(RDX, R8, 8); j.count(); Some(()) }); if let Some(bail) = bail { self.behind(bail, |j| j.expr(n)); } bail.is_some()
            } => {}
            N::Idx(b, _) => {
                self.native += 1; let l = self.arg(&b.0, pure_(&b.1)); let k = self.arg(&b.1, true);
                self.addr(RDX, &l); self.a.mov(R9, RDX); self.addr(RCX, &k); self.a.mov(RDX, R9);
                let (long, end) = (self.a.label(), self.a.label()); let y = self.y;
                if !matches!(&k, Arg::Fix(p) if !matches!(unsafe { &**p }, Int(_))) {
                    self.place_of(RDX, RCX, long); // r8: address of the entry
                    self.a.load(RAX, R8, 0); self.a.load(RDX, R8, 8); self.count(); self.a.jmp(end);
                } let _ = y;
                self.a.bind(long); self.a.mov(RDI, RBX); self.node(RSI, n);
                self.a.call(f!(h_index, (&Interp, &Node, &Value, &Value))); self.a.bind(end); self.release(&[k, l]); self.check();
            }
            N::Call(c) if c.hot && self.simple(c) => {
                self.native += 1; let x = c.args.first(); let l = self.arg(c.recv.as_ref().unwrap(), x.map_or(true, pure_)); let mut used = vec![];
                match x { Some(x) => { let x = self.arg(x, true); self.addr(R9, &x); used.push(x); } None => self.a.imm(R9, 0) }
                self.addr(R8, &l); used.push(l);
                let (long, end) = (self.a.label(), self.a.label()); if x.is_none() { self.inline(c, R8, long); self.a.jmp(end); }
                else if matches!(c.name.0, s::include_q | s::exclude_q) && c.site.core.get() && c.site.key.get() == (crate::interp::k::ARR as u32, unsafe { &*self.it }.ver.get()) {
                    self.a.cmp_mem32(RBX, Interp::VER as i32, c.site.key.get().1); self.a.jcc(JNE, long); self.a.cmp_mem(R8, 0, self.y.arr); self.a.jcc(JNE, long); self.a.mov(RDI, R8); self.a.mov(RSI, R9); self.a.imm(RDX, (c.name.0 == s::include_q) as i64);
                    self.a.call(f!(h_has, (&Value, &Value, u64))); self.a.cmp_imm(RAX, BOOL); self.a.jcc(JE, end); self.addr(R9, &used[0]); self.addr(R8, &used[1]);
                }
                self.a.bind(long);
                self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R12); self.a.mov(RCX, R13);
                self.a.call(f!(h_hot, (&Interp, &Node, &Rc<Env>, &Rc<Frame>, &Value, Option<&Value>))); self.a.bind(end); self.release(&used); self.check();
            }
            N::Call(c) if !c.hot && c.simple && !c.safe && !matches!(c.blk, BlockArg::Pass(_)) && c.args.len() <= 8 && !matches!(&c.recv, Some(Node { k: N::Idx(b, _), .. }) if matches!(b.1.k, N::Range(..))) && (!(c.recv.is_none() && c.args.is_empty()) || c.site.field.get().0 != 0 || matches!(c.blk, BlockArg::Code(_))) => {
                if c.args.is_empty() && c.site.field.get().0 != 0 && matches!(c.blk, BlockArg::None) {
                    // an attribute of the receiver or of the object itself
                    self.native += 1; let l = c.recv.as_ref().filter(|r| !matches!(r.k, N::SelfV)).map(|r| self.arg(r, true)); let (long, end) = (self.a.label(), self.a.label());
                    match &l { Some(l) => self.addr(R8, l), None => { self.a.load(R8, R13, 0); self.a.lea(R8, R8, 16 + Frame::SELF); } }
                    self.a.mov(R9, R8); self.inline(c, R8, long); self.a.jmp(end); self.a.bind(long);
                    if c.recv.is_none() { self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R12); self.a.mov(RCX, R13); self.a.call(f!(h_eval, (&Interp, &Node, &Rc<Env>, &Rc<Frame>))); }
                    else { self.a.mov(RCX, R9); self.a.imm(R8, 8); self.a.mov(R9, R12); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R13); self.a.call(f!(h_call, (&Interp, &Node, &Rc<Frame>, Option<&Value>, *mut Value, &Rc<Env>))); }
                    self.a.bind(end); if let Some(l) = l { self.release(&[l]); } self.check(); return;
                }
                self.native += 1; let l = c.recv.as_ref().filter(|r| !matches!(r.k, N::SelfV)).map(|r| self.arg(r, c.args.iter().all(pure_)));
                let first = self.live; for x in &c.args { self.expr(x); self.push(); }
                match &l { Some(l) => { self.addr(RCX, l); } None => self.a.imm(RCX, 0) }
                self.a.lea(R8, RSP, slot(first)); self.a.mov(R9, R12); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R13);
                self.a.call(f!(h_call, (&Interp, &Node, &Rc<Frame>, Option<&Value>, *mut Value, &Rc<Env>)));
                self.live = first; if let Some(l) = l { self.release(&[l]); } self.check();
            }
            N::Call(c) if c.kwfast && !c.safe && !matches!(c.blk, BlockArg::Pass(_)) && kw_count(c) > 0 && kw_count(c) <= 12 => {
                let Some((Node { k: N::Kwargs(kw), .. }, pos)) = c.args.split_last() else { unreachable!() }; let all = || pos.iter().chain(kw.iter().map(|x| &x.1));
                self.native += 1; let l = c.recv.as_ref().filter(|r| !matches!(r.k, N::SelfV)).map(|r| self.arg(r, all().all(pure_)));
                let first = self.live; for x in all() { self.expr(x); self.push(); } match &l { Some(l) => { self.addr(RCX, l); } None => self.a.imm(RCX, 0) }
                self.a.lea(R8, RSP, slot(first)); self.a.mov(R9, R12); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R13);
                self.a.call(f!(h_kw, (&Interp, &Node, &Rc<Frame>, Option<&Value>, *mut Value, &Rc<Env>))); self.live = first; if let Some(l) = l { self.release(&[l]); } self.check();
            }
            N::Call(c) if c.name.0 == s::part2_q && c.recv.is_none() && c.args.is_empty() && matches!(c.blk, BlockArg::None) => {
                self.native += 1; let end = self.a.label();
                self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, &c.site as *const Site as i64); self.a.call(f!(h_part2, (&Interp, &Rc<Frame>, &Site))); self.a.cmp_imm(RAX, BOOL); self.a.jcc(JE, end); self.other(n, false); self.a.bind(end);
            }
            N::DStr(l) if l.iter().filter(|x| !matches!(x.k, N::Str(..))).count() <= 8 => {
                self.native += 1; let first = self.live; for x in l { if !matches!(x.k, N::Str(..)) { self.expr(x); self.push(); } } self.live = first;
                self.a.lea(RDX, RSP, slot(first)); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_text, (&Interp, &Node, *mut Value))); self.check();
            }
            N::Yield(l) if l.len() <= 8 && !l.iter().any(|x| matches!(x.k, N::Splat(_) | N::Kwargs(_) | N::DSplat(_))) => {
                self.native += 1; let first = self.live; for x in l { self.expr(x); self.push(); }
                self.a.lea(RCX, RSP, slot(first)); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R13); self.a.call(f!(h_yield, (&Interp, &Node, &Rc<Frame>, *mut Value)));
                self.live = first; self.check();
            }
            N::Array(l) if !l.is_empty() && l.len() <= 16 && !l.iter().any(|x| matches!(x.k, N::Splat(_) | N::Kwargs(_) | N::DSplat(_))) => {
                self.native += 1; let first = self.live; for x in l { self.expr(x); self.push(); } self.live = first;
                self.a.lea(RDI, RSP, slot(first)); self.a.imm(RSI, l.len() as i64); self.a.call(f!(h_list, (*const Value, usize)));
            }
            N::Next(v, false) if self.blocks.last().map_or(false, |b| b.live == self.live) => {
                let (to, want) = { let b = self.blocks.last().unwrap(); (b.next, b.want) }; match v { Some(v) if want => self.expr(v), Some(v) => self.stmt(v), None => {} } if want && v.is_none() { self.nil(); } self.a.jmp(to);
            }
            N::Break(v, false) if self.blocks.last().map_or(false, |b| b.live == self.live && !b.rest) => { match v { Some(v) => self.expr(v), None => self.nil() } let to = self.blocks.last().unwrap().brk; self.a.jmp(to); }
            N::Next(v, false) if self.kind == Kind::Block && self.live == 0 && self.blocks.is_empty() => self.leave(v),
            N::Return(v) if self.kind == Kind::Method && self.live == 0 && self.blocks.is_empty() => self.leave(v),
            N::Break(None, true) if self.loops.last().map_or(false, |l| l.live == self.live) => { self.nil(); let l = self.loops.last().unwrap().brk; self.a.jmp(l); }
            N::Next(None, true) if self.loops.last().map_or(false, |l| l.live == self.live) => { let l = self.loops.last().unwrap().next; self.a.jmp(l); }
            N::While { cond, body, neg, post: false, .. } => {
                let (next, brk, top, outer) = (self.a.label(), self.a.label(), self.a.label(), self.err_label());
                self.errs.push(HashMap::new()); self.loops.push(Loop { next, brk, live: self.live });
                self.a.jmp(next); self.a.bind(top); self.stmt(body); self.a.bind(next); self.cond(cond, !*neg, top); self.nil(); self.a.jmp(brk);
                self.loops.pop(); let l = self.errs.pop().unwrap(); let caught = self.a.label(); self.unwind(l, self.live, caught);
                self.a.bind(caught); self.a.mov(RDI, RAX); self.a.mov(RSI, RDX); self.a.call(f!(h_loop, (u64, u64)));
                self.a.cmp_imm(RAX, NEXT as i32); self.a.jcc(JE, next); self.a.cmp_imm(RAX, self.err); self.a.jcc(JE, outer);
                self.a.bind(brk);
            }
            N::Case(Some(v), whens, els) if whens.iter().all(|w| w.0.iter().all(|p| !matches!(p.k, N::Splat(_)))) => self.case(v, whens, |j, n| j.expr(n), els),
            N::Case(None, whens, els) if whens.iter().all(|w| w.0.iter().all(|p| !matches!(p.k, N::Splat(_)))) => self.case_if(whens, |j, n| j.expr(n), els),
            _ => self.other(n, false),
        }
    }
    fn case(&mut self, v: &Node, whens: &[(Vec<Node>, Node)], body: fn(&mut Jit, &Node), els: &Node) {
        self.native += 1; self.expr(v); let k = self.push(); let end = self.a.label(); let mut to = vec![];
        for w in whens { let hit = self.a.label(); for p in &w.0 {
            if let N::Lit(Int(i)) = &p.k { if *i as i32 as i64 == *i {
                // an integer only equals an integer or a decimal number, the second goes the long way
                let no = self.a.label(); let long = self.a.label(); self.a.cmp_mem(RSP, slot(k), INT); self.a.jcc(JNE, long); self.a.cmp_mem(RSP, slot(k) + 8, *i as i32); self.a.jcc(JE, hit); self.a.jmp(no); self.a.bind(long); self.when(p, k, hit); self.a.bind(no); continue;
            } }
            self.when(p, k, hit);
        } to.push((hit, &w.1)); }
        // the subject is not needed any more when a branch starts
        self.live -= 1; self.drop_keep(k); body(self, els); self.a.jmp(end);
        for (l, n) in to { self.a.bind(l); self.drop_keep(k); body(self, n); self.a.jmp(end); }
        self.a.bind(end);
    }
    /// `case` without a value: the conditions one after the other.
    fn case_if(&mut self, whens: &[(Vec<Node>, Node)], body: fn(&mut Jit, &Node), els: &Node) {
        self.native += 1; let end = self.a.label(); let mut to = vec![]; for w in whens { let hit = self.a.label(); for p in &w.0 { self.cond(p, true, hit); } to.push((hit, &w.1)); }
        body(self, els); self.a.jmp(end); for (l, n) in to { self.a.bind(l); body(self, n); self.a.jmp(end); } self.a.bind(end);
    }
    fn when(&mut self, p: &Node, k: usize, hit: L) {
        let (N::Lit(v) | N::Str(_, v)) = &p.k else {
            // anything else is calculated first: a class, a range, a regular expression
            self.expr(p); let q = self.push(); self.a.mov(RDI, RBX); self.a.lea(RSI, RSP, slot(q)); self.a.lea(RDX, RSP, slot(k)); self.a.call(f!(h_when, (&Interp, &Value, &Value))); self.release(&[Arg::Slot(q)]); self.check(); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JNE, hit); return;
        }; self.a.mov(RDI, RBX); self.a.imm(RSI, v as P as i64); self.a.lea(RDX, RSP, slot(k)); self.a.call(f!(h_when, (&Interp, &Value, &Value))); self.check(); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JNE, hit); }
    fn leave(&mut self, v: &Option<Box<Node>>) { match v { Some(v) if self.void => { self.stmt(v); self.nil(); } Some(v) => self.expr(v), None => self.nil() } let l = self.exit; self.a.jmp(l); }
    /// Calls whose receiver and argument can be prepared here. The others have a shortcut that wants to see the nodes.
    fn simple(&self, c: &Call) -> bool {
        !matches!(&c.recv, Some(Node { k: N::Call(k), .. }) if matches!(k.name.0, s::keys | s::values)) && match c.args.first() { None => true, Some(Node { k: N::Str(..), .. }) => !matches!(c.name.0, s::push | s::add), Some(_) => true }
    }
    /// Prepares a value for a function that only looks at it. `stay`: nothing that follows can change a variable.
    fn arg(&mut self, n: &Node, stay: bool) -> Arg {
        match &n.k { N::LVar(d, i) if stay => Arg::Var(*d, *i), N::Lit(v) | N::Str(_, v) => Arg::Fix(v), _ => { self.expr(n); Arg::Slot(self.push()) } }
    }
    fn addr(&mut self, r: R, a: &Arg) { match a { Arg::Slot(k) => self.a.lea(r, RSP, slot(*k)), Arg::Var(d, i) => { let (b, o) = self.var(*d, *i); self.a.lea(r, b, o); } Arg::Fix(p) => self.a.imm(r, *p as i64) } }
    /// Drops prepared values after the call, the last one first.
    fn release(&mut self, l: &[Arg]) { for a in l { if let Arg::Slot(k) = a { self.drop_keep(*k); self.live -= 1; } } }
    fn free(&mut self) { let end = self.a.label(); self.less(RDX, end); self.free_last(); self.a.bind(end); }
    fn free_last(&mut self) { self.a.mov(RDI, RAX); self.a.mov(RSI, RDX); self.a.call(h_drop as extern "C" fn(u64, u64) as usize); }
    /// Stores rax and rdx in a variable. With `keep` they are still there afterwards.
    fn set(&mut self, d: u16, i: u16, keep: bool) {
        self.native += 1; let (r, o) = self.var(d, i); let (long, end) = (self.a.label(), self.a.label());
        let put = self.a.label(); self.a.cmp_mem(r, o, PLAIN); self.a.jcc(JA, long); self.a.bind(put); self.a.store(r, o, RAX); self.a.store(r, o + 8, RDX); self.a.jmp(end);
        self.a.bind(long); self.a.load(RDI, r, o + 8); self.less(RDI, put); let k = self.live; if keep { self.max = self.max.max(k + 1); self.a.store(RSP, slot(k), RAX); self.a.store(RSP, slot(k) + 8, RDX); }
        self.a.lea(RDI, r, o); self.a.mov(RSI, RAX); self.a.call(h_assign as extern "C" fn(&mut Value, u64, u64) as usize);
        if keep { self.a.load(RAX, RSP, slot(k)); self.a.load(RDX, RSP, slot(k) + 8); } self.a.bind(end);
    }
    fn truth(&mut self, n: &Node) { let (no, end) = (self.a.label(), self.a.label()); self.cond(n, false, no); self.a.imm(RDX, 1); self.a.jmp(end); self.a.bind(no); self.a.imm(RDX, 0); self.a.bind(end); self.a.imm(RAX, BOOL as i64); }
    fn stmt(&mut self, n: &Node) {
        match &n.k {
            N::Nil | N::True | N::False | N::Lit(_) | N::LVar(..) => {}
            N::Seq(l) => for x in l { self.stmt(x); },
            N::If(b) => { let (no, end) = (self.a.label(), self.a.label()); self.cond(&b.0, false, no); self.stmt(&b.1); self.a.jmp(end); self.a.bind(no); self.stmt(&b.2); self.a.bind(end); }
            N::LAsgn(d, i, v) if matches!(&v.k, N::Call(c) if c.name.0 == s::sub && c.simple && !c.safe && c.args.len() == 2 && matches!(c.blk, BlockArg::None) && matches!(&c.recv, Some(Node { k: N::LVar(e, j), .. }) if (e, j) == (d, i))) => {
                let N::Call(c) = &v.k else { unreachable!() }; self.native += 1; let first = self.live; for x in &c.args { self.expr(x); self.push(); } let (end, own) = (self.a.label(), Arg::Var(*d, *i));
                self.addr(RDX, &own); self.a.lea(RCX, RSP, slot(first)); self.a.mov(RDI, RBX); self.node(RSI, v); self.a.call(f!(h_sub, (&Interp, &Node, &Value, *mut Value))); self.a.rr(&[0x85], RAX, RAX); self.a.jcc(JNE, end);
                self.addr(RCX, &own); self.a.lea(R8, RSP, slot(first)); self.a.mov(R9, R12); self.a.mov(RDI, RBX); self.node(RSI, v); self.a.mov(RDX, R13);
                self.a.call(f!(h_call, (&Interp, &Node, &Rc<Frame>, Option<&Value>, *mut Value, &Rc<Env>))); self.live = first; self.check(); self.set(*d, *i, false); self.a.bind(end);
            }
            N::LAsgn(d, i, v) => { self.expr(v); self.set(*d, *i, false); }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(b.0.k, N::LAsgn(..)) => {
                let N::LAsgn(d, i, _) = b.0.k else { unreachable!() }; let op = op_of(*op).unwrap();
                // the variable holds an integer already, so only its content changes
                let bail = self.quick(|j, c| { j.pair(None, Place::Var(d, i), &b.1, c)?; j.math(op, c)?; let (r, o) = j.var(d, i); j.a.store(r, o + 8, RDX); Some(()) });
                if let Some(bail) = bail { self.behind(bail, |j| { j.bin(n, Some((d, i))); j.set(d, i, false); }); } else { self.bin(n, Some((d, i))); self.set(d, i, false); }
            }
            N::IAsgn(s, v) => { self.native += 1; self.expr(v); self.iset(*s); }
            N::AttrAsgn(b, _, false) => { self.native += 1; let l = self.arg(&b.0, pure_(&b.1)); self.expr(&b.1); self.attr_put(n, l); }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(&b.0.k, N::AttrAsgn(_, _, false)) => {
                let N::AttrAsgn(t, ..) = &b.0.k else { unreachable!() }; self.native += 1; let l = self.arg(&t.0, pure_(&b.1)); let site: &'static Site = Box::leak(Box::default());
                self.addr(RDX, &l); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.imm(RCX, site as *const Site as i64); self.a.call(f!(h_attr, (&Interp, &Node, &Value, &Site))); self.check();
                self.bin(n, Some((u16::MAX, 0))); self.attr_put(n, l);
            }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(b.0.k, N::IAsgn(..)) => { let N::IAsgn(s, _) = b.0.k else { unreachable!() }; self.ivar(s); self.bin(n, Some((u16::MAX, 0))); self.iset(s); }
            N::IdxAsgn(b) if crate::interp::one(&b.1) => {
                self.native += 1; let l = self.arg(&b.0, pure_(&b.1[0]) && pure_(&b.2)); self.expr(&b.1[0]); let k = self.push(); self.expr(&b.2); self.live -= 1;
                self.put(n, &l, k); self.release(&[l]); self.check();
            }
            N::Case(Some(v), whens, els) if whens.iter().all(|w| w.0.iter().all(|p| !matches!(p.k, N::Splat(_)))) => self.case(v, whens, |j, n| j.stmt(n), els),
            N::Case(None, whens, els) if whens.iter().all(|w| w.0.iter().all(|p| !matches!(p.k, N::Splat(_)))) => self.case_if(whens, |j, n| j.stmt(n), els),
            N::And(b) => { let end = self.a.label(); self.cond(&b.0, false, end); self.stmt(&b.1); self.a.bind(end); }
            N::Or(b) => { let end = self.a.label(); self.cond(&b.0, true, end); self.stmt(&b.1); self.a.bind(end); }
            N::Call(c) if self.can_inline(c) => self.block_loop(n, c, true),
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(&b.0.k, N::IdxAsgn(t) if crate::interp::one(&t.1)) => {
                let (l, k) = self.entry(n, b); self.push(); self.live -= 1; self.bin(n, Some((u16::MAX, 0))); self.back(n, l, k);
            }
            // `x.name ||= v`
            N::OrAsgn(b) if matches!(&b.0.k, N::AttrAsgn(_, _, false)) => {
                let N::AttrAsgn(t, ..) = &b.0.k else { unreachable!() }; self.native += 1; let l = self.arg(&t.0, pure_(&b.1)); let site: &'static Site = Box::leak(Box::default()); let (set, end) = (self.a.label(), self.a.label());
                self.addr(RDX, &l); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.imm(RCX, site as *const Site as i64); self.a.call(f!(h_attr, (&Interp, &Node, &Value, &Site))); self.check(); self.jump(false, set);
                let live = self.live; self.release(std::slice::from_ref(&l)); self.a.jmp(end); self.live = live; self.a.bind(set); self.expr(&b.1); self.attr_put(n, l); self.a.bind(end);
            }
            N::OrAsgn(b) if matches!(&b.0.k, N::IdxAsgn(t) if crate::interp::one(&t.1)) => {
                let (l, k) = self.entry(n, b); let (set, end) = (self.a.label(), self.a.label()); self.jump(false, set);
                let live = self.live; self.release(&[Arg::Slot(k)]); if let Arg::Slot(_) = l { self.release(std::slice::from_ref(&l)); } self.a.jmp(end);
                self.live = live; self.a.bind(set); self.expr(&b.1); self.back(n, l, k); self.a.bind(end);
            }
            N::MAsgn(l, v) if matches!(&v.k, N::Array(r) if r.len() == l.len() && l.len() <= 8 && !r.iter().any(|x| matches!(x.k, N::Splat(_) | N::Kwargs(_) | N::DSplat(_)))) && l.iter().all(|x| match &x.k { N::LAsgn(..) | N::IAsgn(..) => true, N::IdxAsgn(t) => crate::interp::one(&t.1), _ => false }) => {
                let N::Array(r) = &v.k else { unreachable!() }; let first = self.live; for x in r { self.expr(x); self.push(); }
                for (i, x) in l.iter().enumerate() {
                    // the slot gives its value away, so an error later on does not drop it twice
                    let take = |j: &mut Jit| { let o = slot(first + i); j.a.load(RAX, RSP, o); j.a.load(RDX, RSP, o + 8); j.a.imm(RCX, 0); j.a.store(RSP, o, RCX); };
                    match &x.k {
                        N::LAsgn(d, i, _) => { take(self); self.set(*d, *i, false); }
                        N::IAsgn(s, _) => { take(self); self.iset(*s); }
                        N::IdxAsgn(t) => { let l = self.arg(&t.0, pure_(&t.1[0])); self.expr(&t.1[0]); let k = self.push(); take(self); self.back(n, l, k); }
                        _ => unreachable!(),
                    }
                }
                self.live = first;
            }
            // `a, b = x`: the entries go straight into the variables
            N::MAsgn(l, v) if !matches!(v.k, N::Array(_)) && l.len() <= 8 && l.iter().all(|x| matches!(x.k, N::LAsgn(..))) => {
                self.native += 1; self.expr(v); let k = self.push();
                for (i, x) in l.iter().enumerate() { let N::LAsgn(d, j, _) = x.k else { unreachable!() }; self.nth(k, i); self.set(d, j, false); }
                self.release(&[Arg::Slot(k)]);
            }
            N::Bin(Op::Shl | Op::Shr, ..) => { self.shift(n, true); let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); }
            N::OpAsgn(..) | N::MAsgn(..) | N::IdxAsgn(..) => self.other(n, true),
            _ => { self.expr(n); let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); }
        }
    }
    /// Both ends of a range: the first one in the slot that is returned, which is free again, the second one in rax and rdx.
    fn ends(&mut self, a: &Option<Box<Node>>, b: &Option<Box<Node>>) -> usize {
        match a { Some(x) => self.expr(x), None => self.nil() } let k = self.push(); match b { Some(x) => self.expr(x), None => self.nil() } self.live -= 1; k
    }
    fn shift(&mut self, n: &Node, void: bool) {
        let N::Bin(_, b, _) = &n.k else { unreachable!() }; self.native += 1; let l = self.arg(&b.0, pure_(&b.1)); self.expr(&b.1);
        self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.addr(RDX, &l); self.a.imm(R9, void as i64); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_shift, (&Interp, &Node, &Value, u64, u64, u64))); self.release(&[l]); self.check();
    }
    /// The bigger or the smaller one of rcx and rdx goes to rdx.
    fn better(&mut self, max: bool) { self.a.rr(&[0x39], RDX, RCX); self.a.rr(&[0x0f, if max { 0x4f } else { 0x4c }], RDX, RCX); }
    /// Address of a list entry in r8. `l` and `k` hold the addresses of list and index, both survive. Goes to `long` for
    /// everything that is not an existing entry with a positive index.
    fn place_of(&mut self, l: R, k: R, long: L) {
        let y = self.y; self.a.cmp_mem(l, 0, y.arr); self.a.jcc(JNE, long); self.a.cmp_mem(k, 0, INT); self.a.jcc(JNE, long); self.a.cmp_mem8(RBX, Interp::REDEF as i32, 0); self.a.jcc(JNE, long);
        self.a.load(RDI, l, 8); self.a.load(R8, k, 8); self.a.rr(&[0x85], R8, R8); self.a.jcc(JS, long); self.a.rm(0x03, R8, RDI, y.head); self.a.rm(0x3b, R8, RDI, y.len); self.a.jcc(JAE, long);
        self.a.shl(R8, 4); self.a.rm(0x03, R8, RDI, y.ptr);
    }
    /// `l[k] = v` with the key in slot k and the value in rax and rdx. The slot is empty afterwards.
    fn put(&mut self, n: &Node, l: &Arg, k: usize) {
        let (long, end) = (self.a.label(), self.a.label()); self.a.mov(R9, RDX); self.addr(RDX, l); self.a.lea(RCX, RSP, slot(k));
        self.place_of(RDX, RCX, long); self.a.cmp_mem(RDI, self.y.sums, 0); self.a.jcc(JNE, long);
        // the old value is given back, the long way does it for the last reference
        let plain = self.a.label(); self.a.cmp_mem(R8, 0, PLAIN); self.a.jcc(JBE, plain); self.a.load(RSI, R8, 8); self.a.cmp_mem(RSI, 0, 1); self.a.jcc(JBE, long); self.a.rm(0xff, 1, RSI, 0); self.a.bind(plain); self.a.store(R8, 0, RAX); self.a.store(R8, 8, R9); self.nil(); self.a.jmp(end);
        self.a.bind(long); self.a.mov(R8, RAX); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_put, (&Interp, &Node, &Value, *mut Value, u64, u64))); self.a.bind(end);
    }
    /// Loads an attribute of the object whose pointer is in rdi, into rax and rdx.
    fn field(&mut self, s: u32, pos: u32, long: L) { self.field_of(0, s, pos, long); }
    /// `more`: how much further the attributes are than in an object, for a class.
    fn field_of(&mut self, more: i32, s: u32, pos: u32, long: L) { let o = self.entry_of(more, s, pos, long); self.a.load(RAX, RCX, o); self.a.load(RDX, RCX, o + 8); self.count(); }
    /// The list of attributes goes to rcx, the place of the value in it is returned.
    fn entry_of(&mut self, more: i32, s: u32, pos: u32, long: L) -> i32 {
        let y = self.y; self.a.cmp_mem(RDI, y.iv_len + more, pos as i32); self.a.jcc(JBE, long); self.a.load(RCX, RDI, y.iv_ptr + more); let o = pos as i32 * y.size;
        self.a.cmp_mem32(RCX, o + std::mem::offset_of!((Id, Value), 0) as i32, s); self.a.jcc(JNE, long); o + y.val
    }
    /// Stores rax and rdx there. An old value is given back, if it was the last reference to something the long way does it.
    fn field_put(&mut self, more: i32, s: u32, pos: u32, long: L) {
        let o = self.entry_of(more, s, pos, long); let put = self.a.label(); self.a.cmp_mem(RCX, o, PLAIN); self.a.jcc(JBE, put); self.a.load(RSI, RCX, o + 8); self.a.cmp_mem(RSI, 0, 1); self.a.jcc(JBE, long); self.a.rm(0xff, 1, RSI, 0);
        self.a.bind(put); self.a.store(RCX, o, RAX); self.a.store(RCX, o + 8, RDX);
    }
    /// The class whose own method this code belongs to: its pointer and the place of one of its attributes.
    fn class_field(&self, s: Id) -> Option<(usize, u32)> { let (p, _) = self.owner?; let c = unsafe { &*((p + 16) as *const ClassT) }; let i = c.iv.borrow().iter().position(|x| x.0 == s)?; Some((p, i as u32)) }
    /// Loads the pointer of `self` into rdi, if it still is that class.
    fn own_class(&mut self, p: usize, long: L) -> i32 { self.a.load(RSI, R13, 0); self.a.load(RDI, RSI, 16 + Frame::SELF + 8); self.a.imm(RCX, p as i64); self.a.rr(&[0x39], RCX, RDI); self.a.jcc(JNE, long); ClassT::IV as i32 - ObjT::IV as i32 }
    fn ivar(&mut self, s: Id) {
        self.native += 1; let (long, end) = (self.a.label(), self.a.label());
        if let Some(p) = self.me.as_ref().and_then(|o| o.iv.borrow().iter().position(|x| x.0 == s)) {
            self.a.load(RSI, R13, 0); self.a.cmp_mem(RSI, 16 + Frame::SELF, self.y.obj); self.a.jcc(JNE, long); self.a.load(RDI, RSI, 16 + Frame::SELF + 8); self.field(s.0, p as u32, long); self.a.jmp(end);
        } else if let Some((c, p)) = self.class_field(s) { let more = self.own_class(c, long); self.field_of(more, s.0, p, long); self.a.jmp(end); }
        self.a.bind(long); self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, s.0 as i64); self.a.call(f!(h_ivar, (&Interp, &Rc<Frame>, u64))); self.a.bind(end);
    }
    /// Gives rax and rdx to an attribute of `l`.
    fn attr_put(&mut self, n: &Node, l: Arg) {
        let N::AttrAsgn(b, ..) = &(if let N::OpAsgn(b, _) | N::OrAsgn(b) = &n.k { &b.0 } else { n }).k else { unreachable!() }; let (long, end) = (self.a.label(), self.a.label()); let y = self.y;
        let ((class, ver), (s, pos)) = (b.2.key.get(), b.2.field.get());
        if s != 0 && ver == unsafe { &*self.it }.ver.get() {
            // a plain attribute, as it was seen here before
            self.a.mov(R9, RDX); self.addr(R8, &l); self.a.mov(RDX, R9); self.a.cmp_mem32(RBX, Interp::VER as i32, ver); self.a.jcc(JNE, long); self.a.cmp_mem(R8, 0, y.obj); self.a.jcc(JNE, long); self.a.load(RDI, R8, 8);
            self.a.load(RCX, RDI, y.class); self.a.cmp_mem32(RCX, y.id, class); self.a.jcc(JNE, long); self.field_put(0, s, pos, long); self.nil(); self.a.jmp(end);
        }
        self.a.bind(long); self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.addr(RDX, &l); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_attr_set, (&Interp, &Node, &Value, u64, u64))); self.a.bind(end); self.release(&[l]); self.check();
    }
    /// Gives rax and rdx to an instance variable.
    fn iset(&mut self, s: Id) {
        let (long, end) = (self.a.label(), self.a.label()); let y = self.y;
        if let Some(p) = self.me.as_ref().and_then(|o| o.iv.borrow().iter().position(|x| x.0 == s)) {
            self.a.load(RSI, R13, 0); self.a.cmp_mem(RSI, 16 + Frame::SELF, y.obj); self.a.jcc(JNE, long); self.a.load(RDI, RSI, 16 + Frame::SELF + 8); self.field_put(0, s.0, p as u32, long); self.a.jmp(end);
        } else if let Some((c, p)) = self.class_field(s) { let more = self.own_class(c, long); self.field_put(more, s.0, p, long); self.a.jmp(end); }
        self.a.bind(long); self.iset_long(s); self.a.bind(end);
    }
    fn iset_long(&mut self, s: Id) { self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, s.0 as i64); self.a.call(f!(h_iset, (&Interp, &Rc<Frame>, u64, u64, u64))); self.check(); }
    /// Simple calls without arguments for the value at `l`, as they were seen while the interpreter ran this place.
    fn inline(&mut self, c: &Call, l: R, long: L) {
        let it = unsafe { &*self.it }; let y = self.y; let (class, ver) = c.site.key.get(); if ver != it.ver.get() { self.a.jmp(long); return; }
        let (s, pos) = c.site.field.get(); let core = |v: &Value| c.site.core.get() && class == it.key_of(v);
        if s == 0 && !matches!(c.name.0, s::x | s::y | s::size | s::length | s::count | s::even_q | s::odd_q | s::zero_q | s::abs) { self.a.jmp(long); return; }
        self.a.cmp_mem32(RBX, Interp::VER as i32, ver); self.a.jcc(JNE, long);
        if s != 0 {
            self.a.cmp_mem(l, 0, y.obj); self.a.jcc(JNE, long); self.a.load(RDI, l, 8); self.a.load(RCX, RDI, y.class); self.a.cmp_mem32(RCX, y.id, class); self.a.jcc(JNE, long); self.field(s, pos, long);
        } else if matches!(c.name.0, s::x | s::y) && core(&Value::vi(0, 0)) {
            let o = if c.name.0 == s::x { y.x } else { y.y }; self.a.cmp_mem(l, 0, y.vec); self.a.jcc(JNE, long); self.a.load(RDI, l, 8); self.a.cmp_mem(RDI, o, 0); self.a.jcc(JNE, long); self.a.load(RDX, RDI, o + 8); self.a.imm(RAX, INT as i64);
        } else if matches!(c.name.0, s::size | s::length | s::count) && core(&it.empty) {
            self.a.cmp_mem(l, 0, y.arr); self.a.jcc(JNE, long); self.a.load(RDI, l, 8); self.a.load(RDX, RDI, y.len); self.a.rm(0x2b, RDX, RDI, y.head); self.a.imm(RAX, INT as i64);
        } else if matches!(c.name.0, s::even_q | s::odd_q | s::zero_q | s::abs) && core(&Int(0)) {
            self.a.cmp_mem(l, 0, INT); self.a.jcc(JNE, long); self.a.load(RDX, l, 8);
            if c.name.0 == s::abs { let ok = self.a.label(); self.a.rr(&[0x85], RDX, RDX); self.a.jcc(JNS, ok); self.a.b.extend([0x48, 0xf7, 0xda]); self.a.jcc(JO, long); self.a.bind(ok); self.a.imm(RAX, INT as i64); } // neg rdx
            else { if c.name.0 == s::zero_q { self.a.rr(&[0x85], RDX, RDX); } else { self.a.b.extend([0xf6, 0xc2, 0x01]); } self.a.b.extend([0x0f, if c.name.0 == s::odd_q { 0x95 } else { 0x94 }, 0xc2, 0x0f, 0xb6, 0xd2]); self.a.imm(RAX, BOOL as i64); } // test dl, 1; sete dl
        } else { self.a.jmp(long); }
    }
    /// The script method that was called here so far, if the call is a simple one, and what its receiver has to look like.
    fn direct(&self, c: &Call) -> Option<(Rc<Method>, Me)> {
        let it = unsafe { &*self.it }; let (key, ver) = c.site.key.get();
        if c.hot || !c.simple || c.safe || !matches!(c.blk, BlockArg::None) || c.args.len() > 8 || ver != it.ver.get() || c.recv.is_none() && c.args.is_empty() && c.site.field.get().0 != 0 { return None; }
        if c.recv.is_none() && c.args.is_empty() && !c.site.m.borrow().is_some() { return None; }
        let m = c.site.m.borrow().clone()?; let MBody::Code(code) = &m.body else { return None }; if code.zsuper || code.params.slots.as_ref()?.len() != c.args.len() { return None; }
        if key & crate::interp::SINGLETON == 0 { return if key as usize >= it.core.len() || key == 0 { Some((m, Me::Class(key))) } else { None }; }
        // methods of a class itself: only for the own class, its pointer is known
        if c.recv.as_ref().map_or(true, |r| matches!(r.k, N::SelfV)) { if let Some((p, id)) = self.owner { /* the last call may have come from another class */ if key == id | crate::interp::SINGLETON { return Some((m, Me::Is(p))); } } }
        None
    }
    fn direct_call(&mut self, n: &Node, c: &Call, m: Rc<Method>, me: Me) {
        self.native += 1; let it = unsafe { &*self.it }; let (long, end) = (self.a.label(), self.a.label()); let y = self.y;
        let l = c.recv.as_ref().filter(|r| !matches!(r.k, N::SelfV)).map(|r| self.arg(r, c.args.iter().all(pure_)));
        let first = self.live; for x in &c.args { self.expr(x); self.push(); }
        match &l { Some(l) => self.addr(RCX, l), None => { self.a.load(RCX, R13, 0); self.a.lea(RCX, RCX, 16 + Frame::SELF); } }
        self.a.cmp_mem32(RBX, Interp::VER as i32, it.ver.get()); self.a.jcc(JNE, long);
        match me {
            Me::Class(id) => { self.a.cmp_mem(RCX, 0, y.obj); self.a.jcc(JNE, long); self.a.load(RAX, RCX, 8); self.a.load(RAX, RAX, y.class); self.a.cmp_mem32(RAX, y.id, id); self.a.jcc(JNE, long); }
            Me::Is(p) => { self.a.imm(RAX, p as i64); self.a.rm(0x3b, RAX, RCX, 8); self.a.jcc(JNE, long); }
        }
        // a method that only calculates becomes a part of this code. As soon as something is not an integer, the real call
        // starts from the beginning, nothing has happened until then.
        let place = match &l { None => Some(Place::Me), Some(Arg::Slot(k)) => Some(Place::Slot(*k)), Some(Arg::Var(d, i)) => Some(Place::Var(*d, *i)), Some(Arg::Fix(_)) => None };
        if let (Some(at), MBody::Code(code)) = (place, &m.body) {
            let class = c.site.key.get().0; let (size, fixes) = (self.a.b.len(), self.a.fix.len()); let live = self.live; let bail = self.a.label();
            let args: Vec<Place> = (0..c.args.len()).map(|k| Place::Slot(first + k)).collect();
            match self.body(&m, code, at, class, args, vec![], bail) {
                Some(kind) => {
                    self.a.imm(RAX, kind as i64); self.live = live;
                    for (k, x) in c.args.iter().enumerate() { if !matches!(x.k, N::Lit(_)) { self.drop_keep(first + k); } }
                    self.a.jmp(end); self.a.bind(bail);
                    match &l { Some(l) => self.addr(RCX, l), None => { self.a.load(RCX, R13, 0); self.a.lea(RCX, RCX, 16 + Frame::SELF); } }
                }
                None => { self.a.b.truncate(size); self.a.fix.truncate(fixes); self.a.at[bail] = size; self.live = live; }
            }
        }
        // the method stays as long as this code does
        let m: &'static Rc<Method> = Box::leak(Box::new(m)); let slow = self.a.label(); self.call_code(n, c, m, first, slow, end); self.a.bind(slow);
        match &l { Some(l) => self.addr(RCX, l), None => { self.a.load(RCX, R13, 0); self.a.lea(RCX, RCX, 16 + Frame::SELF); } } let m = m as *const Rc<Method>;
        self.a.lea(R8, RSP, slot(first)); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.imm(RDX, m as i64); self.a.call(f!(h_direct, (&Interp, &Node, &Rc<Method>, &Value, *mut Value))); self.a.jmp(end);
        self.a.bind(long); self.a.lea(R8, RSP, slot(first)); self.a.mov(R9, R12); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R13);
        self.a.call(f!(h_call, (&Interp, &Node, &Rc<Frame>, Option<&Value>, *mut Value, &Rc<Env>))); self.a.bind(end);
        self.live = first; if let Some(l) = l { self.release(&[l]); } self.check();
    }
    /// Calls the machine code of a method without the interpreter. Receiver address in rcx, arguments in the slots from `first` on. Goes to `slow`
    /// before anything has happened if there is no code yet, and to `end` with the result.
    fn call_code(&mut self, n: &Node, c: &Call, m: &'static Rc<Method>, first: usize, slow: L, end: L) {
        let MBody::Code(code) = &m.body else { return }; if m.name.0 == s::part2 || code.zsuper || code.nslots > 16 { return; } let Some(to) = &code.params.slots else { return };
        // slots: frame, variables, result. The first two look like integers, so nobody drops them
        let f = first + c.args.len(); let (e, q) = (f + 1, f + 2); self.max = self.max.max(q + 1); let start = code.jit[0].code.as_ptr() as i64; let list = m.env.as_ptr() as i64; let mp = m as *const Rc<Method> as i64;
        let dword = |j: &mut Jit, op: &[u8], at: usize| { j.a.b.extend(op); j.a.i32(at as i32); };
        dword(self, &[0x81, 0xbb], Interp::DEPTH); self.a.i32(200_000); self.a.jcc(JA, slow); // cmp dword [rbx + depth], limit
        self.a.imm(RAX, start); self.a.load(RAX, RAX, 0); self.a.cmp_imm(RAX, 1); self.a.jcc(JBE, slow);
        // the frame: the one of the last call if it was for the same receiver
        let (other, have) = (self.a.label(), self.a.label());
        if code.leaf {
            self.a.imm(RDI, m.frame.as_ptr() as i64); self.a.load(RAX, RDI, 0); self.a.rr(&[0x85], RAX, RAX); self.a.jcc(JE, other); self.a.load(RDX, RCX, 8); self.a.rm(0x3b, RDX, RAX, 16 + Frame::SELF + 8); self.a.jcc(JNE, other);
            self.a.cmp_mem(RAX, 16 + Frame::BLOCK, 0); self.a.jcc(JNE, other); self.a.rm(0xff, 0, RAX, 0); self.a.jmp(have);
        }
        self.a.bind(other); self.a.mov(RDX, RCX); self.a.mov(RDI, RBX); self.a.imm(RSI, mp); self.a.call(f!(h_frame, (&Interp, &Rc<Method>, &Value))); self.a.bind(have);
        self.a.store(RSP, slot(f) + 8, RAX);
        // the variables
        let (none, ready) = (self.a.label(), self.a.label()); self.a.imm(RDI, list); self.a.load(RAX, RDI, 0); self.a.rr(&[0x85], RAX, RAX); self.a.jcc(JE, none); self.a.load(RSI, RAX, 16 + Env::PTR); self.a.load(RDX, RSI, 8); self.a.store(RDI, 0, RDX); self.a.jmp(ready);
        self.a.bind(none); self.a.imm(RDI, mp); self.a.call(f!(h_vars, (&Rc<Method>))); self.a.load(RSI, RAX, 16 + Env::PTR); self.a.bind(ready); self.a.store(RSP, slot(e) + 8, RAX);
        self.a.imm(RCX, 0); for (k, i) in to.iter().enumerate() { let (a, o) = (slot(first + k), *i as i32 * 16); self.a.load(RAX, RSP, a); self.a.load(RDX, RSP, a + 8); self.a.store(RSI, o, RAX); self.a.store(RSI, o + 8, RDX); self.a.store(RSP, a, RCX); }
        if n.line < crate::errors::SYSTEM { dword(self, &[0xc7, 0x83], Interp::LINE); self.a.i32(n.line as i32); } dword(self, &[0xc6, 0x83], Interp::EXACT); self.a.b.push(0); // mov dword [rbx + line], line; mov byte [rbx + exact], 0
        dword(self, &[0xff, 0x83], Interp::DEPTH); // inc dword [rbx + depth]
        self.a.imm(RAX, start); self.a.load(RAX, RAX, 0); self.a.mov(RDI, RBX); self.a.lea(RSI, RSP, slot(e) + 8); self.a.lea(RDX, RSP, slot(f) + 8); self.a.b.extend([0xff, 0xd0]); // call rax
        dword(self, &[0xff, 0x8b], Interp::DEPTH); // dec dword [rbx + depth]
        let good = self.a.label(); self.a.cmp_imm(RAX, self.err); self.a.jcc(JNE, good); self.a.mov(R8, RAX); self.a.mov(R9, RDX); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.imm(RDX, mp); self.a.lea(RCX, RSP, slot(f) + 8);
        self.a.call(f!(h_failed, (&Interp, &Node, &Rc<Method>, &Rc<Frame>, u64, u64))); self.a.bind(good);
        self.a.store(RSP, slot(q), RAX); self.a.store(RSP, slot(q) + 8, RDX);
        // the frame goes back
        let done = self.a.label(); self.a.load(RDI, RSP, slot(f) + 8); self.less(RDI, done); self.a.call(h_frame_back as extern "C" fn(usize) as usize); self.a.bind(done);
        // and the variables, all of them nil again, unless a block still holds them
        let (held, done) = (self.a.label(), self.a.label()); self.a.load(RDI, RSP, slot(e) + 8); self.a.cmp_mem(RDI, 0, 1); self.a.jcc(JNE, held); self.a.load(RSI, RDI, 16 + Env::PTR); self.a.imm(RCX, 0);
        for i in 0..code.nslots { let o = i as i32 * 16; let plain = self.a.label(); self.a.cmp_mem(RSI, o, PLAIN); self.a.jcc(JBE, plain); self.a.load(RDX, RSI, o + 8); self.a.cmp_mem(RDX, 0, 1); self.a.jcc(JBE, held); self.a.rm(0xff, 1, RDX, 0); self.a.bind(plain); self.a.store(RSI, o, RCX); }
        self.a.imm(R8, list); self.a.load(R9, R8, 0); self.a.store(RSI, 8, R9); self.a.store(R8, 0, RDI); self.a.jmp(done);
        self.a.bind(held); self.a.mov(RSI, RDI); self.a.imm(RDI, mp); self.a.call(h_vars_back as extern "C" fn(&Rc<Method>, usize) as usize); self.a.bind(done);
        self.at(q); self.a.jmp(end);
    }
    /// Register and offset of a value. Uses rsi.
    fn at_place(&mut self, p: Place) -> (R, i32) { match p { Place::Slot(k) => (RSP, slot(k)), Place::Var(d, i) => self.var(d, i), Place::Me => { self.a.load(RSI, R13, 0); (RSI, 16 + Frame::SELF) } } }
    /// Keeps rdx as an integer in a new slot.
    fn hold(&mut self) -> usize { self.a.imm(RAX, INT as i64); self.push() }
    /// The code of a method whose receiver has been checked. The result is in rdx, its kind is returned.
    fn body(&mut self, m: &Rc<Method>, code: &Rc<Code>, me: Place, class: u32, args: Vec<Place>, mut above: Vec<*const Code>, bail: L) -> Option<i32> {
        if above.len() > 3 || above.contains(&Rc::as_ptr(code)) || code.nslots > 12 || self.a.b.len() > 60_000 { return None; } above.push(Rc::as_ptr(code));
        let kind = self.kind_of(&code.body, 0)?; let mut vars = vec![None; code.nslots];
        for (i, p) in code.params.slots.as_ref()?.iter().zip(args) { vars[*i as usize] = Some(p); }
        for (i, v) in vars.iter_mut().enumerate() {
            // variables of its own, also for a parameter that gets a new value
            let own = match v { None => { self.a.imm(RAX, NIL as i64); true } Some(p) if writes(&code.body, i as u16) => { let (r, o) = self.at_place(*p); self.a.load(RAX, r, o); self.a.load(RDX, r, o + 8); true } _ => false };
            if own { *v = Some(Place::Slot(self.push())); }
        }
        let seen = if let Obj(o) = &*m.seen.borrow() { Some(o.clone()) } else { None }.or_else(|| self.me.clone()).filter(|o| o.class.id == class);
        let c = Calc { me, class, seen, vars: vars.into_iter().flatten().collect(), done: self.a.label(), bail, kind, above, here: false };
        self.last(&code.body, &c)?; self.a.bind(c.done); Some(kind)
    }
    /// 1 for a truth value, 2 for an integer, as far as it can be seen. None if a body does something else.
    fn kind_of(&self, n: &Node, deep: usize) -> Option<i32> {
        if deep > 8 { return None; }
        match &n.k {
            N::Seq(l) => { let k = self.kind_of(l.last()?, deep + 1)?; for x in &l[..l.len() - 1] { self.returns(x, k, deep + 1)?; } Some(k) }
            N::Return(Some(v)) => self.kind_of(v, deep + 1),
            N::If(b) => { let k = self.kind_of(&b.1, deep + 1)?; if self.kind_of(&b.2, deep + 1)? == k { Some(k) } else { None } }
            N::Bin(Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne, ..) | N::And(_) | N::Or(_) | N::Not(_) | N::True | N::False => Some(BOOL),
            N::Call(c) if matches!(c.name.0, s::even_q | s::odd_q | s::zero_q) => Some(BOOL),
            N::Call(c) => match &*c.site.m.borrow() { Some(m) => if let MBody::Code(code) = &m.body { self.kind_of(&code.body, deep + 1) } else { Some(INT) }, None => Some(INT) },
            N::LVar(0, _) | N::Lit(Int(_)) | N::IVar(_) | N::Bin(..) | N::MinMax(..) | N::Idx(..) | N::OrAsgn(_) => Some(INT), _ => None,
        }
    }
    /// Does every `return` inside of a statement give this kind?
    fn returns(&self, n: &Node, k: i32, deep: usize) -> Option<()> {
        match &n.k { N::Return(Some(v)) => if self.kind_of(v, deep)? == k { Some(()) } else { None }, N::Return(None) => None, N::If(b) => { self.returns(&b.1, k, deep + 1)?; self.returns(&b.2, k, deep + 1) } N::Seq(l) => { for x in l { self.returns(x, k, deep + 1)?; } Some(()) } _ => Some(()) }
    }
    /// The end of a body.
    fn last(&mut self, n: &Node, c: &Calc) -> Option<()> {
        match &n.k {
            N::Seq(l) => { let (last, init) = l.split_last()?; for x in init { self.step(x, c)?; } self.last(last, c) }
            N::Return(Some(v)) => { self.last(v, c)?; self.a.jmp(c.done); Some(()) }
            N::If(b) => { let (no, end) = (self.a.label(), self.a.label()); self.is(&b.0, false, no, c)?; self.last(&b.1, c)?; self.a.jmp(end); self.a.bind(no); self.last(&b.2, c)?; self.a.bind(end); Some(()) }
            _ if c.kind == BOOL => { let (no, end) = (self.a.label(), self.a.label()); self.is(n, false, no, c)?; self.a.imm(RDX, 1); self.a.jmp(end); self.a.bind(no); self.a.imm(RDX, 0); self.a.bind(end); Some(()) }
            _ => self.num(n, c),
        }
    }
    /// A statement: new values only go to the variables of the method itself.
    fn step(&mut self, n: &Node, c: &Calc) -> Option<()> {
        let store = |j: &mut Jit, i: u16| { let Place::Slot(k) = c.vars[i as usize] else { return None }; j.a.imm(RAX, INT as i64); j.a.store(RSP, slot(k), RAX); j.a.store(RSP, slot(k) + 8, RDX); Some(()) };
        match &n.k {
            N::Nil | N::Lit(_) => Some(()), N::Seq(l) => { for x in l { self.step(x, c)?; } Some(()) }
            N::LAsgn(0, i, v) => { self.num(v, c)?; store(self, *i) }
            N::OpAsgn(b, op) => { let N::LAsgn(0, i, _) = b.0.k else { return None }; let op = op_of(*op)?; let place = c.vars[i as usize]; self.pair(None, place, &b.1, c)?; self.math(op, c)?; store(self, i) }
            N::If(b) => { let (no, end) = (self.a.label(), self.a.label()); self.is(&b.0, false, no, c)?; self.step(&b.1, c)?; self.a.jmp(end); self.a.bind(no); self.step(&b.2, c)?; self.a.bind(end); Some(()) }
            N::Return(Some(v)) => { self.last(v, c)?; self.a.jmp(c.done); Some(()) }
            _ => None,
        }
    }
    fn int_at(&mut self, to: R, p: Place, c: &Calc) { let (r, o) = self.at_place(p); self.a.cmp_mem(r, o, INT); self.a.jcc(JNE, c.bail); self.a.load(to, r, o + 8); }
    /// Left side in rdx, right side in rcx. The left one is a node or already has a place.
    fn pair(&mut self, l: Option<&Node>, p: Place, r: &Node, c: &Calc) -> Option<()> {
        match l { Some(l) => self.num(l, c)?, None => self.int_at(RDX, p, c) }
        match &r.k { N::Lit(Int(i)) => self.a.imm(RCX, *i), N::LVar(d, i) => { let p = self.place_at(*d, *i, c)?; self.int_at(RCX, p, c); } _ => { let k = self.hold(); self.num(r, c)?; self.live = k; self.a.mov(RCX, RDX); self.a.load(RDX, RSP, slot(k) + 8); } }
        Some(())
    }
    /// rdx op rcx
    fn math(&mut self, op: Op, c: &Calc) -> Option<()> {
        match op {
            Op::Add | Op::Sub => { self.a.rr(&[if op == Op::Add { 0x01 } else { 0x29 }], RCX, RDX); self.a.jcc(JO, c.bail); } Op::Mul => { self.a.rr(&[0x0f, 0xaf], RDX, RCX); self.a.jcc(JO, c.bail); }
            Op::And => self.a.rr(&[0x21], RCX, RDX), Op::Or => self.a.rr(&[0x09], RCX, RDX), Op::Xor => self.a.rr(&[0x31], RCX, RDX),
            Op::Div | Op::Mod => { self.a.cmp_imm(RCX, 0); self.a.jcc(JLE, c.bail); self.divide(op); }
            _ => return None,
        }
        Some(())
    }
    /// rdx / rcx or rdx % rcx for a positive rcx, rounded down like in Ruby.
    fn divide(&mut self, op: Op) {
        self.a.mov(RAX, RDX); self.a.b.extend([0x48, 0x99]); self.a.b.extend([0x48, 0xf7, 0xf9]); // cqo, idiv rcx
        let ok = self.a.label(); self.a.rr(&[0x85], RDX, RDX); self.a.jcc(JNS, ok); if op == Op::Mod { self.a.rr(&[0x01], RCX, RDX); } else { self.a.b.extend([0x48, 0xff, 0xc8]); } self.a.bind(ok); if op == Op::Div { self.a.mov(RDX, RAX); }
    }
    /// An integer attribute at a known position of an object that has been checked.
    fn part(&mut self, p: Place, s: u32, pos: u32, c: &Calc) {
        let y = self.y; let (r, o) = self.at_place(p); self.a.load(RDI, r, o + 8); self.a.cmp_mem(RDI, y.iv_len, pos as i32); self.a.jcc(JBE, c.bail); self.a.load(RCX, RDI, y.iv_ptr); let o = pos as i32 * y.size;
        self.a.cmp_mem32(RCX, o + std::mem::offset_of!((Id, Value), 0) as i32, s); self.a.jcc(JNE, c.bail); self.a.cmp_mem(RCX, o + y.val, INT); self.a.jcc(JNE, c.bail); self.a.load(RDX, RCX, o + y.val + 8);
    }
    fn own(&mut self, s: Id, c: &Calc) -> Option<()> { let o = c.seen.as_ref()?; let pos = o.iv.borrow().iter().position(|x| x.0 == s)?; if c.here { self.is_class(c.me, o.class.id, c); } self.part(c.me, s.0, pos as u32, c); Some(()) }
    /// Is the value an object of this class?
    fn is_class(&mut self, p: Place, class: u32, c: &Calc) {
        if matches!(p, Place::Me) && matches!(c.me, Place::Me) && class == c.class { return; }
        let y = self.y; let (r, o) = self.at_place(p); self.a.cmp_mem(r, o, y.obj); self.a.jcc(JNE, c.bail); self.a.load(RDI, r, o + 8); self.a.load(RCX, RDI, y.class); self.a.cmp_mem32(RCX, y.id, class); self.a.jcc(JNE, c.bail);
    }
    /// An integer, in rdx.
    fn num(&mut self, n: &Node, c: &Calc) -> Option<()> {
        let it = unsafe { &*self.it }; let y = self.y;
        match &n.k {
            N::Lit(Int(i)) => self.a.imm(RDX, *i), N::LVar(d, i) => { let p = self.place_at(*d, *i, c)?; self.int_at(RDX, p, c); } N::IVar(s) => self.own(*s, c)?,
            // the value is there and an integer, so it counts as true
            N::OrAsgn(b) => { let N::IAsgn(s, _) = b.0.k else { return None }; self.own(s, c)? }
            N::Bin(op, b, _) => { self.pair(Some(&b.0), Place::Me, &b.1, c)?; self.math(*op, c)?; }
            N::MinMax(max, b, site) => { if !it.core_only(&it.empty, Id(if *max { s::max } else { s::min }), site) { return None; } self.same_version(c); self.pair(Some(&b.0), Place::Me, &b.1, c)?; self.better(*max); }
            N::If(b) => { let (no, end) = (self.a.label(), self.a.label()); self.is(&b.0, false, no, c)?; self.num(&b.1, c)?; self.a.jmp(end); self.a.bind(no); self.num(&b.2, c)?; self.a.bind(end); }
            N::Idx(b, _) => {
                self.unchanged(c); self.deep(b, c)?; self.a.cmp_mem(R8, 0, INT); self.a.jcc(JNE, c.bail); self.a.load(RDX, R8, 8);
            }
            // the sum of a part of a list: if the sums from the start are known it is the difference of two of them
            N::Call(k) if k.name.0 == s::sum && k.simple && !k.safe && k.args.is_empty() && matches!(k.blk, BlockArg::None) && matches!(&k.recv, Some(Node { k: N::Idx(b, _), .. }) if matches!(b.1.k, N::Range(Some(_), Some(_), _))) => {
                let Some(Node { k: N::Idx(b, _), .. }) = &k.recv else { unreachable!() }; let N::Range(Some(from), Some(to), open) = &b.1.k else { unreachable!() };
                if !it.core_only(&it.empty, k.name, &k.site) { return None; } self.same_version(c); self.unchanged(c);
                self.num(from, c)?; let p = self.hold(); self.num(to, c)?; let q = self.hold();
                match &b.0.k { N::LVar(d, i) => { let at = self.place_at(*d, *i, c)?; let (r, o) = self.at_place(at); self.a.lea(R8, r, o); } N::Idx(b, _) => self.deep(b, c)?, _ => return None }
                self.a.cmp_mem(R8, 0, y.arr); self.a.jcc(JNE, c.bail);
                let (slow, end) = (self.a.label(), self.a.label()); self.a.load(RDI, R8, 8); self.a.load(RSI, RDI, y.sums); self.a.rr(&[0x85], RSI, RSI); self.a.jcc(JE, slow);
                self.a.load(RAX, RSP, slot(p) + 8); self.a.load(RCX, RSP, slot(q) + 8); if !*open { self.a.rr(&[0x85], RCX, RCX); self.a.jcc(JS, slow); self.a.lea(RCX, RCX, 1); } // -1 would become 0
                // compared without a sign, so negative ones are too big as well. The sums have one entry more than the list, or none at all
                self.a.rm(0x3b, RAX, RSI, y.at_len); self.a.jcc(JAE, slow); self.a.rm(0x3b, RCX, RSI, y.at_len); self.a.jcc(JAE, slow); self.a.rr(&[0x39], RAX, RCX); self.a.jcc(JL, slow);
                self.a.shl(RAX, 3); self.a.rm(0x03, RAX, RSI, y.at); self.a.shl(RCX, 3); self.a.rm(0x03, RCX, RSI, y.at); self.a.load(RDX, RCX, 0); self.a.rm(0x2b, RDX, RAX, 0); self.a.jmp(end);
                self.a.bind(slow); self.a.mov(RSI, R8); self.a.mov(RDI, RBX); self.a.load(RDX, RSP, slot(p) + 8); self.a.load(RCX, RSP, slot(q) + 8); self.a.imm(R8, *open as i64);
                self.a.call(f!(h_sum, (&Interp, &Value, i64, i64, u64))); self.a.rr(&[0x85], RAX, RAX); self.a.jcc(JE, c.bail); self.a.bind(end); self.live = p;
            }
            N::Call(k) if k.simple && !k.safe && matches!(k.blk, BlockArg::None) => {
                let (class, ver) = k.site.key.get(); if ver != it.ver.get() { return None; } self.same_version(c);
                if k.name.0 == s::abs && k.args.is_empty() && k.site.core.get() && class == it.key_of(&Int(0)) { self.num(k.recv.as_ref()?, c)?; let ok = self.a.label(); self.a.rr(&[0x85], RDX, RDX); self.a.jcc(JNS, ok); self.a.b.extend([0x48, 0xf7, 0xda]); self.a.jcc(JO, c.bail); self.a.bind(ok); return Some(()); } // neg rdx
                let p = self.receiver(k, c)?;
                if k.args.is_empty() {
                    let (s, pos) = k.site.field.get(); if s != 0 { self.is_class(p, class, c); self.part(p, s, pos, c); return Some(()); }
                    if k.site.core.get() && class as usize == crate::interp::k::VEC && matches!(k.name.0, s::x | s::y) { let o2 = if k.name.0 == s::x { y.x } else { y.y }; let (r, o) = self.at_place(p); self.a.cmp_mem(r, o, y.vec); self.a.jcc(JNE, c.bail); self.a.load(RDI, r, o + 8); self.a.cmp_mem(RDI, o2, 0); self.a.jcc(JNE, c.bail); self.a.load(RDX, RDI, o2 + 8); return Some(()); }
                    if k.site.core.get() && class as usize == crate::interp::k::ARR && matches!(k.name.0, s::size | s::length | s::count) { let (r, o) = self.at_place(p); self.a.cmp_mem(r, o, y.arr); self.a.jcc(JNE, c.bail); self.a.load(RDI, r, o + 8); self.a.load(RDX, RDI, y.len); self.a.rm(0x2b, RDX, RDI, y.head); return Some(()); }
                }
                if self.inside(k, p, class, c)? != INT { return None; }
            }
            _ => return None,
        }
        Some(())
    }
    fn receiver(&self, k: &Call, c: &Calc) -> Option<Place> { match k.recv.as_ref().map(|r| &r.k) { None | Some(N::SelfV) => Some(c.me), Some(N::LVar(d, i)) => self.place_at(*d, *i, c), _ => None } }
    /// Another method that only calculates, called by this one.
    fn inside(&mut self, k: &Call, p: Place, class: u32, c: &Calc) -> Option<i32> {
        let m = k.site.m.borrow().clone()?; let MBody::Code(code) = &m.body else { return None }; if code.zsuper || code.params.slots.as_ref()?.len() != k.args.len() { return None; }
        let own = matches!(k.recv.as_ref().map(|r| &r.k), None | Some(N::SelfV)); if class & crate::interp::SINGLETON != 0 { if !own || class != c.class { return None; } } else if !(own && class == c.class) { self.is_class(p, class, c); }
        let live = self.live; let mut args = vec![];
        for x in &k.args { args.push(match &x.k { N::LVar(d, i) => self.place_at(*d, *i, c)?, N::SelfV => c.me, _ => { self.num(x, c)?; Place::Slot(self.hold()) } }); }
        let kind = self.body(&m, code, p, class, args, c.above.clone(), c.bail)?; self.live = live; Some(kind)
    }
    /// Jumps to `to` if the condition is `want`.
    fn is(&mut self, n: &Node, want: bool, to: L, c: &Calc) -> Option<()> {
        match &n.k {
            N::True | N::False => if matches!(n.k, N::True) == want { self.a.jmp(to); }, N::Not(e) => self.is(e, !want, to, c)?,
            N::And(b) if !want => { self.is(&b.0, false, to, c)?; self.is(&b.1, false, to, c)?; } N::Or(b) if want => { self.is(&b.0, true, to, c)?; self.is(&b.1, true, to, c)?; }
            N::And(b) => { let l = self.a.label(); self.is(&b.0, false, l, c)?; self.is(&b.1, true, to, c)?; self.a.bind(l); } N::Or(b) => { let l = self.a.label(); self.is(&b.0, true, l, c)?; self.is(&b.1, false, to, c)?; self.a.bind(l); }
            N::Bin(op @ (Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne), b, _) => { self.pair(Some(&b.0), Place::Me, &b.1, c)?; self.a.rr(&[0x39], RCX, RDX); let k = cc(*op); self.a.jcc(if want { k } else { k ^ 1 }, to); }
            N::Call(k) if k.simple && !k.safe && matches!(k.blk, BlockArg::None) => {
                let it = unsafe { &*self.it }; let (class, ver) = k.site.key.get(); if ver != it.ver.get() { return None; } self.same_version(c);
                if matches!(k.name.0, s::even_q | s::odd_q | s::zero_q) && k.args.is_empty() && k.site.core.get() && class == it.key_of(&Int(0)) {
                    self.num(k.recv.as_ref()?, c)?; if k.name.0 == s::zero_q { self.a.rr(&[0x85], RDX, RDX); } else { self.a.b.extend([0xf6, 0xc2, 0x01]); } // test dl, 1
                    self.a.jcc(if (k.name.0 == s::odd_q) == want { JNE } else { JE }, to); return Some(());
                }
                let p = self.receiver(k, c)?; if self.inside(k, p, class, c)? != BOOL { return None; } self.a.b.extend([0x84, 0xd2]); self.a.jcc(if want { JNE } else { JE }, to); // test dl, dl
            }
            _ => return None,
        }
        Some(())
    }
    /// An iterator whose block becomes a part of this code. The kind of the receiver is the one that was seen here so far.
    fn can_inline(&self, c: &Call) -> bool {
        let BlockArg::Code(b) = &c.blk else { return false }; let it = unsafe { &*self.it }; let (class, ver) = c.site.key.get();
        if c.name.0 == s::loop_ && c.recv.is_none() && c.args.is_empty() && c.site.core.get() && ver == it.ver.get() && b.params.plain == Some(0) && b.nslots <= 24 && self.blocks.len() <= 4 { return true; }
        if !c.simple || c.safe || c.recv.is_none() || !c.args.is_empty() || !c.site.core.get() || ver != it.ver.get() || b.nslots > 24 || self.blocks.len() > 4 { return false; }
        let k = class as usize; let list = k == crate::interp::k::ARR || k == crate::interp::k::RANGE; let few = b.params.plain.map_or(false, |n| n <= 8);
        if (k == crate::interp::k::HASH || k == crate::interp::k::MAP) && b.params.plain == Some(2) || k == crate::interp::k::SET && b.params.plain == Some(1) { return matches!(c.name.0, s::each | s::map | s::collect | s::any_q | s::all_q | s::none_q | s::count | s::sum); }
        match c.name.0 { s::times => k == crate::interp::k::INT && few, s::each_with_index => list && b.params.plain == Some(2), s::each | s::map | s::collect | s::any_q | s::all_q | s::none_q | s::count | s::sum | s::select | s::filter | s::reject | s::filter_map | s::find | s::detect | s::find_index => list && few, _ => false }
    }
    /// Compares a value with a short text, its words are part of the code. Only objects need a call. False for long texts.
    fn eq_str(&mut self, n: &Node, l: &Arg, yes: L, no: L, slow: L) -> bool {
        let N::Bin(_, b, _) = &n.k else { unreachable!() }; if !matches!(&b.1.k, N::Str(t, _) if t.len() <= crate::text::FIT) { return false; }
        self.a.cmp_mem8(RBX, Interp::REDEF as i32, 0); self.a.jcc(JNE, slow);
        let (r, o) = match l { Arg::Slot(k) => (RSP, slot(*k)), Arg::Var(d, i) => self.var(*d, *i), Arg::Fix(p) => { self.a.imm(RSI, *p as i64); (RSI, 0) } }; self.same_text(n, r, o, yes, no, slow)
    }
    /// The same for a value at an address.
    fn same_text(&mut self, n: &Node, r: R, o: i32, yes: L, no: L, slow: L) -> bool {
        let N::Bin(_, b, _) = &n.k else { unreachable!() }; let N::Str(t, _) = &b.1.k else { unreachable!() }; let Some(w) = crate::text::Text::new(t).short() else { return false }; let y = self.y; let other = self.a.label();
        self.a.cmp_mem(r, o, y.str); self.a.jcc(JNE, other); self.a.load(RDI, r, o + 8);
        // the last word holds the length, so equal ones of up to 8 bytes need no look at the second word
        for k in [0, 2, 1] { if k == 1 && t.len() <= 8 { continue; } self.a.imm(RAX, w[k] as i64); self.a.rm(0x3b, RAX, RDI, y.text + k as i32 * 8); self.a.jcc(JNE, no); }
        self.a.jmp(yes); self.a.bind(other); self.a.cmp_mem(r, o, y.obj); self.a.jcc(JE, slow); self.a.cmp_mem(r, o, y.z3); self.a.jcc(JE, slow); self.a.jmp(no); true
    }
    /// Entry `i` of the value in slot `k`, as `a, b = x` takes it apart.
    fn nth(&mut self, k: usize, i: usize) {
        let y = self.y; let (long, end) = (self.a.label(), self.a.label()); self.a.cmp_mem(RSP, slot(k), y.arr); self.a.jcc(JNE, long);
        self.a.load(RDI, RSP, slot(k) + 8); self.a.load(RCX, RDI, y.head); if i > 0 { self.a.lea(RCX, RCX, i as i32); } self.a.rm(0x3b, RCX, RDI, y.len); self.a.jcc(JAE, long);
        self.a.shl(RCX, 4); self.a.rm(0x03, RCX, RDI, y.ptr); self.a.load(RAX, RCX, 0); self.a.load(RDX, RCX, 8); self.count(); self.a.jmp(end);
        self.a.bind(long); self.a.lea(RDI, RSP, slot(k)); self.a.imm(RSI, i as i64); self.a.call(f!(h_nth, (&Value, usize))); self.a.bind(end);
    }
    fn at(&mut self, k: usize) { self.a.load(RAX, RSP, slot(k)); self.a.load(RDX, RSP, slot(k) + 8); }
    fn block_loop(&mut self, n: &Node, c: &Call, void: bool) { let BlockArg::Code(b) = &c.blk else { unreachable!() }; let kind = match c.site.key.get().0 as usize { crate::interp::k::ARR => LIST, crate::interp::k::HASH | crate::interp::k::MAP => PAIRS, crate::interp::k::SET => ITEMS, _ => STEP }; self.iterate(b, c.name.0, kind, void, Some((n, c))) }
    /// `call`: the whole call. Without it the code goes on with an iterator that the interpreter has started, `Interp::rest`
    /// holds its receiver and position. Then the result is only what this part has found.
    fn iterate(&mut self, b: &Rc<Code>, name: u32, kind: u8, void: bool, call: Option<(&Node, &Call)>) {
        self.native += 2; let y = self.y; let endless = name == s::loop_; let rest = call.is_none(); let list = kind == LIST; let table = kind == PAIRS || kind == ITEMS;
        let want = !matches!(name, s::each | s::times | s::each_with_index | s::loop_); let given = b.params.plain.unwrap();
        // `out`: the result is a list, `keep`: the entry itself is needed after the block, `index`: the position counts from the start
        let keep = matches!(name, s::select | s::filter | s::reject | s::find | s::detect); let out = matches!(name, s::map | s::collect | s::select | s::filter | s::reject | s::filter_map); let sum = name == s::sum; let index = matches!(name, s::each_with_index | s::find_index);
        let (long, top, next, body, finish, brk, close, done) = (self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label());
        // slots: receiver, index, end, result so far, outer r12, variables of the block, value on the way out, entry, start
        match call { Some((_, c)) => match &c.recv { Some(r) => self.expr(r), None => self.nil() }, None => { self.a.load(RAX, RBX, Interp::REST as i32); self.a.load(RDX, RBX, Interp::REST as i32 + 8); self.count(); } }
        let l = self.push(); let start = self.live;
        let (i, e, o, s_, v) = (l + 1, l + 2, l + 3, l + 4, l + 5); let (x, z, far) = (l + 6, l + 7, l + 8); let r = l + 11; self.max = self.max.max(r + 1);
        if let Some((_, c)) = call { self.a.cmp_mem32(RBX, Interp::VER as i32, c.site.key.get().1); self.a.jcc(JNE, long); }
        let int = |j: &mut Jit, k: usize, x: i64| { j.a.imm(RAX, INT as i64); j.a.store(RSP, slot(k), RAX); j.a.imm(RAX, x); j.a.store(RSP, slot(k) + 8, RAX); };
        if rest { for (k, at) in [(i, 2), (e, 3)] { int(self, k, 0); self.a.load(RAX, RBX, Interp::REST as i32 + at * 8); self.a.store(RSP, slot(k) + 8, RAX); } }
        else if endless { let key = call.unwrap().1.site.key.get().0; self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, key as i64); self.a.call(f!(h_same, (&Interp, &Rc<Frame>, u64))); self.a.cmp_imm(RAX, 1); self.a.jcc(JNE, long); int(self, i, 0); int(self, e, 0); }
        else if name == s::times { self.a.cmp_mem(RSP, slot(l), INT); self.a.jcc(JNE, long); int(self, i, 0); int(self, e, 0); self.a.load(RAX, RSP, slot(l) + 8); self.a.store(RSP, slot(e) + 8, RAX); }
        else if list { self.a.cmp_mem(RSP, slot(l), y.arr); self.a.jcc(JNE, long); int(self, i, 0); int(self, e, 0); }
        else if table { self.a.cmp_mem(RSP, slot(l), if kind == PAIRS { y.hash } else { y.set }); self.a.jcc(JNE, long); let key = call.unwrap().1.site.key.get().0; self.a.mov(RDI, RBX); self.a.lea(RSI, RSP, slot(l)); self.a.imm(RDX, key as i64); self.a.call(f!(h_is, (&Interp, &Value, u64))); self.a.cmp_imm(RAX, 1); self.a.jcc(JNE, long); int(self, i, 0); int(self, e, 0); }
        else { self.a.lea(RDI, RSP, slot(l)); self.a.lea(RSI, RSP, slot(i)); self.a.call(f!(h_range, (&Value, *mut Value))); self.a.cmp_imm(RAX, 1); self.a.jcc(JNE, long); }
        if out { self.a.lea(RDI, RSP, slot(o)); self.a.imm(RSI, 0); self.a.call(f!(h_list, (*const Value, usize))); self.a.store(RSP, slot(o), RAX); self.a.store(RSP, slot(o) + 8, RDX); } else { int(self, o, 0); }
        int(self, s_, 0); self.a.store(RSP, slot(s_) + 8, R12); int(self, v, 0); int(self, x, 0);
        self.a.imm(RDI, &**b as *const Code as i64); self.a.mov(RSI, R12); self.a.call(f!(h_env, (&Code, &Rc<Env>))); self.a.store(RSP, slot(v) + 8, RAX);
        self.a.lea(R12, RSP, slot(v) + 8); self.levels(); self.live = r;
        // the way to variables of blocks further out is only taken once per loop, behind the code it is known which ones are needed
        let (look, seen) = (self.a.label(), self.a.label()); self.a.jmp(look); self.a.bind(seen); self.outer.push((far, 0));
        // positions count from 0, also for a range
        let first = index && !list; if first { if rest { self.a.load(RAX, RBX, Interp::REST as i32 + 32); } else { self.a.load(RAX, RSP, slot(i) + 8); } self.a.store(RSP, slot(z) + 8, RAX); } self.a.imm(RAX, INT as i64); self.a.store(RSP, slot(z), RAX);
        self.a.bind(top);
        // is there another entry?
        if endless || table {} else if list { self.a.load(RCX, RSP, slot(l) + 8); self.a.load(RDX, RSP, slot(i) + 8); self.a.rm(0x03, RDX, RCX, y.head); self.a.rm(0x3b, RDX, RCX, y.len); self.a.jcc(JAE, finish); } else { self.a.load(RDX, RSP, slot(i) + 8); self.a.rm(0x3b, RDX, RSP, slot(e) + 8); self.a.jcc(JGE, finish); }
        // variables: fresh ones if a block kept the last ones, otherwise back to nil
        let (kept, ready) = (self.a.label(), self.a.label());
        self.a.load(RAX, R12, 0); self.a.cmp_mem(RAX, 0, 1); self.a.jcc(JNE, kept);
        if b.nslots > given {
            // plain values are overwritten, the first one with a reference counter makes a call for all that are left
            let (long, end) = (self.a.label(), self.a.label()); let short = b.nslots - given <= 8;
            if short { self.a.imm(RCX, 0); for k in given..b.nslots { let o = k as i32 * 16; let (some, plain) = (self.a.label(), self.a.label()); self.a.cmp_mem(R14, o, PLAIN); self.a.jcc(JBE, plain); self.a.load(RDI, R14, o + 8); self.a.cmp_mem(RDI, 0, 1); self.a.jcc(JBE, long); self.a.rm(0xff, 1, RDI, 0); self.a.bind(some); self.a.bind(plain); self.a.store(R14, o, RCX); } self.a.jmp(end); }
            self.a.bind(long); self.a.mov(RDI, R12); self.a.imm(RSI, given as i64); self.a.call(h_env_clear as extern "C" fn(&Rc<Env>, usize) as usize); self.a.bind(end);
        }
        self.a.jmp(ready); self.a.bind(kept); self.a.imm(RDI, &**b as *const Code as i64); self.a.mov(RSI, R12); self.a.call(h_env_new as extern "C" fn(&Code, &mut Rc<Env>) as usize); self.levels(); self.a.bind(ready);
        if name == s::each_with_index { self.a.load(RDX, RSP, slot(i) + 8); if first { self.a.rm(0x2b, RDX, RSP, slot(z) + 8); } self.a.imm(RAX, INT as i64); self.set(0, 1, false); }
        if table { self.a.lea(RDI, RSP, slot(l)); self.a.lea(RSI, RSP, slot(i)); self.a.mov(RDX, R12); self.a.call(f!(h_next, (&Value, &mut Value, &Rc<Env>))); self.a.cmp_imm(RAX, 1); self.a.jcc(JNE, finish); }
        else if given > 0 || keep {
            if list { self.a.load(RCX, RSP, slot(l) + 8); self.a.load(R8, RSP, slot(i) + 8); self.a.rm(0x03, R8, RCX, y.head); self.a.shl(R8, 4); self.a.rm(0x03, R8, RCX, y.ptr); self.a.load(RAX, R8, 0); self.a.load(RDX, R8, 8); } else { self.a.load(RDX, RSP, slot(i) + 8); self.a.imm(RAX, INT as i64); }
            if keep { self.count(); self.a.store(RSP, slot(r), RAX); self.a.store(RSP, slot(r) + 8, RDX); self.drop_keep(x); self.at(r); self.a.store(RSP, slot(x), RAX); self.a.store(RSP, slot(x) + 8, RDX); }
            if name == s::each_with_index || given == 1 { if list { self.count(); } self.set(0, 0, false); }
            else if given > 1 {
                // `|a, b|` takes a list apart. The list itself stays where it is meanwhile.
                self.a.store(RSP, slot(r), RAX); self.a.store(RSP, slot(r) + 8, RDX); for k in 0..given { self.nth(r, k); self.set(0, k as u16, false); }
            }
        }
        self.a.bind(body);
        self.errs.push(HashMap::new()); self.blocks.push(Block { next, brk, live: self.live, want, rest });
        if want { self.expr(&b.body); } else { self.stmt(&b.body); }
        self.blocks.pop(); let l_ = self.errs.pop().unwrap();
        self.a.bind(next); let fail = self.a.label();
        let push = |j: &mut Jit| { j.a.mov(RSI, RAX); j.a.lea(RDI, RSP, slot(o)); j.a.call(h_push as extern "C" fn(&Value, u64, u64) as usize); };
        if matches!(name, s::map | s::collect) { push(self); }
        else if name == s::filter_map { let (no, yes) = (self.a.label(), self.a.label()); self.a.cmp_imm(RAX, BOOL); self.a.jcc(JA, yes); self.a.jcc(JNE, no); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JE, no); self.a.bind(yes); push(self); self.a.bind(no); }
        else if sum {
            let (long, end) = (self.a.label(), self.a.label()); self.a.cmp_imm(RAX, INT); self.a.jcc(JNE, long); self.a.cmp_mem(RSP, slot(o), INT); self.a.jcc(JNE, long);
            self.a.load(RCX, RSP, slot(o) + 8); self.a.rr(&[0x01], RDX, RCX); self.a.jcc(JO, long); self.a.store(RSP, slot(o) + 8, RCX); self.a.jmp(end);
            self.a.bind(long); self.a.mov(RCX, RDX); self.a.mov(RDX, RAX); self.a.lea(RSI, RSP, slot(o)); self.a.mov(RDI, RBX); self.a.call(f!(h_add, (&Interp, &mut Value, u64, u64))); self.a.cmp_imm(RAX, self.err); self.a.jcc(JE, fail); self.a.bind(end);
        }
        else if want {
            let (no, more) = (self.a.label(), self.a.label()); self.jump(false, no);
            let answer = |j: &mut Jit, x: i64| { j.a.imm(RAX, BOOL as i64); j.a.imm(RDX, x); j.a.jmp(brk); };
            match name {
                s::any_q => answer(self, 1), s::none_q => answer(self, 0), s::count => self.a.rm(0xff, 0, RSP, slot(o) + 8), s::select | s::filter => { self.at(x); self.count(); push(self); }
                s::find | s::detect => { self.at(x); self.count(); self.a.jmp(brk); } s::find_index => { self.a.load(RDX, RSP, slot(i) + 8); if first { self.a.rm(0x2b, RDX, RSP, slot(z) + 8); } self.a.imm(RAX, INT as i64); self.a.jmp(brk); } _ => {}
            } self.a.jmp(more);
            self.a.bind(no); if name == s::all_q { answer(self, 0); } if name == s::reject { self.at(x); self.count(); push(self); } self.a.bind(more);
        }
        self.a.rm(0xff, 0, RSP, slot(i) + 8); self.a.jmp(top);
        // left through the interpreter
        let caught = self.a.label(); self.unwind(l_, self.live, caught); self.a.bind(caught);
        self.a.mov(RDI, RAX); self.a.mov(RSI, RDX); self.a.lea(RDX, RSP, slot(r)); self.a.call(if rest { f!(h_left_rest, (u64, u64, *mut Two)) } else if endless { f!(h_left_loop, (u64, u64, *mut Two)) } else { f!(h_left, (u64, u64, *mut Two)) });
        let again = self.a.label(); self.a.cmp_imm(RAX, 1); self.a.jcc(JE, again); self.a.cmp_imm(RAX, 3); self.a.jcc(JE, body); self.a.jmp(close);
        self.a.bind(again); self.at(r); if !want { let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); } self.a.jmp(next);
        // the end: the result waits while everything else is given back
        self.a.bind(finish);
        match name {
            s::any_q => { self.a.imm(RAX, BOOL as i64); self.a.imm(RDX, 0); } s::all_q | s::none_q => { self.a.imm(RAX, BOOL as i64); self.a.imm(RDX, 1); } s::find | s::detect | s::find_index => self.nil(), s::count => self.at(o),
            _ if out || sum => { self.at(o); self.count(); } _ if void || rest || endless => self.nil(), _ => { self.at(l); self.count(); }
        }
        self.a.bind(brk); self.a.bind(fail); self.a.store(RSP, slot(r), RAX); self.a.store(RSP, slot(r) + 8, RDX);
        self.a.bind(close); self.a.lea(RDI, RSP, slot(v) + 8); self.a.call(h_env_drop as extern "C" fn(*mut Rc<Env>) as usize); self.a.load(R12, RSP, slot(s_) + 8); self.levels();
        self.at(r); if keep { self.drop_keep(x); } if out || sum { self.drop_keep(o); }
        self.live = start; self.a.jmp(done);
        self.a.bind(look); let (_, used) = self.outer.pop().unwrap();
        if used != 0 {
            self.a.load(RSI, R12, 0); let most = 7 - used.leading_zeros() as i32;
            for d in 1..=most { self.a.load(RSI, RSI, 16 + Env::PARENT); if used & 1 << d != 0 { self.a.load(RAX, RSI, 16 + Env::PTR); self.a.store(RSP, slot(far) + (d - 2) * 8, RAX); } }
        }
        self.a.jmp(seen);
        // another kind of receiver: a normal call
        if let Some((n, c)) = call { self.a.bind(long); if c.recv.is_some() { self.a.lea(RCX, RSP, slot(l)); } else { self.a.imm(RCX, 0); } self.a.imm(R8, 8); self.a.mov(R9, R12); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R13);
            self.a.call(f!(h_call, (&Interp, &Node, &Rc<Frame>, Option<&Value>, *mut Value, &Rc<Env>))); }
        self.a.bind(done); self.release(&[Arg::Slot(l)]); self.check();
        if void { let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); }
    }
    /// Prepares `l[k] op= x`: list and key wait, the current value is in rax and rdx.
    fn entry(&mut self, n: &Node, b: &(Node, Node)) -> (Arg, usize) {
        self.native += 1; let N::IdxAsgn(t) = &b.0.k else { unreachable!() }; let l = self.arg(&t.0, pure_(&t.1[0]) && pure_(&b.1)); self.expr(&t.1[0]); let k = self.push();
        self.addr(RDX, &l); self.a.lea(RCX, RSP, slot(k)); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_entry, (&Interp, &Node, &Value, &Value))); self.check(); (l, k)
    }
    /// Writes rax and rdx to `l[k]`.
    fn back(&mut self, n: &Node, l: Arg, k: usize) {
        self.live -= 1; self.put(n, &l, k); if let Arg::Slot(_) = l { self.release(&[l]); } self.check();
    }
    /// Jumps to `to` if the condition is `want`, otherwise goes on behind it.
    fn cond(&mut self, n: &Node, want: bool, to: L) {
        if matches!(&n.k, N::Bin(Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne, ..) | N::And(_) | N::Or(_) | N::Call(_)) { if let Some(bail) = self.quick(|j, c| j.is(n, want, to, c)) { self.behind(bail, |j| j.cond(n, want, to)); return; } }
        match &n.k {
            N::True | N::False => if matches!(n.k, N::True) == want { self.a.jmp(to); },
            N::Not(e) => self.cond(e, !want, to),
            N::And(b) if !want => { self.cond(&b.0, false, to); self.cond(&b.1, false, to); }
            N::Or(b) if want => { self.cond(&b.0, true, to); self.cond(&b.1, true, to); }
            N::And(b) => { let l = self.a.label(); self.cond(&b.0, false, l); self.cond(&b.1, true, to); self.a.bind(l); }
            N::Or(b) => { let l = self.a.label(); self.cond(&b.0, true, l); self.cond(&b.1, false, to); self.a.bind(l); }
            N::Bin(op @ (Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne), b, _) if !matches!(b.1.k, N::Str(..)) => {
                let (long, end) = (self.a.label(), self.a.label()); self.sides(n, None, long);
                self.a.rr(&[0x39], RCX, RDX); let c = cc(*op); self.a.jcc(if want { c } else { c ^ 1 }, to); self.a.jmp(end);
                self.a.bind(long); let done = self.a.label(); self.same_object(n, done); self.long(n); self.a.bind(done); self.jump(want, to); self.a.bind(end);
            }
            // an entry of a list and a short text
            N::Bin(op @ (Op::Eq | Op::Ne), b, _) if !self.slow && matches!((&b.0.k, &b.1.k), (N::Idx(..), N::Str(t, _)) if t.len() <= crate::text::FIT) && {
                let N::Idx(i, _) = &b.0.k else { unreachable!() }; let end = self.a.label(); let hit = want == (*op == Op::Eq); let (yes, no) = if hit { (to, end) } else { (end, to) };
                let bail = self.quick(|j, c| { j.unchanged(c); j.deep(i, c)?; if j.same_text(n, R8, 0, yes, no, c.bail) { Some(()) } else { None } });
                if let Some(bail) = bail { self.behind(bail, |j| j.cond(n, want, to)); } self.a.bind(end); bail.is_some()
            } => {}
            // a variable and a short text: straight to the answer
            N::Bin(op @ (Op::Eq | Op::Ne), b, _) if matches!((&b.0.k, &b.1.k), (N::LVar(..), N::Str(t, _)) if t.len() <= crate::text::FIT) => {
                self.native += 1; let l = self.arg(&b.0, true); let (slow, end) = (self.a.label(), self.a.label()); let hit = want == (*op == Op::Eq); let (yes, no) = if hit { (to, end) } else { (end, to) };
                self.eq_str(n, &l, yes, no, slow); self.a.bind(slow); self.addr(RDX, &l); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_eq_str, (&Interp, &Node, &Value))); self.check(); self.jump(want, to); self.a.bind(end);
            }
            N::LVar(d, i) => { let (r, o) = self.var(*d, *i); self.a.load(RAX, r, o); self.a.load(RDX, r, o + 8); self.jump_plain(want, to); }
            _ => { self.expr(n); self.jump(want, to); }
        }
    }
    /// Jumps depending on the value in rax and rdx and gives it back.
    fn jump(&mut self, want: bool, to: L) {
        let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.imm(RAX, INT as i64); self.a.bind(l); self.jump_plain(want, to);
    }
    fn jump_plain(&mut self, want: bool, to: L) {
        let end = self.a.label(); self.a.cmp_imm(RAX, BOOL);
        if want { self.a.jcc(JA, to); self.a.jcc(JNE, end); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JNE, to); } else { self.a.jcc(JA, end); self.a.jcc(JNE, to); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JE, to); }
        self.a.bind(end);
    }
    /// Both sides of an operator as integers in rdx and rcx. If one is something else, both wait for `long`: the left one in
    /// the next slot, the right one in rax and rdx.
    fn sides(&mut self, n: &Node, own: Option<(u16, u16)>, long: L) {
        self.native += 1; let (l, r) = match &n.k { N::Bin(_, b, _) => (Some(&b.0), &b.1), N::OpAsgn(b, _) => (None, &b.1), _ => unreachable!() };
        match (l, own) { (Some(l), _) => self.expr(l), (_, Some((u16::MAX, _))) => {} (_, Some((d, i))) => { let (r, o) = self.var(d, i); self.a.load(RAX, r, o); self.a.load(RDX, r, o + 8); self.count(); } _ => unreachable!() }
        match &r.k {
            N::Lit(Int(i)) => { let ok = self.a.label(); self.a.cmp_imm(RAX, INT); self.a.jcc(JE, ok); self.push(); self.live -= 1; self.a.imm(RAX, INT as i64); self.a.imm(RDX, *i); self.a.jmp(long); self.a.bind(ok); self.a.imm(RCX, *i); }
            N::LVar(d, i) => {
                let (no, ok) = (self.a.label(), self.a.label()); self.a.cmp_imm(RAX, INT); self.a.jcc(JNE, no); let (b, o) = self.var(*d, *i); self.a.cmp_mem(b, o, INT); self.a.jcc(JNE, no); self.a.load(RCX, b, o + 8); self.a.jmp(ok);
                self.a.bind(no); self.push(); self.live -= 1; let (b, o) = self.var(*d, *i); self.a.load(RAX, b, o); self.a.load(RDX, b, o + 8); self.count(); self.a.jmp(long); self.a.bind(ok);
            }
            _ => { let k = self.push(); self.expr(r); self.live -= 1; self.a.cmp_imm(RAX, INT); self.a.jcc(JNE, long); self.a.cmp_mem(RSP, slot(k), INT); self.a.jcc(JNE, long); self.a.mov(RCX, RDX); self.a.load(RDX, RSP, slot(k) + 8); }
        }
    }
    /// `==` and `!=` for two objects of a class that does not define it and that is no struct: the same object or not. The answer is a truth value
    /// in rax and rdx, then it goes to `done`. Both sides are where `sides` left them.
    fn same_object(&mut self, n: &Node, done: L) {
        let N::Bin(op @ (Op::Eq | Op::Ne), _, site) = &n.k else { return }; let it = unsafe { &*self.it }; let (class, ver) = site.key.get(); let y = self.y; let k = self.live;
        if ver != it.ver.get() || !site.core.get() || class < it.core.len() as u32 || class & crate::interp::SINGLETON != 0 { return; }
        let no = self.a.label(); self.a.cmp_imm(RAX, y.obj); self.a.jcc(JNE, no); self.a.cmp_mem(RSP, slot(k), y.obj); self.a.jcc(JNE, no); self.a.cmp_mem32(RBX, Interp::VER as i32, ver); self.a.jcc(JNE, no); self.a.cmp_mem8(RBX, Interp::REDEF as i32, 0); self.a.jcc(JNE, no);
        self.a.load(RDI, RSP, slot(k) + 8); self.a.load(RCX, RDI, y.class); self.a.cmp_mem32(RCX, y.id, class); self.a.jcc(JNE, no); self.a.cmp_mem(RCX, y.plain, 1); self.a.jcc(JNE, no);
        // the variables hold both, so none of the two is the last reference
        self.a.cmp_mem(RDI, 0, 2); self.a.jcc(JL, no); self.a.cmp_mem(RDX, 0, 2); self.a.jcc(JL, no); self.a.rm(0xff, 1, RDI, 0); self.a.rm(0xff, 1, RDX, 0);
        self.a.rr(&[0x39], RDI, RDX); self.a.b.extend([0x0f, if *op == Op::Eq { 0x94 } else { 0x95 }, 0xc2, 0x0f, 0xb6, 0xd2]); self.a.imm(RAX, BOOL as i64); self.a.jmp(done); self.a.bind(no); // sete dl, movzx edx, dl
    }
    /// The general way for an operator, see `sides`.
    fn long(&mut self, n: &Node) { let k = self.live; self.max = self.max.max(k + 1); self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.lea(RDX, RSP, slot(k)); self.a.call(f!(h_bin, (&Interp, &Node, *mut Value, u64, u64))); self.check(); }
    fn bin(&mut self, n: &Node, own: Option<(u16, u16)>) {
        let op = match &n.k { N::Bin(op, ..) => *op, N::OpAsgn(_, op) => op_of(*op).unwrap(), _ => unreachable!() };
        let (long, back, end) = (self.a.label(), self.a.label(), self.a.label()); self.sides(n, own, long);
        // rsi keeps the left side, in case the result does not fit
        match op {
            Op::Add | Op::Sub => { self.a.mov(RSI, RDX); self.a.rr(&[if op == Op::Add { 0x01 } else { 0x29 }], RCX, RDX); self.a.jcc(JO, back); }
            Op::Mul => { self.a.mov(RSI, RDX); self.a.rr(&[0x0f, 0xaf], RDX, RCX); self.a.jcc(JO, back); }
            Op::And => self.a.rr(&[0x21], RCX, RDX), Op::Or => self.a.rr(&[0x09], RCX, RDX), Op::Xor => self.a.rr(&[0x31], RCX, RDX),
            Op::Div | Op::Mod => {
                self.a.mov(RSI, RDX); self.a.cmp_imm(RCX, 0); self.a.jcc(JLE, back); self.divide(op);
            }
            Op::Shl | Op::Shr => { self.a.mov(RSI, RDX); self.a.jmp(back); }
            _ => { self.a.rr(&[0x39], RCX, RDX); self.a.b.extend([0x0f, cc(op) + 0x10, 0xc2, 0x0f, 0xb6, 0xd2]); self.a.imm(RAX, BOOL as i64); self.a.jmp(end); } // setcc dl, movzx edx, dl
        }
        self.a.imm(RAX, INT as i64); self.a.jmp(end);
        self.a.bind(back); let k = self.live; self.max = self.max.max(k + 1); self.a.imm(RAX, INT as i64); self.a.store(RSP, slot(k), RAX); self.a.store(RSP, slot(k) + 8, RSI); self.a.mov(RDX, RCX);
        self.a.bind(long); self.same_object(n, end); self.long(n); self.a.bind(end);
    }
}
fn cc(op: Op) -> u8 { match op { Op::Lt => JL, Op::Gt => JG, Op::Le => JLE, Op::Ge => JGE, Op::Eq => JE, _ => JNE } }
