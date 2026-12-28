//! ISA de acumulador (`ADR-0007`), contenedor binario `.nbc` v1.0,
//! verificador estructural obligatorio y desensamblador (`ADR-0011`).
//! Núcleo `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.
#![no_std]

extern crate alloc;

pub mod checksum;
pub mod disasm;
pub mod format;
pub mod opcodes;
pub mod verify;

use alloc::boxed::Box;

pub use disasm::disassemble;

/// Intervalo léxico externo al formato NBC, con extremo final exclusivo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalVarSpan {
    pub name: alloc::string::String,
    pub reg: u16,
    pub start_pc: u32,
    pub end_pc: u32,
}
pub use format::{
    AtomEntry, CHECKSUM_END, CHECKSUM_OFFSET, Constant, DebugEntry, EncodeError, ExceptionHandler,
    FunctionDesc, HEADER_SIZE, HandlerKind, MAX_NBC_BYTES, MAX_SECTION_COUNT, Module, ModuleExport,
    ModuleImport, NBC_MAGIC, NBC_MAJOR, NBC_MINOR, NO_ATOM, NO_PARENT_FN, SECTION_ENTRY_SIZE,
    SUPPORTED_FEATURES, SectionKind, UpvalueDesc, encode, fn_flags,
};
pub use opcodes::{OpSpec, OperandKind, can_widen, is_terminator, op, operands_len, spec};
pub use verify::{
    BorrowedAtom, BorrowedModule, SectionSummary, VerifiedHeader, VerifiedModule, VerifyError,
    decode_and_verify, decode_and_verify_arc, required_verify_scratch, verify_borrowed,
};

/// Programa legacy en memoria (Fases 1 y 2); se mantiene temporalmente para
/// transición ordenada hacia `VerifiedModule` en `ADR-0013`.
#[derive(Debug, Clone)]
pub struct Program {
    pub code: Box<[u8]>,
    /// Patrones IEEE 754 `f64` (en bits `u64`) del pool de constantes.
    pub constants: Box<[u64]>,
    pub frame_size: u8,
}
