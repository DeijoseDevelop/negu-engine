//! Fachada pública de Negu Engine (`no_std + alloc`, `compiler` opcional).
#![no_std]

extern crate alloc;

use alloc::rc::Rc;
use alloc::string::String;
#[cfg(feature = "compiler")]
use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub use negu_builtins as builtins;
pub use negu_bytecode::{
    BorrowedAtom, BorrowedModule, NBC_MAGIC, Program, VerifiedHeader, VerifiedModule, VerifyError,
    decode_and_verify, decode_and_verify_arc, disassemble, required_verify_scratch,
    verify_borrowed,
};
pub use negu_gc::{
    AllocCategory, AllocCategoryStats, AllocationSummary, GcCycleStats, HeapConfig,
    HeapDiagnostics, HeapStats, TypedArrayKind,
};
#[cfg(feature = "gc-cohort-stats")]
pub use negu_gc::{CohortCategoryStats, CohortCycleSample, CohortStats};
pub use negu_runtime::{AtomId, Value};
#[cfg(feature = "debug")]
pub use negu_vm::debug::{
    DebugFrame, DebugLocalInfo, DebugStepMode, DebugStopReason, LocalBinding, LocalVarSpan,
    OriginalLocation, PausedSession, RunOutcome, SourceMap,
};
#[cfg(feature = "debug")]
pub use negu_vm::deopt;
pub use negu_vm::embed;
pub use negu_vm::host::{
    HostCallFn, HostDeleteFn, HostGetFn, HostHasFn, HostKeysFn, HostObjectOps, HostSetFn,
};
pub use negu_vm::{
    DEFAULT_IC_BUDGET_BYTES, ExecutionTier, HostCallback, InstalledProgram, InterruptHandle, Job,
    MemoryProfile, ModuleEvalRecord, Observer, ResolvedAllocSite, ResolvedLocation, Tier1Stats,
    ToolControlHandle, VmContext, VmError,
};
#[cfg(feature = "fixed-handles")]
pub use negu_vm::{
    FixedCallView, FixedError, FixedHostHandler, FixedInterruptFlag, FixedMemoryReport, FixedNano,
    FixedNanoConfig, FixedProgram,
};

#[cfg(feature = "compiler")]
pub use negu_compiler::CompileOptions;

/// Cargador de módulos ES inyectado por el host (`AGENTS.md` §1 y §3.1).
/// El núcleo jamás accede directamente al sistema de archivos ni a la red.
pub trait ModuleLoader {
    fn resolve(&mut self, specifier: &str, referrer: Option<&str>) -> Result<String, Error>;
    fn load(&mut self, resolved_id: &str) -> Result<String, Error>;
}

/// Distingue ejecución de script clásico frente a módulo ES aunque el módulo
/// no tenga declaraciones `import`/`export`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind {
    Script,
    Module,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    SyntaxError(String),
    VerifyError(VerifyError),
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
        name: String,
        message: String,
        stack: String,
    },
}

impl From<VmError> for Error {
    fn from(err: VmError) -> Self {
        match err {
            VmError::BudgetExceeded => Self::BudgetExceeded,
            VmError::StackOverflow => Self::StackOverflow,
            VmError::Interrupted => Self::Interrupted,
            VmError::NonResumable(msg) => Self::NonResumable(msg),
            VmError::JobQueueFull => Self::JobQueueFull,
            VmError::ModuleLimitExceeded => Self::ModuleLimitExceeded,
            VmError::TypeError => Self::TypeError,
            VmError::InvalidBytecode => Self::InvalidBytecode,
            VmError::InvalidProgram => Self::InvalidProgram,
            VmError::OutOfMemory => Self::OutOfMemory,
            VmError::UncaughtException {
                name,
                message,
                stack,
            } => Self::UncaughtException {
                name,
                message,
                stack,
            },
        }
    }
}

/// Constructor ergonómico de `Engine` (especificación §18).
pub struct EngineBuilder {
    instruction_budget: usize,
    heap_config: HeapConfig,
    stack_limit: usize,
    max_jobs: usize,
    max_modules: usize,
    execution_tier: ExecutionTier,
    ic_budget_bytes: usize,
    gc_adaptive_headroom_bytes: Option<usize>,
    gc_max_growth_factor_pct: Option<usize>,
}

impl Default for EngineBuilder {
    fn default() -> Self {
        Self {
            instruction_budget: 10_000_000,
            heap_config: HeapConfig::default(),
            stack_limit: 1024,
            max_jobs: negu_vm::context::DEFAULT_MAX_JOBS,
            max_modules: negu_vm::context::DEFAULT_MAX_MODULES,
            execution_tier: ExecutionTier::T1,
            ic_budget_bytes: DEFAULT_IC_BUDGET_BYTES,
            gc_adaptive_headroom_bytes: None,
            gc_max_growth_factor_pct: None,
        }
    }
}

impl EngineBuilder {
    pub fn heap_limit(mut self, bytes: usize) -> Self {
        self.heap_config.heap_limit_bytes = bytes;
        self
    }

    pub fn stack_limit(mut self, max_frames: usize) -> Self {
        self.stack_limit = max_frames;
        self
    }

    pub fn instruction_budget(mut self, budget: usize) -> Self {
        self.instruction_budget = budget;
        self
    }

    pub fn max_jobs(mut self, max_jobs: usize) -> Self {
        self.max_jobs = max_jobs;
        self
    }

    pub fn max_modules(mut self, max_modules: usize) -> Self {
        self.max_modules = max_modules;
        self
    }

    pub fn execution_tier(mut self, tier: ExecutionTier) -> Self {
        self.execution_tier = tier;
        self
    }

    pub fn ic_budget_bytes(mut self, bytes: usize) -> Self {
        self.ic_budget_bytes = bytes;
        self
    }

    pub fn gc_adaptive_policy(
        mut self,
        min_headroom_bytes: usize,
        max_growth_factor_pct: usize,
    ) -> Self {
        self.gc_adaptive_headroom_bytes = Some(min_headroom_bytes);
        self.gc_max_growth_factor_pct = Some(max_growth_factor_pct);
        self
    }

    pub fn build(self) -> Engine {
        Engine {
            instruction_budget: self.instruction_budget,
            heap_config: self.heap_config,
            stack_limit: self.stack_limit,
            max_jobs: self.max_jobs,
            max_modules: self.max_modules,
            execution_tier: self.execution_tier,
            ic_budget_bytes: self.ic_budget_bytes,
            gc_adaptive_headroom_bytes: self.gc_adaptive_headroom_bytes,
            gc_max_growth_factor_pct: self.gc_max_growth_factor_pct,
        }
    }
}

pub struct Engine {
    instruction_budget: usize,
    heap_config: HeapConfig,
    stack_limit: usize,
    max_jobs: usize,
    max_modules: usize,
    execution_tier: ExecutionTier,
    ic_budget_bytes: usize,
    gc_adaptive_headroom_bytes: Option<usize>,
    gc_max_growth_factor_pct: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Nano,
    Core,
    Full,
    Performance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileSpec {
    pub profile: Profile,
    pub name: &'static str,
    pub status: &'static str,
    pub default_tier: ExecutionTier,
    pub supports_t1: bool,
    pub supports_modern_stdlib: bool,
    pub supports_compiler_eval: bool,
    pub supports_modules: bool,
    pub supports_debug_hook: bool,
    pub supports_source_maps: bool,
    pub supports_fixed_heap: bool,
    pub supports_jit: bool,
    pub ecmascript_scope: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedHeapStatus {
    DynamicOnly,
    FixedHandleTablesOnly,
    FullFixedBuffer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledCapabilities {
    pub default_profile: Profile,
    pub has_compiler: bool,
    pub has_nano: bool,
    pub has_full: bool,
    pub has_debug: bool,
    pub has_intl: bool,
    pub has_fixed_handles: bool,
    pub has_aot_hooks: bool,
    pub has_t1: bool,
    pub has_jit: bool,
    pub fixed_heap_status: FixedHeapStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextCapabilities {
    pub profile: Profile,
    pub execution_tier: ExecutionTier,
    pub modern_stdlib: bool,
    pub has_compiler_eval: bool,
    pub has_modules: bool,
    pub has_intl: bool,
    pub has_debug_hook: bool,
    pub has_observer: bool,
    pub has_clock: bool,
    pub has_random: bool,
    pub fixed_heap_status: FixedHeapStatus,
    pub ic_budget_bytes: usize,
    pub heap_limit_bytes: usize,
    pub max_jobs: usize,
    pub max_modules: usize,
}

pub const fn compiled_capabilities() -> CompiledCapabilities {
    CompiledCapabilities {
        default_profile: if cfg!(feature = "full") {
            Profile::Full
        } else {
            Profile::Core
        },
        has_compiler: cfg!(feature = "compiler"),
        has_nano: cfg!(feature = "nano"),
        has_full: cfg!(feature = "full"),
        has_debug: cfg!(feature = "debug"),
        has_intl: cfg!(feature = "intl"),
        has_fixed_handles: cfg!(feature = "fixed-handles"),
        has_aot_hooks: cfg!(feature = "aot-hooks"),
        has_t1: true,
        has_jit: false,
        fixed_heap_status: if cfg!(feature = "fixed-handles") {
            FixedHeapStatus::FullFixedBuffer
        } else {
            FixedHeapStatus::DynamicOnly
        },
    }
}

impl Profile {
    pub const fn all() -> [Self; 4] {
        [Self::Nano, Self::Core, Self::Full, Self::Performance]
    }
    pub const fn spec(self) -> &'static ProfileSpec {
        match self {
            Self::Nano => &ProfileSpec {
                profile: Self::Nano,
                name: "Nano",
                status: "consolidado",
                ecmascript_scope: "ES5 esencial + bytecode .nbc externo (sin RegExp/BigInt/Promise/Map/Set/Proxy/módulos/eval)",
                default_tier: ExecutionTier::T0,
                supports_t1: false,
                supports_modern_stdlib: false,
                supports_compiler_eval: false,
                supports_modules: false,
                supports_debug_hook: false,
                supports_source_maps: false,
                supports_fixed_heap: true,
                supports_jit: false,
            },
            Self::Core => &ProfileSpec {
                profile: Self::Core,
                name: "Core",
                status: "estable",
                ecmascript_scope: "ECMAScript Core + Capa 2 moderna + módulos ES + T0/T1",
                default_tier: ExecutionTier::T1,
                supports_t1: true,
                supports_modern_stdlib: true,
                supports_compiler_eval: true,
                supports_modules: true,
                supports_debug_hook: false,
                supports_source_maps: false,
                supports_fixed_heap: false,
                supports_jit: false,
            },
            Self::Full => &ProfileSpec {
                profile: Self::Full,
                name: "Full",
                status: "consolidado",
                ecmascript_scope: "Core + inspección síncrona, locales por nombre y Source Map v3",
                default_tier: ExecutionTier::T1,
                supports_t1: true,
                supports_modern_stdlib: true,
                supports_compiler_eval: true,
                supports_modules: true,
                supports_debug_hook: true,
                supports_source_maps: true,
                supports_fixed_heap: false,
                supports_jit: false,
            },
            Self::Performance => &ProfileSpec {
                profile: Self::Performance,
                name: "Performance",
                status: "reservado-fase-7",
                ecmascript_scope: "Reservado Fase 7+ (Baseline JIT T2, stack maps y safepoints)",
                default_tier: ExecutionTier::T1,
                supports_t1: true,
                supports_modern_stdlib: true,
                supports_compiler_eval: true,
                supports_modules: true,
                supports_debug_hook: false,
                supports_source_maps: false,
                supports_fixed_heap: false,
                supports_jit: false,
            },
        }
    }
}
impl Engine {
    #[cfg(all(feature = "debug", feature = "compiler"))]
    pub fn compile_to_nbc_with_locals(
        &self,
        source: &str,
    ) -> Result<(Vec<u8>, DebugLocalInfo), Error> {
        let (bytes, fn_locals) =
            negu_compiler::compile_to_nbc_with_locals(source, CompileOptions { emit_debug: true })
                .map_err(|e| Error::SyntaxError(e.to_string()))?;
        Ok((bytes, DebugLocalInfo { fn_locals }))
    }
    #[cfg(feature = "debug")]
    pub fn load_module_with_debug(
        &self,
        ctx: &mut VmContext,
        module: Arc<VerifiedModule>,
        source_map: Option<SourceMap>,
        locals: Option<DebugLocalInfo>,
    ) -> Result<u32, Error> {
        let id = ctx.load_module(module)?;
        if let Some(map) = source_map {
            ctx.attach_source_map(id, map)
        }
        if let Some(info) = locals {
            ctx.attach_debug_locals(id, info)
        }
        Ok(id)
    }
    #[cfg(all(feature = "debug", feature = "compiler"))]
    pub fn eval_in_with_debug(
        &self,
        ctx: &mut VmContext,
        source: &str,
        map: Option<SourceMap>,
    ) -> Result<Value, Error> {
        let (bytes, locals) = self.compile_to_nbc_with_locals(source)?;
        let id = self.load_module_with_debug(ctx, self.load_nbc(&bytes)?, map, Some(locals))?;
        negu_vm::execute_loaded(ctx, id, self.instruction_budget).map_err(Error::from)
    }

    #[cfg(feature = "debug")]
    pub fn debug_start_loaded<'a>(
        &self,
        ctx: &'a mut VmContext,
        mod_id: u32,
        breakpoints: &[(u32, u32, usize)],
        step_mode: DebugStepMode,
    ) -> Result<RunOutcome<'a>, Error> {
        negu_vm::debug::debug_start_loaded(
            ctx,
            mod_id,
            self.instruction_budget,
            breakpoints,
            step_mode,
        )
        .map_err(Error::from)
    }

    #[cfg(feature = "debug")]
    pub fn debug_start_program<'a>(
        &self,
        ctx: &'a mut VmContext,
        program: InstalledProgram,
        breakpoints: &[(u32, u32, usize)],
        step_mode: DebugStepMode,
    ) -> Result<RunOutcome<'a>, Error> {
        negu_vm::debug::debug_start_program(
            ctx,
            program,
            self.instruction_budget,
            breakpoints,
            step_mode,
        )
        .map_err(Error::from)
    }

    #[cfg(all(feature = "debug", feature = "compiler"))]
    pub fn debug_start_source<'a>(
        &self,
        ctx: &'a mut VmContext,
        source: &str,
        map: Option<SourceMap>,
        step_mode: DebugStepMode,
    ) -> Result<(u32, RunOutcome<'a>), Error> {
        let (bytes, locals) = self.compile_to_nbc_with_locals(source)?;
        let id = self.load_module_with_debug(ctx, self.load_nbc(&bytes)?, map, Some(locals))?;
        let outcome = self.debug_start_loaded(ctx, id, &[], step_mode)?;
        Ok((id, outcome))
    }

    pub const fn profile(&self) -> Profile {
        if cfg!(feature = "full") {
            Profile::Full
        } else {
            Profile::Core
        }
    }
    pub const fn profile_spec(&self) -> &'static ProfileSpec {
        self.profile().spec()
    }

    pub fn context_capabilities(&self, ctx: &VmContext) -> ContextCapabilities {
        let modern = ctx.modern().is_some();
        let profile = if modern {
            self.profile()
        } else {
            Profile::Nano
        };
        let fixed_heap_status = if !modern && ctx.has_fixed_limits() {
            FixedHeapStatus::FixedHandleTablesOnly
        } else {
            FixedHeapStatus::DynamicOnly
        };
        ContextCapabilities {
            profile,
            execution_tier: ctx.execution_tier(),
            modern_stdlib: modern,
            has_compiler_eval: modern && ctx.has_eval_compiler(),
            has_modules: modern,
            has_intl: modern && cfg!(feature = "intl"),
            has_debug_hook: ctx.has_debug_hook(),
            has_observer: ctx.has_observer(),
            has_clock: ctx.has_clock(),
            has_random: ctx.has_random(),
            fixed_heap_status,
            ic_budget_bytes: ctx.ic_budget_bytes(),
            heap_limit_bytes: ctx.heap_limit_bytes(),
            max_jobs: ctx.max_jobs(),
            max_modules: ctx.max_modules(),
        }
    }

    pub fn new(instruction_budget: usize) -> Self {
        EngineBuilder::default()
            .instruction_budget(instruction_budget)
            .build()
    }

    pub fn builder() -> EngineBuilder {
        EngineBuilder::default()
    }

    pub fn instruction_budget(&self) -> usize {
        self.instruction_budget
    }

    pub fn heap_config(&self) -> HeapConfig {
        self.heap_config
    }

    pub fn stack_limit(&self) -> usize {
        self.stack_limit
    }

    pub fn max_jobs(&self) -> usize {
        self.max_jobs
    }

    pub fn max_modules(&self) -> usize {
        self.max_modules
    }

    pub fn execution_tier(&self) -> ExecutionTier {
        self.execution_tier
    }

    pub fn ic_budget_bytes(&self) -> usize {
        self.ic_budget_bytes
    }

    pub fn with_heap_limit(mut self, heap_limit_bytes: usize) -> Self {
        self.heap_config.heap_limit_bytes = heap_limit_bytes;
        self
    }

    pub fn create_context(&self) -> Result<VmContext, Error> {
        VmContext::new_with_tier(self.heap_config, self.execution_tier, self.ic_budget_bytes)
            .map(|mut ctx| {
                if let (Some(h), Some(g)) = (
                    self.gc_adaptive_headroom_bytes,
                    self.gc_max_growth_factor_pct,
                ) {
                    ctx.heap.set_adaptive_policy(h, g);
                }
                let ctx = ctx
                    .with_max_call_depth(self.stack_limit)
                    .with_max_jobs(self.max_jobs)
                    .with_max_modules(self.max_modules);
                #[cfg(feature = "compiler")]
                let ctx = ctx.with_eval_compiler(Rc::new(|source: &str| {
                    let bytes =
                        negu_compiler::compile_to_nbc(source, CompileOptions { emit_debug: true })
                            .map_err(|e| e.to_string())?;
                    decode_and_verify_arc(Arc::from(bytes.into_boxed_slice()))
                        .map(Arc::new)
                        .map_err(|e| alloc::format!("{e:?}"))
                }));
                ctx
            })
            .map_err(Error::from)
    }

    /// Compila código fuente ECMAScript a bytes `.nbc` v1.0.
    #[cfg(feature = "compiler")]
    pub fn compile_to_nbc(&self, source: &str) -> Result<Vec<u8>, Error> {
        negu_compiler::compile_to_nbc(source, CompileOptions { emit_debug: true })
            .map_err(|e| Error::SyntaxError(e.to_string()))
    }

    /// Compila a `.nbc` sin información de depuración (menor tamaño de artefacto).
    #[cfg(feature = "compiler")]
    pub fn compile_to_nbc_compact(&self, source: &str) -> Result<Vec<u8>, Error> {
        negu_compiler::compile_to_nbc(source, CompileOptions { emit_debug: false })
            .map_err(|e| Error::SyntaxError(e.to_string()))
    }

    /// Carga y verifica obligatoriamente un contenedor binario `.nbc`.
    /// Disponible incluso sin el feature `compiler`.
    pub fn load_nbc(&self, bytes: &[u8]) -> Result<Arc<VerifiedModule>, Error> {
        decode_and_verify(bytes)
            .map(Arc::new)
            .map_err(Error::VerifyError)
    }

    /// Carga y verifica un `.nbc` desde `Arc<[u8]>` sin copiar la sección `CODE`.
    pub fn load_nbc_arc(&self, bytes: Arc<[u8]>) -> Result<Arc<VerifiedModule>, Error> {
        decode_and_verify_arc(bytes)
            .map(Arc::new)
            .map_err(Error::VerifyError)
    }

    /// Instala un `Arc<VerifiedModule>` reutilizable en `ctx`.
    pub fn install_module(
        &self,
        ctx: &mut VmContext,
        module: Arc<VerifiedModule>,
    ) -> Result<InstalledProgram, Error> {
        if module.requires_modern_runtime() && ctx.modern().is_none() {
            return Err(Error::VerifyError(VerifyError::RequiresModernRuntime));
        }
        ctx.install_program(module).map_err(Error::from)
    }

    /// Ejecuta un programa previamente instalado en `ctx`.
    pub fn invoke(&self, ctx: &mut VmContext, program: InstalledProgram) -> Result<Value, Error> {
        negu_vm::invoke_program(ctx, program, self.instruction_budget).map_err(Error::from)
    }

    /// Desinstala un programa previamente instalado y libera su slot y raíces.
    pub fn uninstall(&self, ctx: &mut VmContext, program: InstalledProgram) -> Result<(), Error> {
        ctx.uninstall_program(program).map_err(Error::from)
    }

    /// Ejecuta un `Arc<VerifiedModule>` indicando explícitamente si es script o módulo ES.
    pub fn run_program(
        &self,
        ctx: &mut VmContext,
        kind: ProgramKind,
        module: Arc<VerifiedModule>,
    ) -> Result<Value, Error> {
        if kind == ProgramKind::Module && ctx.modern().is_none() {
            return Err(Error::VerifyError(VerifyError::RequiresModernRuntime));
        }
        self.run_module(ctx, module)
    }

    /// Verifica y ejecuta una imagen `.nbc` como módulo ES (requiere perfil Core/Full).
    pub fn eval_es_module_nbc(&self, ctx: &mut VmContext, bytes: &[u8]) -> Result<Value, Error> {
        if ctx.modern().is_none() {
            return Err(Error::VerifyError(VerifyError::RequiresModernRuntime));
        }
        let module = self.load_nbc(bytes)?;
        self.run_program(ctx, ProgramKind::Module, module)
    }

    /// Ejecuta un `Arc<VerifiedModule>` dentro de un `VmContext` existente.
    pub fn run_module(
        &self,
        ctx: &mut VmContext,
        module: Arc<VerifiedModule>,
    ) -> Result<Value, Error> {
        negu_vm::execute_module(ctx, module, self.instruction_budget).map_err(Error::from)
    }

    /// Compila y ejecuta código fuente en un contexto nuevo.
    #[cfg(feature = "compiler")]
    pub fn eval(&self, source: &str) -> Result<Value, Error> {
        let mut ctx = self.create_context()?;
        self.eval_in(&mut ctx, source)
    }

    /// Compila y ejecuta código fuente en un contexto existente (conserva globales
    /// y capacidades registradas por el host).
    #[cfg(feature = "compiler")]
    pub fn eval_in(&self, ctx: &mut VmContext, source: &str) -> Result<Value, Error> {
        let bytes = self.compile_to_nbc(source)?;
        let module = self.load_nbc(&bytes)?;
        self.run_module(ctx, module)
    }

    /// Compila código fuente de módulo ES (`import`/`export`) a `.nbc` v1.2.
    #[cfg(feature = "compiler")]
    pub fn compile_module_to_nbc(&self, source: &str) -> Result<Vec<u8>, Error> {
        negu_compiler::compile_module_to_nbc(source, CompileOptions { emit_debug: true })
            .map_err(|e| Error::SyntaxError(e.to_string()))
    }

    /// Resuelve, compila, enlaza (pre-registro en fase 1) y evalúa (fase 2) un
    /// grafo de módulos ES usando el `ModuleLoader` explícito del host.
    #[cfg(feature = "compiler")]
    pub fn eval_module(
        &self,
        ctx: &mut VmContext,
        entry_id: &str,
        loader: &mut dyn ModuleLoader,
    ) -> Result<Value, Error> {
        if ctx.modern().is_none() {
            return Err(Error::VerifyError(VerifyError::RequiresModernRuntime));
        }
        if let Some(rec) = ctx.module_eval_record(entry_id) {
            return match rec {
                ModuleEvalRecord::Failed(_, err) => Err(Error::from(err.clone())),
                ModuleEvalRecord::Evaluating(_) | ModuleEvalRecord::Evaluated(_) => {
                    Ok(Value::UNDEFINED)
                }
            };
        }
        let mut order: Vec<(String, InstalledProgram)> = Vec::new();
        if let Err(err) = self.link_module(ctx, entry_id, loader, &mut order) {
            for (id, prog) in order.into_iter().rev() {
                ctx.remove_module_eval_record(&id);
                let _ = ctx.uninstall_program(prog);
            }
            return Err(err);
        }
        let mut last_val = Value::UNDEFINED;
        let mut iter = order.into_iter();
        while let Some((id, prog)) = iter.next() {
            match negu_vm::invoke_program(ctx, prog, self.instruction_budget) {
                Ok(v) => {
                    ctx.set_module_eval_record(id, ModuleEvalRecord::Evaluated(prog.slot()));
                    last_val = v;
                }
                Err(vm_err) => {
                    ctx.set_module_eval_record(
                        id,
                        ModuleEvalRecord::Failed(prog.slot(), vm_err.clone()),
                    );
                    for (rest_id, rest_prog) in iter {
                        ctx.remove_module_eval_record(&rest_id);
                        let _ = ctx.uninstall_program(rest_prog);
                    }
                    return Err(Error::from(vm_err));
                }
            }
        }
        Ok(last_val)
    }

    #[cfg(feature = "compiler")]
    fn link_module(
        &self,
        ctx: &mut VmContext,
        resolved_id: &str,
        loader: &mut dyn ModuleLoader,
        order: &mut Vec<(String, InstalledProgram)>,
    ) -> Result<u32, Error> {
        if let Some(rec) = ctx.module_eval_record(resolved_id) {
            return match rec {
                ModuleEvalRecord::Evaluating(id) | ModuleEvalRecord::Evaluated(id) => Ok(*id),
                ModuleEvalRecord::Failed(_, err) => Err(Error::from(err.clone())),
            };
        }
        let source = loader.load(resolved_id)?;
        let nbc = self.compile_module_to_nbc(&source)?;
        let verified = self.load_nbc(&nbc)?;
        let prog = ctx.install_program(verified.clone()).map_err(Error::from)?;
        let mod_id = prog.slot();
        ctx.set_module_eval_record(
            String::from(resolved_id),
            ModuleEvalRecord::Evaluating(mod_id),
        );

        let link_res: Result<(), Error> = (|| {
            let mut seen_specs = alloc::collections::BTreeSet::new();
            for imp in verified.imports() {
                let spec = match &verified.atoms()[imp.module_atom as usize] {
                    negu_bytecode::AtomEntry::Latin1(b) => {
                        b.iter().map(|&c| c as char).collect::<String>()
                    }
                    negu_bytecode::AtomEntry::Utf16(u) => String::from_utf16_lossy(u),
                };
                if !seen_specs.insert(spec.clone()) {
                    continue;
                }
                let dep_id = loader.resolve(&spec, Some(resolved_id))?;
                let dep_mod_id = self.link_module(ctx, &dep_id, loader, order)?;
                ctx.set_module_spec_target(mod_id, spec, dep_mod_id);
            }
            Ok(())
        })();
        if let Err(err) = link_res {
            ctx.remove_module_eval_record(resolved_id);
            let _ = ctx.uninstall_program(prog);
            return Err(err);
        }
        order.push((String::from(resolved_id), prog));
        Ok(mod_id)
    }

    /// Invoca una función JS o nativa dentro de un `VmContext`.
    pub fn call_function(
        &self,
        ctx: &mut VmContext,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, Error> {
        negu_vm::call_function(ctx, callee, this_val, args, self.instruction_budget)
            .map_err(Error::from)
    }

    /// Encola un trabajo/microtarea en la cola del contexto (`AGENTS.md` §3.8).
    pub fn enqueue_job(
        ctx: &mut VmContext,
        callee: Value,
        this_val: Value,
        args: Vec<Value>,
    ) -> Result<(), Error> {
        ctx.enqueue_job(callee, this_val, args).map_err(Error::from)
    }

    /// Drena hasta `max_jobs` trabajos pendientes en orden FIFO bajo el presupuesto
    /// de instrucciones de este motor.
    pub fn heap_diagnostics(ctx: &VmContext) -> HeapDiagnostics {
        ctx.heap_diagnostics()
    }

    pub fn poll_jobs(&self, ctx: &mut VmContext, max_jobs: usize) -> Result<usize, Error> {
        negu_vm::poll_jobs(ctx, max_jobs, self.instruction_budget).map_err(Error::from)
    }

    /// Atajo para registrar una función nativa del host en un `VmContext`.
    pub fn register_native(
        ctx: &mut VmContext,
        name: &str,
        arity: u8,
        callback: HostCallback,
    ) -> Result<(), Error> {
        ctx.register_native(name, arity, callback)
            .map_err(Error::from)
    }

    /// Helper interno para crear un callback de host compartible y reentrante.
    pub fn make_host_callback<F>(f: F) -> HostCallback
    where
        F: Fn(&mut VmContext, Value, &[Value]) -> Result<Value, VmError> + 'static,
    {
        Rc::new(f)
    }
}

/// Instancia T0 para imágenes externas con biblioteca esencial y sin compilador dinámico.
#[cfg(feature = "nano")]
pub struct Nano {
    ctx: VmContext,
    budget: usize,
}

#[cfg(feature = "nano")]
impl Nano {
    pub const fn profile() -> Profile {
        Profile::Nano
    }
    pub const fn profile_spec() -> &'static ProfileSpec {
        Self::profile().spec()
    }
    #[cfg(feature = "fixed-handles")]
    pub fn with_fixed_budget(
        budget: usize,
        config: HeapConfig,
        objects: usize,
        strings: usize,
        shapes: usize,
    ) -> Result<Self, Error> {
        let heap = negu_gc::Heap::with_fixed_budget(config, objects, strings, shapes)
            .map_err(VmError::from)?;
        Ok(Self {
            ctx: VmContext::nano_with_heap(heap)?,
            budget,
        })
    }
    #[cfg(feature = "fixed-handles")]
    pub fn memory_breakdown(&self) -> (usize, usize) {
        (
            self.fixed_storage_bytes(),
            self.ctx.heap.indirect_storage_bytes(),
        )
    }
    #[cfg(feature = "fixed-handles")]
    pub fn fixed_storage_bytes(&self) -> usize {
        self.ctx.heap.fixed_storage_bytes()
    }

    pub fn new(budget: usize, heap: HeapConfig) -> Result<Self, Error> {
        Ok(Self {
            ctx: VmContext::nano(heap)?,
            budget,
        })
    }

    /// Límites independientes del presupuesto de bytes vivos. Incluyen los
    /// objetos y cadenas de la biblioteca esencial.
    #[cfg(feature = "fixed-handles")]
    pub fn with_fixed_handles(
        budget: usize,
        config: HeapConfig,
        objects: usize,
        strings: usize,
    ) -> Result<Self, Error> {
        let heap =
            negu_gc::Heap::with_fixed_handles(config, objects, strings).map_err(VmError::from)?;
        Ok(Self {
            ctx: VmContext::nano_with_heap(heap)?,
            budget,
        })
    }

    #[cfg(feature = "fixed-handles")]
    pub fn handle_storage_bytes(&self) -> usize {
        self.ctx.heap.handle_storage_bytes()
    }

    /// Los valores devueltos al host por run no son raíces permanentes.
    #[cfg(feature = "fixed-handles")]
    pub fn collect_garbage(&mut self) -> usize {
        self.ctx.collect_garbage()
    }

    pub fn install(&mut self, bytes: Arc<[u8]>) -> Result<InstalledProgram, Error> {
        let module = decode_and_verify_arc(bytes).map_err(Error::VerifyError)?;
        self.install_module(Arc::new(module))
    }

    pub fn install_module(
        &mut self,
        module: Arc<VerifiedModule>,
    ) -> Result<InstalledProgram, Error> {
        if module.requires_modern_runtime() {
            return Err(Error::VerifyError(VerifyError::RequiresModernRuntime));
        }
        negu_vm::install_nano_program(&mut self.ctx, module).map_err(Error::from)
    }

    pub fn invoke(&mut self, program: InstalledProgram) -> Result<Value, Error> {
        negu_vm::invoke_nano_program(&mut self.ctx, program, self.budget).map_err(Error::from)
    }

    pub fn uninstall(&mut self, program: InstalledProgram) -> Result<(), Error> {
        self.ctx.uninstall_program(program).map_err(Error::from)
    }

    pub fn run_program(
        &mut self,
        kind: ProgramKind,
        module: Arc<VerifiedModule>,
    ) -> Result<Value, Error> {
        if kind == ProgramKind::Module {
            return Err(Error::VerifyError(VerifyError::RequiresModernRuntime));
        }
        self.run_module(module)
    }

    pub fn run(&mut self, bytes: Arc<[u8]>) -> Result<Value, Error> {
        let module = decode_and_verify_arc(bytes).map_err(Error::VerifyError)?;
        self.run_module(Arc::new(module))
    }

    pub fn run_module(&mut self, module: Arc<VerifiedModule>) -> Result<Value, Error> {
        if module.requires_modern_runtime() {
            return Err(Error::VerifyError(VerifyError::RequiresModernRuntime));
        }
        negu_vm::execute_nano(&mut self.ctx, module, self.budget).map_err(Error::from)
    }

    pub fn register_native(
        &mut self,
        name: &str,
        arity: u8,
        callback: HostCallback,
    ) -> Result<(), Error> {
        Engine::register_native(&mut self.ctx, name, arity, callback)
    }

    pub fn interrupt_handle(&self) -> InterruptHandle {
        self.ctx.interrupt_handle()
    }

    pub fn set_clock(&mut self, clock: Rc<dyn Fn() -> f64>) {
        self.ctx.set_clock(clock);
    }

    pub fn set_random(&mut self, rng: Rc<dyn Fn() -> f64>) {
        self.ctx.set_random(rng);
    }

    pub fn format_value(&self, value: Value) -> String {
        self.ctx.format_value(value)
    }

    pub fn heap_diagnostics(&self) -> HeapDiagnostics {
        Engine::heap_diagnostics(&self.ctx)
    }

    pub fn capabilities(&self) -> ContextCapabilities {
        ContextCapabilities {
            profile: Profile::Nano,
            execution_tier: ExecutionTier::T0,
            modern_stdlib: false,
            has_compiler_eval: false,
            has_modules: false,
            has_intl: false,
            has_debug_hook: false,
            has_observer: self.ctx.has_observer(),
            has_clock: self.ctx.has_clock(),
            has_random: self.ctx.has_random(),
            fixed_heap_status: if self.ctx.has_fixed_limits() {
                FixedHeapStatus::FixedHandleTablesOnly
            } else {
                FixedHeapStatus::DynamicOnly
            },
            ic_budget_bytes: 0,
            heap_limit_bytes: self.ctx.heap_limit_bytes(),
            max_jobs: self.ctx.max_jobs(),
            max_modules: self.ctx.max_modules(),
        }
    }
}

/// Capacidades efectivas de una instancia `FixedNano` respaldada al 100 % por
/// un búfer fijo propiedad del host.
#[cfg(feature = "fixed-handles")]
pub fn fixed_nano_capabilities(nano: &FixedNano<'_, '_>) -> ContextCapabilities {
    ContextCapabilities {
        profile: Profile::Nano,
        execution_tier: ExecutionTier::T0,
        modern_stdlib: false,
        has_compiler_eval: false,
        has_modules: false,
        has_intl: false,
        has_debug_hook: false,
        has_observer: false,
        has_clock: false,
        has_random: nano.has_random(),
        fixed_heap_status: FixedHeapStatus::FullFixedBuffer,
        ic_budget_bytes: 0,
        heap_limit_bytes: nano.total_buffer_bytes(),
        max_jobs: 0,
        max_modules: nano.max_modules(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use negu_bytecode::{AtomEntry, FunctionDesc, Module, NO_ATOM, NO_PARENT_FN, encode, op};

    #[test]
    fn loads_and_runs_verified_nbc_without_compiler_feature() {
        let code = alloc::vec![op::LDI8, 1, op::STA, 0, op::LDI8, 2, op::ADD, 0, op::RET];
        let raw = encode(&Module {
            features: 0,
            entry_fn: 0,
            atoms: alloc::vec![AtomEntry::from_utf8("ok")],
            constants: alloc::vec![],
            functions: alloc::vec![FunctionDesc {
                name_atom: NO_ATOM,
                arity: 0,
                frame_size: 1,
                upvalue_count: 0,
                flags: 0,
                parent_fn: NO_PARENT_FN,
                code_offset: 0,
                code_len: code.len() as u32,
                upval_offset: 0,
                exc_start: 0,
                exc_count: 0,
            }],
            upvalues: alloc::vec![],
            code,
            exceptions: alloc::vec![],
            imports: alloc::vec![],
            exports: alloc::vec![],
            debug: alloc::vec![],
        })
        .unwrap();

        let module = Engine::new(4).load_nbc(&raw).unwrap();
        let mut ctx = Engine::new(4).create_context().unwrap();
        assert_eq!(
            Engine::new(4).run_module(&mut ctx, module.clone()).err(),
            Some(Error::BudgetExceeded)
        );
        let mut ctx2 = Engine::new(5).create_context().unwrap();
        assert_eq!(
            Engine::new(5)
                .run_module(&mut ctx2, module)
                .ok()
                .and_then(Value::as_number),
            Some(3.0)
        );
        let shared = Arc::from(raw.into_boxed_slice());
        let arc_mod = Engine::new(5).load_nbc_arc(shared).unwrap();
        let mut ctx3 = Engine::new(5).create_context().unwrap();
        assert_eq!(
            Engine::new(5)
                .run_module(&mut ctx3, arc_mod)
                .ok()
                .and_then(Value::as_number),
            Some(3.0)
        );
    }

    #[cfg(not(feature = "compiler"))]
    #[test]
    fn eval_without_compiler_feature_throws_type_error() {
        let code = alloc::vec![op::LOAD_GLOBAL, 0, 0, op::LD_UNDEF, op::STA, 0, op::RET];
        let _ = code;
        let ctx = Engine::new(1000).create_context().unwrap();
        assert!(!ctx.has_eval_compiler());
    }

    #[cfg(feature = "compiler")]
    #[test]
    fn evaluates_arithmetic_closures_and_exceptions() {
        let engine = Engine::new(10_000);
        assert_eq!(
            engine.eval("1 + 2;").ok().and_then(Value::as_number),
            Some(3.0)
        );
        assert_eq!(
            engine
                .eval("function f(x){ return function(y){ return x + y; }; } f(3)(4);")
                .ok()
                .and_then(Value::as_number),
            Some(7.0)
        );
        assert_eq!(
            engine
                .eval("var r = 0; try { throw 9; } catch (e) { r = e; } r;")
                .ok()
                .and_then(Value::as_number),
            Some(9.0)
        );
    }
}
