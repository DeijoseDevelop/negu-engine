//! Frontend ECMAScript de Negu Engine (`ADR-0012`, especificación v4.0 §08):
//! `Lexer -> Parser/AST -> HIR -> Emisor de acumulador -> .nbc`.

pub mod ast;
pub mod codegen;
pub mod error;
mod fxhash;
pub mod hir;
pub mod lexer;
pub mod parser;
pub mod span;

pub use codegen::CompileOptions;
pub use error::{CompileError, CompileErrorKind};

use std::time::Instant;

use negu_bytecode::{VerifiedModule, decode_and_verify, op, opcodes};

/// Métricas por etapa de compilación (`E1`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompileStageMetrics {
    pub parse_ns: u64,
    pub hir_ns: u64,
    pub codegen_ns: u64,
    pub total_ns: u64,
    pub nbc_bytes: usize,
    pub atom_count: usize,
    pub const_count: usize,
    pub fn_count: usize,
    pub max_frame_size: u16,
    pub total_insns: usize,
    pub wide_insns: usize,
}

/// Compila código fuente ECMAScript y devuelve el contenedor `.nbc` junto con
/// métricas de tiempo por fase y tamaño del bytecode producido.
pub fn compile_with_metrics(
    source: &str,
    opts: CompileOptions,
    is_module: bool,
) -> Result<(Vec<u8>, CompileStageMetrics), CompileError> {
    let t0 = Instant::now();
    let mut parser = parser::Parser::new(source)?;
    let script = if is_module {
        parser.parse_module()?
    } else {
        parser.parse_script()?
    };
    let t1 = Instant::now();
    let analysis = hir::analyze_script(&script);
    let t2 = Instant::now();
    let bytes = codegen::compile_inner(source, &script, analysis, opts, is_module, None)?;
    let t3 = Instant::now();

    let mut metrics = CompileStageMetrics {
        parse_ns: (t1 - t0).as_nanos() as u64,
        hir_ns: (t2 - t1).as_nanos() as u64,
        codegen_ns: (t3 - t2).as_nanos() as u64,
        total_ns: (t3 - t0).as_nanos() as u64,
        nbc_bytes: bytes.len(),
        ..CompileStageMetrics::default()
    };
    if let Ok(v) = decode_and_verify(&bytes) {
        metrics.atom_count = v.atoms().len();
        metrics.const_count = v.constants().len();
        metrics.fn_count = v.functions().len();
        for f in v.functions() {
            if f.frame_size > metrics.max_frame_size {
                metrics.max_frame_size = f.frame_size;
            }
            let code = &v.code()[f.code_offset as usize..(f.code_offset + f.code_len) as usize];
            let mut pc = 0usize;
            while pc < code.len() {
                let first = code[pc];
                pc += 1;
                let (opcode, wide) = if first == op::WIDE {
                    let n = code[pc];
                    pc += 1;
                    metrics.wide_insns += 1;
                    (n, true)
                } else {
                    (first, false)
                };
                metrics.total_insns += 1;
                if let Some(s) = opcodes::spec(opcode) {
                    pc += opcodes::operands_len(s, wide);
                } else {
                    break;
                }
            }
        }
    }
    Ok((bytes, metrics))
}

/// Variante de referencia sin plegado de constantes para validación diferencial (`E3`).
pub fn compile_to_nbc_reference(
    source: &str,
    opts: CompileOptions,
) -> Result<Vec<u8>, CompileError> {
    let mut parser = parser::Parser::new(source)?;
    let script = parser.parse_script()?;
    let analysis = hir::analyze_script(&script);
    codegen::compile_inner_opt(source, &script, analysis, opts, false, None, false)
}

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
