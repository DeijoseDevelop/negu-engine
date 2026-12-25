//! HIR / análisis léxico de ámbitos para `negu-compiler` (`ADR-0012`, §08):
//! hoisting de `var`/`function`, TDZ para `let`/`const` y detección de
//! variables capturadas por closures (para promover solo las capturadas a
//! `UpvalueCell`).

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::*;

/// Metadatos de ámbito recolectados para una función o script completo.
#[derive(Clone, Debug, Default)]
pub struct FnScopeInfo {
    /// Variables declaradas con `var` / `let` / `const` / parámetros / funciones
    /// en este frame que deben promoverse a `UpvalueCell` porque una función
    /// anidada las referencia.
    pub captured: BTreeSet<String>,
    /// Variables declaradas con `var` o `function` elevadas (*hoisted*) al
    /// principio de la función/script.
    pub hoisted_vars: BTreeSet<String>,
    /// Declaraciones `function` en el nivel superior de esta función.
    pub hoisted_funcs: Vec<String>,
}

/// Mapa de análisis por función (indexado por orden de visita en preorder,
/// coincidiendo con el codegen).
pub struct ScopeAnalysis {
    pub fn_captured: Vec<BTreeSet<String>>,
    pub fn_uses_args: Vec<bool>,
}

pub fn analyze_script(script: &Script) -> ScopeAnalysis {
    let mut analyzer = Analyzer::new();
    analyzer.push_fn(false);
    analyzer.collect_hoisted(&script.body);
    for stmt in &script.body {
        analyzer.visit_stmt(stmt);
    }
    let (root_captured, root_uses_args) = analyzer.pop_fn();
    let mut out = vec![root_captured];
    out.extend(analyzer.finished);
    let mut uses_args = vec![root_uses_args];
    uses_args.extend(analyzer.finished_uses_args);
    ScopeAnalysis {
        fn_captured: out,
        fn_uses_args: uses_args,
    }
}

/// Recolecta solo nombres de `var` y `function` hoisted de una lista de
/// sentencias (sin descender a funciones anidadas).
pub fn collect_hoisted_vars(stmts: &[Stmt]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut vars = BTreeSet::new();
    let mut funcs = BTreeSet::new();
    for s in stmts {
        collect_hoisted_stmt(s, &mut vars, &mut funcs);
    }
    (vars, funcs)
}

fn collect_hoisted_stmt(stmt: &Stmt, vars: &mut BTreeSet<String>, funcs: &mut BTreeSet<String>) {
    match &stmt.kind {
        StmtKind::VarDecl {
            kind: VarKind::Var,
            decls,
        } => {
            for d in decls {
                collect_pattern_names(&d.pattern, vars);
            }
        }
        StmtKind::FunctionDecl(f) => {
            if let Some(n) = &f.name {
                funcs.insert(n.clone());
                vars.insert(n.clone());
            }
        }
        StmtKind::Block(b) => {
            for s in b {
                collect_hoisted_stmt(s, vars, funcs);
            }
        }
        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_hoisted_stmt(then_branch, vars, funcs);
            if let Some(e) = else_branch {
                collect_hoisted_stmt(e, vars, funcs);
            }
        }
        StmtKind::While { body, .. }
        | StmtKind::DoWhile { body, .. }
        | StmtKind::Labeled { body, .. } => collect_hoisted_stmt(body, vars, funcs),
        StmtKind::For { init, body, .. } => {
            if let Some(ForInit::Var {
                kind: VarKind::Var,
                decls,
            }) = init
            {
                for d in decls {
                    collect_pattern_names(&d.pattern, vars);
                }
            }
            collect_hoisted_stmt(body, vars, funcs);
        }
        StmtKind::ForIn { left, body, .. } | StmtKind::ForOf { left, body, .. } => {
            if let ForEachLeft::Var {
                kind: VarKind::Var,
                pattern,
            } = left
            {
                collect_pattern_names(pattern, vars);
            }
            collect_hoisted_stmt(body, vars, funcs);
        }
        StmtKind::Switch { cases, .. } => {
            for c in cases {
                for s in &c.consequent {
                    collect_hoisted_stmt(s, vars, funcs);
                }
            }
        }
        StmtKind::Export(ExportKind::Named {
            decl: Some(d),
            source: None,
            ..
        }) => {
            collect_hoisted_stmt(d, vars, funcs);
        }
        StmtKind::Try {
            block,
            catch,
            finally,
        } => {
            for s in block {
                collect_hoisted_stmt(s, vars, funcs);
            }
            if let Some(c) = catch {
                for s in &c.body {
                    collect_hoisted_stmt(s, vars, funcs);
                }
            }
            if let Some(f) = finally {
                for s in f {
                    collect_hoisted_stmt(s, vars, funcs);
                }
            }
        }
        _ => {}
    }
}

pub fn collect_pattern_names(pat: &Pattern, out: &mut BTreeSet<String>) {
    match &pat.kind {
        PatternKind::Ident(n) => {
            out.insert(n.clone());
        }
        PatternKind::Array(elems) => {
            for el in elems.iter().flatten() {
                collect_pattern_names(&el.pattern, out);
            }
        }
        PatternKind::Object(props) => {
            for p in props {
                collect_pattern_names(&p.value, out);
            }
        }
    }
}

struct FnFrame {
    locals: BTreeSet<String>,
    captured: BTreeSet<String>,
    is_nested: bool,
    uses_args: bool,
}

struct Analyzer {
    stack: Vec<FnFrame>,
    finished: Vec<BTreeSet<String>>,
    finished_uses_args: Vec<bool>,
    /// Mapa auxiliar de declaración léxica (por ahora solo para captura).
    _lexical: BTreeMap<String, usize>,
}

impl Analyzer {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            finished: Vec::new(),
            finished_uses_args: Vec::new(),
            _lexical: BTreeMap::new(),
        }
    }

    fn push_fn(&mut self, is_nested: bool) {
        self.stack.push(FnFrame {
            locals: BTreeSet::new(),
            captured: BTreeSet::new(),
            is_nested,
            uses_args: false,
        });
    }

    fn pop_fn(&mut self) -> (BTreeSet<String>, bool) {
        self.stack
            .pop()
            .map(|f| (f.captured, f.uses_args))
            .unwrap_or_default()
    }

    fn declare(&mut self, name: &str) {
        if let Some(f) = self.stack.last_mut() {
            f.locals.insert(name.to_string());
        }
    }

    fn reference(&mut self, name: &str) {
        if name == "arguments"
            && let Some(f) = self.stack.last_mut()
        {
            f.uses_args = true;
        }
        if self.stack.len() <= 1 {
            return;
        }
        let top = self.stack.len() - 1;
        if self.stack[top].locals.contains(name) {
            return;
        }
        for i in (0..top).rev() {
            if self.stack[i].locals.contains(name) {
                if self.stack[i].is_nested || i == 0 {
                    self.stack[i].captured.insert(name.to_string());
                }
                return;
            }
        }
    }

    fn collect_hoisted(&mut self, stmts: &[Stmt]) {
        let (vars, _) = collect_hoisted_vars(stmts);
        for v in vars {
            self.declare(&v);
        }
    }

    fn visit_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Empty | StmtKind::Debugger | StmtKind::Break(_) | StmtKind::Continue(_) => {}
            StmtKind::Block(b) => {
                for s in b {
                    self.visit_stmt(s);
                }
            }
            StmtKind::VarDecl { decls, .. } => {
                for d in decls {
                    let mut names = BTreeSet::new();
                    collect_pattern_names(&d.pattern, &mut names);
                    for n in names {
                        self.declare(&n);
                    }
                    if let Some(init) = &d.init {
                        self.visit_expr(init);
                    }
                }
            }
            StmtKind::FunctionDecl(f) => {
                if let Some(n) = &f.name {
                    self.declare(n);
                }
                self.visit_function(f);
            }
            StmtKind::ClassDecl(c) => {
                if let Some(n) = &c.name {
                    self.declare(n);
                }
                self.visit_class(c);
            }
            StmtKind::Expr(e) | StmtKind::Throw(e) => self.visit_expr(e),
            StmtKind::Return(Some(e)) => self.visit_expr(e),
            StmtKind::Return(None) => {}
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.visit_expr(cond);
                self.visit_stmt(then_branch);
                if let Some(e) = else_branch {
                    self.visit_stmt(e);
                }
            }
            StmtKind::While { cond, body } | StmtKind::DoWhile { body, cond } => {
                self.visit_expr(cond);
                self.visit_stmt(body);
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
                            for d in decls {
                                let mut names = BTreeSet::new();
                                collect_pattern_names(&d.pattern, &mut names);
                                for n in names {
                                    self.declare(&n);
                                }
                                if let Some(e) = &d.init {
                                    self.visit_expr(e);
                                }
                            }
                        }
                        ForInit::Expr(e) => self.visit_expr(e),
                    }
                }
                if let Some(c) = cond {
                    self.visit_expr(c);
                }
                if let Some(u) = update {
                    self.visit_expr(u);
                }
                self.visit_stmt(body);
            }
            StmtKind::ForIn { left, right, body }
            | StmtKind::ForOf {
                left, right, body, ..
            } => {
                match left {
                    ForEachLeft::Var { pattern, .. } => {
                        let mut names = BTreeSet::new();
                        collect_pattern_names(pattern, &mut names);
                        for n in names {
                            self.declare(&n);
                        }
                    }
                    ForEachLeft::Expr(e) => self.visit_expr(e),
                }
                self.visit_expr(right);
                self.visit_stmt(body);
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                self.visit_expr(discriminant);
                for c in cases {
                    if let Some(t) = &c.test {
                        self.visit_expr(t);
                    }
                    for s in &c.consequent {
                        self.visit_stmt(s);
                    }
                }
            }
            StmtKind::Try {
                block,
                catch,
                finally,
            } => {
                for s in block {
                    self.visit_stmt(s);
                }
                if let Some(c) = catch {
                    if let Some(p) = &c.param {
                        let mut names = BTreeSet::new();
                        collect_pattern_names(p, &mut names);
                        for n in names {
                            self.declare(&n);
                        }
                    }
                    for s in &c.body {
                        self.visit_stmt(s);
                    }
                }
                if let Some(f) = finally {
                    for s in f {
                        self.visit_stmt(s);
                    }
                }
            }
            StmtKind::Labeled { body, .. } => self.visit_stmt(body),
            StmtKind::Import { specifiers, .. } => {
                for sp in specifiers {
                    match sp {
                        ImportSpec::Default(n)
                        | ImportSpec::Named { local: n, .. }
                        | ImportSpec::Namespace(n) => self.declare(n),
                    }
                }
            }
            StmtKind::Export(exp) => match exp {
                ExportKind::Named { decl, .. } => {
                    if let Some(d) = decl {
                        self.visit_stmt(d);
                    }
                }
                ExportKind::DefaultExpr(e) => self.visit_expr(e),
                ExportKind::DefaultFn(f) => self.visit_function(f),
                ExportKind::AllFrom(_) => {}
            },
        }
    }

    fn visit_function(&mut self, f: &Function) {
        self.push_fn(true);
        if let Some(n) = &f.name {
            self.declare(n);
        }
        for p in &f.params {
            let mut names = BTreeSet::new();
            collect_pattern_names(&p.pattern, &mut names);
            for n in names {
                self.declare(&n);
            }
            if let Some(d) = &p.default {
                self.visit_expr(d);
            }
        }
        self.collect_hoisted(&f.body);
        for s in &f.body {
            self.visit_stmt(s);
        }
        let (cap, uses_args) = self.pop_fn();
        self.finished.push(cap);
        self.finished_uses_args.push(uses_args);
    }

    fn visit_class(&mut self, c: &ClassDef) {
        if let Some(sup) = &c.super_class {
            self.visit_expr(sup);
        }
        for f in &c.fields {
            if let PropKey::Computed(e) = &f.key {
                self.visit_expr(e);
            }
            if let Some(init) = &f.init {
                self.visit_expr(init);
            }
        }
        if let Some(ctor) = c.methods.iter().find(|m| m.is_constructor) {
            self.visit_function(&ctor.func);
        }
        for m in &c.methods {
            if m.is_constructor {
                continue;
            }
            if let PropKey::Computed(e) = &m.key {
                self.visit_expr(e);
            }
            self.visit_function(&m.func);
        }
        for blk in &c.static_blocks {
            for s in blk {
                self.visit_stmt(s);
            }
        }
    }

    fn visit_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Undefined
            | ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Number(_)
            | ExprKind::BigInt(_)
            | ExprKind::String(_)
            | ExprKind::RegExp { .. }
            | ExprKind::This => {}
            ExprKind::Ident(n) => self.reference(n),
            ExprKind::Array(elems) => {
                for el in elems {
                    match el {
                        ArrayElem::Hole => {}
                        ArrayElem::Expr(e) | ArrayElem::Spread(e) => self.visit_expr(e),
                    }
                }
            }
            ExprKind::Object(props) => {
                for p in props {
                    if let PropKey::Computed(e) = &p.key {
                        self.visit_expr(e);
                    }
                    self.visit_expr(&p.value);
                }
            }
            ExprKind::Function(f) => self.visit_function(f),
            ExprKind::Class(c) => self.visit_class(c),
            ExprKind::Template { exprs, .. } | ExprKind::Sequence(exprs) => {
                for e in exprs {
                    self.visit_expr(e);
                }
            }
            ExprKind::Yield { value, .. } => {
                if let Some(e) = value {
                    self.visit_expr(e);
                }
            }
            ExprKind::Await(e) => self.visit_expr(e),
            ExprKind::Member { object, .. }
            | ExprKind::PrivateMember { object, .. }
            | ExprKind::PrivateIn { object, .. } => self.visit_expr(object),
            ExprKind::Index { object, index } => {
                self.visit_expr(object);
                self.visit_expr(index);
            }
            ExprKind::Call { callee, args } | ExprKind::New { callee, args } => {
                self.visit_expr(callee);
                for a in args {
                    self.visit_expr(&a.expr);
                }
            }
            ExprKind::Unary { arg, .. } | ExprKind::Update { arg, .. } => self.visit_expr(arg),
            ExprKind::Binary { left, right, .. }
            | ExprKind::Logical { left, right, .. }
            | ExprKind::Assign { left, right, .. } => {
                self.visit_expr(left);
                self.visit_expr(right);
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                self.visit_expr(cond);
                self.visit_expr(then_expr);
                self.visit_expr(else_expr);
            }
        }
    }
}
