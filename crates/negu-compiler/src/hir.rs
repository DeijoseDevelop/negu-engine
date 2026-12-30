//! HIR / análisis léxico de ámbitos para `negu-compiler` (`ADR-0012`, `ADR-0044`):
//! hoisting de `var`/`function`, ámbitos léxicos por bloque, TDZ para
//! `let`/`const`, captura léxica de `this` en arrow functions, uso de
//! `arguments` y detección de variables capturadas por closures.
//!
//! Los resultados se indexan por `(span.start, span.end)` para eliminar todo
//! desajuste entre orden de visita (postorder/preorder/hoisting) y codegen.

use std::collections::BTreeSet;

use crate::ast::*;
use crate::fxhash::{FxHashMap, FxHashSet};

/// Metadatos de ámbito recolectados para una función o script completo.
#[derive(Clone, Debug, Default)]
pub struct FnAnalysis {
    /// Variables declaradas en este frame que deben promoverse a `UpvalueCell`
    /// porque una función anidada las referencia.
    pub captured: FxHashSet<String>,
    /// Subconjunto de `captured` demostrado inmutable y seguro para capturar
    /// por valor (sin `UpvalueCell`), evitando una indirección y asignación.
    pub captured_by_value: FxHashSet<String>,
    /// `true` si la función (o una arrow anidada) referencia `arguments`.
    pub uses_args: bool,
    /// `true` si una arrow anidada referencia el `this` léxico de este frame.
    pub captures_this: bool,
    /// `true` si una arrow anidada referencia `new.target` de este frame.
    pub captures_new_target: bool,
}

/// Mapa de análisis por función indexado por `(span.start, span.end)`.
#[derive(Clone, Debug, Default)]
pub struct ScopeAnalysis {
    pub root: FnAnalysis,
    pub by_span: FxHashMap<(u32, u32), FnAnalysis>,
}

pub fn analyze_script(script: &Script) -> ScopeAnalysis {
    let mut analyzer = Analyzer::new();
    analyzer.push_fn(false, false, false);
    analyzer.collect_hoisted(&script.body);
    analyzer.push_lex();
    analyzer.predeclare_lex(&script.body);
    for stmt in &script.body {
        analyzer.visit_stmt(stmt);
    }
    analyzer.pop_lex();
    let root = analyzer.pop_fn();
    ScopeAnalysis {
        root,
        by_span: analyzer.by_span,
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

/// Recolecta declaraciones léxicas directas (`let`, `const`, `class`) en una
/// lista de sentencias de un bloque (sin descender a bloques hijos).
pub fn collect_block_lexicals(stmts: &[Stmt]) -> Vec<(String, VarKind)> {
    let mut out = Vec::new();
    for s in stmts {
        match &s.kind {
            StmtKind::VarDecl {
                kind: kind @ (VarKind::Let | VarKind::Const),
                decls,
            } => {
                for d in decls {
                    let mut names = BTreeSet::new();
                    collect_pattern_names(&d.pattern, &mut names);
                    for n in names {
                        out.push((n, *kind));
                    }
                }
            }
            StmtKind::ClassDecl(c) => {
                if let Some(n) = &c.name {
                    out.push((n.clone(), VarKind::Let));
                }
            }
            StmtKind::Export(ExportKind::Named {
                decl: Some(d),
                source: None,
                ..
            }) => match &d.kind {
                StmtKind::VarDecl {
                    kind: kind @ (VarKind::Let | VarKind::Const),
                    decls,
                } => {
                    for decl in decls {
                        let mut names = BTreeSet::new();
                        collect_pattern_names(&decl.pattern, &mut names);
                        for n in names {
                            out.push((n, *kind));
                        }
                    }
                }
                StmtKind::ClassDecl(c) => {
                    if let Some(n) = &c.name {
                        out.push((n.clone(), VarKind::Let));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    out
}

pub fn collect_pattern_names(pat: &Pattern, out: &mut BTreeSet<String>) {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(n) => {
                out.insert(n.clone());
            }
            PatternKind::Array(elems) => {
                for el in elems.iter().rev().flatten() {
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(props) => {
                for p in props.iter().rev() {
                    stack.push(&p.value);
                }
            }
        }
    }
}

fn collect_pattern_name_refs<'a>(pat: &'a Pattern, out: &mut Vec<&'a str>) {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(n) => {
                out.push(n.as_str());
            }
            PatternKind::Array(elems) => {
                for el in elems.iter().rev().flatten() {
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(props) => {
                for p in props.iter().rev() {
                    stack.push(&p.value);
                }
            }
        }
    }
}

fn collect_hoisted_var_refs<'a>(stmt: &'a Stmt, vars: &mut Vec<&'a str>) {
    match &stmt.kind {
        StmtKind::VarDecl {
            kind: VarKind::Var,
            decls,
        } => {
            for d in decls {
                collect_pattern_name_refs(&d.pattern, vars);
            }
        }
        StmtKind::FunctionDecl(f) => {
            if let Some(n) = &f.name {
                vars.push(n.as_str());
            }
        }
        StmtKind::Block(b) => {
            for s in b {
                collect_hoisted_var_refs(s, vars);
            }
        }
        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_hoisted_var_refs(then_branch, vars);
            if let Some(e) = else_branch {
                collect_hoisted_var_refs(e, vars);
            }
        }
        StmtKind::While { body, .. }
        | StmtKind::DoWhile { body, .. }
        | StmtKind::Labeled { body, .. } => collect_hoisted_var_refs(body, vars),
        StmtKind::For { init, body, .. } => {
            if let Some(ForInit::Var {
                kind: VarKind::Var,
                decls,
            }) = init
            {
                for d in decls {
                    collect_pattern_name_refs(&d.pattern, vars);
                }
            }
            collect_hoisted_var_refs(body, vars);
        }
        StmtKind::ForIn { left, body, .. } | StmtKind::ForOf { left, body, .. } => {
            if let ForEachLeft::Var {
                kind: VarKind::Var,
                pattern,
            } = left
            {
                collect_pattern_name_refs(pattern, vars);
            }
            collect_hoisted_var_refs(body, vars);
        }
        StmtKind::Switch { cases, .. } => {
            for c in cases {
                for s in &c.consequent {
                    collect_hoisted_var_refs(s, vars);
                }
            }
        }
        StmtKind::Export(ExportKind::Named {
            decl: Some(d),
            source: None,
            ..
        }) => {
            collect_hoisted_var_refs(d, vars);
        }
        StmtKind::Try {
            block,
            catch,
            finally,
        } => {
            for s in block {
                collect_hoisted_var_refs(s, vars);
            }
            if let Some(c) = catch {
                for s in &c.body {
                    collect_hoisted_var_refs(s, vars);
                }
            }
            if let Some(f) = finally {
                for s in f {
                    collect_hoisted_var_refs(s, vars);
                }
            }
        }
        _ => {}
    }
}

fn collect_block_lexical_refs<'a>(stmts: &'a [Stmt], out: &mut Vec<&'a str>) {
    for s in stmts {
        match &s.kind {
            StmtKind::VarDecl {
                kind: VarKind::Let | VarKind::Const,
                decls,
            } => {
                for d in decls {
                    collect_pattern_name_refs(&d.pattern, out);
                }
            }
            StmtKind::ClassDecl(c) => {
                if let Some(n) = &c.name {
                    out.push(n.as_str());
                }
            }
            StmtKind::Export(ExportKind::Named {
                decl: Some(d),
                source: None,
                ..
            }) => match &d.kind {
                StmtKind::VarDecl {
                    kind: VarKind::Let | VarKind::Const,
                    decls,
                } => {
                    for decl in decls {
                        collect_pattern_name_refs(&decl.pattern, out);
                    }
                }
                StmtKind::ClassDecl(c) => {
                    if let Some(n) = &c.name {
                        out.push(n.as_str());
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

struct FnFrame<'a> {
    locals: FxHashSet<&'a str>,
    lex_scopes: Vec<FxHashSet<&'a str>>,
    static_var_base: Option<usize>,
    captured: FxHashSet<&'a str>,
    simple_params: FxHashSet<&'a str>,
    immutable_consts: FxHashSet<&'a str>,
    all_lex_decls: FxHashSet<&'a str>,
    non_unique: FxHashSet<&'a str>,
    mutated: FxHashSet<&'a str>,
    captured_by_hoisted: FxHashSet<&'a str>,
    in_const_init: Vec<&'a str>,
    loop_depth: usize,
    has_eval: bool,
    is_hoisted_fn: bool,
    is_nested: bool,
    is_arrow: bool,
    uses_args: bool,
    captures_this: bool,
    captures_new_target: bool,
}

impl<'a> FnFrame<'a> {
    fn has_local(&self, name: &str) -> bool {
        self.lex_scopes.iter().any(|s| s.contains(name)) || self.locals.contains(name)
    }
}

struct Analyzer<'a> {
    stack: Vec<FnFrame<'a>>,
    by_span: FxHashMap<(u32, u32), FnAnalysis>,
}

impl<'a> Analyzer<'a> {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            by_span: FxHashMap::default(),
        }
    }

    fn push_fn(&mut self, is_nested: bool, is_arrow: bool, is_hoisted_fn: bool) {
        self.stack.push(FnFrame {
            locals: FxHashSet::default(),
            lex_scopes: Vec::new(),
            static_var_base: None,
            captured: FxHashSet::default(),
            simple_params: FxHashSet::default(),
            immutable_consts: FxHashSet::default(),
            all_lex_decls: FxHashSet::default(),
            non_unique: FxHashSet::default(),
            mutated: FxHashSet::default(),
            captured_by_hoisted: FxHashSet::default(),
            in_const_init: Vec::new(),
            loop_depth: 0,
            has_eval: false,
            is_hoisted_fn,
            is_nested,
            is_arrow,
            uses_args: false,
            captures_this: false,
            captures_new_target: false,
        });
    }

    fn pop_fn(&mut self) -> FnAnalysis {
        self.stack
            .pop()
            .map(|f| {
                let mut captured_by_value = FxHashSet::default();
                if !f.has_eval && f.is_nested {
                    for &name in &f.captured {
                        if f.mutated.contains(name) || f.non_unique.contains(name) {
                            continue;
                        }
                        let ok_param = !f.uses_args && f.simple_params.contains(name);
                        let ok_const = !f.captured_by_hoisted.contains(name)
                            && f.immutable_consts.contains(name);
                        if ok_param || ok_const {
                            captured_by_value.insert(String::from(name));
                        }
                    }
                }
                let captured = f.captured.into_iter().map(String::from).collect();
                FnAnalysis {
                    captured,
                    captured_by_value,
                    uses_args: f.uses_args,
                    captures_this: f.captures_this,
                    captures_new_target: f.captures_new_target,
                }
            })
            .unwrap_or_default()
    }

    fn mark_mutated(&mut self, name: &'a str) {
        for i in (0..self.stack.len()).rev() {
            if self.stack[i].has_local(name) {
                self.stack[i].mutated.insert(name);
                return;
            }
        }
    }

    fn mark_mutated_expr(&mut self, expr: &'a Expr) {
        let mut stack = vec![expr];
        while let Some(cur) = stack.pop() {
            match &cur.kind {
                ExprKind::Ident(n) => self.mark_mutated(n.as_str()),
                ExprKind::Assign { left, .. } => stack.push(left),
                ExprKind::Array(elems) => {
                    for el in elems {
                        match el {
                            ArrayElem::Hole => {}
                            ArrayElem::Expr(e) | ArrayElem::Spread(e) => stack.push(e),
                        }
                    }
                }
                ExprKind::Object(props) => {
                    for p in props {
                        stack.push(&p.value);
                    }
                }
                _ => {}
            }
        }
    }

    fn push_lex(&mut self) {
        if let Some(f) = self.stack.last_mut() {
            f.lex_scopes.push(FxHashSet::default());
        }
    }

    fn pop_lex(&mut self) {
        if let Some(f) = self.stack.last_mut() {
            f.lex_scopes.pop();
        }
    }

    fn declare(&mut self, name: &'a str) {
        if let Some(f) = self.stack.last_mut() {
            if let Some(base) = f.static_var_base
                && let Some(scope) = f.lex_scopes.get_mut(base)
            {
                scope.insert(name);
                return;
            }
            f.locals.insert(name);
        }
    }

    fn declare_lex(&mut self, name: &'a str) {
        if let Some(f) = self.stack.last_mut() {
            if let Some(scope) = f.lex_scopes.last_mut() {
                scope.insert(name);
            } else {
                f.locals.insert(name);
            }
        }
    }

    fn predeclare_lex(&mut self, stmts: &'a [Stmt]) {
        let mut refs = Vec::new();
        collect_block_lexical_refs(stmts, &mut refs);
        for n in refs {
            self.declare_lex(n);
        }
    }

    fn reference_this(&mut self) {
        let top = self.stack.len().saturating_sub(1);
        for i in (0..self.stack.len()).rev() {
            if self.stack[i].is_arrow && i > 0 {
                continue;
            }
            if i < top {
                self.stack[i].captures_this = true;
            }
            return;
        }
    }

    fn reference_new_target(&mut self) {
        let top = self.stack.len().saturating_sub(1);
        for i in (0..self.stack.len()).rev() {
            if self.stack[i].is_arrow && i > 0 {
                continue;
            }
            if i < top {
                self.stack[i].captures_new_target = true;
            }
            return;
        }
    }

    fn reference(&mut self, name: &'a str) {
        if self.stack.is_empty() {
            return;
        }
        let top = self.stack.len() - 1;
        if name == "eval" {
            for frame in &mut self.stack {
                frame.has_eval = true;
            }
        }
        if name == "arguments" {
            for i in (0..=top).rev() {
                if self.stack[i].has_local("arguments") {
                    if i < top && (self.stack[i].is_nested || i == 0) {
                        self.stack[i].captured.insert("arguments");
                    }
                    return;
                }
                if !self.stack[i].is_arrow {
                    if i > 0 {
                        self.stack[i].uses_args = true;
                        if i < top {
                            self.stack[i].captured.insert("arguments");
                        }
                    }
                    return;
                }
            }
            return;
        }
        if self.stack[top].has_local(name) {
            return;
        }
        for i in (0..top).rev() {
            if self.stack[i].has_local(name) {
                if self.stack[i].is_nested || i == 0 {
                    self.stack[i].captured.insert(name);
                }
                if self.stack[i + 1..=top].iter().any(|f| f.is_hoisted_fn) {
                    self.stack[i].captured_by_hoisted.insert(name);
                }
                if self.stack[i].in_const_init.contains(&name) {
                    self.stack[i].mutated.insert(name);
                }
                return;
            }
        }
    }

    fn collect_hoisted(&mut self, stmts: &'a [Stmt]) {
        let mut vars = Vec::new();
        for s in stmts {
            collect_hoisted_var_refs(s, &mut vars);
        }
        for v in vars {
            if let Some(f) = self.stack.last_mut() {
                f.non_unique.insert(v);
            }
            self.declare(v);
        }
    }

    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match &stmt.kind {
            StmtKind::Empty | StmtKind::Debugger | StmtKind::Break(_) | StmtKind::Continue(_) => {}
            StmtKind::Block(b) => {
                self.push_lex();
                self.predeclare_lex(b);
                for s in b {
                    self.visit_stmt(s);
                }
                self.pop_lex();
            }
            StmtKind::VarDecl { kind, decls } => {
                let mut names = Vec::new();
                for d in decls {
                    names.clear();
                    collect_pattern_name_refs(&d.pattern, &mut names);
                    let simple_const_name = if *kind == VarKind::Const && d.init.is_some() {
                        match &d.pattern.kind {
                            PatternKind::Ident(n) => Some(n.as_str()),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    for &n in &names {
                        if matches!(kind, VarKind::Let | VarKind::Const) {
                            if let Some(f) = self.stack.last_mut() {
                                let fresh = f.all_lex_decls.insert(n);
                                if !fresh || *kind == VarKind::Let {
                                    f.non_unique.insert(n);
                                    f.immutable_consts.remove(n);
                                    f.simple_params.remove(n);
                                } else if f.loop_depth == 0 && simple_const_name == Some(n) {
                                    f.immutable_consts.insert(n);
                                }
                            }
                            self.declare_lex(n);
                        } else {
                            if let Some(f) = self.stack.last_mut() {
                                f.non_unique.insert(n);
                                f.simple_params.remove(n);
                                f.immutable_consts.remove(n);
                            }
                            self.declare(n);
                        }
                    }
                    if let Some(init) = &d.init {
                        if let Some(cn) = simple_const_name
                            && let Some(f) = self.stack.last_mut()
                        {
                            f.in_const_init.push(cn);
                        }
                        self.visit_expr(init);
                        if simple_const_name.is_some()
                            && let Some(f) = self.stack.last_mut()
                        {
                            f.in_const_init.pop();
                        }
                    }
                }
            }
            StmtKind::FunctionDecl(f) => {
                if let Some(n) = &f.name {
                    if let Some(frame) = self.stack.last_mut() {
                        frame.non_unique.insert(n.as_str());
                    }
                    self.declare(n.as_str());
                }
                self.visit_function_with_fields(f, &[], false, false, true);
            }
            StmtKind::ClassDecl(c) => {
                if let Some(n) = &c.name {
                    if let Some(frame) = self.stack.last_mut() {
                        frame.non_unique.insert(n.as_str());
                        frame.immutable_consts.remove(n.as_str());
                    }
                    self.declare_lex(n.as_str());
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
                if let Some(f) = self.stack.last_mut() {
                    f.loop_depth += 1;
                }
                self.visit_stmt(body);
                if let Some(f) = self.stack.last_mut() {
                    f.loop_depth -= 1;
                }
            }
            StmtKind::For {
                init,
                cond,
                update,
                body,
            } => {
                self.push_lex();
                if let Some(f) = self.stack.last_mut() {
                    f.loop_depth += 1;
                }
                if let Some(init) = init {
                    match init {
                        ForInit::Var { kind, decls } => {
                            let mut names = Vec::new();
                            for d in decls {
                                names.clear();
                                collect_pattern_name_refs(&d.pattern, &mut names);
                                for &n in &names {
                                    if matches!(kind, VarKind::Let | VarKind::Const) {
                                        if let Some(f) = self.stack.last_mut() {
                                            f.non_unique.insert(n);
                                            f.immutable_consts.remove(n);
                                        }
                                        self.declare_lex(n);
                                    } else {
                                        if let Some(f) = self.stack.last_mut() {
                                            f.non_unique.insert(n);
                                            f.simple_params.remove(n);
                                        }
                                        self.declare(n);
                                    }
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
                if let Some(f) = self.stack.last_mut() {
                    f.loop_depth -= 1;
                }
                self.pop_lex();
            }
            StmtKind::ForIn { left, right, body }
            | StmtKind::ForOf {
                left, right, body, ..
            } => {
                self.visit_expr(right);
                self.push_lex();
                if let Some(f) = self.stack.last_mut() {
                    f.loop_depth += 1;
                }
                match left {
                    ForEachLeft::Var { kind, pattern } => {
                        let mut names = Vec::new();
                        collect_pattern_name_refs(pattern, &mut names);
                        for n in names {
                            if matches!(kind, VarKind::Let | VarKind::Const) {
                                if let Some(f) = self.stack.last_mut() {
                                    f.non_unique.insert(n);
                                    f.immutable_consts.remove(n);
                                }
                                self.declare_lex(n);
                            } else {
                                if let Some(f) = self.stack.last_mut() {
                                    f.non_unique.insert(n);
                                    f.simple_params.remove(n);
                                }
                                self.declare(n);
                            }
                        }
                    }
                    ForEachLeft::Expr(e) => {
                        self.mark_mutated_expr(e);
                        self.visit_expr(e);
                    }
                }
                self.visit_stmt(body);
                if let Some(f) = self.stack.last_mut() {
                    f.loop_depth -= 1;
                }
                self.pop_lex();
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                self.visit_expr(discriminant);
                self.push_lex();
                for c in cases {
                    self.predeclare_lex(&c.consequent);
                }
                for c in cases {
                    if let Some(t) = &c.test {
                        self.visit_expr(t);
                    }
                    for s in &c.consequent {
                        self.visit_stmt(s);
                    }
                }
                self.pop_lex();
            }
            StmtKind::Try {
                block,
                catch,
                finally,
            } => {
                self.push_lex();
                self.predeclare_lex(block);
                for s in block {
                    self.visit_stmt(s);
                }
                self.pop_lex();
                if let Some(c) = catch {
                    self.push_lex();
                    if let Some(p) = &c.param {
                        let mut names = Vec::new();
                        collect_pattern_name_refs(p, &mut names);
                        for n in names {
                            if let Some(f) = self.stack.last_mut() {
                                f.non_unique.insert(n);
                                f.immutable_consts.remove(n);
                            }
                            self.declare_lex(n);
                        }
                    }
                    self.predeclare_lex(&c.body);
                    for s in &c.body {
                        self.visit_stmt(s);
                    }
                    self.pop_lex();
                }
                if let Some(f) = finally {
                    self.push_lex();
                    self.predeclare_lex(f);
                    for s in f {
                        self.visit_stmt(s);
                    }
                    self.pop_lex();
                }
            }
            StmtKind::Labeled { body, .. } => self.visit_stmt(body),
            StmtKind::Import { specifiers, .. } => {
                for sp in specifiers {
                    match sp {
                        ImportSpec::Default(n)
                        | ImportSpec::Named { local: n, .. }
                        | ImportSpec::Namespace(n) => self.declare(n.as_str()),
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
                ExportKind::DefaultFn(f) => {
                    self.visit_function_with_fields(f, &[], false, false, true);
                }
                ExportKind::AllFrom(_) => {}
            },
        }
    }

    fn visit_function(&mut self, f: &'a Function, bind_self_name: bool) {
        self.visit_function_with_fields(f, &[], false, bind_self_name, false);
    }

    fn visit_function_with_fields(
        &mut self,
        f: &'a Function,
        instance_fields: &[&'a ClassField],
        has_super: bool,
        bind_self_name: bool,
        is_hoisted_fn: bool,
    ) {
        self.push_fn(true, f.is_arrow, is_hoisted_fn);
        if bind_self_name && let Some(n) = &f.name {
            if let Some(frame) = self.stack.last_mut() {
                frame.non_unique.insert(n.as_str());
            }
            self.declare(n.as_str());
        }
        let mut names = Vec::new();
        for p in &f.params {
            names.clear();
            collect_pattern_name_refs(&p.pattern, &mut names);
            let simple_param_name = if !p.is_rest && p.default.is_none() {
                match &p.pattern.kind {
                    PatternKind::Ident(n) => Some(n.as_str()),
                    _ => None,
                }
            } else {
                None
            };
            for &n in &names {
                if let Some(frame) = self.stack.last_mut() {
                    let fresh = frame.all_lex_decls.insert(n);
                    if !fresh {
                        frame.non_unique.insert(n);
                        frame.simple_params.remove(n);
                    } else if simple_param_name == Some(n) {
                        frame.simple_params.insert(n);
                    }
                }
                self.declare(n);
            }
            if let Some(d) = &p.default {
                self.visit_expr(d);
            }
        }
        self.collect_hoisted(&f.body);
        self.push_lex();
        self.predeclare_lex(&f.body);
        if !instance_fields.is_empty() {
            if has_super {
                self.reference("\0super");
                self.reference_this();
            }
            for field in instance_fields {
                if let Some(init) = &field.init {
                    self.visit_expr(init);
                }
            }
        }
        for s in &f.body {
            self.visit_stmt(s);
        }
        self.pop_lex();
        let analysis = self.pop_fn();
        self.by_span.insert((f.span.start, f.span.end), analysis);
    }

    fn visit_class(&mut self, c: &'a ClassDef) {
        if let Some(sup) = &c.super_class {
            self.visit_expr(sup);
        }
        for f in &c.fields {
            if let PropKey::Computed(e) = &f.key {
                self.visit_expr(e);
            }
            if f.is_static
                && let Some(init) = &f.init
            {
                self.visit_expr(init);
            }
        }
        let instance_fields: Vec<&'a ClassField> =
            c.fields.iter().filter(|f| !f.is_static).collect();
        if c.super_class.is_some() {
            self.push_lex();
            self.declare_lex("\0super");
            self.declare_lex("\0super_proto");
        }
        if let Some(ctor) = c.methods.iter().find(|m| m.is_constructor) {
            self.visit_function_with_fields(
                &ctor.func,
                &instance_fields,
                c.super_class.is_some(),
                false,
                false,
            );
        } else if !instance_fields.is_empty() || c.super_class.is_some() {
            // Analiza el constructor sintético bajo `(c.span.start, c.span.end)`
            // para que `this` en campos de clase capture correctamente en arrows.
            self.push_fn(true, false, false);
            if c.super_class.is_some() {
                self.reference("\0super");
                self.reference_this();
            }
            for f in &instance_fields {
                if let Some(init) = &f.init {
                    self.visit_expr(init);
                }
            }
            let analysis = self.pop_fn();
            self.by_span.insert((c.span.start, c.span.end), analysis);
        }
        for m in &c.methods {
            if m.is_constructor {
                continue;
            }
            if let PropKey::Computed(e) = &m.key {
                self.visit_expr(e);
            }
            self.visit_function(&m.func, false);
        }
        for blk in &c.static_blocks {
            self.push_lex();
            let prev_static_base = self.stack.last_mut().and_then(|f| {
                let base = f.lex_scopes.len() - 1;
                f.static_var_base.replace(base)
            });
            let mut vars = Vec::new();
            for s in blk {
                collect_hoisted_var_refs(s, &mut vars);
            }
            for v in vars {
                self.declare_lex(v);
            }
            self.predeclare_lex(blk);
            for s in blk {
                self.visit_stmt(s);
            }
            if let Some(f) = self.stack.last_mut() {
                f.static_var_base = prev_static_base;
            }
            self.pop_lex();
        }
        if c.super_class.is_some() {
            self.pop_lex();
        }
    }

    fn visit_expr(&mut self, root: &'a Expr) {
        let mut stack: Vec<&'a Expr> = vec![root];
        while let Some(expr) = stack.pop() {
            match &expr.kind {
                ExprKind::Undefined
                | ExprKind::Null
                | ExprKind::Bool(_)
                | ExprKind::Number(_)
                | ExprKind::BigInt(_)
                | ExprKind::String(_)
                | ExprKind::RegExp { .. } => {}
                ExprKind::This => self.reference_this(),
                ExprKind::NewTarget => self.reference_new_target(),
                ExprKind::SuperCall { args } => {
                    self.reference("\0super");
                    self.reference_this();
                    self.reference_new_target();
                    for a in args.iter().rev() {
                        stack.push(&a.expr);
                    }
                }
                ExprKind::SuperMember { .. } => {
                    self.reference("\0super");
                    self.reference("\0super_proto");
                    self.reference_this();
                }
                ExprKind::SuperIndex { index } => {
                    self.reference("\0super");
                    self.reference("\0super_proto");
                    self.reference_this();
                    stack.push(index);
                }
                ExprKind::Ident(n) => self.reference(n.as_str()),
                ExprKind::Array(elems) => {
                    for el in elems.iter().rev() {
                        match el {
                            ArrayElem::Hole => {}
                            ArrayElem::Expr(e) | ArrayElem::Spread(e) => stack.push(e),
                        }
                    }
                }
                ExprKind::Object(props) => {
                    for p in props.iter().rev() {
                        stack.push(&p.value);
                        if let PropKey::Computed(e) = &p.key {
                            stack.push(e);
                        }
                    }
                }
                ExprKind::Function(f) => self.visit_function(f, true),
                ExprKind::Class(c) => self.visit_class(c),
                ExprKind::Template { exprs, .. } | ExprKind::Sequence(exprs) => {
                    for e in exprs.iter().rev() {
                        stack.push(e);
                    }
                }
                ExprKind::TaggedTemplate { tag, exprs, .. } => {
                    for e in exprs.iter().rev() {
                        stack.push(e);
                    }
                    stack.push(tag);
                }
                ExprKind::OptionalChain { base, ops } => {
                    for op in ops.iter().rev() {
                        match op {
                            OptionalOp::Member { .. } | OptionalOp::PrivateMember { .. } => {}
                            OptionalOp::Index { index, .. } => stack.push(index),
                            OptionalOp::Call { args, .. } => {
                                for a in args.iter().rev() {
                                    stack.push(&a.expr);
                                }
                            }
                        }
                    }
                    stack.push(base);
                }
                ExprKind::Yield { value, .. } => {
                    if let Some(e) = value {
                        stack.push(e);
                    }
                }
                ExprKind::Await(e) => stack.push(e),
                ExprKind::Member { object, .. }
                | ExprKind::PrivateMember { object, .. }
                | ExprKind::PrivateIn { object, .. } => stack.push(object),
                ExprKind::Index { object, index } => {
                    stack.push(index);
                    stack.push(object);
                }
                ExprKind::Call { callee, args } | ExprKind::New { callee, args } => {
                    for a in args.iter().rev() {
                        stack.push(&a.expr);
                    }
                    stack.push(callee);
                }
                ExprKind::Unary { arg, .. } => stack.push(arg),
                ExprKind::Update { arg, .. } => {
                    self.mark_mutated_expr(arg);
                    stack.push(arg);
                }
                ExprKind::Binary { left, right, .. } | ExprKind::Logical { left, right, .. } => {
                    stack.push(right);
                    stack.push(left);
                }
                ExprKind::Assign { left, right, .. } => {
                    self.mark_mutated_expr(left);
                    stack.push(right);
                    stack.push(left);
                }
                ExprKind::Conditional {
                    cond,
                    then_expr,
                    else_expr,
                } => {
                    stack.push(else_expr);
                    stack.push(then_expr);
                    stack.push(cond);
                }
            }
        }
    }
}
