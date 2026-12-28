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
use core::sync::atomic::{AtomicBool, Ordering};

use negu_builtins::{Intrinsics, bootstrap_with_library};
use negu_bytecode::{AtomEntry, Constant, VerifiedModule};
use negu_gc::{
    FunctionTarget, GcCycleStats, GcError, Heap, HeapConfig, HeapDiagnostics, HeapStats, HostFnId,
    ObjectKind, RootStack,
};
use negu_runtime::{
    AtomId, AtomTable, BigIntHandle, JsBigInt, JsString, ObjectHandle, PropertyAttrs, StringHandle,
    SymbolId, Value,
};

#[cfg(feature = "aot-hooks")]
use crate::aot::{AotDispatcher, AotRootTracer};
use crate::frame::ContextRoots;
use crate::tier1::{DEFAULT_IC_BUDGET_BYTES, ExecutionTier, Tier1State};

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

/// Error de tiempo de ejecución en la VM T0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VmError {
    BudgetExceeded,
    StackOverflow,
    Interrupted,
    JobQueueFull,
    ModuleLimitExceeded,
    TypeError,
    InvalidBytecode,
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
            GcError::InvalidHandle => Self::TypeError,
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

/// Módulo `.nbc` verificado enlazado a la tabla de átomos e strings de una
/// instancia concreta (el `Arc<VerifiedModule>` es inmutable y compartible).
pub struct LoadedModule {
    pub module: Arc<VerifiedModule>,
    pub atom_map: Vec<AtomId>,
    pub string_consts: Vec<Option<StringHandle>>,
    pub bigint_consts: Vec<Option<BigIntHandle>>,
}

pub struct ModernContextState {
    pub symbol_descs: Vec<Option<String>>,
    pub symbol_registry: BTreeMap<String, SymbolId>,
    pub symbol_reverse: BTreeMap<SymbolId, String>,
    pub module_exports: Vec<BTreeMap<AtomId, Value>>,
    pub module_cache: BTreeMap<String, u32>,
    pub active_module_id: Option<u32>,
    pub last_star_import: Option<(ObjectHandle, u32)>,
    pub eval_compiler: Option<EvalCompiler>,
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
            module_cache: BTreeMap::new(),
            active_module_id: None,
            last_star_import: None,
            eval_compiler: None,
        }
    }
}
/// Estado mutable aislado de una instancia de VM (§19).
pub struct VmContext {
    #[cfg(feature = "debug")]
    pub(crate) source_maps: BTreeMap<u32, crate::debug::SourceMap>,
    #[cfg(feature = "debug")]
    pub(crate) debug_locals: BTreeMap<u32, crate::debug::DebugLocalInfo>,
    pub heap: Heap,
    pub atoms: AtomTable,
    pub intrinsics: Intrinsics,
    pub roots: RootStack,
    pub modules: Vec<LoadedModule>,
    pub host_fns: Vec<HostCallback>,
    pub tier1: Tier1State,
    pub interrupt: InterruptHandle,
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
    pub(crate) clock: Option<Rc<dyn Fn() -> f64>>,
    pub(crate) rng: Option<Rc<dyn Fn() -> f64>>,
    #[cfg(feature = "debug")]
    pub(crate) debug_hook: Option<Box<crate::debug::DebugHook>>,
    #[cfg(feature = "aot-hooks")]
    pub aot_root_tracer: Option<Rc<dyn AotRootTracer>>,
    #[cfg(feature = "aot-hooks")]
    pub aot_dispatcher: Option<Rc<dyn AotDispatcher>>,
    pub base_proto_epoch: u64,
}

impl VmContext {
    #[cfg(feature = "debug")]
    pub fn attach_source_map(&mut self, id: u32, map: crate::debug::SourceMap) {
        self.source_maps.insert(id, map);
    }
    #[cfg(feature = "debug")]
    pub fn detach_source_map(&mut self, id: u32) -> Option<crate::debug::SourceMap> {
        self.source_maps.remove(&id)
    }
    #[cfg(feature = "debug")]
    pub fn attach_debug_locals(&mut self, id: u32, info: crate::debug::DebugLocalInfo) {
        self.debug_locals.insert(id, info);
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
    pub fn cached_module_id(&self, id: &str) -> Option<u32> {
        self.modern()?.module_cache.get(id).copied()
    }
    pub fn has_cached_module(&self, id: &str) -> bool {
        self.cached_module_id(id).is_some()
    }
    pub fn cache_module(&mut self, key: String, id: u32) {
        if let Some(m) = self.modern_mut() {
            m.module_cache.insert(key, id);
        }
    }

    /// El host puede inspeccionar cada paso o interrumpir con `ControlFlow::Break(())`.
    #[cfg(feature = "debug")]
    pub fn set_debug_hook(
        &mut self,
        hook: impl FnMut(crate::debug::DebugFrame<'_>) -> core::ops::ControlFlow<()> + 'static,
    ) {
        self.debug_hook = Some(Box::new(hook));
    }

    #[cfg(feature = "debug")]
    pub fn clear_debug_hook(&mut self) {
        self.debug_hook = None;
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
        let mut atoms = AtomTable::with_builtins();
        let intrinsics = bootstrap_with_library::<MODERN>(&mut heap, &mut atoms)?;
        let base_proto_epoch = heap.proto_epoch();
        Ok(Self {
            heap,
            atoms,
            intrinsics,
            roots: RootStack::new(),
            modules: Vec::new(),
            host_fns: Vec::new(),
            tier1: Tier1State::new(tier, ic_budget_bytes),
            interrupt: InterruptHandle::new(),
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
            clock: None,
            rng: None,
            #[cfg(feature = "debug")]
            debug_hook: None,
            #[cfg(feature = "debug")]
            source_maps: BTreeMap::new(),
            #[cfg(feature = "debug")]
            debug_locals: BTreeMap::new(),
            #[cfg(feature = "aot-hooks")]
            aot_root_tracer: None,
            #[cfg(feature = "aot-hooks")]
            aot_dispatcher: None,
            base_proto_epoch,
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

    pub fn set_clock(&mut self, clock: Rc<dyn Fn() -> f64>) {
        self.clock = Some(clock);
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
            self.debug_hook.is_some()
        }
        #[cfg(not(feature = "debug"))]
        {
            false
        }
    }

    pub fn has_observer(&self) -> bool {
        self.observer.is_some()
    }

    pub fn execution_tier(&self) -> ExecutionTier {
        self.tier1.tier()
    }

    pub fn ic_budget_bytes(&self) -> usize {
        self.tier1.ic_budget_bytes()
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
        if !matches!(self.heap.get_object(oh)?.kind, ObjectKind::Function(_)) {
            return Err(VmError::TypeError);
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
            modern: self.modern.as_deref(),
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
                modern: self.modern.as_deref(),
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
            modern: self.modern.as_deref(),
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
        self.load_module_for::<false>(module)
    }

    pub(crate) fn load_module_for<const NANO: bool>(
        &mut self,
        module: Arc<VerifiedModule>,
    ) -> Result<u32, VmError> {
        if module.requires_modern_runtime() && (NANO || self.intrinsics.modern().is_err()) {
            return Err(VmError::InvalidBytecode);
        }
        if self.modules.len() >= self.max_modules {
            return Err(VmError::ModuleLimitExceeded);
        }
        // Las constantes sólo se convierten en raíces permanentes al publicar el módulo.
        let scope = self.roots.open_scope();
        let result = self.install_module::<NANO>(module);
        if result.is_err() {
            self.roots.close_scope(scope);
        }
        result
    }

    fn install_module<const NANO: bool>(
        &mut self,
        module: Arc<VerifiedModule>,
    ) -> Result<u32, VmError> {
        let mut atom_map = Vec::with_capacity(module.atoms().len());
        for entry in module.atoms() {
            let js = match entry {
                AtomEntry::Latin1(bytes) => JsString::from_latin1(bytes.to_vec()),
                AtomEntry::Utf16(units) => JsString::from_utf16(units),
            };
            atom_map.push(self.atoms.intern_js(js));
        }

        let mut string_consts = Vec::with_capacity(module.constants().len());
        let mut bigint_consts = Vec::with_capacity(if NANO { 0 } else { module.constants().len() });
        for c in module.constants() {
            let roots = ContextRoots {
                intrinsics: &self.intrinsics,
                extra: &self.roots,
                jobs: &self.jobs,
                modern: self.modern.as_deref(),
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
                    // Raíz permanente para constantes string del módulo.
                    self.roots.push(Value::from_string(handle));
                    string_consts.push(Some(handle));
                    if !NANO {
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
                    if !NANO {
                        bigint_consts.push(None);
                    }
                }
            }
        }

        let id = u32::try_from(self.modules.len()).map_err(|_| VmError::OutOfMemory)?;
        let fn_count = module.functions().len();
        self.modules.push(LoadedModule {
            module,
            atom_map,
            string_consts,
            bigint_consts,
        });
        if !NANO && let Some(m) = self.modern_mut() {
            m.module_exports.push(BTreeMap::new())
        }
        if !NANO {
            self.tier1.register_module(fn_count);
        }
        Ok(id)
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
                modern: self.modern.as_deref(),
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
                modern: self.modern.as_deref(),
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
            let ctx = VmContext::new_with_tier(HeapConfig::default(), tier, budget).unwrap();
            assert_eq!(ctx.tier1.tier(), tier);
            assert_eq!(ctx.tier1.ic_budget_bytes(), budget);
            assert_eq!(ctx.tier1.ic_table_bytes() > 0, enabled);
            assert!(ctx.tier1.ic_table_bytes() <= budget);
        }
    }
}
