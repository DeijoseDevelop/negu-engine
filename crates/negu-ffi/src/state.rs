//! Estado seguro (cero `unsafe`) de la frontera FFI de `libnegu`.
//!
//! `ContextHandle` aplica el patrón baton: todas las operaciones (salvo el
//! `drop` final en `negu_context_free`) acceden a `ContextHandle` únicamente
//! mediante `&ContextHandle`, guardando el préstamo exclusivo de `VmContext`
//! en `vm: Cell<Option<Box<VmContext>>>` o `active_vm: Cell<*mut VmContext>`.
//! Esto evita crear dos `&mut ContextHandle` simultáneos durante reentrada
//! `JS -> C -> JS`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};

use negu_engine::{
    CompiledCapabilities, ContextCapabilities, DEFAULT_IC_BUDGET_BYTES, Engine, Error,
    ExecutionTier, FixedHeapStatus, HeapStats, InterruptHandle, Profile, Value, VerifiedModule,
    VmContext,
};

pub const ABI_VERSION_MAJOR: u32 = 1;
pub const ABI_VERSION_MINOR: u32 = 3;
pub const ABI_VERSION_PATCH: u32 = 0;

pub const ERROR_KIND_NONE: u32 = 0;
pub const ERROR_KIND_SYNTAX: u32 = 1;
pub const ERROR_KIND_VERIFY: u32 = 2;
pub const ERROR_KIND_EXCEPTION: u32 = 3;
pub const ERROR_KIND_RESOURCE: u32 = 4;
pub const ERROR_KIND_INTERRUPTED: u32 = 5;
pub const ERROR_KIND_NON_RESUMABLE: u32 = 6;
pub const ERROR_KIND_INVALID_PROGRAM: u32 = 7;
pub const ERROR_KIND_INVALID_ARG: u32 = 8;
pub const ERROR_KIND_TYPE: u32 = 9;
pub const ERROR_KIND_NOT_FOUND: u32 = 10;
pub const ERROR_KIND_OUT_OF_BOUNDS: u32 = 11;
pub const ERROR_KIND_REFERENCE: u32 = 12;
pub const ERROR_KIND_NOT_CONSTRUCTABLE: u32 = 13;
pub const ERROR_KIND_WRITE_REJECTED: u32 = 14;
pub const ERROR_KIND_NOT_CALLABLE: u32 = 15;
pub const ERROR_KIND_PANIC: u32 = 255;
pub const ABI_VERSION: u32 =
    (ABI_VERSION_MAJOR << 24) | (ABI_VERSION_MINOR << 16) | ABI_VERSION_PATCH;

pub const VERSION_CSTR: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeguValue {
    pub bits: u64,
}

impl NeguValue {
    pub const UNDEFINED: Self = Self {
        bits: Value::UNDEFINED.raw_bits(),
    };

    #[inline]
    pub fn from_value(v: Value) -> Self {
        Self { bits: v.raw_bits() }
    }

    #[inline]
    pub fn to_value(self) -> Option<Value> {
        Value::from_raw_bits_checked(self.bits)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeguValueKind {
    Undefined = 0,
    Null = 1,
    Bool = 2,
    Number = 3,
    String = 4,
    Object = 5,
    Symbol = 6,
    BigInt = 7,
    Invalid = 255,
}

impl NeguValueKind {
    pub fn of(raw: NeguValue) -> Self {
        let Some(v) = raw.to_value() else {
            return Self::Invalid;
        };
        if v.is_undefined() {
            Self::Undefined
        } else if v.is_null() {
            Self::Null
        } else if v.is_bool() {
            Self::Bool
        } else if v.is_number() {
            Self::Number
        } else if v.is_string() {
            Self::String
        } else if v.is_object() {
            Self::Object
        } else if v.is_symbol() {
            Self::Symbol
        } else if v.is_bigint() {
            Self::BigInt
        } else {
            Self::Invalid
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeguStatus {
    Ok = 0,
    InvalidArg = 1,
    WrongThread = 2,
    Syntax = 3,
    Verify = 4,
    Exception = 5,
    Oom = 6,
    BudgetExceeded = 7,
    StackOverflow = 8,
    Interrupted = 9,
    JobQueueFull = 10,
    ModuleLimit = 11,
    CompilerDisabled = 12,
    Type = 13,
    ReentrantFree = 14,
    NonResumable = 15,
    InvalidProgram = 16,
    NotFound = 17,
    OutOfBounds = 18,
    ContextMismatch = 19,
    StaleReference = 20,
    ContextDestroyed = 21,
    NotConstructable = 22,
    WriteRejected = 23,
    NotCallable = 24,
    Panic = 255,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguBuffer {
    pub data: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl NeguBuffer {
    pub const EMPTY: Self = Self {
        data: ptr::null_mut(),
        len: 0,
        cap: 0,
    };

    /// Empaqueta bytes crudos (`.nbc`) transfiriendo la propiedad al llamador C.
    pub fn from_bytes(mut bytes: Vec<u8>) -> Self {
        let len = bytes.len();
        let cap = bytes.capacity();
        let data = bytes.as_mut_ptr();
        core::mem::forget(bytes);
        Self { data, len, cap }
    }

    /// Empaqueta texto UTF-8 garantizando terminador `\0` en `data[len]`.
    pub fn from_utf8_string(text: &str) -> Self {
        let mut bytes = Vec::with_capacity(text.len() + 1);
        bytes.extend_from_slice(text.as_bytes());
        bytes.push(0);
        let len = text.len();
        let cap = bytes.capacity();
        let data = bytes.as_mut_ptr();
        core::mem::forget(bytes);
        Self { data, len, cap }
    }
}

/// Prefijo de configuración congelado de la ABI `1.0.0` (retrocompatibilidad
/// binaria sin lectura fuera de límites cuando el llamador pasa `struct_size` v1.0).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguEngineConfigV10 {
    pub struct_size: u32,
    pub reserved: u32,
    pub instruction_budget: usize,
    pub heap_limit_bytes: usize,
    pub stack_limit: usize,
    pub max_jobs: usize,
    pub max_modules: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguEngineConfig {
    pub struct_size: u32,
    pub reserved: u32,
    pub instruction_budget: usize,
    pub heap_limit_bytes: usize,
    pub stack_limit: usize,
    pub max_jobs: usize,
    pub max_modules: usize,
    pub execution_tier: u32,
    pub reserved2: u32,
    pub ic_budget_bytes: usize,
}

impl NeguEngineConfig {
    pub fn default_v1() -> Self {
        let def = Engine::builder().build();
        Self {
            struct_size: core::mem::size_of::<Self>() as u32,
            reserved: 0,
            instruction_budget: def.instruction_budget(),
            heap_limit_bytes: def.heap_config().heap_limit_bytes,
            stack_limit: def.stack_limit(),
            max_jobs: def.max_jobs(),
            max_modules: def.max_modules(),
            execution_tier: 1,
            reserved2: 0,
            ic_budget_bytes: def.ic_budget_bytes(),
        }
    }

    pub fn from_v10(v10: NeguEngineConfigV10) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>() as u32,
            reserved: v10.reserved,
            instruction_budget: v10.instruction_budget,
            heap_limit_bytes: v10.heap_limit_bytes,
            stack_limit: v10.stack_limit,
            max_jobs: v10.max_jobs,
            max_modules: v10.max_modules,
            execution_tier: 1,
            reserved2: 0,
            ic_budget_bytes: DEFAULT_IC_BUDGET_BYTES,
        }
    }

    pub fn build_engine(&self) -> Result<Engine, NeguStatus> {
        if (self.struct_size as usize) < core::mem::size_of::<Self>() {
            return Err(NeguStatus::InvalidArg);
        }
        let tier = match self.execution_tier {
            0 => ExecutionTier::T0,
            1 => ExecutionTier::T1,
            _ => return Err(NeguStatus::InvalidArg),
        };
        Ok(Engine::builder()
            .instruction_budget(self.instruction_budget)
            .heap_limit(self.heap_limit_bytes)
            .stack_limit(self.stack_limit)
            .max_jobs(self.max_jobs)
            .max_modules(self.max_modules)
            .execution_tier(tier)
            .ic_budget_bytes(self.ic_budget_bytes)
            .build())
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguHeapStats {
    pub struct_size: u32,
    pub reserved: u32,
    pub allocated_bytes: usize,
    pub peak_bytes: usize,
    pub live_objects: usize,
    pub live_strings: usize,
    pub collections: u64,
    pub bytes_reclaimed: u64,
    pub handle_capacity: usize,
    pub free_handles: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguCompiledCapabilities {
    pub struct_size: u32,
    pub abi_version: u32,
    pub default_profile: u32,
    pub fixed_heap_status: u32,
    pub has_compiler: bool,
    pub has_nano: bool,
    pub has_full: bool,
    pub has_debug: bool,
    pub has_intl: bool,
    pub has_fixed_handles: bool,
    pub has_aot_hooks: bool,
    pub has_t1: bool,
    pub has_jit: bool,
    pub reserved: [u8; 7],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguContextCapabilities {
    pub struct_size: u32,
    pub profile: u32,
    pub execution_tier: u32,
    pub fixed_heap_status: u32,
    pub modern_stdlib: bool,
    pub has_compiler_eval: bool,
    pub has_modules: bool,
    pub has_intl: bool,
    pub has_debug_hook: bool,
    pub has_observer: bool,
    pub has_clock: bool,
    pub has_random: bool,
    pub instruction_budget: usize,
    pub last_budget_left: usize,
    pub ic_budget_bytes: usize,
    pub heap_limit_bytes: usize,
    pub stack_limit: usize,
    pub max_jobs: usize,
    pub max_modules: usize,
    pub installed_programs: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeguInstalledProgram {
    pub context_id: u64,
    pub slot: u32,
    pub generation: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguErrorInfo {
    pub struct_size: u32,
    pub status: u32,
    pub kind: u32,
    pub resumable: u32,
    pub message: NeguBuffer,
}

fn encode_profile(p: Profile) -> u32 {
    match p {
        Profile::Nano => 0,
        Profile::Core => 1,
        Profile::Full => 2,
        Profile::Performance => 3,
    }
}

fn encode_fixed_heap_status(s: FixedHeapStatus) -> u32 {
    match s {
        FixedHeapStatus::DynamicOnly => 0,
        FixedHeapStatus::FixedHandleTablesOnly => 1,
        FixedHeapStatus::FullFixedBuffer => 2,
    }
}

impl NeguCompiledCapabilities {
    pub fn from_engine(caps: CompiledCapabilities) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>() as u32,
            abi_version: ABI_VERSION,
            default_profile: encode_profile(caps.default_profile),
            fixed_heap_status: encode_fixed_heap_status(caps.fixed_heap_status),
            has_compiler: caps.has_compiler,
            has_nano: caps.has_nano,
            has_full: caps.has_full,
            has_debug: caps.has_debug,
            has_intl: caps.has_intl,
            has_fixed_handles: caps.has_fixed_handles,
            has_aot_hooks: caps.has_aot_hooks,
            has_t1: caps.has_t1,
            has_jit: caps.has_jit,
            reserved: [0; 7],
        }
    }
}

impl NeguContextCapabilities {
    pub fn from_engine(
        caps: ContextCapabilities,
        instruction_budget: usize,
        last_budget_left: usize,
        stack_limit: usize,
        installed_programs: usize,
    ) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>() as u32,
            profile: encode_profile(caps.profile),
            execution_tier: match caps.execution_tier {
                ExecutionTier::T0 => 0,
                ExecutionTier::T1 => 1,
            },
            fixed_heap_status: encode_fixed_heap_status(caps.fixed_heap_status),
            modern_stdlib: caps.modern_stdlib,
            has_compiler_eval: caps.has_compiler_eval,
            has_modules: caps.has_modules,
            has_intl: caps.has_intl,
            has_debug_hook: caps.has_debug_hook,
            has_observer: caps.has_observer,
            has_clock: caps.has_clock,
            has_random: caps.has_random,
            instruction_budget,
            last_budget_left,
            ic_budget_bytes: caps.ic_budget_bytes,
            heap_limit_bytes: caps.heap_limit_bytes,
            stack_limit,
            max_jobs: caps.max_jobs,
            max_modules: caps.max_modules,
            installed_programs,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LastErrorRecord {
    pub status: NeguStatus,
    pub kind: u32,
    pub resumable: bool,
    pub message: String,
}

impl Default for LastErrorRecord {
    fn default() -> Self {
        Self {
            status: NeguStatus::Ok,
            kind: ERROR_KIND_NONE,
            resumable: true,
            message: String::new(),
        }
    }
}

impl NeguHeapStats {
    pub fn from_engine(stats: HeapStats) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>() as u32,
            reserved: 0,
            allocated_bytes: stats.allocated_bytes,
            peak_bytes: stats.peak_bytes,
            live_objects: stats.live_objects,
            live_strings: stats.live_strings,
            collections: stats.collections,
            bytes_reclaimed: stats.bytes_reclaimed,
            handle_capacity: stats.handle_capacity,
            free_handles: stats.free_handles,
        }
    }
}

/// Wrapper opaco del motor (`Send + Sync`).
pub struct EngineHandle {
    pub engine: Arc<Engine>,
}

/// Wrapper opaco de un módulo `.nbc` verificado e inmutable (`Send + Sync`).
pub struct ModuleHandle {
    pub module: Arc<VerifiedModule>,
}

/// Wrapper opaco del handle de interrupción (`Send + Sync`).
pub struct InterruptHandleWrapper {
    pub handle: InterruptHandle,
}

/// Estado por contexto con afinidad estricta de hilo y reentrada segura.
pub struct ContextHandle {
    owner_thread: ThreadId,
    pub context_id: u64,
    pub engine: Arc<Engine>,
    last_error: RefCell<LastErrorRecord>,
    finalizers: RefCell<Vec<Box<dyn FnOnce()>>>,
    pub vm: Cell<Option<Box<VmContext>>>,
    pub active_vm: Cell<*mut VmContext>,
    pub active_ops: Cell<u32>,
    pub next_host_token: Cell<u64>,
}

// El token se transporta como puntero opaco por compatibilidad C. Nunca se
// desreferencia ni se recicla, incluso si el asignador repite una dirección.
static NEXT_TOKEN: AtomicUsize = AtomicUsize::new(1);
static LIVE: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
thread_local! {
    static OWNED: RefCell<BTreeMap<usize, Rc<ContextHandle>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn register_context(handle: ContextHandle) -> Result<usize, NeguStatus> {
    let token = NEXT_TOKEN
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| NeguStatus::Oom)?;
    LIVE.lock().map_err(|_| NeguStatus::Panic)?.insert(token);
    OWNED.with_borrow_mut(|map| map.insert(token, Rc::new(handle)));
    Ok(token)
}

pub(crate) fn unregister_context(token: usize) {
    if let Ok(mut set) = LIVE.lock() {
        set.remove(&token);
    }
    // Los finalizadores pueden reentrar. Soltar el préstamo antes del último Rc.
    drop(OWNED.with_borrow_mut(|map| map.remove(&token)));
}

pub(crate) fn lookup_context(token: usize) -> Result<Rc<ContextHandle>, NeguStatus> {
    if token == 0 {
        return Err(NeguStatus::InvalidArg);
    }
    if let Ok(Some(handle)) = OWNED.try_with(|map| map.borrow().get(&token).cloned()) {
        return Ok(handle);
    }
    // El índice compartido solo distingue hilo incorrecto de token retirado.
    if LIVE.lock().map_err(|_| NeguStatus::Panic)?.contains(&token) {
        Err(NeguStatus::WrongThread)
    } else {
        Err(NeguStatus::ContextDestroyed)
    }
}

impl ContextHandle {
    pub fn new(engine: Arc<Engine>, vm: VmContext) -> Self {
        Self {
            owner_thread: thread::current().id(),
            context_id: vm.context_id(),
            engine,
            last_error: RefCell::new(LastErrorRecord::default()),
            finalizers: RefCell::new(Vec::new()),
            vm: Cell::new(Some(Box::new(vm))),
            active_vm: Cell::new(ptr::null_mut()),
            active_ops: Cell::new(0),
            next_host_token: Cell::new(1),
        }
    }

    pub fn allocate_host_token(&self) -> u64 {
        let token = self.next_host_token.get();
        self.next_host_token.set(token.wrapping_add(1).max(1));
        token
    }

    #[inline]
    pub fn check_thread(&self) -> Result<(), NeguStatus> {
        if thread::current().id() == self.owner_thread {
            Ok(())
        } else {
            Err(NeguStatus::WrongThread)
        }
    }

    pub fn set_last_error(&self, status: NeguStatus, kind: u32, resumable: bool, msg: String) {
        if let Ok(mut slot) = self.last_error.try_borrow_mut() {
            *slot = LastErrorRecord {
                status,
                kind,
                resumable,
                message: msg,
            };
        }
    }

    pub fn clear_last_error(&self) {
        if let Ok(mut slot) = self.last_error.try_borrow_mut() {
            *slot = LastErrorRecord::default();
        }
    }

    pub fn last_error_copy(&self) -> String {
        self.last_error
            .try_borrow()
            .map(|r| r.message.clone())
            .unwrap_or_default()
    }

    pub fn last_error_info(&self) -> NeguErrorInfo {
        let rec = self
            .last_error
            .try_borrow()
            .map(|r| r.clone())
            .unwrap_or_default();
        NeguErrorInfo {
            struct_size: core::mem::size_of::<NeguErrorInfo>() as u32,
            status: rec.status as u32,
            kind: rec.kind,
            resumable: u32::from(rec.resumable),
            message: NeguBuffer::from_utf8_string(&rec.message),
        }
    }

    pub fn push_finalizer(&self, f: Box<dyn FnOnce()>) {
        if let Ok(mut list) = self.finalizers.try_borrow_mut() {
            list.push(f);
        }
    }

    /// Comprueba si es seguro destruir este contexto desde el hilo actual.
    pub fn validate_free(&self) -> Result<(), NeguStatus> {
        self.check_thread()?;
        if !self.active_vm.get().is_null() || self.active_ops.get() != 0 {
            return Err(NeguStatus::ReentrantFree);
        }
        let vm = self.vm.take();
        let present = vm.is_some();
        self.vm.set(vm);
        if !present {
            return Err(NeguStatus::ReentrantFree);
        }
        Ok(())
    }
}

impl Drop for ContextHandle {
    fn drop(&mut self) {
        // Primero destruimos `VmContext` (soltando todos los `HostCallback`s
        // que guardan el puntero al contexto) y luego corremos los finalizers
        // registrados en orden inverso, aislando posibles pánicos.
        let mut host_finalizers = Vec::new();
        if let Some(mut vm) = self.vm.take() {
            host_finalizers = vm.take_all_host_object_finalizers();
            drop(vm);
        }
        for fin in host_finalizers {
            let _ = catch_unwind(AssertUnwindSafe(fin));
        }
        let list = core::mem::take(self.finalizers.get_mut());
        for fin in list.into_iter().rev() {
            let _ = catch_unwind(AssertUnwindSafe(fin));
        }
    }
}

pub fn format_error(err: &Error) -> String {
    match err {
        Error::SyntaxError(msg) => msg.clone(),
        Error::VerifyError(e) => format!("Bytecode .nbc inválido: {e:?}"),
        Error::BudgetExceeded => String::from("Presupuesto de instrucciones agotado."),
        Error::StackOverflow => String::from("RangeError: desbordamiento de pila de llamadas."),
        Error::Interrupted => String::from("Ejecución interrumpida por el host."),
        Error::NonResumable(reason) => format!("Contexto no reanudable: {reason}"),
        Error::JobQueueFull => String::from("Cola de trabajos llena."),
        Error::ModuleLimitExceeded => String::from("Límite de módulos por contexto excedido."),
        Error::TypeError => String::from("TypeError: error de tipo en tiempo de ejecución."),
        Error::InvalidBytecode => String::from("Bytecode inválido."),
        Error::InvalidProgram => {
            String::from("Programa instalado inválido o perteneciente a otro contexto.")
        }
        Error::OutOfMemory => String::from("Memoria del heap agotada."),
        Error::UncaughtException {
            name,
            message,
            stack,
        } => {
            if stack.is_empty() {
                format!("{name}: {message}")
            } else {
                format!("{name}: {message}\n{stack}")
            }
        }
    }
}

pub fn map_error(ctx: &ContextHandle, err: Error) -> NeguStatus {
    let msg = format_error(&err);
    let (status, kind, resumable) = match err {
        Error::SyntaxError(_) => (NeguStatus::Syntax, ERROR_KIND_SYNTAX, true),
        Error::VerifyError(_) | Error::InvalidBytecode => {
            (NeguStatus::Verify, ERROR_KIND_VERIFY, true)
        }
        Error::InvalidProgram => (NeguStatus::InvalidProgram, ERROR_KIND_INVALID_PROGRAM, true),
        Error::BudgetExceeded => (NeguStatus::BudgetExceeded, ERROR_KIND_RESOURCE, true),
        Error::StackOverflow => (NeguStatus::StackOverflow, ERROR_KIND_RESOURCE, true),
        Error::Interrupted => (NeguStatus::Interrupted, ERROR_KIND_INTERRUPTED, true),
        Error::NonResumable(_) => (NeguStatus::NonResumable, ERROR_KIND_NON_RESUMABLE, false),
        Error::JobQueueFull => (NeguStatus::JobQueueFull, ERROR_KIND_RESOURCE, true),
        Error::ModuleLimitExceeded => (NeguStatus::ModuleLimit, ERROR_KIND_RESOURCE, true),
        Error::TypeError => (NeguStatus::Type, ERROR_KIND_TYPE, true),
        Error::OutOfMemory => (NeguStatus::Oom, ERROR_KIND_RESOURCE, true),
        Error::UncaughtException {
            ref name,
            ref message,
            ..
        } if name == "RangeError" && message == "Maximum call stack size exceeded" => {
            (NeguStatus::StackOverflow, ERROR_KIND_RESOURCE, true)
        }
        Error::UncaughtException { .. } => (NeguStatus::Exception, ERROR_KIND_EXCEPTION, true),
    };
    ctx.set_last_error(status, kind, resumable, msg);
    status
}

pub fn status_to_vm_error(status: NeguStatus) -> negu_engine::VmError {
    use negu_engine::VmError;
    match status {
        NeguStatus::BudgetExceeded => VmError::BudgetExceeded,
        NeguStatus::StackOverflow => VmError::StackOverflow,
        NeguStatus::Interrupted => VmError::Interrupted,
        NeguStatus::JobQueueFull => VmError::JobQueueFull,
        NeguStatus::ModuleLimit => VmError::ModuleLimitExceeded,
        NeguStatus::Oom => VmError::OutOfMemory,
        NeguStatus::Exception => VmError::UncaughtException {
            name: String::from("Error"),
            message: String::from("Excepción originada en callback nativo."),
            stack: String::new(),
        },
        _ => VmError::TypeError,
    }
}

/// Envuelve cualquier entrypoint FFI para impedir que un pánico de Rust cruce
/// la frontera ABI C (`AGENTS.md` §8).
#[inline]
pub fn ffi_guard<T, F: FnOnce() -> T>(fallback: T, f: F) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

/// Referencia persistente con identidad de contexto y generación (`ABI 1.3.0`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeguRef {
    pub context_id: u64,
    pub slot: u32,
    pub generation: u32,
}

/// Identificador reutilizable de clave internada (`ABI 1.3.0`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeguPropertyId {
    pub context_id: u64,
    pub atom: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeguTypedArrayKind {
    Int8 = 0,
    Uint8 = 1,
    Uint8Clamped = 2,
    Int16 = 3,
    Uint16 = 4,
    Int32 = 5,
    Uint32 = 6,
    Float32 = 7,
    Float64 = 8,
    BigInt64 = 9,
    BigUint64 = 10,
}

impl NeguTypedArrayKind {
    pub fn from_engine(kind: negu_engine::TypedArrayKind) -> Self {
        use negu_engine::TypedArrayKind as K;
        match kind {
            K::Int8 => Self::Int8,
            K::Uint8 => Self::Uint8,
            K::Uint8Clamped => Self::Uint8Clamped,
            K::Int16 => Self::Int16,
            K::Uint16 => Self::Uint16,
            K::Int32 => Self::Int32,
            K::Uint32 => Self::Uint32,
            K::Float32 => Self::Float32,
            K::Float64 => Self::Float64,
            K::BigInt64 => Self::BigInt64,
            K::BigUint64 => Self::BigUint64,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NeguTypedArrayInfo {
    pub struct_size: u32,
    pub kind: u32,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub length: usize,
    pub element_size: usize,
    pub buffer: NeguValue,
    pub detached: bool,
    pub reserved: [u8; 7],
}

pub type NeguHostGetFn = Option<
    extern "C" fn(
        ctx: *mut ContextHandle,
        data: *mut core::ffi::c_void,
        key: NeguValue,
        out_value: *mut NeguValue,
    ) -> NeguStatus,
>;
pub type NeguHostSetFn = Option<
    extern "C" fn(
        ctx: *mut ContextHandle,
        data: *mut core::ffi::c_void,
        key: NeguValue,
        value: NeguValue,
    ) -> NeguStatus,
>;
pub type NeguHostHasFn = Option<
    extern "C" fn(
        ctx: *mut ContextHandle,
        data: *mut core::ffi::c_void,
        key: NeguValue,
    ) -> NeguStatus,
>;
pub type NeguHostDeleteFn = Option<
    extern "C" fn(
        ctx: *mut ContextHandle,
        data: *mut core::ffi::c_void,
        key: NeguValue,
    ) -> NeguStatus,
>;
pub type NeguHostKeysFn = Option<
    extern "C" fn(
        ctx: *mut ContextHandle,
        data: *mut core::ffi::c_void,
        flags: u32,
        out_keys: *mut NeguValue,
    ) -> NeguStatus,
>;

pub type NeguHostFinalizerFn = Option<extern "C" fn(data: *mut core::ffi::c_void)>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NeguHostObjectOps {
    pub struct_size: u32,
    pub reserved: u32,
    pub get: NeguHostGetFn,
    pub set: NeguHostSetFn,
    pub has: NeguHostHasFn,
    pub delete: NeguHostDeleteFn,
    pub keys: NeguHostKeysFn,
    pub finalizer: NeguHostFinalizerFn,
}
