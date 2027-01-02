//! Parser de descenso recursivo + Pratt para expresiones ECMAScript
//! con ASI, `MAX_PARSE_DEPTH` (§20), funciones flecha, destructuring,
//! `class`, template literals, `try`/`catch`/`finally` y etiquetas.

use crate::ast::*;
use crate::error::CompileError;
use crate::lexer::{Lexer, Token, TokenKind};
use crate::span::Span;

#[cfg(debug_assertions)]
pub const MAX_PARSE_DEPTH: usize = 32;
#[cfg(not(debug_assertions))]
pub const MAX_PARSE_DEPTH: usize = 192;

#[cfg(debug_assertions)]
const PRIMARY_DEPTH_COST: usize = 2;
#[cfg(not(debug_assertions))]
const PRIMARY_DEPTH_COST: usize = 1;

const MAX_PRIMARY_DEPTH: usize = 120;

pub struct Parser<'a> {
    lexer: Lexer<'a>,
    cur: Token,
    depth: usize,
    primary_depth: usize,
    in_function: usize,
    in_non_arrow_fn: usize,
    in_generator: usize,
    in_async: usize,
    in_loop: usize,
    in_switch: usize,
    is_module: bool,
    is_strict: bool,
}

impl<'a> Parser<'a> {
    pub fn new(source: &'a str) -> Result<Self, CompileError> {
        let mut lexer = Lexer::new(source);
        let cur = lexer.next_token()?;
        Ok(Self {
            lexer,
            cur,
            depth: 0,
            primary_depth: 0,
            in_function: 0,
            in_non_arrow_fn: 0,
            in_generator: 0,
            in_async: 0,
            in_loop: 0,
            in_switch: 0,
            is_module: false,
            is_strict: false,
        })
    }

    pub fn parse_module(&mut self) -> Result<Script, CompileError> {
        self.is_module = true;
        self.is_strict = true;
        let mut body = Vec::new();
        while !matches!(self.cur.kind, TokenKind::Eof) {
            body.push(self.parse_stmt()?);
        }
        Ok(Script { strict: true, body })
    }

    pub fn parse_script(&mut self) -> Result<Script, CompileError> {
        let mut body = Vec::new();
        let mut in_prologue = true;
        while !matches!(self.cur.kind, TokenKind::Eof) {
            let st = self.parse_stmt()?;
            if in_prologue {
                if let StmtKind::Expr(ref e) = st.kind
                    && let ExprKind::String(JsLitStr(ref units)) = e.kind
                {
                    let target: Vec<u16> = "use strict".encode_utf16().collect();
                    if units == &target {
                        self.is_strict = true;
                    }
                } else {
                    in_prologue = false;
                }
            }
            body.push(st);
        }
        let strict = self.is_strict || has_use_strict_directive(&body);
        Ok(Script { strict, body })
    }

    fn is_contextual_ident(&self) -> bool {
        match &self.cur.kind {
            TokenKind::Ident(_) | TokenKind::Of => true,
            TokenKind::Static => !self.is_strict,
            _ => false,
        }
    }

    fn bump_contextual_ident(&mut self) -> Result<(String, Span), CompileError> {
        let tok = self.bump()?;
        self.check_escaped_ident(&tok)?;
        let name = match tok.kind {
            TokenKind::Ident(s)
                if !is_escaped_reserved_word(
                    &s,
                    self.in_async > 0 || self.is_module,
                    self.in_generator > 0,
                    self.is_strict,
                ) =>
            {
                s
            }
            TokenKind::Of => String::from("of"),
            TokenKind::Static if !self.is_strict => String::from("static"),
            other => {
                return Err(CompileError::syntax(
                    tok.span,
                    format!("identificador esperado, se encontró {other:?}"),
                ));
            }
        };
        Ok((name, tok.span))
    }

    fn parse_paren_arrow_or_expr(
        &mut self,
        start: Span,
        is_async: bool,
    ) -> Result<Expr, CompileError> {
        if matches!(self.cur.kind, TokenKind::RParen) {
            self.bump()?;
            if is_async {
                self.expect(&TokenKind::Arrow)?;
                return self.parse_arrow_body_async(start, Vec::new(), true, true);
            }
            if matches!(self.cur.kind, TokenKind::Arrow) && !self.cur.had_newline_before {
                self.bump()?;
                return self.parse_arrow_body(start, Vec::new(), true);
            }
            return Err(CompileError::syntax(
                start,
                "expresión entre paréntesis vacía",
            ));
        }
        let saved_async = self.in_async;
        if is_async {
            self.in_async += 1;
        }
        let mut items = Vec::new();
        let mut rest_param: Option<Param> = None;
        let mut trailing_comma = false;
        let parse_res = (|| -> Result<(), CompileError> {
            loop {
                if self.cur.kind == TokenKind::Ellipsis {
                    let pstart = self.cur.span;
                    self.bump()?;
                    let pattern = self.parse_pattern()?;
                    if matches!(self.cur.kind, TokenKind::Eq) {
                        return Err(CompileError::syntax(
                            self.cur.span,
                            "el parámetro rest no admite valor por defecto",
                        ));
                    }
                    if matches!(self.cur.kind, TokenKind::Comma) {
                        return Err(CompileError::syntax(
                            self.cur.span,
                            "el parámetro rest debe ser el último",
                        ));
                    }
                    rest_param = Some(Param {
                        pattern,
                        default: None,
                        is_rest: true,
                        span: pstart.merge(self.cur.span),
                    });
                    break;
                }
                items.push(self.parse_assign_expr(true)?);
                if !self.eat(&TokenKind::Comma)? {
                    break;
                }
                if matches!(self.cur.kind, TokenKind::RParen) {
                    trailing_comma = true;
                    break;
                }
            }
            Ok(())
        })();
        self.in_async = saved_async;
        parse_res?;
        self.expect(&TokenKind::RParen)?;
        if is_async {
            self.expect(&TokenKind::Arrow)?;
            let mut params = expr_items_to_arrow_params(items)?;
            if let Some(rp) = rest_param {
                params.push(rp);
            }
            return self.parse_arrow_body_async(start, params, true, true);
        }
        if matches!(self.cur.kind, TokenKind::Arrow) && !self.cur.had_newline_before {
            let mut params = expr_items_to_arrow_params(items)?;
            if let Some(rp) = rest_param {
                params.push(rp);
            }
            self.bump()?;
            return self.parse_arrow_body(start, params, true);
        }
        if rest_param.is_some() || trailing_comma {
            return Err(CompileError::syntax(
                start,
                "se esperaba '=>' tras lista de parámetros flecha",
            ));
        }
        if items.len() == 1 {
            Ok(items.pop().unwrap())
        } else {
            Ok(Expr {
                span: start.merge(self.cur.span),
                kind: ExprKind::Sequence(items),
            })
        }
    }

    fn enter(&mut self, span: Span) -> Result<(), CompileError> {
        self.enter_cost(span, 1)
    }

    fn enter_cost(&mut self, span: Span, cost: usize) -> Result<(), CompileError> {
        if self.depth.saturating_add(cost) > MAX_PARSE_DEPTH {
            return Err(CompileError::recursion(span));
        }
        self.depth += cost;
        Ok(())
    }

    fn leave(&mut self) {
        self.leave_cost(1);
    }

    fn leave_cost(&mut self, cost: usize) {
        self.depth = self.depth.saturating_sub(cost);
    }

    fn bump(&mut self) -> Result<Token, CompileError> {
        let next = self.lexer.next_token()?;
        Ok(core::mem::replace(&mut self.cur, next))
    }

    fn expect(&mut self, expected: &TokenKind) -> Result<Token, CompileError> {
        if core::mem::discriminant(&self.cur.kind) == core::mem::discriminant(expected) {
            self.bump()
        } else {
            Err(CompileError::syntax(
                self.cur.span,
                format!("se esperaba {expected:?}, se encontró {:?}", self.cur.kind),
            ))
        }
    }

    fn eat(&mut self, expected: &TokenKind) -> Result<bool, CompileError> {
        if core::mem::discriminant(&self.cur.kind) == core::mem::discriminant(expected) {
            self.bump()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Inserción automática de punto y coma (ECMA-262 §12.9).
    fn eat_semi(&mut self) -> Result<(), CompileError> {
        if matches!(self.cur.kind, TokenKind::Semi) {
            self.bump()?;
            Ok(())
        } else if self.cur.had_newline_before
            || matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof)
        {
            Ok(())
        } else {
            Err(CompileError::syntax(
                self.cur.span,
                format!("se esperaba ';', se encontró {:?}", self.cur.kind),
            ))
        }
    }

    fn parse_prop_name(&mut self) -> Result<String, CompileError> {
        let tok = self.bump()?;
        match tok.kind {
            TokenKind::Ident(s) => Ok(s),
            TokenKind::Var => Ok("var".into()),
            TokenKind::Let => Ok("let".into()),
            TokenKind::Const => Ok("const".into()),
            TokenKind::Function => Ok("function".into()),
            TokenKind::Return => Ok("return".into()),
            TokenKind::If => Ok("if".into()),
            TokenKind::Else => Ok("else".into()),
            TokenKind::While => Ok("while".into()),
            TokenKind::Do => Ok("do".into()),
            TokenKind::For => Ok("for".into()),
            TokenKind::In => Ok("in".into()),
            TokenKind::Of => Ok("of".into()),
            TokenKind::Break => Ok("break".into()),
            TokenKind::Continue => Ok("continue".into()),
            TokenKind::Switch => Ok("switch".into()),
            TokenKind::Case => Ok("case".into()),
            TokenKind::Default => Ok("default".into()),
            TokenKind::Try => Ok("try".into()),
            TokenKind::Catch => Ok("catch".into()),
            TokenKind::Finally => Ok("finally".into()),
            TokenKind::Throw => Ok("throw".into()),
            TokenKind::New => Ok("new".into()),
            TokenKind::This => Ok("this".into()),
            TokenKind::True => Ok("true".into()),
            TokenKind::False => Ok("false".into()),
            TokenKind::Null => Ok("null".into()),
            TokenKind::Typeof => Ok("typeof".into()),
            TokenKind::Void => Ok("void".into()),
            TokenKind::Delete => Ok("delete".into()),
            TokenKind::InstanceOf => Ok("instanceof".into()),
            TokenKind::Class => Ok("class".into()),
            TokenKind::Extends => Ok("extends".into()),
            TokenKind::Static => Ok("static".into()),
            TokenKind::Enum => Ok("enum".into()),
            TokenKind::Super => Ok("super".into()),
            TokenKind::Debugger => Ok("debugger".into()),
            other => Err(CompileError::syntax(
                tok.span,
                format!("nombre de propiedad inválido: {other:?}"),
            )),
        }
    }

    fn parse_single_stmt(&mut self, allow_annex_b_fn: bool) -> Result<Stmt, CompileError> {
        if matches!(self.cur.kind, TokenKind::Let) && !self.is_strict && !self.cur.has_escape {
            let let_tok = self.bump()?;
            // En modo no estricto `let` seguido de salto de línea (sin `[`) es
            // `ExpressionStatement` con ASI, no una declaración léxica (§14.5).
            if self.cur.had_newline_before && !matches!(self.cur.kind, TokenKind::LBracket) {
                return Ok(Stmt {
                    kind: StmtKind::Expr(Expr {
                        kind: ExprKind::Ident("let".into()),
                        span: let_tok.span,
                    }),
                    span: let_tok.span,
                });
            }
            return Err(CompileError::syntax(
                let_tok.span,
                "declaración léxica no permitida en posición de sentencia única",
            ));
        }
        let st = self.parse_stmt()?;
        match &st.kind {
            StmtKind::VarDecl {
                kind: VarKind::Let | VarKind::Const,
                ..
            } => Err(CompileError::syntax(
                st.span,
                "declaración léxica no permitida en posición de sentencia única",
            )),
            StmtKind::ClassDecl(_) => Err(CompileError::syntax(
                st.span,
                "declaración de clase no permitida en posición de sentencia única",
            )),
            StmtKind::FunctionDecl(f) if f.is_async || f.is_generator || !allow_annex_b_fn => {
                Err(CompileError::syntax(
                    st.span,
                    "declaración de función no permitida en esta posición",
                ))
            }
            _ => Ok(st),
        }
    }

    fn parse_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.cur.span;
        self.enter(start)?;
        // Un retorno puede volver a entrar por el cuerpo de otra función.
        let res = if matches!(self.cur.kind, TokenKind::Return) {
            self.parse_return(start)
        } else {
            self.parse_stmt_inner()
        };
        self.leave();
        res
    }

    fn parse_return(&mut self, start: Span) -> Result<Stmt, CompileError> {
        if self.in_function == 0 {
            return Err(CompileError::syntax(
                start,
                "'return' solo es válido dentro de una función",
            ));
        }
        self.bump()?;
        let expr = if self.cur.had_newline_before
            || matches!(
                self.cur.kind,
                TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof
            ) {
            None
        } else {
            Some(self.parse_expr(true)?)
        };
        self.eat_semi()?;
        Ok(Stmt {
            kind: StmtKind::Return(expr),
            span: start.merge(self.cur.span),
        })
    }

    #[inline(never)]
    fn parse_stmt_inner(&mut self) -> Result<Stmt, CompileError> {
        let start = self.cur.span;
        let kind = match &self.cur.kind {
            TokenKind::Semi => {
                self.bump()?;
                StmtKind::Empty
            }
            TokenKind::LBrace => StmtKind::Block(self.parse_block()?),
            TokenKind::Var => {
                self.bump()?;
                let decls = self.parse_var_decls(VarKind::Var, true)?;
                self.eat_semi()?;
                StmtKind::VarDecl {
                    kind: VarKind::Var,
                    decls,
                }
            }
            TokenKind::Let => {
                self.bump()?;
                let decls = self.parse_var_decls(VarKind::Let, true)?;
                self.eat_semi()?;
                StmtKind::VarDecl {
                    kind: VarKind::Let,
                    decls,
                }
            }
            TokenKind::Const => {
                self.bump()?;
                let decls = self.parse_var_decls(VarKind::Const, true)?;
                self.eat_semi()?;
                StmtKind::VarDecl {
                    kind: VarKind::Const,
                    decls,
                }
            }
            TokenKind::Function => {
                let f = self.parse_function(true, false, false)?;
                StmtKind::FunctionDecl(f)
            }
            TokenKind::Ident(s)
                if s == "async" && !self.cur.has_escape && self.peek_starts_function() =>
            {
                self.bump()?;
                let f = self.parse_function(true, false, true)?;
                StmtKind::FunctionDecl(f)
            }
            TokenKind::Ident(s) if s == "import" && !self.cur.has_escape => {
                if !self.is_module {
                    return Err(CompileError::syntax(
                        start,
                        "'import' solo se permite en módulos ES",
                    ));
                }
                self.parse_import()?
            }
            TokenKind::Ident(s) if s == "export" && !self.cur.has_escape => {
                if !self.is_module {
                    return Err(CompileError::syntax(
                        start,
                        "'export' solo se permite en módulos ES",
                    ));
                }
                self.parse_export()?
            }
            TokenKind::Class => {
                let c = self.parse_class(true)?;
                StmtKind::ClassDecl(c)
            }
            TokenKind::If => self.parse_if()?,
            TokenKind::While => self.parse_while()?,
            TokenKind::Do => self.parse_do_while()?,
            TokenKind::For => self.parse_for()?,
            TokenKind::Switch => self.parse_switch()?,
            TokenKind::Try => self.parse_try()?,
            TokenKind::Throw => {
                self.bump()?;
                if self.cur.had_newline_before {
                    return Err(CompileError::syntax(
                        self.cur.span,
                        "no se permite salto de línea tras 'throw'",
                    ));
                }
                let expr = self.parse_expr(true)?;
                self.eat_semi()?;
                StmtKind::Throw(expr)
            }
            TokenKind::Break => {
                self.bump()?;
                let label = if !self.cur.had_newline_before && self.is_contextual_ident() {
                    let (s, _) = self.bump_contextual_ident()?;
                    Some(s)
                } else {
                    None
                };
                if label.is_none() && self.in_loop == 0 && self.in_switch == 0 {
                    return Err(CompileError::syntax(
                        start,
                        "'break' fuera de bucle o switch",
                    ));
                }
                self.eat_semi()?;
                StmtKind::Break(label)
            }
            TokenKind::Continue => {
                self.bump()?;
                let label = if !self.cur.had_newline_before && self.is_contextual_ident() {
                    let (s, _) = self.bump_contextual_ident()?;
                    Some(s)
                } else {
                    None
                };
                if self.in_loop == 0 {
                    return Err(CompileError::syntax(start, "'continue' fuera de bucle"));
                }
                self.eat_semi()?;
                StmtKind::Continue(label)
            }
            TokenKind::Debugger => {
                self.bump()?;
                self.eat_semi()?;
                StmtKind::Debugger
            }
            _ => {
                let mut expr = self.parse_expr(true)?;
                if matches!(self.cur.kind, TokenKind::Colon)
                    && matches!(expr.kind, ExprKind::Ident(_))
                {
                    let ExprKind::Ident(label) = expr.take_kind() else {
                        unreachable!();
                    };
                    self.bump()?;
                    let body = Box::new(self.parse_single_stmt(!self.is_strict)?);
                    StmtKind::Labeled { label, body }
                } else {
                    self.eat_semi()?;
                    StmtKind::Expr(expr)
                }
            }
        };
        Ok(Stmt {
            kind,
            span: start.merge(self.cur.span),
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, CompileError> {
        self.expect(&TokenKind::LBrace)?;
        let mut stmts = Vec::new();
        while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(&TokenKind::RBrace)?;
        check_lexical_redeclarations(stmts.iter(), self.is_strict)?;
        Ok(stmts)
    }

    fn parse_fn_body_block(&mut self) -> Result<Vec<Stmt>, CompileError> {
        self.expect(&TokenKind::LBrace)?;
        let mut stmts = Vec::new();
        let mut in_prologue = true;
        let target: Vec<u16> = "use strict".encode_utf16().collect();
        while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
            let st = self.parse_stmt()?;
            if in_prologue {
                if let StmtKind::Expr(ref e) = st.kind
                    && let ExprKind::String(JsLitStr(ref units)) = e.kind
                {
                    if units == &target {
                        self.is_strict = true;
                    }
                } else {
                    in_prologue = false;
                }
            }
            stmts.push(st);
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(stmts)
    }

    fn parse_var_decls(
        &mut self,
        kind: VarKind,
        allow_in: bool,
    ) -> Result<Vec<VarDeclarator>, CompileError> {
        let mut decls = Vec::new();
        loop {
            let start = self.cur.span;
            let pattern = self.parse_pattern()?;
            let init = if self.eat(&TokenKind::Eq)? {
                Some(self.parse_assign_expr(allow_in)?)
            } else {
                if kind == VarKind::Const && allow_in {
                    return Err(CompileError::syntax(
                        start,
                        "declaración 'const' requiere inicializador",
                    ));
                }
                None
            };
            decls.push(VarDeclarator {
                pattern,
                init,
                span: start.merge(self.cur.span),
            });
            if !self.eat(&TokenKind::Comma)? {
                break;
            }
        }
        Ok(decls)
    }

    fn parse_pattern(&mut self) -> Result<Pattern, CompileError> {
        let start = self.cur.span;
        self.enter(start)?;
        let res = self.parse_pattern_inner(start);
        self.leave();
        res
    }

    fn parse_pattern_inner(&mut self, start: Span) -> Result<Pattern, CompileError> {
        let kind = match &self.cur.kind {
            TokenKind::Ident(_) | TokenKind::Of => {
                let (name, span) = self.bump_contextual_ident()?;
                if self.in_async > 0 && name == "await" {
                    return Err(CompileError::syntax(
                        span,
                        "identificador 'await' no permitido en función async",
                    ));
                }
                if self.in_generator > 0 && name == "yield" {
                    return Err(CompileError::syntax(
                        span,
                        "identificador 'yield' no permitido en generador",
                    ));
                }
                PatternKind::Ident(name)
            }
            TokenKind::Static if !self.is_strict => {
                let (name, _) = self.bump_contextual_ident()?;
                PatternKind::Ident(name)
            }
            TokenKind::LBracket => {
                self.bump()?;
                let mut elems = Vec::new();
                while !matches!(self.cur.kind, TokenKind::RBracket | TokenKind::Eof) {
                    if self.eat(&TokenKind::Comma)? {
                        elems.push(None);
                        continue;
                    }
                    let is_rest = self.eat(&TokenKind::Ellipsis)?;
                    let pattern = self.parse_pattern()?;
                    let default = if !is_rest && self.eat(&TokenKind::Eq)? {
                        Some(self.parse_assign_expr(true)?)
                    } else {
                        None
                    };
                    elems.push(Some(ArrayPatElem {
                        pattern,
                        default,
                        is_rest,
                    }));
                    if is_rest {
                        if matches!(self.cur.kind, TokenKind::Comma) {
                            return Err(CompileError::syntax(
                                self.cur.span,
                                "el elemento rest debe ser el último",
                            ));
                        }
                        break;
                    }
                    if !self.eat(&TokenKind::Comma)? {
                        break;
                    }
                }
                self.expect(&TokenKind::RBracket)?;
                PatternKind::Array(elems)
            }
            TokenKind::LBrace => {
                self.bump()?;
                let mut props = Vec::new();
                while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
                    let is_rest = self.eat(&TokenKind::Ellipsis)?;
                    if is_rest {
                        let pat = self.parse_pattern()?;
                        props.push(ObjectPatProp {
                            key: PropKey::Ident(String::new()),
                            value: pat,
                            default: None,
                            is_rest: true,
                        });
                        if matches!(self.cur.kind, TokenKind::Comma) {
                            return Err(CompileError::syntax(
                                self.cur.span,
                                "el elemento rest debe ser el último en objeto",
                            ));
                        }
                        break;
                    }
                    let key = self.parse_prop_key()?;
                    let value = if self.eat(&TokenKind::Colon)? {
                        self.parse_pattern()?
                    } else if let PropKey::Ident(ref name) = key {
                        if self.is_strict && name == "static" {
                            return Err(CompileError::syntax(
                                start,
                                "identificador reservado 'static' en modo estricto",
                            ));
                        }
                        Pattern {
                            kind: PatternKind::Ident(name.clone()),
                            span: start,
                        }
                    } else {
                        return Err(CompileError::syntax(
                            start,
                            "se esperaba ':' en destructuring de objeto",
                        ));
                    };
                    let default = if self.eat(&TokenKind::Eq)? {
                        Some(self.parse_assign_expr(true)?)
                    } else {
                        None
                    };
                    props.push(ObjectPatProp {
                        key,
                        value,
                        default,
                        is_rest: false,
                    });
                    if !self.eat(&TokenKind::Comma)? {
                        break;
                    }
                }
                self.expect(&TokenKind::RBrace)?;
                PatternKind::Object(props)
            }
            _ => {
                return Err(CompileError::syntax(
                    start,
                    format!("patrón inválido: {:?}", self.cur.kind),
                ));
            }
        };
        Ok(Pattern {
            kind,
            span: start.merge(self.cur.span),
        })
    }

    fn parse_prop_key(&mut self) -> Result<PropKey, CompileError> {
        match &self.cur.kind {
            TokenKind::LBracket => {
                self.bump()?;
                let expr = self.parse_assign_expr(true)?;
                self.expect(&TokenKind::RBracket)?;
                Ok(PropKey::Computed(Box::new(expr)))
            }
            TokenKind::String(_) => {
                if let TokenKind::String(s) = self.bump()?.kind {
                    Ok(PropKey::String(s))
                } else {
                    Err(CompileError::syntax(self.cur.span, "string esperado"))
                }
            }
            TokenKind::Number(_) => {
                if let TokenKind::Number(n) = self.bump()?.kind {
                    Ok(PropKey::Number(n))
                } else {
                    Err(CompileError::syntax(self.cur.span, "número esperado"))
                }
            }
            TokenKind::LegacyOctal(_) => {
                let tok = self.bump()?;
                if self.is_strict {
                    return Err(CompileError::syntax(
                        tok.span,
                        "literal numérico con cero inicial no permitido en modo estricto",
                    ));
                }
                if let TokenKind::LegacyOctal(n) = tok.kind {
                    Ok(PropKey::Number(n))
                } else {
                    Err(CompileError::syntax(tok.span, "número esperado"))
                }
            }
            _ => Ok(PropKey::Ident(self.parse_prop_name()?)),
        }
    }

    fn parse_if(&mut self) -> Result<StmtKind, CompileError> {
        self.bump()?;
        self.expect(&TokenKind::LParen)?;
        let cond = self.parse_expr(true)?;
        self.expect(&TokenKind::RParen)?;
        let then_branch = Box::new(self.parse_single_stmt(!self.is_strict)?);
        let else_branch = if self.eat(&TokenKind::Else)? {
            Some(Box::new(self.parse_single_stmt(!self.is_strict)?))
        } else {
            None
        };
        Ok(StmtKind::If {
            cond,
            then_branch,
            else_branch,
        })
    }

    fn parse_while(&mut self) -> Result<StmtKind, CompileError> {
        self.bump()?;
        self.expect(&TokenKind::LParen)?;
        let cond = self.parse_expr(true)?;
        self.expect(&TokenKind::RParen)?;
        self.in_loop += 1;
        let body = self.parse_single_stmt(false);
        self.in_loop -= 1;
        Ok(StmtKind::While {
            cond,
            body: Box::new(body?),
        })
    }

    fn parse_do_while(&mut self) -> Result<StmtKind, CompileError> {
        self.bump()?;
        self.in_loop += 1;
        let body = self.parse_single_stmt(false);
        self.in_loop -= 1;
        let body = Box::new(body?);
        self.expect(&TokenKind::While)?;
        self.expect(&TokenKind::LParen)?;
        let cond = self.parse_expr(true)?;
        self.expect(&TokenKind::RParen)?;
        let _ = self.eat(&TokenKind::Semi)?;
        Ok(StmtKind::DoWhile { body, cond })
    }

    fn parse_for(&mut self) -> Result<StmtKind, CompileError> {
        self.bump()?;
        let is_await =
            if self.in_async > 0 && matches!(&self.cur.kind, TokenKind::Ident(s) if s == "await") {
                self.bump()?;
                true
            } else {
                false
            };
        self.expect(&TokenKind::LParen)?;
        if self.eat(&TokenKind::Semi)? {
            return self.parse_for_tail(None);
        }
        let var_kind = match &self.cur.kind {
            TokenKind::Var => Some(VarKind::Var),
            TokenKind::Let => Some(VarKind::Let),
            TokenKind::Const => Some(VarKind::Const),
            _ => None,
        };
        if let Some(kind) = var_kind {
            self.bump()?;
            let decls = self.parse_var_decls(kind, false)?;
            if matches!(self.cur.kind, TokenKind::In | TokenKind::Of) {
                let is_of = matches!(self.cur.kind, TokenKind::Of);
                self.bump()?;
                if decls.len() != 1 || decls[0].init.is_some() {
                    return Err(CompileError::syntax(
                        self.cur.span,
                        "declaración inválida en for-in/for-of",
                    ));
                }
                let left = ForEachLeft::Var {
                    kind,
                    pattern: decls[0].pattern.clone(),
                };
                let right = self.parse_expr(true)?;
                self.expect(&TokenKind::RParen)?;
                self.in_loop += 1;
                let body = self.parse_single_stmt(false);
                self.in_loop -= 1;
                let body = Box::new(body?);
                return Ok(if is_of {
                    StmtKind::ForOf {
                        left,
                        right,
                        body,
                        is_await,
                    }
                } else {
                    if is_await {
                        return Err(CompileError::syntax(
                            self.cur.span,
                            "'for await' solo se permite con 'of'",
                        ));
                    }
                    StmtKind::ForIn { left, right, body }
                });
            }
            if is_await {
                return Err(CompileError::syntax(
                    self.cur.span,
                    "'for await' solo se permite con 'of'",
                ));
            }
            if kind == VarKind::Const && decls.iter().any(|d| d.init.is_none()) {
                return Err(CompileError::syntax(
                    self.cur.span,
                    "declaración 'const' requiere inicializador",
                ));
            }
            self.expect(&TokenKind::Semi)?;
            return self.parse_for_tail(Some(ForInit::Var { kind, decls }));
        }
        let expr = self.parse_expr(false)?;
        if matches!(self.cur.kind, TokenKind::In | TokenKind::Of) {
            let is_of = matches!(self.cur.kind, TokenKind::Of);
            self.bump()?;
            let left = ForEachLeft::Expr(expr);
            let right = self.parse_expr(true)?;
            self.expect(&TokenKind::RParen)?;
            self.in_loop += 1;
            let body = self.parse_single_stmt(false);
            self.in_loop -= 1;
            let body = Box::new(body?);
            return Ok(if is_of {
                StmtKind::ForOf {
                    left,
                    right,
                    body,
                    is_await,
                }
            } else {
                if is_await {
                    return Err(CompileError::syntax(
                        self.cur.span,
                        "'for await' solo se permite con 'of'",
                    ));
                }
                StmtKind::ForIn { left, right, body }
            });
        }
        if is_await {
            return Err(CompileError::syntax(
                self.cur.span,
                "'for await' solo se permite con 'of'",
            ));
        }
        self.expect(&TokenKind::Semi)?;
        self.parse_for_tail(Some(ForInit::Expr(expr)))
    }

    fn parse_for_tail(&mut self, init: Option<ForInit>) -> Result<StmtKind, CompileError> {
        let cond = if self.eat(&TokenKind::Semi)? {
            None
        } else {
            let e = self.parse_expr(true)?;
            self.expect(&TokenKind::Semi)?;
            Some(e)
        };
        let update = if self.eat(&TokenKind::RParen)? {
            None
        } else {
            let e = self.parse_expr(true)?;
            self.expect(&TokenKind::RParen)?;
            Some(e)
        };
        self.in_loop += 1;
        let body = self.parse_single_stmt(false);
        self.in_loop -= 1;
        Ok(StmtKind::For {
            init,
            cond,
            update,
            body: Box::new(body?),
        })
    }

    fn parse_switch(&mut self) -> Result<StmtKind, CompileError> {
        self.bump()?;
        self.expect(&TokenKind::LParen)?;
        let discriminant = self.parse_expr(true)?;
        self.expect(&TokenKind::RParen)?;
        self.expect(&TokenKind::LBrace)?;
        self.in_switch += 1;
        let mut cases: Vec<SwitchCase> = Vec::new();
        let mut has_default = false;
        while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
            let cstart = self.cur.span;
            let test = if self.eat(&TokenKind::Case)? {
                Some(self.parse_expr(true)?)
            } else if self.eat(&TokenKind::Default)? {
                if has_default {
                    self.in_switch -= 1;
                    return Err(CompileError::syntax(
                        cstart,
                        "cláusula 'default' duplicada en 'switch'",
                    ));
                }
                has_default = true;
                None
            } else {
                self.in_switch -= 1;
                return Err(CompileError::syntax(
                    cstart,
                    "se esperaba 'case' o 'default'",
                ));
            };
            self.expect(&TokenKind::Colon)?;
            let mut consequent = Vec::new();
            while !matches!(
                self.cur.kind,
                TokenKind::Case | TokenKind::Default | TokenKind::RBrace | TokenKind::Eof
            ) {
                consequent.push(self.parse_stmt()?);
            }
            cases.push(SwitchCase {
                test,
                consequent,
                span: cstart.merge(self.cur.span),
            });
        }
        self.in_switch -= 1;
        self.expect(&TokenKind::RBrace)?;
        check_lexical_redeclarations(
            cases.iter().flat_map(|c| c.consequent.iter()),
            self.is_strict,
        )?;
        Ok(StmtKind::Switch {
            discriminant,
            cases,
        })
    }

    fn parse_try(&mut self) -> Result<StmtKind, CompileError> {
        let start = self.cur.span;
        self.bump()?;
        let block = self.parse_block()?;
        let catch = if matches!(self.cur.kind, TokenKind::Catch) {
            let cstart = self.cur.span;
            self.bump()?;
            let param = if self.eat(&TokenKind::LParen)? {
                let p = self.parse_pattern()?;
                self.expect(&TokenKind::RParen)?;
                Some(p)
            } else {
                None
            };
            let body = self.parse_block()?;
            Some(CatchClause {
                param,
                body,
                span: cstart.merge(self.cur.span),
            })
        } else {
            None
        };
        let finally = if self.eat(&TokenKind::Finally)? {
            Some(self.parse_block()?)
        } else {
            None
        };
        if catch.is_none() && finally.is_none() {
            return Err(CompileError::syntax(
                start,
                "'try' requiere 'catch' o 'finally'",
            ));
        }
        Ok(StmtKind::Try {
            block,
            catch,
            finally,
        })
    }

    fn peek_starts_function(&self) -> bool {
        let pos = self.cur.span.end as usize;
        let rest = self.lexer_src_from(pos);
        let trimmed = rest.trim_start();
        let ws = &rest[..rest.len() - trimmed.len()];
        !ws.contains(['\n', '\r'])
            && trimmed.starts_with("function")
            && trimmed
                .as_bytes()
                .get(8)
                .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_' && *b != b'$')
    }

    fn lexer_src_from(&self, byte_pos: usize) -> &str {
        self.lexer.remaining_from(byte_pos)
    }

    fn parse_string_lit_utf8(&mut self) -> Result<String, CompileError> {
        let tok = self.bump()?;
        match tok.kind {
            TokenKind::String(JsLitStr(units)) => Ok(String::from_utf16_lossy(&units)),
            other => Err(CompileError::syntax(
                tok.span,
                format!("se esperaba string literal, se encontró {other:?}"),
            )),
        }
    }

    fn check_escaped_ident(&self, tok: &Token) -> Result<(), CompileError> {
        if tok.has_escape
            && let TokenKind::Ident(ref s) = tok.kind
            && is_escaped_reserved_word(
                s,
                self.in_async > 0 || self.is_module,
                self.in_generator > 0,
                self.is_strict,
            )
        {
            return Err(CompileError::syntax(
                tok.span,
                format!("palabra reservada con escape Unicode: '{s}'"),
            ));
        }
        Ok(())
    }

    fn peek_next_char_same_line(&self) -> Option<char> {
        let rest = self.lexer_src_from(self.cur.span.end as usize);
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            if matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                return None;
            }
            if ch == ' ' || ch == '\t' || ch == '\u{000B}' || ch == '\u{000C}' || ch == '\u{FEFF}' {
                continue;
            }
            if ch == '/' && chars.as_str().starts_with('*') {
                let after = &chars.as_str()[1..];
                let end = after.find("*/")?;
                if after[..end].contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
                    return None;
                }
                chars = after[end + 2..].chars();
                continue;
            }
            return Some(ch);
        }
        None
    }

    fn expect_ctx_kw(&mut self, kw: &str) -> Result<(), CompileError> {
        if !self.cur.has_escape
            && let TokenKind::Ident(s) = &self.cur.kind
            && s == kw
        {
            self.bump()?;
            Ok(())
        } else {
            Err(CompileError::syntax(
                self.cur.span,
                format!("se esperaba '{kw}', se encontró {:?}", self.cur.kind),
            ))
        }
    }

    fn parse_import(&mut self) -> Result<StmtKind, CompileError> {
        self.bump()?; // import
        let mut specifiers = Vec::new();
        if matches!(self.cur.kind, TokenKind::String(_)) {
            let source = self.parse_string_lit_utf8()?;
            self.eat_semi()?;
            return Ok(StmtKind::Import { specifiers, source });
        }
        if self.is_contextual_ident() {
            let local = self.parse_prop_name()?;
            specifiers.push(ImportSpec::Default(local));
            if self.eat(&TokenKind::Comma)? {
                self.parse_import_clause(&mut specifiers)?;
            }
        } else {
            self.parse_import_clause(&mut specifiers)?;
        }
        self.expect_ctx_kw("from")?;
        let source = self.parse_string_lit_utf8()?;
        self.eat_semi()?;
        Ok(StmtKind::Import { specifiers, source })
    }

    fn parse_import_clause(&mut self, out: &mut Vec<ImportSpec>) -> Result<(), CompileError> {
        if self.eat(&TokenKind::Star)? {
            self.expect_ctx_kw("as")?;
            let local = self.parse_prop_name()?;
            out.push(ImportSpec::Namespace(local));
            return Ok(());
        }
        self.expect(&TokenKind::LBrace)?;
        while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
            let imported = self.parse_prop_name()?;
            let local = if let TokenKind::Ident(s) = &self.cur.kind
                && s == "as"
            {
                self.bump()?;
                self.parse_prop_name()?
            } else {
                imported.clone()
            };
            out.push(ImportSpec::Named { imported, local });
            if !self.eat(&TokenKind::Comma)? {
                break;
            }
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(())
    }

    fn parse_export(&mut self) -> Result<StmtKind, CompileError> {
        self.bump()?; // export
        if self.eat(&TokenKind::Default)? {
            if matches!(self.cur.kind, TokenKind::Function) {
                let f = self.parse_function(false, false, false)?;
                return Ok(StmtKind::Export(ExportKind::DefaultFn(f)));
            }
            if let TokenKind::Ident(s) = &self.cur.kind
                && s == "async"
                && self.peek_starts_function()
            {
                self.bump()?;
                let f = self.parse_function(false, false, true)?;
                return Ok(StmtKind::Export(ExportKind::DefaultFn(f)));
            }
            let expr = self.parse_assign_expr(true)?;
            self.eat_semi()?;
            return Ok(StmtKind::Export(ExportKind::DefaultExpr(expr)));
        }
        if self.eat(&TokenKind::Star)? {
            self.expect_ctx_kw("from")?;
            let source = self.parse_string_lit_utf8()?;
            self.eat_semi()?;
            return Ok(StmtKind::Export(ExportKind::AllFrom(source)));
        }
        if self.eat(&TokenKind::LBrace)? {
            let mut specifiers = Vec::new();
            while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
                let local = self.parse_prop_name()?;
                let exported = if let TokenKind::Ident(s) = &self.cur.kind
                    && s == "as"
                {
                    self.bump()?;
                    self.parse_prop_name()?
                } else {
                    local.clone()
                };
                specifiers.push((local, exported));
                if !self.eat(&TokenKind::Comma)? {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace)?;
            let source = if let TokenKind::Ident(s) = &self.cur.kind
                && s == "from"
            {
                self.bump()?;
                Some(self.parse_string_lit_utf8()?)
            } else {
                None
            };
            self.eat_semi()?;
            return Ok(StmtKind::Export(ExportKind::Named {
                decl: None,
                specifiers,
                source,
            }));
        }
        let decl = self.parse_stmt()?;
        Ok(StmtKind::Export(ExportKind::Named {
            decl: Some(Box::new(decl)),
            specifiers: Vec::new(),
            source: None,
        }))
    }

    fn parse_function(
        &mut self,
        require_name: bool,
        is_method: bool,
        is_async: bool,
    ) -> Result<Function, CompileError> {
        let start = self.cur.span;
        if !is_method {
            self.expect(&TokenKind::Function)?;
        }
        let is_generator = !is_method && self.eat(&TokenKind::Star)?;
        let saved_gen_for_name = self.in_generator;
        let saved_async_for_name = self.in_async;
        if !require_name && !is_method && !is_generator && !is_async {
            self.in_generator = 0;
            self.in_async = 0;
        }
        let name_res = if self.is_contextual_ident() {
            self.bump_contextual_ident().map(|(s, _)| Some(s))
        } else if require_name {
            Err(CompileError::syntax(
                self.cur.span,
                "se esperaba nombre de función",
            ))
        } else {
            Ok(None)
        };
        self.in_generator = saved_gen_for_name;
        self.in_async = saved_async_for_name;
        let name = name_res?;
        let saved_loop = core::mem::take(&mut self.in_loop);
        let saved_switch = core::mem::take(&mut self.in_switch);
        let saved_strict = self.is_strict;
        let bumped_gen = !is_method && is_generator;
        let bumped_async = !is_method && is_async;
        self.in_function += 1;
        self.in_non_arrow_fn += 1;
        if bumped_gen {
            self.in_generator += 1;
        }
        if bumped_async {
            self.in_async += 1;
        }
        let parsed = (|| -> Result<(Vec<Param>, Vec<Stmt>), CompileError> {
            let params = self.parse_params()?;
            let body = self.parse_fn_body_block()?;
            Ok((params, body))
        })();
        if bumped_gen {
            self.in_generator -= 1;
        }
        if bumped_async {
            self.in_async -= 1;
        }
        self.in_non_arrow_fn -= 1;
        self.in_function -= 1;
        self.in_loop = saved_loop;
        self.in_switch = saved_switch;
        self.is_strict = saved_strict;
        let (params, body) = parsed?;
        let strict = has_use_strict_directive(&body);
        let has_non_simple = params.iter().any(|p| {
            p.is_rest || p.default.is_some() || !matches!(p.pattern.kind, PatternKind::Ident(_))
        });
        if has_non_simple && strict {
            return Err(CompileError::syntax(
                start,
                "directiva 'use strict' prohibida con parámetros no simples",
            ));
        }
        if strict && name.as_deref() == Some("static") {
            return Err(CompileError::syntax(
                start,
                "nombre de función reservado 'static' en modo estricto",
            ));
        }
        if strict {
            if let Some(ref fname) = name
                && is_escaped_reserved_word(fname, bumped_async || self.is_module, bumped_gen, true)
            {
                return Err(CompileError::syntax(
                    start,
                    format!("nombre de función reservado en modo estricto: '{fname}'"),
                ));
            }
            for param in &params {
                if let PatternKind::Ident(ref pname) = param.pattern.kind
                    && is_escaped_reserved_word(
                        pname,
                        bumped_async || self.is_module,
                        bumped_gen,
                        true,
                    )
                {
                    return Err(CompileError::syntax(
                        param.span,
                        format!("nombre de parámetro reservado en modo estricto: '{pname}'"),
                    ));
                }
            }
        }
        if has_non_simple
            || is_method
            || is_generator
            || is_async
            || self.in_generator > 0
            || self.in_async > 0
            || strict
            || self.is_strict
        {
            let mut seen = std::collections::BTreeSet::new();
            for p in &params {
                check_no_dup_pattern_names(&p.pattern, &mut seen)?;
            }
        }
        // Reject `await`/`yield` expressions in default/computed parameter initializers.
        for p in &params {
            if param_has_forbidden_expr(
                p,
                is_async || self.in_async > 0,
                is_generator || self.in_generator > 0,
            ) {
                return Err(CompileError::syntax(
                    p.span,
                    "no se permite 'await'/'yield' en parámetros",
                ));
            }
        }
        // Reject lexical redeclaration of parameter names at top level of function body.
        let mut param_names = std::collections::BTreeSet::new();
        for p in &params {
            collect_pat_names_local(&p.pattern, &mut param_names);
        }
        if strict && param_names.contains("static") {
            return Err(CompileError::syntax(
                start,
                "parámetro reservado 'static' en modo estricto",
            ));
        }
        for st in &body {
            if let Some(dup) = top_level_lexical_conflict(st, &param_names) {
                return Err(CompileError::syntax(
                    st.span,
                    format!("redeclaración léxica de parámetro '{dup}'"),
                ));
            }
        }
        Ok(Function {
            name,
            params,
            body,
            is_arrow: false,
            is_expr_body: false,
            is_generator,
            is_async,
            strict,
            span: start.merge(self.cur.span),
        })
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, CompileError> {
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !matches!(self.cur.kind, TokenKind::RParen | TokenKind::Eof) {
            let pstart = self.cur.span;
            let is_rest = self.eat(&TokenKind::Ellipsis)?;
            let pattern = self.parse_pattern()?;
            let default = if !is_rest && self.eat(&TokenKind::Eq)? {
                Some(self.parse_assign_expr(true)?)
            } else {
                None
            };
            params.push(Param {
                pattern,
                default,
                is_rest,
                span: pstart.merge(self.cur.span),
            });
            if is_rest {
                if self.eat(&TokenKind::Comma)? {
                    return Err(CompileError::syntax(
                        self.cur.span,
                        "el parámetro rest debe ser el último",
                    ));
                }
                break;
            }
            if !self.eat(&TokenKind::Comma)? {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(params)
    }

    fn parse_class(&mut self, require_name: bool) -> Result<ClassDef, CompileError> {
        let start = self.cur.span;
        self.expect(&TokenKind::Class)?;
        let saved_strict = self.is_strict;
        self.is_strict = true;
        let res = (|| -> Result<ClassDef, CompileError> {
            let name = if self.is_contextual_ident() {
                let (s, _) = self.bump_contextual_ident()?;
                Some(s)
            } else if require_name {
                return Err(CompileError::syntax(
                    self.cur.span,
                    "se esperaba nombre de clase",
                ));
            } else {
                None
            };
            let super_class = if self.eat(&TokenKind::Extends)? {
                Some(Box::new(self.parse_lhs_expr()?))
            } else {
                None
            };
            self.expect(&TokenKind::LBrace)?;
            let mut methods = Vec::new();
            let mut fields = Vec::new();
            let mut static_blocks = Vec::new();
            let mut has_ctor = false;
            let mut private_names: std::collections::BTreeMap<(bool, String), u8> =
                std::collections::BTreeMap::new();
            while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
                if self.eat(&TokenKind::Semi)? {
                    continue;
                }
                let mstart = self.cur.span;
                let static_key = self.eat(&TokenKind::Static)?;
                let is_static = static_key
                    && !matches!(
                        self.cur.kind,
                        TokenKind::Eq | TokenKind::Semi | TokenKind::RBrace | TokenKind::LParen
                    );
                if is_static && matches!(self.cur.kind, TokenKind::LBrace) {
                    let blk = self.parse_block()?;
                    for st in &blk {
                        if stmt_has_direct_super_call_or_arguments(st) {
                            return Err(CompileError::syntax(
                                st.span,
                                "no se permite 'super()' ni 'arguments' en bloque static {}",
                            ));
                        }
                    }
                    static_blocks.push(blk);
                    continue;
                }
                let mut is_async = false;
                let mut is_gen = false;
                let mut accessor_kind = 0u8;
                if !self.cur.has_escape
                    && matches!(&self.cur.kind, TokenKind::Ident(s) if s == "async")
                {
                    let next_ch = self.peek_next_char_same_line();
                    if next_ch.is_some() && !matches!(next_ch, Some('(' | '=' | ';' | '}')) {
                        self.bump()?;
                        is_async = true;
                    }
                }
                if self.eat(&TokenKind::Star)? {
                    is_gen = true;
                }
                if !is_async
                    && !is_gen
                    && !self.cur.has_escape
                    && matches!(&self.cur.kind, TokenKind::Ident(s) if s == "get" || s == "set")
                {
                    let rest = self.lexer_src_from(self.cur.span.end as usize);
                    let trimmed = rest.trim_start();
                    let next_ch = trimmed.chars().next();
                    if !matches!(next_ch, Some('(' | '=' | ';' | '}'))
                        && let TokenKind::Ident(kw) = self.bump()?.kind
                    {
                        accessor_kind = if kw == "get" { 1 } else { 2 };
                    }
                }
                let (is_private, key) = if static_key && !is_static {
                    (false, PropKey::Ident(String::from("static")))
                } else if let TokenKind::PrivateIdent(_) = &self.cur.kind {
                    if let TokenKind::PrivateIdent(name) = self.bump()?.kind {
                        if name == "constructor" {
                            return Err(CompileError::syntax(
                                mstart,
                                "nombre privado '#constructor' no permitido",
                            ));
                        }
                        (true, PropKey::Ident(name))
                    } else {
                        (false, PropKey::Ident(String::new()))
                    }
                } else {
                    (false, self.parse_prop_key()?)
                };
                if is_private && let PropKey::Ident(ref pn) = key {
                    let mask = match accessor_kind {
                        1 => 1u8,
                        2 => 2u8,
                        _ => 4u8,
                    };
                    let entry = private_names.entry((is_static, pn.clone())).or_insert(0);
                    if (*entry & mask) != 0 || (*entry == 4) || (mask == 4 && *entry != 0) {
                        return Err(CompileError::syntax(
                            mstart,
                            format!("identificador privado duplicado '#{pn}'"),
                        ));
                    }
                    *entry |= mask;
                }
                if !is_async
                    && !is_gen
                    && accessor_kind == 0
                    && !matches!(self.cur.kind, TokenKind::LParen)
                {
                    let init = if self.eat(&TokenKind::Eq)? {
                        let e = self.parse_assign_expr(true)?;
                        if expr_has_direct_super_call_or_arguments(&e) {
                            return Err(CompileError::syntax(
                                e.span,
                                "no se permite 'super()' ni 'arguments' en inicializador de campo",
                            ));
                        }
                        Some(e)
                    } else {
                        None
                    };
                    self.eat_semi()?;
                    if !is_private
                        && (matches!(&key, PropKey::Ident(s) if s == "constructor")
                            || matches!(&key, PropKey::String(JsLitStr(u)) if u == &"constructor".encode_utf16().collect::<Vec<_>>()))
                    {
                        return Err(CompileError::syntax(
                            mstart,
                            "campo de clase no puede llamarse 'constructor'",
                        ));
                    }
                    if is_static
                        && !is_private
                        && (matches!(&key, PropKey::Ident(s) if s == "prototype")
                            || matches!(&key, PropKey::String(JsLitStr(u)) if u == &"prototype".encode_utf16().collect::<Vec<_>>()))
                    {
                        return Err(CompileError::syntax(
                            mstart,
                            "propiedad estática no puede llamarse 'prototype'",
                        ));
                    }
                    fields.push(ClassField {
                        key,
                        is_static,
                        is_private,
                        init,
                        span: mstart.merge(self.cur.span),
                    });
                    continue;
                }
                let is_proto_name = matches!(&key, PropKey::Ident(s) if s == "prototype")
                    || matches!(&key, PropKey::String(JsLitStr(u)) if u == &"prototype".encode_utf16().collect::<Vec<_>>());
                if is_static && !is_private && is_proto_name {
                    return Err(CompileError::syntax(
                        mstart,
                        "método estático no puede llamarse 'prototype'",
                    ));
                }
                let is_ctor_name = matches!(&key, PropKey::Ident(n) if n == "constructor")
                    || matches!(&key, PropKey::String(JsLitStr(u)) if u == &"constructor".encode_utf16().collect::<Vec<_>>());
                if !is_static && !is_private && is_ctor_name {
                    if is_async || is_gen || accessor_kind != 0 {
                        return Err(CompileError::syntax(
                            mstart,
                            "'constructor' no puede ser async, generador ni accessor",
                        ));
                    }
                    if has_ctor {
                        return Err(CompileError::syntax(
                            mstart,
                            "una clase solo puede tener un constructor",
                        ));
                    }
                    has_ctor = true;
                }
                let is_constructor =
                    !is_static && !is_private && accessor_kind == 0 && is_ctor_name;
                let saved_gen = self.in_generator;
                let saved_async = self.in_async;
                if is_gen {
                    self.in_generator += 1;
                }
                if is_async {
                    self.in_async += 1;
                }
                let mut func = self.parse_function(false, true, is_async)?;
                self.in_generator = saved_gen;
                self.in_async = saved_async;
                func.is_generator = is_gen;
                func.is_async = is_async;
                func.strict = true;
                methods.push(ClassMethod {
                    key,
                    is_static,
                    is_private,
                    is_constructor,
                    accessor_kind,
                    func,
                    span: mstart.merge(self.cur.span),
                });
            }
            self.expect(&TokenKind::RBrace)?;
            Ok(ClassDef {
                name,
                super_class,
                methods,
                fields,
                static_blocks,
                span: start.merge(self.cur.span),
            })
        })();
        self.is_strict = saved_strict;
        res
    }

    pub fn parse_expr(&mut self, allow_in: bool) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        let first = self.parse_assign_expr(allow_in)?;
        if !matches!(self.cur.kind, TokenKind::Comma) {
            return Ok(first);
        }
        let mut exprs = vec![first];
        while self.eat(&TokenKind::Comma)? {
            exprs.push(self.parse_assign_expr(allow_in)?);
        }
        Ok(Expr {
            span: start.merge(self.cur.span),
            kind: ExprKind::Sequence(exprs),
        })
    }

    fn parse_assign_expr(&mut self, allow_in: bool) -> Result<Expr, CompileError> {
        self.parse_assign_inner(allow_in)
    }

    fn nested_assignment(&mut self, allow_in: bool) -> Result<Expr, CompileError> {
        self.enter(self.cur.span)?;
        let result = self.parse_assign_expr(allow_in);
        self.leave();
        result
    }

    fn parse_assign_inner(&mut self, allow_in: bool) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        let lhs = self.parse_cond_expr(allow_in)?;
        if matches!(self.cur.kind, TokenKind::Arrow) && !self.cur.had_newline_before {
            let params = expr_to_arrow_params(lhs)?;
            self.bump()?;
            return self.parse_arrow_body(start, params, allow_in);
        }
        let op = match self.cur.kind {
            TokenKind::Eq => Some(AssignOp::Assign),
            TokenKind::PlusEq => Some(AssignOp::Add),
            TokenKind::MinusEq => Some(AssignOp::Sub),
            TokenKind::StarEq => Some(AssignOp::Mul),
            TokenKind::StarStarEq => Some(AssignOp::Pow),
            TokenKind::SlashEq => Some(AssignOp::Div),
            TokenKind::PercentEq => Some(AssignOp::Rem),
            TokenKind::AmpEq => Some(AssignOp::BitAnd),
            TokenKind::PipeEq => Some(AssignOp::BitOr),
            TokenKind::CaretEq => Some(AssignOp::BitXor),
            TokenKind::ShlEq => Some(AssignOp::Shl),
            TokenKind::ShrEq => Some(AssignOp::Shr),
            TokenKind::UshrEq => Some(AssignOp::Ushr),
            TokenKind::AmpAmpEq => Some(AssignOp::And),
            TokenKind::PipePipeEq => Some(AssignOp::Or),
            TokenKind::NullishEq => Some(AssignOp::Nullish),
            _ => None,
        };
        if let Some(op) = op {
            self.bump()?;
            let right = self.nested_assignment(allow_in)?;
            return Ok(Expr {
                span: start.merge(right.span),
                kind: ExprKind::Assign {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(right),
                },
            });
        }
        Ok(lhs)
    }

    fn parse_arrow_body(
        &mut self,
        start: Span,
        params: Vec<Param>,
        allow_in: bool,
    ) -> Result<Expr, CompileError> {
        self.parse_arrow_body_async(start, params, allow_in, false)
    }

    fn parse_arrow_body_async(
        &mut self,
        start: Span,
        params: Vec<Param>,
        allow_in: bool,
        is_async: bool,
    ) -> Result<Expr, CompileError> {
        let saved_loop = core::mem::take(&mut self.in_loop);
        let saved_switch = core::mem::take(&mut self.in_switch);
        let saved_strict = self.is_strict;
        self.in_function += 1;
        if is_async {
            self.in_async += 1;
        }
        let result = if matches!(self.cur.kind, TokenKind::LBrace) {
            self.parse_fn_body_block().map(|b| (b, false))
        } else {
            self.nested_assignment(allow_in).map(|e| {
                let sp = e.span;
                (
                    vec![Stmt {
                        kind: StmtKind::Return(Some(e)),
                        span: sp,
                    }],
                    true,
                )
            })
        };
        if is_async {
            self.in_async -= 1;
        }
        self.in_function -= 1;
        self.in_loop = saved_loop;
        self.in_switch = saved_switch;
        self.is_strict = saved_strict;
        let (body, is_expr_body) = result?;
        let strict = !is_expr_body && has_use_strict_directive(&body);
        let has_non_simple = params.iter().any(|p| {
            p.is_rest || p.default.is_some() || !matches!(p.pattern.kind, PatternKind::Ident(_))
        });
        if has_non_simple && strict {
            return Err(CompileError::syntax(
                start,
                "directiva 'use strict' prohibida con parámetros no simples",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for p in &params {
            check_no_dup_pattern_names(&p.pattern, &mut seen)?;
        }
        if strict && seen.contains("static") {
            return Err(CompileError::syntax(
                start,
                "parámetro reservado 'static' en modo estricto",
            ));
        }
        Ok(Expr {
            span: start.merge(self.cur.span),
            kind: ExprKind::Function(Box::new(Function {
                name: None,
                params,
                body,
                is_arrow: true,
                is_expr_body,
                is_generator: false,
                is_async,
                strict,
                span: start.merge(self.cur.span),
            })),
        })
    }

    fn parse_cond_expr(&mut self, allow_in: bool) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        if self.in_generator > 0
            && let TokenKind::Ident(s) = &self.cur.kind
            && s == "yield"
        {
            self.bump()?;
            if self.cur.had_newline_before
                || matches!(
                    self.cur.kind,
                    TokenKind::Semi
                        | TokenKind::RBrace
                        | TokenKind::RParen
                        | TokenKind::RBracket
                        | TokenKind::Comma
                        | TokenKind::Colon
                        | TokenKind::Eof
                )
            {
                return Ok(Expr {
                    span: start.merge(self.cur.span),
                    kind: ExprKind::Yield {
                        value: None,
                        delegate: false,
                    },
                });
            }
            let delegate = self.eat(&TokenKind::Star)?;
            let arg = self.nested_assignment(allow_in)?;
            return Ok(Expr {
                span: start.merge(arg.span),
                kind: ExprKind::Yield {
                    value: Some(Box::new(arg)),
                    delegate,
                },
            });
        }
        let cond = self.parse_binary_expr(0, allow_in)?;
        if self.eat(&TokenKind::Question)? {
            let then_expr = self.nested_assignment(true)?;
            self.expect(&TokenKind::Colon)?;
            let else_expr = self.nested_assignment(allow_in)?;
            Ok(Expr {
                span: start.merge(else_expr.span),
                kind: ExprKind::Conditional {
                    cond: Box::new(cond),
                    then_expr: Box::new(then_expr),
                    else_expr: Box::new(else_expr),
                },
            })
        } else {
            Ok(cond)
        }
    }

    fn parse_binary_expr(&mut self, min_prec: u8, allow_in: bool) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        let mut lhs = self.parse_unary_expr()?;
        loop {
            let (prec, right_assoc, bin, log) = match self.cur.kind {
                TokenKind::Nullish => (1, false, None, Some(LogicalOp::Nullish)),
                TokenKind::PipePipe => (2, false, None, Some(LogicalOp::Or)),
                TokenKind::AmpAmp => (3, false, None, Some(LogicalOp::And)),
                TokenKind::Pipe => (4, false, Some(BinaryOp::BitOr), None),
                TokenKind::Caret => (5, false, Some(BinaryOp::BitXor), None),
                TokenKind::Amp => (6, false, Some(BinaryOp::BitAnd), None),
                TokenKind::EqEq => (7, false, Some(BinaryOp::Eq), None),
                TokenKind::BangEq => (7, false, Some(BinaryOp::Ne), None),
                TokenKind::EqEqEq => (7, false, Some(BinaryOp::StrictEq), None),
                TokenKind::BangEqEq => (7, false, Some(BinaryOp::StrictNe), None),
                TokenKind::Lt => (8, false, Some(BinaryOp::Lt), None),
                TokenKind::LtEq => (8, false, Some(BinaryOp::Le), None),
                TokenKind::Gt => (8, false, Some(BinaryOp::Gt), None),
                TokenKind::GtEq => (8, false, Some(BinaryOp::Ge), None),
                TokenKind::In if allow_in => (8, false, Some(BinaryOp::In), None),
                TokenKind::InstanceOf => (8, false, Some(BinaryOp::InstanceOf), None),
                TokenKind::Shl => (9, false, Some(BinaryOp::Shl), None),
                TokenKind::Shr => (9, false, Some(BinaryOp::Shr), None),
                TokenKind::Ushr => (9, false, Some(BinaryOp::Ushr), None),
                TokenKind::Plus => (10, false, Some(BinaryOp::Add), None),
                TokenKind::Minus => (10, false, Some(BinaryOp::Sub), None),
                TokenKind::Star => (11, false, Some(BinaryOp::Mul), None),
                TokenKind::Slash => (11, false, Some(BinaryOp::Div), None),
                TokenKind::Percent => (11, false, Some(BinaryOp::Rem), None),
                TokenKind::StarStar => (12, true, Some(BinaryOp::Pow), None),
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            self.bump()?;
            let next_min = if right_assoc { prec } else { prec + 1 };
            let rhs = if right_assoc {
                self.enter(self.cur.span)?;
                let r = self.parse_binary_expr(next_min, allow_in);
                self.leave();
                r?
            } else {
                self.parse_binary_expr(next_min, allow_in)?
            };
            let span = start.merge(rhs.span);
            lhs = if let Some(op) = bin {
                Expr {
                    span,
                    kind: ExprKind::Binary {
                        op,
                        left: Box::new(lhs),
                        right: Box::new(rhs),
                    },
                }
            } else if let Some(op) = log {
                Expr {
                    span,
                    kind: ExprKind::Logical {
                        op,
                        left: Box::new(lhs),
                        right: Box::new(rhs),
                    },
                }
            } else {
                lhs
            };
        }
        Ok(lhs)
    }

    fn parse_unary_expr(&mut self) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        if self.in_async > 0
            && let TokenKind::Ident(s) = &self.cur.kind
            && s == "await"
        {
            self.bump()?;
            self.enter(start)?;
            let arg = self.parse_unary_expr();
            self.leave();
            let arg = arg?;
            return Ok(Expr {
                span: start.merge(arg.span),
                kind: ExprKind::Await(Box::new(arg)),
            });
        }
        let unary = match self.cur.kind {
            TokenKind::Minus => Some(UnaryOp::Neg),
            TokenKind::Plus => Some(UnaryOp::Pos),
            TokenKind::Bang => Some(UnaryOp::Not),
            TokenKind::Tilde => Some(UnaryOp::BitNot),
            TokenKind::Typeof => Some(UnaryOp::Typeof),
            TokenKind::Void => Some(UnaryOp::Void),
            TokenKind::Delete => Some(UnaryOp::Delete),
            _ => None,
        };
        if let Some(op) = unary {
            self.bump()?;
            self.enter(start)?;
            let arg = self.parse_unary_expr();
            self.leave();
            let arg = arg?;
            return Ok(Expr {
                span: start.merge(arg.span),
                kind: ExprKind::Unary {
                    op,
                    arg: Box::new(arg),
                },
            });
        }
        if matches!(self.cur.kind, TokenKind::PlusPlus | TokenKind::MinusMinus) {
            let op = if matches!(self.bump()?.kind, TokenKind::PlusPlus) {
                UpdateOp::Inc
            } else {
                UpdateOp::Dec
            };
            self.enter(start)?;
            let arg = self.parse_unary_expr();
            self.leave();
            let arg = arg?;
            return Ok(Expr {
                span: start.merge(arg.span),
                kind: ExprKind::Update {
                    op,
                    prefix: true,
                    arg: Box::new(arg),
                },
            });
        }
        let expr = self.parse_lhs_expr()?;
        if !self.cur.had_newline_before
            && matches!(self.cur.kind, TokenKind::PlusPlus | TokenKind::MinusMinus)
        {
            let op = if matches!(self.bump()?.kind, TokenKind::PlusPlus) {
                UpdateOp::Inc
            } else {
                UpdateOp::Dec
            };
            return Ok(Expr {
                span: start.merge(self.cur.span),
                kind: ExprKind::Update {
                    op,
                    prefix: false,
                    arg: Box::new(expr),
                },
            });
        }
        Ok(expr)
    }

    fn parse_lhs_expr(&mut self) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        let mut expr = if self.eat(&TokenKind::New)? {
            if self.eat(&TokenKind::Dot)? {
                if !self.cur.has_escape
                    && matches!(&self.cur.kind, TokenKind::Ident(s) if s == "target")
                {
                    if self.in_non_arrow_fn == 0 {
                        return Err(CompileError::syntax(
                            start,
                            "'new.target' solo es válido dentro de una función",
                        ));
                    }
                    self.bump()?;
                    Expr {
                        span: start.merge(self.cur.span),
                        kind: ExprKind::NewTarget,
                    }
                } else {
                    return Err(CompileError::syntax(
                        self.cur.span,
                        "se esperaba 'target' tras 'new.'",
                    ));
                }
            } else {
                let callee = self.parse_primary_or_member()?;
                let args = if matches!(self.cur.kind, TokenKind::LParen) {
                    self.parse_call_args()?
                } else {
                    Vec::new()
                };
                Expr {
                    span: start.merge(self.cur.span),
                    kind: ExprKind::New {
                        callee: Box::new(callee),
                        args,
                    },
                }
            }
        } else {
            self.parse_primary_expr()?
        };

        loop {
            match self.cur.kind {
                TokenKind::Dot => {
                    self.bump()?;
                    if let TokenKind::PrivateIdent(_) = &self.cur.kind {
                        if let TokenKind::PrivateIdent(name) = self.bump()?.kind {
                            expr = Expr {
                                span: start.merge(self.cur.span),
                                kind: ExprKind::PrivateMember {
                                    object: Box::new(expr),
                                    name,
                                },
                            };
                        }
                    } else {
                        let property = self.parse_prop_name()?;
                        expr = Expr {
                            span: start.merge(self.cur.span),
                            kind: ExprKind::Member {
                                object: Box::new(expr),
                                property,
                            },
                        };
                    }
                }
                TokenKind::LBracket => {
                    self.bump()?;
                    let index = self.parse_expr(true)?;
                    self.expect(&TokenKind::RBracket)?;
                    expr = Expr {
                        span: start.merge(self.cur.span),
                        kind: ExprKind::Index {
                            object: Box::new(expr),
                            index: Box::new(index),
                        },
                    };
                }
                TokenKind::LParen => {
                    let args = self.parse_call_args()?;
                    expr = Expr {
                        span: start.merge(self.cur.span),
                        kind: ExprKind::Call {
                            callee: Box::new(expr),
                            args,
                        },
                    };
                }
                TokenKind::QuestionDot => {
                    let mut ops = Vec::new();
                    loop {
                        let optional = self.eat(&TokenKind::QuestionDot)?;
                        if optional {
                            if let TokenKind::PrivateIdent(_) = &self.cur.kind {
                                if let TokenKind::PrivateIdent(name) = self.bump()?.kind {
                                    ops.push(OptionalOp::PrivateMember { name, optional });
                                }
                            } else if self.eat(&TokenKind::LBracket)? {
                                let index = self.parse_expr(true)?;
                                self.expect(&TokenKind::RBracket)?;
                                ops.push(OptionalOp::Index { index, optional });
                            } else if matches!(self.cur.kind, TokenKind::LParen) {
                                let args = self.parse_call_args()?;
                                ops.push(OptionalOp::Call { args, optional });
                            } else {
                                let property = self.parse_prop_name()?;
                                ops.push(OptionalOp::Member { property, optional });
                            }
                        } else if self.eat(&TokenKind::Dot)? {
                            if let TokenKind::PrivateIdent(_) = &self.cur.kind {
                                if let TokenKind::PrivateIdent(name) = self.bump()?.kind {
                                    ops.push(OptionalOp::PrivateMember {
                                        name,
                                        optional: false,
                                    });
                                }
                            } else {
                                let property = self.parse_prop_name()?;
                                ops.push(OptionalOp::Member {
                                    property,
                                    optional: false,
                                });
                            }
                        } else if self.eat(&TokenKind::LBracket)? {
                            let index = self.parse_expr(true)?;
                            self.expect(&TokenKind::RBracket)?;
                            ops.push(OptionalOp::Index {
                                index,
                                optional: false,
                            });
                        } else if matches!(self.cur.kind, TokenKind::LParen) {
                            let args = self.parse_call_args()?;
                            ops.push(OptionalOp::Call {
                                args,
                                optional: false,
                            });
                        } else {
                            break;
                        }
                    }
                    expr = Expr {
                        span: start.merge(self.cur.span),
                        kind: ExprKind::OptionalChain {
                            base: Box::new(expr),
                            ops,
                        },
                    };
                }
                TokenKind::TemplateNoSub(_, _) | TokenKind::TemplateHead(_, _) => {
                    let (quasis, raw_quasis, exprs) = self.parse_template_parts()?;
                    expr = Expr {
                        span: start.merge(self.cur.span),
                        kind: ExprKind::TaggedTemplate {
                            tag: Box::new(expr),
                            quasis,
                            raw_quasis,
                            exprs,
                        },
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary_or_member(&mut self) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        let mut expr = self.parse_primary_expr()?;
        loop {
            match self.cur.kind {
                TokenKind::Dot => {
                    self.bump()?;
                    if let TokenKind::PrivateIdent(_) = &self.cur.kind {
                        if let TokenKind::PrivateIdent(name) = self.bump()?.kind {
                            expr = Expr {
                                span: start.merge(self.cur.span),
                                kind: ExprKind::PrivateMember {
                                    object: Box::new(expr),
                                    name,
                                },
                            };
                        }
                    } else {
                        let property = self.parse_prop_name()?;
                        expr = Expr {
                            span: start.merge(self.cur.span),
                            kind: ExprKind::Member {
                                object: Box::new(expr),
                                property,
                            },
                        };
                    }
                }
                TokenKind::LBracket => {
                    self.bump()?;
                    let index = self.parse_expr(true)?;
                    self.expect(&TokenKind::RBracket)?;
                    expr = Expr {
                        span: start.merge(self.cur.span),
                        kind: ExprKind::Index {
                            object: Box::new(expr),
                            index: Box::new(index),
                        },
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    #[allow(clippy::type_complexity)]
    fn parse_template_parts(
        &mut self,
    ) -> Result<(Vec<JsLitStr>, Vec<JsLitStr>, Vec<Expr>), CompileError> {
        match &self.cur.kind {
            TokenKind::TemplateNoSub(_, _) => {
                if let TokenKind::TemplateNoSub(cooked, raw) = self.bump()?.kind {
                    Ok((vec![cooked], vec![raw], Vec::new()))
                } else {
                    Ok((
                        vec![JsLitStr(Vec::new())],
                        vec![JsLitStr(Vec::new())],
                        Vec::new(),
                    ))
                }
            }
            TokenKind::TemplateHead(_, _) => {
                let (first, first_raw) = match self.bump()?.kind {
                    TokenKind::TemplateHead(c, r) => (c, r),
                    _ => (JsLitStr(Vec::new()), JsLitStr(Vec::new())),
                };
                let mut quasis = vec![first];
                let mut raw_quasis = vec![first_raw];
                let mut exprs = Vec::new();
                loop {
                    self.lexer.push_template_brace();
                    let expr = self.parse_expr(true)?;
                    self.lexer.pop_template_brace();
                    exprs.push(expr);
                    if !matches!(self.cur.kind, TokenKind::RBrace) {
                        return Err(CompileError::syntax(
                            self.cur.span,
                            "se esperaba '}' en template literal",
                        ));
                    }
                    let cont = self.lexer.continue_template()?;
                    self.cur = self.lexer.next_token()?;
                    match cont.kind {
                        TokenKind::TemplateMiddle(c, r) => {
                            quasis.push(c);
                            raw_quasis.push(r);
                        }
                        TokenKind::TemplateTail(c, r) => {
                            quasis.push(c);
                            raw_quasis.push(r);
                            break;
                        }
                        _ => {
                            return Err(CompileError::syntax(
                                cont.span,
                                "template literal inválido",
                            ));
                        }
                    }
                }
                Ok((quasis, raw_quasis, exprs))
            }
            _ => Err(CompileError::syntax(
                self.cur.span,
                "template literal esperado",
            )),
        }
    }

    fn parse_call_args(&mut self) -> Result<Vec<CallArg>, CompileError> {
        self.expect(&TokenKind::LParen)?;
        let mut args = Vec::new();
        while !matches!(self.cur.kind, TokenKind::RParen | TokenKind::Eof) {
            let is_spread = self.eat(&TokenKind::Ellipsis)?;
            let expr = self.parse_assign_expr(true)?;
            args.push(CallArg { expr, is_spread });
            if !self.eat(&TokenKind::Comma)? {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(args)
    }

    fn parse_primary_expr(&mut self) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        // Cada primaria anidada conserva toda la cadena Pratt en la pila.
        if self.primary_depth >= MAX_PRIMARY_DEPTH {
            return Err(CompileError::recursion(start));
        }
        self.enter_cost(start, PRIMARY_DEPTH_COST)?;
        self.primary_depth += 1;
        let res = self.parse_primary_dispatch(start);
        self.primary_depth -= 1;
        self.leave_cost(PRIMARY_DEPTH_COST);
        res
    }

    fn parse_primary_dispatch(&mut self, start: Span) -> Result<Expr, CompileError> {
        let kind = match self.cur.kind {
            TokenKind::LParen => {
                self.bump()?;
                return self.parse_paren_arrow_or_expr(start, false);
            }
            // No retener los temporales de parse_primary_inner durante el cuerpo.
            TokenKind::Function => {
                let f = self.parse_function(false, false, false)?;
                ExprKind::Function(Box::new(f))
            }
            TokenKind::LBracket => self.parse_array_literal()?,
            TokenKind::LBrace => self.parse_object_literal()?,
            _ => return self.parse_primary_inner(),
        };
        Ok(Expr {
            kind,
            span: start.merge(self.cur.span),
        })
    }

    #[inline(never)]
    fn parse_array_literal(&mut self) -> Result<ExprKind, CompileError> {
        self.bump()?;
        let mut elems = Vec::new();
        while !matches!(self.cur.kind, TokenKind::RBracket | TokenKind::Eof) {
            if self.eat(&TokenKind::Comma)? {
                elems.push(ArrayElem::Hole);
                continue;
            }
            if self.eat(&TokenKind::Ellipsis)? {
                elems.push(ArrayElem::Spread(self.parse_assign_expr(true)?));
            } else {
                elems.push(ArrayElem::Expr(self.parse_assign_expr(true)?));
            }
            if !self.eat(&TokenKind::Comma)? {
                break;
            }
        }
        self.expect(&TokenKind::RBracket)?;
        Ok(ExprKind::Array(elems))
    }

    fn parse_object_literal(&mut self) -> Result<ExprKind, CompileError> {
        self.lexer.note_open_brace();
        self.bump()?;
        let mut props = Vec::new();
        while !matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof) {
            let pstart = self.cur.span;
            if self.eat(&TokenKind::Ellipsis)? {
                let val = self.parse_assign_expr(true)?;
                props.push(ObjectProp {
                    key: PropKey::Ident(String::new()),
                    value: val,
                    is_method: false,
                    is_spread: true,
                    is_shorthand: false,
                    accessor_kind: 0,
                    span: pstart.merge(self.cur.span),
                });
            } else {
                let mut is_async = false;
                let mut is_gen = false;
                let mut accessor_kind = 0u8;
                if !self.cur.has_escape
                    && matches!(&self.cur.kind, TokenKind::Ident(s) if s == "async")
                    && self
                        .peek_next_char_same_line()
                        .is_some_and(|ch| !matches!(ch, ':' | '(' | ',' | '}' | '='))
                {
                    self.bump()?;
                    is_async = true;
                }
                if self.eat(&TokenKind::Star)? {
                    is_gen = true;
                }
                if !is_async
                    && !is_gen
                    && !self.cur.has_escape
                    && matches!(&self.cur.kind, TokenKind::Ident(s) if s == "get" || s == "set")
                {
                    let rest = self.lexer_src_from(self.cur.span.end as usize);
                    let trimmed = rest.trim_start();
                    let next_ch = trimmed.chars().next();
                    if next_ch.is_some()
                        && !matches!(next_ch, Some(':' | '(' | ',' | '}' | '='))
                        && let TokenKind::Ident(kw) = self.bump()?.kind
                    {
                        accessor_kind = if kw == "get" { 1 } else { 2 };
                    }
                }
                let key_tok_has_escape = self.cur.has_escape;
                let key_tok_span = self.cur.span;
                let key = self.parse_prop_key()?;
                let (final_key, value, is_method, is_shorthand) =
                    if is_async || is_gen || accessor_kind != 0 {
                        let saved_gen = self.in_generator;
                        let saved_async = self.in_async;
                        if is_gen {
                            self.in_generator += 1;
                        }
                        if is_async {
                            self.in_async += 1;
                        }
                        let f = self.parse_function(false, true, is_async);
                        self.in_generator = saved_gen;
                        self.in_async = saved_async;
                        let mut f = f?;
                        f.is_generator = is_gen;
                        f.is_async = is_async;
                        if f.params.iter().any(param_has_super_call)
                            || f.body.iter().any(stmt_has_direct_super_call)
                        {
                            return Err(CompileError::syntax(
                                f.span,
                                "no se permite 'super()' en método de objeto",
                            ));
                        }
                        (
                            key,
                            Expr {
                                span: f.span,
                                kind: ExprKind::Function(Box::new(f)),
                            },
                            true,
                            false,
                        )
                    } else if self.eat(&TokenKind::Colon)? {
                        (key, self.parse_assign_expr(true)?, false, false)
                    } else if matches!(self.cur.kind, TokenKind::LParen) {
                        let f = self.parse_function(false, true, false)?;
                        if f.params.iter().any(param_has_super_call)
                            || f.body.iter().any(stmt_has_direct_super_call)
                        {
                            return Err(CompileError::syntax(
                                f.span,
                                "no se permite 'super()' en método de objeto",
                            ));
                        }
                        (
                            key,
                            Expr {
                                span: f.span,
                                kind: ExprKind::Function(Box::new(f)),
                            },
                            true,
                            false,
                        )
                    } else if let PropKey::Ident(ref name) = key {
                        if self.is_strict && name == "static" {
                            return Err(CompileError::syntax(
                                key_tok_span,
                                "identificador reservado 'static' en modo estricto",
                            ));
                        }
                        if key_tok_has_escape
                            && is_escaped_reserved_word(
                                name,
                                self.in_async > 0 || self.is_module,
                                self.in_generator > 0,
                                self.is_strict,
                            )
                        {
                            return Err(CompileError::syntax(
                                key_tok_span,
                                format!("palabra reservada con escape Unicode: '{name}'"),
                            ));
                        }
                        let val = if self.eat(&TokenKind::Eq)? {
                            let def = self.parse_assign_expr(true)?;
                            Expr {
                                span: pstart.merge(def.span),
                                kind: ExprKind::Assign {
                                    op: AssignOp::Assign,
                                    left: Box::new(Expr {
                                        span: pstart,
                                        kind: ExprKind::Ident(name.clone()),
                                    }),
                                    right: Box::new(def),
                                },
                            }
                        } else {
                            Expr {
                                span: pstart,
                                kind: ExprKind::Ident(name.clone()),
                            }
                        };
                        (key.clone(), val, false, true)
                    } else {
                        return Err(CompileError::syntax(
                            pstart,
                            "se esperaba ':' en literal de objeto",
                        ));
                    };
                props.push(ObjectProp {
                    key: final_key,
                    value,
                    is_method,
                    is_spread: false,
                    is_shorthand,
                    accessor_kind,
                    span: pstart.merge(self.cur.span),
                });
            }
            if !self.eat(&TokenKind::Comma)? {
                break;
            }
        }
        let _ = self.lexer.is_template_close_brace();
        self.expect(&TokenKind::RBrace)?;
        Ok(ExprKind::Object(props))
    }

    // Evita reservar los temporales de tokens simples al descender por grupos.
    #[inline(never)]
    fn parse_primary_inner(&mut self) -> Result<Expr, CompileError> {
        let start = self.cur.span;
        let kind = match &self.cur.kind {
            TokenKind::Null => {
                self.bump()?;
                ExprKind::Null
            }
            TokenKind::True => {
                self.bump()?;
                ExprKind::Bool(true)
            }
            TokenKind::False => {
                self.bump()?;
                ExprKind::Bool(false)
            }
            TokenKind::This => {
                self.bump()?;
                ExprKind::This
            }
            TokenKind::Super => {
                self.bump()?;
                match self.cur.kind {
                    TokenKind::LParen => {
                        let args = self.parse_call_args()?;
                        ExprKind::SuperCall { args }
                    }
                    TokenKind::Dot => {
                        self.bump()?;
                        let property = self.parse_prop_name()?;
                        ExprKind::SuperMember { property }
                    }
                    TokenKind::LBracket => {
                        self.bump()?;
                        let index = self.parse_expr(true)?;
                        self.expect(&TokenKind::RBracket)?;
                        ExprKind::SuperIndex {
                            index: Box::new(index),
                        }
                    }
                    _ => {
                        return Err(CompileError::syntax(
                            start,
                            "'super' requiere '(', '.' o '['",
                        ));
                    }
                }
            }
            TokenKind::Number(_) => {
                if let TokenKind::Number(n) = self.bump()?.kind {
                    ExprKind::Number(n)
                } else {
                    ExprKind::Undefined
                }
            }
            TokenKind::LegacyOctal(_) => {
                let tok = self.bump()?;
                if self.is_strict {
                    return Err(CompileError::syntax(
                        tok.span,
                        "literal numérico con cero inicial no permitido en modo estricto",
                    ));
                }
                if let TokenKind::LegacyOctal(n) = tok.kind {
                    ExprKind::Number(n)
                } else {
                    ExprKind::Undefined
                }
            }
            TokenKind::BigInt(_) => {
                if let TokenKind::BigInt(raw) = self.bump()?.kind {
                    ExprKind::BigInt(raw)
                } else {
                    ExprKind::Undefined
                }
            }
            TokenKind::Slash | TokenKind::SlashEq => {
                let slash_start = self.cur.span.start as usize;
                let (pattern, flags) = self.lexer.scan_regex(slash_start)?;
                self.cur = self.lexer.next_token()?;
                ExprKind::RegExp { pattern, flags }
            }
            TokenKind::String(_) => {
                if let TokenKind::String(s) = self.bump()?.kind {
                    ExprKind::String(s)
                } else {
                    ExprKind::Undefined
                }
            }
            TokenKind::TemplateNoSub(_, _) | TokenKind::TemplateHead(_, _) => {
                let (quasis, _raw, exprs) = self.parse_template_parts()?;
                ExprKind::Template { quasis, exprs }
            }
            TokenKind::Ident(s) if s == "async" && !self.cur.has_escape => {
                self.bump()?;
                if matches!(self.cur.kind, TokenKind::Function) {
                    let f = self.parse_function(false, false, true)?;
                    ExprKind::Function(Box::new(f))
                } else if matches!(self.cur.kind, TokenKind::LParen) {
                    self.bump()?;
                    return self.parse_paren_arrow_or_expr(start, true);
                } else if self.is_contextual_ident() && !matches!(self.cur.kind, TokenKind::Of) {
                    let (param_name, pspan) = self.bump_contextual_ident()?;
                    if matches!(self.cur.kind, TokenKind::Arrow) && !self.cur.had_newline_before {
                        self.bump()?;
                        let param = Param {
                            pattern: Pattern {
                                kind: PatternKind::Ident(param_name),
                                span: pspan,
                            },
                            default: None,
                            is_rest: false,
                            span: pspan,
                        };
                        return self.parse_arrow_body_async(start, vec![param], true, true);
                    }
                    return Err(CompileError::syntax(
                        start,
                        "se esperaba '=>' tras parámetro de función async",
                    ));
                } else {
                    ExprKind::Ident(String::from("async"))
                }
            }
            TokenKind::PrivateIdent(_) => {
                if let TokenKind::PrivateIdent(name) = self.bump()?.kind {
                    if self.eat(&TokenKind::In)? {
                        let object = self.parse_binary_expr(9, true)?;
                        ExprKind::PrivateIn {
                            name,
                            object: Box::new(object),
                        }
                    } else {
                        return Err(CompileError::syntax(
                            start,
                            "identificador privado solo válido tras '.' o antes de 'in'",
                        ));
                    }
                } else {
                    ExprKind::Undefined
                }
            }
            TokenKind::Ident(_) | TokenKind::Of => {
                let (s, span) = self.bump_contextual_ident()?;
                if self.in_generator > 0 && s == "yield" {
                    return Err(CompileError::syntax(
                        span,
                        "identificador 'yield' no permitido en generador",
                    ));
                }
                if self.in_async > 0 && s == "await" {
                    return Err(CompileError::syntax(
                        span,
                        "identificador 'await' no permitido en función async",
                    ));
                }
                ExprKind::Ident(s)
            }
            TokenKind::Static if !self.is_strict => {
                let (s, _) = self.bump_contextual_ident()?;
                ExprKind::Ident(s)
            }
            TokenKind::Class => {
                let c = self.parse_class(false)?;
                ExprKind::Class(Box::new(c))
            }
            other => {
                return Err(CompileError::syntax(
                    start,
                    format!("token inesperado en expresión: {other:?}"),
                ));
            }
        };
        Ok(Expr {
            kind,
            span: start.merge(self.cur.span),
        })
    }
}

fn is_escaped_reserved_word(
    s: &str,
    in_async_or_module: bool,
    in_gen: bool,
    is_strict: bool,
) -> bool {
    matches!(
        s,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "new"
            | "null"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
    ) || (in_async_or_module && s == "await")
        || (in_gen && s == "yield")
        || (is_strict
            && matches!(
                s,
                "implements"
                    | "interface"
                    | "let"
                    | "package"
                    | "private"
                    | "protected"
                    | "public"
                    | "static"
                    | "yield"
            ))
}

fn stmt_has_direct_super_call_or_arguments(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::Empty | StmtKind::Debugger | StmtKind::Break(_) | StmtKind::Continue(_) => false,
        StmtKind::Block(ss) => ss.iter().any(stmt_has_direct_super_call_or_arguments),
        StmtKind::VarDecl { decls, .. } => decls.iter().any(|d| {
            d.init
                .as_ref()
                .is_some_and(expr_has_direct_super_call_or_arguments)
                || pat_has_direct_super_call_or_arguments(&d.pattern)
        }),
        StmtKind::Expr(e) | StmtKind::Throw(e) => expr_has_direct_super_call_or_arguments(e),
        StmtKind::Return(e) => e
            .as_ref()
            .is_some_and(expr_has_direct_super_call_or_arguments),
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_has_direct_super_call_or_arguments(cond)
                || stmt_has_direct_super_call_or_arguments(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmt_has_direct_super_call_or_arguments)
        }
        StmtKind::While { cond, body } | StmtKind::DoWhile { body, cond } => {
            expr_has_direct_super_call_or_arguments(cond)
                || stmt_has_direct_super_call_or_arguments(body)
        }
        StmtKind::For {
            init,
            cond,
            update,
            body,
        } => {
            init.as_ref().is_some_and(|i| match i {
                ForInit::Var { decls, .. } => decls.iter().any(|d| {
                    d.init
                        .as_ref()
                        .is_some_and(expr_has_direct_super_call_or_arguments)
                }),
                ForInit::Expr(e) => expr_has_direct_super_call_or_arguments(e),
            }) || cond
                .as_ref()
                .is_some_and(expr_has_direct_super_call_or_arguments)
                || update
                    .as_ref()
                    .is_some_and(expr_has_direct_super_call_or_arguments)
                || stmt_has_direct_super_call_or_arguments(body)
        }
        StmtKind::ForIn { left, right, body }
        | StmtKind::ForOf {
            left, right, body, ..
        } => {
            let l = match left {
                ForEachLeft::Var { pattern, .. } => pat_has_direct_super_call_or_arguments(pattern),
                ForEachLeft::Expr(e) => expr_has_direct_super_call_or_arguments(e),
            };
            l || expr_has_direct_super_call_or_arguments(right)
                || stmt_has_direct_super_call_or_arguments(body)
        }
        StmtKind::Switch {
            discriminant,
            cases,
        } => {
            expr_has_direct_super_call_or_arguments(discriminant)
                || cases.iter().any(|c| {
                    c.test
                        .as_ref()
                        .is_some_and(expr_has_direct_super_call_or_arguments)
                        || c.consequent
                            .iter()
                            .any(stmt_has_direct_super_call_or_arguments)
                })
        }
        StmtKind::Try {
            block,
            catch,
            finally,
        } => {
            block.iter().any(stmt_has_direct_super_call_or_arguments)
                || catch
                    .as_ref()
                    .is_some_and(|c| c.body.iter().any(stmt_has_direct_super_call_or_arguments))
                || finally
                    .as_ref()
                    .is_some_and(|f| f.iter().any(stmt_has_direct_super_call_or_arguments))
        }
        StmtKind::Labeled { body, .. } => stmt_has_direct_super_call_or_arguments(body),
        // Non-arrow function/class declarations create their own `super`/`arguments` scope.
        StmtKind::FunctionDecl(_)
        | StmtKind::ClassDecl(_)
        | StmtKind::Import { .. }
        | StmtKind::Export(_) => false,
    }
}

fn pat_has_direct_super_call_or_arguments(pat: &Pattern) -> bool {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(_) => {}
            PatternKind::Array(els) => {
                for el in els.iter().flatten() {
                    if el
                        .default
                        .as_ref()
                        .is_some_and(expr_has_direct_super_call_or_arguments)
                    {
                        return true;
                    }
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(ps) => {
                for p in ps {
                    if matches!(&p.key, PropKey::Computed(e) if expr_has_direct_super_call_or_arguments(e))
                        || p.default
                            .as_ref()
                            .is_some_and(expr_has_direct_super_call_or_arguments)
                    {
                        return true;
                    }
                    stack.push(&p.value);
                }
            }
        }
    }
    false
}

fn expr_has_direct_super_call_or_arguments(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::SuperCall { .. } => true,
        ExprKind::Ident(n) => n == "arguments",
        // Arrow functions inherit enclosing `super()` and `arguments`.
        ExprKind::Function(f) => {
            f.is_arrow && f.body.iter().any(stmt_has_direct_super_call_or_arguments)
        }
        ExprKind::Class(c) => {
            c.super_class
                .as_deref()
                .is_some_and(expr_has_direct_super_call_or_arguments)
                || c.methods.iter().any(|m| {
                    matches!(&m.key, PropKey::Computed(e) if expr_has_direct_super_call_or_arguments(e))
                })
                || c.fields.iter().any(|f| {
                    matches!(&f.key, PropKey::Computed(e) if expr_has_direct_super_call_or_arguments(e))
                })
        }
        ExprKind::Array(els) => els.iter().any(|el| match el {
            ArrayElem::Hole => false,
            ArrayElem::Expr(e) | ArrayElem::Spread(e) => {
                expr_has_direct_super_call_or_arguments(e)
            }
        }),
        ExprKind::Object(ps) => ps.iter().any(|p| {
            matches!(&p.key, PropKey::Computed(e) if expr_has_direct_super_call_or_arguments(e))
                || expr_has_direct_super_call_or_arguments(&p.value)
        }),
        ExprKind::Template { exprs, .. } | ExprKind::Sequence(exprs) => {
            exprs.iter().any(expr_has_direct_super_call_or_arguments)
        }
        ExprKind::TaggedTemplate { tag, exprs, .. } => {
            expr_has_direct_super_call_or_arguments(tag)
                || exprs.iter().any(expr_has_direct_super_call_or_arguments)
        }
        ExprKind::OptionalChain { base, ops } => {
            expr_has_direct_super_call_or_arguments(base)
                || ops.iter().any(|o| match o {
                    OptionalOp::Index { index, .. } => {
                        expr_has_direct_super_call_or_arguments(index)
                    }
                    OptionalOp::Call { args, .. } => args
                        .iter()
                        .any(|a| expr_has_direct_super_call_or_arguments(&a.expr)),
                    OptionalOp::Member { .. } | OptionalOp::PrivateMember { .. } => false,
                })
        }
        ExprKind::Member { object, .. }
        | ExprKind::PrivateMember { object, .. }
        | ExprKind::PrivateIn { object, .. }
        | ExprKind::Unary { arg: object, .. }
        | ExprKind::Update { arg: object, .. }
        | ExprKind::Await(object) => expr_has_direct_super_call_or_arguments(object),
        ExprKind::Yield { value, .. } => value
            .as_deref()
            .is_some_and(expr_has_direct_super_call_or_arguments),
        ExprKind::SuperIndex { index } => expr_has_direct_super_call_or_arguments(index),
        ExprKind::Index { object, index } => {
            expr_has_direct_super_call_or_arguments(object)
                || expr_has_direct_super_call_or_arguments(index)
        }
        ExprKind::Call { callee, args } | ExprKind::New { callee, args } => {
            expr_has_direct_super_call_or_arguments(callee)
                || args
                    .iter()
                    .any(|a| expr_has_direct_super_call_or_arguments(&a.expr))
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Logical { left, right, .. }
        | ExprKind::Assign { left, right, .. } => {
            expr_has_direct_super_call_or_arguments(left)
                || expr_has_direct_super_call_or_arguments(right)
        }
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_has_direct_super_call_or_arguments(cond)
                || expr_has_direct_super_call_or_arguments(then_expr)
                || expr_has_direct_super_call_or_arguments(else_expr)
        }
        ExprKind::Undefined
        | ExprKind::Null
        | ExprKind::Bool(_)
        | ExprKind::Number(_)
        | ExprKind::BigInt(_)
        | ExprKind::String(_)
        | ExprKind::RegExp { .. }
        | ExprKind::This
        | ExprKind::NewTarget
        | ExprKind::SuperMember { .. } => false,
    }
}

fn collect_pat_names_local(pat: &Pattern, out: &mut std::collections::BTreeSet<String>) {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(n) => {
                out.insert(n.clone());
            }
            PatternKind::Array(els) => {
                for el in els.iter().rev().flatten() {
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(ps) => {
                for p in ps.iter().rev() {
                    stack.push(&p.value);
                }
            }
        }
    }
}

fn top_level_lexical_conflict(
    stmt: &Stmt,
    param_names: &std::collections::BTreeSet<String>,
) -> Option<String> {
    match &stmt.kind {
        StmtKind::VarDecl {
            kind: VarKind::Let | VarKind::Const,
            decls,
        } => {
            let mut names = std::collections::BTreeSet::new();
            for d in decls {
                collect_pat_names_local(&d.pattern, &mut names);
            }
            names.into_iter().find(|n| param_names.contains(n))
        }
        StmtKind::ClassDecl(c) => c
            .name
            .as_ref()
            .filter(|n| param_names.contains(*n))
            .cloned(),
        _ => None,
    }
}

fn collect_var_declared_names(stmt: &Stmt, out: &mut std::collections::BTreeSet<String>) {
    let mut stack = vec![stmt];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            StmtKind::VarDecl {
                kind: VarKind::Var,
                decls,
            } => {
                for d in decls {
                    collect_pat_names_local(&d.pattern, out);
                }
            }
            StmtKind::Block(ss) => {
                for s in ss.iter().rev() {
                    stack.push(s);
                }
            }
            StmtKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                if let Some(eb) = else_branch {
                    stack.push(eb);
                }
                stack.push(then_branch);
            }
            StmtKind::While { body, .. }
            | StmtKind::DoWhile { body, .. }
            | StmtKind::Labeled { body, .. } => stack.push(body),
            StmtKind::For { init, body, .. } => {
                if let Some(ForInit::Var {
                    kind: VarKind::Var,
                    decls,
                }) = init
                {
                    for d in decls {
                        collect_pat_names_local(&d.pattern, out);
                    }
                }
                stack.push(body);
            }
            StmtKind::ForIn { left, body, .. } | StmtKind::ForOf { left, body, .. } => {
                if let ForEachLeft::Var {
                    kind: VarKind::Var,
                    pattern,
                } = left
                {
                    collect_pat_names_local(pattern, out);
                }
                stack.push(body);
            }
            StmtKind::Switch { cases, .. } => {
                for c in cases.iter().rev() {
                    for s in c.consequent.iter().rev() {
                        stack.push(s);
                    }
                }
            }
            StmtKind::Try {
                block,
                catch,
                finally,
            } => {
                if let Some(fin) = finally {
                    for s in fin.iter().rev() {
                        stack.push(s);
                    }
                }
                if let Some(c) = catch {
                    for s in c.body.iter().rev() {
                        stack.push(s);
                    }
                }
                for s in block.iter().rev() {
                    stack.push(s);
                }
            }
            _ => {}
        }
    }
}

fn collect_pat_names_vec(pat: &Pattern, out: &mut Vec<String>) {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(n) => out.push(n.clone()),
            PatternKind::Array(els) => {
                for el in els.iter().rev().flatten() {
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(ps) => {
                for p in ps.iter().rev() {
                    stack.push(&p.value);
                }
            }
        }
    }
}

fn check_lexical_redeclarations<'s>(
    stmts: impl IntoIterator<Item = &'s Stmt>,
    is_strict: bool,
) -> Result<(), CompileError> {
    let mut lexicals: std::collections::BTreeMap<String, Span> = std::collections::BTreeMap::new();
    let mut plain_funcs: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut vars: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut names = Vec::new();
    for st in stmts {
        collect_var_declared_names(st, &mut vars);
        match &st.kind {
            StmtKind::VarDecl {
                kind: VarKind::Let | VarKind::Const,
                decls,
            } => {
                names.clear();
                for d in decls {
                    collect_pat_names_vec(&d.pattern, &mut names);
                }
                for n in &names {
                    if plain_funcs.contains(n) || lexicals.insert(n.clone(), st.span).is_some() {
                        return Err(CompileError::syntax(
                            st.span,
                            format!("redeclaración léxica de '{n}'"),
                        ));
                    }
                }
            }
            StmtKind::ClassDecl(c) => {
                if let Some(n) = &c.name
                    && (plain_funcs.contains(n) || lexicals.insert(n.clone(), st.span).is_some())
                {
                    return Err(CompileError::syntax(
                        st.span,
                        format!("redeclaración léxica de '{n}'"),
                    ));
                }
            }
            StmtKind::FunctionDecl(f) => {
                if let Some(n) = &f.name {
                    if is_strict || f.is_async || f.is_generator {
                        if plain_funcs.contains(n) || lexicals.insert(n.clone(), st.span).is_some()
                        {
                            return Err(CompileError::syntax(
                                st.span,
                                format!("redeclaración léxica de '{n}'"),
                            ));
                        }
                    } else if lexicals.contains_key(n) {
                        return Err(CompileError::syntax(
                            st.span,
                            format!("redeclaración léxica de '{n}'"),
                        ));
                    } else {
                        plain_funcs.insert(n.clone());
                    }
                }
            }
            _ => {}
        }
    }
    for (n, span) in lexicals {
        if vars.contains(&n) {
            return Err(CompileError::syntax(
                span,
                format!("redeclaración entre declaración léxica y 'var' para '{n}'"),
            ));
        }
    }
    Ok(())
}

fn param_has_forbidden_expr(p: &Param, forbid_await: bool, forbid_yield: bool) -> bool {
    if !forbid_await && !forbid_yield {
        return false;
    }
    pat_has_forbidden_expr(&p.pattern, forbid_await, forbid_yield)
        || p.default
            .as_ref()
            .is_some_and(|e| expr_has_forbidden_expr(e, forbid_await, forbid_yield))
}

fn pat_has_forbidden_expr(pat: &Pattern, forbid_await: bool, forbid_yield: bool) -> bool {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(_) => {}
            PatternKind::Array(els) => {
                for el in els.iter().flatten() {
                    if el
                        .default
                        .as_ref()
                        .is_some_and(|e| expr_has_forbidden_expr(e, forbid_await, forbid_yield))
                    {
                        return true;
                    }
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(ps) => {
                for p in ps {
                    if matches!(&p.key, PropKey::Computed(e) if expr_has_forbidden_expr(e, forbid_await, forbid_yield))
                        || p.default
                            .as_ref()
                            .is_some_and(|e| expr_has_forbidden_expr(e, forbid_await, forbid_yield))
                    {
                        return true;
                    }
                    stack.push(&p.value);
                }
            }
        }
    }
    false
}

fn expr_has_forbidden_expr(expr: &Expr, forbid_await: bool, forbid_yield: bool) -> bool {
    match &expr.kind {
        ExprKind::Await(inner) => {
            forbid_await || expr_has_forbidden_expr(inner, forbid_await, forbid_yield)
        }
        ExprKind::Yield { value, .. } => {
            forbid_yield
                || value
                    .as_deref()
                    .is_some_and(|e| expr_has_forbidden_expr(e, forbid_await, forbid_yield))
        }
        ExprKind::Function(_) | ExprKind::Class(_) => false,
        ExprKind::Array(els) => els.iter().any(|el| match el {
            ArrayElem::Hole => false,
            ArrayElem::Expr(e) | ArrayElem::Spread(e) => {
                expr_has_forbidden_expr(e, forbid_await, forbid_yield)
            }
        }),
        ExprKind::Object(ps) => ps.iter().any(|p| {
            matches!(&p.key, PropKey::Computed(e) if expr_has_forbidden_expr(e, forbid_await, forbid_yield))
                || expr_has_forbidden_expr(&p.value, forbid_await, forbid_yield)
        }),
        ExprKind::Template { exprs, .. } | ExprKind::Sequence(exprs) => exprs
            .iter()
            .any(|e| expr_has_forbidden_expr(e, forbid_await, forbid_yield)),
        ExprKind::TaggedTemplate { tag, exprs, .. } => {
            expr_has_forbidden_expr(tag, forbid_await, forbid_yield)
                || exprs
                    .iter()
                    .any(|e| expr_has_forbidden_expr(e, forbid_await, forbid_yield))
        }
        ExprKind::OptionalChain { base, ops } => {
            expr_has_forbidden_expr(base, forbid_await, forbid_yield)
                || ops.iter().any(|o| match o {
                    OptionalOp::Index { index, .. } => {
                        expr_has_forbidden_expr(index, forbid_await, forbid_yield)
                    }
                    OptionalOp::Call { args, .. } => args
                        .iter()
                        .any(|a| expr_has_forbidden_expr(&a.expr, forbid_await, forbid_yield)),
                    OptionalOp::Member { .. } | OptionalOp::PrivateMember { .. } => false,
                })
        }
        ExprKind::Member { object, .. }
        | ExprKind::PrivateMember { object, .. }
        | ExprKind::PrivateIn { object, .. }
        | ExprKind::Unary { arg: object, .. }
        | ExprKind::Update { arg: object, .. } => {
            expr_has_forbidden_expr(object, forbid_await, forbid_yield)
        }
        ExprKind::SuperIndex { index } => expr_has_forbidden_expr(index, forbid_await, forbid_yield),
        ExprKind::Index { object, index } => {
            expr_has_forbidden_expr(object, forbid_await, forbid_yield)
                || expr_has_forbidden_expr(index, forbid_await, forbid_yield)
        }
        ExprKind::Call { callee, args } | ExprKind::New { callee, args } => {
            expr_has_forbidden_expr(callee, forbid_await, forbid_yield)
                || args
                    .iter()
                    .any(|a| expr_has_forbidden_expr(&a.expr, forbid_await, forbid_yield))
        }
        ExprKind::SuperCall { args } => args
            .iter()
            .any(|a| expr_has_forbidden_expr(&a.expr, forbid_await, forbid_yield)),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Logical { left, right, .. }
        | ExprKind::Assign { left, right, .. } => {
            expr_has_forbidden_expr(left, forbid_await, forbid_yield)
                || expr_has_forbidden_expr(right, forbid_await, forbid_yield)
        }
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_has_forbidden_expr(cond, forbid_await, forbid_yield)
                || expr_has_forbidden_expr(then_expr, forbid_await, forbid_yield)
                || expr_has_forbidden_expr(else_expr, forbid_await, forbid_yield)
        }
        _ => false,
    }
}

fn param_has_super_call(p: &Param) -> bool {
    pat_has_super_call(&p.pattern) || p.default.as_ref().is_some_and(expr_has_direct_super_call)
}

fn pat_has_super_call(pat: &Pattern) -> bool {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(_) => {}
            PatternKind::Array(els) => {
                for el in els.iter().flatten() {
                    if el.default.as_ref().is_some_and(expr_has_direct_super_call) {
                        return true;
                    }
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(ps) => {
                for p in ps {
                    if matches!(&p.key, PropKey::Computed(e) if expr_has_direct_super_call(e))
                        || p.default.as_ref().is_some_and(expr_has_direct_super_call)
                    {
                        return true;
                    }
                    stack.push(&p.value);
                }
            }
        }
    }
    false
}

fn stmt_has_direct_super_call(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::Block(ss) => ss.iter().any(stmt_has_direct_super_call),
        StmtKind::VarDecl { decls, .. } => decls.iter().any(|d| {
            d.init.as_ref().is_some_and(expr_has_direct_super_call)
                || pat_has_super_call(&d.pattern)
        }),
        StmtKind::Expr(e) | StmtKind::Throw(e) => expr_has_direct_super_call(e),
        StmtKind::Return(e) => e.as_ref().is_some_and(expr_has_direct_super_call),
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_has_direct_super_call(cond)
                || stmt_has_direct_super_call(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmt_has_direct_super_call)
        }
        StmtKind::While { cond, body } | StmtKind::DoWhile { body, cond } => {
            expr_has_direct_super_call(cond) || stmt_has_direct_super_call(body)
        }
        StmtKind::For {
            init,
            cond,
            update,
            body,
        } => {
            init.as_ref().is_some_and(|i| match i {
                ForInit::Var { decls, .. } => decls
                    .iter()
                    .any(|d| d.init.as_ref().is_some_and(expr_has_direct_super_call)),
                ForInit::Expr(e) => expr_has_direct_super_call(e),
            }) || cond.as_ref().is_some_and(expr_has_direct_super_call)
                || update.as_ref().is_some_and(expr_has_direct_super_call)
                || stmt_has_direct_super_call(body)
        }
        StmtKind::ForIn { left, right, body }
        | StmtKind::ForOf {
            left, right, body, ..
        } => {
            let l = match left {
                ForEachLeft::Var { pattern, .. } => pat_has_super_call(pattern),
                ForEachLeft::Expr(e) => expr_has_direct_super_call(e),
            };
            l || expr_has_direct_super_call(right) || stmt_has_direct_super_call(body)
        }
        StmtKind::Switch {
            discriminant,
            cases,
        } => {
            expr_has_direct_super_call(discriminant)
                || cases.iter().any(|c| {
                    c.test.as_ref().is_some_and(expr_has_direct_super_call)
                        || c.consequent.iter().any(stmt_has_direct_super_call)
                })
        }
        StmtKind::Try {
            block,
            catch,
            finally,
        } => {
            block.iter().any(stmt_has_direct_super_call)
                || catch
                    .as_ref()
                    .is_some_and(|c| c.body.iter().any(stmt_has_direct_super_call))
                || finally
                    .as_ref()
                    .is_some_and(|f| f.iter().any(stmt_has_direct_super_call))
        }
        StmtKind::Labeled { body, .. } => stmt_has_direct_super_call(body),
        _ => false,
    }
}

fn expr_has_direct_super_call(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::SuperCall { .. } => true,
        ExprKind::Function(f) => f.is_arrow && f.body.iter().any(stmt_has_direct_super_call),
        ExprKind::Class(_) => false,
        ExprKind::Array(els) => els.iter().any(|el| match el {
            ArrayElem::Hole => false,
            ArrayElem::Expr(e) | ArrayElem::Spread(e) => expr_has_direct_super_call(e),
        }),
        ExprKind::Object(ps) => ps.iter().any(|p| {
            matches!(&p.key, PropKey::Computed(e) if expr_has_direct_super_call(e))
                || expr_has_direct_super_call(&p.value)
        }),
        ExprKind::Template { exprs, .. } | ExprKind::Sequence(exprs) => {
            exprs.iter().any(expr_has_direct_super_call)
        }
        ExprKind::TaggedTemplate { tag, exprs, .. } => {
            expr_has_direct_super_call(tag) || exprs.iter().any(expr_has_direct_super_call)
        }
        ExprKind::OptionalChain { base, ops } => {
            expr_has_direct_super_call(base)
                || ops.iter().any(|o| match o {
                    OptionalOp::Index { index, .. } => expr_has_direct_super_call(index),
                    OptionalOp::Call { args, .. } => {
                        args.iter().any(|a| expr_has_direct_super_call(&a.expr))
                    }
                    OptionalOp::Member { .. } | OptionalOp::PrivateMember { .. } => false,
                })
        }
        ExprKind::Member { object, .. }
        | ExprKind::PrivateMember { object, .. }
        | ExprKind::PrivateIn { object, .. }
        | ExprKind::Unary { arg: object, .. }
        | ExprKind::Update { arg: object, .. }
        | ExprKind::Await(object) => expr_has_direct_super_call(object),
        ExprKind::Yield { value, .. } => value.as_deref().is_some_and(expr_has_direct_super_call),
        ExprKind::SuperIndex { index } => expr_has_direct_super_call(index),
        ExprKind::Index { object, index } => {
            expr_has_direct_super_call(object) || expr_has_direct_super_call(index)
        }
        ExprKind::Call { callee, args } | ExprKind::New { callee, args } => {
            expr_has_direct_super_call(callee)
                || args.iter().any(|a| expr_has_direct_super_call(&a.expr))
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Logical { left, right, .. }
        | ExprKind::Assign { left, right, .. } => {
            expr_has_direct_super_call(left) || expr_has_direct_super_call(right)
        }
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_has_direct_super_call(cond)
                || expr_has_direct_super_call(then_expr)
                || expr_has_direct_super_call(else_expr)
        }
        _ => false,
    }
}

fn check_no_dup_pattern_names(
    pat: &Pattern,
    seen: &mut std::collections::BTreeSet<String>,
) -> Result<(), CompileError> {
    let mut stack = vec![pat];
    while let Some(cur) = stack.pop() {
        match &cur.kind {
            PatternKind::Ident(n) => {
                if !seen.insert(n.clone()) {
                    return Err(CompileError::syntax(
                        cur.span,
                        format!("parámetro duplicado no permitido: '{n}'"),
                    ));
                }
            }
            PatternKind::Array(els) => {
                for el in els.iter().rev().flatten() {
                    stack.push(&el.pattern);
                }
            }
            PatternKind::Object(ps) => {
                for p in ps.iter().rev() {
                    stack.push(&p.value);
                }
            }
        }
    }
    Ok(())
}

fn has_use_strict_directive(stmts: &[Stmt]) -> bool {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Expr(expr) => match &expr.kind {
                ExprKind::String(JsLitStr(units)) => {
                    let target: Vec<u16> = "use strict".encode_utf16().collect();
                    if units == &target {
                        return true;
                    }
                }
                _ => break,
            },
            _ => break,
        }
    }
    false
}

fn expr_to_arrow_params(mut expr: Expr) -> Result<Vec<Param>, CompileError> {
    let sp = expr.span;
    let items = match expr.take_kind() {
        ExprKind::Sequence(items) => items,
        other => vec![Expr {
            kind: other,
            span: sp,
        }],
    };
    expr_items_to_arrow_params(items)
}

fn expr_items_to_arrow_params(items: Vec<Expr>) -> Result<Vec<Param>, CompileError> {
    let mut params = Vec::with_capacity(items.len());
    for mut item in items {
        let sp = item.span;
        match item.take_kind() {
            ExprKind::Ident(name) => params.push(Param {
                pattern: Pattern {
                    kind: PatternKind::Ident(name),
                    span: sp,
                },
                default: None,
                is_rest: false,
                span: sp,
            }),
            ExprKind::Assign {
                op: AssignOp::Assign,
                left,
                right,
            } => {
                let pat = expr_to_pattern(*left)?;
                params.push(Param {
                    pattern: pat,
                    default: Some(*right),
                    is_rest: false,
                    span: sp,
                });
            }
            other => {
                let pat = expr_to_pattern(Expr {
                    kind: other,
                    span: sp,
                })?;
                params.push(Param {
                    pattern: pat,
                    default: None,
                    is_rest: false,
                    span: sp,
                });
            }
        }
    }
    Ok(params)
}

fn expr_to_pattern(root: Expr) -> Result<Pattern, CompileError> {
    fn split_default(mut expr: Expr) -> (Expr, Option<Expr>) {
        if matches!(
            expr.kind,
            ExprKind::Assign {
                op: AssignOp::Assign,
                ..
            }
        ) && let ExprKind::Assign { left, right, .. } = expr.take_kind()
        {
            return (*left, Some(*right));
        }
        (expr, None)
    }
    enum Task {
        Enter(Expr),
        BuildArray {
            span: Span,
            meta: Vec<Option<(bool, Option<Expr>)>>,
        },
        BuildObject {
            span: Span,
            meta: Vec<(PropKey, bool, Option<Expr>)>,
        },
    }
    let mut tasks = vec![Task::Enter(root)];
    let mut values: Vec<Pattern> = Vec::new();
    while let Some(task) = tasks.pop() {
        match task {
            Task::Enter(mut expr) => {
                let sp = expr.span;
                match expr.take_kind() {
                    ExprKind::Ident(name) => values.push(Pattern {
                        kind: PatternKind::Ident(name),
                        span: sp,
                    }),
                    ExprKind::Array(elems) => {
                        let mut meta = Vec::with_capacity(elems.len());
                        let mut children = Vec::new();
                        for el in elems {
                            match el {
                                ArrayElem::Hole => meta.push(None),
                                ArrayElem::Expr(e) => {
                                    let (e, default) = split_default(e);
                                    meta.push(Some((false, default)));
                                    children.push(e);
                                }
                                ArrayElem::Spread(e) => {
                                    meta.push(Some((true, None)));
                                    children.push(e);
                                }
                            }
                        }
                        tasks.push(Task::BuildArray { span: sp, meta });
                        for child in children.into_iter().rev() {
                            tasks.push(Task::Enter(child));
                        }
                    }
                    ExprKind::Object(props) => {
                        let mut meta = Vec::with_capacity(props.len());
                        let mut children = Vec::new();
                        for p in props {
                            let (value, default) = if p.is_spread {
                                (p.value, None)
                            } else {
                                split_default(p.value)
                            };
                            meta.push((p.key, p.is_spread, default));
                            children.push(value);
                        }
                        tasks.push(Task::BuildObject { span: sp, meta });
                        for child in children.into_iter().rev() {
                            tasks.push(Task::Enter(child));
                        }
                    }
                    _ => {
                        return Err(CompileError::syntax(
                            sp,
                            "parámetro de función flecha inválido",
                        ));
                    }
                }
            }
            Task::BuildArray { span, meta } => {
                let non_hole = meta.iter().filter(|m| m.is_some()).count();
                let start = values.len() - non_hole;
                let mut child_iter = values.drain(start..);
                let mut out = Vec::with_capacity(meta.len());
                for m in meta {
                    match m {
                        None => out.push(None),
                        Some((is_rest, default)) => out.push(Some(ArrayPatElem {
                            pattern: child_iter.next().unwrap(),
                            default,
                            is_rest,
                        })),
                    }
                }
                drop(child_iter);
                values.push(Pattern {
                    kind: PatternKind::Array(out),
                    span,
                });
            }
            Task::BuildObject { span, meta } => {
                let start = values.len() - meta.len();
                let mut child_iter = values.drain(start..);
                let mut out = Vec::with_capacity(meta.len());
                for (key, is_rest, default) in meta {
                    out.push(ObjectPatProp {
                        key,
                        value: child_iter.next().unwrap(),
                        default,
                        is_rest,
                    });
                }
                drop(child_iter);
                values.push(Pattern {
                    kind: PatternKind::Object(out),
                    span,
                });
            }
        }
    }
    Ok(values.pop().unwrap())
}
