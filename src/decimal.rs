//! `BigDecimal`: exact decimal numbers. Results are rounded to 100 digits, like `BigDecimal.limit(100)` in helper.rb.
use crate::bigint::{big, BigInt};
use crate::interp::Interp;
use crate::value::{Value::*, *};
use std::cmp::Ordering;
use std::rc::Rc;

const DIGITS: i64 = 100;
/// Value is `m` * 10 ** `e`, without trailing zeros in `m`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Decimal { m: BigInt, e: i64 }

thread_local! { static TENS: std::cell::RefCell<Vec<Rc<BigInt>>> = const { std::cell::RefCell::new(vec![]) }; }
/// Powers of ten, the usual ones are calculated once.
fn ten(n: i64) -> Rc<BigInt> {
    if n > 400 { return Rc::new(BigInt::from_i128(10).pow(n as u64)); }
    TENS.with(|t| { let mut t = t.borrow_mut(); while t.len() <= n as usize { let x = match t.last() { None => int(1), Some(l) => l.mul(&int(10)) }; t.push(Rc::new(x)); } t[n as usize].clone() })
}
fn int(i: i128) -> BigInt { BigInt::from_i128(i) }
impl Decimal {
    pub fn new(m: BigInt, e: i64) -> Decimal {
        let (mut m, mut e) = (m, e);
        // 332 bits always fit into 100 digits
        let digits = if m.bits() <= 332 { 0 } else { m.abs().text(10).len() as i64 };
        if digits > DIGITS { let cut = digits - DIGITS; m = half_up(&m, &ten(cut)); e += cut; }
        if m == int(0) { return Decimal { m, e: 0 }; }
        let (m2, zeros) = m.strip_zeros(); m = m2; e += zeros;
        Decimal { m, e }
    }
    pub fn parse(s: &str) -> Option<Decimal> {
        let s = s.trim().replace('_', ""); let (n, x) = match s.find(['e', 'E']) { Some(i) => (&s[..i], s[i + 1..].parse::<i64>().ok()?), None => (&s[..], 0) };
        let (a, b) = n.split_once('.').unwrap_or((n, "")); Some(Decimal::new(BigInt::parse(&format!("{a}{b}"), 10)?, x - b.len() as i64))
    }
    pub fn of(v: &Value) -> Option<Decimal> { match v { Dec(d) => Some((**d).clone()), Float(f) if f.is_finite() => Decimal::parse(&format!("{f:e}")), v => big(v).map(|m| Decimal::new(m, 0)) } }
    fn rc(v: &Value) -> Option<Rc<Decimal>> { if let Dec(d) = v { Some(d.clone()) } else { Decimal::of(v).map(Rc::new) } }
    /// Both numbers with the same exponent.
    fn same(&self, o: &Decimal) -> (BigInt, BigInt, i64) { let e = self.e.min(o.e); let up = |d: &Decimal| if d.e == e { d.m.clone() } else { d.m.mul(&ten(d.e - e)) }; (up(self), up(o), e) }
    fn add(&self, o: &Decimal) -> Decimal { let (a, b, e) = self.same(o); Decimal::new(a.add(&b), e) }
    fn neg(&self) -> Decimal { Decimal { m: self.m.negate(), e: self.e } }
    fn mul(&self, o: &Decimal) -> Decimal { Decimal::new(self.m.mul(&o.m), self.e + o.e) }
    fn div(&self, o: &Decimal) -> Decimal { let more = (36 + (o.m.bits() as i64 - self.m.bits() as i64) * 30103 / 100_000).max(0); Decimal::new(self.m.mul(&ten(more)).divmod(&o.m).0, self.e - more - o.e) }
    pub fn cmp(&self, o: &Decimal) -> Ordering { let z = int(0); let (p, q) = (self.m.cmp(&z), o.m.cmp(&z)); if p != q || p.is_eq() { return p.cmp(&q); } let (a, b, _) = self.same(o); a.cmp(&b) }
    pub fn f(&self) -> f64 { format!("{}e{}", self.m.text(10), self.e).parse().unwrap_or(f64::NAN) }
    fn floor(&self) -> BigInt { if self.e >= 0 { self.m.mul(&ten(self.e)) } else { self.m.divmod(&ten(-self.e)).0 } }
    fn round(&self, n: i64) -> Decimal { if -self.e <= n { self.clone() } else { Decimal::new(half_up(&self.m, &ten(-self.e - n)), -n) } }
    pub fn text(&self) -> String {
        let t = self.m.abs().text(10); let sign = if self.m < int(0) { "-" } else { "" };
        if self.e >= 0 { return format!("{sign}{t}{}.0", "0".repeat(self.e as usize)); }
        let n = -self.e as usize; let t = if t.len() <= n { "0".repeat(n - t.len() + 1) + &t } else { t };
        format!("{sign}{}.{}", &t[..t.len() - n], &t[t.len() - n..])
    }
}
/// Division rounded half away from zero.
fn half_up(a: &BigInt, b: &BigInt) -> BigInt { let (q, r) = a.abs().divmod(b); let q = if r.add(&r) >= *b { q.add(&int(1)) } else { q }; if *a < int(0) { q.negate() } else { q } }
fn wrap(d: Decimal) -> Value { Dec(Rc::new(d)) }

impl Interp {
    /// Calculation where one side is a BigDecimal.
    pub fn dec_op(&self, n: Id, x: &Value, y: &Value) -> Res {
        // infinity and NaN only exist as floats
        for v in [x, y] { if let Float(f) = v { if !f.is_finite() { let g = |v: &Value| crate::bigint::float(v).unwrap_or(f64::NAN); return self.send(&Float(g(x)), n, &[Float(g(y))], None); } } }
        let (Some(a), Some(b)) = (Decimal::rc(x), Decimal::rc(y)) else { return self.err("TypeError", format!("{} can't be coerced into BigDecimal", self.inspect(if Decimal::of(x).is_none() { x } else { y })?)) };
        let zero = b.m == int(0);
        Ok(match n.0 {
            s::op_add => wrap(a.add(&b)), s::op_sub => wrap(a.add(&b.neg())), s::op_mul => wrap(a.mul(&b)),
            s::op_div | s::fdiv if zero => Float(if a.m == int(0) { f64::NAN } else if a.m < int(0) { f64::NEG_INFINITY } else { f64::INFINITY }),
            s::op_mod | s::modulo | s::div | s::divmod if zero => return self.err("ZeroDivisionError", "divided by 0"), s::op_div | s::fdiv => wrap(a.div(&b)),
            s::op_mod | s::modulo | s::div | s::divmod => { let (p, q, e) = a.same(&b); let (d, m) = p.divmod(&q); let m = wrap(Decimal::new(m, e)); match n.0 { s::div => d.value(), s::divmod => Value::arr(vec![d.value(), m]), _ => m } }
            s::op_lt => Bool(a.cmp(&b).is_lt()), s::op_gt => Bool(a.cmp(&b).is_gt()), s::op_le => Bool(a.cmp(&b).is_le()), s::op_ge => Bool(a.cmp(&b).is_ge()),
            s::op_pow | s::pow => { let Int(p) = y else { return Ok(Float(a.f().powf(b.f()))) }; let mut o = Decimal::new(int(1), 0); let mut base = (*a).clone(); let mut p2 = p.unsigned_abs(); while p2 > 0 { if p2 & 1 == 1 { o = o.mul(&base); } base = base.mul(&base); p2 >>= 1; } wrap(if *p < 0 { Decimal::new(int(1), 0).div(&o) } else { o }) }
            _ => return self.no_method(x, n),
        })
    }
    pub fn dec_method(&self, r: &Value, d: &Decimal, n: Id, a: &[Value]) -> Res<Option<Value>> {
        let zero = int(0); let digits = match a.get(0) { Some(Int(i)) => Some(*i), _ => None };
        Ok(Some(match n.0 {
            s::op_add | s::op_sub | s::op_mul | s::op_div | s::op_mod | s::modulo | s::op_pow | s::pow | s::div | s::divmod | s::fdiv | s::op_lt | s::op_gt | s::op_le | s::op_ge if a.len() == 1 => self.dec_op(n, r, &a[0])?,
            s::to_f => Float(d.f()), s::to_i | s::to_int | s::truncate if digits.is_none() => if d.m < zero { d.neg().floor().negate().value() } else { d.floor().value() },
            s::floor => match digits { Some(k) => wrap(Decimal::new(Decimal { m: d.m.clone(), e: d.e + k }.floor(), -k)), None => d.floor().value() }, s::ceil => match digits { Some(k) => wrap(Decimal::new(Decimal { m: d.m.negate(), e: d.e + k }.floor().negate(), -k)), None => d.neg().floor().negate().value() },
            s::round => match digits { Some(k) => wrap(d.round(k)), None => d.round(0).floor().value() }, s::abs => wrap(Decimal { m: d.m.abs(), e: d.e }), s::abs2 => wrap(d.mul(d)), s::op_neg => wrap(d.neg()),
            s::zero_q => Bool(d.m == zero), s::negative_q => Bool(d.m < zero), s::positive_q => Bool(d.m > zero), s::nan_q => Bool(false), s::finite_q => Bool(true), s::infinite_q => Nil, s::to_d => r.clone(),
            s::sqrt => { if d.m < zero { return self.err("ArgumentError", "square root of a negative number"); } let mut e = d.e - 2 * DIGITS; if e % 2 != 0 { e -= 1; } let Some(root) = big(&self.int_sqrt(&d.m.mul(&ten(d.e - e)).value())?) else { return Ok(None) }; wrap(Decimal::new(root, e / 2)) }
            _ => return Ok(None),
        }))
    }
    pub fn dec_new(&self, v: &Value) -> Res { match match v { Str(t) => Decimal::parse(&t.s.borrow()), v => Decimal::of(v) } { Some(d) => Ok(wrap(d)), None => self.err("ArgumentError", format!("invalid value for BigDecimal(): {}", self.inspect(v)?)) } }
}
