//! Definición del contenedor binario `.nbc` v1.0 y su codificador determinista
//! en little-endian (`ADR-0011`, especificación v4.0 §09).

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::checksum::crc64_xz_with_zero_range;

pub const NBC_MAGIC: [u8; 4] = *b"NEGU";
pub const NBC_MAJOR: u16 = 1;
pub const NBC_MINOR: u16 = 2;
pub const SUPPORTED_FEATURES: u64 = 0;

pub const HEADER_SIZE: usize = 34;
pub const SECTION_ENTRY_SIZE: usize = 20;
pub const CHECKSUM_OFFSET: usize = 18;
pub const CHECKSUM_END: usize = 26;

pub const MAX_SECTION_COUNT: usize = 16;
pub const MAX_NBC_BYTES: usize = 64 * 1024 * 1024;
pub const NO_PARENT_FN: u32 = u32::MAX;
pub const NO_ATOM: u32 = u32::MAX;

/// Banderas de función en `FunctionDesc::flags`.
pub mod fn_flags {
    pub const STRICT: u16 = 1 << 0;
    pub const ARROW: u16 = 1 << 1;
    pub const METHOD: u16 = 1 << 2;
    pub const CONSTRUCTOR: u16 = 1 << 3;
    pub const HAS_REST: u16 = 1 << 4;
    pub const USES_ARGS: u16 = 1 << 5;
    pub const GENERATOR: u16 = 1 << 6;
    pub const ASYNC: u16 = 1 << 7;
    pub const DERIVED_CTOR: u16 = 1 << 8;
}

/// Identificadores de sección del contenedor `.nbc`.
#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Atoms = 1,
    Constants = 2,
    Functions = 3,
    Code = 4,
    Exceptions = 5,
    Modules = 6,
    Debug = 7,
}

impl SectionKind {
    pub fn from_u16(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Atoms),
            2 => Some(Self::Constants),
            3 => Some(Self::Functions),
            4 => Some(Self::Code),
            5 => Some(Self::Exceptions),
            6 => Some(Self::Modules),
            7 => Some(Self::Debug),
            _ => None,
        }
    }
}

/// Cadena en codificación dual Latin-1 / UTF-16 (`ADR-0008`), independiente del
/// layout interno de Rust.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtomEntry {
    Latin1(Box<[u8]>),
    Utf16(Box<[u16]>),
}

impl AtomEntry {
    pub fn from_utf8(s: &str) -> Self {
        if s.chars().all(|c| (c as u32) <= 0xFF) {
            let bytes: Vec<u8> = s.chars().map(|c| c as u8).collect();
            Self::Latin1(bytes.into_boxed_slice())
        } else {
            let units: Vec<u16> = s.encode_utf16().collect();
            Self::Utf16(units.into_boxed_slice())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constant {
    Undefined,
    Null,
    Bool(bool),
    Int32(i32),
    Float64(u64),
    String(u32),
    Function(u32),
    BigInt(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpvalueDesc {
    pub is_local: bool,
    pub index: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandlerKind {
    Catch = 0,
    Finally = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExceptionHandler {
    pub try_start: u32,
    pub try_end: u32,
    pub handler_pc: u32,
    pub catch_reg: u16,
    pub kind: HandlerKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionDesc {
    pub name_atom: u32,
    pub arity: u16,
    pub frame_size: u16,
    pub upvalue_count: u16,
    pub flags: u16,
    pub parent_fn: u32,
    pub code_offset: u32,
    pub code_len: u32,
    pub upval_offset: u32,
    pub exc_start: u32,
    pub exc_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugEntry {
    pub fn_idx: u32,
    pub pc_offset: u32,
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleImport {
    pub module_atom: u32,
    pub export_atom: u32,
    pub local_atom: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleExport {
    pub export_atom: u32,
    pub local_atom: u32,
}

/// Módulo `.nbc` completo en memoria (aún sin verificar cuando se construye
/// directamente; solo `VerifiedModule` puede pasarse a `negu-vm`).
#[derive(Clone, Debug)]
pub struct Module {
    pub features: u64,
    pub entry_fn: u32,
    pub atoms: Vec<AtomEntry>,
    pub constants: Vec<Constant>,
    pub functions: Vec<FunctionDesc>,
    pub upvalues: Vec<UpvalueDesc>,
    pub code: Vec<u8>,
    pub exceptions: Vec<ExceptionHandler>,
    pub imports: Vec<ModuleImport>,
    pub exports: Vec<ModuleExport>,
    pub debug: Vec<DebugEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    TooLarge,
    UnsupportedFeatures,
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Serializa un `Module` a bytes `.nbc` deterministas en little-endian.
pub fn encode(module: &Module) -> Result<Vec<u8>, EncodeError> {
    if module.features & !SUPPORTED_FEATURES != 0 {
        return Err(EncodeError::UnsupportedFeatures);
    }

    let mut atoms_sec = Vec::new();
    push_u32(
        &mut atoms_sec,
        u32::try_from(module.atoms.len()).map_err(|_| EncodeError::TooLarge)?,
    );
    for atom in &module.atoms {
        match atom {
            AtomEntry::Latin1(bytes) => {
                atoms_sec.push(0x00);
                push_u32(
                    &mut atoms_sec,
                    u32::try_from(bytes.len()).map_err(|_| EncodeError::TooLarge)?,
                );
                atoms_sec.extend_from_slice(bytes);
            }
            AtomEntry::Utf16(units) => {
                atoms_sec.push(0x01);
                push_u32(
                    &mut atoms_sec,
                    u32::try_from(units.len()).map_err(|_| EncodeError::TooLarge)?,
                );
                for &u in units.iter() {
                    push_u16(&mut atoms_sec, u);
                }
            }
        }
    }

    let mut consts_sec = Vec::new();
    push_u32(
        &mut consts_sec,
        u32::try_from(module.constants.len()).map_err(|_| EncodeError::TooLarge)?,
    );
    for c in &module.constants {
        match *c {
            Constant::Undefined => consts_sec.push(0x00),
            Constant::Null => consts_sec.push(0x01),
            Constant::Bool(b) => {
                consts_sec.push(0x02);
                consts_sec.push(u8::from(b));
            }
            Constant::Int32(n) => {
                consts_sec.push(0x03);
                consts_sec.extend_from_slice(&n.to_le_bytes());
            }
            Constant::Float64(bits) => {
                consts_sec.push(0x04);
                push_u64(&mut consts_sec, bits);
            }
            Constant::String(atom_idx) => {
                consts_sec.push(0x05);
                push_u32(&mut consts_sec, atom_idx);
            }
            Constant::Function(fn_idx) => {
                consts_sec.push(0x06);
                push_u32(&mut consts_sec, fn_idx);
            }
            Constant::BigInt(atom_idx) => {
                consts_sec.push(0x07);
                push_u32(&mut consts_sec, atom_idx);
            }
        }
    }

    let mut funcs_sec = Vec::new();
    push_u32(&mut funcs_sec, module.entry_fn);
    push_u32(
        &mut funcs_sec,
        u32::try_from(module.functions.len()).map_err(|_| EncodeError::TooLarge)?,
    );
    push_u32(
        &mut funcs_sec,
        u32::try_from(module.upvalues.len()).map_err(|_| EncodeError::TooLarge)?,
    );
    for f in &module.functions {
        push_u32(&mut funcs_sec, f.name_atom);
        push_u16(&mut funcs_sec, f.arity);
        push_u16(&mut funcs_sec, f.frame_size);
        push_u16(&mut funcs_sec, f.upvalue_count);
        push_u16(&mut funcs_sec, f.flags);
        push_u32(&mut funcs_sec, f.parent_fn);
        push_u32(&mut funcs_sec, f.code_offset);
        push_u32(&mut funcs_sec, f.code_len);
        push_u32(&mut funcs_sec, f.upval_offset);
        push_u32(&mut funcs_sec, f.exc_start);
        push_u32(&mut funcs_sec, f.exc_count);
    }
    for u in &module.upvalues {
        funcs_sec.push(u8::from(u.is_local));
        push_u16(&mut funcs_sec, u.index);
    }

    let mut exc_sec = Vec::new();
    push_u32(
        &mut exc_sec,
        u32::try_from(module.exceptions.len()).map_err(|_| EncodeError::TooLarge)?,
    );
    for e in &module.exceptions {
        push_u32(&mut exc_sec, e.try_start);
        push_u32(&mut exc_sec, e.try_end);
        push_u32(&mut exc_sec, e.handler_pc);
        push_u16(&mut exc_sec, e.catch_reg);
        exc_sec.push(e.kind as u8);
        exc_sec.push(0); // flags reservado
    }

    let mut mods_sec = Vec::new();
    if !module.imports.is_empty() || !module.exports.is_empty() {
        push_u32(
            &mut mods_sec,
            u32::try_from(module.imports.len()).map_err(|_| EncodeError::TooLarge)?,
        );
        for imp in &module.imports {
            push_u32(&mut mods_sec, imp.module_atom);
            push_u32(&mut mods_sec, imp.export_atom);
            push_u32(&mut mods_sec, imp.local_atom);
        }
        push_u32(
            &mut mods_sec,
            u32::try_from(module.exports.len()).map_err(|_| EncodeError::TooLarge)?,
        );
        for exp in &module.exports {
            push_u32(&mut mods_sec, exp.export_atom);
            push_u32(&mut mods_sec, exp.local_atom);
        }
    }

    let mut sections: Vec<(SectionKind, Vec<u8>)> = Vec::with_capacity(7);
    sections.push((SectionKind::Atoms, atoms_sec));
    sections.push((SectionKind::Constants, consts_sec));
    sections.push((SectionKind::Functions, funcs_sec));
    sections.push((SectionKind::Code, module.code.clone()));
    sections.push((SectionKind::Exceptions, exc_sec));
    if !mods_sec.is_empty() {
        sections.push((SectionKind::Modules, mods_sec));
    }

    if !module.debug.is_empty() {
        let mut dbg_sec = Vec::new();
        push_u32(
            &mut dbg_sec,
            u32::try_from(module.debug.len()).map_err(|_| EncodeError::TooLarge)?,
        );
        for d in &module.debug {
            push_u32(&mut dbg_sec, d.fn_idx);
            push_u32(&mut dbg_sec, d.pc_offset);
            push_u32(&mut dbg_sec, d.line);
            push_u32(&mut dbg_sec, d.col);
        }
        sections.push((SectionKind::Debug, dbg_sec));
    }

    let dir_size = sections
        .len()
        .checked_mul(SECTION_ENTRY_SIZE)
        .ok_or(EncodeError::TooLarge)?;
    let payload_start = HEADER_SIZE
        .checked_add(dir_size)
        .ok_or(EncodeError::TooLarge)?;

    let mut total_len = payload_start;
    for (_, data) in &sections {
        total_len = total_len
            .checked_add(data.len())
            .ok_or(EncodeError::TooLarge)?;
    }
    if total_len > MAX_NBC_BYTES {
        return Err(EncodeError::TooLarge);
    }

    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&NBC_MAGIC);
    push_u16(&mut out, NBC_MAJOR);
    push_u16(&mut out, NBC_MINOR);
    push_u64(&mut out, module.features);
    push_u16(&mut out, sections.len() as u16);
    push_u64(&mut out, 0); // placeholder CRC-64/XZ
    push_u64(&mut out, total_len as u64);

    let mut offset = payload_start as u64;
    for (kind, data) in &sections {
        push_u16(&mut out, *kind as u16);
        push_u16(&mut out, 0); // flags de sección
        push_u64(&mut out, offset);
        push_u64(&mut out, data.len() as u64);
        offset += data.len() as u64;
    }
    for (_, data) in &sections {
        out.extend_from_slice(data);
    }

    let checksum = crc64_xz_with_zero_range(&out, CHECKSUM_OFFSET, CHECKSUM_END);
    out[CHECKSUM_OFFSET..CHECKSUM_END].copy_from_slice(&checksum.to_le_bytes());
    Ok(out)
}
