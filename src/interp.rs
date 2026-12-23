//! Evaluates the syntax tree.
use crate::ast::*;
use crate::errors::{FILE_SHIFT, SYSTEM};
use crate::regex::Regex as RegexT;
use crate::value::{Value::*, *};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;

pub const CORE: &[(&str, &str)] = &[("Object", ""), ("NilClass", "Object"), ("TrueClass", "Object"), ("FalseClass", "Object"), ("Numeric", "Object"), ("Integer", "Numeric"), ("Float", "Numeric"),
    ("Symbol", "Object"), ("String", "Object"), ("Array", "Object"), ("Hash", "Object"), ("Set", "Object"), ("Vector", "Object"), ("Range", "Object"), ("Proc", "Object"), ("Regexp", "Object"),
    ("Class", "Object"), ("Heap", "Object"), ("Enumerator", "Object"), ("MatchData", "Object"), ("Map", "Hash"), ("Struct", "Object"),
    ("Exception", "Object"), ("StandardError", "Exception"), ("RuntimeError", "StandardError"), ("ArgumentError", "StandardError"), ("NameError", "StandardError"), ("NoMethodError", "NameError"), ("TypeError", "StandardError"),
    ("ZeroDivisionError", "StandardError"), ("LocalJumpError", "StandardError"), ("IndexError", "StandardError"), ("KeyError", "IndexError"), ("StopIteration", "IndexError"), ("RangeError", "StandardError"), ("SyntaxError", "Exception"), ("NotImplementedError", "Exception"),
    ("Kernel", "+"), ("Comparable", "+"), ("Enumerable", "+"), ("Math", "+"), ("Parallel", "+"), ("Marshal", "+"), ("File", "+"), ("Time", "Object"), ("Process", "+"), ("Module", "Object"), ("Digest", "+"), ("ENV", "+"), ("JSON", "+"), ("BigDecimal", "Numeric"), ("Z3", "+"), ("Z3::Expr", "Object")];
pub mod k { pub const NIL: usize = 1; pub const TRUE: usize = 2; pub const FALSE: usize = 3; pub const INT: usize = 5; pub const FLOAT: usize = 6; pub const SYM: usize = 7; pub const STR: usize = 8;
    pub const ARR: usize = 9; pub const HASH: usize = 10; pub const SET: usize = 11; pub const VEC: usize = 12; pub const RANGE: usize = 13; pub const PROC: usize = 14; pub const REGEX: usize = 15; pub const CLASS: usize = 16;
    pub const HEAP: usize = 17; pub const ENUM: usize = 18; pub const MATCH: usize = 19; pub const MAP: usize = 20; pub const STRUCT: usize = 21; pub const EXC: usize = 22; }
pub const SINGLETON: u32 = 0x8000_0000;

pub struct Interp {
    pub ver: Cell<u32>, pub ids: Cell<u32>, pub line: Cell<u32>, pub core: Vec<Rc<ClassT>>, pub globals: RefCell<FxMap<Id, Value>>, pub redef: Cell<bool>, pub jit: Cell<u32>,
    pub mcache: RefCell<FxMap<(u32, u32), Option<Rc<Method>>>>, pub last: RefCell<Value>, pub script: PathBuf, pub test_input: Cell<bool>, pub part2: Cell<bool>,
    pub stable: RefCell<FxMap<Value, bool>>, pub cache: RefCell<FxMap<Value, Value>>, pub rng: Cell<u64>, pub out: RefCell<std::io::BufWriter<std::io::Stdout>>,
    pub files: RefCell<FxMap<Value, Value>>, pub main: Value, pub tests: Cell<u32>, pub depth: Cell<u32>, pub loaded: RefCell<Vec<PathBuf>>, pub cur_file: RefCell<PathBuf>,
    /// Name and text of all script files, for error messages
    pub sources: RefCell<Vec<(String, String)>>, pub names: RefCell<std::collections::HashSet<String>>, exact: Cell<bool>, pub empty: Value,
    /// Code of `eval` texts, together with the place that called it
    evals: RefCell<FxMap<(usize, String), Rc<Code>>>,
    /// Receiver, position, end and start of an iterator for `jit::Rest`
    rest: Cell<[u64; 5]>,
    /// A text that is put together, its memory is used again and again
    pub scratch: Cell<String>,
}

fn new_class(id: u32, name: Id, sup: Option<Rc<ClassT>>, module: bool, outer: Option<Rc<ClassT>>) -> Rc<ClassT> {
    Rc::new(ClassT { id, name, sup, module, outer, methods: Default::default(), smethods: Default::default(), incs: Default::default(), exts: Default::default(), consts: Default::default(), iv: Default::default(), cv: Default::default(), fields: RefCell::new(None), kw_init: Cell::new(false), init: Default::default(), width: Cell::new(0), plain: Cell::new(0) })
}
use crate::value::ClassT;

type E<'a> = &'a Rc<Env>;
type F<'a> = &'a Rc<Frame>;

/// A single plain index.
pub fn one(l: &[Node]) -> bool { l.len() == 1 && !matches!(l[0].k, N::Splat(_) | N::Kwargs(_) | N::DSplat(_)) }

impl Interp {
    pub const REDEF: usize = std::mem::offset_of!(Interp, redef); pub const VER: usize = std::mem::offset_of!(Interp, ver); pub const REST: usize = std::mem::offset_of!(Interp, rest);
    pub const DEPTH: usize = std::mem::offset_of!(Interp, depth); pub const LINE: usize = std::mem::offset_of!(Interp, line); pub const EXACT: usize = std::mem::offset_of!(Interp, exact);
    pub fn new(script: PathBuf) -> Interp {
        let mut core: Vec<Rc<ClassT>> = vec![];
        for (i, (n, s)) in CORE.iter().enumerate() {
            let sup = if s.is_empty() || *s == "+" { None } else { core.iter().find(|c| &*c.name.str() == *s).cloned() };
            core.push(new_class(i as u32, intern(n), sup, *s == "+", None));
        }
        for c in &core { core[0].consts.borrow_mut().insert(c.name, Class(c.clone())); }
        let kc = |m: &str, n: &str, v: Value| core.iter().find(|c| &*c.name.str() == m).unwrap().consts.borrow_mut().insert(intern(n), v);
        kc("Float", "INFINITY", Float(f64::INFINITY)); kc("Float", "NAN", Float(f64::NAN)); kc("Float", "EPSILON", Float(f64::EPSILON)); kc("Math", "PI", Float(std::f64::consts::PI)); kc("Math", "E", Float(std::f64::consts::E));
        kc("Integer", "MAX", Int(i64::MAX)); kc("Digest", "MD5", Class(new_class(900, intern("MD5"), None, true, None)));
        kc("Process", "CLOCK_MONOTONIC", Int(1));
        kc("Z3", "Solver", Class(new_class(901, intern("Z3::Solver"), None, false, None))); kc("Z3", "Optimize", Class(new_class(902, intern("Z3::Optimize"), None, false, None)));
        let main = Obj(Rc::new(ObjT { class: core[0].clone(), iv: Default::default() }));
        Interp { ver: Cell::new(1), ids: Cell::new(1000), line: Cell::new(0), core, globals: Default::default(), redef: Cell::new(false), jit: Cell::new(crate::jit::limit()), mcache: Default::default(), last: RefCell::new(Nil), script: script.clone(), test_input: Cell::new(false), part2: Cell::new(false),
            stable: Default::default(), cache: Default::default(), rng: Cell::new(0x9E37_79B9_7F4A_7C15 ^ std::process::id() as u64), out: RefCell::new(std::io::BufWriter::with_capacity(1 << 16, std::io::stdout())), files: Default::default(), main, tests: Cell::new(0), depth: Cell::new(0), loaded: Default::default(), cur_file: RefCell::new(script), sources: Default::default(), names: Default::default(), exact: Cell::new(false), empty: Value::arr(vec![]), evals: Default::default(), rest: Default::default(), scratch: Default::default() }
    }
    pub fn id(&self) -> u32 { let i = self.ids.get() + 1; self.ids.set(i); i }
    pub fn bump(&self) { self.ver.set(self.ver.get() + 1); self.mcache.borrow_mut().clear(); }
    pub fn write(&self, s: &str) { let _ = self.out.borrow_mut().write_all(s.as_bytes()); }

    // ---- errors
    pub fn exc(&self, cls: &str, msg: String) -> Value {
        let c = match self.core[0].consts.borrow().get(&intern(cls)) { Some(Class(c)) => c.clone(), _ => self.core[k::EXC + 2].clone() };
        let o = ObjT { class: c, iv: Default::default() };
        o.set(intern("message"), Value::string(msg)); o.set(intern("line"), Int(self.line.get() as i64)); if self.exact.get() { o.set(Sym2(s::located), Bool(true)); }
        Obj(Rc::new(o))
    }
    pub fn err<T>(&self, cls: &str, msg: impl Into<String>) -> Res<T> { Err(Box::new(Ctrl::Raise(self.exc(cls, msg.into())))) }
    /// Error for an unknown name, remembers it for a suggestion.
    pub fn unknown<T>(&self, cls: &str, msg: String, n: Id, r: &Value) -> Res<T> { let e = self.exc(cls, msg); if let Obj(o) = &e { o.set(intern("missing"), Sym(n)); o.set(intern("receiver"), r.clone()); } Err(Box::new(Ctrl::Raise(e))) }
    pub fn no_method<T>(&self, r: &Value, n: Id) -> Res<T> {
        let what = match r { Nil => "nil".to_string(), Bool(b) => b.to_string(), Class(c) => format!("class {}", c.name.str()), Obj(o) if o.class.id == 0 => return self.unknown("NameError", format!("undefined variable or method '{}'", n.str()), n, r), _ => format!("{} ({})", { let mut s = self.inspect(r)?; if s.chars().count() > 60 { s = s.chars().take(57).collect::<String>() + "..."; } s }, self.class_of(r).name.str()) };
        self.unknown("NoMethodError", format!("undefined method '{}' for {}", n.str(), what), n, r)
    }

    // ---- classes and methods
    pub fn class_of(&self, v: &Value) -> &Rc<ClassT> {
        let i = match v { Nil => k::NIL, Bool(true) => k::TRUE, Bool(false) => k::FALSE, Int(_) | Big(_) => k::INT, Float(_) => k::FLOAT, Sym(_) => k::SYM, Str(_) => k::STR, Arr(_) => k::ARR, Hash(h) => if h.grid { k::MAP } else { k::HASH }, Set(_) => k::SET, Vec2(_) => k::VEC,
            Range(_) => k::RANGE, Proc(_) => k::PROC, Regex(_) => k::REGEX, Obj(o) => { let p: *const Rc<ClassT> = &o.class; return unsafe { &*p }; } Class(_) => k::CLASS, Heap(_) => k::HEAP, Enum(_) => k::ENUM, Match(_) => k::MATCH, Z3(_) => CORE.len() - 1, Dec(_) => CORE.iter().position(|c| c.0 == "BigDecimal").unwrap() };
        &self.core[i]
    }
    pub fn mro(&self, c: &Rc<ClassT>, out: &mut Vec<Rc<ClassT>>) { out.push(c.clone()); for i in c.incs.borrow().iter().rev() { self.mro(i, out); } if let Some(s) = &c.sup { self.mro(s, out); } }
    fn lookup(&self, key: u32, v: &Value, c: &Rc<ClassT>, name: Id) -> Option<Rc<Method>> {
        if let Some(m) = self.mcache.borrow().get(&(key, name.0)) { return m.clone(); }
        let m = self.chain(v, c, name, None);
        self.mcache.borrow_mut().insert((key, name.0), m.clone());
        m
    }
    /// Finds a method; with `after` only behind that owner (for `super`).
    fn chain(&self, v: &Value, c: &Rc<ClassT>, name: Id, after: Option<u32>) -> Option<Rc<Method>> {
        let mut skip = after.is_some();
        if let Class(cl) = v {
            let mut cur = Some(cl.clone());
            while let Some(x) = cur {
                if !skip { if let Some(m) = x.smethods.borrow().get(&name) { return Some(m.clone()); } }
                if after == Some(x.id) { skip = false; }
                for e in x.exts.borrow().iter().rev() { if let Some(m) = e.methods.borrow().get(&name) { if !skip { return Some(m.clone()); } } }
                cur = x.sup.clone();
            }
        }
        let mut l = vec![]; self.mro(c, &mut l);
        for x in l { if !skip { if let Some(m) = x.methods.borrow().get(&name) { return Some(m.clone()); } } if after == Some(x.id) { skip = false; } }
        None
    }
    #[inline] pub fn key_of(&self, v: &Value) -> u32 { match v { Obj(o) => o.class.id, Class(c) => c.id | SINGLETON, _ => self.class_of(v).id } }
    pub fn find(&self, v: &Value, name: Id) -> Option<Rc<Method>> { self.lookup(self.key_of(v), v, self.class_of(v), name) }
    /// Value of an attribute or a field of a Struct, read without a call.
    #[inline] pub fn attr(&self, v: &Value, c: &Call) -> Option<Value> {
        let Obj(o) = v else { return None }; if !c.simple || !c.args.is_empty() || !matches!(c.blk, BlockArg::None) { return None; }
        if c.site.key.get() != (self.key_of(v), self.ver.get()) { self.find_site(v, c.name, &c.site); }
        let s = match &*c.site.m.borrow() { Some(m) => if let MBody::Get(s) = &m.body { *s } else { return None }, None => if o.class.has_field(c.name) { c.name } else { return None } };
        let l = o.iv.borrow(); let Some(p) = l.iter().position(|x| x.0 == s) else { return Some(Nil) }; c.site.field.set((s.0, p as u32)); Some(l[p].1.clone())
    }
    #[inline]
    pub fn core_only(&self, v: &Value, name: Id, site: &Site) -> bool { if site.key.get() == (self.key_of(v), self.ver.get()) { return site.core.get(); } self.find_site(v, name, site).is_none() }
    #[inline]
    pub fn find_site(&self, v: &Value, name: Id, site: &Site) -> Option<Rc<Method>> {
        let key = (self.key_of(v), self.ver.get());
        if site.key.get() == key { return site.m.borrow().clone(); }
        let m = self.lookup(key.0, v, self.class_of(v), name);
        site.key.set(key); site.field.set((0, 0)); site.core.set(m.is_none()); *site.m.borrow_mut() = m.clone();
        m
    }
    /// Calls a method from native code.
    pub fn send(&self, r: &Value, name: Id, a: &[Value], b: Option<&Rc<ProcT>>) -> Res {
        match self.find(r, name) { Some(m) => self.invoke(&m, r, a, b), None => self.core_call(r, name, a, b) }
    }
    #[inline(always)] pub fn core_call(&self, r: &Value, name: Id, a: &[Value], b: Option<&Rc<ProcT>>) -> Res { from_raw(self.core_call_raw(r, name, a, b)) }
    #[inline(never)] fn core_call_raw(&self, r: &Value, name: Id, a: &[Value], b: Option<&Rc<ProcT>>) -> Raw { to_raw(self.core_call_body(r, name, a, b)) }
    #[inline(always)] fn core_call_body(&self, r: &Value, name: Id, a: &[Value], b: Option<&Rc<ProcT>>) -> Res {
        if let (Some(p), true) = (b, a.is_empty()) { if let Some(v) = self.each_fast(r, name, p)? { return Ok(v); } }
        match self.builtin(r, name, a, b)? {
            Some(v) => Ok(v),
            None => {
                if let Some(m) = self.find(r, intern("method_missing")) { let mut v = vec![Sym(name)]; v.extend_from_slice(a); return self.invoke(&m, r, &v, b); }
                self.no_method(r, name)
            }
        }
    }
    pub fn invoke(&self, m: &Rc<Method>, r: &Value, a: &[Value], b: Option<&Rc<ProcT>>) -> Res {
        match &m.body {
            MBody::Code(c) => {
                let env = Self::vars(m, c);
                let fr = self.frame(m, c, r, a, b);
                if c.params.plain == Some(a.len()) { for (i, v) in a.iter().enumerate() { env.set(i, v.clone()); } } else { self.bind(&c.params, &env, &fr, a, true, b)?; }
                let x = self.run_code(m, c, r, &env, fr); Self::keep(m, env); x
            }
            MBody::Get(s) => Ok(match r { Obj(o) => o.get(*s), Class(c) => c.iv.borrow().iter().find(|x| x.0 == *s).map_or(Nil, |x| x.1.clone()), _ => Nil }),
            MBody::Set(s) => { let v = a.get(0).cloned().unwrap_or(Nil); self.iv_set(r, *s, v.clone())?; Ok(v) }
            MBody::Core(n) => self.core_call(r, *n, a, b),
            MBody::Proc(p) => self.call_self(p, r, None, a),
        }
    }
    #[inline] pub fn frame(&self, m: &Rc<Method>, c: &Code, r: &Value, a: &[Value], b: Option<&Rc<ProcT>>) -> Rc<Frame> {
        Self::see(m, r);
        // the frame of a call without blocks looks the same every time, as long as the receiver is the same
        let again = c.leaf && !c.zsuper && match r { Class(_) => true, Obj(_) => true, _ => false };
        if again { if let Some(f) = &mut *m.frame.borrow_mut() { if b.is_some() { if let Some(x) = Rc::get_mut(f) { x.self_ = r.clone(); x.block = b.cloned(); return f.clone(); } } else if f.block.is_some() {} else { if match (&f.self_, r) { (Class(x), Class(y)) => Rc::ptr_eq(x, y), (Obj(x), Obj(y)) => Rc::ptr_eq(x, y), _ => false } { return f.clone(); }
            // nobody holds it any more, so it can serve another object
            if let (Some(x), Obj(_)) = (Rc::get_mut(f), r) { x.self_ = r.clone(); return f.clone(); } } } }
        let f = Rc::new(Frame { self_: r.clone(), cref: m.cref.clone(), block: b.cloned(), id: self.id(), meth: Some(m.clone()), args: if c.zsuper { a.to_vec() } else { vec![] }, public_def: true });
        if again && b.is_none() { *m.frame.borrow_mut() = Some(f.clone()); }
        f
    }
    /// Remembers one receiver, so machine code knows where its attributes are.
    #[inline(always)] fn see(m: &Method, r: &Value) { if let Obj(_) = r { if let Nil = &*m.seen.borrow() {} else { return; } *m.seen.borrow_mut() = r.clone(); } }
    /// Variables for a call, all nil.
    #[inline] pub fn vars(m: &Method, c: &Code) -> Rc<Env> { match m.env.get() { 0 => Env::new(c.nslots, None), p => { let e: Rc<Env> = unsafe { from_addr(p) }; m.env.set(e.next()); e } } }
    /// Keeps them for the next call, unless a block still uses them.
    #[inline] fn keep(m: &Method, e: Rc<Env>) {
        // a block must not stay alive because of the frame that waits for the next call
        if let Some(f) = &mut *m.frame.borrow_mut() { if f.block.is_some() { if let Some(x) = Rc::get_mut(f) { x.block = None; } } }
        Self::store(m, e);
    }
    #[inline(always)] pub fn store(m: &Method, e: Rc<Env>) { if Rc::strong_count(&e) == 1 { e.reset(); e.set_next(m.env.get()); m.env.set(to_addr(e)); } }
    #[inline(always)] fn run_code(&self, m: &Rc<Method>, c: &Rc<Code>, r: &Value, env: &Rc<Env>, fr: Rc<Frame>) -> Res { from_raw(self.run_code_raw(m, c, r, env, fr)) }
    #[inline(never)] fn run_code_raw(&self, m: &Rc<Method>, c: &Rc<Code>, r: &Value, env: &Rc<Env>, fr: Rc<Frame>) -> Raw { to_raw(self.run_code_body(m, c, r, env, fr)) }
    #[inline(always)] fn run_code_body(&self, m: &Rc<Method>, c: &Rc<Code>, r: &Value, env: &Rc<Env>, fr: Rc<Frame>) -> Res {
                if self.depth.get() > 200_000 { return self.err("StandardError", "stack level too deep"); }
                self.depth.set(self.depth.get() + 1);
                let p2 = if m.name.0 == s::part2 { Some(self.part2.replace(true)) } else { None };
                let res = if let Some(f) = c.jit[0].get(self, &c.body, crate::jit::Kind::Method, false, r) { crate::jit::res(f(self, env, &fr)) } else { self.eval(&c.body, env, &fr) };
                if let Some(o) = p2 { self.part2.set(o); }
                self.depth.set(self.depth.get() - 1);
                match res { Ok(v) => Ok(v), Err(e) => self.left(m, c, r, fr.id, e) }
    }
    /// A method ends with something else than a value: `return` or an error that remembers where it came through.
    pub fn left(&self, m: &Method, c: &Code, r: &Value, id: u32, e: Box<Ctrl>) -> Res {
                if let Ctrl::Raise(Obj(o)) = &*e { if c.body.line < SYSTEM { self.trace(o, Value::string(match r { Class(k) => format!("{}.{}", k.name.str(), m.name.str()), _ if m.cref.id == 0 => m.name.str().to_string(), _ => format!("{}#{}", m.cref.name.str(), m.name.str()) })); } }
                end_return(Err(e), id)
    }
    /// `r.name = v`, attributes and fields of a Struct without a call.
    pub fn attr_set(&self, r: &Value, b: &(Node, Node, Site, Id), name: Id, v: Value) -> Res<()> {
        if let Obj(o) = r {
            if b.2.key.get() != (self.key_of(r), self.ver.get()) { self.find_site(r, name, &b.2); }
            let s = match &*b.2.m.borrow() { Some(m) => if let MBody::Set(s) = &m.body { Some(*s) } else { None }, None => if o.class.has_field(b.3) { Some(b.3) } else { None } };
            if let Some(s) = s { b.2.field.set((s.0, o.put(s, v) as u32)); return Ok(()); }
        }
        self.send(r, name, &[v], None).map(|_| ())
    }
    pub fn iv_set(&self, r: &Value, s: Id, v: Value) -> Res<()> {
        match r {
            Obj(o) => o.set(s, v),
            Class(c) => { let mut b = c.iv.borrow_mut(); if let Some(x) = b.iter_mut().find(|x| x.0 == s) { x.1 = v; } else { b.push((s, v)); } }
            Hash(h) | Set(h) => { let mut b = h.iv.borrow_mut(); if let Some(x) = b.iter_mut().find(|x| x.0 == s) { x.1 = v; } else { b.push((s, v)); } }
            _ => return self.err("StandardError", format!("instance variables are not supported on {}", self.class_of(r).name.str())),
        }
        Ok(())
    }
    pub fn iv_get(&self, r: &Value, s: Id) -> Value {
        let g = |b: &RefCell<Vec<(Id, Value)>>| b.borrow().iter().find(|x| x.0 == s).map_or(Nil, |x| x.1.clone());
        match r { Obj(o) => o.get(s), Class(c) => g(&c.iv), Hash(h) | Set(h) => g(&h.iv), _ => Nil }
    }

    fn bind(&self, p: &Params, env: E, fr: F, a: &[Value], strict: bool, b: Option<&Rc<ProcT>>) -> Res<()> {
        if let Some(n) = p.plain {
            if a.len() == n { for (i, v) in a.iter().enumerate() { env.set(i, v.clone()); } return Ok(()); }
            if strict { return self.err("ArgumentError", format!("wrong number of arguments (given {}, expected {})", a.len(), n)); }
            if n > 1 && a.len() == 1 { if let Arr(l) = &a[0] { for (i, v) in l.borrow().iter().take(n).enumerate() { env.set(i, v.clone()); } return Ok(()); } }
            for (i, v) in a.iter().take(n).enumerate() { env.set(i, v.clone()); }
            return Ok(());
        }
        if let (Some(l), true) = (&p.slots, strict) { if l.len() == a.len() { for (i, v) in l.iter().zip(a) { env.set(*i as usize, v.clone()); } return Ok(()); } }
        let mut args: Vec<Value> = a.to_vec();
        let has_kw = !p.kw.is_empty() || p.kwrest.is_some();
        let npos = p.req.len() + p.post.len();
        let mut kw = OMap::default();
        if has_kw { if let Some(Hash(h)) = args.last() { if h.kw.get() || (!strict && args.len() > npos) { kw = h.m.borrow().clone(); args.pop(); } } }
        if !strict && args.len() == 1 && (npos + p.opt.len() > 1 || (npos + p.opt.len() == 1 && (p.rest.is_some() || p.trailing_comma))) { if let Arr(l) = &args[0] { let l = l.borrow().to_vec(); args = l; } }
        if strict && (args.len() < npos || (p.rest.is_none() && args.len() > npos + p.opt.len())) { return self.err("ArgumentError", format!("wrong number of arguments (given {}, expected {})", args.len(), npos)); }
        let mut it = 0;
        for t in &p.req { self.bind_pt(t, env, args.get(it).cloned().unwrap_or(Nil))?; it += 1; }
        let mut avail = args.len().saturating_sub(npos);
        for (i, d) in &p.opt { if avail > 0 { env.set(*i as usize, args[it].clone()); it += 1; avail -= 1; } else { let v = self.eval(d, env, fr)?; env.set(*i as usize, v); } }
        if let Some(r) = &p.rest { let l: Vec<Value> = args[it.min(args.len())..(it + avail).min(args.len())].to_vec(); it += l.len(); if let Some(i) = r { env.set(*i as usize, Value::arr(l)); } }
        for t in &p.post { self.bind_pt(t, env, args.get(it).cloned().unwrap_or(Nil))?; it += 1; }
        for (n, i, d, _) in &p.kw {
            match (kw.remove(&Sym(*n)), d) { (Some(v), _) => env.set(*i as usize, v), (None, Some(d)) => { let v = self.eval(d, env, fr)?; env.set(*i as usize, v); } (None, None) => return self.err("ArgumentError", format!("missing keyword: :{}", n.str())) }
        }
        if let Some(i) = p.kwrest { let h = Value::hash(kw.clone()); env.set(i as usize, h); } else if has_kw && strict && kw.len() > 0 { let n = self.inspect(&kw.iter().next().unwrap().0)?; return self.err("ArgumentError", format!("unknown keyword: {n}")); }
        if let Some(i) = p.block { env.set(i as usize, b.map_or(Nil, |b| Proc(b.clone()))); }
        Ok(())
    }
    fn bind_pt(&self, t: &PT, env: E, v: Value) -> Res<()> {
        match t {
            PT::Slot(i) => env.set(*i as usize, v),
            PT::Rest(_) => {}
            PT::Nested(l) => {
                let a = match &v { Arr(a) => a.borrow().to_vec(), Nil => vec![], Vec2(p) => vec![p.x.get().v(), p.y.get().v()], _ => vec![v] };
                let r = l.iter().position(|x| matches!(x, PT::Rest(_)));
                for (i, t) in l.iter().enumerate() {
                    match (r, t) {
                        (Some(r), PT::Rest(s)) if i == r => { let e = a.len().saturating_sub(l.len() - r - 1).max(r.min(a.len())); if let Some(s) = s { env.set(*s as usize, Value::arr(a[r.min(a.len())..e].to_vec())); } }
                        (Some(r), _) if i > r => { let j = (a.len() + i).wrapping_sub(l.len()); self.bind_pt(t, env, a.get(j).cloned().unwrap_or(Nil))?; }
                        _ => self.bind_pt(t, env, a.get(i).cloned().unwrap_or(Nil))?,
                    }
                }
            }
        }
        Ok(())
    }

    // ---- blocks
    fn mk_proc(&self, c: &Rc<Code>, env: E, fr: F) -> Rc<ProcT> { Rc::new(ProcT { body: PBody::Code(c.clone()), env: Some(env.clone()), frame: Some(fr.clone()), lambda: false, tag: self.id(), spare: RefCell::new(None) }) }
    pub fn to_lambda(&self, p: &Rc<ProcT>) -> Rc<ProcT> {
        let PBody::Code(c) = &p.body else { return p.clone() };
        let f = p.frame.as_ref().unwrap(); let id = self.id();
        let fr = Rc::new(Frame { self_: f.self_.clone(), cref: f.cref.clone(), block: f.block.clone(), id, meth: f.meth.clone(), args: f.args.clone(), public_def: f.public_def });
        Rc::new(ProcT { body: PBody::Code(c.clone()), env: p.env.clone(), frame: Some(fr), lambda: true, tag: id, spare: RefCell::new(None) })
    }
    pub fn call_self(&self, p: &Rc<ProcT>, me: &Value, cref: Option<Rc<ClassT>>, a: &[Value]) -> Res {
        let PBody::Code(c) = &p.body else { return self.call(p, a) };
        let f = p.frame.as_ref().unwrap();
        let fr = Rc::new(Frame { self_: me.clone(), cref: cref.unwrap_or_else(|| f.cref.clone()), block: f.block.clone(), id: self.id(), meth: f.meth.clone(), args: vec![], public_def: true });
        let q = Rc::new(ProcT { body: PBody::Code(c.clone()), env: p.env.clone(), frame: Some(fr.clone()), lambda: false, tag: p.tag, spare: RefCell::new(None) });
        end_return(self.call(&q, a), fr.id)
    }
    #[inline] pub fn call1(&self, p: &Rc<ProcT>, a: Value) -> Res { let (t, x) = unsafe { std::mem::transmute(a) }; from_raw(self.call_own_raw::<false>(p, t, x)) }
    /// Calls a block with one value and hands it over, so its reference counter stays as it is.
    #[inline(never)] fn call_own_raw<const VOID: bool>(&self, p: &Rc<ProcT>, t: u64, x: std::mem::MaybeUninit<u64>) -> Raw {
        let a: Value = unsafe { std::mem::transmute((t, x)) };
        let PBody::Code(c) = &p.body else { return to_raw(self.call(p, std::slice::from_ref(&a))) };
        if c.params.plain != Some(1) { return self.call_raw::<VOID>(p, std::slice::from_ref(&a)); }
        let spare = p.spare.borrow_mut().take();
        let env = match spare { Some(e) => { e.reset_from(1); e } None => Env::new(c.nslots, p.env.clone()) };
        env.set(0, a);
        to_raw(self.block_body::<VOID>(p, c, env))
    }
    /// Runs a block with exactly two parameters whose result nobody needs. `env` keeps its variables for the next round.
    #[inline] pub fn run_pair(&self, p: &Rc<ProcT>, env: &mut Option<Rc<Env>>, a: Value, b: Value) -> Res<()> {
        let PBody::Code(c) = &p.body else { unreachable!() };
        match env { Some(e) if Rc::strong_count(e) == 1 => e.reset_from(2), _ => *env = Some(Env::new(c.nslots, p.env.clone())) }
        let e = env.as_ref().unwrap(); e.set(0, a); e.set(1, b); self.block_run::<true>(p, c, e).map(|v| v.discard())
    }
    /// Runs a block for one element after the other and returns its result. `env` keeps its variables for the next round.
    #[inline] pub fn item(&self, p: &Rc<ProcT>, env: &mut Option<Rc<Env>>, a: Value, b: Option<Value>) -> Res {
        let c = match (&p.body, &b) { (PBody::Code(c), None) if c.params.plain == Some(1) => c, _ => return self.call_item(p, a, b) };
        match env { Some(e) if Rc::strong_count(e) == 1 => e.reset_from(1), _ => *env = Some(Env::new(c.nslots, p.env.clone())) }
        let e = env.as_ref().unwrap(); e.set(0, a); self.block_run::<false>(p, c, e)
    }
    /// Runs a block with as many plain parameters as there are values, nobody needs its result.
    #[inline] pub fn run_row(&self, p: &Rc<ProcT>, env: &mut Option<Rc<Env>>, w: &[Value]) -> Res<()> {
        let PBody::Code(c) = &p.body else { unreachable!() };
        match env { Some(e) if Rc::strong_count(e) == 1 => e.reset_from(w.len()), _ => *env = Some(Env::new(c.nslots, p.env.clone())) }
        let e = env.as_ref().unwrap(); for (i, x) in w.iter().enumerate() { e.set(i, x.clone()); } self.block_run::<true>(p, c, e).map(|v| v.discard())
    }
    /// Hands over an element of an iteration; hash entries arrive as key and value.
    #[inline] pub fn call_item(&self, p: &Rc<ProcT>, a: Value, b: Option<Value>) -> Res {
        match b { None => self.call1(p, a), Some(b) => if p.takes_two() { self.call(p, &[a, b]) } else if let PBody::Native(_) = p.body { self.call(p, &[a, b]) } else { self.call1(p, Value::arr(vec![a, b])) } }
    }
    #[inline(always)] pub fn call(&self, p: &Rc<ProcT>, a: &[Value]) -> Res { from_raw(self.call_raw::<false>(p, a)) }
    /// Calls a block whose result nobody needs.
    #[inline(always)] pub fn run_block(&self, p: &Rc<ProcT>, a: &[Value]) -> Res<()> { from_raw(self.call_raw::<true>(p, a)).map(|v| v.discard()) }
    #[inline(always)] pub fn run_item(&self, p: &Rc<ProcT>, a: Value, b: Option<Value>) -> Res<()> { if b.is_none() { let (t, x) = unsafe { std::mem::transmute(a) }; from_raw(self.call_own_raw::<true>(p, t, x)).map(|v| v.discard()) } else { self.call_item(p, a, b).map(|_| ()) } }
    #[inline(never)] fn call_raw<const VOID: bool>(&self, p: &Rc<ProcT>, a: &[Value]) -> Raw { to_raw(self.call_body::<VOID>(p, a)) }
    #[inline(always)] fn call_body<const VOID: bool>(&self, p: &Rc<ProcT>, a: &[Value]) -> Res {
        match &p.body {
            PBody::Native(f) => f(self, a),
            PBody::Sym(n) => { if a.is_empty() { return self.err("ArgumentError", "no receiver given"); } self.send(&a[0], *n, &a[1..], None) }
            PBody::Code(c) => {
                let spare = p.spare.borrow_mut().take();
                let plain = c.params.plain == Some(a.len());
                let env = match spare { Some(e) => { e.reset_from(if plain { a.len() } else { 0 }); e } None => Env::new(c.nslots, p.env.clone()) };
                let fr = p.frame.as_ref().unwrap();
                if plain { for (i, v) in a.iter().enumerate() { env.set(i, v.clone()); } } else if c.params.plain == Some(1) && !p.lambda { if let Some(v) = a.get(0) { env.set(0, v.clone()); } } else { self.bind(&c.params, &env, fr, a, p.lambda, None)?; }
                self.block_body::<VOID>(p, c, env)
            }
        }
    }
    #[inline(always)] fn block_body<const VOID: bool>(&self, p: &Rc<ProcT>, c: &Rc<Code>, env: Rc<Env>) -> Res {
        let r = self.block_run::<VOID>(p, c, &env);
        if Rc::strong_count(&env) == 1 { *p.spare.borrow_mut() = Some(env); }
        r
    }
    #[inline(always)] fn block_run<const VOID: bool>(&self, p: &Rc<ProcT>, c: &Rc<Code>, env: &Rc<Env>) -> Res {
        let fr = p.frame.as_ref().unwrap();
        loop {
            let r = if let Some(f) = c.jit[VOID as usize].get(self, &c.body, crate::jit::Kind::Block, VOID, &fr.self_) { crate::jit::res(f(self, env, fr)) } else if VOID { self.exec(&c.body, env, fr).map(|_| Nil) } else { self.eval(&c.body, env, fr) };
            let Err(e) = r else { break r };
            match *e {
                Ctrl::Next(v) => break Ok(v), Ctrl::Redo => continue, Ctrl::Return(i, v) if p.lambda && i == p.tag => break Ok(v),
                Ctrl::Break(0, v) => break if p.lambda { Ok(v) } else { Err(Box::new(Ctrl::Break(p.tag, v))) },
                x => break Err(Box::new(x)),
            }
        }
    }
    /// One round of an iterator with the variables of the round before.
    #[inline(always)] fn round<const VOID: bool>(&self, p: &Rc<ProcT>, c: &Rc<Code>, env: &mut Rc<Env>, one: bool, a: Value) -> Res {
        if Rc::strong_count(env) != 1 { *env = Env::new(c.nslots, p.env.clone()); } else { env.reset_from(one as usize); }
        if one { env.set(0, a); } else { self.bind(&c.params, env, p.frame.as_ref().unwrap(), &[a], p.lambda, None)?; }
        self.block_run::<VOID>(p, c, env)
    }
    /// The usual iterators over lists, ranges of integers, hashes, sets and `times`, without the general way in between.
    fn each_fast(&self, r: &Value, n: Id, p: &Rc<ProcT>) -> Res<Option<Value>> {
        use crate::jit::{LIST, STEP, PAIRS, ITEMS};
        let PBody::Code(c) = &p.body else { return Ok(None) };
        if !matches!(n.0, s::each | s::map | s::collect | s::select | s::filter | s::reject | s::any_q | s::all_q | s::none_q | s::find | s::detect | s::count | s::sum | s::times | s::each_with_index | s::filter_map | s::find_index) { return Ok(None); }
        let some = matches!(n.0, s::each | s::map | s::collect | s::any_q | s::all_q | s::none_q | s::count | s::sum);
        let (kind, from, to) = match r {
            Arr(_) if n.0 != s::times => (LIST, 0, i64::MAX), Int(i) if n.0 == s::times => (STEP, 0, *i),
            Hash(_) if some && c.params.plain == Some(2) && !p.lambda => (PAIRS, 0, i64::MAX), Set(_) if some && c.params.plain == Some(1) => (ITEMS, 0, i64::MAX),
            Range(q) if n.0 != s::times => match (&q.0, &q.1) { (Int(a), Int(b)) if a < b => (STEP, *a, if q.2 { *b } else { let Some(b) = b.checked_add(1) else { return Ok(None) }; b }), _ => return Ok(None) },
            _ => return Ok(None),
        };
        let one = c.params.plain == Some(1); if n.0 == s::each_with_index && c.params.plain != Some(2) || p.lambda && !one { return Ok(None); }
        let mut env = p.spare.borrow_mut().take().unwrap_or_else(|| Env::new(c.nslots, p.env.clone()));
        let mut i = from; let mut out = vec![]; let mut t = if n.0 == s::sum { Int(0) } else { Nil }; let mut hits = 0;
        let mut at = if p.lambda { i64::MAX } else { self.hand_over(c, n, kind) };
        let res = loop {
            if i >= to { break Ok(None); }
            macro_rules! go { ($e:expr) => { match $e { Ok(v) => v, Err(e) => break Err(e) } } }
            if i - from >= at {
                at = i64::MAX; let left = match r { Arr(l) => l.borrow().len() as i64 - i, Hash(h) | Set(h) => h.m.borrow().e.len() as i64 - i, _ => to - i };
                if left > 200 || i == from || self.jit.get() == 1 { if let Some(x) = self.rest(p, c, n, kind, r, [i, to, from]) {
                    // what this part has found belongs to what was there before
                    let v = go!(x); match n.0 {
                        s::count => if let Int(k) = v { hits += k; }, s::sum => t = go!(self.add(&t, &v)), s::map | s::collect | s::filter_map | s::select | s::filter | s::reject => if let Arr(l) = &v { if out.is_empty() { break Ok(Some(v)); } out.extend(l.borrow().to_vec()); },
                        s::any_q | s::all_q | s::none_q | s::find | s::detect | s::find_index => break Ok(Some(v)), _ => {}
                    }
                    break Ok(None);
                } }
            }
            let mut second = None;
            let x = match r {
                Arr(l) => match l.borrow().get(i as usize) { Some(x) => x.clone(), None => break Ok(None) },
                Hash(h) | Set(h) => match h.entry(i as usize) { None => break Ok(None), Some(None) => { i += 1; continue; } Some(Some((a, b))) => { if kind == PAIRS { second = Some(b); } a } },
                _ => Int(i),
            };
            macro_rules! round { ($void:expr, $x:expr) => { go!(if let Some(y) = second {
                if Rc::strong_count(&env) != 1 { env = Env::new(c.nslots, p.env.clone()); } else { env.reset_from(2); } env.set(0, $x); env.set(1, y); self.block_run::<$void>(p, c, &env)
            } else { self.round::<$void>(p, c, &mut env, one, $x) }) } }
            match n.0 {
                s::each | s::times => { round!(true, x); }
                s::each_with_index => {
                    if Rc::strong_count(&env) != 1 { env = Env::new(c.nslots, p.env.clone()); } else { env.reset_from(2); }
                    env.set(0, x); env.set(1, Int(i - from)); go!(self.block_run::<true>(p, c, &env));
                }
                s::map | s::collect => out.push(round!(false, x)),
                s::filter_map => { let v = round!(false, x); if v.truthy() { out.push(v); } }
                s::sum => { let v = round!(false, x); t = go!(self.add(&t, &v)); }
                s::select | s::filter | s::reject | s::find | s::detect => { let k = round!(false, x.clone()).truthy(); if matches!(n.0, s::find | s::detect) { if k { break Ok(Some(x)); } } else if k != (n.0 == s::reject) { out.push(x); } }
                _ => {
                    let k = round!(false, x).truthy();
                    match n.0 { s::any_q => if k { break Ok(Some(Bool(true))); }, s::all_q => if !k { break Ok(Some(Bool(false))); }, s::none_q => if k { break Ok(Some(Bool(false))); }, s::find_index => if k { break Ok(Some(Int(i - from))); }, _ => hits += k as i64 }
                }
            }
            i += 1;
        };
        if Rc::strong_count(&env) == 1 { *p.spare.borrow_mut() = Some(env); }
        Ok(Some(match res? { Some(v) => v, None => match n.0 {
            s::each | s::times | s::each_with_index => r.clone(), s::map | s::collect | s::filter_map | s::select | s::filter | s::reject => Value::arr(out), s::sum => t, s::any_q => Bool(false), s::all_q | s::none_q => Bool(true), s::count => Int(hits), _ => Nil,
        } }))
    }

    /// After how many rounds machine code takes over an iterator: at once if there is some.
    #[inline] pub fn hand_over(&self, c: &Code, n: Id, kind: u8) -> i64 {
        if self.jit.get() == u32::MAX { return i64::MAX; }
        if c.rest.ready(self, n, kind) { 0 } else { self.jit.get() as i64 }
    }
    /// The rest of an iterator as machine code. None if there is no such code.
    #[inline(never)] pub fn rest(&self, p: &Rc<ProcT>, c: &Rc<Code>, n: Id, kind: u8, recv: &Value, at: [i64; 3]) -> Option<Res> {
        let fr = p.frame.as_ref()?; let f = c.rest.get(self, c, n, kind, &fr.self_)?;
        let w = unsafe { *(recv as *const Value as *const [std::mem::MaybeUninit<u64>; 2]) }; let w = unsafe { [w[0].assume_init(), if let Nil = recv { 0 } else { w[1].assume_init() }] };
        self.rest.set([w[0], w[1], at[0] as u64, at[1] as u64, at[2] as u64]);
        Some(match crate::jit::res(f(self, p.env.as_ref()?, fr)) { Err(e) => Err(match *e { Ctrl::Break(0, v) => Box::new(Ctrl::Break(p.tag, v)), x => Box::new(x) }), v => v })
    }

    // ---- constants
    pub fn const_get(&self, cref: &Rc<ClassT>, n: Id) -> Option<Value> {
        let mut c = Some(cref.clone());
        while let Some(x) = c { if x.id != 0 { if let Some(v) = x.consts.borrow().get(&n) { return Some(v.clone()); } } c = x.outer.clone(); }
        let mut l = vec![]; self.mro(cref, &mut l);
        for x in l { if let Some(v) = x.consts.borrow().get(&n) { return Some(v.clone()); } }
        self.core[0].consts.borrow().get(&n).cloned()
    }

    // ---- calls
    fn args(&self, l: &[Node], env: E, fr: F) -> Res<Vec<Value>> {
        let mut v = Vec::with_capacity(l.len());
        for n in l {
            match &n.k {
                N::Splat(e) => { let x = self.eval(e, env, fr)?; if let Arr(a) = &x { v.extend(a.borrow().iter().cloned()); } else if let Nil = x {} else { v.extend(self.to_vec(&x)?); } }
                N::Kwargs(p) => { let h = self.hash(p, env, fr)?; if h.len() > 0 { let h = Value::hash(h); if let Hash(x) = &h { x.kw.set(true); } v.push(h); } }
                _ => v.push(self.eval(n, env, fr)?),
            }
        }
        Ok(v)
    }
    fn hash(&self, p: &[(Node, Node)], env: E, fr: F) -> Res<OMap> {
        let mut m = OMap::default();
        for (a, b) in p {
            if let N::DSplat(e) = &a.k { if let Hash(h) = self.eval(e, env, fr)? { for (x, y) in h.m.borrow().iter() { m.insert(x.clone(), y.clone()); } } continue; }
            let x = self.eval(a, env, fr)?; let y = self.eval(b, env, fr)?; m.insert(x, y);
        }
        Ok(m)
    }
    fn block(&self, b: &BlockArg, env: E, fr: F) -> Res<Option<Rc<ProcT>>> {
        Ok(match b {
            BlockArg::None => None,
            BlockArg::Code(c) => Some(self.mk_proc(c, env, fr)),
            BlockArg::Pass(n) => match self.eval(n, env, fr)? { Nil => None, Proc(p) => Some(p), Sym(s) => Some(Rc::new(ProcT { body: PBody::Sym(s), env: None, frame: None, lambda: true, tag: 0, spare: RefCell::new(None) })), x => return self.err("TypeError", format!("{} cannot be used as a block", self.inspect(&x)?)) },
        })
    }
    #[inline(always)] fn eval_call(&self, c: &Call, line: u32, env: E, fr: F) -> Res { from_raw(self.eval_call_raw(c, line, env, fr)) }
    #[inline(never)] fn eval_call_raw(&self, c: &Call, line: u32, env: E, fr: F) -> Raw { to_raw(self.eval_call_body(c, line, env, fr)) }
    #[inline(always)] fn eval_call_body(&self, c: &Call, line: u32, env: E, fr: F) -> Res {
        let v = match &c.recv { None => Some(&fr.self_), Some(n) => Self::local(n, env) };
        if let Some(v) = v { if let Some(v) = self.attr(v, c) { return Ok(v); } }
        if let (Some(rn), true) = (&c.recv, c.args.is_empty()) { if let Some(v) = self.shortcut(c, rn, env, fr)? { return Ok(v); } }
        let r;
        let recv: &Value = match &c.recv { None => &fr.self_, Some(n) => { r = self.eval(n, env, fr)?; &r } };
        if c.safe { if let Nil = recv { return Ok(Nil); } }
        let b = self.block(&c.blk, env, fr)?;
        if line < SYSTEM { self.line.set(line); }
        let res = if c.simple {
            // arguments of a script method go straight into its variables
            let found = self.find_site(recv, c.name, &c.site);
            if found.is_none() && c.recv.is_some() {
                self.exact.set(false);
                if let (Obj(o), true) = (recv, c.args.is_empty()) { if o.class.has_field(c.name) { return Ok(o.get(c.name)); } }
                let r = match &c.args[..] {
                    [] => self.core_call(recv, c.name, &[], b.as_ref()),
                    [x] => { let a = [self.eval(x, env, fr)?]; self.exact.set(false); if line < SYSTEM { self.line.set(line); } self.core_call(recv, c.name, &a, b.as_ref()) }
                    l => { let a = self.args(l, env, fr)?; self.exact.set(false); if line < SYSTEM { self.line.set(line); } self.core_call(recv, c.name, &a, b.as_ref()) }
                };
                return end_break(r, Self::own_block(b.as_ref(), fr));
            }
            if let Some(m) = found {
                if let (MBody::Get(s), Obj(o), true) = (&m.body, recv, c.args.is_empty()) { return Ok(o.get(*s)); }
                if let MBody::Code(code) = &m.body { if let (Some(l), false) = (&code.params.slots, code.zsuper) { if l.len() == c.args.len() {
                    if code.pure > 0 && b.is_none() && c.site.miss.get() < 60 {
                        if let Some(x) = self.calc_method(&m, code, c, recv, env, &fr.self_) { c.site.miss.set(0); return Ok(if code.pure == 2 { Bool(x != 0) } else { Int(x) }); }
                        c.site.miss.set(c.site.miss.get() + 1);
                    }
                    let new = Self::vars(&m, code);
                    for (i, n) in l.iter().zip(&c.args) { new.set(*i as usize, self.eval(n, env, fr)?); }
                    self.exact.set(false); if line < SYSTEM { self.line.set(line); }
                    let nf = self.frame(&m, code, recv, &[], b.as_ref());
                    let r = self.run_code(&m, code, recv, &new, nf); Self::keep(&m, new);
                    return end_break(r, Self::own_block(b.as_ref(), fr));
                } } }
            }
            match &c.args[..] {
                [] => self.dispatch(c, recv, &[], b.as_ref(), fr),
                [x] => { let a = [self.eval(x, env, fr)?]; self.dispatch(c, recv, &a, b.as_ref(), fr) }
                [x, y] => { let a = [self.eval(x, env, fr)?, self.eval(y, env, fr)?]; self.dispatch(c, recv, &a, b.as_ref(), fr) }
                l => { let a = self.args(l, env, fr)?; self.dispatch(c, recv, &a, b.as_ref(), fr) }
            }
        } else if let Some(r) = self.kw_call(c, recv, b.as_ref(), env, fr)? { r } else { let a = self.args(&c.args, env, fr)?; self.dispatch(c, recv, &a, b.as_ref(), fr) };
        end_break(res, Self::own_block(b.as_ref(), fr))
    }
    /// A `break` ends the call that the block was written at. A block that a method only hands on (`&block`) does not belong here.
    #[inline(always)] fn own_block<'a>(b: Option<&'a Rc<ProcT>>, fr: F) -> Option<&'a Rc<ProcT>> { match (b, &fr.block) { (Some(b), Some(x)) if Rc::ptr_eq(b, x) => None, (b, _) => b } }
    /// Like `call_vals` if the method is known already.
    pub fn call_known(&self, m: &Rc<Method>, line: u32, recv: &Value, a: &mut [Value]) -> Res {
        let MBody::Code(code) = &m.body else { unreachable!() }; let l = code.params.slots.as_ref().unwrap();
        let new = Self::vars(m, code); for (i, x) in l.iter().zip(a) { new.set(*i as usize, std::mem::replace(x, Nil)); }
        if line < SYSTEM { self.line.set(line); } self.exact.set(false);
        let nf = self.frame(m, code, recv, &[], None); let r = self.run_code_body(m, code, recv, &new, nf); Self::store(m, new); r
    }
    /// A call whose receiver and arguments are ready, for machine code. The arguments are gone afterwards.
    pub fn call_vals(&self, c: &Call, line: u32, env: E, fr: F, recv: &Value, a: &mut [Value]) -> Res {
        // `Vector.new(x, y)` and `Vector[x, y]`
        if let (Class(k), [Int(x), Int(y)], s::new | s::op_idx) = (recv, &*a, c.name.0) { if k.id as usize == k::VEC && c.site.key.get() == (k.id | SINGLETON, self.ver.get()) && c.site.core.get() { return Ok(Value::vi(*x, *y)); } }
        if let BlockArg::Code(b) = &c.blk { let b = self.mk_proc(b, env, fr); let r = self.call_ready(c, line, fr, recv, a, Some(&b)); for x in a { x.assign(Nil); } return end_break(r, Some(&b)); }
        let r = self.call_ready(c, line, fr, recv, a, None); for x in a { x.assign(Nil); } r
    }
    #[inline(always)] fn call_ready(&self, c: &Call, line: u32, fr: F, recv: &Value, a: &mut [Value], b: Option<&Rc<ProcT>>) -> Res {
        if a.is_empty() && b.is_none() { if let Some(v) = self.attr(recv, c) { return Ok(v); } }
        if line < SYSTEM { self.line.set(line); } self.exact.set(false);
        let found = self.find_site(recv, c.name, &c.site);
        if let Some(m) = &found { if let MBody::Code(code) = &m.body { if let (Some(l), false) = (&code.params.slots, code.zsuper) { if l.len() == a.len() {
            let recv = recv.clone(); let new = Self::vars(m, code); for (i, x) in l.iter().zip(a) { new.set(*i as usize, std::mem::replace(x, Nil)); }
            if code.pure > 0 && b.is_none() && !code.jit[0].ready() && c.site.miss.get() < 60 && self.depth.get() < 100_000 {
                if code.jit[0].soon(self) { code.jit[0].get(self, &code.body, crate::jit::Kind::Method, false, &recv); }
                let r = if code.pure == 2 { self.check(&code.body, &new, &recv).map(Bool) } else { self.calc(&code.body, &new, &recv).map(Int) };
                if let Some(v) = r { c.site.miss.set(0); Self::keep(m, new); return Ok(v); } c.site.miss.set(c.site.miss.get() + 1);
            }
            let nf = self.frame(m, code, &recv, &[], b); let r = self.run_code(m, code, &recv, &new, nf); Self::keep(m, new); return r;
        } } } }
        if let (None, Class(k), s::new, None) = (&found, recv, c.name.0, b) { let k = k.clone(); if let Some(v) = self.new_object(&k, line, a) { return v; } }
        let recv = recv.clone(); if found.is_none() && c.recv.is_some() { return self.core_call(&recv, c.name, a, b); }
        self.dispatch(c, &recv, a, b, fr)
    }
    /// `Name.new(...)` for a class of the script with its own `initialize`. None if the general way is needed.
    fn new_object(&self, k: &Rc<ClassT>, line: u32, a: &mut [Value]) -> Option<Res> {
        if k.init.borrow().0 != self.ver.get() {
            let mut plain = !k.module && k.id as usize > k::EXC; let mut x = Some(k.clone()); while let Some(y) = x { if y.id as usize != 0 && (y.id as usize) < CORE.len() || y.id >= 900 && y.id < 1000 || y.fields.borrow().is_some() { plain = false; } x = y.sup.clone(); }
            let o = Obj(Rc::new(ObjT { class: k.clone(), iv: Default::default() })); let m = if plain { self.find(&o, Sym2(s::initialize)) } else { None };
            let m = m.filter(|m| matches!(&m.body, MBody::Code(c) if !c.zsuper && c.params.slots.is_some())); *k.init.borrow_mut() = (self.ver.get(), m);
        }
        let m = k.init.borrow().1.clone()?; let MBody::Code(code) = &m.body else { return None }; if code.params.slots.as_ref()?.len() != a.len() { return None; }
        let o = Rc::new(ObjT { class: k.clone(), iv: RefCell::new(Vec::with_capacity(k.width.get())) }); let v = Obj(o.clone());
        let r = self.call_known(&m, line, &v, a); k.width.set(o.iv.borrow().len()); Some(r.map(|x| { x.discard(); v }))
    }
    pub fn yield_vals(&self, n: &Node, fr: F, a: &mut [Value]) -> Res {
        let Some(b) = &fr.block else { for x in a { x.assign(Nil); } self.mark(n); return self.err("LocalJumpError", "no block given (yield)"); };
        if let [x] = a { return self.call1(b, std::mem::replace(x, Nil)); }
        let r = self.call(b, a); for x in a { x.assign(Nil); } r
    }
    /// Calls that need no intermediate list: `[a, b].max` and `list[from..to].size`.
    #[inline] fn shortcut(&self, c: &Call, rn: &Node, env: E, fr: F) -> Res<Option<Value>> {
        if self.redef.get() || !matches!(c.blk, BlockArg::None) { return Ok(None); }
        match (&rn.k, c.name.0) {
            (N::Idx(b, site), s::size | s::length | s::sum) if matches!(b.1.k, N::Range(..)) => {
                if self.find_site(&self.empty, c.name, &c.site).is_some() { return Ok(None); }
                let l = self.eval(&b.0, env, fr)?; let q = self.eval(&b.1, env, fr)?;
                if let (Arr(l), Range(q)) = (&l, &q) { let n = l.borrow().len() as i64; if let Some((i, w)) = self.span(q, n)? {
                    if c.name.0 != s::sum { return Ok(Some(Int(w))); }
                    if let Some(t) = l.borrow().slice_sum(i as usize, w as usize) { return Ok(Some(Int(t))); }
                } }
                let v = self.index(&l, q, site)?; self.send(&v, c.name, &[], None).map(Some)
            }
            _ => Ok(None),
        }
    }
    /// Where the arguments of a call with keywords go. None if the method needs the general way.
    fn kw_plan(&self, c: &Call, m: &Rc<Method>) -> Option<()> {
        if matches!(&*c.kw.borrow(), Some(p) if Rc::ptr_eq(&p.0, m)) { return Some(()); }
        let MBody::Code(code) = &m.body else { return None }; let p = &code.params; let (Node { k: N::Kwargs(kw), .. }, pos) = c.args.split_last()? else { return None };
        let key = |n: &Node| if let N::Lit(Sym(s)) = &n.k { *s } else { Id(u32::MAX) };
        if code.zsuper || p.req.len() != pos.len() || !p.opt.is_empty() || p.rest.is_some() || !p.post.is_empty() || p.kwrest.is_some() || p.block.is_some() { return None; }
        let mut to = vec![]; for x in &p.req { let PT::Slot(i) = x else { return None }; to.push(*i); } for x in kw { to.push(p.kw.iter().find(|q| q.0 == key(&x.0))?.1); }
        let mut rest = vec![]; for (i, q) in p.kw.iter().enumerate() { if !kw.iter().any(|x| key(&x.0) == q.0) { if q.2.is_none() { return None; } rest.push(i); } }
        *c.kw.borrow_mut() = Some(Box::new((m.clone(), to, rest))); Some(())
    }
    /// A call with keywords whose values are ready, for machine code. The values are gone afterwards.
    pub fn kw_vals(&self, c: &Call, line: u32, env: E, fr: F, recv: &Value, a: &mut [Value]) -> Res {
        // `map.pos?(x: x, y: y)` of the prelude, most puzzles with a map ask that all the time
        if let (Arr(l), [Int(x), Int(y)], [Node { k: N::Kwargs(kw), .. }], s::pos_q, false) = (recv, &*a, &c.args[..], c.name.0, self.redef.get()) { if matches!((&kw[0].0.k, &kw[1].0.k), (N::Lit(Sym(Id(s::x))), N::Lit(Sym(Id(s::y))))) {
            if let Some(m) = self.find_site(recv, c.name, &c.site) { if matches!(&m.body, MBody::Code(b) if b.body.line >= SYSTEM) { let l = l.borrow(); if let Some(Arr(row)) = l.first() { return Ok(Bool(*x >= 0 && *x < row.borrow().len() as i64 && *y >= 0 && *y < l.len() as i64)); } } }
        } }
        let b = if let BlockArg::Code(b) = &c.blk { Some(self.mk_proc(b, env, fr)) } else { None }; let recv = recv.clone(); if line < SYSTEM { self.line.set(line); } self.exact.set(false);
        if let Some(m) = self.find_site(&recv, c.name, &c.site) { if self.kw_plan(c, &m).is_some() { let r = self.kw_run(c, &m, &recv, b.as_ref(), a); for x in a { x.assign(Nil); } return end_break(r, b.as_ref()); } }
        let Some((Node { k: N::Kwargs(kw), .. }, pos)) = c.args.split_last() else { unreachable!() }; let mut l: Vec<Value> = a[..pos.len()].iter_mut().map(std::mem::take).collect();
        let mut h = OMap::default(); for (x, v) in kw.iter().zip(&mut a[pos.len()..]) { h.insert(self.eval(&x.0, env, fr)?, std::mem::take(v)); } let h = Value::hash(h); if let Hash(x) = &h { x.kw.set(true); } l.push(h);
        end_break(self.dispatch(c, &recv, &l, b.as_ref(), fr), b.as_ref())
    }
    fn kw_run(&self, c: &Call, m: &Rc<Method>, recv: &Value, b: Option<&Rc<ProcT>>, a: &mut [Value]) -> Res {
        let MBody::Code(code) = &m.body else { unreachable!() }; let new = Self::vars(m, code); let nf = self.frame(m, code, recv, &[], b); let plan = c.kw.borrow(); let p = plan.as_ref().unwrap();
        for (i, v) in p.1.iter().zip(a) { new.set(*i as usize, std::mem::take(v)); } let rest = if p.2.is_empty() { vec![] } else { p.2.clone() }; drop(plan);
        for i in rest { let q = &code.params.kw[i]; let v = self.eval(q.2.as_ref().unwrap(), &new, &nf)?; new.set(q.1 as usize, v); }
        let r = self.run_code(m, code, recv, &new, nf); Self::keep(m, new); r
    }
    /// Keyword arguments straight into the variables of a script method. None if the general way is needed.
    #[inline(never)] fn kw_call(&self, c: &Call, recv: &Value, b: Option<&Rc<ProcT>>, env: E, fr: F) -> Res<Option<Res>> {
        if !c.kwfast { return Ok(None); }
        let Some(m) = self.find_site(recv, c.name, &c.site) else { return Ok(None) };
        if self.kw_plan(c, &m).is_none() { return Ok(None); } let (Node { k: N::Kwargs(kw), .. }, pos) = c.args.split_last().unwrap() else { return Ok(None) };
        let n = pos.len() + kw.len(); if n > 8 { return Ok(None); } let mut a = [const { Nil }; 8]; for (x, v) in a.iter_mut().zip(pos.iter().chain(kw.iter().map(|x| &x.1))) { *x = self.eval(v, env, fr)?; }
        Ok(Some(self.kw_run(c, &m, recv, b, &mut a[..n])))
    }
    #[inline]
    pub fn dispatch(&self, c: &Call, recv: &Value, a: &[Value], b: Option<&Rc<ProcT>>, fr: F) -> Res {
        self.exact.set(false);
        if let Some(m) = self.find_site(recv, c.name, &c.site) { return self.invoke(&m, recv, a, b); }
        if c.recv.is_none() { if let Some(v) = self.kernel(c.name, a, b, fr)? { return Ok(v); } if let Class(_) = recv {} else if !c.parens && a.is_empty() && b.is_none() { if let Some(v) = self.builtin(recv, c.name, a, b)? { return Ok(v); } return if let Some(m) = self.find(recv, intern("method_missing")) { self.invoke(&m, recv, &[Sym(c.name)], None) } else { self.unknown("NameError", format!("undefined variable or method '{}'", c.name.str()), c.name, recv) }; } }
        self.core_call(recv, c.name, a, b)
    }
    pub fn eq(&self, a: &Value, b: &Value) -> Res<bool> {
        if let Obj(_) = a { if let Some(m) = self.find(a, Sym2(s::op_eq)) { return Ok(self.invoke(&m, a, std::slice::from_ref(b), None)?.truthy()); } }
        Ok(a == b)
    }
    #[inline(always)] pub fn bin(&self, op: Op, l: Value, r: Value, site: &Site) -> Res { from_raw(self.bin_raw(op, l, r, site)) }
    #[inline(never)] fn bin_raw(&self, op: Op, l: Value, r: Value, site: &Site) -> Raw { to_raw(self.bin_body(op, l, r, site)) }
    #[inline(always)] fn bin_body(&self, op: Op, l: Value, r: Value, site: &Site) -> Res {
        if !self.redef.get() {
            if let (Vec2(a), Vec2(b)) = (&l, &r) {
                if let (Num::I(ax), Num::I(ay), Num::I(bx), Num::I(by)) = (a.x.get(), a.y.get(), b.x.get(), b.y.get()) {
                    match op { Op::Add => if let (Some(x), Some(y)) = (ax.checked_add(bx), ay.checked_add(by)) { return Ok(Value::vi(x, y)); }, Op::Sub => if let (Some(x), Some(y)) = (ax.checked_sub(bx), ay.checked_sub(by)) { return Ok(Value::vi(x, y)); }, Op::Eq => return Ok(Bool(ax == bx && ay == by)), Op::Ne => return Ok(Bool(ax != bx || ay != by)), _ => {} }
                }
            }
        }
        if matches!(l, Z3(_)) || matches!(r, Z3(_)) {
            let n = match op { Op::Add => s::op_add, Op::Sub => s::op_sub, Op::Mul => s::op_mul, Op::Div => s::op_div, Op::Mod => s::op_mod, Op::Lt => s::op_lt, Op::Gt => s::op_gt, Op::Le => s::op_le, Op::Ge => s::op_ge, Op::Eq => s::op_eq, Op::Ne => s::op_ne, Op::Shl => s::op_shl, Op::Shr => s::op_shr, Op::And => s::op_and, Op::Or => s::op_or, Op::Xor => s::op_xor };
            if !matches!(l, Nil) && !matches!(r, Nil) { return self.z3_op(Sym2(n), &l, &r); }
        }
        if let (Arr(l), Op::Shl, false) = (&l, op, self.redef.get()) { l.borrow_mut().push(r); return Ok(Arr(l.clone())); }
        let n = match op { Op::Add => s::op_add, Op::Sub => s::op_sub, Op::Mul => s::op_mul, Op::Div => s::op_div, Op::Mod => s::op_mod, Op::Lt => s::op_lt, Op::Gt => s::op_gt, Op::Le => s::op_le, Op::Ge => s::op_ge, Op::Eq => return Ok(Bool(self.eq2(&l, &r, site)?)), Op::Ne => return Ok(Bool(!self.eq2(&l, &r, site)?)), Op::Shl => s::op_shl, Op::Shr => s::op_shr, Op::And => s::op_and, Op::Or => s::op_or, Op::Xor => s::op_xor };
        if self.redef.get() || matches!(l, Obj(_) | Class(_)) { if let Some(m) = self.find_site(&l, Sym2(n), site) { return self.invoke(&m, &l, std::slice::from_ref(&r), None); } }
        self.core_call(&l, Sym2(n), std::slice::from_ref(&r), None)
    }
    fn eq2(&self, l: &Value, r: &Value, site: &Site) -> Res<bool> {
        if self.redef.get() || matches!(l, Obj(_)) { if let Some(m) = self.find_site(l, Sym2(s::op_eq), site) { return Ok(self.invoke(&m, l, std::slice::from_ref(r), None)?.truthy()); } }
        Ok(l == r)
    }
    #[inline(always)] pub fn index(&self, r: &Value, i: Value, site: &Site) -> Res { from_raw(self.index_raw(r, i, site)) }
    #[inline(never)] fn index_raw(&self, r: &Value, i: Value, site: &Site) -> Raw { to_raw(self.index_body(r, i, site)) }
    #[inline(always)] fn index_body(&self, r: &Value, i: Value, site: &Site) -> Res {
        if !self.redef.get() {
            match (r, &i) {
                (Arr(a), Int(n)) => { let a = a.borrow(); let j = if *n < 0 { *n + a.len() as i64 } else { *n }; return Ok(if j < 0 { Nil } else { a.get(j as usize).cloned().unwrap_or(Nil) }); }
                (Hash(h), _) => { if let Some(v) = h.m.borrow().get(&i) { return Ok(v.clone()); } return self.hash_default(r, h, &i); }
                // a piece of a text
                (Str(t), Range(q)) if t.is_ascii() && matches!((&q.0, &q.1), (Int(_), Int(_) | Nil)) => { let b = t.s.borrow(); return Ok(match self.span(q, b.len() as i64)? { Some((i, w)) => Value::ascii(&b[i as usize..(i + w) as usize]), None => Nil }); }
                _ => {}
            }
        }
        if let Some(m) = self.find_site(r, Sym2(s::op_idx), site) { return self.invoke(&m, r, &[i], None); }
        if let (Obj(o), Int(n)) = (r, &i) { if let Some(f) = o.class.struct_fields() { return Ok(f.get(*n as usize).map_or(Nil, |x| o.get(*x))); } }
        self.core_call(r, Sym2(s::op_idx), &[i], None)
    }
    pub fn hash_default(&self, r: &Value, h: &HashObj, k: &Value) -> Res { let p = h.def_proc.borrow().clone(); if let Some(p) = p { return self.call(&p, &[r.clone(), k.clone()]); } Ok(h.def.borrow().clone()) }

    fn assign(&self, t: &Node, v: Value, env: E, fr: F) -> Res<()> {
        match &t.k {
            N::LAsgn(d, i, _) => { let mut e = env; for _ in 0..*d { e = e.parent.as_ref().unwrap(); } e.set(*i as usize, v); }
            N::IAsgn(s, _) => self.iv_set(&fr.self_, *s, v)?,
            N::GAsgn(s, _) => { self.globals.borrow_mut().insert(*s, v); }
            N::CVAsgn(s, _) => { let mut c = fr.cref.clone(); loop { if c.cv.borrow().contains_key(s) { break; } match &c.sup { Some(x) => { let x = x.clone(); c = x; } None => { c = fr.cref.clone(); break; } } } c.cv.borrow_mut().insert(*s, v); }
            N::CAsgn(s, _) => {
                // `Name = Struct.new(...)` names the class
                let v = match &v { Class(c) if &*c.name.str() == "" => { let n = Rc::new(ClassT { id: c.id, name: *s, sup: c.sup.clone(), module: c.module, outer: c.outer.clone(), methods: RefCell::new(c.methods.borrow().clone()), smethods: RefCell::new(c.smethods.borrow().clone()), incs: RefCell::new(c.incs.borrow().clone()), exts: Default::default(), consts: RefCell::new(c.consts.borrow().clone()), iv: Default::default(), cv: Default::default(), fields: RefCell::new(c.fields.borrow().clone()), kw_init: c.kw_init.clone(), init: Default::default(), width: Cell::new(0), plain: Cell::new(0) }); Class(n) } _ => v };
                if let Vec2(x) = &v { x.frozen.set(true); }
                fr.cref.consts.borrow_mut().insert(*s, v); self.bump();
            }
            N::AttrAsgn(b, n, safe) => { let r = self.eval(&b.0, env, fr)?; if *safe && matches!(r, Nil) { return Ok(()); } self.attr_set(&r, b, *n, v)?; }
            N::IdxAsgn(b) if one(&b.1) => { let r = self.eval(&b.0, env, fr)?; let k = self.eval(&b.1[0], env, fr)?; self.put(&r, k, v)?; }
            N::IdxAsgn(b) => { let r = self.eval(&b.0, env, fr)?; let mut a = self.args(&b.1, env, fr)?; a.push(v); self.idx_set(&r, a)?; }
            N::MLhs(l) => self.destructure(l, v, env, fr)?,
            N::Splat(t) => self.assign(t, v, env, fr)?,
            _ => {}
        }
        Ok(())
    }
    /// `r[k] = v`
    #[inline] pub fn put(&self, r: &Value, k: Value, v: Value) -> Res<()> {
        if !self.redef.get() {
            match (r, &k) {
                (Hash(h), _) => { h.put(k, v); return Ok(()); }
                (Arr(x), Int(i)) if *i >= 0 && (*i as usize) < x.borrow().len() => { let mut x = x.borrow_mut(); let e = &mut x[*i as usize]; if e.plain() { e.assign(v); } else { let _o = std::mem::replace(e, v); drop(x); } return Ok(()); }
                _ => {}
            }
        }
        self.idx_set(r, vec![k, v])
    }
    fn idx_set(&self, r: &Value, mut a: Vec<Value>) -> Res<()> {
        if !self.redef.get() && a.len() == 2 {
            match (r, &a[0]) {
                (Hash(h), _) => { let v = a.pop().unwrap(); h.put(a.pop().unwrap(), v); return Ok(()); }
                (Arr(x), Int(i)) if *i >= 0 && (*i as usize) < x.borrow().len() => { let i = *i as usize; let _o = std::mem::replace(&mut x.borrow_mut()[i], a.pop().unwrap()); return Ok(()); }
                _ => {}
            }
        }
        self.send(r, Sym2(s::op_idxset), &a, None).map(|_| ())
    }
    fn destructure(&self, l: &[Node], v: Value, env: E, fr: F) -> Res<()> {
        let a = match &v { Arr(a) => a.borrow().to_vec(), Nil => vec![], Vec2(_) => vec![v], _ => vec![v] };
        let sp = l.iter().position(|n| matches!(n.k, N::Splat(_)));
        for (i, t) in l.iter().enumerate() {
            match sp {
                Some(p) if i == p => { let from = p.min(a.len()); let to = a.len().saturating_sub(l.len() - p - 1).max(from); self.assign(t, Value::arr(a[from..to].to_vec()), env, fr)?; }
                Some(p) if i > p => { let j = (a.len() + i).wrapping_sub(l.len()); self.assign(t, a.get(j).cloned().unwrap_or(Nil), env, fr)?; }
                _ => self.assign(t, a.get(i).cloned().unwrap_or(Nil), env, fr)?,
            }
        }
        Ok(())
    }
    /// Current value of an assignment target, and the target with its receiver evaluated once.
    fn op_asgn(&self, t: &Node, env: E, fr: F, f: &mut dyn FnMut(Value) -> Res<Option<Value>>) -> Res {
        let get = |v: Value, f: &mut dyn FnMut(Value) -> Res<Option<Value>>| -> Res<(Value, Option<Value>)> { let o = v.clone(); let n = f(v)?; Ok((o, n)) };
        match &t.k {
            N::IdxAsgn(b) => {
                if one(&b.1) {
                    let r = self.eval(&b.0, env, fr)?; let k = self.eval(&b.1[0], env, fr)?; let cur = self.index(&r, k.clone(), &Site::default())?;
                    let (o, n) = get(cur, f)?; if let Some(n) = n { self.put(&r, k, n.clone())?; return Ok(n); } return Ok(o);
                }
                let r = self.eval(&b.0, env, fr)?; let mut a = self.args(&b.1, env, fr)?;
                let cur = if a.len() == 1 { self.index(&r, a[0].clone(), &Site::default())? } else { self.send(&r, Sym2(s::op_idx), &a, None)? };
                let (o, n) = get(cur, f)?; if let Some(n) = n { a.push(n.clone()); self.idx_set(&r, a)?; return Ok(n); } Ok(o)
            }
            N::AttrAsgn(b, n, safe) => {
                let r = self.eval(&b.0, env, fr)?; if *safe && matches!(r, Nil) { return Ok(Nil); }
                let cur = self.send(&r, b.3, &[], None)?;
                let (o, v) = get(cur, f)?; if let Some(v) = v { self.attr_set(&r, b, *n, v.clone())?; return Ok(v); } Ok(o)
            }
            _ => {
                let cur = match &t.k {
                    N::LAsgn(d, i, _) => { let mut e = env; for _ in 0..*d { e = e.parent.as_ref().unwrap(); } e.get(*i as usize) }
                    N::IAsgn(s, _) => self.iv_get(&fr.self_, *s), N::GAsgn(s, _) => self.globals.borrow().get(s).cloned().unwrap_or(Nil), N::CVAsgn(s, _) => self.cvar(*s, fr).unwrap_or(Nil), N::CAsgn(s, _) => self.const_get(&fr.cref, *s).unwrap_or(Nil), _ => Nil,
                };
                let (o, n) = get(cur, f)?; if let Some(n) = n { self.assign(t, n.clone(), env, fr)?; return Ok(n); } Ok(o)
            }
        }
    }
    fn cvar(&self, s: Id, fr: F) -> Option<Value> { let mut c = Some(fr.cref.clone()); while let Some(x) = c { if let Some(v) = x.cv.borrow().get(&s) { return Some(v.clone()); } c = x.sup.clone(); } None }

    #[inline] fn opt(&self, n: &Option<Box<Node>>, env: E, fr: F) -> Res { match n { Some(n) => self.eval(n, env, fr), None => Ok(Nil) } }

    /// Hot nodes only, so the stack frame stays small; everything else is in `eval_more`.
    #[inline(always)] pub fn eval(&self, n: &Node, env: E, fr: F) -> Res { from_raw(self.eval_raw(n, env, fr)) }
    #[inline(never)] fn eval_raw(&self, n: &Node, env: E, fr: F) -> Raw { to_raw(self.eval_body(n, env, fr)) }
    #[inline(always)] fn eval_body(&self, n: &Node, env: E, fr: F) -> Res {
        match &n.k {
            N::LVar(0, i) => Ok(env.get(*i as usize)),
            N::Lit(v) => Ok(v.clone()),
            N::LVar(d, i) => Ok(env.up(*d).get(*i as usize)),
            N::Idx(b, site) => self.eval_idx(n, b, site, env, fr),
            N::MinMax(max, b, site) => self.eval_minmax(n, *max, b, site, env, fr),
            N::And(b) => { let l = self.eval(&b.0, env, fr)?; if l.truthy() { self.eval(&b.1, env, fr) } else { Ok(l) } }
            N::Or(b) => { let l = self.eval(&b.0, env, fr)?; if l.truthy() { Ok(l) } else { self.eval(&b.1, env, fr) } }
            N::Const(None, _, ver, cell) if ver.get() == self.ver.get() => Ok(cell.borrow().clone()),
            N::True => Ok(Bool(true)), N::False => Ok(Bool(false)),
            N::Next(v, false) => { let v = match v { Some(v) => self.eval(v, env, fr)?, None => Nil }; Err(Box::new(Ctrl::Next(v))) },
            N::Return(v) => { let v = match v { Some(v) => self.eval(v, env, fr)?, None => Nil }; Err(Box::new(Ctrl::Return(fr.id, v))) },
            N::Bin(op, b, site) => { if let (Some(x), Some(y)) = (Self::peek(&b.0, env), Self::peek(&b.1, env)) { if let Some(v) = Self::int_op(*op, x, y) { return Ok(v); } } self.eval_bin(n, *op, b, site, env, fr) }
            N::Call(c) => { let r = if c.hot { self.hot_call(c, n.line, env, fr) } else { self.eval_call(c, n.line, env, fr) }; if r.is_err() { self.mark_err(n, &r); } r }
            N::If(b) => if self.test(&b.0, env, fr)? { self.eval(&b.1, env, fr) } else { self.eval(&b.2, env, fr) },
            N::Seq(l) => { let (last, init) = l.split_last().unwrap(); for x in init { self.exec(x, env, fr)?; } self.eval(last, env, fr) }
            N::LAsgn(0, i, v) => { let v = self.eval(v, env, fr)?; env.set(*i as usize, v.clone()); Ok(v) }
            N::Not(e) => Ok(Bool(!self.test(e, env, fr)?)),
            N::IVar(s) => Ok(match &fr.self_ { Obj(o) => o.get(*s), x => self.iv_get(x, *s) }),
            N::Nil => Ok(Nil),
            N::OpAsgn(b, op) => {
                if let (N::LAsgn(0, i, _), Some(y)) = (&b.0.k, Self::peek(&b.1, env)) {
                    if let Some(Int(x)) = env.peek(*i as usize) {
                        let v = match op.0 { s::op_add => x.checked_add(y), s::op_sub => x.checked_sub(y), s::op_mul => x.checked_mul(y), _ => None };
                        if let Some(v) = v { env.set(*i as usize, Int(v)); return Ok(Int(v)); }
                    }
                }
                if let N::LAsgn(d, i, _) = &b.0.k { if let Some(v) = self.op_local(n, *d, *i, *op, &b.1, env, fr)? { return Ok(v); } }
                self.eval_more(n, env, fr)
            }
            _ => self.eval_more(n, env, fr),
        }
    }
    /// Runs a statement whose value nobody needs.
    pub fn exec(&self, n: &Node, env: E, fr: F) -> Res<()> {
        match &n.k {
            N::OpAsgn(b, op) => {
                if let (N::LAsgn(d, i, _), Some(y)) = (&b.0.k, Self::peek(&b.1, env)) {
                    let e = env.up(*d);
                    if let Some(Int(x)) = e.peek(*i as usize) {
                        let v = match op.0 { s::op_add => x.checked_add(y), s::op_sub => x.checked_sub(y), s::op_mul => x.checked_mul(y), s::op_mod if y > 0 => Some(x.rem_euclid(y)), s::op_div if y > 0 => Some(x.div_euclid(y)), s::op_xor => Some(x ^ y), s::op_and => Some(x & y), s::op_or => Some(x | y), _ => None };
                        if let Some(v) = v { e.set(*i as usize, Int(v)); return Ok(()); }
                    }
                }
                if let N::LAsgn(d, i, _) = &b.0.k { if let Some(v) = self.op_local(n, *d, *i, *op, &b.1, env, fr)? { v.discard(); return Ok(()); } }
                if let N::IdxAsgn(t) = &b.0.k { if self.op_entry(t, *op, &b.1, env, fr) { return Ok(()); } }
                self.eval_more(n, env, fr)?.discard();
            }
            N::LAsgn(0, i, v) => { let v = self.eval(v, env, fr)?; env.set(*i as usize, v); }
            N::If(b) => return if self.test(&b.0, env, fr)? { self.exec(&b.1, env, fr) } else { self.exec(&b.2, env, fr) },
            N::Seq(l) => for x in l { self.exec(x, env, fr)?; },
            N::Nil => {}
            N::IAsgn(s, v) => { let v = self.eval(v, env, fr)?; self.iv_set(&fr.self_, *s, v)?; }
            N::IdxAsgn(b) if one(&b.1) => { let r = self.eval(&b.0, env, fr)?; let k = self.eval(&b.1[0], env, fr)?; let v = self.eval(&b.2, env, fr)?; self.mark(n); self.put(&r, k, v)?; }
            N::MAsgn(l, v) => return self.exec_multi(n, l, v, env, fr),
            _ => self.eval(n, env, fr)?.discard(),
        }
        Ok(())
    }
    /// `a, b = b, a` without a list in between.
    #[inline(never)] fn exec_multi(&self, n: &Node, l: &[Node], v: &Node, env: E, fr: F) -> Res<()> {
        if let N::Array(r) = &v.k { if r.len() == l.len() && l.len() <= 4 && !l.iter().any(|x| matches!(x.k, N::MLhs(_) | N::Splat(_))) && !r.iter().any(|x| matches!(x.k, N::Splat(_) | N::Kwargs(_) | N::DSplat(_))) {
            let mut t = [Nil, Nil, Nil, Nil]; for (t, x) in t.iter_mut().zip(r) { *t = self.eval(x, env, fr)?; }
            for (t, x) in t.into_iter().zip(l) { self.assign(x, t, env, fr)?; }
            return Ok(());
        } }
        self.eval_more(n, env, fr).map(|_| ())
    }
    /// Reference to a local variable. Only valid until the next evaluation.
    #[inline(always)] pub fn local<'a>(n: &Node, env: E<'a>) -> Option<&'a Value> { match &n.k { N::LVar(0, i) => env.peek(*i as usize), N::LVar(d, i) => env.up(*d).peek(*i as usize), _ => None } }
    #[inline(always)] fn eval_idx(&self, n: &Node, b: &(Node, Node), site: &Site, env: E, fr: F) -> Res { from_raw(self.eval_idx_raw(n, b, site, env, fr)) }
    #[inline(never)] fn eval_idx_raw(&self, n: &Node, b: &(Node, Node), site: &Site, env: E, fr: F) -> Raw { to_raw(self.eval_idx_body(n, b, site, env, fr)) }
    #[inline(always)] fn eval_idx_body(&self, n: &Node, b: &(Node, Node), site: &Site, env: E, fr: F) -> Res {
        if !self.redef.get() {
            // list[1] and hash[key] on a local variable, without touching the reference count
            if let Some(Arr(a)) = Self::local(&b.0, env) { if let Some(i) = self.calc(&b.1, env, &fr.self_) { let a = a.borrow(); let j = if i < 0 { i + a.len() as i64 } else { i }; return Ok(if j < 0 { Nil } else { a.get(j as usize).cloned().unwrap_or(Nil) }); } }
            if let N::Idx(o, _) = &b.0.k { if let Some(v) = self.nested(o, &b.1, env, fr) { return Ok(v); } }
            if let N::LVar(..) = b.0.k {
                let t; let k = match &b.1.k { N::Str(_, v) => v, _ => { t = self.eval(&b.1, env, fr)?; &t } };
                if let Some(Hash(h)) = Self::local(&b.0, env) { if let Some(v) = h.m.borrow().get(k) { return Ok(v.clone()); } }
                let r = self.eval(&b.0, env, fr)?; self.mark(n);
                return self.index(&r, k.clone(), site);
            }
        }
        let r = self.eval(&b.0, env, fr)?; let i = self.eval(&b.1, env, fr)?;
        self.mark(n);
        self.index(&r, i, site)
    }
    /// Calculates an expression that only consists of integers in one go. It has no side effects, so whenever something
    /// else turns up the answer is None and the general way starts from the beginning.
    fn calc(&self, n: &Node, env: E, me: &Value) -> Option<i64> {
        let i = |v: &Value| if let Int(x) = v { Some(*x) } else { None };
        let field = |o: &ObjT, s: Id| o.iv.borrow().iter().find(|x| x.0 == s).and_then(|x| i(&x.1));
        match &n.k {
            N::LVar(..) => Self::peek(n, env), N::Lit(v) => i(v),
            N::Bin(op, b, _) => {
                let (x, y) = (self.calc(&b.0, env, me)?, self.calc(&b.1, env, me)?);
                match op { Op::Add => x.checked_add(y), Op::Sub => x.checked_sub(y), Op::Mul => x.checked_mul(y), Op::Div if y > 0 => Some(x.div_euclid(y)), Op::Mod if y > 0 => Some(x.rem_euclid(y)), Op::And => Some(x & y), Op::Or => Some(x | y), Op::Xor => Some(x ^ y), _ => None }
            }
            N::IVar(s) => if let Obj(o) = me { field(o, *s) } else { None },
            N::Idx(b, _) if !self.redef.get() => { let Some(Arr(a)) = Self::local(&b.0, env) else { return None }; let j = self.calc(&b.1, env, me)?; let a = a.borrow(); i(a.get((if j < 0 { j + a.len() as i64 } else { j }) as usize)?) }
            N::Call(c) if c.simple && c.args.is_empty() && matches!(c.blk, BlockArg::None) => {
                if let (Some(r), s::abs) = (&c.recv, c.name.0) { let x = self.calc(r, env, me)?; return if self.core_only(&Int(x), c.name, &c.site) { x.checked_abs() } else { None }; }
                if let (Some(r), s::size | s::length | s::count) = (&c.recv, c.name.0) { if let Some(l @ Arr(a)) = Self::local(r, env) { return if self.core_only(l, c.name, &c.site) { Some(a.borrow().len() as i64) } else { None }; } }
                self.calc_call(c, 1, env, me)
            }
            N::Call(c) if c.simple => self.calc_call(c, 1, env, me),
            N::MinMax(max, b, site) => { let (x, y) = (self.calc(&b.0, env, me)?, self.calc(&b.1, env, me)?); if self.core_only(&self.empty, Sym2(if *max { s::max } else { s::min }), site) { Some(if *max { x.max(y) } else { x.min(y) }) } else { None } }
            N::If(b) => if self.check(&b.0, env, me)? { self.calc(&b.1, env, me) } else { self.calc(&b.2, env, me) },
            N::OrAsgn(b) => if let (N::IAsgn(s, _), Obj(o)) = (&b.0.k, me) { field(o, *s) } else { None },
            _ => None,
        }
    }
    /// Like `calc` for a condition.
    fn check(&self, n: &Node, env: E, me: &Value) -> Option<bool> {
        Some(match &n.k {
            N::Bin(op, b, _) => { let (x, y) = (self.calc(&b.0, env, me)?, self.calc(&b.1, env, me)?); match op { Op::Lt => x < y, Op::Gt => x > y, Op::Le => x <= y, Op::Ge => x >= y, Op::Eq => x == y, Op::Ne => x != y, _ => return None } }
            N::And(b) => self.check(&b.0, env, me)? && self.check(&b.1, env, me)?, N::Or(b) => self.check(&b.0, env, me)? || self.check(&b.1, env, me)?,
            N::Not(e) => !self.check(e, env, me)?, N::True => true, N::False => false,
            N::Call(c) if c.simple => self.calc_call(c, 2, env, me)? != 0,
            _ => return None,
        })
    }
    /// An attribute, a coordinate or a script method that only calculates. `kind` is the wanted result as in `Code::pure`.
    fn calc_call(&self, c: &Call, kind: u8, env: E, me: &Value) -> Option<i64> {
        if !matches!(c.blk, BlockArg::None) { return None; }
        let v = match &c.recv { None => me, Some(Node { k: N::SelfV, .. }) => me, Some(r) => Self::local(r, env)? };
        if let (Vec2(p), true, 1) = (v, c.args.is_empty(), kind) { let x = match c.name.0 { s::x => p.x.get(), s::y => p.y.get(), _ => return None }; return match x { Num::I(x) if self.core_only(v, c.name, &c.site) => Some(x), _ => None }; }
        if c.site.key.get() != (self.key_of(v), self.ver.get()) { self.find_site(v, c.name, &c.site); }
        let field = |s: Id| if let (Obj(o), true, 1) = (v, c.args.is_empty(), kind) { let l = o.iv.borrow(); let p = l.iter().position(|x| x.0 == s)?; c.site.field.set((s.0, p as u32)); if let Int(i) = l[p].1 { Some(i) } else { None } } else { None };
        let m = match &*c.site.m.borrow() {
            Some(m) => match &m.body { MBody::Get(s) => return field(*s), MBody::Code(code) if code.pure == kind => m.clone(), _ => return None },
            None => return if let Obj(o) = v { if o.class.has_field(c.name) { field(c.name) } else { None } } else { None },
        };
        if let MBody::Code(code) = &m.body { self.calc_method(&m, code, c, v, env, me) } else { None }
    }
    fn calc_method(&self, m: &Method, code: &Code, c: &Call, v: &Value, env: E, me: &Value) -> Option<i64> {
        let l = code.params.slots.as_ref()?; if l.len() != c.args.len() || l.len() > 4 || self.depth.get() > 100_000 { return None; }
        // machine code is faster, the caller takes the normal way to it
        if code.jit[0].ready() { return None; } if code.jit[0].soon(self) { code.jit[0].get(self, &code.body, crate::jit::Kind::Method, false, v); return None; }
        Self::see(m, v);
        let mut a = [0; 4]; for (x, n) in a.iter_mut().zip(&c.args) { *x = self.calc(n, env, me)?; }
        let new = Self::vars(m, code); for (i, x) in l.iter().zip(a) { new.set(*i as usize, Int(x)); }
        self.depth.set(self.depth.get() + 1);
        let r = if code.pure == 2 { self.check(&code.body, &new, v).map(|x| x as i64) } else { self.calc(&code.body, &new, v) };
        self.depth.set(self.depth.get() - 1);
        Self::keep(m, new); r
    }
    /// Both sides of an operator with `calc`. Places where that does not work are not tried again and again.
    #[inline] fn ints(&self, b: &(Node, Node), site: &Site, env: E, fr: F) -> Option<(i64, i64)> {
        if site.miss.get() > 60 { return None; }
        let r = self.calc(&b.0, env, &fr.self_).and_then(|x| Some((x, self.calc(&b.1, env, &fr.self_)?)));
        site.miss.set(if r.is_none() { site.miss.get() + 1 } else { 0 });
        r
    }
    /// `list[i] += n` for integers, changes the entry in place. False if the general way is needed.
    #[inline(never)] fn op_entry(&self, t: &(Node, Vec<Node>, Node), op: Id, v: &Node, env: E, fr: F) -> bool {
        if self.redef.get() || !one(&t.1) { return false; }
        let kind = match op.0 { s::op_add => Op::Add, s::op_sub => Op::Sub, s::op_mul => Op::Mul, s::op_mod => Op::Mod, s::op_xor => Op::Xor, _ => return false };
        let Some(Arr(a)) = Self::local(&t.0, env) else { return false };
        let (Some(i), Some(y)) = (self.calc(&t.1[0], env, &fr.self_), self.calc(v, env, &fr.self_)) else { return false };
        let mut a = a.borrow_mut(); let i = if i < 0 { i + a.len() as i64 } else { i }; let Some(x) = a.get_mut(i as usize) else { return false };
        let new = if let Int(x) = x { Self::int_op(kind, *x, y) } else { None }; if let Some(n) = new { *x = n; true } else { false }
    }
    /// `map[y][x]` for a local variable without touching the entry in between. None if the general way is needed.
    #[inline] fn nested(&self, o: &(Node, Node), last: &Node, env: E, fr: F) -> Option<Value> {
        let at = |n: i64, len: usize| (if n < 0 { n + len as i64 } else { n }) as usize;
        let key = |n: &'_ Node| -> Option<*const Value> { match &n.k { N::Lit(v) | N::Str(_, v) => Some(v as *const _), _ => Self::local(n, env).map(|v| v as *const _) } };
        let then = |v: &Value| match v {
            Arr(l) => { let j = self.calc(last, env, &fr.self_)?; let l = l.borrow(); Some(l.get(at(j, l.len())).cloned().unwrap_or(Nil)) }
            // nothing runs in between, so the key stays where it is
            Hash(h) => h.m.borrow().get(unsafe { &*key(last)? }).cloned(),
            _ => None,
        };
        match Self::local(&o.0, env)? {
            Arr(a) => { let i = self.calc(&o.1, env, &fr.self_)?; let a = a.borrow(); then(a.get(at(i, a.len()))?) }
            Hash(h) => then(h.m.borrow().get(unsafe { &*key(&o.1)? })?),
            _ => None,
        }
    }
    /// Integer value of a local variable or literal without cloning.
    #[inline(always)] fn peek(n: &Node, env: E) -> Option<i64> {
        match &n.k { N::Lit(Int(i)) => Some(*i), N::LVar(0, i) => if let Some(Int(x)) = env.peek(*i as usize) { Some(*x) } else { None }, N::LVar(d, i) => if let Some(Int(x)) = env.up(*d).peek(*i as usize) { Some(*x) } else { None }, _ => None }
    }
    #[inline(always)] pub fn int_op(op: Op, x: i64, y: i64) -> Option<Value> {
        match op {
            Op::Add => x.checked_add(y).map(Int), Op::Sub => x.checked_sub(y).map(Int), Op::Mul => x.checked_mul(y).map(Int),
            Op::Lt => Some(Bool(x < y)), Op::Gt => Some(Bool(x > y)), Op::Le => Some(Bool(x <= y)), Op::Ge => Some(Bool(x >= y)), Op::Eq => Some(Bool(x == y)), Op::Ne => Some(Bool(x != y)),
            Op::Div if y > 0 => Some(Int(x.div_euclid(y))), Op::Mod if y > 0 => Some(Int(x.rem_euclid(y))),
            Op::And => Some(Int(x & y)), Op::Or => Some(Int(x | y)), Op::Xor => Some(Int(x ^ y)), Op::Shr if (0..64).contains(&y) => Some(Int(x >> y)), Op::Shl if (0..63).contains(&y) && (x << y) >> y == x => Some(Int(x << y)), _ => None,
        }
    }
    /// Evaluates a condition.
    #[inline] fn test(&self, n: &Node, env: E, fr: F) -> Res<bool> {
        match &n.k {
            N::Bin(op, b, site) if matches!(op, Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne) => {
                let c = |x: i64, y: i64| match op { Op::Lt => x < y, Op::Gt => x > y, Op::Le => x <= y, Op::Ge => x >= y, Op::Eq => x == y, _ => x != y };
                if let (Some(x), Some(y)) = (Self::peek(&b.0, env), Self::peek(&b.1, env)) { return Ok(c(x, y)); }
                return Ok(self.eval_bin(n, *op, b, site, env, fr)?.truthy());
            }
            N::Not(e) => return Ok(!self.test(e, env, fr)?),
            N::And(b) => return Ok(self.test(&b.0, env, fr)? && self.test(&b.1, env, fr)?),
            N::Or(b) => return Ok(self.test(&b.0, env, fr)? || self.test(&b.1, env, fr)?),
            _ => {}
        }
        Ok(self.eval(n, env, fr)?.truthy())
    }
    #[inline(always)] fn eval_minmax(&self, n: &Node, max: bool, b: &(Node, Node), site: &Site, env: E, fr: F) -> Res { from_raw(self.eval_minmax_raw(n, max, b, site, env, fr)) }
    #[inline(never)] fn eval_minmax_raw(&self, n: &Node, max: bool, b: &(Node, Node), site: &Site, env: E, fr: F) -> Raw { to_raw(self.eval_minmax_body(n, max, b, site, env, fr)) }
    #[inline(always)] fn eval_minmax_body(&self, n: &Node, max: bool, b: &(Node, Node), site: &Site, env: E, fr: F) -> Res {
        let name = Sym2(if max { s::max } else { s::min });
        if let Some(m) = self.find_site(&self.empty, name, site) { let l = Value::arr(vec![self.eval(&b.0, env, fr)?, self.eval(&b.1, env, fr)?]); return self.invoke(&m, &l, &[], None); }
        if let (Some(x), Some(y)) = (Self::peek(&b.0, env), Self::peek(&b.1, env)) { return Ok(Int(if max { x.max(y) } else { x.min(y) })); }
        let (x, y) = (self.eval(&b.0, env, fr)?, self.eval(&b.1, env, fr)?);
        if let (Int(x), Int(y)) = (&x, &y) { return Ok(Int(if max { *x.max(y) } else { *x.min(y) })); }
        self.mark(n);
        let o = self.cmp(&y, &x)?; Ok(if if max { o.is_gt() } else { o.is_lt() } { y } else { x })
    }
    /// The same for values that are ready.
    pub fn minmax(&self, n: &Node, max: bool, x: Value, y: Value, site: &Site) -> Res {
        let name = Sym2(if max { s::max } else { s::min });
        if let Some(m) = self.find_site(&self.empty, name, site) { return self.invoke(&m, &Value::arr(vec![x, y]), &[], None); }
        if let (Int(x), Int(y)) = (&x, &y) { return Ok(Int(if max { *x.max(y) } else { *x.min(y) })); }
        self.mark(n); let o = self.cmp(&y, &x)?; Ok(if if max { o.is_gt() } else { o.is_lt() } { y } else { x })
    }
    /// `x op= value` for a local variable.
    #[inline] fn op_local(&self, n: &Node, d: u16, i: u16, op: Id, v: &Node, env: E, fr: F) -> Res<Option<Value>> {
        let kind = match op.0 { s::op_add => Op::Add, s::op_sub => Op::Sub, s::op_mul => Op::Mul, s::op_mod => Op::Mod, s::op_div => Op::Div, s::op_xor => Op::Xor, s::op_and => Op::And, s::op_or => Op::Or, s::op_shl => Op::Shl, s::op_shr => Op::Shr, _ => return Ok(None) };
        let e = env.up(d); let i = i as usize;
        let old = e.get(i); let r = self.eval(v, env, fr)?;
        let new = match (&old, &r) { (Int(x), Int(y)) => Self::int_op(kind, *x, *y), _ => None };
        let new = match new { Some(v) => v, None => { self.mark(n); self.bin(kind, old, r, &Site::default())? } };
        e.set(i, new.clone()); Ok(Some(new))
    }
    #[inline(always)] fn eval_bin(&self, n: &Node, op: Op, b: &(Node, Node), site: &Site, env: E, fr: F) -> Res { from_raw(self.eval_bin_raw(n, op, b, site, env, fr)) }
    #[inline(never)] fn eval_bin_raw(&self, n: &Node, op: Op, b: &(Node, Node), site: &Site, env: E, fr: F) -> Raw { to_raw(self.eval_bin_body(n, op, b, site, env, fr)) }
    #[inline(always)] fn eval_bin_body(&self, n: &Node, op: Op, b: &(Node, Node), site: &Site, env: E, fr: F) -> Res {
        if let Some((x, y)) = self.ints(b, site, env, fr) { if let Some(v) = Self::int_op(op, x, y) { return Ok(v); } }
        if let (N::Str(_, v), Op::Eq | Op::Ne, false) = (&b.1.k, op, self.redef.get()) {
            let hit = |l: &Value| -> Option<bool> { match l { Obj(_) | Z3(_) => None, l => Some((l == v) == (op == Op::Eq)) } };
            if let Some(l) = Self::local(&b.0, env) { if let Some(h) = hit(l) { return Ok(Bool(h)); } }
            let l = self.eval(&b.0, env, fr)?; if let Some(h) = hit(&l) { return Ok(Bool(h)); }
            self.mark(n);
            return self.bin(op, l, Value::frozen(&v.to_text()), site);
        }
        let l = self.eval(&b.0, env, fr)?; let r = self.eval(&b.1, env, fr)?;
        if let (Int(x), Int(y)) = (&l, &r) { if let Some(v) = Self::int_op(op, *x, *y) { return Ok(v); } }
        self.mark(n);
        self.bin(op, l, r, site)
    }
    #[inline(always)] fn eval_more(&self, n: &Node, env: E, fr: F) -> Res { from_raw(self.eval_more_raw(n, env, fr)) }
    #[inline(never)] fn eval_more_raw(&self, n: &Node, env: E, fr: F) -> Raw { to_raw(self.eval_more_body(n, env, fr)) }
    #[inline(always)] fn eval_more_body(&self, n: &Node, env: E, fr: F) -> Res {
        match &n.k {
            N::Placeholder => Ok(Nil), N::SelfV => Ok(fr.self_.clone()),
            N::Str(x, _) => Ok(Value::str(x)),
            N::LAsgn(d, i, v) => { let v = self.eval(v, env, fr)?; let mut e = env; for _ in 0..*d { e = e.parent.as_ref().unwrap(); } e.set(*i as usize, v.clone()); Ok(v) }
            N::IAsgn(s, v) => { let v = self.eval(v, env, fr)?; self.iv_set(&fr.self_, *s, v.clone())?; Ok(v) }
            N::GVar(x) => { let nm = x.str(); if &*nm == "~" { return Ok(self.last.borrow().clone()); } if &*nm == "0" { return Ok(Value::str(&self.script.to_string_lossy())); } Ok(self.globals.borrow().get(x).cloned().unwrap_or(Nil)) }
            N::CVar(s) => match self.cvar(*s, fr) { Some(v) => Ok(v), None => self.err("NameError", format!("uninitialized class variable @@{}", s.str())) },
            N::GAsgn(_, v) | N::CVAsgn(_, v) | N::CAsgn(_, v) => { let v = self.eval(v, env, fr)?; self.assign(n, v.clone(), env, fr)?; Ok(v) }
            N::Nth(i) => Ok(match &*self.last.borrow() { Match(m) => m.g(*i), _ => Nil }),
            N::Const(sc, name, ver, cell) => {
                if let Some(sc) = sc {
                    let r = self.eval(sc, env, fr)?;
                    if let Class(c) = &r { let mut x = Some(c.clone()); while let Some(y) = x { if let Some(v) = y.consts.borrow().get(name) { return Ok(v.clone()); } x = y.sup.clone(); } return self.err("NameError", format!("uninitialized constant {}::{}", c.name.str(), name.str())); }
                    return self.err("TypeError", "not a class or module");
                }
                if ver.get() == self.ver.get() { return Ok(cell.borrow().clone()); }
                self.mark(n);
                match self.const_get(&fr.cref, *name) { Some(v) => { ver.set(self.ver.get()); *cell.borrow_mut() = v.clone(); Ok(v) } None => self.unknown("NameError", format!("uninitialized constant {}", name.str()), *name, &Nil) }
            }
            N::DStr(p) => { let mut o = String::with_capacity(24); for x in p { match &x.k { N::Str(t, _) => o.push_str(t), _ => { let v = self.eval(x, env, fr)?; self.to_s_into(&v, &mut o)?; } } } Ok(Value::string(o)) }
            N::DSym(p) => { let mut o = String::new(); for x in p { let v = self.eval(x, env, fr)?; self.to_s_into(&v, &mut o)?; } Ok(Value::sym(&o)) }
            N::Regex(p, f, cache) => {
                if let Some(v) = &*cache.borrow() { return Ok(v.clone()); }
                let mut o = String::new(); let mut fixed = true;
                for x in p { match &x.k { N::Str(t, _) => o.push_str(t), _ => { fixed = false; match self.eval(x, env, fr)? { Regex(r) => { o += "(?:"; o += &r.src; o.push(')'); } v => self.to_s_into(&v, &mut o)? } } } }
                self.mark(n);
                let v = self.regex(&o, f)?;
                if fixed { *cache.borrow_mut() = Some(v.clone()); }
                Ok(v)
            }
            N::Array(l) => Ok(Value::arr(self.args(l, env, fr)?)),
            N::Hash(p) | N::Kwargs(p) => Ok(Value::hash(self.hash(p, env, fr)?)),
            N::Splat(e) => { let v = self.eval(e, env, fr)?; Ok(Value::arr(self.to_vec(&v)?)) }
            N::DSplat(e) => self.eval(e, env, fr),
            N::Range(a, b, x) => { let a = self.opt(a, env, fr)?; let b = self.opt(b, env, fr)?; Ok(Range(Rc::new((a, b, *x)))) }
            N::MAsgn(l, v) => { let v = self.eval(v, env, fr)?; self.destructure(l, v.clone(), env, fr)?; Ok(v) }
            N::MLhs(_) => Ok(Nil),
            N::AttrAsgn(b, name, safe) => { let r = self.eval(&b.0, env, fr)?; if *safe && matches!(r, Nil) { return Ok(Nil); } let v = self.eval(&b.1, env, fr)?; self.mark(n); self.attr_set(&r, b, *name, v.clone())?; Ok(v) }
            N::IdxAsgn(b) if one(&b.1) => { let r = self.eval(&b.0, env, fr)?; let k = self.eval(&b.1[0], env, fr)?; let v = self.eval(&b.2, env, fr)?; self.mark(n); self.put(&r, k, v.clone())?; Ok(v) }
            N::IdxAsgn(b) => { let r = self.eval(&b.0, env, fr)?; let mut a = self.args(&b.1, env, fr)?; let v = self.eval(&b.2, env, fr)?; a.push(v.clone()); self.mark(n); self.idx_set(&r, a)?; Ok(v) }
            N::OpAsgn(b, op) => {
                let kind = match op.0 { s::op_add => Some(Op::Add), s::op_sub => Some(Op::Sub), s::op_mul => Some(Op::Mul), s::op_div => Some(Op::Div), s::op_mod => Some(Op::Mod), s::op_shl => Some(Op::Shl), s::op_shr => Some(Op::Shr), s::op_and => Some(Op::And), s::op_or => Some(Op::Or), s::op_xor => Some(Op::Xor), _ => None };
                self.op_asgn(&b.0, env, fr, &mut |cur| {
                    let r = self.eval(&b.1, env, fr)?;
                    if let (Int(x), Int(y), Some(Op::Add)) = (&cur, &r, kind) { if let Some(z) = x.checked_add(*y) { return Ok(Some(Int(z))); } }
                    self.mark(n);
                    Ok(Some(match kind { Some(o) => self.bin(o, cur, r, &Site::default())?, None => self.send(&cur, *op, &[r], None)? }))
                })
            }
            N::OrAsgn(b) if matches!(&b.0.k, N::IAsgn(s, _) if self.iv_get(&fr.self_, *s).truthy()) => { let N::IAsgn(s, _) = &b.0.k else { unreachable!() }; Ok(self.iv_get(&fr.self_, *s)) }
            N::OrAsgn(b) => self.op_asgn(&b.0, env, fr, &mut |cur| if cur.truthy() { Ok(None) } else { self.eval(&b.1, env, fr).map(Some) }),
            N::AndAsgn(b) => self.op_asgn(&b.0, env, fr, &mut |cur| if !cur.truthy() { Ok(None) } else { self.eval(&b.1, env, fr).map(Some) }),
            N::While { cond, body, neg, post, fast, jit } => {
                let mut first = *post;
                let mut tries = if first || self.redef.get() { 0 } else { 2 };
                loop {
                    // variables may get their first value in the first round, so try twice
                    if tries > 0 { tries -= 1; if let Some(l) = fast.get_or_init(|| crate::intloop::IntLoop::compile(cond, body, *neg)) { self.mark(n); match self.run_int_loop(l, env)? { Some(true) => return Ok(Nil), Some(false) => {} None => tries = 0 } } else { tries = 0; } }
                    if !*post { if let Some(f) = jit.get(self, n, crate::jit::Kind::Loop, false, &fr.self_) { return crate::jit::res(f(self, env, fr)); } }
                    if !first && self.test(cond, env, fr)? == *neg { return Ok(Nil); }
                    first = false;
                    // the rest of a long loop runs as machine code, it starts with the condition
                    if let Err(e) = self.exec(body, env, fr) { match *e { Ctrl::LoopNext => {} Ctrl::LoopBreak(v) => return Ok(v), x => return Err(Box::new(x)) } }
                }
            }
            N::Case(subj, whens, els) => {
                let sv = match subj { Some(s) => Some(self.eval(s, env, fr)?), None => None };
                for (cs, body) in whens {
                    for c in cs {
                        let hit = match (&c.k, &sv) {
                            (N::Splat(e), Some(v)) => { let l = self.eval(e, env, fr)?; let mut h = false; for x in self.to_vec(&l)? { if self.case_eq(&x, v)? { h = true; break; } } h }
                            (N::Str(_, x), Some(v)) if !self.redef.get() => x == v,
                            (_, Some(v)) => { let x = self.eval(c, env, fr)?; self.case_eq(&x, v)? }
                            (_, None) => self.eval(c, env, fr)?.truthy(),
                        };
                        if hit { return self.eval(body, env, fr); }
                    }
                }
                self.eval(els, env, fr)
            }
            N::Break(v, lp) => { let v = self.opt(v, env, fr)?; Err(Box::new(if *lp { Ctrl::LoopBreak(v) } else { Ctrl::Break(0, v) })) }
            N::Next(v, lp) => { let v = self.opt(v, env, fr)?; Err(Box::new(if *lp { Ctrl::LoopNext } else { Ctrl::Next(v) })) }
            N::Return(v) => { let v = self.opt(v, env, fr)?; Err(Box::new(Ctrl::Return(fr.id, v))) }
            N::Redo => Err(Box::new(Ctrl::Redo)), N::Retry => Err(Box::new(Ctrl::Retry)),
            N::Yield(a) => {
                let a = self.args(a, env, fr)?;
                match &fr.block { Some(b) => { let b = b.clone(); self.call(&b, &a) } None => { self.mark(n); self.err("LocalJumpError", "no block given (yield)") } }
            }
            N::Super(a, b) => {
                let args = match a { Some(a) => self.args(a, env, fr)?, None => fr.args.clone() };
                let b = self.block(b, env, fr)?.or_else(|| fr.block.clone());
                let Some(m) = &fr.meth else { return self.err("StandardError", "super called outside of method") };
                self.mark(n);
                match self.chain(&fr.self_, self.class_of(&fr.self_), m.name, Some(m.owner)) { Some(m) => self.invoke(&m, &fr.self_, &args, b.as_ref()), None => self.core_call(&fr.self_, m.name, &args, b.as_ref()) }
            }
            N::Defined(e) => Ok(match &e.k { N::Call(c) if c.recv.is_none() => if self.find(&fr.self_, c.name).is_some() { Value::str("method") } else { Nil }, N::IVar(s) => if matches!(self.iv_get(&fr.self_, *s), Nil) { Nil } else { Value::str("instance-variable") }, N::Const(..) => if self.eval(e, env, fr).is_ok() { Value::str("constant") } else { Nil }, _ => Value::str("expression") }),
            N::Lambda(c) => { let p = self.mk_proc(c, env, fr); Ok(Proc(self.to_lambda(&p))) }
            N::Begin { body, rescues, els, ens } => {
                let r = loop {
                    let r = self.eval(body, env, fr);
                    let r = match r { Ok(v) => match els { Some(e) => self.eval(e, env, fr), None => Ok(v) }, x => x };
                    let ex = match r { Err(e) => match *e { Ctrl::Raise(ex) => ex, x => break Err(Box::new(x)) }, r => break r };
                    let mut out = None;
                    for (cls, var, b) in rescues {
                        let mut hit = cls.is_empty() && matches!(&ex, Obj(o) if o.class.is_a(k::EXC as u32 + 1));
                        for c in cls { let c = self.eval(c, env, fr)?; for c in if let Arr(a) = &c { a.borrow().to_vec() } else { vec![c] } { if self.case_eq(&c, &ex)? { hit = true; } } }
                        if hit { if let Some(v) = var { self.assign(v, ex.clone(), env, fr)?; } self.globals.borrow_mut().insert(intern("!"), ex.clone()); out = Some(self.eval(b, env, fr)); break; }
                    }
                    match out { Some(Err(e)) if matches!(*e, Ctrl::Retry) => continue, Some(x) => break x, None => break Err(Box::new(Ctrl::Raise(ex))) }
                };
                if let Some(e) = ens { self.eval(e, env, fr)?; }
                r
            }
            N::Def(single, name, c) => {
                let mk = |o: &Rc<ClassT>| Rc::new(Method { name: *name, body: MBody::Code(c.clone()), owner: o.id, cref: if o.id == 0 { fr.cref.clone() } else { o.clone() }, frame: Default::default(), env: Default::default(), seen: Default::default() });
                if *single || !fr.public_def {
                    let Class(o) = &fr.self_ else { return self.err("TypeError", "singleton methods are only supported on classes") };
                    o.smethods.borrow_mut().insert(*name, mk(o));
                } else {
                    let o = &fr.cref;
                    // only types whose operators have a short way, not classes like Time that are written in rusby
                    if (o.id as usize) <= k::STRUCT && !name.str().starts_with(|c: char| c.is_alphabetic() || c == '_') { self.redef.set(true); }
                    o.methods.borrow_mut().insert(*name, mk(o));
                    if o.id == k::VEC as u32 && (name.0 == s::x || name.0 == s::y) { self.redef.set(true); }
                }
                self.bump();
                Ok(Sym(*name))
            }
            N::Class(name, sup, body, module) => {
                let sup = match sup { Some(s) => match self.eval(s, env, fr)? { Class(c) => Some(c), _ => return self.err("TypeError", "superclass must be a class") }, None => None };
                let old = fr.cref.consts.borrow().get(name).cloned();
                let cls = match old { Some(Class(c)) => c, _ => {
                    let sup = if *module { None } else { Some(sup.unwrap_or_else(|| self.core[0].clone())) };
                    let c = new_class(self.id(), *name, sup, *module, Some(fr.cref.clone()));
                    fr.cref.consts.borrow_mut().insert(*name, Class(c.clone())); self.bump(); c
                } };
                self.class_body(&cls, body, true)
            }
            N::SClass(body) => { let Class(c) = &fr.self_ else { return self.err("TypeError", "class << self is only supported in classes") }; self.class_body(c, body, false) }
            N::Eval(t, vars) => {
                let t = self.eval(t, env, fr)?; let Str(t) = &t else { return self.err("TypeError", "eval needs a text") }; let t = t.s.borrow().string();
                self.run_eval(&t, &fr.self_, &fr.cref, vars, Some(env), true)
            }
            N::Test(b, src) => self.run_test(&b.0, &b.1, src, env, fr),
            _ => unreachable!("handled in eval"),
        }
    }
    fn class_body(&self, c: &Rc<ClassT>, body: &Rc<Code>, public_def: bool) -> Res {
        let fr = Rc::new(Frame { self_: Class(c.clone()), cref: c.clone(), block: None, id: self.id(), meth: None, args: vec![], public_def });
        self.eval(&body.body, &Env::new(body.nslots, None), &fr)
    }
    fn run_test(&self, l: &Node, r: &Node, src: &str, env: E, fr: F) -> Res {
        // a file that is only used by another one does not run its tests
        if *self.cur_file.borrow() != self.script { return Ok(Nil); }
        let want = self.eval(r, env, fr)?;
        let t = std::time::Instant::now();
        let got = self.eval(l, env, fr)?;
        let d = t.elapsed().as_secs_f64();
        let ok = self.eq(&got, &want)?;
        self.write(&format!("{:<5} {src}   {d:.3}s\n", if ok { "ok" } else { "FAIL" }));
        self.tests.set(self.tests.get() + 1);
        if ok { let _ = self.out.borrow_mut().flush(); return Ok(Nil); }
        let (w, g) = (self.inspect(&want)?, self.inspect(&got)?);
        self.write(&format!("      expected: {w}\n      got:      {g}\n"));
        Err(Box::new(Ctrl::Stop))
    }
    #[inline(always)] pub fn mark(&self, n: &Node) { if n.line < SYSTEM { self.line.set(n.line); self.exact.set(true); } }
    /// Remembers the innermost script line of a fresh error.
    #[inline] pub fn mark_err(&self, n: &Node, r: &Res) { if let Err(Some(Obj(o))) = r.as_ref().map_err(|e| if let Ctrl::Raise(o) = &**e { Some(o) } else { None }) { if n.line < SYSTEM { if !matches!(o.get(Sym2(s::located)), Bool(true)) { o.set(intern("line"), Int(n.line as i64)); o.set(Sym2(s::located), Bool(true)); } self.trace(o, Int(n.line as i64)); } } }
    /// Adds a step to the way of an error: the line of a call or the name of a method that was left.
    fn trace(&self, o: &ObjT, v: Value) { match o.get(intern("trace")) { Arr(l) => { let mut l = l.borrow_mut(); if l.len() < 5000 && !(matches!(v, Int(_)) && matches!(l.last(), Some(Int(_)))) { l.push(v); } } _ => o.set(intern("trace"), Value::arr(vec![v])) } }

    pub fn case_eq(&self, pat: &Value, v: &Value) -> Res<bool> {
        Ok(match pat {
            Class(c) => { let k = self.class_of(v); if k.id == c.id || k.is_a(c.id) { true } else { let mut l = vec![]; self.mro(k, &mut l); l.iter().any(|x| x.id == c.id) } }
            Range(_) => self.send(pat, Sym2(s::include_q), std::slice::from_ref(v), None)?.truthy(),
            Regex(r) => match v { Str(t) => self.do_match(r, &t.s.borrow())?.truthy(), Sym(t) => r.is_match(&t.str()), _ => false },
            Proc(p) => self.call1(p, v.clone())?.truthy(),
            _ => self.eq(pat, v)?,
        })
    }
    pub fn regex(&self, src: &str, f: &str) -> Res { match RegexT::new(src, f) { Ok(r) => Ok(Value::Regex(Rc::new(r))), Err(e) => self.err("StandardError", e) } }
    pub fn do_match(&self, r: &Rc<RegexT>, t: &str) -> Res {
        let m = match r.at(t, 0) { Some(c) => Match(Rc::new(MatchObj { re: r.clone(), s: t.into(), c })), None => Nil };
        *self.last.borrow_mut() = m.clone();
        Ok(m)
    }
    /// Runs source text (file, prelude or `eval`).
    /// `name` is the file, or None for the prelude and `eval`.
    pub fn run(&self, src: &str, name: Option<&str>, me: &Value, cref: &Rc<ClassT>) -> Res {
        let hi = match name { Some(n) => { let mut l = self.sources.borrow_mut(); l.push((n.into(), src.into())); (l.len() as u32 - 1) << FILE_SHIFT } None => SYSTEM };
        let c = match crate::parser::parse(src, hi) {
            Ok(p) => { if name.is_some() { self.names.borrow_mut().extend(p.names); } p.code }
            Err(e) => { let x = self.exc("SyntaxError", crate::errors::syntax(name.unwrap_or("eval"), src, &e)); if let Obj(o) = &x { o.set(intern("rendered"), Bool(name.is_some())); } return Err(Box::new(Ctrl::Raise(x))); }
        };
        let fr = Rc::new(Frame { self_: me.clone(), cref: cref.clone(), block: None, id: self.id(), meth: None, args: vec![], public_def: true });
        end_return(self.eval(&c.body, &Env::new(c.nslots, None), &fr), fr.id)
    }
    /// Runs text that sees the variables around it. Without `public_def` methods belong to the receiver itself.
    pub fn run_eval(&self, src: &str, me: &Value, cref: &Rc<ClassT>, vars: &[(String, u16, u16)], env: Option<&Rc<Env>>, public_def: bool) -> Res {
        let key = (vars.as_ptr() as usize, src.to_string());
        let known = self.evals.borrow().get(&key).cloned();
        let c = match known { Some(c) => c, None => match crate::parser::parse_with(src, SYSTEM, vars) {
            Ok(p) => { let c = Rc::new(p.code); let mut l = self.evals.borrow_mut(); if l.len() > 10_000 { l.clear(); } l.insert(key, c.clone()); c }
            Err(e) => return self.err("SyntaxError", crate::errors::syntax("eval", src, &e)),
        } };
        let new = Env::new(c.nslots, None);
        let find = |d: u16| { let mut e = env.unwrap(); for _ in 0..d { e = e.parent.as_ref().unwrap(); } e };
        for (n, (_, d, i)) in vars.iter().enumerate() { new.set(n, find(*d).get(*i as usize)); }
        let fr = Rc::new(Frame { self_: me.clone(), cref: cref.clone(), block: None, id: self.id(), meth: None, args: vec![], public_def });
        let r = end_return(self.eval(&c.body, &new, &fr), fr.id);
        for (n, (_, d, i)) in vars.iter().enumerate() { find(*d).set(*i as usize, new.get(n)); }
        r
    }
    pub fn make_class(&self, name: Id, sup: Rc<ClassT>) -> Rc<ClassT> { new_class(self.id(), name, Some(sup), false, None) }
}
/// Sum of a list that only has plain integers.
/// Sum of a list that only holds integers. Small numbers need no overflow check, then the compiler can use wide instructions.
pub fn int_sum(l: &[Value]) -> Option<i64> {
    if let Some(t) = crate::value::quick_sum(l) { return Some(t); }
    let mut t = 0i64; for x in l { let Int(x) = x else { return None }; t = t.checked_add(*x)?; } Some(t)
}
#[allow(non_snake_case)] #[inline(always)] pub fn Sym2(i: u32) -> Id { crate::value::Id(i) }
