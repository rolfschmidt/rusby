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
pub struct Unit { runs: Cell<u32>, code: Cell<usize> }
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
    pub fn soon(&self, it: &Interp) -> bool { if self.code.get() != 0 { return false; } let r = self.runs.get() + 1; self.runs.set(r); r + 1 >= it.jit.get() }
    /// The machine code, if there is some. Counts the call and compiles when it is time.
    #[inline(always)] pub fn get(&self, it: &Interp, n: &Node, kind: Kind, void: bool, me: &Value) -> Option<Fun> {
        let c = self.code.get(); if c > 1 { return Some(unsafe { std::mem::transmute::<usize, Fun>(c) }); }
        if c == 1 { return None; }
        let r = self.runs.get() + 1; self.runs.set(r); if r < it.jit.get() { return None; }
        self.build(it, n, kind, void, me)
    }
    #[inline(never)] fn build(&self, it: &Interp, n: &Node, kind: Kind, void: bool, me: &Value) -> Option<Fun> {
        self.code.set(1); if it.redef.get() { return None; }
        note(me);
        let c = compile(it, n, kind, void, me)?; self.code.set(c); Some(unsafe { std::mem::transmute::<usize, Fun>(c) })
    }
}

/// Machine code for the rest of an iterator that already runs: a loop that is only started once gets fast in the middle.
/// It belongs to one name, one kind of receiver and one state of all methods.
#[derive(Default)]
pub struct Rest { code: Cell<usize>, key: Cell<(u32, u32, bool)>, tries: Cell<u8> }
impl Rest {
    pub fn ready(&self, it: &Interp, name: Id, list: bool) -> bool { self.code.get() != 0 && self.key.get() == (name.0, it.ver.get(), list) }
    pub fn get(&self, it: &Interp, b: &Rc<Code>, name: Id, list: bool, me: &Value) -> Option<Fun> {
        if !self.ready(it, name, list) {
            if self.tries.get() > 3 || it.redef.get() || b.nslots > 24 || !match name.0 { s::each_with_index => b.params.plain == Some(2), s::loop_ => b.params.plain == Some(0), _ => matches!(b.params.plain, Some(0 | 1)) } { return None; }
            self.tries.set(self.tries.get() + 1); note(me);
            self.code.set(assemble(it, Kind::Loop, false, me, |j| j.iterate(b, name.0, list, false, None))?); self.key.set((name.0, it.ver.get(), list));
        }
        Some(unsafe { std::mem::transmute::<usize, Fun>(self.code.get()) })
    }
}
/// Remembers how the kind of an object looks like, see `lay`.
fn note(me: &Value) { if let Obj(_) = me { OBJ.set(unsafe { *(me as *const Value as *const u64) } as i32); } }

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
    let (l, r) = unsafe { (l.read(), val(t, p)) }; let dummy; let (op, site) = match &n.k { N::Bin(op, _, s) => (*op, s), N::OpAsgn(_, op) => { dummy = Site::default(); (op_of(*op).unwrap(), &dummy) } _ => unreachable!() };
    if let (Int(x), Int(y)) = (&l, &r) { if let Some(v) = Interp::int_op(op, *x, *y) { return two(Ok(v)); } }
    it.mark(n); two(it.bin(op, l, r, site))
}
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
extern "C" fn h_put(it: &Interp, n: &Node, l: &Value, k: *mut Value, t: u64, p: u64) -> Two { let (k, v) = unsafe { (k.read(), val(t, p)) }; it.mark(n); let l = l.clone(); two(it.put(&l, k, v).map(|_| Nil)) }
extern "C" fn h_hot(it: &Interp, n: &Node, env: &Rc<Env>, fr: &Rc<Frame>, l: &Value, a: Option<&Value>) -> Two { let N::Call(c) = &n.k else { unreachable!() }; let r = it.hot_vals(c, n.line, env, fr, l, a); if r.is_err() { it.mark_err(n, &r); } two(r) }
/// A method call, receiver and arguments are ready.
extern "C" fn h_call(it: &Interp, n: &Node, fr: &Rc<Frame>, l: Option<&Value>, a: *mut Value, env: &Rc<Env>) -> Two { let N::Call(c) = &n.k else { unreachable!() }; let r = it.call_vals(c, n.line, env, fr, l.unwrap_or(&fr.self_), unsafe { std::slice::from_raw_parts_mut(a, c.args.len()) }); if r.is_err() { it.mark_err(n, &r); } two(r) }
/// `"a#{b}c"`, takes over the values.
extern "C" fn h_text(it: &Interp, n: &Node, a: *mut Value) -> Two {
    let N::DStr(l) = &n.k else { unreachable!() }; let mut o = String::with_capacity(24); let mut i = 0; let mut r = Ok(());
    for x in l { if let N::Str(t, _) = &x.k { o.push_str(t); } else { let v = unsafe { a.add(i).read() }; i += 1; if r.is_ok() { r = it.to_s_into(&v, &mut o); } v.discard(); } }
    two(r.map(|_| Value::string(o)))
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
#[derive(Clone, Copy)] struct Lay { ptr: i32, len: i32, head: i32, iv_ptr: i32, iv_len: i32, class: i32, id: i32, val: i32, size: i32, arr: i32, obj: i32, vec: i32, x: i32, y: i32 }
fn lay() -> Lay {
    thread_local! { static L: std::cell::OnceCell<Lay> = const { std::cell::OnceCell::new() }; }
    L.with(|l| *l.get_or_init(|| {
        // position of pointer and length in a Vec
        let mut v: Vec<Value> = Vec::with_capacity(7); v.extend([Nil, Nil, Nil]); let w: [usize; 3] = unsafe { std::ptr::read(&v as *const _ as *const _) };
        let at = |x: usize| w.iter().position(|y| *y == x).unwrap() * 8; let (p, n) = (at(v.as_ptr() as usize), at(3));
        let kind = |v: &Value| unsafe { *(v as *const Value as *const u64) } as i32; let start = |v: &Value| unsafe { *(v as *const Value as *const usize).add(1) };
        let a = Value::arr(vec![Nil]); let Arr(r) = &a else { unreachable!() }; let list = r.as_ptr() as usize - start(&a);
        let c = Value::vec2(Num::I(1), Num::I(2)); let Vec2(q) = &c else { unreachable!() }; let base = start(&c);
        let cell: RefCell<Vec<(Id, Value)>> = RefCell::new(vec![]); let inner = cell.as_ptr() as usize - &cell as *const _ as usize; let iv = 16 + ObjT::IV + inner;
        let obj = OBJ.get();
        Lay { ptr: (list + List::VEC + p) as i32, len: (list + List::VEC + n) as i32, head: (list + List::HEAD) as i32, iv_ptr: (iv + p) as i32, iv_len: (iv + n) as i32, class: (16 + ObjT::CLASS) as i32, id: (16 + ClassT::ID) as i32,
            val: std::mem::offset_of!((Id, Value), 1) as i32, size: std::mem::size_of::<(Id, Value)>() as i32, arr: kind(&a), obj, vec: kind(&c), x: (&q.x as *const _ as usize - base) as i32, y: (&q.y as *const _ as usize - base) as i32 }
    }))
}
thread_local! { static OBJ: Cell<i32> = const { Cell::new(-1) }; }

// ---- compiler
const NIL: i32 = 0; const BOOL: i32 = 1; const INT: i32 = 2; const PLAIN: i32 = 4; // kinds up to here have no reference counter
struct Loop { next: L, brk: L, live: usize }
/// A block inside of the code. `want`: its value is needed.
struct Block { next: L, brk: L, live: usize, want: bool, /// `break` is not for this code
    rest: bool }
/// The receiver of a known call: an object of this class, or exactly this class.
enum Me { Class(u32), Is(usize) }
struct Jit { a: Asm, live: usize, max: usize, native: usize, errs: Vec<HashMap<usize, L>>, loops: Vec<Loop>, blocks: Vec<Block>, exit: L, kind: Kind, void: bool, err: i32, y: Lay, it: *const Interp, me: Option<Rc<ObjT>>, /// pointer and number of the class if the code belongs to a method of a class itself
    owner: Option<(usize, u32)> }
enum Arg { Slot(usize), Var(u16, u16), Fix(P) }

fn compile(it: &Interp, n: &Node, kind: Kind, void: bool, me: &Value) -> Option<usize> { assemble(it, kind, void, me, |j| if void { j.stmt(n); j.nil(); } else { j.expr(n); }) }
fn assemble(it: &Interp, kind: Kind, void: bool, me: &Value, body: impl FnOnce(&mut Jit)) -> Option<usize> {
    let err = { let t = two(Err(Box::new(Ctrl::Redo))); let k = t.0; drop(res(t)); k as i32 };
    let mut a = Asm::default(); let exit = a.label();
    let mut j = Jit { a, live: 0, max: 0, native: 0, errs: vec![HashMap::new()], loops: vec![], blocks: vec![], exit, kind, void, err, y: lay(), it, me: if let Obj(o) = me { Some(o.clone()) } else { None }, owner: if let Class(c) = me { Some((unsafe { *(me as *const Value as *const usize).add(1) }, c.id)) } else { None } };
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
    /// Drops the value in a slot, rax and rdx survive.
    fn drop_keep(&mut self, k: usize) { let l = self.a.label(); self.a.cmp_mem(RSP, slot(k), PLAIN); self.a.jcc(JBE, l); self.a.mov(RSI, RAX); self.a.lea(RDI, RSP, slot(k)); self.a.call(h_drop_keep as extern "C" fn(*mut Value, u64, u64) -> Two as usize); self.a.bind(l); }
    fn push(&mut self) -> usize { let k = self.live; self.a.store(RSP, slot(k), RAX); self.a.store(RSP, slot(k) + 8, RDX); self.live += 1; self.max = self.max.max(self.live); k }
    /// Register and offset of a variable. Uses rsi for the outer levels.
    fn var(&mut self, d: u16, i: u16) -> (R, i32) {
        let o = i as i32 * 16;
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
    fn expr(&mut self, n: &Node) {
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
            N::Bin(op, b, _) if !matches!(op, Op::Shl | Op::Shr) && !matches!(b.1.k, N::Str(..)) => self.bin(n, None),
            N::Bin(Op::Eq | Op::Ne, b, _) => {
                self.native += 1; let l = self.arg(&b.0, true); self.addr(RDX, &l); self.a.mov(RDI, RBX); self.node(RSI, n);
                self.a.call(f!(h_eq_str, (&Interp, &Node, &Value))); self.release(&[l]); self.check();
            }
            N::MinMax(_, b, _) => { self.native += 1; self.expr(&b.0); let k = self.push(); self.expr(&b.1); self.live -= 1; self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.lea(RDX, RSP, slot(k)); self.a.call(f!(h_minmax, (&Interp, &Node, *mut Value, u64, u64))); self.check(); }
            N::IVar(s) => self.ivar(*s),
            N::OrAsgn(b) if matches!(b.0.k, N::IAsgn(..)) => {
                let N::IAsgn(s, _) = b.0.k else { unreachable!() }; let (go, end) = (self.a.label(), self.a.label()); self.ivar(s);
                self.a.cmp_imm(RAX, BOOL); self.a.jcc(JA, end); self.a.jcc(JNE, go); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JNE, end); self.a.bind(go);
                self.expr(&b.1); self.count(); let k = self.push(); self.iset(s); self.live -= 1; self.a.load(RAX, RSP, slot(k)); self.a.load(RDX, RSP, slot(k) + 8); self.a.bind(end);
            }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(b.0.k, N::LAsgn(..)) => { let N::LAsgn(d, i, _) = b.0.k else { unreachable!() }; self.bin(n, Some((d, i))); self.count(); self.set(d, i, true); }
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
                let (long, end) = (self.a.label(), self.a.label()); if x.is_none() { self.inline(c, R8, long); self.a.jmp(end); } self.a.bind(long);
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
            N::Case(Some(v), whens, els) if whens.iter().all(|w| w.0.iter().all(|p| matches!(p.k, N::Lit(_) | N::Str(..)))) => self.case(v, whens, |j, n| j.expr(n), els),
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
    fn when(&mut self, p: &Node, k: usize, hit: L) { let (N::Lit(v) | N::Str(_, v)) = &p.k else { unreachable!() }; self.a.mov(RDI, RBX); self.a.imm(RSI, v as P as i64); self.a.lea(RDX, RSP, slot(k)); self.a.call(f!(h_when, (&Interp, &Value, &Value))); self.check(); self.a.b.extend([0x84, 0xd2]); self.a.jcc(JNE, hit); }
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
    fn free(&mut self) { self.a.mov(RDI, RAX); self.a.mov(RSI, RDX); self.a.call(h_drop as extern "C" fn(u64, u64) as usize); }
    /// Stores rax and rdx in a variable. With `keep` they are still there afterwards.
    fn set(&mut self, d: u16, i: u16, keep: bool) {
        self.native += 1; let (r, o) = self.var(d, i); let (long, end) = (self.a.label(), self.a.label());
        self.a.cmp_mem(r, o, PLAIN); self.a.jcc(JA, long); self.a.store(r, o, RAX); self.a.store(r, o + 8, RDX); self.a.jmp(end);
        self.a.bind(long); let k = self.live; if keep { self.max = self.max.max(k + 1); self.a.store(RSP, slot(k), RAX); self.a.store(RSP, slot(k) + 8, RDX); }
        self.a.lea(RDI, r, o); self.a.mov(RSI, RAX); self.a.call(h_assign as extern "C" fn(&mut Value, u64, u64) as usize);
        if keep { self.a.load(RAX, RSP, slot(k)); self.a.load(RDX, RSP, slot(k) + 8); } self.a.bind(end);
    }
    fn truth(&mut self, n: &Node) { let (no, end) = (self.a.label(), self.a.label()); self.cond(n, false, no); self.a.imm(RDX, 1); self.a.jmp(end); self.a.bind(no); self.a.imm(RDX, 0); self.a.bind(end); self.a.imm(RAX, BOOL as i64); }
    fn stmt(&mut self, n: &Node) {
        match &n.k {
            N::Nil | N::True | N::False | N::Lit(_) | N::LVar(..) => {}
            N::Seq(l) => for x in l { self.stmt(x); },
            N::If(b) => { let (no, end) = (self.a.label(), self.a.label()); self.cond(&b.0, false, no); self.stmt(&b.1); self.a.jmp(end); self.a.bind(no); self.stmt(&b.2); self.a.bind(end); }
            N::LAsgn(d, i, v) => { self.expr(v); self.set(*d, *i, false); }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(b.0.k, N::LAsgn(..)) => { let N::LAsgn(d, i, _) = b.0.k else { unreachable!() }; self.bin(n, Some((d, i))); self.set(d, i, false); }
            N::IAsgn(s, v) => { self.native += 1; self.expr(v); self.iset(*s); }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(b.0.k, N::IAsgn(..)) => { let N::IAsgn(s, _) = b.0.k else { unreachable!() }; self.ivar(s); self.bin(n, Some((u16::MAX, 0))); self.iset(s); }
            N::IdxAsgn(b) if crate::interp::one(&b.1) => {
                self.native += 1; let l = self.arg(&b.0, pure_(&b.1[0]) && pure_(&b.2)); self.expr(&b.1[0]); let k = self.push(); self.expr(&b.2); self.live -= 1;
                self.put(n, &l, k); self.release(&[l]); self.check();
            }
            N::Case(Some(v), whens, els) if whens.iter().all(|w| w.0.iter().all(|p| matches!(p.k, N::Lit(_) | N::Str(..)))) => self.case(v, whens, |j, n| j.stmt(n), els),
            N::And(b) => { let end = self.a.label(); self.cond(&b.0, false, end); self.stmt(&b.1); self.a.bind(end); }
            N::Or(b) => { let end = self.a.label(); self.cond(&b.0, true, end); self.stmt(&b.1); self.a.bind(end); }
            N::Call(c) if self.can_inline(c) => self.block_loop(n, c, true),
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(&b.0.k, N::IdxAsgn(t) if crate::interp::one(&t.1)) => {
                let (l, k) = self.entry(n, b); self.push(); self.live -= 1; self.bin(n, Some((u16::MAX, 0))); self.back(n, l, k);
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
                        N::IAsgn(s, _) => { take(self); self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, s.0 as i64); self.a.call(f!(h_iset, (&Interp, &Rc<Frame>, u64, u64, u64))); self.check(); }
                        N::IdxAsgn(t) => { let l = self.arg(&t.0, pure_(&t.1[0])); self.expr(&t.1[0]); let k = self.push(); take(self); self.back(n, l, k); }
                        _ => unreachable!(),
                    }
                }
                self.live = first;
            }
            N::OpAsgn(..) | N::MAsgn(..) | N::IdxAsgn(..) => self.other(n, true),
            _ => { self.expr(n); let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); }
        }
    }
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
        self.place_of(RDX, RCX, long); self.a.cmp_mem(R8, 0, PLAIN); self.a.jcc(JA, long); self.a.store(R8, 0, RAX); self.a.store(R8, 8, R9); self.nil(); self.a.jmp(end);
        self.a.bind(long); self.a.mov(R8, RAX); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.call(f!(h_put, (&Interp, &Node, &Value, *mut Value, u64, u64))); self.a.bind(end);
    }
    /// Loads an attribute of the object whose pointer is in rdi, into rax and rdx.
    fn field(&mut self, s: u32, pos: u32, long: L) {
        let y = self.y; self.a.cmp_mem(RDI, y.iv_len, pos as i32); self.a.jcc(JBE, long); self.a.load(RCX, RDI, y.iv_ptr); let o = pos as i32 * y.size;
        self.a.cmp_mem32(RCX, o + std::mem::offset_of!((Id, Value), 0) as i32, s); self.a.jcc(JNE, long); self.a.load(RAX, RCX, o + y.val); self.a.load(RDX, RCX, o + y.val + 8); self.count();
    }
    fn ivar(&mut self, s: Id) {
        self.native += 1; let (long, end) = (self.a.label(), self.a.label());
        if let Some(p) = self.me.as_ref().and_then(|o| o.iv.borrow().iter().position(|x| x.0 == s)) {
            self.a.load(RSI, R13, 0); self.a.cmp_mem(RSI, 16 + Frame::SELF, self.y.obj); self.a.jcc(JNE, long); self.a.load(RDI, RSI, 16 + Frame::SELF + 8); self.field(s.0, p as u32, long); self.a.jmp(end);
        }
        self.a.bind(long); self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, s.0 as i64); self.a.call(f!(h_ivar, (&Interp, &Rc<Frame>, u64))); self.a.bind(end);
    }
    /// Gives rax and rdx to an instance variable.
    fn iset(&mut self, s: Id) { self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, s.0 as i64); self.a.call(f!(h_iset, (&Interp, &Rc<Frame>, u64, u64, u64))); self.check(); }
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
        // the method stays as long as this code does
        let m = Box::leak(Box::new(m)) as *const Rc<Method>;
        self.a.lea(R8, RSP, slot(first)); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.imm(RDX, m as i64); self.a.call(f!(h_direct, (&Interp, &Node, &Rc<Method>, &Value, *mut Value))); self.a.jmp(end);
        self.a.bind(long); self.a.lea(R8, RSP, slot(first)); self.a.mov(R9, R12); self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R13);
        self.a.call(f!(h_call, (&Interp, &Node, &Rc<Frame>, Option<&Value>, *mut Value, &Rc<Env>))); self.a.bind(end);
        self.live = first; if let Some(l) = l { self.release(&[l]); } self.check();
    }
    /// An iterator whose block becomes a part of this code. The kind of the receiver is the one that was seen here so far.
    fn can_inline(&self, c: &Call) -> bool {
        let BlockArg::Code(b) = &c.blk else { return false }; let it = unsafe { &*self.it }; let (class, ver) = c.site.key.get();
        if c.name.0 == s::loop_ && c.recv.is_none() && c.args.is_empty() && c.site.core.get() && ver == it.ver.get() && b.params.plain == Some(0) && b.nslots <= 24 && self.blocks.len() <= 4 { return true; }
        if !c.simple || c.safe || c.recv.is_none() || !c.args.is_empty() || !c.site.core.get() || ver != it.ver.get() || b.nslots > 24 || self.blocks.len() > 4 { return false; }
        let k = class as usize; let list = k == crate::interp::k::ARR || k == crate::interp::k::RANGE;
        let few = matches!(b.params.plain, Some(0 | 1));
        match c.name.0 { s::times => k == crate::interp::k::INT && few, s::each_with_index => list && b.params.plain == Some(2), s::each | s::map | s::collect | s::any_q | s::all_q | s::none_q | s::count => list && few, _ => false }
    }
    fn at(&mut self, k: usize) { self.a.load(RAX, RSP, slot(k)); self.a.load(RDX, RSP, slot(k) + 8); }
    fn block_loop(&mut self, n: &Node, c: &Call, void: bool) { let BlockArg::Code(b) = &c.blk else { unreachable!() }; self.iterate(b, c.name.0, c.site.key.get().0 as usize == crate::interp::k::ARR, void, Some((n, c))) }
    /// `call`: the whole call. Without it the code goes on with an iterator that the interpreter has started, `Interp::rest`
    /// holds its receiver and position. Then the result is only what this part has found.
    fn iterate(&mut self, b: &Rc<Code>, name: u32, list: bool, void: bool, call: Option<(&Node, &Call)>) {
        self.native += 2; let y = self.y; let endless = name == s::loop_; let rest = call.is_none();
        let want = !matches!(name, s::each | s::times | s::each_with_index | s::loop_); let map = matches!(name, s::map | s::collect);
        let (long, top, next, body, finish, brk, close, done) = (self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label(), self.a.label());
        // slots: receiver, index, end, result so far, outer r12, variables of the block, value on the way out
        match call { Some((_, c)) => match &c.recv { Some(r) => self.expr(r), None => self.nil() }, None => { self.a.load(RAX, RBX, Interp::REST as i32); self.a.load(RDX, RBX, Interp::REST as i32 + 8); self.count(); } }
        let l = self.push(); let start = self.live;
        let (i, e, o, s_, v) = (l + 1, l + 2, l + 3, l + 4, l + 5); let r = l + 6; self.max = self.max.max(r + 1);
        if let Some((_, c)) = call { self.a.cmp_mem32(RBX, Interp::VER as i32, c.site.key.get().1); self.a.jcc(JNE, long); }
        let int = |j: &mut Jit, k: usize, x: i64| { j.a.imm(RAX, INT as i64); j.a.store(RSP, slot(k), RAX); j.a.imm(RAX, x); j.a.store(RSP, slot(k) + 8, RAX); };
        if rest { for (k, at) in [(i, 2), (e, 3)] { int(self, k, 0); self.a.load(RAX, RBX, Interp::REST as i32 + at * 8); self.a.store(RSP, slot(k) + 8, RAX); } }
        else if endless { let key = call.unwrap().1.site.key.get().0; self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, key as i64); self.a.call(f!(h_same, (&Interp, &Rc<Frame>, u64))); self.a.cmp_imm(RAX, 1); self.a.jcc(JNE, long); int(self, i, 0); int(self, e, 0); }
        else if name == s::times { self.a.cmp_mem(RSP, slot(l), INT); self.a.jcc(JNE, long); int(self, i, 0); int(self, e, 0); self.a.load(RAX, RSP, slot(l) + 8); self.a.store(RSP, slot(e) + 8, RAX); }
        else if list { self.a.cmp_mem(RSP, slot(l), y.arr); self.a.jcc(JNE, long); int(self, i, 0); int(self, e, 0); }
        else { self.a.lea(RDI, RSP, slot(l)); self.a.lea(RSI, RSP, slot(i)); self.a.call(f!(h_range, (&Value, *mut Value))); self.a.cmp_imm(RAX, 1); self.a.jcc(JNE, long); }
        if map { self.a.lea(RDI, RSP, slot(o)); self.a.imm(RSI, 0); self.a.call(f!(h_list, (*const Value, usize))); self.a.store(RSP, slot(o), RAX); self.a.store(RSP, slot(o) + 8, RDX); } else { int(self, o, 0); }
        int(self, s_, 0); self.a.store(RSP, slot(s_) + 8, R12); int(self, v, 0);
        self.a.imm(RDI, &**b as *const Code as i64); self.a.mov(RSI, R12); self.a.call(f!(h_env, (&Code, &Rc<Env>))); self.a.store(RSP, slot(v) + 8, RAX);
        self.a.lea(R12, RSP, slot(v) + 8); self.levels(); self.live = v + 1;
        // each_with_index counts from 0, also for a range
        let first = if name == s::each_with_index && !list { if rest { self.a.load(RAX, RBX, Interp::REST as i32 + 32); } else { self.a.load(RAX, RSP, slot(i) + 8); } self.a.store(RSP, slot(o) + 8, RAX); true } else { false };
        self.a.bind(top);
        // is there another entry?
        if endless {} else if list { self.a.load(RCX, RSP, slot(l) + 8); self.a.load(RDX, RSP, slot(i) + 8); self.a.rm(0x03, RDX, RCX, y.head); self.a.rm(0x3b, RDX, RCX, y.len); self.a.jcc(JAE, finish); } else { self.a.load(RDX, RSP, slot(i) + 8); self.a.rm(0x3b, RDX, RSP, slot(e) + 8); self.a.jcc(JGE, finish); }
        // variables: fresh ones if a block kept the last ones, otherwise back to nil
        let (kept, ready) = (self.a.label(), self.a.label()); let given = b.params.plain.unwrap();
        self.a.load(RAX, R12, 0); self.a.cmp_mem(RAX, 0, 1); self.a.jcc(JNE, kept);
        if b.nslots > given {
            // plain values are overwritten, the first one with a reference counter makes a call for all that are left
            let (long, end) = (self.a.label(), self.a.label()); let short = b.nslots - given <= 8;
            if short { self.a.imm(RCX, 0); for k in given..b.nslots { let o = k as i32 * 16; self.a.cmp_mem(R14, o, PLAIN); self.a.jcc(JA, long); self.a.store(R14, o, RCX); } self.a.jmp(end); }
            self.a.bind(long); self.a.mov(RDI, R12); self.a.imm(RSI, given as i64); self.a.call(h_env_clear as extern "C" fn(&Rc<Env>, usize) as usize); self.a.bind(end);
        }
        self.a.jmp(ready); self.a.bind(kept); self.a.imm(RDI, &**b as *const Code as i64); self.a.mov(RSI, R12); self.a.call(h_env_new as extern "C" fn(&Code, &mut Rc<Env>) as usize); self.levels(); self.a.bind(ready);
        if name == s::each_with_index { self.a.load(RDX, RSP, slot(i) + 8); if first { self.a.rm(0x2b, RDX, RSP, slot(o) + 8); } self.a.imm(RAX, INT as i64); self.set(0, 1, false); }
        if given == 0 {} else if list { self.a.load(RCX, RSP, slot(l) + 8); self.a.load(R8, RSP, slot(i) + 8); self.a.rm(0x03, R8, RCX, y.head); self.a.shl(R8, 4); self.a.rm(0x03, R8, RCX, y.ptr); self.a.load(RAX, R8, 0); self.a.load(RDX, R8, 8); self.count(); } else { self.a.load(RDX, RSP, slot(i) + 8); self.a.imm(RAX, INT as i64); }
        if given > 0 { self.set(0, 0, false); }
        self.a.bind(body);
        self.errs.push(HashMap::new()); self.blocks.push(Block { next, brk, live: self.live, want, rest });
        if want { self.expr(&b.body); } else { self.stmt(&b.body); }
        self.blocks.pop(); let l_ = self.errs.pop().unwrap();
        self.a.bind(next);
        if map { self.a.mov(RSI, RAX); self.a.lea(RDI, RSP, slot(o)); self.a.call(h_push as extern "C" fn(&Value, u64, u64) as usize); }
        else if want {
            let (no, more) = (self.a.label(), self.a.label()); self.jump(false, no);
            let answer = |j: &mut Jit, x: i64| { j.a.imm(RAX, BOOL as i64); j.a.imm(RDX, x); j.a.jmp(brk); };
            match name { s::any_q => answer(self, 1), s::none_q => answer(self, 0), s::count => self.a.rm(0xff, 0, RSP, slot(o) + 8), _ => {} } self.a.jmp(more);
            self.a.bind(no); if name == s::all_q { answer(self, 0); } self.a.bind(more);
        }
        self.a.rm(0xff, 0, RSP, slot(i) + 8); self.a.jmp(top);
        // left through the interpreter
        let caught = self.a.label(); self.unwind(l_, self.live, caught); self.a.bind(caught);
        self.a.mov(RDI, RAX); self.a.mov(RSI, RDX); self.a.lea(RDX, RSP, slot(r)); self.a.call(if rest { f!(h_left_rest, (u64, u64, *mut Two)) } else if endless { f!(h_left_loop, (u64, u64, *mut Two)) } else { f!(h_left, (u64, u64, *mut Two)) });
        let again = self.a.label(); self.a.cmp_imm(RAX, 1); self.a.jcc(JE, again); self.a.cmp_imm(RAX, 3); self.a.jcc(JE, body); self.a.jmp(close);
        self.a.bind(again); self.at(r); if !want { let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); } self.a.jmp(next);
        // the end: the result waits while everything else is given back
        self.a.bind(finish);
        match name { s::any_q => { self.a.imm(RAX, BOOL as i64); self.a.imm(RDX, 0); } s::all_q | s::none_q => { self.a.imm(RAX, BOOL as i64); self.a.imm(RDX, 1); } s::count => self.at(o), _ if map => { self.at(o); self.count(); } _ if void || rest || endless => self.nil(), _ => { self.at(l); self.count(); } }
        self.a.bind(brk); self.a.store(RSP, slot(r), RAX); self.a.store(RSP, slot(r) + 8, RDX);
        self.a.bind(close); self.a.lea(RDI, RSP, slot(v) + 8); self.a.call(h_env_drop as extern "C" fn(*mut Rc<Env>) as usize); self.a.load(R12, RSP, slot(s_) + 8); self.levels();
        self.at(r); if map { self.drop_keep(o); }
        self.live = start; self.a.jmp(done);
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
                self.a.bind(long); self.long(n); self.jump(want, to); self.a.bind(end);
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
                self.a.mov(RSI, RDX); self.a.cmp_imm(RCX, 0); self.a.jcc(JLE, back); self.a.mov(RAX, RDX); self.a.b.extend([0x48, 0x99]); self.a.b.extend([0x48, 0xf7, 0xf9]); // cqo, idiv rcx
                let ok = self.a.label(); self.a.rr(&[0x85], RDX, RDX); self.a.jcc(JNS, ok); if op == Op::Mod { self.a.rr(&[0x01], RCX, RDX); } else { self.a.b.extend([0x48, 0xff, 0xc8]); } self.a.bind(ok); if op == Op::Div { self.a.mov(RDX, RAX); }
            }
            Op::Shl | Op::Shr => { self.a.mov(RSI, RDX); self.a.jmp(back); }
            _ => { self.a.rr(&[0x39], RCX, RDX); self.a.b.extend([0x0f, cc(op) + 0x10, 0xc2, 0x0f, 0xb6, 0xd2]); self.a.imm(RAX, BOOL as i64); self.a.jmp(end); } // setcc dl, movzx edx, dl
        }
        self.a.imm(RAX, INT as i64); self.a.jmp(end);
        self.a.bind(back); let k = self.live; self.max = self.max.max(k + 1); self.a.imm(RAX, INT as i64); self.a.store(RSP, slot(k), RAX); self.a.store(RSP, slot(k) + 8, RSI); self.a.mov(RDX, RCX);
        self.a.bind(long); self.long(n); self.a.bind(end);
    }
}
fn cc(op: Op) -> u8 { match op { Op::Lt => JL, Op::Gt => JG, Op::Le => JLE, Op::Ge => JGE, Op::Eq => JE, _ => JNE } }
