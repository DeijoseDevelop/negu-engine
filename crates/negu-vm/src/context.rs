//! Estado mutable por instancia de `negu-vm` (`VmContext`), carga compartida
//! de `Arc<VerifiedModule>` con remapeo de átomos (§19) y registro explícito de
//! capacidades del host (`register_native`, §20).

extern crate alloc;

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;
#[cfg(not(target_has_atomic = "64"))]
use core::sync::atomic::AtomicU32;
#[cfg(target_has_atomic = "64")]
use core::sync::atomic::AtomicU64;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use negu_builtins::{Intrinsics, bootstrap_with_library};
use negu_bytecode::{AtomEntry, Constant, VerifiedModule};
use negu_gc::{
    AllocCategory, AllocCategoryStats, AllocationSummary, FunctionTarget, GcCycleStats, GcError,
    Heap, HeapConfig, HeapDiagnostics, HeapStats, HostFnId, ObjectKind, RootStack,
};
use negu_runtime::{
    AtomId, AtomTable, BigIntHandle, JsBigInt, JsString, ObjectHandle, PropertyAttrs, ShapeId,
    StringHandle, SymbolId, Value,
};

#[cfg(feature = "aot-hooks")]
use crate::aot::{AotDispatcher, AotRootTracer};
use crate::frame::ContextRoots;
use crate::host::{HostObjectEntry, HostObjectOps};
use crate::tier1::{DEFAULT_IC_BUDGET_BYTES, ExecutionTier, Tier1State, Tier1Stats};

/// Límite por defecto de trabajos encolados por contexto.
pub const DEFAULT_MAX_JOBS: usize = 4096;
/// Límite por defecto de módulos `.nbc` enlazados por contexto.
pub const DEFAULT_MAX_MODULES: usize = 1024;
/// Límite por defecto de reentrada recursiva en la pila nativa de Rust para
/// evitar `SIGABRT` por desbordamiento en hilos de 1–2 MiB (`ADR-0043`).
#[cfg(debug_assertions)]
pub const DEFAULT_MAX_NATIVE_DEPTH: usize = 8;
#[cfg(not(debug_assertions))]
pub const DEFAULT_MAX_NATIVE_DEPTH: usize = 128;

/// Manejador compartible entre hilos para solicitar cancelación asíncrona
/// (`VmError::Interrupted`, no capturable por `try`/`catch` en JS).
#[derive(Clone, Debug)]
pub struct InterruptHandle(Arc<AtomicBool>);

impl Default for InterruptHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl InterruptHandle {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    #[inline]
    pub fn request_interrupt(&self) {
        self.0.store(true, Ordering::Release);
    }

    #[inline]
    pub fn clear(&self) {
        self.0.store(false, Ordering::Release);
    }

    #[inline]
    pub fn is_interrupted(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    #[inline]
    pub fn as_atomic(&self) -> &AtomicBool {
        &self.0
    }
}

/// Trabajo/microtarea ECMAScript encolada para drenarse cuando el host invoque
/// `poll_jobs` (`AGENTS.md` §3.8).
#[derive(Clone, Debug)]
pub struct Job {
    pub callee: Value,
    pub this_val: Value,
    pub args: Vec<Value>,
}

/// Banderas cooperativas de control de herramientas entre hilos (`J5`, `ADR-0078`).
pub const TOOL_REQ_PAUSE: u8 = 1 << 0;
pub const TOOL_REQ_DETACH_OBSERVER: u8 = 1 << 1;
pub const TOOL_REQ_DETACH_DEBUG: u8 = 1 << 2;
pub const TOOL_REQ_DISABLE_ALLOC_PROF: u8 = 1 << 3;

/// Manejador `Send + Sync` para solicitar cambios cooperativos de diagnóstico
/// en puntos seguros sin mutar `VmContext` desde otro hilo (`J5`).
#[derive(Clone, Debug)]
pub struct ToolControlHandle(Arc<AtomicU8>);

impl Default for ToolControlHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolControlHandle {
    pub fn new() -> Self {
        Self(Arc::new(AtomicU8::new(0)))
    }

    #[inline]
    pub fn request_pause(&self) {
        self.0.fetch_or(TOOL_REQ_PAUSE, Ordering::Release);
    }

    #[inline]
    pub fn request_detach_observer(&self) {
        self.0.fetch_or(TOOL_REQ_DETACH_OBSERVER, Ordering::Release);
    }

    #[inline]
    pub fn request_detach_debug_hook(&self) {
        self.0.fetch_or(TOOL_REQ_DETACH_DEBUG, Ordering::Release);
    }

    #[inline]
    pub fn request_disable_alloc_profiling(&self) {
        self.0
            .fetch_or(TOOL_REQ_DISABLE_ALLOC_PROF, Ordering::Release);
    }

    #[inline]
    pub fn has_pending(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    #[inline]
    pub fn take_pending(&self) -> u8 {
        self.0.swap(0, Ordering::AcqRel)
    }

    #[inline]
    pub fn clear(&self) {
        self.0.store(0, Ordering::Release);
    }
}

/// Ubicación resuelta de un `(module_id, fn_idx, pc)` combinando DEBUG y Source Map v3 (`J2`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedLocation {
    pub module_id: u32,
    pub fn_idx: u32,
    pub pc: usize,
    pub function_name: Option<String>,
    pub gen_line: Option<u32>,
    pub gen_column: Option<u32>,
    pub orig_source: Option<String>,
    pub orig_line: Option<u32>,
    pub orig_column: Option<u32>,
    pub orig_name: Option<String>,
    pub has_debug_info: bool,
    pub has_source_map: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedAllocSite {
    pub module_id: u32,
    pub fn_idx: u32,
    pub pc: usize,
    pub category: AllocCategory,
    pub count: u64,
    pub bytes: u64,
    pub location: Option<ResolvedLocation>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryProfile {
    pub heap: HeapDiagnostics,
    pub allocations: AllocationSummary,
    pub site_allocations: Vec<ResolvedAllocSite>,
    pub maps_complete: bool,
    pub total_gc_pause_us: u64,
    pub pressure_ratio_pct: u32,
    pub tier1_stats: Tier1Stats,
    pub clock_ms: f64,
}

#[derive(Default)]
pub(crate) struct AllocProfilerState {
    pub current_site: Option<(u32, u32, usize)>,
    pub by_site: BTreeMap<(u32, u32, usize, AllocCategory), AllocCategoryStats>,
}

/// Error de tiempo de ejecución en la VM T0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VmError {
    BudgetExceeded,
    StackOverflow,
    Interrupted,
    NonResumable(&'static str),
    JobQueueFull,
    ModuleLimitExceeded,
    TypeError,
    InvalidBytecode,
    InvalidProgram,
    OutOfMemory,
    UncaughtException {
        name: alloc::string::String,
        message: alloc::string::String,
        stack: alloc::string::String,
    },
}

impl From<GcError> for VmError {
    fn from(err: GcError) -> Self {
        match err {
            GcError::OutOfMemory | GcError::HandleTableExhausted => Self::OutOfMemory,
            GcError::InvalidHandle | GcError::InvalidPrototype => Self::TypeError,
        }
    }
}

/// Callback de host inyectado explícitamente (p. ej. `print` en `negu-cli`,
/// `$262` en `test262-runner` o callbacks C en `negu-ffi`).
/// Usa `Rc<dyn Fn>` para permitir reentrada recursiva segura (`JS -> host -> JS -> host`).
pub type HostCallback = Rc<dyn Fn(&mut VmContext, Value, &[Value]) -> Result<Value, VmError>>;

/// Observador estructurado opcional para diagnóstico de GC y muestreo de VM
/// (`ADR-0030`). Cuando `VmContext.observer` es `None`, no añade overhead al
/// bucle caliente.
pub trait Observer {
    fn on_gc_cycle(&mut self, _stats: GcCycleStats) {}
    fn on_sample(&mut self, _mod_id: u32, _fn_idx: u32, _pc: usize) {}
}

/// Compilador dinámico inyectado por `negu-engine` bajo feature `compiler` para
/// `eval` y `new Function`, preservando el grafo unidireccional (`AGENTS.md` §3.1).
pub type EvalCompiler = Rc<dyn Fn(&str) -> Result<Arc<VerifiedModule>, String>>;

pub const GLOBAL_SLOT_UNRESOLVED: u32 = u32::MAX;
pub const GLOBAL_SLOT_WRITABLE: u32 = 1u32 << 31;
pub const GLOBAL_SLOT_MASK: u32 = 0x7FFF_FFFF;

/// Módulo `.nbc` verificado enlazado a la tabla de átomos e strings de una
/// instancia concreta (el `Arc<VerifiedModule>` es inmutable y compartible).
pub struct LoadedModule {
    pub module: Arc<VerifiedModule>,
    pub atom_map: Vec<AtomId>,
    pub string_consts: Vec<Option<StringHandle>>,
    pub bigint_consts: Vec<Option<BigIntHandle>>,
    pub global_cache_shape: ShapeId,
    pub global_cache_epoch: u64,
    pub global_slots: Vec<u32>,
}

/// Identificador opaco y generacional de un programa verificado instalado en un
/// `VmContext` concreto (`ADR-0071`). Impide reutilizar slots ya desinstalados
/// o mezclar handles entre contextos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstalledProgram {
    context_id: u64,
    slot: u32,
    generation: u32,
}

impl InstalledProgram {
    #[inline]
    pub const fn from_raw(context_id: u64, slot: u32, generation: u32) -> Self {
        Self {
            context_id,
            slot,
            generation,
        }
    }

    #[inline]
    pub fn context_id(self) -> u64 {
        self.context_id
    }

    #[inline]
    pub fn slot(self) -> u32 {
        self.slot
    }

    #[inline]
    pub fn generation(self) -> u32 {
        self.generation
    }
}

#[cfg(target_has_atomic = "64")]
fn next_context_id() -> u64 {
    static NEXT_CONTEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_CONTEXT_ID.fetch_add(1, Ordering::Relaxed)
}

#[cfg(not(target_has_atomic = "64"))]
fn next_context_id() -> u64 {
    static NEXT_CONTEXT_ID: AtomicU32 = AtomicU32::new(1);
    NEXT_CONTEXT_ID.fetch_add(1, Ordering::Relaxed) as u64
}

/// Estado explícito de evaluación de un módulo ES en la caché por `canonical_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleEvalRecord {
    Evaluating(u32),
    Evaluated(u32),
    Failed(u32, VmError),
}

pub struct ModernContextState {
    pub symbol_descs: Vec<Option<String>>,
    pub symbol_registry: BTreeMap<String, SymbolId>,
    pub symbol_reverse: BTreeMap<SymbolId, String>,
    pub module_exports: Vec<BTreeMap<AtomId, Value>>,
    pub module_spec_maps: Vec<BTreeMap<String, u32>>,
    pub module_cache: BTreeMap<String, ModuleEvalRecord>,
    pub active_module_id: Option<u32>,
    pub last_star_import: Option<(ObjectHandle, u32)>,
    pub eval_compiler: Option<EvalCompiler>,
    pub last_thrown: Option<Value>,
}
impl ModernContextState {
    fn new() -> Self {
        let symbol_descs = vec![
            Some(String::from("Symbol.iterator")),
            Some(String::from("Symbol.toStringTag")),
            Some(String::from("Symbol.toPrimitive")),
            Some(String::from("Symbol.hasInstance")),
            Some(String::from("Symbol.asyncIterator")),
            Some(String::from("Symbol.species")),
            Some(String::from("Symbol.match")),
            Some(String::from("Symbol.replace")),
            Some(String::from("Symbol.search")),
            Some(String::from("Symbol.split")),
            Some(String::from("Symbol.matchAll")),
            Some(String::from("Symbol.isConcatSpreadable")),
        ];
        Self {
            symbol_descs,
            symbol_registry: BTreeMap::new(),
            symbol_reverse: BTreeMap::new(),
            module_exports: Vec::new(),
            module_spec_maps: Vec::new(),
            module_cache: BTreeMap::new(),
            active_module_id: None,
            last_star_import: None,
            eval_compiler: None,
            last_thrown: None,
        }
    }
}
#[cfg(feature = "debug")]
#[derive(Default)]
pub(crate) struct DebugContextState {
    pub(crate) source_maps: BTreeMap<u32, crate::debug::SourceMap>,
    pub(crate) debug_locals: BTreeMap<u32, crate::debug::DebugLocalInfo>,
    pub(crate) debug_hook: Option<Box<crate::debug::DebugHook>>,
}

/// Estado mutable aislado de una instancia de VM (§19).
pub struct VmContext {
    context_id: u64,
    pub heap: Heap,
    pub atoms: AtomTable,
    pub intrinsics: Intrinsics,
    pub roots: RootStack,
    pub modules: Vec<LoadedModule>,
    pub module_generations: Vec<u32>,
    free_module_slots: Vec<u32>,
    active_module_count: usize,
    uninstalled_sentinel: Option<Arc<VerifiedModule>>,
    pub(crate) reg_pool: Vec<Value>,
    pub(crate) frame_pool: Vec<crate::frame::CallFrame>,
    pub host_fns: Vec<HostCallback>,
    pub host_objects: BTreeMap<u64, HostObjectEntry>,
    pub persistent_refs: Vec<Option<Value>>,
    persistent_ref_generations: Vec<u32>,
    free_persistent_refs: Vec<u32>,
    pub tier1: Tier1State,
    pub interrupt: InterruptHandle,
    pub(crate) tool_control: ToolControlHandle,
    pub jobs: VecDeque<Job>,
    pub max_jobs: usize,
    pub max_modules: usize,
    pub max_call_depth: usize,
    pub active_call_depth: usize,
    pub max_native_depth: usize,
    pub active_native_depth: usize,
    pub active_budget: Option<usize>,
    pub last_budget_left: usize,
    pub modern: Option<Box<ModernContextState>>,
    pub observer: Option<Rc<RefCell<Box<dyn Observer>>>>,
    pub sample_interval: u64,
    pub(crate) alloc_profiler: Option<Rc<RefCell<AllocProfilerState>>>,
    pub(crate) clock: Option<Rc<dyn Fn() -> f64>>,
    pub(crate) rng: Option<Rc<dyn Fn() -> f64>>,
    #[cfg(feature = "aot-hooks")]
    pub aot_root_tracer: Option<Rc<dyn AotRootTracer>>,
    #[cfg(feature = "jit-hooks")]
    pub(crate) leaf_hook: Option<Box<crate::deopt::LeafHook>>,
    #[cfg(feature = "aot-hooks")]
    pub aot_dispatcher: Option<Rc<dyn AotDispatcher>>,
    pub base_proto_epoch: u64,
    #[cfg(feature = "debug")]
    pub(crate) debug_state: Option<Box<DebugContextState>>,
}

impl VmContext {
    #[cfg(feature = "debug")]
    fn debug_state_mut(&mut self) -> &mut DebugContextState {
        self.debug_state
            .get_or_insert_with(|| Box::new(DebugContextState::default()))
    }
    #[cfg(feature = "debug")]
    pub fn attach_source_map(&mut self, id: u32, map: crate::debug::SourceMap) {
        self.debug_state_mut().source_maps.insert(id, map);
    }
    #[cfg(feature = "debug")]
    pub fn detach_source_map(&mut self, id: u32) -> Option<crate::debug::SourceMap> {
        self.debug_state
            .as_mut()
            .and_then(|d| d.source_maps.remove(&id))
    }
    #[cfg(feature = "debug")]
    pub fn attach_debug_locals(&mut self, id: u32, info: crate::debug::DebugLocalInfo) {
        self.debug_state_mut().debug_locals.insert(id, info);
    }
    #[cfg(feature = "debug")]
    pub fn detach_debug_locals(&mut self, id: u32) -> Option<crate::debug::DebugLocalInfo> {
        self.debug_state
            .as_mut()
            .and_then(|d| d.debug_locals.remove(&id))
    }

    pub fn tool_control_handle(&self) -> ToolControlHandle {
        self.tool_control.clone()
    }

    pub fn check_resumable(&self) -> Result<(), &'static str> {
        if self.modern.is_none() {
            return Err("Nano no admite sesiones de depuración reanudables");
        }
        if self.active_budget.is_some() || self.active_call_depth > 0 {
            return Err("contexto con ejecución activa o reentrada no reanudable");
        }
        if self.interrupt.is_interrupted() {
            return Err("contexto interrumpido por el host");
        }
        Ok(())
    }

    pub fn resolve_location(
        &self,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
    ) -> Option<ResolvedLocation> {
        if !self.is_module_active(mod_id) {
            return None;
        }
        let loaded = self.modules.get(mod_id as usize)?;
        let module = &loaded.module;
        let fd = module.functions().get(fn_idx as usize)?;
        let function_name = if fd.name_atom != negu_bytecode::NO_ATOM {
            loaded
                .atom_map
                .get(fd.name_atom as usize)
                .and_then(|&a| self.atoms.get(a))
                .map(|s| s.to_utf8_lossy())
        } else {
            None
        };
        let has_debug_info = !module.module().debug.is_empty();
        let gen_loc = u32::try_from(pc)
            .ok()
            .and_then(|p| module.lookup_location(fn_idx, p));
        #[cfg(feature = "debug")]
        let (has_source_map, orig_source, orig_line, orig_column, orig_name) = match self
            .debug_state
            .as_ref()
            .and_then(|d| d.source_maps.get(&mod_id))
        {
            Some(map) => match gen_loc.and_then(|(l, c)| map.lookup(l, c)) {
                Some(o) => (
                    true,
                    Some(String::from(o.source)),
                    Some(o.line),
                    Some(o.column),
                    o.name.map(String::from),
                ),
                None => (true, None, None, None, None),
            },
            None => (false, None, None, None, None),
        };
        #[cfg(not(feature = "debug"))]
        let (has_source_map, orig_source, orig_line, orig_column, orig_name) =
            (false, None, None, None, None);
        Some(ResolvedLocation {
            module_id: mod_id,
            fn_idx,
            pc,
            function_name,
            gen_line: gen_loc.map(|x| x.0),
            gen_column: gen_loc.map(|x| x.1),
            orig_source,
            orig_line,
            orig_column,
            orig_name,
            has_debug_info,
            has_source_map,
        })
    }

    pub fn set_alloc_profiling(&mut self, enabled: bool) {
        if enabled {
            if self.alloc_profiler.is_none() {
                let state = Rc::new(RefCell::new(AllocProfilerState::default()));
                let hook_state = Rc::clone(&state);
                self.heap.set_alloc_hook(Some(Box::new(move |cat, bytes| {
                    let mut st = hook_state.borrow_mut();
                    if let Some((m, f, pc)) = st.current_site {
                        let e = st.by_site.entry((m, f, pc, cat)).or_default();
                        e.count = e.count.saturating_add(1);
                        e.bytes = e.bytes.saturating_add(bytes as u64);
                    }
                })));
                self.alloc_profiler = Some(state);
            }
        } else {
            self.heap.set_alloc_hook(None);
            self.alloc_profiler = None;
        }
    }

    pub fn has_alloc_profiling(&self) -> bool {
        self.alloc_profiler.is_some()
    }

    pub fn memory_profile(&self) -> MemoryProfile {
        let heap = self.heap.diagnostics();
        let allocations = self.heap.allocation_summary();
        let mut site_allocations = Vec::new();
        let mut maps_complete = true;
        for idx in 0..self.modules.len() {
            if self.is_module_active(idx as u32) {
                let has_dbg = !self.modules[idx].module.module().debug.is_empty();
                #[cfg(feature = "debug")]
                let has_map = self
                    .debug_state
                    .as_ref()
                    .is_some_and(|d| d.source_maps.contains_key(&(idx as u32)));
                #[cfg(not(feature = "debug"))]
                let has_map = false;
                if !has_dbg || (cfg!(feature = "debug") && !has_map) {
                    maps_complete = false;
                }
            }
        }
        if let Some(prof) = self.alloc_profiler.as_ref() {
            let st = prof.borrow();
            site_allocations.reserve(st.by_site.len());
            for (&(module_id, fn_idx, pc, category), &stats) in &st.by_site {
                let location = self.resolve_location(module_id, fn_idx, pc);
                if location.as_ref().is_some_and(|l| {
                    !l.has_debug_info || (cfg!(feature = "debug") && !l.has_source_map)
                }) {
                    maps_complete = false;
                }
                site_allocations.push(ResolvedAllocSite {
                    module_id,
                    fn_idx,
                    pc,
                    category,
                    count: stats.count,
                    bytes: stats.bytes,
                    location,
                });
            }
        }
        let limit = self.heap.config().heap_limit_bytes.max(1);
        let pressure_ratio_pct =
            ((heap.allocated_bytes.saturating_mul(100)) / limit).min(u32::MAX as usize) as u32;
        MemoryProfile {
            heap,
            allocations,
            site_allocations,
            maps_complete,
            total_gc_pause_us: self.heap.total_gc_pause_us(),
            pressure_ratio_pct,
            tier1_stats: self.tier1.stats(),
            clock_ms: self.now_ms(),
        }
    }

    pub fn modern(&self) -> Option<&ModernContextState> {
        self.modern.as_deref()
    }
    pub fn modern_mut(&mut self) -> Option<&mut ModernContextState> {
        self.modern.as_deref_mut()
    }
    pub fn has_eval_compiler(&self) -> bool {
        self.modern().is_some_and(|m| m.eval_compiler.is_some())
    }
    pub fn module_eval_record(&self, id: &str) -> Option<&ModuleEvalRecord> {
        self.modern()?.module_cache.get(id)
    }
    pub fn cached_module_id(&self, id: &str) -> Option<u32> {
        match self.modern()?.module_cache.get(id)? {
            ModuleEvalRecord::Evaluating(mod_id)
            | ModuleEvalRecord::Evaluated(mod_id)
            | ModuleEvalRecord::Failed(mod_id, _) => Some(*mod_id),
        }
    }
    pub fn has_cached_module(&self, id: &str) -> bool {
        self.cached_module_id(id).is_some()
    }
    pub fn cache_module(&mut self, key: String, id: u32) {
        if let Some(m) = self.modern_mut() {
            m.module_cache.insert(key, ModuleEvalRecord::Evaluated(id));
        }
    }
    pub fn set_module_eval_record(&mut self, key: String, record: ModuleEvalRecord) {
        if let Some(m) = self.modern_mut() {
            m.module_cache.insert(key, record);
        }
    }
    pub fn remove_module_eval_record(&mut self, key: &str) {
        if let Some(m) = self.modern_mut() {
            m.module_cache.remove(key);
        }
    }
    pub fn set_module_spec_target(&mut self, owner_mod_id: u32, spec: String, target_mod_id: u32) {
        if let Some(m) = self.modern_mut()
            && let Some(map) = m.module_spec_maps.get_mut(owner_mod_id as usize)
        {
            map.insert(spec, target_mod_id);
        }
    }
    pub fn resolve_module_spec(&self, owner_mod_id: u32, spec: &str) -> Option<u32> {
        self.modern()?
            .module_spec_maps
            .get(owner_mod_id as usize)?
            .get(spec)
            .copied()
    }
    #[inline]
    pub fn context_id(&self) -> u64 {
        self.context_id
    }
    #[inline]
    pub fn is_module_active(&self, mod_id: u32) -> bool {
        let idx = mod_id as usize;
        idx < self.modules.len()
            && self
                .module_generations
                .get(idx)
                .is_some_and(|&g| (g & 1) == 1)
    }
    #[inline]
    pub fn installed_program_count(&self) -> usize {
        self.active_module_count
    }
    pub fn validate_program(&self, program: InstalledProgram) -> Result<u32, VmError> {
        if program.context_id != self.context_id {
            return Err(VmError::InvalidProgram);
        }
        let idx = program.slot as usize;
        if idx >= self.modules.len()
            || (program.generation & 1) == 0
            || self.module_generations.get(idx).copied() != Some(program.generation)
        {
            return Err(VmError::InvalidProgram);
        }
        Ok(program.slot)
    }

    /// El host puede inspeccionar cada paso o interrumpir con `ControlFlow::Break(())`.
    #[cfg(feature = "debug")]
    pub fn set_debug_hook(
        &mut self,
        hook: impl FnMut(crate::debug::DebugFrame<'_>) -> core::ops::ControlFlow<()> + 'static,
    ) {
        self.debug_state_mut().debug_hook = Some(Box::new(hook));
    }

    #[cfg(feature = "debug")]
    pub fn clear_debug_hook(&mut self) {
        if let Some(d) = self.debug_state.as_mut() {
            d.debug_hook = None;
        }
    }

    pub fn new(config: HeapConfig) -> Result<Self, VmError> {
        Self::new_with_tier(config, ExecutionTier::default(), DEFAULT_IC_BUDGET_BYTES)
    }

    pub fn new_with_tier(
        config: HeapConfig,
        tier: ExecutionTier,
        ic_budget_bytes: usize,
    ) -> Result<Self, VmError> {
        Self::initialize::<true>(Heap::new(config), tier, ic_budget_bytes)
    }

    #[cfg(feature = "nano")]
    pub fn nano(config: HeapConfig) -> Result<Self, VmError> {
        Self::nano_with_heap(Heap::new(config))
    }

    #[cfg(feature = "nano")]
    pub fn nano_with_heap(heap: Heap) -> Result<Self, VmError> {
        Self::initialize::<false>(heap, ExecutionTier::T0, 0)
    }

    fn initialize<const MODERN: bool>(
        mut heap: Heap,
        tier: ExecutionTier,
        ic_budget_bytes: usize,
    ) -> Result<Self, VmError> {
        let mut atoms = AtomTable::with_builtins_capacity(if MODERN { 512 } else { 256 });
        let intrinsics = bootstrap_with_library::<MODERN>(&mut heap, &mut atoms)?;
        let base_proto_epoch = heap.proto_epoch();
        Ok(Self {
            context_id: next_context_id(),
            heap,
            atoms,
            intrinsics,
            roots: RootStack::new(),
            modules: Vec::new(),
            module_generations: Vec::new(),
            free_module_slots: Vec::new(),
            active_module_count: 0,
            uninstalled_sentinel: None,
            reg_pool: Vec::new(),
            frame_pool: Vec::new(),
            host_fns: Vec::new(),
            host_objects: BTreeMap::new(),
            persistent_refs: Vec::new(),
            persistent_ref_generations: Vec::new(),
            free_persistent_refs: Vec::new(),
            tier1: Tier1State::new(tier, ic_budget_bytes),
            interrupt: InterruptHandle::new(),
            tool_control: ToolControlHandle::new(),
            jobs: VecDeque::new(),
            max_jobs: DEFAULT_MAX_JOBS,
            max_modules: DEFAULT_MAX_MODULES,
            max_call_depth: 1024,
            active_call_depth: 0,
            max_native_depth: DEFAULT_MAX_NATIVE_DEPTH,
            active_native_depth: 0,
            active_budget: None,
            last_budget_left: 0,
            modern: MODERN.then(|| Box::new(ModernContextState::new())),
            observer: None,
            sample_interval: 0,
            alloc_profiler: None,
            clock: None,
            rng: None,
            #[cfg(feature = "aot-hooks")]
            aot_root_tracer: None,
            #[cfg(feature = "jit-hooks")]
            leaf_hook: None,
            #[cfg(feature = "aot-hooks")]
            aot_dispatcher: None,
            base_proto_epoch,
            #[cfg(feature = "debug")]
            debug_state: None,
        })
    }

    #[cfg(feature = "aot-hooks")]
    pub fn set_aot_hooks(
        &mut self,
        root_tracer: Rc<dyn AotRootTracer>,
        dispatcher: Rc<dyn AotDispatcher>,
    ) {
        self.aot_root_tracer = Some(root_tracer);
        self.aot_dispatcher = Some(dispatcher);
    }

    #[cfg(feature = "aot-hooks")]
    pub fn clear_aot_hooks(&mut self) {
        self.aot_root_tracer = None;
        self.aot_dispatcher = None;
    }

    pub fn set_observer(&mut self, observer: Box<dyn Observer>, sample_interval: u64) {
        let shared = Rc::new(RefCell::new(observer));
        let for_gc = Rc::clone(&shared);
        self.heap.set_gc_hook(Some(Box::new(move |stats| {
            for_gc.borrow_mut().on_gc_cycle(stats);
        })));
        self.observer = Some(shared);
        self.sample_interval = sample_interval;
    }

    pub fn clear_observer(&mut self) {
        self.heap.set_gc_hook(None);
        self.observer = None;
        self.sample_interval = 0;
    }

    pub fn set_clock(&mut self, clock: Rc<dyn Fn() -> f64>) {
        self.heap.set_clock(Some(Rc::clone(&clock)));
        self.clock = Some(clock);
    }

    pub fn clear_clock(&mut self) {
        self.heap.set_clock(None);
        self.clock = None;
    }

    pub fn now_ms(&self) -> f64 {
        self.clock.as_ref().map_or(0.0, |c| c())
    }

    pub fn has_clock(&self) -> bool {
        self.clock.is_some()
    }

    pub fn set_random(&mut self, rng: Rc<dyn Fn() -> f64>) {
        self.rng = Some(rng);
    }

    pub fn has_random(&self) -> bool {
        self.rng.is_some()
    }

    pub fn has_debug_hook(&self) -> bool {
        #[cfg(feature = "debug")]
        {
            self.debug_state
                .as_ref()
                .is_some_and(|d| d.debug_hook.is_some())
        }
        #[cfg(not(feature = "debug"))]
        {
            false
        }
    }

    pub fn has_observer(&self) -> bool {
        self.observer.is_some()
    }

    #[inline]
    pub fn has_step_hooks(&self) -> bool {
        self.alloc_profiler.is_some() || self.has_debug_hook()
    }

    pub(crate) fn return_exec_pools(
        &mut self,
        mut regs: Vec<Value>,
        mut frames: Vec<crate::frame::CallFrame>,
    ) {
        regs.clear();
        if regs.capacity() > 512 {
            regs.shrink_to(256);
        }
        if self.reg_pool.is_empty() && regs.capacity() > 0 {
            self.reg_pool = regs;
        }
        frames.clear();
        if frames.capacity() > 64 {
            frames.shrink_to(32);
        }
        if self.frame_pool.is_empty() && frames.capacity() > 0 {
            self.frame_pool = frames;
        }
    }

    pub fn has_fixed_limits(&self) -> bool {
        self.heap.has_fixed_limits()
    }

    pub fn execution_tier(&self) -> ExecutionTier {
        self.tier1.tier()
    }

    pub fn ic_budget_bytes(&self) -> usize {
        self.tier1.ic_budget_bytes()
    }

    pub fn tier1_stats(&self) -> crate::tier1::Tier1Stats {
        self.tier1.stats()
    }

    pub fn set_tier1_counters_enabled(&mut self, enabled: bool) {
        self.tier1.set_counters_enabled(enabled);
    }

    pub fn heap_limit_bytes(&self) -> usize {
        self.heap.config().heap_limit_bytes
    }

    pub fn max_jobs(&self) -> usize {
        self.max_jobs
    }

    pub fn max_modules(&self) -> usize {
        self.max_modules
    }

    pub fn next_random(&self) -> Option<f64> {
        self.rng
            .as_ref()
            .map(|r| negu_builtins::math::normalize_random(r()))
    }

    pub fn heap_diagnostics(&self) -> HeapDiagnostics {
        self.heap.diagnostics()
    }

    pub fn with_eval_compiler(mut self, compiler: EvalCompiler) -> Self {
        if let Some(m) = self.modern_mut() {
            m.eval_compiler = Some(compiler)
        }
        self
    }

    /// Mueve finalizadores pendientes del GC a la cola FIFO de `jobs` sin
    /// ejecutarlos; el host decide cuándo drenarlos en `poll_jobs`.
    pub fn drain_finalizers_to_jobs(&mut self) -> Result<usize, VmError> {
        let mut pending = self.heap.take_pending_finalizers().into_iter();
        let mut count = 0usize;
        while let Some((callback, held)) = pending.next() {
            if self.jobs.len() >= self.max_jobs {
                let mut rest = Vec::with_capacity(pending.len() + 1);
                rest.push((callback, held));
                rest.extend(pending);
                self.heap.restore_pending_finalizers(rest);
                return Err(VmError::JobQueueFull);
            }
            self.jobs.push_back(Job {
                callee: callback,
                this_val: Value::UNDEFINED,
                args: vec![held],
            });
            count += 1;
        }
        Ok(count)
    }

    pub fn alloc_symbol(&mut self, desc: Option<String>) -> SymbolId {
        let Some(m) = self.modern_mut() else {
            return SymbolId(0);
        };
        let id = SymbolId(m.symbol_descs.len() as u32);
        m.symbol_descs.push(desc);
        let _ = self.atoms.intern_symbol(id);
        id
    }

    pub fn symbol_desc(&self, id: SymbolId) -> Option<&str> {
        self.modern()?
            .symbol_descs
            .get(id.0 as usize)
            .and_then(|d| d.as_deref())
    }

    pub fn with_max_call_depth(mut self, depth: usize) -> Self {
        self.max_call_depth = depth;
        self
    }

    pub fn with_max_native_depth(mut self, depth: usize) -> Self {
        self.max_native_depth = depth;
        self
    }

    pub fn with_max_jobs(mut self, max_jobs: usize) -> Self {
        self.max_jobs = max_jobs;
        self
    }

    pub fn with_max_modules(mut self, max_modules: usize) -> Self {
        self.max_modules = max_modules;
        self
    }

    pub fn with_execution_tier(mut self, tier: ExecutionTier, ic_budget_bytes: usize) -> Self {
        self.tier1 = Tier1State::new(tier, ic_budget_bytes);
        self
    }

    pub fn interrupt_handle(&self) -> InterruptHandle {
        self.interrupt.clone()
    }

    pub fn enqueue_job(
        &mut self,
        callee: Value,
        this_val: Value,
        args: Vec<Value>,
    ) -> Result<(), VmError> {
        if self.jobs.len() >= self.max_jobs {
            return Err(VmError::JobQueueFull);
        }
        let Some(oh) = callee.as_object() else {
            return Err(VmError::TypeError);
        };
        match &self.heap.get_object(oh)?.kind {
            ObjectKind::Function(_) => {}
            ObjectKind::HostObject(h) if h.callable => {}
            _ => return Err(VmError::TypeError),
        }
        self.validate_value(this_val)?;
        for &arg in &args {
            self.validate_value(arg)?;
        }
        self.jobs.push_back(Job {
            callee,
            this_val,
            args,
        });
        Ok(())
    }

    pub fn pending_jobs(&self) -> usize {
        self.jobs.len()
    }

    pub fn clear_jobs(&mut self) {
        self.jobs.clear();
    }

    /// Ejecuta un ciclo explícito de GC usando las raíces del contexto (`intrinsics`,
    /// `RootStack` y cola de `jobs`).
    pub fn collect_garbage(&mut self) -> usize {
        let roots = ContextRoots {
            intrinsics: &self.intrinsics,
            extra: &self.roots,
            jobs: &self.jobs,
            modules: &self.modules,
            module_generations: &self.module_generations,
            modern: self.modern.as_deref(),
            persistent_refs: &self.persistent_refs,
            #[cfg(feature = "aot-hooks")]
            aot_roots: self.aot_root_tracer.as_deref(),
        };
        let reclaimed = self.heap.collect(&roots);
        let _ = self.drain_finalizers_to_jobs();
        reclaimed
    }

    /// Valida que cualquier handle contenido en `v` exista en el heap de este contexto.
    pub fn validate_value(&self, v: Value) -> Result<(), VmError> {
        if let Some(oh) = v.as_object() {
            let _ = self.heap.get_object(oh)?;
        } else if let Some(sh) = v.as_string() {
            let _ = self.heap.get_string(sh)?;
        } else if let Some(bh) = v.as_bigint() {
            let _ = self.heap.get_bigint(bh)?;
        }
        Ok(())
    }

    /// Lee una propiedad global sin internar el átomo si no existe.
    pub fn get_global(&self, name: &str) -> Result<Value, VmError> {
        let Some(atom) = self.atoms.lookup_str(name) else {
            return Ok(Value::UNDEFINED);
        };
        Ok(self.heap.get_property(self.intrinsics.global_obj, atom)?)
    }

    /// Asigna una propiedad global enraizando temporalmente `value` durante un posible GC.
    pub fn set_global(&mut self, name: &str, value: Value) -> Result<(), VmError> {
        self.validate_value(value)?;
        let atom = self.atoms.intern_str(name);
        let scope = self.roots.open_scope();
        self.roots.push(value);
        let res = {
            let roots = ContextRoots {
                intrinsics: &self.intrinsics,
                extra: &self.roots,
                jobs: &self.jobs,
                modules: &self.modules,
                module_generations: &self.module_generations,
                modern: self.modern.as_deref(),
                persistent_refs: &self.persistent_refs,
                #[cfg(feature = "aot-hooks")]
                aot_roots: self.aot_root_tracer.as_deref(),
            };
            self.heap.set_property_attrs(
                self.intrinsics.global_obj,
                atom,
                value,
                PropertyAttrs::DATA_DEFAULT,
                &roots,
            )
        };
        self.roots.close_scope(scope);
        Ok(res?)
    }

    /// Asigna una cadena UTF-8 en el heap de este contexto respetando las raíces vivas.
    pub fn alloc_string_utf8(&mut self, text: &str) -> Result<Value, VmError> {
        let roots = ContextRoots {
            intrinsics: &self.intrinsics,
            extra: &self.roots,
            jobs: &self.jobs,
            modules: &self.modules,
            module_generations: &self.module_generations,
            modern: self.modern.as_deref(),
            persistent_refs: &self.persistent_refs,
            #[cfg(feature = "aot-hooks")]
            aot_roots: self.aot_root_tracer.as_deref(),
        };
        let handle = self.heap.alloc_str(text, &roots)?;
        Ok(Value::from_string(handle))
    }

    pub fn heap_stats(&self) -> HeapStats {
        self.heap.stats()
    }

    /// Registra un `Arc<VerifiedModule>` en esta instancia, remapeando sus
    /// átomos locales a los `AtomId` de esta instancia.
    pub fn load_module(&mut self, module: Arc<VerifiedModule>) -> Result<u32, VmError> {
        Ok(self.install_program_for::<false>(module)?.slot())
    }

    /// Instala un programa verificado y devuelve un handle generacional reutilizable.
    pub fn install_program(
        &mut self,
        module: Arc<VerifiedModule>,
    ) -> Result<InstalledProgram, VmError> {
        self.install_program_for::<false>(module)
    }

    pub(crate) fn load_module_for<const NANO: bool>(
        &mut self,
        module: Arc<VerifiedModule>,
    ) -> Result<u32, VmError> {
        Ok(self.install_program_for::<NANO>(module)?.slot())
    }

    pub(crate) fn install_program_for<const NANO: bool>(
        &mut self,
        module: Arc<VerifiedModule>,
    ) -> Result<InstalledProgram, VmError> {
        if module.requires_modern_runtime() && (NANO || self.intrinsics.modern().is_err()) {
            return Err(VmError::InvalidBytecode);
        }
        if self.active_module_count >= self.max_modules {
            return Err(VmError::ModuleLimitExceeded);
        }
        // Las constantes se enraízan sólo mientras se construye `LoadedModule`;
        // una vez publicado, `trace_modules` mantiene vivas sus raíces hasta desinstalar.
        let scope = self.roots.open_scope();
        let result = self.install_module::<NANO>(module);
        self.roots.close_scope(scope);
        result
    }

    /// Desinstala un programa previamente instalado, libera sus tablas y devuelve
    /// su slot para reutilización con generación incrementada.
    pub fn uninstall_program(&mut self, program: InstalledProgram) -> Result<(), VmError> {
        let slot = self.validate_program(program)?;
        let idx = slot as usize;
        if self.uninstalled_sentinel.is_none() {
            let ret_code = [negu_bytecode::op::RET];
            let raw = negu_bytecode::encode(&negu_bytecode::Module {
                features: 0,
                entry_fn: 0,
                atoms: Vec::new(),
                constants: Vec::new(),
                functions: vec![negu_bytecode::FunctionDesc {
                    name_atom: negu_bytecode::NO_ATOM,
                    arity: 0,
                    frame_size: 0,
                    upvalue_count: 0,
                    flags: 0,
                    parent_fn: negu_bytecode::NO_PARENT_FN,
                    code_offset: 0,
                    code_len: 1,
                    upval_offset: 0,
                    exc_start: 0,
                    exc_count: 0,
                }],
                upvalues: Vec::new(),
                code: ret_code.to_vec(),
                exceptions: Vec::new(),
                imports: Vec::new(),
                exports: Vec::new(),
                debug: Vec::new(),
            })
            .map_err(|_| VmError::OutOfMemory)?;
            let verified =
                negu_bytecode::decode_and_verify(&raw).map_err(|_| VmError::InvalidBytecode)?;
            self.uninstalled_sentinel = Some(Arc::new(verified));
        }
        let sentinel = self
            .uninstalled_sentinel
            .as_ref()
            .map(Arc::clone)
            .ok_or(VmError::InvalidBytecode)?;
        self.module_generations[idx] = self.module_generations[idx].wrapping_add(1);
        self.active_module_count = self.active_module_count.saturating_sub(1);
        self.modules[idx] = LoadedModule {
            module: sentinel,
            atom_map: Vec::new(),
            string_consts: Vec::new(),
            bigint_consts: Vec::new(),
            global_cache_shape: ShapeId(u32::MAX),
            global_cache_epoch: 0,
            global_slots: Vec::new(),
        };
        if let Some(m) = self.modern_mut() {
            if let Some(exports) = m.module_exports.get_mut(idx) {
                exports.clear();
            }
            if let Some(specs) = m.module_spec_maps.get_mut(idx) {
                specs.clear();
            }
            if let Some((_, src_mod)) = m.last_star_import
                && src_mod == slot
            {
                m.last_star_import = None;
            }
            m.module_cache.retain(|_, rec| {
                let id = match rec {
                    ModuleEvalRecord::Evaluating(i)
                    | ModuleEvalRecord::Evaluated(i)
                    | ModuleEvalRecord::Failed(i, _) => *i,
                };
                id != slot
            });
        }
        self.tier1.invalidate_module(slot);
        #[cfg(feature = "debug")]
        if let Some(d) = self.debug_state.as_mut() {
            d.source_maps.remove(&slot);
            d.debug_locals.remove(&slot);
        }
        self.free_module_slots.push(slot);
        Ok(())
    }

    fn install_module<const NANO: bool>(
        &mut self,
        module: Arc<VerifiedModule>,
    ) -> Result<InstalledProgram, VmError> {
        let mut atom_map = Vec::with_capacity(module.atoms().len());
        for entry in module.atoms() {
            let id = match entry {
                AtomEntry::Latin1(bytes) => self.atoms.intern_latin1_slice(bytes),
                AtomEntry::Utf16(units) => self.atoms.intern_js(JsString::from_utf16(units)),
            };
            atom_map.push(id);
        }

        let mut string_consts = Vec::with_capacity(module.constants().len());
        let bigint_len = if NANO {
            0
        } else {
            module
                .constants()
                .iter()
                .rposition(|c| matches!(c, Constant::BigInt(_)))
                .map_or(0, |last| last + 1)
        };
        let mut bigint_consts = Vec::with_capacity(bigint_len);
        for (idx, c) in module.constants().iter().enumerate() {
            let roots = ContextRoots {
                intrinsics: &self.intrinsics,
                extra: &self.roots,
                jobs: &self.jobs,
                modules: &self.modules,
                module_generations: &self.module_generations,
                modern: self.modern.as_deref(),
                persistent_refs: &self.persistent_refs,
                #[cfg(feature = "aot-hooks")]
                aot_roots: self.aot_root_tracer.as_deref(),
            };
            match *c {
                Constant::String(atom_idx) => {
                    let s = match &module.atoms()[atom_idx as usize] {
                        AtomEntry::Latin1(bytes) => JsString::from_latin1(bytes.to_vec()),
                        AtomEntry::Utf16(units) => JsString::from_utf16(units),
                    };
                    let handle = self.heap.alloc_string(s, &roots)?;
                    self.roots.push(Value::from_string(handle));
                    string_consts.push(Some(handle));
                    if idx < bigint_len {
                        bigint_consts.push(None);
                    }
                }
                Constant::BigInt(atom_idx) if !NANO => {
                    let s = match &module.atoms()[atom_idx as usize] {
                        AtomEntry::Latin1(bytes) => JsString::from_latin1(bytes.to_vec()),
                        AtomEntry::Utf16(units) => JsString::from_utf16(units),
                    };
                    let raw = s.to_utf8_lossy();
                    let bi = JsBigInt::parse_str(&raw).ok_or(VmError::InvalidBytecode)?;
                    let handle = self.heap.alloc_bigint(bi, &roots)?;
                    self.roots.push(Value::from_bigint(handle));
                    string_consts.push(None);
                    bigint_consts.push(Some(handle));
                }
                _ => {
                    string_consts.push(None);
                    if idx < bigint_len {
                        bigint_consts.push(None);
                    }
                }
            }
        }

        let fn_count = module.functions().len();
        let loaded = LoadedModule {
            module,
            atom_map,
            string_consts,
            bigint_consts,
            global_cache_shape: ShapeId(u32::MAX),
            global_cache_epoch: 0,
            global_slots: Vec::new(),
        };
        let (slot, generation) = if let Some(reused) = self.free_module_slots.pop() {
            let idx = reused as usize;
            let generation = self.module_generations[idx].wrapping_add(1);
            self.module_generations[idx] = generation;
            self.modules[idx] = loaded;
            if !NANO && let Some(m) = self.modern_mut() {
                if let Some(exports) = m.module_exports.get_mut(idx) {
                    exports.clear();
                }
                if let Some(specs) = m.module_spec_maps.get_mut(idx) {
                    specs.clear();
                }
            }
            (reused, generation)
        } else {
            let id = u32::try_from(self.modules.len()).map_err(|_| VmError::OutOfMemory)?;
            self.modules.push(loaded);
            self.module_generations.push(1);
            if !NANO && let Some(m) = self.modern_mut() {
                m.module_exports.push(BTreeMap::new());
                m.module_spec_maps.push(BTreeMap::new());
            }
            (id, 1)
        };
        self.active_module_count += 1;
        if !NANO {
            self.tier1.register_or_reuse_module(slot, fn_count);
        }
        Ok(InstalledProgram {
            context_id: self.context_id,
            slot,
            generation,
        })
    }

    /// Registra una función nativa del host en el objeto global (`global_obj`).
    pub fn register_native(
        &mut self,
        name: &str,
        arity: u8,
        callback: HostCallback,
    ) -> Result<(), VmError> {
        let id = u16::try_from(self.host_fns.len()).map_err(|_| VmError::OutOfMemory)?;
        self.host_fns.push(callback);
        let atom = self.atoms.intern_str(name);
        let func = {
            let roots = ContextRoots {
                intrinsics: &self.intrinsics,
                extra: &self.roots,
                jobs: &self.jobs,
                modules: &self.modules,
                module_generations: &self.module_generations,
                modern: self.modern.as_deref(),
                persistent_refs: &self.persistent_refs,
                #[cfg(feature = "aot-hooks")]
                aot_roots: self.aot_root_tracer.as_deref(),
            };
            self.heap.alloc_function(
                Some(self.intrinsics.function_proto),
                atom,
                arity,
                FunctionTarget::Host(HostFnId(id)),
                Vec::new(),
                &roots,
            )?
        };
        let scope = self.roots.open_scope();
        self.roots.push(Value::from_object(func));
        let res = {
            let roots = ContextRoots {
                intrinsics: &self.intrinsics,
                extra: &self.roots,
                jobs: &self.jobs,
                modules: &self.modules,
                module_generations: &self.module_generations,
                modern: self.modern.as_deref(),
                persistent_refs: &self.persistent_refs,
                #[cfg(feature = "aot-hooks")]
                aot_roots: self.aot_root_tracer.as_deref(),
            };
            self.heap.set_property_attrs(
                self.intrinsics.global_obj,
                atom,
                Value::from_object(func),
                PropertyAttrs::DATA_DEFAULT,
                &roots,
            )
        };
        self.roots.close_scope(scope);
        res?;
        Ok(())
    }

    /// Registra las operaciones y el finalizador único de un objeto/función del host.
    pub fn host_object_register(
        &mut self,
        token: u64,
        ops: HostObjectOps,
        finalizer: Option<Box<dyn FnOnce()>>,
    ) {
        self.host_objects.insert(
            token,
            HostObjectEntry {
                ops: Rc::new(ops),
                finalizer,
            },
        );
    }

    pub fn host_object_ops(&self, token: u64) -> Option<Rc<HostObjectOps>> {
        self.host_objects.get(&token).map(|e| Rc::clone(&e.ops))
    }

    /// Extrae los finalizadores de los objetos ya recolectados por el GC.
    /// Debe llamarse fuera de un ciclo de GC y en el hilo propietario.
    pub fn drain_host_object_releases(&mut self) -> Vec<Box<dyn FnOnce()>> {
        let tokens = self.heap.take_pending_host_releases();
        let mut out = Vec::new();
        for token in tokens {
            if let Some(entry) = self.host_objects.remove(&token)
                && let Some(finalizer) = entry.finalizer
            {
                out.push(finalizer);
            }
        }
        out
    }

    pub fn take_all_host_object_finalizers(&mut self) -> Vec<Box<dyn FnOnce()>> {
        let mut out = Vec::new();
        for (_, entry) in core::mem::take(&mut self.host_objects) {
            if let Some(finalizer) = entry.finalizer {
                out.push(finalizer);
            }
        }
        out
    }

    pub fn persistent_ref_new(&mut self, value: Value) -> (u32, u32) {
        if let Some(slot) = self.free_persistent_refs.pop() {
            let generation = self.persistent_ref_generations[slot as usize]
                .wrapping_add(1)
                .max(1);
            self.persistent_ref_generations[slot as usize] = generation;
            self.persistent_refs[slot as usize] = Some(value);
            return (slot, generation);
        }
        let slot = self.persistent_refs.len() as u32;
        self.persistent_refs.push(Some(value));
        self.persistent_ref_generations.push(1);
        (slot, 1)
    }

    pub fn persistent_ref_get(&self, slot: u32, generation: u32) -> Option<Value> {
        let slot = slot as usize;
        if self.persistent_ref_generations.get(slot).copied() != Some(generation) {
            return None;
        }
        self.persistent_refs.get(slot).copied().flatten()
    }

    pub fn persistent_ref_free(&mut self, slot: u32, generation: u32) -> bool {
        let slot = slot as usize;
        if self.persistent_ref_generations.get(slot).copied() != Some(generation) {
            return false;
        }
        if self.persistent_refs.get(slot).is_none_or(Option::is_none) {
            return false;
        }
        self.persistent_refs[slot] = None;
        self.persistent_ref_generations[slot] =
            self.persistent_ref_generations[slot].wrapping_add(1).max(1);
        self.free_persistent_refs.push(slot as u32);
        true
    }

    pub fn clear_persistent_refs(&mut self) {
        self.persistent_refs.clear();
        self.persistent_ref_generations.clear();
        self.free_persistent_refs.clear();
    }

    /// Formatea un valor JS usando el estándar `ToString` para diagnósticos.
    pub fn format_value(&self, v: Value) -> alloc::string::String {
        crate::ops::to_string_lossy(&self.heap, v)
    }
}

#[cfg(test)]
mod tier_tests {
    use super::*;

    #[test]
    fn constructs_only_the_requested_cache() {
        for (tier, budget, enabled) in [
            (ExecutionTier::T0, DEFAULT_IC_BUDGET_BYTES, false),
            (ExecutionTier::T1, 0, false),
            (ExecutionTier::T1, 4096, true),
        ] {
            let mut ctx = VmContext::new_with_tier(HeapConfig::default(), tier, budget).unwrap();
            assert_eq!(ctx.tier1.tier(), tier);
            assert_eq!(ctx.tier1.ic_budget_bytes(), budget);
            // Reserva tardía (G2): 0 B en reposo antes de grabar ninguna IC.
            assert_eq!(ctx.tier1.ic_table_bytes(), 0);
            ctx.tier1
                .record_get_own(0, 0, 1, negu_runtime::ShapeId(1), 0, 0);
            assert_eq!(ctx.tier1.ic_table_bytes() > 0, enabled);
            assert!(ctx.tier1.ic_table_bytes() <= budget);
        }
    }
}
