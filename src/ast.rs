//! Syntax tree with local variables already resolved to (depth, slot).
use crate::value::{s, Id, Method, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Node { pub line: u32, pub k: N }

/// Inline cache per call site: class and version for which `m` is valid.
#[derive(Default)]
pub struct Site { pub key: Cell<(u32, u32)>, /// no script method, the core has to do it
    pub core: Cell<bool>, /// how often `Interp::calc` could not help here
    pub miss: Cell<u8>, /// name and position of the attribute that was read here, the name is 0 for none
    pub field: Cell<(u32, u32)>, pub m: RefCell<Option<Rc<Method>>> }

pub enum BlockArg { None, Code(Rc<Code>), Pass(Box<Node>) }

pub struct Call { pub recv: Option<Node>, pub name: Id, pub args: Vec<Node>, pub simple: bool, pub blk: BlockArg, pub safe: bool, pub parens: bool, pub kwfast: bool, pub hot: bool, pub site: Site, /// method, places of the arguments and keywords left to their defaults, see `Interp::kw_plan`
    pub kw: RefCell<Option<Box<(Rc<Method>, Vec<u16>, Vec<usize>)>>> }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op { Add, Sub, Mul, Div, Mod, Lt, Gt, Le, Ge, Eq, Ne, Shl, Shr, And, Or, Xor }

pub enum N {
    Nil, True, False, SelfV, Lit(Value), Str(Rc<str>, Value), DStr(Vec<Node>), DSym(Vec<Node>),
    Regex(Vec<Node>, String, RefCell<Option<Value>>),
    Array(Vec<Node>), Hash(Vec<(Node, Node)>), DSplat(Box<Node>), Splat(Box<Node>), Kwargs(Vec<(Node, Node)>),
    Range(Option<Box<Node>>, Option<Box<Node>>, bool),
    LVar(u16, u16), LAsgn(u16, u16, Box<Node>), IVar(Id), IAsgn(Id, Box<Node>), GVar(Id), GAsgn(Id, Box<Node>),
    CVar(Id), CVAsgn(Id, Box<Node>), Nth(usize),
    Const(Option<Box<Node>>, Id, Cell<u32>, RefCell<Value>), CAsgn(Id, Box<Node>),
    Call(Box<Call>), Bin(Op, Box<(Node, Node)>, Site), Idx(Box<(Node, Node)>, Site),
    /// `[a, b].max` or `.min` without building the list
    MinMax(bool, Box<(Node, Node)>, Site),
    Super(Option<Vec<Node>>, BlockArg), Yield(Vec<Node>),
    And(Box<(Node, Node)>), Or(Box<(Node, Node)>), Not(Box<Node>), Defined(Box<Node>),
    If(Box<(Node, Node, Node)>), While { cond: Box<Node>, body: Box<Node>, neg: bool, post: bool, fast: std::cell::OnceCell<Option<crate::intloop::IntLoop>>, jit: crate::jit::Unit },
    Case(Option<Box<Node>>, Vec<(Vec<Node>, Node)>, Box<Node>),
    Seq(Vec<Node>), MAsgn(Vec<Node>, Box<Node>), MLhs(Vec<Node>), Placeholder,
    /// Receiver, value and the name without `=`, then the name with it
    AttrAsgn(Box<(Node, Node, Site, Id)>, Id, bool), IdxAsgn(Box<(Node, Vec<Node>, Node)>),
    OpAsgn(Box<(Node, Node)>, Id), OrAsgn(Box<(Node, Node)>), AndAsgn(Box<(Node, Node)>),
    Begin { body: Box<Node>, rescues: Vec<(Vec<Node>, Option<Box<Node>>, Node)>, els: Option<Box<Node>>, ens: Option<Box<Node>> },
    Break(Option<Box<Node>>, bool), Next(Option<Box<Node>>, bool), Return(Option<Box<Node>>), Redo, Retry,
    Def(bool, Id, Rc<Code>), Class(Id, Option<Box<Node>>, Rc<Code>, bool), SClass(Rc<Code>),
    Lambda(Rc<Code>), /// Text for `eval` and the local variables it can see
    Eval(Box<Node>, Vec<(String, u16, u16)>), Test(Box<(Node, Node)>, String),
}

pub enum PT { Slot(u16), Nested(Vec<PT>), Rest(Option<u16>) }

#[derive(Default)]
pub struct Params {
    pub req: Vec<PT>, pub opt: Vec<(u16, Node)>, pub rest: Option<Option<u16>>, pub post: Vec<PT>,
    pub kw: Vec<(Id, u16, Option<Node>, bool)>, pub kwrest: Option<u16>, pub block: Option<u16>,
    /// Number of required parameters if there is nothing else and all are simple.
    pub plain: Option<usize>, pub trailing_comma: bool,
    /// Slots of all positional parameters in order, if there are no others and none is nested.
    pub slots: Option<Vec<u16>>,
}
pub struct Code { pub params: Params, pub body: Node, pub nslots: usize, pub zsuper: bool,
    /// Contains no block and no lambda, so nobody can keep a reference to a running call.
    pub leaf: bool,
    /// The body only calculates: 1 with an integer as result, 2 with true or false. `Interp::calc` can do it without a call.
    pub pure: u8,
    /// Machine code, for a wanted and an unwanted result
    pub jit: [crate::jit::Unit; 2], /// Machine code for the rest of an iterator whose block this is
    pub rest: crate::jit::Rest }
impl Code {
    pub fn kind(body: &Node) -> u8 { if is_int(body) { 1 } else if is_bool(body) { 2 } else { 0 } }
}
/// Forms that `Interp::calc` understands. Whether the values really are integers shows when it runs.
fn is_int(n: &Node) -> bool {
    match &n.k {
        N::LVar(..) | N::IVar(_) | N::Lit(Value::Int(_)) => true,
        N::Bin(op, b, _) => !matches!(op, Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne | Op::Shl | Op::Shr) && is_int(&b.0) && is_int(&b.1),
        N::MinMax(_, b, _) => is_int(&b.0) && is_int(&b.1),
        N::Idx(b, _) => matches!(b.0.k, N::LVar(..)) && is_int(&b.1),
        N::If(b) => is_bool(&b.0) && is_int(&b.1) && is_int(&b.2),
        N::OrAsgn(b) => matches!(b.0.k, N::IAsgn(..)),
        N::Call(c) => is_call(c) || c.name.0 == s::abs && c.simple && c.args.is_empty() && matches!(c.blk, BlockArg::None) && matches!(&c.recv, Some(r) if is_int(r)),
        _ => false,
    }
}
fn is_call(c: &Call) -> bool { c.simple && !c.safe && matches!(c.blk, BlockArg::None) && c.recv.as_ref().map_or(true, |r| matches!(r.k, N::LVar(..) | N::SelfV)) && c.args.iter().all(is_int) }
fn is_bool(n: &Node) -> bool {
    match &n.k {
        N::Bin(op, b, _) => matches!(op, Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne) && is_int(&b.0) && is_int(&b.1),
        N::And(b) | N::Or(b) => is_bool(&b.0) && is_bool(&b.1), N::Not(e) => is_bool(e), N::True | N::False => true, N::Call(c) => is_call(c), _ => false,
    }
}
