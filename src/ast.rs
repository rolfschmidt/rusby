//! Syntax tree with local variables already resolved to (depth, slot).
use crate::value::{Id, Method, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Node { pub line: u32, pub k: N }

/// Inline cache per call site: class and version for which `m` is valid.
#[derive(Default)]
pub struct Site { pub key: Cell<(u32, u32)>, /// no script method, the core has to do it
    pub core: Cell<bool>, /// how often `Interp::calc` could not help here
    pub miss: Cell<u8>, pub m: RefCell<Option<Rc<Method>>> }

pub enum BlockArg { None, Code(Rc<Code>), Pass(Box<Node>) }

pub struct Call { pub recv: Option<Node>, pub name: Id, pub args: Vec<Node>, pub simple: bool, pub blk: BlockArg, pub safe: bool, pub parens: bool, pub kwfast: bool, pub hot: bool, pub site: Site }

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
    If(Box<(Node, Node, Node)>), While { cond: Box<Node>, body: Box<Node>, neg: bool, post: bool, fast: std::cell::OnceCell<Option<crate::intloop::IntLoop>> },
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
    pub leaf: bool }
