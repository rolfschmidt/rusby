//! `while` loops that only calculate with integer variables run as compact register code.
//! Everything else stays in the interpreter, the result is the same.
use crate::ast::*;
use crate::interp::Interp;
use crate::value::{Value::*, *};
use std::rc::Rc;

type Reg = u16;
enum I { Const(Reg, i64), Mov(Reg, Reg), Bin(Op, Reg, Reg, Reg), Jump(u32), Unless(Op, Reg, Reg, u32), If(Op, Reg, Reg, u32), End }
pub struct IntLoop { vars: Vec<(u16, u16)>, code: Vec<I>, regs: usize }

struct Compiler { vars: Vec<(u16, u16)>, code: Vec<I>, temp: Reg, max: Reg, loops: Vec<(u32, Vec<usize>)> }
const TEMPS: Reg = 32; // the first registers belong to variables

impl IntLoop {
    pub fn compile(cond: &Node, body: &Node, neg: bool) -> Option<IntLoop> {
        let mut c = Compiler { vars: vec![], code: vec![], temp: TEMPS, max: TEMPS, loops: vec![] };
        c.while_loop(cond, body, neg)?;
        c.code.push(I::End);
        Some(IntLoop { vars: c.vars, code: c.code, regs: c.max as usize + 1 })
    }
}
impl Compiler {
    fn var(&mut self, d: u16, i: u16) -> Option<Reg> {
        if let Some(p) = self.vars.iter().position(|v| *v == (d, i)) { return Some(p as Reg); }
        if self.vars.len() >= TEMPS as usize { return None; }
        self.vars.push((d, i)); Some(self.vars.len() as Reg - 1)
    }
    fn tmp(&mut self) -> Reg { self.temp += 1; self.max = self.max.max(self.temp); self.temp - 1 }
    fn here(&self) -> u32 { self.code.len() as u32 }
    fn patch(&mut self, at: usize) { let t = self.here(); match &mut self.code[at] { I::Jump(x) | I::Unless(.., x) | I::If(.., x) => *x = t, _ => {} } }
    fn expr(&mut self, n: &Node, want: Option<Reg>) -> Option<Reg> {
        let r = match &n.k {
            N::LVar(d, i) => self.var(*d, *i)?,
            N::Lit(Int(i)) => { let r = want.unwrap_or_else(|| self.tmp()); self.code.push(I::Const(r, *i)); return Some(r); }
            N::Bin(op @ (Op::And | Op::Or | Op::Xor | Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod), b, _) => { let x = self.expr(&b.0, None)?; let y = self.expr(&b.1, None)?; let r = want.unwrap_or_else(|| self.tmp()); self.code.push(I::Bin(*op, r, x, y)); return Some(r); }
            _ => return None,
        };
        if let Some(w) = want { if w != r { self.code.push(I::Mov(w, r)); } return Some(w); }
        Some(r)
    }
    /// Emits jumps that are taken if the condition is not `yes`. Returns their positions.
    fn cond(&mut self, n: &Node, yes: bool) -> Option<Vec<usize>> {
        Some(match &n.k {
            N::Bin(op @ (Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne), b, _) => { let x = self.expr(&b.0, None)?; let y = self.expr(&b.1, None)?; self.code.push(if yes { I::Unless(*op, x, y, 0) } else { I::If(*op, x, y, 0) }); vec![self.code.len() - 1] }
            N::Not(e) => self.cond(e, !yes)?,
            N::And(b) if yes => { let mut l = self.cond(&b.0, true)?; l.extend(self.cond(&b.1, true)?); l }
            N::Or(b) if !yes => { let mut l = self.cond(&b.0, false)?; l.extend(self.cond(&b.1, false)?); l }
            N::And(b) => { let skip = self.cond(&b.0, true)?; let l = self.cond(&b.1, false)?; for s in skip { self.patch(s); } l }
            N::Or(b) => { let skip = self.cond(&b.0, false)?; let l = self.cond(&b.1, true)?; for s in skip { self.patch(s); } l }
            N::True => if yes { vec![] } else { self.code.push(I::Jump(0)); vec![self.code.len() - 1] },
            _ => return None,
        })
    }
    fn while_loop(&mut self, cond: &Node, body: &Node, neg: bool) -> Option<()> {
        // the condition is tested once in front of the loop and then at its end, that saves a jump per round
        let exit = self.cond(cond, !neg)?;
        let top = self.here();
        self.loops.push((u32::MAX, vec![]));
        self.stmt(body)?;
        let test = self.here();
        let again = self.cond(cond, neg)?;
        for a in again { match &mut self.code[a] { I::Jump(x) | I::Unless(.., x) | I::If(.., x) => *x = top, _ => {} } }
        let (_, jumps) = self.loops.pop()?;
        for e in exit { self.patch(e); }
        let end = self.here();
        // positive entries leave the loop, the others go to the test
        for j in jumps { let (at, out) = (j >> 1, j & 1 == 1); if let I::Jump(x) = &mut self.code[at] { *x = if out { end } else { test }; } }
        Some(())
    }
    fn stmt(&mut self, n: &Node) -> Option<()> {
        self.temp = TEMPS;
        match &n.k {
            N::Nil => {}
            N::Seq(l) => for x in l { self.stmt(x)?; },
            N::LAsgn(d, i, v) => { let r = self.var(*d, *i)?; self.expr(v, Some(r))?; }
            N::OpAsgn(b, op) => {
                let N::LAsgn(d, i, _) = &b.0.k else { return None };
                let op = match op.0 { s::op_add => Op::Add, s::op_sub => Op::Sub, s::op_mul => Op::Mul, s::op_div => Op::Div, s::op_mod => Op::Mod, _ => return None };
                let r = self.var(*d, *i)?; let y = self.expr(&b.1, None)?; self.code.push(I::Bin(op, r, r, y));
            }
            N::If(b) => {
                let skip = self.cond(&b.0, true)?; self.stmt(&b.1)?;
                if let N::Nil = b.2.k { for s in skip { self.patch(s); } } else { self.code.push(I::Jump(0)); let e = self.code.len() - 1; for s in skip { self.patch(s); } self.stmt(&b.2)?; self.patch(e); }
            }
            N::Break(None, true) => { self.code.push(I::Jump(0)); let at = self.code.len() - 1; self.loops.last_mut()?.1.push(at << 1 | 1); }
            N::Next(None, true) => { self.code.push(I::Jump(0)); let at = self.code.len() - 1; self.loops.last_mut()?.1.push(at << 1); }
            N::While { cond, body, neg, post: false, .. } => self.while_loop(cond, body, *neg)?,
            _ => return None,
        }
        Some(())
    }
}
fn cmp(op: Op, x: i64, y: i64) -> bool { match op { Op::Lt => x < y, Op::Gt => x > y, Op::Le => x <= y, Op::Ge => x >= y, Op::Eq => x == y, _ => x != y } }

impl Interp {
    /// Returns false if a variable is no integer yet, and None if a number gets too big for 64 bits. Nothing has changed
    /// in both cases, so the interpreter can run the loop from the start.
    pub fn run_int_loop(&self, l: &IntLoop, env: &Rc<Env>) -> Res<Option<bool>> {
        let find = |d: u16| { let mut e = env; for _ in 0..d { e = e.parent.as_ref().unwrap(); } e };
        let mut r = vec![0i64; l.regs.max(TEMPS as usize)];
        for (n, (d, i)) in l.vars.iter().enumerate() { match find(*d).peek(*i as usize) { Some(Int(x)) => r[n] = *x, _ => return Ok(Some(false)) } }
        let mut p = 0usize;
        let zero = loop {
            match &l.code[p] {
                I::Bin(op, o, a, b) => {
                    let (x, y) = (r[*a as usize], r[*b as usize]);
                    let v = match op {
                        Op::Add => x.checked_add(y), Op::Sub => x.checked_sub(y), Op::Mul => x.checked_mul(y), Op::And => Some(x & y), Op::Or => Some(x | y), Op::Xor => Some(x ^ y),
                        _ if y == 0 => break true,
                        Op::Div => x.checked_div(y).map(|q| if x % y != 0 && ((x < 0) != (y < 0)) { q - 1 } else { q }),
                        _ => x.checked_rem(y).map(|m| if m != 0 && ((m < 0) != (y < 0)) { m + y } else { m }),
                    };
                    match v { Some(v) => r[*o as usize] = v, None => return Ok(None) }
                }
                I::If(op, a, b, t) => if cmp(*op, r[*a as usize], r[*b as usize]) { p = *t as usize; continue; },
                I::Unless(op, a, b, t) => if !cmp(*op, r[*a as usize], r[*b as usize]) { p = *t as usize; continue; },
                I::Const(o, v) => r[*o as usize] = *v,
                I::Mov(o, a) => r[*o as usize] = r[*a as usize],
                I::Jump(t) => { p = *t as usize; continue; }
                I::End => break false,
            }
            p += 1;
        };
        for (n, (d, i)) in l.vars.iter().enumerate() { find(*d).set(*i as usize, Int(r[n])); }
        if zero { self.err("ZeroDivisionError", "divided by 0") } else { Ok(Some(true)) }
    }
}
