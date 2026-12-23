//! Recursive descent parser. Resolves local variables while parsing.
use crate::ast::*;
use crate::errors::{line_of, Oops};
use crate::lexer::{Lexer, Part, Tok, T};
use crate::value::{intern, s, Id, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

struct Scope { vars: Vec<(String, bool)>, block: bool, explicit: bool, nump: usize, it: bool, zsuper: bool, blocks: bool }

pub struct Parser { toks: Vec<Tok>, p: usize, scopes: Vec<Scope>, no_do: bool, loops: Vec<bool>, stmt_start: usize, src: Rc<Vec<char>>, hi: u32, names: HashSet<String>,
    /// Blocks that wait for their `end`, as word and token
    open: Vec<(&'static str, Tok)>, suspect: Option<(&'static str, Tok)>, class_level: usize, errors: Vec<Box<Oops>> }

type R<X = Node> = Result<X, Box<Oops>>;

/// Parses a whole file or an `eval` string. `hi` marks line numbers of the prelude.
pub struct Parsed { pub code: Code, pub names: HashSet<String> }
pub fn parse(src: &str, hi: u32) -> Result<Parsed, Vec<Box<Oops>>> { parse_with(src, hi, &[]) }
/// `vars` are known variables, they get the first slots.
pub fn parse_with(src: &str, hi: u32, vars: &[(String, u16, u16)]) -> Result<Parsed, Vec<Box<Oops>>> {
    let mut lx = Lexer::new(src);
    let toks = lx.tokens(false).map_err(|e| vec![e])?;
    let mut p = Parser { toks, p: 0, scopes: vec![], no_do: false, loops: vec![false], stmt_start: usize::MAX, src: Rc::new(lx.src), hi, names: HashSet::new(), open: vec![], suspect: None, class_level: 0, errors: vec![] };
    p.push(false, true);
    for v in vars { p.local(&v.0); }
    let r = p.stmts(&[]).and_then(|b| if p.is(&T::Eof) { Ok(b) } else { p.unexpected() });
    match r {
        Ok(body) if p.errors.is_empty() => { let sc = p.scopes.pop().unwrap(); Ok(Parsed { code: Code { params: Params::default(), body, nslots: sc.vars.len(), zsuper: false, leaf: false, pure: 0, jit: Default::default(), rest: Default::default() }, names: p.names }) }
        r => { if let Err(e) = r { if !e.msg.is_empty() { p.errors.push(e); } } Err(p.errors) }
    }
}

impl Parser {
    fn push(&mut self, block: bool, explicit: bool) { if block { if let Some(s) = self.scopes.last_mut() { s.blocks = true; } } self.scopes.push(Scope { vars: vec![], block, explicit, nump: 0, it: false, zsuper: false, blocks: false }); }
    fn t(&self) -> &T { &self.toks[self.p].t }
    fn tk(&self, o: usize) -> &Tok { &self.toks[(self.p + o).min(self.toks.len() - 1)] }
    fn is(&self, t: &T) -> bool { self.t() == t }
    fn op(&self, o: &str) -> bool { matches!(self.t(), T::Op(x) if *x == o) }
    fn kw(&self, o: &str) -> bool { matches!(self.t(), T::Kw(x) if *x == o) }
    fn adv(&mut self) -> T { let t = self.toks[self.p].t.clone(); if self.p < self.toks.len() - 1 { self.p += 1; } t }
    fn acc(&mut self, o: &str) -> bool { if self.op(o) { self.adv(); true } else { false } }
    fn acck(&mut self, o: &str) -> bool { if self.kw(o) { self.adv(); true } else { false } }
    fn exp(&mut self, o: &str) -> R<()> { if self.acc(o) { Ok(()) } else { self.want(o) } }
    fn expk(&mut self, o: &str) -> R<()> {
        if !self.kw(o) { return self.want(o); }
        if o == "end" {
            let first = self.p == 0 || matches!(self.toks[self.p - 1].t, T::NL);
            if let Some((k, t)) = self.open.pop() {
                // an `end` further left than the line that opened the block belongs to an outer block
                if first && self.suspect.is_none() && t.line != self.toks[self.p].line && self.indent(self.toks[self.p].pos) < self.indent(t.pos) { self.suspect = Some((k, t)); }
            }
        }
        self.adv(); Ok(())
    }
    /// Leading spaces of the line around a position.
    fn indent(&self, pos: usize) -> usize { let mut s = pos.min(self.src.len()); while s > 0 && self.src[s - 1] != '\n' { s -= 1; } self.src[s..].iter().take_while(|c| **c == ' ' || **c == '\t').count() }
    fn want<X>(&self, o: &str) -> R<X> {
        let t = &self.toks[self.p];
        let mut e = Oops { pos: t.pos, line: t.line, msg: format!("expected '{o}', got {}", show(self.t())), hint: None };
        if o == "end" {
            let eof = self.is(&T::Eof);
            if let Some((k, t)) = self.suspect.as_ref().filter(|_| eof).or(self.open.last()) { e.hint = Some((t.pos, t.line, format!("this '{k}' has no 'end'"))); }
        } else if let Some(open) = match o { ")" => Some("("), "]" => Some("["), "}" => Some("{"), _ => None } {
            let mut d = 0;
            for t in self.toks[..self.p].iter().rev() { if t.t == T::Op(show_op(o)) { d += 1; } else if t.t == T::Op(open) { if d == 0 { e.hint = Some((t.pos, t.line, format!("this '{open}' is still open"))); break; } d -= 1; } }
        }
        Err(Box::new(e))
    }
    fn fail<X>(&self, line: u32, msg: &str) -> R<X> { let t = self.toks.iter().find(|t| t.line as usize == line_of(line)).unwrap_or(&self.toks[self.p]); Oops::new(t.pos, line_of(line) as u32, msg.into()) }
    fn unexpected<X>(&self) -> R<X> { let t = &self.toks[self.p]; Oops::new(t.pos, t.line, format!("unexpected {}", show(self.t()))) }
    fn nl(&mut self) { while self.is(&T::NL) { self.adv(); } }
    fn line(&self) -> u32 { self.toks[self.p].line | self.hi }

    fn find(&mut self, name: &str) -> Option<(u16, u16)> {
        let mut d = 0;
        for sc in self.scopes.iter_mut().rev() {
            if let Some(i) = sc.vars.iter().position(|v| v.0 == name) { sc.vars[i].1 = true; return Some((d, i as u16)); }
            if !sc.block { return None; }
            d += 1;
        }
        None
    }
    fn declare(&mut self, name: &str) -> (u16, u16) {
        if let Some(x) = self.find(name) { return x; }
        (0, self.local(name))
    }
    fn local(&mut self, name: &str) -> u16 {
        if !self.names.contains(name) { self.names.insert(name.into()); }
        let sc = self.scopes.last_mut().unwrap();
        sc.vars.push((name.into(), false));
        sc.vars.len() as u16 - 1
    }

    // ---- statements
    fn stmts(&mut self, end: &[&str]) -> R {
        let line = self.line();
        let mut v = vec![];
        loop {
            self.nl();
            if self.is(&T::Eof) || matches!(self.t(), T::Kw(k) if end.contains(k)) || self.op("}") || self.op(")") { break; }
            let start = self.p;
            let level = (self.open.len(), self.scopes.len(), self.loops.len(), self.class_level);
            let r = self.stmt().and_then(|s| {             if !self.is(&T::NL) && !self.is(&T::Eof) && !matches!(self.t(), T::Kw(k) if end.contains(k)) && !self.op("}") && !self.op(")") { return self.unexpected(); } Ok(s) });
            match r {
                Ok(s) => v.push(s),
                // in a class body or on the top level go on with the next statement, so one run shows several errors
                Err(e) if level.0 == level.3 => {
                    let at_end = self.is(&T::Eof);
                    if !e.msg.is_empty() { self.errors.push(e); }
                    self.open.truncate(level.0); self.scopes.truncate(level.1); self.loops.truncate(level.2); self.class_level = level.3; self.no_do = false; self.stmt_start = usize::MAX; self.suspect = None;
                    let ind = self.indent(self.toks[start].pos);
                    let next = if at_end { None } else { (self.p + 1..self.toks.len()).find(|i| matches!(self.toks[i - 1].t, T::NL) && !matches!(self.toks[*i].t, T::Eof | T::NL | T::Kw("end" | "else" | "elsif" | "when" | "rescue" | "ensure") | T::Op(")" | "]" | "}")) && self.indent(self.toks[*i].pos) == ind) };
                    match next { Some(i) => self.p = i, None => { self.p = self.toks.len() - 1; return Oops::new(0, 0, String::new()); } }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(match v.len() { 0 => Node { line, k: N::Nil }, 1 => v.pop().unwrap(), _ => Node { line, k: N::Seq(v) } })
    }
    fn stmt(&mut self) -> R {
        let mut e = self.expr_stmt()?;
        loop {
            let line = e.line;
            let mk = |k| Node { line, k };
            if self.acck("if") { let c = self.expr_stmt()?; e = mk(N::If(Box::new((c, e, mk(N::Nil))))); }
            else if self.acck("unless") { let c = self.expr_stmt()?; e = mk(N::If(Box::new((c, mk(N::Nil), e)))); }
            else if self.kw("while") || self.kw("until") {
                let neg = self.kw("until"); self.adv();
                let c = self.expr_stmt()?;
                let post = matches!(e.k, N::Begin { .. });
                e = mk(N::While { cond: Box::new(c), body: Box::new(e), neg, post, fast: Default::default(), jit: Default::default() });
            } else if self.acck("rescue") {
                let r = self.expr_stmt()?;
                e = mk(N::Begin { body: Box::new(e), rescues: vec![(vec![], None, r)], els: None, ens: None });
            } else { return Ok(e); }
        }
    }
    fn expr_stmt(&mut self) -> R {
        self.stmt_start = self.p;
        if self.looks_like_mlhs() { return self.masgn(); }
        let mut l = self.not_expr()?;
        loop {
            let line = l.line;
            if self.acck("and") { self.nl(); let r = self.not_expr()?; l = Node { line, k: N::And(Box::new((l, r))) }; }
            else if self.acck("or") { self.nl(); let r = self.not_expr()?; l = Node { line, k: N::Or(Box::new((l, r))) }; }
            else { return Ok(l); }
        }
    }
    fn not_expr(&mut self) -> R { if self.kw("not") { let line = self.line(); self.adv(); let e = self.not_expr()?; return Ok(Node { line, k: N::Not(Box::new(e)) }); } self.expr() }

    fn looks_like_mlhs(&self) -> bool {
        let (mut i, mut depth, mut comma, mut prev_val) = (self.p, 0i32, self.op("*") , false);
        loop {
            let t = &self.toks[i].t;
            if depth == 0 {
                match t {
                    T::Ident(_) | T::Const(_) | T::IVar(_) | T::GVar(_) | T::CVar(_) | T::Kw("self") => { if prev_val { return false; } prev_val = true; }
                    T::Op(",") => { comma = true; prev_val = false; }
                    T::Op(".") | T::Op("*") | T::Op("::") => { if *t == T::Op("*") && prev_val { return false; } prev_val = false; }
                    T::Op("(") => { if prev_val { return false; } depth = 1; }
                    T::Op("[") => { if !prev_val || self.toks[i].sp { return false; } depth = 1; }
                    T::Op("=") => return comma,
                    _ => return false,
                }
            } else {
                match t { T::Op("(" | "[" | "{") => depth += 1, T::Op(")" | "]" | "}") => { depth -= 1; prev_val = true; } T::Eof | T::NL => return false, _ => {} }
            }
            i += 1;
        }
    }
    fn mlhs(&mut self) -> R<Vec<Node>> {
        let mut v = vec![];
        loop {
            let line = self.line();
            if self.op("=") || self.op(")") { break; }
            if self.acc("*") {
                if self.op(",") || self.op("=") || self.op(")") { v.push(Node { line, k: N::Splat(Box::new(Node { line, k: N::Placeholder })) }); }
                else { let t = self.lhs_item()?; v.push(Node { line, k: N::Splat(Box::new(t)) }); }
            } else if self.acc("(") { let i = self.mlhs()?; self.exp(")")?; v.push(Node { line, k: N::MLhs(i) }); }
            else { v.push(self.lhs_item()?); }
            if !self.acc(",") { break; }
        }
        Ok(v)
    }
    fn lhs_item(&mut self) -> R {
        let ss = std::mem::replace(&mut self.stmt_start, usize::MAX);
        let e = self.primary_postfix()?;
        self.stmt_start = ss;
        self.to_lhs(e)
    }
    /// Turns an expression into an assignment target with an empty value.
    fn to_lhs(&mut self, e: Node) -> R {
        let line = e.line;
        let ph = Box::new(Node { line, k: N::Placeholder });
        let k = match e.k {
            N::LVar(d, i) => N::LAsgn(d, i, ph), N::IVar(s) => N::IAsgn(s, ph), N::GVar(s) => N::GAsgn(s, ph), N::CVar(s) => N::CVAsgn(s, ph),
            N::Const(None, s, ..) => N::CAsgn(s, ph),
            N::Idx(b, _) => { let (r, a) = *b; N::IdxAsgn(Box::new((r, vec![a], *ph))) }
            N::Call(c) => {
                let c = *c;
                match c.recv {
                    None if c.args.is_empty() => { let (d, i) = self.declare(&c.name.str()); N::LAsgn(d, i, ph) }
                    Some(r) if c.name.0 == s::op_idx => N::IdxAsgn(Box::new((r, c.args, *ph))),
                    Some(r) if c.args.is_empty() => N::AttrAsgn(Box::new((r, *ph, Site::default(), c.name)), intern(&format!("{}=", c.name.str())), c.safe),
                    _ => return self.fail(line, "cannot assign to this expression"),
                }
            }
            _ => return self.fail(line, "cannot assign to this expression"),
        };
        Ok(Node { line, k })
    }
    fn masgn(&mut self) -> R {
        let line = self.line();
        let l = self.mlhs()?;
        self.exp("=")?; self.nl();
        let v = self.rhs_list()?;
        Ok(Node { line, k: N::MAsgn(l, Box::new(v)) })
    }
    fn rhs_list(&mut self) -> R {
        let line = self.line();
        let first = self.splat_or_expr()?;
        if !self.op(",") && !matches!(first.k, N::Splat(_)) { return Ok(first); }
        let mut v = vec![first];
        while self.acc(",") { self.nl(); v.push(self.splat_or_expr()?); }
        Ok(Node { line, k: N::Array(v) })
    }
    fn splat_or_expr(&mut self) -> R {
        if self.op("*") { let line = self.line(); self.adv(); let e = self.expr()?; return Ok(Node { line, k: N::Splat(Box::new(e)) }); }
        self.expr()
    }

    // ---- expressions
    fn expr(&mut self) -> R { self.ternary() }
    fn ternary(&mut self) -> R {
        let c = self.range()?;
        if self.op("?") {
            let line = c.line;
            self.adv(); self.nl();
            // `x ? a : b` with `a :b` or `a: b` lexed as label
            let a = if let T::Label(l) = self.t().clone() { self.adv(); let nm = l; let e = self.ident_value(&nm, line); self.nl(); let b = self.ternary()?; return Ok(Node { line, k: N::If(Box::new((c, e, b))) }); } else { self.ternary()? };
            self.nl();
            self.exp(":")?; self.nl();
            let b = self.ternary()?;
            return Ok(Node { line, k: N::If(Box::new((c, a, b))) });
        }
        Ok(c)
    }
    fn ident_value(&mut self, nm: &str, line: u32) -> Node {
        if let Some((d, i)) = self.find(nm) { return Node { line, k: N::LVar(d, i) }; }
        if nm.chars().next().unwrap().is_uppercase() { return Node { line, k: konst(None, nm) }; }
        Node { line, k: call(None, intern(nm), vec![], BlockArg::None, false) }
    }
    fn range(&mut self) -> R {
        let line = self.line();
        if self.op("..") || self.op("...") { let ex = self.op("..."); self.adv(); let r = self.binary(0)?; return Ok(Node { line, k: N::Range(None, Some(Box::new(r)), ex) }); }
        let l = self.binary(0)?;
        if self.op("..") || self.op("...") {
            let ex = self.op("..."); self.adv();
            let end = matches!(self.t(), T::Op(")" | "]" | ",") | T::NL | T::Eof | T::Kw("then"));
            let r = if end { None } else { Some(Box::new(self.binary(0)?)) };
            return Ok(Node { line, k: N::Range(Some(Box::new(l)), r, ex) });
        }
        Ok(l)
    }
    fn binary(&mut self, min: u8) -> R {
        let mut l = self.unary()?;
        loop {
            let o = match self.t() { T::Op(o) => *o, _ => return Ok(l) };
            let prec = match o { "||" => 1, "&&" => 2, "<=>" | "==" | "===" | "!=" | "=~" | "!~" => 4, "<" | "<=" | ">" | ">=" => 5, "|" | "^" => 6, "&" => 7, "<<" | ">>" => 8, "+" | "-" => 9, "*" | "/" | "%" => 10, _ => return Ok(l) };
            if prec < min { return Ok(l); }
            let line = self.line();
            self.adv(); self.nl();
            let r = if prec <= 2 && self.kw("not") { self.not_expr()? } else { self.binary(prec + 1)? };
            let b = |a, b| Box::new((a, b));
            let k = match o {
                "||" => N::Or(b(l, r)), "&&" => N::And(b(l, r)),
                "<<" => N::Bin(Op::Shl, b(l, r), Site::default()), ">>" => N::Bin(Op::Shr, b(l, r), Site::default()), "&" => N::Bin(Op::And, b(l, r), Site::default()), "|" => N::Bin(Op::Or, b(l, r), Site::default()), "^" => N::Bin(Op::Xor, b(l, r), Site::default()),
                "+" => N::Bin(Op::Add, b(l, r), Site::default()), "-" => N::Bin(Op::Sub, b(l, r), Site::default()), "*" => N::Bin(Op::Mul, b(l, r), Site::default()),
                "/" => N::Bin(Op::Div, b(l, r), Site::default()), "%" => N::Bin(Op::Mod, b(l, r), Site::default()),
                "<" => N::Bin(Op::Lt, b(l, r), Site::default()), ">" => N::Bin(Op::Gt, b(l, r), Site::default()), "<=" => N::Bin(Op::Le, b(l, r), Site::default()), ">=" => N::Bin(Op::Ge, b(l, r), Site::default()),
                "==" => N::Bin(Op::Eq, b(l, r), Site::default()), "!=" => N::Bin(Op::Ne, b(l, r), Site::default()),
                "!~" => N::Not(Box::new(Node { line, k: call(Some(l), intern("=~"), vec![r], BlockArg::None, true) })),
                _ => call(Some(l), intern(o), vec![r], BlockArg::None, true),
            };
            l = Node { line, k };
        }
    }
    fn unary(&mut self) -> R {
        let line = self.line();
        if self.acc("!") { let e = self.unary()?; return Ok(Node { line, k: N::Not(Box::new(e)) }); }
        if self.op("-") {
            let num = matches!(self.tk(1).t, T::Int(_) | T::Float(_)) && !self.toks[self.p].sp_after;
            self.adv();
            if num {
                let pow = matches!(self.tk(1).t, T::Op("**"));
                if !pow { match &mut self.toks[self.p].t { T::Int(i) => *i = -*i, T::Float(f) => *f = -*f, _ => {} } return self.unary(); }
            }
            let e = self.unary()?;
            return Ok(Node { line, k: call(Some(e), intern("-@"), vec![], BlockArg::None, true) });
        }
        if self.acc("+") { return self.unary(); }
        if self.acc("~") { let e = self.unary()?; return Ok(Node { line, k: call(Some(e), intern("~"), vec![], BlockArg::None, true) }); }
        if self.kw("defined?") { self.adv(); let par = self.acc("("); let e = if par { self.expr_stmt()? } else { self.unary()? }; if par { self.exp(")")?; } return Ok(Node { line, k: N::Defined(Box::new(e)) }); }
        let start = self.p;
        let l = self.primary_postfix()?;
        if self.op("**") { self.adv(); self.nl(); let r = self.unary()?; return Ok(Node { line, k: call(Some(l), intern("**"), vec![r], BlockArg::None, true) }); }
        self.assignment(l, start)
    }
    fn assignment(&mut self, l: Node, start: usize) -> R {
        let o = match self.t() { T::Op(o) => *o, _ => return Ok(l) };
        if !matches!(o, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "**=" | "||=" | "&&=" | "|=" | "&=" | "^=" | "<<=" | ">>=") { return Ok(l); }
        if !matches!(l.k, N::LVar(..) | N::IVar(_) | N::GVar(_) | N::CVar(_) | N::Const(..) | N::Idx(..) | N::Call(_)) { return Ok(l); }
        let line = l.line;
        let multi = start == self.stmt_start;
        self.adv(); self.nl();
        let mut t = self.to_lhs(l)?;
        let mut v = if multi { self.stmt_start = self.p; if self.looks_like_mlhs() { self.masgn()? } else { self.rhs_list()? } } else { self.expr()? };
        if multi && self.kw("rescue") { self.adv(); let r = self.expr()?; v = Node { line, k: N::Begin { body: Box::new(v), rescues: vec![(vec![], None, r)], els: None, ens: None } }; }
        Ok(Node { line, k: match o {
            "=" => { set_value(&mut t, v); t.k }
            "||=" => N::OrAsgn(Box::new((t, v))), "&&=" => N::AndAsgn(Box::new((t, v))),
            _ => N::OpAsgn(Box::new((t, v)), intern(&o[..o.len() - 1])),
        } })
    }

    // ---- primary and postfix
    fn primary_postfix(&mut self) -> R {
        let mut e = self.primary()?;
        loop {
            let line = self.line();
            let sp = self.toks[self.p].sp;
            if self.op(".") || self.op("&.") {
                let safe = self.op("&."); self.adv(); self.nl();
                if self.op("(") { let (a, b) = self.paren_args()?; e = Node { line, k: call(Some(e), intern("call"), a, b, true) }; continue; }
                let line = self.line();
                let name = match self.adv() { T::Ident(s) | T::Const(s) => s, T::Kw(k) => k.to_string(), T::Label(s) => { self.p -= 1; self.toks[self.p].t = T::Op(":"); s } _ => { self.p -= 1; return self.unexpected(); } };
                e = self.call_rest(Some(e), &name, safe, line)?;
            } else if self.op("::") {
                self.adv();
                match self.adv() {
                    T::Const(s) if !(self.op("(") && !self.toks[self.p].sp) => e = Node { line, k: konst(Some(e), &s) },
                    T::Const(s) | T::Ident(s) => e = self.call_rest(Some(e), &s, false, line)?,
                    _ => { self.p -= 1; return self.unexpected(); }
                }
            } else if self.op("[") && !sp {
                self.adv();
                let mut a = self.args("]")?;
                self.exp("]")?;
                e = if a.len() == 1 && !matches!(a[0].k, N::Splat(_) | N::Kwargs(_)) { Node { line, k: N::Idx(Box::new((e, a.pop().unwrap())), Site::default()) } }
                    else { Node { line, k: call(Some(e), intern("[]"), a, BlockArg::None, true) } };
            } else { return Ok(e); }
        }
    }
    fn can_command(&self, has_recv: bool) -> bool {
        let t = &self.toks[self.p];
        if !t.sp { return false; }
        match &t.t {
            T::Int(_) | T::Big(_) | T::Float(_) | T::Str(_) | T::XSym(_) | T::DSym(_) | T::Regex(..) | T::Words(..) | T::Ident(_) | T::Const(_) | T::IVar(_) | T::CVar(_) | T::GVar(_) | T::Nth(_) | T::Label(_) => true,
            T::Kw(k) => matches!(*k, "nil" | "true" | "false" | "self" | "not" | "defined?" | "case" | "super" | "yield") || (!has_recv && matches!(*k, "begin" | "def")),
            T::Op(o) => match *o { "->" | "!" | "~" => true, "[" => true, "(" => true, "-" | "*" | "&" | "**" | "::" => !t.sp_after, _ => false },
            _ => false,
        }
    }
    fn call_rest(&mut self, recv: Option<Node>, name: &str, safe: bool, line: u32) -> R {
        let has = recv.is_some();
        let sym = intern(name);
        let (args, blk, parens);
        if self.op("(") && !self.toks[self.p].sp { let (a, b) = self.paren_args()?; args = a; blk = b; parens = true; }
        else if self.can_command(has) && !(has && matches!(name, "size" | "x" | "y" | "first" | "last") && !matches!(self.t(), T::Int(_))) {
            let nd = std::mem::replace(&mut self.no_do, true);
            let (a, b) = self.command_args()?;
            self.no_do = nd;
            args = a; blk = b; parens = true;
        } else { args = vec![]; blk = BlockArg::None; parens = false; }
        let blk = if let BlockArg::None = blk { self.block_opt()? } else { blk };
        if matches!(name, "max" | "min") && args.is_empty() && !safe && matches!(blk, BlockArg::None) && matches!(&recv, Some(Node { k: N::Array(l), .. }) if l.len() == 2 && !l.iter().any(|x| matches!(x.k, N::Splat(_) | N::Kwargs(_)))) {
            if let Some(Node { k: N::Array(mut l), .. }) = recv { let b = l.pop().unwrap(); let a = l.pop().unwrap(); return Ok(Node { line, k: N::MinMax(name == "max", Box::new((a, b)), Site::default()) }); }
            unreachable!();
        }
        let simple = args.iter().all(|a| !matches!(a.k, N::Splat(_) | N::Kwargs(_)));
        Ok(Node { line, k: N::Call(Box::new(Call { hot: hot(&recv, sym, &args, simple, safe, &blk), recv, name: sym, kwfast: kwfast(&args), args, simple, blk, safe, parens, site: Site::default(), kw: Default::default() })) })
    }
    fn block_opt(&mut self) -> R<BlockArg> {
        if self.op("{") { self.adv(); return Ok(BlockArg::Code(self.block_body("}")?)); }
        if self.kw("do") && !self.no_do { self.open.push(("do", self.toks[self.p].clone())); self.adv(); return Ok(BlockArg::Code(self.block_body("end")?)); }
        Ok(BlockArg::None)
    }
    fn block_body(&mut self, end: &str) -> R<Rc<Code>> {
        self.push(true, false);
        let nd = std::mem::replace(&mut self.no_do, false);
        self.loops.push(false);
        self.nl_soft();
        let mut params = Params::default();
        if self.acc("|") { self.scopes.last_mut().unwrap().explicit = true; params = self.params("|")?; self.exp("|")?; } else if self.acc("||") { self.scopes.last_mut().unwrap().explicit = true; }
        let c = self.finish_code(params, end)?;
        let c = with_tail(c, false, true);
        self.no_do = nd; self.loops.pop();
        Ok(c)
    }
    fn nl_soft(&mut self) { let p = self.p; self.nl(); if !self.op("|") { self.p = p; } }
    fn finish_code(&mut self, mut params: Params, end: &str) -> R<Rc<Code>> {
        let ss = self.stmt_start;
        let body = if end == "}" { let b = self.stmts(&[])?; self.exp("}")?; b } else { let b = self.body_rescue()?; self.expk("end")?; b };
        self.stmt_start = ss;
        let sc = self.scopes.pop().unwrap();
        if sc.nump > 0 { params.req = (1..=sc.nump).map(|i| PT::Slot(sc.vars.iter().position(|v| v.0 == format!("_{i}")).unwrap() as u16)).collect(); }
        else if sc.it { params.req = vec![PT::Slot(sc.vars.iter().position(|v| v.0 == "it").unwrap() as u16)]; }
        for k in params.kw.iter_mut() { k.3 = sc.vars[k.1 as usize].1; }
        params.plain = if params.opt.is_empty() && params.rest.is_none() && params.post.is_empty() && params.kw.is_empty() && params.kwrest.is_none() && params.block.is_none()
            && params.req.iter().enumerate().all(|(i, p)| matches!(p, PT::Slot(s) if *s as usize == i)) { Some(params.req.len()) } else { None };
        if params.rest.is_none() && params.kw.is_empty() && params.kwrest.is_none() && params.block.is_none() {
            let slot = |p: &PT| if let PT::Slot(i) = p { Some(*i) } else { None };
            params.slots = params.req.iter().map(slot).chain(params.opt.iter().map(|o| Some(o.0))).chain(params.post.iter().map(slot)).collect();
        }
        if sc.zsuper && sc.block { if let Some(o) = self.scopes.last_mut() { o.zsuper = true; } }
        let pure = Code::kind(&body);
        Ok(Rc::new(Code { jit: Default::default(), rest: Default::default(), pure, params, body, nslots: sc.vars.len(), zsuper: sc.zsuper, leaf: !sc.blocks }))
    }
    fn params(&mut self, end: &str) -> R<Params> {
        let mut ps = Params::default();
        loop {
            self.nl();
            if self.op(end) { break; }
            if self.is(&T::NL) { break; }
            match self.adv() {
                T::Op("*") => { ps.rest = Some(if let T::Ident(n) = self.t().clone() { self.adv(); Some(self.local(&n)) } else { None }); }
                T::Op("**") => { let n = if let T::Ident(n) = self.t().clone() { self.adv(); n } else { "**".into() }; ps.kwrest = Some(self.local(&n)); }
                T::Op("&") => { let n = if let T::Ident(n) = self.t().clone() { self.adv(); n } else { "&".into() }; ps.block = Some(self.local(&n)); }
                T::Op("...") => { ps.rest = Some(Some(self.local("..."))); ps.block = Some(self.local("&...")); }
                T::Op("(") => { let v = self.nested()?; let t = PT::Nested(v); if ps.rest.is_some() { ps.post.push(t) } else { ps.req.push(t) } }
                T::Label(n) => {
                    let i = self.local(&n);
                    let d = if matches!(self.t(), T::Op(",") | T::Op(")") | T::Op("|") | T::NL) { None } else { Some(self.param_default(end)?) };
                    ps.kw.push((intern(&n), i, d, false));
                }
                T::Ident(n) => {
                    let i = self.local(&n);
                    if self.acc("=") { let d = self.param_default(end)?; ps.opt.push((i, d)); }
                    else if ps.rest.is_some() || !ps.opt.is_empty() { ps.post.push(PT::Slot(i)); } else { ps.req.push(PT::Slot(i)); }
                }
                _ => { self.p -= 1; return self.unexpected(); }
            }
            if self.is(&T::NL) && end == "|" { self.adv(); while !self.op("|") { if let T::Ident(n) = self.adv() { self.local(&n); } } break; }
            if !self.acc(",") { break; }
            if self.op(end) { ps.trailing_comma = true; }
        }
        if end != "\n" { self.nl(); }
        Ok(ps)
    }
    fn param_default(&mut self, end: &str) -> R { if end == "|" { self.binary(7) } else { self.ternary() } }
    fn nested(&mut self) -> R<Vec<PT>> {
        let mut v = vec![];
        loop {
            match self.adv() {
                T::Ident(n) => v.push(PT::Slot(self.local(&n))),
                T::Op("*") => v.push(PT::Rest(if let T::Ident(n) = self.t().clone() { self.adv(); Some(self.local(&n)) } else { None })),
                T::Op("(") => v.push(PT::Nested(self.nested()?)),
                _ => { self.p -= 1; return self.unexpected(); }
            }
            if self.acc(")") { return Ok(v); }
            self.exp(",")?;
        }
    }
    fn paren_args(&mut self) -> R<(Vec<Node>, BlockArg)> {
        self.exp("(")?;
        let nd = std::mem::replace(&mut self.no_do, false);
        let ss = std::mem::replace(&mut self.stmt_start, usize::MAX);
        let (mut a, mut b) = (vec![], BlockArg::None);
        self.arg_list(&mut a, &mut b, ")")?;
        self.nl();
        self.exp(")")?;
        self.no_do = nd; self.stmt_start = ss;
        Ok((a, b))
    }
    fn args(&mut self, end: &str) -> R<Vec<Node>> {
        let nd = std::mem::replace(&mut self.no_do, false);
        let ss = std::mem::replace(&mut self.stmt_start, usize::MAX);
        let (mut a, mut b) = (vec![], BlockArg::None);
        self.arg_list(&mut a, &mut b, end)?;
        self.nl();
        self.no_do = nd; self.stmt_start = ss;
        Ok(a)
    }
    fn command_args(&mut self) -> R<(Vec<Node>, BlockArg)> {
        let ss = std::mem::replace(&mut self.stmt_start, usize::MAX);
        let (mut a, mut b) = (vec![], BlockArg::None);
        self.arg_list(&mut a, &mut b, "")?;
        self.stmt_start = ss;
        Ok((a, b))
    }
    fn arg_list(&mut self, a: &mut Vec<Node>, b: &mut BlockArg, end: &str) -> R<()> {
        let mut kw: Vec<(Node, Node)> = vec![];
        let kline = self.line();
        loop {
            if !end.is_empty() { self.nl(); if self.op(end) { break; } }
            let line = self.line();
            if self.acc("*") { let e = self.expr()?; a.push(Node { line, k: N::Splat(Box::new(e)) }); }
            else if self.acc("**") { let e = self.unary()?; kw.push((Node { line, k: N::DSplat(Box::new(e)) }, Node { line, k: N::Nil })); }
            else if self.acc("&") { *b = if self.op(")") { let (d, i) = self.declare("&"); BlockArg::Pass(Box::new(Node { line, k: N::LVar(d, i) })) } else { BlockArg::Pass(Box::new(self.unary()?)) }; }
            else if self.op("...") && matches!(self.tk(1).t, T::Op(")")) {
                self.adv();
                let (d, i) = self.declare("..."); a.push(Node { line, k: N::Splat(Box::new(Node { line, k: N::LVar(d, i) })) });
                let (d, i) = self.declare("&..."); *b = BlockArg::Pass(Box::new(Node { line, k: N::LVar(d, i) }));
            }
            else if let T::Label(_) = self.t() { kw.push(self.label_pair()?); }
            else {
                let e = if self.kw("not") { self.not_expr()? } else { self.expr()? };
                if self.acc("=>") { self.nl(); let v = self.expr()?; kw.push((e, v)); } else { a.push(e); }
            }
            if !end.is_empty() { self.nl(); }
            if !self.acc(",") { break; }
            self.nl();
        }
        if !kw.is_empty() { a.push(Node { line: kline, k: N::Kwargs(kw) }); }
        Ok(())
    }
    fn label_pair(&mut self) -> R<(Node, Node)> {
        let line = self.line();
        let l = match self.adv() { T::Label(l) => l, _ => unreachable!() };
        let k = Node { line, k: N::Lit(Value::Sym(intern(&l))) };
        if matches!(self.t(), T::Op("," | "}" | ")" | "]")) { let v = self.ident_value(&l, line); return Ok((k, v)); }
        self.nl();
        let v = self.expr()?;
        Ok((k, v))
    }
    fn dstr(&mut self, ps: Vec<Part>) -> R<Vec<Node>> {
        let mut v = vec![];
        for p in ps {
            let line = self.line();
            match p {
                Part::S(s) => v.push(Node { line, k: str_node(&s) }),
                Part::Code(t) => {
                    let (ot, op) = (std::mem::replace(&mut self.toks, t), std::mem::replace(&mut self.p, 0));
                    let nd = std::mem::replace(&mut self.no_do, false);
                    let ss = self.stmt_start;
                    let r = self.stmts(&[]);
                    let ok = self.is(&T::Eof);
                    self.toks = ot; self.p = op; self.no_do = nd; self.stmt_start = ss;
                    v.push(r?);
                    if !ok { return self.want("}"); }
                }
            }
        }
        Ok(v)
    }
    fn primary(&mut self) -> R {
        let line = self.line();
        let start = self.p;
        let mk = |k| Ok(Node { line, k });
        let sp_after = self.toks[self.p].sp_after;
        match self.adv() {
            T::Int(i) => mk(N::Lit(Value::Int(i))),
            T::Float(f) => mk(N::Lit(Value::Float(f))),
            T::Big(b) => mk(N::Lit(crate::bigint::BigInt::parse(&b, 10).map_or(Value::Nil, |b| b.value()))),
            T::Str(ps) => {
                let mut v = self.dstr(ps)?;
                while let T::Str(ps) = self.t().clone() { self.adv(); v.extend(self.dstr(ps)?); }
                if v.len() == 1 && matches!(v[0].k, N::Str(..)) { Ok(v.pop().unwrap()) } else { mk(N::DStr(v)) }
            }
            T::XSym(s) => mk(N::Lit(Value::Sym(intern(&s)))),
            T::DSym(ps) => { let v = self.dstr(ps)?; mk(N::DSym(v)) }
            T::Regex(ps, f) => { let v = self.dstr(ps)?; mk(N::Regex(v, f, RefCell::new(None))) }
            T::Words(w, sy) => mk(N::Array(w.into_iter().map(|w| Node { line, k: if sy { N::Lit(Value::Sym(intern(&w))) } else { str_node(&w) } }).collect())),
            T::IVar(s) => mk(N::IVar(intern(&s))),
            T::CVar(s) => mk(N::CVar(intern(&s))),
            T::GVar(s) => mk(N::GVar(intern(&s))),
            T::Nth(n) => mk(N::Nth(n)),
            T::Const(s) => {
                if self.op("(") && !self.toks[self.p].sp { return self.call_rest(None, &s, false, line); }
                if matches!(self.t(), T::Str(_)) { return self.call_rest(None, &s, false, line); }
                mk(konst(None, &s))
            }
            T::Ident(name) => self.ident(name, line, start),
            T::Op("(") => {
                let nd = std::mem::replace(&mut self.no_do, false);
                let ss = self.stmt_start;
                let e = self.stmts(&[])?;
                self.exp(")")?;
                self.no_do = nd; self.stmt_start = ss;
                // keep `(a..b).foo` and `(x)` as plain nodes
                Ok(e)
            }
            T::Op("[") => { let a = self.args("]")?; self.exp("]")?; mk(N::Array(a.into_iter().map(|n| if let N::Kwargs(p) = n.k { Node { line, k: N::Hash(p) } } else { n }).collect())) }
            T::Op("{") => {
                let a = self.args("}")?; self.exp("}")?;
                match a.into_iter().next() { None => mk(N::Hash(vec![])), Some(Node { k: N::Kwargs(p), .. }) => mk(N::Hash(p)), _ => self.fail(line, "invalid hash") }
            }
            T::Op("->") => {
                self.push(true, true);
                let mut ps = Params::default();
                if self.acc("(") { ps = self.params(")")?; self.exp(")")?; } else if !self.op("{") && !self.kw("do") { ps = self.params("{")?; }
                let nd = std::mem::replace(&mut self.no_do, false);
                self.loops.push(false);
                let end = if self.acc("{") { "}" } else { self.open.push(("do", self.toks[self.p].clone())); self.expk("do")?; "end" };
                let c = self.finish_code(ps, end)?;
                let c = with_tail(c, true, true);
                self.no_do = nd; self.loops.pop();
                mk(N::Lambda(c))
            }
            T::Op("::") => { if let T::Const(s) = self.adv() { mk(konst(None, &s)) } else { self.p -= 1; self.unexpected() } }
            T::Op("..") | T::Op("...") => { self.p = start; self.range() }
            T::Op("!") | T::Op("-") | T::Op("~") | T::Op("+") => { self.p = start; self.unary() }
            T::Kw(k) => self.keyword(k, line, sp_after),
            _ => { self.p = start; self.unexpected() }
        }
    }
    fn ident(&mut self, name: String, line: u32, start: usize) -> R {
        let paren = self.op("(") && !self.toks[self.p].sp;
        if !paren { if let Some((d, i)) = self.find(&name) { return Ok(Node { line, k: N::LVar(d, i) }); } }
        if !paren && name.len() == 2 && name.starts_with('_') && name.as_bytes()[1].is_ascii_digit() {
            let n = (name.as_bytes()[1] - b'0') as usize;
            if let Some(di) = self.scopes.iter().rev().position(|s| s.block && !s.explicit) {
                let idx = self.scopes.len() - 1 - di;
                let sc = &mut self.scopes[idx];
                for i in 1..=n { let nm = format!("_{i}"); if !sc.vars.iter().any(|v| v.0 == nm) { sc.vars.push((nm, true)); } }
                sc.nump = sc.nump.max(n);
                let (d, i) = self.find(&name).unwrap();
                return Ok(Node { line, k: N::LVar(d, i) });
            }
        }
        if name == "it" && !paren && !self.can_command(false) && !self.op("{") && !self.kw("do") {
            let sc = self.scopes.last_mut().unwrap();
            if sc.block && !sc.explicit { sc.it = true; let i = self.local("it"); return Ok(Node { line, k: N::LVar(0, i) }); }
        }
        if name == "lambda" || name == "proc" {
            if self.op("{") || self.kw("do") {
                let b = { let nd = std::mem::replace(&mut self.no_do, false); let b = self.block_opt()?; self.no_do = nd; b };
                if let BlockArg::Code(c) = b { if name == "lambda" { return Ok(Node { line, k: N::Lambda(c) }); } return Ok(Node { line, k: call(None, intern("proc"), vec![], BlockArg::Code(c), true) }); }
            }
        }
        if name == "test" && start == self.stmt_start && self.can_command(false) && !self.op("(") {
            let from = self.p;
            let ss = std::mem::replace(&mut self.stmt_start, usize::MAX);
            let e = self.expr()?;
            self.stmt_start = ss;
            if let N::Bin(Op::Eq, b, _) = e.k {
                let eq = (from..self.p).rev().find(|i| self.toks[*i].t == T::Op("==")).unwrap_or(from);
                let src: String = self.src[self.toks[from].pos..self.toks[eq].pos].iter().collect();
                return Ok(Node { line, k: N::Test(b, src.trim().to_string()) });
            }
            return self.fail(line, "a test needs the form `test call == expected`");
        }
        if name == "eval" {
            let n = self.call_rest(None, &name, false, line)?;
            let N::Call(mut c) = n.k else { return Ok(n) };
            if c.args.len() != 1 || !c.simple { return Ok(Node { line, k: N::Call(c) }); }
            let mut vars: Vec<(String, u16, u16)> = vec![];
            for (d, sc) in self.scopes.iter().rev().enumerate() {
                for (i, v) in sc.vars.iter().enumerate() { if v.0.starts_with(|c: char| c.is_alphabetic() || c == '_') && !vars.iter().any(|x| x.0 == v.0) { vars.push((v.0.clone(), d as u16, i as u16)); } }
                if !sc.block { break; }
            }
            return Ok(Node { line, k: N::Eval(Box::new(c.args.pop().unwrap()), vars) });
        }
        self.call_rest(None, &name, false, line)
    }
    fn opt_value(&mut self) -> R<Option<Box<Node>>> {
        if matches!(self.t(), T::NL | T::Eof | T::Kw("if" | "unless" | "while" | "until" | "end") | T::Op("}" | ")" | ":" | "]")) { return Ok(None); }
        let ss = std::mem::replace(&mut self.stmt_start, usize::MAX);
        let v = self.rhs_list()?;
        self.stmt_start = ss;
        Ok(Some(Box::new(v)))
    }
    fn body_rescue(&mut self) -> R {
        let line = self.line();
        let body = self.stmts(&["rescue", "else", "ensure", "end"])?;
        if self.kw("end") { return Ok(body); }
        let mut rescues = vec![];
        while self.acck("rescue") {
            let mut cls = vec![]; let mut var = None;
            while !self.is(&T::NL) && !self.kw("then") && !self.op("=>") { cls.push(self.splat_or_expr()?); if !self.acc(",") { break; } }
            if self.acc("=>") { var = Some(Box::new(self.lhs_item()?)); }
            self.acck("then");
            let b = self.stmts(&["rescue", "else", "ensure", "end"])?;
            rescues.push((cls, var, b));
        }
        let els = if self.acck("else") { Some(Box::new(self.stmts(&["ensure", "end"])?)) } else { None };
        let ens = if self.acck("ensure") { Some(Box::new(self.stmts(&["end"])?)) } else { None };
        Ok(Node { line, k: N::Begin { body: Box::new(body), rescues, els, ens } })
    }
    fn cond(&mut self) -> R { let nd = std::mem::replace(&mut self.no_do, true); let c = self.expr_stmt(); self.no_do = nd; c }
    fn if_rest(&mut self, line: u32) -> R {
        let c = self.expr_stmt()?;
        self.nl(); self.acck("then");
        let t = self.stmts(&["elsif", "else", "end"])?;
        let l2 = self.line();
        let e = if self.acck("elsif") { return Ok(Node { line, k: N::If(Box::new((c, t, self.if_rest(l2)?))) }); }
            else if self.acck("else") { self.stmts(&["end"])? } else { Node { line, k: N::Nil } };
        self.expk("end")?;
        Ok(Node { line, k: N::If(Box::new((c, t, e))) })
    }
    fn keyword(&mut self, k: &'static str, line: u32, sp_after: bool) -> R {
        if matches!(k, "if" | "unless" | "while" | "until" | "case" | "begin" | "def" | "class" | "module") { let t = self.toks[self.p - 1].clone(); self.open.push((k, t)); }
        let nd = std::mem::replace(&mut self.no_do, false);
        let ss = self.stmt_start;
        let r = self.keyword2(k, line, sp_after, nd);
        self.no_do = nd; self.stmt_start = ss;
        r
    }
    fn keyword2(&mut self, k: &'static str, line: u32, _sp: bool, nd: bool) -> R {
        let mk = |k| Ok(Node { line, k });
        match k {
            "nil" => mk(N::Nil), "true" => mk(N::True), "false" => mk(N::False), "self" => mk(N::SelfV),
            "if" => self.if_rest(line),
            "unless" => {
                let c = self.expr_stmt()?; self.nl(); self.acck("then");
                let t = self.stmts(&["else", "end"])?;
                let e = if self.acck("else") { self.stmts(&["end"])? } else { Node { line, k: N::Nil } };
                self.expk("end")?;
                mk(N::If(Box::new((c, e, t))))
            }
            "while" | "until" => {
                let c = self.cond()?; self.acck("do");
                self.loops.push(true);
                let b = self.stmts(&["end"])?; self.expk("end")?;
                self.loops.pop();
                mk(N::While { cond: Box::new(c), body: Box::new(b), neg: k == "until", post: false, fast: Default::default(), jit: Default::default() })
            }
            "case" => {
                let subj = if self.is(&T::NL) { None } else { Some(Box::new(self.expr_stmt()?)) };
                self.nl();
                let mut whens = vec![];
                while self.acck("when") {
                    let mut c = vec![];
                    loop { self.nl(); c.push(self.splat_or_expr()?); if !self.acc(",") { break; } }
                    self.acck("then");
                    let b = self.stmts(&["when", "else", "end"])?;
                    whens.push((c, b));
                }
                let e = if self.acck("else") { self.stmts(&["end"])? } else { Node { line, k: N::Nil } };
                self.expk("end")?;
                mk(N::Case(subj, whens, Box::new(e)))
            }
            "begin" => {
                let b = self.body_rescue()?; self.expk("end")?;
                if let N::Begin { .. } = b.k { Ok(b) } else { mk(N::Begin { body: Box::new(b), rescues: vec![], els: None, ens: None }) }
            }
            "break" => { let v = self.opt_value()?; mk(N::Break(v, *self.loops.last().unwrap())) }
            "next" => { let v = self.opt_value()?; mk(N::Next(v, *self.loops.last().unwrap())) }
            "return" => { let v = self.opt_value()?; mk(N::Return(v)) }
            "redo" => mk(N::Redo), "retry" => mk(N::Retry),
            "yield" => {
                let a = if self.op("(") && !self.toks[self.p].sp { self.paren_args()?.0 } else if self.can_command(false) { self.command_args()?.0 } else { vec![] };
                mk(N::Yield(a))
            }
            "super" => {
                self.no_do = nd;
                let (a, b) = if self.op("(") && !self.toks[self.p].sp { let (a, b) = self.paren_args()?; (Some(a), b) } else if self.can_command(false) { let (a, b) = self.command_args()?; (Some(a), b) } else { (None, BlockArg::None) };
                if a.is_none() { self.scopes.last_mut().unwrap().zsuper = true; }
                let b = if let BlockArg::None = b { self.block_opt()? } else { b };
                mk(N::Super(a, b))
            }
            "alias" => {
                let a = self.adv(); let b = self.adv();
                let nm = |t| match t { T::Ident(s) | T::XSym(s) | T::GVar(s) => s, _ => String::new() };
                let (a, b) = (nm(a), nm(b));
                mk(call(None, intern("alias_method"), vec![Node { line, k: N::Lit(Value::Sym(intern(&a))) }, Node { line, k: N::Lit(Value::Sym(intern(&b))) }], BlockArg::None, true))
            }
            "def" => self.def(line),
            "class" | "module" => {
                if k == "class" && self.acc("<<") {
                    self.expr()?;
                    let c = self.scoped_body()?;
                    return mk(N::SClass(c));
                }
                let name = match self.adv() { T::Const(s) => s, _ => { self.p -= 1; return self.want("class name"); } };
                let sup = if self.acc("<") { Some(Box::new(self.expr()?)) } else { None };
                let c = self.scoped_body()?;
                mk(N::Class(intern(&name), sup, c, k == "module"))
            }
            "not" => { let e = self.expr()?; mk(N::Not(Box::new(e))) }
            "defined?" => { self.p -= 1; self.unary() }
            _ => { self.p -= 1; self.unexpected() }
        }
    }
    fn scoped_body(&mut self) -> R<Rc<Code>> {
        let level = std::mem::replace(&mut self.class_level, self.open.len());
        self.push(false, true); self.loops.push(false);
        let c = self.finish_code(Params::default(), "end");
        self.class_level = level;
        self.loops.pop();
        c
    }
    fn def(&mut self, line: u32) -> R {
        let mut single = false;
        let mut name = match self.adv() { T::Ident(s) | T::Const(s) => s, T::Kw(k) => k.to_string(), T::Label(s) => s, _ => { self.p -= 1; return self.unexpected(); } };
        if self.op(".") { self.adv(); single = true; name = match self.adv() { T::Ident(s) | T::Const(s) => s, T::Kw(k) => k.to_string(), _ => { self.p -= 1; return self.unexpected(); } }; }
        self.push(false, true); self.loops.push(false);
        let ps = if self.acc("(") { let p = self.params(")")?; self.exp(")")?; p } else if self.is(&T::NL) || self.op("=") { Params::default() } else { self.params("\n")? };
        let sym = intern(&name);
        let c = if self.acc("=") {
            self.nl();
            let body = self.stmt()?;
            // reuse the regular path by finishing by hand
            let save = (std::mem::take(&mut self.toks), self.p);
            self.toks = vec![Tok { t: T::Kw("end"), sp: true, sp_after: true, line, pos: 0 }, Tok { t: T::Eof, sp: true, sp_after: true, line, pos: 0 }]; self.p = 0;
            let c = self.finish_code(ps, "end");
            self.toks = save.0; self.p = save.1;
            let mut c = Rc::try_unwrap(c?).ok().unwrap();
            c.body = body;
            Rc::new(c)
        } else { self.finish_code(ps, "end")? };
        self.loops.pop();
        Ok(Node { line, k: N::Def(single, sym, with_tail(c, true, false)) })
    }
}

fn with_tail(c: Rc<Code>, ret: bool, nxt: bool) -> Rc<Code> { match Rc::try_unwrap(c) { Ok(mut c) => { let b = std::mem::replace(&mut c.body, Node { line: 0, k: N::Nil }); c.body = tail(b, ret, nxt); Rc::new(c) } Err(c) => c } }

/// Turns `return x` and `next x` at the end of a body into plain values, and guards like `next if a` into a branch.
/// The result is the same, but nothing has to leave the body early.
fn tail(n: Node, ret: bool, nxt: bool) -> Node {
    let line = n.line;
    let jump = |n: &Node| match &n.k { N::Return(_) => ret, N::Next(_, false) => nxt, N::Seq(l) => matches!(l.last(), Some(Node { k: N::Return(_), .. }) if ret) || matches!(l.last(), Some(Node { k: N::Next(_, false), .. }) if nxt), _ => false };
    let k = match n.k {
        N::Return(v) if ret => return v.map_or(Node { line, k: N::Nil }, |v| *v),
        N::Next(v, false) if nxt => return v.map_or(Node { line, k: N::Nil }, |v| *v),
        N::If(b) => { let (c, x, y) = *b; N::If(Box::new((c, tail(x, ret, nxt), tail(y, ret, nxt)))) }
        N::Seq(mut l) => {
            let guard = l.iter().take(l.len() - 1).position(|s| matches!(&s.k, N::If(b) if jump(&b.1) && matches!(b.2.k, N::Nil) || jump(&b.2) && matches!(b.1.k, N::Nil)));
            if let Some(i) = guard {
                let rest = l.split_off(i + 1); let g = l.pop().unwrap(); let gl = g.line;
                let rest = tail(Node { line: rest[0].line, k: N::Seq(rest) }, ret, nxt);
                let N::If(b) = g.k else { unreachable!() }; let (c, x, y) = *b;
                let (x, y) = if jump(&x) { (tail(x, ret, nxt), rest) } else { (rest, tail(y, ret, nxt)) };
                l.push(Node { line: gl, k: N::If(Box::new((c, x, y))) });
            } else { let x = l.pop().unwrap(); l.push(tail(x, ret, nxt)); }
            if l.len() == 1 { return l.pop().unwrap(); }
            N::Seq(l)
        }
        k => k,
    };
    Node { line, k }
}

fn hot(recv: &Option<Node>, name: Id, args: &[Node], simple: bool, safe: bool, blk: &BlockArg) -> bool {
    let sum = |r: &Node| matches!(&r.k, N::Idx(b, _) if matches!(b.1.k, N::Range(..)));
    matches!(recv, Some(r) if !(sum(r) && matches!(name.0, s::size | s::length | s::sum))) && simple && !safe && matches!(blk, BlockArg::None) && crate::hot::is_hot(name, args.len())
}
/// Plain arguments followed by `name: value` pairs only.
fn kwfast(a: &[Node]) -> bool {
    let Some((l, r)) = a.split_last() else { return false };
    matches!(&l.k, N::Kwargs(p) if p.iter().all(|x| matches!(x.0.k, N::Lit(Value::Sym(_))))) && r.iter().all(|x| !matches!(x.k, N::Splat(_)))
}
fn str_node(s: &str) -> N { N::Str(s.into(), Value::frozen(s)) }
fn call(recv: Option<Node>, name: Id, args: Vec<Node>, blk: BlockArg, parens: bool) -> N {
    let simple = args.iter().all(|a| !matches!(a.k, N::Splat(_) | N::Kwargs(_)));
    N::Call(Box::new(Call { hot: hot(&recv, name, &args, simple, false, &blk), recv, name, kwfast: kwfast(&args), args, simple, blk, safe: false, parens, site: Site::default(), kw: Default::default() }))
}
fn konst(scope: Option<Node>, n: &str) -> N { N::Const(scope.map(Box::new), intern(n), Cell::new(0), RefCell::new(Value::Nil)) }
fn set_value(t: &mut Node, v: Node) {
    match &mut t.k {
        N::LAsgn(_, _, b) | N::IAsgn(_, b) | N::GAsgn(_, b) | N::CVAsgn(_, b) | N::CAsgn(_, b) => **b = v,
        N::AttrAsgn(b, ..) => b.1 = v, N::IdxAsgn(b) => b.2 = v, _ => unreachable!(),
    }
}
fn show_op(o: &str) -> &'static str { match o { ")" => ")", "]" => "]", _ => "}" } }
fn show(t: &T) -> String {
    match t { T::NL => "end of line".into(), T::Eof => "end of file".into(), T::Kw(k) => format!("'{k}'"), T::Op(k) => format!("'{k}'"), T::Ident(s) | T::Const(s) => format!("'{s}'"), T::Label(s) => format!("'{s}:'"), T::Str(_) => "a string".into(), x => format!("{x:?}") }
}
