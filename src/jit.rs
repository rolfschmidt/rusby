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
use std::cell::Cell;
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
    /// The machine code, if there is some. Counts the call and compiles when it is time.
    #[inline(always)] pub fn get(&self, it: &Interp, n: &Node, kind: Kind, void: bool) -> Option<Fun> {
        let c = self.code.get(); if c > 1 { return Some(unsafe { std::mem::transmute::<usize, Fun>(c) }); }
        if c == 1 { return None; }
        let r = self.runs.get() + 1; self.runs.set(r); if r < it.jit.get() { return None; }
        self.build(it, n, kind, void)
    }
    #[inline(never)] fn build(&self, it: &Interp, n: &Node, kind: Kind, void: bool) -> Option<Fun> {
        self.code.set(1); if it.redef.get() { return None; }
        let c = compile(n, kind, void)?; self.code.set(c); Some(unsafe { std::mem::transmute::<usize, Fun>(c) })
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
const JO: u8 = 0x80; const JE: u8 = 0x84; const JNE: u8 = 0x85; const JBE: u8 = 0x86; const JA: u8 = 0x87; const JNS: u8 = 0x89; const JL: u8 = 0x8c; const JGE: u8 = 0x8d; const JLE: u8 = 0x8e; const JG: u8 = 0x8f;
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

// ---- compiler
const NIL: i32 = 0; const BOOL: i32 = 1; const INT: i32 = 2; const PLAIN: i32 = 4; // kinds up to here have no reference counter
struct Loop { next: L, brk: L, live: usize }
struct Jit { a: Asm, live: usize, max: usize, native: usize, errs: Vec<HashMap<usize, L>>, loops: Vec<Loop>, exit: L, kind: Kind, void: bool, err: i32 }
enum Arg { Slot(usize), Var(u16, u16), Fix(P) }

fn compile(n: &Node, kind: Kind, void: bool) -> Option<usize> {
    let err = { let t = two(Err(Box::new(Ctrl::Redo))); let k = t.0; drop(res(t)); k as i32 };
    let mut a = Asm::default(); let exit = a.label();
    let mut j = Jit { a, live: 0, max: 0, native: 0, errs: vec![HashMap::new()], loops: vec![], exit, kind, void, err };
    j.a.b.extend([0x55, 0x53, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57]); // push rbp rbx r12 r13 r14 r15
    j.a.b.extend([0x48, 0x81, 0xec]); let frame = j.a.b.len(); j.a.i32(0);
    j.a.mov(RBX, RDI); j.a.mov(R12, RSI); j.a.mov(R13, RDX);
    j.a.load(RAX, R12, 0); j.a.load(R14, RAX, 16 + Env::PTR); j.a.load(RAX, RAX, 16 + Env::PARENT);
    let top = j.a.label(); j.a.rr(&[0x85], RAX, RAX); j.a.jcc(JE, top); j.a.load(R15, RAX, 16 + Env::PTR); j.a.bind(top);
    if void { j.stmt(n); j.nil(); } else { j.expr(n); }
    let done = j.exit; j.a.jmp(done);
    let l = j.errs.pop().unwrap(); j.unwind(l, 0, done);
    j.a.bind(done);
    j.a.b.extend([0x48, 0x81, 0xc4]); let back = j.a.b.len(); j.a.i32(0);
    j.a.b.extend([0x41, 0x5f, 0x41, 0x5e, 0x41, 0x5d, 0x41, 0x5c, 0x5b, 0x5d, 0xc3]);
    if j.native < 2 { return None; }
    let size = (j.max * 16 + 8) as i32; let mut b = j.a.finish();
    for p in [frame, back] { b[p..p + 4].copy_from_slice(&size.to_le_bytes()); }
    place(&b)
}
/// Offset of a slot.
fn slot(k: usize) -> i32 { k as i32 * 16 }
impl Jit {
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
            N::IVar(s) => { self.native += 1; self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, s.0 as i64); self.a.call(f!(h_ivar, (&Interp, &Rc<Frame>, u64))); }
            N::OpAsgn(b, op) if op_of(*op).is_some() && matches!(b.0.k, N::LAsgn(..)) => { let N::LAsgn(d, i, _) = b.0.k else { unreachable!() }; self.bin(n, Some((d, i))); self.count(); self.set(d, i, true); }
            N::Idx(b, _) => {
                self.native += 1; let l = self.arg(&b.0, pure_(&b.1)); let k = self.arg(&b.1, true);
                self.addr(RDX, &l); self.a.mov(R9, RDX); self.addr(RCX, &k); self.a.mov(RDX, R9); self.a.mov(RDI, RBX); self.node(RSI, n);
                self.a.call(f!(h_index, (&Interp, &Node, &Value, &Value))); self.release(&[k, l]); self.check();
            }
            N::Call(c) if c.hot && self.simple(c) => {
                self.native += 1; let x = c.args.first(); let l = self.arg(c.recv.as_ref().unwrap(), x.map_or(true, pure_)); let mut used = vec![];
                match x { Some(x) => { let x = self.arg(x, true); self.addr(R9, &x); used.push(x); } None => self.a.imm(R9, 0) }
                self.addr(R8, &l); used.push(l);
                self.a.mov(RDI, RBX); self.node(RSI, n); self.a.mov(RDX, R12); self.a.mov(RCX, R13);
                self.a.call(f!(h_hot, (&Interp, &Node, &Rc<Env>, &Rc<Frame>, &Value, Option<&Value>))); self.release(&used); self.check();
            }
            N::Next(v, false) if self.kind == Kind::Block && self.live == 0 => self.leave(v),
            N::Return(v) if self.kind == Kind::Method && self.live == 0 => self.leave(v),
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
            N::IAsgn(s, v) => { self.native += 1; self.expr(v); self.a.mov(RCX, RAX); self.a.mov(R8, RDX); self.a.mov(RDI, RBX); self.a.mov(RSI, R13); self.a.imm(RDX, s.0 as i64); self.a.call(f!(h_iset, (&Interp, &Rc<Frame>, u64, u64, u64))); self.check(); }
            N::IdxAsgn(b) if crate::interp::one(&b.1) => {
                self.native += 1; let l = self.arg(&b.0, pure_(&b.1[0]) && pure_(&b.2)); self.expr(&b.1[0]); let k = self.push(); self.expr(&b.2); self.live -= 1;
                self.a.mov(R8, RAX); self.a.mov(R9, RDX); self.addr(RDX, &l); self.a.lea(RCX, RSP, slot(k)); self.a.mov(RDI, RBX); self.node(RSI, n);
                self.a.call(f!(h_put, (&Interp, &Node, &Value, *mut Value, u64, u64))); self.release(&[l]); self.check();
            }
            N::Case(Some(v), whens, els) if whens.iter().all(|w| w.0.iter().all(|p| matches!(p.k, N::Lit(_) | N::Str(..)))) => self.case(v, whens, |j, n| j.stmt(n), els),
            N::And(b) => { let end = self.a.label(); self.cond(&b.0, false, end); self.stmt(&b.1); self.a.bind(end); }
            N::Or(b) => { let end = self.a.label(); self.cond(&b.0, true, end); self.stmt(&b.1); self.a.bind(end); }
            N::OpAsgn(..) | N::MAsgn(..) | N::IdxAsgn(..) => self.other(n, true),
            _ => { self.expr(n); let l = self.a.label(); self.a.cmp_imm(RAX, PLAIN); self.a.jcc(JBE, l); self.free(); self.a.bind(l); }
        }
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
        match (l, own) { (Some(l), _) => self.expr(l), (_, Some((d, i))) => { let (r, o) = self.var(d, i); self.a.load(RAX, r, o); self.a.load(RDX, r, o + 8); self.count(); } _ => unreachable!() }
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
