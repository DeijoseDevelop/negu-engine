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
    pub is_shorthand: bool,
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
    NewTarget,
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

fn push_pattern_exprs(pat: &mut Pattern, exprs: &mut Vec<Expr>) {
    let mut stack = vec![core::mem::replace(
        &mut pat.kind,
        PatternKind::Ident(String::new()),
    )];
    while let Some(kind) = stack.pop() {
        match kind {
            PatternKind::Ident(_) => {}
            PatternKind::Array(elems) => {
                for mut elem in elems.into_iter().flatten() {
                    if let Some(d) = elem.default.take() {
                        exprs.push(d);
                    }
                    stack.push(elem.pattern.kind);
                }
            }
            PatternKind::Object(props) => {
                for mut prop in props {
                    if let PropKey::Computed(e) = prop.key {
                        exprs.push(*e);
                    }
                    if let Some(d) = prop.default.take() {
                        exprs.push(d);
                    }
                    stack.push(prop.value.kind);
                }
            }
        }
    }
}

fn push_function_children(mut func: Function, exprs: &mut Vec<Expr>, stmts: &mut Vec<Stmt>) {
    for mut p in func.params.drain(..) {
        push_pattern_exprs(&mut p.pattern, exprs);
        if let Some(d) = p.default.take() {
            exprs.push(d);
        }
    }
    stmts.append(&mut func.body);
}

fn push_class_children(mut cls: ClassDef, exprs: &mut Vec<Expr>, stmts: &mut Vec<Stmt>) {
    if let Some(sc) = cls.super_class.take() {
        exprs.push(*sc);
    }
    for m in cls.methods.drain(..) {
        if let PropKey::Computed(e) = m.key {
            exprs.push(*e);
        }
        push_function_children(m.func, exprs, stmts);
    }
    for mut f in cls.fields.drain(..) {
        if let PropKey::Computed(e) = f.key {
            exprs.push(*e);
        }
        if let Some(init) = f.init.take() {
            exprs.push(init);
        }
    }
    for blk in cls.static_blocks.drain(..) {
        stmts.extend(blk);
    }
}

fn drain_expr_children(kind: ExprKind, exprs: &mut Vec<Expr>, stmts: &mut Vec<Stmt>) {
    match kind {
        ExprKind::Undefined
        | ExprKind::Null
        | ExprKind::Bool(_)
        | ExprKind::Number(_)
        | ExprKind::BigInt(_)
        | ExprKind::String(_)
        | ExprKind::RegExp { .. }
        | ExprKind::This
        | ExprKind::NewTarget
        | ExprKind::SuperMember { .. }
        | ExprKind::Ident(_) => {}
        ExprKind::SuperCall { args } => {
            for a in args {
                exprs.push(a.expr);
            }
        }
        ExprKind::SuperIndex { index } => exprs.push(*index),
        ExprKind::Array(elems) => {
            for el in elems {
                match el {
                    ArrayElem::Hole => {}
                    ArrayElem::Expr(e) | ArrayElem::Spread(e) => exprs.push(e),
                }
            }
        }
        ExprKind::Object(props) => {
            for p in props {
                if let PropKey::Computed(e) = p.key {
                    exprs.push(*e);
                }
                exprs.push(p.value);
            }
        }
        ExprKind::Function(f) => push_function_children(*f, exprs, stmts),
        ExprKind::Class(c) => push_class_children(*c, exprs, stmts),
        ExprKind::Template { exprs: es, .. } | ExprKind::Sequence(es) => exprs.extend(es),
        ExprKind::TaggedTemplate { tag, exprs: es, .. } => {
            exprs.push(*tag);
            exprs.extend(es);
        }
        ExprKind::OptionalChain { base, ops } => {
            exprs.push(*base);
            for op in ops {
                match op {
                    OptionalOp::Member { .. } | OptionalOp::PrivateMember { .. } => {}
                    OptionalOp::Index { index, .. } => exprs.push(index),
                    OptionalOp::Call { args, .. } => {
                        for a in args {
                            exprs.push(a.expr);
                        }
                    }
                }
            }
        }
        ExprKind::Member { object, .. }
        | ExprKind::PrivateMember { object, .. }
        | ExprKind::PrivateIn { object, .. } => exprs.push(*object),
        ExprKind::Index { object, index } => {
            exprs.push(*object);
            exprs.push(*index);
        }
        ExprKind::Call { callee, args } | ExprKind::New { callee, args } => {
            exprs.push(*callee);
            for a in args {
                exprs.push(a.expr);
            }
        }
        ExprKind::Unary { arg, .. } | ExprKind::Update { arg, .. } | ExprKind::Await(arg) => {
            exprs.push(*arg)
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Logical { left, right, .. }
        | ExprKind::Assign { left, right, .. } => {
            exprs.push(*left);
            exprs.push(*right);
        }
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } => {
            exprs.push(*cond);
            exprs.push(*then_expr);
            exprs.push(*else_expr);
        }
        ExprKind::Yield { value, .. } => {
            if let Some(e) = value {
                exprs.push(*e);
            }
        }
    }
}

fn drain_stmt_children(kind: StmtKind, exprs: &mut Vec<Expr>, stmts: &mut Vec<Stmt>) {
    match kind {
        StmtKind::Empty
        | StmtKind::Debugger
        | StmtKind::Break(_)
        | StmtKind::Continue(_)
        | StmtKind::Import { .. } => {}
        StmtKind::Block(b) => stmts.extend(b),
        StmtKind::VarDecl { decls, .. } => {
            for mut d in decls {
                push_pattern_exprs(&mut d.pattern, exprs);
                if let Some(init) = d.init.take() {
                    exprs.push(init);
                }
            }
        }
        StmtKind::FunctionDecl(f) => push_function_children(f, exprs, stmts),
        StmtKind::ClassDecl(c) => push_class_children(c, exprs, stmts),
        StmtKind::Expr(e) | StmtKind::Throw(e) => exprs.push(e),
        StmtKind::Return(opt) => {
            if let Some(e) = opt {
                exprs.push(e);
            }
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            exprs.push(cond);
            stmts.push(*then_branch);
            if let Some(el) = else_branch {
                stmts.push(*el);
            }
        }
        StmtKind::While { cond, body } => {
            exprs.push(cond);
            stmts.push(*body);
        }
        StmtKind::DoWhile { body, cond } => {
            stmts.push(*body);
            exprs.push(cond);
        }
        StmtKind::For {
            init,
            cond,
            update,
            body,
        } => {
            if let Some(init) = init {
                match init {
                    ForInit::Var { decls, .. } => {
                        for mut d in decls {
                            push_pattern_exprs(&mut d.pattern, exprs);
                            if let Some(i) = d.init.take() {
                                exprs.push(i);
                            }
                        }
                    }
                    ForInit::Expr(e) => exprs.push(e),
                }
            }
            if let Some(c) = cond {
                exprs.push(c);
            }
            if let Some(u) = update {
                exprs.push(u);
            }
            stmts.push(*body);
        }
        StmtKind::ForIn { left, right, body }
        | StmtKind::ForOf {
            left, right, body, ..
        } => {
            match left {
                ForEachLeft::Var { mut pattern, .. } => push_pattern_exprs(&mut pattern, exprs),
                ForEachLeft::Expr(e) => exprs.push(e),
            }
            exprs.push(right);
            stmts.push(*body);
        }
        StmtKind::Switch {
            discriminant,
            cases,
        } => {
            exprs.push(discriminant);
            for case in cases {
                if let Some(t) = case.test {
                    exprs.push(t);
                }
                stmts.extend(case.consequent);
            }
        }
        StmtKind::Try {
            block,
            catch,
            finally,
        } => {
            stmts.extend(block);
            if let Some(mut c) = catch {
                if let Some(mut p) = c.param.take() {
                    push_pattern_exprs(&mut p, exprs);
                }
                stmts.extend(c.body);
            }
            if let Some(f) = finally {
                stmts.extend(f);
            }
        }
        StmtKind::Labeled { body, .. } => stmts.push(*body),
        StmtKind::Export(exp) => match exp {
            ExportKind::Named { decl, .. } => {
                if let Some(d) = decl {
                    stmts.push(*d);
                }
            }
            ExportKind::DefaultExpr(e) => exprs.push(e),
            ExportKind::DefaultFn(f) => push_function_children(f, exprs, stmts),
            ExportKind::AllFrom(_) => {}
        },
    }
}

fn drop_ast_iteratively(mut exprs: Vec<Expr>, mut stmts: Vec<Stmt>) {
    while !exprs.is_empty() || !stmts.is_empty() {
        while let Some(mut e) = exprs.pop() {
            let kind = core::mem::replace(&mut e.kind, ExprKind::Undefined);
            drain_expr_children(kind, &mut exprs, &mut stmts);
        }
        while let Some(mut s) = stmts.pop() {
            let kind = core::mem::replace(&mut s.kind, StmtKind::Empty);
            drain_stmt_children(kind, &mut exprs, &mut stmts);
        }
    }
}

impl Expr {
    #[inline]
    pub fn take_kind(&mut self) -> ExprKind {
        core::mem::replace(&mut self.kind, ExprKind::Undefined)
    }
}

impl Drop for Expr {
    fn drop(&mut self) {
        if matches!(
            self.kind,
            ExprKind::Undefined
                | ExprKind::Null
                | ExprKind::Bool(_)
                | ExprKind::Number(_)
                | ExprKind::BigInt(_)
                | ExprKind::String(_)
                | ExprKind::RegExp { .. }
                | ExprKind::This
                | ExprKind::NewTarget
                | ExprKind::SuperMember { .. }
                | ExprKind::Ident(_)
        ) {
            return;
        }
        let kind = core::mem::replace(&mut self.kind, ExprKind::Undefined);
        let mut exprs = Vec::new();
        let mut stmts = Vec::new();
        drain_expr_children(kind, &mut exprs, &mut stmts);
        drop_ast_iteratively(exprs, stmts);
    }
}

impl Drop for Stmt {
    fn drop(&mut self) {
        if matches!(
            self.kind,
            StmtKind::Empty
                | StmtKind::Debugger
                | StmtKind::Break(_)
                | StmtKind::Continue(_)
                | StmtKind::Import { .. }
        ) {
            return;
        }
        let kind = core::mem::replace(&mut self.kind, StmtKind::Empty);
        let mut exprs = Vec::new();
        let mut stmts = Vec::new();
        drain_stmt_children(kind, &mut exprs, &mut stmts);
        drop_ast_iteratively(exprs, stmts);
    }
}
