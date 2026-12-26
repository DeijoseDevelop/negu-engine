//! Árbol sintáctico abstracto (AST) de ECMAScript con spans de origen (§08).

use crate::span::Span;

#[derive(Clone, Debug)]
pub struct Script {
    pub strict: bool,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Empty,
    Block(Vec<Stmt>),
    VarDecl {
        kind: VarKind,
        decls: Vec<VarDeclarator>,
    },
    FunctionDecl(Function),
    ClassDecl(ClassDef),
    Expr(Expr),
    If {
        cond: Expr,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
    },
    While {
        cond: Expr,
        body: Box<Stmt>,
    },
    DoWhile {
        body: Box<Stmt>,
        cond: Expr,
    },
    For {
        init: Option<ForInit>,
        cond: Option<Expr>,
        update: Option<Expr>,
        body: Box<Stmt>,
    },
    ForIn {
        left: ForEachLeft,
        right: Expr,
        body: Box<Stmt>,
    },
    ForOf {
        left: ForEachLeft,
        right: Expr,
        body: Box<Stmt>,
        is_await: bool,
    },
    Switch {
        discriminant: Expr,
        cases: Vec<SwitchCase>,
    },
    Try {
        block: Vec<Stmt>,
        catch: Option<CatchClause>,
        finally: Option<Vec<Stmt>>,
    },
    Throw(Expr),
    Return(Option<Expr>),
    Break(Option<String>),
    Continue(Option<String>),
    Labeled {
        label: String,
        body: Box<Stmt>,
    },
    Import {
        specifiers: Vec<ImportSpec>,
        source: String,
    },
    Export(ExportKind),
    Debugger,
}

#[derive(Clone, Debug)]
pub enum ImportSpec {
    Default(String),
    Named { imported: String, local: String },
    Namespace(String),
}

#[derive(Clone, Debug)]
pub enum ExportKind {
    Named {
        decl: Option<Box<Stmt>>,
        specifiers: Vec<(String, String)>,
        source: Option<String>,
    },
    DefaultExpr(Expr),
    DefaultFn(Function),
    AllFrom(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarKind {
    Var,
    Let,
    Const,
}

#[derive(Clone, Debug)]
pub struct VarDeclarator {
    pub pattern: Pattern,
    pub init: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ForInit {
    Var {
        kind: VarKind,
        decls: Vec<VarDeclarator>,
    },
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub enum ForEachLeft {
    Var { kind: VarKind, pattern: Pattern },
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct SwitchCase {
    pub test: Option<Expr>,
    pub consequent: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CatchClause {
    pub param: Option<Pattern>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: Option<String>,
    pub params: Vec<Param>,
    pub body: Vec<Stmt>,
    pub is_arrow: bool,
    pub is_expr_body: bool,
    pub is_generator: bool,
    pub is_async: bool,
    pub strict: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub pattern: Pattern,
    pub default: Option<Expr>,
    pub is_rest: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClassDef {
    pub name: Option<String>,
    pub super_class: Option<Box<Expr>>,
    pub methods: Vec<ClassMethod>,
    pub fields: Vec<ClassField>,
    pub static_blocks: Vec<Vec<Stmt>>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClassField {
    pub key: PropKey,
    pub is_static: bool,
    pub is_private: bool,
    pub init: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClassMethod {
    pub key: PropKey,
    pub is_static: bool,
    pub is_private: bool,
    pub is_constructor: bool,
    /// `0` = método, `1` = getter, `2` = setter.
    pub accessor_kind: u8,
    pub func: Function,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
    Ident(String),
    Array(Vec<Option<ArrayPatElem>>),
    Object(Vec<ObjectPatProp>),
}

#[derive(Clone, Debug)]
pub struct ArrayPatElem {
    pub pattern: Pattern,
    pub default: Option<Expr>,
    pub is_rest: bool,
}

#[derive(Clone, Debug)]
pub struct ObjectPatProp {
    pub key: PropKey,
    pub value: Pattern,
    pub default: Option<Expr>,
    pub is_rest: bool,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

/// Cadena literal en UTF-16 exacto (preserva *lone surrogates*).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsLitStr(pub Vec<u16>);

#[derive(Clone, Debug)]
pub enum PropKey {
    Ident(String),
    String(JsLitStr),
    Number(f64),
    Computed(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct ObjectProp {
    pub key: PropKey,
    pub value: Expr,
    pub is_method: bool,
    pub is_spread: bool,
    /// `0` = dato/método, `1` = getter, `2` = setter (`op::DEF_METHOD`).
    pub accessor_kind: u8,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CallArg {
    pub expr: Expr,
    pub is_spread: bool,
}

#[derive(Clone, Debug)]
pub enum ArrayElem {
    Hole,
    Expr(Expr),
    Spread(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Pos,
    Not,
    BitNot,
    Typeof,
    Void,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    InstanceOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicalOp {
    And,
    Or,
    Nullish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
    And,
    Or,
    Nullish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOp {
    Inc,
    Dec,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    BigInt(String),
    String(JsLitStr),
    RegExp {
        pattern: JsLitStr,
        flags: String,
    },
    This,
    SuperCall {
        args: Vec<CallArg>,
    },
    SuperMember {
        property: String,
    },
    SuperIndex {
        index: Box<Expr>,
    },
    Ident(String),
    Array(Vec<ArrayElem>),
    Object(Vec<ObjectProp>),
    Function(Box<Function>),
    Class(Box<ClassDef>),
    Template {
        quasis: Vec<JsLitStr>,
        exprs: Vec<Expr>,
    },
    TaggedTemplate {
        tag: Box<Expr>,
        quasis: Vec<JsLitStr>,
        raw_quasis: Vec<JsLitStr>,
        exprs: Vec<Expr>,
    },
    OptionalChain {
        base: Box<Expr>,
        ops: Vec<OptionalOp>,
    },
    Member {
        object: Box<Expr>,
        property: String,
    },
    PrivateMember {
        object: Box<Expr>,
        name: String,
    },
    PrivateIn {
        name: String,
        object: Box<Expr>,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    New {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    Unary {
        op: UnaryOp,
        arg: Box<Expr>,
    },
    Update {
        op: UpdateOp,
        prefix: bool,
        arg: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Logical {
        op: LogicalOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Conditional {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    Assign {
        op: AssignOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Yield {
        value: Option<Box<Expr>>,
        delegate: bool,
    },
    Await(Box<Expr>),
    Sequence(Vec<Expr>),
}

#[derive(Clone, Debug)]
pub enum OptionalOp {
    Member { property: String, optional: bool },
    PrivateMember { name: String, optional: bool },
    Index { index: Expr, optional: bool },
    Call { args: Vec<CallArg>, optional: bool },
}
