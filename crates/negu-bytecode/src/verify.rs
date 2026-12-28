//! Verificador estructural, de flujo de control y de tablas de excepciones
//! para el formato `.nbc` v1.0 (`ADR-0011`, especificación v4.0 §09).
//!
//! `VerifiedModule` solo puede construirse mediante `decode_and_verify`, de
//! modo que `negu-vm` garantiza por el sistema de tipos que ningún bytecode
//! sin verificar se ejecute jamás (`AGENTS.md` §9).

extern crate alloc;

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::checksum::crc64_xz_with_zero_range;
use crate::format::{
    AtomEntry, CHECKSUM_END, CHECKSUM_OFFSET, Constant, DebugEntry, ExceptionHandler, FunctionDesc,
    HEADER_SIZE, HandlerKind, MAX_NBC_BYTES, MAX_SECTION_COUNT, Module, ModuleExport, ModuleImport,
    NBC_MAGIC, NBC_MAJOR, NBC_MINOR, NO_ATOM, NO_PARENT_FN, SECTION_ENTRY_SIZE, SUPPORTED_FEATURES,
    SectionKind, UpvalueDesc,
};
use crate::opcodes::{self, OperandKind, op};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyError {
    RequiresModernRuntime,
    Truncated,
    TooLarge,
    BadMagic,
    UnsupportedMajor(u16),
    UnsupportedMinor(u16),
    UnknownFeatures(u64),
    BadTotalLength,
    BadChecksum,
    TooManySections,
    UnknownSection(u16),
    DuplicateSection(SectionKind),
    MissingSection(SectionKind),
    SectionOutOfBounds,
    SectionOverlap,
    TrailingSectionData,
    InvalidAtomTag(u8),
    InvalidConstantTag(u8),
    InvalidConstantIndex,
    InvalidAtomIndex,
    InvalidFunctionIndex,
    InvalidEntryFunction,
    InvalidCodeRange,
    InvalidOpcode(u8),
    InvalidWidePrefix,
    InvalidRegisterIndex,
    InvalidUpvalueIndex,
    InvalidJumpTarget,
    FallthroughPastEnd,
    InvalidExceptionRange,
    UnnestedExceptionHandlers,
    InvalidParentFunction,
    InvalidUpvalueDescriptor,
    FunctionCycle,
    InvalidHandlerKind(u8),
    InvalidBoolByte(u8),
    ScratchExhausted,
}

/// Cadena prestada desde la sección `ATOMS` de una imagen `.nbc` sin copiar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorrowedAtom<'a> {
    Latin1(&'a [u8]),
    Utf16Le(&'a [u8]),
}

impl<'a> BorrowedAtom<'a> {
    #[inline]
    pub fn len(&self) -> usize {
        match *self {
            Self::Latin1(b) => b.len(),
            Self::Utf16Le(b) => b.len() / 2,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn as_bytes(&self) -> &'a [u8] {
        match *self {
            Self::Latin1(b) | Self::Utf16Le(b) => b,
        }
    }

    #[inline]
    pub fn is_latin1(&self) -> bool {
        matches!(self, Self::Latin1(_))
    }

    #[inline]
    pub fn utf16_unit(&self, idx: usize) -> Option<u16> {
        match *self {
            Self::Latin1(b) => b.get(idx).map(|&c| c as u16),
            Self::Utf16Le(b) => {
                let off = idx.checked_mul(2)?;
                let pair = b.get(off..off.checked_add(2)?)?;
                Some(u16::from_le_bytes([pair[0], pair[1]]))
            }
        }
    }
}

/// Vista prestada e inmutable sobre un contenedor `.nbc` verificado sin
/// ninguna asignación en el heap (`0 alloc`).
#[derive(Clone, Copy, Debug)]
pub struct BorrowedModule<'a> {
    requires_modern: bool,
    header: VerifiedHeader,
    sections: [SectionSummary; MAX_SECTION_COUNT],
    section_count: usize,
    entry_fn: u32,
    atoms_data: &'a [u8],
    atom_count: u32,
    consts_data: &'a [u8],
    const_count: u32,
    funcs_data: &'a [u8],
    fn_count: u32,
    upvals_data: &'a [u8],
    upval_count: u32,
    code: &'a [u8],
    exc_data: &'a [u8],
    exc_count: u32,
    imports_data: &'a [u8],
    imp_count: u32,
    exports_data: &'a [u8],
    exp_count: u32,
    debug_data: &'a [u8],
    debug_count: u32,
}

const FN_DESC_BYTES: usize = 36;
const UPVAL_DESC_BYTES: usize = 3;
const EXC_DESC_BYTES: usize = 16;
const IMPORT_DESC_BYTES: usize = 12;
const EXPORT_DESC_BYTES: usize = 8;
const DEBUG_DESC_BYTES: usize = 16;

impl<'a> BorrowedModule<'a> {
    #[inline]
    pub fn requires_modern_runtime(&self) -> bool {
        self.requires_modern
    }

    #[inline]
    pub fn header(&self) -> VerifiedHeader {
        self.header
    }

    #[inline]
    pub fn sections(&self) -> &[SectionSummary] {
        &self.sections[..self.section_count]
    }

    #[inline]
    pub fn entry_fn(&self) -> u32 {
        self.entry_fn
    }

    #[inline]
    pub fn atom_count(&self) -> u32 {
        self.atom_count
    }

    #[inline]
    pub fn constant_count(&self) -> u32 {
        self.const_count
    }

    #[inline]
    pub fn function_count(&self) -> u32 {
        self.fn_count
    }

    #[inline]
    pub fn upvalue_count(&self) -> u32 {
        self.upval_count
    }

    #[inline]
    pub fn exception_count(&self) -> u32 {
        self.exc_count
    }

    #[inline]
    pub fn import_count(&self) -> u32 {
        self.imp_count
    }

    #[inline]
    pub fn export_count(&self) -> u32 {
        self.exp_count
    }

    #[inline]
    pub fn debug_count(&self) -> u32 {
        self.debug_count
    }

    #[inline]
    pub fn code(&self) -> &'a [u8] {
        self.code
    }

    #[inline]
    #[allow(clippy::type_complexity)]
    pub fn raw_exec_slices(&self) -> (&'a [u8], &'a [u8], &'a [u8], &'a [u8], &'a [u8]) {
        (
            self.funcs_data,
            self.upvals_data,
            self.consts_data,
            self.code,
            self.exc_data,
        )
    }

    #[inline]
    pub fn function(&self, idx: u32) -> Option<FunctionDesc> {
        if idx >= self.fn_count {
            return None;
        }
        read_fn_desc_at(self.funcs_data, idx as usize)
    }

    #[inline]
    pub fn fn_code(&self, fn_idx: u32) -> Option<&'a [u8]> {
        let f = self.function(fn_idx)?;
        let start = f.code_offset as usize;
        let end = start.checked_add(f.code_len as usize)?;
        self.code.get(start..end)
    }

    #[inline]
    pub fn upvalue(&self, idx: u32) -> Option<UpvalueDesc> {
        if idx >= self.upval_count {
            return None;
        }
        let off = (idx as usize).checked_mul(UPVAL_DESC_BYTES)?;
        let s = self
            .upvals_data
            .get(off..off.checked_add(UPVAL_DESC_BYTES)?)?;
        Some(UpvalueDesc {
            is_local: s[0] != 0,
            index: u16::from_le_bytes([s[1], s[2]]),
        })
    }

    #[inline]
    pub fn exception(&self, idx: u32) -> Option<ExceptionHandler> {
        if idx >= self.exc_count {
            return None;
        }
        let off = (idx as usize).checked_mul(EXC_DESC_BYTES)?;
        let s = self.exc_data.get(off..off.checked_add(EXC_DESC_BYTES)?)?;
        let kind = match s[14] {
            0 => HandlerKind::Catch,
            1 => HandlerKind::Finally,
            _ => return None,
        };
        Some(ExceptionHandler {
            try_start: u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            try_end: u32::from_le_bytes([s[4], s[5], s[6], s[7]]),
            handler_pc: u32::from_le_bytes([s[8], s[9], s[10], s[11]]),
            catch_reg: u16::from_le_bytes([s[12], s[13]]),
            kind,
        })
    }

    #[inline]
    pub fn import(&self, idx: u32) -> Option<ModuleImport> {
        if idx >= self.imp_count {
            return None;
        }
        let off = (idx as usize).checked_mul(IMPORT_DESC_BYTES)?;
        let s = self
            .imports_data
            .get(off..off.checked_add(IMPORT_DESC_BYTES)?)?;
        Some(ModuleImport {
            module_atom: u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            export_atom: u32::from_le_bytes([s[4], s[5], s[6], s[7]]),
            local_atom: u32::from_le_bytes([s[8], s[9], s[10], s[11]]),
        })
    }

    #[inline]
    pub fn export(&self, idx: u32) -> Option<ModuleExport> {
        if idx >= self.exp_count {
            return None;
        }
        let off = (idx as usize).checked_mul(EXPORT_DESC_BYTES)?;
        let s = self
            .exports_data
            .get(off..off.checked_add(EXPORT_DESC_BYTES)?)?;
        Some(ModuleExport {
            export_atom: u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            local_atom: u32::from_le_bytes([s[4], s[5], s[6], s[7]]),
        })
    }

    #[inline]
    pub fn debug_entry(&self, idx: u32) -> Option<DebugEntry> {
        if idx >= self.debug_count {
            return None;
        }
        let off = (idx as usize).checked_mul(DEBUG_DESC_BYTES)?;
        let s = self
            .debug_data
            .get(off..off.checked_add(DEBUG_DESC_BYTES)?)?;
        Some(DebugEntry {
            fn_idx: u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            pc_offset: u32::from_le_bytes([s[4], s[5], s[6], s[7]]),
            line: u32::from_le_bytes([s[8], s[9], s[10], s[11]]),
            col: u32::from_le_bytes([s[12], s[13], s[14], s[15]]),
        })
    }

    pub fn atom(&self, idx: u32) -> Option<BorrowedAtom<'a>> {
        if idx >= self.atom_count {
            return None;
        }
        let mut cur = Cursor::new(self.atoms_data);
        for i in 0..=idx {
            let tag = cur.read_u8().ok()?;
            let len = cur.read_u32().ok()? as usize;
            let atom = match tag {
                0x00 => BorrowedAtom::Latin1(cur.read_bytes(len).ok()?),
                0x01 => {
                    let byte_len = len.checked_mul(2)?;
                    BorrowedAtom::Utf16Le(cur.read_bytes(byte_len).ok()?)
                }
                _ => return None,
            };
            if i == idx {
                return Some(atom);
            }
        }
        None
    }

    pub fn constant(&self, idx: u32) -> Option<Constant> {
        if idx >= self.const_count {
            return None;
        }
        let mut cur = Cursor::new(self.consts_data);
        for i in 0..=idx {
            let c = read_constant(&mut cur).ok()?;
            if i == idx {
                return Some(c);
            }
        }
        None
    }

    pub fn lookup_location(&self, fn_idx: u32, pc: u32) -> Option<(u32, u32)> {
        let mut best: Option<(u32, u32)> = None;
        for i in 0..self.debug_count {
            let d = self.debug_entry(i)?;
            if d.fn_idx == fn_idx && d.pc_offset <= pc {
                best = Some((d.line, d.col));
            }
        }
        best
    }
}

/// Cabecera decodificada y validada (útil para `negu inspect`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedHeader {
    pub major: u16,
    pub minor: u16,
    pub features: u64,
    pub section_count: u16,
    pub checksum: u64,
    pub total_len: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionSummary {
    pub kind: SectionKind,
    pub offset: u64,
    pub len: u64,
}

/// Módulo `.nbc` verificado e inmutable, apto para compartirse entre
/// instancias mediante `Arc<VerifiedModule>` (§19). La sección `CODE` se sirve
/// sin copia directa desde la imagen `Arc<[u8]>` verificada.
#[derive(Clone, Debug)]
pub struct VerifiedModule {
    requires_modern: bool,
    header: VerifiedHeader,
    sections: Vec<SectionSummary>,
    module: Module,
    image: Arc<[u8]>,
    code_range: (usize, usize),
}

impl VerifiedModule {
    /// Incluye funciones anidadas incluso en imágenes antiguas con máscara cero.
    pub fn requires_modern_runtime(&self) -> bool {
        self.requires_modern
    }

    #[inline]
    pub fn header(&self) -> VerifiedHeader {
        self.header
    }

    #[inline]
    pub fn sections(&self) -> &[SectionSummary] {
        &self.sections
    }

    #[inline]
    pub fn module(&self) -> &Module {
        &self.module
    }

    #[inline]
    pub fn entry_fn(&self) -> u32 {
        self.module.entry_fn
    }

    #[inline]
    pub fn atoms(&self) -> &[AtomEntry] {
        &self.module.atoms
    }

    #[inline]
    pub fn constants(&self) -> &[Constant] {
        &self.module.constants
    }

    #[inline]
    pub fn functions(&self) -> &[FunctionDesc] {
        &self.module.functions
    }

    #[inline]
    pub fn upvalues(&self) -> &[UpvalueDesc] {
        &self.module.upvalues
    }

    #[inline]
    pub fn code(&self) -> &[u8] {
        &self.image[self.code_range.0..self.code_range.1]
    }

    #[inline]
    pub fn exceptions(&self) -> &[ExceptionHandler] {
        &self.module.exceptions
    }

    #[inline]
    pub fn imports(&self) -> &[ModuleImport] {
        &self.module.imports
    }

    #[inline]
    pub fn exports(&self) -> &[ModuleExport] {
        &self.module.exports
    }

    #[inline]
    pub fn debug(&self) -> &[DebugEntry] {
        &self.module.debug
    }

    /// Busca línea y columna en la sección `DEBUG` (si existe) para `(fn_idx, pc)`.
    pub fn lookup_location(&self, fn_idx: u32, pc: u32) -> Option<(u32, u32)> {
        let mut best: Option<(u32, u32)> = None;
        for d in &self.module.debug {
            if d.fn_idx == fn_idx && d.pc_offset <= pc {
                best = Some((d.line, d.col));
            }
        }
        best
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_u8(&mut self) -> Result<u8, VerifyError> {
        let b = *self.data.get(self.pos).ok_or(VerifyError::Truncated)?;
        self.pos += 1;
        Ok(b)
    }

    fn read_u16(&mut self) -> Result<u16, VerifyError> {
        let end = self.pos.checked_add(2).ok_or(VerifyError::Truncated)?;
        let s = self.data.get(self.pos..end).ok_or(VerifyError::Truncated)?;
        self.pos = end;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, VerifyError> {
        let end = self.pos.checked_add(4).ok_or(VerifyError::Truncated)?;
        let s = self.data.get(self.pos..end).ok_or(VerifyError::Truncated)?;
        self.pos = end;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, VerifyError> {
        let end = self.pos.checked_add(8).ok_or(VerifyError::Truncated)?;
        let s = self.data.get(self.pos..end).ok_or(VerifyError::Truncated)?;
        self.pos = end;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], VerifyError> {
        let end = self.pos.checked_add(len).ok_or(VerifyError::Truncated)?;
        let s = self.data.get(self.pos..end).ok_or(VerifyError::Truncated)?;
        self.pos = end;
        Ok(s)
    }

    fn ensure_eof(&self) -> Result<(), VerifyError> {
        if self.pos == self.data.len() {
            Ok(())
        } else {
            Err(VerifyError::TrailingSectionData)
        }
    }
}

fn read_fn_desc_at(data: &[u8], idx: usize) -> Option<FunctionDesc> {
    let off = idx.checked_mul(FN_DESC_BYTES)?;
    let s = data.get(off..off.checked_add(FN_DESC_BYTES)?)?;
    Some(FunctionDesc {
        name_atom: u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
        arity: u16::from_le_bytes([s[4], s[5]]),
        frame_size: u16::from_le_bytes([s[6], s[7]]),
        upvalue_count: u16::from_le_bytes([s[8], s[9]]),
        flags: u16::from_le_bytes([s[10], s[11]]),
        parent_fn: u32::from_le_bytes([s[12], s[13], s[14], s[15]]),
        code_offset: u32::from_le_bytes([s[16], s[17], s[18], s[19]]),
        code_len: u32::from_le_bytes([s[20], s[21], s[22], s[23]]),
        upval_offset: u32::from_le_bytes([s[24], s[25], s[26], s[27]]),
        exc_start: u32::from_le_bytes([s[28], s[29], s[30], s[31]]),
        exc_count: u32::from_le_bytes([s[32], s[33], s[34], s[35]]),
    })
}

fn read_constant(cur: &mut Cursor<'_>) -> Result<Constant, VerifyError> {
    let tag = cur.read_u8()?;
    match tag {
        0x00 => Ok(Constant::Undefined),
        0x01 => Ok(Constant::Null),
        0x02 => match cur.read_u8()? {
            0 => Ok(Constant::Bool(false)),
            1 => Ok(Constant::Bool(true)),
            b => Err(VerifyError::InvalidBoolByte(b)),
        },
        0x03 => Ok(Constant::Int32(i32::from_le_bytes(
            cur.read_u32()?.to_le_bytes(),
        ))),
        0x04 => Ok(Constant::Float64(cur.read_u64()?)),
        0x05 => Ok(Constant::String(cur.read_u32()?)),
        0x06 => Ok(Constant::Function(cur.read_u32()?)),
        0x07 => Ok(Constant::BigInt(cur.read_u32()?)),
        other => Err(VerifyError::InvalidConstantTag(other)),
    }
}

struct SectionSlices<'a> {
    header: VerifiedHeader,
    sections: [SectionSummary; MAX_SECTION_COUNT],
    section_count: usize,
    atoms: Option<&'a [u8]>,
    consts: Option<&'a [u8]>,
    funcs: Option<&'a [u8]>,
    code_range: Option<(usize, usize)>,
    exc: Option<&'a [u8]>,
    mods: Option<&'a [u8]>,
    debug: Option<&'a [u8]>,
}

fn parse_header_and_sections<'a>(bytes: &'a [u8]) -> Result<SectionSlices<'a>, VerifyError> {
    if bytes.len() < HEADER_SIZE {
        return Err(VerifyError::Truncated);
    }
    if bytes.len() > MAX_NBC_BYTES {
        return Err(VerifyError::TooLarge);
    }
    let mut cur = Cursor::new(bytes);
    let magic = cur.read_bytes(4)?;
    if magic != NBC_MAGIC {
        return Err(VerifyError::BadMagic);
    }
    let major = cur.read_u16()?;
    if major != NBC_MAJOR {
        return Err(VerifyError::UnsupportedMajor(major));
    }
    let minor = cur.read_u16()?;
    if minor > NBC_MINOR {
        return Err(VerifyError::UnsupportedMinor(minor));
    }
    let features = cur.read_u64()?;
    if features & !SUPPORTED_FEATURES != 0 {
        return Err(VerifyError::UnknownFeatures(features));
    }
    let section_count = cur.read_u16()?;
    if section_count as usize > MAX_SECTION_COUNT {
        return Err(VerifyError::TooManySections);
    }
    let checksum = cur.read_u64()?;
    let total_len = cur.read_u64()?;
    if total_len != bytes.len() as u64 {
        return Err(VerifyError::BadTotalLength);
    }
    let computed = crc64_xz_with_zero_range(bytes, CHECKSUM_OFFSET, CHECKSUM_END);
    if computed != checksum {
        return Err(VerifyError::BadChecksum);
    }

    let count = section_count as usize;
    let dir_bytes = count
        .checked_mul(SECTION_ENTRY_SIZE)
        .ok_or(VerifyError::SectionOutOfBounds)?;
    let dir_end = HEADER_SIZE
        .checked_add(dir_bytes)
        .ok_or(VerifyError::SectionOutOfBounds)?;
    if dir_end > bytes.len() {
        return Err(VerifyError::Truncated);
    }

    let mut sections = [SectionSummary {
        kind: SectionKind::Atoms,
        offset: 0,
        len: 0,
    }; MAX_SECTION_COUNT];
    let mut ranges = [(0u64, 0u64); MAX_SECTION_COUNT];
    let mut atoms = None;
    let mut consts = None;
    let mut funcs = None;
    let mut code_range = None;
    let mut exc = None;
    let mut mods = None;
    let mut debug = None;

    for i in 0..count {
        let raw_kind = cur.read_u16()?;
        let _flags = cur.read_u16()?;
        let offset = cur.read_u64()?;
        let len = cur.read_u64()?;
        let kind = SectionKind::from_u16(raw_kind).ok_or(VerifyError::UnknownSection(raw_kind))?;
        let end = offset
            .checked_add(len)
            .ok_or(VerifyError::SectionOutOfBounds)?;
        if offset < dir_end as u64 || end > bytes.len() as u64 {
            return Err(VerifyError::SectionOutOfBounds);
        }
        let slice = &bytes[offset as usize..end as usize];
        match kind {
            SectionKind::Code => {
                if code_range.is_some() {
                    return Err(VerifyError::DuplicateSection(kind));
                }
                code_range = Some((offset as usize, end as usize));
            }
            _ => {
                let slot = match kind {
                    SectionKind::Atoms => &mut atoms,
                    SectionKind::Constants => &mut consts,
                    SectionKind::Functions => &mut funcs,
                    SectionKind::Exceptions => &mut exc,
                    SectionKind::Modules => &mut mods,
                    SectionKind::Debug => &mut debug,
                    SectionKind::Code => return Err(VerifyError::DuplicateSection(kind)),
                };
                if slot.is_some() {
                    return Err(VerifyError::DuplicateSection(kind));
                }
                *slot = Some(slice);
            }
        }
        ranges[i] = (offset, end);
        sections[i] = SectionSummary { kind, offset, len };
    }

    // Inserción sin asignaciones; `count <= MAX_SECTION_COUNT` (16).
    for i in 1..count {
        let key = ranges[i];
        let mut j = i;
        while j > 0 && ranges[j - 1].0 > key.0 {
            ranges[j] = ranges[j - 1];
            j -= 1;
        }
        ranges[j] = key;
    }
    for i in 1..count {
        if ranges[i - 1].1 > ranges[i].0 {
            return Err(VerifyError::SectionOverlap);
        }
    }

    Ok(SectionSlices {
        header: VerifiedHeader {
            major,
            minor,
            features,
            section_count,
            checksum,
            total_len,
        },
        sections,
        section_count: count,
        atoms,
        consts,
        funcs,
        code_range,
        exc,
        mods,
        debug,
    })
}

fn validate_atoms_borrowed(slice: &[u8]) -> Result<(u32, &[u8]), VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()?;
    let data = &slice[cur.pos..];
    for _ in 0..count {
        let tag = cur.read_u8()?;
        let len = cur.read_u32()? as usize;
        match tag {
            0x00 => {
                let _ = cur.read_bytes(len)?;
            }
            0x01 => {
                let byte_len = len.checked_mul(2).ok_or(VerifyError::Truncated)?;
                let _ = cur.read_bytes(byte_len)?;
            }
            _ => return Err(VerifyError::InvalidAtomTag(tag)),
        }
    }
    cur.ensure_eof()?;
    Ok((count, data))
}

fn validate_constants_borrowed(slice: &[u8]) -> Result<(u32, &[u8]), VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()?;
    let data = &slice[cur.pos..];
    for _ in 0..count {
        let _ = read_constant(&mut cur)?;
    }
    cur.ensure_eof()?;
    Ok((count, data))
}

#[allow(clippy::type_complexity)]
fn validate_functions_borrowed(slice: &[u8]) -> Result<(u32, u32, &[u8], u32, &[u8]), VerifyError> {
    let mut cur = Cursor::new(slice);
    let entry_fn = cur.read_u32()?;
    let fn_count = cur.read_u32()?;
    let upval_count = cur.read_u32()?;
    let fn_bytes = (fn_count as usize)
        .checked_mul(FN_DESC_BYTES)
        .ok_or(VerifyError::Truncated)?;
    let funcs_data = cur.read_bytes(fn_bytes)?;
    let upvals_start = cur.pos;
    for _ in 0..upval_count {
        match cur.read_u8()? {
            0 | 1 => {}
            b => return Err(VerifyError::InvalidBoolByte(b)),
        }
        let _ = cur.read_u16()?;
    }
    let upvals_data = &slice[upvals_start..cur.pos];
    cur.ensure_eof()?;
    Ok((entry_fn, fn_count, funcs_data, upval_count, upvals_data))
}

fn validate_exceptions_borrowed(slice: &[u8]) -> Result<(u32, &[u8]), VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()?;
    let data_start = cur.pos;
    for _ in 0..count {
        let _ = cur.read_u32()?;
        let _ = cur.read_u32()?;
        let _ = cur.read_u32()?;
        let _ = cur.read_u16()?;
        let raw_kind = cur.read_u8()?;
        let _ = cur.read_u8()?;
        match raw_kind {
            0 | 1 => {}
            _ => return Err(VerifyError::InvalidHandlerKind(raw_kind)),
        }
    }
    let data = &slice[data_start..cur.pos];
    cur.ensure_eof()?;
    Ok((count, data))
}

#[allow(clippy::type_complexity)]
fn validate_modules_borrowed(slice: &[u8]) -> Result<(u32, &[u8], u32, &[u8]), VerifyError> {
    let mut cur = Cursor::new(slice);
    let imp_count = cur.read_u32()?;
    let imp_bytes = (imp_count as usize)
        .checked_mul(IMPORT_DESC_BYTES)
        .ok_or(VerifyError::Truncated)?;
    let imports_data = cur.read_bytes(imp_bytes)?;
    let exp_count = cur.read_u32()?;
    let exp_bytes = (exp_count as usize)
        .checked_mul(EXPORT_DESC_BYTES)
        .ok_or(VerifyError::Truncated)?;
    let exports_data = cur.read_bytes(exp_bytes)?;
    cur.ensure_eof()?;
    Ok((imp_count, imports_data, exp_count, exports_data))
}

fn validate_debug_borrowed(slice: &[u8]) -> Result<(u32, &[u8]), VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()?;
    let data_bytes = (count as usize)
        .checked_mul(DEBUG_DESC_BYTES)
        .ok_or(VerifyError::Truncated)?;
    let data = cur.read_bytes(data_bytes)?;
    cur.ensure_eof()?;
    Ok((count, data))
}

/// Calcula el scratch mínimo en bytes requerido por `verify_borrowed` para
/// validar una imagen `.nbc` sin realizar ninguna asignación en el heap.
pub fn required_verify_scratch(bytes: &[u8]) -> Result<usize, VerifyError> {
    let sec = parse_header_and_sections(bytes)?;
    let funcs_slice = sec
        .funcs
        .ok_or(VerifyError::MissingSection(SectionKind::Functions))?;
    let code_range = sec
        .code_range
        .ok_or(VerifyError::MissingSection(SectionKind::Code))?;
    let code_len = code_range.1 - code_range.0;
    let (_, fn_count, funcs_data, _, _) = validate_functions_borrowed(funcs_slice)?;
    let mut max_fn_code = 0usize;
    for i in 0..fn_count {
        let f = read_fn_desc_at(funcs_data, i as usize).ok_or(VerifyError::Truncated)?;
        let end = f
            .code_offset
            .checked_add(f.code_len)
            .ok_or(VerifyError::InvalidCodeRange)?;
        if end as usize > code_len || f.code_len == 0 {
            return Err(VerifyError::InvalidCodeRange);
        }
        if (f.code_len as usize) > max_fn_code {
            max_fn_code = f.code_len as usize;
        }
    }
    Ok(max_fn_code.div_ceil(8))
}

/// Verifica exhaustivamente una imagen `.nbc` sobre `bytes` usando únicamente
/// `scratch` (cero asignaciones en heap, cero `unsafe`).
pub fn verify_borrowed<'a>(
    bytes: &'a [u8],
    scratch: &mut [u8],
) -> Result<BorrowedModule<'a>, VerifyError> {
    let sec = parse_header_and_sections(bytes)?;
    let (atom_count, atoms_data) = validate_atoms_borrowed(
        sec.atoms
            .ok_or(VerifyError::MissingSection(SectionKind::Atoms))?,
    )?;
    let (const_count, consts_data) = validate_constants_borrowed(
        sec.consts
            .ok_or(VerifyError::MissingSection(SectionKind::Constants))?,
    )?;
    let (entry_fn, fn_count, funcs_data, upval_count, upvals_data) = validate_functions_borrowed(
        sec.funcs
            .ok_or(VerifyError::MissingSection(SectionKind::Functions))?,
    )?;
    let code_range = sec
        .code_range
        .ok_or(VerifyError::MissingSection(SectionKind::Code))?;
    let code = &bytes[code_range.0..code_range.1];
    let (exc_count, exc_data) = validate_exceptions_borrowed(
        sec.exc
            .ok_or(VerifyError::MissingSection(SectionKind::Exceptions))?,
    )?;
    let (imp_count, imports_data, exp_count, exports_data) = match sec.mods {
        Some(s) if !s.is_empty() => validate_modules_borrowed(s)?,
        _ => (0, &[][..], 0, &[][..]),
    };
    let (debug_count, debug_data) = match sec.debug {
        Some(s) => validate_debug_borrowed(s)?,
        None => (0, &[][..]),
    };

    let mut module = BorrowedModule {
        requires_modern: imp_count > 0 || exp_count > 0,
        header: sec.header,
        sections: sec.sections,
        section_count: sec.section_count,
        entry_fn,
        atoms_data,
        atom_count,
        consts_data,
        const_count,
        funcs_data,
        fn_count,
        upvals_data,
        upval_count,
        code,
        exc_data,
        exc_count,
        imports_data,
        imp_count,
        exports_data,
        exp_count,
        debug_data,
        debug_count,
    };

    for i in 0..imp_count {
        let imp = module.import(i).ok_or(VerifyError::Truncated)?;
        if imp.module_atom >= atom_count {
            return Err(VerifyError::InvalidAtomIndex);
        }
        if imp.export_atom != NO_ATOM && imp.export_atom >= atom_count {
            return Err(VerifyError::InvalidAtomIndex);
        }
        if imp.local_atom != NO_ATOM && imp.local_atom >= atom_count {
            return Err(VerifyError::InvalidAtomIndex);
        }
    }
    for i in 0..exp_count {
        let exp = module.export(i).ok_or(VerifyError::Truncated)?;
        if exp.export_atom >= atom_count {
            return Err(VerifyError::InvalidAtomIndex);
        }
        if exp.local_atom != NO_ATOM && exp.local_atom >= atom_count {
            return Err(VerifyError::InvalidAtomIndex);
        }
    }

    if fn_count == 0 || entry_fn >= fn_count {
        return Err(VerifyError::InvalidEntryFunction);
    }

    let mut c_cur = Cursor::new(consts_data);
    for _ in 0..const_count {
        match read_constant(&mut c_cur)? {
            Constant::String(idx) if idx >= atom_count => {
                return Err(VerifyError::InvalidAtomIndex);
            }
            Constant::BigInt(idx) => {
                if idx >= atom_count {
                    return Err(VerifyError::InvalidAtomIndex);
                }
                module.requires_modern = true;
            }
            Constant::Function(idx) if idx >= fn_count => {
                return Err(VerifyError::InvalidFunctionIndex);
            }
            _ => {}
        }
    }

    for i in 0..fn_count {
        let mut cur_fn = module.function(i).ok_or(VerifyError::Truncated)?.parent_fn;
        let mut steps = 0u32;
        while cur_fn != NO_PARENT_FN {
            if cur_fn >= fn_count {
                return Err(VerifyError::InvalidParentFunction);
            }
            if steps >= fn_count || cur_fn == i {
                return Err(VerifyError::FunctionCycle);
            }
            cur_fn = module
                .function(cur_fn)
                .ok_or(VerifyError::Truncated)?
                .parent_fn;
            steps += 1;
        }
    }

    let mut max_scratch_used = 0usize;
    for i in 0..fn_count {
        let f = module.function(i).ok_or(VerifyError::Truncated)?;
        module.requires_modern |=
            f.flags & (crate::fn_flags::ASYNC | crate::fn_flags::GENERATOR) != 0;
        if f.name_atom != NO_ATOM && f.name_atom >= atom_count {
            return Err(VerifyError::InvalidAtomIndex);
        }
        let code_end = f
            .code_offset
            .checked_add(f.code_len)
            .ok_or(VerifyError::InvalidCodeRange)?;
        if code_end as usize > code.len() || f.code_len == 0 {
            return Err(VerifyError::InvalidCodeRange);
        }
        let upval_end = f
            .upval_offset
            .checked_add(f.upvalue_count as u32)
            .ok_or(VerifyError::InvalidUpvalueDescriptor)?;
        if upval_end > upval_count {
            return Err(VerifyError::InvalidUpvalueDescriptor);
        }
        if f.upvalue_count > 0 {
            if f.parent_fn == NO_PARENT_FN {
                return Err(VerifyError::InvalidUpvalueDescriptor);
            }
            let parent = module.function(f.parent_fn).ok_or(VerifyError::Truncated)?;
            for u_idx in f.upval_offset..upval_end {
                let u = module.upvalue(u_idx).ok_or(VerifyError::Truncated)?;
                if u.is_local {
                    if u.index >= parent.frame_size {
                        return Err(VerifyError::InvalidUpvalueDescriptor);
                    }
                } else if u.index >= parent.upvalue_count {
                    return Err(VerifyError::InvalidUpvalueDescriptor);
                }
            }
        }
        let exc_end = f
            .exc_start
            .checked_add(f.exc_count)
            .ok_or(VerifyError::InvalidExceptionRange)?;
        if exc_end > exc_count {
            return Err(VerifyError::InvalidExceptionRange);
        }

        let fn_code = &code[f.code_offset as usize..code_end as usize];
        let need_bits = fn_code.len().div_ceil(8);
        if scratch.len() < need_bits {
            return Err(VerifyError::ScratchExhausted);
        }
        if need_bits > max_scratch_used {
            max_scratch_used = need_bits;
        }
        let bits = &mut scratch[..need_bits];
        let mut req_modern = module.requires_modern;
        verify_function_code_borrowed(
            fn_code,
            &f,
            atom_count,
            const_count,
            fn_count,
            &module,
            f.exc_start,
            exc_end,
            bits,
            &mut req_modern,
        )?;
        module.requires_modern = req_modern;
    }
    scratch[..max_scratch_used].fill(0);

    for i in 0..debug_count {
        let d = module.debug_entry(i).ok_or(VerifyError::Truncated)?;
        if d.fn_idx >= fn_count {
            return Err(VerifyError::InvalidFunctionIndex);
        }
        let f = module.function(d.fn_idx).ok_or(VerifyError::Truncated)?;
        if d.pc_offset > f.code_len {
            return Err(VerifyError::InvalidCodeRange);
        }
    }

    Ok(module)
}

#[inline]
fn bit_set(bits: &mut [u8], idx: usize) {
    bits[idx >> 3] |= 1u8 << (idx & 7);
}

#[inline]
fn bit_get(bits: &[u8], idx: usize) -> bool {
    bits.get(idx >> 3)
        .is_some_and(|b| (b & (1u8 << (idx & 7))) != 0)
}

#[allow(clippy::too_many_arguments)]
fn verify_function_code_borrowed(
    code: &[u8],
    func: &FunctionDesc,
    atom_count: u32,
    const_count: u32,
    fn_count: u32,
    module: &BorrowedModule<'_>,
    exc_start: u32,
    exc_end: u32,
    bits: &mut [u8],
    requires_modern: &mut bool,
) -> Result<(), VerifyError> {
    bits.fill(0);
    let mut pc = 0usize;
    let mut last_opcode = 0u8;

    while pc < code.len() {
        bit_set(bits, pc);
        let first = code[pc];
        pc += 1;
        let (opcode, wide) = if first == op::WIDE {
            if pc >= code.len() {
                return Err(VerifyError::InvalidWidePrefix);
            }
            let next = code[pc];
            pc += 1;
            let s = opcodes::spec(next).ok_or(VerifyError::InvalidWidePrefix)?;
            if !opcodes::can_widen(s) {
                return Err(VerifyError::InvalidWidePrefix);
            }
            (next, true)
        } else {
            (first, false)
        };
        let s = opcodes::spec(opcode).ok_or(VerifyError::InvalidOpcode(opcode))?;
        *requires_modern |= matches!(
            opcode,
            op::NEW_REGEXP | op::AWAIT | op::YIELD | op::IMPORT_BINDING | op::EXPORT_BINDING
        );
        let need = opcodes::operands_len(s, wide);
        let end = pc.checked_add(need).ok_or(VerifyError::Truncated)?;
        if end > code.len() {
            return Err(VerifyError::Truncated);
        }

        let mut regs: [u16; 3] = [0; 3];
        let mut reg_count = 0usize;
        let mut count_val: Option<u16> = None;

        for &kind in s.operands {
            match kind {
                OperandKind::ImmI8 | OperandKind::FlagsU8 => pc += 1,
                OperandKind::Reg => {
                    let r = read_widenable_u16(code, &mut pc, wide)?;
                    if r >= func.frame_size {
                        return Err(VerifyError::InvalidRegisterIndex);
                    }
                    if reg_count < regs.len() {
                        regs[reg_count] = r;
                        reg_count += 1;
                    }
                }
                OperandKind::Count => {
                    count_val = Some(read_widenable_u16(code, &mut pc, wide)?);
                }
                OperandKind::UpvalIdx => {
                    let u = read_widenable_u16(code, &mut pc, wide)?;
                    if u >= func.upvalue_count {
                        return Err(VerifyError::InvalidUpvalueIndex);
                    }
                }
                OperandKind::ConstIdx => {
                    let k = read_widenable_u32(code, &mut pc, wide)?;
                    if k >= const_count {
                        return Err(VerifyError::InvalidConstantIndex);
                    }
                }
                OperandKind::AtomIdx => {
                    let a = read_widenable_u32(code, &mut pc, wide)?;
                    if a >= atom_count {
                        return Err(VerifyError::InvalidAtomIndex);
                    }
                }
                OperandKind::FnIdx => {
                    let idx = read_widenable_u32(code, &mut pc, wide)?;
                    if idx >= fn_count {
                        return Err(VerifyError::InvalidFunctionIndex);
                    }
                }
                OperandKind::JumpTarget => {
                    pc += 4;
                }
            }
        }
        validate_call_range(opcode, regs, count_val, func.frame_size)?;
        last_opcode = opcode;
    }

    if !opcodes::is_terminator(last_opcode) {
        return Err(VerifyError::FallthroughPastEnd);
    }

    // Segunda pasada: validar todos los destinos de salto contra `bits` sin `Vec<u32>`.
    let mut pc = 0usize;
    while pc < code.len() {
        let first = code[pc];
        pc += 1;
        let (opcode, wide) = if first == op::WIDE {
            let next = code[pc];
            pc += 1;
            (next, true)
        } else {
            (first, false)
        };
        let s = opcodes::spec(opcode).ok_or(VerifyError::InvalidOpcode(opcode))?;
        for &kind in s.operands {
            match kind {
                OperandKind::ImmI8 | OperandKind::FlagsU8 => pc += 1,
                OperandKind::Reg | OperandKind::Count | OperandKind::UpvalIdx => {
                    pc += if wide { 2 } else { 1 };
                }
                OperandKind::ConstIdx | OperandKind::AtomIdx | OperandKind::FnIdx => {
                    pc += if wide { 4 } else { 2 };
                }
                OperandKind::JumpTarget => {
                    let target =
                        u32::from_le_bytes([code[pc], code[pc + 1], code[pc + 2], code[pc + 3]])
                            as usize;
                    pc += 4;
                    if target >= code.len() || !bit_get(bits, target) {
                        return Err(VerifyError::InvalidJumpTarget);
                    }
                }
            }
        }
    }

    for i in exc_start..exc_end {
        let h = module.exception(i).ok_or(VerifyError::Truncated)?;
        if h.try_start >= h.try_end || (h.try_end as usize) > code.len() {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if !bit_get(bits, h.try_start as usize) {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if (h.try_end as usize) < code.len() && !bit_get(bits, h.try_end as usize) {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if (h.handler_pc as usize) >= code.len() || !bit_get(bits, h.handler_pc as usize) {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if h.catch_reg >= func.frame_size {
            return Err(VerifyError::InvalidRegisterIndex);
        }
    }
    for i in exc_start..exc_end {
        let a = module.exception(i).ok_or(VerifyError::Truncated)?;
        for j in (i + 1)..exc_end {
            let b = module.exception(j).ok_or(VerifyError::Truncated)?;
            let disjoint = a.try_end <= b.try_start || b.try_end <= a.try_start;
            let a_in_b = b.try_start <= a.try_start && a.try_end <= b.try_end;
            let b_in_a = a.try_start <= b.try_start && b.try_end <= a.try_end;
            if !(disjoint || a_in_b || b_in_a) {
                return Err(VerifyError::UnnestedExceptionHandlers);
            }
        }
    }
    Ok(())
}

fn validate_call_range(
    opcode: u8,
    regs: [u16; 3],
    count_val: Option<u16>,
    frame_size: u16,
) -> Result<(), VerifyError> {
    if let Some(argc) = count_val {
        let args_start = match opcode {
            op::CALL | op::CONSTRUCT => regs[0],
            op::CALL_METHOD | op::SUPER_CALL => {
                let r_callee = regs[0];
                let r_recv = regs[1];
                let base = r_recv
                    .checked_add(1)
                    .ok_or(VerifyError::InvalidRegisterIndex)?;
                if base == r_callee {
                    base.checked_add(1)
                        .ok_or(VerifyError::InvalidRegisterIndex)?
                } else {
                    r_callee
                        .checked_add(1)
                        .ok_or(VerifyError::InvalidRegisterIndex)?
                }
            }
            _ => 0,
        };
        let args_end = args_start
            .checked_add(argc)
            .ok_or(VerifyError::InvalidRegisterIndex)?;
        if args_end > frame_size {
            return Err(VerifyError::InvalidRegisterIndex);
        }
    }
    Ok(())
}

/// Decodifica y verifica exhaustivamente una imagen `.nbc` en bytes.
pub fn decode_and_verify(bytes: &[u8]) -> Result<VerifiedModule, VerifyError> {
    decode_and_verify_arc(Arc::<[u8]>::from(bytes))
}

/// Decodifica y verifica una imagen `.nbc` compartida (`Arc<[u8]>`) evitando
/// duplicar la sección `CODE` en memoria al compartirla entre instancias.
pub fn decode_and_verify_arc(image: Arc<[u8]>) -> Result<VerifiedModule, VerifyError> {
    let bytes: &[u8] = &image;
    if bytes.len() < HEADER_SIZE {
        return Err(VerifyError::Truncated);
    }
    if bytes.len() > MAX_NBC_BYTES {
        return Err(VerifyError::TooLarge);
    }

    let mut cur = Cursor::new(bytes);
    let magic = cur.read_bytes(4)?;
    if magic != NBC_MAGIC {
        return Err(VerifyError::BadMagic);
    }
    let major = cur.read_u16()?;
    if major != NBC_MAJOR {
        return Err(VerifyError::UnsupportedMajor(major));
    }
    let minor = cur.read_u16()?;
    if minor > NBC_MINOR {
        return Err(VerifyError::UnsupportedMinor(minor));
    }
    let features = cur.read_u64()?;
    if features & !SUPPORTED_FEATURES != 0 {
        return Err(VerifyError::UnknownFeatures(features));
    }
    let section_count = cur.read_u16()?;
    if section_count as usize > MAX_SECTION_COUNT {
        return Err(VerifyError::TooManySections);
    }
    let checksum = cur.read_u64()?;
    let total_len = cur.read_u64()?;
    if total_len != bytes.len() as u64 {
        return Err(VerifyError::BadTotalLength);
    }

    let computed = crc64_xz_with_zero_range(bytes, CHECKSUM_OFFSET, CHECKSUM_END);
    if computed != checksum {
        return Err(VerifyError::BadChecksum);
    }

    let dir_bytes = (section_count as usize)
        .checked_mul(SECTION_ENTRY_SIZE)
        .ok_or(VerifyError::SectionOutOfBounds)?;
    let dir_end = HEADER_SIZE
        .checked_add(dir_bytes)
        .ok_or(VerifyError::SectionOutOfBounds)?;
    if dir_end > bytes.len() {
        return Err(VerifyError::Truncated);
    }

    let mut sections = Vec::with_capacity(section_count as usize);
    let mut ranges: Vec<(u64, u64)> = Vec::with_capacity(section_count as usize);
    let mut atoms_slice: Option<&[u8]> = None;
    let mut consts_slice: Option<&[u8]> = None;
    let mut funcs_slice: Option<&[u8]> = None;
    let mut code_slice: Option<(usize, usize)> = None;
    let mut exc_slice: Option<&[u8]> = None;
    let mut mods_slice: Option<&[u8]> = None;
    let mut debug_slice: Option<&[u8]> = None;

    for _ in 0..section_count {
        let raw_kind = cur.read_u16()?;
        let _flags = cur.read_u16()?;
        let offset = cur.read_u64()?;
        let len = cur.read_u64()?;
        let kind = SectionKind::from_u16(raw_kind).ok_or(VerifyError::UnknownSection(raw_kind))?;
        let end = offset
            .checked_add(len)
            .ok_or(VerifyError::SectionOutOfBounds)?;
        if offset < dir_end as u64 || end > bytes.len() as u64 {
            return Err(VerifyError::SectionOutOfBounds);
        }
        let slice = &bytes[offset as usize..end as usize];
        match kind {
            SectionKind::Code => {
                if code_slice.is_some() {
                    return Err(VerifyError::DuplicateSection(kind));
                }
                code_slice = Some((offset as usize, end as usize));
            }
            _ => {
                let slot = match kind {
                    SectionKind::Atoms => &mut atoms_slice,
                    SectionKind::Constants => &mut consts_slice,
                    SectionKind::Functions => &mut funcs_slice,
                    SectionKind::Exceptions => &mut exc_slice,
                    SectionKind::Modules => &mut mods_slice,
                    SectionKind::Debug => &mut debug_slice,
                    SectionKind::Code => return Err(VerifyError::DuplicateSection(kind)),
                };
                if slot.is_some() {
                    return Err(VerifyError::DuplicateSection(kind));
                }
                *slot = Some(slice);
            }
        }
        ranges.push((offset, end));
        sections.push(SectionSummary { kind, offset, len });
    }

    // Comprobar solapamiento entre secciones (O(n log n), n <= 16).
    ranges.sort_unstable_by_key(|&(s, _)| s);
    for pair in ranges.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(VerifyError::SectionOverlap);
        }
    }

    let atoms = decode_atoms(atoms_slice.ok_or(VerifyError::MissingSection(SectionKind::Atoms))?)?;
    let constants =
        decode_constants(consts_slice.ok_or(VerifyError::MissingSection(SectionKind::Constants))?)?;
    let (entry_fn, functions, upvalues) =
        decode_functions(funcs_slice.ok_or(VerifyError::MissingSection(SectionKind::Functions))?)?;
    let code_range = code_slice.ok_or(VerifyError::MissingSection(SectionKind::Code))?;
    let code = &bytes[code_range.0..code_range.1];
    let exceptions =
        decode_exceptions(exc_slice.ok_or(VerifyError::MissingSection(SectionKind::Exceptions))?)?;
    let (imports, exports) = match mods_slice {
        Some(s) if !s.is_empty() => decode_modules(s)?,
        _ => (Vec::new(), Vec::new()),
    };
    let debug = match debug_slice {
        Some(s) => decode_debug(s)?,
        None => Vec::new(),
    };

    for imp in &imports {
        if (imp.module_atom as usize) >= atoms.len() {
            return Err(VerifyError::InvalidAtomIndex);
        }
        if imp.export_atom != NO_ATOM && (imp.export_atom as usize) >= atoms.len() {
            return Err(VerifyError::InvalidAtomIndex);
        }
        if imp.local_atom != NO_ATOM && (imp.local_atom as usize) >= atoms.len() {
            return Err(VerifyError::InvalidAtomIndex);
        }
    }
    for exp in &exports {
        if (exp.export_atom as usize) >= atoms.len() {
            return Err(VerifyError::InvalidAtomIndex);
        }
        if exp.local_atom != NO_ATOM && (exp.local_atom as usize) >= atoms.len() {
            return Err(VerifyError::InvalidAtomIndex);
        }
    }

    if functions.is_empty() || (entry_fn as usize) >= functions.len() {
        return Err(VerifyError::InvalidEntryFunction);
    }

    // Validar referencias en el pool de constantes.
    for c in &constants {
        match *c {
            Constant::String(idx) | Constant::BigInt(idx) if (idx as usize) >= atoms.len() => {
                return Err(VerifyError::InvalidAtomIndex);
            }
            Constant::Function(idx) if (idx as usize) >= functions.len() => {
                return Err(VerifyError::InvalidFunctionIndex);
            }
            _ => {}
        }
    }

    // Validar ciclos en la jerarquía `parent_fn`.
    for i in 0..functions.len() {
        let mut cur_fn = functions[i].parent_fn;
        let mut steps = 0usize;
        while cur_fn != NO_PARENT_FN {
            if (cur_fn as usize) >= functions.len() {
                return Err(VerifyError::InvalidParentFunction);
            }
            if steps >= functions.len() || cur_fn as usize == i {
                return Err(VerifyError::FunctionCycle);
            }
            cur_fn = functions[cur_fn as usize].parent_fn;
            steps += 1;
        }
    }

    // Verificar cada función: fronteras, operandos, saltos, excepciones y upvalues.
    let mut requires_modern = !imports.is_empty()
        || !exports.is_empty()
        || constants.iter().any(|c| matches!(c, Constant::BigInt(_)));
    for f in &functions {
        requires_modern |= f.flags & (crate::fn_flags::ASYNC | crate::fn_flags::GENERATOR) != 0;
        if f.name_atom != NO_ATOM && (f.name_atom as usize) >= atoms.len() {
            return Err(VerifyError::InvalidAtomIndex);
        }
        let code_end = f
            .code_offset
            .checked_add(f.code_len)
            .ok_or(VerifyError::InvalidCodeRange)?;
        if code_end as usize > code.len() || f.code_len == 0 {
            return Err(VerifyError::InvalidCodeRange);
        }

        let upval_end = f
            .upval_offset
            .checked_add(f.upvalue_count as u32)
            .ok_or(VerifyError::InvalidUpvalueDescriptor)?;
        if upval_end as usize > upvalues.len() {
            return Err(VerifyError::InvalidUpvalueDescriptor);
        }
        if f.upvalue_count > 0 {
            if f.parent_fn == NO_PARENT_FN {
                return Err(VerifyError::InvalidUpvalueDescriptor);
            }
            let parent = &functions[f.parent_fn as usize];
            for u in &upvalues[f.upval_offset as usize..upval_end as usize] {
                if u.is_local {
                    if u.index >= parent.frame_size {
                        return Err(VerifyError::InvalidUpvalueDescriptor);
                    }
                } else if u.index >= parent.upvalue_count {
                    return Err(VerifyError::InvalidUpvalueDescriptor);
                }
            }
        }

        let exc_end = f
            .exc_start
            .checked_add(f.exc_count)
            .ok_or(VerifyError::InvalidExceptionRange)?;
        if exc_end as usize > exceptions.len() {
            return Err(VerifyError::InvalidExceptionRange);
        }

        let fn_code = &code[f.code_offset as usize..code_end as usize];
        let fn_exc = &exceptions[f.exc_start as usize..exc_end as usize];
        verify_function_code(
            fn_code,
            f,
            &atoms,
            &constants,
            &functions,
            fn_exc,
            &mut requires_modern,
        )?;
    }

    for d in &debug {
        if (d.fn_idx as usize) >= functions.len() {
            return Err(VerifyError::InvalidFunctionIndex);
        }
        let f = &functions[d.fn_idx as usize];
        if d.pc_offset > f.code_len {
            return Err(VerifyError::InvalidCodeRange);
        }
    }

    Ok(VerifiedModule {
        requires_modern,
        header: VerifiedHeader {
            major,
            minor,
            features,
            section_count,
            checksum,
            total_len,
        },
        sections,
        module: Module {
            features,
            entry_fn,
            atoms,
            constants,
            functions,
            upvalues,
            code: Vec::new(),
            exceptions,
            imports,
            exports,
            debug,
        },
        image,
        code_range,
    })
}

fn decode_atoms(slice: &[u8]) -> Result<Vec<AtomEntry>, VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()? as usize;
    let mut out = Vec::new();
    out.try_reserve(count.min(1024))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..count {
        let tag = cur.read_u8()?;
        let len = cur.read_u32()? as usize;
        match tag {
            0x00 => {
                let raw = cur.read_bytes(len)?;
                out.push(AtomEntry::Latin1(raw.to_vec().into_boxed_slice()));
            }
            0x01 => {
                let byte_len = len.checked_mul(2).ok_or(VerifyError::Truncated)?;
                let raw = cur.read_bytes(byte_len)?;
                let mut units = Vec::with_capacity(len);
                for chunk in raw.chunks_exact(2) {
                    units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
                }
                out.push(AtomEntry::Utf16(units.into_boxed_slice()));
            }
            _ => return Err(VerifyError::InvalidAtomTag(tag)),
        }
    }
    cur.ensure_eof()?;
    Ok(out)
}

fn decode_constants(slice: &[u8]) -> Result<Vec<Constant>, VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()? as usize;
    let mut out = Vec::new();
    out.try_reserve(count.min(1024))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..count {
        let tag = cur.read_u8()?;
        let c = match tag {
            0x00 => Constant::Undefined,
            0x01 => Constant::Null,
            0x02 => {
                let b = cur.read_u8()?;
                match b {
                    0 => Constant::Bool(false),
                    1 => Constant::Bool(true),
                    _ => return Err(VerifyError::InvalidBoolByte(b)),
                }
            }
            0x03 => Constant::Int32(i32::from_le_bytes(cur.read_u32()?.to_le_bytes())),
            0x04 => Constant::Float64(cur.read_u64()?),
            0x05 => Constant::String(cur.read_u32()?),
            0x06 => Constant::Function(cur.read_u32()?),
            0x07 => Constant::BigInt(cur.read_u32()?),
            _ => return Err(VerifyError::InvalidConstantTag(tag)),
        };
        out.push(c);
    }
    cur.ensure_eof()?;
    Ok(out)
}

fn decode_functions(
    slice: &[u8],
) -> Result<(u32, Vec<FunctionDesc>, Vec<UpvalueDesc>), VerifyError> {
    let mut cur = Cursor::new(slice);
    let entry_fn = cur.read_u32()?;
    let fn_count = cur.read_u32()? as usize;
    let upval_count = cur.read_u32()? as usize;
    let mut functions = Vec::new();
    functions
        .try_reserve(fn_count.min(1024))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..fn_count {
        functions.push(FunctionDesc {
            name_atom: cur.read_u32()?,
            arity: cur.read_u16()?,
            frame_size: cur.read_u16()?,
            upvalue_count: cur.read_u16()?,
            flags: cur.read_u16()?,
            parent_fn: cur.read_u32()?,
            code_offset: cur.read_u32()?,
            code_len: cur.read_u32()?,
            upval_offset: cur.read_u32()?,
            exc_start: cur.read_u32()?,
            exc_count: cur.read_u32()?,
        });
    }
    let mut upvalues = Vec::new();
    upvalues
        .try_reserve(upval_count.min(1024))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..upval_count {
        let is_local = match cur.read_u8()? {
            0 => false,
            1 => true,
            b => return Err(VerifyError::InvalidBoolByte(b)),
        };
        let index = cur.read_u16()?;
        upvalues.push(UpvalueDesc { is_local, index });
    }
    cur.ensure_eof()?;
    Ok((entry_fn, functions, upvalues))
}

fn decode_exceptions(slice: &[u8]) -> Result<Vec<ExceptionHandler>, VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()? as usize;
    let mut out = Vec::new();
    out.try_reserve(count.min(1024))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..count {
        let try_start = cur.read_u32()?;
        let try_end = cur.read_u32()?;
        let handler_pc = cur.read_u32()?;
        let catch_reg = cur.read_u16()?;
        let raw_kind = cur.read_u8()?;
        let _flags = cur.read_u8()?;
        let kind = match raw_kind {
            0 => HandlerKind::Catch,
            1 => HandlerKind::Finally,
            _ => return Err(VerifyError::InvalidHandlerKind(raw_kind)),
        };
        out.push(ExceptionHandler {
            try_start,
            try_end,
            handler_pc,
            catch_reg,
            kind,
        });
    }
    cur.ensure_eof()?;
    Ok(out)
}

fn decode_modules(slice: &[u8]) -> Result<(Vec<ModuleImport>, Vec<ModuleExport>), VerifyError> {
    let mut cur = Cursor::new(slice);
    let imp_count = cur.read_u32()? as usize;
    let mut imports = Vec::new();
    imports
        .try_reserve(imp_count.min(1024))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..imp_count {
        imports.push(ModuleImport {
            module_atom: cur.read_u32()?,
            export_atom: cur.read_u32()?,
            local_atom: cur.read_u32()?,
        });
    }
    let exp_count = cur.read_u32()? as usize;
    let mut exports = Vec::new();
    exports
        .try_reserve(exp_count.min(1024))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..exp_count {
        exports.push(ModuleExport {
            export_atom: cur.read_u32()?,
            local_atom: cur.read_u32()?,
        });
    }
    cur.ensure_eof()?;
    Ok((imports, exports))
}

fn decode_debug(slice: &[u8]) -> Result<Vec<DebugEntry>, VerifyError> {
    let mut cur = Cursor::new(slice);
    let count = cur.read_u32()? as usize;
    let mut out = Vec::new();
    out.try_reserve(count.min(4096))
        .map_err(|_| VerifyError::TooLarge)?;
    for _ in 0..count {
        out.push(DebugEntry {
            fn_idx: cur.read_u32()?,
            pc_offset: cur.read_u32()?,
            line: cur.read_u32()?,
            col: cur.read_u32()?,
        });
    }
    cur.ensure_eof()?;
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn verify_function_code(
    code: &[u8],
    func: &FunctionDesc,
    atoms: &[AtomEntry],
    constants: &[Constant],
    functions: &[FunctionDesc],
    handlers: &[ExceptionHandler],
    requires_modern: &mut bool,
) -> Result<(), VerifyError> {
    let mut boundaries = vec![false; code.len()];
    let mut jumps: Vec<u32> = Vec::new();
    let mut pc = 0usize;
    let mut last_opcode = 0u8;

    while pc < code.len() {
        boundaries[pc] = true;
        let first = code[pc];
        pc += 1;
        let (opcode, wide) = if first == op::WIDE {
            if pc >= code.len() {
                return Err(VerifyError::InvalidWidePrefix);
            }
            let next = code[pc];
            pc += 1;
            let s = opcodes::spec(next).ok_or(VerifyError::InvalidWidePrefix)?;
            if !opcodes::can_widen(s) {
                return Err(VerifyError::InvalidWidePrefix);
            }
            (next, true)
        } else {
            (first, false)
        };
        let s = opcodes::spec(opcode).ok_or(VerifyError::InvalidOpcode(opcode))?;
        *requires_modern |= matches!(
            opcode,
            op::NEW_REGEXP | op::AWAIT | op::YIELD | op::IMPORT_BINDING | op::EXPORT_BINDING
        );
        let need = opcodes::operands_len(s, wide);
        let end = pc.checked_add(need).ok_or(VerifyError::Truncated)?;
        if end > code.len() {
            return Err(VerifyError::Truncated);
        }

        let mut regs: [u16; 3] = [0; 3];
        let mut reg_count = 0usize;
        let mut count_val: Option<u16> = None;

        for &kind in s.operands {
            match kind {
                OperandKind::ImmI8 | OperandKind::FlagsU8 => {
                    pc += 1;
                }
                OperandKind::Reg => {
                    let r = read_widenable_u16(code, &mut pc, wide)?;
                    if r >= func.frame_size {
                        return Err(VerifyError::InvalidRegisterIndex);
                    }
                    if reg_count < regs.len() {
                        regs[reg_count] = r;
                        reg_count += 1;
                    }
                }
                OperandKind::Count => {
                    count_val = Some(read_widenable_u16(code, &mut pc, wide)?);
                }
                OperandKind::UpvalIdx => {
                    let u = read_widenable_u16(code, &mut pc, wide)?;
                    if u >= func.upvalue_count {
                        return Err(VerifyError::InvalidUpvalueIndex);
                    }
                }
                OperandKind::ConstIdx => {
                    let k = read_widenable_u32(code, &mut pc, wide)?;
                    if (k as usize) >= constants.len() {
                        return Err(VerifyError::InvalidConstantIndex);
                    }
                }
                OperandKind::AtomIdx => {
                    let a = read_widenable_u32(code, &mut pc, wide)?;
                    if (a as usize) >= atoms.len() {
                        return Err(VerifyError::InvalidAtomIndex);
                    }
                }
                OperandKind::FnIdx => {
                    let idx = read_widenable_u32(code, &mut pc, wide)?;
                    if (idx as usize) >= functions.len() {
                        return Err(VerifyError::InvalidFunctionIndex);
                    }
                }
                OperandKind::JumpTarget => {
                    let target =
                        u32::from_le_bytes([code[pc], code[pc + 1], code[pc + 2], code[pc + 3]]);
                    pc += 4;
                    jumps.push(target);
                }
            }
        }

        // Validar que el rango contiguo de argumentos cabe en `frame_size`.
        if let Some(argc) = count_val {
            let args_start = match opcode {
                op::CALL | op::CONSTRUCT => regs[0],
                op::CALL_METHOD | op::SUPER_CALL => {
                    let r_callee = regs[0];
                    let r_recv = regs[1];
                    let base = r_recv
                        .checked_add(1)
                        .ok_or(VerifyError::InvalidRegisterIndex)?;
                    if base == r_callee {
                        base.checked_add(1)
                            .ok_or(VerifyError::InvalidRegisterIndex)?
                    } else {
                        r_callee
                            .checked_add(1)
                            .ok_or(VerifyError::InvalidRegisterIndex)?
                    }
                }
                _ => 0,
            };
            let args_end = args_start
                .checked_add(argc)
                .ok_or(VerifyError::InvalidRegisterIndex)?;
            if args_end > func.frame_size {
                return Err(VerifyError::InvalidRegisterIndex);
            }
        }
        last_opcode = opcode;
    }

    if !opcodes::is_terminator(last_opcode) {
        return Err(VerifyError::FallthroughPastEnd);
    }

    for target in jumps {
        let t = target as usize;
        if t >= boundaries.len() || !boundaries[t] {
            return Err(VerifyError::InvalidJumpTarget);
        }
    }

    // Validar rangos, fronteras y anidamiento estricto de `try`/`catch`/`finally`.
    for h in handlers {
        if h.try_start >= h.try_end || (h.try_end as usize) > code.len() {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if !boundaries[h.try_start as usize] {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if (h.try_end as usize) < code.len() && !boundaries[h.try_end as usize] {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if (h.handler_pc as usize) >= boundaries.len() || !boundaries[h.handler_pc as usize] {
            return Err(VerifyError::InvalidExceptionRange);
        }
        if h.catch_reg >= func.frame_size {
            return Err(VerifyError::InvalidRegisterIndex);
        }
    }
    for i in 0..handlers.len() {
        let a = &handlers[i];
        for b in &handlers[i + 1..] {
            let disjoint = a.try_end <= b.try_start || b.try_end <= a.try_start;
            let a_in_b = b.try_start <= a.try_start && a.try_end <= b.try_end;
            let b_in_a = a.try_start <= b.try_start && b.try_end <= a.try_end;
            if !(disjoint || a_in_b || b_in_a) {
                return Err(VerifyError::UnnestedExceptionHandlers);
            }
        }
    }

    Ok(())
}

fn read_widenable_u16(code: &[u8], pc: &mut usize, wide: bool) -> Result<u16, VerifyError> {
    if wide {
        let v = u16::from_le_bytes([code[*pc], code[*pc + 1]]);
        *pc += 2;
        Ok(v)
    } else {
        let v = code[*pc] as u16;
        *pc += 1;
        Ok(v)
    }
}

fn read_widenable_u32(code: &[u8], pc: &mut usize, wide: bool) -> Result<u32, VerifyError> {
    if wide {
        let v = u32::from_le_bytes([code[*pc], code[*pc + 1], code[*pc + 2], code[*pc + 3]]);
        *pc += 4;
        Ok(v)
    } else {
        let v = u16::from_le_bytes([code[*pc], code[*pc + 1]]) as u32;
        *pc += 2;
        Ok(v)
    }
}
