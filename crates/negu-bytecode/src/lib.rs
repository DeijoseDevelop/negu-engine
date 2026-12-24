//! Representación en memoria del bytecode de acumulador (ADR-0007).
//! No constituye todavía el contenedor binario serializado `.nbc` (Fase 3).
#![no_std]

extern crate alloc;

use alloc::boxed::Box;

/// Opcodes de la máquina virtual de acumulador (codificación de 1 byte).
pub mod op {
    pub const LDI8: u8 = 0x01;
    pub const LDK: u8 = 0x02;
    pub const LDA: u8 = 0x03;
    pub const STA: u8 = 0x04;
    pub const ADD: u8 = 0x10;
    pub const SUB: u8 = 0x11;
    pub const MUL: u8 = 0x12;
    pub const DIV: u8 = 0x13;
    pub const REM: u8 = 0x14;
    pub const LT: u8 = 0x15;
    pub const LE: u8 = 0x16;
    pub const NEG: u8 = 0x17;
    pub const STRICT_EQ: u8 = 0x18;
    pub const JMP: u8 = 0x20;
    pub const JMP_FALSE: u8 = 0x21;
    pub const RET: u8 = 0x24;
    pub const NEW_OBJ: u8 = 0x30;
    pub const NEW_ARRAY: u8 = 0x31;
    pub const GET_PROP: u8 = 0x32;
    pub const SET_PROP: u8 = 0x33;
    pub const GET_ELEM: u8 = 0x34;
    pub const SET_ELEM: u8 = 0x35;
}

/// Programa de bytecode de acumulador en memoria (flujo de bytes independiente
/// del layout de structs de Rust).
#[derive(Debug, Clone)]
pub struct Program {
    pub code: Box<[u8]>,
    /// Patrones IEEE 754 `f64` (en bits `u64`) del pool de constantes.
    pub constants: Box<[u64]>,
    pub frame_size: u8,
}
