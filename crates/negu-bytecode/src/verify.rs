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
