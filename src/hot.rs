//! Short way for the core methods that scripts call all the time. They run no script code, so the receiver and the
//! argument can stay where they are. Everything that is not handled here takes the general way in `builtins.rs`,
//! which gives the same result.
use crate::ast::*;
use crate::errors::SYSTEM;
use crate::interp::Interp;
use crate::value::{Value::*, *};
use std::rc::Rc;

/// Is there a short way for this name? Asked once, while parsing.
pub fn is_hot(n: Id, args: usize) -> bool {
    match args {
        0 => matches!(n.0, s::size | s::length | s::count | s::empty_q | s::present_q | s::blank_q | s::nil_q | s::first | s::last | s::second | s::x | s::y | s::even_q | s::odd_q | s::zero_q | s::positive_q | s::negative_q | s::abs | s::to_i | s::to_s | s::succ | s::pred
            | s::floor | s::op_neg | s::pop | s::shift | s::sum | s::max | s::min | s::chars | s::keys | s::values | s::ints | s::join | s::dup | s::clone | s::begin | s::end | s::left | s::right | s::up | s::down | s::ord),
        1 => matches!(n.0, s::include_q | s::exclude_q | s::key_q | s::has_key_q | s::manhattan | s::push | s::add | s::delete | s::starts_with_q | s::start_with_q | s::ends_with_q | s::end_with_q | s::is_a_q | s::gcd | s::index | s::to_s | s::join),
        _ => false,
    }
}
/// Texts and integers of a list put together. None for everything that may have a `to_s` of its own.
fn join(l: &[Value], by: &str) -> Option<Value> {
    let mut n = 0; for x in l { n += match x { Str(t) => t.s.borrow().len(), Int(_) => 20, Nil => 0, _ => return None } + by.len(); }
    if n <= 48 && by.len() <= crate::text::FIT && l.iter().all(|x| !matches!(x, Str(t) if t.s.borrow().len() > crate::text::FIT)) {
        // short ones without memory in between
        let mut b = [0u8; 72]; let mut k = 0;
        for (i, x) in l.iter().enumerate() { if i > 0 && !by.is_empty() { crate::text::add_to(&mut b, &mut k, by); } match x { Str(t) => crate::text::add_to(&mut b, &mut k, &t.s.borrow()), Int(i) => crate::builtins::digits(*i, |t| crate::text::add_to(&mut b, &mut k, t)), _ => {} } }
        return Some(Value::str(unsafe { std::str::from_utf8_unchecked(&b[..k]) }));
    }
    let mut o = String::with_capacity(n + crate::text::FIT + 1);
    for (i, x) in l.iter().enumerate() { if i > 0 && !by.is_empty() { crate::text::add(&mut o, by); } match x { Str(t) => crate::text::add(&mut o, &t.s.borrow()), Int(i) => crate::builtins::push_int(&mut o, *i), _ => {} } }
    if o.len() <= crate::text::FIT || o.capacity() > o.len() * 2 { Some(Value::str(&o)) } else { Some(Value::string(o)) }
}
fn blank(v: &Value) -> Option<bool> { Some(match v { Nil | Bool(false) => true, Str(s) => { let s = s.s.borrow(); s.is_empty() || s.as_bytes()[0] <= b' ' && s.trim().is_empty() || !s.is_ascii() && s.trim().is_empty() } Arr(a) => a.borrow().is_empty(), Hash(h) | Set(h) => h.m.borrow().len() == 0, Obj(_) | Heap(_) | Enum(_) | Z3(_) => return None, _ => false }) }
fn len(v: &Value) -> Option<i64> { Some(match v { Arr(a) => a.borrow().len() as i64, Hash(h) | Set(h) => h.m.borrow().len() as i64, Str(s) if s.is_ascii() => s.s.borrow().len() as i64, _ => return None }) }
/// Smallest or biggest entry of a list of plain integers.
fn best(l: &[Value], max: bool) -> Option<Value> { let Int(mut b) = l.first()? else { return None }; for x in &l[1..] { let Int(x) = x else { return None }; b = if max { b.max(*x) } else { b.min(*x) }; } Some(Int(b)) }

#[inline]
fn hot0(i: &Interp, r: &Value, n: u32) -> Option<Value> {
    Some(match n {
        s::nil_q => match r { Obj(_) => return None, r => Bool(matches!(r, Nil)) }, s::present_q => Bool(!blank(r)?), s::blank_q => Bool(blank(r)?),
        s::size | s::length => Int(len(r)?), s::count => match r { Str(_) => return None, r => Int(len(r)?) }, s::empty_q => match r { Str(t) => Bool(t.s.borrow().is_empty()), r => Bool(len(r)? == 0) },
        _ => match r {
            Vec2(v) => { let step = |dx: i64, dy: i64| match (v.x.get(), v.y.get()) { (Num::I(x), Num::I(y)) => Some(Value::vi(x.checked_add(dx)?, y.checked_add(dy)?)), _ => None }; match n { s::x => v.x.get().v(), s::y => v.y.get().v(), s::left => step(-1, 0)?, s::right => step(1, 0)?, s::up => step(0, -1)?, s::down => step(0, 1)?, s::op_neg => match (v.x.get(), v.y.get()) { (Num::I(x), Num::I(y)) => Value::vi(x.checked_neg()?, y.checked_neg()?), _ => return None }, s::dup | s::clone => Value::vec2(v.x.get(), v.y.get()), _ => return None } }
            Int(x) => match n { s::even_q => Bool(x & 1 == 0), s::odd_q => Bool(x & 1 != 0), s::zero_q => Bool(*x == 0), s::positive_q => Bool(*x > 0), s::negative_q => Bool(*x < 0), s::abs => Int(x.checked_abs()?), s::op_neg => Int(x.checked_neg()?), s::to_i | s::floor | s::ord | s::dup | s::clone => Int(*x), s::succ => Int(x.checked_add(1)?), s::pred => Int(x.checked_sub(1)?), s::to_s => crate::builtins::int_text(*x), _ => return None },
            Arr(l) => match n {
                s::first => l.borrow().first().cloned().unwrap_or(Nil), s::last => l.borrow().last().cloned().unwrap_or(Nil), s::second => l.borrow().get(1).cloned().unwrap_or(Nil), s::pop => l.borrow_mut().pop().unwrap_or(Nil), s::shift => l.borrow_mut().shift().unwrap_or(Nil),
                s::join => join(&l.borrow(), "")?, s::sum => Int(crate::interp::int_sum(&l.borrow())?),
                // texts are read right here, as long as nobody has changed how
                s::ints => { let l = l.borrow(); if let Some(x @ Str(_)) = l.first() { if i.find(x, Id(s::to_i)).is_some() { return None; } } let mut o = Vec::with_capacity(l.len()); for x in l.iter() { let Str(t) = x else { return None }; o.push(Int(crate::builtins::to_i(&t.s.borrow(), 10)?)); } Value::arr(o) } s::max | s::min => best(&l.borrow(), n == s::max)?, s::dup | s::clone => Value::arr(l.borrow().to_vec()), s::keys => Value::arr((0..l.borrow().len() as i64).map(Int).collect()), _ => return None,
            },
            Hash(h) => match n { s::keys => Value::arr(h.m.borrow().iter().map(|x| x.0.clone()).collect()), s::values => Value::arr(h.m.borrow().iter().map(|x| x.1.clone()).collect()), s::dup | s::clone => i.dup(r), _ => return None },
            Set(_) if matches!(n, s::dup | s::clone) => i.dup(r),
            Str(t) => match n { s::to_s => r.clone(), s::dup | s::clone => i.dup(r), s::to_i => Int(crate::builtins::to_i(&t.s.borrow(), 10)?), s::chars => Value::arr(t.s.borrow().chars().map(|c| { let mut b = [0; 4]; Value::str(c.encode_utf8(&mut b)) }).collect()), s::ord => Int(t.s.borrow().chars().next()? as i64), _ => return None },
            Range(q) => match n { s::begin | s::first => q.0.clone(), s::end | s::last => q.1.clone(), _ => return None },
            _ => return None,
        },
    })
}
#[inline]
fn hot1(r: &Value, n: u32, a: &Value) -> Option<Value> {
    Some(match r {
        Hash(h) => match n { s::key_q | s::has_key_q | s::include_q => Bool(h.m.borrow().has(a)), s::exclude_q => Bool(!h.m.borrow().has(a)), s::delete => h.del(a).unwrap_or(Nil), _ => return None },
        Set(h) => match n { s::include_q => Bool(h.m.borrow().has(a)), s::exclude_q => Bool(!h.m.borrow().has(a)), s::add => { h.put(a.clone(), Nil); r.clone() } s::delete => { h.del(a); r.clone() } _ => return None },
        Int(x) => match (n, a) { (s::to_s, Int(b)) if (2..=36).contains(b) => crate::builtins::radix_text(*x, *b), _ => return None },
        Arr(l) => match n {
            s::join => match a { Str(by) => join(&l.borrow(), &by.s.borrow())?, Nil => join(&l.borrow(), "")?, _ => return None },
            _ if matches!(a, Obj(_)) && n != s::push => return None,
            s::include_q | s::exclude_q => Bool(Value::position(&l.borrow(), a).is_some() == (n == s::include_q)), s::push => { l.borrow_mut().push(a.clone()); r.clone() } s::index => Value::position(&l.borrow(), a).map_or(Nil, |i| Int(i as i64)), _ => return None,
        },
        Range(q) => match (&q.0, &q.1, a) { (Int(x), Int(y), Int(i)) if matches!(n, s::include_q | s::exclude_q) => Bool((i >= x && if q.2 { i < y } else { i <= y }) == (n == s::include_q)), _ => return None },
        Vec2(v) => match (n, a) { (s::manhattan, Vec2(w)) => match (v.x.get(), v.y.get(), w.x.get(), w.y.get()) { (Num::I(x), Num::I(y), Num::I(p), Num::I(q)) => Int(x.checked_sub(p)?.checked_abs()?.checked_add(y.checked_sub(q)?.checked_abs()?)?), _ => return None }, _ => return None },
        Str(t) => { let Str(p) = a else { return None }; if Rc::ptr_eq(t, p) { return None; } let (t, p) = (t.s.borrow(), p.s.borrow()); match n { s::include_q => Bool(crate::find::find(&t, &p).is_some()), s::exclude_q => Bool(crate::find::find(&t, &p).is_none()), s::start_with_q | s::starts_with_q => Bool(t.starts_with(&**p)), s::end_with_q | s::ends_with_q => Bool(t.ends_with(&**p)), _ => return None } }
        _ => return None,
    })
}

/// Reading it cannot change a variable.
pub fn pure_(n: &Node) -> bool { match &n.k { N::LVar(..) | N::Lit(_) | N::Str(..) | N::IVar(_) | N::Nil | N::True | N::False | N::SelfV => true, N::Bin(_, b, _) => pure_(&b.0) && pure_(&b.1), N::Idx(b, _) => pure_(&b.0) && pure_(&b.1), _ => false } }

impl Interp {
    /// The same for values that are ready, for machine code.
    pub fn hot_vals(&self, c: &Call, line: u32, env: &Rc<Env>, fr: &Rc<Frame>, recv: &Value, arg: Option<&Value>) -> Res {
        let _ = env;
        if self.core_only(recv, c.name, &c.site) { if let Some(v) = match arg { None => hot0(self, recv, c.name.0), Some(a) => hot1(recv, c.name.0, a) } { return Ok(v); } }
        if let Some(v) = self.attr(recv, c) { return Ok(v); }
        let recv = recv.clone(); if line < SYSTEM { self.line.set(line); }
        match arg { None => self.dispatch(c, &recv, &[], None, fr), Some(a) => { let a = if let N::Str(x, _) = &c.args[0].k { Value::str(x) } else { a.clone() }; self.dispatch(c, &recv, &[a], None, fr) } }
    }
    /// A call without a block and with at most one argument, whose name is in `is_hot`.
    #[inline(always)] pub fn hot_call(&self, c: &Call, line: u32, env: &Rc<Env>, fr: &Rc<Frame>) -> Res { from_raw(self.hot_call_raw(c, line, env, fr)) }
    #[inline(never)] fn hot_call_raw(&self, c: &Call, line: u32, env: &Rc<Env>, fr: &Rc<Frame>) -> Raw { to_raw(self.hot_call_body(c, line, env, fr)) }
    #[inline(always)] fn hot_call_body(&self, c: &Call, line: u32, env: &Rc<Env>, fr: &Rc<Frame>) -> Res {
        let rn = c.recv.as_ref().unwrap(); let an = c.args.first();
        // a variable is only looked at, that saves the reference count
        let own; let by_ref = Self::local(rn, env).is_some() && an.map_or(true, pure_);
        let recv: &Value = if by_ref { Self::local(rn, env).unwrap() } else {
            // `hash.keys.count` without building the list
            own = match &rn.k {
                N::Call(k) if matches!(k.name.0, s::keys | s::values) && matches!(c.name.0, s::count | s::size | s::length) && k.hot && k.args.is_empty() => {
                    let h = self.eval(k.recv.as_ref().unwrap(), env, fr)?;
                    if let Hash(m) = &h { if self.core_only(&h, k.name, &k.site) && self.core_only(&self.empty, c.name, &c.site) { return Ok(Int(m.m.borrow().len() as i64)); } }
                    self.dispatch(k, &h, &[], None, fr)?
                }
                _ => self.eval(rn, env, fr)?,
            }; &own
        };
        let Some(an) = an else {
            if self.core_only(recv, c.name, &c.site) { if let Some(v) = hot0(self, recv, c.name.0) { return Ok(v); } }
            if let Some(v) = self.attr(recv, c) { return Ok(v); }
            let recv = recv.clone(); if line < SYSTEM { self.line.set(line); }
            return self.dispatch(c, &recv, &[], None, fr);
        };
        let t; let arg: &Value = match &an.k { N::Lit(v) => v, N::Str(_, v) if !matches!(c.name.0, s::push | s::add) => v, _ => match Self::local(an, env) { Some(v) => v, None => { t = self.eval(an, env, fr)?; &t } } };
        if self.core_only(recv, c.name, &c.site) { if let Some(v) = hot1(recv, c.name.0, arg) { return Ok(v); } }
        let (recv, arg) = (recv.clone(), if let N::Str(x, _) = &an.k { Value::str(x) } else { arg.clone() }); if line < SYSTEM { self.line.set(line); }
        self.dispatch(c, &recv, &[arg], None, fr)
    }
}
