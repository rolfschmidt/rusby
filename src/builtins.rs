//! Core methods of all built-in classes.
use crate::ast::{Node, Op, N};
use crate::bigint::{big, float, BigInt};
use crate::interp::{k, Interp, Sym2};
use crate::value::{Value::*, *};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

type Blk<'a> = Option<&'a Rc<ProcT>>;
type Opt = Res<Option<Value>>;
macro_rules! ok { ($v:expr) => { return Ok(Some($v)) }; }

fn fmt_f(f: f64) -> String {
    if f.is_infinite() { return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() }; }
    if f.is_nan() { return "NaN".into(); }
    if f != 0.0 && (f.abs() >= 1e16 || f.abs() < 1e-4) { let s = format!("{f:e}"); let (m, e) = s.split_once('e').unwrap(); let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") }; let e: i32 = e.parse().unwrap(); return format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs()); }
    let s = f.to_string(); if s.contains('.') { s } else { s + ".0" }
}
fn quote(s: &str) -> String { let mut o = String::from("\""); for c in s.chars() { match c { '"' => o += "\\\"", '\\' => o += "\\\\", '\n' => o += "\\n", '\t' => o += "\\t", '\r' => o += "\\r", '\x1b' => o += "\\e", '\0' => o += "\\0", _ => o.push(c) } } o.push('"'); o }
/// Leading integer of a text, of any size.
fn to_int(s: &str, base: u32) -> Value {
    if let Some(i) = to_i(s, base) { return Int(i); }
    let t = s.trim_start(); let n = t.char_indices().find(|(i, c)| !(c.is_digit(base) || *c == '_' || *i == 0 && "+-".contains(*c))).map_or(t.len(), |x| x.0);
    BigInt::parse(&t[..n], base).map_or(Int(0), |b| b.value())
}
pub fn to_i(s: &str, base: u32) -> Option<i64> {
    // up to 18 digits with nothing special around them
    if base == 10 {
        let b = s.as_bytes(); let neg = b.first() == Some(&b'-'); let from = neg as usize; let mut n = 0i64; let mut i = from;
        while i < b.len() && i < from + 19 { let d = b[i].wrapping_sub(b'0'); if d > 9 { break; } n = n.wrapping_mul(10).wrapping_add(d as i64); i += 1; }
        if i > from && i <= from + 18 && b.get(i) != Some(&b'_') { return Some(if neg { -n } else { n }); }
    }
    let t = s.trim_start(); let (neg, mut t) = match t.strip_prefix('-') { Some(r) => (true, r), None => (false, t.strip_prefix('+').unwrap_or(t)) };
    if base == 16 { t = t.strip_prefix("0x").unwrap_or(t); } if base == 2 { t = t.strip_prefix("0b").unwrap_or(t); }
    let mut n: i64 = 0;
    for c in t.chars() { if c == '_' { continue; } match c.to_digit(base) { Some(d) => n = n.checked_mul(base as i64)?.checked_add(d as i64)?, None => break } }
    Some(if neg { -n } else { n })
}
/// Appends an integer, two digits at a time.
/// Text of a single character.
#[inline] fn char_text(c: char) -> Value { let mut b = [0; 4]; let v: &str = c.encode_utf8(&mut b); if v.len() == 1 { Value::ascii(v) } else { Value::str(v) } }
pub fn push_int(o: &mut String, i: i64) { digits(i, |t| crate::text::add(o, t)) }
pub fn int_text(i: i64) -> Value { digits(i, |t| Value::ascii(t)) }
pub fn digits<T>(i: i64, f: impl FnOnce(&str) -> T) -> T {
    const D: [u8; 200] = { let mut d = [0; 200]; let mut i = 0; while i < 100 { d[i * 2] = b'0' + (i / 10) as u8; d[i * 2 + 1] = b'0' + (i % 10) as u8; i += 1; } d };
    let mut b = [0u8; 20]; let mut p = 20; let mut m = i.unsigned_abs();
    while m >= 100 { let r = (m % 100) as usize * 2; m /= 100; p -= 2; b[p] = D[r]; b[p + 1] = D[r + 1]; }
    if m >= 10 { p -= 2; b[p] = D[m as usize * 2]; b[p + 1] = D[m as usize * 2 + 1]; } else { p -= 1; b[p] = b'0' + m as u8; }
    if i < 0 { p -= 1; b[p] = b'-'; }
    f(unsafe { std::str::from_utf8_unchecked(&b[p..]) })
}
pub fn radix_text(n: i64, b: i64) -> Value { radix_as(n, b, |t| Value::ascii(t)) }
fn radix(n: i64, b: i64) -> String { radix_as(n, b, |t| t.to_string()) }
#[inline(always)] pub fn radix_as<T>(n: i64, b: i64, f: impl FnOnce(&str) -> T) -> T {
    if n == 0 { return f("0"); }
    let (mut m, b, mut o, mut p) = (n.unsigned_abs(), b as u64, [0u8; 65], 65);
    if b == 2 {
        // eight digits at once: every bit goes to the lowest place of its own byte
        while m >= 256 { p -= 8; let x = (m & 255).wrapping_mul(0x8040_2010_0804_0201) >> 7 & 0x0101_0101_0101_0101; o[p..p + 8].copy_from_slice(&(x | 0x3030_3030_3030_3030).swap_bytes().to_be_bytes()); m >>= 8; }
        while m > 0 { p -= 1; o[p] = b'0' + (m & 1) as u8; m >>= 1; }
    } else { while m > 0 { p -= 1; o[p] = b"0123456789abcdefghijklmnopqrstuvwxyz"[(m % b) as usize]; m /= b; } }
    if n < 0 { p -= 1; o[p] = b'-'; }
    f(unsafe { std::str::from_utf8_unchecked(&o[p..]) })
}
fn tr_set(p: &str) -> (bool, Vec<char>) {
    let c: Vec<char> = p.chars().collect(); let neg = c.len() > 1 && c[0] == '^'; let c = if neg { &c[1..] } else { &c[..] };
    let mut v = vec![]; let mut i = 0;
    while i < c.len() { if c[i] == '\\' && i + 1 < c.len() { v.push(c[i + 1]); i += 2; } else if i + 2 < c.len() && c[i + 1] == '-' { for x in c[i]..=c[i + 2] { v.push(x); } i += 3; } else { v.push(c[i]); i += 1; } }
    (neg, v)
}
fn succ(s: &str) -> String {
    let mut c: Vec<char> = s.chars().collect(); let mut i = c.len();
    if i == 0 { return String::new(); }
    loop {
        i -= 1;
        let (n, carry) = match c[i] { 'z' => ('a', true), 'Z' => ('A', true), '9' => ('0', true), x => (char::from_u32(x as u32 + 1).unwrap_or(x), false) };
        c[i] = n;
        if !carry { break; }
        if i == 0 { c.insert(0, match n { '0' => '1', x => x }); break; }
    }
    c.into_iter().collect()
}
fn gcd(a: i64, b: i64) -> i64 { if b == 0 { a.abs() } else { gcd(b, a % b) } }

impl Interp {
    // ---- conversions
    pub fn to_s(&self, v: &Value) -> Res<String> { let mut o = String::new(); self.to_s_into(v, &mut o)?; Ok(o) }
    pub fn to_s_into(&self, v: &Value, o: &mut String) -> Res<()> {
        match v {
            Str(s) => crate::text::add(o, &s.s.borrow()), Int(i) => push_int(o, *i), Nil => {} Sym(s) => o.push_str(&s.str()), Bool(b) => o.push_str(if *b { "true" } else { "false" }), Float(f) => o.push_str(&fmt_f(*f)), Big(b) => o.push_str(&b.text(10)), Dec(d) => o.push_str(&d.text()),
            Vec2(p) => { self.to_s_into(&p.x.get().v(), o)?; o.push('_'); self.to_s_into(&p.y.get().v(), o)?; }
            Class(c) => o.push_str(&c.name.str()), Z3(x) => o.push_str(&self.z3_str(x)?),
            Match(m) => self.to_s_into(&m.g(0), o)?,
            Range(r) => { self.to_s_into(&r.0, o)?; o.push_str(if r.2 { "..." } else { ".." }); self.to_s_into(&r.1, o)?; }
            Obj(x) => {
                if let Some(m) = self.find(v, Sym2(s::to_s)) { let r = self.invoke(&m, v, &[], None)?; if let Str(s) = &r { o.push_str(&s.s.borrow()); return Ok(()); } }
                if x.class.is_a(k::EXC as u32) { return self.to_s_into(&x.get(Sym2(s::message)), o); }
                if x.class.struct_fields().is_some() && !matches!(x.get(Sym2(s::x)), Nil) { self.to_s_into(&x.get(Sym2(s::x)), o)?; o.push('_'); return self.to_s_into(&x.get(Sym2(s::y)), o); }
                o.push_str(&self.inspect(v)?);
            }
            _ => o.push_str(&self.inspect(v)?),
        }
        Ok(())
    }
    pub fn inspect(&self, v: &Value) -> Res<String> {
        let list = |l: Vec<Value>| -> Res<String> { let mut p = vec![]; for x in &l { p.push(self.inspect(x)?); } Ok(p.join(", ")) };
        Ok(match v {
            Nil => "nil".into(), Str(s) => quote(&s.s.borrow()), Sym(s) => { let n = s.str(); if n.chars().all(|c| c.is_alphanumeric() || "_?!=+-*/<>[]%&|^~".contains(c)) { format!(":{n}") } else { format!(":{}", quote(&n)) } }
            Arr(a) => { let l = a.borrow().to_vec(); format!("[{}]", list(l)?) }
            Hash(h) => {
                let l: Vec<_> = h.m.borrow().iter().cloned().collect(); if l.is_empty() { return Ok("{}".into()); }
                let mut p = vec![]; for (a, b) in &l { p.push(if let Sym(n) = a { format!("{}: {}", n.str(), self.inspect(b)?) } else { format!("{} => {}", self.inspect(a)?, self.inspect(b)?) }); }
                format!("{{{}}}", p.join(", "))
            }
            Set(h) => { let l: Vec<_> = h.m.borrow().iter().map(|x| x.0.clone()).collect(); format!("Set[{}]", list(l)?) }
            Vec2(p) => format!("Vector({}, {})", self.to_s(&p.x.get().v())?, self.to_s(&p.y.get().v())?),
            Range(r) => format!("{}{}{}", if let Nil = r.0 { String::new() } else { self.inspect(&r.0)? }, if r.2 { "..." } else { ".." }, if let Nil = r.1 { String::new() } else { self.inspect(&r.1)? }),
            Regex(r) => format!("/{}/{}", r.src, r.flags), Proc(p) => if p.lambda { "#<Proc (lambda)>".into() } else { "#<Proc>".into() }, Heap(h) => format!("#<Heap size={}>", h.v.borrow().len()), Enum(e) => format!("#<Enumerator: {}:{}>", self.inspect(&e.0)?, e.1.str()), Match(m) => format!("#<MatchData {}>", self.inspect(&m.g(0))?),
            Obj(o) => {
                if o.class.is_a(k::EXC as u32) { return Ok(format!("#<{}: {}>", o.class.name.str(), self.to_s(&o.get(Sym2(s::message)))?)); }
                if o.class.id == 0 { return Ok("main".into()); }
                let st = o.class.struct_fields().is_some(); let mut p = vec![];
                for (n, x) in o.iv.borrow().iter() { p.push(format!("{}{}={}", if st { "" } else { "@" }, n.str(), if let Obj(_) = x { "#<...>".into() } else { self.inspect(x)? })); }
                format!("#<{}{}{}{}>", if st { "struct " } else { "" }, o.class.name.str(), if p.is_empty() { "" } else { " " }, p.join(", "))
            }
            _ => self.to_s(v)?,
        })
    }
    pub fn to_vec(&self, v: &Value) -> Res<Vec<Value>> {
        Ok(match v {
            Arr(a) => a.borrow().to_vec(), Nil => vec![], Set(h) => h.m.borrow().iter().map(|x| x.0.clone()).collect(), Vec2(p) => vec![p.x.get().v(), p.y.get().v()],
            Hash(h) => h.m.borrow().iter().map(|(a, b)| Value::arr(vec![a.clone(), b.clone()])).collect(),
            Range(r) if matches!(r.1, Nil) => return self.err("RangeError", "cannot convert endless range to an array"),
            Range(r) if matches!((&r.0, &r.1), (Int(a), Int(b)) if a < b) => { let (Int(a), Int(b)) = (&r.0, &r.1) else { unreachable!() }; (*a..if r.2 { *b } else { *b + 1 }).map(Int).collect() }
            Range(_) | Enum(_) => { let mut o = vec![]; self.iter(v, &mut |a, b| { o.push(pair(a, b)); Ok(true) })?; o }
            Obj(o) if o.class.struct_fields().is_some() => o.class.struct_fields().unwrap().iter().map(|f| o.get(*f)).collect(),
            Obj(_) if self.find(v, Sym2(s::to_a)).is_some() => { let a = self.send(v, Sym2(s::to_a), &[], None)?; return self.to_vec(&a); }
            Obj(_) if self.find(v, Sym2(s::each)).is_some() => { let mut o = vec![]; self.iter(v, &mut |a, b| { o.push(pair(a, b)); Ok(true) })?; o }
            Heap(h) => h.v.borrow().clone(), Match(m) => (0..m.c.len()).map(|i| m.g(i)).collect(),
            x => vec![x.clone()],
        })
    }
    /// Walks over any collection. The callback returns false to stop.
    pub fn iter(&self, v: &Value, f: &mut dyn FnMut(Value, Option<Value>) -> Res<bool>) -> Res<()> {
        match v {
            Arr(a) => { let mut i = 0; loop { let x = match a.borrow().get(i) { Some(x) => x.clone(), None => break }; if !f(x, None)? { break; } i += 1; } }
            Hash(h) => { let mut i = 0; while let Some(e) = h.entry(i) { if let Some((a, b)) = e { if !f(a, Some(b))? { break; } } i += 1; } }
            Set(h) => { let mut i = 0; while let Some(e) = h.entry(i) { if let Some((a, _)) = e { if !f(a, None)? { break; } } i += 1; } }
            Range(r) => match (&r.0, &r.1) {
                (Int(a), Nil) => { let mut i = *a; loop { if !f(Int(i), None)? { break; } i += 1; } }
                // descending ranges walk downwards, as patched in helper.rb
                (Int(a), b) => { let b = match b { Int(b) => *b, Float(b) if b.is_infinite() => i64::MAX, Float(b) => b.floor() as i64, _ => return self.err("TypeError", "can't iterate over this range") };
                    if *a < b { let e = if r.2 { b - 1 } else { b }; let mut i = *a; while i <= e { if !f(Int(i), None)? { break; } i += 1; } } else { let e = if r.2 { b + 1 } else { b }; let mut i = *a; while i >= e { if !f(Int(i), None)? { break; } i -= 1; } } }
                (Str(a), Str(b)) => { let (mut a, b) = (a.s.borrow().string(), b.s.borrow().string()); while a.len() <= b.len() { if r.2 && a == b { break; } if !f(Value::str(&a), None)? || a == b { break; } a = succ(&a); } }
                _ => return self.err("TypeError", "can't iterate over this range"),
            },
            // these only look at the next elements, so a search can stop early
            Enum(e) if e.1 .0 == s::cycle => { let l = self.to_vec(&e.0)?; let c = match e.2.get(0) { Some(Int(c)) => *c, _ => i64::MAX }; 'all: for _ in 0..c { if l.is_empty() { break; } for x in &l { if !f(x.clone(), None)? { break 'all; } } } }
            Enum(e) if matches!((&e.0, e.1 .0), (Arr(_), s::each_cons | s::each_slice | s::each | s::map | s::select)) || matches!(e.1 .0, s::each_with_index) => {
                match (&e.0, e.1 .0) {
                    (Arr(l), s::each_cons | s::each_slice) => { let n = self.int(e.2.get(0))?; if n < 1 { return self.err("ArgumentError", "invalid size"); } let n = n as usize; let cons = e.1 .0 == s::each_cons; let mut i = 0; loop { let w = { let l = l.borrow(); if i >= l.len() || cons && i + n > l.len() { break; } l[i..(i + n).min(l.len())].to_vec() }; if !f(Value::arr(w), None)? { break; } i += if cons { 1 } else { n }; } }
                    (_, s::each_with_index) => { let mut i = -1; self.iter(&e.0, &mut |a, b| { i += 1; f(pair(a, b), Some(Int(i))) })?; }
                    _ => self.iter(&e.0, f)?,
                }
            }
            Enum(_) | Obj(_) => {
                let o: Rc<RefCell<Vec<(Value, Option<Value>)>>> = Default::default(); let o2 = o.clone();
                let b = ProcT::native(move |_, a| { o2.borrow_mut().push((a.get(0).cloned().unwrap_or(Nil), a.get(1).cloned())); Ok(Nil) });
                if let Enum(e) = v { self.send(&e.0, e.1, &e.2, Some(&b))?; } else { self.send(v, Sym2(s::each), &[], Some(&b))?; }
                let l = std::mem::take(&mut *o.borrow_mut()); for (a, b) in l { if !f(a, b)? { break; } }
            }
            _ => for x in self.to_vec(v)? { if !f(x, None)? { break; } },
        }
        Ok(())
    }
    pub fn cmp(&self, a: &Value, b: &Value) -> Res<Ordering> {
        match self.cmp_opt(a, b)? { Some(o) => Ok(o), None => self.err("ArgumentError", format!("comparison of {} with {} failed", self.class_of(a).name.str(), self.inspect(b)?)) }
    }
    fn cmp_opt(&self, a: &Value, b: &Value) -> Res<Option<Ordering>> {
        Ok(match (a, b) {
            (Int(x), Int(y)) => Some(x.cmp(y)), (Int(_) | Float(_), Int(_) | Float(_)) => float(a).unwrap().partial_cmp(&float(b).unwrap()),
            (Dec(_), Dec(_) | Int(_) | Big(_)) | (Int(_) | Big(_), Dec(_)) => { use crate::decimal::Decimal; Some(Decimal::of(a).unwrap().cmp(&Decimal::of(b).unwrap())) } (Dec(_), Float(_)) | (Float(_), Dec(_)) => float(a).unwrap().partial_cmp(&float(b).unwrap()),
            (Big(_), Int(_) | Big(_)) | (Int(_), Big(_)) => Some(big(a).unwrap().cmp(&big(b).unwrap())), (Big(_), Float(_)) | (Float(_), Big(_)) => float(a).unwrap().partial_cmp(&float(b).unwrap()),
            (Str(x), Str(y)) => Some(x.s.borrow().cmp(&y.s.borrow())), (Sym(x), Sym(y)) => Some(x.str().cmp(&y.str())),
            (Arr(x), Arr(y)) => { let (x, y) = (x.borrow(), y.borrow()); for (p, q) in x.iter().zip(y.iter()) { match self.cmp_opt(p, q)? { Some(Ordering::Equal) => {} r => return Ok(r) } } Some(x.len().cmp(&y.len())) }
            (Obj(_), _) => { if self.find(a, Sym2(s::op_cmp)).is_some() { if let Int(i) = self.send(a, Sym2(s::op_cmp), &[b.clone()], None)? { return Ok(Some(i.cmp(&0))); } } if a == b { Some(Ordering::Equal) } else { None } }
            _ => if a == b { Some(Ordering::Equal) } else { None },
        })
    }
    fn sort(&self, l: &mut [Value], b: Blk) -> Res<()> {
        let mut e = None;
        if b.is_none() && l.iter().all(|x| matches!(x, Int(_))) { l.sort_by_key(|x| if let Int(i) = x { *i } else { 0 }); return Ok(()); }
        if b.is_none() && l.len() > 1 && l.len() <= 24 {
            // a few short texts as numbers, so the texts themselves are only looked at once
            let mut k = [0u64; 24]; let mut n = 0; for x in l.iter() { let Str(t) = x else { break }; let Some(o) = t.s.borrow().order() else { break }; k[n] = o; n += 1; }
            if n == l.len() { for i in 1..n { let mut j = i; while j > 0 && k[j - 1] > k[j] { k.swap(j - 1, j); l.swap(j - 1, j); j -= 1; } } return Ok(()); }
        }
        if b.is_none() && l.iter().all(|x| matches!(x, Str(_))) { l.sort_by(|x, y| if let (Str(x), Str(y)) = (x, y) { x.s.borrow().cmp(&y.s.borrow()) } else { Ordering::Equal }); return Ok(()); }
        l.sort_by(|x, y| { if e.is_some() { return Ordering::Equal; } let r = match b { Some(b) => self.call(b, &[x.clone(), y.clone()]).and_then(|v| self.cmp(&v, &Int(0))), None => self.cmp(x, y) }; r.unwrap_or_else(|x| { e = Some(x); Ordering::Equal }) });
        match e { Some(e) => Err(e), None => Ok(()) }
    }
    fn sort_keyed(&self, l: &mut Vec<(Value, Value)>) -> Res<()> {
        if !self.redef.get() && l.iter().all(|x| matches!(x.0, Int(_))) { l.sort_by_key(|x| if let Int(i) = x.0 { i } else { 0 }); return Ok(()); }
        let mut e = None; l.sort_by(|x, y| { if e.is_some() { return Ordering::Equal; } self.cmp(&x.0, &y.0).unwrap_or_else(|x| { e = Some(x); Ordering::Equal }) }); match e { Some(e) => Err(e), None => Ok(()) } }
    /// Independent copy of everything, also of objects inside of objects (`ddup`, `Marshal`).
    pub fn copy(&self, v: &Value, done: &mut FxMap<usize, Value>) -> Value {
        match v {
            v if v.plain() => v.clone(),
            Arr(a) => { let a = a.borrow(); Value::arr(a.iter().map(|x| self.copy(x, done)).collect()) }
            Hash(h) | Set(h) => {
                // text and vector keys are locked, so both copies can use them
                let m = h.m.borrow().copy_with(|k, x| (match k { Arr(_) | Obj(_) | Hash(_) | Set(_) => self.copy(k, done), k => k.clone() }, self.copy(x, done)));
                let n = HashObj::new(m, h.grid); n.bounds.set(h.bounds.get()); *n.def.borrow_mut() = h.def.borrow().clone(); *n.def_proc.borrow_mut() = h.def_proc.borrow().clone();
                if let Set(_) = v { Set(Rc::new(n)) } else { Hash(Rc::new(n)) }
            }
            Obj(o) => {
                let p = Rc::as_ptr(o) as usize; if let Some(d) = done.get(&p) { return d.clone(); }
                let new = Rc::new(self::ObjT { class: o.class.clone(), iv: Default::default() }); done.insert(p, Obj(new.clone()));
                let l: Vec<_> = o.iv.borrow().iter().map(|(k, x)| (*k, self.copy(x, done))).collect(); *new.iv.borrow_mut() = l;
                Obj(new)
            }
            x => self.dup(x),
        }
    }
    pub fn deep_dup(&self, v: &Value) -> Value {
        match v { Arr(a) => Value::arr(a.borrow().iter().map(|x| self.deep_dup(x)).collect()), Hash(h) => { let m = h.m.borrow().copy_with(|a, b| (a.clone(), self.deep_dup(b))); let n = HashObj::new(m, h.grid); n.bounds.set(h.bounds.get()); *n.def.borrow_mut() = h.def.borrow().clone(); *n.def_proc.borrow_mut() = h.def_proc.borrow().clone(); Hash(Rc::new(n)) } x => self.dup(x) }
    }
    pub fn dup(&self, v: &Value) -> Value {
        match v {
            Str(s) => Value::str(&s.s.borrow()), Arr(a) => Value::arr(a.borrow().to_vec()), Vec2(p) => Value::vec2(p.x.get(), p.y.get()), Heap(h) => Heap(Rc::new(HeapObj { v: RefCell::new(h.v.borrow().clone()), keys: RefCell::new(h.keys.borrow().clone()), cmp: h.cmp.clone(), keyed: h.keyed })),
            Hash(h) | Set(h) => { let n = HashObj::new(h.m.borrow().clone(), h.grid); *n.def.borrow_mut() = h.def.borrow().clone(); *n.def_proc.borrow_mut() = h.def_proc.borrow().clone(); n.bounds.set(h.bounds.get()); if let Set(_) = v { Set(Rc::new(n)) } else { Hash(Rc::new(n)) } }
            Obj(o) => Obj(Rc::new(ObjT { class: o.class.clone(), iv: RefCell::new(o.iv.borrow().clone()) })), x => x.clone(),
        }
    }
    fn blank(&self, v: &Value) -> Res<bool> { Ok(match v { Nil | Bool(false) => true, Str(s) => s.s.borrow().trim().is_empty(), Arr(a) => a.borrow().is_empty(), Hash(h) | Set(h) => h.m.borrow().len() == 0, Heap(h) => h.v.borrow().is_empty(), Obj(_) if self.find(v, Sym2(s::empty_q)).is_some() => self.send(v, Sym2(s::empty_q), &[], None)?.truthy(), _ => false }) }
    fn int(&self, v: Option<&Value>) -> Res<i64> { match v { Some(Int(i)) => Ok(*i), Some(Float(f)) => Ok(*f as i64), Some(x) => self.err("TypeError", format!("no implicit conversion of {} into Integer", self.inspect(x)?)), None => self.err("ArgumentError", "wrong number of arguments") } }
    fn strg(&self, v: Option<&Value>) -> Res<String> { match v { Some(Str(s)) => Ok(s.s.borrow().string()), Some(Sym(s)) => Ok(s.str().to_string()), Some(x) => self.err("TypeError", format!("no implicit conversion of {} into String", self.inspect(x)?)), None => self.err("ArgumentError", "wrong number of arguments") } }
    fn need<'a>(&self, b: Blk<'a>) -> Res<&'a Rc<ProcT>> { match b { Some(b) => Ok(b), None => self.err("ArgumentError", "no block given") } }
    pub fn add(&self, a: &Value, b: &Value) -> Res { if let (Int(x), Int(y)) = (a, b) { return match x.checked_add(*y) { Some(z) => Ok(Int(z)), None => self.big_op(Sym2(s::op_add), a, b) }; } self.send(a, Sym2(s::op_add), std::slice::from_ref(b), None) }
    /// Splits off a trailing options hash.
    fn opts<'a>(&self, a: &'a [Value]) -> (&'a [Value], Option<Rc<HashObj>>) { if let Some(Hash(h)) = a.last() { if h.kw.get() { return (&a[..a.len() - 1], Some(h.clone())); } } (a, None) }

    // ---- entry points
    pub fn builtin(&self, r: &Value, n: Id, a: &[Value], b: Blk) -> Opt {
        let x = match r {
            Int(_) | Float(_) | Big(_) => self.num(r, n, a, b)?, Str(t) => self.string(r, t, n, a, b)?, Arr(l) => match self.array(r, l, n, a, b)? { None => self.enumer(r, n, a, b)?, x => x },
            Hash(h) => match self.hash_m(r, h, n, a, b)? { None => self.enumer(r, n, a, b)?, x => x }, Set(h) => match self.set_m(r, h, n, a, b)? { None => self.enumer(r, n, a, b)?, x => x },
            Vec2(v) => self.vector(r, v, n, a)?, Range(q) => match self.range_m(r, q, n, a, b)? { None => self.enumer(r, n, a, b)?, x => x }, Enum(e) => match self.enum_m(e, n, a, b)? { None => self.enumer(r, n, a, b)?, x => x },
            Proc(p) => self.proc_m(p, n, a)?, Class(c) => self.class_m(r, c, n, a, b)?, Heap(h) => self.heap(r, h, n, a)?, Obj(o) => match self.obj_m(r, o, n, a, b)? { None if self.find(r, Sym2(s::each)).is_some() && n.0 != s::each => self.enumer(r, n, a, b)?, x => x },
            Sym(x) => match n.0 { s::to_proc => { let i = *x; Some(Proc(Rc::new(ProcT { body: PBody::Sym(i), env: None, frame: None, lambda: true, tag: 0, spare: RefCell::new(None) }))) } s::size | s::length => Some(Int(x.str().chars().count() as i64)), s::op_idx | s::upcase | s::downcase | s::start_with_q | s::end_with_q => self.builtin(&Value::str(&x.str()), n, a, b)?, _ => None },
            Regex(x) => match n.0 {
                s::match_q => Some(Bool(match &a[0] { Str(t) => x.is_match(&t.s.borrow()), _ => false })), s::match_ => Some(self.do_match(x, &self.strg(a.get(0))?)?),
                s::op_match => Some(match &a[0] { Str(t) => { let t = t.s.borrow(); match self.do_match(x, &t)? { Match(m) => Int(t[..m.c[0].unwrap().0].chars().count() as i64), _ => Nil } } _ => Nil }), s::source | s::to_s => Some(Value::str(&x.src)), _ => None },
            Match(m) => match n.0 { s::op_idx => Some(match &a[0] { Int(i) => m.g(*i as usize), x => { let n = self.strg(Some(x))?; match m.re.name(&n) { Some(i) => m.g(i), None => return self.err("IndexError", format!("undefined group name: {n}")) } } }), s::captures => Some(Value::arr((1..m.c.len()).map(|i| m.g(i)).collect())), s::to_a => Some(Value::arr((0..m.c.len()).map(|i| m.g(i)).collect())),
                s::pre_match => Some(Value::str(&m.s[..m.c[0].unwrap().0])), s::post_match => Some(Value::str(&m.s[m.c[0].unwrap().1..])), s::begin => Some(Int(m.s[..m.c[self.int(a.get(0))? as usize].unwrap().0].chars().count() as i64)), _ => None },
            Nil => match n.0 { s::to_a => Some(Value::arr(vec![])), s::to_i => Some(Int(0)), s::to_f => Some(Float(0.0)), s::to_h => Some(Value::hash(OMap::default())), s::op_and => Some(Bool(false)), s::op_or => Some(Bool(a[0].truthy())), _ => None },
            Z3(x) => self.z3_method(r, x, n, a)?, Dec(d) => self.dec_method(r, d, n, a)?,
            Bool(x) => match n.0 { s::to_i => Some(Int(*x as i64)), s::op_and => Some(Bool(*x && a[0].truthy())), s::op_or => Some(Bool(*x || a[0].truthy())), s::op_xor => Some(Bool(*x != a[0].truthy())), _ => None },
        };
        if x.is_some() { return Ok(x); }
        self.object(r, n, a, b)
    }

    /// Methods every value has.
    fn object(&self, r: &Value, n: Id, a: &[Value], b: Blk) -> Opt {
        ok!(match n.0 {
            s::present_q => Bool(!self.blank(r)?), s::blank_q => Bool(self.blank(r)?), s::presence => if self.blank(r)? { Nil } else { r.clone() }, s::nil_q => Bool(matches!(r, Nil)),
            s::to_d if matches!(r, Str(_) | Int(_) | Big(_) | Float(_)) => self.dec_new(r)?,
            s::to_json => Value::string(self.json(r)?),
            s::to_s => Value::string(self.to_s(r)?), s::inspect => Value::string(self.inspect(r)?), s::class => Class(self.class_of(r).clone()),
            s::op_eq => Bool(self.eq(r, &a[0])?), s::eql_q | s::equal_q => Bool(r == &a[0]), s::op_ne => Bool(!self.eq(r, &a[0])?), s::op_eqq => Bool(self.case_eq(r, &a[0])?), s::op_not => Bool(!r.truthy()), s::op_match => Nil,
            s::op_cmp => match self.cmp_opt(r, &a[0])? { Some(o) => Int(o as i64), None => Nil },
            s::op_lt | s::op_gt | s::op_le | s::op_ge if matches!(r, Obj(_) | Str(_)) => { let o = self.cmp(r, &a[0])?; Bool(match n.0 { s::op_lt => o.is_lt(), s::op_gt => o.is_gt(), s::op_le => o.is_le(), _ => o.is_ge() }) }
            s::between_q => Bool(self.cmp(r, &a[0])?.is_ge() && self.cmp(r, &a[1])?.is_le()), s::clamp => { let (lo, hi) = if let Range(q) = &a[0] { (q.0.clone(), q.1.clone()) } else { (a[0].clone(), a[1].clone()) }; if self.cmp(r, &lo)?.is_lt() { lo } else if self.cmp(r, &hi)?.is_gt() { hi } else { r.clone() } }
            s::hash => { let mut f = Fx::default(); std::hash::Hash::hash(r, &mut f); Int((std::hash::Hasher::finish(&f) >> 2) as i64) }
            s::object_id => Int(match r { Int(i) => 2 * i + 1, Obj(o) => Rc::as_ptr(o) as usize as i64, Arr(o) => Rc::as_ptr(o) as usize as i64, Str(o) => Rc::as_ptr(o) as usize as i64, _ => 8 }),
            s::is_a_q | s::kind_of_q | s::instance_of_q => { let Class(c) = &a[0] else { return self.err("TypeError", "class or module required") }; Bool(match r { Class(_) => c.id == k::CLASS as u32 || c.id == 0, _ => { let mut l = vec![]; self.mro(self.class_of(r), &mut l); l.iter().any(|x| x.id == c.id) } }) }
            s::dup | s::clone => self.dup(r), s::deep_dup => self.deep_dup(r), s::itself | s::freeze => { if n.0 == s::freeze { match r { Vec2(v) => v.frozen.set(true), Str(t) => t.frozen.set(true), _ => {} } } r.clone() } s::frozen_q => Bool(match r { Vec2(v) => v.frozen.get(), Str(t) => t.frozen.get(), _ => false }),
            s::then | s::yield_self => self.call1(self.need(b)?, r.clone())?, s::tap => { self.call1(self.need(b)?, r.clone())?; r.clone() }
            s::in_q => self.send(&a[0], Sym2(s::include_q), std::slice::from_ref(r), None)?,
            s::send | s::public_send | s::__send__ => { let m = if let Some(Sym(m)) = a.get(0) { *m } else { intern(&self.strg(a.get(0))?) }; self.send_any(r, m, &a[1..], b)? }
            s::try_ => { if let Nil = r { Nil } else { let m = intern(&self.strg(a.get(0))?); if self.responds(r, m)? { self.send(r, m, &a[1..], b)? } else { Nil } } }
            s::respond_to_q => Bool(self.responds(r, intern(&self.strg(a.get(0))?))?),
            s::method => { let m = intern(&self.strg(a.get(0))?); let r = r.clone(); Proc(ProcT::native(move |i, a| i.send_any(&r, m, a, None))) }
            s::instance_variable_get => self.iv_get(r, intern(self.strg(a.get(0))?.trim_start_matches('@'))), s::instance_variable_set => { self.iv_set(r, intern(self.strg(a.get(0))?.trim_start_matches('@')), a[1].clone())?; a[1].clone() }
            s::instance_variables => match r { Obj(o) => Value::arr(o.iv.borrow().iter().map(|x| Value::sym(&format!("@{}", x.0.str()))).collect()), _ => Value::arr(vec![]) },
            s::instance_eval | s::instance_exec => match (a.get(0), b) { (Some(Str(t)), None) => { let t = t.s.borrow().string(); self.run_eval(&t, r, match r { Class(c) => c, _ => self.class_of(r) }, &[], None, !matches!(r, Class(_)))? } (_, Some(b)) => self.call_self(b, r, None, if a.is_empty() { std::slice::from_ref(r) } else { a })?, _ => return self.err("ArgumentError", "no block given") },
            s::to_enum | s::each_entry => mk_enum(r.clone(), if a.is_empty() { Sym2(s::each) } else { intern(&self.strg(a.get(0))?) }, vec![]),
            s::instance_variable_defined_q => Bool(!matches!(self.iv_get(r, intern(self.strg(a.get(0))?.trim_start_matches('@'))), Nil)),
            _ => return Ok(None),
        })
    }
    fn send_any(&self, r: &Value, m: Id, a: &[Value], b: Blk) -> Res { if self.find(r, m).is_none() { if let Class(_) | Obj(_) = r { let fr = Rc::new(Frame { self_: r.clone(), cref: self.core[0].clone(), block: None, id: self.id(), meth: None, args: vec![], public_def: true }); if let Some(v) = self.kernel(m, a, b, &fr)? { return Ok(v); } } } self.send(r, m, a, b) }
    fn responds(&self, r: &Value, m: Id) -> Res<bool> {
        if self.find(r, m).is_some() { return Ok(true); }
        Ok(match r { Vec2(_) => matches!(m.0, s::x | s::y | s::to_vec | s::to_a), Str(_) => matches!(m.0, s::to_vec | s::to_vec3 | s::to_range | s::size | s::to_i | s::to_sym | s::upcase | s::each_char), Int(_) => matches!(m.0, s::to_range | s::to_vec | s::to_vec3 | s::to_i | s::to_f | s::times), Arr(_) => matches!(m.0, s::to_vec | s::to_vec3 | s::to_range | s::each | s::map | s::to_a | s::size | s::first), Hash(_) | Set(_) | Range(_) => matches!(m.0, s::each | s::map | s::to_a | s::size | s::first), Proc(_) => m.0 == s::call, Obj(o) => o.class.struct_fields().map_or(false, |f| f.contains(&m)), _ => false })
    }

    // ---- numbers
    fn num(&self, r: &Value, n: Id, a: &[Value], b: Blk) -> Opt {
        let arith = matches!(n.0, s::op_add | s::op_sub | s::op_mul | s::op_div | s::op_mod | s::modulo | s::op_pow | s::pow | s::op_lt | s::op_gt | s::op_le | s::op_ge | s::fdiv | s::div | s::divmod);
        if arith {
            let Some(q) = a.get(0) else { return self.err("ArgumentError", "wrong number of arguments") };
            if let Z3(_) = q { return self.z3_op(n, r, q).map(Some); }
            if let Dec(_) = q { return self.dec_op(n, r, q).map(Some); }
            if let (Some(Int(_) | Big(_)), s::pow) = (a.get(1), n.0) { ok!(self.pow_mod(r, q, &a[1])?) }
            if let (Int(x), Int(y)) = (r, q) {
                let (x, y) = (*x, *y);
                if y == 0 && matches!(n.0, s::op_div | s::op_mod | s::modulo | s::div | s::divmod) { return self.err("ZeroDivisionError", "divided by 0"); }
                let fl = |x: i64, y: i64| { let q = x.wrapping_div(y); if x % y != 0 && ((x < 0) != (y < 0)) { q - 1 } else { q } };
                let md = |x: i64, y: i64| { let m = x.wrapping_rem(y); if m != 0 && ((m < 0) != (y < 0)) { m + y } else { m } };
                let v = match n.0 {
                    s::op_add => x.checked_add(y), s::op_sub => x.checked_sub(y), s::op_mul => x.checked_mul(y), s::op_div | s::div => Some(fl(x, y)), s::op_mod | s::modulo => Some(md(x, y)),
                    s::op_pow | s::pow => { if y < 0 { ok!(Float((x as f64).powi(y as i32))) } else { x.checked_pow(y.min(u32::MAX as i64) as u32) } }
                    s::op_lt => ok!(Bool(x < y)), s::op_gt => ok!(Bool(x > y)), s::op_le => ok!(Bool(x <= y)), s::op_ge => ok!(Bool(x >= y)), s::fdiv => ok!(Float(x as f64 / y as f64)), _ => ok!(Value::arr(vec![Int(fl(x, y)), Int(md(x, y))])),
                };
                return match v { Some(v) => Ok(Some(Int(v))), None => self.big_op(n, r, q).map(Some) };
            }
            if big(r).is_some() && big(q).is_some() { return self.big_op(n, r, q).map(Some); }
            let (Some(x), Some(y)) = (float(r), float(q)) else {
                if matches!(n.0, s::op_lt | s::op_gt | s::op_le | s::op_ge) { return self.err("ArgumentError", format!("comparison of {} with {} failed", self.class_of(r).name.str(), self.inspect(q)?)); }
                return self.err("TypeError", format!("{} can't be coerced into {}", self.inspect(q)?, self.class_of(r).name.str()));
            };
            ok!(match n.0 { s::op_add => Float(x + y), s::op_sub => Float(x - y), s::op_mul => Float(x * y), s::op_div | s::fdiv => Float(x / y), s::op_mod | s::modulo => Float(x - y * (x / y).floor()), s::op_pow | s::pow => Float(x.powf(y)), s::op_lt => Bool(x < y), s::op_gt => Bool(x > y), s::op_le => Bool(x <= y), s::op_ge => Bool(x >= y), s::div => self.from_float((x / y).floor())?, _ => Value::arr(vec![self.from_float((x / y).floor())?, Float(x - y * (x / y).floor())]) });
        }
        if let Float(f) = r {
            let f = *f;
            let digits = |g: fn(f64) -> f64| -> Res { match a.get(0) { Some(Int(d)) if *d > 0 => { let p = 10f64.powi(*d as i32); Ok(Float(g(f * p) / p)) } _ => self.from_float(g(f)) } };
            ok!(match n.0 { s::floor => digits(f64::floor)?, s::ceil => digits(f64::ceil)?, s::round => digits(f64::round)?, s::to_i | s::truncate | s::to_int => self.from_float(f)?, s::to_f => r.clone(), s::abs => Float(f.abs()), s::abs2 => Float(f * f), s::op_neg => Float(-f), s::nan_q => Bool(f.is_nan()), s::infinite_q => if f.is_infinite() { Int(if f > 0.0 { 1 } else { -1 }) } else { Nil }, s::finite_q => Bool(f.is_finite()), s::zero_q => Bool(f == 0.0), s::positive_q => Bool(f > 0.0), s::negative_q => Bool(f < 0.0), s::integer_q => Bool(false), _ => return Ok(None) });
        }
        if let Big(b) = r { return self.big_method(r, b, n, a); }
        let Int(i) = r else { return Ok(None) }; let i = *i;
        if a.len() == 1 && matches!(n.0, s::op_and | s::op_or | s::op_xor | s::gcd | s::lcm | s::op_shl) && (matches!(a[0], Big(_)) || n.0 == s::op_shl || n.0 == s::lcm) { if big(&a[0]).is_some() { return self.big_op(n, r, &a[0]).map(Some); } }
        ok!(match n.0 {
            s::times => { let Some(b) = b else { return self.enumtr(r, n, a) }; for x in 0..i { self.run_block(b, &[Int(x)])?; } r.clone() }
            s::upto | s::downto => { let Some(b) = b else { return self.enumtr(r, n, a) }; let e = self.int(a.get(0))?; let mut x = i; if n.0 == s::upto { while x <= e { self.run_block(b, &[Int(x)])?; x += 1; } } else { while x >= e { self.run_block(b, &[Int(x)])?; x -= 1; } } r.clone() }
            s::step => { let Some(b) = b else { return self.enumtr(r, n, a) }; let (e, st) = (self.int(a.get(0))?, if a.len() > 1 { self.int(a.get(1))? } else { 1 }); let mut x = i; while if st > 0 { x <= e } else { x >= e } { self.call1(b, Int(x))?; x += st; } r.clone() }
            s::to_i | s::to_int | s::floor | s::ceil | s::truncate => r.clone(), s::round => match a.get(0) { Some(Int(d)) if *d < 0 => { let p = 10i64.pow(-*d as u32); Int((i as f64 / p as f64).round() as i64 * p) } _ => r.clone() }, s::to_f => Float(i as f64), s::abs => match i.checked_abs() { Some(x) => Int(x), None => self.big_op(Sym2(s::op_mul), r, &Int(-1))? }, s::abs2 => self.big_op(Sym2(s::op_mul), r, r)?, s::op_neg => match i.checked_neg() { Some(x) => Int(x), None => self.big_op(Sym2(s::op_mul), r, &Int(-1))? }, s::op_inv => Int(!i),
            s::to_s | s::inspect => if let Some(Int(b)) = a.get(0) { radix_text(i, *b) } else { int_text(i) },
            s::chr => Value::string(char::from_u32(i as u32).unwrap_or('?').to_string()), s::ord => r.clone(), s::zero_q => Bool(i == 0), s::positive_q => Bool(i > 0), s::negative_q => Bool(i < 0), s::nonzero_q => if i == 0 { Nil } else { r.clone() }, s::even_q => Bool(i % 2 == 0), s::odd_q => Bool(i % 2 != 0), s::integer_q => Bool(true), s::size => Int(8),
            s::succ | s::next => self.add(r, &Int(1))?, s::pred => self.add(r, &Int(-1))?, s::gcd => Int(gcd(i, self.int(a.get(0))?)), s::lcm => return self.err("TypeError", "integer expected"),
            s::digits => { let mut v = vec![]; let mut x = i.abs(); loop { v.push(Int(x % 10)); x /= 10; if x == 0 { break; } } Value::arr(v) }
            s::op_and => Int(i & self.int(a.get(0))?), s::op_or => Int(i | self.int(a.get(0))?), s::op_xor => Int(i ^ self.int(a.get(0))?), s::op_shl => return self.err("TypeError", "integer expected"), s::op_shr => Int(i >> self.int(a.get(0))?.min(63)), s::op_idx => Int(i >> self.int(a.get(0))?.min(63) & 1), s::bit_length => Int(64 - i.leading_zeros() as i64),
            s::to_range => Range(Rc::new((r.clone(), r.clone(), false))), s::to_vec => Value::vi(i, i), s::multiple_of_q => Bool(i % self.int(a.get(0))? == 0), s::to_sym => Nil,
            _ => return Ok(None),
        })
    }

    // ---- strings
    fn sub_str(&self, t: &StrT, i: i64, len: i64) -> Option<String> {
        let b = t.s.borrow();
        if t.is_ascii() { let n = b.len() as i64; let i = if i < 0 { i + n } else { i }; if i < 0 || i > n || len < 0 { return None; } return Some(b[i as usize..(i + len).min(n) as usize].to_string()); }
        let n = b.chars().count() as i64; let i = if i < 0 { i + n } else { i }; if i < 0 || i > n || len < 0 { return None; }
        Some(b.chars().skip(i as usize).take(len as usize).collect())
    }
    fn slen(&self, t: &StrT) -> i64 { if t.is_ascii() { t.s.borrow().len() as i64 } else { t.s.borrow().chars().count() as i64 } }
    /// Range to (start, length) for a collection of `n` elements.
    pub fn span(&self, q: &(Value, Value, bool), n: i64) -> Res<Option<(i64, i64)>> {
        let a = match &q.0 { Nil => 0, x => self.int(Some(x))? }; let e = match &q.1 { Nil => n - 1, x => { let e = self.int(Some(x))?; let e = if e < 0 { e + n } else { e }; if q.2 { e - 1 } else { e } } };
        let a = if a < 0 { a + n } else { a }; if a < 0 || a > n { return Ok(None); }
        Ok(Some((a, (e.min(n - 1) - a + 1).max(0))))
    }
    fn expand(&self, rep: &str, m: &MatchObj, o: &mut String) {
        let c: Vec<char> = rep.chars().collect(); let mut i = 0;
        while i < c.len() {
            if c[i] == '\\' && i + 1 < c.len() {
                if let Some(d) = c[i + 1].to_digit(10) { if let Str(t) = m.g(d as usize) { o.push_str(&t.s.borrow()); } i += 2; continue; }
                if c[i + 1] == 'k' && c.get(i + 2) == Some(&'<') { let e = (i + 3..c.len()).find(|j| c[*j] == '>').unwrap_or(c.len() - 1); let nm: String = c[i + 3..e].iter().collect(); if let Some(g) = m.re.name(&nm) { if let Str(t) = m.g(g) { o.push_str(&t.s.borrow()); } } i = e + 1; continue; }
                if c[i + 1] == '\\' { o.push('\\'); i += 2; continue; }
            }
            o.push(c[i]); i += 1;
        }
    }
    fn gsub(&self, t: &str, a: &[Value], b: Blk, all: bool) -> Res<String> {
        let re = match a.get(0) { Some(Regex(r)) => r.clone(), Some(Str(p)) => { let p = p.s.borrow(); if let (Some(Str(q)), true) = (a.get(1), b.is_none()) { let q = q.s.borrow(); if !q.contains('\\') { return Ok(if all { t.replace(&**p, &q) } else { crate::find::replace_first(t, &p, &q) }); } } match self.regex(&crate::regex::escape(&p), "")? { Regex(r) => r, _ => unreachable!() } } _ => return self.err("TypeError", "wrong pattern type") };
        let ms = if all { re.all(t) } else { re.at(t, 0).into_iter().collect() };
        let (mut o, mut p) = (String::new(), 0);
        for c in ms {
            let (x, y) = c[0].unwrap(); o.push_str(&t[p..x]); p = y;
            let m = Rc::new(MatchObj { re: re.clone(), s: t.into(), c }); *self.last.borrow_mut() = Match(m.clone());
            match (a.get(1), b) { (Some(Str(q)), _) => { let q = q.s.borrow().string(); self.expand(&q, &m, &mut o); } (Some(Hash(h)), _) => { let v = h.m.borrow().get(&m.g(0)).cloned().unwrap_or(Nil); self.to_s_into(&v, &mut o)?; } (_, Some(b)) => { let v = self.call1(b, m.g(0))?; self.to_s_into(&v, &mut o)?; } _ => return self.err("ArgumentError", "wrong number of arguments") }
        }
        o.push_str(&t[p..]);
        Ok(o)
    }
    fn split(&self, t: &str, a: &[Value]) -> Res<Vec<String>> {
        let lim = if let Some(Int(l)) = a.get(1) { *l } else { 0 };
        let mut v: Vec<String> = match a.get(0) {
            None | Some(Nil) => t.split_whitespace().map(|x| x.into()).collect(),
            Some(Str(p)) => { let p = p.s.borrow(); if &**p == " " { if lim > 0 { let mut o = vec![]; let mut r = t.trim_start(); while (o.len() as i64) < lim - 1 { match r.find(char::is_whitespace) { Some(i) => { o.push(r[..i].to_string()); r = r[i..].trim_start(); } None => break } } o.push(r.into()); o } else { t.split_whitespace().map(|x| x.into()).collect() } } else if p.is_empty() { t.chars().map(|c| c.to_string()).collect() } else if lim > 0 { t.splitn(lim as usize, &**p).map(|x| x.into()).collect() } else { t.split(&**p).map(|x| x.into()).collect() } }
            Some(Regex(r)) => { let (mut o, mut p) = (vec![], 0); for c in r.all(t) { if lim > 0 && o.len() as i64 >= lim - 1 { break; } let (x, y) = c[0].unwrap(); if y == x { if x == 0 || x >= t.len() { continue; } } o.push(t[p..x].to_string()); for g in c.iter().skip(1).flatten() { o.push(t[g.0..g.1].into()); } p = y; } o.push(t[p..].into()); o }
            _ => return self.err("TypeError", "wrong argument type for split"),
        };
        if lim == 0 { while v.last().map_or(false, |x| x.is_empty()) { v.pop(); } }
        Ok(v)
    }
    fn string(&self, r: &Value, t: &Rc<StrT>, n: Id, a: &[Value], b: Blk) -> Opt {
        let st = |x: String| Ok(Some(Value::string(x)));
        let strs = |l: Vec<String>| Value::arr(l.into_iter().map(Value::string).collect());
        let nm = n.0;
        if t.frozen.get() && (matches!(nm, s::op_shl | s::concat | s::op_idxset | s::insert | s::prepend | s::replace | s::clear) || n.str().ends_with('!') && nm != s::op_not) { return self.err("RuntimeError", format!("can't modify frozen String: {}", self.inspect(r)?)); }
        // bang variants replace the content and return nil if nothing changed
        if matches!(nm, s::gsub_x | s::sub_x | s::upcase_x | s::downcase_x | s::reverse_x | s::strip_x | s::chomp_x | s::tr_x | s::delete_x | s::squeeze_x | s::succ_x | s::next_x | s::capitalize_x) {
            let base = n.str(); let v = self.string(r, t, intern(&base[..base.len() - 1]), a, b)?.unwrap(); let Str(x) = &v else { ok!(v) }; let x = x.s.borrow().string();
            if *x == **t.s.borrow() { ok!(Nil) } *t.s.borrow_mut() = (x).into(); t.touch(); ok!(r.clone());
        }
        ok!(match nm {
            s::to_s | s::to_str => r.clone(), s::dump => Value::string(self.inspect(r)?), s::to_sym => Value::sym(&t.s.borrow()), s::size | s::length => Int(self.slen(t)), s::empty_q => Bool(t.s.borrow().is_empty()),
            s::to_i => { let b = if a.is_empty() { 10 } else { self.int(a.get(0))? as u32 }; to_int(&t.s.borrow(), b) }
            s::hex => to_int(&t.s.borrow(), 16), s::to_f => { let b = t.s.borrow(); let x = b.trim(); let e = (0..=x.len()).rev().find(|i| x.is_char_boundary(*i) && x[..*i].parse::<f64>().is_ok()).unwrap_or(0); Float(x[..e].parse().unwrap_or(0.0)) }
            s::op_add => { let Some(Str(q)) = a.get(0) else { return self.err("TypeError", format!("no implicit conversion of {} into String", self.inspect(a.get(0).unwrap_or(&Nil))?)) }; Value::string(crate::text::join(&t.s.borrow(), &q.s.borrow())) }
            s::op_mul => Value::string(t.s.borrow().repeat(self.int(a.get(0))?.max(0) as usize)),
            s::op_shl | s::concat => { t.touch(); for x in a { let x = if let Int(i) = x { char::from_u32(*i as u32).unwrap_or('?').to_string() } else { self.strg(Some(x))? }; t.s.borrow_mut().push_str(&x); } t.touch(); r.clone() }
            s::op_mod => { let l = if let Arr(l) = &a[0] { l.borrow().to_vec() } else { a.to_vec() }; Value::string(self.format(&t.s.borrow(), &l)?) }
            s::op_eq | s::op_eqq | s::eql_q => Bool(r == &a[0]),
            s::op_match => match &a[0] { Regex(_) => return self.builtin(&a[0], n, std::slice::from_ref(r), None), _ => Nil },
            s::match_ | s::match_q => { let re = match &a[0] { Regex(x) => x.clone(), x => match self.regex(&self.strg(Some(x))?, "")? { Regex(x) => x, _ => unreachable!() } }; if nm == s::match_q { Bool(re.is_match(&t.s.borrow())) } else { self.do_match(&re, &t.s.borrow())? } }
            s::op_idx | s::slice => match (&a[0], a.get(1)) {
                (Int(i), None) => { let l = self.slen(t); let i = if *i < 0 { *i + l } else { *i }; if i < 0 || i >= l { Nil } else { Value::string(self.sub_str(t, i, 1).unwrap()) } }
                (Int(i), Some(l)) => self.sub_str(t, *i, self.int(Some(l))?).map_or(Nil, |x| Value::part(x, t)),
                (Range(q), _) => match self.span(q, self.slen(t))? { Some((i, l)) => self.sub_str(t, i, l).map_or(Nil, |x| Value::part(x, t)), None => Nil },
                (Regex(x), g) => match self.do_match(x, &t.s.borrow())? { Match(m) => match g { Some(Int(g)) => m.g(*g as usize), Some(x) => m.re.name(&self.strg(Some(x))?).map_or(Nil, |i| m.g(i)), None => m.g(0) }, _ => Nil },
                (Str(p), _) => if t.s.borrow().contains(&**p.s.borrow()) { a[0].clone() } else { Nil }, (x, _) => return self.err("TypeError", format!("no implicit conversion of {} into Integer", self.inspect(x)?)),
            },
            s::op_idxset => { let v = self.strg(a.last())?; let (i, l) = match &a[0] { Int(i) => { let n = self.slen(t); (if *i < 0 { *i + n } else { *i }, if a.len() == 3 { self.int(a.get(1))? } else { 1 }) } Range(q) => match self.span(q, self.slen(t))? { Some(x) => x, None => return self.err("IndexError", "out of range") }, x => { let p = self.strg(Some(x))?; let y = t.s.borrow().replacen(&p, &v, 1); *t.s.borrow_mut() = (y).into(); t.touch(); ok!(a.last().unwrap().clone()) } }; if i < 0 || i > self.slen(t) { return self.err("IndexError", format!("index {i} out of string")); } let c: Vec<char> = t.s.borrow().chars().collect(); let i = i as usize; let y: String = c[..i].iter().copied().chain(v.chars()).chain(c[(i + l as usize).min(c.len())..].iter().copied()).collect(); *t.s.borrow_mut() = (y).into(); t.touch(); a.last().unwrap().clone() }
            s::split => strs(self.split(&t.s.borrow(), a)?), s::lines => strs(self.split(&t.s.borrow(), &[Value::str("\n")])?), s::blocks => strs(self.split(&t.s.borrow(), &[Value::str("\n\n")])?),
            s::chars => { let c = t.s.borrow(); Value::arr(c.chars().map(|c| { let mut b = [0; 4]; Value::str(c.encode_utf8(&mut b)) }).collect()) }
            s::bytes => Value::arr(t.s.borrow().bytes().map(|b| Int(b as i64)).collect()), s::each_char => { let Some(b) = b else { return self.enumtr(r, n, a) }; let x = t.clone(); let x = if t.frozen.get() { x } else { let Str(y) = Value::string(x.s.borrow().string()) else { unreachable!() }; y }; let x = x.s.borrow(); for c in x.chars() { self.run_item(b, char_text(c), None)?; } r.clone() }
            s::each_line => { let Some(b) = b else { return self.enumtr(r, n, a) }; for l in self.split(&t.s.borrow().string(), &[Value::str("\n")])? { self.call1(b, Value::string(l))?; } r.clone() }
            s::ints => { let x = t.s.borrow(); let c = x.as_bytes(); let (mut v, mut i) = (vec![], 0); while i < c.len() { if c[i].is_ascii_digit() || c[i] == b'-' && i + 1 < c.len() && c[i + 1].is_ascii_digit() { let st = i; i += 1; while i < c.len() && c[i].is_ascii_digit() { i += 1; } match x[st..i].parse() { Ok(n) => v.push(Int(n)), Err(_) => v.push(to_int(&x[st..i], 10)) } } else { i += 1; } } Value::arr(v) }
            s::words | s::tokens => { let x = t.s.borrow(); let w = nm == s::words; let mut v = vec![]; for p in x.split(|c: char| !(c.is_alphanumeric() || c == '_')) { if !p.is_empty() && (!w || p.chars().all(|c| c.is_ascii_alphabetic())) { v.push(Value::str(p)); } } Value::arr(v) }
            s::halve => { let c = self.slen(t); Value::arr(vec![Value::string(self.sub_str(t, 0, c / 2).unwrap()), Value::string(self.sub_str(t, c / 2, c).unwrap())]) }
            s::to_2d => Value::arr(t.s.borrow().split('\n').map(|l| Value::arr(l.chars().map(|c| char_text(c)).collect())).collect()),
            s::to_map => { let mut m = OMap::default(); for (y, l) in t.s.borrow().split('\n').enumerate() { for (x, c) in l.chars().enumerate() { m.insert(Value::vi(x as i64, y as i64), char_text(c)); } } Hash(Rc::new(HashObj::new(m, true))) }
            s::to_vec => { let x = t.s.borrow(); let mut p = x.split('_').map(|s| to_i(s, 10).unwrap_or(0)); let (x, y) = (p.next().unwrap_or(0), p.next().unwrap_or(0)); Value::vi(x, y) }
            s::shortest_sequence_size => { let c: Vec<char> = t.s.borrow().chars().collect(); let mut o = Nil; 'len: for l in 1..=c.len() { let mut f = c[..l].to_vec(); for (i, x) in c.iter().enumerate().skip(l) { let y = &mut f[i % l]; if *x == *y || *x == '?' { continue; } if *y == '?' { *y = *x; } else { continue 'len; } } o = Int(l as i64); break; } o }
            s::is_number_q => { let x = t.s.borrow(); let y = x.strip_prefix('-').unwrap_or(&x); Bool(!y.is_empty() && y.bytes().all(|c| c.is_ascii_digit())) }
            s::include_q => Bool(t.s.borrow().contains(&self.strg(a.get(0))?)), s::exclude_q => Bool(!t.s.borrow().contains(&self.strg(a.get(0))?)),
            s::start_with_q | s::starts_with_q => { let x = t.s.borrow(); let mut h = false; for p in a { h |= match p { Regex(r) => r.at(&x, 0).map_or(false, |c| c[0].unwrap().0 == 0), Str(p) => x.starts_with(&**p.s.borrow()), p => x.starts_with(&self.strg(Some(p))?) }; } Bool(h) }
            s::end_with_q | s::ends_with_q => { let mut h = false; for p in a { h |= t.s.borrow().ends_with(&self.strg(Some(p))?); } Bool(h) }
            s::index | s::rindex => { let x = t.s.borrow(); if let (Some(Int(c)), s::index) = (a.get(1), nm) { if *c > 0 && *c > self.slen(t) { ok!(Nil) } } let off = if a.len() > 1 { let c = self.int(a.get(1))?; let c = if c < 0 { c + self.slen(t) } else { c }; if t.is_ascii() { (c.max(0) as usize).min(x.len()) } else { x.char_indices().nth(c.max(0) as usize).map_or(x.len(), |p| p.0) } } else if nm == s::index { 0 } else { x.len() };
                let p = match &a[0] { Regex(r) => if nm == s::index { r.at(&x, off).map(|c| c[0].unwrap().0) } else { r.all(&x).last().map(|c| c[0].unwrap().0) }, p => { let p = self.strg(Some(p))?; if nm == s::index { crate::find::find(&x[off..], &p).map(|i| i + off) } else { { let mut e = (off + p.len()).min(x.len()); while !x.is_char_boundary(e) { e -= 1; } crate::find::rfind(&x[..e], &p) } } } };
                p.map_or(Nil, |p| Int(if t.is_ascii() { p } else { x[..p].chars().count() } as i64)) }
            s::scan => { let x = t.s.borrow().string(); let re = match &a[0] { Regex(r) => r.clone(), p => match self.regex(&crate::regex::escape(&self.strg(Some(p))?), "")? { Regex(r) => r, _ => unreachable!() } }; let mut v = vec![]; for c in re.all(&x) { let m = MatchObj { re: re.clone(), s: String::new(), c }; let g = |i: usize| m.c[i].map_or(Nil, |(p, q)| Value::str(&x[p..q])); let e = if m.c.len() > 1 { Value::arr((1..m.c.len()).map(g).collect()) } else { g(0) }; if let Some(b) = b { *self.last.borrow_mut() = Match(Rc::new(MatchObj { re: re.clone(), s: x.clone(), c: m.c.clone() })); self.call1(b, e)?; } else { v.push(e); } } if b.is_some() { r.clone() } else { Value::arr(v) } }
            s::gsub => return st(self.gsub(&t.s.borrow().string(), a, b, true)?), s::sub => { if let ([Str(p), Str(q)], None) = (a, b) { let q = q.s.borrow(); if !q.contains('\\') { let x = crate::find::replace_first(&t.s.borrow(), &p.s.borrow(), &q); return Ok(Some(if t.is_ascii() && q.is_ascii() { Value::ascii(x) } else { Value::string(x) })); } } return st(self.gsub(&t.s.borrow().string(), a, b, false)?) },
            s::tr | s::tr_s => { let ((neg, f), (_, to)) = (tr_set(&self.strg(a.get(0))?), tr_set(&self.strg(a.get(1))?)); Value::string(t.s.borrow().chars().filter_map(|c| match f.iter().position(|x| *x == c) { Some(i) if !neg => if to.is_empty() { None } else { Some(*to.get(i).unwrap_or(to.last().unwrap())) }, None if neg => to.last().copied(), _ => Some(c) }).collect::<String>()) }
            s::delete => { let (neg, f) = tr_set(&self.strg(a.get(0))?); Value::string(t.s.borrow().chars().filter(|c| f.contains(c) == neg).collect::<String>()) }
            s::count => { let p = self.strg(a.get(0))?; let x = t.s.borrow(); if p.chars().count() > 1 { Int((0..x.len()).filter(|i| x.is_char_boundary(*i) && x[*i..].starts_with(&p)).count() as i64) } else { Int(x.matches(&p).count() as i64) } }
            s::squeeze => { let mut o = String::new(); for c in t.s.borrow().chars() { if !o.ends_with(c) { o.push(c); } } Value::string(o) }
            s::reverse => Value::string(t.s.borrow().chars().rev().collect::<String>()), s::upcase => Value::string(t.s.borrow().to_uppercase()), s::downcase => Value::string(t.s.borrow().to_lowercase()), s::swapcase => Value::string(t.s.borrow().chars().map(|c| if c.is_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() }).collect::<String>()),
            s::capitalize => { let x = t.s.borrow(); let mut c = x.chars(); Value::string(c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())) }
            s::strip => Value::str(t.s.borrow().trim()), s::lstrip => Value::str(t.s.borrow().trim_start()), s::rstrip => Value::str(t.s.borrow().trim_end()), s::squish => Value::string(t.s.borrow().split_whitespace().collect::<Vec<_>>().join(" ")),
            s::chomp => { let x = t.s.borrow(); if a.is_empty() { Value::str(x.strip_suffix("\r\n").or(x.strip_suffix('\n')).unwrap_or(&x)) } else { let p = self.strg(a.get(0))?; Value::str(x.strip_suffix(&*p).unwrap_or(&x)) } }
            s::chop => { let mut x = t.s.borrow().string(); x.pop(); Value::string(x) } s::delete_prefix => { let p = self.strg(a.get(0))?; let x = t.s.borrow(); Value::str(x.strip_prefix(&*p).unwrap_or(&x)) } s::delete_suffix => { let p = self.strg(a.get(0))?; let x = t.s.borrow(); Value::str(x.strip_suffix(&*p).unwrap_or(&x)) }
            s::ord => Int(t.s.borrow().chars().next().map_or(0, |c| c as i64)), s::succ | s::next => Value::string(succ(&t.s.borrow())),
            s::rjust | s::ljust | s::center => { let w = self.int(a.get(0))?; let p: Vec<char> = if a.len() > 1 { self.strg(a.get(1))?.chars().collect() } else { vec![' '] }; let f = (w - self.slen(t)).max(0) as usize; let pad = |n: usize| p.iter().cycle().take(n).collect::<String>(); let x = t.s.borrow(); Value::string(match nm { s::rjust => pad(f) + &x, s::ljust => x.to_string() + &pad(f), _ => pad(f / 2) + &x + &pad(f - f / 2) }) }
            s::insert => { let i = self.int(a.get(0))?; let mut c: Vec<char> = t.s.borrow().chars().collect(); let i = if i < 0 { i + c.len() as i64 + 1 } else { i }; for (j, x) in self.strg(a.get(1))?.chars().enumerate() { c.insert(i as usize + j, x); } *t.s.borrow_mut() = c.into_iter().collect::<String>().into(); t.touch(); r.clone() }
            s::prepend => { let x = self.strg(a.get(0))? + &t.s.borrow(); *t.s.borrow_mut() = (x).into(); t.touch(); r.clone() } s::replace => { let x = self.strg(a.get(0))?; *t.s.borrow_mut() = (x).into(); t.touch(); r.clone() } s::clear => { t.s.borrow_mut().clear(); r.clone() }
            s::partition | s::rpartition => { let p = self.strg(a.get(0))?; let x = t.s.borrow(); match if nm == s::partition { x.find(&p) } else { x.rfind(&p) } { Some(i) => strs(vec![x[..i].into(), p.clone(), x[i + p.len()..].into()]), None => strs(vec![x.to_string(), String::new(), String::new()]) } }
            s::upto => { let q = Range(Rc::new((r.clone(), a[0].clone(), false))); return self.enumer(&q, Sym2(s::each), &[], b); }
            s::upcase_q => Nil, s::casecmp_q => Bool(t.s.borrow().to_lowercase() == self.strg(a.get(0))?.to_lowercase()), s::to_c => Nil,
            _ => return Ok(None),
        })
    }
    pub fn format(&self, f: &str, a: &[Value]) -> Res<String> {
        let c: Vec<char> = f.chars().collect(); let (mut o, mut i, mut ai) = (String::new(), 0, 0);
        while i < c.len() {
            if c[i] != '%' { o.push(c[i]); i += 1; continue; }
            i += 1; if c.get(i) == Some(&'%') { o.push('%'); i += 1; continue; }
            let (mut minus, mut zero, mut plus, mut space) = (false, false, false, false); let mut named = None;
            loop { match c.get(i) { Some('-') => minus = true, Some('0') => zero = true, Some('+') => plus = true, Some(' ') => space = true, Some('<') | Some('{') => { let e = (i..c.len()).find(|j| c[*j] == '>' || c[*j] == '}').unwrap_or(c.len() - 1); let k: String = c[i + 1..e].iter().collect(); let v = if let Some(Hash(h)) = a.last() { h.m.borrow().get(&Value::sym(&k)).cloned().unwrap_or(Nil) } else { Nil }; if c[i] == '{' { o += &self.to_s(&v)?; named = Some(None); i = e + 1; break; } named = Some(Some(v)); i = e; } _ => break } i += 1; }
            if let Some(None) = named { continue; }
            let mut w = 0; while let Some(d) = c.get(i).and_then(|c| c.to_digit(10)) { w = w * 10 + d as usize; i += 1; }
            let mut pr = None; if c.get(i) == Some(&'.') { i += 1; let mut p = 0; while let Some(d) = c.get(i).and_then(|c| c.to_digit(10)) { p = p * 10 + d as usize; i += 1; } pr = Some(p); }
            let k = *c.get(i).unwrap_or(&'s'); i += 1;
            let v = match named { Some(Some(v)) => v, _ => { ai += 1; a.get(ai - 1).cloned().unwrap_or(Nil) } };
            let n = || -> Res<i64> { match &v { Str(s) => Ok(to_i(&s.s.borrow(), 10).unwrap_or(0)), Float(f) => Ok(f.floor() as i64), x => self.int(Some(x)) } };
            let mut t = match k { 'd' | 'i' | 'u' if matches!(v, Big(_)) => self.to_s(&v)?, 'x' | 'b' | 'o' if matches!(v, Big(_)) => { let Big(b) = &v else { unreachable!() }; b.text(match k { 'x' => 16, 'b' => 2, _ => 8 }) } 'd' | 'i' | 'u' => n()?.to_string(), 'x' => radix(n()?, 16), 'X' => radix(n()?, 16).to_uppercase(), 'b' => radix(n()?, 2), 'o' => radix(n()?, 8), 'f' => { let f = match &v { Str(s) => s.s.borrow().parse().unwrap_or(0.0), x => float(x).unwrap_or(0.0) }; format!("{:.*}", pr.unwrap_or(6), f) } 'e' | 'g' => self.to_s(&v)?, 'c' => self.to_s(&v)?, 'p' => self.inspect(&v)?, _ => { let s = self.to_s(&v)?; if let Some(p) = pr { s.chars().take(p).collect() } else { s } } };
            if "dfiu".contains(k) && !t.starts_with('-') { if plus { t.insert(0, '+'); } else if space { t.insert(0, ' '); } }
            let l = t.chars().count(); if l < w { let p = w - l; if minus { t += &" ".repeat(p); } else if zero && k != 's' { let sg = if t.starts_with(['-', '+']) { 1 } else { 0 }; t.insert_str(sg, &"0".repeat(p)); } else { t.insert_str(0, &" ".repeat(p)); } }
            o += &t;
        }
        Ok(o)
    }

    // ---- vector
    fn vector(&self, r: &Value, v: &Vec2T, n: Id, a: &[Value]) -> Opt {
        let (x, y) = (v.x.get(), v.y.get());
        let other = |q: Option<&Value>| -> Res<(Num, Num)> { match q { Some(Vec2(p)) => Ok((p.x.get(), p.y.get())), Some(x) => { let w = self.send(x, Sym2(s::to_vec), &[], None)?; if let Vec2(p) = &w { Ok((p.x.get(), p.y.get())) } else { self.err("TypeError", "vector expected") } } None => self.err("ArgumentError", "wrong number of arguments") } };
        let op = |a: Num, b: Num, n: Id| -> Res<Num> { match Num::of(&self.num(&a.v(), n, &[b.v()], None)?.unwrap()) { Some(x) => Ok(x), None => self.err("RangeError", "vector components are limited to 64 bit") } };
        let vi = |x, y| Value::vec2(x, y); let neg = |a: Num| match a { Num::I(i) => Num::I(-i), Num::F(f) => Num::F(-f) };
        let mv = |dx: i64, dy: i64| -> Opt { Ok(Some(vi(op(x, Num::I(dx), Sym2(s::op_add))?, op(y, Num::I(dy), Sym2(s::op_add))?))) };
        ok!(match n.0 {
            s::x => x.v(), s::y => y.v(), s::op_idx => match &a[0] { Int(0) => x.v(), Int(1) => y.v(), Sym(q) if q.0 == s::x => x.v(), Sym(q) if q.0 == s::y => y.v(), _ => Nil },
            s::x_set_ | s::y_set_ => { let Some(q) = Num::of(&a[0]) else { return self.err("TypeError", "vector components must be numbers") }; if v.frozen.get() { return self.err("RuntimeError", "can't modify this vector, it is a constant or a hash key (use clone)"); } if n.0 == s::x_set_ { v.x.set(q) } else { v.y.set(q) } a[0].clone() }
            s::op_idxset => { let k = match &a[0] { Int(0) => s::x_set_, Int(1) => s::y_set_, Sym(q) if q.0 == s::x => s::x_set_, Sym(q) if q.0 == s::y => s::y_set_, _ => return self.err("IndexError", "a vector only has x and y") }; return self.vector(r, v, Sym2(k), &a[1..]); }
            s::op_add | s::op_sub | s::op_mul | s::op_div | s::op_mod => { let (p, q) = other(a.get(0))?; vi(op(x, p, n)?, op(y, q, n)?) }
            s::op_neg => vi(neg(x), neg(y)), s::manhattan => { let (p, q) = other(a.get(0))?; match (x, y, p, q) { (Num::I(x), Num::I(y), Num::I(p), Num::I(q)) => Int((x - p).abs() + (y - q).abs()), _ => Float((x.f() - p.f()).abs() + (y.f() - q.f()).abs()) } }
            s::euclidean | s::poligon_distance => { let (p, q) = other(a.get(0))?; Float(((x.f() - p.f()).powi(2) + (y.f() - q.f()).powi(2)).sqrt()) } s::magnitude | s::r | s::norm => Float((x.f().powi(2) + y.f().powi(2)).sqrt()), s::magnitude_sq => self.add(&self.num(&x.v(), Sym2(s::op_mul), &[x.v()], None)?.unwrap(), &self.num(&y.v(), Sym2(s::op_mul), &[y.v()], None)?.unwrap())?,
            s::middle => { let (p, q) = other(a.get(0))?; vi(Num::F((x.f() + p.f()) / 2.0), Num::F((y.f() + q.f()) / 2.0)) }
            s::dot => { let (p, q) = other(a.get(0))?; self.add(&op(x, p, Sym2(s::op_mul))?.v(), &op(y, q, Sym2(s::op_mul))?.v())? }
            s::cross => { let (p, q) = other(a.get(0))?; let c = op(op(x, q, Sym2(s::op_mul))?, op(y, p, Sym2(s::op_mul))?, Sym2(s::op_sub))?; match c { Num::I(i) => Int(i.abs()), Num::F(f) => Float(f.abs()) } }
            s::angle_with => { let (p, q) = other(a.get(0))?; let mut g = (p.f() - x.f()).atan2(-(q.f() - y.f())); if g < 0.0 { g += 2.0 * std::f64::consts::PI; } Float(g) }
            s::left => return mv(-1, 0), s::right => return mv(1, 0), s::up => return mv(0, -1), s::down => return mv(0, 1),
            s::rotate_right => vi(neg(y), x), s::rotate_left => vi(y, neg(x)), s::diagonal_pos => vi(y, x), s::diagonal_neg => vi(neg(y), neg(x)),
            s::to_a | s::values | s::deconstruct => Value::arr(vec![x.v(), y.v()]), s::to_vec => r.clone(), s::op_eq | s::eql_q => Bool(r == &a[0]),
            _ => return Ok(None),
        })
    }

    // ---- enumerators
    fn enumtr(&self, r: &Value, n: Id, a: &[Value]) -> Opt { ok!(mk_enum(r.clone(), n, a.to_vec())) }
    fn enum_m(&self, e: &EnumT, n: Id, a: &[Value], b: Blk) -> Opt {
        match n.0 {
            s::with_index | s::each_with_index if b.is_some() && !(e.1 .0 == s::each_with_index) => {
                let b = b.unwrap().clone(); let i = std::cell::Cell::new(if a.is_empty() || matches!(a[0], Nil) { 0 } else { self.int(a.get(0))? });
                let q = ProcT::native(move |t, a| { let x = if a.len() > 1 { Value::arr(a.to_vec()) } else { a.get(0).cloned().unwrap_or(Nil) }; let n = i.get(); i.set(n + 1); t.call(&b, &[x, Int(n)]) });
                ok!(self.send(&e.0, e.1, &e.2, Some(&q))?)
            }
            s::with_object if b.is_some() => { let (b, o) = (b.unwrap().clone(), a[0].clone()); let q = ProcT::native(move |t, a| t.call(&b, &[pair(a[0].clone(), a.get(1).cloned()), o.clone()])); self.send(&e.0, e.1, &e.2, Some(&q))?; ok!(a[0].clone()) }
            s::with_index | s::each_with_index if b.is_none() => self.enumtr(&mk_enum(e.0.clone(), e.1, e.2.clone()), n, a),
            s::size => ok!(Int(self.to_vec(&mk_enum(e.0.clone(), e.1, e.2.clone()))?.len() as i64)),
            s::next | s::peek => {
                let mut st = e.3.borrow_mut(); let cycle = e.1 .0 == s::cycle;
                let v = if let Range(q) = &e.0 { if let (Int(x), Nil) = (&q.0, &q.1) { Some(Int(x + st.1 as i64)) } else { None } } else { None };
                let v = match v { Some(v) => v, None => {
                    if st.0.is_none() { st.0 = Some(self.to_vec(&if cycle { e.0.clone() } else { mk_enum(e.0.clone(), e.1, e.2.clone()) })?); }
                    let l = st.0.as_ref().unwrap(); let i = if cycle && !l.is_empty() { st.1 % l.len() } else { st.1 };
                    match l.get(i) { Some(v) => v.clone(), None => return self.err("StopIteration", "iteration reached an end") }
                } };
                if n.0 == s::next { st.1 += 1; } ok!(v)
            }
            s::rewind => { *e.3.borrow_mut() = Default::default(); ok!(Enum(Rc::new((e.0.clone(), e.1, e.2.clone(), Default::default())))) }
            s::each if b.is_some() => ok!(self.send(&e.0, e.1, &e.2, b)?),
            _ => Ok(None),
        }
    }
    /// Shared by arrays, hashes, sets, ranges and enumerators.
    fn enumer(&self, r: &Value, n: Id, a: &[Value], b: Blk) -> Opt {
        let nm = n.0;
        if b.is_none() && matches!(nm, s::each | s::map | s::flat_map | s::collect | s::select | s::filter | s::reject | s::each_with_index | s::each_index | s::each_slice | s::each_cons | s::group_by | s::partition | s::sort_by | s::filter_map | s::times | s::find_index | s::combination | s::permutation | s::each_entry | s::reverse_each | s::max_by | s::min_by | s::chunk_while | s::slice_when | s::cycle | s::each_key | s::each_pair | s::each_value | s::map_x | s::find | s::detect | s::sum_by) && !(nm == s::find_index && !a.is_empty()) { return self.enumtr(r, n, a); }
        if let (Arr(l), s::sum, None, true) = (r, nm, b, a.is_empty()) { if let Some(t) = crate::interp::int_sum(&l.borrow()) { ok!(Int(t)); } }
        macro_rules! each { ($x:ident, $y:ident, $e:expr) => { self.iter(r, &mut |$x, $y| { $e })? }; }
        let env = RefCell::new(None); let test = |x: Value, y: Option<Value>| -> Res<bool> { match (b, a.get(0)) { (_, Some(p)) => self.case_eq(p, &pair(x, y)), (Some(b), _) => Ok(self.item(b, &mut env.borrow_mut(), x, y)?.truthy()), _ => Ok(y.is_some() || x.truthy()) } };
        ok!(match nm {
            s::each | s::each_entry | s::each_pair => { let b = b.unwrap(); each!(x, y, { self.run_item(b, x, y)?; Ok(true) }); r.clone() }
            s::to_a | s::entries | s::force => Value::arr(self.to_vec(r)?), s::to_set => Value::set_of(self.to_vec(r)?), s::lazy => r.clone(),
            s::map | s::collect => { let b = b.unwrap(); let mut env = None; let mut o = vec![]; each!(x, y, { o.push(self.item(b, &mut env, x, y)?); Ok(true) }); Value::arr(o) }
            s::flat_map => { let b = b.unwrap(); let mut o = vec![]; each!(x, y, { match self.call_item(b, x, y)? { Arr(l) => o.extend(l.borrow().iter().cloned()), v => o.push(v) } Ok(true) }); Value::arr(o) }
            s::filter_map => { let b = b.unwrap(); let mut env = None; let mut o = vec![]; each!(x, y, { let v = self.item(b, &mut env, x, y)?; if v.truthy() { o.push(v); } Ok(true) }); Value::arr(o) }
            s::each_with_index => { let b = b.unwrap(); let mut i = 0; each!(x, y, { self.run_block(b, &[pair(x, y), Int(i)])?; i += 1; Ok(true) }); r.clone() }
            s::each_with_object => { let b = self.need(b)?; each!(x, y, { self.call(b, &[pair(x, y), a[0].clone()])?; Ok(true) }); a[0].clone() }
            s::select | s::filter | s::reject => { let b = b.unwrap(); let mut env = None; let mut o = vec![]; each!(x, y, { if self.item(b, &mut env, x.clone(), y.clone())?.truthy() != (nm == s::reject) { o.push(pair(x, y)); } Ok(true) }); Value::arr(o) }
            s::partition => { let b = b.unwrap(); let (mut p, mut q) = (vec![], vec![]); each!(x, y, { if self.call_item(b, x.clone(), y.clone())?.truthy() { p.push(pair(x, y)) } else { q.push(pair(x, y)) } Ok(true) }); Value::arr(vec![Value::arr(p), Value::arr(q)]) }
            s::find | s::detect => { let b = b.unwrap(); let mut env = None; let mut o = Nil; each!(x, y, { if self.item(b, &mut env, x.clone(), y.clone())?.truthy() { o = pair(x, y); return Ok(false); } Ok(true) }); o }
            s::grep | s::grep_v => { let mut o = vec![]; each!(x, y, { let v = pair(x, y); if self.case_eq(&a[0], &v)? == (nm == s::grep) { o.push(match b { Some(b) => self.call1(b, v)?, None => v }); } Ok(true) }); Value::arr(o) }
            s::find_index | s::index => { let (mut i, mut f) = (0, false); each!(x, y, { f = match a.get(0) { Some(q) => self.eq(&pair(x, y), q)?, None => self.call_item(self.need(b)?, x, y)?.truthy() }; if f { return Ok(false); } i += 1; Ok(true) }); if f { Int(i) } else { Nil } }
            s::any_q | s::many_q => { let mut c = 0; let lim = if nm == s::any_q { 1 } else { 2 }; each!(x, y, { if test(x, y)? { c += 1; } Ok(c < lim) }); Bool(c >= lim) }
            s::all_q => { let mut h = true; each!(x, y, { h = test(x, y)?; Ok(h) }); Bool(h) } s::none_q => { let mut h = true; each!(x, y, { h = !test(x, y)?; Ok(h) }); Bool(h) } s::one_q => { let mut c = 0; each!(x, y, { if test(x, y)? { c += 1; } Ok(c < 2) }); Bool(c == 1) }
            s::count => { let mut env = None; let mut c = 0; each!(x, y, { if match (a.get(0), b) { (Some(q), _) => self.eq(&pair(x, y), q)?, (_, Some(b)) => self.item(b, &mut env, x, y)?.truthy(), _ => true } { c += 1; } Ok(true) }); Int(c) }
            s::sum => { let mut env = None; let mut t = a.get(0).cloned().unwrap_or(Int(0)); each!(x, y, { let v = match b { Some(b) => self.item(b, &mut env, x, y)?, None => pair(x, y) }; t = self.add(&t, &v)?; Ok(true) }); t }
            s::inject | s::reduce => {
                let (mut acc, f) = match a { [x, f] => (Some(x.clone()), Some(f.clone())), [x] if b.is_some() => (Some(x.clone()), None), [f] => (None, Some(f.clone())), _ => (None, None) };
                let f = match f { Some(f) => Some(intern(&self.strg(Some(&f))?)), None => None };
                each!(x, y, { let x = pair(x, y); acc = Some(match acc.take() { None => x, Some(p) => match f { Some(f) if f.0 == s::op_add => self.add(&p, &x)?, Some(f) => self.send(&p, f, &[x], None)?, None => { let b = self.need(b)?; if let PBody::Sym(f) = &b.body { self.send(&p, *f, &[x], None)? } else { self.call(b, &[p, x])? } } } }); Ok(true) });
                acc.unwrap_or(Nil)
            }
            s::mul => { let mut acc: Option<Value> = None; each!(x, y, { let x = pair(x, y); acc = Some(match acc.take() { None => x, Some(p) => self.send(&p, Sym2(s::op_mul), &[x], None)? }); Ok(true) }); acc.unwrap_or(Nil) }
            s::min | s::max | s::minmax | s::minimum | s::maximum => {
                let l = self.to_vec(r)?; if let (Some(Int(c)), None) = (a.get(0), b) { let mut l = l; self.sort(&mut l, None)?; if nm == s::max { l.reverse(); } l.truncate(*c as usize); ok!(Value::arr(l)); }
                let pick = |mx: bool| -> Res { let mut o: Option<&Value> = None; for x in &l { if let Some(p) = o { let c = match b { Some(b) => { let v = self.call(b, &[x.clone(), p.clone()])?; self.cmp(&v, &Int(0))? } None => self.cmp(x, p)? }; if if mx { c.is_gt() } else { c.is_lt() } { o = Some(x); } } else { o = Some(x); } } Ok(o.cloned().unwrap_or(Nil)) };
                if nm == s::minmax { Value::arr(vec![pick(false)?, pick(true)?]) } else { pick(nm == s::max || nm == s::maximum)? }
            }
            s::min_by | s::max_by | s::sort_by | s::minmax_by => {
                let b = self.need(b)?; let mut env = None;
                if a.is_empty() && (nm == s::min_by || nm == s::max_by) {
                    let (mx, own) = (nm == s::max_by, self.redef.get()); let mut o: Option<(Value, Value)> = None;
                    each!(x, y, { let k = self.item(b, &mut env, x.clone(), y.clone())?;
                        let t = match &o { None => true, Some(p) => match (&k, &p.0) { (Int(i), Int(j)) if !own => if mx { i > j } else { i < j }, _ => { let c = self.cmp(&k, &p.0)?; if mx { c.is_gt() } else { c.is_lt() } } } };
                        if t { o = Some((k, pair(x, y))); } Ok(true) });
                    ok!(o.map_or(Nil, |x| x.1));
                }
                let mut l = vec![]; each!(x, y, { l.push((self.item(b, &mut env, x.clone(), y.clone())?, pair(x, y))); Ok(true) });
                { self.sort_keyed(&mut l)?; if nm == s::max_by { l.reverse(); } if nm == s::minmax_by { ok!(Value::arr(vec![l.first().map_or(Nil, |x| x.1.clone()), l.last().map_or(Nil, |x| x.1.clone())])); } if let Some(Int(c)) = a.get(0) { l.truncate(*c as usize); } ok!(Value::arr(l.into_iter().map(|x| x.1).collect())); }
            }
            s::sort => { let mut l = self.to_vec(r)?; self.sort(&mut l, b)?; Value::arr(l) }
            s::group_by => { let b = b.unwrap(); let mut env = None; let mut m = OMap::default(); each!(x, y, { let g = self.item(b, &mut env, x.clone(), y.clone())?; let v = pair(x, y); if let Some(Arr(l)) = m.get(&g) { l.borrow_mut().push(v); } else { m.insert(g, Value::arr(vec![v])); } Ok(true) }); Value::hash(m) }
            s::index_by => { let b = self.need(b)?; let mut m = OMap::default(); each!(x, y, { m.insert(self.call_item(b, x.clone(), y.clone())?, pair(x, y)); Ok(true) }); Value::hash(m) } s::index_with => { let mut m = OMap::default(); each!(x, y, { let v = match b { Some(b) => self.call_item(b, x.clone(), y.clone())?, None => a.get(0).cloned().unwrap_or(Nil) }; m.insert(pair(x, y), v); Ok(true) }); Value::hash(m) }
            s::tally => { let mut m = OMap::default(); each!(x, y, { let x = pair(x, y); let c = if let Some(Int(c)) = m.get(&x) { *c } else { 0 }; m.insert(x, Int(c + 1)); Ok(true) }); Value::hash(m) }
            s::uniq => { let mut env = None; let mut m = OMap::default(); let mut o = vec![]; each!(x, y, { let g = match b { Some(b) => self.item(b, &mut env, x.clone(), y.clone())?, None => pair(x.clone(), y.clone()) }; if !m.has(&g) { m.insert(g, Nil); o.push(pair(x, y)); } Ok(true) }); Value::arr(o) }
            s::to_h => { let mut m = OMap::default(); each!(x, y, { let v = match b { Some(b) => match y { Some(y) => self.call(b, &[x, y])?, None => self.call1(b, x)? }, None => if let Some(d) = a.get(0) { Value::arr(vec![pair(x, y), d.clone()]) } else { pair(x, y) } }; match &v { Arr(l) if l.borrow().len() == 2 => { let l = l.borrow(); m.insert(l[0].clone(), l[1].clone()); } _ => return self.err("TypeError", "to_h expects pairs") } Ok(true) }); Value::hash(m) }
            s::first => match a.get(0) { None => { let mut o = Nil; each!(x, y, { o = pair(x, y); Ok(false) }); o } Some(c) => { let c = self.int(Some(c))? as usize; let mut o = vec![]; if c > 0 { each!(x, y, { o.push(pair(x, y)); Ok(o.len() < c) }); } Value::arr(o) } },
            s::take => return self.enumer(r, Sym2(s::first), a, b), s::drop => Value::arr(self.to_vec(r)?.into_iter().skip(self.int(a.get(0))? as usize).collect()),
            s::take_while => { let b = self.need(b)?; let mut o = vec![]; each!(x, y, { if !self.call_item(b, x.clone(), y.clone())?.truthy() { return Ok(false); } o.push(pair(x, y)); Ok(true) }); Value::arr(o) } s::drop_while => { let b = self.need(b)?; let (mut o, mut d) = (vec![], true); each!(x, y, { if d && self.call_item(b, x.clone(), y.clone())?.truthy() { return Ok(true); } d = false; o.push(pair(x, y)); Ok(true) }); Value::arr(o) }
            s::include_q | s::member_q => { let mut h = false; each!(x, y, { h = self.eq(&pair(x, y), &a[0])?; Ok(!h) }); Bool(h) } s::exclude_q => Bool(!self.send(r, Sym2(s::include_q), a, None)?.truthy()),
            s::each_slice | s::each_cons => { let c = self.int(a.get(0))? as usize; if c == 0 { return self.err("ArgumentError", "invalid size"); } let l = self.to_vec(r)?; let b = b.unwrap(); let mut env = None;
                // `|a, b, c|` for pieces of three: the entries go straight into the variables
                let row = c > 1 && matches!(&b.body, PBody::Code(k) if k.params.plain == Some(c));
                if nm == s::each_slice { for w in l.chunks(c) { if row && w.len() == c { self.run_row(b, &mut env, w)?; } else { self.item(b, &mut env, Value::arr(w.to_vec()), None)?; } } } else { for w in l.windows(c) { if row { self.run_row(b, &mut env, w)?; } else if c == 2 && b.takes_two() { self.call(b, w)?; } else { self.item(b, &mut env, Value::arr(w.to_vec()), None)?; } } } r.clone() }
            s::in_groups_of => { let c = self.int(a.get(0))? as usize; let mut o = vec![]; for w in self.to_vec(r)?.chunks(c) { let mut w = w.to_vec(); if !matches!(a.get(1), Some(Bool(false))) { w.resize(c, a.get(1).cloned().unwrap_or(Nil)); } o.push(Value::arr(w)); } Value::arr(o) }
            s::reverse_each => { let b = b.unwrap(); let l = self.to_vec(r)?; for x in l.into_iter().rev() { self.call1(b, x)?; } r.clone() }
            s::chunk_while | s::slice_when => { let b = b.unwrap(); let mut o: Vec<Vec<Value>> = vec![]; for x in self.to_vec(r)? { let j = match o.last() { Some(l) => self.call(b, &[l.last().unwrap().clone(), x.clone()])?.truthy() == (nm == s::chunk_while), None => false }; if j { o.last_mut().unwrap().push(x) } else { o.push(vec![x]) } } Value::arr(o.into_iter().map(Value::arr).collect()) }
            s::zip => { let l = self.to_vec(r)?; let mut q = vec![]; for x in a { q.push(self.to_vec(x)?); } Value::arr(l.into_iter().enumerate().map(|(i, x)| { let mut v = vec![x]; for z in &q { v.push(z.get(i).cloned().unwrap_or(Nil)); } Value::arr(v) }).collect()) }
            s::cycle => { let l = self.to_vec(r)?; let b = self.need(b)?; let c = if a.is_empty() || matches!(a[0], Nil) { i64::MAX } else { self.int(a.get(0))? }; for _ in 0..c { if l.is_empty() { break; } for x in &l { self.call1(b, x.clone())?; } } Nil }
            // everything else that arrays can do
            _ if !matches!(r, Arr(_)) && matches!(nm, s::last | s::combination | s::permutation | s::product | s::join | s::reverse | s::flatten | s::compact | s::each_index | s::transpose | s::sample | s::shuffle | s::values_at | s::to_map | s::ints | s::rotate | s::second) => { let l = Value::arr(self.to_vec(r)?); return Ok(Some(self.send(&l, n, a, b)?)); }
            _ => return Ok(None),
        })
    }

    // ---- arrays
    fn array(&self, r: &Value, l: &Rc<RefCell<crate::list::List>>, n: Id, a: &[Value], b: Blk) -> Opt {
        let nm = n.0;
        let set_ = |v: Vec<Value>| { *l.borrow_mut() = v.into(); };
        ok!(match nm {
            s::size | s::length => Int(l.borrow().len() as i64), s::count if a.is_empty() && b.is_none() => Int(l.borrow().len() as i64), s::empty_q => Bool(l.borrow().is_empty()), s::to_a | s::to_ary => r.clone(),
            s::push | s::append | s::op_shl => { l.borrow_mut().extend(a.iter().cloned()); r.clone() }
            s::pop | s::shift => { let f = |l: &mut crate::list::List| if nm == s::pop { l.pop() } else { l.shift() }; if a.is_empty() { f(&mut l.borrow_mut()).unwrap_or(Nil) } else { let c = self.int(a.get(0))? as usize; let mut q = l.borrow_mut(); let c = c.min(q.len()); let v: Vec<Value> = if nm == s::shift { q.drain(..c).collect() } else { let i = q.len() - c; q.drain(i..).collect() }; Value::arr(v) } }
            s::unshift | s::prepend => { let mut q = l.borrow_mut(); for (i, x) in a.iter().enumerate() { q.insert(i, x.clone()); } drop(q); r.clone() }
            s::insert => { let i = self.int(a.get(0))?; let mut q = l.borrow_mut(); let i = if i < 0 { i + q.len() as i64 + 1 } else { i } as usize; while q.len() < i { q.push(Nil); } for (j, x) in a[1..].iter().enumerate() { q.insert(i + j, x.clone()); } drop(q); r.clone() }
            s::concat => { for x in a { let x = self.to_vec(x)?; l.borrow_mut().extend(x); } r.clone() } s::clear => { l.borrow_mut().clear(); r.clone() } s::replace => { set_(self.to_vec(&a[0])?); r.clone() }
            s::op_idx | s::slice => { let q = l.borrow(); let c = q.len() as i64; match (&a[0], a.get(1)) { (Int(i), None) => { let i = if *i < 0 { *i + c } else { *i }; if i < 0 { Nil } else { q.get(i as usize).cloned().unwrap_or(Nil) } } (Int(i), Some(w)) => { let i = if *i < 0 { *i + c } else { *i }; let w = self.int(Some(w))?; if i < 0 || i > c || w < 0 { Nil } else { Value::arr(copy(&q[i as usize..(i + w).min(c) as usize])) } } (Range(z), _) => match self.span(z, c)? { Some((i, w)) => Value::arr(copy(&q[i as usize..(i + w) as usize])), None => Nil }, (Float(i), _) => q.get(*i as usize).cloned().unwrap_or(Nil), (x, _) => return self.err("TypeError", format!("no implicit conversion of {} into Integer", self.inspect(x)?)) } }
            s::op_idxset => { let v = a.last().unwrap().clone(); let mut q = l.borrow_mut(); let c = q.len() as i64; match (&a[0], a.len()) { (Range(z), _) => { let (i, w) = match self.span(z, c)? { Some(x) => x, None => return self.err("RangeError", "out of range") }; let v = self.to_vec(&v)?; q.splice(i as usize..(i + w) as usize, v); } (i, 3) => { let i = self.int(Some(i))?; let i = if i < 0 { i + c } else { i } as usize; let w = self.int(a.get(1))? as usize; let e = (i + w).min(q.len()); let v = self.to_vec(&v)?; while q.len() < i { q.push(Nil); } q.splice(i..e.max(i), v); } (i, _) => { let i = self.int(Some(i))?; let i = if i < 0 { i + c } else { i }; if i < 0 { return self.err("IndexError", "index too small for array"); } let i = i as usize; while q.len() <= i { q.push(Nil); } q[i] = v; } } a.last().unwrap().clone() }
            s::dig => { let x = self.send(r, Sym2(s::op_idx), &a[..1], None)?; if a.len() == 1 || matches!(x, Nil) { x } else { self.send(&x, n, &a[1..], None)? } }
            s::fetch => { let i = self.int(a.get(0))?; let c = l.borrow().len() as i64; let j = if i < 0 { i + c } else { i }; if j >= 0 && j < c { let x = l.borrow()[j as usize].clone(); x } else if let Some(d) = a.get(1) { d.clone() } else if let Some(b) = b { self.call1(b, Int(i))? } else { return self.err("IndexError", format!("index {i} outside of array bounds")) } }
            s::first if a.is_empty() => l.borrow().first().cloned().unwrap_or(Nil), s::last => match a.get(0) { None => l.borrow().last().cloned().unwrap_or(Nil), Some(c) => { let q = l.borrow(); let c = (self.int(Some(c))? as usize).min(q.len()); Value::arr(q[q.len() - c..].to_vec()) } },
            s::second => l.borrow().get(1).cloned().unwrap_or(Nil), s::third => l.borrow().get(2).cloned().unwrap_or(Nil), s::values_at => { let mut o = vec![]; for i in a { o.push(self.send(r, Sym2(s::op_idx), std::slice::from_ref(i), None)?); } Value::arr(o) }
            s::op_add => match &a[0] { Arr(x) => Value::arr(chain(&l.borrow(), &x.borrow())), x => return self.err("TypeError", format!("no implicit conversion of {} into Array", self.inspect(x)?)) },
            s::op_sub | s::difference | s::without | s::excluding => { let q = if nm == s::op_sub || nm == s::difference { self.to_vec(&a[0])? } else { a.to_vec() }; if q.len() < 8 { Value::arr(l.borrow().iter().filter(|x| !q.contains(x)).cloned().collect()) } else { let m = Value::set_of(q); let Set(m) = &m else { unreachable!() }; let m = m.m.borrow(); Value::arr(l.borrow().iter().filter(|x| !m.has(x)).cloned().collect()) } }
            s::op_or | s::union => { let mut m = OMap::default(); for x in l.borrow().iter() { m.insert(x.clone(), Nil); } for q in a { for x in self.to_vec(q)? { m.insert(x, Nil); } } Value::arr(m.iter().map(|x| x.0.clone()).collect()) }
            s::op_and | s::intersection | s::intersect_q => { let Set(m) = Value::set_of(self.to_vec(&a[0])?) else { unreachable!() }; let m = m.m.borrow(); if nm == s::intersect_q { Bool(l.borrow().iter().any(|x| m.has(x))) } else { let mut o = OMap::default(); for x in l.borrow().iter() { if m.has(x) { o.insert(x.clone(), Nil); } } Value::arr(o.iter().map(|x| x.0.clone()).collect()) } }
            s::op_mul => match &a[0] { Str(_) => return self.array(r, l, Sym2(s::join), a, b), x => { let c = self.int(Some(x))?; let q = l.borrow(); let mut v = Vec::with_capacity(q.len() * c as usize); for _ in 0..c { v.extend(q.iter().cloned()); } Value::arr(v) } },
            s::include_q | s::member_q => { let q = &a[0]; if let Obj(_) = q { return Ok(None); } Bool(l.borrow().iter().any(|x| x == q)) }
            s::index | s::find_index if !a.is_empty() => l.borrow().iter().position(|x| x == &a[0]).map_or(Nil, |i| Int(i as i64)), s::rindex => { let q = l.borrow().to_vec(); let mut o = Nil; for (i, x) in q.iter().enumerate().rev() { if match b { Some(b) => self.call1(b, x.clone())?.truthy(), None => x == &a[0] } { o = Int(i as i64); break; } } o }
            s::join => { let sp = match a.get(0) { Some(Nil) | None => String::new(), x => self.strg(x)? }; let q = l.borrow().to_vec(); let mut o = String::new(); for (i, x) in q.iter().enumerate() { if i > 0 { o += &sp; } if let Arr(_) = x { let y = self.send(x, n, a, None)?; self.to_s_into(&y, &mut o)?; } else { self.to_s_into(x, &mut o)?; } } Value::string(o) }
            s::reverse => { let mut v = l.borrow().to_vec(); v.reverse(); Value::arr(v) } s::reverse_x => { l.borrow_mut().reverse(); r.clone() } s::rotate => { let mut v = l.borrow().to_vec(); if !v.is_empty() { let c = if a.is_empty() { 1 } else { self.int(a.get(0))? }; let c = c.rem_euclid(v.len() as i64) as usize; v.rotate_left(c); } Value::arr(v) } s::rotate_x => { let v = self.array(r, l, Sym2(s::rotate), a, b)?.unwrap(); set_(self.to_vec(&v)?); r.clone() }
            s::flatten => { fn f(l: &[Value], d: i64, o: &mut Vec<Value>) { for x in l { match x { Arr(y) if d != 0 => f(&y.borrow(), d - 1, o), y => o.push(y.clone()) } } } let mut o = vec![]; f(&l.borrow(), if a.is_empty() { -1 } else { self.int(a.get(0))? }, &mut o); Value::arr(o) }
            s::compact => Value::arr(l.borrow().iter().filter(|x| !matches!(x, Nil)).cloned().collect()), s::compact_blank => { let mut o = vec![]; for x in l.borrow().iter() { if !self.blank(x)? { o.push(x.clone()); } } Value::arr(o) }
            s::delete => { let c = l.borrow().len(); l.borrow_mut().retain(|x| x != &a[0]); if l.borrow().len() == c { Nil } else { a[0].clone() } } s::delete_at => { let i = self.int(a.get(0))?; let mut q = l.borrow_mut(); let i = if i < 0 { i + q.len() as i64 } else { i }; if i >= 0 && (i as usize) < q.len() { q.remove(i as usize) } else { Nil } }
            s::delete_if | s::reject_x | s::select_x | s::keep_if | s::filter_x => { let b = self.need(b)?; let q = l.borrow().to_vec(); let k = matches!(nm, s::select_x | s::keep_if | s::filter_x); let c = q.len(); let mut o = vec![]; for x in q { if self.call1(b, x.clone())?.truthy() == k { o.push(x); } } let ch = o.len() != c; set_(o); if !ch && matches!(nm, s::reject_x | s::select_x) { Nil } else { r.clone() } }
            s::map_x | s::collect_x if b.is_some() => { let b = b.unwrap(); let c = l.borrow().len(); for i in 0..c { let x = l.borrow()[i].clone(); let v = self.call1(b, x)?; l.borrow_mut()[i] = v; } r.clone() }
            s::sort_x | s::sort_by_x | s::uniq_x | s::compact_x | s::flatten_x | s::shuffle_x => { let m = n.str(); let v = self.send(r, intern(&m[..m.len() - 1]), a, b)?; let v = self.to_vec(&v)?; let same = v.len() == l.borrow().len(); set_(v); if same && matches!(nm, s::uniq_x | s::compact_x | s::flatten_x) { Nil } else { r.clone() } }
            s::slice_x => { let v = self.array(r, l, Sym2(s::slice), a, b)?.unwrap(); let (i, w) = match &a[0] { Range(z) => self.span(z, l.borrow().len() as i64)?.unwrap_or((0, 0)), x => { let i = self.int(Some(x))?; let i = if i < 0 { i + l.borrow().len() as i64 } else { i }; (i, if a.len() > 1 { self.int(a.get(1))? } else { 1 }) } }; let e = ((i + w) as usize).min(l.borrow().len()); if i >= 0 && (i as usize) < e { l.borrow_mut().drain(i as usize..e); } v }
            s::fill => { let c = l.borrow().len(); for i in 0..c { let v = match b { Some(b) => self.call1(b, Int(i as i64))?, None => a[0].clone() }; l.borrow_mut()[i] = v; } r.clone() }
            s::transpose => { let q = l.borrow(); let mut o: Vec<Vec<Value>> = vec![]; for x in q.iter() { let x = self.to_vec(x)?; if o.is_empty() { o = vec![Vec::with_capacity(q.len()); x.len()]; } if x.len() != o.len() { return self.err("IndexError", format!("element size differs ({} should be {})", x.len(), o.len())); } for (i, y) in x.into_iter().enumerate() { o[i].push(y); } } Value::arr(o.into_iter().map(Value::arr).collect()) }
            s::combination | s::permutation if b.is_some() => {
                let q = l.borrow().to_vec(); let k = if a.is_empty() { q.len() } else { self.int(a.get(0))? as usize }; let b = b.unwrap(); if k > q.len() { ok!(r.clone()); }
                if nm == s::combination { if k == 2 { let two = matches!(&b.body, PBody::Code(c) if c.params.plain == Some(2)) && !b.lambda; let mut env = None; for i in 0..q.len() { for j in i + 1..q.len() { if two { self.run_pair(b, &mut env, q[i].clone(), q[j].clone())?; } else { self.call1(b, Value::arr(vec![q[i].clone(), q[j].clone()]))?; } } } ok!(r.clone()); }
                    let mut ix: Vec<usize> = (0..k).collect(); loop { self.call1(b, Value::arr(ix.iter().map(|i| q[*i].clone()).collect()))?; let mut i = k; loop { if i == 0 { ok!(r.clone()); } i -= 1; if ix[i] != i + q.len() - k { break; } } ix[i] += 1; for j in i + 1..k { ix[j] = ix[j - 1] + 1; } } }
                fn p(t: &Interp, q: &[Value], k: usize, u: &mut Vec<bool>, c: &mut Vec<Value>, b: &Rc<ProcT>) -> Res<()> { if c.len() == k { t.call1(b, Value::arr(c.clone()))?; return Ok(()); } for i in 0..q.len() { if !u[i] { u[i] = true; c.push(q[i].clone()); p(t, q, k, u, c, b)?; c.pop(); u[i] = false; } } Ok(()) }
                p(self, &q, k, &mut vec![false; q.len()], &mut vec![], b)?; r.clone()
            }
            s::repeated_permutation | s::repeated_combination => { let q = l.borrow().to_vec(); let k = self.int(a.get(0))? as usize; let mut o = vec![vec![]]; let mut ix: Vec<usize> = vec![0]; for _ in 0..k { let (mut o2, mut i2) = (vec![], vec![]); for (p, i) in o.iter().zip(&ix) { for j in if nm == s::repeated_combination { *i } else { 0 }..q.len() { let mut p: Vec<Value> = p.clone(); p.push(q[j].clone()); o2.push(p); i2.push(j); } } o = o2; ix = i2; } let v = Value::arr(o.into_iter().map(Value::arr).collect()); if b.is_some() { self.send(&v, Sym2(s::each), &[], b)?; } v }
            s::product => { let mut o: Vec<Vec<Value>> = l.borrow().iter().map(|x| vec![x.clone()]).collect(); for q in a { let q = self.to_vec(q)?; o = o.into_iter().flat_map(|p| q.iter().map(move |x| { let mut p = p.clone(); p.push(x.clone()); p }).collect::<Vec<_>>()).collect(); } Value::arr(o.into_iter().map(Value::arr).collect()) }
            s::assoc => l.borrow().iter().find(|x| matches!(x, Arr(y) if y.borrow().first() == Some(&a[0]))).cloned().unwrap_or(Nil),
            s::each_index => { let Some(b) = b else { return self.enumtr(r, n, a) }; let c = l.borrow().len(); for i in 0..c { self.run_block(b, &[Int(i as i64)])?; } r.clone() } s::keys => Value::arr((0..l.borrow().len() as i64).map(Int).collect()),
            s::sample => { let q = l.borrow(); if q.is_empty() { Nil } else { q[(self.rand() % q.len() as u64) as usize].clone() } } s::shuffle => { let mut v = l.borrow().to_vec(); for i in (1..v.len()).rev() { v.swap(i, (self.rand() % (i as u64 + 1)) as usize); } Value::arr(v) }
            s::bsearch => { let b = self.need(b)?; let q = l.borrow().to_vec(); let (mut x, mut y) = (0, q.len()); while x < y { let m = (x + y) / 2; match self.call1(b, q[m].clone())? { Bool(true) => y = m, Int(0) => ok!(q[m].clone()), Int(i) if i < 0 => y = m, _ => x = m + 1 } } q.get(x).cloned().unwrap_or(Nil) }
            s::ints => { let mut o = vec![]; for x in l.borrow().iter() { o.push(self.send(x, Sym2(s::to_i), &[], None)?); } Value::arr(o) }
            s::to_vec => { let q = l.borrow(); let g = |i: usize| -> Res<Num> { match q.get(i) { Some(Str(t)) => Ok(Num::I(to_i(&t.s.borrow(), 10).unwrap_or(0))), Some(x) if Num::of(x).is_some() => Ok(Num::of(x).unwrap()), _ => self.err("TypeError", "to_vec needs two numbers") } }; Value::vec2(g(0)?, g(1)?) }
            s::to_range => Range(Rc::new((l.borrow()[0].clone(), l.borrow()[1].clone(), false))),
            s::to_map => { let mut m = OMap::default(); for (y, x) in l.borrow().iter().enumerate() { let row = if let Str(t) = x { t.s.borrow().chars().map(|c| char_text(c)).collect() } else { self.to_vec(x)? }; for (i, c) in row.into_iter().enumerate() { m.insert(Value::vi(i as i64, y as i64), c); } } Hash(Rc::new(HashObj::new(m, true))) }
            s::select_vec => { let mut o = vec![]; for (y, x) in l.borrow().iter().enumerate() { for (i, c) in self.to_vec(x)?.into_iter().enumerate() { if a.is_empty() || matches!(a[0], Nil) || c == a[0] { o.push(Value::vi(i as i64, y as i64)); } } } Value::arr(o) }
            s::minx | s::miny => Int(0), s::maxx => Int(self.int(Some(&self.send(&l.borrow()[0], Sym2(s::size), &[], None)?))? - 1), s::maxy => Int(l.borrow().len() as i64 - 1),
            s::minimum_cut => {
                // Stoer-Wagner on a matrix of integers, nil for anything else
                const OUT: i64 = -(1 << 60);
                let mut m: Vec<Vec<i64>> = vec![]; for x in l.borrow().iter() { let Arr(x) = x else { ok!(Nil) }; let mut z = vec![]; for y in x.borrow().iter() { let Int(y) = y else { ok!(Nil) }; if y.abs() > 1 << 40 { ok!(Nil) } z.push(*y); } m.push(z); }
                let n = m.len(); if n < 2 || m.iter().any(|x| x.len() != n) { ok!(Nil) }
                let mut parts: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect(); let mut best: Option<(i64, Vec<usize>)> = None;
                for phase in 1..n {
                    let mut w = m[0].clone(); let (mut s, mut t) = (0, 0);
                    for _ in 0..n - phase { w[t] = OUT; s = t; let mut k = 0; for i in 1..n { if w[i] > w[k] { k = i; } } t = k; for (x, y) in w.iter_mut().zip(&m[t]) { *x += y; } }
                    let cut = w[t] - m[t][t];
                    if best.as_ref().map_or(true, |b| (cut, parts[t].len()) < (b.0, b.1.len())) { best = Some((cut, parts[t].clone())); }
                    let moved = parts[t].clone(); parts[s].extend(moved); let add = m[t].clone();
                    for (x, y) in m[s].iter_mut().zip(&add) { *x += y; } for i in 0..n { m[i][s] = m[s][i]; } m[0][t] = OUT;
                }
                let (cut, p) = best.unwrap(); Value::arr(vec![Int(cut), Value::arr(p.into_iter().map(|i| Int(i as i64)).collect())])
            }
            s::pack => return self.err("NotImplementedError", "pack is not supported"),
            _ => return Ok(None),
        })
    }

    // ---- sets
    fn set_m(&self, r: &Value, h: &Rc<HashObj>, n: Id, a: &[Value], b: Blk) -> Opt {
        ok!(match n.0 {
            s::size | s::length => Int(h.m.borrow().len() as i64), s::count if a.is_empty() && b.is_none() => Int(h.m.borrow().len() as i64), s::empty_q => Bool(h.m.borrow().len() == 0),
            s::op_shl | s::add => { h.put(a[0].clone(), Nil); r.clone() } s::add_q => if h.m.borrow().has(&a[0]) { Nil } else { h.put(a[0].clone(), Nil); r.clone() }, s::delete => { h.del(&a[0]); r.clone() } s::delete_q => if h.del(&a[0]).is_some() { r.clone() } else { Nil },
            s::include_q | s::member_q | s::op_eqq | s::contain_q => Bool(h.m.borrow().has(&a[0])), s::exclude_q => Bool(!h.m.borrow().has(&a[0])),
            s::op_or | s::op_add | s::union => { let v = self.dup(r); let Set(x) = &v else { unreachable!() }; for y in self.to_vec(&a[0])? { x.put(y, Nil); } v } s::merge => { for q in a { for y in self.to_vec(q)? { h.put(y, Nil); } } r.clone() }
            s::op_sub | s::difference => { let v = self.dup(r); let Set(x) = &v else { unreachable!() }; for y in self.to_vec(&a[0])? { x.del(&y); } v } s::op_and | s::intersection => Value::set_of(self.to_vec(&a[0])?.into_iter().filter(|x| h.m.borrow().has(x))),
            s::op_xor => { let v = self.dup(r); let Set(x) = &v else { unreachable!() }; for y in self.to_vec(&a[0])? { if h.m.borrow().has(&y) { x.del(&y); } else { x.put(y, Nil); } } v }
            s::subset_q | s::op_le => { let Set(o) = &a[0] else { return self.err("TypeError", "set expected") }; let o = o.m.borrow(); let z = h.m.borrow().iter().all(|x| o.has(&x.0)); Bool(z) } s::superset_q | s::op_ge => { let mut z = true; for x in self.to_vec(&a[0])? { z &= h.m.borrow().has(&x); } Bool(z) }
            s::disjoint_q | s::intersect_q => { let mut z = false; for x in self.to_vec(&a[0])? { z |= h.m.borrow().has(&x); } Bool(z == (n.0 == s::intersect_q)) }
            s::clear => { h.m.borrow_mut().clear(); r.clone() } s::select | s::filter | s::reject if b.is_some() => { let mut o = vec![]; let b = b.unwrap(); for x in self.to_vec(r)? { if self.call1(b, x.clone())?.truthy() != (n.0 == s::reject) { o.push(x); } } Value::set_of(o) }
            s::delete_if | s::reject_x | s::select_x => { let b = self.need(b)?; for x in self.to_vec(r)? { if self.call1(b, x.clone())?.truthy() != (n.0 == s::select_x) { h.del(&x); } } r.clone() } s::to_set => r.clone(), s::shift => h.m.borrow_mut().shift().map_or(Nil, |x| x.0),
            _ => return Ok(None),
        })
    }

    // ---- hashes and maps
    fn hash_m(&self, r: &Value, h: &Rc<HashObj>, n: Id, a: &[Value], b: Blk) -> Opt {
        let nm = n.0;
        let mk = |m: OMap| Hash(Rc::new(HashObj::new(m, h.grid)));
        ok!(match nm {
            s::op_idx => { let v = h.m.borrow().get(&a[0]).cloned(); match v { Some(v) => v, None => self.hash_default(r, h, &a[0])? } } s::op_idxset | s::store => { h.put(a[0].clone(), a[1].clone()); a[1].clone() }
            s::size | s::length => Int(h.m.borrow().len() as i64), s::count if a.is_empty() && b.is_none() => Int(h.m.borrow().len() as i64), s::empty_q => Bool(h.m.borrow().len() == 0),
            s::keys => Value::arr(h.m.borrow().iter().map(|x| x.0.clone()).collect()), s::values => Value::arr(h.m.borrow().iter().map(|x| x.1.clone()).collect()),
            s::key_q | s::has_key_q | s::include_q | s::member_q => Bool(h.m.borrow().has(&a[0])), s::exclude_q => Bool(!h.m.borrow().has(&a[0])), s::value_q | s::has_value_q => Bool(h.m.borrow().iter().any(|x| x.1 == a[0])), s::key => h.m.borrow().iter().find(|x| x.1 == a[0]).map_or(Nil, |x| x.0.clone()),
            s::fetch => { let v = h.m.borrow().get(&a[0]).cloned(); match (v, a.get(1), b) { (Some(v), ..) => v, (_, Some(d), _) => d.clone(), (_, _, Some(b)) => self.call1(b, a[0].clone())?, _ => return self.err("KeyError", format!("key not found: {}", self.inspect(&a[0])?)) } }
            s::dig => { let x = self.hash_m(r, h, Sym2(s::op_idx), &a[..1], None)?.unwrap(); if a.len() == 1 || matches!(x, Nil) { x } else { self.send(&x, n, &a[1..], None)? } } s::values_at => { let mut o = vec![]; for k in a { o.push(self.hash_m(r, h, Sym2(s::op_idx), std::slice::from_ref(k), None)?.unwrap()); } Value::arr(o) }
            s::delete => h.del(&a[0]).unwrap_or(Nil), s::shift => { h.bounds.set(None); let x = h.m.borrow_mut().shift(); x.map_or(Nil, |x| Value::arr(vec![x.0, x.1])) } s::clear => { h.m.borrow_mut().clear(); h.bounds.set(None); r.clone() }
            s::merge | s::op_add | s::merge_x | s::update => { let v = if nm == s::merge || nm == s::op_add { self.dup(r) } else { r.clone() }; let Hash(x) = &v else { unreachable!() }; for q in a { let Hash(q) = q else { return self.err("TypeError", "hash expected") }; let l: Vec<_> = q.m.borrow().iter().cloned().collect(); for (k, y) in l { let old = if b.is_some() { x.m.borrow().get(&k).cloned() } else { None }; let y = match (old, b) { (Some(o), Some(b)) => self.call(b, &[k.clone(), o, y])?, _ => y }; x.put(k, y); } } v }
            s::replace => { let Hash(q) = &a[0] else { return self.err("TypeError", "hash expected") }; let m = q.m.borrow().clone(); *h.m.borrow_mut() = m; h.bounds.set(None); r.clone() }
            s::each_key | s::each_value => { let Some(b) = b else { return self.enumtr(r, n, a) }; self.iter(r, &mut |x, y| { self.call1(b, if nm == s::each_key { x } else { y.unwrap() })?; Ok(true) })?; r.clone() }
            s::select | s::filter | s::reject | s::delete_if | s::reject_x | s::select_x | s::keep_if if b.is_some() => { let b = b.unwrap(); let keep = matches!(nm, s::select | s::filter | s::select_x | s::keep_if); let mut m = OMap::default(); self.iter(r, &mut |x, y| { if self.call(b, &[x.clone(), y.clone().unwrap()])?.truthy() == keep { m.insert(x, y.unwrap()); } Ok(true) })?; if matches!(nm, s::select | s::filter | s::reject) { mk(m) } else { *h.m.borrow_mut() = m; h.bounds.set(None); r.clone() } }
            s::select_value | s::reject_value => { let keep = nm == s::select_value; let mut m = OMap::default(); let q = a.get(0).filter(|x| !matches!(x, Nil)); self.iter(r, &mut |x, y| { let y = y.unwrap(); let t = match (q, b) { (Some(Arr(l)), _) if keep => { let l = l.borrow(); if let Arr(z) = &y { z.borrow().iter().any(|z| l.contains(z)) } else { l.contains(&y) } } (Some(q), _) => if let Arr(z) = &y { z.borrow().contains(q) } else { &y == q }, (_, Some(b)) => self.call1(b, y.clone())?.truthy(), _ => true }; if t == keep { m.insert(x, y); } Ok(true) })?; mk(m) }
            s::transform_values | s::map_values | s::transform_keys | s::transform_values_x => { let b = self.need(b)?; let mut m = OMap::default(); self.iter(r, &mut |x, y| { if nm == s::transform_keys { m.insert(self.call1(b, x)?, y.unwrap()); } else { let v = self.call1(b, y.unwrap())?; m.insert(x, v); } Ok(true) })?; if nm == s::transform_values_x { *h.m.borrow_mut() = m; r.clone() } else { mk(m) } }
            s::sort_values => { let mut l = vec![]; self.iter(r, &mut |x, y| { let y = y.unwrap(); l.push((match b { Some(b) => self.call1(b, y.clone())?, None => y.clone() }, Value::arr(vec![x, y]))); Ok(true) })?; self.sort_keyed(&mut l)?; let mut m = OMap::default(); for (_, p) in l { if let Arr(p) = &p { let p = p.borrow(); m.insert(p[0].clone(), p[1].clone()); } } mk(m) }
            s::invert => { let mut m = OMap::default(); for (k, v) in h.m.borrow().iter() { m.insert(v.clone(), k.clone()); } Value::hash(m) } s::reverse => { let mut m = OMap::default(); for (k, v) in h.m.borrow().iter() { if let Some(Arr(l)) = m.get(v) { l.borrow_mut().push(k.clone()); } else { m.insert(v.clone(), Value::arr(vec![k.clone()])); } } Value::hash(m) }
            s::slice => { let mut m = OMap::default(); for k in a { if let Some(v) = h.m.borrow().get(k) { m.insert(k.clone(), v.clone()); } } mk(m) } s::except => { let mut m = h.m.borrow().clone(); for k in a { m.remove(k); } mk(m) } s::compact => { let mut m = OMap::default(); for (k, v) in h.m.borrow().iter() { if !matches!(v, Nil) { m.insert(k.clone(), v.clone()); } } mk(m) }
            s::to_h if b.is_none() => r.clone(), s::symbolize_keys => { let mut m = OMap::default(); for (k, v) in h.m.borrow().iter() { m.insert(if let Str(t) = k { Value::sym(&t.s.borrow()) } else { k.clone() }, v.clone()); } mk(m) } s::default_set_ => { *h.def.borrow_mut() = a[0].clone(); a[0].clone() }
            s::minx | s::maxx | s::miny | s::maxy => match h.bounds() { Some(z) => Int(match nm { s::minx => z[0], s::maxx => z[1], s::miny => z[2], _ => z[3] }), None => return self.err("StandardError", "map has no vector keys") }, s::start => Value::vi(0, 0), s::stop => match h.bounds() { Some(z) => Value::vi(z[1], z[3]), None => Nil },
            s::steps => { let (a, o) = self.opts(a); let g = |k: u32| o.as_ref().and_then(|h| h.m.borrow().get(&Sym(Sym2(k))).cloned()).map_or(false, |v| v.truthy()); let ds = match a.get(1) { Some(Arr(d)) => d.borrow().to_vec(), Some(d) => vec![d.clone()], None => self.dirs() }; let Vec2(p) = &a[0] else { return self.err("TypeError", "vector expected") }; let (Num::I(px), Num::I(py)) = (p.x.get(), p.y.get()) else { return self.err("TypeError", "integer vector expected") }; let w = if g(s::wrap) { h.bounds() } else { None }; let m = h.m.borrow(); let mut v = vec![]; for d in ds { let Vec2(q) = &d else { continue }; let (mut x, mut y) = (px + q.x.get().f() as i64, py + q.y.get().f() as i64); if let Some(z) = w { x = x.rem_euclid(z[1]); y = y.rem_euclid(z[3]); } let c = Value::vi(x, y); if matches!(m.get(&c), None | Some(Nil)) { continue; } v.push(if g(s::with_dir) { Value::arr(vec![c, d]) } else { c }); } Value::arr(v) }
            s::flood_pos => { let (a, o) = self.opts(a); let g = |k: u32| o.as_ref().and_then(|h| h.m.borrow().get(&Sym(Sym2(k))).cloned()); let vals = match g(s::values) { Some(v) => self.to_vec(&v)?, None => { let v = h.m.borrow().get(&a[0]).cloned().unwrap_or(Nil); vec![v] } }; let ds = match g(s::directions) { Some(d) => self.to_vec(&d)?, None => self.dirs() }; let m = h.m.borrow(); let mut o = OMap::default(); o.insert(self.dup(&a[0]), Nil); let mut st = vec![a[0].clone()]; while let Some(p) = st.pop() { for d in &ds { let c = self.add(&p, d)?; if o.has(&c) { continue; } match m.get(&c) { Some(v) if vals.contains(v) => { o.insert(c.clone(), Nil); st.push(c); } _ => {} } } } Value::set(o) }
            s::squares => {
                let rotate = self.opts(a).1.and_then(|h| h.m.borrow().get(&Value::sym("rotate")).cloned()).map_or(false, |v| v.truthy());
                let m = h.m.borrow(); let mut p = vec![]; for (k, _) in m.iter() { if let Vec2(v) = k { if let (Num::I(x), Num::I(y)) = (v.x.get(), v.y.get()) { p.push((x, y)); continue; } } return self.err("TypeError", "squares needs a map with integer vectors"); }
                let known: std::collections::HashSet<(i64, i64), std::hash::BuildHasherDefault<Fx>> = p.iter().copied().collect(); let mut seen: std::collections::HashSet<[(i64, i64); 4], std::hash::BuildHasherDefault<Fx>> = Default::default(); let mut o = vec![];
                for i in 0..p.len() { for j in i + 1..p.len() {
                    let (a, b) = (p[i], p[j]); let (dx, dy) = (b.0 - a.0, b.1 - a.1); if !rotate && dx != 0 && dy != 0 { continue; }
                    for (px, py) in [(-dy, dx), (dy, -dx)] { let (c, d) = ((b.0 + px, b.1 + py), (a.0 + px, a.1 + py)); if known.contains(&c) && known.contains(&d) { let mut q = [a, b, c, d]; q.sort(); if seen.insert(q) { o.push(Value::arr(q.iter().map(|v| Value::vi(v.0, v.1)).collect())); } } }
                } }
                Value::arr(o)
            }
            s::shortest_path => return self.shortest_path(r, h, a),
            // neighbour lists to the distance of every node to every other node
            s::all_distances => {
                let m = h.m.borrow(); let mut ids: FxMap<Value, usize> = Default::default(); let mut names: Vec<Value> = vec![]; let mut next: Vec<Vec<usize>> = vec![];
                let mut id = |v: &Value, names: &mut Vec<Value>, next: &mut Vec<Vec<usize>>| -> usize { if let Some(i) = ids.get(v) { return *i; } ids.insert(v.clone(), names.len()); names.push(v.clone()); next.push(vec![]); names.len() - 1 };
                let mut starts = vec![];
                for (k, l) in m.iter() { let i = id(k, &mut names, &mut next); starts.push(i); let mut e = vec![]; for x in self.to_vec(l)? { e.push(id(&x, &mut names, &mut next)); } next[i] = e; }
                let mut o = OMap::default(); let mut dist = vec![-1i64; names.len()];
                for st in starts { dist.fill(-1); dist[st] = 0; let mut q = vec![st]; let mut i = 0; while i < q.len() { let c = q[i]; i += 1; for x in &next[c] { if dist[*x] < 0 { dist[*x] = dist[c] + 1; q.push(*x); } } } let mut d = OMap::default(); for x in q { d.insert(names[x].clone(), Int(dist[x])); } o.insert(names[st].clone(), Value::hash(d)); }
                Value::hash(o)
            }
            _ => return Ok(None),
        })
    }
    fn dirs(&self) -> Vec<Value> { [(0, -1), (1, 0), (0, 1), (-1, 0)].iter().map(|(x, y)| Value::vi(*x, *y)).collect() }
    /// Breadth-first search for the plain case; anything that needs costs or the path so far runs the script version.
    fn shortest_path(&self, r: &Value, h: &HashObj, a: &[Value]) -> Opt {
        let (p, o) = self.opts(a);
        let g = |n: &str| o.as_ref().and_then(|h| h.m.borrow().get(&Value::sym(n)).cloned()).unwrap_or(Nil);
        let (skip, block, data) = (g("skip_on"), g("block"), g("data"));
        let pure_ = match &skip { Nil => true, Proc(q) => match &q.body { PBody::Code(c) => c.params.kw.iter().all(|k| !(k.3 && matches!(k.0 .0, s::path | s::seen | s::data))) && c.params.kwrest.is_none() && c.params.req.is_empty(), _ => false }, _ => false };
        if !pure_ || !matches!(g("stop_on"), Nil) || !self.blank(&data)? { return Ok(Some(self.send(r, intern("shortest_path_full"), a, None)?)); }
        let ds = match g("directions") { Nil => self.dirs(), d => self.to_vec(&d)? };
        let blocks = match &block { Nil => vec![], Arr(l) => l.borrow().to_vec(), x => vec![x.clone()] };
        let Some(z) = h.bounds() else { ok!(Nil) };
        let (Vec2(st), Vec2(en)) = (&p[0], &p[1]) else { return self.err("TypeError", "shortest_path needs two vectors") };
        let iv = |v: &Vec2T| (v.x.get().f() as i64, v.y.get().f() as i64);
        let (w, ht) = (z[1] - z[0] + 1, z[3] - z[2] + 1);
        let ix = |x: i64, y: i64| if x < z[0] || x > z[1] || y < z[2] || y > z[3] { None } else { Some(((y - z[2]) * w + x - z[0]) as usize) };
        let ((sx, sy), (ex, ey)) = (iv(st), iv(en)); let (Some(si), Some(ei)) = (ix(sx, sy), ix(ex, ey)) else { ok!(Nil) };
        let mut from = vec![u32::MAX; (w * ht) as usize]; from[si] = si as u32;
        let dv: Vec<(i64, i64, Value)> = ds.into_iter().map(|d| { let Vec2(q) = &d else { return (0, 0, d) }; let (x, y) = iv(q); (x, y, d) }).collect();
        let mut queue = vec![si as u32]; let mut qi = 0;
        while qi < queue.len() && from[ei] == u32::MAX {
            let c = queue[qi] as usize; qi += 1; let (cx, cy) = (c as i64 % w + z[0], c as i64 / w + z[2]);
            for (dx, dy, d) in &dv {
                let Some(ni) = ix(cx + dx, cy + dy) else { continue }; if from[ni] != u32::MAX { continue; }
                let np = Value::vi(cx + dx, cy + dy);
                match h.m.borrow().get(&np) { None | Some(Nil) => continue, Some(v) => if blocks.contains(v) { continue } }
                if let Proc(q) = &skip { if self.call_kw(q, &[(s::map, r), (s::pos, &np), (s::dir, d), (s::path, &Nil), (s::seen, &Nil), (s::data, &Nil)])?.truthy() { continue; } }
                from[ni] = c as u32; queue.push(ni as u32);
            }
        }
        if from[ei] == u32::MAX { ok!(Nil) }
        let mut path = vec![]; let mut c = ei; loop { path.push(Value::string(format!("{}_{}", c as i64 % w + z[0], c as i64 / w + z[2]))); if c == si { break; } c = from[c] as usize; } path.reverse();
        ok!(Value::arr(vec![Int(path.len() as i64), Value::arr(path.clone()), Value::set_of(path), Nil]))
    }
    /// Calls a lambda that only has keyword parameters without building a hash.
    fn call_kw(&self, p: &Rc<ProcT>, kw: &[(u32, &Value)]) -> Res {
        let PBody::Code(c) = &p.body else { return Ok(Nil) };
        let env = match p.spare.borrow_mut().take() { Some(e) => { e.reset(); e } None => Env::new(c.nslots, p.env.clone()) };
        for (n, i, d, _) in &c.params.kw { match kw.iter().find(|k| k.0 == n.0) { Some(k) => env.set(*i as usize, k.1.clone()), None => match d { Some(d) => { let v = self.eval(d, &env, p.frame.as_ref().unwrap())?; env.set(*i as usize, v) } None => return self.err("ArgumentError", format!("missing keyword: :{}", n.str())) } } }
        let r = match self.eval(&c.body, &env, p.frame.as_ref().unwrap()) { Err(e) => match *e { Ctrl::Next(v) => Ok(v), Ctrl::Return(i, v) if i == p.tag => Ok(v), x => Err(Box::new(x)) }, x => x };
        if Rc::strong_count(&env) == 1 { *p.spare.borrow_mut() = Some(env); }
        r
    }

    // ---- ranges
    fn range_m(&self, r: &Value, q: &(Value, Value, bool), n: Id, a: &[Value], b: Blk) -> Opt {
        let last = |v: &Value| if let (Int(i), true) = (v, q.2) { Int(i - 1) } else { v.clone() };
        ok!(match n.0 {
            s::begin | s::min if a.is_empty() && b.is_none() => if n.0 == s::min && !matches!(q.1, Nil) && self.cmp(&q.0, &last(&q.1))?.is_gt() { Nil } else { q.0.clone() }, s::first if a.is_empty() => q.0.clone(), s::end => q.1.clone(), s::last if a.is_empty() => q.1.clone(), s::max if a.is_empty() && b.is_none() => if self.cmp(&q.0, &last(&q.1))?.is_gt() { Nil } else { last(&q.1) },
            s::minmax => Value::arr(vec![q.0.clone(), last(&q.1)]), s::exclude_end_q => Bool(q.2),
            s::include_q | s::member_q | s::cover_q | s::op_eqq => { let x = &a[0]; if let Range(z) = x { ok!(Bool(self.cmp(&z.0, &q.0)?.is_ge() && self.cmp(&z.1, &q.1)?.is_le())); } if std::mem::discriminant(x) != std::mem::discriminant(&q.0) && float(x).is_none() { ok!(Bool(false)); } let lo = matches!(q.0, Nil) || self.cmp(x, &q.0)?.is_ge(); Bool(lo && (matches!(q.1, Nil) || { let c = self.cmp(x, &q.1)?; if q.2 { c.is_lt() } else { c.is_le() } })) }
            s::size | s::length => match (&q.0, &last(&q.1)) { (Int(x), Int(y)) => Int((y - x + 1).max(0)), (_, Nil) => Float(f64::INFINITY), _ => Nil }, s::count if a.is_empty() && b.is_none() => return self.range_m(r, q, Sym2(s::size), a, b),
            s::sum if b.is_none() && a.is_empty() && matches!((&q.0, &q.1), (Int(_), Int(_))) => { let (Int(x), Int(y)) = (&q.0, last(&q.1)) else { unreachable!() }; if y < *x { Int(0) } else { let t = (*x as i128 + y as i128) * (y as i128 - *x as i128 + 1) / 2; BigInt::from_i128(t).value() } }
            s::step | s::op_mod => { let st = self.int(a.get(0))?; let mut o = vec![]; let mut x = self.int(Some(&q.0))?; let e = if let Nil = q.1 { i64::MAX } else { self.int(Some(&q.1))? }; while if q.2 { x < e } else { x <= e } { if let Some(b) = b { self.call1(b, Int(x))?; } else { o.push(Int(x)); } x += st; } if b.is_some() { r.clone() } else { Value::arr(o) } }
            s::intersection | s::op_and => { let Range(z) = &a[0] else { return self.err("TypeError", "range expected") }; if self.cmp(&last(&q.1), &z.0)?.is_lt() || self.cmp(&last(&z.1), &q.0)?.is_lt() { Nil } else { let lo = if self.cmp(&q.0, &z.0)?.is_ge() { &q.0 } else { &z.0 }; let (x, y) = (last(&q.1), last(&z.1)); let hi = if self.cmp(&x, &y)?.is_le() { x } else { y }; Range(Rc::new((lo.clone(), hi, false))) } }
            s::overlap_q | s::overlaps_q => { let Range(z) = &a[0] else { return self.err("TypeError", "range expected") }; Bool(self.cmp(&q.0, &last(&z.1))?.is_le() && self.cmp(&z.0, &last(&q.1))?.is_le()) }
            // `a - b` on ranges leaves the parts of a outside of b
            s::op_sub => { let (Range(z), Int(x), Int(y)) = (&a[0], &q.0, &last(&q.1)) else { return self.err("TypeError", "integer range expected") }; let (Int(p), Int(w)) = (&z.0, z.1.clone()) else { return self.err("TypeError", "integer range expected") }; let w = if z.2 { w - 1 } else { w }; let mut o = vec![]; let mk = |a: i64, b: i64| Range(Rc::new((Int(a), Int(b), false))); if w < *x || p > y { o.push(mk(*x, *y)); } else { if x < p { o.push(mk(*x, p - 1)); } if w < *y { o.push(mk(w + 1, *y)); } } Value::arr(o) }
            s::bsearch => { let b = self.need(b)?; let (mut x, mut y) = (self.int(Some(&q.0))?, if let Nil = q.1 { 1 << 62 } else { self.int(Some(&last(&q.1)))? + 1 }); let e = y; while x < y { let m = x + (y - x) / 2; if matches!(self.call1(b, Int(m))?, Bool(true) | Int(0)) { y = m } else { x = m + 1 } } if x == e { Nil } else { Int(x) } }
            s::to_range => r.clone(),
            _ => return Ok(None),
        })
    }

    fn proc_m(&self, p: &Rc<ProcT>, n: Id, a: &[Value]) -> Opt {
        ok!(match n.0 { s::call | s::op_idx | s::yield_ | s::op_eqq => self.call(p, a)?,
            // does a lambda read this keyword? Used by shortest_path to avoid copies
            s::uses_q => Bool(match (&p.body, &a[0]) { (PBody::Code(c), Sym(k)) => c.params.kwrest.is_some() || !c.params.req.is_empty() || c.params.rest.is_some() || c.params.kw.iter().any(|q| q.0 == *k && q.3), _ => true }), s::to_proc => Proc(p.clone()), s::lambda_q => Bool(p.lambda), s::arity => Int(match &p.body { PBody::Code(c) => c.params.req.len() as i64, _ => -1 }), s::curry => return self.err("NotImplementedError", "curry is not supported"),
            s::op_shr => { let (p, q) = (p.clone(), a[0].clone()); Proc(ProcT::native(move |t, a| { let v = t.call(&p, a)?; t.send(&q, Sym2(s::call), &[v], None) })) } _ => return Ok(None) })
    }
    /// Is entry `i` in front of entry `j`?
    fn heap_lt(&self, h: &HeapObj, i: usize, j: usize) -> Res<bool> {
        if let Some(gt) = h.keyed {
            let (x, y) = { let k = h.keys.borrow(); if let (Int(x), Int(y)) = (&k[i], &k[j]) { return Ok(if gt { x > y } else { x < y }); } (k[i].clone(), k[j].clone()) };
            return Ok(self.send(&x, Sym2(if gt { s::op_gt } else { s::op_lt }), &[y], None)?.truthy());
        }
        let (x, y) = { let v = h.v.borrow(); (v[i].clone(), v[j].clone()) };
        match &h.cmp { Some(c) => Ok(self.call(c, &[x, y])?.truthy()), None => Ok(self.cmp(&x, &y)?.is_lt()) }
    }
    fn heap_key_of(&self, h: &HeapObj, x: &Value) -> Res {
        let p = h.cmp.as_ref().unwrap(); let PBody::Code(c) = &p.body else { return Ok(Nil) }; let N::Bin(_, b, _) = &c.body.k else { return Ok(Nil) };
        let env = Env::new(c.nslots, p.env.clone()); env.set(0, x.clone());
        self.eval(&b.0, &env, p.frame.as_ref().unwrap())
    }
    fn heap(&self, r: &Value, h: &HeapObj, n: Id, a: &[Value]) -> Opt {
        ok!(match n.0 {
            s::op_shl | s::push | s::add => { for x in a { if h.keyed.is_some() { let k = self.heap_key_of(h, x)?; h.keys.borrow_mut().push(k); } let mut i = h.v.borrow().len(); h.v.borrow_mut().push(x.clone()); while i > 0 { let p = (i - 1) / 2; if !self.heap_lt(h, i, p)? { break; } h.swap(i, p); i = p; } } r.clone() }
            s::pop | s::shift => { let c = h.v.borrow().len(); if c == 0 { ok!(Nil) } h.swap(0, c - 1); let top = h.v.borrow_mut().pop().unwrap(); h.keys.borrow_mut().pop(); let c = c - 1; let mut i = 0; loop { let mut m = i; for j in [2 * i + 1, 2 * i + 2] { if j < c && self.heap_lt(h, j, m)? { m = j; } } if m == i { break; } h.swap(i, m); i = m; } top }
            s::peek | s::first | s::min => h.v.borrow().first().cloned().unwrap_or(Nil), s::size | s::length | s::count => Int(h.v.borrow().len() as i64), s::empty_q => Bool(h.v.borrow().is_empty()), s::clear => { h.v.borrow_mut().clear(); h.keys.borrow_mut().clear(); r.clone() } s::to_a => Value::arr(h.v.borrow().clone()), _ => return Ok(None),
        })
    }

    // ---- objects and classes
    fn obj_m(&self, r: &Value, o: &ObjT, n: Id, a: &[Value], _b: Blk) -> Opt {
        if o.class.is_a(k::EXC as u32) { match n.0 { s::initialize => { o.set(Sym2(s::message), a.get(0).cloned().unwrap_or_else(|| Value::str(&o.class.name.str()))); ok!(Nil) } s::message | s::full_message => ok!(Value::string(self.to_s(&o.get(Sym2(s::message)))?)), s::backtrace => ok!(Value::arr(vec![Value::string(format!("line {}", if let Int(l) = o.get(intern("line")) { crate::errors::line_of(l as u32) } else { 0 }))])), _ => {} } }
        if let Some(f) = o.class.struct_fields() {
            match n.0 {
                s::initialize => { let (p, kw) = self.opts(a); if let (Some(h), true) = (&kw, p.is_empty()) { for x in f.iter() { o.set(*x, h.m.borrow().get(&Sym(*x)).cloned().unwrap_or(Nil)); } } else { if a.len() > f.len() { return self.err("ArgumentError", "struct size differs"); } for (i, x) in f.iter().enumerate() { o.set(*x, a.get(i).cloned().unwrap_or(Nil)); } } ok!(Nil) }
                s::to_a | s::values | s::deconstruct => ok!(Value::arr(f.iter().map(|x| o.get(*x)).collect())), s::members => ok!(Value::arr(f.iter().map(|x| Sym(*x)).collect())), s::to_h => { let mut m = OMap::default(); for x in f.iter() { m.insert(Sym(*x), o.get(*x)); } ok!(Value::hash(m)) }
                s::op_idx => ok!(match &a[0] { Int(i) => f.get(*i as usize).map_or(Nil, |x| o.get(*x)), x => o.get(intern(&self.strg(Some(x))?)) }), s::op_idxset => { let k = match &a[0] { Int(i) => f[*i as usize], x => intern(&self.strg(Some(x))?) }; o.set(k, a[1].clone()); ok!(a[1].clone()) }
                s::to_vec if f.len() == 2 => ok!(Value::vec2(Num::of(&o.get(f[0])).unwrap_or(Num::I(0)), Num::of(&o.get(f[1])).unwrap_or(Num::I(0)))),
                _ => { if a.is_empty() && f.contains(&n) { ok!(o.get(n)) } if a.len() == 1 { let m = n.str(); if let Some(m) = m.strip_suffix('=') { let k = intern(m); if f.contains(&k) { o.set(k, a[0].clone()); ok!(a[0].clone()) } } } }
            }
        }
        if n.0 == s::initialize { ok!(Nil) }
        let _ = r; Ok(None)
    }
    fn class_m(&self, r: &Value, c: &Rc<ClassT>, n: Id, a: &[Value], b: Blk) -> Opt {
        match (c.name.0, n.0, a) { (s::Math, s::sqrt, [Int(x)]) if *x >= 0 => ok!(Float((*x as f64).sqrt())), (s::Math, s::sqrt, [Float(x)]) if *x >= 0.0 => ok!(Float(x.sqrt())), (s::MD5, s::hexdigest, [Str(t)]) => ok!(Value::string(md5(t.s.borrow().as_bytes()))), _ => {} }
        let id = c.id as usize; let cn = c.name.str();
        // `class Point < Struct` is a struct class that has no fields yet
        let id = if id != k::STRUCT && c.is_a(k::STRUCT as u32) && c.struct_fields().is_none() { k::STRUCT } else { id };
        match n.0 {
            s::new => {
                ok!(match id {
                    k::HASH | k::MAP => { let h = HashObj::new(OMap::default(), id == k::MAP); if let Some(d) = a.get(0) { *h.def.borrow_mut() = d.clone(); } *h.def_proc.borrow_mut() = b.cloned(); Hash(Rc::new(h)) }
                    k::SET => { let l = match a.get(0) { Some(x) => self.to_vec(x)?, None => vec![] }; let mut o = vec![]; for x in l { o.push(match b { Some(b) => self.call1(b, x)?, None => x }); } Value::set_of(o) }
                    k::ARR => match a { [] => Value::arr(vec![]), [Arr(l)] => Value::arr(l.borrow().to_vec()), _ => { let c = self.int(a.get(0))?; let mut v = Vec::with_capacity(c.max(0) as usize); for i in 0..c { v.push(match b { Some(b) => self.call1(b, Int(i))?, None => a.get(1).cloned().unwrap_or(Nil) }); } Value::arr(v) } },
                    k::STR => Value::string(match a.get(0) { Some(x) => self.strg(Some(x))?, None => String::new() }),
                    k::VEC => { let (Some(x), Some(y)) = (a.get(0).and_then(Num::of), a.get(1).and_then(Num::of)) else { return self.err("TypeError", "Vector.new needs two numbers") }; Value::vec2(x, y) }
                    k::HEAP => { let cmp = match (b, a.get(0)) { (Some(b), _) => Some(b.clone()), (_, Some(Sym(x))) => Some(Rc::new(ProcT { body: PBody::Sym(*x), env: None, frame: None, lambda: true, tag: 0, spare: RefCell::new(None) })), _ => None }; let keyed = cmp.as_ref().and_then(heap_key); Heap(Rc::new(HeapObj { v: RefCell::new(vec![]), keys: RefCell::new(vec![]), cmp, keyed })) }
                    k::RANGE => Range(Rc::new((a[0].clone(), a[1].clone(), a.get(2).map_or(false, |x| x.truthy())))), k::PROC => Proc(self.need(b)?.clone()), k::REGEX => return Ok(Some(self.regex(&self.strg(a.get(0))?, "")?)),
                    k::STRUCT => { let (p, _) = self.opts(a); let cl = self.make_class(intern(""), c.clone()); let mut f = vec![]; for x in p { f.push(intern(&self.strg(Some(x))?)); } *cl.fields.borrow_mut() = Some(Rc::new(f)); let v = Class(cl.clone()); if let Some(b) = b { self.call_self(b, &v, Some(cl), &[])?; } v }
                    k::CLASS => { let sup = match a.get(0) { Some(Class(c)) => c.clone(), _ => self.core[0].clone() }; let cl = self.make_class(intern(""), sup); let v = Class(cl.clone()); if let Some(b) = b { self.call_self(b, &v, Some(cl), &[])?; } v }
                    901 | 902 => self.z3_new(id == 902)?,
                    _ if c.module => return self.no_method(r, n),
                    _ => { let mut z = c.sup.clone(); while let Some(x) = z { if matches!(x.id as usize, k::HASH | k::ARR | k::SET | k::STR | k::VEC) { return self.err("NotImplementedError", format!("subclasses of {} are not supported", x.name.str())); } z = x.sup.clone(); } let v = Obj(Rc::new(ObjT { class: c.clone(), iv: Default::default() })); self.send(&v, Sym2(s::initialize), a, b)?; v }
                })
            }
            s::name | s::to_s | s::inspect => ok!(Value::str(&cn)), s::superclass => ok!(c.sup.as_ref().map_or(Nil, |s| Class(s.clone()))), s::ancestors => { let mut l = vec![]; self.mro(c, &mut l); ok!(Value::arr(l.into_iter().map(Class).collect())) }
            s::op_eqq => ok!(Bool(self.case_eq(r, &a[0])?)), s::op_lt | s::op_le => { if let Class(o) = &a[0] { ok!(Bool(c.is_a(o.id) && (n.0 == s::op_le || c.id != o.id))) } }
            s::instance_methods | s::methods => ok!(Value::arr(c.methods.borrow().keys().map(|x| Sym(*x)).collect())), s::method_defined_q | s::instance_method => { let m = intern(&self.strg(a.get(0))?); let mut l = vec![]; self.mro(c, &mut l); ok!(Bool(l.iter().any(|x| x.methods.borrow().contains_key(&m)))) }
            s::const_get => { let n = intern(&self.strg(a.get(0))?); ok!(match self.const_get(c, n) { Some(v) => v, None => return self.err("NameError", format!("uninitialized constant {}", n.str())) }) }
            s::class_eval | s::module_eval | s::class_exec => { if let Some(b) = b { ok!(self.call_self(b, r, Some(c.clone()), &[])?) } let t = self.strg(a.get(0))?; ok!(self.run(&t, None, r, c)?) }
            s::class_variable_get => ok!(c.cv.borrow().get(&intern(self.strg(a.get(0))?.trim_start_matches('@'))).cloned().unwrap_or(Nil)), s::allocate => ok!(Obj(Rc::new(ObjT { class: c.clone(), iv: Default::default() }))),
            s::members => if let Some(f) = c.struct_fields() { ok!(Value::arr(f.iter().map(|x| Sym(*x)).collect())) },
            s::op_idx if c.struct_fields().is_some() || id == k::VEC => return self.class_m(r, c, Sym2(s::new), a, b),
            _ => {}
        }
        if matches!(n.0, s::file | s::file_test | s::test_q | s::part2_q | s::all_chars) { let fr = Rc::new(Frame { self_: r.clone(), cref: c.clone(), block: None, id: 0, meth: None, args: vec![], public_def: true }); return self.kernel(n, a, b, &fr); }
        // `Map.init_map` comes from Hash
        if let Some(p) = &c.sup { if id == k::MAP { return self.class_m(&Class(p.clone()), p, n, a, b); } }
        let f = |i: usize| -> Res<f64> { match a.get(i).and_then(float) { Some(x) => Ok(x), None => self.err("TypeError", "number expected") } };
        ok!(match (&*cn, n.0) {
            ("Set", s::op_idx) => Value::set_of(a.iter().cloned()), ("Array", s::wrap) => match &a[0] { Arr(_) => a[0].clone(), Nil => Value::arr(vec![]), x => Value::arr(vec![x.clone()]) }, ("Array", s::op_idx) => Value::arr(a.to_vec()),
            ("Hash", s::op_idx) => match &a[0] { Hash(_) => self.dup(&a[0]), x => self.send(x, Sym2(s::to_h), &[], None)? }, ("Hash", s::init_map) => { let (tx, ty) = (self.int(a.get(0))?, if a.len() > 1 { self.int(a.get(1))? } else { self.int(a.get(0))? }); let ch = a.get(2).cloned().unwrap_or(Value::str(".")); let mut m = OMap::default(); for y in 0..=ty { for x in 0..=tx { m.insert(Value::vi(x, y), ch.clone()); } } Hash(Rc::new(HashObj::new(m, true))) }
            ("Regexp", s::escape | s::quote) => Value::string(crate::regex::escape(&self.strg(a.get(0))?)), ("Regexp", s::union) => { let mut p = vec![]; for x in if let Some(Arr(l)) = a.get(0) { l.borrow().to_vec() } else { a.to_vec() } { p.push(match &x { Regex(r) => r.src.clone(), x => crate::regex::escape(&self.strg(Some(x))?) }); } self.regex(&p.join("|"), "")? }
            ("Math", s::sqrt) => { if f(0)? < 0.0 { return self.err("ArgumentError", "Numerical argument is out of domain - \"sqrt\""); } Float(f(0)?.sqrt()) } ("Integer", s::sqrt) => self.int_sqrt(a.get(0).unwrap_or(&Nil))?,
            ("Math", s::log2) => Float(f(0)?.log2()), ("Math", s::log10) => Float(f(0)?.log10()), ("Math", s::log) => Float(if a.len() > 1 { f(0)?.log(f(1)?) } else { f(0)?.ln() }), ("Math", s::sin) => Float(f(0)?.sin()), ("Math", s::cos) => Float(f(0)?.cos()), ("Math", s::tan) => Float(f(0)?.tan()), ("Math", s::atan2) => Float(f(0)?.atan2(f(1)?)), ("Math", s::atan) => Float(f(0)?.atan()), ("Math", s::hypot) => Float(f(0)?.hypot(f(1)?)), ("Math", s::exp) => Float(f(0)?.exp()), ("Math", s::cbrt) => Float(f(0)?.cbrt()),
            ("Z3", _) => return self.z3_module(n, a),
            ("Parallel", s::map | s::each | s::flat_map) => {
                let (p, o) = self.opts(a); let b = self.need(b)?;
                let mname = n;
                let opt = |k: u32| -> Res<Option<usize>> { match o.as_ref().and_then(|h| h.m.borrow().get(&Sym(Sym2(k))).cloned()) { Some(v) => Ok(Some(self.int(Some(&v))?.max(0) as usize)), None => Ok(None) } };
                // threads share their variables, so `in_threads` runs one after the other
                let n = if opt(s::in_threads)?.is_some() { 1 } else { opt(s::in_processes)?.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get())) };
                let Some(l) = p.get(0) else { return self.err("ArgumentError", "wrong number of arguments") };
                let r = self.parallel_map(self.to_vec(l)?, n, b)?;
                match mname.0 { s::each => l.clone(), s::flat_map => { let v = Value::arr(r); self.send(&v, Sym2(s::flatten), &[Int(1)], None)? } _ => Value::arr(r) }
            } ("Marshal", s::load | s::dump) => if n.0 == s::load { self.copy(&a[0], &mut Default::default()) } else { a[0].clone() },
            ("File", s::read) => { let p = self.strg(a.get(0))?; match std::fs::read_to_string(&p) { Ok(t) => Value::string(t), Err(e) => return self.err("StandardError", format!("{p}: {e}")) } } ("File", s::exist_q) => Bool(std::path::Path::new(&self.strg(a.get(0))?).exists()), ("File", s::write) => { let p = self.strg(a.get(0))?; if let Err(e) = std::fs::write(&p, self.strg(a.get(1))?) { return self.err("StandardError", format!("{p}: {e}")); } Nil } ("File", s::readlines) => { let p = self.strg(a.get(0))?; match std::fs::read_to_string(&p) { Ok(t) => Value::arr(t.lines().map(Value::str).collect()), Err(e) => return self.err("StandardError", format!("{p}: {e}")) } }
            ("Process", s::clock_gettime) => Float(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()), ("Time", s::now | s::new) => { let o = self::ObjT { class: c.clone(), iv: Default::default() }; o.set(intern("epoch"), Float(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64())); Obj(Rc::new(o)) }
            ("BigDecimal", s::limit | s::mode) => Int(100),
            ("JSON", s::parse) => { let sym = self.opts(a).1.and_then(|h| h.m.borrow().get(&Value::sym("symbolize_names")).cloned()).map_or(false, |v| v.truthy()); self.json_parse(&self.strg(a.get(0))?, sym)? } ("JSON", s::generate | s::dump) => Value::string(self.json(&a[0])?), ("MD5", s::hexdigest) => Value::string(md5(self.strg(a.get(0))?.as_bytes())), ("ENV", s::op_idx) => std::env::var(self.strg(a.get(0))?).map_or(Nil, Value::string),
            _ => return Ok(None),
        })
    }
    pub fn rand(&self) -> u64 { let mut x = self.rng.get(); x ^= x << 13; x ^= x >> 7; x ^= x << 17; self.rng.set(x); x >> 1 }

    // ---- functions without a receiver
    pub fn kernel(&self, n: Id, a: &[Value], b: Blk, fr: &Rc<Frame>) -> Opt {
        let me = &fr.self_;
        let cls = || match me { Class(c) => c.clone(), _ => fr.cref.clone() };
        ok!(match n.0 {
            s::puts => { if a.is_empty() { self.write("\n"); } for x in a { if let Arr(l) = x { let l = l.borrow().to_vec(); if l.is_empty() { self.write("\n"); } for y in &l { self.kernel(n, std::slice::from_ref(y), None, fr)?; } } else { let mut t = self.to_s(x)?; if !t.ends_with('\n') { t.push('\n'); } self.write(&t); } } Nil }
            s::print => { for x in a { self.write(&self.to_s(x)?); } Nil } s::p | s::pp => { for x in a { self.write(&(self.inspect(x)? + "\n")); } match a.len() { 0 => Nil, 1 => a[0].clone(), _ => Value::arr(a.to_vec()) } }
            s::raise => { let e = match a.get(0) { None => self.exc("RuntimeError", "unhandled exception".into()), Some(Class(_)) => { let e = self.send(&a[0], Sym2(s::new), &a[1..], None)?; if let Obj(o) = &e { o.set(intern("line"), Int(self.line.get() as i64)); } e } Some(Obj(o)) if o.class.is_a(k::EXC as u32) => a[0].clone(), Some(x) => self.exc("RuntimeError", self.to_s(x)?) }; return Err(Box::new(Ctrl::Raise(e))); }
            s::loop_ => {
                let b = self.need(b)?; let mut at = if b.lambda { i64::MAX } else if let PBody::Code(c) = &b.body { self.hand_over(c, n, crate::jit::STEP) } else { i64::MAX };
                loop {
                    let r = if at <= 0 { at = i64::MAX; let PBody::Code(c) = &b.body else { unreachable!() }; match self.rest(b, c, n, crate::jit::STEP, &Nil, [0; 3]) { Some(r) => r.map(|_| ()), None => self.run_block(b, &[]) } } else { at -= 1; self.run_block(b, &[]) };
                    match r { Err(e) if e.is_stop() => break, x => { x?; } }
                } Nil
            }
            s::lambda => Proc(self.to_lambda(self.need(b)?)), s::proc => Proc(self.need(b)?.clone()), s::block_given_q => Bool(fr.block.is_some()),
            s::rand | s::srand => match a.get(0) { None => Float((self.rand() >> 10) as f64 / (1u64 << 53) as f64), Some(Int(i)) if *i > 0 => Int((self.rand() % *i as u64) as i64), Some(Range(q)) => match (&q.0, &q.1) { (Int(x), Int(y)) => Int(x + (self.rand() % (y - x + 1) as u64) as i64), (x, y) => { let (x, y) = (Num::of(x).unwrap_or(Num::I(0)).f(), Num::of(y).unwrap_or(Num::I(1)).f()); Float(x + (y - x) * ((self.rand() >> 10) as f64 / (1u64 << 53) as f64)) } }, _ => Int(0) },
            s::format | s::sprintf => Value::string(self.format(&self.strg(a.get(0))?, &a[1..])?), s::printf => { let t = self.format(&self.strg(a.get(0))?, &a[1..])?; self.write(&t); Nil }
            s::Integer => match &a[0] { Str(t) => { let t = t.s.borrow(); match BigInt::parse(t.trim(), 10) { Some(b) => b.value(), None => return self.err("ArgumentError", format!("invalid value for Integer(): {t:?}")) } } x => self.send(x, Sym2(s::to_i), &[], None)? }, s::Float => match &a[0] { Str(t) => match t.s.borrow().trim().parse() { Ok(f) => Float(f), Err(_) => return self.err("ArgumentError", "invalid value for Float()") }, x => self.send(x, Sym2(s::to_f), &[], None)? }, s::BigDecimal => self.dec_new(&a[0])?, s::String => Value::string(self.to_s(&a[0])?), s::Array => Value::arr(self.to_vec(&a[0])?),
            s::eval => { let t = self.strg(a.get(0))?; self.run(&t, None, me, &fr.cref)? } s::exit | s::abort => return Err(Box::new(Ctrl::Stop)), s::sleep => { if let Some(x) = a.get(0).and_then(Num::of) { std::thread::sleep(std::time::Duration::from_secs_f64(x.f())); } Nil } s::binding => me.clone(), s::gets => Nil,
            s::catch => { let tag = a.get(0).cloned().unwrap_or(Nil); match self.call1(self.need(b)?, tag.clone()) { Err(e) if matches!(&*e, Ctrl::Throw(q) if q.0 == tag) => { let Ctrl::Throw(q) = *e else { unreachable!() }; q.1 } x => x? } } s::throw => return Err(Box::new(Ctrl::Throw(Box::new((a[0].clone(), a.get(1).cloned().unwrap_or(Nil)))))),
            s::require | s::require_relative | s::load => Bool(self.require(&self.strg(a.get(0))?)?),
            s::attr_accessor | s::attr_reader | s::attr_writer => { let c = cls(); for x in a { let m = intern(&self.strg(Some(x))?); let t = if fr.public_def { &c.methods } else { &c.smethods }; if n.0 != s::attr_writer { t.borrow_mut().insert(m, Rc::new(Method { name: m, body: MBody::Get(m), owner: c.id, cref: c.clone(), frame: Default::default(), env: Default::default(), seen: Default::default() })); } if n.0 != s::attr_reader { let w = intern(&format!("{}=", m.str())); t.borrow_mut().insert(w, Rc::new(Method { name: w, body: MBody::Set(m), owner: c.id, cref: c.clone(), frame: Default::default(), env: Default::default(), seen: Default::default() })); } } self.bump(); Nil }
            s::alias_method => { let c = cls(); let (new, old) = (intern(&self.strg(a.get(0))?), intern(&self.strg(a.get(1))?)); let mut l = vec![]; self.mro(&c, &mut l); let m = l.iter().find_map(|x| x.methods.borrow().get(&old).cloned()).unwrap_or_else(|| Rc::new(Method { name: old, body: MBody::Core(old), owner: c.id, cref: c.clone(), frame: Default::default(), env: Default::default(), seen: Default::default() })); c.methods.borrow_mut().insert(new, m); self.bump(); Sym(new) }
            s::define_method | s::define_singleton_method => { let c = cls(); let m = intern(&self.strg(a.get(0))?); let p = match (b, a.get(1)) { (Some(b), _) => b.clone(), (_, Some(Proc(p))) => p.clone(), _ => return self.err("ArgumentError", "no block given") }; let e = Rc::new(Method { name: m, body: MBody::Proc(p), owner: c.id, cref: c.clone(), frame: Default::default(), env: Default::default(), seen: Default::default() }); if n.0 == s::define_method { c.methods.borrow_mut().insert(m, e); } else { c.smethods.borrow_mut().insert(m, e); } self.bump(); Sym(m) }
            s::include | s::extend | s::prepend if matches!(me, Class(_)) => { let c = cls(); for x in a { let Class(m) = x else { return self.err("TypeError", "module expected") }; if n.0 == s::extend { c.exts.borrow_mut().push(m.clone()) } else { c.incs.borrow_mut().push(m.clone()) } } self.bump(); me.clone() }
            s::private | s::public | s::protected | s::module_function | s::private_class_method | s::private_constant | s::attr => Nil,
            s::file => return self.input(me, false).map(Some), s::file_test => return self.input(me, true).map(Some), s::test_q => Bool(self.test_input.get()), s::part2_q => Bool(self.part2.get()),
            s::while_stable => { let k = a.get(0).cloned().unwrap_or(Value::str("main")); self.stable.borrow_mut().insert(k.clone(), true); let b = self.need(b)?; while self.stable.borrow().get(&k) == Some(&true) { self.stable.borrow_mut().insert(k.clone(), false); self.call(b, &[])?; } Nil }
            s::stable | s::unstable => { self.stable.borrow_mut().insert(a.get(0).cloned().unwrap_or(Value::str("main")), n.0 == s::stable); Nil }
            s::cache => { let mut k = vec![Int(self.block_id(b))]; k.extend(a.iter().map(|x| self.deep_dup(x))); let k = Value::arr(k); if let Some(v) = self.cache.borrow().get(&k) { ok!(v.clone()); } let v = self.call(self.need(b)?, &[])?; self.cache.borrow_mut().insert(k, v.clone()); v } s::reset_cache => { self.cache.borrow_mut().clear(); Nil }
            s::ddup => self.copy(&a[0], &mut Default::default()), s::all_chars => Value::arr(('a'..='z').chain('A'..='Z').map(|c| char_text(c)).collect()),
            _ => return Ok(None),
        })
    }
    /// Identity of the source block, so every `cache` call site has its own entries.
    fn block_id(&self, b: Blk) -> i64 { match b.map(|b| &b.body) { Some(PBody::Code(c)) => Rc::as_ptr(c) as usize as i64, _ => 0 } }
    fn require(&self, n: &str) -> Res<bool> {
        let cur = self.cur_file.borrow().clone(); let dir = cur.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        for d in [dir.clone(), dir.join(".."), std::path::PathBuf::from(".")] { for e in ["", ".rb", ".rsb"] { let p = d.join(format!("{n}{e}")); if p.is_file() { let c = p.canonicalize().unwrap_or(p.clone()); if Some(&c) == cur.canonicalize().ok().as_ref() { continue; } if self.loaded.borrow().contains(&c) { return Ok(false); } self.loaded.borrow_mut().push(c); let t = std::fs::read_to_string(&p).unwrap_or_default(); let file = p.to_string_lossy().into_owned(); *self.cur_file.borrow_mut() = p; let r = self.run(&t, Some(&file), &self.main.clone(), &self.core[0]); *self.cur_file.borrow_mut() = cur; r?; return Ok(true); } } }
        // gems are part of the core or not available, both are fine at this point
        if n.contains('/') && n.starts_with('.') { return self.err("StandardError", format!("cannot load such file -- {n}")); }
        Ok(false)
    }
}

impl HeapObj { fn swap(&self, i: usize, j: usize) { self.v.borrow_mut().swap(i, j); if self.keyed.is_some() { self.keys.borrow_mut().swap(i, j); } } }
/// Recognizes `|a, b| f(a) < f(b)` with the same simple calculation on both sides. The result says if it is `>`.
fn heap_key(p: &Rc<ProcT>) -> Option<bool> {
    fn same(l: &Node, r: &Node) -> bool {
        match (&l.k, &r.k) {
            (N::LVar(0, 0), N::LVar(0, 1)) => true, (N::Lit(x), N::Lit(y)) => x == y, (N::Str(x, _), N::Str(y, _)) => x == y,
            (N::Idx(x, _), N::Idx(y, _)) => same(&x.0, &y.0) && same(&x.1, &y.1),
            (N::Bin(o, x, _), N::Bin(q, y, _)) => o == q && matches!(o, Op::Add | Op::Sub | Op::Mul) && same(&x.0, &y.0) && same(&x.1, &y.1),
            _ => false,
        }
    }
    let PBody::Code(c) = &p.body else { return None };
    match &c.body.k { N::Bin(op @ (Op::Lt | Op::Gt), b, _) if c.params.plain == Some(2) && same(&b.0, &b.1) => Some(*op == Op::Gt), _ => None }
}

#[inline(always)] pub fn pair(a: Value, b: Option<Value>) -> Value { match b { Some(b) => Value::arr(vec![a, b]), None => a } }

fn md5(d: &[u8]) -> String {
    let mut h = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476]; let mut c = d.chunks_exact(64); for x in &mut c { md5_block(&mut h, x.try_into().unwrap()); }
    let r = c.remainder(); let mut e = [0u8; 128]; e[..r.len()].copy_from_slice(r); e[r.len()] = 0x80; let n = if r.len() < 56 { 64 } else { 128 }; e[n - 8..n].copy_from_slice(&((d.len() as u64) * 8).to_le_bytes());
    for x in e[..n].chunks_exact(64) { md5_block(&mut h, x.try_into().unwrap()); }
    let mut o = [0u8; 32]; for (i, b) in h.iter().flat_map(|x| x.to_le_bytes()).enumerate() { o[i * 2] = b"0123456789abcdef"[(b >> 4) as usize]; o[i * 2 + 1] = b"0123456789abcdef"[(b & 15) as usize]; }
    o.iter().map(|b| *b as char).collect()
}
const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391];
#[inline(never)] fn md5_block(h: &mut [u32; 4], x: &[u8; 64]) {
    let w: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes([x[4 * i], x[4 * i + 1], x[4 * i + 2], x[4 * i + 3]])); let [mut a, mut b, mut c, mut d] = *h;
    macro_rules! four { ($f:expr, $i:expr, $m:expr, $n:expr, $s:expr) => {
        a = b.wrapping_add(a.wrapping_add($f(b, c, d)).wrapping_add(MD5_K[$i]).wrapping_add(w[($i * $m + $n) % 16]).rotate_left($s[0])); d = a.wrapping_add(d.wrapping_add($f(a, b, c)).wrapping_add(MD5_K[$i + 1]).wrapping_add(w[(($i + 1) * $m + $n) % 16]).rotate_left($s[1]));
        c = d.wrapping_add(c.wrapping_add($f(d, a, b)).wrapping_add(MD5_K[$i + 2]).wrapping_add(w[(($i + 2) * $m + $n) % 16]).rotate_left($s[2])); b = c.wrapping_add(b.wrapping_add($f(c, d, a)).wrapping_add(MD5_K[$i + 3]).wrapping_add(w[(($i + 3) * $m + $n) % 16]).rotate_left($s[3]));
    } }
    macro_rules! round { ($f:expr, $i:expr, $m:expr, $n:expr, $s:expr) => { four!($f, $i, $m, $n, $s); four!($f, $i + 4, $m, $n, $s); four!($f, $i + 8, $m, $n, $s); four!($f, $i + 12, $m, $n, $s); } }
    round!(|x: u32, y: u32, z: u32| z ^ (x & (y ^ z)), 0, 1, 0, [7u32, 12, 17, 22]); round!(|x: u32, y: u32, z: u32| y ^ (z & (x ^ y)), 16, 5, 1, [5u32, 9, 14, 20]);
    round!(|x: u32, y: u32, z: u32| x ^ y ^ z, 32, 3, 5, [4u32, 11, 16, 23]); round!(|x: u32, y: u32, z: u32| y ^ (x | !z), 48, 7, 0, [6u32, 10, 15, 21]);
    *h = [h[0].wrapping_add(a), h[1].wrapping_add(b), h[2].wrapping_add(c), h[3].wrapping_add(d)];
}
