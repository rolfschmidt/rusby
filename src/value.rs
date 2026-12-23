//! Runtime values, symbols and the insertion-ordered hash.
use crate::ast::Code;
use crate::interp::Interp;
use crate::regex::Regex as RegexT;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::rc::Rc;

#[allow(non_upper_case_globals, dead_code)]
pub mod s { include!(concat!(env!("OUT_DIR"), "/syms.rs")); }

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Id(pub u32);

struct Syms { names: Vec<Rc<str>>, ids: HashMap<Rc<str>, u32> }
thread_local! { static SYMS: RefCell<Syms> = RefCell::new({
    let mut t = Syms { names: vec![], ids: HashMap::new() };
    for n in s::NAMES { let r: Rc<str> = (*n).into(); if !t.ids.contains_key(&r) { t.ids.insert(r.clone(), t.names.len() as u32); } t.names.push(r); }
    t
}); }
pub fn intern(n: &str) -> Id {
    SYMS.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(i) = t.ids.get(n) { return Id(*i); }
        let r: Rc<str> = n.into(); let i = t.names.len() as u32;
        t.names.push(r.clone()); t.ids.insert(r, i); Id(i)
    })
}
impl Id { pub fn str(self) -> Rc<str> { SYMS.with(|t| t.borrow().names[self.0 as usize].clone()) } }

#[derive(Default, Clone, Copy)]
pub struct Fx(u64);
impl Hasher for Fx {
    fn finish(&self) -> u64 { self.0 ^ (self.0 >> 29) }
    fn write(&mut self, b: &[u8]) { let mut c = b.chunks_exact(8); for x in &mut c { self.write_u64(u64::from_le_bytes(x.try_into().unwrap())); } let mut t = 0u64; for x in c.remainder() { t = t << 8 | *x as u64; } self.write_u64(t); }
    #[inline] fn write_u8(&mut self, i: u8) { self.write_u64(i as u64) }
    fn write_u32(&mut self, i: u32) { self.write_u64(i as u64) }
    #[inline(always)] fn write_u64(&mut self, i: u64) { self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95); }
    #[inline(always)] fn write_i64(&mut self, i: i64) { self.write_u64(i as u64) }
    fn write_usize(&mut self, i: usize) { self.write_u64(i as u64) }
}
pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

#[derive(Clone, Copy, Debug)]
pub enum Num { I(i64), F(f64) }
impl Num {
    pub fn v(self) -> Value { match self { Num::I(i) => Value::Int(i), Num::F(f) => Value::Float(f) } }
    pub fn f(self) -> f64 { match self { Num::I(i) => i as f64, Num::F(f) => f } }
    pub fn of(v: &Value) -> Option<Num> { match v { Value::Int(i) => Some(Num::I(*i)), Value::Float(f) => Some(Num::F(*f)), _ => None } }
}
pub struct Vec2T { pub x: Cell<Num>, pub y: Cell<Num>, pub frozen: Cell<bool> }

pub struct StrT { pub s: RefCell<String>, ascii: Cell<u8>, pub frozen: Cell<bool>, hash: Cell<u64> }
impl StrT {
    pub fn is_ascii(&self) -> bool { if self.ascii.get() == 0 { self.ascii.set(if self.s.borrow().is_ascii() { 1 } else { 2 }); } self.ascii.get() == 1 }
    pub fn touch(&self) { self.ascii.set(0); }
}

/// Copies plain values inline, only shared ones need the reference count.
impl Clone for Value {
    #[inline(always)] fn clone(&self) -> Value { match self { Nil => Nil, Int(i) => Int(*i), Bool(b) => Bool(*b), Float(f) => Float(*f), Sym(s) => Sym(*s), _ => self.share() } }
}
pub enum Value {
    Nil, Bool(bool), Int(i64), Float(f64), Sym(Id), Str(Rc<StrT>), Arr(Rc<RefCell<Vec<Value>>>), Hash(Rc<HashObj>), Set(Rc<HashObj>),
    Vec2(Rc<Vec2T>), Range(Rc<(Value, Value, bool)>), Proc(Rc<ProcT>), Regex(Rc<RegexT>), Obj(Rc<ObjT>), Class(Rc<ClassT>), Heap(Rc<HeapObj>),
    Enum(Rc<(Value, Id, Vec<Value>)>), Match(Rc<MatchObj>), Z3(Rc<crate::z3::Z3T>),
    /// Integer beyond 64 bits. Smaller ones are always `Int`.
    Big(Rc<crate::bigint::BigInt>),
}
use Value::*;

pub struct MatchObj { pub re: Rc<RegexT>, pub s: String, pub c: Vec<Option<(usize, usize)>> }
impl MatchObj { pub fn g(&self, i: usize) -> Value { match self.c.get(i) { Some(Some((a, b))) => Value::str(&self.s[*a..*b]), _ => Nil } } }
/// With `keyed` the comparison looks like `f(a) < f(b)`, then `keys` holds f of every entry.
pub struct HeapObj { pub v: RefCell<Vec<Value>>, pub keys: RefCell<Vec<Value>>, pub cmp: Option<Rc<ProcT>>, pub keyed: Option<bool> }
pub struct ObjT { pub class: Rc<ClassT>, pub iv: RefCell<Vec<(Id, Value)>> }
impl ObjT {
    pub fn get(&self, n: Id) -> Value { self.iv.borrow().iter().find(|x| x.0 == n).map_or(Nil, |x| x.1.clone()) }
    pub fn set(&self, n: Id, v: Value) { let mut b = self.iv.borrow_mut(); if let Some(x) = b.iter_mut().find(|x| x.0 == n) { x.1 = v; } else { b.push((n, v)); } }
}

pub enum MBody { Code(Rc<Code>), Get(Id), Set(Id), Core(Id), Proc(Rc<ProcT>) }
pub struct Method { pub name: Id, pub body: MBody, pub owner: u32, pub cref: Rc<ClassT> }

pub struct ClassT {
    pub id: u32, pub name: Id, pub sup: Option<Rc<ClassT>>, pub module: bool, pub outer: Option<Rc<ClassT>>,
    pub methods: RefCell<FxMap<Id, Rc<Method>>>, pub smethods: RefCell<FxMap<Id, Rc<Method>>>,
    pub incs: RefCell<Vec<Rc<ClassT>>>, pub exts: RefCell<Vec<Rc<ClassT>>>, pub consts: RefCell<FxMap<Id, Value>>,
    pub iv: RefCell<Vec<(Id, Value)>>, pub cv: RefCell<FxMap<Id, Value>>, pub fields: RefCell<Option<Vec<Id>>>, pub kw_init: Cell<bool>,
}
impl ClassT {
    pub fn is_a(&self, id: u32) -> bool { self.id == id || self.incs.borrow().iter().any(|i| i.is_a(id)) || self.sup.as_ref().map_or(false, |s| s.is_a(id)) }
    pub fn struct_fields(&self) -> Option<Vec<Id>> { self.fields.borrow().clone().or_else(|| self.sup.as_ref().and_then(|s| s.struct_fields())) }
}

pub struct Env { pub vars: UnsafeCell<Vec<Value>>, pub parent: Option<Rc<Env>> }
impl Env {
    pub fn new(n: usize, parent: Option<Rc<Env>>) -> Rc<Env> { Rc::new(Env { vars: UnsafeCell::new(vec![Nil; n]), parent }) }
    // The interpreter is single threaded and no reference into `vars` outlives these calls. Slots come from the parser,
    // which also counts them, so they are always inside of `vars`.
    #[inline(always)] pub fn get(&self, i: usize) -> Value { unsafe { let v = &*self.vars.get(); debug_assert!(i < v.len()); v.get_unchecked(i).clone() } }
    #[inline(always)] pub fn peek(&self, i: usize) -> Option<&Value> { unsafe { let v = &*self.vars.get(); debug_assert!(i < v.len()); Some(v.get_unchecked(i)) } }
    #[inline(always)] pub fn set(&self, i: usize, v: Value) { unsafe { let s = &mut *self.vars.get(); debug_assert!(i < s.len()); std::mem::replace(s.get_unchecked_mut(i), v) }.discard(); }
}
pub struct Frame { pub self_: Value, pub cref: Rc<ClassT>, pub block: Option<Rc<ProcT>>, pub id: u32, pub meth: Option<Rc<Method>>, pub args: Vec<Value>, pub public_def: bool }

pub type Native = Box<dyn Fn(&Interp, &[Value]) -> Res>;
pub enum PBody { Code(Rc<Code>), Native(Native), Sym(Id) }
pub struct ProcT { pub body: PBody, pub env: Option<Rc<Env>>, pub frame: Option<Rc<Frame>>, pub lambda: bool, pub tag: u32, pub spare: RefCell<Option<Rc<Env>>> }
impl ProcT {
    pub fn native(f: impl Fn(&Interp, &[Value]) -> Res + 'static) -> Rc<ProcT> { Rc::new(ProcT { body: PBody::Native(Box::new(f)), env: None, frame: None, lambda: true, tag: 0, spare: RefCell::new(None) }) }
    /// True if a pair can be handed over as two arguments.
    pub fn takes_two(&self) -> bool { match &self.body { PBody::Code(c) => c.params.plain.map_or(false, |n| n >= 2), _ => false } }
}

pub enum Ctrl { Next(Value), Break(u32, Value), Return(u32, Value), Raise(Value), LoopBreak(Value), LoopNext, Redo, Retry, Throw(Box<(Value, Value)>), Stop }
pub type Res<T = Value> = Result<T, Ctrl>;

/// Insertion-ordered map with tombstones.
#[derive(Default)]
pub struct OMap { pub e: Vec<Option<(Value, Value)>>, pub idx: FxMap<Value, u32>, pub head: usize }
impl OMap {
    pub fn len(&self) -> usize { self.idx.len() }
    #[inline] pub fn get(&self, k: &Value) -> Option<&Value> { self.idx.get(k).map(|i| &self.e[*i as usize].as_ref().unwrap().1) }
    pub fn has(&self, k: &Value) -> bool { self.idx.contains_key(k) }
    pub fn insert(&mut self, k: Value, v: Value) -> bool {
        if let Some(i) = self.idx.get(&k) { self.e[*i as usize].as_mut().unwrap().1 = v; return false; }
        if self.e.len() > 64 && self.e.len() > self.idx.len() * 2 { self.compact(); }
        let k = own_key(k);
        self.idx.insert(k.clone(), self.e.len() as u32);
        self.e.push(Some((k, v)));
        true
    }
    pub fn remove(&mut self, k: &Value) -> Option<Value> {
        let i = self.idx.remove(k)? as usize;
        self.e[i].take().map(|x| x.1)
    }
    pub fn shift(&mut self) -> Option<(Value, Value)> {
        while self.head < self.e.len() { let h = self.head; self.head += 1; if let Some((k, v)) = self.e[h].take() { self.idx.remove(&k); return Some((k, v)); } }
        None
    }
    fn compact(&mut self) {
        self.e.retain(|x| x.is_some()); self.head = 0;
        for (i, x) in self.e.iter().enumerate() { *self.idx.get_mut(&x.as_ref().unwrap().0).unwrap() = i as u32; }
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &(Value, Value)> { self.e.iter().flatten() }
    pub fn clear(&mut self) { *self = OMap::default(); }
}
impl Clone for OMap { fn clone(&self) -> Self { let e: Vec<_> = self.e.iter().filter(|x| x.is_some()).cloned().collect(); let mut idx = FxMap::with_capacity_and_hasher(e.len(), Default::default()); for (i, x) in e.iter().enumerate() { idx.insert(x.as_ref().unwrap().0.clone(), i as u32); } OMap { e, idx, head: 0 } } }

/// Keys must not change afterwards: vectors and strings shared with someone else are copied.
fn own_key(k: Value) -> Value {
    match &k {
        Value::Vec2(v) => { if v.frozen.get() { return k; } if Rc::strong_count(v) == 1 { v.frozen.set(true); return k; } let c = Vec2T { x: v.x.clone(), y: v.y.clone(), frozen: Cell::new(true) }; Value::Vec2(Rc::new(c)) }
        Value::Str(s) => { if s.frozen.get() { return k; } if Rc::strong_count(s) == 1 { s.frozen.set(true); return k; } Value::frozen(&s.s.borrow()) }
        _ => k,
    }
}

pub struct HashObj { pub m: RefCell<OMap>, pub def: RefCell<Value>, pub def_proc: RefCell<Option<Rc<ProcT>>>, pub grid: bool, pub kw: Cell<bool>, pub bounds: Cell<Option<[i64; 4]>>, pub iv: RefCell<Vec<(Id, Value)>> }
impl HashObj {
    pub fn new(m: OMap, grid: bool) -> HashObj { HashObj { m: RefCell::new(m), def: RefCell::new(Nil), def_proc: RefCell::new(None), grid, kw: Cell::new(false), bounds: Cell::new(None), iv: RefCell::new(vec![]) } }
    pub fn put(&self, k: Value, v: Value) { if self.m.borrow_mut().insert(k, v) { self.bounds.set(None); } }
    pub fn del(&self, k: &Value) -> Option<Value> { self.bounds.set(None); self.m.borrow_mut().remove(k) }
    pub fn entry(&self, i: usize) -> Option<Option<(Value, Value)>> { self.m.borrow().e.get(i).cloned() }
    /// min x, max x, min y, max y of all vector keys
    pub fn bounds(&self) -> Option<[i64; 4]> {
        if self.bounds.get().is_none() {
            let mut b = [i64::MAX, i64::MIN, i64::MAX, i64::MIN];
            for (k, _) in self.m.borrow().iter() {
                let (x, y) = match k { Vec2(v) => (v.x.get().f() as i64, v.y.get().f() as i64), Arr(a) => match (&a.borrow()[..], ()) { ([Int(x), Int(y), ..], _) => (*x, *y), _ => return None }, _ => return None };
                b = [b[0].min(x), b[1].max(x), b[2].min(y), b[3].max(y)];
            }
            if b[0] == i64::MAX { return None; }
            self.bounds.set(Some(b));
        }
        self.bounds.get()
    }
}

impl Value {
    #[inline(never)] fn share(&self) -> Value {
        match self { Str(x) => Str(x.clone()), Arr(x) => Arr(x.clone()), Hash(x) => Hash(x.clone()), Set(x) => Set(x.clone()), Vec2(x) => Vec2(x.clone()), Range(x) => Range(x.clone()), Proc(x) => Proc(x.clone()), Regex(x) => Regex(x.clone()), Obj(x) => Obj(x.clone()), Class(x) => Class(x.clone()), Heap(x) => Heap(x.clone()), Enum(x) => Enum(x.clone()), Match(x) => Match(x.clone()), Z3(x) => Z3(x.clone()), Big(x) => Big(x.clone()), _ => Nil }
    }
    pub fn to_text(&self) -> String { if let Str(s) = self { s.s.borrow().clone() } else { String::new() } }
    #[inline(always)] pub fn plain(&self) -> bool { matches!(self, Nil | Int(_) | Bool(_) | Float(_) | Sym(_)) }
    /// Drops without a call for plain values.
    #[inline(always)] pub fn discard(self) { if self.plain() { std::mem::forget(self) } else { drop(self) } }
    /// String that can be shared because nobody may change it.
    pub fn frozen(x: &str) -> Value { let v = Value::str(x); if let Str(s) = &v { s.frozen.set(true); } v }
    pub fn str(x: &str) -> Value { Value::string(x.to_string()) }
    pub fn string(x: String) -> Value { Str(Rc::new(StrT { s: RefCell::new(x), ascii: Cell::new(0), frozen: Cell::new(false), hash: Cell::new(0) })) }
    pub fn arr(v: Vec<Value>) -> Value { Arr(Rc::new(RefCell::new(v))) }
    pub fn hash(m: OMap) -> Value { Hash(Rc::new(HashObj::new(m, false))) }
    pub fn set(m: OMap) -> Value { Set(Rc::new(HashObj::new(m, false))) }
    pub fn set_of(i: impl IntoIterator<Item = Value>) -> Value { let mut m = OMap::default(); for x in i { m.insert(x, Nil); } Value::set(m) }
    pub fn vec2(x: Num, y: Num) -> Value { Value::Vec2(Rc::new(Vec2T { x: Cell::new(x), y: Cell::new(y), frozen: Cell::new(false) })) }
    pub fn vi(x: i64, y: i64) -> Value { Value::vec2(Num::I(x), Num::I(y)) }
    #[inline(always)] pub fn truthy(&self) -> bool { !matches!(self, Nil | Bool(false)) }
    pub fn sym(n: &str) -> Value { Sym(intern(n)) }
}
/// Equality without user-defined `==`.
impl PartialEq for Value {
    fn eq(&self, o: &Value) -> bool {
        match (self, o) {
            (Nil, Nil) => true, (Bool(a), Bool(b)) => a == b, (Int(a), Int(b)) => a == b, (Float(a), Float(b)) => a == b,
            (Int(a), Float(b)) | (Float(b), Int(a)) => *a as f64 == *b,
            (Sym(a), Sym(b)) => a == b, (Str(a), Str(b)) => Rc::ptr_eq(a, b) || a.s.borrow().as_bytes() == b.s.borrow().as_bytes(),
            (Arr(a), Arr(b)) => Rc::ptr_eq(a, b) || *a.borrow() == *b.borrow(),
            (Hash(a), Hash(b)) | (Set(a), Set(b)) => Rc::ptr_eq(a, b) || { let (a, b) = (a.m.borrow(), b.m.borrow()); a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).map_or(false, |w| v == w)) },
            (Vec2(a), Vec2(b)) => if let (Num::I(ax), Num::I(ay), Num::I(bx), Num::I(by)) = (a.x.get(), a.y.get(), b.x.get(), b.y.get()) { ax == bx && ay == by } else { a.x.get().v() == b.x.get().v() && a.y.get().v() == b.y.get().v() },
            (Range(a), Range(b)) => a.0 == b.0 && a.1 == b.1 && a.2 == b.2,
            (Proc(a), Proc(b)) => Rc::ptr_eq(a, b), (Regex(a), Regex(b)) => a.src == b.src && a.flags == b.flags,
            (Obj(a), Obj(b)) => Rc::ptr_eq(a, b) || a.class.id == b.class.id && a.class.struct_fields().map_or(false, |f| f.iter().all(|f| a.get(*f) == b.get(*f))),
            (Class(a), Class(b)) => a.id == b.id, (Heap(a), Heap(b)) => Rc::ptr_eq(a, b), (Z3(a), Z3(b)) => Rc::ptr_eq(a, b), (Big(a), Big(b)) => a == b, (Big(a), Float(b)) | (Float(b), Big(a)) => a.f() == *b,
            _ => false,
        }
    }
}
impl Eq for Value {}
impl Hash for Value {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            Nil => h.write_u64(1), Bool(b) => h.write_u64(2 + *b as u64), Int(i) => h.write_i64(*i),
            Float(f) => if f.fract() == 0.0 && f.abs() < 9e15 { h.write_i64(*f as i64) } else { h.write_u64(f.to_bits()) },
            Sym(x) => h.write_u64(x.0 as u64 + 0x1_0000_0000), Str(x) => { let mut c = x.hash.get(); if c == 0 || !x.frozen.get() { let b = x.s.borrow(); let mut f = Fx::default(); f.write(b.as_bytes()); f.write_u64(b.len() as u64); c = f.finish() | 1; x.hash.set(c); } h.write_u64(c) }
            Arr(a) => { let a = a.borrow(); h.write_u64(a.len() as u64 + 77); for x in a.iter() { x.hash(h); } }
            Hash(m) | Set(m) => { let m = m.m.borrow(); let mut t = 0u64; for (k, v) in m.iter() { let mut f = Fx::default(); k.hash(&mut f); v.hash(&mut f); t = t.wrapping_add(f.finish()); } h.write_u64(t) }
            Vec2(v) => if let (Num::I(x), Num::I(y)) = (v.x.get(), v.y.get()) { h.write_i64(x); h.write_i64(y) } else { v.x.get().v().hash(h); v.y.get().v().hash(h) },
            Range(r) => { r.0.hash(h); r.1.hash(h) }
            Obj(o) => if let Some(f) = o.class.struct_fields() { for f in f { o.get(f).hash(h) } } else { h.write_usize(Rc::as_ptr(o) as usize) },
            Class(c) => h.write_u64(c.id as u64), Proc(p) => h.write_usize(Rc::as_ptr(p) as usize), Heap(p) => h.write_usize(Rc::as_ptr(p) as usize),
            Regex(r) => h.write(r.src.as_bytes()), Enum(e) => h.write_usize(Rc::as_ptr(e) as usize), Match(e) => h.write_usize(Rc::as_ptr(e) as usize), Z3(e) => h.write_usize(Rc::as_ptr(e) as usize), Big(b) => b.hash(h),
        }
    }
}
