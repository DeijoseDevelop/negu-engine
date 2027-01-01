//! Heap administrado sobre handles indexados (`handle_raw`, `ADR-0006`) y
//! recolector de basura Mark-and-Sweep preciso e iterativo (`ADR-0009`).

extern crate alloc;

use crate::ordered::OrderedCollection;
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;

use alloc::string::ToString;
use alloc::vec::Vec;
use core::sync::atomic::AtomicU8;

use negu_runtime::{
    AtomId, AtomTable, BigIntHandle, INLINE_SLOTS, JsBigInt, JsErrorKind, JsString, ObjectHandle,
    PropertyAttrs, ShapeId, ShapeTable, StringHandle, Value,
};

use crate::roots::{CombinedRoots, TraceRoots, Tracer, bitset_get, bitset_set};

const OBJECT_HEADER_BYTES: usize = core::mem::size_of::<HeapObject>();
const STRING_HEADER_BYTES: usize = 24;
const BIGINT_HEADER_BYTES: usize = 24;
const CONS_NODE_BYTES: usize = 24;
const CONS_MIN_LEN: usize = 32;
// En 64 bits caben longitud, handle, ocupación y diez bytes en el espacio de un Vec.
const TAIL_BYTES: usize = 10;
const SPARSE_ARRAY_MIN_LEN: usize = 1024;
const SPARSE_ARRAY_ENTRY_BYTES: usize = 24;

/// Tipo elemental de una vista `TypedArray` (capa 2, `ADR-0022`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedArrayKind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

impl TypedArrayKind {
    #[inline]
    pub const fn byte_width(self) -> usize {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 | Self::BigInt64 | Self::BigUint64 => 8,
        }
    }

    #[inline]
    pub const fn is_bigint(self) -> bool {
        matches!(self, Self::BigInt64 | Self::BigUint64)
    }

    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8Array",
            Self::Uint8 => "Uint8Array",
            Self::Uint8Clamped => "Uint8ClampedArray",
            Self::Int16 => "Int16Array",
            Self::Uint16 => "Uint16Array",
            Self::Int32 => "Int32Array",
            Self::Uint32 => "Uint32Array",
            Self::Float32 => "Float32Array",
            Self::Float64 => "Float64Array",
            Self::BigInt64 => "BigInt64Array",
            Self::BigUint64 => "BigUint64Array",
        }
    }
}

/// Entrada de cadena administrada: plana (`Flat`) o nodo rope diferido (`Cons`)
/// para concatenación `O(1)` y aplanado iterativo en `ADR-0020`.
#[derive(Clone, Debug)]
enum StringEntry {
    Tail {
        left: StringHandle,
        bytes: [u8; TAIL_BYTES],
        used: u8,
        len: usize,
    },
    Flat(JsString),
    Cons {
        left: StringHandle,
        right: StringHandle,
        len: usize,
        latin1: bool,
    },
}

impl StringEntry {
    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Flat(s) => s.len(),
            Self::Tail { len, .. } | Self::Cons { len, .. } => *len,
        }
    }

    #[inline]
    fn is_latin1(&self) -> bool {
        match self {
            Self::Flat(s) => s.is_latin1(),
            Self::Tail { .. } => true,
            Self::Cons { latin1, .. } => *latin1,
        }
    }

    #[inline]
    fn byte_cost(&self) -> usize {
        match self {
            Self::Flat(s) => s.byte_len(),
            Self::Tail { .. } | Self::Cons { .. } => CONS_NODE_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GcError {
    OutOfMemory,
    InvalidHandle,
    HandleTableExhausted,
    InvalidPrototype,
}

#[derive(Clone, Copy, Debug)]
pub struct HeapConfig {
    pub heap_limit_bytes: usize,
    pub initial_gc_threshold: usize,
    pub growth_factor_pct: usize,
}

impl Default for HeapConfig {
    fn default() -> Self {
        Self {
            heap_limit_bytes: 64 * 1024 * 1024,
            initial_gc_threshold: 384 * 1024,
            growth_factor_pct: 200,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapStats {
    pub allocated_bytes: usize,
    pub peak_bytes: usize,
    pub live_objects: usize,
    pub live_strings: usize,
    pub collections: u64,
    pub bytes_reclaimed: u64,
    pub handle_capacity: usize,
    pub free_handles: usize,
}

/// Categoría contable de asignaciones del heap (`J3`, `ADR-0078`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum AllocCategory {
    Ordinary = 0,
    Array = 1,
    String = 2,
    Rope = 3,
    Function = 4,
    ClosureUpvalue = 5,
    BigInt = 6,
    Buffer = 7,
    Collection = 8,
    RegExp = 9,
    PromiseOrGenerator = 10,
    Shape = 11,
    Overflow = 12,
    Other = 13,
}

impl AllocCategory {
    pub const COUNT: usize = 14;

    pub const fn name(self) -> &'static str {
        match self {
            Self::Ordinary => "ordinary",
            Self::Array => "array",
            Self::String => "string",
            Self::Rope => "rope",
            Self::Function => "function",
            Self::ClosureUpvalue => "closure_upvalue",
            Self::BigInt => "bigint",
            Self::Buffer => "buffer",
            Self::Collection => "collection",
            Self::RegExp => "regexp",
            Self::PromiseOrGenerator => "promise_or_generator",
            Self::Shape => "shape",
            Self::Overflow => "overflow",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocCategoryStats {
    pub count: u64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocationSummary {
    pub categories: [AllocCategoryStats; AllocCategory::COUNT],
    pub total_allocs: u64,
    pub total_bytes: u64,
}

impl AllocationSummary {
    #[inline]
    pub fn get(&self, cat: AllocCategory) -> AllocCategoryStats {
        self.categories[cat as usize]
    }

    #[inline]
    fn record(&mut self, cat: AllocCategory, bytes: usize) {
        let entry = &mut self.categories[cat as usize];
        entry.count = entry.count.saturating_add(1);
        entry.bytes = entry.bytes.saturating_add(bytes as u64);
        self.total_allocs = self.total_allocs.saturating_add(1);
        self.total_bytes = self.total_bytes.saturating_add(bytes as u64);
    }
}

/// Estadísticas detalladas de un ciclo individual de recolección (`ADR-0030`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcCycleStats {
    pub cycle: u64,
    pub before_bytes: usize,
    pub after_bytes: usize,
    pub reclaimed_bytes: usize,
    pub live_objects: usize,
    pub live_strings: usize,
    pub ephemeron_passes: u32,
    pub pause_us: u64,
}

/// Instantánea estructurada de diagnóstico del heap (`ADR-0030`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapDiagnostics {
    pub indirect_storage_bytes: usize,
    pub last_cycle: Option<GcCycleStats>,
    pub total_collections: u64,
    pub total_reclaimed_bytes: u64,
    pub allocated_bytes: usize,
    pub peak_bytes: usize,
    pub live_objects: usize,
    pub live_strings: usize,
    pub shapes_count: usize,
    pub handle_capacity: usize,
    pub free_handles: usize,
}

#[cfg(feature = "gc-cohort-stats")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CohortCategoryStats {
    pub young_total: u64,
    pub young_survived: u64,
    pub old_total: u64,
    pub old_survived: u64,
}

#[cfg(feature = "gc-cohort-stats")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CohortCycleSample {
    pub cycle: u64,
    pub young_objs_total: u64,
    pub young_objs_survived: u64,
    pub old_objs_total: u64,
    pub old_objs_survived: u64,
    pub young_strs_total: u64,
    pub young_strs_survived: u64,
    pub old_strs_total: u64,
    pub old_strs_survived: u64,
    pub pause_us: u64,
    pub reclaimed_bytes: usize,
    pub before_bytes: usize,
    pub after_bytes: usize,
    pub ephemeron_passes: u32,
}

#[cfg(feature = "gc-cohort-stats")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CohortStats {
    pub cycles: Vec<CohortCycleSample>,
    pub by_category: [CohortCategoryStats; AllocCategory::COUNT],
    pub young_str_total: u64,
    pub young_str_survived: u64,
    pub old_str_total: u64,
    pub old_str_survived: u64,
    pub total_ref_writes: u64,
    pub old_to_young_writes: u64,
    pub old_to_old_writes: u64,
    pub young_to_any_writes: u64,
}

/// Almacenamiento interno de arrays densos y dispersos (con ruta `UnboxedI32`
/// conforme a la evidencia de `ADR-0006`).
#[derive(Clone, Debug)]
pub enum ArrayStorage {
    UnboxedI32(Vec<i32>),
    Compact64(Vec<Value>),
    Sparse {
        len: u32,
        entries: BTreeMap<u32, Value>,
    },
}

impl ArrayStorage {
    pub fn empty() -> Self {
        Self::UnboxedI32(Vec::new())
    }

    pub fn len(&self) -> usize {
        match self {
            Self::UnboxedI32(v) => v.len(),
            Self::Compact64(v) => v.len(),
            Self::Sparse { len, .. } => *len as usize,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn has(&self, index: usize) -> bool {
        match self {
            Self::Sparse { entries, .. } => u32::try_from(index)
                .ok()
                .and_then(|k| entries.get(&k))
                .is_some_and(|v| !v.is_hole()),
            _ => index < self.len() && !self.get(index).is_hole(),
        }
    }
    pub fn get(&self, index: usize) -> Value {
        match self {
            Self::UnboxedI32(v) => v
                .get(index)
                .map(|&n| Value::from_int32(n))
                .unwrap_or(Value::UNDEFINED),
            Self::Compact64(v) => v.get(index).copied().unwrap_or(Value::UNDEFINED),
            Self::Sparse { entries, .. } => u32::try_from(index)
                .ok()
                .and_then(|k| entries.get(&k).copied())
                .unwrap_or(Value::UNDEFINED),
        }
    }

    pub fn byte_len(&self) -> usize {
        match self {
            Self::UnboxedI32(v) => v.len() * core::mem::size_of::<i32>(),
            Self::Compact64(v) => v.len() * core::mem::size_of::<Value>(),
            Self::Sparse { entries, .. } => entries.len() * SPARSE_ARRAY_ENTRY_BYTES,
        }
    }

    fn promote_to_compact64(&mut self) -> Result<(), GcError> {
        if let Self::UnboxedI32(ints) = self {
            let mut vals = Vec::new();
            vals.try_reserve(ints.len())
                .map_err(|_| GcError::OutOfMemory)?;
            for &n in ints.iter() {
                vals.push(Value::from_int32(n));
            }
            *self = Self::Compact64(vals);
        }
        Ok(())
    }

    fn maybe_transition_sparse(&mut self, target_len: usize) {
        if target_len <= SPARSE_ARRAY_MIN_LEN {
            return;
        }
        let non_empty = match self {
            Self::UnboxedI32(v) => v.len(),
            Self::Compact64(v) => v.iter().filter(|v| !v.is_hole()).count(),
            Self::Sparse { .. } => return,
        };
        if non_empty.saturating_mul(4) < target_len {
            let mut entries = BTreeMap::new();
            match self {
                Self::UnboxedI32(v) => {
                    for (i, &n) in v.iter().enumerate() {
                        entries.insert(i as u32, Value::from_int32(n));
                    }
                }
                Self::Compact64(v) => {
                    for (i, &val) in v.iter().enumerate() {
                        if !val.is_hole() {
                            entries.insert(i as u32, val);
                        }
                    }
                }
                Self::Sparse { .. } => {}
            }
            *self = Self::Sparse {
                len: target_len as u32,
                entries,
            };
        }
    }

    pub fn push(&mut self, value: Value) -> Result<isize, GcError> {
        let before = self.byte_len();
        match self {
            Self::UnboxedI32(v) => {
                if let Some(i) = value.as_int32() {
                    v.try_reserve(1).map_err(|_| GcError::OutOfMemory)?;
                    v.push(i);
                } else {
                    self.promote_to_compact64()?;
                    return self.push(value);
                }
            }
            Self::Compact64(v) => {
                v.try_reserve(1).map_err(|_| GcError::OutOfMemory)?;
                v.push(value);
            }
            Self::Sparse { len, entries } => {
                let idx = *len;
                *len = len.checked_add(1).ok_or(GcError::OutOfMemory)?;
                if !value.is_hole() {
                    entries.insert(idx, value);
                }
            }
        }
        Ok(self.byte_len() as isize - before as isize)
    }

    pub fn pop(&mut self) -> (Value, isize) {
        let before = self.byte_len();
        let val = match self {
            Self::UnboxedI32(v) => v.pop().map(Value::from_int32).unwrap_or(Value::UNDEFINED),
            Self::Compact64(v) => v.pop().unwrap_or(Value::UNDEFINED),
            Self::Sparse { len, entries } => {
                if *len == 0 {
                    Value::UNDEFINED
                } else {
                    *len -= 1;
                    entries.remove(len).unwrap_or(Value::UNDEFINED)
                }
            }
        };
        (val, self.byte_len() as isize - before as isize)
    }

    pub fn estimate_set_delta(&self, index: usize, value: Value) -> usize {
        let cur_len = self.len();
        if index < cur_len {
            if matches!(self, Self::UnboxedI32(_)) && value.as_int32().is_none() {
                return cur_len.saturating_mul(core::mem::size_of::<i32>());
            }
            if let Self::Sparse { entries, .. } = self {
                let k = index as u32;
                if !entries.contains_key(&k) && !value.is_hole() {
                    return SPARSE_ARRAY_ENTRY_BYTES;
                }
            }
            return 0;
        }
        let target_len = index.saturating_add(1);
        if target_len > SPARSE_ARRAY_MIN_LEN {
            return match self {
                Self::Sparse { .. } => {
                    if value.is_hole() {
                        0
                    } else {
                        SPARSE_ARRAY_ENTRY_BYTES
                    }
                }
                _ => {
                    if value.is_hole() {
                        0
                    } else {
                        SPARSE_ARRAY_ENTRY_BYTES
                    }
                }
            };
        }
        let grow = target_len - cur_len;
        if let Self::UnboxedI32(v) = self
            && value.as_int32().is_some()
            && index == v.len()
        {
            return core::mem::size_of::<i32>();
        }
        let promote = match self {
            Self::UnboxedI32(v) => v.len().saturating_mul(core::mem::size_of::<i32>()),
            _ => 0,
        };
        promote.saturating_add(grow.saturating_mul(core::mem::size_of::<Value>()))
    }

    pub fn set(&mut self, index: usize, value: Value) -> Result<isize, GcError> {
        let before = self.byte_len();
        let cur_len = self.len();
        if index >= cur_len {
            let new_len = index.checked_add(1).ok_or(GcError::OutOfMemory)?;
            self.maybe_transition_sparse(new_len);
        }
        match self {
            Self::UnboxedI32(v) => {
                if index <= v.len()
                    && let Some(i) = value.as_int32()
                {
                    if index == v.len() {
                        v.try_reserve(1).map_err(|_| GcError::OutOfMemory)?;
                        v.push(i);
                    } else {
                        v[index] = i;
                    }
                } else {
                    self.promote_to_compact64()?;
                    return self.set(index, value);
                }
            }
            Self::Compact64(v) => {
                if index >= v.len() {
                    let grow = (index + 1) - v.len();
                    v.try_reserve(grow).map_err(|_| GcError::OutOfMemory)?;
                    v.resize(index + 1, Value::HOLE);
                }
                v[index] = value;
            }
            Self::Sparse { len, entries } => {
                let idx = u32::try_from(index).map_err(|_| GcError::OutOfMemory)?;
                if idx >= *len {
                    *len = idx.checked_add(1).ok_or(GcError::OutOfMemory)?;
                }
                if value.is_hole() {
                    entries.remove(&idx);
                } else {
                    entries.insert(idx, value);
                }
            }
        }
        Ok(self.byte_len() as isize - before as isize)
    }

    pub fn truncate(&mut self, new_len: usize) -> isize {
        let before = self.byte_len();
        match self {
            Self::UnboxedI32(v) => v.truncate(new_len),
            Self::Compact64(v) => v.truncate(new_len),
            Self::Sparse { len, entries } => {
                let target = new_len as u32;
                entries.retain(|&k, _| k < target);
                *len = (*len).min(target);
            }
        }
        self.byte_len() as isize - before as isize
    }

    pub fn estimate_set_len_delta(&self, new_len: usize) -> usize {
        let cur_len = self.len();
        if new_len <= cur_len || new_len > SPARSE_ARRAY_MIN_LEN {
            return 0;
        }
        let grow = new_len - cur_len;
        let promote = match self {
            Self::UnboxedI32(v) => v.len().saturating_mul(core::mem::size_of::<i32>()),
            _ => 0,
        };
        promote.saturating_add(grow.saturating_mul(core::mem::size_of::<Value>()))
    }

    pub fn set_len(&mut self, new_len: usize) -> Result<isize, GcError> {
        let cur_len = self.len();
        if new_len <= cur_len {
            return Ok(self.truncate(new_len));
        }
        let before = self.byte_len();
        if new_len > SPARSE_ARRAY_MIN_LEN {
            self.maybe_transition_sparse(new_len);
            if let Self::Sparse { len, .. } = self {
                *len = u32::try_from(new_len).map_err(|_| GcError::OutOfMemory)?;
            }
        } else {
            self.promote_to_compact64()?;
            if let Self::Compact64(v) = self {
                let grow = new_len - v.len();
                v.try_reserve(grow).map_err(|_| GcError::OutOfMemory)?;
                v.resize(new_len, Value::HOLE);
            }
        }
        Ok(self.byte_len() as isize - before as isize)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeFnId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostFnId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionTarget {
    Native(NativeFnId),
    Host(HostFnId),
    Bytecode { module_id: u32, fn_idx: u32 },
}

#[derive(Clone, Debug)]
pub struct FunctionData {
    pub name: AtomId,
    pub arity: u8,
    pub target: FunctionTarget,
    pub upvalues: Box<[Value]>,
}

#[derive(Clone, Copy, Debug)]
pub struct ErrorData {
    pub kind: JsErrorKind,
    pub message: StringHandle,
    pub stack: Option<StringHandle>,
}

#[derive(Clone, Debug)]
pub struct BoundFunctionData {
    pub target: ObjectHandle,
    pub this_arg: Value,
    pub bound_args: Vec<Value>,
}

#[derive(Clone, Copy, Debug)]
pub struct AccessorData {
    pub getter: Option<Value>,
    pub setter: Option<Value>,
}

/// Identidad opaca de un objeto o función respaldado por el host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostObjectData {
    pub type_id: u64,
    pub token: u64,
    pub data: usize,
    pub callable: bool,
    pub constructable: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct TypedArrayData {
    pub buffer: ObjectHandle,
    pub kind: TypedArrayKind,
    pub byte_offset: usize,
    pub length: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct DataViewData {
    pub buffer: ObjectHandle,
    pub byte_offset: usize,
    pub byte_length: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct RegExpData {
    pub pattern: StringHandle,
    pub flags: StringHandle,
    pub last_index: usize,
}

#[derive(Clone, Debug)]
pub struct PromiseData {
    pub state: PromiseState,
    pub result: Value,
    pub reactions: Vec<PromiseReaction>,
}

#[derive(Clone, Copy, Debug)]
pub struct FinalizationEntry {
    pub target: ObjectHandle,
    pub held_value: Value,
    pub unregister_token: Option<ObjectHandle>,
}

#[derive(Clone, Debug)]
pub struct FinalizationRegistryData {
    pub callback: Value,
    pub entries: Vec<FinalizationEntry>,
}

#[derive(Clone, Debug)]
pub enum ObjectKind {
    Ordinary,
    Array(Box<ArrayStorage>),
    Function(Box<FunctionData>),
    Error(ErrorData),
    /// Celda mutable para variables capturadas por closures (`ADR-0013`).
    Upvalue(Value),
    /// Envoltorio de primitivo (`new Boolean`, `new Number`, `new String`, `ADR-0021`).
    PrimitiveWrapper(Value),
    /// Función enlazada (`Function.prototype.bind`, `ADR-0021`).
    BoundFunction(Box<BoundFunctionData>),
    /// Par getter/setter almacenado bajo `PropertyAttrs::ACCESSOR` (`ADR-0021`).
    Accessor(Box<AccessorData>),
    /// Colecciones `Map`/`Set` con orden de inserción (`SameValueZero`, `ADR-0022`).
    Map(Box<OrderedCollection>),
    Set(Box<OrderedCollection>),
    /// Colecciones débiles rastreadas mediante ephemerons en `Heap::collect`.
    WeakMap(Box<Vec<(ObjectHandle, Value)>>),
    WeakSet(Box<Vec<ObjectHandle>>),
    /// Referencia débil y registro de finalización (`ADR-0028`).
    WeakRef(Option<ObjectHandle>),
    FinalizationRegistry(Box<FinalizationRegistryData>),
    /// Búfer binario contiguo, compartido atómico y vistas tipadas (`ADR-0022`, `ADR-0028`).
    ArrayBuffer(Box<Vec<u8>>),
    SharedArrayBuffer(Arc<Vec<AtomicU8>>),
    TypedArray(Box<TypedArrayData>),
    DataView(Box<DataViewData>),
    /// Objeto o función respaldado por datos opacos del host (`ADR-0127`).
    HostObject(Box<HostObjectData>),
    /// Objeto `Proxy` con traps en `handler` (`ADR-0022`).
    Proxy {
        target: ObjectHandle,
        handler: ObjectHandle,
        revoked: bool,
    },
    /// Expresión regular compilada bajo demanda en `negu-builtins::regexp`.
    RegExp(Box<RegExpData>),
    /// Promesa ECMAScript conectada a la cola `VmContext.jobs` (`ADR-0023`).
    Promise(Box<PromiseData>),
    /// Generador / función `async` reanudable unificada (`ADR-0023`).
    Generator(Box<GeneratorData>),
}

const _: () = assert!(core::mem::size_of::<ObjectKind>() <= 24);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromiseState {
    Pending,
    Fulfilled,
    Rejected,
}

#[derive(Clone, Copy, Debug)]
pub struct PromiseReaction {
    pub on_fulfilled: Option<Value>,
    pub on_rejected: Option<Value>,
    pub child: ObjectHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneratorState {
    SuspendedStart,
    SuspendedYield,
    Executing,
    Completed,
}

#[derive(Clone, Debug)]
pub struct GeneratorData {
    pub state: GeneratorState,
    pub module_id: u32,
    pub fn_idx: u32,
    pub pc: usize,
    pub closure: Option<ObjectHandle>,
    pub this_val: Value,
    pub regs: Vec<Value>,
    pub args: Option<Vec<Value>>,
    pub saved_iters: Vec<(u8, Vec<Value>, usize)>,
    pub async_promise: Option<ObjectHandle>,
    pub saved_return: Option<Value>,
    pub is_async_gen: bool,
    pub last_suspend_was_await: bool,
}

fn object_extra_bytes(kind: &ObjectKind) -> usize {
    match kind {
        ObjectKind::Ordinary
        | ObjectKind::Error(_)
        | ObjectKind::Upvalue(_)
        | ObjectKind::PrimitiveWrapper(_)
        | ObjectKind::WeakRef(_)
        | ObjectKind::Proxy { .. } => 0,
        ObjectKind::FinalizationRegistry(fr) => {
            core::mem::size_of::<FinalizationRegistryData>()
                + fr.entries.len() * core::mem::size_of::<FinalizationEntry>()
        }
        ObjectKind::SharedArrayBuffer(bytes) => core::mem::size_of::<Vec<AtomicU8>>() + bytes.len(),
        ObjectKind::Accessor(_) => core::mem::size_of::<AccessorData>(),
        ObjectKind::TypedArray(_) => core::mem::size_of::<TypedArrayData>(),
        ObjectKind::DataView(_) => core::mem::size_of::<DataViewData>(),
        ObjectKind::HostObject(_) => core::mem::size_of::<HostObjectData>(),
        ObjectKind::RegExp(_) => core::mem::size_of::<RegExpData>(),
        ObjectKind::Array(arr) => core::mem::size_of::<ArrayStorage>() + arr.byte_len(),
        ObjectKind::Function(f) => {
            core::mem::size_of::<FunctionData>() + f.upvalues.len() * core::mem::size_of::<Value>()
        }
        ObjectKind::BoundFunction(b) => {
            core::mem::size_of::<BoundFunctionData>()
                + b.bound_args.len() * core::mem::size_of::<Value>()
        }
        ObjectKind::Map(entries) | ObjectKind::Set(entries) => {
            core::mem::size_of::<OrderedCollection>() + entries.byte_len()
        }
        ObjectKind::WeakMap(entries) => {
            core::mem::size_of::<Vec<(ObjectHandle, Value)>>()
                + entries.len()
                    * (core::mem::size_of::<ObjectHandle>() + core::mem::size_of::<Value>())
        }
        ObjectKind::WeakSet(keys) => {
            core::mem::size_of::<Vec<ObjectHandle>>()
                + keys.len() * core::mem::size_of::<ObjectHandle>()
        }
        ObjectKind::ArrayBuffer(bytes) => core::mem::size_of::<Vec<u8>>() + bytes.len(),
        ObjectKind::Promise(p) => {
            core::mem::size_of::<PromiseData>()
                + p.reactions.len() * core::mem::size_of::<PromiseReaction>()
        }
        ObjectKind::Generator(g) => {
            core::mem::size_of::<GeneratorData>()
                + g.regs.len() * core::mem::size_of::<Value>()
                + g.args
                    .as_ref()
                    .map_or(0, |a| a.len() * core::mem::size_of::<Value>())
        }
    }
}

pub const OBJ_FLAG_EXTENSIBLE: u8 = 1 << 0;
pub const OBJ_FLAG_IS_PROTO: u8 = 1 << 1;
pub const OBJ_FLAG_ARRAY_LEN_READONLY: u8 = 1 << 2;

#[derive(Debug)]
pub struct HeapObject {
    pub shape: ShapeId,
    pub inline_slots: [Value; INLINE_SLOTS],
    pub overflow: Option<Box<[Value]>>,
    pub kind: ObjectKind,
    pub size_bytes: usize,
    pub flags: u8,
}

impl HeapObject {
    fn new(shape: ShapeId, kind: ObjectKind, size_bytes: usize) -> Self {
        Self {
            shape,
            inline_slots: [Value::UNDEFINED; INLINE_SLOTS],
            overflow: None,
            kind,
            size_bytes,
            flags: OBJ_FLAG_EXTENSIBLE,
        }
    }

    #[inline]
    pub fn is_proto(&self) -> bool {
        (self.flags & OBJ_FLAG_IS_PROTO) != 0
    }

    #[inline]
    pub fn is_extensible(&self) -> bool {
        (self.flags & OBJ_FLAG_EXTENSIBLE) != 0
    }

    #[inline]
    pub fn is_array_len_readonly(&self) -> bool {
        (self.flags & OBJ_FLAG_ARRAY_LEN_READONLY) != 0
    }

    #[inline]
    pub fn get_slot(&self, slot: usize) -> Value {
        if slot < INLINE_SLOTS {
            self.inline_slots[slot]
        } else {
            self.overflow
                .as_ref()
                .and_then(|ov| ov.get(slot - INLINE_SLOTS).copied())
                .unwrap_or(Value::UNDEFINED)
        }
    }

    pub fn set_slot(&mut self, slot: usize, value: Value) -> Result<usize, GcError> {
        if slot < INLINE_SLOTS {
            self.inline_slots[slot] = value;
            return Ok(0);
        }
        let ov_idx = slot - INLINE_SLOTS;
        let needed = ov_idx + 1;
        let cur_len = self.overflow.as_ref().map_or(0, |o| o.len());
        let mut added_bytes = 0usize;
        if needed > cur_len {
            let mut next = Vec::new();
            next.try_reserve(needed).map_err(|_| GcError::OutOfMemory)?;
            if let Some(old) = &self.overflow {
                next.extend_from_slice(old);
            }
            next.resize(needed, Value::UNDEFINED);
            added_bytes = (needed - cur_len) * core::mem::size_of::<Value>();
            self.overflow = Some(next.into_boxed_slice());
            self.size_bytes = self.size_bytes.saturating_add(added_bytes);
        }
        if let Some(ov) = self.overflow.as_mut() {
            ov[ov_idx] = value;
        }
        Ok(added_bytes)
    }
}

#[derive(Debug)]
enum HandleSlot<T> {
    Occupied(T),
    Free(u32),
}

const FREE_END: u32 = u32::MAX;

struct GcHook(Box<dyn FnMut(GcCycleStats)>);

impl core::fmt::Debug for GcHook {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GcHook(..)")
    }
}

struct AllocHook(Box<dyn FnMut(AllocCategory, usize)>);

impl core::fmt::Debug for AllocHook {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("AllocHook(..)")
    }
}

struct GcClock(alloc::rc::Rc<dyn Fn() -> f64>);

impl core::fmt::Debug for GcClock {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GcClock(..)")
    }
}

fn classify_object_kind(kind: &ObjectKind) -> AllocCategory {
    match kind {
        ObjectKind::Ordinary => AllocCategory::Ordinary,
        ObjectKind::Array(_) => AllocCategory::Array,
        ObjectKind::Function(_) | ObjectKind::BoundFunction(_) => AllocCategory::Function,
        ObjectKind::Upvalue(_) => AllocCategory::ClosureUpvalue,
        ObjectKind::ArrayBuffer(_)
        | ObjectKind::SharedArrayBuffer(_)
        | ObjectKind::TypedArray(_)
        | ObjectKind::DataView(_) => AllocCategory::Buffer,
        ObjectKind::Map(_)
        | ObjectKind::Set(_)
        | ObjectKind::WeakMap(_)
        | ObjectKind::WeakSet(_) => AllocCategory::Collection,
        ObjectKind::RegExp(_) => AllocCategory::RegExp,
        ObjectKind::Promise(_) | ObjectKind::Generator(_) => AllocCategory::PromiseOrGenerator,
        ObjectKind::Error(_)
        | ObjectKind::PrimitiveWrapper(_)
        | ObjectKind::Accessor(_)
        | ObjectKind::WeakRef(_)
        | ObjectKind::FinalizationRegistry(_)
        | ObjectKind::HostObject(_)
        | ObjectKind::Proxy { .. } => AllocCategory::Other,
    }
}

#[derive(Debug, Default)]
struct GcBuffers {
    gc_worklist: Vec<ObjectHandle>,
    gc_str_worklist: Vec<StringHandle>,
    gc_obj_marks: Vec<u64>,
    gc_str_marks: Vec<u64>,
    gc_bigint_marks: Vec<u64>,
    gc_live_weak_maps: Vec<ObjectHandle>,
}
/// Heap principal monohilo con tabla de handles indexados (`handle_raw`) y
/// recolector Mark-and-Sweep preciso.
#[derive(Debug)]
pub struct Heap {
    scratch: Option<Box<GcBuffers>>,
    #[cfg(feature = "fixed-handles")]
    fixed_limits: Option<(usize, usize)>,
    config: HeapConfig,
    pub shapes: ShapeTable,
    objects: Vec<HandleSlot<HeapObject>>,
    strings: Vec<HandleSlot<StringEntry>>,
    bigints: Vec<HandleSlot<JsBigInt>>,
    free_obj_head: u32,
    free_str_head: u32,
    free_bigint_head: u32,
    live_objects: usize,
    live_strings: usize,
    live_bigints: usize,
    allocated_bytes: usize,
    peak_bytes: usize,
    next_gc_threshold: usize,
    collections: u64,
    bytes_reclaimed: u64,
    proto_epoch: u64,
    pending_finalizers: Vec<(Value, Value)>,
    pending_host_releases: Vec<u64>,
    last_cycle: Option<GcCycleStats>,
    #[cfg(feature = "gc-timing")]
    gc_start_hook: Option<fn()>,
    gc_hook: Option<GcHook>,
    alloc_summary: AllocationSummary,
    alloc_hook: Option<AllocHook>,
    gc_clock: Option<GcClock>,
    total_gc_pause_us: u64,
    gc_zeal: u32,
    gc_zeal_counter: u32,
    adaptive_headroom_bytes: usize,
    max_growth_factor_pct: usize,
    #[cfg(feature = "gc-cohort-stats")]
    obj_born_cycle: Vec<u64>,
    #[cfg(feature = "gc-cohort-stats")]
    str_born_cycle: Vec<u64>,
    #[cfg(feature = "gc-cohort-stats")]
    bigint_born_cycle: Vec<u64>,
    #[cfg(feature = "gc-cohort-stats")]
    cohort_stats: CohortStats,
}

struct AllocRoots<'a> {
    outer: &'a dyn TraceRoots,
    proto: Option<ObjectHandle>,
    kind: &'a ObjectKind,
}

impl TraceRoots for AllocRoots<'_> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.outer.trace(tracer);
        if let Some(p) = self.proto {
            tracer.mark_object(p);
        }
        match self.kind {
            ObjectKind::Ordinary
            | ObjectKind::ArrayBuffer(_)
            | ObjectKind::SharedArrayBuffer(_)
            | ObjectKind::HostObject(_) => {}
            ObjectKind::WeakRef(target) => {
                if let Some(t) = *target {
                    tracer.mark_object(t);
                }
            }
            ObjectKind::FinalizationRegistry(fr) => {
                tracer.mark_value(fr.callback);
                for e in &fr.entries {
                    tracer.mark_value(e.held_value);
                }
            }
            ObjectKind::Array(arr) => match arr.as_ref() {
                ArrayStorage::UnboxedI32(_) => {}
                ArrayStorage::Compact64(vals) => {
                    for &v in vals {
                        tracer.mark_value(v);
                    }
                }
                ArrayStorage::Sparse { entries, .. } => {
                    for &v in entries.values() {
                        tracer.mark_value(v);
                    }
                }
            },
            ObjectKind::Function(func) => {
                for &v in &func.upvalues {
                    tracer.mark_value(v);
                }
            }
            ObjectKind::Error(err) => {
                tracer.mark_string(err.message);
                if let Some(h) = err.stack {
                    tracer.mark_string(h);
                }
            }
            ObjectKind::Upvalue(v) | ObjectKind::PrimitiveWrapper(v) => {
                tracer.mark_value(*v);
            }
            ObjectKind::BoundFunction(b) => {
                tracer.mark_object(b.target);
                tracer.mark_value(b.this_arg);
                for &a in &b.bound_args {
                    tracer.mark_value(a);
                }
            }
            ObjectKind::Accessor(acc) => {
                if let Some(g) = acc.getter {
                    tracer.mark_value(g);
                }
                if let Some(s) = acc.setter {
                    tracer.mark_value(s);
                }
            }
            ObjectKind::Map(entries) => {
                for &(k, v) in entries.iter() {
                    tracer.mark_value(k);
                    tracer.mark_value(v);
                }
            }
            ObjectKind::Set(values) => {
                for &(v, _) in values.iter() {
                    tracer.mark_value(v);
                }
            }
            ObjectKind::WeakMap(entries) => {
                for &(k, v) in entries.iter() {
                    tracer.mark_object(k);
                    tracer.mark_value(v);
                }
            }
            ObjectKind::WeakSet(keys) => {
                for &k in keys.iter() {
                    tracer.mark_object(k);
                }
            }
            ObjectKind::TypedArray(ta) => tracer.mark_object(ta.buffer),
            ObjectKind::DataView(dv) => tracer.mark_object(dv.buffer),
            ObjectKind::Proxy {
                target,
                handler,
                revoked,
            } => {
                if !*revoked {
                    tracer.mark_object(*target);
                    tracer.mark_object(*handler);
                }
            }
            ObjectKind::RegExp(re) => {
                tracer.mark_string(re.pattern);
                tracer.mark_string(re.flags);
            }
            ObjectKind::Promise(p) => {
                tracer.mark_value(p.result);
                for r in &p.reactions {
                    if let Some(f) = r.on_fulfilled {
                        tracer.mark_value(f);
                    }
                    if let Some(f) = r.on_rejected {
                        tracer.mark_value(f);
                    }
                    tracer.mark_object(r.child);
                }
            }
            ObjectKind::Generator(g) => {
                if let Some(c) = g.closure {
                    tracer.mark_object(c);
                }
                tracer.mark_value(g.this_val);
                if let Some(v) = g.saved_return {
                    tracer.mark_value(v);
                }
                for &v in &g.regs {
                    tracer.mark_value(v);
                }
                if let Some(args) = &g.args {
                    for &a in args {
                        tracer.mark_value(a);
                    }
                }
                for (_, vals, _) in &g.saved_iters {
                    for &v in vals {
                        tracer.mark_value(v);
                    }
                }
                if let Some(p) = g.async_promise {
                    tracer.mark_object(p);
                }
            }
        }
    }
}

impl Heap {
    pub fn new(config: HeapConfig) -> Self {
        Self {
            scratch: None,
            next_gc_threshold: config.initial_gc_threshold.min(config.heap_limit_bytes),
            config,
            shapes: ShapeTable::new(),
            #[cfg(feature = "fixed-handles")]
            fixed_limits: None,
            objects: Vec::new(),
            strings: Vec::new(),
            bigints: Vec::new(),
            free_obj_head: FREE_END,
            free_str_head: FREE_END,
            free_bigint_head: FREE_END,
            live_objects: 0,
            live_strings: 0,
            live_bigints: 0,
            allocated_bytes: 0,
            peak_bytes: 0,
            collections: 0,
            bytes_reclaimed: 0,
            proto_epoch: 1,
            pending_finalizers: Vec::new(),
            pending_host_releases: Vec::new(),
            last_cycle: None,
            #[cfg(feature = "gc-timing")]
            gc_start_hook: None,
            gc_hook: None,
            alloc_summary: AllocationSummary::default(),
            alloc_hook: None,
            gc_clock: None,
            total_gc_pause_us: 0,
            gc_zeal: 0,
            gc_zeal_counter: 0,
            adaptive_headroom_bytes: 0,
            max_growth_factor_pct: config.growth_factor_pct,
            #[cfg(feature = "gc-cohort-stats")]
            obj_born_cycle: Vec::new(),
            #[cfg(feature = "gc-cohort-stats")]
            str_born_cycle: Vec::new(),
            #[cfg(feature = "gc-cohort-stats")]
            bigint_born_cycle: Vec::new(),
            #[cfg(feature = "gc-cohort-stats")]
            cohort_stats: CohortStats::default(),
        }
    }

    /// Configura los parámetros adaptativos del umbral de GC sin alterar `HeapConfig`.
    /// En modo `fixed-handles` permanecen desactivados para preservar el techo estático.
    pub fn set_adaptive_policy(&mut self, min_headroom_bytes: usize, max_growth_factor_pct: usize) {
        self.adaptive_headroom_bytes = min_headroom_bytes;
        self.max_growth_factor_pct = max_growth_factor_pct.max(self.config.growth_factor_pct);
    }

    pub fn adaptive_policy(&self) -> (usize, usize) {
        (self.adaptive_headroom_bytes, self.max_growth_factor_pct)
    }

    pub fn set_gc_zeal(&mut self, every: u32) {
        self.gc_zeal = every;
        self.gc_zeal_counter = 0;
    }

    #[inline]
    pub fn gc_zeal(&self) -> u32 {
        self.gc_zeal
    }

    #[inline]
    pub fn has_fixed_limits(&self) -> bool {
        #[cfg(feature = "fixed-handles")]
        {
            self.fixed_limits.is_some()
        }
        #[cfg(not(feature = "fixed-handles"))]
        {
            false
        }
    }

    #[inline]
    fn should_zeal_collect(&mut self) -> bool {
        if self.gc_zeal == 0 {
            return false;
        }
        self.gc_zeal_counter = self.gc_zeal_counter.saturating_add(1);
        if self.gc_zeal_counter >= self.gc_zeal {
            self.gc_zeal_counter = 0;
            true
        } else {
            false
        }
    }

    #[inline]
    fn will_collect(&mut self, additional: usize) -> Result<bool, GcError> {
        let projected = self
            .allocated_bytes
            .checked_add(additional)
            .ok_or(GcError::OutOfMemory)?;
        let zeal = self.should_zeal_collect();
        Ok(zeal || projected > self.next_gc_threshold || projected > self.config.heap_limit_bytes)
    }

    fn charge_bytes_checked(&mut self, additional: usize) -> Result<(), GcError> {
        let next = self
            .allocated_bytes
            .checked_add(additional)
            .ok_or(GcError::OutOfMemory)?;
        if next > self.config.heap_limit_bytes {
            return Err(GcError::OutOfMemory);
        }
        self.allocated_bytes = next;
        if self.allocated_bytes > self.peak_bytes {
            self.peak_bytes = self.allocated_bytes;
        }
        Ok(())
    }

    /// Reserva las tablas de Nano. BigInt pertenece a la capa moderna.
    #[cfg(feature = "fixed-handles")]
    pub fn with_fixed_handles(
        config: HeapConfig,
        objects: usize,
        strings: usize,
    ) -> Result<Self, GcError> {
        if objects.max(strings) > FREE_END as usize {
            return Err(GcError::HandleTableExhausted);
        }
        let mut heap = Self::new(config);
        heap.objects
            .try_reserve_exact(objects)
            .map_err(|_| GcError::OutOfMemory)?;
        heap.strings
            .try_reserve_exact(strings)
            .map_err(|_| GcError::OutOfMemory)?;
        heap.fixed_limits = Some((objects, strings));
        Ok(heap)
    }

    /// Capacidad de los vectores, sin los datos indirectos de cada entrada.
    #[cfg(feature = "fixed-handles")]
    pub fn handle_storage_bytes(&self) -> usize {
        self.objects.capacity() * size_of::<HandleSlot<HeapObject>>()
            + self.strings.capacity() * size_of::<HandleSlot<StringEntry>>()
            + self.bigints.capacity() * size_of::<HandleSlot<JsBigInt>>()
    }

    #[cfg(feature = "fixed-handles")]
    pub fn with_fixed_budget(
        config: HeapConfig,
        objects: usize,
        strings: usize,
        shapes: usize,
    ) -> Result<Self, GcError> {
        let mut h = Self::with_fixed_handles(config, objects, strings)?;
        h.shapes = ShapeTable::with_fixed_capacity(shapes).map_err(|_| GcError::OutOfMemory)?;
        let scratch = h.scratch.get_or_insert_with(Box::default);
        scratch
            .gc_worklist
            .try_reserve_exact(objects)
            .map_err(|_| GcError::OutOfMemory)?;
        scratch
            .gc_str_worklist
            .try_reserve_exact(strings)
            .map_err(|_| GcError::OutOfMemory)?;
        scratch
            .gc_obj_marks
            .try_reserve_exact(objects.div_ceil(64))
            .map_err(|_| GcError::OutOfMemory)?;
        scratch
            .gc_str_marks
            .try_reserve_exact(strings.div_ceil(64))
            .map_err(|_| GcError::OutOfMemory)?;
        h.adaptive_headroom_bytes = 0;
        Ok(h)
    }
    #[cfg(feature = "fixed-handles")]
    pub fn fixed_storage_bytes(&self) -> usize {
        self.handle_storage_bytes()
            + self.shapes.storage_bytes()
            + self.scratch.as_ref().map_or(0, |buffers| {
                buffers.gc_worklist.capacity() * size_of::<ObjectHandle>()
                    + buffers.gc_str_worklist.capacity() * size_of::<StringHandle>()
                    + buffers.gc_obj_marks.capacity() * size_of::<u64>()
                    + buffers.gc_str_marks.capacity() * size_of::<u64>()
                    + buffers.gc_bigint_marks.capacity() * size_of::<u64>()
                    + buffers.gc_live_weak_maps.capacity() * size_of::<ObjectHandle>()
            })
    }
    #[cfg(feature = "gc-timing")]
    pub fn set_gc_start_hook(&mut self, hook: fn()) {
        self.gc_start_hook = Some(hook);
    }
    pub fn set_gc_hook(&mut self, hook: Option<Box<dyn FnMut(GcCycleStats)>>) {
        self.gc_hook = hook.map(GcHook);
    }

    pub fn set_alloc_hook(&mut self, hook: Option<Box<dyn FnMut(AllocCategory, usize)>>) {
        self.alloc_hook = hook.map(AllocHook);
    }

    pub fn set_clock(&mut self, clock: Option<alloc::rc::Rc<dyn Fn() -> f64>>) {
        self.gc_clock = clock.map(GcClock);
    }

    #[inline]
    pub fn allocation_summary(&self) -> AllocationSummary {
        self.alloc_summary
    }

    #[inline]
    pub fn reset_allocation_summary(&mut self) {
        self.alloc_summary = AllocationSummary::default();
    }

    #[inline]
    pub fn total_gc_pause_us(&self) -> u64 {
        self.total_gc_pause_us
    }

    #[cold]
    #[inline(never)]
    fn invoke_alloc_hook(&mut self, cat: AllocCategory, bytes: usize) {
        if let Some(hook) = self.alloc_hook.as_mut() {
            (hook.0)(cat, bytes);
        }
    }

    #[inline]
    fn record_alloc(&mut self, cat: AllocCategory, bytes: usize) {
        self.alloc_summary.record(cat, bytes);
        if self.alloc_hook.is_some() {
            self.invoke_alloc_hook(cat, bytes);
        }
    }

    /// Subconjunto auditable de reservas indirectas de Nano.
    pub fn indirect_storage_bytes(&self) -> usize {
        let strings = self
            .strings
            .iter()
            .map(|s| match s {
                HandleSlot::Occupied(StringEntry::Flat(JsString::Latin1(v))) => v.capacity(),
                HandleSlot::Occupied(StringEntry::Flat(JsString::Utf16(v))) => {
                    v.capacity() * size_of::<u16>()
                }
                _ => 0,
            })
            .sum::<usize>();
        let objects = self
            .objects
            .iter()
            .map(|s| {
                let HandleSlot::Occupied(o) = s else { return 0 };
                let overflow = o.overflow.as_deref().map_or(0, core::mem::size_of_val);
                if matches!(o.kind, ObjectKind::Map(_) | ObjectKind::Set(_)) {
                    return overflow + object_extra_bytes(&o.kind);
                }
                let ObjectKind::Array(a) = &o.kind else {
                    return overflow;
                };
                overflow
                    + size_of::<ArrayStorage>()
                    + match &**a {
                        ArrayStorage::UnboxedI32(v) => v.capacity() * size_of::<i32>(),
                        ArrayStorage::Compact64(v) => v.capacity() * size_of::<Value>(),
                        ArrayStorage::Sparse { entries, .. } => {
                            entries.len() * size_of::<(u32, Value)>()
                        }
                    }
            })
            .sum::<usize>();
        strings + objects + self.shapes.indirect_storage_bytes()
    }

    pub fn diagnostics(&self) -> HeapDiagnostics {
        let free_handles = self
            .objects
            .iter()
            .filter(|s| matches!(s, HandleSlot::Free(_)))
            .count();
        HeapDiagnostics {
            indirect_storage_bytes: self.indirect_storage_bytes(),
            last_cycle: self.last_cycle,
            total_collections: self.collections,
            total_reclaimed_bytes: self.bytes_reclaimed,
            allocated_bytes: self.allocated_bytes,
            peak_bytes: self.peak_bytes,
            live_objects: self.live_objects,
            live_strings: self.live_strings,
            shapes_count: self.shapes.len(),
            handle_capacity: self.objects.len(),
            free_handles,
        }
    }

    pub fn take_pending_finalizers(&mut self) -> Vec<(Value, Value)> {
        core::mem::take(&mut self.pending_finalizers)
    }

    pub fn take_pending_host_releases(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.pending_host_releases)
    }

    pub fn restore_pending_finalizers(&mut self, mut rest: Vec<(Value, Value)>) {
        if self.pending_finalizers.is_empty() {
            self.pending_finalizers = rest;
        } else {
            rest.append(&mut self.pending_finalizers);
            self.pending_finalizers = rest;
        }
    }

    #[inline]
    pub fn proto_epoch(&self) -> u64 {
        self.proto_epoch
    }

    #[inline]
    pub fn bump_proto_epoch(&mut self) {
        self.proto_epoch = self.proto_epoch.wrapping_add(1);
    }

    pub fn stats(&self) -> HeapStats {
        let free_handles = self
            .objects
            .iter()
            .filter(|s| matches!(s, HandleSlot::Free(_)))
            .count();
        HeapStats {
            allocated_bytes: self.allocated_bytes,
            peak_bytes: self.peak_bytes,
            live_objects: self.live_objects,
            live_strings: self.live_strings,
            collections: self.collections,
            bytes_reclaimed: self.bytes_reclaimed,
            handle_capacity: self.objects.len(),
            free_handles,
        }
    }

    #[inline]
    pub fn allocated_bytes(&self) -> usize {
        self.allocated_bytes
    }

    pub fn config(&self) -> HeapConfig {
        self.config
    }

    /// Hook de barrera de escritura (no-op por defecto; instrumentado bajo
    /// `gc-cohort-stats` para medir escrituras inter-cohorte sin alterar el
    /// perfil base).
    #[inline]
    pub fn write_barrier(&mut self, owner: ObjectHandle, value: Value) {
        #[cfg(feature = "gc-cohort-stats")]
        self.record_write(owner, value);
        #[cfg(not(feature = "gc-cohort-stats"))]
        let _ = (owner, value);
    }

    #[cfg(feature = "gc-cohort-stats")]
    pub fn cohort_stats(&self) -> &CohortStats {
        &self.cohort_stats
    }

    #[cfg(feature = "gc-cohort-stats")]
    pub fn record_write(&mut self, target: ObjectHandle, val: Value) {
        let val_born = if let Some(oh) = val.as_object() {
            self.obj_born_cycle.get(oh.0 as usize).copied()
        } else if let Some(sh) = val.as_string() {
            self.str_born_cycle.get(sh.0 as usize).copied()
        } else if let Some(bh) = val.as_bigint() {
            self.bigint_born_cycle.get(bh.0 as usize).copied()
        } else {
            return;
        };
        let Some(val_born) = val_born else {
            return;
        };
        let owner_born = self
            .obj_born_cycle
            .get(target.0 as usize)
            .copied()
            .unwrap_or(self.collections);
        self.cohort_stats.total_ref_writes = self.cohort_stats.total_ref_writes.saturating_add(1);
        if owner_born < self.collections {
            if val_born == self.collections {
                self.cohort_stats.old_to_young_writes =
                    self.cohort_stats.old_to_young_writes.saturating_add(1);
            } else {
                self.cohort_stats.old_to_old_writes =
                    self.cohort_stats.old_to_old_writes.saturating_add(1);
            }
        } else {
            self.cohort_stats.young_to_any_writes =
                self.cohort_stats.young_to_any_writes.saturating_add(1);
        }
    }

    fn charge_bytes(&mut self, additional: usize, roots: &dyn TraceRoots) -> Result<(), GcError> {
        if self.will_collect(additional)? {
            self.collect(roots);
        }
        self.charge_bytes_checked(additional)
    }

    fn apply_byte_delta(&mut self, delta: isize) {
        if delta >= 0 {
            self.allocated_bytes = self.allocated_bytes.saturating_add(delta as usize);
            if self.allocated_bytes > self.peak_bytes {
                self.peak_bytes = self.allocated_bytes;
            }
        } else {
            self.allocated_bytes = self.allocated_bytes.saturating_sub((-delta) as usize);
        }
    }

    fn insert_object(&mut self, obj: HeapObject) -> Result<ObjectHandle, GcError> {
        if self.free_obj_head != FREE_END {
            let idx = self.free_obj_head as usize;
            let next = match &self.objects[idx] {
                HandleSlot::Free(next) => *next,
                HandleSlot::Occupied(_) => return Err(GcError::InvalidHandle),
            };
            self.objects[idx] = HandleSlot::Occupied(obj);
            #[cfg(feature = "gc-cohort-stats")]
            if idx < self.obj_born_cycle.len() {
                self.obj_born_cycle[idx] = self.collections;
            }
            self.free_obj_head = next;
            self.live_objects += 1;
            return Ok(ObjectHandle(idx as u32));
        }
        let idx = u32::try_from(self.objects.len()).map_err(|_| GcError::HandleTableExhausted)?;
        self.objects
            .try_reserve(1)
            .map_err(|_| GcError::OutOfMemory)?;
        self.objects.push(HandleSlot::Occupied(obj));
        #[cfg(feature = "gc-cohort-stats")]
        self.obj_born_cycle.push(self.collections);
        self.live_objects += 1;
        Ok(ObjectHandle(idx))
    }

    pub fn alloc_object(
        &mut self,
        prototype: Option<ObjectHandle>,
        kind: ObjectKind,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        #[cfg(feature = "fixed-handles")]
        if self
            .fixed_limits
            .is_some_and(|(limit, _)| self.live_objects >= limit)
        {
            return Err(GcError::HandleTableExhausted);
        }
        let size = OBJECT_HEADER_BYTES.saturating_add(object_extra_bytes(&kind));
        if self.will_collect(size)? {
            let alloc_roots = AllocRoots {
                outer: roots,
                proto: prototype,
                kind: &kind,
            };
            self.collect(&alloc_roots);
        }
        self.charge_bytes_checked(size)?;
        let shapes_before = self.shapes.len();
        let Some(shape) = self.shapes.try_create_with_proto(prototype) else {
            self.allocated_bytes -= size;
            return Err(GcError::OutOfMemory);
        };
        if let Some(proto) = prototype
            && let Some(HandleSlot::Occupied(p)) = self.objects.get_mut(proto.0 as usize)
        {
            p.flags |= OBJ_FLAG_IS_PROTO;
        }
        let cat = classify_object_kind(&kind);
        let grew_shape = self.shapes.len() > shapes_before;
        match self.insert_object(HeapObject::new(shape, kind, size)) {
            Ok(h) => {
                self.record_alloc(cat, size);
                if grew_shape {
                    self.record_alloc(
                        AllocCategory::Shape,
                        core::mem::size_of::<negu_runtime::Shape>(),
                    );
                }
                Ok(h)
            }
            Err(e) => {
                self.allocated_bytes = self.allocated_bytes.saturating_sub(size);
                Err(e)
            }
        }
    }

    pub fn alloc_bigint(
        &mut self,
        value: JsBigInt,
        roots: &dyn TraceRoots,
    ) -> Result<BigIntHandle, GcError> {
        #[cfg(feature = "fixed-handles")]
        if self.fixed_limits.is_some() {
            return Err(GcError::HandleTableExhausted);
        }
        let size = BIGINT_HEADER_BYTES.saturating_add(value.byte_len());
        self.charge_bytes(size, roots)?;
        let res = if self.free_bigint_head != FREE_END {
            let idx = self.free_bigint_head as usize;
            let next = match &self.bigints[idx] {
                HandleSlot::Free(next) => *next,
                HandleSlot::Occupied(_) => {
                    self.allocated_bytes = self.allocated_bytes.saturating_sub(size);
                    return Err(GcError::InvalidHandle);
                }
            };
            self.bigints[idx] = HandleSlot::Occupied(value);
            #[cfg(feature = "gc-cohort-stats")]
            if idx < self.bigint_born_cycle.len() {
                self.bigint_born_cycle[idx] = self.collections;
            }
            self.free_bigint_head = next;
            self.live_bigints += 1;
            Ok(BigIntHandle(idx as u32))
        } else {
            let idx =
                u32::try_from(self.bigints.len()).map_err(|_| GcError::HandleTableExhausted)?;
            self.bigints
                .try_reserve(1)
                .map_err(|_| GcError::OutOfMemory)?;
            self.bigints.push(HandleSlot::Occupied(value));
            #[cfg(feature = "gc-cohort-stats")]
            self.bigint_born_cycle.push(self.collections);
            self.live_bigints += 1;
            Ok(BigIntHandle(idx))
        };
        if res.is_ok() {
            self.record_alloc(AllocCategory::BigInt, size);
        } else {
            self.allocated_bytes = self.allocated_bytes.saturating_sub(size);
        }
        res
    }

    #[inline]
    pub fn get_bigint(&self, handle: BigIntHandle) -> Result<&JsBigInt, GcError> {
        match self.bigints.get(handle.0 as usize) {
            Some(HandleSlot::Occupied(b)) => Ok(b),
            _ => Err(GcError::InvalidHandle),
        }
    }

    pub fn alloc_map(
        &mut self,
        prototype: Option<ObjectHandle>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::Map(Box::default()), roots)
    }

    pub fn alloc_set(
        &mut self,
        prototype: Option<ObjectHandle>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::Set(Box::default()), roots)
    }

    pub fn alloc_weak_map(
        &mut self,
        prototype: Option<ObjectHandle>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::WeakMap(Box::default()), roots)
    }

    pub fn alloc_weak_set(
        &mut self,
        prototype: Option<ObjectHandle>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::WeakSet(Box::default()), roots)
    }

    pub fn alloc_array_buffer(
        &mut self,
        prototype: Option<ObjectHandle>,
        byte_len: usize,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        let mut buf = Vec::new();
        buf.try_reserve_exact(byte_len)
            .map_err(|_| GcError::OutOfMemory)?;
        buf.resize(byte_len, 0);
        self.alloc_object(prototype, ObjectKind::ArrayBuffer(Box::new(buf)), roots)
    }

    pub fn alloc_shared_array_buffer(
        &mut self,
        prototype: Option<ObjectHandle>,
        byte_len: usize,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        let mut buf = Vec::new();
        buf.try_reserve_exact(byte_len)
            .map_err(|_| GcError::OutOfMemory)?;
        for _ in 0..byte_len {
            buf.push(AtomicU8::new(0));
        }
        self.alloc_object(
            prototype,
            ObjectKind::SharedArrayBuffer(Arc::new(buf)),
            roots,
        )
    }

    pub fn alloc_weak_ref(
        &mut self,
        prototype: Option<ObjectHandle>,
        target: ObjectHandle,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::WeakRef(Some(target)), roots)
    }

    pub fn alloc_finalization_registry(
        &mut self,
        prototype: Option<ObjectHandle>,
        callback: Value,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::FinalizationRegistry(Box::new(FinalizationRegistryData {
                callback,
                entries: Vec::new(),
            })),
            roots,
        )
    }

    pub fn alloc_typed_array(
        &mut self,
        prototype: Option<ObjectHandle>,
        buffer: ObjectHandle,
        kind: TypedArrayKind,
        byte_offset: usize,
        length: usize,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::TypedArray(Box::new(TypedArrayData {
                buffer,
                kind,
                byte_offset,
                length,
            })),
            roots,
        )
    }

    pub fn alloc_data_view(
        &mut self,
        prototype: Option<ObjectHandle>,
        buffer: ObjectHandle,
        byte_offset: usize,
        byte_length: usize,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::DataView(Box::new(DataViewData {
                buffer,
                byte_offset,
                byte_length,
            })),
            roots,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn alloc_host_object(
        &mut self,
        prototype: Option<ObjectHandle>,
        type_id: u64,
        token: u64,
        data: usize,
        callable: bool,
        constructable: bool,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::HostObject(Box::new(HostObjectData {
                type_id,
                token,
                data,
                callable,
                constructable,
            })),
            roots,
        )
    }

    pub fn alloc_proxy(
        &mut self,
        target: ObjectHandle,
        handler: ObjectHandle,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            None,
            ObjectKind::Proxy {
                target,
                handler,
                revoked: false,
            },
            roots,
        )
    }

    pub fn alloc_regexp(
        &mut self,
        prototype: Option<ObjectHandle>,
        pattern: StringHandle,
        flags: StringHandle,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::RegExp(Box::new(RegExpData {
                pattern,
                flags,
                last_index: 0,
            })),
            roots,
        )
    }

    pub fn alloc_promise(
        &mut self,
        prototype: Option<ObjectHandle>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::Promise(Box::new(PromiseData {
                state: PromiseState::Pending,
                result: Value::UNDEFINED,
                reactions: Vec::new(),
            })),
            roots,
        )
    }

    pub fn alloc_generator(
        &mut self,
        prototype: Option<ObjectHandle>,
        data: GeneratorData,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::Generator(Box::new(data)), roots)
    }

    /// Ajusta la contabilidad de bytes tras mutar internamente colecciones como
    /// `Map`/`Set`/`WeakMap`/`WeakSet`.
    pub fn charge_dynamic_bytes(
        &mut self,
        additional: usize,
        roots: &dyn TraceRoots,
    ) -> Result<(), GcError> {
        self.charge_bytes(additional, roots)
    }

    pub fn release_collection_bytes(&mut self, bytes: usize) {
        self.allocated_bytes = self.allocated_bytes.saturating_sub(bytes);
    }

    /// Ruta rápida de asignación de objeto ordinario sin GC, sin hook y sin
    /// crecimiento de la tabla de handles.
    #[inline]
    pub fn try_alloc_ordinary_fast(
        &mut self,
        base_shape: negu_runtime::ShapeId,
    ) -> Option<ObjectHandle> {
        #[cfg(feature = "fixed-handles")]
        if self
            .fixed_limits
            .is_some_and(|(limit, _)| self.live_objects >= limit)
        {
            return None;
        }
        if self.gc_zeal != 0 || self.alloc_hook.is_some() {
            return None;
        }
        let projected = self.allocated_bytes.checked_add(OBJECT_HEADER_BYTES)?;
        if projected > self.next_gc_threshold || projected > self.config.heap_limit_bytes {
            return None;
        }
        let obj = HeapObject::new(base_shape, ObjectKind::Ordinary, OBJECT_HEADER_BYTES);
        let handle = if self.free_obj_head != FREE_END {
            let idx = self.free_obj_head as usize;
            let next = match &self.objects[idx] {
                HandleSlot::Free(next) => *next,
                HandleSlot::Occupied(_) => return None,
            };
            self.objects[idx] = HandleSlot::Occupied(obj);
            #[cfg(feature = "gc-cohort-stats")]
            if idx < self.obj_born_cycle.len() {
                self.obj_born_cycle[idx] = self.collections;
            }
            self.free_obj_head = next;
            ObjectHandle(idx as u32)
        } else {
            let len = self.objects.len();
            if len >= self.objects.capacity() || len >= u32::MAX as usize {
                return None;
            }
            self.objects.push(HandleSlot::Occupied(obj));
            #[cfg(feature = "gc-cohort-stats")]
            self.obj_born_cycle.push(self.collections);
            ObjectHandle(len as u32)
        };
        self.live_objects += 1;
        self.allocated_bytes = projected;
        if projected > self.peak_bytes {
            self.peak_bytes = projected;
        }
        self.alloc_summary
            .record(AllocCategory::Ordinary, OBJECT_HEADER_BYTES);
        Some(handle)
    }

    pub fn alloc_ordinary(
        &mut self,
        prototype: Option<ObjectHandle>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::Ordinary, roots)
    }

    pub fn alloc_array(
        &mut self,
        prototype: Option<ObjectHandle>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::Array(Box::new(ArrayStorage::empty())),
            roots,
        )
    }

    /// Prerreserva exacta para el bootstrap inicial (no-op en modo fijo).
    pub fn reserve_bootstrap(&mut self, objects: usize, strings: usize, shapes: usize) {
        #[cfg(feature = "fixed-handles")]
        if self.fixed_limits.is_some() {
            return;
        }
        if self.objects.len() < objects {
            let _ = self.objects.try_reserve_exact(objects - self.objects.len());
        }
        if self.strings.len() < strings {
            let _ = self.strings.try_reserve_exact(strings - self.strings.len());
        }
        self.shapes.reserve_exact_bootstrap(shapes);
    }

    /// Marca un objeto como prototipo (necesario cuando se comparte una shape).
    #[inline]
    pub fn mark_is_proto(&mut self, handle: ObjectHandle) {
        if let Some(HandleSlot::Occupied(p)) = self.objects.get_mut(handle.0 as usize) {
            p.flags |= OBJ_FLAG_IS_PROTO;
        }
    }

    /// Asigna una función nativa usando una `Shape` preconstruida (`length`, `name`)
    /// sin clonar formas ni disparar transiciones en el bootstrap.
    #[allow(clippy::too_many_arguments)]
    pub fn alloc_native_fn_fast(
        &mut self,
        shape: ShapeId,
        proto: ObjectHandle,
        name: AtomId,
        arity: u8,
        id: NativeFnId,
        name_sh: StringHandle,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        #[cfg(feature = "fixed-handles")]
        if self
            .fixed_limits
            .is_some_and(|(limit, _)| self.live_objects >= limit)
        {
            return Err(GcError::HandleTableExhausted);
        }
        let kind = ObjectKind::Function(Box::new(FunctionData {
            name,
            arity,
            target: FunctionTarget::Native(id),
            upvalues: Box::new([]),
        }));
        let size = OBJECT_HEADER_BYTES.saturating_add(object_extra_bytes(&kind));
        if self.will_collect(size)? {
            let alloc_roots = AllocRoots {
                outer: roots,
                proto: Some(proto),
                kind: &kind,
            };
            self.collect(&alloc_roots);
        }
        self.charge_bytes_checked(size)?;
        let mut obj = HeapObject::new(shape, kind, size);
        obj.inline_slots[0] = Value::from_int32(arity as i32);
        obj.inline_slots[1] = Value::from_string(name_sh);
        match self.insert_object(obj) {
            Ok(h) => {
                self.record_alloc(AllocCategory::Function, size);
                Ok(h)
            }
            Err(e) => {
                self.allocated_bytes = self.allocated_bytes.saturating_sub(size);
                Err(e)
            }
        }
    }

    pub fn alloc_function(
        &mut self,
        prototype: Option<ObjectHandle>,
        name: AtomId,
        arity: u8,
        target: FunctionTarget,
        upvalues: Vec<Value>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::Function(Box::new(FunctionData {
                name,
                arity,
                target,
                upvalues: upvalues.into_boxed_slice(),
            })),
            roots,
        )
    }

    pub fn alloc_error(
        &mut self,
        prototype: Option<ObjectHandle>,
        kind: JsErrorKind,
        message: StringHandle,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::Error(ErrorData {
                kind,
                message,
                stack: None,
            }),
            roots,
        )
    }

    pub fn alloc_upvalue(
        &mut self,
        initial: Value,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(None, ObjectKind::Upvalue(initial), roots)
    }

    pub fn alloc_primitive_wrapper(
        &mut self,
        prototype: Option<ObjectHandle>,
        primitive: Value,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(prototype, ObjectKind::PrimitiveWrapper(primitive), roots)
    }

    pub fn alloc_bound_function(
        &mut self,
        prototype: Option<ObjectHandle>,
        target: ObjectHandle,
        this_arg: Value,
        bound_args: Vec<Value>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            prototype,
            ObjectKind::BoundFunction(Box::new(BoundFunctionData {
                target,
                this_arg,
                bound_args,
            })),
            roots,
        )
    }

    pub fn alloc_accessor(
        &mut self,
        getter: Option<Value>,
        setter: Option<Value>,
        roots: &dyn TraceRoots,
    ) -> Result<ObjectHandle, GcError> {
        self.alloc_object(
            None,
            ObjectKind::Accessor(Box::new(AccessorData { getter, setter })),
            roots,
        )
    }

    #[inline]
    fn closure_slot(&self, cl: ObjectHandle, idx: usize) -> Result<Value, GcError> {
        let ObjectKind::Function(fd) = &self.get_object(cl)?.kind else {
            return Err(GcError::InvalidHandle);
        };
        fd.upvalues.get(idx).copied().ok_or(GcError::InvalidHandle)
    }
    #[inline]
    pub fn get_closure_upvalue(&self, cl: ObjectHandle, idx: usize) -> Result<Value, GcError> {
        let value = self.closure_slot(cl, idx)?;
        if let Some(h) = value.as_object()
            && let ObjectKind::Upvalue(v) = self.get_object(h)?.kind
        {
            return Ok(v);
        }
        Ok(value)
    }
    #[inline]
    pub fn set_closure_upvalue(
        &mut self,
        cl: ObjectHandle,
        idx: usize,
        value: Value,
    ) -> Result<bool, GcError> {
        if let Some(h) = self.closure_slot(cl, idx)?.as_object() {
            self.write_barrier(h, value);
            if let ObjectKind::Upvalue(v) = &mut self.get_object_mut(h)?.kind {
                if v.is_uninitialized() {
                    return Ok(false);
                }
                *v = value;
                return Ok(true);
            }
        }
        self.write_barrier(cl, value);
        let ObjectKind::Function(fd) = &mut self.get_object_mut(cl)?.kind else {
            return Err(GcError::InvalidHandle);
        };
        fd.upvalues[idx] = value;
        Ok(true)
    }
    pub fn get_upvalue(&self, handle: ObjectHandle) -> Result<Value, GcError> {
        match self.get_object(handle)?.kind {
            ObjectKind::Upvalue(v) => Ok(v),
            _ => Err(GcError::InvalidHandle),
        }
    }

    pub fn set_upvalue(&mut self, handle: ObjectHandle, value: Value) -> Result<(), GcError> {
        self.write_barrier(handle, value);
        match &mut self.get_object_mut(handle)?.kind {
            ObjectKind::Upvalue(v) => {
                *v = value;
                Ok(())
            }
            _ => Err(GcError::InvalidHandle),
        }
    }

    fn alloc_string_entry(
        &mut self,
        entry: StringEntry,
        roots: &dyn TraceRoots,
    ) -> Result<StringHandle, GcError> {
        #[cfg(feature = "fixed-handles")]
        if self
            .fixed_limits
            .is_some_and(|(_, limit)| self.live_strings >= limit)
        {
            return Err(GcError::HandleTableExhausted);
        }
        let size = STRING_HEADER_BYTES.saturating_add(entry.byte_cost());
        let cat = match &entry {
            StringEntry::Flat(_) => AllocCategory::String,
            StringEntry::Tail { .. } | StringEntry::Cons { .. } => AllocCategory::Rope,
        };
        self.charge_bytes(size, roots)?;
        let res = if self.free_str_head != FREE_END {
            let idx = self.free_str_head as usize;
            let next = match &self.strings[idx] {
                HandleSlot::Free(next) => *next,
                HandleSlot::Occupied(_) => {
                    self.allocated_bytes = self.allocated_bytes.saturating_sub(size);
                    return Err(GcError::InvalidHandle);
                }
            };
            self.strings[idx] = HandleSlot::Occupied(entry);
            #[cfg(feature = "gc-cohort-stats")]
            if idx < self.str_born_cycle.len() {
                self.str_born_cycle[idx] = self.collections;
            }
            self.free_str_head = next;
            self.live_strings += 1;
            Ok(StringHandle(idx as u32))
        } else {
            let idx =
                u32::try_from(self.strings.len()).map_err(|_| GcError::HandleTableExhausted)?;
            self.strings
                .try_reserve(1)
                .map_err(|_| GcError::OutOfMemory)?;
            self.strings.push(HandleSlot::Occupied(entry));
            #[cfg(feature = "gc-cohort-stats")]
            self.str_born_cycle.push(self.collections);
            self.live_strings += 1;
            Ok(StringHandle(idx))
        };
        if res.is_ok() {
            self.record_alloc(cat, size);
        } else {
            self.allocated_bytes = self.allocated_bytes.saturating_sub(size);
        }
        res
    }

    pub fn alloc_string(
        &mut self,
        text: JsString,
        roots: &dyn TraceRoots,
    ) -> Result<StringHandle, GcError> {
        self.alloc_string_entry(StringEntry::Flat(text), roots)
    }

    /// Sólo durante el arranque. Comparte nombres inmutables entre prototipos
    /// sin retener una tabla adicional de raíces después de instalar la biblioteca.
    pub fn builtin_name(
        &mut self,
        text: &str,
        roots: &dyn TraceRoots,
    ) -> Result<StringHandle, GcError> {
        if let Some(i) = self
            .strings
            .iter()
            .position(|s| matches!(s,HandleSlot::Occupied(StringEntry::Flat(v)) if v.eq_str(text)))
        {
            return Ok(StringHandle(i as u32));
        }
        self.alloc_str(text, roots)
    }
    pub fn alloc_str(
        &mut self,
        text: &str,
        roots: &dyn TraceRoots,
    ) -> Result<StringHandle, GcError> {
        self.alloc_string(JsString::from_utf8(text), roots)
    }

    fn get_string_entry(&self, handle: StringHandle) -> Result<&StringEntry, GcError> {
        match self.strings.get(handle.0 as usize) {
            Some(HandleSlot::Occupied(e)) => Ok(e),
            _ => Err(GcError::InvalidHandle),
        }
    }

    /// Longitud en unidades UTF-16 en `O(1)` incluso para nodos rope (`Cons`).
    #[inline]
    pub fn string_len(&self, handle: StringHandle) -> Result<usize, GcError> {
        Ok(self.get_string_entry(handle)?.len())
    }

    fn materialize_cons(
        &self,
        handle: StringHandle,
        len: usize,
        latin1: bool,
    ) -> Result<JsString, GcError> {
        // Recorrer primero la derecha mantiene la pila corta para s += fragmento.
        let mut flat = if latin1 {
            let mut buf = Vec::new();
            buf.try_reserve_exact(len)
                .map_err(|_| GcError::OutOfMemory)?;
            buf.resize(len, 0);
            JsString::Latin1(buf)
        } else {
            let mut buf = Vec::new();
            buf.try_reserve_exact(len)
                .map_err(|_| GcError::OutOfMemory)?;
            buf.resize(len, 0);
            JsString::Utf16(buf)
        };
        let mut end = len;
        let mut stack = alloc::vec![handle];
        while let Some(cur) = stack.pop() {
            let bytes = match self.get_string_entry(cur)? {
                StringEntry::Flat(JsString::Latin1(b)) => b.as_slice(),
                StringEntry::Flat(JsString::Utf16(u)) => {
                    let start = end - u.len();
                    match &mut flat {
                        JsString::Utf16(out) => out[start..end].copy_from_slice(u),
                        JsString::Latin1(out) => {
                            for (dst, src) in out[start..end].iter_mut().zip(u) {
                                *dst = *src as u8;
                            }
                        }
                    }
                    end = start;
                    continue;
                }
                StringEntry::Cons { left, right, .. } => {
                    stack.push(*left);
                    stack.push(*right);
                    continue;
                }
                StringEntry::Tail {
                    left, bytes, used, ..
                } => {
                    stack.push(*left);
                    &bytes[..*used as usize]
                }
            };
            let start = end - bytes.len();
            match &mut flat {
                JsString::Latin1(out) => out[start..end].copy_from_slice(bytes),
                JsString::Utf16(out) => {
                    for (dst, src) in out[start..end].iter_mut().zip(bytes) {
                        *dst = u16::from(*src);
                    }
                }
            }
            end = start;
        }
        debug_assert_eq!(end, 0);
        Ok(flat)
    }

    /// Aplana in-place un nodo rope (`Cons` o `Tail`) de forma iterativa para que
    /// lecturas posteriores (`charCodeAt`, comparaciones, slicing) sean `O(1)`.
    pub fn flatten_string(&mut self, handle: StringHandle) -> Result<&JsString, GcError> {
        let (len, latin1) = match self.get_string_entry(handle)? {
            StringEntry::Flat(_) => {
                return match self.strings.get(handle.0 as usize) {
                    Some(HandleSlot::Occupied(StringEntry::Flat(s))) => Ok(s),
                    _ => Err(GcError::InvalidHandle),
                };
            }
            entry => (entry.len(), entry.is_latin1()),
        };
        let byte_len = if latin1 {
            len
        } else {
            len.checked_mul(2).ok_or(GcError::OutOfMemory)?
        };
        let extra = byte_len.saturating_sub(CONS_NODE_BYTES);
        if self
            .allocated_bytes
            .checked_add(extra)
            .is_none_or(|t| t > self.config.heap_limit_bytes)
        {
            return Err(GcError::OutOfMemory);
        }
        let flat = self.materialize_cons(handle, len, latin1)?;
        let delta = flat.byte_len() as isize - CONS_NODE_BYTES as isize;
        if let Some(HandleSlot::Occupied(slot)) = self.strings.get_mut(handle.0 as usize) {
            *slot = StringEntry::Flat(flat);
        } else {
            return Err(GcError::InvalidHandle);
        }
        self.apply_byte_delta(delta);
        match self.strings.get(handle.0 as usize) {
            Some(HandleSlot::Occupied(StringEntry::Flat(s))) => Ok(s),
            _ => Err(GcError::InvalidHandle),
        }
    }

    pub fn concat_strings(
        &mut self,
        a: StringHandle,
        b: StringHandle,
        roots: &dyn TraceRoots,
    ) -> Result<StringHandle, GcError> {
        let (len_a, lat_a) = {
            let ea = self.get_string_entry(a)?;
            (ea.len(), ea.is_latin1())
        };
        let (len_b, lat_b) = {
            let eb = self.get_string_entry(b)?;
            (eb.len(), eb.is_latin1())
        };
        if len_a == 0 {
            return Ok(b);
        }
        if len_b == 0 {
            return Ok(a);
        }
        let total_len = len_a.checked_add(len_b).ok_or(GcError::OutOfMemory)?;
        let pinned = [Value::from_string(a), Value::from_string(b)];
        let combined = CombinedRoots {
            outer: roots,
            local: &pinned,
        };
        if total_len >= CONS_MIN_LEN {
            if lat_a
                && let StringEntry::Flat(JsString::Latin1(fragment)) = self.get_string_entry(b)?
                && fragment.len() <= TAIL_BYTES
            {
                // Copiar sólo el bloque final. El prefijo anterior puede seguir vivo.
                let (left, mut bytes, start) = match self.get_string_entry(a)? {
                    StringEntry::Tail {
                        left, bytes, used, ..
                    } if *used as usize + len_b <= bytes.len() => (*left, *bytes, *used as usize),
                    _ => (a, [0; TAIL_BYTES], 0),
                };
                let end = start + len_b;
                bytes[start..end].copy_from_slice(fragment);
                return self.alloc_string_entry(
                    StringEntry::Tail {
                        left,
                        bytes,
                        used: end as u8,
                        len: total_len,
                    },
                    &combined,
                );
            }
            return self.alloc_string_entry(
                StringEntry::Cons {
                    left: a,
                    right: b,
                    len: total_len,
                    latin1: lat_a && lat_b,
                },
                &combined,
            );
        }
        let sa = self.get_string(a)?;
        let sb = self.get_string(b)?;
        let joined = JsString::try_concat(&sa, &sb).ok_or(GcError::OutOfMemory)?;
        drop(sa);
        drop(sb);
        self.alloc_string(joined, &combined)
    }

    #[inline]
    pub fn get_object(&self, handle: ObjectHandle) -> Result<&HeapObject, GcError> {
        match self.objects.get(handle.0 as usize) {
            Some(HandleSlot::Occupied(obj)) => Ok(obj),
            _ => Err(GcError::InvalidHandle),
        }
    }

    #[inline]
    pub fn get_object_mut(&mut self, handle: ObjectHandle) -> Result<&mut HeapObject, GcError> {
        match self.objects.get_mut(handle.0 as usize) {
            Some(HandleSlot::Occupied(obj)) => Ok(obj),
            _ => Err(GcError::InvalidHandle),
        }
    }

    #[inline]
    pub fn get_string(&self, handle: StringHandle) -> Result<Cow<'_, JsString>, GcError> {
        match self.get_string_entry(handle)? {
            StringEntry::Flat(s) => Ok(Cow::Borrowed(s)),
            entry => Ok(Cow::Owned(self.materialize_cons(
                handle,
                entry.len(),
                entry.is_latin1(),
            )?)),
        }
    }

    pub fn get_own_property(
        &self,
        handle: ObjectHandle,
        name: AtomId,
    ) -> Result<Option<Value>, GcError> {
        let obj = self.get_object(handle)?;
        let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
        Ok(shape.lookup(name).map(|d| obj.get_slot(d.slot as usize)))
    }

    pub fn has_own_property(&self, handle: ObjectHandle, name: AtomId) -> Result<bool, GcError> {
        let obj = self.get_object(handle)?;
        let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
        Ok(shape.lookup(name).is_some())
    }

    pub fn has_property(&self, handle: ObjectHandle, name: AtomId) -> Result<bool, GcError> {
        let mut cur = Some(handle);
        let mut guard = 0usize;
        while let Some(h) = cur {
            if guard > 256 {
                break;
            }
            guard += 1;
            let obj = self.get_object(h)?;
            let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
            if shape.lookup(name).is_some() {
                return Ok(true);
            }
            cur = shape.prototype;
        }
        Ok(false)
    }

    pub fn delete_property(&mut self, handle: ObjectHandle, name: AtomId) -> Result<bool, GcError> {
        let shape_id = self.get_object(handle)?.shape;
        let old_shape = self
            .shapes
            .get(shape_id)
            .ok_or(GcError::InvalidHandle)?
            .clone();
        let Some(desc) = old_shape.lookup(name) else {
            return Ok(true);
        };
        if !desc.attrs.is_configurable() {
            return Ok(false);
        }
        let slot = desc.slot as usize;
        let is_dictionary = old_shape.is_dictionary;
        let mut next = old_shape;
        next.transitions.clear();
        next.properties.retain(|p| p.name != name);
        next.push_free_slot(desc.slot);
        next.is_dictionary = true;
        next.rebuild_dict_index();
        let new_shape_id = self
            .shapes
            .try_alloc_shape(next)
            .ok_or(GcError::OutOfMemory)?;
        let _ = is_dictionary;
        let obj = self.get_object_mut(handle)?;
        obj.shape = new_shape_id;
        let _ = obj.set_slot(slot, Value::UNDEFINED);
        self.bump_proto_epoch();
        Ok(true)
    }

    pub fn instance_of(
        &self,
        value: ObjectHandle,
        expected_proto: ObjectHandle,
    ) -> Result<bool, GcError> {
        let mut cur = self.get_prototype(value)?;
        let mut guard = 0usize;
        while let Some(h) = cur {
            if h == expected_proto {
                return Ok(true);
            }
            if guard > 256 {
                break;
            }
            guard += 1;
            cur = self.get_prototype(h)?;
        }
        Ok(false)
    }

    pub fn get_property(&self, handle: ObjectHandle, name: AtomId) -> Result<Value, GcError> {
        let mut cur = Some(handle);
        let mut guard = 0usize;
        while let Some(h) = cur {
            if guard > 256 {
                break;
            }
            guard += 1;
            let obj = self.get_object(h)?;
            let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
            if let Some(desc) = shape.lookup(name) {
                return Ok(obj.get_slot(desc.slot as usize));
            }
            cur = shape.prototype;
        }
        Ok(Value::UNDEFINED)
    }

    pub fn get_own_property_descriptor_info(
        &self,
        handle: ObjectHandle,
        name: AtomId,
    ) -> Result<Option<(Value, PropertyAttrs)>, GcError> {
        let obj = self.get_object(handle)?;
        let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
        Ok(shape
            .lookup(name)
            .map(|d| (obj.get_slot(d.slot as usize), d.attrs)))
    }

    pub fn own_property_names(
        &self,
        handle: ObjectHandle,
        atoms: &AtomTable,
    ) -> Result<Vec<AtomId>, GcError> {
        self.own_keys(handle, atoms, false)
    }
    fn own_keys(
        &self,
        handle: ObjectHandle,
        atoms: &AtomTable,
        enumerable: bool,
    ) -> Result<Vec<AtomId>, GcError> {
        let obj = self.get_object(handle)?;
        let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
        let mut keys: Vec<_> = shape
            .properties
            .iter()
            .filter(|p| (!enumerable || p.attrs.is_enumerable()) && !atoms.is_private_atom(p.name))
            .map(|p| p.name)
            .collect();
        sort_ordinary_own_keys(atoms, &mut keys);
        Ok(keys)
    }
    pub fn is_extensible(&self, handle: ObjectHandle) -> Result<bool, GcError> {
        Ok(self.get_object(handle)?.is_extensible())
    }

    pub fn prevent_extensions(&mut self, handle: ObjectHandle) -> Result<(), GcError> {
        self.get_object_mut(handle)?.flags &= !OBJ_FLAG_EXTENSIBLE;
        Ok(())
    }

    pub fn seal(&mut self, handle: ObjectHandle) -> Result<(), GcError> {
        let old_shape_id = self.get_object(handle)?.shape;
        let mut next = self
            .shapes
            .get(old_shape_id)
            .ok_or(GcError::InvalidHandle)?
            .clone();
        next.transitions.clear();
        for p in &mut next.properties {
            p.attrs = PropertyAttrs(p.attrs.0 & !PropertyAttrs::CONFIGURABLE);
        }
        let new_shape_id = self
            .shapes
            .try_alloc_shape(next)
            .ok_or(GcError::OutOfMemory)?;
        let obj = self.get_object_mut(handle)?;
        obj.shape = new_shape_id;
        obj.flags &= !OBJ_FLAG_EXTENSIBLE;
        if obj.is_proto() {
            self.bump_proto_epoch();
        }
        Ok(())
    }

    pub fn freeze(&mut self, handle: ObjectHandle) -> Result<(), GcError> {
        let old_shape_id = self.get_object(handle)?.shape;
        let mut next = self
            .shapes
            .get(old_shape_id)
            .ok_or(GcError::InvalidHandle)?
            .clone();
        next.transitions.clear();
        for p in &mut next.properties {
            let mask = if p.attrs.is_accessor() {
                !PropertyAttrs::CONFIGURABLE
            } else {
                !(PropertyAttrs::CONFIGURABLE | PropertyAttrs::WRITABLE)
            };
            p.attrs = PropertyAttrs(p.attrs.0 & mask);
        }
        let new_shape_id = self
            .shapes
            .try_alloc_shape(next)
            .ok_or(GcError::OutOfMemory)?;
        let obj = self.get_object_mut(handle)?;
        obj.shape = new_shape_id;
        obj.flags &= !OBJ_FLAG_EXTENSIBLE;
        if matches!(obj.kind, ObjectKind::Array(_)) {
            obj.flags |= OBJ_FLAG_ARRAY_LEN_READONLY;
        }
        if obj.is_proto() {
            self.bump_proto_epoch();
        }
        Ok(())
    }

    pub fn is_sealed(&self, handle: ObjectHandle) -> Result<bool, GcError> {
        let obj = self.get_object(handle)?;
        if obj.is_extensible() {
            return Ok(false);
        }
        let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
        Ok(shape.properties.iter().all(|p| !p.attrs.is_configurable()))
    }

    pub fn is_frozen(&self, handle: ObjectHandle) -> Result<bool, GcError> {
        let obj = self.get_object(handle)?;
        if obj.is_extensible() {
            return Ok(false);
        }
        if matches!(obj.kind, ObjectKind::Array(_)) && !obj.is_array_len_readonly() {
            return Ok(false);
        }
        let shape = self.shapes.get(obj.shape).ok_or(GcError::InvalidHandle)?;
        Ok(shape.properties.iter().all(|p| {
            !p.attrs.is_configurable() && (p.attrs.is_accessor() || !p.attrs.is_writable())
        }))
    }

    /// Define o redefine una propiedad (para `Object.defineProperty` y `get`/`set`).
    pub fn define_property(
        &mut self,
        handle: ObjectHandle,
        name: AtomId,
        value: Value,
        attrs: PropertyAttrs,
        roots: &dyn TraceRoots,
    ) -> Result<bool, GcError> {
        let (shape_id, extensible) = {
            let o = self.get_object(handle)?;
            (o.shape, o.is_extensible())
        };
        let (existing, old_is_dict) = {
            let s = self.shapes.get(shape_id).ok_or(GcError::InvalidHandle)?;
            (s.lookup(name), s.is_dictionary)
        };
        if let Some(existing) = existing {
            if !existing.attrs.is_configurable()
                && !(existing.attrs.is_writable()
                    && attrs.0 == existing.attrs.0 & !PropertyAttrs::WRITABLE)
            {
                return Ok(false);
            }
            let mut next = self
                .shapes
                .get(shape_id)
                .ok_or(GcError::InvalidHandle)?
                .clone();
            next.transitions.clear();
            for p in &mut next.properties {
                if p.name == name {
                    p.attrs = attrs;
                }
            }
            if next.is_dictionary {
                next.rebuild_dict_index();
            }
            let new_shape_id = self
                .shapes
                .try_alloc_shape(next)
                .ok_or(GcError::OutOfMemory)?;
            self.write_barrier(handle, value);
            let (added, was_proto) = {
                let obj = self.get_object_mut(handle)?;
                obj.shape = new_shape_id;
                (obj.set_slot(existing.slot as usize, value)?, obj.is_proto())
            };
            if was_proto || old_is_dict {
                self.bump_proto_epoch();
            }
            if added > 0 {
                let pinned = [Value::from_object(handle), value];
                self.charge_bytes(
                    added,
                    &CombinedRoots {
                        outer: roots,
                        local: &pinned,
                    },
                )?;
                self.record_alloc(AllocCategory::Overflow, added);
            }
            return Ok(true);
        }
        if !extensible {
            return Ok(false);
        }
        let (new_shape, slot) = self
            .shapes
            .transition_add(shape_id, name, attrs)
            .ok_or(GcError::OutOfMemory)?;
        self.write_barrier(handle, value);
        let (added, was_proto) = {
            let obj = self.get_object_mut(handle)?;
            obj.shape = new_shape;
            (obj.set_slot(slot as usize, value)?, obj.is_proto())
        };
        if was_proto || old_is_dict {
            self.bump_proto_epoch();
        }
        if added > 0 {
            let pinned = [Value::from_object(handle), value];
            self.charge_bytes(
                added,
                &CombinedRoots {
                    outer: roots,
                    local: &pinned,
                },
            )?;
            self.record_alloc(AllocCategory::Overflow, added);
        }
        Ok(true)
    }

    pub fn set_property_attrs(
        &mut self,
        handle: ObjectHandle,
        name: AtomId,
        value: Value,
        attrs: PropertyAttrs,
        roots: &dyn TraceRoots,
    ) -> Result<(), GcError> {
        let _ = self.set_property_attrs_checked(handle, name, value, attrs, roots)?;
        Ok(())
    }

    pub fn set_property_attrs_checked(
        &mut self,
        handle: ObjectHandle,
        name: AtomId,
        value: Value,
        attrs: PropertyAttrs,
        roots: &dyn TraceRoots,
    ) -> Result<bool, GcError> {
        let (shape_id, extensible) = {
            let o = self.get_object(handle)?;
            (o.shape, o.is_extensible())
        };
        let was_dict = self.shapes.get(shape_id).is_some_and(|s| s.is_dictionary);
        let existing = self
            .shapes
            .get(shape_id)
            .ok_or(GcError::InvalidHandle)?
            .lookup(name);
        if let Some(desc) = existing {
            if !desc.attrs.is_writable() {
                return Ok(false);
            }
            self.write_barrier(handle, value);
            let (added, was_proto) = {
                let obj = self.get_object_mut(handle)?;
                (obj.set_slot(desc.slot as usize, value)?, obj.is_proto())
            };
            if was_proto {
                self.bump_proto_epoch();
            }
            if added > 0 {
                let pinned = [Value::from_object(handle), value];
                self.charge_bytes(
                    added,
                    &CombinedRoots {
                        outer: roots,
                        local: &pinned,
                    },
                )?;
                self.record_alloc(AllocCategory::Overflow, added);
            }
            return Ok(true);
        }
        if !extensible {
            return Ok(false);
        }
        let (new_shape, slot) = self
            .shapes
            .transition_add(shape_id, name, attrs)
            .ok_or(GcError::OutOfMemory)?;
        self.write_barrier(handle, value);
        let (added, was_proto) = {
            let obj = self.get_object_mut(handle)?;
            obj.shape = new_shape;
            (obj.set_slot(slot as usize, value)?, obj.is_proto())
        };
        if was_proto || was_dict {
            self.bump_proto_epoch();
        }
        if added > 0 {
            let pinned = [Value::from_object(handle), value];
            self.charge_bytes(
                added,
                &CombinedRoots {
                    outer: roots,
                    local: &pinned,
                },
            )?;
            self.record_alloc(AllocCategory::Overflow, added);
        }
        Ok(true)
    }

    /// Aplica una transición IC de propiedad hacia `to_shape` en un slot (incl.
    /// `overflow`), cobrando memoria antes de mutar la forma del objeto.
    pub fn set_slot_transition(
        &mut self,
        handle: ObjectHandle,
        to_shape: ShapeId,
        slot: usize,
        value: Value,
        roots: &dyn TraceRoots,
    ) -> Result<(), GcError> {
        let added = if slot >= INLINE_SLOTS {
            let obj = self.get_object(handle)?;
            let needed = (slot - INLINE_SLOTS) + 1;
            let cur_len = obj.overflow.as_ref().map_or(0, |o| o.len());
            needed.saturating_sub(cur_len) * core::mem::size_of::<Value>()
        } else {
            0
        };
        if added > 0 {
            let pinned = [Value::from_object(handle), value];
            self.charge_bytes(
                added,
                &CombinedRoots {
                    outer: roots,
                    local: &pinned,
                },
            )?;
        }
        self.write_barrier(handle, value);
        let obj = self.get_object_mut(handle)?;
        match obj.set_slot(slot, value) {
            Ok(actual_added) => {
                obj.shape = to_shape;
                if actual_added > 0 {
                    self.record_alloc(AllocCategory::Overflow, actual_added);
                }
                Ok(())
            }
            Err(e) => {
                if added > 0 {
                    self.apply_byte_delta(-(added as isize));
                }
                Err(e)
            }
        }
    }

    pub fn set_property(
        &mut self,
        handle: ObjectHandle,
        name: AtomId,
        value: Value,
        roots: &dyn TraceRoots,
    ) -> Result<(), GcError> {
        self.set_property_attrs(handle, name, value, PropertyAttrs::DATA_DEFAULT, roots)
    }

    pub fn own_enumerable_keys(
        &self,
        handle: ObjectHandle,
        atoms: &AtomTable,
    ) -> Result<Vec<AtomId>, GcError> {
        self.own_keys(handle, atoms, true)
    }
    pub fn get_prototype(&self, handle: ObjectHandle) -> Result<Option<ObjectHandle>, GcError> {
        let obj = self.get_object(handle)?;
        Ok(self.shapes.get(obj.shape).and_then(|s| s.prototype))
    }

    pub fn set_prototype(
        &mut self,
        handle: ObjectHandle,
        proto: Option<ObjectHandle>,
    ) -> Result<(), GcError> {
        if let Some(p) = proto {
            let mut cur = Some(p);
            let mut guard = 0usize;
            while let Some(h) = cur {
                if h == handle || guard > 256 {
                    return Err(GcError::InvalidPrototype);
                }
                guard += 1;
                let obj = self.get_object(h)?;
                cur = self.shapes.get(obj.shape).and_then(|shape| shape.prototype);
            }
        }
        let shape_id = self.get_object(handle)?.shape;
        let new_shape = self
            .shapes
            .try_set_prototype(shape_id, proto)
            .ok_or(GcError::OutOfMemory)?;
        if let Some(p) = proto
            && let Some(HandleSlot::Occupied(po)) = self.objects.get_mut(p.0 as usize)
        {
            po.flags |= OBJ_FLAG_IS_PROTO;
        }

        self.get_object_mut(handle)?.shape = new_shape;
        self.bump_proto_epoch();
        Ok(())
    }

    /// Ruta rápida de `Array.prototype.push(v)` cuando el almacenamiento ya
    /// tiene capacidad libre y no requiere promoción, GC ni hooks.
    #[inline]
    pub fn try_array_push_fast(
        &mut self,
        handle: ObjectHandle,
        value: Value,
        array_base_shape: negu_runtime::ShapeId,
    ) -> Option<usize> {
        if self.gc_zeal != 0 || self.alloc_hook.is_some() {
            return None;
        }
        let est = core::mem::size_of::<Value>();
        if self.allocated_bytes.saturating_add(est) > self.config.heap_limit_bytes {
            return None;
        }
        let (delta, len) = match self.objects.get_mut(handle.0 as usize)? {
            HandleSlot::Occupied(obj)
                if obj.shape == array_base_shape
                    && !obj.is_proto()
                    && obj.is_extensible()
                    && !obj.is_array_len_readonly() =>
            {
                let ObjectKind::Array(arr) = &mut obj.kind else {
                    return None;
                };
                match arr.as_mut() {
                    ArrayStorage::UnboxedI32(v) if v.len() < v.capacity() => {
                        let i = value.as_int32()?;
                        v.push(i);
                        (core::mem::size_of::<i32>(), v.len())
                    }
                    ArrayStorage::Compact64(v) if v.len() < v.capacity() && !value.is_hole() => {
                        v.push(value);
                        (core::mem::size_of::<Value>(), v.len())
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        #[cfg(feature = "gc-cohort-stats")]
        self.write_barrier(handle, value);
        self.allocated_bytes = self.allocated_bytes.saturating_add(delta);
        if self.allocated_bytes > self.peak_bytes {
            self.peak_bytes = self.allocated_bytes;
        }
        Some(len)
    }

    pub fn array_push(
        &mut self,
        handle: ObjectHandle,
        value: Value,
        roots: &dyn TraceRoots,
    ) -> Result<usize, GcError> {
        let est = core::mem::size_of::<Value>();
        let zeal = self.should_zeal_collect();
        if zeal || self.allocated_bytes.saturating_add(est) > self.config.heap_limit_bytes {
            let pinned = [Value::from_object(handle), value];
            self.collect(&CombinedRoots {
                outer: roots,
                local: &pinned,
            });
        }
        if self.allocated_bytes.saturating_add(est) > self.config.heap_limit_bytes {
            return Err(GcError::OutOfMemory);
        }
        self.write_barrier(handle, value);
        let (delta, len) = match &mut self.get_object_mut(handle)?.kind {
            ObjectKind::Array(arr) => {
                let d = arr.push(value)?;
                (d, arr.len())
            }
            _ => return Err(GcError::InvalidHandle),
        };
        self.apply_byte_delta(delta);
        Ok(len)
    }

    pub fn array_pop(&mut self, handle: ObjectHandle) -> Result<Value, GcError> {
        let (val, delta) = match &mut self.get_object_mut(handle)?.kind {
            ObjectKind::Array(arr) => arr.pop(),
            _ => return Err(GcError::InvalidHandle),
        };
        self.apply_byte_delta(delta);
        Ok(val)
    }

    pub fn array_set(
        &mut self,
        handle: ObjectHandle,
        index: usize,
        value: Value,
        roots: &dyn TraceRoots,
    ) -> Result<(), GcError> {
        let est = match &self.get_object(handle)?.kind {
            ObjectKind::Array(arr) => arr.estimate_set_delta(index, value),
            _ => return Err(GcError::InvalidHandle),
        };
        let zeal = self.should_zeal_collect();
        if zeal
            || (est > 0 && self.allocated_bytes.saturating_add(est) > self.config.heap_limit_bytes)
        {
            let pinned = [Value::from_object(handle), value];
            self.collect(&CombinedRoots {
                outer: roots,
                local: &pinned,
            });
        }
        if est > 0 && self.allocated_bytes.saturating_add(est) > self.config.heap_limit_bytes {
            return Err(GcError::OutOfMemory);
        }
        self.write_barrier(handle, value);
        let obj = self.get_object_mut(handle)?;
        let is_proto = obj.is_proto();
        let delta = match &mut obj.kind {
            ObjectKind::Array(arr) => arr.set(index, value)?,
            _ => return Err(GcError::InvalidHandle),
        };
        if is_proto {
            self.bump_proto_epoch();
        }
        self.apply_byte_delta(delta);
        Ok(())
    }

    pub fn array_get(&self, handle: ObjectHandle, index: usize) -> Result<Value, GcError> {
        match &self.get_object(handle)?.kind {
            ObjectKind::Array(arr) => Ok(arr.get(index)),
            _ => Err(GcError::InvalidHandle),
        }
    }

    pub fn array_len(&self, handle: ObjectHandle) -> Result<usize, GcError> {
        match &self.get_object(handle)?.kind {
            ObjectKind::Array(arr) => Ok(arr.len()),
            _ => Err(GcError::InvalidHandle),
        }
    }

    /// Sustituye el almacenamiento de un array plano y extensible tras ordenar,
    /// devolviendo `Ok(false)` si el receptor dejó de ser denso/ordinario.
    pub fn replace_array_from_sorted(
        &mut self,
        handle: ObjectHandle,
        values: &[Value],
        total_len: usize,
        base_shape: ShapeId,
        roots: &dyn TraceRoots,
    ) -> Result<bool, GcError> {
        let before_bytes = {
            let obj = self.get_object(handle)?;
            if obj.shape != base_shape || !obj.is_extensible() || obj.is_proto() {
                return Ok(false);
            }
            match &obj.kind {
                ObjectKind::Array(arr) if arr.len() == total_len => arr.byte_len(),
                _ => return Ok(false),
            }
        };
        let all_i32 = values.len() == total_len && values.iter().all(|v| v.as_int32().is_some());
        if total_len > SPARSE_ARRAY_MIN_LEN && values.len().saturating_mul(4) < total_len {
            return Ok(false);
        }
        let new_bytes = if all_i32 {
            total_len.saturating_mul(core::mem::size_of::<i32>())
        } else {
            total_len.saturating_mul(core::mem::size_of::<Value>())
        };
        let est_delta = new_bytes.saturating_sub(before_bytes);
        if self.should_zeal_collect()
            || (est_delta > 0
                && self.allocated_bytes.saturating_add(est_delta) > self.config.heap_limit_bytes)
        {
            self.collect(roots);
        }
        let obj = self.get_object(handle)?;
        if obj.shape != base_shape || !obj.is_extensible() || obj.is_proto() {
            return Ok(false);
        }
        let before_bytes = match &obj.kind {
            ObjectKind::Array(arr) if arr.len() == total_len => arr.byte_len(),
            _ => return Ok(false),
        };
        if est_delta > 0
            && self.allocated_bytes.saturating_add(est_delta) > self.config.heap_limit_bytes
        {
            return Err(GcError::OutOfMemory);
        }
        let new_storage = if all_i32 {
            let mut ints = Vec::new();
            ints.try_reserve_exact(total_len)
                .map_err(|_| GcError::OutOfMemory)?;
            for &v in values {
                ints.push(v.as_int32().unwrap_or_default());
            }
            ArrayStorage::UnboxedI32(ints)
        } else {
            let mut buf = Vec::new();
            buf.try_reserve_exact(total_len)
                .map_err(|_| GcError::OutOfMemory)?;
            buf.extend_from_slice(values);
            buf.resize(total_len, Value::HOLE);
            ArrayStorage::Compact64(buf)
        };
        for &v in values {
            self.write_barrier(handle, v);
        }
        let delta = new_storage.byte_len() as isize - before_bytes as isize;
        let obj_mut = self.get_object_mut(handle)?;
        if let ObjectKind::Array(arr) = &mut obj_mut.kind {
            **arr = new_storage;
        } else {
            return Ok(false);
        }
        self.apply_byte_delta(delta);
        Ok(true)
    }

    pub fn array_set_len(&mut self, handle: ObjectHandle, new_len: usize) -> Result<(), GcError> {
        let delta = match &mut self.get_object_mut(handle)?.kind {
            ObjectKind::Array(arr) => arr.truncate(new_len),
            _ => return Err(GcError::InvalidHandle),
        };
        self.apply_byte_delta(delta);
        Ok(())
    }

    pub fn array_len_writable(&self, handle: ObjectHandle) -> Result<bool, GcError> {
        Ok(!self.get_object(handle)?.is_array_len_readonly())
    }

    pub fn set_array_len_readonly(&mut self, handle: ObjectHandle) -> Result<(), GcError> {
        self.get_object_mut(handle)?.flags |= OBJ_FLAG_ARRAY_LEN_READONLY;
        Ok(())
    }

    /// Ajusta `length` conforme a ECMA-262 §10.4.2.4, respetando
    /// `writable: false` y propiedades indexadas no configurables.
    pub fn array_set_length(
        &mut self,
        handle: ObjectHandle,
        new_len: usize,
        atoms: &negu_runtime::AtomTable,
        roots: &dyn TraceRoots,
    ) -> Result<bool, GcError> {
        let (cur_len, readonly, est) = {
            let obj = self.get_object(handle)?;
            match &obj.kind {
                ObjectKind::Array(arr) => (
                    arr.len(),
                    obj.is_array_len_readonly(),
                    arr.estimate_set_len_delta(new_len),
                ),
                _ => return Err(GcError::InvalidHandle),
            }
        };
        if readonly {
            return Ok(new_len == cur_len);
        }
        if new_len == cur_len {
            return Ok(true);
        }
        if new_len < cur_len {
            let mut blocked: Option<usize> = None;
            let prop_names = self.own_property_names(handle, atoms)?;
            for atom in prop_names.into_iter().rev() {
                if let Some(s) = atoms.get_utf8_lossy(atom)
                    && let Ok(idx) = s.parse::<u32>()
                    && idx < u32::MAX
                    && idx.to_string() == s
                    && (idx as usize) >= new_len
                    && !self.delete_property(handle, atom)?
                {
                    let floor = (idx as usize).saturating_add(1);
                    blocked = Some(blocked.map_or(floor, |prev| prev.max(floor)));
                }
            }
            let target = blocked.unwrap_or(new_len);
            let delta = match &mut self.get_object_mut(handle)?.kind {
                ObjectKind::Array(arr) => arr.truncate(target),
                _ => return Err(GcError::InvalidHandle),
            };
            self.apply_byte_delta(delta);
            return Ok(blocked.is_none());
        }
        let zeal = self.should_zeal_collect();
        if zeal
            || (est > 0 && self.allocated_bytes.saturating_add(est) > self.config.heap_limit_bytes)
        {
            let pinned = [Value::from_object(handle)];
            self.collect(&CombinedRoots {
                outer: roots,
                local: &pinned,
            });
        }
        if est > 0 && self.allocated_bytes.saturating_add(est) > self.config.heap_limit_bytes {
            return Err(GcError::OutOfMemory);
        }
        let delta = match &mut self.get_object_mut(handle)?.kind {
            ObjectKind::Array(arr) => arr.set_len(new_len)?,
            _ => return Err(GcError::InvalidHandle),
        };
        self.apply_byte_delta(delta);
        Ok(true)
    }

    /// Ejecuta un ciclo completo de Mark-and-Sweep preciso, iterativo y con
    /// punto fijo de ephemerons para `WeakMap`/`WeakSet` (`ADR-0009`, `ADR-0022`).
    pub fn collect(&mut self, roots: &dyn TraceRoots) -> usize {
        #[cfg(feature = "gc-timing")]
        if let Some(start) = self.gc_start_hook {
            start();
        }
        let clock = self.gc_clock.as_ref().map(|c| alloc::rc::Rc::clone(&c.0));
        let gc_t0 = clock.as_ref().map(|c| c());
        let before_bytes = self.allocated_bytes;
        let mut scratch = self.scratch.take().unwrap_or_default();
        let mut worklist = core::mem::take(&mut scratch.gc_worklist);
        worklist.clear();
        let mut str_worklist = core::mem::take(&mut scratch.gc_str_worklist);
        str_worklist.clear();
        let mut obj_marks = core::mem::take(&mut scratch.gc_obj_marks);
        obj_marks.clear();
        let mut str_marks = core::mem::take(&mut scratch.gc_str_marks);
        str_marks.clear();
        let mut bigint_marks = core::mem::take(&mut scratch.gc_bigint_marks);
        bigint_marks.clear();
        let mut live_weak_maps = core::mem::take(&mut scratch.gc_live_weak_maps);
        live_weak_maps.clear();
        obj_marks.resize(self.objects.len().div_ceil(64), 0);
        str_marks.resize(self.strings.len().div_ceil(64), 0);
        let has_bigints = !self.bigints.is_empty();
        if has_bigints {
            bigint_marks.resize(self.bigints.len().div_ceil(64), 0);
        }
        let mut ephemeron_passes = 0u32;

        {
            let mut tracer = Tracer {
                obj_worklist: &mut worklist,
                str_worklist: &mut str_worklist,
                obj_marks: &mut obj_marks,
                str_marks: &mut str_marks,
                bigint_marks: &mut bigint_marks,
            };
            roots.trace(&mut tracer);
            for &(cb, held) in &self.pending_finalizers {
                tracer.mark_value(cb);
                tracer.mark_value(held);
            }
        }

        // Bucle externo de punto fijo para ephemerons: mientras una clave `k`
        // de un `WeakMap` vivo esté marcada, su valor `v` se vuelve alcanzable.
        loop {
            while !worklist.is_empty() || !str_worklist.is_empty() {
                while let Some(handle) = worklist.pop() {
                    let Some(HandleSlot::Occupied(obj)) = self.objects.get(handle.0 as usize)
                    else {
                        continue;
                    };
                    let mut tracer = Tracer {
                        obj_worklist: &mut worklist,
                        str_worklist: &mut str_worklist,
                        obj_marks: &mut obj_marks,
                        str_marks: &mut str_marks,
                        bigint_marks: &mut bigint_marks,
                    };
                    if let Some(shape) = self.shapes.get(obj.shape)
                        && let Some(proto) = shape.prototype
                    {
                        tracer.mark_object(proto);
                    }
                    for &slot in &obj.inline_slots {
                        tracer.mark_value(slot);
                    }
                    if let Some(ov) = &obj.overflow {
                        for &slot in ov.iter() {
                            tracer.mark_value(slot);
                        }
                    }
                    if matches!(obj.kind, ObjectKind::Ordinary) {
                        continue;
                    }
                    match &obj.kind {
                        ObjectKind::Ordinary
                        | ObjectKind::ArrayBuffer(_)
                        | ObjectKind::SharedArrayBuffer(_)
                        | ObjectKind::HostObject(_)
                        | ObjectKind::WeakRef(_) => {}
                        ObjectKind::FinalizationRegistry(fr) => {
                            tracer.mark_value(fr.callback);
                            for e in &fr.entries {
                                tracer.mark_value(e.held_value);
                            }
                        }
                        ObjectKind::Array(arr) => match arr.as_ref() {
                            ArrayStorage::UnboxedI32(_) => {}
                            ArrayStorage::Compact64(vals) => {
                                for &v in vals {
                                    tracer.mark_value(v);
                                }
                            }
                            ArrayStorage::Sparse { entries, .. } => {
                                for &v in entries.values() {
                                    tracer.mark_value(v);
                                }
                            }
                        },
                        ObjectKind::Function(func) => {
                            for &v in &func.upvalues {
                                tracer.mark_value(v);
                            }
                        }
                        ObjectKind::Error(err) => {
                            tracer.mark_string(err.message);
                            if let Some(h) = err.stack {
                                tracer.mark_string(h)
                            }
                        }
                        ObjectKind::Upvalue(v) | ObjectKind::PrimitiveWrapper(v) => {
                            tracer.mark_value(*v);
                        }
                        ObjectKind::BoundFunction(b) => {
                            tracer.mark_object(b.target);
                            tracer.mark_value(b.this_arg);
                            for &a in &b.bound_args {
                                tracer.mark_value(a);
                            }
                        }
                        ObjectKind::Accessor(acc) => {
                            if let Some(g) = acc.getter {
                                tracer.mark_value(g);
                            }
                            if let Some(s) = acc.setter {
                                tracer.mark_value(s);
                            }
                        }
                        ObjectKind::Map(entries) => {
                            for &(k, v) in entries.iter() {
                                tracer.mark_value(k);
                                tracer.mark_value(v);
                            }
                        }
                        ObjectKind::Set(values) => {
                            for &(v, _) in values.iter() {
                                tracer.mark_value(v);
                            }
                        }
                        ObjectKind::WeakMap(_) => {
                            live_weak_maps.push(handle);
                        }
                        ObjectKind::WeakSet(_) => {
                            // Las claves débiles no mantienen vivos los objetos.
                        }
                        ObjectKind::TypedArray(ta) => {
                            tracer.mark_object(ta.buffer);
                        }
                        ObjectKind::DataView(dv) => {
                            tracer.mark_object(dv.buffer);
                        }
                        ObjectKind::Proxy {
                            target,
                            handler,
                            revoked,
                        } => {
                            if !*revoked {
                                tracer.mark_object(*target);
                                tracer.mark_object(*handler);
                            }
                        }
                        ObjectKind::RegExp(re) => {
                            tracer.mark_string(re.pattern);
                            tracer.mark_string(re.flags);
                        }
                        ObjectKind::Promise(p) => {
                            tracer.mark_value(p.result);
                            for r in &p.reactions {
                                if let Some(f) = r.on_fulfilled {
                                    tracer.mark_value(f);
                                }
                                if let Some(f) = r.on_rejected {
                                    tracer.mark_value(f);
                                }
                                tracer.mark_object(r.child);
                            }
                        }
                        ObjectKind::Generator(g) => {
                            if let Some(c) = g.closure {
                                tracer.mark_object(c);
                            }
                            tracer.mark_value(g.this_val);
                            if let Some(v) = g.saved_return {
                                tracer.mark_value(v);
                            }
                            for &v in &g.regs {
                                tracer.mark_value(v);
                            }
                            if let Some(args) = &g.args {
                                for &a in args {
                                    tracer.mark_value(a);
                                }
                            }
                            for (_, vals, _) in &g.saved_iters {
                                for &v in vals {
                                    tracer.mark_value(v);
                                }
                            }
                            if let Some(p) = g.async_promise {
                                tracer.mark_object(p);
                            }
                        }
                    }
                }
                while let Some(sh) = str_worklist.pop() {
                    let (l, r) = match self.strings.get(sh.0 as usize) {
                        Some(HandleSlot::Occupied(StringEntry::Cons { left, right, .. })) => {
                            (*left, Some(*right))
                        }
                        Some(HandleSlot::Occupied(StringEntry::Tail { left, .. })) => (*left, None),
                        _ => continue,
                    };
                    if bitset_set(&mut str_marks, l.0 as usize) {
                        str_worklist.push(l);
                    }
                    if let Some(r) = r
                        && bitset_set(&mut str_marks, r.0 as usize)
                    {
                        str_worklist.push(r);
                    }
                }
            }

            if live_weak_maps.is_empty() {
                break;
            }
            let mut discovered = false;
            ephemeron_passes = ephemeron_passes.saturating_add(1);
            for &wm_handle in &live_weak_maps {
                let Some(HandleSlot::Occupied(obj)) = self.objects.get(wm_handle.0 as usize) else {
                    continue;
                };
                if let ObjectKind::WeakMap(entries) = &obj.kind {
                    for &(k, v) in entries.iter() {
                        if bitset_get(&obj_marks, k.0 as usize) {
                            let prev_w = worklist.len();
                            let prev_s = str_worklist.len();
                            let mut tracer = Tracer {
                                obj_worklist: &mut worklist,
                                str_worklist: &mut str_worklist,
                                obj_marks: &mut obj_marks,
                                str_marks: &mut str_marks,
                                bigint_marks: &mut bigint_marks,
                            };
                            tracer.mark_value(v);
                            if worklist.len() > prev_w || str_worklist.len() > prev_s {
                                discovered = true;
                            }
                        }
                    }
                }
            }
            if !discovered {
                break;
            }
        }

        // Fase Sweep: poda entradas débiles con claves muertas, recicla handles
        // (o los pone en cuarentena bajo gc_zeal para detectar ABA/UAF) y recalcula bytes vivos.
        let fixed_mode = self.has_fixed_limits();
        let quarantine = self.gc_zeal > 0 && !fixed_mode;
        let can_trim = !fixed_mode && !quarantine;
        let mut live_bytes = 0usize;
        let mut live_objs = 0usize;
        let mut last_live_obj: Option<usize> = None;
        let mut released_host: Vec<u64> = Vec::new();
        #[cfg(feature = "gc-cohort-stats")]
        let mut cohort_sample = CohortCycleSample::default();
        for (idx, slot) in self.objects.iter_mut().enumerate() {
            if let HandleSlot::Occupied(obj) = slot {
                let survived = bitset_get(&obj_marks, idx);
                #[cfg(feature = "gc-cohort-stats")]
                {
                    let born = self
                        .obj_born_cycle
                        .get(idx)
                        .copied()
                        .unwrap_or(self.collections);
                    let cat = classify_object_kind(&obj.kind) as usize;
                    let cs = &mut self.cohort_stats.by_category[cat];
                    if born == self.collections {
                        cohort_sample.young_objs_total += 1;
                        cs.young_total += 1;
                        if survived {
                            cohort_sample.young_objs_survived += 1;
                            cs.young_survived += 1;
                        }
                    } else {
                        cohort_sample.old_objs_total += 1;
                        cs.old_total += 1;
                        if survived {
                            cohort_sample.old_objs_survived += 1;
                            cs.old_survived += 1;
                        }
                    }
                }
                if survived {
                    live_objs += 1;
                    last_live_obj = Some(idx);
                    let ov_bytes = obj
                        .overflow
                        .as_ref()
                        .map_or(0, |s| s.len() * core::mem::size_of::<Value>());
                    if matches!(obj.kind, ObjectKind::Ordinary) {
                        live_bytes = live_bytes
                            .saturating_add(OBJECT_HEADER_BYTES)
                            .saturating_add(ov_bytes);
                        continue;
                    }
                    match &mut obj.kind {
                        ObjectKind::WeakMap(entries) => {
                            entries.retain(|&(k, _)| bitset_get(&obj_marks, k.0 as usize));
                        }
                        ObjectKind::WeakSet(keys) => {
                            keys.retain(|&k| bitset_get(&obj_marks, k.0 as usize));
                        }
                        ObjectKind::WeakRef(target) => {
                            if let Some(t) = *target
                                && !bitset_get(&obj_marks, t.0 as usize)
                            {
                                *target = None;
                            }
                        }
                        ObjectKind::FinalizationRegistry(fr) => {
                            let cb = fr.callback;
                            let pending = &mut self.pending_finalizers;
                            fr.entries.retain_mut(|e| {
                                let target_alive = bitset_get(&obj_marks, e.target.0 as usize);
                                if target_alive {
                                    if let Some(tok) = e.unregister_token
                                        && !bitset_get(&obj_marks, tok.0 as usize)
                                    {
                                        e.unregister_token = None;
                                    }
                                    true
                                } else {
                                    pending.push((cb, e.held_value));
                                    false
                                }
                            });
                        }
                        _ => {}
                    }
                    let extra = object_extra_bytes(&obj.kind);
                    live_bytes = live_bytes
                        .saturating_add(OBJECT_HEADER_BYTES)
                        .saturating_add(ov_bytes)
                        .saturating_add(extra);
                } else {
                    if let ObjectKind::HostObject(h) = &obj.kind {
                        released_host.push(h.token);
                    }
                    if quarantine {
                        *slot = HandleSlot::Free(FREE_END);
                    } else {
                        *slot = HandleSlot::Free(self.free_obj_head);
                        self.free_obj_head = idx as u32;
                    }
                }
            }
        }
        self.pending_host_releases.extend(released_host);
        if can_trim {
            let new_obj_len = last_live_obj.map_or(0, |i| i + 1);
            if new_obj_len < self.objects.len() {
                self.objects.truncate(new_obj_len);
                #[cfg(feature = "gc-cohort-stats")]
                self.obj_born_cycle.truncate(new_obj_len);
                let mut head = FREE_END;
                for (i, slot) in self.objects.iter_mut().enumerate().rev() {
                    if matches!(slot, HandleSlot::Free(_)) {
                        *slot = HandleSlot::Free(head);
                        head = i as u32;
                    }
                }
                self.free_obj_head = head;
            }
        }

        let mut live_strs = 0usize;
        let mut last_live_str: Option<usize> = None;
        for (idx, slot) in self.strings.iter_mut().enumerate() {
            if let HandleSlot::Occupied(s) = slot {
                let survived = bitset_get(&str_marks, idx);
                #[cfg(feature = "gc-cohort-stats")]
                {
                    let born = self
                        .str_born_cycle
                        .get(idx)
                        .copied()
                        .unwrap_or(self.collections);
                    if born == self.collections {
                        cohort_sample.young_strs_total += 1;
                        self.cohort_stats.young_str_total += 1;
                        if survived {
                            cohort_sample.young_strs_survived += 1;
                            self.cohort_stats.young_str_survived += 1;
                        }
                    } else {
                        cohort_sample.old_strs_total += 1;
                        self.cohort_stats.old_str_total += 1;
                        if survived {
                            cohort_sample.old_strs_survived += 1;
                            self.cohort_stats.old_str_survived += 1;
                        }
                    }
                }
                if survived {
                    live_strs += 1;
                    last_live_str = Some(idx);
                    live_bytes = live_bytes
                        .saturating_add(STRING_HEADER_BYTES.saturating_add(s.byte_cost()));
                } else if quarantine {
                    *slot = HandleSlot::Free(FREE_END);
                } else {
                    *slot = HandleSlot::Free(self.free_str_head);
                    self.free_str_head = idx as u32;
                }
            }
        }
        if can_trim {
            let new_str_len = last_live_str.map_or(0, |i| i + 1);
            if new_str_len < self.strings.len() {
                self.strings.truncate(new_str_len);
                #[cfg(feature = "gc-cohort-stats")]
                self.str_born_cycle.truncate(new_str_len);
                let mut head = FREE_END;
                for (i, slot) in self.strings.iter_mut().enumerate().rev() {
                    if matches!(slot, HandleSlot::Free(_)) {
                        *slot = HandleSlot::Free(head);
                        head = i as u32;
                    }
                }
                self.free_str_head = head;
            }
        }

        let mut live_bigs = 0usize;
        if has_bigints {
            for (idx, slot) in self.bigints.iter_mut().enumerate() {
                if let HandleSlot::Occupied(b) = slot {
                    if bitset_get(&bigint_marks, idx) {
                        live_bigs += 1;
                        live_bytes = live_bytes
                            .saturating_add(BIGINT_HEADER_BYTES.saturating_add(b.byte_len()));
                    } else if quarantine {
                        *slot = HandleSlot::Free(FREE_END);
                    } else {
                        *slot = HandleSlot::Free(self.free_bigint_head);
                        self.free_bigint_head = idx as u32;
                    }
                }
            }
        }

        if !fixed_mode {
            let obj_words = self.objects.len().div_ceil(64);
            if obj_marks.capacity() > obj_words.saturating_mul(4) && obj_marks.capacity() > 1024 {
                obj_marks.shrink_to(obj_words.saturating_mul(2).max(64));
            }
            let str_words = self.strings.len().div_ceil(64);
            if str_marks.capacity() > str_words.saturating_mul(4) && str_marks.capacity() > 1024 {
                str_marks.shrink_to(str_words.saturating_mul(2).max(64));
            }
        }

        scratch.gc_worklist = worklist;
        scratch.gc_str_worklist = str_worklist;
        scratch.gc_obj_marks = obj_marks;
        scratch.gc_str_marks = str_marks;
        scratch.gc_bigint_marks = bigint_marks;
        scratch.gc_live_weak_maps = live_weak_maps;
        self.scratch = Some(scratch);
        self.live_objects = live_objs;
        self.live_strings = live_strs;
        self.live_bigints = live_bigs;
        self.allocated_bytes = live_bytes;
        let reclaimed = before_bytes.saturating_sub(live_bytes);
        self.bytes_reclaimed = self.bytes_reclaimed.saturating_add(reclaimed as u64);
        self.collections = self.collections.saturating_add(1);
        let pause_us = match (clock, gc_t0) {
            (Some(c), Some(start)) => ((c() - start).max(0.0) * 1000.0) as u64,
            _ => 0,
        };
        self.total_gc_pause_us = self.total_gc_pause_us.saturating_add(pause_us);
        let cycle_stats = GcCycleStats {
            cycle: self.collections,
            before_bytes,
            after_bytes: live_bytes,
            reclaimed_bytes: reclaimed,
            live_objects: live_objs,
            live_strings: live_strs,
            ephemeron_passes,
            pause_us,
        };
        self.last_cycle = Some(cycle_stats);
        #[cfg(feature = "gc-cohort-stats")]
        {
            cohort_sample.cycle = self.collections;
            cohort_sample.pause_us = pause_us;
            cohort_sample.reclaimed_bytes = reclaimed;
            cohort_sample.before_bytes = before_bytes;
            cohort_sample.after_bytes = live_bytes;
            cohort_sample.ephemeron_passes = ephemeron_passes;
            self.cohort_stats.cycles.push(cohort_sample);
        }
        if let Some(hook) = self.gc_hook.as_mut() {
            (hook.0)(cycle_stats);
        }

        let factor = if !fixed_mode
            && before_bytes > 0
            && reclaimed.saturating_mul(5) < before_bytes
            && live_bytes.saturating_mul(2) < self.config.heap_limit_bytes
        {
            self.max_growth_factor_pct
                .min(self.config.growth_factor_pct.saturating_add(50))
        } else {
            self.config.growth_factor_pct
        };
        let grown = live_bytes
            .saturating_mul(factor)
            .checked_div(100)
            .unwrap_or(self.config.heap_limit_bytes);
        let with_headroom = if !fixed_mode {
            grown.max(live_bytes.saturating_add(self.adaptive_headroom_bytes))
        } else {
            grown
        };
        self.next_gc_threshold = with_headroom
            .max(self.config.initial_gc_threshold)
            .min(self.config.heap_limit_bytes);

        reclaimed
    }
}

pub fn parse_canonical_index(atoms: &negu_runtime::AtomTable, atom: AtomId) -> Option<usize> {
    let s = atoms.get(atom)?;
    let len = s.len();
    if len == 0 {
        return None;
    }
    if len == 1 {
        let u = s.char_code_at(0)?;
        return if (b'0' as u16..=b'9' as u16).contains(&u) {
            Some((u - b'0' as u16) as usize)
        } else {
            None
        };
    }
    let first = s.char_code_at(0)?;
    if !(b'1' as u16..=b'9' as u16).contains(&first) {
        return None;
    }
    let mut val: usize = (first - b'0' as u16) as usize;
    for i in 1..len {
        let u = s.char_code_at(i)?;
        if !(b'0' as u16..=b'9' as u16).contains(&u) {
            return None;
        }
        val = val
            .checked_mul(10)?
            .checked_add((u - b'0' as u16) as usize)?;
    }
    if val >= u32::MAX as usize {
        None
    } else {
        Some(val)
    }
}
/// ECMA-262 §10.1.11.1. El orden estable conserva la inserción de cadenas y símbolos.
pub fn sort_ordinary_own_keys(atoms: &AtomTable, keys: &mut [AtomId]) {
    keys.sort_by_key(|&key| {
        if atoms.is_symbol_atom(key) {
            (2, 0)
        } else if let Some(i) = parse_canonical_index(atoms, key) {
            (0, i)
        } else {
            (1, 0)
        }
    })
}

#[cfg(all(test, feature = "gc-cohort-stats"))]
mod cohort_tests {
    use super::*;
    use crate::roots::RootStack;

    #[test]
    fn tracks_young_death_old_promotion_and_old_to_young_writes() {
        let mut heap = Heap::new(HeapConfig::default());
        let roots = RootStack::new();
        let owner = heap.alloc_ordinary(None, &roots).unwrap();
        let mut pinned = RootStack::new();
        pinned.push(Value::from_object(owner));

        // 20 objetos jóvenes efímeros que mueren en el primer ciclo.
        for _ in 0..20 {
            let _ = heap.alloc_ordinary(None, &pinned).unwrap();
        }
        heap.collect(&pinned);

        let c1 = heap.cohort_stats().cycles[0];
        assert_eq!(c1.young_objs_total, 21);
        assert_eq!(c1.young_objs_survived, 1);

        // `owner` ahora pertenece a la cohorte antigua; asignar un hijo joven incrementa old_to_young.
        let child = heap.alloc_ordinary(None, &pinned).unwrap();
        pinned.push(Value::from_object(child));
        heap.set_property(owner, AtomId(1), Value::from_object(child), &pinned)
            .unwrap();
        assert_eq!(heap.cohort_stats().total_ref_writes, 1);
        assert_eq!(heap.cohort_stats().old_to_young_writes, 1);

        heap.collect(&pinned);
        let c2 = heap.cohort_stats().cycles[1];
        assert_eq!(c2.old_objs_total, 1);
        assert_eq!(c2.old_objs_survived, 1);
        assert_eq!(c2.young_objs_total, 1);
        assert_eq!(c2.young_objs_survived, 1);
    }
}

#[test]
fn packed_tails_preserve_shared_prefixes_and_utf16_after_gc() {
    use crate::roots::RootStack;
    assert!(core::mem::size_of::<StringEntry>() <= 32);
    let mut heap = Heap::new(HeapConfig::default());
    let mut roots = RootStack::new();
    let h0 = heap
        .alloc_str("abcdefghijklmnopqrstuvwxyz012345", &roots)
        .unwrap();
    let fragment = heap.alloc_str("é", &roots).unwrap();
    let first = heap.concat_strings(h0, fragment, &roots).unwrap();
    roots.push(Value::from_string(first));
    let mut h = first;
    for _ in 1..120 {
        h = heap.concat_strings(h, fragment, &roots).unwrap();
    }
    roots.push(Value::from_string(h));
    heap.collect(&roots);
    assert!(heap.live_strings <= 2 + 120_usize.div_ceil(TAIL_BYTES));
    assert!(
        heap.get_string(first)
            .unwrap()
            .eq_str("abcdefghijklmnopqrstuvwxyz012345é")
    );
    let lone = heap
        .alloc_string(JsString::from_utf16(&[0xd800]), &roots)
        .unwrap();
    let mixed = heap.concat_strings(h, lone, &roots).unwrap();
    let expected = heap.get_string(mixed).unwrap().to_utf16_vec();
    assert_eq!(expected.len(), 153);
    assert!(expected[32..152].iter().all(|&u| u == 233));
    assert_eq!(expected[152], 0xd800);
    assert_eq!(heap.flatten_string(mixed).unwrap().to_utf16_vec(), expected);
}
