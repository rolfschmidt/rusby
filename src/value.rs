//! Runtime values, symbols and the insertion-ordered hash.
use crate::ast::Code;
use crate::interp::Interp;
use crate::regex::Regex as RegexT;
use crate::text::Text;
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

#[derive(Clone, Copy, Debug)] #[repr(u64)]
pub enum Num { I(i64), F(f64) }
impl Num {
    pub fn v(self) -> Value { match self { Num::I(i) => Value::Int(i), Num::F(f) => Value::Float(f) } }
    pub fn f(self) -> f64 { match self { Num::I(i) => i as f64, Num::F(f) => f } }
    pub fn of(v: &Value) -> Option<Num> { match v { Value::Int(i) => Some(Num::I(*i)), Value::Float(f) => Some(Num::F(*f)), _ => None } }
}
pub struct Vec2T { pub x: Cell<Num>, pub y: Cell<Num>, pub frozen: Cell<bool> }

pub struct StrT { pub s: RefCell<Text>, ascii: Cell<u8>, pub frozen: Cell<bool>, hash: Cell<u64> }
impl StrT {
    pub fn is_ascii(&self) -> bool { if self.ascii.get() == 0 { self.ascii.set(if self.s.borrow().is_ascii() { 1 } else { 2 }); } self.ascii.get() == 1 }
    /// Adds a text at the end. What is known about its characters stays.
    pub fn append(&self, x: &StrT) {
        let plain = self.ascii.get() == 1 && x.is_ascii(); if std::ptr::eq(self, x) { let y = x.s.borrow().string(); self.s.borrow_mut().push_str(&y); } else { self.s.borrow_mut().push_str(&x.s.borrow()); }
        self.touch(); if plain { self.ascii.set(1); }
    }
    /// `text = text.sub(old, new)` for a text that nobody else has.
    pub fn replace_first(&self, n: &StrT, r: &StrT) { let plain = self.is_ascii() && r.is_ascii(); self.s.borrow_mut().replace_first(&n.s.borrow(), &r.s.borrow()); self.touch(); if plain { self.ascii.set(1); } }
    /// Has to be called after every change.
    pub fn touch(&self) { self.ascii.set(0); self.hash.set(0); }
}

/// Copies plain values inline, only shared ones need the reference count.
impl Clone for Value {
    #[inline(always)] fn clone(&self) -> Value { match self { Nil => Nil, Int(i) => Int(*i), Bool(b) => Bool(*b), Float(f) => Float(*f), Sym(s) => Sym(*s), _ => unsafe { *self.count() += 1; std::ptr::read(self) } } }
}
/// The kind takes 8 bytes, so a value is always copied as whole words. With a smaller one the processor has to wait at every
/// copy, because the pieces that were written and the pieces that are read do not match.
#[repr(u64)] #[derive(Default)]
pub enum Value {
    #[default] Nil, Bool(bool), Int(i64), Float(f64), Sym(Id), Str(Rc<StrT>), Arr(Rc<RefCell<crate::list::List>>), Hash(Rc<HashObj>), Set(Rc<HashObj>),
    Vec2(Rc<Vec2T>), Range(Rc<(Value, Value, bool)>), Proc(Rc<ProcT>), Regex(Rc<RegexT>), Obj(Rc<ObjT>), Class(Rc<ClassT>), Heap(Rc<HeapObj>),
    Enum(Rc<EnumT>), Match(Rc<MatchObj>), Z3(Rc<crate::z3::Z3T>),
    /// Integer beyond 64 bits. Smaller ones are always `Int`.
    Big(Rc<crate::bigint::BigInt>), Dec(Rc<crate::decimal::Decimal>),
}
use Value::*;

/// Receiver, method and arguments of an enumerator, and for `next` its elements and the position.
pub type EnumT = (Value, Id, Vec<Value>, RefCell<(Option<Vec<Value>>, usize)>);
pub fn mk_enum(r: Value, n: Id, a: Vec<Value>) -> Value { Enum(Rc::new((r, n, a, Default::default()))) }
pub struct MatchObj { pub re: Rc<RegexT>, pub s: String, pub c: Vec<Option<(usize, usize)>> }
impl MatchObj { pub fn g(&self, i: usize) -> Value { match self.c.get(i) { Some(Some((a, b))) => Value::str(&self.s[*a..*b]), _ => Nil } } }
/// With `keyed` the comparison looks like `f(a) < f(b)`, then `keys` holds f of every entry.
pub struct HeapObj { pub v: RefCell<Vec<Value>>, pub keys: RefCell<Vec<Value>>, pub cmp: Option<Rc<ProcT>>, pub keyed: Option<bool> }
pub struct ObjT { pub class: Rc<ClassT>, pub iv: RefCell<Vec<(Id, Value)>> }
impl ObjT {
    pub const IV: usize = std::mem::offset_of!(ObjT, iv); pub const CLASS: usize = std::mem::offset_of!(ObjT, class);
    pub fn get(&self, n: Id) -> Value { self.iv.borrow().iter().find(|x| x.0 == n).map_or(Nil, |x| x.1.clone()) }
    pub fn set(&self, n: Id, v: Value) { self.put(n, v); }
    /// Returns the place of the attribute.
    #[inline] pub fn put(&self, n: Id, v: Value) -> usize { let mut b = self.iv.borrow_mut(); if let Some(i) = b.iter().position(|x| x.0 == n) { let old = std::mem::replace(&mut b[i].1, v); drop(b); old.discard(); i } else { b.push((n, v)); b.len() - 1 } }
}

pub enum MBody { Code(Rc<Code>), Get(Id), Set(Id), Core(Id), Proc(Rc<ProcT>) }
pub struct Method { pub name: Id, pub body: MBody, pub owner: u32, pub cref: Rc<ClassT>, pub frame: RefCell<Option<Rc<Frame>>>, /// variables of finished calls for the next ones: address of an `Rc<Env>` or 0, each of them knows the next one
    pub env: Cell<usize>, /// some receiver, for the places of its attributes
    pub seen: RefCell<Value> }

pub struct ClassT {
    pub id: u32, pub name: Id, pub sup: Option<Rc<ClassT>>, pub module: bool, pub outer: Option<Rc<ClassT>>,
    pub methods: RefCell<FxMap<Id, Rc<Method>>>, pub smethods: RefCell<FxMap<Id, Rc<Method>>>,
    pub incs: RefCell<Vec<Rc<ClassT>>>, pub exts: RefCell<Vec<Rc<ClassT>>>, pub consts: RefCell<FxMap<Id, Value>>,
    pub iv: RefCell<Vec<(Id, Value)>>, pub cv: RefCell<FxMap<Id, Value>>, pub fields: RefCell<Option<Rc<Vec<Id>>>>, pub kw_init: Cell<bool>,
    /// `initialize` and the state of all methods for which it was looked up, if `new` does nothing else but call it
    pub init: RefCell<(u32, Option<Rc<Method>>)>, /// number of attributes of the last new object
    pub width: Cell<usize>, /// 1 if `is_struct` has said no
    pub plain: Cell<usize>,
}
impl ClassT {
    pub const ID: usize = std::mem::offset_of!(ClassT, id); pub const PLAIN: usize = std::mem::offset_of!(ClassT, plain); pub const IV: usize = std::mem::offset_of!(ClassT, iv);
    pub fn is_a(&self, id: u32) -> bool { self.id == id || self.incs.borrow().iter().any(|i| i.is_a(id)) || self.sup.as_ref().map_or(false, |s| s.is_a(id)) }
    pub fn has_field(&self, n: Id) -> bool { self.fields.borrow().as_ref().map_or(false, |f| f.contains(&n)) || self.sup.as_ref().map_or(false, |s| s.has_field(n)) }
    pub fn is_struct(&self) -> bool { let r = self.fields.borrow().is_some() || self.sup.as_ref().map_or(false, |s| s.is_struct()); self.plain.set(!r as usize); r }
    pub fn struct_fields(&self) -> Option<Rc<Vec<Id>>> { self.fields.borrow().clone().or_else(|| self.sup.as_ref().and_then(|s| s.struct_fields())) }
}

/// Local variables of a method or block. A few fit right into the structure, that saves a second allocation per call.
pub struct Env { ptr: Cell<*mut Value>, len: usize, few: UnsafeCell<[std::mem::MaybeUninit<Value>; ENV_FEW]>, many: UnsafeCell<Vec<Value>>, pub parent: Option<Rc<Env>> }
const ENV_FEW: usize = 6;
impl Env {
    /// Where machine code finds the variables and the next level.
    pub const PTR: i32 = std::mem::offset_of!(Env, ptr) as i32; pub const PARENT: i32 = std::mem::offset_of!(Env, parent) as i32;
    pub fn new(n: usize, parent: Option<Rc<Env>>) -> Rc<Env> {
        let e = Rc::new(Env { ptr: Cell::new(std::ptr::null_mut()), len: n, few: UnsafeCell::new([const { std::mem::MaybeUninit::uninit() }; ENV_FEW]), many: UnsafeCell::new(vec![]), parent });
        // the values never move, because an Env only lives inside of its Rc
        unsafe {
            if n <= ENV_FEW { let p = e.few.get() as *mut Value; /* `Nil` is kind 0. Volatile keeps the compiler from using slow wide instructions for a handful of words. */ for i in 0..n { (p.add(i) as *mut u64).write_volatile(0); } e.ptr.set(p); } else { let v = &mut *e.many.get(); *v = vec![Nil; n]; e.ptr.set(v.as_mut_ptr()); }
        }
        e
    }
    // The interpreter is single threaded and no reference to a variable outlives these calls. Slots come from the parser,
    // which also counts them, so they are always inside.
    #[inline(always)] pub fn get(&self, i: usize) -> Value { debug_assert!(i < self.len); unsafe { (*self.ptr.get().add(i)).clone() } }
    #[inline(always)] pub fn peek(&self, i: usize) -> Option<&Value> { debug_assert!(i < self.len); unsafe { Some(&*self.ptr.get().add(i)) } }
    #[inline(always)] pub fn set(&self, i: usize, v: Value) { debug_assert!(i < self.len); unsafe { (*self.ptr.get().add(i)).assign(v) } }
    /// The next one in the list of `Method::env`. It lies in the content of the first variable, which is nil while nobody uses it.
    pub fn next(&self) -> usize { unsafe { *(self.ptr.get() as *const usize).add(1) } }
    pub fn set_next(&self, x: usize) { unsafe { *(self.ptr.get() as *mut usize).add(1) = x } }
    /// Nil again for everything from `n` on, for a block inside of machine code.
    pub fn clear_from(&self, n: usize) { self.reset_from(n); }
    /// Variables of the block `d` levels further out.
    #[inline(always)] pub fn up(&self, d: u16) -> &Env { let mut e = self; for _ in 0..d { e = e.parent.as_ref().unwrap(); } e }
    /// All variables back to nil, for the next round of a block.
    #[inline] pub fn reset_from(&self, n: usize) { for i in n..self.len { self.set(i, Nil); } }
    #[inline] pub fn reset(&self) { for i in 0..self.len { self.set(i, Nil); } }
}
/// The address inside of an `Rc` and back, the reference goes along. By way of a pointer, because Rust does not allow to use a plain number as one.
pub fn to_addr<T>(r: Rc<T>) -> usize { unsafe { std::mem::transmute::<Rc<T>, *const ()>(r) as usize } }
pub unsafe fn from_addr<T>(p: usize) -> Rc<T> { std::mem::transmute::<*const (), Rc<T>>(p as *const ()) }
impl Drop for Env { fn drop(&mut self) { if self.len <= ENV_FEW { for i in 0..self.len { unsafe { self.ptr.get().add(i).read() }.discard(); } } } }
pub struct Frame { pub self_: Value, pub cref: Rc<ClassT>, pub block: Option<Rc<ProcT>>, pub id: u32, pub meth: Option<Rc<Method>>, pub args: Vec<Value>, pub public_def: bool }
impl Frame { pub const SELF: i32 = std::mem::offset_of!(Frame, self_) as i32; pub const BLOCK: i32 = std::mem::offset_of!(Frame, block) as i32; }

pub type Native = Box<dyn Fn(&Interp, &[Value]) -> Res>;
pub enum PBody { Code(Rc<Code>), Native(Native), Sym(Id) }
pub struct ProcT { pub body: PBody, pub env: Option<Rc<Env>>, pub frame: Option<Rc<Frame>>, pub lambda: bool, pub tag: u32, pub spare: RefCell<Option<Rc<Env>>> }
impl ProcT {
    pub fn native(f: impl Fn(&Interp, &[Value]) -> Res + 'static) -> Rc<ProcT> { Rc::new(ProcT { body: PBody::Native(Box::new(f)), env: None, frame: None, lambda: true, tag: 0, spare: RefCell::new(None) }) }
    /// True if a pair can be handed over as two arguments.
    pub fn takes_two(&self) -> bool { match &self.body { PBody::Code(c) => c.params.plain.map_or(false, |n| n >= 2), _ => false } }
}

pub enum Ctrl { Next(Value), Break(u32, Value), Return(u32, Value), Raise(Value), LoopBreak(Value), LoopNext, Redo, Retry, Throw(Box<(Value, Value)>), Stop }
impl Ctrl { pub fn is_stop(&self) -> bool { matches!(self, Ctrl::Raise(Obj(o)) if &*o.class.name.str() == "StopIteration") } }
/// The error side is boxed, so results stay as small as a value.
pub type Res<T = Value> = Result<T, Box<Ctrl>>;
/// A result as two words. Functions return them in registers, a `Res` would go through the memory. The words may contain unused
/// bytes, hence `MaybeUninit`. Both have the same size, `main` checks that.
pub type Raw = (std::mem::MaybeUninit<u64>, std::mem::MaybeUninit<u64>);
#[inline(always)] pub fn to_raw(r: Res) -> Raw { unsafe { std::mem::transmute(r) } }
#[inline(always)] pub fn from_raw(r: Raw) -> Res { unsafe { std::mem::transmute(r) } }
/// Ends a `return` that belongs to this method or lambda.
#[inline(always)] pub fn end_return(r: Res, id: u32) -> Res { match r { Err(e) if matches!(&*e, Ctrl::Return(i, _) if *i == id) => { let Ctrl::Return(_, v) = *e else { unreachable!() }; Ok(v) } x => x } }
/// Ends a `break` out of this block.
#[inline(always)] pub fn end_break(r: Res, b: Option<&Rc<ProcT>>) -> Res { match (r, b) { (Err(e), Some(b)) if matches!(&*e, Ctrl::Break(t, _) if *t == b.tag && *t != 0) => { let Ctrl::Break(_, v) = *e else { unreachable!() }; Ok(v) } (x, _) => x } }

/// Content of a hash or set. A copy shares the table until one of the two is changed, because searches copy their path or
/// their seen places all the time and often throw one of them away.
#[derive(Default, Clone)]
pub struct OMap { t: Rc<Table> }
impl std::ops::Deref for OMap { type Target = Table; #[inline(always)] fn deref(&self) -> &Table { &self.t } }
impl From<Table> for OMap { fn from(t: Table) -> OMap { OMap { t: Rc::new(t) } } }
impl OMap {
    #[inline(always)] fn own(&mut self) -> &mut Table { Rc::make_mut(&mut self.t) }
    #[inline] pub fn insert(&mut self, k: Value, v: Value) -> bool { self.own().insert(k, v) }
    pub fn remove(&mut self, k: &Value) -> Option<Value> { if Rc::strong_count(&self.t) > 1 && !self.has(k) { return None; } self.own().remove(k) }
    pub fn shift(&mut self) -> Option<(Value, Value)> { self.own().shift() }
    pub fn clear(&mut self) { *self = OMap::default(); }
}

/// Insertion-ordered map with tombstones. Up to `FEW` entries are searched directly, more get a hash table that only
/// holds hash and position, so copying a map never calculates a hash again.
#[derive(Default)]
pub struct Table { pub e: Vec<Option<(Value, Value)>>, tab: Vec<(u32, u32)>, live: usize, head: usize, /// entry and place in `tab` of the last hit, a script often asks for the same key again
    last: Cell<(u32, u32)>, /// the last search ended at the entry after the one before, so the next one probably does too
    next: Cell<bool>, /// used instead of `tab` if all keys are vectors or all are integers close to each other
    area: Option<Box<Area>> }
/// Position + 1 in `Table::e` for every point of a rectangle, 0 for none. For integers a rectangle with a single line.
#[derive(Clone)]
struct Area { x: i64, y: i64, w: i64, h: i64, ints: bool, at: Vec<u32> }
impl Area {
    #[inline(always)] fn cell(&self, k: &Value) -> Option<usize> {
        if self.ints { let Int(i) = k else { return None }; let x = i.wrapping_sub(self.x); return if (x as u64) < self.w as u64 { Some(x as usize) } else { None }; }
        let Vec2(v) = k else { return None }; let (Num::I(x), Num::I(y)) = (v.x.get(), v.y.get()) else { return None }; let (x, y) = (x.wrapping_sub(self.x), y.wrapping_sub(self.y)); if (x as u64) < self.w as u64 && (y as u64) < self.h as u64 { Some((y * self.w + x) as usize) } else { None } }
    /// Covers all keys and `more`, with some space around. None if a key is something else or most of it would stay empty.
    fn new(e: &[Option<(Value, Value)>], more: &Value) -> Option<Box<Area>> {
        let int = |k: &Value| if let Vec2(v) = k { if let (Num::I(x), Num::I(y)) = (v.x.get(), v.y.get()) { return Some((x, y)); } None } else { None };
        if let Int(m) = more {
            let (mut a, mut b) = (*m, *m); for (k, _) in e.iter().flatten() { let Int(i) = k else { return None }; a = a.min(*i); b = b.max(*i); }
            let w = b.checked_sub(a)?.checked_add(1)?; if w > e.len() as i64 * 4 + 64 { return None; } let p = w / 2 + 8; let mut r = Area { x: a.checked_sub(p)?, y: 0, w: w + 2 * p, h: 1, ints: true, at: vec![0; (w + 2 * p) as usize] };
            for (i, x) in e.iter().enumerate() { if let Some((k, _)) = x { let c = r.cell(k)?; r.at[c] = i as u32 + 1; } }
            return Some(Box::new(r));
        }
        let (x, y) = int(more)?; let (mut a, mut b, mut c, mut d) = (x, y, x, y);
        for (k, _) in e.iter().flatten() { let (x, y) = int(k)?; a = a.min(x); b = b.min(y); c = c.max(x); d = d.max(y); }
        let (w, h) = (c.checked_sub(a)?.checked_add(1)?, d.checked_sub(b)?.checked_add(1)?); if w > 1 << 20 || h > 1 << 20 || w * h > e.len() as i64 * 8 + 64 { return None; }
        let (p, q) = (w / 4 + 1, h / 4 + 1); let (w, h) = (w + 2 * p, h + 2 * q); let mut r = Area { x: a.checked_sub(p)?, y: b.checked_sub(q)?, w, h, ints: false, at: vec![0; (w * h) as usize] };
        for (i, x) in e.iter().enumerate() { if let Some((k, _)) = x { let c = r.cell(k)?; r.at[c] = i as u32 + 1; } }
        Some(Box::new(r))
    }
}
const FEW: usize = 8;
fn hash_of(k: &Value) -> u32 { let mut f = Fx::default(); match k { Int(i) => f.write_i64(*i), Vec2(v) => if let (Num::I(x), Num::I(y)) = (v.x.get(), v.y.get()) { f.write_i64(x); f.write_i64(y) } else { k.hash(&mut f) }, _ => k.hash(&mut f) } let h = f.finish(); (h ^ (h >> 32)) as u32 }
impl Table {
    #[inline(always)] pub fn len(&self) -> usize { self.live }
    /// Position in `e`, and in the table if there is one.
    #[inline] fn find(&self, k: &Value) -> Option<(usize, usize)> {
        if let Some(a) = &self.area { return match a.cell(k) { Some(c) => { let i = a.at[c]; if i == 0 { None } else { Some((i as usize - 1, c)) } } /* a float may equal an integer, also in a vector */ None if matches!(k, Float(_) | Dec(_)) || matches!(k, Vec2(v) if !matches!((v.x.get(), v.y.get()), (Num::I(_), Num::I(_)))) => self.e.iter().position(|x| matches!(x, Some(x) if same_key(&x.0, k))).map(|i| (i, 0)), None => None }; }
        if self.tab.is_empty() { return self.e.iter().position(|x| matches!(x, Some(x) if same_key(&x.0, k))).map(|i| (i, 0)); }
        let (i, p) = self.last.get(); if let Some(Some(x)) = self.e.get(i as usize) { if same_key(&x.0, k) && self.tab.get(p as usize).map_or(false, |t| t.1 == i + 1) { return Some((i as usize, p as usize)); } }
        let h = hash_of(k); let m = self.tab.len() - 1; let mut p = h as usize & m;
        loop {
            let (th, ti) = self.tab[p];
            if ti == 0 { return None; }
            if th == h { let i = ti as usize - 1; if let Some(x) = &self.e[i] { if same_key(&x.0, k) { self.next.set(i as u32 == self.last.get().0.wrapping_add(1)); self.last.set((i as u32, p as u32)); return Some((i, p)); } } }
            p = (p + 1) & m;
        }
    }
    /// Position in `e`. Scripts often walk through a table in the order in which it was filled, then the entry after the last
    /// one is the right one and neither the hash nor the table is needed.
    #[inline] fn entry(&self, k: &Value) -> Option<usize> {
        if self.next.get() && !self.tab.is_empty() {
            let i = self.last.get().0 as usize; let hit = |i: usize| matches!(self.e.get(i), Some(Some(x)) if same_key(&x.0, k));
            if hit(i) { return Some(i); } if hit(i + 1) { self.last.set((i as u32 + 1, u32::MAX)); return Some(i + 1); }
        }
        self.find(k).map(|x| x.0)
    }
    #[inline] pub fn get(&self, k: &Value) -> Option<&Value> { self.entry(k).map(|i| &self.e[i].as_ref().unwrap().1) }
    /// Position in `e`, for somebody who remembers it.
    pub fn place(&self, k: &Value) -> Option<usize> { self.entry(k) }
    pub fn has(&self, k: &Value) -> bool { self.entry(k).is_some() }
    pub fn insert(&mut self, k: Value, v: Value) -> bool {
        if let Some(i) = self.entry(&k) { self.e[i].as_mut().unwrap().1 = v; return false; }
        if self.e.len() > 64 && self.e.len() > self.live * 2 { self.compact(); }
        let k = own_key(k);
        if let Some(a) = &mut self.area {
            let at = self.e.len() as u32 + 1;
            if let Some(c) = a.cell(&k) { a.at[c] = at; self.e.push(Some((k, v))); self.live += 1; return true; }
            self.area = Area::new(&self.e, &k); self.e.push(Some((k, v))); self.live += 1;
            match &mut self.area { Some(a) => { let c = a.cell(&self.e[at as usize - 1].as_ref().unwrap().0).unwrap(); a.at[c] = at; } None => self.build() }
            return true;
        }
        if self.tab.is_empty() { if self.e.len() >= FEW { self.e.push(Some((k, v))); self.live += 1; self.index(); return true; } }
        else { if (self.e.len() + 1) * 4 > self.tab.len() * 3 { self.build(); } let h = hash_of(&k); let at = self.e.len() as u32 + 1; self.link(h, at); }
        self.e.push(Some((k, v))); self.live += 1;
        true
    }
    fn link(&mut self, h: u32, at: u32) { let m = self.tab.len() - 1; let mut p = h as usize & m; while self.tab[p].1 != 0 { p = (p + 1) & m; } self.tab[p] = (h, at); }
    /// First index: by position if possible, otherwise by hash.
    fn index(&mut self) { if let Some(Some((k, _))) = self.e.iter().find(|x| x.is_some()) { self.area = Area::new(&self.e, k); if self.area.is_some() { self.tab.clear(); return; } } self.build(); }
    /// New table with room for twice the entries. Known hashes are taken over.
    fn build(&mut self) {
        let old = std::mem::take(&mut self.tab);
        self.tab = vec![(0, 0); ((self.e.len() + 1) * 2).next_power_of_two().max(32)];
        let mut known = vec![None; if old.is_empty() { 0 } else { self.e.len() }];
        for (h, i) in old { if i != 0 { known[i as usize - 1] = Some(h); } }
        for i in 0..self.e.len() { let Some(x) = &self.e[i] else { continue }; let h = known.get(i).copied().flatten().unwrap_or_else(|| hash_of(&x.0)); self.link(h, i as u32 + 1); }
    }
    pub fn remove(&mut self, k: &Value) -> Option<Value> { let (i, p) = self.find(k)?; Some(self.take(i, p).1) }
    fn take(&mut self, i: usize, p: usize) -> (Value, Value) {
        self.live -= 1;
        if let Some(a) = &mut self.area { a.at[p] = 0; }
        else if !self.tab.is_empty() {
            // close the gap, so a search never stops too early
            let m = self.tab.len() - 1; let mut gap = p; let mut q = (p + 1) & m;
            while self.tab[q].1 != 0 { let home = self.tab[q].0 as usize & m; if (q.wrapping_sub(home) & m) >= (q.wrapping_sub(gap) & m) { self.tab[gap] = self.tab[q]; gap = q; } q = (q + 1) & m; }
            self.tab[gap] = (0, 0);
        }
        self.e[i].take().unwrap()
    }
    pub fn shift(&mut self) -> Option<(Value, Value)> {
        while self.head < self.e.len() {
            let h = self.head; self.head += 1;
            if let Some((k, _)) = &self.e[h] { let p = if self.tab.is_empty() && self.area.is_none() { 0 } else { self.find(k).unwrap().1 }; return Some(self.take(h, p)); }
        }
        None
    }
    /// Copy with other values. Hashes and positions stay valid, because the keys stay equal.
    pub fn copy_with(&self, mut f: impl FnMut(&Value, &Value) -> (Value, Value)) -> OMap {
        let e: Vec<_> = self.e.iter().flatten().map(|(k, v)| Some(f(k, v))).collect();
        if self.live == self.e.len() { return Table { e, tab: self.tab.clone(), live: self.live, head: 0, last: Default::default(), next: Default::default(), area: self.area.clone() }.into(); }
        let mut m = Table { live: e.len(), e, tab: vec![], head: 0, last: Default::default(), next: Default::default(), area: None }; if m.e.len() > FEW { m.index(); } m.into()
    }
    fn compact(&mut self) { self.e.retain(|x| x.is_some()); self.head = 0; self.tab.clear(); self.area = None; if self.e.len() > FEW { self.index(); } }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &(Value, Value)> { self.e.iter().flatten() }
}
#[inline(always)] fn same_vec(a: &Vec2T, b: &Vec2T) -> bool { if let (Num::I(ax), Num::I(ay), Num::I(bx), Num::I(by)) = (a.x.get(), a.y.get(), b.x.get(), b.y.get()) { ax == bx && ay == by } else { a.x.get().v() == b.x.get().v() && a.y.get().v() == b.y.get().v() } }
#[inline(always)] fn same_str(a: &Rc<StrT>, b: &Rc<StrT>) -> bool { Rc::ptr_eq(a, b) || a.s.borrow().same(&b.s.borrow()) }
/// The entries as plain words, kind and content by turns.
#[inline(always)] pub fn words(l: &[Value]) -> &[u64] { unsafe { std::slice::from_raw_parts(l.as_ptr() as *const u64, l.len() * 2) } }
/// Work on lists of plain values, two entries per register. Kind and content are treated alike, because sorting them out takes
/// longer than the work itself. The compiler does not find that way on its own.
#[cfg(target_feature = "avx2")] mod wide {
    use std::arch::x86_64::*;
    #[inline(always)] pub fn both(kind: i64, content: i64) -> __m256i { unsafe { _mm256_set_epi64x(content, kind, content, kind) } }
    #[inline(always)] unsafe fn or4(a: __m256i, b: __m256i, c: __m256i, d: __m256i) -> __m256i { _mm256_or_si256(_mm256_or_si256(a, b), _mm256_or_si256(c, d)) }
    #[inline(always)] unsafe fn load(p: *const u64, i: usize) -> __m256i { _mm256_loadu_si256(p.add(i) as *const __m256i) }
    /// Is there a kind above 4? 3 more and only those reach the higher bits.
    pub fn counted(w: &[u64]) -> bool {
        unsafe { let (p, n, more, kind) = (w.as_ptr(), w.len(), both(3, 0), both(!7, 0)); let mut i = 0;
            while i + 16 <= n { let f = |j| _mm256_add_epi64(load(p, i + j), more); if _mm256_testz_si256(or4(f(0), f(4), f(8), f(12)), kind) == 0 { return true; } i += 16; }
            while i < n { if w[i] > 4 { return true; } i += 2; } false }
    }
    /// Sum of integers. None if something else is in between or if it might not fit.
    pub fn sum(w: &[u64], int: u64) -> Option<i64> {
        const SMALL: i64 = 1 << 45;
        unsafe { let (p, n, more, z) = (w.as_ptr(), w.len(), both((int as i64).wrapping_neg(), SMALL), _mm256_setzero_si256()); let (mut s, mut bad) = ([z; 4], z); let mut i = 0;
            while i + 16 <= n { let x = [load(p, i), load(p, i + 4), load(p, i + 8), load(p, i + 12)]; for j in 0..4 { s[j] = _mm256_add_epi64(s[j], x[j]); } let f = |j: usize| _mm256_add_epi64(x[j], more); bad = _mm256_or_si256(bad, or4(f(0), f(1), f(2), f(3))); i += 16; }
            while i + 4 <= n { let x = load(p, i); s[0] = _mm256_add_epi64(s[0], x); bad = _mm256_or_si256(bad, _mm256_add_epi64(x, more)); i += 4; }
            let s = _mm256_add_epi64(_mm256_add_epi64(s[0], s[1]), _mm256_add_epi64(s[2], s[3])); let (mut r, mut q) = ([0u64; 4], [0u64; 4]); _mm256_storeu_si256(r.as_mut_ptr() as *mut _, s); _mm256_storeu_si256(q.as_mut_ptr() as *mut _, bad);
            let (mut t, mut kinds, mut big) = (r[1].wrapping_add(r[3]), q[0] | q[2], q[1] | q[3]); if i < n { t = t.wrapping_add(w[i + 1]); kinds |= w[i] ^ int; big |= w[i + 1].wrapping_add(SMALL as u64); }
            if kinds == 0 && big < SMALL as u64 * 2 { Some(t as i64) } else { None } }
    }
    /// First eight entries, counted from 0, that hold this integer or something else than integers. The entries behind the last
    /// eight come back as they are.
    pub fn eight(w: &[u64], int: u64, x: i64) -> (usize, bool) {
        unsafe { let (p, n, want) = (w.as_ptr(), w.len(), both(int as i64, x)); let mut i = 0;
            while i + 16 <= n { let f = |j| _mm256_cmpeq_epi64(load(p, i + j), want); let (a, b, c, d) = (f(0), f(4), f(8), f(12));
                let kinds = _mm256_movemask_pd(_mm256_castsi256_pd(_mm256_and_si256(_mm256_and_si256(a, b), _mm256_and_si256(c, d)))); let hits = _mm256_movemask_pd(_mm256_castsi256_pd(or4(a, b, c, d)));
                if kinds & 5 != 5 || hits & 10 != 0 { return (i / 2, true); } i += 16; }
            (i / 2, false) }
    }
}
#[cfg(not(target_feature = "avx2"))] mod wide {
    pub fn counted(w: &[u64]) -> bool { w.iter().step_by(2).any(|k| *k > 4) }
    pub fn sum(w: &[u64], int: u64) -> Option<i64> { let mut t = 0i64; for x in w.chunks_exact(2) { if x[0] != int { return None; } t = t.checked_add(x[1] as i64)?; } Some(t) }
    pub fn eight(_: &[u64], _: u64, _: i64) -> (usize, bool) { (0, false) }
}
#[inline(always)] fn kind_of(v: &Value) -> u64 { unsafe { *(v as *const Value as *const u64) } }
/// No entry has a reference counter.
#[inline] pub fn all_plain(l: &[Value]) -> bool { !wide::counted(words(l)) }
/// Sum of a list of integers, None if something else is in between or the result is too big for this way.
#[inline] pub fn quick_sum(l: &[Value]) -> Option<i64> { if l.len() > 1 << 16 { None } else { wide::sum(words(l), kind_of(&Int(0))) } }
/// Two lists one after the other.
pub fn chain(a: &[Value], b: &[Value]) -> Vec<Value> { let mut v = Vec::with_capacity(a.len() + b.len()); copy_to(a, &mut v); copy_to(b, &mut v); v }
/// Copy of a list, plain values as a whole.
pub fn copy(l: &[Value]) -> Vec<Value> { let mut v = Vec::with_capacity(l.len()); copy_to(l, &mut v); v }
fn copy_to(l: &[Value], v: &mut Vec<Value>) {
    let n = v.len(); debug_assert!(v.capacity() >= n + l.len());
    unsafe { std::ptr::copy_nonoverlapping(l.as_ptr(), v.as_mut_ptr().add(n), l.len()); if !all_plain(l) { for x in l { if !x.plain() { *x.count() += 1; } } } v.set_len(n + l.len()); }
}
/// Are all entries equal? The common kinds right here.
pub fn same_list(a: &[Value], b: &[Value]) -> bool { a.len() == b.len() && a.iter().zip(b).all(|(x, y)| match (x, y) { (Int(x), Int(y)) => x == y, (Str(x), Str(y)) => same_str(x, y), (Vec2(x), Vec2(y)) => same_vec(x, y), _ => x == y }) }
/// Keys are equal like in `eql?`, the common kinds first.
#[inline(always)] pub fn same_key(a: &Value, b: &Value) -> bool {
    match (a, b) { (Int(x), Int(y)) => x == y, (Sym(x), Sym(y)) => x == y, (Str(x), Str(y)) => same_str(x, y), (Vec2(x), Vec2(y)) => same_vec(x, y), (Int(_), Sym(_) | Str(_) | Vec2(_)) | (Sym(_) | Str(_) | Vec2(_), Int(_)) => false, _ => a == b }
}
impl Clone for Table {
    fn clone(&self) -> Self {
        if self.live == self.e.len() { return Table { e: self.e.clone(), tab: self.tab.clone(), live: self.live, head: 0, last: Default::default(), next: Default::default(), area: self.area.clone() }; }
        let mut m = Table { e: self.e.iter().filter(|x| x.is_some()).cloned().collect(), tab: vec![], live: self.live, head: 0, last: Default::default(), next: Default::default(), area: None };
        if m.e.len() > FEW { m.index(); }
        m
    }
}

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
    /// Kind of the values of Z3, `main` compares it with a real one that needs no library.
    pub const Z3_KIND: i32 = 18;
    /// The reference counter of everything that is not `plain`. All these kinds hold one `Rc`, whose counter comes first in memory
    /// (`main` checks that), so copying and dropping do not have to know which kind it is.
    #[inline(always)] unsafe fn count(&self) -> *mut usize { *(self as *const Value as *const *mut usize).add(1) }
    /// Position of the first equal entry. Integers are compared right here, that is what most lists hold.
    pub fn position(l: &[Value], a: &Value) -> Option<usize> {
        if let Int(n) = a {
            let one = |x: &Value| match x { Int(y) => y == n, Float(_) => x == a, _ => false };
            // eight at a time, as long as all of them are integers
            let mut i = 0; loop { let (j, look) = wide::eight(&words(l)[i * 2..], kind_of(a), *n); i += j; if !look { break; } if let Some(p) = l[i..i + 8].iter().position(one) { return Some(i + p); } i += 8; }
            return l[i..].iter().position(one).map(|p| p + i);
        }
        if let Str(t) = a { let b = t.s.borrow(); return l.iter().position(|x| matches!(x, Str(y) if Rc::ptr_eq(y, t) || y.s.borrow().same(&b))); }
        l.iter().position(|x| x == a)
    }
    pub fn to_text(&self) -> String { if let Str(s) = self { s.s.borrow().string() } else { String::new() } }
    #[inline(always)] pub fn plain(&self) -> bool { matches!(self, Nil | Int(_) | Bool(_) | Float(_) | Sym(_)) }
    /// `*self = v`, but the old value is only read if it has to be dropped.
    #[inline(always)] pub fn assign(&mut self, v: Value) { if self.plain() { unsafe { std::ptr::write(self, v) } } else { std::mem::replace(self, v).discard() } }
    /// Drops without a call for plain values.
    #[inline(always)] pub fn discard(self) { unsafe { if self.plain() { std::mem::forget(self) } else if *self.count() > 1 { *self.count() -= 1; std::mem::forget(self) } else { drop(self) } } }
    /// Checks the assumption of `count`.
    pub fn count_works() -> bool { let r = Rc::new(RefCell::new(crate::list::List::default())); let v = Arr(r.clone()); let w = v.clone(); let up = Rc::strong_count(&r) == 3; w.discard(); up && Rc::strong_count(&r) == 2 }
    /// String that can be shared because nobody may change it.
    pub fn frozen(x: &str) -> Value { let v = Value::str(x); if let Str(s) = &v { s.frozen.set(true); } v }
    pub fn str(x: &str) -> Value { Value::string(x) }
    pub fn string(x: impl Into<Text>) -> Value { Str(Rc::new(StrT { s: RefCell::new(x.into()), ascii: Cell::new(0), frozen: Cell::new(false), hash: Cell::new(0) })) }
    /// Text that is known to be plain ASCII, saves looking at it later.
    pub fn ascii(x: impl Into<Text>) -> Value { let v = Value::string(x); if let Str(s) = &v { s.ascii.set(1); } v }
    /// A piece of `of`.
    pub fn part(x: impl Into<Text>, of: &StrT) -> Value { if of.is_ascii() { Value::ascii(x) } else { Value::string(x) } }
    pub fn arr(v: Vec<Value>) -> Value { Arr(Rc::new(RefCell::new(v.into()))) }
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
        if let (Int(a), Int(b)) = (self, o) { return a == b; }
        match (self, o) {
            (Nil, Nil) => true, (Bool(a), Bool(b)) => a == b, (Int(a), Int(b)) => a == b, (Float(a), Float(b)) => a == b,
            (Int(a), Float(b)) | (Float(b), Int(a)) => *a as f64 == *b,
            (Sym(a), Sym(b)) => a == b, (Str(a), Str(b)) => same_str(a, b),
            (Arr(a), Arr(b)) => Rc::ptr_eq(a, b) || *a.borrow() == *b.borrow(),
            (Hash(a), Hash(b)) | (Set(a), Set(b)) => Rc::ptr_eq(a, b) || { let (a, b) = (a.m.borrow(), b.m.borrow()); a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).map_or(false, |w| v == w)) },
            (Vec2(a), Vec2(b)) => same_vec(a, b),
            (Range(a), Range(b)) => a.0 == b.0 && a.1 == b.1 && a.2 == b.2,
            (Proc(a), Proc(b)) => Rc::ptr_eq(a, b), (Regex(a), Regex(b)) => a.src == b.src && a.flags == b.flags,
            (Obj(a), Obj(b)) => Rc::ptr_eq(a, b) || a.class.id == b.class.id && a.class.struct_fields().map_or(false, |f| f.iter().all(|f| a.get(*f) == b.get(*f))),
            (Class(a), Class(b)) => a.id == b.id, (Heap(a), Heap(b)) => Rc::ptr_eq(a, b), (Z3(a), Z3(b)) => Rc::ptr_eq(a, b), (Big(a), Big(b)) => a == b, (Dec(a), Dec(b)) => a == b, (Dec(a), Int(_) | Big(_) | Float(_)) => crate::decimal::Decimal::of(o).map_or(false, |b| **a == b), (Int(_) | Big(_) | Float(_), Dec(b)) => crate::decimal::Decimal::of(self).map_or(false, |a| a == **b), (Big(a), Float(b)) | (Float(b), Big(a)) => a.f() == *b,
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
            Sym(x) => h.write_u64(x.0 as u64 + 0x1_0000_0000), Str(x) => { let mut c = x.hash.get(); if c == 0 { let b = x.s.borrow(); let mut f = Fx::default(); match b.short() { Some(w) => for x in w { f.write_u64(x); }, None => { f.write(b.as_bytes()); f.write_u64(b.len() as u64); } } c = f.finish() | 1; x.hash.set(c); } h.write_u64(c) }
            Arr(a) => { let a = a.borrow(); h.write_u64(a.len() as u64 + 77); for x in a.iter() { x.hash(h); } }
            Hash(m) | Set(m) => { let m = m.m.borrow(); let mut t = 0u64; for (k, v) in m.iter() { let mut f = Fx::default(); k.hash(&mut f); v.hash(&mut f); t = t.wrapping_add(f.finish()); } h.write_u64(t) }
            Vec2(v) => if let (Num::I(x), Num::I(y)) = (v.x.get(), v.y.get()) { h.write_i64(x); h.write_i64(y) } else { v.x.get().v().hash(h); v.y.get().v().hash(h) },
            Range(r) => { r.0.hash(h); r.1.hash(h) }
            Obj(o) => if let Some(f) = o.class.struct_fields() { for f in f.iter() { o.get(*f).hash(h) } } else { h.write_usize(Rc::as_ptr(o) as usize) },
            Class(c) => h.write_u64(c.id as u64), Proc(p) => h.write_usize(Rc::as_ptr(p) as usize), Heap(p) => h.write_usize(Rc::as_ptr(p) as usize),
            Regex(r) => h.write(r.src.as_bytes()), Enum(e) => h.write_usize(Rc::as_ptr(e) as usize), Match(e) => h.write_usize(Rc::as_ptr(e) as usize), Z3(e) => h.write_usize(Rc::as_ptr(e) as usize), Big(b) => b.hash(h), Dec(d) => d.hash(h),
        }
    }
}
