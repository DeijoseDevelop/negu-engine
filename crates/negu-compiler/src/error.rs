//! Errores de compilación mapeables a fases `parse`/`resolution` de Test262.

use crate::span::Span;
use core::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompileErrorKind {
    SyntaxError,
    EarlyReferenceError,
    RecursionLimitExceeded,
    ResourceLimitExceeded,
}

impl CompileErrorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SyntaxError => "SyntaxError",
            Self::EarlyReferenceError => "ReferenceError",
            Self::RecursionLimitExceeded => "SyntaxError",
            Self::ResourceLimitExceeded => "RangeError",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    pub kind: CompileErrorKind,
    pub span: Span,
    pub message: String,
}

impl CompileError {
    pub fn syntax(span: Span, msg: impl Into<String>) -> Self {
        Self {
            kind: CompileErrorKind::SyntaxError,
            span,
            message: msg.into(),
        }
    }

    pub fn early_ref(span: Span, msg: impl Into<String>) -> Self {
        Self {
            kind: CompileErrorKind::EarlyReferenceError,
            span,
            message: msg.into(),
        }
    }

    pub fn recursion(span: Span) -> Self {
        Self {
            kind: CompileErrorKind::RecursionLimitExceeded,
            span,
            message: String::from("se excedió la profundidad máxima de análisis"),
        }
    }

    pub fn resource(span: Span, msg: impl Into<String>) -> Self {
        Self {
            kind: CompileErrorKind::ResourceLimitExceeded,
            span,
            message: msg.into(),
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.message)
    }
}

impl std::error::Error for CompileError {}
