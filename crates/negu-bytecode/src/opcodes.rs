//! Opcodes de la ISA virtual de acumulador `.nbc` v1.0 (`ADR-0007`, `ADR-0011`).
//!
//! La tabla `spec(opcode)` es la única fuente de verdad compartida entre el
//! emisor (`negu-compiler`), el verificador (`verify`), el desensamblador
//! (`disasm`) y la VM (`negu-vm`).

/// Códigos de operación de 1 byte.
pub mod op {
    // --- Constantes e inmediatos ---
    pub const LD_UNDEF: u8 = 0x00;
    pub const LDI8: u8 = 0x01;
    pub const LDK: u8 = 0x02;
    pub const LDA: u8 = 0x03;
    pub const STA: u8 = 0x04;
    pub const LD_NULL: u8 = 0x05;
    pub const LD_TRUE: u8 = 0x06;
    pub const LD_FALSE: u8 = 0x07;
    pub const LD_UNINIT: u8 = 0x08;
    pub const LD_HOLE: u8 = 0x09;
    pub const LD_THIS: u8 = 0x0A;
    pub const LD_ARGS: u8 = 0x0B;
    pub const MOV: u8 = 0x0C;
    pub const CHECK_TDZ: u8 = 0x0D;

    // --- Ámbitos globales y upvalues (closures) ---
    pub const LOAD_GLOBAL: u8 = 0x0E;
    pub const STORE_GLOBAL: u8 = 0x0F;

    // --- Aritmética, bits, comparación y unarios ---
    pub const ADD: u8 = 0x10;
    pub const SUB: u8 = 0x11;
    pub const MUL: u8 = 0x12;
    pub const DIV: u8 = 0x13;
    pub const REM: u8 = 0x14;
    pub const LT: u8 = 0x15;
    pub const LE: u8 = 0x16;
    pub const NEG: u8 = 0x17;
    pub const STRICT_EQ: u8 = 0x18;
    pub const STRICT_NE: u8 = 0x19;
    pub const EQ: u8 = 0x1A;
    pub const NE: u8 = 0x1B;
    pub const GT: u8 = 0x1C;
    pub const GE: u8 = 0x1D;
    pub const POW: u8 = 0x1E;
    pub const POS: u8 = 0x1F;

    // --- Control de flujo y excepciones ---
    pub const JMP: u8 = 0x20;
    pub const JMP_FALSE: u8 = 0x21;
    pub const JMP_TRUE: u8 = 0x22;
    pub const JMP_NULLISH: u8 = 0x23;
    pub const RET: u8 = 0x24;
    pub const THROW: u8 = 0x25;
    pub const ENTER_FINALLY: u8 = 0x26;
    pub const END_FINALLY: u8 = 0x27;

    // --- Objetos, arrays, propiedades e iteración ---
    pub const NEW_OBJ: u8 = 0x30;
    pub const NEW_ARRAY: u8 = 0x31;
    pub const GET_PROP: u8 = 0x32;
    pub const SET_PROP: u8 = 0x33;
    pub const GET_ELEM: u8 = 0x34;
    pub const SET_ELEM: u8 = 0x35;
    pub const DEL_PROP: u8 = 0x36;
    pub const DEL_ELEM: u8 = 0x37;
    pub const ARRAY_PUSH: u8 = 0x38;
    pub const ARRAY_SPREAD: u8 = 0x39;
    pub const OBJ_SPREAD: u8 = 0x3A;
    pub const DEF_METHOD: u8 = 0x3B;
    pub const FOR_IN_INIT: u8 = 0x3C;
    pub const FOR_IN_NEXT: u8 = 0x3D;
    pub const FOR_OF_INIT: u8 = 0x3E;
    pub const FOR_OF_NEXT: u8 = 0x3F;

    // --- Bits y operadores unarios/relacionales adicionales ---
    pub const BIT_AND: u8 = 0x40;
    pub const BIT_OR: u8 = 0x41;
    pub const BIT_XOR: u8 = 0x42;
    pub const SHL: u8 = 0x43;
    pub const SHR: u8 = 0x44;
    pub const USHR: u8 = 0x45;
    pub const BIT_NOT: u8 = 0x46;
    pub const LOG_NOT: u8 = 0x47;
    pub const TYPEOF: u8 = 0x48;
    pub const IN: u8 = 0x49;
    pub const INSTANCEOF: u8 = 0x4A;
    pub const DECL_GLOBAL: u8 = 0x4B;

    // --- Celdas de cierre (upvalues) ---
    pub const MAKE_CELL: u8 = 0x50;
    pub const LOAD_CELL: u8 = 0x51;
    pub const STORE_CELL: u8 = 0x52;
    pub const LOAD_UPVAL: u8 = 0x53;
    pub const STORE_UPVAL: u8 = 0x54;

    // --- Funciones y llamadas ---
    pub const MAKE_CLOSURE: u8 = 0x60;
    pub const CALL: u8 = 0x61;
    pub const CALL_METHOD: u8 = 0x62;
    pub const CONSTRUCT: u8 = 0x63;
    pub const CALL_SPREAD: u8 = 0x64;
    pub const CONSTRUCT_SPREAD: u8 = 0x65;
    pub const SET_PROTO: u8 = 0x66;
    pub const TYPEOF_GLOBAL: u8 = 0x67;
    pub const NEW_REGEXP: u8 = 0x68;
    pub const YIELD: u8 = 0x69;
    pub const AWAIT: u8 = 0x6A;
    pub const EXPORT_BINDING: u8 = 0x6B;
    pub const IMPORT_BINDING: u8 = 0x6C;
    pub const COPY_DATA_PROPS: u8 = 0x6D;
    pub const CHECK_OBJ_COERCIBLE: u8 = 0x6E;
    pub const TO_PROP_KEY: u8 = 0x6F;
    pub const INC: u8 = 0x70;
    pub const DEC: u8 = 0x71;
    pub const ADD_I8: u8 = 0x72;
    pub const SUB_I8: u8 = 0x73;
    pub const MUL_I8: u8 = 0x74;
    pub const REM_I8: u8 = 0x75;
    pub const LT_JMP_FALSE: u8 = 0x76;
    pub const LE_JMP_FALSE: u8 = 0x77;
    pub const GT_JMP_FALSE: u8 = 0x78;
    pub const GE_JMP_FALSE: u8 = 0x79;
    pub const FOR_OF_CLOSE: u8 = 0x7A;
    pub const LD_NEW_TARGET: u8 = 0x7B;
    pub const SUPER_CALL: u8 = 0x7C;
    pub const SUPER_CALL_SPREAD: u8 = 0x7D;

    /// Prefijo que ensancha operandos `r8 -> r16` y `u16 -> u32` en la
    /// instrucción inmediatamente siguiente (estilo V8 Ignition).
    pub const WIDE: u8 = 0xFE;
}

/// Tipo semántico de un operando de instrucción.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperandKind {
    /// Inmediato entero con signo de 8 bits.
    ImmI8,
    /// Índice de registro (`u8` normal, `u16` bajo `WIDE`).
    Reg,
    /// Cantidad de argumentos (`u8` normal, `u16` bajo `WIDE`).
    Count,
    /// Índice del pool de constantes (`u16` normal, `u32` bajo `WIDE`).
    ConstIdx,
    /// Índice de la tabla de átomos (`u16` normal, `u32` bajo `WIDE`).
    AtomIdx,
    /// Índice de función en la tabla de funciones (`u16` normal, `u32` bajo `WIDE`).
    FnIdx,
    /// Índice de upvalue (`u8` normal, `u16` bajo `WIDE`).
    UpvalIdx,
    /// Offset de salto absoluto dentro del código de la función (`u32`).
    JumpTarget,
    /// Banderas de 1 byte (no se ensancha con `WIDE`).
    FlagsU8,
}

impl OperandKind {
    #[inline]
    pub const fn byte_width(self, wide: bool) -> usize {
        match self {
            Self::ImmI8 | Self::FlagsU8 => 1,
            Self::Reg | Self::Count | Self::UpvalIdx => {
                if wide {
                    2
                } else {
                    1
                }
            }
            Self::ConstIdx | Self::AtomIdx | Self::FnIdx => {
                if wide {
                    4
                } else {
                    2
                }
            }
            Self::JumpTarget => 4,
        }
    }

    #[inline]
    pub const fn is_widenable(self) -> bool {
        matches!(
            self,
            Self::Reg | Self::Count | Self::UpvalIdx | Self::ConstIdx | Self::AtomIdx | Self::FnIdx
        )
    }
}

/// Especificación estática de un opcode.
#[derive(Clone, Copy, Debug)]
pub struct OpSpec {
    pub name: &'static str,
    pub operands: &'static [OperandKind],
}

use OperandKind::*;

const NONE: &[OperandKind] = &[];
const REG_JUMP: &[OperandKind] = &[Reg, JumpTarget];
const IMM8: &[OperandKind] = &[ImmI8];
const REG: &[OperandKind] = &[Reg];
const REG_REG: &[OperandKind] = &[Reg, Reg];
const REG_ATOM: &[OperandKind] = &[Reg, AtomIdx];
const CONST: &[OperandKind] = &[ConstIdx];
const ATOM: &[OperandKind] = &[AtomIdx];
const ATOM_ATOM: &[OperandKind] = &[AtomIdx, AtomIdx];
const FN: &[OperandKind] = &[FnIdx];
const UPVAL: &[OperandKind] = &[UpvalIdx];
const JMP: &[OperandKind] = &[JumpTarget];
const REG_CNT: &[OperandKind] = &[Reg, Count];
const REG_REG_CNT: &[OperandKind] = &[Reg, Reg, Count];
const REG_ATOM_FLAGS: &[OperandKind] = &[Reg, AtomIdx, FlagsU8];

/// Devuelve la especificación de un opcode, o `None` si el byte es desconocido
/// o es el prefijo `WIDE`.
pub const fn spec(opcode: u8) -> Option<OpSpec> {
    let (name, operands) = match opcode {
        op::LD_UNDEF => ("LD_UNDEF", NONE),
        op::LDI8 => ("LDI8", IMM8),
        op::LDK => ("LDK", CONST),
        op::LDA => ("LDA", REG),
        op::STA => ("STA", REG),
        op::LD_NULL => ("LD_NULL", NONE),
        op::LD_TRUE => ("LD_TRUE", NONE),
        op::LD_FALSE => ("LD_FALSE", NONE),
        op::LD_UNINIT => ("LD_UNINIT", NONE),
        op::LD_HOLE => ("LD_HOLE", NONE),
        op::LD_THIS => ("LD_THIS", NONE),
        op::LD_ARGS => ("LD_ARGS", NONE),
        op::MOV => ("MOV", REG_REG),
        op::CHECK_TDZ => ("CHECK_TDZ", REG),

        op::LOAD_GLOBAL => ("LOAD_GLOBAL", ATOM),
        op::STORE_GLOBAL => ("STORE_GLOBAL", ATOM),
        op::DECL_GLOBAL => ("DECL_GLOBAL", ATOM),
        op::TYPEOF_GLOBAL => ("TYPEOF_GLOBAL", ATOM),

        op::ADD => ("ADD", REG),
        op::SUB => ("SUB", REG),
        op::MUL => ("MUL", REG),
        op::DIV => ("DIV", REG),
        op::REM => ("REM", REG),
        op::LT => ("LT", REG),
        op::LE => ("LE", REG),
        op::GT => ("GT", REG),
        op::GE => ("GE", REG),
        op::EQ => ("EQ", REG),
        op::NE => ("NE", REG),
        op::STRICT_EQ => ("STRICT_EQ", REG),
        op::STRICT_NE => ("STRICT_NE", REG),
        op::POW => ("POW", REG),
        op::NEG => ("NEG", NONE),
        op::POS => ("POS", NONE),

        op::BIT_AND => ("BIT_AND", REG),
        op::BIT_OR => ("BIT_OR", REG),
        op::BIT_XOR => ("BIT_XOR", REG),
        op::SHL => ("SHL", REG),
        op::SHR => ("SHR", REG),
        op::USHR => ("USHR", REG),
        op::BIT_NOT => ("BIT_NOT", NONE),
        op::LOG_NOT => ("LOG_NOT", NONE),
        op::TYPEOF => ("TYPEOF", NONE),
        op::IN => ("IN", REG),
        op::INSTANCEOF => ("INSTANCEOF", REG),

        op::JMP => ("JMP", JMP),
        op::JMP_FALSE => ("JMP_FALSE", JMP),
        op::JMP_TRUE => ("JMP_TRUE", JMP),
        op::JMP_NULLISH => ("JMP_NULLISH", JMP),
        op::RET => ("RET", NONE),
        op::THROW => ("THROW", NONE),
        op::ENTER_FINALLY => ("ENTER_FINALLY", JMP),
        op::END_FINALLY => ("END_FINALLY", NONE),

        op::NEW_OBJ => ("NEW_OBJ", NONE),
        op::NEW_ARRAY => ("NEW_ARRAY", NONE),
        op::GET_PROP => ("GET_PROP", ATOM),
        op::SET_PROP => ("SET_PROP", REG_ATOM),
        op::GET_ELEM => ("GET_ELEM", REG),
        op::SET_ELEM => ("SET_ELEM", REG_REG),
        op::DEL_PROP => ("DEL_PROP", ATOM),
        op::DEL_ELEM => ("DEL_ELEM", REG),
        op::ARRAY_PUSH => ("ARRAY_PUSH", REG),
        op::ARRAY_SPREAD => ("ARRAY_SPREAD", REG),
        op::OBJ_SPREAD => ("OBJ_SPREAD", REG),
        op::DEF_METHOD => ("DEF_METHOD", REG_ATOM_FLAGS),
        op::FOR_IN_INIT => ("FOR_IN_INIT", REG),
        op::FOR_IN_NEXT => ("FOR_IN_NEXT", REG_REG),
        op::FOR_OF_INIT => ("FOR_OF_INIT", REG),
        op::FOR_OF_NEXT => ("FOR_OF_NEXT", REG_REG),
        op::SET_PROTO => ("SET_PROTO", REG),

        op::MAKE_CELL => ("MAKE_CELL", REG),
        op::LOAD_CELL => ("LOAD_CELL", REG),
        op::STORE_CELL => ("STORE_CELL", REG),
        op::LOAD_UPVAL => ("LOAD_UPVAL", UPVAL),
        op::STORE_UPVAL => ("STORE_UPVAL", UPVAL),

        op::MAKE_CLOSURE => ("MAKE_CLOSURE", FN),
        op::CALL => ("CALL", REG_CNT),
        op::CALL_METHOD => ("CALL_METHOD", REG_REG_CNT),
        op::CONSTRUCT => ("CONSTRUCT", REG_CNT),
        op::CALL_SPREAD => ("CALL_SPREAD", REG_REG),
        op::CONSTRUCT_SPREAD => ("CONSTRUCT_SPREAD", REG_REG),
        op::NEW_REGEXP => ("NEW_REGEXP", ATOM_ATOM),
        op::YIELD => ("YIELD", NONE),
        op::AWAIT => ("AWAIT", NONE),
        op::EXPORT_BINDING => ("EXPORT_BINDING", ATOM),
        op::IMPORT_BINDING => ("IMPORT_BINDING", ATOM_ATOM),
        op::COPY_DATA_PROPS => ("COPY_DATA_PROPS", REG_REG),
        op::CHECK_OBJ_COERCIBLE => ("CHECK_OBJ_COERCIBLE", NONE),
        op::TO_PROP_KEY => ("TO_PROP_KEY", NONE),
        op::INC => ("INC", REG),
        op::DEC => ("DEC", REG),
        op::ADD_I8 => ("ADD_I8", IMM8),
        op::SUB_I8 => ("SUB_I8", IMM8),
        op::MUL_I8 => ("MUL_I8", IMM8),
        op::REM_I8 => ("REM_I8", IMM8),
        op::LT_JMP_FALSE => ("LT_JMP_FALSE", REG_JUMP),
        op::LE_JMP_FALSE => ("LE_JMP_FALSE", REG_JUMP),
        op::GT_JMP_FALSE => ("GT_JMP_FALSE", REG_JUMP),
        op::GE_JMP_FALSE => ("GE_JMP_FALSE", REG_JUMP),
        op::FOR_OF_CLOSE => ("FOR_OF_CLOSE", REG),
        op::LD_NEW_TARGET => ("LD_NEW_TARGET", NONE),
        op::SUPER_CALL => ("SUPER_CALL", REG_REG_CNT),
        op::SUPER_CALL_SPREAD => ("SUPER_CALL_SPREAD", REG_REG),

        _ => return None,
    };
    Some(OpSpec { name, operands })
}

/// Devuelve `true` si la instrucción admite el prefijo `WIDE`.
pub fn can_widen(s: OpSpec) -> bool {
    s.operands.iter().any(|k| k.is_widenable())
}

/// Longitud total en bytes de una instrucción (sin contar el byte `WIDE`).
pub fn operands_len(s: OpSpec, wide: bool) -> usize {
    s.operands.iter().map(|k| k.byte_width(wide)).sum()
}

/// Determina si una instrucción es un terminador incondicional del flujo de
/// control (tras ella no puede "caer" la ejecución fuera de la función).
#[inline]
pub const fn is_terminator(opcode: u8) -> bool {
    matches!(opcode, op::JMP | op::RET | op::THROW | op::END_FINALLY)
}
