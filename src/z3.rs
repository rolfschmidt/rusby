//! Z3 binding for `Z3::Solver` and `Z3::Optimize`. The system library is loaded on first use, so it stays optional.
use crate::interp::Interp;
use crate::regex::dl;
use crate::value::{Value::*, *};
use std::cell::OnceCell;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::rc::Rc;

type P = *mut c_void;
#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Expr, Solver, Optimize, Model }
/// Expressions live as long as the shared context, solvers and models are never freed. Scripts are short.
pub struct Z3T { pub kind: Kind, p: P }

struct Api {
    c: P, int: P, real: P, boolean: P,
    symbol: unsafe extern "C" fn(P, *const c_char) -> P, constant: unsafe extern "C" fn(P, P, P) -> P, numeral: unsafe extern "C" fn(P, *const c_char, P) -> P,
    sort: unsafe extern "C" fn(P, P) -> P, to_real: unsafe extern "C" fn(P, P) -> P, tru: unsafe extern "C" fn(P) -> P, fals: unsafe extern "C" fn(P) -> P,
    add: Many, sub: Many, mul: Many, and: Many, or: Many, distinct: Many, div: Two, modulo: Two, power: Two, lt: Two, le: Two, gt: Two, ge: Two, eq: Two,
    not: One, neg: One, ite: unsafe extern "C" fn(P, P, P, P) -> P,
    is_num: unsafe extern "C" fn(P, P) -> bool, num_str: unsafe extern "C" fn(P, P) -> *const c_char, ast_str: unsafe extern "C" fn(P, P) -> *const c_char, simplify: One,
    solver: Lib, optimize: Lib, minimize: Two32, maximize: Two32,
    model_ref: unsafe extern "C" fn(P, P), model_eval: unsafe extern "C" fn(P, P, P, bool, *mut P) -> bool,
    err: unsafe extern "C" fn(P) -> c_int, err_msg: unsafe extern "C" fn(P, c_int) -> *const c_char,
}
type One = unsafe extern "C" fn(P, P) -> P;
type Two = unsafe extern "C" fn(P, P, P) -> P;
type Two32 = unsafe extern "C" fn(P, P, P) -> c_uint;
type Many = unsafe extern "C" fn(P, c_uint, *const P) -> P;
struct Lib { new: unsafe extern "C" fn(P) -> P, inc: unsafe extern "C" fn(P, P), assert: unsafe extern "C" fn(P, P, P), model: One, push: unsafe extern "C" fn(P, P) }

thread_local! { static API: OnceCell<Option<&'static Api>> = const { OnceCell::new() }; static LIB: OnceCell<usize> = const { OnceCell::new() }; }

unsafe fn sym(n: &str) -> Option<*mut c_void> {
    let h = LIB.with(|l| *l.get_or_init(|| ["libz3.so.4", "libz3.so"].iter().map(|f| dl::open(&CString::new(*f).unwrap())).find(|h| !h.is_null()).unwrap_or(std::ptr::null_mut()) as usize)) as P;
    if h.is_null() { return None; }
    let p = dl::sym(h, &CString::new(n).unwrap());
    if p.is_null() { None } else { Some(p) }
}
unsafe fn load() -> Option<&'static Api> {
    macro_rules! f { ($n:literal) => { std::mem::transmute(sym($n)?) }; }
    let mk_config: unsafe extern "C" fn() -> P = f!("Z3_mk_config");
    let mk_context: unsafe extern "C" fn(P) -> P = f!("Z3_mk_context");
    let c = mk_context(mk_config());
    // the default handler ends the process, errors are read with Z3_get_error_code instead
    unsafe extern "C" fn quiet(_: P, _: c_int) {}
    let set_handler: unsafe extern "C" fn(P, unsafe extern "C" fn(P, c_int)) = f!("Z3_set_error_handler");
    set_handler(c, quiet);
    let (int, real, boolean): (unsafe extern "C" fn(P) -> P, unsafe extern "C" fn(P) -> P, unsafe extern "C" fn(P) -> P) = (f!("Z3_mk_int_sort"), f!("Z3_mk_real_sort"), f!("Z3_mk_bool_sort"));
    Some(Box::leak(Box::new(Api {
        c, int: int(c), real: real(c), boolean: boolean(c), symbol: f!("Z3_mk_string_symbol"), constant: f!("Z3_mk_const"), numeral: f!("Z3_mk_numeral"), sort: f!("Z3_get_sort"), to_real: f!("Z3_mk_int2real"), tru: f!("Z3_mk_true"), fals: f!("Z3_mk_false"),
        add: f!("Z3_mk_add"), sub: f!("Z3_mk_sub"), mul: f!("Z3_mk_mul"), and: f!("Z3_mk_and"), or: f!("Z3_mk_or"), distinct: f!("Z3_mk_distinct"), div: f!("Z3_mk_div"), modulo: f!("Z3_mk_mod"), power: f!("Z3_mk_power"),
        lt: f!("Z3_mk_lt"), le: f!("Z3_mk_le"), gt: f!("Z3_mk_gt"), ge: f!("Z3_mk_ge"), eq: f!("Z3_mk_eq"), not: f!("Z3_mk_not"), neg: f!("Z3_mk_unary_minus"), ite: f!("Z3_mk_ite"),
        is_num: f!("Z3_is_numeral_ast"), num_str: f!("Z3_get_numeral_string"), ast_str: f!("Z3_ast_to_string"), simplify: f!("Z3_simplify"),
        solver: Lib { new: f!("Z3_mk_solver"), inc: f!("Z3_solver_inc_ref"), assert: f!("Z3_solver_assert"), model: f!("Z3_solver_get_model"), push: f!("Z3_solver_push") },
        optimize: Lib { new: f!("Z3_mk_optimize"), inc: f!("Z3_optimize_inc_ref"), assert: f!("Z3_optimize_assert"), model: f!("Z3_optimize_get_model"), push: f!("Z3_optimize_push") },
        minimize: f!("Z3_optimize_minimize"), maximize: f!("Z3_optimize_maximize"), model_ref: f!("Z3_model_inc_ref"), model_eval: f!("Z3_model_eval"), err: f!("Z3_get_error_code"), err_msg: f!("Z3_get_error_msg"),
    })))
}
fn wrap(kind: Kind, p: P) -> Value { Z3(Rc::new(Z3T { kind, p })) }

impl Interp {
    fn z3(&self) -> Res<&'static Api> {
        match API.with(|a| *a.get_or_init(|| unsafe { load() })) { Some(a) => Ok(a), None => self.err("StandardError", "libz3 not found (Debian package: libz3-4)") }
    }
    /// Turns the last Z3 error into an exception.
    fn z3_ok(&self, a: &Api, v: Value) -> Res {
        unsafe { let e = (a.err)(a.c); if e != 0 { return self.err("StandardError", format!("Z3: {}", CStr::from_ptr((a.err_msg)(a.c, e)).to_string_lossy())); } }
        Ok(v)
    }
    fn z3_expr(&self, a: &Api, v: &Value, sort: P) -> Res<P> {
        unsafe {
            let num = |s: String, sort: P| (a.numeral)(a.c, CString::new(s).unwrap().as_ptr(), sort);
            Ok(match v {
                Z3(x) if x.kind == Kind::Expr => if sort == a.real && (a.sort)(a.c, x.p) == a.int { (a.to_real)(a.c, x.p) } else { x.p },
                Int(i) => num(i.to_string(), if sort == a.real { a.real } else { a.int }),
                Big(b) => num(b.text(10), if sort == a.real { a.real } else { a.int }),
                Float(f) if f.is_finite() => num(format!("{f}"), a.real),
                Bool(true) => (a.tru)(a.c), Bool(false) => (a.fals)(a.c),
                x => return self.err("TypeError", format!("{} cannot be used in a Z3 expression", self.inspect(x)?)),
            })
        }
    }
    /// Common sort of the operands: real wins over int.
    fn z3_args(&self, a: &Api, l: &[Value]) -> Res<Vec<P>> {
        let real = l.iter().any(|v| match v { Float(_) => true, Z3(x) if x.kind == Kind::Expr => unsafe { (a.sort)(a.c, x.p) == a.real }, _ => false });
        l.iter().map(|v| self.z3_expr(a, v, if real { a.real } else { a.int })).collect()
    }
    /// Operator with at least one Z3 expression.
    pub fn z3_op(&self, op: Id, l: &Value, r: &Value) -> Res {
        let a = self.z3()?;
        let v = self.z3_args(a, &[l.clone(), r.clone()])?;
        let many = |f: Many| unsafe { f(a.c, 2, v.as_ptr()) };
        let two = |f: Two| unsafe { f(a.c, v[0], v[1]) };
        let p = match op.0 {
            s::op_add => many(a.add), s::op_sub => many(a.sub), s::op_mul => many(a.mul), s::op_and => many(a.and), s::op_or => many(a.or), s::op_div => two(a.div), s::op_mod => two(a.modulo), s::op_pow => two(a.power),
            s::op_lt => two(a.lt), s::op_le => two(a.le), s::op_gt => two(a.gt), s::op_ge => two(a.ge), s::op_eq => two(a.eq), s::op_ne => unsafe { (a.not)(a.c, two(a.eq)) },
            _ => return self.no_method(l, op),
        };
        self.z3_ok(a, wrap(Kind::Expr, p))
    }
    /// `Z3.Int('x')`, `Z3.Real('x')`, `Z3.Or(...)` and friends.
    pub fn z3_module(&self, n: Id, args: &[Value]) -> Res<Option<Value>> {
        let a = self.z3()?;
        let list = if let [Arr(l)] = args { l.borrow().to_vec() } else { args.to_vec() };
        let p = unsafe {
            match n.0 {
                s::Int | s::Real | s::Bool => { let sort = match n.0 { s::Int => a.int, s::Real => a.real, _ => a.boolean }; let name = CString::new(self.to_s(args.get(0).unwrap_or(&Nil))?).unwrap_or_default(); (a.constant)(a.c, (a.symbol)(a.c, name.as_ptr()), sort) }
                s::And | s::Or | s::Distinct | s::Add => { let v = self.z3_args(a, &list)?; let f = match n.0 { s::And => a.and, s::Or => a.or, s::Add => a.add, _ => a.distinct }; f(a.c, v.len() as c_uint, v.as_ptr()) }
                s::Not if args.len() == 1 => { let v = self.z3_args(a, args)?; (a.not)(a.c, v[0]) }
                s::IfThenElse if args.len() == 3 => { let c = self.z3_args(a, &args[..1])?; let v = self.z3_args(a, &args[1..])?; (a.ite)(a.c, c[0], v[0], v[1]) }
                _ => return Ok(None),
            }
        };
        self.z3_ok(a, wrap(Kind::Expr, p)).map(Some)
    }
    pub fn z3_new(&self, optimize: bool) -> Res {
        let a = self.z3()?; let l = if optimize { &a.optimize } else { &a.solver };
        let p = unsafe { let p = (l.new)(a.c); (l.inc)(a.c, p); p };
        self.z3_ok(a, wrap(if optimize { Kind::Optimize } else { Kind::Solver }, p))
    }
    pub fn z3_str(&self, x: &Z3T) -> Res<String> {
        let a = self.z3()?;
        Ok(match x.kind {
            Kind::Expr => unsafe { let p = (a.simplify)(a.c, x.p); let f = if (a.is_num)(a.c, p) { a.num_str } else { a.ast_str }; CStr::from_ptr(f(a.c, p)).to_string_lossy().into_owned() },
            Kind::Solver => "#<Z3::Solver>".into(), Kind::Optimize => "#<Z3::Optimize>".into(), Kind::Model => "#<Z3::Model>".into(),
        })
    }
    pub fn z3_method(&self, r: &Value, x: &Z3T, n: Id, args: &[Value]) -> Res<Option<Value>> {
        let a = self.z3()?;
        let need = |i: usize| -> Res<&Value> { match args.get(i) { Some(v) => Ok(v), None => self.err("ArgumentError", "wrong number of arguments") } };
        if x.kind == Kind::Model {
            if n.0 != s::op_idx { return Ok(None); }
            let e = self.z3_expr(a, need(0)?, a.int)?; let mut o = std::ptr::null_mut();
            if !unsafe { (a.model_eval)(a.c, x.p, e, true, &mut o) } { return self.err("StandardError", "Z3: expression has no value in this model"); }
            return self.z3_ok(a, wrap(Kind::Expr, o)).map(Some);
        }
        if x.kind == Kind::Expr {
            return Ok(Some(match n.0 {
                s::op_neg => self.z3_ok(a, wrap(Kind::Expr, unsafe { (a.neg)(a.c, x.p) }))?, s::op_inv => self.z3_ok(a, wrap(Kind::Expr, unsafe { (a.not)(a.c, x.p) }))?,
                s::to_i => { let t = self.z3_str(x)?; match crate::bigint::BigInt::parse(&t, 10) { Some(b) => b.value(), None => match t.split_once('/').and_then(|(p, q)| Some(p.parse::<i64>().ok()?.div_euclid(q.parse().ok()?))) { Some(i) => Int(i), None => return self.err("RangeError", format!("cannot convert {t} to a 64 bit integer")) } } }
                s::to_f => { let t = self.z3_str(x)?; let f = match t.split_once('/') { Some((p, q)) => p.parse::<f64>().ok().zip(q.parse::<f64>().ok()).map(|(p, q)| p / q), None => t.parse().ok() }; match f { Some(f) => Float(f), None => return self.err("RangeError", format!("cannot convert {t} to a number")) } }
                _ if args.len() == 1 && !n.str().starts_with(|c: char| c.is_alphabetic()) && n.0 != s::op_eqq && n.0 != s::op_cmp && n.0 != s::op_match => self.z3_op(n, r, &args[0])?,
                _ => return Ok(None),
            }));
        }
        let opt = x.kind == Kind::Optimize; let l = if opt { &a.optimize } else { &a.solver };
        unsafe {
            Ok(Some(match n.0 {
                s::assert | s::op_shl => { for e in args { (l.assert)(a.c, x.p, self.z3_expr(a, e, a.boolean)?); } self.z3_ok(a, r.clone())? }
                s::minimize | s::maximize if opt => { let e = self.z3_expr(a, need(0)?, a.int)?; (if n.0 == s::minimize { a.minimize } else { a.maximize })(a.c, x.p, e); self.z3_ok(a, r.clone())? }
                s::satisfiable_q | s::unsatisfiable_q | s::check => {
                    let c = if opt { let f: unsafe extern "C" fn(P, P, c_uint, *const P) -> c_int = std::mem::transmute(sym("Z3_optimize_check").unwrap()); f(a.c, x.p, 0, std::ptr::null()) } else { let f: unsafe extern "C" fn(P, P) -> c_int = std::mem::transmute(sym("Z3_solver_check").unwrap()); f(a.c, x.p) };
                    self.z3_ok(a, Nil)?;
                    match (n.0, c) { (s::check, c) => Value::sym(["unsat", "unknown", "sat"][(c + 1) as usize]), (_, 0) => return self.err("StandardError", "Z3: satisfiability unknown"), (q, c) => Bool((c == 1) == (q == s::satisfiable_q)) }
                }
                s::model => { let m = (l.model)(a.c, x.p); self.z3_ok(a, Nil)?; if m.is_null() { return self.err("StandardError", "Z3: check satisfiable? before asking for the model"); } (a.model_ref)(a.c, m); wrap(Kind::Model, m) }
                s::push => { (l.push)(a.c, x.p); self.z3_ok(a, r.clone())? }
                s::pop => { if opt { let f: unsafe extern "C" fn(P, P) = std::mem::transmute(sym("Z3_optimize_pop").unwrap()); f(a.c, x.p) } else { let f: unsafe extern "C" fn(P, P, c_uint) = std::mem::transmute(sym("Z3_solver_pop").unwrap()); f(a.c, x.p, 1) } self.z3_ok(a, r.clone())? }
                _ => return Ok(None),
            }))
        }
    }
}
