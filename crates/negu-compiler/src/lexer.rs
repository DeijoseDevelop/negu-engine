//! Tokenizador ECMAScript con soporte de ASI (detección de terminador de
//! línea), escapes Unicode completos (incluyendo *lone surrogates*) y
//! template literals.

use crate::ast::JsLitStr;
use crate::error::CompileError;
use crate::span::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    PrivateIdent(String),
    Number(f64),
    LegacyOctal(f64),
    BigInt(String),
    String(JsLitStr),
    TemplateHead(JsLitStr, JsLitStr),
    TemplateMiddle(JsLitStr, JsLitStr),
    TemplateTail(JsLitStr, JsLitStr),
    TemplateNoSub(JsLitStr, JsLitStr),
    // Palabras clave
    Var,
    Let,
    Const,
    Function,
    Return,
    If,
    Else,
    While,
    Do,
    For,
    In,
    Of,
    Break,
    Continue,
    Switch,
    Case,
    Default,
    Try,
    Catch,
    Finally,
    Throw,
    New,
    This,
    Super,
    True,
    False,
    Null,
    Typeof,
    Void,
    Delete,
    InstanceOf,
    Class,
    Extends,
    Static,
    Enum,
    Debugger,
    // Puntuación y operadores
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Dot,
    Ellipsis,
    Comma,
    Semi,
    Colon,
    Question,
    QuestionDot,
    Nullish,
    Arrow,
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    PlusPlus,
    MinusMinus,
    Eq,
    EqEq,
    EqEqEq,
    Bang,
    BangEq,
    BangEqEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Shl,
    Shr,
    Ushr,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    Caret,
    Tilde,
    PlusEq,
    MinusEq,
    StarEq,
    StarStarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    UshrEq,
    AmpAmpEq,
    PipePipeEq,
    NullishEq,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub had_newline_before: bool,
    pub has_escape: bool,
}

pub struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    pub had_newline: bool,
    template_brace_stack: Vec<u32>,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            had_newline: false,
            template_brace_stack: Vec::new(),
        }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining_from(&self, byte_pos: usize) -> &str {
        self.src.get(byte_pos..).unwrap_or("")
    }

    pub fn push_template_brace(&mut self) {
        self.template_brace_stack.push(0);
    }

    pub fn note_open_brace(&mut self) {
        if let Some(depth) = self.template_brace_stack.last_mut() {
            *depth += 1;
        }
    }

    pub fn is_template_close_brace(&mut self) -> bool {
        if let Some(depth) = self.template_brace_stack.last_mut() {
            if *depth == 0 {
                return true;
            }
            *depth -= 1;
        }
        false
    }

    pub fn pop_template_brace(&mut self) {
        self.template_brace_stack.pop();
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    #[inline]
    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    #[inline]
    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), CompileError> {
        self.had_newline = false;
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | 0x0B | 0x0C) => {
                    self.pos += 1;
                }
                Some(b'\n' | b'\r') => {
                    self.had_newline = true;
                    self.pos += 1;
                }
                Some(b'/') if self.peek_at(1) == Some(b'/') => {
                    self.pos += 2;
                    while let Some(b) = self.peek() {
                        if b == b'\n' || b == b'\r' {
                            break;
                        }
                        if b >= 0x80 {
                            if let Some(ch) = self.peek_char() {
                                if ch == '\u{2028}' || ch == '\u{2029}' {
                                    break;
                                }
                                self.pos += ch.len_utf8();
                            } else {
                                break;
                            }
                        } else {
                            self.pos += 1;
                        }
                    }
                }
                Some(b'/') if self.peek_at(1) == Some(b'*') => {
                    let start = self.pos;
                    self.pos += 2;
                    let mut closed = false;
                    while let Some(b) = self.peek() {
                        if b == b'*' && self.peek_at(1) == Some(b'/') {
                            self.pos += 2;
                            closed = true;
                            break;
                        }
                        if b == b'\n' || b == b'\r' {
                            self.had_newline = true;
                            self.pos += 1;
                        } else if b >= 0x80 {
                            if let Some(ch) = self.peek_char() {
                                if ch == '\u{2028}' || ch == '\u{2029}' {
                                    self.had_newline = true;
                                }
                                self.pos += ch.len_utf8();
                            } else {
                                break;
                            }
                        } else {
                            self.pos += 1;
                        }
                    }
                    if !closed {
                        return Err(CompileError::syntax(
                            Span::new(start, self.pos),
                            "comentario de bloque sin cerrar",
                        ));
                    }
                }
                Some(b) if b >= 0x80 => {
                    if let Some(ch) = self.peek_char() {
                        if ch == '\u{2028}' || ch == '\u{2029}' {
                            self.had_newline = true;
                            self.pos += ch.len_utf8();
                        } else if ch.is_whitespace() || ch == '\u{FEFF}' {
                            self.pos += ch.len_utf8();
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    pub fn next_token(&mut self) -> Result<Token, CompileError> {
        self.skip_ws_and_comments()?;
        let had_newline_before = self.had_newline;
        let start = self.pos;
        let Some(b) = self.peek() else {
            return Ok(Token {
                kind: TokenKind::Eof,
                span: Span::new(start, start),
                had_newline_before,
                has_escape: false,
            });
        };

        let mut has_escape = false;
        let kind = match b {
            b'(' => {
                self.pos += 1;
                TokenKind::LParen
            }
            b')' => {
                self.pos += 1;
                TokenKind::RParen
            }
            b'{' => {
                self.pos += 1;
                TokenKind::LBrace
            }
            b'}' => {
                self.pos += 1;
                TokenKind::RBrace
            }
            b'[' => {
                self.pos += 1;
                TokenKind::LBracket
            }
            b']' => {
                self.pos += 1;
                TokenKind::RBracket
            }
            b',' => {
                self.pos += 1;
                TokenKind::Comma
            }
            b';' => {
                self.pos += 1;
                TokenKind::Semi
            }
            b':' => {
                self.pos += 1;
                TokenKind::Colon
            }
            b'~' => {
                self.pos += 1;
                TokenKind::Tilde
            }
            b'.' => {
                if self.peek_at(1) == Some(b'.') && self.peek_at(2) == Some(b'.') {
                    self.pos += 3;
                    TokenKind::Ellipsis
                } else if self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) {
                    self.read_number(start)?
                } else {
                    self.pos += 1;
                    TokenKind::Dot
                }
            }
            b'?' => {
                self.pos += 1;
                if self.peek() == Some(b'?') {
                    self.pos += 1;
                    if self.peek() == Some(b'=') {
                        self.pos += 1;
                        TokenKind::NullishEq
                    } else {
                        TokenKind::Nullish
                    }
                } else if self.peek() == Some(b'.')
                    && !self.peek_at(1).is_some_and(|c| c.is_ascii_digit())
                {
                    self.pos += 1;
                    TokenKind::QuestionDot
                } else {
                    TokenKind::Question
                }
            }
            b'+' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'+') => {
                        self.pos += 1;
                        TokenKind::PlusPlus
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::PlusEq
                    }
                    _ => TokenKind::Plus,
                }
            }
            b'-' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'-') => {
                        self.pos += 1;
                        TokenKind::MinusMinus
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::MinusEq
                    }
                    _ => TokenKind::Minus,
                }
            }
            b'*' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'*') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::StarStarEq
                        } else {
                            TokenKind::StarStar
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::StarEq
                    }
                    _ => TokenKind::Star,
                }
            }
            b'/' => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    TokenKind::SlashEq
                } else {
                    TokenKind::Slash
                }
            }
            b'%' => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    TokenKind::PercentEq
                } else {
                    TokenKind::Percent
                }
            }
            b'=' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'=') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::EqEqEq
                        } else {
                            TokenKind::EqEq
                        }
                    }
                    Some(b'>') => {
                        self.pos += 1;
                        TokenKind::Arrow
                    }
                    _ => TokenKind::Eq,
                }
            }
            b'!' => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    if self.peek() == Some(b'=') {
                        self.pos += 1;
                        TokenKind::BangEqEq
                    } else {
                        TokenKind::BangEq
                    }
                } else {
                    TokenKind::Bang
                }
            }
            b'<' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'<') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::ShlEq
                        } else {
                            TokenKind::Shl
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::LtEq
                    }
                    _ => TokenKind::Lt,
                }
            }
            b'>' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'>') => {
                        self.pos += 1;
                        match self.peek() {
                            Some(b'>') => {
                                self.pos += 1;
                                if self.peek() == Some(b'=') {
                                    self.pos += 1;
                                    TokenKind::UshrEq
                                } else {
                                    TokenKind::Ushr
                                }
                            }
                            Some(b'=') => {
                                self.pos += 1;
                                TokenKind::ShrEq
                            }
                            _ => TokenKind::Shr,
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::GtEq
                    }
                    _ => TokenKind::Gt,
                }
            }
            b'&' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'&') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::AmpAmpEq
                        } else {
                            TokenKind::AmpAmp
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::AmpEq
                    }
                    _ => TokenKind::Amp,
                }
            }
            b'|' => {
                self.pos += 1;
                match self.peek() {
                    Some(b'|') => {
                        self.pos += 1;
                        if self.peek() == Some(b'=') {
                            self.pos += 1;
                            TokenKind::PipePipeEq
                        } else {
                            TokenKind::PipePipe
                        }
                    }
                    Some(b'=') => {
                        self.pos += 1;
                        TokenKind::PipeEq
                    }
                    _ => TokenKind::Pipe,
                }
            }
            b'^' => {
                self.pos += 1;
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    TokenKind::CaretEq
                } else {
                    TokenKind::Caret
                }
            }
            b'#' => {
                self.pos += 1;
                let id_start = self.pos;
                let (tk, esc) = self.read_ident_or_keyword(id_start)?;
                has_escape = esc;
                match tk {
                    TokenKind::Ident(s) => TokenKind::PrivateIdent(s),
                    _ => match self.src.get(id_start..self.pos) {
                        Some(s) if !s.is_empty() => TokenKind::PrivateIdent(String::from(s)),
                        _ => {
                            return Err(CompileError::syntax(
                                Span::new(start, self.pos),
                                "se esperaba identificador tras '#'",
                            ));
                        }
                    },
                }
            }
            b'\'' | b'"' => self.read_string(b, start)?,
            b'`' => self.read_template(start, true)?,
            b'0'..=b'9' => self.read_number(start)?,
            _ => {
                let (tk, esc) = self.read_ident_or_keyword(start)?;
                has_escape = esc;
                tk
            }
        };

        Ok(Token {
            kind,
            span: Span::new(start, self.pos),
            had_newline_before,
            has_escape,
        })
    }

    pub fn continue_template(&mut self) -> Result<Token, CompileError> {
        let start = self.pos;
        let kind = self.read_template(start, false)?;
        Ok(Token {
            kind,
            span: Span::new(start, self.pos),
            had_newline_before: false,
            has_escape: false,
        })
    }

    fn read_escape(&mut self, start: usize) -> Result<Vec<u16>, CompileError> {
        let Some(esc) = self.bump_char() else {
            return Err(CompileError::syntax(
                Span::new(start, self.pos),
                "secuencia de escape incompleta",
            ));
        };
        let mut units = Vec::with_capacity(2);
        match esc {
            'n' => units.push(b'\n' as u16),
            'r' => units.push(b'\r' as u16),
            't' => units.push(b'\t' as u16),
            'b' => units.push(0x08),
            'f' => units.push(0x0C),
            'v' => units.push(0x0B),
            '\\' => units.push(b'\\' as u16),
            '\'' => units.push(b'\'' as u16),
            '"' => units.push(b'"' as u16),
            '`' => units.push(b'`' as u16),
            '$' => units.push(b'$' as u16),
            '0' => units.push(0),
            '\n' | '\u{2028}' | '\u{2029}' => {}
            '\r' => {
                if self.peek() == Some(b'\n') {
                    self.pos += 1;
                }
            }
            'x' => {
                let code = self.read_hex_digits(2, start)?;
                units.push(code as u16);
            }
            'u' => {
                if self.peek() == Some(b'{') {
                    self.pos += 1;
                    let mut val = 0u32;
                    let mut digits = 0;
                    while let Some(b) = self.peek() {
                        if b == b'}' {
                            self.pos += 1;
                            break;
                        }
                        let d = hex_val(b).ok_or_else(|| {
                            CompileError::syntax(
                                Span::new(start, self.pos),
                                "escape Unicode inválido",
                            )
                        })?;
                        val = val
                            .checked_mul(16)
                            .and_then(|v| v.checked_add(d as u32))
                            .ok_or_else(|| {
                                CompileError::syntax(
                                    Span::new(start, self.pos),
                                    "code point Unicode fuera de rango",
                                )
                            })?;
                        digits += 1;
                        self.pos += 1;
                    }
                    if digits == 0 || val > 0x10_FFFF {
                        return Err(CompileError::syntax(
                            Span::new(start, self.pos),
                            "code point Unicode fuera de rango",
                        ));
                    }
                    if val <= 0xFFFF {
                        units.push(val as u16);
                    } else {
                        let v = val - 0x10000;
                        units.push((0xD800 + (v >> 10)) as u16);
                        units.push((0xDC00 + (v & 0x3FF)) as u16);
                    }
                } else {
                    let code = self.read_hex_digits(4, start)?;
                    units.push(code as u16);
                }
            }
            other => {
                let mut buf = [0u16; 2];
                for &u in other.encode_utf16(&mut buf).iter() {
                    units.push(u);
                }
            }
        }
        Ok(units)
    }

    fn read_hex_digits(&mut self, count: usize, start: usize) -> Result<u32, CompileError> {
        let mut val = 0u32;
        for _ in 0..count {
            let b = self.bump().ok_or_else(|| {
                CompileError::syntax(Span::new(start, self.pos), "escape hexadecimal incompleto")
            })?;
            let d = hex_val(b).ok_or_else(|| {
                CompileError::syntax(Span::new(start, self.pos), "dígito hexadecimal inválido")
            })?;
            val = (val << 4) | d as u32;
        }
        Ok(val)
    }

    fn read_string(&mut self, quote: u8, start: usize) -> Result<TokenKind, CompileError> {
        self.pos += 1;
        let mut out = Vec::new();
        while let Some(ch) = self.bump_char() {
            if ch as u32 == quote as u32 {
                return Ok(TokenKind::String(JsLitStr(out)));
            }
            if ch == '\n' || ch == '\r' {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos),
                    "salto de línea sin escapar en literal string",
                ));
            }
            if ch == '\\' {
                let esc = self.read_escape(start)?;
                out.extend(esc);
            } else {
                let mut buf = [0u16; 2];
                for &u in ch.encode_utf16(&mut buf).iter() {
                    out.push(u);
                }
            }
        }
        Err(CompileError::syntax(
            Span::new(start, self.pos),
            "literal string sin cerrar",
        ))
    }

    fn read_template(&mut self, start: usize, is_head: bool) -> Result<TokenKind, CompileError> {
        if is_head {
            self.pos += 1; // '`'
        }
        let mut cooked = Vec::new();
        let mut raw = Vec::new();
        while let Some(ch) = self.bump_char() {
            if ch == '`' {
                return Ok(if is_head {
                    TokenKind::TemplateNoSub(JsLitStr(cooked), JsLitStr(raw))
                } else {
                    TokenKind::TemplateTail(JsLitStr(cooked), JsLitStr(raw))
                });
            }
            if ch == '$' && self.peek() == Some(b'{') {
                self.pos += 1;
                return Ok(if is_head {
                    TokenKind::TemplateHead(JsLitStr(cooked), JsLitStr(raw))
                } else {
                    TokenKind::TemplateMiddle(JsLitStr(cooked), JsLitStr(raw))
                });
            }
            if ch == '\r' {
                if self.peek() == Some(b'\n') {
                    self.pos += 1;
                }
                cooked.push(b'\n' as u16);
                raw.push(b'\n' as u16);
            } else if ch == '\\' {
                raw.push(b'\\' as u16);
                let esc_start = self.pos;
                cooked.extend(self.read_escape(start)?);
                let raw_slice = &self.src[esc_start..self.pos];
                let mut chars = raw_slice.chars().peekable();
                while let Some(rc) = chars.next() {
                    if rc == '\r' {
                        if chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        raw.push(b'\n' as u16);
                    } else {
                        let mut buf = [0u16; 2];
                        raw.extend_from_slice(rc.encode_utf16(&mut buf));
                    }
                }
            } else {
                let mut buf = [0u16; 2];
                for &u in ch.encode_utf16(&mut buf).iter() {
                    cooked.push(u);
                    raw.push(u);
                }
            }
        }
        Err(CompileError::syntax(
            Span::new(start, self.pos),
            "template literal sin cerrar",
        ))
    }

    pub fn scan_regex(&mut self, slash_start: usize) -> Result<(JsLitStr, String), CompileError> {
        self.pos = slash_start + 1;
        let mut pat = Vec::new();
        let mut in_class = false;
        let mut closed = false;
        while let Some(ch) = self.bump_char() {
            if ch == '\n' || ch == '\r' || ch == '\u{2028}' || ch == '\u{2029}' {
                return Err(CompileError::syntax(
                    Span::new(slash_start, self.pos),
                    "salto de línea en literal RegExp",
                ));
            }
            if ch == '\\' {
                let mut buf = [0u16; 2];
                for &u in ch.encode_utf16(&mut buf).iter() {
                    pat.push(u);
                }
                let Some(next) = self.bump_char() else {
                    return Err(CompileError::syntax(
                        Span::new(slash_start, self.pos),
                        "escape incompleto en literal RegExp",
                    ));
                };
                if next == '\n' || next == '\r' || next == '\u{2028}' || next == '\u{2029}' {
                    return Err(CompileError::syntax(
                        Span::new(slash_start, self.pos),
                        "salto de línea escapado en literal RegExp",
                    ));
                }
                for &u in next.encode_utf16(&mut buf).iter() {
                    pat.push(u);
                }
                continue;
            }
            if ch == '[' {
                in_class = true;
            } else if ch == ']' {
                in_class = false;
            } else if ch == '/' && !in_class {
                closed = true;
                break;
            }
            let mut buf = [0u16; 2];
            for &u in ch.encode_utf16(&mut buf).iter() {
                pat.push(u);
            }
        }
        if !closed {
            return Err(CompileError::syntax(
                Span::new(slash_start, self.pos),
                "literal RegExp sin cerrar",
            ));
        }
        let mut flags = String::new();
        while let Some(b) = self.peek() {
            if b.is_ascii_alphabetic() {
                flags.push(b as char);
                self.pos += 1;
            } else {
                break;
            }
        }
        Ok((JsLitStr(pat), flags))
    }

    fn read_number(&mut self, start: usize) -> Result<TokenKind, CompileError> {
        if self.peek() == Some(b'0') {
            match self.peek_at(1) {
                Some(b'x' | b'X') => {
                    self.pos += 2;
                    return self.read_radix(16, start);
                }
                Some(b'b' | b'B') => {
                    self.pos += 2;
                    return self.read_radix(2, start);
                }
                Some(b'o' | b'O') => {
                    self.pos += 2;
                    return self.read_radix(8, start);
                }
                _ => {}
            }
        }

        let mut buf = String::new();
        let mut has_dot_or_exp = false;
        let starts_zero = self.peek() == Some(b'0');
        let mut int_digits = 0usize;
        let mut int_has_underscore = false;
        let mut prev_underscore = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                buf.push(b as char);
                int_digits += 1;
                prev_underscore = false;
                self.pos += 1;
            } else if b == b'_' {
                if int_digits == 0 || prev_underscore {
                    return Err(CompileError::syntax(
                        Span::new(start, self.pos + 1),
                        "separador numérico inválido",
                    ));
                }
                int_has_underscore = true;
                prev_underscore = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if prev_underscore {
            return Err(CompileError::syntax(
                Span::new(start, self.pos),
                "separador numérico al final del literal",
            ));
        }
        let leading_zero_multi = starts_zero && int_digits > 1;
        if starts_zero && int_has_underscore {
            return Err(CompileError::syntax(
                Span::new(start, self.pos),
                "separador numérico inválido tras cero inicial",
            ));
        }
        if self.peek() == Some(b'.') {
            has_dot_or_exp = true;
            buf.push('.');
            self.pos += 1;
            let mut frac_digits = 0usize;
            let mut frac_prev_underscore = false;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    buf.push(b as char);
                    frac_digits += 1;
                    frac_prev_underscore = false;
                    self.pos += 1;
                } else if b == b'_' {
                    if frac_digits == 0 || frac_prev_underscore {
                        return Err(CompileError::syntax(
                            Span::new(start, self.pos + 1),
                            "separador numérico inválido en parte fraccionaria",
                        ));
                    }
                    frac_prev_underscore = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if frac_prev_underscore {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos),
                    "separador numérico al final de la parte fraccionaria",
                ));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            has_dot_or_exp = true;
            buf.push('e');
            self.pos += 1;
            if let Some(s @ (b'+' | b'-')) = self.peek() {
                buf.push(s as char);
                self.pos += 1;
            }
            let mut exp_digits = 0usize;
            let mut exp_prev_underscore = false;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    buf.push(b as char);
                    exp_digits += 1;
                    exp_prev_underscore = false;
                    self.pos += 1;
                } else if b == b'_' {
                    if exp_digits == 0 || exp_prev_underscore {
                        return Err(CompileError::syntax(
                            Span::new(start, self.pos + 1),
                            "separador numérico inválido en exponente",
                        ));
                    }
                    exp_prev_underscore = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if exp_digits == 0 || exp_prev_underscore {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos),
                    "exponente numérico inválido",
                ));
            }
        }
        if self.peek() == Some(b'n') {
            if has_dot_or_exp {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos + 1),
                    "literal BigInt no admite decimales ni exponente",
                ));
            }
            if leading_zero_multi {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos + 1),
                    "literal BigInt no admite cero inicial",
                ));
            }
            self.pos += 1;
            return Ok(TokenKind::BigInt(buf));
        }
        if leading_zero_multi && !has_dot_or_exp {
            let val = if buf.bytes().all(|b| matches!(b, b'0'..=b'7')) {
                let mut v = 0.0f64;
                for b in buf.bytes() {
                    v = v * 8.0 + (b - b'0') as f64;
                }
                v
            } else {
                buf.parse::<f64>().map_err(|_| {
                    CompileError::syntax(Span::new(start, self.pos), "literal numérico inválido")
                })?
            };
            return Ok(TokenKind::LegacyOctal(val));
        }
        let val = buf.parse::<f64>().map_err(|_| {
            CompileError::syntax(Span::new(start, self.pos), "literal numérico inválido")
        })?;
        Ok(TokenKind::Number(val))
    }

    fn read_radix(&mut self, radix: u32, start: usize) -> Result<TokenKind, CompileError> {
        let mut val = 0.0f64;
        let mut any = false;
        let mut prev_underscore = false;
        let mut raw = String::new();
        while let Some(b) = self.peek() {
            if b == b'_' {
                if !any || prev_underscore {
                    return Err(CompileError::syntax(
                        Span::new(start, self.pos + 1),
                        "separador numérico inválido",
                    ));
                }
                prev_underscore = true;
                self.pos += 1;
                continue;
            }
            let d = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'f' => (b - b'a' + 10) as u32,
                b'A'..=b'F' => (b - b'A' + 10) as u32,
                _ => break,
            };
            if d >= radix {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos),
                    "dígito inválido para la base numérica",
                ));
            }
            raw.push(b as char);
            val = val * radix as f64 + d as f64;
            any = true;
            prev_underscore = false;
            self.pos += 1;
        }
        if !any {
            return Err(CompileError::syntax(
                Span::new(start, self.pos),
                "literal numérico vacío",
            ));
        }
        if prev_underscore {
            return Err(CompileError::syntax(
                Span::new(start, self.pos),
                "separador numérico al final del literal",
            ));
        }
        if self.peek() == Some(b'n') {
            self.pos += 1;
            let prefix = match radix {
                16 => "0x",
                8 => "0o",
                2 => "0b",
                _ => "",
            };
            return Ok(TokenKind::BigInt(format!("{prefix}{raw}")));
        }
        Ok(TokenKind::Number(val))
    }

    fn read_ident_unicode_escape(&mut self, start: usize) -> Result<char, CompileError> {
        // Consume `\u` already checked by caller.
        self.pos += 2;
        let val = if self.peek() == Some(b'{') {
            self.pos += 1;
            let mut v = 0u32;
            let mut digits = 0usize;
            let mut closed = false;
            while let Some(b) = self.peek() {
                if b == b'}' {
                    self.pos += 1;
                    closed = true;
                    break;
                }
                let d = hex_val(b).ok_or_else(|| {
                    CompileError::syntax(Span::new(start, self.pos), "escape Unicode inválido")
                })?;
                v = v
                    .checked_mul(16)
                    .and_then(|acc| acc.checked_add(d as u32))
                    .ok_or_else(|| {
                        CompileError::syntax(
                            Span::new(start, self.pos),
                            "code point Unicode fuera de rango",
                        )
                    })?;
                digits += 1;
                self.pos += 1;
            }
            if !closed || digits == 0 || v > 0x10_FFFF {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos),
                    "escape Unicode inválido en identificador",
                ));
            }
            v
        } else {
            self.read_hex_digits(4, start)?
        };
        if (0xD800..=0xDFFF).contains(&val) {
            return Err(CompileError::syntax(
                Span::new(start, self.pos),
                "subrogado no permitido en identificador",
            ));
        }
        char::from_u32(val).ok_or_else(|| {
            CompileError::syntax(
                Span::new(start, self.pos),
                "code point Unicode inválido en identificador",
            )
        })
    }

    fn read_ident_or_keyword(&mut self, start: usize) -> Result<(TokenKind, bool), CompileError> {
        let mut has_escape = false;
        let mut decoded = String::new();
        let first = if self.peek() == Some(b'\\') {
            if self.peek_at(1) != Some(b'u') {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos + 1),
                    "carácter inesperado '\\'",
                ));
            }
            has_escape = true;
            self.read_ident_unicode_escape(start)?
        } else if let Some(b) = self.peek()
            && b < 0x80
        {
            self.pos += 1;
            b as char
        } else {
            let Some(ch) = self.peek_char() else {
                return Err(CompileError::syntax(
                    Span::new(start, self.pos),
                    "carácter inesperado",
                ));
            };
            self.pos += ch.len_utf8();
            ch
        };
        if !is_ident_start(first) {
            return Err(CompileError::syntax(
                Span::new(start, self.pos),
                format!("carácter inesperado '{first}'"),
            ));
        }
        if has_escape {
            decoded.push(first);
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
                self.pos += 1;
                if has_escape {
                    decoded.push(b as char);
                }
            } else if b == b'\\' {
                if self.peek_at(1) != Some(b'u') {
                    break;
                }
                if !has_escape {
                    decoded.push_str(&self.src[start..self.pos]);
                    has_escape = true;
                }
                let ch = self.read_ident_unicode_escape(start)?;
                if !is_ident_continue(ch) {
                    return Err(CompileError::syntax(
                        Span::new(start, self.pos),
                        format!("escape Unicode inválido '{ch}' en identificador"),
                    ));
                }
                decoded.push(ch);
            } else if b < 0x80 {
                break;
            } else if let Some(ch) = self.peek_char()
                && is_ident_continue(ch)
            {
                self.pos += ch.len_utf8();
                if has_escape {
                    decoded.push(ch);
                }
            } else {
                break;
            }
        }
        if has_escape {
            return Ok((TokenKind::Ident(decoded), true));
        }
        let text = &self.src[start..self.pos];
        let kind = match text {
            "var" => TokenKind::Var,
            "let" => TokenKind::Let,
            "const" => TokenKind::Const,
            "function" => TokenKind::Function,
            "return" => TokenKind::Return,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "do" => TokenKind::Do,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "of" => TokenKind::Of,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "switch" => TokenKind::Switch,
            "case" => TokenKind::Case,
            "default" => TokenKind::Default,
            "try" => TokenKind::Try,
            "catch" => TokenKind::Catch,
            "finally" => TokenKind::Finally,
            "throw" => TokenKind::Throw,
            "new" => TokenKind::New,
            "this" => TokenKind::This,
            "super" => TokenKind::Super,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "null" => TokenKind::Null,
            "typeof" => TokenKind::Typeof,
            "void" => TokenKind::Void,
            "delete" => TokenKind::Delete,
            "instanceof" => TokenKind::InstanceOf,
            "class" => TokenKind::Class,
            "extends" => TokenKind::Extends,
            "static" => TokenKind::Static,
            "enum" => TokenKind::Enum,
            "debugger" => TokenKind::Debugger,
            _ => TokenKind::Ident(text.to_string()),
        };
        Ok((kind, false))
    }
}

#[inline]
fn is_ident_start(ch: char) -> bool {
    ch != '\u{2E2F}'
        && (ch == '_'
            || ch == '$'
            || ch.is_alphabetic()
            || matches!(
                ch,
                '\u{1885}' | '\u{1886}' | '\u{2118}' | '\u{212E}' | '\u{309B}' | '\u{309C}'
            ))
}

#[inline]
fn is_ident_continue(ch: char) -> bool {
    ch != '\u{2E2F}'
        && (is_ident_start(ch)
            || ch.is_alphanumeric()
            || matches!(
                ch,
                '\u{00B7}' | '\u{0387}' | '\u{1369}'
                    ..='\u{1371}' | '\u{19DA}' | '\u{200C}' | '\u{200D}'
            ))
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
