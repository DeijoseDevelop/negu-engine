//! Arena fija segura (sin `unsafe` ni `alloc`) para `FixedNano`.
//!
//! Organiza un `&'buf mut [u8]` propiedad del host en 5 regiones fijas:
//! 1. Ejecución, raíces, módulos instalados y tabla de host fns.
//! 2. Metadatos garantizados de GC (bitsets + worklist) y búfer de error.
//! 3. Scratch temporal reutilizable para `verify_borrowed`.
//! 4. Tabla hash abierta y pool de bytes de átomos dinámicos.
//! 5. Tablas de handles de objetos/cadenas y slab compactable por deslizamiento.

use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};

use negu_bytecode::VerifyError;
use negu_runtime::{AtomId, JsErrorKind, ObjectHandle, PropertyAttrs, StringHandle, Value};

pub const NONE_U32: u32 = u32::MAX;
pub const ERROR_BUF_BYTES: usize = 256;
pub const OBJ_SLOT_BYTES: usize = 64;
pub const STR_SLOT_BYTES: usize = 16;
pub const CALL_FRAME_BYTES: usize = 64;
pub const ITER_FRAME_BYTES: usize = 24;
pub const MODULE_SLOT_BYTES: usize = 32;
pub const HOST_FN_SLOT_BYTES: usize = 8;
pub const ATOM_ENTRY_BYTES: usize = 12;
pub const ATOM_HASH_SLOT_BYTES: usize = 4;
pub const BLOCK_HDR_BYTES: usize = 12;

/// Etiquetas de propietario de bloque en el slab compactable.
pub const OWNER_FREE: u8 = 0;
pub const OWNER_STRING: u8 = 1;
pub const OWNER_OBJ_PROPS: u8 = 2;
pub const OWNER_OBJ_ARRAY_I32: u8 = 3;
pub const OWNER_OBJ_ARRAY_VAL: u8 = 4;
pub const OWNER_OBJ_UPVALS: u8 = 5;
pub const OWNER_OBJ_BOUND: u8 = 6;
pub const OWNER_MOD_ATOM_MAP: u8 = 7;
pub const OWNER_MOD_STR_CONSTS: u8 = 8;

/// Subtipos de objeto admitidos en el contrato esencial de Nano.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedObjKind {
    Ordinary = 0,
    Array = 1,
    Function = 2,
    NativeFn = 3,
    HostFn = 4,
    Error = 5,
    Upvalue = 6,
    PrimitiveWrapper = 7,
    BoundFunction = 8,
    Accessor = 9,
}

impl FixedObjKind {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Array,
            2 => Self::Function,
            3 => Self::NativeFn,
            4 => Self::HostFn,
            5 => Self::Error,
            6 => Self::Upvalue,
            7 => Self::PrimitiveWrapper,
            8 => Self::BoundFunction,
            9 => Self::Accessor,
            _ => Self::Ordinary,
        }
    }
}

pub const OBJ_FLAG_EXTENSIBLE: u8 = 1 << 0;
pub const OBJ_FLAG_ARRAY_LEN_RO: u8 = 1 << 1;
pub const OBJ_FLAG_CONSTRUCTOR: u8 = 1 << 2;
pub const OBJ_FLAG_ROM_PROTO: u8 = 1 << 3;

/// Error sin `alloc` devuelto por `FixedNano`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedError {
    OutOfMemory,
    Verify(VerifyError),
    ScratchExhausted,
    BudgetExceeded,
    StackOverflow,
    Interrupted,
    TypeError,
    InvalidBytecode,
    InvalidProgram,
    UncaughtException {
        kind: JsErrorKind,
        msg_len: u16,
        msg_truncated: bool,
    },
}

impl From<VerifyError> for FixedError {
    fn from(e: VerifyError) -> Self {
        Self::Verify(e)
    }
}

/// Bandera de cancelación prestada por el host (sin `Arc`).
#[derive(Clone, Copy, Debug)]
pub struct FixedInterruptFlag<'a>(Option<&'a AtomicBool>);

impl<'a> FixedInterruptFlag<'a> {
    pub const fn none() -> Self {
        Self(None)
    }

    pub const fn borrowed(flag: &'a AtomicBool) -> Self {
        Self(Some(flag))
    }

    #[inline]
    pub fn is_interrupted(self) -> bool {
        self.0.is_some_and(|f| f.load(Ordering::Acquire))
    }
}

/// Identificador opaco de un programa instalado dentro de un `FixedNano`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FixedProgram {
    pub(crate) instance_id: u64,
    pub(crate) slot: u32,
    pub(crate) generation: u32,
}

/// Configuración explícita de capacidades del búfer fijo.
#[derive(Clone, Copy, Debug)]
pub struct FixedNanoConfig {
    pub max_objects: usize,
    pub max_strings: usize,
    pub max_regs: usize,
    pub max_frames: usize,
    pub max_roots: usize,
    pub max_iters: usize,
    pub max_modules: usize,
    pub max_host_fns: usize,
    pub max_dyn_atoms: usize,
    pub atom_bytes: usize,
    pub verify_scratch_bytes: usize,
    pub instruction_budget: usize,
}

impl FixedNanoConfig {
    /// Dimensiona particiones proporcionales para un búfer total de `buf_len` bytes.
    /// Funciona desde 32 KiB hasta varios MiB.
    pub const fn for_buffer_bytes(buf_len: usize, instruction_budget: usize) -> Self {
        if buf_len <= 40 * 1024 {
            Self {
                max_objects: 96,
                max_strings: 96,
                max_regs: 128,
                max_frames: 24,
                max_roots: 128,
                max_iters: 12,
                max_modules: 4,
                max_host_fns: 8,
                max_dyn_atoms: 96,
                atom_bytes: 1536,
                verify_scratch_bytes: 1024,
                instruction_budget,
            }
        } else if buf_len <= 96 * 1024 {
            Self {
                max_objects: 224,
                max_strings: 224,
                max_regs: 256,
                max_frames: 32,
                max_roots: 256,
                max_iters: 16,
                max_modules: 8,
                max_host_fns: 16,
                max_dyn_atoms: 256,
                atom_bytes: 4096,
                verify_scratch_bytes: 2048,
                instruction_budget,
            }
        } else if buf_len <= 192 * 1024 {
            Self {
                max_objects: 512,
                max_strings: 512,
                max_regs: 512,
                max_frames: 48,
                max_roots: 512,
                max_iters: 24,
                max_modules: 12,
                max_host_fns: 24,
                max_dyn_atoms: 512,
                atom_bytes: 8192,
                verify_scratch_bytes: 4096,
                instruction_budget,
            }
        } else if buf_len <= 384 * 1024 {
            Self {
                max_objects: 1024,
                max_strings: 1024,
                max_regs: 1024,
                max_frames: 64,
                max_roots: 1024,
                max_iters: 32,
                max_modules: 16,
                max_host_fns: 32,
                max_dyn_atoms: 1024,
                atom_bytes: 16384,
                verify_scratch_bytes: 8192,
                instruction_budget,
            }
        } else {
            Self {
                max_objects: 3072,
                max_strings: 1024,
                max_regs: 2048,
                max_frames: 96,
                max_roots: 2048,
                max_iters: 48,
                max_modules: 24,
                max_host_fns: 32,
                max_dyn_atoms: 2048,
                atom_bytes: 32768,
                verify_scratch_bytes: 16384,
                instruction_budget,
            }
        }
    }
}

/// Desglose auditable de la memoria administrada dentro del búfer fijo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FixedMemoryReport {
    pub total_bytes: usize,
    pub alignment_waste_bytes: usize,
    pub stack_region_bytes: usize,
    pub gc_error_region_bytes: usize,
    pub verify_scratch_bytes: usize,
    pub atom_region_bytes: usize,
    pub heap_tables_bytes: usize,
    pub payload_slab_bytes: usize,
    pub payload_used_bytes: usize,
    pub peak_payload_bytes: usize,
    pub live_objects: usize,
    pub max_objects: usize,
    pub live_strings: usize,
    pub max_strings: usize,
    pub installed_programs: usize,
    pub permanent_roots: usize,
    pub gc_cycles: u64,
}

/// Offsets precalculados (alineados a 8 B en el límite de la región de ejecución).
#[derive(Clone, Copy, Debug)]
pub struct FixedLayout {
    pub align_waste: usize,
    pub total_bytes: usize,
    // Región 1: pila, raíces, módulos y host fns.
    pub regs_off: usize,
    pub frames_off: usize,
    pub roots_off: usize,
    pub iters_off: usize,
    pub modules_off: usize,
    pub host_fns_off: usize,
    pub stack_region_bytes: usize,
    // Región 2: GC garantizado y diagnóstico de errores.
    pub obj_marks_off: usize,
    pub str_marks_off: usize,
    pub worklist_off: usize,
    pub err_buf_off: usize,
    pub gc_error_region_bytes: usize,
    // Región 3: scratch de verificación `.nbc`.
    pub verify_off: usize,
    pub verify_len: usize,
    // Región 4: átomos dinámicos y tabla hash abierta.
    pub atom_entries_off: usize,
    pub atom_hash_off: usize,
    pub atom_hash_slots: usize,
    pub atom_bytes_off: usize,
    pub atom_bytes_len: usize,
    pub atom_region_bytes: usize,
    // Región 5: tablas de handles y slab compactable.
    pub objects_off: usize,
    pub strings_off: usize,
    pub heap_tables_bytes: usize,
    pub slab_off: usize,
    pub slab_len: usize,
}

#[inline]
const fn align_up(v: usize, align: usize) -> Option<usize> {
    let mask = align - 1;
    match v.checked_add(mask) {
        Some(x) => Some(x & !mask),
        None => None,
    }
}

#[inline]
const fn next_pow2_min(v: usize, min: usize) -> usize {
    let mut p = min;
    while p < v {
        match p.checked_mul(2) {
            Some(np) => p = np,
            None => return p,
        }
    }
    p
}

impl FixedLayout {
    pub fn compute(
        raw_len: usize,
        cfg: &FixedNanoConfig,
        align_waste: usize,
    ) -> Result<Self, FixedError> {
        let usable = raw_len
            .checked_sub(align_waste)
            .ok_or(FixedError::OutOfMemory)?;
        if cfg.max_objects < 24 || cfg.max_strings < 16 || cfg.max_regs < 8 || cfg.max_frames < 2 {
            return Err(FixedError::OutOfMemory);
        }
        let mut off = align_waste;
        let step = |cur: &mut usize, bytes: usize, align: usize| -> Result<usize, FixedError> {
            let aligned = align_up(*cur, align).ok_or(FixedError::OutOfMemory)?;
            let end = aligned.checked_add(bytes).ok_or(FixedError::OutOfMemory)?;
            if end > raw_len {
                return Err(FixedError::OutOfMemory);
            }
            *cur = end;
            Ok(aligned)
        };

        let r1_start = off;
        let regs_off = step(
            &mut off,
            cfg.max_regs.checked_mul(8).ok_or(FixedError::OutOfMemory)?,
            8,
        )?;
        let frames_off = step(
            &mut off,
            cfg.max_frames
                .checked_mul(CALL_FRAME_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            8,
        )?;
        let roots_off = step(
            &mut off,
            cfg.max_roots
                .checked_mul(8)
                .ok_or(FixedError::OutOfMemory)?,
            8,
        )?;
        let iters_off = step(
            &mut off,
            cfg.max_iters
                .checked_mul(ITER_FRAME_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            8,
        )?;
        let modules_off = step(
            &mut off,
            cfg.max_modules
                .checked_mul(MODULE_SLOT_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            8,
        )?;
        let host_fns_off = step(
            &mut off,
            cfg.max_host_fns
                .checked_mul(HOST_FN_SLOT_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            4,
        )?;
        off = align_up(off, 8).ok_or(FixedError::OutOfMemory)?;
        let stack_region_bytes = off - r1_start;

        let r2_start = off;
        let obj_mark_bytes = cfg.max_objects.div_ceil(8);
        let str_mark_bytes = cfg.max_strings.div_ceil(8);
        let obj_marks_off = step(&mut off, obj_mark_bytes, 1)?;
        let str_marks_off = step(&mut off, str_mark_bytes, 1)?;
        let worklist_off = step(
            &mut off,
            cfg.max_objects
                .checked_mul(4)
                .ok_or(FixedError::OutOfMemory)?,
            4,
        )?;
        let err_buf_off = step(&mut off, ERROR_BUF_BYTES, 1)?;
        off = align_up(off, 8).ok_or(FixedError::OutOfMemory)?;
        let gc_error_region_bytes = off - r2_start;

        let verify_off = step(&mut off, cfg.verify_scratch_bytes, 8)?;
        let verify_len = cfg.verify_scratch_bytes;

        let r4_start = off;
        let atom_hash_slots = next_pow2_min(cfg.max_dyn_atoms.saturating_mul(2), 16);
        let atom_entries_off = step(
            &mut off,
            cfg.max_dyn_atoms
                .checked_mul(ATOM_ENTRY_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            4,
        )?;
        let atom_hash_off = step(
            &mut off,
            atom_hash_slots
                .checked_mul(ATOM_HASH_SLOT_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            4,
        )?;
        let atom_bytes_off = step(&mut off, cfg.atom_bytes, 1)?;
        off = align_up(off, 8).ok_or(FixedError::OutOfMemory)?;
        let atom_region_bytes = off - r4_start;

        let r5_tables_start = off;
        let objects_off = step(
            &mut off,
            cfg.max_objects
                .checked_mul(OBJ_SLOT_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            8,
        )?;
        let strings_off = step(
            &mut off,
            cfg.max_strings
                .checked_mul(STR_SLOT_BYTES)
                .ok_or(FixedError::OutOfMemory)?,
            8,
        )?;
        off = align_up(off, 8).ok_or(FixedError::OutOfMemory)?;
        let heap_tables_bytes = off - r5_tables_start;

        let slab_off = off;
        let slab_len = raw_len
            .checked_sub(slab_off)
            .ok_or(FixedError::OutOfMemory)?;
        // Mínimo utilizable para almacenar propiedades/cadenas/arrays esenciales.
        if slab_len < 4096 || usable == 0 {
            return Err(FixedError::OutOfMemory);
        }

        Ok(Self {
            align_waste,
            total_bytes: raw_len,
            regs_off,
            frames_off,
            roots_off,
            iters_off,
            modules_off,
            host_fns_off,
            stack_region_bytes,
            obj_marks_off,
            str_marks_off,
            worklist_off,
            err_buf_off,
            gc_error_region_bytes,
            verify_off,
            verify_len,
            atom_entries_off,
            atom_hash_off,
            atom_hash_slots,
            atom_bytes_off,
            atom_bytes_len: cfg.atom_bytes,
            atom_region_bytes,
            objects_off,
            strings_off,
            heap_tables_bytes,
            slab_off,
            slab_len,
        })
    }
}

// --- Helpers little-endian seguros sobre `&[u8]` / `&mut [u8]` ---

#[inline]
pub fn rd_u16(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

#[inline]
pub fn wr_u16(buf: &mut [u8], off: usize, v: u16) {
    let b = v.to_le_bytes();
    buf[off] = b[0];
    buf[off + 1] = b[1];
}

#[inline]
pub fn rd_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
pub fn wr_u32(buf: &mut [u8], off: usize, v: u32) {
    let b = v.to_le_bytes();
    buf[off..off + 4].copy_from_slice(&b);
}

#[inline]
pub fn rd_u64(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}

#[inline]
pub fn wr_u64(buf: &mut [u8], off: usize, v: u64) {
    buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

#[inline]
pub fn rd_val(buf: &[u8], off: usize) -> Value {
    let bits = rd_u64(buf, off);
    Value::from_raw_bits_internal(bits)
}

#[inline]
pub fn wr_val(buf: &mut [u8], off: usize, v: Value) {
    wr_u64(buf, off, v.raw_bits());
}

// --- Layout de cada slot ---
// Objeto (64 B):
//  0:  occupied(u8)  1: kind(u8)  2: flags(u8)  3: arity(u8)
//  4..8: proto_or_free(u32)
//  8..12: payload_off(u32)   (en slab, relativo a `layout.slab_off`; NONE_U32 si no tiene)
//  12..16: aux_a(u32)        (props_len/prop_count para objetos; mod_id para Function; native_id para NativeFn/HostFn; msg_str para Error; target para BoundFn; getter_lo? ver abajo)
//  16..20: aux_b(u32)        (array_len / fn_idx / name_atom / err_kind / props_cap? en Ordinary aux_a=props_len, aux_b=props_cap)
//  20..24: aux_c(u32)        (extra: fn_upval_count / error_stack / bound_args_len / array_cap)
//  24..32: extra_val(Value)  (Upvalue/PrimitiveWrapper/BoundFunction.this_arg/Accessor.getter)
//  32..40: extra_val2(Value) (Accessor.setter / Function.name_atom en u32)
//  Wait: mejor usar inline slots = 3? No, inline_slots = 4 (32 B) para objetos calientes:
// Re-diseño compacto de 64 B:
//  0: occupied(u8) 1: kind(u8) 2: flags(u8) 3: prop_count_inline(u8)
//  4..8: proto_or_free(u32)
//  8..12: props_off(u32)   (lista `(AtomId: u32, attrs: u8, pad: 3, val: u64)` = 16 B por propiedad)
//  12..16: props_len(u32)
//  16..20: kind_off(u32)   (en slab: Array storage / Function upvals / Bound args)
//  20..24: kind_a(u32)     (Array: len | Function: mod_id | NativeFn: id | HostFn: id | Error: msg_str | Bound: target | Upval: 0)
//  24..28: kind_b(u32)     (Array: cap<<1 | is_val | Function: fn_idx | NativeFn: arity | HostFn: arity | Error: kind | Bound: argc)
//  28..32: kind_c(u32)     (Function: name_atom | Error: stack_str_or_none | NativeFn: name_atom | HostFn: name_atom | Array: 0)
//  32..40: val0(Value)     (Upvalue val | PrimitiveWrapper val | Bound this_arg | Accessor getter | Function arity/upval_cnt empaquetado)
//  40..48: val1(Value)     (Accessor setter | Function inline?)
//  48..52: rom_proto_id(u32) (para consultar métodos ROM en Object/Array/String/Number/Boolean/Math/JSON/Error sin materializar)
//  52..56: props_cap(u32)
//  56..60: kind_d(u32)     (Function: upval_count | Array: 0)
//  60..64: aux_pad(u32)    (Function: arity | reservado)

// Espera: en `Object`, `props_off` guarda TODAS las propiedades (16 B c/u). Simple, 0 duplicación inline/overflow,
// compactable en 1 línea y `OBJ_SLOT_BYTES` = 64 B.

pub const OFF_OCCUPIED: usize = 0;
pub const OFF_KIND: usize = 1;
pub const OFF_FLAGS: usize = 2;
pub const OFF_PROTO: usize = 4;
pub const OFF_PROPS_OFF: usize = 8;
pub const OFF_PROPS_LEN: usize = 12;
pub const OFF_KIND_OFF: usize = 16;
pub const OFF_KIND_A: usize = 20;
pub const OFF_KIND_B: usize = 24;
pub const OFF_KIND_C: usize = 28;
pub const OFF_VAL0: usize = 32;
pub const OFF_VAL1: usize = 40;
pub const OFF_ROM_ID: usize = 48;
pub const OFF_PROPS_CAP: usize = 52;
pub const OFF_KIND_D: usize = 56;
pub const OFF_KIND_E: usize = 60;

pub const PROP_ENTRY_BYTES: usize = 16;
// Propiedad en slab: 0..4 atom_id, 4 attrs, 8..16 Value

// Cadena (16 B):
//  0: occupied(u8)  1: is_utf16(u8)  2..4: pad
//  4..8: len_units_or_free(u32)
//  8..12: payload_off(u32)  (en slab; NONE_U32 para cadena vacía)
//  12..16: byte_len(u32)

// CallFrame (64 B):
//  0..4: mod_id(u32)  4..8: fn_idx(u32)  8..12: pc(u32)  12..16: reg_base(u32)
//  16..20: frame_size(u32)  20..24: closure_or_none(u32)
//  24..32: this_val(Value)  32..40: new_target(Value)
//  40..44: construct_obj_or_none(u32)  44: flags(u8) (bit0=is_derived, bit1=super_pending, bit2=has_pending_throw, bit3=has_pending_normal, bit4=is_host_boundary)
//  45..48: argc(u16 en 46..48)
//  48..56: pending_val(Value)
//  56..60: arg_reg_base(u32) (para `arguments` sin alloc)
//  60..64: arg_count(u32)
pub const FRAME_FLAG_DERIVED: u8 = 1 << 0;
pub const FRAME_FLAG_SUPER_PENDING: u8 = 1 << 1;
pub const FRAME_FLAG_PEND_THROW: u8 = 1 << 2;
pub const FRAME_FLAG_PEND_NORMAL: u8 = 1 << 3;
pub const FRAME_FLAG_STOP: u8 = 1 << 4;

// IterFrame (24 B):
//  0: kind(u8) (0=keys_array_obj, 1=array_obj, 2=string, 3=custom)
//  4..8: handle_or_obj(u32)  8..12: idx(u32)  12..16: done_or_pad(u32)  16..24: next_fn(Value)
pub const ITER_KEYS: u8 = 0;
pub const ITER_ARRAY: u8 = 1;
pub const ITER_STRING: u8 = 2;
pub const ITER_CUSTOM: u8 = 3;

// ModuleSlot (32 B):
//  0: active(u8)  4..8: generation(u32)  8..12: atom_map_off(u32)  12..16: atom_count(u32)
//  16..20: str_consts_off(u32)  20..24: const_count(u32)  24..32: pad

// HostFnSlot (8 B):
//  0..4: atom_id(u32)  4..6: host_id(u16)  6: arity(u8)  7: active(u8)

// AtomEntry (12 B):
//  0..4: byte_off(u32)  4..8: byte_len(u32)  8..12: hash_lo(u32) o tag(bit 31 = is_utf16, len en 0..24)

/// Átomos estáticos en ROM (índices 0..ROM_ATOMS.len()).
/// Incluye todos los nombres de `well_known` y los builtins esenciales de Nano.
pub const ROM_ATOMS: &[&str] = &[
    // 0..13 coinciden con `negu_runtime::atom::well_known`
    "length",
    "prototype",
    "constructor",
    "__proto__",
    "message",
    "name",
    "value",
    "toString",
    "valueOf",
    "hasOwnProperty",
    "call",
    "apply",
    "",
    // Builtins y métodos esenciales
    "Object",
    "Function",
    "Array",
    "String",
    "Number",
    "Boolean",
    "Math",
    "JSON",
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "globalThis",
    "undefined",
    "isNaN",
    "isFinite",
    "parseInt",
    "parseFloat",
    "NaN",
    "Infinity",
    "stack",
    "bind",
    "is",
    "keys",
    "values",
    "entries",
    "assign",
    "create",
    "getPrototypeOf",
    "setPrototypeOf",
    "hasOwn",
    "defineProperty",
    "defineProperties",
    "getOwnPropertyDescriptor",
    "getOwnPropertyDescriptors",
    "getOwnPropertyNames",
    "fromEntries",
    "freeze",
    "isFrozen",
    "seal",
    "isSealed",
    "preventExtensions",
    "isExtensible",
    "propertyIsEnumerable",
    "isPrototypeOf",
    "isArray",
    "from",
    "of",
    "push",
    "pop",
    "shift",
    "unshift",
    "slice",
    "splice",
    "concat",
    "join",
    "reverse",
    "sort",
    "map",
    "filter",
    "forEach",
    "reduce",
    "reduceRight",
    "some",
    "every",
    "find",
    "findIndex",
    "indexOf",
    "lastIndexOf",
    "includes",
    "flat",
    "fill",
    "at",
    "charAt",
    "charCodeAt",
    "codePointAt",
    "fromCharCode",
    "fromCodePoint",
    "substring",
    "substr",
    "startsWith",
    "endsWith",
    "repeat",
    "padStart",
    "padEnd",
    "trim",
    "trimStart",
    "trimEnd",
    "trimLeft",
    "trimRight",
    "toLowerCase",
    "toUpperCase",
    "split",
    "replace",
    "replaceAll",
    "isInteger",
    "isSafeInteger",
    "toFixed",
    "toPrecision",
    "toExponential",
    "MAX_SAFE_INTEGER",
    "MIN_SAFE_INTEGER",
    "MAX_VALUE",
    "MIN_VALUE",
    "EPSILON",
    "POSITIVE_INFINITY",
    "NEGATIVE_INFINITY",
    "E",
    "PI",
    "SQRT2",
    "SQRT1_2",
    "LN2",
    "LN10",
    "LOG2E",
    "LOG10E",
    "abs",
    "floor",
    "ceil",
    "round",
    "trunc",
    "sqrt",
    "cbrt",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "exp",
    "expm1",
    "log",
    "log1p",
    "log2",
    "log10",
    "sinh",
    "cosh",
    "tanh",
    "hypot",
    "fround",
    "min",
    "max",
    "sign",
    "imul",
    "clz32",
    "pow",
    "random",
    "parse",
    "stringify",
    "writable",
    "enumerable",
    "configurable",
    "get",
    "set",
    "done",
    "next",
    "__negu_empty__",
    "EvalError",
    "URIError",
    "number",
    "string",
    "boolean",
    "object",
    "function",
    "symbol",
    "bigint",
    "true",
    "false",
    "null",
    "arguments",
    "callee",
    "localeCompare",
    "toLocaleString",
    "cause",
];

#[inline]
pub fn hash_latin1(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[inline]
pub fn hash_utf16_le(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i + 1 < bytes.len() {
        let u = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        h ^= u as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 2;
    }
    h
}

#[inline]
pub fn lookup_rom_atom(is_utf16: bool, raw: &[u8]) -> Option<AtomId> {
    if is_utf16 {
        // Comprueba si todos los code units caben en Latin-1 para coincidir con ROM_ATOMS.
        let mut i = 0;
        while i + 1 < raw.len() {
            if raw[i + 1] != 0 {
                return None;
            }
            i += 2;
        }
        let len = raw.len() / 2;
        for (idx, &s) in ROM_ATOMS.iter().enumerate() {
            let sb = s.as_bytes();
            if sb.len() == len {
                let mut eq = true;
                for j in 0..len {
                    if raw[j * 2] != sb[j] {
                        eq = false;
                        break;
                    }
                }
                if eq {
                    return Some(AtomId(idx as u32));
                }
            }
        }
        None
    } else {
        for (idx, &s) in ROM_ATOMS.iter().enumerate() {
            if s.as_bytes() == raw {
                return Some(AtomId(idx as u32));
            }
        }
        None
    }
}

pub fn lookup_rom_str(s: &str) -> Option<AtomId> {
    lookup_rom_atom(false, s.as_bytes())
}

/// Estado completo de la arena sobre `&'buf mut [u8]`.
pub struct Arena<'buf> {
    pub buf: &'buf mut [u8],
    pub layout: FixedLayout,
    pub cfg: FixedNanoConfig,
    pub free_obj_head: u32,
    pub free_str_head: u32,
    pub live_objects: usize,
    pub live_strings: usize,
    pub slab_used: usize,
    pub peak_slab_used: usize,
    pub dyn_atom_count: usize,
    pub atom_bytes_used: usize,
    pub root_len: usize,
    pub frame_len: usize,
    pub iter_len: usize,
    pub host_fn_count: usize,
    pub installed_count: usize,
    pub err_msg_len: u16,
    pub err_msg_truncated: bool,
    pub gc_cycles: u64,
    pub acc: Value,
    pub temp: Value,
    pub last_thrown: Value,
    pub has_last_thrown: bool,
    pub native_new_target: Value,
    pub alloc_count: u32,
    pub fail_after_allocs: Option<u32>,
    // Handles de intrínsecos esenciales (cacheados en struct de tamaño fijo en pila).
    pub global_obj: ObjectHandle,
    pub object_proto: ObjectHandle,
    pub function_proto: ObjectHandle,
    pub array_proto: ObjectHandle,
    pub string_proto: ObjectHandle,
    pub number_proto: ObjectHandle,
    pub boolean_proto: ObjectHandle,
    pub error_proto: ObjectHandle,
    pub type_error_proto: ObjectHandle,
    pub range_error_proto: ObjectHandle,
    pub syntax_error_proto: ObjectHandle,
    pub reference_error_proto: ObjectHandle,
    pub object_ctor: ObjectHandle,
    pub array_ctor: ObjectHandle,
    pub string_ctor: ObjectHandle,
    pub number_ctor: ObjectHandle,
    pub boolean_ctor: ObjectHandle,
    pub function_ctor: ObjectHandle,
    pub math_obj: ObjectHandle,
    pub json_obj: ObjectHandle,
    pub error_ctor: ObjectHandle,
    pub type_error_ctor: ObjectHandle,
    pub range_error_ctor: ObjectHandle,
    pub syntax_error_ctor: ObjectHandle,
    pub reference_error_ctor: ObjectHandle,
    pub empty_str: StringHandle,
}

#[derive(Clone, Copy, Debug)]
pub struct AtomCheckpoint {
    pub dyn_atom_count: usize,
    pub atom_bytes_used: usize,
    pub root_len: usize,
}

impl<'buf> Arena<'buf> {
    pub fn init(buf: &'buf mut [u8], cfg: FixedNanoConfig) -> Result<Self, FixedError> {
        let addr = buf.as_ptr() as usize;
        let rem = addr % 8;
        let align_waste = if rem == 0 { 0 } else { 8 - rem };
        let layout = FixedLayout::compute(buf.len(), &cfg, align_waste)?;
        buf[align_waste..].fill(0);

        // Inicializar tabla hash abierta de átomos dinámicos con `NONE_U32`.
        for i in 0..layout.atom_hash_slots {
            wr_u32(buf, layout.atom_hash_off + i * 4, NONE_U32);
        }
        // Inicializar free-list de objetos y cadenas.
        for i in 0..cfg.max_objects {
            let next = if i + 1 < cfg.max_objects {
                (i + 1) as u32
            } else {
                NONE_U32
            };
            wr_u32(
                buf,
                layout.objects_off + i * OBJ_SLOT_BYTES + OFF_PROTO,
                next,
            );
        }
        for i in 0..cfg.max_strings {
            let next = if i + 1 < cfg.max_strings {
                (i + 1) as u32
            } else {
                NONE_U32
            };
            wr_u32(buf, layout.strings_off + i * STR_SLOT_BYTES + 4, next);
        }

        let dummy = ObjectHandle(0);
        Ok(Self {
            buf,
            layout,
            cfg,
            free_obj_head: 0,
            free_str_head: 0,
            live_objects: 0,
            live_strings: 0,
            slab_used: 0,
            peak_slab_used: 0,
            dyn_atom_count: 0,
            atom_bytes_used: 0,
            root_len: 0,
            frame_len: 0,
            iter_len: 0,
            host_fn_count: 0,
            installed_count: 0,
            err_msg_len: 0,
            err_msg_truncated: false,
            gc_cycles: 0,
            acc: Value::UNDEFINED,
            temp: Value::UNDEFINED,
            last_thrown: Value::UNDEFINED,
            has_last_thrown: false,
            native_new_target: Value::UNDEFINED,
            alloc_count: 0,
            fail_after_allocs: None,
            global_obj: dummy,
            object_proto: dummy,
            function_proto: dummy,
            array_proto: dummy,
            string_proto: dummy,
            number_proto: dummy,
            boolean_proto: dummy,
            error_proto: dummy,
            type_error_proto: dummy,
            range_error_proto: dummy,
            syntax_error_proto: dummy,
            reference_error_proto: dummy,
            object_ctor: dummy,
            array_ctor: dummy,
            string_ctor: dummy,
            number_ctor: dummy,
            boolean_ctor: dummy,
            function_ctor: dummy,
            math_obj: dummy,
            json_obj: dummy,
            error_ctor: dummy,
            type_error_ctor: dummy,
            range_error_ctor: dummy,
            syntax_error_ctor: dummy,
            reference_error_ctor: dummy,
            empty_str: StringHandle(0),
        })
    }

    #[inline]
    pub fn check_alloc_fault(&mut self) -> Result<(), FixedError> {
        if let Some(limit) = self.fail_after_allocs {
            if self.alloc_count >= limit {
                return Err(FixedError::OutOfMemory);
            }
        }
        self.alloc_count = self.alloc_count.saturating_add(1);
        Ok(())
    }

    pub fn report(&self) -> FixedMemoryReport {
        FixedMemoryReport {
            total_bytes: self.layout.total_bytes,
            alignment_waste_bytes: self.layout.align_waste,
            stack_region_bytes: self.layout.stack_region_bytes,
            gc_error_region_bytes: self.layout.gc_error_region_bytes,
            verify_scratch_bytes: self.layout.verify_len,
            atom_region_bytes: self.layout.atom_region_bytes,
            heap_tables_bytes: self.layout.heap_tables_bytes,
            payload_slab_bytes: self.layout.slab_len,
            payload_used_bytes: self.slab_used,
            peak_payload_bytes: self.peak_slab_used,
            live_objects: self.live_objects,
            max_objects: self.cfg.max_objects,
            live_strings: self.live_strings,
            max_strings: self.cfg.max_strings,
            installed_programs: self.installed_count,
            permanent_roots: self.root_len,
            gc_cycles: self.gc_cycles,
        }
    }

    // --- Búfer de error fijo (Región 2) ---

    pub fn clear_error(&mut self) {
        self.err_msg_len = 0;
        self.err_msg_truncated = false;
    }

    pub fn set_error_bytes(&mut self, msg: &[u8]) {
        let cap = ERROR_BUF_BYTES;
        let copy_len = msg.len().min(cap);
        let start = self.layout.err_buf_off;
        self.buf[start..start + copy_len].copy_from_slice(&msg[..copy_len]);
        self.err_msg_len = copy_len as u16;
        self.err_msg_truncated = msg.len() > cap;
    }

    pub fn error_message(&self) -> &str {
        let start = self.layout.err_buf_off;
        let len = (self.err_msg_len as usize).min(ERROR_BUF_BYTES);
        core::str::from_utf8(&self.buf[start..start + len]).unwrap_or("")
    }

    pub fn error_writer(&mut self) -> FixedErrWriter<'_> {
        self.clear_error();
        FixedErrWriter {
            buf: &mut self.buf[self.layout.err_buf_off..self.layout.err_buf_off + ERROR_BUF_BYTES],
            len: 0,
            truncated: false,
        }
    }

    // --- Raíces (Región 1) ---

    #[inline]
    pub fn push_root(&mut self, v: Value) -> Result<(), FixedError> {
        if self.root_len >= self.cfg.max_roots {
            return Err(FixedError::OutOfMemory);
        }
        wr_val(self.buf, self.layout.roots_off + self.root_len * 8, v);
        self.root_len += 1;
        Ok(())
    }

    #[inline]
    pub fn truncate_roots(&mut self, mark: usize) {
        if mark < self.root_len {
            self.root_len = mark;
        }
    }

    // --- Registros y marcos (Región 1) ---

    #[inline]
    pub fn get_reg(&self, idx: usize) -> Value {
        rd_val(self.buf, self.layout.regs_off + idx * 8)
    }

    #[inline]
    pub fn set_reg(&mut self, idx: usize, v: Value) {
        wr_val(self.buf, self.layout.regs_off + idx * 8, v);
    }

    #[inline]
    pub fn frame_off(&self, idx: usize) -> usize {
        self.layout.frames_off + idx * CALL_FRAME_BYTES
    }

    #[inline]
    pub fn iter_off(&self, idx: usize) -> usize {
        self.layout.iters_off + idx * ITER_FRAME_BYTES
    }

    #[inline]
    pub fn module_off(&self, slot: usize) -> usize {
        self.layout.modules_off + slot * MODULE_SLOT_BYTES
    }

    #[inline]
    pub fn host_fn_off(&self, idx: usize) -> usize {
        self.layout.host_fns_off + idx * HOST_FN_SLOT_BYTES
    }

    // --- Átomos ROM + dinámicos (Región 4) ---

    pub fn atom_checkpoint(&self) -> AtomCheckpoint {
        AtomCheckpoint {
            dyn_atom_count: self.dyn_atom_count,
            atom_bytes_used: self.atom_bytes_used,
            root_len: self.root_len,
        }
    }

    pub fn restore_atom_checkpoint(&mut self, cp: AtomCheckpoint) {
        // Quita de la tabla hash las entradas añadidas desde `cp.dyn_atom_count`.
        if cp.dyn_atom_count < self.dyn_atom_count {
            self.dyn_atom_count = cp.dyn_atom_count;
            self.atom_bytes_used = cp.atom_bytes_used;
            // Reconstrucción limpia de tabla hash abierta (0 allocs).
            let h_off = self.layout.atom_hash_off;
            let slots = self.layout.atom_hash_slots;
            for i in 0..slots {
                wr_u32(self.buf, h_off + i * 4, NONE_U32);
            }
            let mask = slots - 1;
            for d in 0..self.dyn_atom_count {
                let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
                let hash = rd_u32(self.buf, e_off + 8) as usize;
                let mut pos = hash & mask;
                while rd_u32(self.buf, h_off + pos * 4) != NONE_U32 {
                    pos = (pos + 1) & mask;
                }
                wr_u32(self.buf, h_off + pos * 4, d as u32);
            }
        }
        self.truncate_roots(cp.root_len);
    }

    pub fn atom_is_utf16(&self, id: AtomId) -> bool {
        let idx = id.0 as usize;
        if idx < ROM_ATOMS.len() {
            return false;
        }
        let d = idx - ROM_ATOMS.len();
        if d >= self.dyn_atom_count {
            return false;
        }
        let meta = rd_u32(
            self.buf,
            self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES + 4,
        );
        (meta & 0x8000_0000) != 0
    }

    pub fn atom_bytes(&self, id: AtomId) -> &[u8] {
        let idx = id.0 as usize;
        if idx < ROM_ATOMS.len() {
            return ROM_ATOMS[idx].as_bytes();
        }
        let d = idx - ROM_ATOMS.len();
        if d >= self.dyn_atom_count {
            return b"";
        }
        let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
        let off = rd_u32(self.buf, e_off) as usize;
        let meta = rd_u32(self.buf, e_off + 4);
        let len = (meta & 0x7fff_ffff) as usize;
        let start = self.layout.atom_bytes_off + off;
        &self.buf[start..start + len]
    }

    pub fn lookup_atom(&self, is_utf16: bool, raw: &[u8]) -> Option<AtomId> {
        if let Some(id) = lookup_rom_atom(is_utf16, raw) {
            return Some(id);
        }
        let h = if is_utf16 {
            hash_utf16_le(raw)
        } else {
            hash_latin1(raw)
        } as u32;
        let mask = self.layout.atom_hash_slots - 1;
        let mut pos = (h as usize) & mask;
        loop {
            let slot = rd_u32(self.buf, self.layout.atom_hash_off + pos * 4);
            if slot == NONE_U32 {
                return None;
            }
            let d = slot as usize;
            let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
            let e_off_b = rd_u32(self.buf, e_off) as usize;
            let meta = rd_u32(self.buf, e_off + 4);
            let e_utf16 = (meta & 0x8000_0000) != 0;
            let e_len = (meta & 0x7fff_ffff) as usize;
            if e_utf16 == is_utf16 && e_len == raw.len() {
                let start = self.layout.atom_bytes_off + e_off_b;
                if &self.buf[start..start + e_len] == raw {
                    return Some(AtomId((ROM_ATOMS.len() + d) as u32));
                }
            }
            pos = (pos + 1) & mask;
        }
    }

    pub fn intern_atom(&mut self, is_utf16: bool, raw: &[u8]) -> Result<AtomId, FixedError> {
        if let Some(id) = self.lookup_atom(is_utf16, raw) {
            return Ok(id);
        }
        self.check_alloc_fault()?;
        if self.dyn_atom_count >= self.cfg.max_dyn_atoms {
            return Err(FixedError::OutOfMemory);
        }
        let end = self
            .atom_bytes_used
            .checked_add(raw.len())
            .ok_or(FixedError::OutOfMemory)?;
        if end > self.layout.atom_bytes_len || raw.len() > 0x7fff_ffff {
            return Err(FixedError::OutOfMemory);
        }
        let dst = self.layout.atom_bytes_off + self.atom_bytes_used;
        self.buf[dst..dst + raw.len()].copy_from_slice(raw);
        let h = if is_utf16 {
            hash_utf16_le(raw)
        } else {
            hash_latin1(raw)
        } as u32;
        let d = self.dyn_atom_count;
        let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
        wr_u32(self.buf, e_off, self.atom_bytes_used as u32);
        let meta = (raw.len() as u32) | if is_utf16 { 0x8000_0000 } else { 0 };
        wr_u32(self.buf, e_off + 4, meta);
        wr_u32(self.buf, e_off + 8, h);

        let mask = self.layout.atom_hash_slots - 1;
        let mut pos = (h as usize) & mask;
        while rd_u32(self.buf, self.layout.atom_hash_off + pos * 4) != NONE_U32 {
            pos = (pos + 1) & mask;
        }
        wr_u32(self.buf, self.layout.atom_hash_off + pos * 4, d as u32);
        self.dyn_atom_count += 1;
        self.atom_bytes_used = end;
        Ok(AtomId((ROM_ATOMS.len() + d) as u32))
    }

    pub fn intern_str(&mut self, s: &str) -> Result<AtomId, FixedError> {
        if let Some(id) = lookup_rom_str(s) {
            return Ok(id);
        }
        if s.is_ascii() {
            return self.intern_atom(false, s.as_bytes());
        }
        let mut all_latin1 = true;
        let mut l1_len = 0usize;
        let mut u16_len = 0usize;
        for ch in s.chars() {
            if (ch as u32) > 0xFF {
                all_latin1 = false;
            }
            l1_len += 1;
            u16_len += ch.len_utf16();
        }
        let byte_len = if all_latin1 { l1_len } else { u16_len * 2 };
        let mut tmp = [0u8; 256];
        if byte_len <= tmp.len() {
            let mut pos = 0;
            if all_latin1 {
                for ch in s.chars() {
                    tmp[pos] = ch as u8;
                    pos += 1;
                }
                return self.intern_atom(false, &tmp[..pos]);
            }
            for ch in s.chars() {
                let mut ubuf = [0u16; 2];
                for &mut u in ch.encode_utf16(&mut ubuf) {
                    let b = u.to_le_bytes();
                    tmp[pos] = b[0];
                    tmp[pos + 1] = b[1];
                    pos += 2;
                }
            }
            return self.intern_atom(true, &tmp[..pos]);
        }
        // Cadenas muy largas: escribir directamente en el espacio libre del pool de átomos.
        self.check_alloc_fault()?;
        if self.dyn_atom_count >= self.cfg.max_dyn_atoms {
            return Err(FixedError::OutOfMemory);
        }
        let end = self
            .atom_bytes_used
            .checked_add(byte_len)
            .ok_or(FixedError::OutOfMemory)?;
        if end > self.layout.atom_bytes_len {
            return Err(FixedError::OutOfMemory);
        }
        let start = self.layout.atom_bytes_off + self.atom_bytes_used;
        let mut pos = start;
        if all_latin1 {
            for ch in s.chars() {
                self.buf[pos] = ch as u8;
                pos += 1;
            }
        } else {
            for ch in s.chars() {
                let mut ubuf = [0u16; 2];
                for &mut u in ch.encode_utf16(&mut ubuf) {
                    let b = u.to_le_bytes();
                    self.buf[pos] = b[0];
                    self.buf[pos + 1] = b[1];
                    pos += 2;
                }
            }
        }
        let is_utf16 = !all_latin1;
        let raw_hash = if is_utf16 {
            hash_utf16_le(&self.buf[start..start + byte_len])
        } else {
            hash_latin1(&self.buf[start..start + byte_len])
        } as u32;
        // Deduplicar si ya existía.
        let mask = self.layout.atom_hash_slots - 1;
        let mut slot_pos = (raw_hash as usize) & mask;
        loop {
            let slot = rd_u32(self.buf, self.layout.atom_hash_off + slot_pos * 4);
            if slot == NONE_U32 {
                break;
            }
            let d = slot as usize;
            let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
            let eb = rd_u32(self.buf, e_off) as usize;
            let meta = rd_u32(self.buf, e_off + 4);
            let e_u16 = (meta & 0x8000_0000) != 0;
            let e_len = (meta & 0x7fff_ffff) as usize;
            if e_u16 == is_utf16 && e_len == byte_len {
                let existing_start = self.layout.atom_bytes_off + eb;
                if self.buf[existing_start..existing_start + e_len]
                    == self.buf[start..start + byte_len]
                {
                    return Ok(AtomId((ROM_ATOMS.len() + d) as u32));
                }
            }
            slot_pos = (slot_pos + 1) & mask;
        }
        let d = self.dyn_atom_count;
        let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
        wr_u32(self.buf, e_off, self.atom_bytes_used as u32);
        wr_u32(
            self.buf,
            e_off + 4,
            (byte_len as u32) | if is_utf16 { 0x8000_0000 } else { 0 },
        );
        wr_u32(self.buf, e_off + 8, raw_hash);
        wr_u32(self.buf, self.layout.atom_hash_off + slot_pos * 4, d as u32);
        self.dyn_atom_count += 1;
        self.atom_bytes_used = end;
        Ok(AtomId((ROM_ATOMS.len() + d) as u32))
    }

    // --- Tablas de handles de objetos y cadenas (Región 5) ---

    #[inline]
    pub fn obj_off(&self, h: ObjectHandle) -> usize {
        self.layout.objects_off + (h.0 as usize) * OBJ_SLOT_BYTES
    }

    #[inline]
    pub fn str_off(&self, h: StringHandle) -> usize {
        self.layout.strings_off + (h.0 as usize) * STR_SLOT_BYTES
    }

    #[inline]
    pub fn obj_valid(&self, h: ObjectHandle) -> bool {
        let idx = h.0 as usize;
        idx < self.cfg.max_objects && self.buf[self.layout.objects_off + idx * OBJ_SLOT_BYTES] != 0
    }

    #[inline]
    pub fn str_valid(&self, h: StringHandle) -> bool {
        let idx = h.0 as usize;
        idx < self.cfg.max_strings && self.buf[self.layout.strings_off + idx * STR_SLOT_BYTES] != 0
    }

    #[inline]
    pub fn obj_kind(&self, h: ObjectHandle) -> FixedObjKind {
        FixedObjKind::from_u8(self.buf[self.obj_off(h) + OFF_KIND])
    }

    #[inline]
    pub fn obj_proto(&self, h: ObjectHandle) -> Option<ObjectHandle> {
        let p = rd_u32(self.buf, self.obj_off(h) + OFF_PROTO);
        if p == NONE_U32 {
            None
        } else {
            Some(ObjectHandle(p))
        }
    }

    #[inline]
    pub fn set_obj_proto(&mut self, h: ObjectHandle, proto: Option<ObjectHandle>) {
        let off = self.obj_off(h) + OFF_PROTO;
        wr_u32(self.buf, off, proto.map_or(NONE_U32, |p| p.0));
    }

    #[inline]
    pub fn obj_flags(&self, h: ObjectHandle) -> u8 {
        self.buf[self.obj_off(h) + OFF_FLAGS]
    }

    #[inline]
    pub fn set_obj_flags(&mut self, h: ObjectHandle, flags: u8) {
        let off = self.obj_off(h) + OFF_FLAGS;
        self.buf[off] = flags;
    }

    #[inline]
    pub fn obj_rom_id(&self, h: ObjectHandle) -> u32 {
        rd_u32(self.buf, self.obj_off(h) + OFF_ROM_ID)
    }

    #[inline]
    pub fn set_obj_rom_id(&mut self, h: ObjectHandle, rom_id: u32) {
        let off = self.obj_off(h) + OFF_ROM_ID;
        wr_u32(self.buf, off, rom_id);
    }

    // --- Slab compactable por deslizamiento ---

    pub fn alloc_slab_block(
        &mut self,
        owner_tag: u8,
        owner_idx: u32,
        payload_len: usize,
        allow_gc: bool,
    ) -> Result<u32, FixedError> {
        self.check_alloc_fault()?;
        let aligned_payload = align_up(payload_len, 8).ok_or(FixedError::OutOfMemory)?;
        let need = BLOCK_HDR_BYTES
            .checked_add(aligned_payload)
            .ok_or(FixedError::OutOfMemory)?;
        // Asegurar alineación a 8 B desde el inicio del slab (12 % 8 == 4, así que pad a 16).
        let block_bytes = align_up(need, 8).ok_or(FixedError::OutOfMemory)?;
        if self.slab_used.saturating_add(block_bytes) > self.layout.slab_len {
            if !allow_gc {
                return Err(FixedError::OutOfMemory);
            }
            self.collect_and_compact();
            if self.slab_used.saturating_add(block_bytes) > self.layout.slab_len {
                return Err(FixedError::OutOfMemory);
            }
        }
        let rel_off = self.slab_used;
        let abs = self.layout.slab_off + rel_off;
        wr_u32(self.buf, abs, owner_tag as u32);
        wr_u32(self.buf, abs + 4, owner_idx);
        wr_u32(self.buf, abs + 8, payload_len as u32);
        self.buf[abs + BLOCK_HDR_BYTES..abs + block_bytes].fill(0);
        self.slab_used += block_bytes;
        if self.slab_used > self.peak_slab_used {
            self.peak_slab_used = self.slab_used;
        }
        Ok(rel_off as u32)
    }

    /// Marca como libre un bloque reemplazado; será reclamado en la compactación.
    #[inline]
    pub fn free_slab_block(&mut self, rel_off: u32) {
        if rel_off == NONE_U32 {
            return;
        }
        let abs = self.layout.slab_off + rel_off as usize;
        if abs + BLOCK_HDR_BYTES <= self.layout.slab_off + self.slab_used {
            wr_u32(self.buf, abs, OWNER_FREE as u32);
            wr_u32(self.buf, abs + 4, NONE_U32);
        }
    }

    #[inline]
    pub fn slab_payload_abs(&self, rel_off: u32) -> usize {
        self.layout.slab_off + rel_off as usize + BLOCK_HDR_BYTES
    }

    pub fn alloc_object(
        &mut self,
        proto: Option<ObjectHandle>,
        kind: FixedObjKind,
    ) -> Result<ObjectHandle, FixedError> {
        self.check_alloc_fault()?;
        if self.free_obj_head == NONE_U32 {
            self.collect_and_compact();
            if self.free_obj_head == NONE_U32 {
                return Err(FixedError::OutOfMemory);
            }
        }
        let idx = self.free_obj_head;
        let off = self.layout.objects_off + (idx as usize) * OBJ_SLOT_BYTES;
        let next = rd_u32(self.buf, off + OFF_PROTO);
        self.buf[off..off + OBJ_SLOT_BYTES].fill(0);
        self.buf[off + OFF_OCCUPIED] = 1;
        self.buf[off + OFF_KIND] = kind as u8;
        self.buf[off + OFF_FLAGS] = OBJ_FLAG_EXTENSIBLE;
        wr_u32(self.buf, off + OFF_PROTO, proto.map_or(NONE_U32, |p| p.0));
        wr_u32(self.buf, off + OFF_PROPS_OFF, NONE_U32);
        wr_u32(self.buf, off + OFF_KIND_OFF, NONE_U32);
        wr_u32(self.buf, off + OFF_KIND_C, NONE_U32);
        wr_u32(self.buf, off + OFF_ROM_ID, NONE_U32);
        wr_val(self.buf, off + OFF_VAL0, Value::UNDEFINED);
        wr_val(self.buf, off + OFF_VAL1, Value::UNDEFINED);
        self.free_obj_head = next;
        self.live_objects += 1;
        Ok(ObjectHandle(idx))
    }

    pub fn alloc_string_raw(
        &mut self,
        is_utf16: bool,
        raw: &[u8],
    ) -> Result<StringHandle, FixedError> {
        if raw.is_empty() && self.str_valid(self.empty_str) {
            return Ok(self.empty_str);
        }
        self.check_alloc_fault()?;
        if self.free_str_head == NONE_U32 {
            self.collect_and_compact();
            if self.free_str_head == NONE_U32 {
                return Err(FixedError::OutOfMemory);
            }
        }
        let slab_rel = if raw.is_empty() {
            NONE_U32
        } else {
            // Primero reservar slab antes de sacar el handle libre para atomicidad.
            let rel = self.alloc_slab_block(OWNER_STRING, self.free_str_head, raw.len(), true)?;
            let dst = self.slab_payload_abs(rel);
            self.buf[dst..dst + raw.len()].copy_from_slice(raw);
            rel
        };
        if self.free_str_head == NONE_U32 {
            self.free_slab_block(slab_rel);
            return Err(FixedError::OutOfMemory);
        }
        let idx = self.free_str_head;
        // Re-vincular owner_idx si GC movió `free_str_head`.
        if slab_rel != NONE_U32 {
            let abs = self.layout.slab_off + slab_rel as usize;
            wr_u32(self.buf, abs + 4, idx);
        }
        let off = self.layout.strings_off + (idx as usize) * STR_SLOT_BYTES;
        let next = rd_u32(self.buf, off + 4);
        self.buf[off] = 1;
        self.buf[off + 1] = u8::from(is_utf16);
        self.buf[off + 2] = 0;
        self.buf[off + 3] = 0;
        let len_units = if is_utf16 { raw.len() / 2 } else { raw.len() };
        wr_u32(self.buf, off + 4, len_units as u32);
        wr_u32(self.buf, off + 8, slab_rel);
        wr_u32(self.buf, off + 12, raw.len() as u32);
        self.free_str_head = next;
        self.live_strings += 1;
        Ok(StringHandle(idx))
    }

    pub fn alloc_string_str(&mut self, s: &str) -> Result<StringHandle, FixedError> {
        if s.is_empty() && self.str_valid(self.empty_str) {
            return Ok(self.empty_str);
        }
        if s.is_ascii() {
            return self.alloc_string_raw(false, s.as_bytes());
        }
        let mut all_latin1 = true;
        let mut l1_len = 0usize;
        let mut u16_len = 0usize;
        for ch in s.chars() {
            if (ch as u32) > 0xFF {
                all_latin1 = false;
            }
            l1_len += 1;
            u16_len += ch.len_utf16();
        }
        let byte_len = if all_latin1 { l1_len } else { u16_len * 2 };
        self.check_alloc_fault()?;
        if self.free_str_head == NONE_U32 {
            self.collect_and_compact();
            if self.free_str_head == NONE_U32 {
                return Err(FixedError::OutOfMemory);
            }
        }
        let rel = self.alloc_slab_block(OWNER_STRING, self.free_str_head, byte_len, true)?;
        let dst = self.slab_payload_abs(rel);
        let mut pos = dst;
        if all_latin1 {
            for ch in s.chars() {
                self.buf[pos] = ch as u8;
                pos += 1;
            }
        } else {
            for ch in s.chars() {
                let mut ubuf = [0u16; 2];
                for &mut u in ch.encode_utf16(&mut ubuf) {
                    let b = u.to_le_bytes();
                    self.buf[pos] = b[0];
                    self.buf[pos + 1] = b[1];
                    pos += 2;
                }
            }
        }
        let idx = self.free_str_head;
        let abs = self.layout.slab_off + rel as usize;
        wr_u32(self.buf, abs + 4, idx);
        let off = self.layout.strings_off + (idx as usize) * STR_SLOT_BYTES;
        let next = rd_u32(self.buf, off + 4);
        self.buf[off] = 1;
        self.buf[off + 1] = u8::from(!all_latin1);
        wr_u32(
            self.buf,
            off + 4,
            if all_latin1 { l1_len } else { u16_len } as u32,
        );
        wr_u32(self.buf, off + 8, rel);
        wr_u32(self.buf, off + 12, byte_len as u32);
        self.free_str_head = next;
        self.live_strings += 1;
        Ok(StringHandle(idx))
    }

    #[inline]
    pub fn str_is_utf16(&self, h: StringHandle) -> bool {
        self.buf[self.str_off(h) + 1] != 0
    }

    #[inline]
    pub fn str_len(&self, h: StringHandle) -> usize {
        rd_u32(self.buf, self.str_off(h) + 4) as usize
    }

    #[inline]
    pub fn str_bytes(&self, h: StringHandle) -> &[u8] {
        let off = self.str_off(h);
        let rel = rd_u32(self.buf, off + 8);
        if rel == NONE_U32 {
            return b"";
        }
        let blen = rd_u32(self.buf, off + 12) as usize;
        let abs = self.slab_payload_abs(rel);
        &self.buf[abs..abs + blen]
    }

    #[inline]
    pub fn str_code_unit(&self, h: StringHandle, idx: usize) -> Option<u16> {
        let is_u16 = self.str_is_utf16(h);
        let bytes = self.str_bytes(h);
        if is_u16 {
            let b = idx.checked_mul(2)?;
            if b + 1 < bytes.len() {
                Some(u16::from_le_bytes([bytes[b], bytes[b + 1]]))
            } else {
                None
            }
        } else {
            bytes.get(idx).map(|&c| c as u16)
        }
    }

    pub fn str_eq(&self, a: StringHandle, b: StringHandle) -> bool {
        let la = self.str_len(a);
        if la != self.str_len(b) {
            return false;
        }
        if self.str_is_utf16(a) == self.str_is_utf16(b) {
            return self.str_bytes(a) == self.str_bytes(b);
        }
        (0..la).all(|i| self.str_code_unit(a, i) == self.str_code_unit(b, i))
    }

    pub fn str_eq_str(&self, h: StringHandle, s: &str) -> bool {
        if !self.str_is_utf16(h) && s.is_ascii() {
            return self.str_bytes(h) == s.as_bytes();
        }
        let len = self.str_len(h);
        let mut idx = 0usize;
        for ch in s.chars() {
            let mut ubuf = [0u16; 2];
            for &mut u in ch.encode_utf16(&mut ubuf) {
                if idx >= len || self.str_code_unit(h, idx) != Some(u) {
                    return false;
                }
                idx += 1;
            }
        }
        idx == len
    }

    pub fn str_concat(
        &mut self,
        a: StringHandle,
        b: StringHandle,
    ) -> Result<StringHandle, FixedError> {
        let la = self.str_len(a);
        let lb = self.str_len(b);
        if la == 0 {
            return Ok(b);
        }
        if lb == 0 {
            return Ok(a);
        }
        let out_u16 = self.str_is_utf16(a) || self.str_is_utf16(b);
        let total_units = la.checked_add(lb).ok_or(FixedError::OutOfMemory)?;
        let byte_len = if out_u16 {
            total_units.checked_mul(2).ok_or(FixedError::OutOfMemory)?
        } else {
            total_units
        };
        // Raíces temporales para sobrevivir al posible GC antes de copiar.
        let mark = self.root_len;
        self.push_root(Value::from_string(a))?;
        if let Err(e) = self.push_root(Value::from_string(b)) {
            self.truncate_roots(mark);
            return Err(e);
        }
        let rel = match self.alloc_slab_block(OWNER_STRING, NONE_U32, byte_len, true) {
            Ok(r) => r,
            Err(e) => {
                self.truncate_roots(mark);
                return Err(e);
            }
        };
        let handle = if self.free_str_head == NONE_U32 {
            self.free_slab_block(rel);
            self.collect_and_compact();
            if self.free_str_head == NONE_U32 {
                self.truncate_roots(mark);
                return Err(FixedError::OutOfMemory);
            }
            match self.alloc_slab_block(OWNER_STRING, self.free_str_head, byte_len, true) {
                Ok(r) => {
                    let h = self.finish_str_concat(a, b, r, out_u16, total_units, byte_len);
                    self.truncate_roots(mark);
                    return h;
                }
                Err(e) => {
                    self.truncate_roots(mark);
                    return Err(e);
                }
            }
        } else {
            self.finish_str_concat(a, b, rel, out_u16, total_units, byte_len)
        };
        self.truncate_roots(mark);
        handle
    }

    fn finish_str_concat(
        &mut self,
        a: StringHandle,
        b: StringHandle,
        rel: u32,
        out_u16: bool,
        total_units: usize,
        byte_len: usize,
    ) -> Result<StringHandle, FixedError> {
        let la = self.str_len(a);
        let lb = self.str_len(b);
        let dst = self.slab_payload_abs(rel);
        let a_u16 = self.str_is_utf16(a);
        let b_u16 = self.str_is_utf16(b);
        let a_rel = rd_u32(self.buf, self.str_off(a) + 8);
        let b_rel = rd_u32(self.buf, self.str_off(b) + 8);
        let a_abs = if a_rel == NONE_U32 {
            0
        } else {
            self.slab_payload_abs(a_rel)
        };
        let b_abs = if b_rel == NONE_U32 {
            0
        } else {
            self.slab_payload_abs(b_rel)
        };

        if !out_u16 {
            self.buf.copy_within(a_abs..a_abs + la, dst);
            self.buf.copy_within(b_abs..b_abs + lb, dst + la);
        } else {
            for i in 0..la {
                let u = if a_u16 {
                    rd_u16(self.buf, a_abs + i * 2)
                } else {
                    self.buf[a_abs + i] as u16
                };
                wr_u16(self.buf, dst + i * 2, u);
            }
            for i in 0..lb {
                let u = if b_u16 {
                    rd_u16(self.buf, b_abs + i * 2)
                } else {
                    self.buf[b_abs + i] as u16
                };
                wr_u16(self.buf, dst + (la + i) * 2, u);
            }
        }

        let idx = self.free_str_head;
        wr_u32(self.buf, self.layout.slab_off + rel as usize + 4, idx);
        let off = self.layout.strings_off + (idx as usize) * STR_SLOT_BYTES;
        let next = rd_u32(self.buf, off + 4);
        self.buf[off] = 1;
        self.buf[off + 1] = u8::from(out_u16);
        wr_u32(self.buf, off + 4, total_units as u32);
        wr_u32(self.buf, off + 8, rel);
        wr_u32(self.buf, off + 12, byte_len as u32);
        self.free_str_head = next;
        self.live_strings += 1;
        Ok(StringHandle(idx))
    }

    pub fn intern_string_handle(&mut self, h: StringHandle) -> Result<AtomId, FixedError> {
        let is_u16 = self.str_is_utf16(h);
        let off = self.str_off(h);
        let rel = rd_u32(self.buf, off + 8);
        let blen = rd_u32(self.buf, off + 12) as usize;
        if blen == 0 || rel == NONE_U32 {
            return Ok(negu_runtime::atom::well_known::EMPTY);
        }
        let mut tmp = [0u8; 256];
        if blen <= tmp.len() {
            let abs = self.slab_payload_abs(rel);
            tmp[..blen].copy_from_slice(&self.buf[abs..abs + blen]);
            return self.intern_atom(is_u16, &tmp[..blen]);
        }
        let abs = self.slab_payload_abs(rel);
        if let Some(id) = self.lookup_atom(is_u16, &self.buf[abs..abs + blen]) {
            return Ok(id);
        }
        self.check_alloc_fault()?;
        if self.dyn_atom_count >= self.cfg.max_dyn_atoms {
            return Err(FixedError::OutOfMemory);
        }
        let end = self
            .atom_bytes_used
            .checked_add(blen)
            .ok_or(FixedError::OutOfMemory)?;
        if end > self.layout.atom_bytes_len {
            return Err(FixedError::OutOfMemory);
        }
        let dst = self.layout.atom_bytes_off + self.atom_bytes_used;
        self.buf.copy_within(abs..abs + blen, dst);
        let hash = if is_u16 {
            hash_utf16_le(&self.buf[dst..dst + blen])
        } else {
            hash_latin1(&self.buf[dst..dst + blen])
        } as u32;
        let d = self.dyn_atom_count;
        let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
        wr_u32(self.buf, e_off, self.atom_bytes_used as u32);
        wr_u32(
            self.buf,
            e_off + 4,
            (blen as u32) | if is_u16 { 0x8000_0000 } else { 0 },
        );
        wr_u32(self.buf, e_off + 8, hash);
        let mask = self.layout.atom_hash_slots - 1;
        let mut pos = (hash as usize) & mask;
        while rd_u32(self.buf, self.layout.atom_hash_off + pos * 4) != NONE_U32 {
            pos = (pos + 1) & mask;
        }
        wr_u32(self.buf, self.layout.atom_hash_off + pos * 4, d as u32);
        self.dyn_atom_count += 1;
        self.atom_bytes_used = end;
        Ok(AtomId((ROM_ATOMS.len() + d) as u32))
    }

    pub fn alloc_string_from_atom(&mut self, id: AtomId) -> Result<StringHandle, FixedError> {
        let idx = id.0 as usize;
        if idx < ROM_ATOMS.len() {
            let s = ROM_ATOMS[idx];
            return self.alloc_string_raw(false, s.as_bytes());
        }
        let d = idx - ROM_ATOMS.len();
        if d >= self.dyn_atom_count {
            return Ok(self.empty_str);
        }
        let e_off = self.layout.atom_entries_off + d * ATOM_ENTRY_BYTES;
        let ab_off = rd_u32(self.buf, e_off) as usize;
        let meta = rd_u32(self.buf, e_off + 4);
        let is_u16 = (meta & 0x8000_0000) != 0;
        let blen = (meta & 0x7fff_ffff) as usize;
        if blen == 0 {
            return Ok(self.empty_str);
        }
        self.check_alloc_fault()?;
        if self.free_str_head == NONE_U32 {
            self.collect_and_compact();
            if self.free_str_head == NONE_U32 {
                return Err(FixedError::OutOfMemory);
            }
        }
        let rel = self.alloc_slab_block(OWNER_STRING, self.free_str_head, blen, true)?;
        let src = self.layout.atom_bytes_off + ab_off;
        let dst = self.slab_payload_abs(rel);
        self.buf.copy_within(src..src + blen, dst);
        let h_idx = self.free_str_head;
        wr_u32(self.buf, self.layout.slab_off + rel as usize + 4, h_idx);
        let off = self.layout.strings_off + (h_idx as usize) * STR_SLOT_BYTES;
        let next = rd_u32(self.buf, off + 4);
        self.buf[off] = 1;
        self.buf[off + 1] = u8::from(is_u16);
        wr_u32(
            self.buf,
            off + 4,
            if is_u16 { blen / 2 } else { blen } as u32,
        );
        wr_u32(self.buf, off + 8, rel);
        wr_u32(self.buf, off + 12, blen as u32);
        self.free_str_head = next;
        self.live_strings += 1;
        Ok(StringHandle(h_idx))
    }

    // --- Propiedades propias en slab ---

    pub fn find_own_prop(
        &self,
        obj: ObjectHandle,
        name: AtomId,
    ) -> Option<(usize, PropertyAttrs, Value)> {
        let off = self.obj_off(obj);
        let rel = rd_u32(self.buf, off + OFF_PROPS_OFF);
        let len = rd_u32(self.buf, off + OFF_PROPS_LEN) as usize;
        if rel == NONE_U32 || len == 0 {
            return None;
        }
        let base = self.slab_payload_abs(rel);
        for i in 0..len {
            let p_off = base + i * PROP_ENTRY_BYTES;
            if rd_u32(self.buf, p_off) == name.0 {
                let attrs = PropertyAttrs(self.buf[p_off + 4]);
                let val = rd_val(self.buf, p_off + 8);
                return Some((i, attrs, val));
            }
        }
        None
    }

    pub fn own_prop_count(&self, obj: ObjectHandle) -> usize {
        rd_u32(self.buf, self.obj_off(obj) + OFF_PROPS_LEN) as usize
    }

    pub fn own_prop_at(
        &self,
        obj: ObjectHandle,
        idx: usize,
    ) -> Option<(AtomId, PropertyAttrs, Value)> {
        let off = self.obj_off(obj);
        let rel = rd_u32(self.buf, off + OFF_PROPS_OFF);
        let len = rd_u32(self.buf, off + OFF_PROPS_LEN) as usize;
        if rel == NONE_U32 || idx >= len {
            return None;
        }
        let p_off = self.slab_payload_abs(rel) + idx * PROP_ENTRY_BYTES;
        Some((
            AtomId(rd_u32(self.buf, p_off)),
            PropertyAttrs(self.buf[p_off + 4]),
            rd_val(self.buf, p_off + 8),
        ))
    }

    pub fn set_own_prop(
        &mut self,
        obj: ObjectHandle,
        name: AtomId,
        val: Value,
        attrs: PropertyAttrs,
        force_define: bool,
    ) -> Result<bool, FixedError> {
        let off = self.obj_off(obj);
        let rel = rd_u32(self.buf, off + OFF_PROPS_OFF);
        let len = rd_u32(self.buf, off + OFF_PROPS_LEN) as usize;
        let cap = rd_u32(self.buf, off + OFF_PROPS_CAP) as usize;
        if rel != NONE_U32 {
            let base = self.slab_payload_abs(rel);
            for i in 0..len {
                let p_off = base + i * PROP_ENTRY_BYTES;
                if rd_u32(self.buf, p_off) == name.0 {
                    let cur_attrs = PropertyAttrs(self.buf[p_off + 4]);
                    if !force_define && !cur_attrs.is_writable() {
                        return Ok(false);
                    }
                    if force_define {
                        self.buf[p_off + 4] = attrs.0;
                    }
                    wr_val(self.buf, p_off + 8, val);
                    return Ok(true);
                }
            }
        }
        if !force_define && (self.buf[off + OFF_FLAGS] & OBJ_FLAG_EXTENSIBLE) == 0 {
            return Ok(false);
        }
        if len < cap && rel != NONE_U32 {
            let p_off = self.slab_payload_abs(rel) + len * PROP_ENTRY_BYTES;
            wr_u32(self.buf, p_off, name.0);
            self.buf[p_off + 4] = attrs.0;
            wr_val(self.buf, p_off + 8, val);
            wr_u32(self.buf, off + OFF_PROPS_LEN, (len + 1) as u32);
            return Ok(true);
        }
        // Raíz temporal para sobrevivir al GC durante el crecimiento de tabla de propiedades.
        let mark = self.root_len;
        self.push_root(Value::from_object(obj))?;
        if let Err(e) = self.push_root(val) {
            self.truncate_roots(mark);
            return Err(e);
        }
        let new_cap = if cap == 0 { 4 } else { cap.saturating_mul(2) };
        let new_bytes = match new_cap.checked_mul(PROP_ENTRY_BYTES) {
            Some(b) => b,
            None => {
                self.truncate_roots(mark);
                return Err(FixedError::OutOfMemory);
            }
        };
        let new_rel = match self.alloc_slab_block(OWNER_OBJ_PROPS, obj.0, new_bytes, true) {
            Ok(r) => r,
            Err(e) => {
                self.truncate_roots(mark);
                return Err(e);
            }
        };
        self.truncate_roots(mark);
        let obj_off = self.obj_off(obj);
        let old_rel = rd_u32(self.buf, obj_off + OFF_PROPS_OFF);
        let old_len = rd_u32(self.buf, obj_off + OFF_PROPS_LEN) as usize;
        if old_rel != NONE_U32 && old_len > 0 {
            let src = self.slab_payload_abs(old_rel);
            let dst = self.slab_payload_abs(new_rel);
            self.buf
                .copy_within(src..src + old_len * PROP_ENTRY_BYTES, dst);
            self.free_slab_block(old_rel);
        }
        let p_off = self.slab_payload_abs(new_rel) + old_len * PROP_ENTRY_BYTES;
        wr_u32(self.buf, p_off, name.0);
        self.buf[p_off + 4] = attrs.0;
        wr_val(self.buf, p_off + 8, val);
        wr_u32(self.buf, obj_off + OFF_PROPS_OFF, new_rel);
        wr_u32(self.buf, obj_off + OFF_PROPS_LEN, (old_len + 1) as u32);
        wr_u32(self.buf, obj_off + OFF_PROPS_CAP, new_cap as u32);
        Ok(true)
    }

    pub fn delete_own_prop(&mut self, obj: ObjectHandle, name: AtomId) -> bool {
        let off = self.obj_off(obj);
        let rel = rd_u32(self.buf, off + OFF_PROPS_OFF);
        let len = rd_u32(self.buf, off + OFF_PROPS_LEN) as usize;
        if rel == NONE_U32 || len == 0 {
            return true;
        }
        let base = self.slab_payload_abs(rel);
        for i in 0..len {
            let p_off = base + i * PROP_ENTRY_BYTES;
            if rd_u32(self.buf, p_off) == name.0 {
                let attrs = PropertyAttrs(self.buf[p_off + 4]);
                if !attrs.is_configurable() {
                    return false;
                }
                if i + 1 < len {
                    let tail_start = base + (i + 1) * PROP_ENTRY_BYTES;
                    let tail_end = base + len * PROP_ENTRY_BYTES;
                    self.buf.copy_within(tail_start..tail_end, p_off);
                }
                wr_u32(self.buf, off + OFF_PROPS_LEN, (len - 1) as u32);
                return true;
            }
        }
        true
    }

    // --- Arrays densos (UnboxedI32 / Compact64) en slab ---

    #[inline]
    pub fn array_len(&self, obj: ObjectHandle) -> usize {
        rd_u32(self.buf, self.obj_off(obj) + OFF_KIND_A) as usize
    }

    #[inline]
    fn array_is_val(&self, obj: ObjectHandle) -> bool {
        (rd_u32(self.buf, self.obj_off(obj) + OFF_KIND_B) & 1) != 0
    }

    #[inline]
    fn array_cap(&self, obj: ObjectHandle) -> usize {
        (rd_u32(self.buf, self.obj_off(obj) + OFF_KIND_B) >> 1) as usize
    }

    pub fn array_get(&self, obj: ObjectHandle, idx: usize) -> Value {
        let len = self.array_len(obj);
        if idx >= len {
            return Value::UNDEFINED;
        }
        let rel = rd_u32(self.buf, self.obj_off(obj) + OFF_KIND_OFF);
        if rel == NONE_U32 {
            return Value::UNDEFINED;
        }
        let base = self.slab_payload_abs(rel);
        if self.array_is_val(obj) {
            let v = rd_val(self.buf, base + idx * 8);
            if v.is_hole() { Value::UNDEFINED } else { v }
        } else {
            Value::from_int32(rd_u32(self.buf, base + idx * 4) as i32)
        }
    }

    pub fn array_has(&self, obj: ObjectHandle, idx: usize) -> bool {
        let len = self.array_len(obj);
        if idx >= len {
            return false;
        }
        if !self.array_is_val(obj) {
            return true;
        }
        let rel = rd_u32(self.buf, self.obj_off(obj) + OFF_KIND_OFF);
        if rel == NONE_U32 {
            return false;
        }
        !rd_val(self.buf, self.slab_payload_abs(rel) + idx * 8).is_hole()
    }

    fn ensure_array_val_cap(
        &mut self,
        obj: ObjectHandle,
        min_cap: usize,
    ) -> Result<(), FixedError> {
        let is_val = self.array_is_val(obj);
        let cur_cap = self.array_cap(obj);
        if is_val && cur_cap >= min_cap {
            return Ok(());
        }
        let mark = self.root_len;
        self.push_root(Value::from_object(obj))?;
        let new_cap = cur_cap.saturating_mul(2).max(4).max(min_cap);
        let bytes = match new_cap.checked_mul(8) {
            Some(b) => b,
            None => {
                self.truncate_roots(mark);
                return Err(FixedError::OutOfMemory);
            }
        };
        let new_rel = match self.alloc_slab_block(OWNER_OBJ_ARRAY_VAL, obj.0, bytes, true) {
            Ok(r) => r,
            Err(e) => {
                self.truncate_roots(mark);
                return Err(e);
            }
        };
        self.truncate_roots(mark);
        let off = self.obj_off(obj);
        let old_rel = rd_u32(self.buf, off + OFF_KIND_OFF);
        let len = rd_u32(self.buf, off + OFF_KIND_A) as usize;
        let old_is_val = (rd_u32(self.buf, off + OFF_KIND_B) & 1) != 0;
        let dst = self.slab_payload_abs(new_rel);
        for i in 0..new_cap {
            wr_val(self.buf, dst + i * 8, Value::HOLE);
        }
        if old_rel != NONE_U32 && len > 0 {
            let src = self.slab_payload_abs(old_rel);
            if old_is_val {
                self.buf.copy_within(src..src + len * 8, dst);
            } else {
                for i in 0..len {
                    let n = rd_u32(self.buf, src + i * 4) as i32;
                    wr_val(self.buf, dst + i * 8, Value::from_int32(n));
                }
            }
            self.free_slab_block(old_rel);
        }
        wr_u32(self.buf, off + OFF_KIND_OFF, new_rel);
        wr_u32(self.buf, off + OFF_KIND_B, ((new_cap as u32) << 1) | 1);
        Ok(())
    }

    pub fn array_set(
        &mut self,
        obj: ObjectHandle,
        idx: usize,
        val: Value,
    ) -> Result<(), FixedError> {
        let len = self.array_len(obj);
        let is_val = self.array_is_val(obj);
        if !is_val && idx <= len {
            if let Some(n) = val.as_int32() {
                let cap = self.array_cap(obj);
                if idx == len && len == cap {
                    let mark = self.root_len;
                    self.push_root(Value::from_object(obj))?;
                    let new_cap = cap.saturating_mul(2).max(4);
                    let bytes = new_cap.checked_mul(4).ok_or_else(|| {
                        self.truncate_roots(mark);
                        FixedError::OutOfMemory
                    })?;
                    let new_rel =
                        match self.alloc_slab_block(OWNER_OBJ_ARRAY_I32, obj.0, bytes, true) {
                            Ok(r) => r,
                            Err(e) => {
                                self.truncate_roots(mark);
                                return Err(e);
                            }
                        };
                    self.truncate_roots(mark);
                    let off = self.obj_off(obj);
                    let old_rel = rd_u32(self.buf, off + OFF_KIND_OFF);
                    if old_rel != NONE_U32 && len > 0 {
                        let src = self.slab_payload_abs(old_rel);
                        let dst = self.slab_payload_abs(new_rel);
                        self.buf.copy_within(src..src + len * 4, dst);
                        self.free_slab_block(old_rel);
                    }
                    wr_u32(self.buf, off + OFF_KIND_OFF, new_rel);
                    wr_u32(self.buf, off + OFF_KIND_B, (new_cap as u32) << 1);
                }
                let off = self.obj_off(obj);
                let rel = rd_u32(self.buf, off + OFF_KIND_OFF);
                wr_u32(self.buf, self.slab_payload_abs(rel) + idx * 4, n as u32);
                if idx == len {
                    wr_u32(self.buf, off + OFF_KIND_A, (len + 1) as u32);
                }
                return Ok(());
            }
        }
        let mark = self.root_len;
        self.push_root(val)?;
        let r = self.ensure_array_val_cap(obj, idx.saturating_add(1));
        self.truncate_roots(mark);
        r?;
        let off = self.obj_off(obj);
        let rel = rd_u32(self.buf, off + OFF_KIND_OFF);
        wr_val(self.buf, self.slab_payload_abs(rel) + idx * 8, val);
        if idx >= self.array_len(obj) {
            wr_u32(self.buf, off + OFF_KIND_A, (idx + 1) as u32);
        }
        Ok(())
    }

    pub fn array_push(&mut self, obj: ObjectHandle, val: Value) -> Result<usize, FixedError> {
        let len = self.array_len(obj);
        self.array_set(obj, len, val)?;
        Ok(len + 1)
    }

    pub fn array_pop(&mut self, obj: ObjectHandle) -> Value {
        let len = self.array_len(obj);
        if len == 0 {
            return Value::UNDEFINED;
        }
        let v = self.array_get(obj, len - 1);
        wr_u32(self.buf, self.obj_off(obj) + OFF_KIND_A, (len - 1) as u32);
        v
    }

    pub fn array_truncate(&mut self, obj: ObjectHandle, new_len: usize) {
        let cur = self.array_len(obj);
        if new_len < cur {
            wr_u32(self.buf, self.obj_off(obj) + OFF_KIND_A, new_len as u32);
        }
    }

    pub fn array_set_len(&mut self, obj: ObjectHandle, new_len: usize) -> Result<bool, FixedError> {
        if (self.obj_flags(obj) & OBJ_FLAG_ARRAY_LEN_RO) != 0 {
            return Ok(new_len == self.array_len(obj));
        }
        let cur = self.array_len(obj);
        if new_len <= cur {
            self.array_truncate(obj, new_len);
            return Ok(true);
        }
        self.ensure_array_val_cap(obj, new_len)?;
        wr_u32(self.buf, self.obj_off(obj) + OFF_KIND_A, new_len as u32);
        Ok(true)
    }

    // --- GC preciso + compactación por deslizamiento (0 `alloc`, 0 fragmentación) ---

    #[inline]
    fn bit_get(&self, base: usize, idx: usize) -> bool {
        (self.buf[base + (idx >> 3)] & (1 << (idx & 7))) != 0
    }

    #[inline]
    fn bit_set(&mut self, base: usize, idx: usize) -> bool {
        let off = base + (idx >> 3);
        let mask = 1 << (idx & 7);
        let was = (self.buf[off] & mask) != 0;
        self.buf[off] |= mask;
        !was
    }

    #[inline]
    fn mark_val(&mut self, v: Value, wl_len: &mut usize) {
        if let Some(h) = v.as_object() {
            let idx = h.0 as usize;
            if idx < self.cfg.max_objects && self.bit_set(self.layout.obj_marks_off, idx) {
                wr_u32(self.buf, self.layout.worklist_off + *wl_len * 4, h.0);
                *wl_len += 1;
            }
        } else if let Some(sh) = v.as_string() {
            let idx = sh.0 as usize;
            if idx < self.cfg.max_strings {
                let _ = self.bit_set(self.layout.str_marks_off, idx);
            }
        }
    }

    pub fn collect_and_compact(&mut self) -> usize {
        let before_live = self.live_objects + self.live_strings;
        let om_len = self.cfg.max_objects.div_ceil(8);
        let sm_len = self.cfg.max_strings.div_ceil(8);
        self.buf[self.layout.obj_marks_off..self.layout.obj_marks_off + om_len].fill(0);
        self.buf[self.layout.str_marks_off..self.layout.str_marks_off + sm_len].fill(0);
        let mut wl_len = 0usize;

        // 1. Raíces intrínsecas esenciales.
        let intrinsics = [
            self.global_obj,
            self.object_proto,
            self.function_proto,
            self.array_proto,
            self.string_proto,
            self.number_proto,
            self.boolean_proto,
            self.error_proto,
            self.type_error_proto,
            self.range_error_proto,
            self.syntax_error_proto,
            self.reference_error_proto,
            self.object_ctor,
            self.array_ctor,
            self.string_ctor,
            self.number_ctor,
            self.boolean_ctor,
            self.function_ctor,
            self.math_obj,
            self.json_obj,
            self.error_ctor,
            self.type_error_ctor,
            self.range_error_ctor,
            self.syntax_error_ctor,
            self.reference_error_ctor,
        ];
        for h in intrinsics {
            if self.obj_valid(h) {
                self.mark_val(Value::from_object(h), &mut wl_len);
            }
        }
        if self.str_valid(self.empty_str) {
            self.mark_val(Value::from_string(self.empty_str), &mut wl_len);
        }

        // 2. Estado de ejecución y pila de raíces.
        self.mark_val(self.acc, &mut wl_len);
        self.mark_val(self.temp, &mut wl_len);
        if self.has_last_thrown {
            self.mark_val(self.last_thrown, &mut wl_len);
        }
        self.mark_val(self.native_new_target, &mut wl_len);
        for i in 0..self.root_len {
            let v = rd_val(self.buf, self.layout.roots_off + i * 8);
            self.mark_val(v, &mut wl_len);
        }
        for i in 0..self.frame_len {
            let f = self.frame_off(i);
            let reg_base = rd_u32(self.buf, f + 12) as usize;
            let frame_size = rd_u32(self.buf, f + 16) as usize;
            for r in 0..frame_size {
                let v = self.get_reg(reg_base + r);
                self.mark_val(v, &mut wl_len);
            }
            let closure = rd_u32(self.buf, f + 20);
            if closure != NONE_U32 {
                self.mark_val(Value::from_object(ObjectHandle(closure)), &mut wl_len);
            }
            let this_v = rd_val(self.buf, f + 24);
            self.mark_val(this_v, &mut wl_len);
            let nt = rd_val(self.buf, f + 32);
            self.mark_val(nt, &mut wl_len);
            let cobj = rd_u32(self.buf, f + 40);
            if cobj != NONE_U32 {
                self.mark_val(Value::from_object(ObjectHandle(cobj)), &mut wl_len);
            }
            let pval = rd_val(self.buf, f + 48);
            self.mark_val(pval, &mut wl_len);
        }
        for i in 0..self.iter_len {
            let it = self.iter_off(i);
            let kind = self.buf[it];
            let handle = rd_u32(self.buf, it + 4);
            if kind == ITER_KEYS || kind == ITER_ARRAY || kind == ITER_CUSTOM {
                if handle != NONE_U32 {
                    self.mark_val(Value::from_object(ObjectHandle(handle)), &mut wl_len);
                }
            } else if kind == ITER_STRING && handle != NONE_U32 {
                self.mark_val(Value::from_string(StringHandle(handle)), &mut wl_len);
            }
            let next_fn = rd_val(self.buf, it + 16);
            self.mark_val(next_fn, &mut wl_len);
        }
        // Constantes de cadena de los módulos instalados activos.
        for s in 0..self.cfg.max_modules {
            let m = self.module_off(s);
            if self.buf[m] == 0 {
                continue;
            }
            let sc_rel = rd_u32(self.buf, m + 16);
            let c_cnt = rd_u32(self.buf, m + 20) as usize;
            if sc_rel != NONE_U32 && c_cnt > 0 {
                let abs = self.slab_payload_abs(sc_rel);
                for k in 0..c_cnt {
                    let sh = rd_u32(self.buf, abs + k * 4);
                    if sh != NONE_U32 {
                        self.mark_val(Value::from_string(StringHandle(sh)), &mut wl_len);
                    }
                }
            }
        }

        // 3. Cierre transitivo iterativo (imposible desbordar `worklist`).
        while wl_len > 0 {
            wl_len -= 1;
            let idx = rd_u32(self.buf, self.layout.worklist_off + wl_len * 4) as usize;
            let off = self.layout.objects_off + idx * OBJ_SLOT_BYTES;
            if self.buf[off + OFF_OCCUPIED] == 0 {
                continue;
            }
            let proto = rd_u32(self.buf, off + OFF_PROTO);
            if proto != NONE_U32 {
                self.mark_val(Value::from_object(ObjectHandle(proto)), &mut wl_len);
            }
            let props_rel = rd_u32(self.buf, off + OFF_PROPS_OFF);
            let props_len = rd_u32(self.buf, off + OFF_PROPS_LEN) as usize;
            if props_rel != NONE_U32 && props_len > 0 {
                let base = self.slab_payload_abs(props_rel);
                for i in 0..props_len {
                    let v = rd_val(self.buf, base + i * PROP_ENTRY_BYTES + 8);
                    self.mark_val(v, &mut wl_len);
                }
            }
            let kind = FixedObjKind::from_u8(self.buf[off + OFF_KIND]);
            match kind {
                FixedObjKind::Array => {
                    let len = rd_u32(self.buf, off + OFF_KIND_A) as usize;
                    let is_val = (rd_u32(self.buf, off + OFF_KIND_B) & 1) != 0;
                    let rel = rd_u32(self.buf, off + OFF_KIND_OFF);
                    if is_val && rel != NONE_U32 {
                        let base = self.slab_payload_abs(rel);
                        for i in 0..len {
                            let v = rd_val(self.buf, base + i * 8);
                            self.mark_val(v, &mut wl_len);
                        }
                    }
                }
                FixedObjKind::Function => {
                    let ucnt = rd_u32(self.buf, off + OFF_KIND_D) as usize;
                    let rel = rd_u32(self.buf, off + OFF_KIND_OFF);
                    if rel != NONE_U32 {
                        let base = self.slab_payload_abs(rel);
                        for i in 0..ucnt {
                            let v = rd_val(self.buf, base + i * 8);
                            self.mark_val(v, &mut wl_len);
                        }
                    }
                }
                FixedObjKind::Error => {
                    let msg = rd_u32(self.buf, off + OFF_KIND_A);
                    if msg != NONE_U32 {
                        self.mark_val(Value::from_string(StringHandle(msg)), &mut wl_len);
                    }
                    let stk = rd_u32(self.buf, off + OFF_KIND_C);
                    if stk != NONE_U32 {
                        self.mark_val(Value::from_string(StringHandle(stk)), &mut wl_len);
                    }
                }
                FixedObjKind::Upvalue | FixedObjKind::PrimitiveWrapper => {
                    let v = rd_val(self.buf, off + OFF_VAL0);
                    self.mark_val(v, &mut wl_len);
                }
                FixedObjKind::Accessor => {
                    let g = rd_val(self.buf, off + OFF_VAL0);
                    let s = rd_val(self.buf, off + OFF_VAL1);
                    self.mark_val(g, &mut wl_len);
                    self.mark_val(s, &mut wl_len);
                }
                FixedObjKind::BoundFunction => {
                    let tgt = rd_u32(self.buf, off + OFF_KIND_A);
                    if tgt != NONE_U32 {
                        self.mark_val(Value::from_object(ObjectHandle(tgt)), &mut wl_len);
                    }
                    let tv = rd_val(self.buf, off + OFF_VAL0);
                    self.mark_val(tv, &mut wl_len);
                    let argc = rd_u32(self.buf, off + OFF_KIND_B) as usize;
                    let rel = rd_u32(self.buf, off + OFF_KIND_OFF);
                    if rel != NONE_U32 {
                        let base = self.slab_payload_abs(rel);
                        for i in 0..argc {
                            let v = rd_val(self.buf, base + i * 8);
                            self.mark_val(v, &mut wl_len);
                        }
                    }
                }
                FixedObjKind::Ordinary | FixedObjKind::NativeFn | FixedObjKind::HostFn => {}
            }
        }

        // 4. Barrido de handles + marcado de bloques muertos en slab.
        let mut free_obj = NONE_U32;
        let mut live_objs = 0usize;
        for i in (0..self.cfg.max_objects).rev() {
            let off = self.layout.objects_off + i * OBJ_SLOT_BYTES;
            if self.buf[off + OFF_OCCUPIED] != 0 && self.bit_get(self.layout.obj_marks_off, i) {
                live_objs += 1;
            } else {
                if self.buf[off + OFF_OCCUPIED] != 0 {
                    let p_rel = rd_u32(self.buf, off + OFF_PROPS_OFF);
                    let k_rel = rd_u32(self.buf, off + OFF_KIND_OFF);
                    self.free_slab_block(p_rel);
                    self.free_slab_block(k_rel);
                    self.buf[off + OFF_OCCUPIED] = 0;
                }
                wr_u32(self.buf, off + OFF_PROTO, free_obj);
                free_obj = i as u32;
            }
        }
        self.free_obj_head = free_obj;
        self.live_objects = live_objs;

        let mut free_str = NONE_U32;
        let mut live_strs = 0usize;
        for i in (0..self.cfg.max_strings).rev() {
            let off = self.layout.strings_off + i * STR_SLOT_BYTES;
            if self.buf[off] != 0 && self.bit_get(self.layout.str_marks_off, i) {
                live_strs += 1;
            } else {
                if self.buf[off] != 0 {
                    let s_rel = rd_u32(self.buf, off + 8);
                    self.free_slab_block(s_rel);
                    self.buf[off] = 0;
                }
                wr_u32(self.buf, off + 4, free_str);
                free_str = i as u32;
            }
        }
        self.free_str_head = free_str;
        self.live_strings = live_strs;

        // 5. Compactación por deslizamiento seguro (`copy_within`, 0 fragmentación).
        let mut read = 0usize;
        let mut write = 0usize;
        while read < self.slab_used {
            let abs = self.layout.slab_off + read;
            let tag = rd_u32(self.buf, abs) as u8;
            let owner = rd_u32(self.buf, abs + 4);
            let payload_len = rd_u32(self.buf, abs + 8) as usize;
            let aligned_payload = (payload_len + 7) & !7;
            let block_bytes = (BLOCK_HDR_BYTES + aligned_payload + 7) & !7;
            if tag != OWNER_FREE && owner != NONE_U32 {
                if write != read {
                    let dst = self.layout.slab_off + write;
                    self.buf.copy_within(abs..abs + block_bytes, dst);
                    let new_rel = write as u32;
                    match tag {
                        OWNER_STRING => {
                            let off = self.layout.strings_off + (owner as usize) * STR_SLOT_BYTES;
                            wr_u32(self.buf, off + 8, new_rel);
                        }
                        OWNER_OBJ_PROPS => {
                            let off = self.layout.objects_off + (owner as usize) * OBJ_SLOT_BYTES;
                            wr_u32(self.buf, off + OFF_PROPS_OFF, new_rel);
                        }
                        OWNER_OBJ_ARRAY_I32 | OWNER_OBJ_ARRAY_VAL | OWNER_OBJ_UPVALS
                        | OWNER_OBJ_BOUND => {
                            let off = self.layout.objects_off + (owner as usize) * OBJ_SLOT_BYTES;
                            wr_u32(self.buf, off + OFF_KIND_OFF, new_rel);
                        }
                        OWNER_MOD_ATOM_MAP => {
                            let off =
                                self.layout.modules_off + (owner as usize) * MODULE_SLOT_BYTES;
                            wr_u32(self.buf, off + 8, new_rel);
                        }
                        OWNER_MOD_STR_CONSTS => {
                            let off =
                                self.layout.modules_off + (owner as usize) * MODULE_SLOT_BYTES;
                            wr_u32(self.buf, off + 16, new_rel);
                        }
                        _ => {}
                    }
                }
                write += block_bytes;
            }
            read += block_bytes;
        }
        self.slab_used = write;
        self.gc_cycles = self.gc_cycles.saturating_add(1);
        before_live.saturating_sub(live_objs + live_strs)
    }
}

/// Escritor acotado sobre el búfer de error pre-reservado (sin `alloc`).
pub struct FixedErrWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
    truncated: bool,
}

impl FixedErrWriter<'_> {
    pub fn finish(self) -> (u16, bool) {
        (self.len as u16, self.truncated)
    }
}

impl fmt::Write for FixedErrWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        let rem = self.buf.len().saturating_sub(self.len);
        if bytes.len() <= rem {
            self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
        } else {
            // Retroceder para mantener frontera UTF-8 válida.
            let mut take = rem;
            while take > 0 && !s.is_char_boundary(take) {
                take -= 1;
            }
            self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
            self.len += take;
            self.truncated = true;
        }
        Ok(())
    }
}

/// Formatea un `f64` al estilo ECMAScript en un búfer de bytes sin `alloc`.
pub fn format_f64_into(n: f64, out: &mut [u8]) -> usize {
    struct SliceWriter<'a> {
        out: &'a mut [u8],
        pos: usize,
    }
    impl fmt::Write for SliceWriter<'_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            let b = s.as_bytes();
            let take = b.len().min(self.out.len().saturating_sub(self.pos));
            self.out[self.pos..self.pos + take].copy_from_slice(&b[..take]);
            self.pos += take;
            Ok(())
        }
    }
    use fmt::Write;
    let mut w = SliceWriter { out, pos: 0 };
    if n.is_nan() {
        let _ = w.write_str("NaN");
    } else if n.is_infinite() {
        let _ = w.write_str(if n.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        });
    } else if n == 0.0 {
        let _ = w.write_str("0");
    } else {
        let abs = n.abs();
        if !(1e-6..1e21).contains(&abs) {
            let mut tmp = [0u8; 64];
            let mut tw = SliceWriter {
                out: &mut tmp,
                pos: 0,
            };
            let _ = write!(tw, "{n:e}");
            let tlen = tw.pos;
            let s = core::str::from_utf8(&tmp[..tlen]).unwrap_or("0");
            if let Some((mant, exp)) = s.split_once('e') {
                let _ = w.write_str(mant);
                let _ = w.write_str("e");
                if !exp.starts_with('-') {
                    let _ = w.write_str("+");
                }
                let _ = w.write_str(exp);
            } else {
                let _ = w.write_str(s);
            }
        } else {
            let _ = write!(w, "{n}");
        }
    }
    w.pos
}
