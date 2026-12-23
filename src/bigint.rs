//! Integers of any size. Only used when a result does not fit into 64 bits, everything else stays a plain `i64`.
use crate::interp::{Interp, Sym2};
use crate::value::{Value::*, *};
use std::cmp::Ordering;
use std::rc::Rc;

/// Sign and magnitude, lowest digit first, no leading zeros.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct BigInt { neg: bool, d: Vec<u32> }

fn trim(d: &mut Vec<u32>) { while d.last() == Some(&0) { d.pop(); } }
fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering { a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev())) }
fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (a, b) = if a.len() < b.len() { (b, a) } else { (a, b) };
    let mut o = Vec::with_capacity(a.len() + 1); let mut c = 0u64;
    for (i, x) in a.iter().enumerate() { c += *x as u64 + *b.get(i).unwrap_or(&0) as u64; o.push(c as u32); c >>= 32; }
    if c > 0 { o.push(c as u32); }
    o
}
/// a - b for a >= b
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut o = Vec::with_capacity(a.len()); let mut c = 0i64;
    for (i, x) in a.iter().enumerate() { let mut v = *x as i64 - *b.get(i).unwrap_or(&0) as i64 + c; c = 0; if v < 0 { v += 1 << 32; c = -1; } o.push(v as u32); }
    trim(&mut o); o
}
fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut o = vec![0u32; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        let mut c = 0u64;
        for (j, y) in b.iter().enumerate() { c += *x as u64 * *y as u64 + o[i + j] as u64; o[i + j] = c as u32; c >>= 32; }
        o[i + b.len()] = c as u32;
    }
    trim(&mut o); o
}
fn div_small(a: &[u32], b: u32) -> (Vec<u32>, u32) {
    let mut o = vec![0; a.len()]; let mut r = 0u64;
    for i in (0..a.len()).rev() { r = r << 32 | a[i] as u64; o[i] = (r / b as u64) as u32; r %= b as u64; }
    trim(&mut o); (o, r as u32)
}
/// Quotient and rest, Knuth's algorithm D.
fn div_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less { return (vec![], a.to_vec()); }
    if b.len() == 1 { let (q, r) = div_small(a, b[0]); return (q, if r == 0 { vec![] } else { vec![r] }); }
    let s = b.last().unwrap().leading_zeros();
    let (b, mut a) = (shl_mag(b, s as usize), shl_mag(a, s as usize));
    let n = b.len(); a.resize(a.len().max(n) + 1, 0);
    let m = a.len() - n - 1;
    let mut q = vec![0u32; m + 1];
    let (b1, b2) = (b[n - 1] as u64, b[n - 2] as u64);
    for j in (0..=m).rev() {
        let top = (a[j + n] as u64) << 32 | a[j + n - 1] as u64;
        let (mut qh, mut rh) = (top / b1, top % b1);
        while qh >= 1 << 32 || qh * b2 > (rh << 32 | a[j + n - 2] as u64) { qh -= 1; rh += b1; if rh >= 1 << 32 { break; } }
        let (mut borrow, mut carry) = (0i64, 0u64);
        for i in 0..n { let p = qh * b[i] as u64 + carry; carry = p >> 32; let t = a[i + j] as i64 - borrow - (p & 0xFFFF_FFFF) as i64; a[i + j] = t as u32; borrow = (t < 0) as i64; }
        let t = a[j + n] as i64 - borrow - carry as i64; a[j + n] = t as u32;
        if t < 0 { qh -= 1; let mut c = 0u64; for i in 0..n { c += a[i + j] as u64 + b[i] as u64; a[i + j] = c as u32; c >>= 32; } a[j + n] = (a[j + n] as u64 + c) as u32; }
        q[j] = qh as u32;
    }
    trim(&mut q); a.truncate(n); trim(&mut a);
    (q, shr_mag(&a, s as usize))
}
fn shl_mag(a: &[u32], n: usize) -> Vec<u32> {
    let mut o = vec![0; n / 32]; let b = n % 32; let mut c = 0u32;
    for x in a { if b == 0 { o.push(*x); } else { o.push(x << b | c); c = x >> (32 - b); } }
    if c > 0 { o.push(c); }
    trim(&mut o); o
}
fn shr_mag(a: &[u32], n: usize) -> Vec<u32> {
    let (w, b) = (n / 32, n % 32); if w >= a.len() { return vec![]; }
    let a = &a[w..]; let mut o: Vec<u32> = (0..a.len()).map(|i| if b == 0 { a[i] } else { a[i] >> b | a.get(i + 1).map_or(0, |x| x << (32 - b)) }).collect();
    trim(&mut o); o
}

impl BigInt {
    fn new(neg: bool, mut d: Vec<u32>) -> BigInt { trim(&mut d); BigInt { neg: neg && !d.is_empty(), d } }
    pub fn from_i128(i: i128) -> BigInt { let mut m = i.unsigned_abs(); let mut d = vec![]; while m > 0 { d.push(m as u32); m >>= 32; } BigInt { neg: i < 0, d } }
    /// None for infinity and NaN
    pub fn from_f64(f: f64) -> Option<BigInt> {
        if !f.is_finite() { return None; }
        let f = f.trunc(); if f.abs() < 1e38 { return Some(BigInt::from_i128(f as i128)); }
        let b = f.to_bits(); let e = ((b >> 52) & 0x7FF) as usize - 1075; let m = (b & ((1 << 52) - 1)) | 1 << 52;
        Some(BigInt::new(f < 0.0, shl_mag(&[m as u32, (m >> 32) as u32], e)))
    }
    pub fn parse(s: &str, base: u32) -> Option<BigInt> {
        let (neg, s) = match s.strip_prefix('-') { Some(r) => (true, r), None => (false, s.strip_prefix('+').unwrap_or(s)) };
        if base == 10 && s.len() > 40 {
            // 18 digits at once
            let s: Vec<u8> = s.bytes().filter(|c| *c != b'_').collect(); if !s.iter().all(|c| c.is_ascii_digit()) { return None; }
            let mut l: Vec<u64> = Vec::with_capacity(s.len() / 19 + 1); let first = s.len() % 18; let num = |c: &[u8]| c.iter().fold(0u64, |n, d| n * 10 + (d - b'0') as u64);
            if first > 0 { l.push(num(&s[..first])); }
            // four times 18 digits in one go: every step only waits for the one before at the same place, so the processor works on all of them at once
            let rest = &s[first..]; let single = rest.len() % 72;
            for c in rest[..single].chunks(18) { let mut c = num(c) as u128; for x in l.iter_mut() { c += *x as u128 * 1_000_000_000_000_000_000; *x = c as u64; c >>= 64; } if c > 0 { l.push(c as u64); } }
            for g in rest[single..].chunks(72) {
                let mut c = [num(&g[..18]), num(&g[18..36]), num(&g[36..54]), num(&g[54..])]; l.extend([0; 4]);
                for x in l.iter_mut() { let mut v = *x; for q in c.iter_mut() { let t = v as u128 * 1_000_000_000_000_000_000 + *q as u128; v = t as u64; *q = (t >> 64) as u64; } *x = v; }
                while l.last() == Some(&0) { l.pop(); }
            }
            return Some(BigInt::new(neg, l.iter().flat_map(|x| [*x as u32, (*x >> 32) as u32]).collect()));
        }
        let mut d: Vec<u32> = vec![]; let mut any = false;
        for c in s.chars() { if c == '_' { continue; } let mut c = c.to_digit(base)? as u64; any = true; for x in d.iter_mut() { c += *x as u64 * base as u64; *x = c as u32; c >>= 32; } if c > 0 { d.push(c as u32); } }
        if any { Some(BigInt::new(neg, d)) } else { None }
    }
    pub fn text(&self, base: u32) -> String {
        if self.d.is_empty() { return "0".into(); }
        // cut off as many digits at once as fit into 32 bits
        let (mut chunk, mut n) = (base, 1); while let Some(c) = chunk.checked_mul(base) { chunk = c; n += 1; }
        let mut d = self.d.clone(); let mut o: Vec<char> = vec![];
        while !d.is_empty() { let (q, mut r) = div_small(&d, chunk); d = q; for _ in 0..n { if d.is_empty() && r == 0 { break; } o.push(std::char::from_digit(r % base, base).unwrap()); r /= base; } }
        if self.neg { o.push('-'); }
        o.iter().rev().collect()
    }
    /// Back to a plain integer if it fits.
    pub fn value(self) -> Value {
        if self.d.len() <= 2 { let m = *self.d.first().unwrap_or(&0) as i128 | (*self.d.get(1).unwrap_or(&0) as i128) << 32; let i = if self.neg { -m } else { m }; if let Ok(i) = i64::try_from(i) { return Int(i); } }
        Big(Rc::new(self))
    }
    pub fn f(&self) -> f64 {
        // the top 64 bits decide, the lowest of them remembers if there was more
        let n = self.bits(); if n <= 64 { let m = *self.d.first().unwrap_or(&0) as u64 | (*self.d.get(1).unwrap_or(&0) as u64) << 32; return if self.neg { -(m as f64) } else { m as f64 }; }
        if n > 1024 { return if self.neg { f64::NEG_INFINITY } else { f64::INFINITY }; }
        let t = shr_mag(&self.d, n - 64); let mut m = t[0] as u64 | (t[1] as u64) << 32;
        if shl_mag(&t, n - 64) != self.d { m |= 1; }
        let f = m as f64 * 2f64.powi((n - 64) as i32); if self.neg { -f } else { f }
    }
    pub fn bits(&self) -> usize { self.d.last().map_or(0, |x| self.d.len() * 32 - x.leading_zeros() as usize) }
    pub fn even(&self) -> bool { self.d.first().map_or(true, |x| x % 2 == 0) }
    pub fn negate(&self) -> BigInt { BigInt::new(!self.neg, self.d.clone()) }
    pub fn abs(&self) -> BigInt { BigInt { neg: false, d: self.d.clone() } }
    pub fn add(&self, o: &BigInt) -> BigInt {
        if self.neg == o.neg { return BigInt::new(self.neg, add_mag(&self.d, &o.d)); }
        if cmp_mag(&self.d, &o.d) == Ordering::Less { BigInt::new(o.neg, sub_mag(&o.d, &self.d)) } else { BigInt::new(self.neg, sub_mag(&self.d, &o.d)) }
    }
    pub fn mul(&self, o: &BigInt) -> BigInt { BigInt::new(self.neg != o.neg, mul_mag(&self.d, &o.d)) }
    /// Rounds down like Ruby. The divisor must not be zero.
    pub fn divmod(&self, o: &BigInt) -> (BigInt, BigInt) {
        let (q, r) = div_mag(&self.d, &o.d); let (q, r) = (BigInt::new(self.neg != o.neg, q), BigInt::new(self.neg, r));
        if !r.d.is_empty() && self.neg != o.neg { (q.add(&BigInt::from_i128(-1)), r.add(o)) } else { (q, r) }
    }
    pub fn pow(&self, mut e: u64) -> BigInt { let mut b = self.clone(); let mut o = BigInt::from_i128(1); while e > 0 { if e & 1 == 1 { o = o.mul(&b); } e >>= 1; if e > 0 { b = b.mul(&b); } } o }
    pub fn shift(&self, n: i64) -> BigInt {
        if n >= 0 { return BigInt::new(self.neg, shl_mag(&self.d, n as usize)); }
        let s = BigInt::new(self.neg, shr_mag(&self.d, n.unsigned_abs() as usize));
        if self.neg && shl_mag(&s.d, n.unsigned_abs() as usize) != self.d { s.add(&BigInt::from_i128(-1)) } else { s }
    }
    fn twos(&self, n: usize) -> Vec<u32> { let mut d = self.d.clone(); d.resize(n, 0); if self.neg { let mut c = 1u64; for x in d.iter_mut() { c += !*x as u64; *x = c as u32; c >>= 32; } } d }
    fn bitwise(&self, o: &BigInt, f: impl Fn(u32, u32) -> u32) -> BigInt {
        let n = self.d.len().max(o.d.len()) + 1; let (a, b) = (self.twos(n), o.twos(n));
        let mut d: Vec<u32> = a.iter().zip(&b).map(|(x, y)| f(*x, *y)).collect(); let neg = d[n - 1] >> 31 == 1;
        if neg { let mut c = 1u64; for x in d.iter_mut() { c += !*x as u64; *x = c as u32; c >>= 32; } }
        BigInt::new(neg, d)
    }
    /// Cuts off zeros at the decimal end and counts them.
    pub fn strip_zeros(&self) -> (BigInt, i64) {
        let mut d = self.d.clone(); let mut n = 0;
        for (by, k) in [(1_000_000_000, 9), (10, 1)] { while !d.is_empty() { let (q, r) = div_small(&d, by); if r != 0 { break; } d = q; n += k; } }
        (BigInt { neg: self.neg, d }, n)
    }
    fn sqrt(&self) -> BigInt { if self.d.is_empty() { return self.clone(); } let mut x = BigInt::new(false, shl_mag(&[1], self.bits() / 2 + 1)); loop { let y = x.add(&self.divmod(&x).0).shift(-1); if y.cmp(&x) != Ordering::Less { return x; } x = y; } }
}
impl PartialOrd for BigInt { fn partial_cmp(&self, o: &BigInt) -> Option<Ordering> { Some(self.cmp(o)) } }
impl Ord for BigInt { fn cmp(&self, o: &BigInt) -> Ordering { match (self.neg, o.neg) { (false, true) => Ordering::Greater, (true, false) => Ordering::Less, (n, _) => { let c = cmp_mag(&self.d, &o.d); if n { c.reverse() } else { c } } } } }

/// Integer value as big number, None for everything that is no integer.
pub fn big(v: &Value) -> Option<BigInt> { match v { Int(i) => Some(BigInt::from_i128(*i as i128)), Big(b) => Some((**b).clone()), _ => None } }
/// Any number as float.
pub fn float(v: &Value) -> Option<f64> { match v { Int(i) => Some(*i as f64), Float(f) => Some(*f), Big(b) => Some(b.f()), Dec(d) => Some(d.f()), _ => None } }

impl Interp {
    /// Calculation with integers that are too big, or whose result is.
    pub fn big_op(&self, n: Id, x: &Value, y: &Value) -> Res {
        let (a, b) = (big(x).unwrap(), big(y).unwrap());
        if b.d.is_empty() && matches!(n.0, s::op_div | s::div | s::op_mod | s::modulo | s::divmod) { return self.err("ZeroDivisionError", "divided by 0"); }
        Ok(match n.0 {
            s::op_add => a.add(&b).value(), s::op_sub => a.add(&b.negate()).value(), s::op_mul => a.mul(&b).value(), s::op_div | s::div => a.divmod(&b).0.value(), s::op_mod | s::modulo => a.divmod(&b).1.value(),
            s::divmod => { let (q, r) = a.divmod(&b); Value::arr(vec![q.value(), r.value()]) }
            s::op_lt => Bool(a < b), s::op_gt => Bool(a > b), s::op_le => Bool(a <= b), s::op_ge => Bool(a >= b), s::fdiv => Float(a.f() / b.f()),
            s::op_pow | s::pow => {
                if b.neg { return Ok(Float(a.f().powf(b.f()))); }
                let Int(e) = y else { return Ok(if a.d == [1] { if a.neg && !b.even() { Int(-1) } else { Int(1) } } else if a.d.is_empty() { Int(0) } else { Float(f64::INFINITY) }) };
                // like Ruby 3.3: a result of more than 32 MB becomes infinity
                if a.bits() as u64 > 1 && (a.bits() as u64 - 1).saturating_mul(*e as u64) > 32 * 1024 * 1024 * 8 { return Ok(Float(f64::INFINITY)); }
                a.pow(*e as u64).value()
            }
            s::op_and => a.bitwise(&b, |x, y| x & y).value(), s::op_or => a.bitwise(&b, |x, y| x | y).value(), s::op_xor => a.bitwise(&b, |x, y| x ^ y).value(),
            s::op_shl | s::op_shr => { let Int(e) = y else { return self.err("RangeError", "shift width too big") }; let e = if n.0 == s::op_shr { -*e } else { *e }; if e > 1 << 28 { return self.err("RangeError", "shift width too big"); } a.shift(e).value() }
            s::gcd | s::lcm => {
                let (p, mut q, mut r) = ((a.abs(), b.abs()), a.abs(), b.abs()); while !r.d.is_empty() { let t = q.divmod(&r).1; q = r; r = t; }
                if n.0 == s::gcd { q.value() } else if q.d.is_empty() { Int(0) } else { p.0.divmod(&q).0.mul(&p.1).value() }
            }
            _ => return self.no_method(x, n),
        })
    }
    /// Methods of an integer beyond 64 bits.
    pub fn big_method(&self, r: &Value, b: &BigInt, n: Id, a: &[Value]) -> Res<Option<Value>> {
        Ok(Some(match n.0 {
            s::to_i | s::to_int | s::floor | s::ceil | s::truncate | s::round | s::ord => r.clone(), s::to_f => Float(b.f()), s::abs => b.abs().value(), s::op_neg => b.negate().value(), s::op_inv => b.negate().add(&BigInt::from_i128(-1)).value(), s::abs2 => b.mul(b).value(),
            s::to_s | s::inspect => Value::string(b.text(if let Some(Int(x)) = a.get(0) { *x as u32 } else { 10 })), s::zero_q => Bool(false), s::positive_q => Bool(!b.neg), s::negative_q => Bool(b.neg), s::nonzero_q => r.clone(), s::integer_q => Bool(true), s::even_q => Bool(b.even()), s::odd_q => Bool(!b.even()),
            s::succ | s::next => self.big_op(Sym2(s::op_add), r, &Int(1))?, s::pred => self.big_op(Sym2(s::op_sub), r, &Int(1))?, s::digits => Value::arr(b.text(10).bytes().rev().filter(|c| *c != b'-').map(|c| Int((c - b'0') as i64)).collect()), s::bit_length => Int(b.bits() as i64),
            s::op_and | s::op_or | s::op_xor | s::op_shl | s::op_shr | s::gcd | s::lcm if a.len() == 1 && big(&a[0]).is_some() => self.big_op(n, r, &a[0])?,
            s::multiple_of_q if a.len() == 1 => Bool(self.big_op(Sym2(s::op_mod), r, &a[0])? == Int(0)), s::to_range => Range(Rc::new((r.clone(), r.clone(), false))),
            _ => return Ok(None),
        }))
    }
    /// a ** e % m without a huge number in between.
    pub fn pow_mod(&self, a: &Value, e: &Value, m: &Value) -> Res {
        let (Some(mut b), Some(mut e), Some(m)) = (big(a), big(e), big(m)) else { return self.err("TypeError", "pow needs integers") };
        if m.d.is_empty() { return self.err("ZeroDivisionError", "divided by 0"); }
        if e.neg { return self.err("RangeError", "pow with a modulus needs a positive exponent"); }
        let mut o = BigInt::from_i128(1).divmod(&m).1; b = b.divmod(&m).1;
        while !e.d.is_empty() { if !e.even() { o = o.mul(&b).divmod(&m).1; } b = b.mul(&b).divmod(&m).1; e = e.shift(-1); }
        Ok(o.value())
    }
    pub fn int_sqrt(&self, v: &Value) -> Res { match big(v) { Some(b) if !b.neg => Ok(b.sqrt().value()), Some(_) => self.err("ArgumentError", "Numerical argument is out of domain - \"isqrt\""), None => self.err("TypeError", "integer expected") } }
    /// Integer part of a float.
    pub fn from_float(&self, f: f64) -> Res { if f.abs() < 9e18 { return Ok(Int(f as i64)); } match BigInt::from_f64(f) { Some(b) => Ok(b.value()), None => self.err("RangeError", if f.is_nan() { "NaN" } else if f > 0.0 { "Infinity" } else { "-Infinity" }) } }
}
