//! IR estructurado común para compilar exactamente las mismas cargas a las
//! tres ISAs prototipo (pila, registros y acumulador).

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Lt,
    Le,
}

#[derive(Clone, Debug)]
pub enum Expr {
    ConstI32(i32),
    ConstF64(f64),
    Local(u8),
    Upval(u8),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Call { func: u16, args: Vec<Expr> },
    CallValue { callee: Box<Expr>, args: Vec<Expr> },
    NewObj3([Box<Expr>; 3]),
    GetField { obj: Box<Expr>, slot: u8 },
    NewArray,
    ArrayLen(Box<Expr>),
    ArrayGet { arr: Box<Expr>, idx: Box<Expr> },
    MakeClosure { func: u16, captures: Vec<u8> },
}

#[derive(Clone, Debug)]
pub enum Stmt {
    SetLocal(u8, Expr),
    SetUpval(u8, Expr),
    ArrayPush {
        arr: u8,
        val: Expr,
    },
    ArraySort {
        arr: u8,
        cmp_func: u16,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    Return(Expr),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct IrFunction {
    pub param_count: u8,
    pub local_count: u8,
    /// Locales marcados para vivir en una celda capturable por closures.
    pub boxed_locals: Vec<u8>,
    pub upvalue_count: u8,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct IrModule {
    pub functions: Vec<IrFunction>,
    pub entry: u16,
}

pub fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}
