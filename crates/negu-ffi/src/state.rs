//! Estado seguro (cero `unsafe`) de la frontera FFI de `libnegu`.
//!
//! `ContextHandle` aplica el patrón baton: todas las operaciones (salvo el
//! `drop` final en `negu_context_free`) acceden a `ContextHandle` únicamente
//! mediante `&ContextHandle`, guardando el préstamo exclusivo de `VmContext`
//! en `vm: Cell<Option<Box<VmContext>>>` o `active_vm: Cell<*mut VmContext>`.
//! Esto evita crear dos `&mut ContextHandle` simultáneos durante reentrada
//! `JS -> C -> JS`.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::Arc;
use std::thread::{self, ThreadId};

use negu_engine::{
    DEFAULT_IC_BUDGET_BYTES, Engine, Error, ExecutionTier, HeapStats, InterruptHandle, Value,
    VerifiedModule, VmContext,
};

pub const ABI_VERSION_MAJOR: u32 = 1;
pub const ABI_VERSION_MINOR: u32 = 1;
pub const ABI_VERSION_PATCH: u32 = 0;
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
    pub engine: Arc<Engine>,
    last_error: RefCell<String>,
    finalizers: RefCell<Vec<Box<dyn FnOnce()>>>,
    pub vm: Cell<Option<Box<VmContext>>>,
    pub active_vm: Cell<*mut VmContext>,
}

impl ContextHandle {
    pub fn new(engine: Arc<Engine>, vm: VmContext) -> Self {
        Self {
            owner_thread: thread::current().id(),
            engine,
            last_error: RefCell::new(String::new()),
            finalizers: RefCell::new(Vec::new()),
            vm: Cell::new(Some(Box::new(vm))),
            active_vm: Cell::new(ptr::null_mut()),
        }
    }

    #[inline]
    pub fn check_thread(&self) -> Result<(), NeguStatus> {
        if thread::current().id() == self.owner_thread {
            Ok(())
        } else {
            Err(NeguStatus::WrongThread)
        }
    }

    pub fn set_last_error(&self, msg: String) {
        if let Ok(mut slot) = self.last_error.try_borrow_mut() {
            *slot = msg;
        }
    }

    pub fn clear_last_error(&self) {
        if let Ok(mut slot) = self.last_error.try_borrow_mut() {
            slot.clear();
        }
    }

    pub fn last_error_copy(&self) -> String {
        self.last_error
            .try_borrow()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn push_finalizer(&self, f: Box<dyn FnOnce()>) {
        if let Ok(mut list) = self.finalizers.try_borrow_mut() {
            list.push(f);
        }
    }

    /// Comprueba si es seguro destruir este contexto desde el hilo actual.
    pub fn validate_free(&self) -> Result<(), NeguStatus> {
        self.check_thread()?;
        if !self.active_vm.get().is_null() {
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
        let _ = self.vm.take();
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
    ctx.set_last_error(format_error(&err));
    match err {
        Error::SyntaxError(_) => NeguStatus::Syntax,
        Error::VerifyError(_) | Error::InvalidBytecode | Error::InvalidProgram => {
            NeguStatus::Verify
        }
        Error::BudgetExceeded => NeguStatus::BudgetExceeded,
        Error::StackOverflow => NeguStatus::StackOverflow,
        Error::Interrupted => NeguStatus::Interrupted,
        Error::NonResumable(_) => NeguStatus::Type,
        Error::JobQueueFull => NeguStatus::JobQueueFull,
        Error::ModuleLimitExceeded => NeguStatus::ModuleLimit,
        Error::TypeError => NeguStatus::Type,
        Error::OutOfMemory => NeguStatus::Oom,
        Error::UncaughtException { .. } => NeguStatus::Exception,
    }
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
