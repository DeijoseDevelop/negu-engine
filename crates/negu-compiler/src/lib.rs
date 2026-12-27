//! Frontend ECMAScript de Negu Engine (`ADR-0012`, especificación v4.0 §08):
//! `Lexer -> Parser/AST -> HIR -> Emisor de acumulador -> .nbc`.

pub mod ast;
pub mod codegen;
pub mod error;
pub mod hir;
pub mod lexer;
pub mod parser;
pub mod span;

pub use codegen::CompileOptions;
pub use error::{CompileError, CompileErrorKind};

use negu_bytecode::{VerifiedModule, decode_and_verify};

/// Compila código fuente ECMAScript a un contenedor binario `.nbc` v1.2.
pub fn compile_to_nbc(source: &str, opts: CompileOptions) -> Result<Vec<u8>, CompileError> {
    let mut parser = parser::Parser::new(source)?;
    let script = parser.parse_script()?;
    let analysis = hir::analyze_script(&script);
    codegen::compile_script_to_nbc(source, &script, analysis, opts)
}

pub type LocalNames = Vec<Vec<negu_bytecode::LocalVarSpan>>;
pub fn compile_to_nbc_with_locals(
    source: &str,
    opts: CompileOptions,
) -> Result<(Vec<u8>, LocalNames), CompileError> {
    let script = parser::Parser::new(source)?.parse_script()?;
    let mut locals = Vec::new();
    let bytes = codegen::compile_inner(
        source,
        &script,
        hir::analyze_script(&script),
        opts,
        false,
        Some(&mut locals),
    )?;
    Ok((bytes, locals))
}

/// Compila un módulo ES (`import`/`export`) a un contenedor `.nbc` v1.2.
pub fn compile_module_to_nbc(source: &str, opts: CompileOptions) -> Result<Vec<u8>, CompileError> {
    let mut parser = parser::Parser::new(source)?;
    let module = parser.parse_module()?;
    let analysis = hir::analyze_script(&module);
    codegen::compile_module_to_nbc(source, &module, analysis, opts)
}

/// Compila y verifica inmediatamente el bytecode `.nbc` generado.
pub fn compile_and_verify(
    source: &str,
    opts: CompileOptions,
) -> Result<VerifiedModule, CompileError> {
    let bytes = compile_to_nbc(source, opts)?;
    decode_and_verify(&bytes)
        .map_err(|err| CompileError::resource(span::Span::default(), format!("{err:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_and_verifies_phase3_workloads_and_es6_syntax() {
        let samples = [
            "1 + 2;",
            "var acc = 0; for (var i = 0; i < 10; i++) { acc += (i * 3 + 7) % 5; }",
            "function fib(n) { if (n < 2) return n; return fib(n - 1) + fib(n - 2); } fib(10);",
            "function counter(step) { var value = 0; return function () { value += step; return value; }; }",
            "const f = (a, b = 1) => `${a}:${b}`; f(2);",
            "class Point { constructor(x, y) { this.x = x; this.y = y; } sum() { return this.x + this.y; } }",
            "try { throw new Error('boom'); } catch (e) { e.message; } finally { 1; }",
            "const [a, , b = 3] = [1, 2]; const { x, y: z } = { x: a, y: b };",
        ];
        for src in samples {
            let verified = compile_and_verify(src, CompileOptions { emit_debug: true })
                .unwrap_or_else(|e| panic!("falló {src}: {e}"));
            assert!(!verified.functions().is_empty());
        }
    }

    #[test]
    fn rejects_invalid_syntax_and_deep_nesting() {
        for bad in ["const x;", "return 1;", "break;", "try {}", "let a = ("] {
            assert!(
                compile_to_nbc(bad, CompileOptions::default()).is_err(),
                "debió rechazarse: {bad:?}"
            );
        }
        let deep = "(".repeat(300) + "1" + &")".repeat(300);
        let err = compile_to_nbc(&deep, CompileOptions::default()).unwrap_err();
        assert_eq!(err.kind, CompileErrorKind::RecursionLimitExceeded);
    }
}
