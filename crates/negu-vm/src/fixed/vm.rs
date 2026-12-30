//! Intérprete T0 cero-`alloc` para `FixedNano`.
//!
//! Opera directamente sobre `Arena<'buf>` y ejecuta los opcodes esenciales de
//! Nano sobre `&VerifiedModule` (C2) o `BorrowedModule<'img>` (D4) sin
//! ninguna asignación en el asignador global.

use negu_bytecode::{
    AtomEntry, BorrowedAtom, BorrowedModule, Constant, ExceptionHandler, FunctionDesc, HandlerKind,
    NO_ATOM, VerifiedModule, fn_flags, op,
};
use negu_gc::NativeFnId;
use negu_runtime::{
    AtomId, JsErrorKind, ObjectHandle, PropertyAttrs, StringHandle, Value, atom::well_known,
    ops as num_ops,
};

use crate::fixed::arena::{
    Arena, FRAME_FLAG_DERIVED, FRAME_FLAG_PEND_THROW, FRAME_FLAG_STOP, FRAME_FLAG_SUPER_PENDING,
    FixedError, FixedInterruptFlag, FixedObjKind, FixedProgram, ITER_ARRAY, ITER_CUSTOM, ITER_KEYS,
    ITER_STRING, NONE_U32, OFF_KIND_A, OFF_KIND_B, OFF_KIND_C, OFF_KIND_D, OFF_KIND_E,
    OFF_KIND_OFF, OFF_VAL0, OFF_VAL1, OWNER_MOD_ATOM_MAP, OWNER_MOD_STR_CONSTS, OWNER_OBJ_UPVALS,
    format_f64_into, lookup_rom_str, rd_u16, rd_u32, rd_val, wr_u16, wr_u32, wr_val,
};
use crate::fixed::builtins::{
    call_native, lookup_rom_const, lookup_rom_global_obj, lookup_rom_member, materialize_native,
    to_int32, to_uint32,
};

/// Callback del host sin `Rc`/`Box` para `FixedNano`.
pub trait FixedHostHandler {
    fn call(
        &mut self,
        id: u16,
        view: &mut FixedCallView<'_, '_>,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, FixedError>;
}

/// Vista segura de la instancia pasada a un callback del host.
pub struct FixedCallView<'a, 'buf> {
    pub(crate) arena: &'a mut Arena<'buf>,
}

impl<'a, 'buf> FixedCallView<'a, 'buf> {
    pub fn format_value_into(&self, value: Value, out: &mut [u8]) -> usize {
        format_value_into_arena(self.arena, value, out)
    }

    pub fn alloc_string_str(&mut self, s: &str) -> Result<Value, FixedError> {
        Ok(Value::from_string(self.arena.alloc_string_str(s)?))
    }

    pub fn collect_garbage(&mut self) -> usize {
        self.arena.collect_and_compact()
    }
}

pub struct NoHostHandler;
impl FixedHostHandler for NoHostHandler {
    fn call(
        &mut self,
        _id: u16,
        _view: &mut FixedCallView<'_, '_>,
        _this_val: Value,
        _args: &[Value],
    ) -> Result<Value, FixedError> {
        Err(FixedError::TypeError)
    }
}

pub fn format_value_into_arena(arena: &Arena<'_>, v: Value, out: &mut [u8]) -> usize {
    fn copy(src: &[u8], out: &mut [u8]) -> usize {
        let n = src.len().min(out.len());
        out[..n].copy_from_slice(&src[..n]);
        n
    }
    if v.is_undefined() {
        return copy(b"undefined", out);
    }
    if v.is_null() {
        return copy(b"null", out);
    }
    if let Some(b) = v.as_bool() {
        return copy(if b { b"true" } else { b"false" }, out);
    }
    if let Some(n) = v.as_number() {
        return format_f64_into(n, out);
    }
    if let Some(sh) = v.as_string() {
        return format_string_handle_utf8(arena, sh, out);
    }
    if let Some(oh) = v.as_object() {
        return match arena.obj_kind(oh) {
            FixedObjKind::Function
            | FixedObjKind::NativeFn
            | FixedObjKind::HostFn
            | FixedObjKind::BoundFunction => copy(b"[Function]", out),
            FixedObjKind::Array => {
                let mut pos = 0;
                let len = arena.array_len(oh);
                for i in 0..len {
                    if i > 0 && pos < out.len() {
                        out[pos] = b',';
                        pos += 1;
                    }
                    let elem = arena.array_get(oh, i);
                    if !elem.is_null() && !elem.is_undefined() {
                        pos += format_value_into_arena(arena, elem, &mut out[pos..]);
                    }
                }
                pos
            }
            FixedObjKind::Error => {
                let off = arena.obj_off(oh);
                let kind = rd_u32(arena.buf, off + OFF_KIND_B);
                let name = match kind {
                    1 => b"TypeError" as &[u8],
                    2 => b"RangeError",
                    3 => b"SyntaxError",
                    4 => b"ReferenceError",
                    _ => b"Error",
                };
                let mut pos = copy(name, out);
                let msg = StringHandle(rd_u32(arena.buf, off + OFF_KIND_A));
                if arena.str_valid(msg) && arena.str_len(msg) > 0 {
                    pos += copy(b": ", &mut out[pos..]);
                    pos += format_string_handle_utf8(arena, msg, &mut out[pos..]);
                }
                pos
            }
            _ => copy(b"[object Object]", out),
        };
    }
    0
}

pub fn format_string_handle_utf8(arena: &Arena<'_>, sh: StringHandle, out: &mut [u8]) -> usize {
    let len = arena.str_len(sh);
    let mut pos = 0;
    let mut i = 0;
    while i < len && pos < out.len() {
        let u = arena.str_code_unit(sh, i).unwrap_or(0);
        let (cp, next_i) = if (0xD800..=0xDBFF).contains(&u)
            && i + 1 < len
            && let Some(u2) = arena.str_code_unit(sh, i + 1)
            && (0xDC00..=0xDFFF).contains(&u2)
        {
            (
                0x10000 + (((u - 0xD800) as u32) << 10) + ((u2 - 0xDC00) as u32),
                i + 2,
            )
        } else {
            (u as u32, i + 1)
        };
        let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
        let mut tmp = [0u8; 4];
        let enc = ch.encode_utf8(&mut tmp).as_bytes();
        if pos + enc.len() > out.len() {
            break;
        }
        out[pos..pos + enc.len()].copy_from_slice(enc);
        pos += enc.len();
        i = next_i;
    }
    pos
}

/// Vista ejecutiva compacta (`Copy`, 104 B) construida desde `BorrowedModule<'img>`
/// para evitar almacenar `[SectionSummary; 16]` dentro de `FixedNano`.
#[derive(Clone, Copy)]
pub struct BorrowedExec<'img> {
    entry_fn: u32,
    atom_count: u32,
    const_count: u32,
    fn_count: u32,
    upval_count: u32,
    exc_count: u32,
    funcs_data: &'img [u8],
    upvals_data: &'img [u8],
    consts_data: &'img [u8],
    code: &'img [u8],
    exc_data: &'img [u8],
}

impl<'img> BorrowedExec<'img> {
    pub fn from_module(m: BorrowedModule<'img>) -> Self {
        let (funcs_data, upvals_data, consts_data, code, exc_data) = m.raw_exec_slices();
        Self {
            entry_fn: m.entry_fn(),
            atom_count: m.atom_count(),
            const_count: m.constant_count(),
            fn_count: m.function_count(),
            upval_count: m.upvalue_count(),
            exc_count: m.exception_count(),
            funcs_data,
            upvals_data,
            consts_data,
            code,
            exc_data,
        }
    }

    #[inline]
    fn func_desc(self, idx: u32) -> Option<FunctionDesc> {
        if idx >= self.fn_count {
            return None;
        }
        let off = (idx as usize).checked_mul(36)?;
        let s = self.funcs_data.get(off..off.checked_add(36)?)?;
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

    #[inline]
    fn upvalue_desc(self, idx: usize) -> Option<negu_bytecode::UpvalueDesc> {
        if idx >= self.upval_count as usize {
            return None;
        }
        let off = idx.checked_mul(3)?;
        let s = self.upvals_data.get(off..off.checked_add(3)?)?;
        Some(negu_bytecode::UpvalueDesc {
            is_local: s[0] != 0,
            index: u16::from_le_bytes([s[1], s[2]]),
        })
    }

    #[inline]
    fn exception(self, idx: usize) -> Option<ExceptionHandler> {
        if idx >= self.exc_count as usize {
            return None;
        }
        let off = idx.checked_mul(16)?;
        let s = self.exc_data.get(off..off.checked_add(16)?)?;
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

    fn constant(self, idx: usize) -> Option<Constant> {
        if idx >= self.const_count as usize {
            return None;
        }
        let mut pos = 0usize;
        for i in 0..=idx {
            let tag = *self.consts_data.get(pos)?;
            pos += 1;
            let c = match tag {
                0x00 => Constant::Undefined,
                0x01 => Constant::Null,
                0x02 => {
                    let b = *self.consts_data.get(pos)?;
                    pos += 1;
                    Constant::Bool(b != 0)
                }
                0x03 => {
                    let s = self.consts_data.get(pos..pos.checked_add(4)?)?;
                    pos += 4;
                    Constant::Int32(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
                }
                0x04 => {
                    let s = self.consts_data.get(pos..pos.checked_add(8)?)?;
                    pos += 8;
                    Constant::Float64(u64::from_le_bytes([
                        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
                    ]))
                }
                0x05..=0x07 => {
                    let s = self.consts_data.get(pos..pos.checked_add(4)?)?;
                    pos += 4;
                    let v = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                    match tag {
                        0x05 => Constant::String(v),
                        0x06 => Constant::Function(v),
                        _ => Constant::BigInt(v),
                    }
                }
                _ => return None,
            };
            if i == idx {
                return Some(c);
            }
        }
        None
    }
}

/// Fuente de bytecode instalada en un `FixedModuleSlot` (sin copiar `CODE`).
#[derive(Clone, Copy)]
pub enum InstalledSource<'img> {
    None,
    Verified(&'img VerifiedModule),
    Borrowed(BorrowedExec<'img>),
}

impl<'img> InstalledSource<'img> {
    #[inline]
    pub fn entry_fn(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Verified(m) => m.entry_fn(),
            Self::Borrowed(b) => b.entry_fn,
        }
    }

    #[inline]
    pub fn func_desc(self, idx: u32) -> Option<FunctionDesc> {
        match self {
            Self::None => None,
            Self::Verified(m) => m.functions().get(idx as usize).copied(),
            Self::Borrowed(b) => b.func_desc(idx),
        }
    }

    #[inline]
    pub fn code_slice(self, fd: &FunctionDesc) -> Option<&'img [u8]> {
        let s = fd.code_offset as usize;
        let e = s.checked_add(fd.code_len as usize)?;
        match self {
            Self::None => None,
            Self::Verified(m) => m.code().get(s..e),
            Self::Borrowed(b) => b.code.get(s..e),
        }
    }

    #[inline]
    pub fn constant(self, idx: usize) -> Option<Constant> {
        match self {
            Self::None => None,
            Self::Verified(m) => m.constants().get(idx).copied(),
            Self::Borrowed(b) => b.constant(idx),
        }
    }

    #[inline]
    pub fn upvalue_desc(self, idx: usize) -> Option<negu_bytecode::UpvalueDesc> {
        match self {
            Self::None => None,
            Self::Verified(m) => m.upvalues().get(idx).copied(),
            Self::Borrowed(b) => b.upvalue_desc(idx),
        }
    }

    #[inline]
    pub fn exception(self, idx: usize) -> Option<ExceptionHandler> {
        match self {
            Self::None => None,
            Self::Verified(m) => m.exceptions().get(idx).copied(),
            Self::Borrowed(b) => b.exception(idx),
        }
    }

    #[inline]
    pub fn atom_count(self) -> usize {
        match self {
            Self::None => 0,
            Self::Verified(m) => m.atoms().len(),
            Self::Borrowed(b) => b.atom_count as usize,
        }
    }

    #[inline]
    pub fn const_count(self) -> usize {
        match self {
            Self::None => 0,
            Self::Verified(m) => m.constants().len(),
            Self::Borrowed(b) => b.const_count as usize,
        }
    }
}

pub struct FixedVm<'a, 'buf, 'img> {
    pub arena: &'a mut Arena<'buf>,
    pub sources: &'a [InstalledSource<'img>],
    pub interrupt: FixedInterruptFlag<'a>,
    pub rng: Option<fn() -> f64>,
    pub budget: usize,
    pub instance_id: u64,
    pub host: &'a mut dyn FixedHostHandler,
}

#[inline]
fn read_u8(code: &[u8], pc: &mut usize) -> Result<u8, FixedError> {
    let b = *code.get(*pc).ok_or(FixedError::InvalidBytecode)?;
    *pc += 1;
    Ok(b)
}

#[inline]
fn read_u16_w(code: &[u8], pc: &mut usize, wide: bool) -> Result<u16, FixedError> {
    if wide {
        let s = code.get(*pc..*pc + 2).ok_or(FixedError::InvalidBytecode)?;
        *pc += 2;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    } else {
        Ok(read_u8(code, pc)? as u16)
    }
}

#[inline]
fn read_u32_w(code: &[u8], pc: &mut usize, wide: bool) -> Result<u32, FixedError> {
    if wide {
        let s = code.get(*pc..*pc + 4).ok_or(FixedError::InvalidBytecode)?;
        *pc += 4;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    } else {
        let s = code.get(*pc..*pc + 2).ok_or(FixedError::InvalidBytecode)?;
        *pc += 2;
        Ok(u16::from_le_bytes([s[0], s[1]]) as u32)
    }
}

#[inline]
fn read_u32_raw(code: &[u8], pc: &mut usize) -> Result<u32, FixedError> {
    let s = code.get(*pc..*pc + 4).ok_or(FixedError::InvalidBytecode)?;
    *pc += 4;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn install_borrowed_into<'buf, 'img>(
    arena: &mut Arena<'buf>,
    sources: &mut [InstalledSource<'img>],
    instance_id: u64,
    module: BorrowedModule<'img>,
) -> Result<FixedProgram, FixedError> {
    if module.requires_modern_runtime() {
        return Err(FixedError::Verify(
            negu_bytecode::VerifyError::RequiresModernRuntime,
        ));
    }
    let mut slot = None;
    for s in 0..arena.cfg.max_modules {
        if arena.buf[arena.module_off(s)] == 0 {
            slot = Some(s);
            break;
        }
    }
    let slot = slot.ok_or(FixedError::OutOfMemory)?;
    let cp = arena.atom_checkpoint();
    let res = (|| -> Result<FixedProgram, FixedError> {
        let atom_cnt = module.atom_count() as usize;
        let const_cnt = module.constant_count() as usize;

        let am_rel = if atom_cnt > 0 {
            arena.alloc_slab_block(OWNER_MOD_ATOM_MAP, slot as u32, atom_cnt * 4, true)?
        } else {
            NONE_U32
        };
        let sc_rel = if const_cnt > 0 {
            let r = arena.alloc_slab_block(OWNER_MOD_STR_CONSTS, slot as u32, const_cnt * 4, true);
            if r.is_err() {
                arena.free_slab_block(am_rel);
            }
            r?
        } else {
            NONE_U32
        };
        if sc_rel != NONE_U32 {
            let base = arena.slab_payload_abs(sc_rel);
            for k in 0..const_cnt {
                wr_u32(arena.buf, base + k * 4, NONE_U32);
            }
        }
        let m_off = arena.module_off(slot);
        wr_u32(arena.buf, m_off + 8, am_rel);
        wr_u32(arena.buf, m_off + 12, atom_cnt as u32);
        wr_u32(arena.buf, m_off + 16, sc_rel);
        wr_u32(arena.buf, m_off + 20, const_cnt as u32);

        for i in 0..atom_cnt {
            let atom = module.atom(i as u32).ok_or(FixedError::InvalidBytecode)?;
            let id = match atom {
                BorrowedAtom::Latin1(b) => arena.intern_atom(false, b),
                BorrowedAtom::Utf16Le(b) => arena.intern_atom(true, b),
            };
            let id = match id {
                Ok(v) => v,
                Err(e) => {
                    let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
                    let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                    arena.free_slab_block(cur_am);
                    arena.free_slab_block(cur_sc);
                    return Err(e);
                }
            };
            let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
            wr_u32(arena.buf, arena.slab_payload_abs(cur_am) + i * 4, id.0);
        }

        for k in 0..const_cnt {
            let c = module
                .constant(k as u32)
                .ok_or(FixedError::InvalidBytecode)?;
            if let Constant::String(atom_idx) = c {
                let atom = module.atom(atom_idx).ok_or(FixedError::InvalidBytecode)?;
                let sh = match atom {
                    BorrowedAtom::Latin1(b) => arena.alloc_string_raw(false, b),
                    BorrowedAtom::Utf16Le(b) => arena.alloc_string_raw(true, b),
                };
                let sh = match sh {
                    Ok(v) => v,
                    Err(e) => {
                        let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
                        let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                        arena.free_slab_block(cur_am);
                        arena.free_slab_block(cur_sc);
                        return Err(e);
                    }
                };
                if let Err(e) = arena.push_root(Value::from_string(sh)) {
                    let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
                    let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                    arena.free_slab_block(cur_am);
                    arena.free_slab_block(cur_sc);
                    return Err(e);
                }
                let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                wr_u32(arena.buf, arena.slab_payload_abs(cur_sc) + k * 4, sh.0);
            }
        }

        arena.truncate_roots(cp.root_len);
        let m_off = arena.module_off(slot);
        let prev_gen = rd_u32(arena.buf, m_off + 4);
        let next_gen = prev_gen.wrapping_add(1) | 1;
        arena.buf[m_off] = 1;
        wr_u32(arena.buf, m_off + 4, next_gen);
        sources[slot] = InstalledSource::Borrowed(BorrowedExec::from_module(module));
        arena.installed_count += 1;
        Ok(FixedProgram {
            instance_id,
            slot: slot as u32,
            generation: next_gen,
        })
    })();
    if res.is_err() {
        arena.restore_atom_checkpoint(cp);
        let m_off = arena.module_off(slot);
        arena.buf[m_off] = 0;
        wr_u32(arena.buf, m_off + 8, NONE_U32);
        wr_u32(arena.buf, m_off + 12, 0);
        wr_u32(arena.buf, m_off + 16, NONE_U32);
        wr_u32(arena.buf, m_off + 20, 0);
    }
    res
}

pub fn install_verified_into<'buf, 'img>(
    arena: &mut Arena<'buf>,
    sources: &mut [InstalledSource<'img>],
    instance_id: u64,
    module: &'img VerifiedModule,
) -> Result<FixedProgram, FixedError> {
    if module.requires_modern_runtime() {
        return Err(FixedError::Verify(
            negu_bytecode::VerifyError::RequiresModernRuntime,
        ));
    }
    let mut slot = None;
    for s in 0..arena.cfg.max_modules {
        if arena.buf[arena.module_off(s)] == 0 {
            slot = Some(s);
            break;
        }
    }
    let slot = slot.ok_or(FixedError::OutOfMemory)?;
    let cp = arena.atom_checkpoint();
    let res = (|| -> Result<FixedProgram, FixedError> {
        let atom_cnt = module.atoms().len();
        let const_cnt = module.constants().len();

        let am_rel = if atom_cnt > 0 {
            arena.alloc_slab_block(OWNER_MOD_ATOM_MAP, slot as u32, atom_cnt * 4, true)?
        } else {
            NONE_U32
        };
        let sc_rel = if const_cnt > 0 {
            let r = arena.alloc_slab_block(OWNER_MOD_STR_CONSTS, slot as u32, const_cnt * 4, true);
            if r.is_err() {
                arena.free_slab_block(am_rel);
            }
            r?
        } else {
            NONE_U32
        };
        // Inicializar ambos bloques antes de internar para que GC no lea basura si se dispara.
        if sc_rel != NONE_U32 {
            let base = arena.slab_payload_abs(sc_rel);
            for k in 0..const_cnt {
                wr_u32(arena.buf, base + k * 4, NONE_U32);
            }
        }
        // Proteger bloques con el slot provisionalmente marcado? No, los bloques con `owner = slot` se protegen solo si active != 0;
        // mejor guardarlos como temporales en `OWNER_MOD_*` mientras marcamos `active = 1` solo al publicar — wait:
        // `collect_and_compact` solo conserva bloques con `owner != NONE_U32` y `tag != OWNER_FREE`!
        // Así que am_rel/sc_rel sobreviven al GC mientras instalamos, y si fallamos los liberamos con `free_slab_block`!
        let m_off = arena.module_off(slot);
        wr_u32(arena.buf, m_off + 8, am_rel);
        wr_u32(arena.buf, m_off + 12, atom_cnt as u32);
        wr_u32(arena.buf, m_off + 16, sc_rel);
        wr_u32(arena.buf, m_off + 20, const_cnt as u32);

        for (i, entry) in module.atoms().iter().enumerate() {
            let id = match entry {
                AtomEntry::Latin1(b) => arena.intern_atom(false, b),
                AtomEntry::Utf16(u) => {
                    let mut tmp = [0u8; 256];
                    if u.len() * 2 <= tmp.len() {
                        for (k, &unit) in u.iter().enumerate() {
                            tmp[k * 2..k * 2 + 2].copy_from_slice(&unit.to_le_bytes());
                        }
                        arena.intern_atom(true, &tmp[..u.len() * 2])
                    } else {
                        // Ruta larga sin `alloc`: reservar en slab temporal? Usar bytes directos del atom pool.
                        let blen = u.len() * 2;
                        let end = arena
                            .atom_bytes_used
                            .checked_add(blen)
                            .ok_or(FixedError::OutOfMemory)?;
                        if end > arena.layout.atom_bytes_len {
                            Err(FixedError::OutOfMemory)
                        } else {
                            let start = arena.layout.atom_bytes_off + arena.atom_bytes_used;
                            for (k, &unit) in u.iter().enumerate() {
                                arena.buf[start + k * 2..start + k * 2 + 2]
                                    .copy_from_slice(&unit.to_le_bytes());
                            }
                            let mut copied_id = Err(FixedError::OutOfMemory);
                            let mut buf_u16 = [0u8; 512];
                            let _ = &mut buf_u16;
                            if let Some(ex) =
                                arena.lookup_atom(true, &arena.buf[start..start + blen])
                            {
                                copied_id = Ok(ex);
                            } else if arena.dyn_atom_count < arena.cfg.max_dyn_atoms {
                                let h = crate::fixed::arena::hash_utf16_le(
                                    &arena.buf[start..start + blen],
                                ) as u32;
                                let d = arena.dyn_atom_count;
                                let e_off = arena.layout.atom_entries_off
                                    + d * crate::fixed::arena::ATOM_ENTRY_BYTES;
                                wr_u32(arena.buf, e_off, arena.atom_bytes_used as u32);
                                wr_u32(arena.buf, e_off + 4, (blen as u32) | 0x8000_0000);
                                wr_u32(arena.buf, e_off + 8, h);
                                let mask = arena.layout.atom_hash_slots - 1;
                                let mut pos = (h as usize) & mask;
                                while rd_u32(arena.buf, arena.layout.atom_hash_off + pos * 4)
                                    != NONE_U32
                                {
                                    pos = (pos + 1) & mask;
                                }
                                wr_u32(arena.buf, arena.layout.atom_hash_off + pos * 4, d as u32);
                                arena.dyn_atom_count += 1;
                                arena.atom_bytes_used = end;
                                copied_id =
                                    Ok(AtomId((crate::fixed::arena::ROM_ATOMS.len() + d) as u32));
                            }
                            copied_id
                        }
                    }
                }
            };
            let id = match id {
                Ok(v) => v,
                Err(e) => {
                    let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
                    let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                    arena.free_slab_block(cur_am);
                    arena.free_slab_block(cur_sc);
                    return Err(e);
                }
            };
            let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
            wr_u32(arena.buf, arena.slab_payload_abs(cur_am) + i * 4, id.0);
        }

        for (k, c) in module.constants().iter().enumerate() {
            if let Constant::String(atom_idx) = *c {
                let sh = match &module.atoms()[atom_idx as usize] {
                    AtomEntry::Latin1(b) => arena.alloc_string_raw(false, b),
                    AtomEntry::Utf16(u) => {
                        let mut tmp = [0u8; 256];
                        if u.len() * 2 <= tmp.len() {
                            for (i, &unit) in u.iter().enumerate() {
                                tmp[i * 2..i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
                            }
                            arena.alloc_string_raw(true, &tmp[..u.len() * 2])
                        } else {
                            let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
                            let atom_id = AtomId(rd_u32(
                                arena.buf,
                                arena.slab_payload_abs(cur_am) + (atom_idx as usize) * 4,
                            ));
                            arena.alloc_string_from_atom(atom_id)
                        }
                    }
                };
                let sh = match sh {
                    Ok(v) => v,
                    Err(e) => {
                        let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
                        let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                        arena.free_slab_block(cur_am);
                        arena.free_slab_block(cur_sc);
                        return Err(e);
                    }
                };
                if let Err(e) = arena.push_root(Value::from_string(sh)) {
                    let cur_am = rd_u32(arena.buf, arena.module_off(slot) + 8);
                    let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                    arena.free_slab_block(cur_am);
                    arena.free_slab_block(cur_sc);
                    return Err(e);
                }
                let cur_sc = rd_u32(arena.buf, arena.module_off(slot) + 16);
                wr_u32(arena.buf, arena.slab_payload_abs(cur_sc) + k * 4, sh.0);
            }
        }

        // Publicar de forma atómica: soltar raíces temporales (ahora se trazan desde ModuleSlot).
        arena.truncate_roots(cp.root_len);
        let m_off = arena.module_off(slot);
        let prev_gen = rd_u32(arena.buf, m_off + 4);
        let next_gen = prev_gen.wrapping_add(1) | 1;
        arena.buf[m_off] = 1;
        wr_u32(arena.buf, m_off + 4, next_gen);
        sources[slot] = InstalledSource::Verified(module);
        arena.installed_count += 1;
        Ok(FixedProgram {
            instance_id,
            slot: slot as u32,
            generation: next_gen,
        })
    })();
    if res.is_err() {
        arena.restore_atom_checkpoint(cp);
        let m_off = arena.module_off(slot);
        arena.buf[m_off] = 0;
        wr_u32(arena.buf, m_off + 8, NONE_U32);
        wr_u32(arena.buf, m_off + 12, 0);
        wr_u32(arena.buf, m_off + 16, NONE_U32);
        wr_u32(arena.buf, m_off + 20, 0);
    }
    res
}

pub fn uninstall_from(
    arena: &mut Arena<'_>,
    sources: &mut [InstalledSource<'_>],
    instance_id: u64,
    prog: FixedProgram,
) -> Result<(), FixedError> {
    if prog.instance_id != instance_id || (prog.slot as usize) >= arena.cfg.max_modules {
        return Err(FixedError::InvalidProgram);
    }
    let m_off = arena.module_off(prog.slot as usize);
    let active = arena.buf[m_off] != 0;
    let cur_gen = rd_u32(arena.buf, m_off + 4);
    if !active || cur_gen != prog.generation {
        return Err(FixedError::InvalidProgram);
    }
    let am = rd_u32(arena.buf, m_off + 8);
    let sc = rd_u32(arena.buf, m_off + 16);
    arena.free_slab_block(am);
    arena.free_slab_block(sc);
    arena.buf[m_off] = 0;
    wr_u32(arena.buf, m_off + 4, cur_gen.wrapping_add(1) & !1);
    wr_u32(arena.buf, m_off + 8, NONE_U32);
    wr_u32(arena.buf, m_off + 12, 0);
    wr_u32(arena.buf, m_off + 16, NONE_U32);
    wr_u32(arena.buf, m_off + 20, 0);
    sources[prog.slot as usize] = InstalledSource::None;
    arena.installed_count = arena.installed_count.saturating_sub(1);
    Ok(())
}

impl<'a, 'buf, 'img> FixedVm<'a, 'buf, 'img> {
    pub fn resolve_program(&self, prog: FixedProgram) -> Result<u32, FixedError> {
        if prog.instance_id != self.instance_id
            || (prog.slot as usize) >= self.arena.cfg.max_modules
        {
            return Err(FixedError::InvalidProgram);
        }
        let m_off = self.arena.module_off(prog.slot as usize);
        if self.arena.buf[m_off] == 0 || rd_u32(self.arena.buf, m_off + 4) != prog.generation {
            return Err(FixedError::InvalidProgram);
        }
        Ok(prog.slot)
    }

    #[inline]
    fn mod_atom(&self, mod_id: u32, idx: usize) -> Result<AtomId, FixedError> {
        let m_off = self.arena.module_off(mod_id as usize);
        let rel = rd_u32(self.arena.buf, m_off + 8);
        let cnt = rd_u32(self.arena.buf, m_off + 12) as usize;
        if rel == NONE_U32 || idx >= cnt {
            return Err(FixedError::InvalidBytecode);
        }
        Ok(AtomId(rd_u32(
            self.arena.buf,
            self.arena.slab_payload_abs(rel) + idx * 4,
        )))
    }

    #[inline]
    fn mod_str_const(&self, mod_id: u32, idx: usize) -> Result<StringHandle, FixedError> {
        let m_off = self.arena.module_off(mod_id as usize);
        let rel = rd_u32(self.arena.buf, m_off + 16);
        let cnt = rd_u32(self.arena.buf, m_off + 20) as usize;
        if rel == NONE_U32 || idx >= cnt {
            return Err(FixedError::InvalidBytecode);
        }
        let raw = rd_u32(self.arena.buf, self.arena.slab_payload_abs(rel) + idx * 4);
        if raw == NONE_U32 {
            return Err(FixedError::InvalidBytecode);
        }
        Ok(StringHandle(raw))
    }

    pub fn run_program(&mut self, prog: FixedProgram) -> Result<Value, FixedError> {
        if self.interrupt.is_interrupted() {
            return Err(FixedError::Interrupted);
        }
        let mod_id = self.resolve_program(prog)?;
        let src = self.sources[mod_id as usize];
        let entry_fn = src.entry_fn();
        let fd = src.func_desc(entry_fn).ok_or(FixedError::InvalidBytecode)?;
        let frame_size = fd.frame_size as usize;
        if self.arena.frame_len >= self.arena.cfg.max_frames || frame_size > self.arena.cfg.max_regs
        {
            return Err(FixedError::StackOverflow);
        }
        let stop_depth = self.arena.frame_len;
        let reg_base = 0usize;
        for r in 0..frame_size {
            self.arena.set_reg(reg_base + r, Value::UNDEFINED);
        }
        let f = self.arena.frame_off(stop_depth);
        wr_u32(self.arena.buf, f, mod_id);
        wr_u32(self.arena.buf, f + 4, entry_fn);
        wr_u32(self.arena.buf, f + 8, 0);
        wr_u32(self.arena.buf, f + 12, reg_base as u32);
        wr_u32(self.arena.buf, f + 16, frame_size as u32);
        wr_u32(self.arena.buf, f + 20, NONE_U32);
        wr_val(
            self.arena.buf,
            f + 24,
            Value::from_object(self.arena.global_obj),
        );
        wr_val(self.arena.buf, f + 32, Value::UNDEFINED);
        wr_u32(self.arena.buf, f + 40, NONE_U32);
        self.arena.buf[f + 44] = FRAME_FLAG_STOP;
        wr_u16(self.arena.buf, f + 46, 0);
        wr_val(self.arena.buf, f + 48, Value::UNDEFINED);
        wr_u32(self.arena.buf, f + 56, 0);
        wr_u32(self.arena.buf, f + 60, 0);
        self.arena.frame_len = stop_depth + 1;
        self.arena.last_thrown = Value::UNDEFINED;
        self.arena.has_last_thrown = false;
        self.arena.acc = Value::UNDEFINED;
        let iter_mark = self.arena.iter_len;
        let root_mark = self.arena.root_len;
        let res = self.dispatch_until(stop_depth);
        if res.is_err() {
            self.arena.frame_len = stop_depth;
            self.arena.iter_len = iter_mark;
            self.arena.truncate_roots(root_mark);
        }
        res
    }

    pub fn throw_error(&mut self, kind: JsErrorKind, msg: &str) -> FixedError {
        let mut w = self.arena.error_writer();
        use core::fmt::Write;
        let _ = w.write_str(msg);
        let (msg_len, msg_truncated) = w.finish();
        if let Ok(sh) = self.arena.alloc_string_raw(false, msg.as_bytes()) {
            let proto = match kind {
                JsErrorKind::TypeError => self.arena.type_error_proto,
                JsErrorKind::RangeError => self.arena.range_error_proto,
                JsErrorKind::SyntaxError => self.arena.syntax_error_proto,
                JsErrorKind::ReferenceError => self.arena.reference_error_proto,
                _ => self.arena.error_proto,
            };
            if let Ok(err_obj) = self.arena.alloc_object(Some(proto), FixedObjKind::Error) {
                let off = self.arena.obj_off(err_obj);
                wr_u32(self.arena.buf, off + OFF_KIND_A, sh.0);
                wr_u32(self.arena.buf, off + OFF_KIND_B, kind as u32);
                wr_u32(self.arena.buf, off + OFF_KIND_C, NONE_U32);
                let _ = self.arena.set_own_prop(
                    err_obj,
                    lookup_rom_str("message").unwrap_or(AtomId(4)),
                    Value::from_string(sh),
                    PropertyAttrs::NON_ENUM,
                    true,
                );
                self.arena.last_thrown = Value::from_object(err_obj);
                self.arena.has_last_thrown = true;
            }
        }
        FixedError::UncaughtException {
            kind,
            msg_len,
            msg_truncated,
        }
    }

    fn raise_js_or_unwind(&mut self, thrown: Value, stop_depth: usize) -> Result<bool, FixedError> {
        while self.arena.frame_len > stop_depth {
            let top = self.arena.frame_len - 1;
            let f = self.arena.frame_off(top);
            let mod_id = rd_u32(self.arena.buf, f);
            let fn_idx = rd_u32(self.arena.buf, f + 4);
            let pc = rd_u32(self.arena.buf, f + 8);
            let reg_base = rd_u32(self.arena.buf, f + 12) as usize;
            let src = self.sources[mod_id as usize];
            if let Some(fd) = src.func_desc(fn_idx) {
                let exc_start = fd.exc_start as usize;
                let exc_end = exc_start + fd.exc_count as usize;
                let mut best: Option<ExceptionHandler> = None;
                for i in exc_start..exc_end {
                    let Some(h) = src.exception(i) else {
                        continue;
                    };
                    if h.try_start < pc && pc <= h.try_end {
                        match best {
                            None => best = Some(h),
                            Some(b) if (h.try_end - h.try_start) < (b.try_end - b.try_start) => {
                                best = Some(h);
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(h) = best {
                    let f = self.arena.frame_off(top);
                    wr_u32(self.arena.buf, f + 8, h.handler_pc);
                    self.arena.set_reg(reg_base + h.catch_reg as usize, thrown);
                    self.arena.acc = thrown;
                    if matches!(h.kind, HandlerKind::Finally) {
                        let fl = self.arena.buf[f + 44] | FRAME_FLAG_PEND_THROW;
                        self.arena.buf[f + 44] = fl;
                        wr_val(self.arena.buf, f + 48, thrown);
                    } else {
                        self.arena.has_last_thrown = false;
                        self.arena.last_thrown = Value::UNDEFINED;
                    }
                    return Ok(true);
                }
            }
            let is_stop = (self.arena.buf[f + 44] & FRAME_FLAG_STOP) != 0;
            if is_stop && top == stop_depth {
                break;
            }
            self.arena.frame_len -= 1;
        }
        // Excepción no capturada: formatear al búfer fijo pre-reservado.
        let (kind, msg_len, msg_truncated) = self.capture_uncaught(thrown);
        Err(FixedError::UncaughtException {
            kind,
            msg_len,
            msg_truncated,
        })
    }

    fn capture_uncaught(&mut self, thrown: Value) -> (JsErrorKind, u16, bool) {
        self.arena.clear_error();
        self.arena.last_thrown = thrown;
        self.arena.has_last_thrown = true;
        let mut kind = JsErrorKind::Error;
        let mut msg_bytes = [0u8; 256];
        let mut msg_n = 0usize;
        if let Some(oh) = thrown.as_object()
            && self.arena.obj_kind(oh) == FixedObjKind::Error
        {
            let off = self.arena.obj_off(oh);
            kind = match rd_u32(self.arena.buf, off + OFF_KIND_B) {
                1 => JsErrorKind::TypeError,
                2 => JsErrorKind::RangeError,
                3 => JsErrorKind::SyntaxError,
                4 => JsErrorKind::ReferenceError,
                _ => JsErrorKind::Error,
            };
            let sh = StringHandle(rd_u32(self.arena.buf, off + OFF_KIND_A));
            if self.arena.str_valid(sh) {
                msg_n = format_string_handle_utf8(self.arena, sh, &mut msg_bytes);
            }
        } else {
            msg_n = format_value_into_arena(self.arena, thrown, &mut msg_bytes);
        }
        self.arena.set_error_bytes(&msg_bytes[..msg_n]);
        (kind, self.arena.err_msg_len, self.arena.err_msg_truncated)
    }

    // --- Coerciones y operaciones básicas ---

    pub fn to_bool(&self, v: Value) -> bool {
        if let Some(sh) = v.as_string() {
            return self.arena.str_len(sh) > 0;
        }
        if v.is_object() {
            return true;
        }
        v.to_bool_primitive().unwrap_or(false)
    }

    pub fn to_number(&mut self, v: Value) -> f64 {
        if let Some(n) = v.as_number() {
            return n;
        }
        if v.is_undefined() {
            return f64::NAN;
        }
        if v.is_null() {
            return 0.0;
        }
        if let Some(b) = v.as_bool() {
            return if b { 1.0 } else { 0.0 };
        }
        if let Some(sh) = v.as_string() {
            let mut buf = [0u8; 128];
            let n = format_string_handle_utf8(self.arena, sh, &mut buf);
            let s = core::str::from_utf8(&buf[..n]).unwrap_or("").trim();
            if s.is_empty() {
                return 0.0;
            }
            return crate::ops::parse_js_string_number(s);
        }
        if let Some(oh) = v.as_object() {
            if self.arena.obj_kind(oh) == FixedObjKind::PrimitiveWrapper {
                let prim = rd_val(self.arena.buf, self.arena.obj_off(oh) + OFF_VAL0);
                return self.to_number(prim);
            }
            if let Ok(pv) = self.coerce_primitive_with_hint(oh, false) {
                return self.to_number(pv);
            }
        }
        f64::NAN
    }

    fn coerce_primitive_with_hint(
        &mut self,
        oh: ObjectHandle,
        prefer_str: bool,
    ) -> Result<Value, FixedError> {
        let m1 = if prefer_str {
            well_known::TO_STRING
        } else {
            well_known::VALUE_OF
        };
        let m2 = if prefer_str {
            well_known::VALUE_OF
        } else {
            well_known::TO_STRING
        };
        for atom in [m1, m2] {
            let f = self.get_prop_atom(oh, atom)?;
            if f.as_object().is_some_and(|o| {
                matches!(
                    self.arena.obj_kind(o),
                    FixedObjKind::Function
                        | FixedObjKind::NativeFn
                        | FixedObjKind::HostFn
                        | FixedObjKind::BoundFunction
                )
            }) {
                let r = self.call_value(f, Value::from_object(oh), &[])?;
                if !r.is_object() {
                    return Ok(r);
                }
            }
        }
        Ok(Value::from_string(
            self.arena.alloc_string_raw(false, b"[object Object]")?,
        ))
    }

    pub fn to_string_handle(&mut self, v: Value) -> Result<StringHandle, FixedError> {
        if let Some(sh) = v.as_string() {
            return Ok(sh);
        }
        if v.is_undefined() {
            return self.arena.alloc_string_raw(false, b"undefined");
        }
        if v.is_null() {
            return self.arena.alloc_string_raw(false, b"null");
        }
        if let Some(b) = v.as_bool() {
            return self
                .arena
                .alloc_string_raw(false, if b { b"true" } else { b"false" });
        }
        if let Some(n) = v.as_number() {
            let mut buf = [0u8; 64];
            let k = format_f64_into(n, &mut buf);
            return self.arena.alloc_string_raw(false, &buf[..k]);
        }
        if let Some(oh) = v.as_object() {
            if self.arena.obj_kind(oh) == FixedObjKind::PrimitiveWrapper {
                let prim = rd_val(self.arena.buf, self.arena.obj_off(oh) + OFF_VAL0);
                return self.to_string_handle(prim);
            }
            let pv = self.coerce_primitive_with_hint(oh, true)?;
            return self.to_string_handle(pv);
        }
        Ok(self.arena.empty_str)
    }

    pub fn to_prop_key(&mut self, v: Value) -> Result<AtomId, FixedError> {
        if let Some(n) = v.as_int32() {
            let mut buf = [0u8; 16];
            let k = format_f64_into(n as f64, &mut buf);
            return self.arena.intern_atom(false, &buf[..k]);
        }
        let sh = self.to_string_handle(v)?;
        self.arena.intern_string_handle(sh)
    }

    pub fn parse_atom_index(&self, atom: AtomId) -> Option<usize> {
        if self.arena.atom_is_utf16(atom) {
            return None;
        }
        let b = self.arena.atom_bytes(atom);
        if b.is_empty() {
            return None;
        }
        if b.len() == 1 {
            return if b[0].is_ascii_digit() {
                Some((b[0] - b'0') as usize)
            } else {
                None
            };
        }
        if !matches!(b[0], b'1'..=b'9') {
            return None;
        }
        let mut val = (b[0] - b'0') as usize;
        for &ch in &b[1..] {
            if !ch.is_ascii_digit() {
                return None;
            }
            val = val.checked_mul(10)?.checked_add((ch - b'0') as usize)?;
        }
        if val >= u32::MAX as usize {
            None
        } else {
            Some(val)
        }
    }

    pub fn strict_eq(&self, a: Value, b: Value) -> bool {
        if let (Some(sa), Some(sb)) = (a.as_string(), b.as_string()) {
            return self.arena.str_eq(sa, sb);
        }
        a.strict_eq(b)
    }

    pub fn abstract_eq(&mut self, a: Value, b: Value) -> Result<bool, FixedError> {
        if (a.is_number() && b.is_number())
            || (a.is_string() && b.is_string())
            || (a.is_bool() && b.is_bool())
            || (a.is_object() && b.is_object())
            || (a.is_null() && b.is_null())
            || (a.is_undefined() && b.is_undefined())
        {
            return Ok(self.strict_eq(a, b));
        }
        if (a.is_null() && b.is_undefined()) || (a.is_undefined() && b.is_null()) {
            return Ok(true);
        }
        if a.is_number() && b.is_string() {
            return Ok(a.as_number() == Some(self.to_number(b)));
        }
        if a.is_string() && b.is_number() {
            return Ok(self.to_number(a) == b.as_number().unwrap_or(f64::NAN));
        }
        if a.is_bool() {
            return self.abstract_eq(Value::from_int32(a.as_bool().unwrap_or(false) as i32), b);
        }
        if b.is_bool() {
            return self.abstract_eq(a, Value::from_int32(b.as_bool().unwrap_or(false) as i32));
        }
        if a.is_object() && (b.is_number() || b.is_string()) {
            let p = self.coerce_primitive_with_hint(a.as_object().unwrap(), false)?;
            return self.abstract_eq(p, b);
        }
        if b.is_object() && (a.is_number() || a.is_string()) {
            let p = self.coerce_primitive_with_hint(b.as_object().unwrap(), false)?;
            return self.abstract_eq(a, p);
        }
        Ok(false)
    }

    // --- Propiedades con prototipos y despacho ROM ---

    pub fn read_accessor(&mut self, acc_val: Value, receiver: Value) -> Result<Value, FixedError> {
        let Some(acc) = acc_val.as_object() else {
            return Ok(Value::UNDEFINED);
        };
        let getter = rd_val(self.arena.buf, self.arena.obj_off(acc) + OFF_VAL0);
        if getter.is_undefined() || getter.is_null() {
            Ok(Value::UNDEFINED)
        } else {
            self.call_value(getter, receiver, &[])
        }
    }

    pub fn get_prop_atom(&mut self, obj: ObjectHandle, atom: AtomId) -> Result<Value, FixedError> {
        self.get_prop_atom_with_recv(obj, atom, Value::from_object(obj))
    }

    fn get_prop_atom_with_recv(
        &mut self,
        obj: ObjectHandle,
        atom: AtomId,
        recv: Value,
    ) -> Result<Value, FixedError> {
        if self.arena.obj_kind(obj) == FixedObjKind::Array {
            if atom == well_known::LENGTH {
                return Ok(Value::from_int32(self.arena.array_len(obj) as i32));
            }
            if let Some(i) = self.parse_atom_index(atom)
                && self.arena.array_has(obj, i)
            {
                return Ok(self.arena.array_get(obj, i));
            }
        }
        if matches!(
            self.arena.obj_kind(obj),
            FixedObjKind::Function | FixedObjKind::NativeFn | FixedObjKind::HostFn
        ) && atom == well_known::LENGTH
            && self.arena.find_own_prop(obj, atom).is_none()
        {
            let arity = match self.arena.obj_kind(obj) {
                FixedObjKind::Function => {
                    rd_u32(self.arena.buf, self.arena.obj_off(obj) + OFF_KIND_E)
                }
                _ => rd_u32(self.arena.buf, self.arena.obj_off(obj) + OFF_KIND_B),
            };
            return Ok(Value::from_int32(arity as i32));
        }
        if matches!(
            self.arena.obj_kind(obj),
            FixedObjKind::Function | FixedObjKind::NativeFn | FixedObjKind::HostFn
        ) && atom == well_known::NAME
            && self.arena.find_own_prop(obj, atom).is_none()
        {
            let na = AtomId(rd_u32(self.arena.buf, self.arena.obj_off(obj) + OFF_KIND_C));
            if na.0 != NO_ATOM {
                return Ok(Value::from_string(self.arena.alloc_string_from_atom(na)?));
            }
            return Ok(Value::from_string(self.arena.empty_str));
        }

        if self.arena.obj_kind(obj) == FixedObjKind::Function
            && atom == well_known::PROTOTYPE
            && self.arena.find_own_prop(obj, atom).is_none()
        {
            if let Some(proto_obj) = self.ensure_fn_prototype(obj)? {
                return Ok(Value::from_object(proto_obj));
            }
            return Ok(Value::UNDEFINED);
        }
        let mut cur = Some(obj);
        let mut hops = 0usize;
        while let Some(h) = cur {
            if hops >= 64 {
                break;
            }
            hops += 1;
            if let Some((_, attrs, val)) = self.arena.find_own_prop(h, atom) {
                if attrs.is_accessor() {
                    return self.read_accessor(val, recv);
                }
                return Ok(val);
            }
            let rom_id = self.arena.obj_rom_id(h);
            if rom_id != NONE_U32 {
                if let Some(cv) = lookup_rom_const(rom_id, atom) {
                    return Ok(cv);
                }
                if rom_id == crate::fixed::builtins::ROM_GLOBAL_OBJ {
                    if let Some(gv) = lookup_rom_global_obj(self.arena, atom) {
                        return Ok(gv);
                    }
                    if let Some((hid, arity)) = self.lookup_host_global(atom) {
                        return self.materialize_host_fn(atom, hid, arity);
                    }
                }
                if let Some((nid, arity)) = lookup_rom_member(rom_id, atom) {
                    return materialize_native(self.arena, nid, arity, atom);
                }
            }
            cur = self.arena.obj_proto(h);
        }
        Ok(Value::UNDEFINED)
    }

    pub fn get_value_prop(&mut self, base: Value, atom: AtomId) -> Result<Value, FixedError> {
        if base.is_null() || base.is_undefined() {
            return Err(self.throw_error(
                JsErrorKind::TypeError,
                "Cannot read properties of null or undefined",
            ));
        }
        if let Some(oh) = base.as_object() {
            return self.get_prop_atom_with_recv(oh, atom, base);
        }
        if let Some(sh) = base.as_string() {
            if atom == well_known::LENGTH {
                return Ok(Value::from_int32(self.arena.str_len(sh) as i32));
            }
            if let Some(i) = self.parse_atom_index(atom)
                && let Some(u) = self.arena.str_code_unit(sh, i)
            {
                return if u <= 0xFF {
                    Ok(Value::from_string(
                        self.arena.alloc_string_raw(false, &[u as u8])?,
                    ))
                } else {
                    Ok(Value::from_string(
                        self.arena.alloc_string_raw(true, &u.to_le_bytes())?,
                    ))
                };
            }
            return self.get_prop_atom_with_recv(self.arena.string_proto, atom, base);
        }
        if base.is_number() {
            return self.get_prop_atom_with_recv(self.arena.number_proto, atom, base);
        }
        if base.is_bool() {
            return self.get_prop_atom_with_recv(self.arena.boolean_proto, atom, base);
        }
        Ok(Value::UNDEFINED)
    }

    pub fn set_prop_atom(
        &mut self,
        obj: ObjectHandle,
        atom: AtomId,
        val: Value,
    ) -> Result<(), FixedError> {
        if self.arena.obj_kind(obj) == FixedObjKind::Array {
            if atom == well_known::LENGTH {
                let n = self.to_number(val);
                let len = to_uint32(n);
                if (len as f64) != n {
                    return Err(self.throw_error(JsErrorKind::RangeError, "Invalid array length"));
                }
                let _ = self.arena.array_set_len(obj, len as usize)?;
                return Ok(());
            }
            if let Some(i) = self.parse_atom_index(atom) {
                return self.arena.array_set(obj, i, val);
            }
        }
        if let Some((_, attrs, cur_val)) = self.arena.find_own_prop(obj, atom)
            && attrs.is_accessor()
        {
            if let Some(acc) = cur_val.as_object() {
                let setter = rd_val(self.arena.buf, self.arena.obj_off(acc) + OFF_VAL1);
                if !setter.is_undefined() && !setter.is_null() {
                    let _ = self.call_value(setter, Value::from_object(obj), &[val])?;
                }
            }
            return Ok(());
        }
        let _ = self
            .arena
            .set_own_prop(obj, atom, val, PropertyAttrs::DATA_DEFAULT, false)?;
        Ok(())
    }

    fn has_prop(&self, obj: ObjectHandle, atom: AtomId) -> bool {
        let mut cur = Some(obj);
        let mut hops = 0;
        while let Some(h) = cur {
            if hops >= 64 {
                break;
            }
            hops += 1;
            if self.arena.obj_kind(h) == FixedObjKind::Array {
                if atom == well_known::LENGTH {
                    return true;
                }
                if let Some(i) = self.parse_atom_index(atom)
                    && self.arena.array_has(h, i)
                {
                    return true;
                }
            }
            if self.arena.find_own_prop(h, atom).is_some() {
                return true;
            }
            if self.arena.obj_kind(h) == FixedObjKind::Function
                && atom == well_known::PROTOTYPE
                && !self.is_arrow_fn(h)
            {
                return true;
            }
            let rom_id = self.arena.obj_rom_id(h);
            if rom_id != NONE_U32
                && (lookup_rom_member(rom_id, atom).is_some()
                    || lookup_rom_const(rom_id, atom).is_some()
                    || (rom_id == crate::fixed::builtins::ROM_GLOBAL_OBJ
                        && lookup_rom_global_obj(self.arena, atom).is_some()))
            {
                return true;
            }
            cur = self.arena.obj_proto(h);
        }
        false
    }

    pub(crate) fn is_arrow_fn(&self, obj: ObjectHandle) -> bool {
        if self.arena.obj_kind(obj) != FixedObjKind::Function {
            return false;
        }
        let off = self.arena.obj_off(obj);
        let mod_id = rd_u32(self.arena.buf, off + OFF_KIND_A) as usize;
        let fn_idx = rd_u32(self.arena.buf, off + OFF_KIND_B);
        self.sources
            .get(mod_id)
            .and_then(|s| s.func_desc(fn_idx))
            .is_some_and(|fd| (fd.flags & fn_flags::ARROW) != 0)
    }

    pub(crate) fn ensure_fn_prototype(
        &mut self,
        fn_obj: ObjectHandle,
    ) -> Result<Option<ObjectHandle>, FixedError> {
        if self.arena.obj_kind(fn_obj) != FixedObjKind::Function {
            return Ok(None);
        }
        if let Some((_, _, v)) = self.arena.find_own_prop(fn_obj, well_known::PROTOTYPE) {
            return Ok(v.as_object());
        }
        if self.is_arrow_fn(fn_obj) {
            return Ok(None);
        }
        let mark = self.arena.root_len;
        self.arena.push_root(Value::from_object(fn_obj))?;
        let res = (|| -> Result<ObjectHandle, FixedError> {
            let proto_obj = self
                .arena
                .alloc_object(Some(self.arena.object_proto), FixedObjKind::Ordinary)?;
            self.arena.push_root(Value::from_object(proto_obj))?;
            let _ = self.arena.set_own_prop(
                proto_obj,
                well_known::CONSTRUCTOR,
                Value::from_object(fn_obj),
                PropertyAttrs::NON_ENUM,
                true,
            )?;
            let _ = self.arena.set_own_prop(
                fn_obj,
                well_known::PROTOTYPE,
                Value::from_object(proto_obj),
                PropertyAttrs(PropertyAttrs::WRITABLE),
                true,
            )?;
            Ok(proto_obj)
        })();
        self.arena.truncate_roots(mark);
        res.map(Some)
    }

    fn is_instanceof(&self, lhs: Value, rhs: Value) -> bool {
        let Some(mut cur) = lhs.as_object() else {
            return false;
        };
        let Some(ctor) = rhs.as_object() else {
            return false;
        };
        let Some((_, _, proto_val)) = self.arena.find_own_prop(ctor, well_known::PROTOTYPE) else {
            return false;
        };
        let Some(target_proto) = proto_val.as_object() else {
            return false;
        };
        let mut hops = 0;
        while let Some(p) = self.arena.obj_proto(cur) {
            if p == target_proto {
                return true;
            }
            cur = p;
            hops += 1;
            if hops >= 64 {
                break;
            }
        }
        false
    }

    fn lookup_host_global(&self, atom: AtomId) -> Option<(u16, u8)> {
        for i in 0..self.arena.host_fn_count {
            let off = self.arena.host_fn_off(i);
            if self.arena.buf[off + 7] != 0 && rd_u32(self.arena.buf, off) == atom.0 {
                return Some((rd_u16(self.arena.buf, off + 4), self.arena.buf[off + 6]));
            }
        }
        None
    }

    fn materialize_host_fn(
        &mut self,
        atom: AtomId,
        host_id: u16,
        arity: u8,
    ) -> Result<Value, FixedError> {
        let h = self
            .arena
            .alloc_object(Some(self.arena.function_proto), FixedObjKind::HostFn)?;
        let off = self.arena.obj_off(h);
        wr_u32(self.arena.buf, off + OFF_KIND_A, host_id as u32);
        wr_u32(self.arena.buf, off + OFF_KIND_B, arity as u32);
        wr_u32(self.arena.buf, off + OFF_KIND_C, atom.0);
        Ok(Value::from_object(h))
    }

    // --- Invocación de funciones (reentrante desde builtins/host) ---

    pub fn call_value(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, FixedError> {
        self.call_or_construct(callee, this_val, args, false, Value::UNDEFINED)
    }

    fn call_or_construct(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
        is_construct: bool,
        new_target: Value,
    ) -> Result<Value, FixedError> {
        let Some(oh) = callee.as_object() else {
            return Err(self.throw_error(JsErrorKind::TypeError, "Value is not callable"));
        };
        let kind = self.arena.obj_kind(oh);
        match kind {
            FixedObjKind::NativeFn => {
                let off = self.arena.obj_off(oh);
                let nid = NativeFnId(rd_u32(self.arena.buf, off + OFF_KIND_A) as u16);
                let prev_nt = self.arena.native_new_target;
                self.arena.native_new_target = if is_construct {
                    new_target
                } else {
                    Value::UNDEFINED
                };
                let res = call_native(self, nid, this_val, args);
                self.arena.native_new_target = prev_nt;
                res
            }
            FixedObjKind::HostFn => {
                let hid = rd_u32(self.arena.buf, self.arena.obj_off(oh) + OFF_KIND_A) as u16;
                let mut view = FixedCallView { arena: self.arena };
                self.host.call(hid, &mut view, this_val, args)
            }
            FixedObjKind::BoundFunction => {
                let off = self.arena.obj_off(oh);
                let tgt = ObjectHandle(rd_u32(self.arena.buf, off + OFF_KIND_A));
                let bound_this = rd_val(self.arena.buf, off + OFF_VAL0);
                let bcnt = rd_u32(self.arena.buf, off + OFF_KIND_B) as usize;
                let rel = rd_u32(self.arena.buf, off + OFF_KIND_OFF);
                let mut merged = [Value::UNDEFINED; 24];
                let mut n = 0;
                if rel != NONE_U32 {
                    let base = self.arena.slab_payload_abs(rel);
                    for i in 0..bcnt.min(merged.len()) {
                        merged[n] = rd_val(self.arena.buf, base + i * 8);
                        n += 1;
                    }
                }
                for &a in args {
                    if n < merged.len() {
                        merged[n] = a;
                        n += 1;
                    }
                }
                self.call_or_construct(
                    Value::from_object(tgt),
                    if is_construct { this_val } else { bound_this },
                    &merged[..n],
                    is_construct,
                    new_target,
                )
            }
            FixedObjKind::Function => {
                let off = self.arena.obj_off(oh);
                let mod_id = rd_u32(self.arena.buf, off + OFF_KIND_A);
                let fn_idx = rd_u32(self.arena.buf, off + OFF_KIND_B);
                let m_off = self.arena.module_off(mod_id as usize);
                if self.arena.buf[m_off] == 0 {
                    return Err(FixedError::InvalidProgram);
                }
                let fd = self.sources[mod_id as usize]
                    .func_desc(fn_idx)
                    .ok_or(FixedError::InvalidBytecode)?;
                let stop_depth = self.arena.frame_len;
                if stop_depth >= self.arena.cfg.max_frames {
                    return Err(FixedError::StackOverflow);
                }
                let reg_base = if stop_depth == 0 {
                    0
                } else {
                    let pf = self.arena.frame_off(stop_depth - 1);
                    (rd_u32(self.arena.buf, pf + 12) + rd_u32(self.arena.buf, pf + 16)) as usize
                };
                let frame_size = fd.frame_size as usize;
                let extra_args = args.len().saturating_sub(fd.arity as usize);
                if reg_base + frame_size + extra_args > self.arena.cfg.max_regs {
                    return Err(FixedError::StackOverflow);
                }
                for i in 0..frame_size {
                    self.arena.set_reg(reg_base + i, Value::UNDEFINED);
                }
                for (i, &arg) in args.iter().take(fd.arity as usize).enumerate() {
                    self.arena.set_reg(reg_base + i, arg);
                }
                let is_derived = (fd.flags & fn_flags::DERIVED_CTOR) != 0;
                let mut cobj = NONE_U32;
                let eff_this = if is_construct {
                    if is_derived {
                        Value::HOLE
                    } else {
                        let proto = self
                            .ensure_fn_prototype(oh)?
                            .unwrap_or(self.arena.object_proto);
                        let inst = self
                            .arena
                            .alloc_object(Some(proto), FixedObjKind::Ordinary)?;
                        cobj = inst.0;
                        Value::from_object(inst)
                    }
                } else {
                    this_val
                };
                let f = self.arena.frame_off(stop_depth);
                wr_u32(self.arena.buf, f, mod_id);
                wr_u32(self.arena.buf, f + 4, fn_idx);
                wr_u32(self.arena.buf, f + 8, 0);
                wr_u32(self.arena.buf, f + 12, reg_base as u32);
                wr_u32(self.arena.buf, f + 16, frame_size as u32);
                wr_u32(self.arena.buf, f + 20, oh.0);
                wr_val(self.arena.buf, f + 24, eff_this);
                wr_val(
                    self.arena.buf,
                    f + 32,
                    if is_construct {
                        new_target
                    } else {
                        Value::UNDEFINED
                    },
                );
                wr_u32(self.arena.buf, f + 40, cobj);
                self.arena.buf[f + 44] =
                    FRAME_FLAG_STOP | if is_derived { FRAME_FLAG_DERIVED } else { 0 };
                wr_u16(self.arena.buf, f + 46, args.len() as u16);
                wr_val(self.arena.buf, f + 48, Value::UNDEFINED);
                wr_u32(self.arena.buf, f + 56, reg_base as u32);
                wr_u32(
                    self.arena.buf,
                    f + 60,
                    args.len().min(fd.arity as usize) as u32,
                );
                self.arena.frame_len = stop_depth + 1;
                let iter_mark = self.arena.iter_len;
                let r = self.dispatch_until(stop_depth);
                if r.is_err() {
                    self.arena.frame_len = stop_depth;
                    self.arena.iter_len = iter_mark;
                }
                r
            }
            _ => Err(self.throw_error(JsErrorKind::TypeError, "Value is not callable")),
        }
    }

    // --- Despacho principal T0 ---

    fn dispatch_until(&mut self, stop_depth: usize) -> Result<Value, FixedError> {
        loop {
            if (self.budget & 0xFF) == 0 && self.interrupt.is_interrupted() {
                return Err(FixedError::Interrupted);
            }
            if self.budget == 0 {
                return Err(FixedError::BudgetExceeded);
            }
            self.budget -= 1;

            let top = self.arena.frame_len - 1;
            let f = self.arena.frame_off(top);
            let mod_id = rd_u32(self.arena.buf, f);
            let fn_idx = rd_u32(self.arena.buf, f + 4);
            let mut pc = rd_u32(self.arena.buf, f + 8) as usize;
            let reg_base = rd_u32(self.arena.buf, f + 12) as usize;
            let frame_size = rd_u32(self.arena.buf, f + 16) as usize;
            let closure_raw = rd_u32(self.arena.buf, f + 20);
            let src = self.sources[mod_id as usize];
            let fd = src.func_desc(fn_idx).ok_or(FixedError::InvalidBytecode)?;
            let code = src.code_slice(&fd).ok_or(FixedError::InvalidBytecode)?;

            let first = read_u8(code, &mut pc)?;
            let (opcode, wide) = if first == op::WIDE {
                (read_u8(code, &mut pc)?, true)
            } else {
                (first, false)
            };

            let mut handled_unwind = false;
            match opcode {
                op::LD_UNDEF => self.arena.acc = Value::UNDEFINED,
                op::LD_NULL => self.arena.acc = Value::NULL,
                op::LD_TRUE => self.arena.acc = Value::TRUE,
                op::LD_FALSE => self.arena.acc = Value::FALSE,
                op::LD_UNINIT => self.arena.acc = Value::UNINITIALIZED,
                op::LD_HOLE => self.arena.acc = Value::HOLE,
                op::LD_THIS => {
                    let tv = rd_val(self.arena.buf, f + 24);
                    if tv.is_hole() {
                        wr_u32(self.arena.buf, f + 8, pc as u32);
                        let err = self.throw_error(
                            JsErrorKind::ReferenceError,
                            "Must call super before accessing 'this'",
                        );
                        let _ = err;
                        let thrown = self.arena.last_thrown;
                        handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                    } else {
                        self.arena.acc = tv;
                    }
                }
                op::LD_NEW_TARGET => self.arena.acc = rd_val(self.arena.buf, f + 32),
                op::LD_ARGS => {
                    let arr = self
                        .arena
                        .alloc_object(Some(self.arena.array_proto), FixedObjKind::Array)?;
                    let abase = rd_u32(self.arena.buf, f + 56) as usize;
                    let acnt = rd_u32(self.arena.buf, f + 60) as usize;
                    for i in 0..acnt {
                        let v = self.arena.get_reg(abase + i);
                        self.arena.array_push(arr, v)?;
                    }
                    self.arena.acc = Value::from_object(arr);
                }
                op::LDI8 => {
                    self.arena.acc = Value::from_int32(read_u8(code, &mut pc)? as i8 as i32);
                }
                op::LDK => {
                    let k = read_u32_w(code, &mut pc, wide)? as usize;
                    let c = src.constant(k).ok_or(FixedError::InvalidBytecode)?;
                    self.arena.acc = match c {
                        Constant::Undefined => Value::UNDEFINED,
                        Constant::Null => Value::NULL,
                        Constant::Bool(b) => Value::from_bool(b),
                        Constant::Int32(n) => Value::from_int32(n),
                        Constant::Float64(bits) => Value::from_f64(f64::from_bits(bits)),
                        Constant::String(_) => Value::from_string(self.mod_str_const(mod_id, k)?),
                        _ => {
                            return Err(FixedError::Verify(
                                negu_bytecode::VerifyError::RequiresModernRuntime,
                            ));
                        }
                    };
                }
                op::LDA => {
                    let r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    self.arena.acc = self.arena.get_reg(r);
                }
                op::STA => {
                    let r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    self.arena.set_reg(r, self.arena.acc);
                }
                op::MOV => {
                    let dst = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let src_r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let v = self.arena.get_reg(src_r);
                    self.arena.set_reg(dst, v);
                }
                op::CHECK_TDZ => {
                    let r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    if self.arena.get_reg(r).is_uninitialized() {
                        wr_u32(self.arena.buf, f + 8, pc as u32);
                        let _ = self.throw_error(
                            JsErrorKind::ReferenceError,
                            "Cannot access variable before initialization",
                        );
                        let thrown = self.arena.last_thrown;
                        handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                    }
                }
                op::DECL_GLOBAL => {
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    if self
                        .arena
                        .find_own_prop(self.arena.global_obj, atom)
                        .is_none()
                    {
                        let _ = self.arena.set_own_prop(
                            self.arena.global_obj,
                            atom,
                            Value::UNDEFINED,
                            PropertyAttrs::DATA_DEFAULT,
                            true,
                        )?;
                    }
                }
                op::LOAD_GLOBAL => {
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    if self
                        .arena
                        .find_own_prop(self.arena.global_obj, atom)
                        .is_some()
                        || lookup_rom_global_obj(self.arena, atom).is_some()
                        || lookup_rom_const(crate::fixed::builtins::ROM_GLOBAL_OBJ, atom).is_some()
                        || lookup_rom_member(crate::fixed::builtins::ROM_GLOBAL_OBJ, atom).is_some()
                        || self.lookup_host_global(atom).is_some()
                    {
                        self.arena.acc = self.get_prop_atom(self.arena.global_obj, atom)?;
                    } else {
                        wr_u32(self.arena.buf, f + 8, pc as u32);
                        let _ = self
                            .throw_error(JsErrorKind::ReferenceError, "Variable is not defined");
                        let thrown = self.arena.last_thrown;
                        handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                    }
                }
                op::TYPEOF_GLOBAL => {
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    let v = if self
                        .arena
                        .find_own_prop(self.arena.global_obj, atom)
                        .is_some()
                        || lookup_rom_global_obj(self.arena, atom).is_some()
                        || lookup_rom_const(crate::fixed::builtins::ROM_GLOBAL_OBJ, atom).is_some()
                        || lookup_rom_member(crate::fixed::builtins::ROM_GLOBAL_OBJ, atom).is_some()
                    {
                        self.get_prop_atom(self.arena.global_obj, atom)?
                    } else if self.lookup_host_global(atom).is_some() {
                        Value::from_object(self.arena.function_ctor)
                    } else {
                        Value::UNDEFINED
                    };
                    self.arena.acc = self.typeof_val(v)?;
                }
                op::STORE_GLOBAL => {
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    let val = self.arena.acc;
                    let _ = self.arena.set_own_prop(
                        self.arena.global_obj,
                        atom,
                        val,
                        PropertyAttrs::DATA_DEFAULT,
                        false,
                    )?;
                }
                op::ADD => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = self.op_add(lhs, rhs)?;
                }
                op::ADD_I8 => {
                    let imm = Value::from_int32(read_u8(code, &mut pc)? as i8 as i32);
                    let lhs = self.arena.acc;
                    self.arena.acc = self.op_add(lhs, imm)?;
                }
                op::SUB | op::MUL | op::DIV | op::REM | op::POW => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = self.op_arith(opcode, lhs, rhs);
                }
                op::SUB_I8 | op::MUL_I8 | op::REM_I8 => {
                    let rhs = Value::from_int32(read_u8(code, &mut pc)? as i8 as i32);
                    let lhs = self.arena.acc;
                    let base_op = match opcode {
                        op::SUB_I8 => op::SUB,
                        op::MUL_I8 => op::MUL,
                        _ => op::REM,
                    };
                    self.arena.acc = self.op_arith(base_op, lhs, rhs);
                }
                op::INC | op::DEC => {
                    let r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let n = self.to_number(self.arena.acc);
                    self.arena.set_reg(r, Value::from_f64(n));
                    let next = if opcode == op::INC { n + 1.0 } else { n - 1.0 };
                    self.arena.acc = if next.is_finite()
                        && negu_builtins::math::trunc(next) == next
                        && (i32::MIN as f64..=i32::MAX as f64).contains(&next)
                        && !(next == 0.0 && next.is_sign_negative())
                    {
                        Value::from_int32(next as i32)
                    } else {
                        Value::from_f64(next)
                    };
                }
                op::NEG => {
                    let v = self.arena.acc;
                    self.arena.acc =
                        num_ops::neg(v).unwrap_or_else(|| Value::from_f64(-self.to_number(v)));
                }
                op::POS => {
                    let v = self.arena.acc;
                    let n = self.to_number(v);
                    self.arena.acc = Value::from_f64(n);
                }
                op::BIT_AND | op::BIT_OR | op::BIT_XOR | op::SHL | op::SHR | op::USHR => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let ln = self.to_number(lhs);
                    let rn = self.to_number(rhs);
                    self.arena.acc = match opcode {
                        op::BIT_AND => Value::from_int32(to_int32(ln) & to_int32(rn)),
                        op::BIT_OR => Value::from_int32(to_int32(ln) | to_int32(rn)),
                        op::BIT_XOR => Value::from_int32(to_int32(ln) ^ to_int32(rn)),
                        op::SHL => Value::from_int32(to_int32(ln).wrapping_shl(to_uint32(rn) & 31)),
                        op::SHR => Value::from_int32(to_int32(ln).wrapping_shr(to_uint32(rn) & 31)),
                        _ => {
                            let u = to_uint32(ln).wrapping_shr(to_uint32(rn) & 31);
                            if let Ok(i) = i32::try_from(u) {
                                Value::from_int32(i)
                            } else {
                                Value::from_f64(u as f64)
                            }
                        }
                    };
                }
                op::BIT_NOT => {
                    let v = self.arena.acc;
                    self.arena.acc = Value::from_int32(!to_int32(self.to_number(v)));
                }
                op::LOG_NOT => self.arena.acc = Value::from_bool(!self.to_bool(self.arena.acc)),
                op::TYPEOF => self.arena.acc = self.typeof_val(self.arena.acc)?,
                op::STRICT_EQ => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = Value::from_bool(self.strict_eq(lhs, rhs));
                }
                op::STRICT_NE => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = Value::from_bool(!self.strict_eq(lhs, rhs));
                }
                op::EQ => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = Value::from_bool(self.abstract_eq(lhs, rhs)?);
                }
                op::NE => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = Value::from_bool(!self.abstract_eq(lhs, rhs)?);
                }
                op::LT | op::LE | op::GT | op::GE => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = Value::from_bool(self.op_rel(opcode, lhs, rhs));
                }
                op::LT_JMP_FALSE | op::LE_JMP_FALSE | op::GT_JMP_FALSE | op::GE_JMP_FALSE => {
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let target = read_u32_raw(code, &mut pc)? as usize;
                    let base = match opcode {
                        op::LT_JMP_FALSE => op::LT,
                        op::LE_JMP_FALSE => op::LE,
                        op::GT_JMP_FALSE => op::GT,
                        _ => op::GE,
                    };
                    let rhs = self.arena.acc;
                    let cond = self.op_rel(base, lhs, rhs);
                    self.arena.acc = Value::from_bool(cond);
                    if !cond {
                        pc = target;
                    }
                }
                op::IN => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let Some(oh) = rhs.as_object() else {
                        wr_u32(self.arena.buf, f + 8, pc as u32);
                        let _ = self.throw_error(
                            JsErrorKind::TypeError,
                            "Cannot use 'in' operator on non-object",
                        );
                        let thrown = self.arena.last_thrown;
                        handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                        if handled_unwind {
                            continue;
                        }
                        return Err(FixedError::TypeError);
                    };
                    let key = self.to_prop_key(lhs)?;
                    self.arena.acc = Value::from_bool(self.has_prop(oh, key));
                }
                op::INSTANCEOF => {
                    let rhs = self.arena.acc;
                    let lhs = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    self.arena.acc = Value::from_bool(self.is_instanceof(lhs, rhs));
                }
                op::JMP => pc = read_u32_raw(code, &mut pc)? as usize,
                op::JMP_FALSE => {
                    let t = read_u32_raw(code, &mut pc)? as usize;
                    if !self.to_bool(self.arena.acc) {
                        pc = t;
                    }
                }
                op::JMP_TRUE => {
                    let t = read_u32_raw(code, &mut pc)? as usize;
                    if self.to_bool(self.arena.acc) {
                        pc = t;
                    }
                }
                op::JMP_NULLISH => {
                    let t = read_u32_raw(code, &mut pc)? as usize;
                    if !self.arena.acc.is_null() && !self.arena.acc.is_undefined() {
                        pc = t;
                    }
                }
                op::ENTER_FINALLY => {
                    pc = read_u32_raw(code, &mut pc)? as usize;
                }
                op::END_FINALLY => {
                    let fl = self.arena.buf[f + 44];
                    if (fl & FRAME_FLAG_PEND_THROW) != 0 {
                        let thrown = rd_val(self.arena.buf, f + 48);
                        self.arena.buf[f + 44] &= !FRAME_FLAG_PEND_THROW;
                        wr_u32(self.arena.buf, f + 8, pc as u32);
                        handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                    }
                }
                op::THROW => {
                    let thrown = self.arena.acc;
                    wr_u32(self.arena.buf, f + 8, pc as u32);
                    handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                }
                op::RET => {
                    let mut ret = self.arena.acc;
                    let cobj = rd_u32(self.arena.buf, f + 40);
                    if cobj != NONE_U32 && !ret.is_object() {
                        ret = Value::from_object(ObjectHandle(cobj));
                    }
                    let is_stop = (self.arena.buf[f + 44] & FRAME_FLAG_STOP) != 0;
                    self.arena.frame_len -= 1;
                    self.arena.acc = ret;
                    if is_stop && self.arena.frame_len == stop_depth {
                        return Ok(ret);
                    }
                    if (self.arena.buf[f + 44] & FRAME_FLAG_SUPER_PENDING) != 0
                        && self.arena.frame_len > stop_depth
                    {
                        let pf = self.arena.frame_off(self.arena.frame_len - 1);
                        self.arena.buf[pf + 44] &= !FRAME_FLAG_SUPER_PENDING;
                        if ret.is_object() {
                            wr_val(self.arena.buf, pf + 24, ret);
                            wr_u32(self.arena.buf, pf + 40, ret.as_object().unwrap().0);
                        }
                    }
                    continue;
                }
                op::NEW_OBJ => {
                    let h = self
                        .arena
                        .alloc_object(Some(self.arena.object_proto), FixedObjKind::Ordinary)?;
                    self.arena.acc = Value::from_object(h);
                }
                op::NEW_ARRAY => {
                    let h = self
                        .arena
                        .alloc_object(Some(self.arena.array_proto), FixedObjKind::Array)?;
                    self.arena.acc = Value::from_object(h);
                }
                op::GET_PROP => {
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    let base = self.arena.acc;
                    match self.get_value_prop(base, atom) {
                        Ok(v) => self.arena.acc = v,
                        Err(FixedError::UncaughtException { .. }) => {
                            wr_u32(self.arena.buf, f + 8, pc as u32);
                            let thrown = self.arena.last_thrown;
                            handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                        }
                        Err(e) => return Err(e),
                    }
                }
                op::SET_PROP => {
                    let obj_v = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    let val = self.arena.acc;
                    let Some(oh) = obj_v.as_object() else {
                        wr_u32(self.arena.buf, f + 8, pc as u32);
                        let _ = self.throw_error(
                            JsErrorKind::TypeError,
                            "Cannot set property on non-object",
                        );
                        let thrown = self.arena.last_thrown;
                        handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                        if handled_unwind {
                            continue;
                        }
                        return Err(FixedError::TypeError);
                    };
                    if let Err(e) = self.set_prop_atom(oh, atom, val) {
                        if matches!(e, FixedError::UncaughtException { .. }) {
                            wr_u32(self.arena.buf, f + 8, pc as u32);
                            let thrown = self.arena.last_thrown;
                            handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                        } else {
                            return Err(e);
                        }
                    }
                }
                op::GET_ELEM => {
                    let key_v = self.arena.acc;
                    let obj_v = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    if let Some(oh) = obj_v.as_object()
                        && self.arena.obj_kind(oh) == FixedObjKind::Array
                        && let Some(idx) = key_v.as_int32()
                        && idx >= 0
                    {
                        self.arena.acc = self.arena.array_get(oh, idx as usize);
                    } else {
                        let key = self.to_prop_key(key_v)?;
                        self.arena.acc = self.get_value_prop(obj_v, key)?;
                    }
                }
                op::SET_ELEM => {
                    let obj_v = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let key_v = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let val = self.arena.acc;
                    let Some(oh) = obj_v.as_object() else {
                        return Err(FixedError::TypeError);
                    };
                    if self.arena.obj_kind(oh) == FixedObjKind::Array
                        && let Some(idx) = key_v.as_int32()
                        && idx >= 0
                    {
                        self.arena.array_set(oh, idx as usize, val)?;
                    } else {
                        let key = self.to_prop_key(key_v)?;
                        self.set_prop_atom(oh, key, val)?;
                    }
                }
                op::DEL_PROP => {
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    let ok = if let Some(oh) = self.arena.acc.as_object() {
                        self.arena.delete_own_prop(oh, atom)
                    } else {
                        true
                    };
                    self.arena.acc = Value::from_bool(ok);
                }
                op::DEL_ELEM => {
                    let obj_v = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let key_v = self.arena.acc;
                    let ok = if let Some(oh) = obj_v.as_object() {
                        if self.arena.obj_kind(oh) == FixedObjKind::Array
                            && let Some(idx) = key_v.as_int32()
                            && idx >= 0
                        {
                            self.arena.array_set(oh, idx as usize, Value::HOLE)?;
                            true
                        } else {
                            let ka = self.to_prop_key(key_v)?;
                            self.arena.delete_own_prop(oh, ka)
                        }
                    } else {
                        true
                    };
                    self.arena.acc = Value::from_bool(ok);
                }
                op::ARRAY_PUSH => {
                    let r_arr = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    if let Some(arr) = self.arena.get_reg(r_arr).as_object() {
                        let v = self.arena.acc;
                        self.arena.array_push(arr, v)?;
                    }
                }
                op::ARRAY_SPREAD => {
                    let r_arr = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let src_v = self.arena.acc;
                    if let Some(arr) = self.arena.get_reg(r_arr).as_object()
                        && let Some(src) = src_v.as_object()
                        && self.arena.obj_kind(src) == FixedObjKind::Array
                    {
                        let n = self.arena.array_len(src);
                        for i in 0..n {
                            let v = self.arena.array_get(src, i);
                            self.arena.array_push(arr, v)?;
                        }
                    }
                }
                op::OBJ_SPREAD => {
                    let r_obj = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let src_v = self.arena.acc;
                    if let Some(dst) = self.arena.get_reg(r_obj).as_object()
                        && let Some(src) = src_v.as_object()
                    {
                        let n = self.arena.own_prop_count(src);
                        for i in 0..n {
                            if let Some((a, attrs, v)) = self.arena.own_prop_at(src, i)
                                && attrs.is_enumerable()
                            {
                                let _ = self.arena.set_own_prop(
                                    dst,
                                    a,
                                    v,
                                    PropertyAttrs::DATA_DEFAULT,
                                    true,
                                )?;
                            }
                        }
                    }
                }
                op::COPY_DATA_PROPS => {
                    let dst_v = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    let excl_v = self
                        .arena
                        .get_reg(reg_base + read_u16_w(code, &mut pc, wide)? as usize);
                    if let (Some(dst), Some(src)) = (dst_v.as_object(), self.arena.acc.as_object())
                    {
                        let excl = excl_v.as_object();
                        let n = self.arena.own_prop_count(src);
                        for i in 0..n {
                            if let Some((a, attrs, v)) = self.arena.own_prop_at(src, i)
                                && attrs.is_enumerable()
                            {
                                let skip = excl.is_some_and(|ex| {
                                    let el = self.arena.array_len(ex);
                                    (0..el).any(|j| {
                                        self.arena.array_get(ex, j).as_string().is_some_and(|s| {
                                            self.arena.intern_string_handle(s).ok() == Some(a)
                                        })
                                    })
                                });
                                if !skip {
                                    let _ = self.arena.set_own_prop(
                                        dst,
                                        a,
                                        v,
                                        PropertyAttrs::DATA_DEFAULT,
                                        true,
                                    )?;
                                }
                            }
                        }
                    }
                }
                op::CHECK_OBJ_COERCIBLE => {
                    if self.arena.acc.is_null() || self.arena.acc.is_undefined() {
                        wr_u32(self.arena.buf, f + 8, pc as u32);
                        let _ = self.throw_error(
                            JsErrorKind::TypeError,
                            "Cannot destructure null or undefined",
                        );
                        let thrown = self.arena.last_thrown;
                        handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                    }
                }
                op::TO_PROP_KEY => {
                    let v = self.arena.acc;
                    let a = self.to_prop_key(v)?;
                    self.arena.acc = Value::from_string(self.arena.alloc_string_from_atom(a)?);
                }
                op::SET_PROTO => {
                    let r_obj = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    if let Some(oh) = self.arena.get_reg(r_obj).as_object() {
                        if self.arena.acc.is_null() {
                            self.arena.set_obj_proto(oh, None);
                        } else if let Some(p) = self.arena.acc.as_object() {
                            self.arena.set_obj_proto(oh, Some(p));
                        }
                    }
                }
                op::DEF_METHOD => {
                    let r_obj = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let a_idx = read_u32_w(code, &mut pc, wide)? as usize;
                    let flags = read_u8(code, &mut pc)?;
                    let atom = self.mod_atom(mod_id, a_idx)?;
                    if let Some(oh) = self.arena.get_reg(r_obj).as_object() {
                        let val = self.arena.acc;
                        if flags == 1 || flags == 2 || flags == 4 || flags == 5 {
                            let is_private_acc = flags == 4 || flags == 5;
                            let is_getter = flags == 1 || flags == 4;
                            let existing =
                                self.arena.find_own_prop(oh, atom).and_then(|(_, a, v)| {
                                    if a.is_accessor() { v.as_object() } else { None }
                                });
                            let acc = if let Some(e) = existing {
                                e
                            } else {
                                self.arena.alloc_object(None, FixedObjKind::Accessor)?
                            };
                            let aoff = self.arena.obj_off(acc);
                            if is_getter {
                                wr_val(self.arena.buf, aoff + OFF_VAL0, val);
                            } else {
                                wr_val(self.arena.buf, aoff + OFF_VAL1, val);
                            }
                            let attr_bits = if is_private_acc {
                                PropertyAttrs::ACCESSOR | PropertyAttrs::CONFIGURABLE
                            } else {
                                PropertyAttrs::ACCESSOR
                                    | PropertyAttrs::ENUMERABLE
                                    | PropertyAttrs::CONFIGURABLE
                            };
                            let _ = self.arena.set_own_prop(
                                oh,
                                atom,
                                Value::from_object(acc),
                                PropertyAttrs(attr_bits),
                                true,
                            )?;
                        } else if flags == 6 {
                            let _ = self.arena.set_own_prop(
                                oh,
                                atom,
                                val,
                                PropertyAttrs::NON_ENUM,
                                true,
                            )?;
                        } else {
                            let _ = self.arena.set_own_prop(
                                oh,
                                atom,
                                val,
                                PropertyAttrs::DATA_DEFAULT,
                                true,
                            )?;
                        }
                    }
                }
                op::FOR_IN_INIT => {
                    let r_it = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    if self.arena.iter_len >= self.arena.cfg.max_iters {
                        return Err(FixedError::StackOverflow);
                    }
                    let keys_arr = self
                        .arena
                        .alloc_object(Some(self.arena.array_proto), FixedObjKind::Array)?;
                    if let Some(mut cur) = self.arena.acc.as_object() {
                        let mut hops = 0;
                        loop {
                            let n = self.arena.own_prop_count(cur);
                            for i in 0..n {
                                if let Some((a, attrs, _)) = self.arena.own_prop_at(cur, i)
                                    && attrs.is_enumerable()
                                {
                                    let ks = self.arena.alloc_string_from_atom(a)?;
                                    self.arena.array_push(keys_arr, Value::from_string(ks))?;
                                }
                            }
                            if let Some(p) = self.arena.obj_proto(cur)
                                && hops < 32
                            {
                                cur = p;
                                hops += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    let idx = self.arena.iter_len;
                    let ioff = self.arena.iter_off(idx);
                    self.arena.buf[ioff] = ITER_KEYS;
                    wr_u32(self.arena.buf, ioff + 4, keys_arr.0);
                    wr_u32(self.arena.buf, ioff + 8, 0);
                    wr_u32(self.arena.buf, ioff + 12, 0);
                    wr_val(self.arena.buf, ioff + 16, Value::UNDEFINED);
                    self.arena.iter_len += 1;
                    self.arena.set_reg(r_it, Value::from_int32(idx as i32));
                }
                op::FOR_IN_NEXT => {
                    let r_it = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let r_val = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let slot = self.arena.get_reg(r_it).as_int32().unwrap_or(0) as usize;
                    let ioff = self.arena.iter_off(slot);
                    let arr = ObjectHandle(rd_u32(self.arena.buf, ioff + 4));
                    let cur = rd_u32(self.arena.buf, ioff + 8) as usize;
                    if cur < self.arena.array_len(arr) {
                        let v = self.arena.array_get(arr, cur);
                        wr_u32(self.arena.buf, ioff + 8, (cur + 1) as u32);
                        self.arena.set_reg(r_val, v);
                        self.arena.acc = Value::TRUE;
                    } else {
                        if slot + 1 == self.arena.iter_len {
                            self.arena.iter_len -= 1;
                        }
                        self.arena.acc = Value::FALSE;
                    }
                }
                op::FOR_OF_INIT => {
                    let r_it = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    if self.arena.iter_len >= self.arena.cfg.max_iters {
                        return Err(FixedError::StackOverflow);
                    }
                    let src_v = self.arena.acc;
                    let idx = self.arena.iter_len;
                    let ioff = self.arena.iter_off(idx);
                    if let Some(oh) = src_v.as_object()
                        && self.arena.obj_kind(oh) == FixedObjKind::Array
                    {
                        self.arena.buf[ioff] = ITER_ARRAY;
                        wr_u32(self.arena.buf, ioff + 4, oh.0);
                    } else if let Some(sh) = src_v.as_string() {
                        self.arena.buf[ioff] = ITER_STRING;
                        wr_u32(self.arena.buf, ioff + 4, sh.0);
                    } else {
                        let next_fn = if let Some(oh) = src_v.as_object() {
                            self.get_prop_atom(oh, lookup_rom_str("next").unwrap_or(AtomId(0)))?
                        } else {
                            Value::UNDEFINED
                        };
                        self.arena.buf[ioff] = ITER_CUSTOM;
                        wr_u32(
                            self.arena.buf,
                            ioff + 4,
                            src_v.as_object().map_or(NONE_U32, |h| h.0),
                        );
                        wr_val(self.arena.buf, ioff + 16, next_fn);
                    }
                    wr_u32(self.arena.buf, ioff + 8, 0);
                    wr_u32(self.arena.buf, ioff + 12, 0);
                    self.arena.iter_len += 1;
                    self.arena.set_reg(r_it, Value::from_int32(idx as i32));
                }
                op::FOR_OF_NEXT => {
                    let r_it = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let r_val = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let slot = self.arena.get_reg(r_it).as_int32().unwrap_or(0) as usize;
                    let ioff = self.arena.iter_off(slot);
                    let kind = self.arena.buf[ioff];
                    let cur = rd_u32(self.arena.buf, ioff + 8) as usize;
                    let mut done = true;
                    match kind {
                        ITER_ARRAY => {
                            let arr = ObjectHandle(rd_u32(self.arena.buf, ioff + 4));
                            if cur < self.arena.array_len(arr) {
                                let v = self.arena.array_get(arr, cur);
                                wr_u32(self.arena.buf, ioff + 8, (cur + 1) as u32);
                                self.arena.set_reg(r_val, v);
                                done = false;
                            }
                        }
                        ITER_STRING => {
                            let sh = StringHandle(rd_u32(self.arena.buf, ioff + 4));
                            let len = self.arena.str_len(sh);
                            if cur < len {
                                let u = self.arena.str_code_unit(sh, cur).unwrap_or(0);
                                let (ch, next_i) = if (0xD800..=0xDBFF).contains(&u)
                                    && cur + 1 < len
                                    && let Some(u2) = self.arena.str_code_unit(sh, cur + 1)
                                    && (0xDC00..=0xDFFF).contains(&u2)
                                {
                                    let mut b = [0u8; 4];
                                    b[0..2].copy_from_slice(&u.to_le_bytes());
                                    b[2..4].copy_from_slice(&u2.to_le_bytes());
                                    (self.arena.alloc_string_raw(true, &b)?, cur + 2)
                                } else if u <= 0xFF {
                                    (self.arena.alloc_string_raw(false, &[u as u8])?, cur + 1)
                                } else {
                                    (
                                        self.arena.alloc_string_raw(true, &u.to_le_bytes())?,
                                        cur + 1,
                                    )
                                };
                                wr_u32(self.arena.buf, ioff + 8, next_i as u32);
                                self.arena.set_reg(r_val, Value::from_string(ch));
                                done = false;
                            }
                        }
                        _ => {
                            let obj = ObjectHandle(rd_u32(self.arena.buf, ioff + 4));
                            let next_fn = rd_val(self.arena.buf, ioff + 16);
                            let res = self.call_value(next_fn, Value::from_object(obj), &[])?;
                            if let Some(ro) = res.as_object() {
                                let d = self.get_prop_atom(
                                    ro,
                                    lookup_rom_str("done").unwrap_or(AtomId(0)),
                                )?;
                                if !self.to_bool(d) {
                                    let v = self.get_prop_atom(ro, well_known::VALUE)?;
                                    self.arena.set_reg(r_val, v);
                                    done = false;
                                }
                            }
                        }
                    }
                    if done && slot + 1 == self.arena.iter_len {
                        self.arena.iter_len -= 1;
                    }
                    self.arena.acc = Value::from_bool(!done);
                }
                op::FOR_OF_CLOSE => {
                    let _ = read_u16_w(code, &mut pc, wide)?;
                    if self.arena.iter_len > 0 {
                        self.arena.iter_len -= 1;
                    }
                }
                op::MAKE_CELL => {
                    let r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let init_v = self.arena.acc;
                    let cell = self.arena.alloc_object(None, FixedObjKind::Upvalue)?;
                    wr_val(self.arena.buf, self.arena.obj_off(cell) + OFF_VAL0, init_v);
                    self.arena.set_reg(r, Value::from_object(cell));
                }
                op::LOAD_CELL => {
                    let r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    if let Some(cell) = self.arena.get_reg(r).as_object() {
                        self.arena.acc =
                            rd_val(self.arena.buf, self.arena.obj_off(cell) + OFF_VAL0);
                    }
                }
                op::STORE_CELL => {
                    let r = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    if let Some(cell) = self.arena.get_reg(r).as_object() {
                        wr_val(
                            self.arena.buf,
                            self.arena.obj_off(cell) + OFF_VAL0,
                            self.arena.acc,
                        );
                    }
                }
                op::LOAD_UPVAL => {
                    let u_idx = read_u16_w(code, &mut pc, wide)? as usize;
                    if closure_raw != NONE_U32 {
                        let cl = ObjectHandle(closure_raw);
                        let rel = rd_u32(self.arena.buf, self.arena.obj_off(cl) + OFF_KIND_OFF);
                        let v =
                            rd_val(self.arena.buf, self.arena.slab_payload_abs(rel) + u_idx * 8);
                        if let Some(cell) = v.as_object()
                            && self.arena.obj_kind(cell) == FixedObjKind::Upvalue
                        {
                            self.arena.acc =
                                rd_val(self.arena.buf, self.arena.obj_off(cell) + OFF_VAL0);
                        } else {
                            self.arena.acc = v;
                        }
                    }
                }
                op::STORE_UPVAL => {
                    let u_idx = read_u16_w(code, &mut pc, wide)? as usize;
                    if closure_raw != NONE_U32 {
                        let cl = ObjectHandle(closure_raw);
                        let rel = rd_u32(self.arena.buf, self.arena.obj_off(cl) + OFF_KIND_OFF);
                        let slot_abs = self.arena.slab_payload_abs(rel) + u_idx * 8;
                        let v = rd_val(self.arena.buf, slot_abs);
                        if let Some(cell) = v.as_object()
                            && self.arena.obj_kind(cell) == FixedObjKind::Upvalue
                        {
                            wr_val(
                                self.arena.buf,
                                self.arena.obj_off(cell) + OFF_VAL0,
                                self.arena.acc,
                            );
                        } else {
                            wr_val(self.arena.buf, slot_abs, self.arena.acc);
                        }
                    }
                }
                op::MAKE_CLOSURE => {
                    let child_fn_idx = read_u32_w(code, &mut pc, wide)?;
                    let cfd = src
                        .func_desc(child_fn_idx)
                        .ok_or(FixedError::InvalidBytecode)?;
                    let name_atom = if cfd.name_atom == NO_ATOM {
                        NO_ATOM
                    } else {
                        self.mod_atom(mod_id, cfd.name_atom as usize)?.0
                    };
                    let fn_obj = self
                        .arena
                        .alloc_object(Some(self.arena.function_proto), FixedObjKind::Function)?;
                    let ucnt = cfd.upvalue_count as usize;
                    let mark = self.arena.root_len;
                    self.arena.push_root(Value::from_object(fn_obj))?;
                    let u_rel = if ucnt > 0 {
                        let r = self.arena.alloc_slab_block(
                            OWNER_OBJ_UPVALS,
                            fn_obj.0,
                            ucnt * 8,
                            true,
                        )?;
                        let dst = self.arena.slab_payload_abs(r);
                        let p_upval_rel = if closure_raw != NONE_U32 {
                            rd_u32(
                                self.arena.buf,
                                self.arena.obj_off(ObjectHandle(closure_raw)) + OFF_KIND_OFF,
                            )
                        } else {
                            NONE_U32
                        };
                        for i in 0..ucnt {
                            let ud = src
                                .upvalue_desc(cfd.upval_offset as usize + i)
                                .ok_or(FixedError::InvalidBytecode)?;
                            let val = if ud.is_local {
                                self.arena.get_reg(reg_base + ud.index as usize)
                            } else if p_upval_rel != NONE_U32 {
                                rd_val(
                                    self.arena.buf,
                                    self.arena.slab_payload_abs(p_upval_rel)
                                        + ud.index as usize * 8,
                                )
                            } else {
                                Value::UNDEFINED
                            };
                            wr_val(self.arena.buf, dst + i * 8, val);
                        }
                        r
                    } else {
                        NONE_U32
                    };
                    let off = self.arena.obj_off(fn_obj);
                    wr_u32(self.arena.buf, off + OFF_KIND_OFF, u_rel);
                    wr_u32(self.arena.buf, off + OFF_KIND_A, mod_id);
                    wr_u32(self.arena.buf, off + OFF_KIND_B, child_fn_idx);
                    wr_u32(self.arena.buf, off + OFF_KIND_C, name_atom);
                    wr_u32(self.arena.buf, off + OFF_KIND_D, cfd.upvalue_count as u32);
                    wr_u32(self.arena.buf, off + OFF_KIND_E, cfd.arity as u32);
                    self.arena.truncate_roots(mark);
                    self.arena.acc = Value::from_object(fn_obj);
                }
                op::CALL | op::CONSTRUCT => {
                    let is_construct = opcode == op::CONSTRUCT;
                    let base = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let argc = read_u16_w(code, &mut pc, wide)? as usize;
                    let callee = self.arena.acc;
                    let mut args = [Value::UNDEFINED; 16];
                    let n = argc.min(args.len());
                    for (i, slot) in args.iter_mut().take(n).enumerate() {
                        *slot = self.arena.get_reg(base + i);
                    }
                    wr_u32(self.arena.buf, f + 8, pc as u32);
                    let _ = frame_size;
                    match self.call_or_construct(
                        callee,
                        Value::UNDEFINED,
                        &args[..n],
                        is_construct,
                        if is_construct {
                            callee
                        } else {
                            Value::UNDEFINED
                        },
                    ) {
                        Ok(v) => self.arena.acc = v,
                        Err(e @ FixedError::UncaughtException { .. }) => {
                            if self.arena.has_last_thrown {
                                let thrown = self.arena.last_thrown;
                                handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                            } else {
                                return Err(e);
                            }
                        }
                        Err(e) => return Err(e),
                    }
                }
                op::CALL_METHOD | op::SUPER_CALL => {
                    let is_super = opcode == op::SUPER_CALL;
                    let r_callee = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let r_recv = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let argc = read_u16_w(code, &mut pc, wide)? as usize;
                    let base = if r_recv + 1 == r_callee {
                        r_recv + 2
                    } else {
                        r_callee + 1
                    };
                    let callee = self.arena.get_reg(r_callee);
                    let recv = self.arena.get_reg(r_recv);
                    let mut args = [Value::UNDEFINED; 16];
                    let n = argc.min(args.len());
                    for (i, slot) in args.iter_mut().take(n).enumerate() {
                        *slot = self.arena.get_reg(base + i);
                    }
                    wr_u32(self.arena.buf, f + 8, pc as u32);
                    let res = if is_super {
                        self.call_or_construct(callee, Value::UNDEFINED, &args[..n], true, recv)
                    } else {
                        self.call_or_construct(callee, recv, &args[..n], false, Value::UNDEFINED)
                    };
                    match res {
                        Ok(v) => {
                            if is_super && v.is_object() {
                                let cf = self.arena.frame_off(top);
                                wr_val(self.arena.buf, cf + 24, v);
                                wr_u32(self.arena.buf, cf + 40, v.as_object().unwrap().0);
                            }
                            self.arena.acc = v;
                        }
                        Err(e @ FixedError::UncaughtException { .. }) => {
                            if self.arena.has_last_thrown {
                                let thrown = self.arena.last_thrown;
                                handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                            } else {
                                return Err(e);
                            }
                        }
                        Err(e) => return Err(e),
                    }
                }
                op::CALL_SPREAD | op::CONSTRUCT_SPREAD | op::SUPER_CALL_SPREAD => {
                    let is_super = opcode == op::SUPER_CALL_SPREAD;
                    let is_construct = opcode == op::CONSTRUCT_SPREAD || is_super;
                    let r_callee = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let r_arr = reg_base + read_u16_w(code, &mut pc, wide)? as usize;
                    let callee = self.arena.get_reg(r_callee);
                    let recv = if is_super {
                        Value::UNDEFINED
                    } else {
                        self.arena.acc
                    };
                    let mut args = [Value::UNDEFINED; 16];
                    let mut n = 0;
                    if let Some(arr) = self.arena.get_reg(r_arr).as_object()
                        && self.arena.obj_kind(arr) == FixedObjKind::Array
                    {
                        n = self.arena.array_len(arr).min(args.len());
                        for (i, slot) in args.iter_mut().take(n).enumerate() {
                            *slot = self.arena.array_get(arr, i);
                        }
                    }
                    wr_u32(self.arena.buf, f + 8, pc as u32);
                    let res = self.call_or_construct(
                        callee,
                        recv,
                        &args[..n],
                        is_construct,
                        if is_super {
                            self.arena.acc
                        } else if is_construct {
                            callee
                        } else {
                            Value::UNDEFINED
                        },
                    );
                    match res {
                        Ok(v) => self.arena.acc = v,
                        Err(e @ FixedError::UncaughtException { .. }) => {
                            if self.arena.has_last_thrown {
                                let thrown = self.arena.last_thrown;
                                handled_unwind = self.raise_js_or_unwind(thrown, stop_depth)?;
                            } else {
                                return Err(e);
                            }
                        }
                        Err(e) => return Err(e),
                    }
                }
                op::NEW_REGEXP
                | op::YIELD
                | op::AWAIT
                | op::EXPORT_BINDING
                | op::IMPORT_BINDING => {
                    return Err(FixedError::Verify(
                        negu_bytecode::VerifyError::RequiresModernRuntime,
                    ));
                }
                _ => return Err(FixedError::InvalidBytecode),
            }

            if !handled_unwind {
                wr_u32(self.arena.buf, f + 8, pc as u32);
            }
        }
    }

    fn op_add(&mut self, lhs: Value, rhs: Value) -> Result<Value, FixedError> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return Ok(match a.checked_add(b) {
                Some(sum) => Value::from_int32(sum),
                None => Value::from_f64(a as f64 + b as f64),
            });
        }
        if lhs.is_string() || rhs.is_string() {
            let ls = self.to_string_handle(lhs)?;
            let rs = self.to_string_handle(rhs)?;
            return Ok(Value::from_string(self.arena.str_concat(ls, rs)?));
        }
        if lhs.is_object() || rhs.is_object() {
            let lp = if let Some(h) = lhs.as_object() {
                self.coerce_primitive_with_hint(h, false)?
            } else {
                lhs
            };
            let rp = if let Some(h) = rhs.as_object() {
                self.coerce_primitive_with_hint(h, false)?
            } else {
                rhs
            };
            if lp.is_string() || rp.is_string() {
                let ls = self.to_string_handle(lp)?;
                let rs = self.to_string_handle(rp)?;
                return Ok(Value::from_string(self.arena.str_concat(ls, rs)?));
            }
            return Ok(Value::from_f64(self.to_number(lp) + self.to_number(rp)));
        }
        Ok(Value::from_f64(self.to_number(lhs) + self.to_number(rhs)))
    }

    fn op_arith(&mut self, opcode: u8, lhs: Value, rhs: Value) -> Value {
        if let Some(v) = match opcode {
            op::SUB => num_ops::sub(lhs, rhs),
            op::MUL => num_ops::mul(lhs, rhs),
            op::DIV => num_ops::div(lhs, rhs),
            op::REM => num_ops::rem(lhs, rhs),
            op::POW => num_ops::pow(lhs, rhs),
            _ => None,
        } {
            return v;
        }
        let ln = self.to_number(lhs);
        let rn = self.to_number(rhs);
        Value::from_f64(match opcode {
            op::SUB => ln - rn,
            op::MUL => ln * rn,
            op::DIV => ln / rn,
            op::REM => ln % rn,
            _ => negu_runtime::pow_f64(ln, rn),
        })
    }

    fn op_rel(&mut self, opcode: u8, lhs: Value, rhs: Value) -> bool {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return match opcode {
                op::LT => a < b,
                op::LE => a <= b,
                op::GT => a > b,
                _ => a >= b,
            };
        }
        if let (Some(sa), Some(sb)) = (lhs.as_string(), rhs.as_string()) {
            let la = self.arena.str_len(sa);
            let lb = self.arena.str_len(sb);
            let min_l = la.min(lb);
            let mut ord = core::cmp::Ordering::Equal;
            for i in 0..min_l {
                let ca = self.arena.str_code_unit(sa, i).unwrap_or(0);
                let cb = self.arena.str_code_unit(sb, i).unwrap_or(0);
                if ca != cb {
                    ord = ca.cmp(&cb);
                    break;
                }
            }
            if ord == core::cmp::Ordering::Equal {
                ord = la.cmp(&lb);
            }
            return match opcode {
                op::LT => ord.is_lt(),
                op::LE => ord.is_le(),
                op::GT => ord.is_gt(),
                _ => ord.is_ge(),
            };
        }
        let ln = self.to_number(lhs);
        let rn = self.to_number(rhs);
        match opcode {
            op::LT => ln < rn,
            op::LE => ln <= rn,
            op::GT => ln > rn,
            _ => ln >= rn,
        }
    }

    fn typeof_val(&mut self, v: Value) -> Result<Value, FixedError> {
        let s: &[u8] = if v.is_undefined() {
            b"undefined"
        } else if v.is_null() {
            b"object"
        } else if v.is_bool() {
            b"boolean"
        } else if v.is_number() {
            b"number"
        } else if v.is_string() {
            b"string"
        } else if let Some(h) = v.as_object() {
            match self.arena.obj_kind(h) {
                FixedObjKind::Function
                | FixedObjKind::NativeFn
                | FixedObjKind::HostFn
                | FixedObjKind::BoundFunction => b"function",
                _ => b"object",
            }
        } else {
            b"undefined"
        };
        Ok(Value::from_string(self.arena.alloc_string_raw(false, s)?))
    }
}
