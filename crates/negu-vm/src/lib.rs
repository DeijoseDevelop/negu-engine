//! Máquina virtual T0 de acumulador (`ADR-0007`, `ADR-0011`, `ADR-0013`).
//! Ejecuta exclusivamente `&VerifiedModule` (`AGENTS.md` §9) con `CallFrame`s,
//! closures sobre `UpvalueCell`, excepciones `try`/`catch`/`finally`, builtins
//! capa 1 y capacidades explícitas del host.
//! Núcleo `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.
#![no_std]

extern crate alloc;

#[cfg(feature = "aot-hooks")]
pub mod aot;
mod async_mod;
pub mod context;
pub mod embed;
#[cfg(feature = "fixed-handles")]
pub mod fixed;
pub mod frame;
pub mod host;
pub mod ops;
#[cfg(feature = "debug")]
mod source_map;
mod stdlib1;
mod stdlib2;
pub mod tier1;

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;

use negu_builtins::{BuiltinError, native};
use negu_bytecode::{Constant, HandlerKind, VerifiedModule, fn_flags, op};
use negu_gc::{ArrayStorage, FunctionTarget, HeapStats, NativeFnId, ObjectKind, RootScope};
use negu_runtime::{
    AtomId, JsErrorKind, JsString, ObjectHandle, Value, atom::well_known, ops as num_ops,
};

#[cfg(feature = "aot-hooks")]
pub use aot::{AotCallOutcome, AotDispatcher, AotRootTracer};
pub use context::{
    EvalCompiler, HostCallback, InstalledProgram, InterruptHandle, Job, LoadedModule,
    MemoryProfile, ModuleEvalRecord, Observer, ResolvedAllocSite, ResolvedLocation,
    TOOL_REQ_DETACH_DEBUG, TOOL_REQ_DETACH_OBSERVER, TOOL_REQ_DISABLE_ALLOC_PROF, TOOL_REQ_PAUSE,
    ToolControlHandle, VmContext, VmError,
};
#[cfg(feature = "fixed-handles")]
pub use fixed::{
    FixedCallView, FixedError, FixedHostHandler, FixedInterruptFlag, FixedMemoryReport, FixedNano,
    FixedNanoConfig, FixedProgram,
};
use frame::{
    CallFrame, FRAME_HAS_CONSTRUCT_OBJ, FRAME_HAS_EXTRA, FRAME_IS_DERIVED_CTOR,
    FRAME_SUPER_PENDING, FrameExtra, IterState, PendingCompletion, VmRoots,
};
pub use tier1::{DEFAULT_IC_BUDGET_BYTES, ExecutionTier, Tier1Stats};

#[inline]
fn fast_to_bool(v: Value) -> Option<bool> {
    if let Some(b) = v.as_bool() {
        Some(b)
    } else if let Some(i) = v.as_int32() {
        Some(i != 0)
    } else if v.is_null() || v.is_undefined() {
        Some(false)
    } else if v.is_object() {
        Some(true)
    } else {
        None
    }
}
#[inline]
fn read_u8_opt(code: &[u8], pc: &mut usize) -> Option<u8> {
    let b = *code.get(*pc)?;
    *pc += 1;
    Some(b)
}

#[inline]
fn read_u16_opt(code: &[u8], pc: &mut usize) -> Option<u16> {
    let end = (*pc).checked_add(2)?;
    let s = code.get(*pc..end)?;
    *pc = end;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn read_u32_opt(code: &[u8], pc: &mut usize) -> Option<u32> {
    let end = (*pc).checked_add(4)?;
    let s = code.get(*pc..end)?;
    *pc = end;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[cold]
#[inline(never)]
fn invalid_bytecode_err() -> VmError {
    VmError::InvalidBytecode
}

#[cold]
#[inline(never)]
fn type_err() -> VmError {
    VmError::TypeError
}

#[inline]
fn read_u8(code: &[u8], pc: &mut usize) -> Result<u8, VmError> {
    read_u8_opt(code, pc).ok_or_else(invalid_bytecode_err)
}

#[inline]
fn read_u16_w(code: &[u8], pc: &mut usize, wide: bool) -> Result<u16, VmError> {
    if wide {
        let s = code.get(*pc..*pc + 2).ok_or(VmError::InvalidBytecode)?;
        *pc += 2;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    } else {
        Ok(read_u8(code, pc)? as u16)
    }
}

#[inline]
fn read_u32_w(code: &[u8], pc: &mut usize, wide: bool) -> Result<u32, VmError> {
    if wide {
        let s = code.get(*pc..*pc + 4).ok_or(VmError::InvalidBytecode)?;
        *pc += 4;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    } else {
        let s = code.get(*pc..*pc + 2).ok_or(VmError::InvalidBytecode)?;
        *pc += 2;
        Ok(u16::from_le_bytes([s[0], s[1]]) as u32)
    }
}

#[inline]
fn read_u32(code: &[u8], pc: &mut usize) -> Result<u32, VmError> {
    let s = code.get(*pc..*pc + 4).ok_or(VmError::InvalidBytecode)?;
    *pc += 4;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Ejecuta un `VerifiedModule` en un `VmContext` con presupuesto de instrucciones.
pub fn execute_module(
    ctx: &mut VmContext,
    module: Arc<VerifiedModule>,
    budget: usize,
) -> Result<Value, VmError> {
    execute_module_inner::<false>(ctx, module, None, budget)
}

/// Ejecuta un módulo ES bajo una clave canónica para `import`/`export`.
pub fn execute_named_module(
    ctx: &mut VmContext,
    key: alloc::string::String,
    module: Arc<VerifiedModule>,
    budget: usize,
) -> Result<Value, VmError> {
    execute_module_inner::<false>(ctx, module, Some(key), budget)
}

/// Entrada T0 especializada. El host puede enlazar también Core en el mismo proceso.
#[cfg(feature = "nano")]
pub fn execute_nano(
    ctx: &mut VmContext,
    module: Arc<VerifiedModule>,
    budget: usize,
) -> Result<Value, VmError> {
    if ctx.intrinsics.modern().is_ok() || ctx.tier1.is_enabled() {
        return Err(VmError::TypeError);
    }
    execute_module_inner::<true>(ctx, module, None, budget)
}

fn execute_module_inner<const NANO: bool>(
    ctx: &mut VmContext,
    module: Arc<VerifiedModule>,
    cache_key: Option<alloc::string::String>,
    budget: usize,
) -> Result<Value, VmError> {
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }

    let mod_id = ctx.load_module_for::<NANO>(module)?;
    if let Some(key) = cache_key {
        ctx.cache_module(key, mod_id);
    }
    run_loaded::<NANO>(ctx, mod_id, budget)
}
#[cfg(feature = "debug")]
pub fn execute_loaded(ctx: &mut VmContext, mod_id: u32, budget: usize) -> Result<Value, VmError> {
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    run_loaded::<false>(ctx, mod_id, budget)
}
/// Ejecuta un `InstalledProgram` previamente instalado en `ctx`.
pub fn invoke_program(
    ctx: &mut VmContext,
    program: InstalledProgram,
    budget: usize,
) -> Result<Value, VmError> {
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    let mod_id = ctx.validate_program(program)?;
    run_loaded::<false>(ctx, mod_id, budget)
}

/// Instala un `VerifiedModule` en un `VmContext` Nano (T0) y devuelve su handle.
#[cfg(feature = "nano")]
pub fn install_nano_program(
    ctx: &mut VmContext,
    module: Arc<VerifiedModule>,
) -> Result<InstalledProgram, VmError> {
    if ctx.intrinsics.modern().is_ok() || ctx.tier1.is_enabled() {
        return Err(VmError::TypeError);
    }
    ctx.install_program_for::<true>(module)
}

/// Ejecuta un `InstalledProgram` previamente instalado en un `VmContext` Nano (T0).
#[cfg(feature = "nano")]
pub fn invoke_nano_program(
    ctx: &mut VmContext,
    program: InstalledProgram,
    budget: usize,
) -> Result<Value, VmError> {
    if ctx.intrinsics.modern().is_ok() || ctx.tier1.is_enabled() {
        return Err(VmError::TypeError);
    }
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    let mod_id = ctx.validate_program(program)?;
    run_loaded::<true>(ctx, mod_id, budget)
}

fn entry_runner<const NANO: bool>(
    ctx: &mut VmContext,
    mod_id: u32,
    budget: usize,
) -> Result<Runner<'_, NANO>, VmError> {
    if !ctx.is_module_active(mod_id) {
        return Err(VmError::InvalidProgram);
    }
    let effective_budget = ctx.active_budget.map_or(budget, |b| b.min(budget));
    let entry_fn = ctx
        .modules
        .get(mod_id as usize)
        .ok_or(VmError::InvalidBytecode)?
        .module
        .entry_fn();
    let frame_size =
        ctx.modules[mod_id as usize].module.functions()[entry_fn as usize].frame_size as usize;
    let this_val = Value::from_object(ctx.intrinsics.global_obj);
    let mut regs = core::mem::take(&mut ctx.reg_pool);
    regs.clear();
    regs.resize(frame_size, Value::UNDEFINED);
    let mut frames = core::mem::take(&mut ctx.frame_pool);
    frames.clear();
    frames.push(CallFrame {
        module_id: mod_id,
        fn_idx: entry_fn,
        pc: 0,
        reg_base: 0,
        frame_size: frame_size as u32,
        closure: None,
        this_val,
        flags: 0,
    });
    Ok(Runner::<NANO> {
        ctx,
        budget: effective_budget,
        reg_top: regs.len(),
        regs,
        frames,
        frame_extras: Vec::new(),
        iter_stack: Vec::new(),
        acc: Value::UNDEFINED,
        temp: Value::UNDEFINED,
        last_thrown: None,
        skip_root_handlers: false,
        active_joins: Vec::new(),
        native_new_target: Value::UNDEFINED,
        sample_ctr: 0,
    })
}
fn run_loaded<const NANO: bool>(
    ctx: &mut VmContext,
    mod_id: u32,
    budget: usize,
) -> Result<Value, VmError> {
    if let Some(m) = ctx.modern.as_mut() {
        m.last_thrown = None;
    }
    let mut runner = entry_runner::<NANO>(ctx, mod_id, budget)?;
    let result = runner.run_until_depth(0);
    let remaining = runner.budget;
    if runner.ctx.active_budget.is_some() {
        runner.ctx.active_budget = Some(remaining);
    }
    runner.ctx.last_budget_left = remaining;
    let Runner {
        ctx,
        mut regs,
        reg_top,
        frames,
        last_thrown,
        ..
    } = runner;
    regs.truncate(reg_top);
    if matches!(result, Err(VmError::UncaughtException { .. }))
        && let Some(m) = ctx.modern.as_mut()
    {
        m.last_thrown = last_thrown;
    }
    ctx.return_exec_pools(regs, frames);
    result
}

/// Invoca un valor callable JS o nativo desde el host respetando presupuesto,
/// profundidad de pila e interrupciones asíncronas.
pub fn call_function(
    ctx: &mut VmContext,
    callee: Value,
    this_val: Value,
    args: &[Value],
    budget: usize,
) -> Result<Value, VmError> {
    call_with_runner(ctx, callee, this_val, args, budget, |runner| {
        runner.invoke_callback(callee, this_val, args)
    })
}

#[inline]
fn call_with_runner(
    ctx: &mut VmContext,
    callee: Value,
    this_val: Value,
    args: &[Value],
    budget: usize,
    invoke: impl FnOnce(&mut Runner<'_>) -> Result<Value, VmError>,
) -> Result<Value, VmError> {
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    ctx.validate_value(callee)?;
    ctx.validate_value(this_val)?;
    for &arg in args {
        ctx.validate_value(arg)?;
    }
    let effective_budget = ctx.active_budget.map_or(budget, |b| b.min(budget));
    if let Some(m) = ctx.modern.as_mut() {
        m.last_thrown = None;
    }
    let mut regs = core::mem::take(&mut ctx.reg_pool);
    regs.clear();
    let mut frames = core::mem::take(&mut ctx.frame_pool);
    frames.clear();
    let mut runner = Runner::<false> {
        ctx,
        budget: effective_budget,
        regs,
        reg_top: 0,
        frames,
        frame_extras: Vec::new(),
        iter_stack: Vec::new(),
        acc: Value::UNDEFINED,
        temp: Value::UNDEFINED,
        last_thrown: None,
        skip_root_handlers: false,
        active_joins: Vec::new(),
        native_new_target: Value::UNDEFINED,
        sample_ctr: 0,
    };
    let result = invoke(&mut runner);
    let remaining = runner.budget;
    if runner.ctx.active_budget.is_some() {
        runner.ctx.active_budget = Some(remaining);
    }
    runner.ctx.last_budget_left = remaining;
    let Runner {
        ctx,
        mut regs,
        reg_top,
        frames,
        last_thrown,
        ..
    } = runner;
    regs.truncate(reg_top);
    if matches!(result, Err(VmError::UncaughtException { .. }))
        && let Some(m) = ctx.modern.as_mut()
    {
        m.last_thrown = last_thrown;
    }
    ctx.return_exec_pools(regs, frames);
    result
}

/// Drena hasta `max_jobs` trabajos encolados en orden FIFO bajo el presupuesto dado.
/// El host controla explícitamente cuándo ejecutar este ciclo (`AGENTS.md` §3.8).
pub fn poll_jobs(ctx: &mut VmContext, max_jobs: usize, budget: usize) -> Result<usize, VmError> {
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    let mut remaining_budget = ctx.active_budget.map_or(budget, |b| b.min(budget));
    let mut executed = 0usize;
    let _ = ctx.drain_finalizers_to_jobs();
    while executed < max_jobs {
        if ctx.interrupt.is_interrupted() {
            return Err(VmError::Interrupted);
        }
        let _ = ctx.drain_finalizers_to_jobs();
        let Some(job) = ctx.jobs.pop_front() else {
            break;
        };
        let scope = ctx.roots.open_scope();
        ctx.roots.push(job.callee);
        ctx.roots.push(job.this_val);
        for &arg in &job.args {
            ctx.roots.push(arg);
        }
        let res = call_function(ctx, job.callee, job.this_val, &job.args, remaining_budget);
        ctx.roots.close_scope(scope);
        remaining_budget = ctx.last_budget_left;
        res?;
        executed += 1;
    }
    if ctx.active_budget.is_some() {
        ctx.active_budget = Some(remaining_budget);
    }
    if executed > 0 {
        ctx.last_budget_left = remaining_budget;
    }
    Ok(executed)
}

/// Información de depuración/auditoría rápida.
pub fn heap_stats(ctx: &VmContext) -> HeapStats {
    ctx.heap_stats()
}

struct Runner<'a, const NANO: bool = false> {
    ctx: &'a mut VmContext,
    budget: usize,
    regs: Vec<Value>,
    reg_top: usize,
    frames: Vec<CallFrame>,
    frame_extras: Vec<(usize, FrameExtra)>,
    iter_stack: Vec<IterState>,
    acc: Value,
    temp: Value,
    last_thrown: Option<Value>,
    skip_root_handlers: bool,
    active_joins: Vec<ObjectHandle>,
    native_new_target: Value,
    sample_ctr: u64,
}

/// Restaura presupuesto, profundidad de llamada y raíces del marco externo incluso
/// si un callback del host falla o hace unwind.
struct HostCallGuard<'r> {
    ctx: &'r mut VmContext,
    scope: RootScope,
    prev_depth: usize,
    prev_native_depth: usize,
    prev_budget: Option<usize>,
    budget_out: &'r mut usize,
}

impl Drop for HostCallGuard<'_> {
    fn drop(&mut self) {
        if let Some(remaining) = self.ctx.active_budget {
            *self.budget_out = remaining;
        }
        self.ctx.active_call_depth = self.prev_depth;
        self.ctx.active_native_depth = self.prev_native_depth;
        self.ctx.active_budget = self.prev_budget;
        self.ctx.roots.close_scope(self.scope);
    }
}

macro_rules! vm_roots {
    ($s:expr) => {
        VmRoots {
            intrinsics: &$s.ctx.intrinsics,
            extra: &$s.ctx.roots,
            jobs: &$s.ctx.jobs,
            modules: &$s.ctx.modules,
            module_generations: &$s.ctx.module_generations,
            modern: $s.ctx.modern.as_deref(),
            persistent_refs: &$s.ctx.persistent_refs,
            #[cfg(feature = "aot-hooks")]
            aot_roots: $s.ctx.aot_root_tracer.as_deref(),
            regs: &$s.regs[..$s.reg_top],
            frames: &$s.frames,
            frame_extras: &$s.frame_extras,
            acc: $s.acc,
            temp: $s.temp,
            last_thrown: $s.last_thrown,
            active_joins: &$s.active_joins,
            iter_stack: &$s.iter_stack,
        }
    };
    ($s:expr, all_regs) => {
        VmRoots {
            intrinsics: &$s.ctx.intrinsics,
            extra: &$s.ctx.roots,
            jobs: &$s.ctx.jobs,
            modules: &$s.ctx.modules,
            module_generations: &$s.ctx.module_generations,
            modern: $s.ctx.modern.as_deref(),
            persistent_refs: &$s.ctx.persistent_refs,
            #[cfg(feature = "aot-hooks")]
            aot_roots: $s.ctx.aot_root_tracer.as_deref(),
            regs: &$s.regs,
            frames: &$s.frames,
            frame_extras: &$s.frame_extras,
            acc: $s.acc,
            temp: $s.temp,
            last_thrown: $s.last_thrown,
            active_joins: &$s.active_joins,
            iter_stack: &$s.iter_stack,
        }
    };
}

#[cfg(feature = "debug")]
pub mod debug;
#[cfg(feature = "debug")]
pub mod deopt;
mod sequence;
fn map_builtin_err(err: BuiltinError) -> VmError {
    match err {
        BuiltinError::Gc(g) => VmError::from(g),
        BuiltinError::BudgetExceeded => VmError::BudgetExceeded,
        BuiltinError::Throw(_, _) => VmError::TypeError,
    }
}

impl<'a, const NANO: bool> Runner<'a, NANO> {
    #[inline]
    fn check_interrupt(&self) -> Result<(), VmError> {
        if self.ctx.interrupt.is_interrupted() {
            Err(VmError::Interrupted)
        } else {
            Ok(())
        }
    }

    fn root_runner_state(&mut self, this_val: Value, args: &[Value]) -> RootScope {
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(self.acc);
        self.ctx.roots.push(self.temp);
        if let Some(v) = self.last_thrown {
            self.ctx.roots.push(v);
        }
        for &h in &self.active_joins {
            self.ctx.roots.push(Value::from_object(h));
        }
        self.ctx.roots.push(this_val);
        for &arg in args {
            self.ctx.roots.push(arg);
        }
        for &reg in &self.regs[..self.reg_top] {
            self.ctx.roots.push(reg);
        }
        for frame in &self.frames {
            if let Some(c) = frame.closure {
                self.ctx.roots.push(Value::from_object(c));
            }
            self.ctx.roots.push(frame.this_val);
        }
        for (_, extra) in &self.frame_extras {
            if let Some(co) = extra.construct_obj {
                self.ctx.roots.push(Value::from_object(co));
            }
            self.ctx.roots.push(extra.new_target);
            if let Some(go) = extra.generator_obj {
                self.ctx.roots.push(Value::from_object(go));
            }
            if let Some(PendingCompletion::Throw(v) | PendingCompletion::Return(v)) = extra.pending
            {
                self.ctx.roots.push(v);
            }
            if let Some(args) = &extra.args {
                for &a in args {
                    self.ctx.roots.push(a);
                }
            }
        }
        for it in &self.iter_stack {
            match it {
                IterState::Keys { keys, .. } => {
                    for &k in keys {
                        self.ctx.roots.push(k);
                    }
                }
                IterState::Values { items, .. } => {
                    for &v in items {
                        self.ctx.roots.push(v);
                    }
                }
                IterState::Array { obj, .. } => self.ctx.roots.push(Value::from_object(*obj)),
                IterState::String { str_h, .. } => self.ctx.roots.push(Value::from_string(*str_h)),
                IterState::Custom {
                    iter_obj, next_fn, ..
                } => {
                    self.ctx.roots.push(Value::from_object(*iter_obj));
                    self.ctx.roots.push(*next_fn);
                }
            }
        }
        scope
    }

    pub(crate) fn join_array(&mut self, arr: ObjectHandle, sep: &str) -> Result<String, VmError> {
        if self.active_joins.contains(&arr) {
            return Ok(String::new());
        }
        if self.active_joins.len() >= self.ctx.max_native_depth {
            return Err(VmError::StackOverflow);
        }
        self.active_joins.push(arr);
        let res = (|| {
            let len = self.sequence_length(arr, self.frames.len())?;
            let limit = self.ctx.heap.config().heap_limit_bytes;
            let mut out = String::new();
            for i in 0..len {
                if self.budget == 0 {
                    return Err(VmError::BudgetExceeded);
                }
                self.budget -= 1;
                if (i & 0xFF) == 0 {
                    self.check_interrupt()?;
                }
                if i > 0 {
                    if self
                        .ctx
                        .heap
                        .allocated_bytes()
                        .saturating_add(out.len())
                        .saturating_add(sep.len())
                        > limit
                    {
                        self.ctx.heap.collect(&vm_roots!(self));
                        if self
                            .ctx
                            .heap
                            .allocated_bytes()
                            .saturating_add(out.len())
                            .saturating_add(sep.len())
                            > limit
                        {
                            return Err(VmError::OutOfMemory);
                        }
                    }
                    out.push_str(sep);
                }
                let v = self.sequence_get(arr, i, self.frames.len())?;
                if !v.is_undefined() && !v.is_null() && !v.is_hole() {
                    let part = if let Some(sub) = v.as_object()
                        && matches!(
                            self.ctx.heap.get_object(sub)?.kind,
                            ObjectKind::Array(_) | ObjectKind::TypedArray(_)
                        ) {
                        self.join_array(sub, ",")?
                    } else {
                        ops::to_string_lossy(&self.ctx.heap, v)
                    };
                    if self
                        .ctx
                        .heap
                        .allocated_bytes()
                        .saturating_add(out.len())
                        .saturating_add(part.len())
                        > limit
                    {
                        self.ctx.heap.collect(&vm_roots!(self));
                        if self
                            .ctx
                            .heap
                            .allocated_bytes()
                            .saturating_add(out.len())
                            .saturating_add(part.len())
                            > limit
                        {
                            return Err(VmError::OutOfMemory);
                        }
                    }
                    out.push_str(&part);
                }
            }
            Ok(out)
        })();
        self.active_joins.pop();
        res
    }

    #[inline]
    fn is_strict_fn(&self, mod_id: u32, fn_idx: u32) -> bool {
        self.ctx
            .modules
            .get(mod_id as usize)
            .and_then(|m| m.module.functions().get(fn_idx as usize))
            .is_some_and(|f| (f.flags & fn_flags::STRICT) != 0)
    }

    #[inline]
    fn is_strict_top(&self) -> bool {
        self.frames
            .last()
            .is_some_and(|f| self.is_strict_fn(f.module_id, f.fn_idx))
    }

    fn throw_new_error(
        &mut self,
        kind: JsErrorKind,
        message: &str,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let proto = match kind {
            JsErrorKind::Error => self.ctx.intrinsics.error_proto,
            JsErrorKind::TypeError => self.ctx.intrinsics.type_error_proto,
            JsErrorKind::RangeError => self.ctx.intrinsics.range_error_proto,
            JsErrorKind::SyntaxError => self.ctx.intrinsics.syntax_error_proto,
            JsErrorKind::ReferenceError => self.ctx.intrinsics.reference_error_proto,
            JsErrorKind::EvalError => self
                .ctx
                .intrinsics
                .modern()
                .map(|m| m.eval_error_proto)
                .unwrap_or(self.ctx.intrinsics.error_proto),
            JsErrorKind::URIError => self
                .ctx
                .intrinsics
                .modern()
                .map(|m| m.uri_error_proto)
                .unwrap_or(self.ctx.intrinsics.error_proto),
        };
        let scope = self.ctx.roots.open_scope();
        let err_res = (|| -> Result<Value, VmError> {
            let msg_h = self.ctx.heap.alloc_str(message, &vm_roots!(self))?;
            self.ctx.roots.push(Value::from_string(msg_h));
            let err_h = self
                .ctx
                .heap
                .alloc_error(Some(proto), kind, msg_h, &vm_roots!(self))?;
            self.ctx.roots.push(Value::from_object(err_h));
            let a_msg = self.ctx.atoms.intern_str("message");
            let a_name = self.ctx.atoms.intern_str("name");
            let a_stack = self.ctx.atoms.intern_str("stack");
            let name_h = self.ctx.heap.alloc_str(kind.as_str(), &vm_roots!(self))?;
            self.ctx.roots.push(Value::from_string(name_h));
            let stack_text = self.format_error_stack(kind.as_str(), message);
            let stack_h = self.ctx.heap.alloc_str(&stack_text, &vm_roots!(self))?;
            self.ctx.roots.push(Value::from_string(stack_h));
            self.ctx.heap.set_property_attrs(
                err_h,
                a_msg,
                Value::from_string(msg_h),
                negu_runtime::PropertyAttrs::NON_ENUM,
                &vm_roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                err_h,
                a_name,
                Value::from_string(name_h),
                negu_runtime::PropertyAttrs::NON_ENUM,
                &vm_roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                err_h,
                a_stack,
                Value::from_string(stack_h),
                negu_runtime::PropertyAttrs::NON_ENUM,
                &vm_roots!(self),
            )?;
            Ok(Value::from_object(err_h))
        })();
        self.ctx.roots.close_scope(scope);
        let err_val = err_res?;
        self.unwind(err_val, stop_depth)
    }

    fn format_error_stack(&self, name: &str, message: &str) -> String {
        let header = if message.is_empty() {
            String::from(name)
        } else {
            alloc::format!("{name}: {message}")
        };
        let trace = self.build_stack_trace();
        if trace.is_empty() {
            header
        } else {
            alloc::format!("{header}\n{trace}")
        }
    }

    fn build_stack_trace(&self) -> String {
        let mut out = String::new();
        for f in self.frames.iter().rev() {
            let loaded = &self.ctx.modules[f.module_id as usize];
            let fd = &loaded.module.functions()[f.fn_idx as usize];
            let fn_name = if fd.name_atom == negu_bytecode::NO_ATOM {
                String::from("<script>")
            } else {
                let a = loaded.atom_map[fd.name_atom as usize];
                self.ctx.atoms.get_utf8_lossy(a).unwrap_or_default()
            };
            if let Some((line, col)) = loaded.module.lookup_location(f.fn_idx, f.pc as u32) {
                let _ = writeln!(out, "  at {fn_name} (:{line}:{col})");
            } else {
                let _ = writeln!(out, "  at {fn_name} (fn#{}:pc{})", f.fn_idx, f.pc);
            }
        }
        out
    }

    // IteratorClose reanuda un generador con una terminación de retorno.
    // Solo los bloques finally interceptan el retorno, nunca los catch.
    fn enter_return_finally(&mut self, top: usize, value: Value) -> bool {
        let f = &self.frames[top];
        let module = &self.ctx.modules[f.module_id as usize].module;
        let fd = &module.functions()[f.fn_idx as usize];
        let pc = f.pc.saturating_sub(1) as u32;
        let handlers =
            &module.exceptions()[fd.exc_start as usize..(fd.exc_start + fd.exc_count) as usize];
        let Some(h) = handlers.iter().find(|h| {
            matches!(h.kind, HandlerKind::Finally) && h.try_start <= pc && pc < h.try_end
        }) else {
            return false;
        };
        self.frames[top].pc = h.handler_pc as usize;
        self.frame_extra_mut(top).pending = Some(PendingCompletion::Return(value));
        true
    }

    fn unwind(&mut self, exc_val: Value, stop_depth: usize) -> Result<bool, VmError> {
        while self.frames.len() > stop_depth {
            let top = self.frames.len() - 1;
            let frame = &self.frames[top];
            let mod_id = frame.module_id;
            let fn_idx = frame.fn_idx;
            let cur_pc = frame.pc.saturating_sub(1) as u32;
            let reg_base = frame.reg_base;

            let found = if self.skip_root_handlers && self.frames.len() == 1 {
                None
            } else {
                let module = &self.ctx.modules[mod_id as usize].module;
                let fd = &module.functions()[fn_idx as usize];
                let handlers = &module.exceptions()
                    [fd.exc_start as usize..(fd.exc_start + fd.exc_count) as usize];
                handlers
                    .iter()
                    .find(|h| cur_pc >= h.try_start && cur_pc < h.try_end)
                    .copied()
            };

            if let Some(h) = found {
                let frame = &mut self.frames[top];
                frame.pc = h.handler_pc as usize;
                match h.kind {
                    HandlerKind::Catch => {
                        self.regs[reg_base + h.catch_reg as usize] = exc_val;
                    }
                    HandlerKind::Finally => {
                        self.frame_extra_mut(top).pending = Some(PendingCompletion::Throw(exc_val));
                    }
                }
                return Ok(true);
            }

            if self.frames.len() == stop_depth + 1 {
                break;
            }
            let popped = self.frames.pop().ok_or(VmError::InvalidBytecode)?;
            if (popped.flags & FRAME_HAS_EXTRA) != 0 {
                self.pop_frame_extra(self.frames.len());
            }
            self.reg_top = popped.reg_base;
        }

        let (name, message) = if let Some(oh) = exc_val.as_object() {
            if let Ok(ObjectKind::Error(e)) = self.ctx.heap.get_object(oh).map(|o| &o.kind) {
                let m = self
                    .ctx
                    .heap
                    .get_string(e.message)
                    .map(|s| s.to_utf8_lossy())
                    .unwrap_or_default();
                (e.kind.as_str().to_string(), m)
            } else {
                let name_v = self
                    .ctx
                    .heap
                    .get_property(oh, well_known::NAME)
                    .unwrap_or(Value::UNDEFINED);
                let msg_v = self
                    .ctx
                    .heap
                    .get_property(oh, well_known::MESSAGE)
                    .unwrap_or(Value::UNDEFINED);
                let n = if name_v.is_undefined() || name_v.is_null() {
                    String::from("Error")
                } else {
                    ops::to_string_lossy(&self.ctx.heap, name_v)
                };
                let m = if msg_v.is_undefined() {
                    ops::to_string_lossy(&self.ctx.heap, exc_val)
                } else {
                    ops::to_string_lossy(&self.ctx.heap, msg_v)
                };
                (n, m)
            }
        } else {
            (
                String::from("Error"),
                ops::to_string_lossy(&self.ctx.heap, exc_val),
            )
        };
        let stack = self.build_stack_trace();
        self.last_thrown = Some(exc_val);
        Err(VmError::UncaughtException {
            name,
            message,
            stack,
        })
    }

    #[inline]
    fn take_last_thrown(&mut self) -> Option<Value> {
        self.last_thrown
            .take()
            .or_else(|| self.ctx.modern.as_mut().and_then(|m| m.last_thrown.take()))
    }

    fn handle_callback_err(
        &mut self,
        res: Result<Value, VmError>,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        match res {
            Ok(v) => Ok(v),
            Err(VmError::UncaughtException { name, message, .. }) => {
                if let Some(exc) = self.take_last_thrown() {
                    self.unwind(exc, stop_depth)?;
                } else {
                    let kind = match name.as_str() {
                        "TypeError" => JsErrorKind::TypeError,
                        "RangeError" => JsErrorKind::RangeError,
                        "SyntaxError" => JsErrorKind::SyntaxError,
                        "ReferenceError" => JsErrorKind::ReferenceError,
                        "EvalError" => JsErrorKind::EvalError,
                        "URIError" => JsErrorKind::URIError,
                        _ => JsErrorKind::Error,
                    };
                    self.throw_new_error(kind, &message, stop_depth)?;
                }
                Ok(Value::UNDEFINED)
            }
            Err(VmError::TypeError) => {
                self.throw_new_error(JsErrorKind::TypeError, "TypeError", stop_depth)?;
                Ok(Value::UNDEFINED)
            }
            Err(VmError::StackOverflow) => {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                Ok(Value::UNDEFINED)
            }
            Err(e) => Err(e),
        }
    }

    #[inline]
    pub(crate) fn with_native_depth<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, VmError>,
    ) -> Result<T, VmError> {
        if self.ctx.active_native_depth >= self.ctx.max_native_depth {
            return Err(VmError::StackOverflow);
        }
        let prev = self.ctx.active_native_depth;
        self.ctx.active_native_depth = prev + 1;
        let res = f(self);
        self.ctx.active_native_depth = prev;
        res
    }

    fn invoke_callback(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, VmError> {
        self.invoke_function(callee, this_val, args, false)
    }
    fn invoke_function(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
        construct: bool,
    ) -> Result<Value, VmError> {
        self.invoke_with_entry(callee, this_val, args, construct, |_| Ok(()))
    }

    #[inline]
    fn invoke_with_entry(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
        construct: bool,
        on_entry: impl FnOnce(&mut Self) -> Result<(), VmError>,
    ) -> Result<Value, VmError> {
        self.with_native_depth(|s| {
            let stop_depth = s.frames.len();
            let saved_regs_len = s.reg_top;
            let res = (|| {
                s.push_call(callee, this_val, args, construct, stop_depth)?;
                if s.frames.len() == stop_depth + 1 {
                    on_entry(s)?;
                }
                if s.frames.len() > stop_depth {
                    s.run_until_depth(stop_depth)
                } else {
                    Ok(s.acc)
                }
            })();
            if res.is_err() {
                s.frames.truncate(stop_depth);
                s.truncate_frame_extras(stop_depth);
                s.reg_top = saved_regs_len;
            }
            res
        })
    }

    #[cfg(feature = "aot-hooks")]
    #[allow(clippy::too_many_arguments)]
    fn try_dispatch_aot(
        &mut self,
        oh: ObjectHandle,
        module_id: u32,
        fn_idx: u32,
        this_val: Value,
        args: &[Value],
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let Some(disp) = self.ctx.aot_dispatcher.clone() else {
            return Ok(false);
        };
        if self.ctx.active_call_depth + self.frames.len() >= self.ctx.max_call_depth {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "Maximum call stack size exceeded",
                stop_depth,
            )?;
            return Ok(true);
        }
        let (effective_this, construct_obj) = if is_construct {
            let proto = self
                .ctx
                .heap
                .get_property(oh, well_known::PROTOTYPE)?
                .as_object()
                .unwrap_or(self.ctx.intrinsics.object_proto);
            let inst = self
                .ctx
                .heap
                .alloc_ordinary(Some(proto), &vm_roots!(self))?;
            (Value::from_object(inst), Some(inst))
        } else {
            (this_val, None)
        };
        let scope = self.root_runner_state(effective_this, args);
        let mut budget = self.budget;
        let aot_res = disp.invoke(
            self.ctx,
            module_id,
            fn_idx,
            Some(oh),
            effective_this,
            args,
            &mut budget,
        );
        self.budget = budget;
        self.ctx.roots.close_scope(scope);
        let Some(outcome) = aot_res else {
            return Ok(false);
        };
        match outcome {
            AotCallOutcome::Ok(v) => {
                self.acc = match construct_obj {
                    Some(inst) if !v.is_object() => Value::from_object(inst),
                    _ => v,
                };
            }
            AotCallOutcome::Thrown(exc) => {
                self.unwind(exc, stop_depth)?;
            }
            AotCallOutcome::MotorErr(e) => return Err(e),
        }
        Ok(true)
    }

    #[inline]
    pub(crate) fn get_proto_from_new_target(
        &mut self,
        new_target: Value,
        default_proto: ObjectHandle,
    ) -> Result<ObjectHandle, VmError> {
        if let Some(nt_oh) = new_target.as_object()
            && let Some(p) = self
                .ctx
                .heap
                .get_property(nt_oh, well_known::PROTOTYPE)?
                .as_object()
        {
            return Ok(p);
        }
        Ok(default_proto)
    }

    #[inline]
    fn push_call_from_regs(
        &mut self,
        callee: Value,
        this_val: Value,
        args_start: usize,
        argc: usize,
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let nt = if is_construct {
            callee
        } else {
            Value::UNDEFINED
        };
        self.push_call_from_regs_with_nt(
            callee,
            this_val,
            args_start,
            argc,
            is_construct,
            nt,
            stop_depth,
        )
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn push_call_from_regs_with_nt(
        &mut self,
        callee: Value,
        this_val: Value,
        args_start: usize,
        argc: usize,
        is_construct: bool,
        new_target: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        self.check_interrupt()?;
        #[cfg(feature = "aot-hooks")]
        let aot = self.ctx.aot_dispatcher.is_some();
        #[cfg(not(feature = "aot-hooks"))]
        let aot = false;
        if !is_construct
            && !aot
            && let Some(oh) = callee.as_object()
            && let ObjectKind::Function(fd) = &self.ctx.heap.get_object(oh)?.kind
            && let FunctionTarget::Bytecode { module_id, fn_idx } = fd.target
            && self.ctx.is_module_active(module_id)
            && self.ctx.active_call_depth + self.frames.len() < self.ctx.max_call_depth
        {
            let fd = &self.ctx.modules[module_id as usize].module.functions()[fn_idx as usize];
            let (frame_size, arity, flags) = (fd.frame_size as usize, fd.arity as usize, fd.flags);
            if flags & (fn_flags::GENERATOR | fn_flags::ASYNC) == 0 {
                let end = args_start
                    .checked_add(argc)
                    .filter(|&n| n <= self.reg_top)
                    .ok_or(VmError::InvalidBytecode)?;
                let captured_args = if (flags & fn_flags::USES_ARGS) != 0 {
                    Some(self.regs[args_start..end].to_vec())
                } else {
                    None
                };
                let reg_base = self.reg_top;
                let new_top = reg_base + frame_size;
                if new_top > self.regs.len() {
                    self.regs.resize(new_top, Value::UNDEFINED);
                }
                let copy_n = arity.min(frame_size).min(argc);
                if copy_n > 0 {
                    self.regs
                        .copy_within(args_start..args_start + copy_n, reg_base);
                }
                if copy_n < frame_size {
                    self.regs[reg_base + copy_n..new_top].fill(Value::UNDEFINED);
                }
                self.reg_top = new_top;
                let effective_this = if (flags & (fn_flags::STRICT | fn_flags::ARROW)) == 0
                    && (this_val.is_null() || this_val.is_undefined())
                {
                    Value::from_object(self.ctx.intrinsics.global_obj)
                } else {
                    this_val
                };
                if !NANO {
                    self.ctx.tier1.record_call(module_id, fn_idx);
                }
                let frame_idx = self.frames.len();
                let has_extra = captured_args.is_some() || !new_target.is_undefined();
                self.frames.push(CallFrame {
                    module_id,
                    fn_idx,
                    pc: 0,
                    reg_base,
                    frame_size: frame_size as u32,
                    closure: Some(oh),
                    this_val: effective_this,
                    flags: if has_extra { FRAME_HAS_EXTRA } else { 0 },
                });
                if has_extra {
                    let extra = self.frame_extra_mut(frame_idx);
                    extra.new_target = new_target;
                    extra.args = captured_args;
                }
                return Ok(());
            }
        }
        self.push_call_from_regs_slow(
            callee,
            this_val,
            args_start,
            argc,
            is_construct,
            new_target,
            stop_depth,
        )
    }
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn push_call_from_regs_slow(
        &mut self,
        callee: Value,
        this_val: Value,
        args_start: usize,
        argc: usize,
        is_construct: bool,
        new_target: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let Some(oh) = callee.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "el valor no es invocable",
                stop_depth,
            )?;
            return Ok(());
        };
        if matches!(
            self.ctx.heap.get_object(oh)?.kind,
            ObjectKind::BoundFunction(_)
        ) {
            let mut cur_oh = oh;
            let mut cur_this = this_val;
            let mut cur_nt = new_target;
            let mut chunks: Vec<Vec<Value>> = Vec::new();
            let mut unwrap_steps = 0usize;
            while let ObjectKind::BoundFunction(bf) = &self.ctx.heap.get_object(cur_oh)?.kind {
                if unwrap_steps >= 65_536 {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "Maximum call stack size exceeded",
                        stop_depth,
                    )?;
                    return Ok(());
                }
                unwrap_steps += 1;
                cur_this = if is_construct { cur_this } else { bf.this_arg };
                let next_target = bf.target;
                if is_construct && cur_nt.as_object() == Some(cur_oh) {
                    cur_nt = Value::from_object(next_target);
                }
                if !bf.bound_args.is_empty() {
                    chunks.push(bf.bound_args.clone());
                }
                cur_oh = next_target;
            }
            let end = args_start
                .checked_add(argc)
                .ok_or(VmError::InvalidBytecode)?;
            let slice = self
                .regs
                .get(args_start..end)
                .ok_or(VmError::InvalidBytecode)?;
            let mut combined = Vec::new();
            for chunk in chunks.iter().rev() {
                combined.extend_from_slice(chunk);
            }
            combined.extend_from_slice(slice);
            return self.push_call_with_new_target(
                Value::from_object(cur_oh),
                cur_this,
                &combined,
                is_construct,
                cur_nt,
                stop_depth,
            );
        }
        if self.is_proxy(oh) {
            let end = args_start
                .checked_add(argc)
                .ok_or(VmError::InvalidBytecode)?;
            let args = self
                .regs
                .get(args_start..end)
                .ok_or(VmError::InvalidBytecode)?
                .to_vec();
            if let Some(v) = self.proxy_call(oh, this_val, &args, is_construct, stop_depth)? {
                self.acc = v;
            }
            return Ok(());
        }
        if matches!(
            self.ctx.heap.get_object(oh)?.kind,
            ObjectKind::HostObject(_)
        ) {
            let end = args_start
                .checked_add(argc)
                .ok_or(VmError::InvalidBytecode)?;
            let args = self
                .regs
                .get(args_start..end)
                .ok_or(VmError::InvalidBytecode)?
                .to_vec();
            return self.push_call_with_new_target(
                callee,
                this_val,
                &args,
                is_construct,
                new_target,
                stop_depth,
            );
        }
        let target = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Function(fd) => fd.target,
            _ => {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "el objeto no es una función",
                    stop_depth,
                )?;
                return Ok(());
            }
        };
        match target {
            FunctionTarget::Bytecode { module_id, fn_idx } => {
                if !self.ctx.is_module_active(module_id) {
                    return Err(VmError::InvalidProgram);
                }
                if self.ctx.active_call_depth + self.frames.len() >= self.ctx.max_call_depth {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "Maximum call stack size exceeded",
                        stop_depth,
                    )?;
                    return Ok(());
                }
                let end = args_start
                    .checked_add(argc)
                    .ok_or(VmError::InvalidBytecode)?;
                if end > self.reg_top {
                    return Err(VmError::InvalidBytecode);
                }
                let (frame_size, arity, flags) = {
                    let fd =
                        &self.ctx.modules[module_id as usize].module.functions()[fn_idx as usize];
                    (fd.frame_size as usize, fd.arity as usize, fd.flags)
                };
                if is_construct && (flags & fn_flags::ARROW) != 0 {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Arrow function is not a constructor",
                        stop_depth,
                    )?;
                    return Ok(());
                }
                if !NANO && (flags & (fn_flags::GENERATOR | fn_flags::ASYNC)) != 0 {
                    let end = args_start
                        .checked_add(argc)
                        .ok_or(VmError::InvalidBytecode)?;
                    let args = self
                        .regs
                        .get(args_start..end)
                        .ok_or(VmError::InvalidBytecode)?
                        .to_vec();
                    let is_async = (flags & fn_flags::ASYNC) != 0;
                    let is_gen = (flags & fn_flags::GENERATOR) != 0;
                    self.acc = self.start_generator_or_async(
                        oh, module_id, fn_idx, this_val, &args, is_async, is_gen,
                    )?;
                    return Ok(());
                }
                #[cfg(feature = "aot-hooks")]
                if !NANO
                    && (flags & (fn_flags::GENERATOR | fn_flags::ASYNC | fn_flags::DERIVED_CTOR))
                        == 0
                    && new_target.is_undefined()
                    && self.ctx.aot_dispatcher.is_some()
                {
                    let call_args = self.regs[args_start..end].to_vec();
                    if self.try_dispatch_aot(
                        oh,
                        module_id,
                        fn_idx,
                        this_val,
                        &call_args,
                        is_construct,
                        stop_depth,
                    )? {
                        return Ok(());
                    }
                }
                let captured_args = if (flags & fn_flags::USES_ARGS) != 0 {
                    Some(self.regs[args_start..end].to_vec())
                } else {
                    None
                };
                let reg_base = self.reg_top;
                let new_top = reg_base + frame_size;
                if new_top > self.regs.len() {
                    self.regs.resize(new_top, Value::UNDEFINED);
                }
                let copy_n = arity.min(frame_size).min(argc);
                if copy_n > 0 {
                    self.regs
                        .copy_within(args_start..args_start + copy_n, reg_base);
                }
                if copy_n < frame_size {
                    self.regs[reg_base + copy_n..new_top].fill(Value::UNDEFINED);
                }
                self.reg_top = new_top;
                let is_derived = is_construct && (flags & fn_flags::DERIVED_CTOR) != 0;
                let (effective_this, construct_obj) = if is_derived {
                    (Value::HOLE, None)
                } else if is_construct {
                    let default_proto = self
                        .ctx
                        .heap
                        .get_property(oh, well_known::PROTOTYPE)?
                        .as_object()
                        .unwrap_or(self.ctx.intrinsics.object_proto);
                    let proto = self.get_proto_from_new_target(new_target, default_proto)?;
                    let inst = self
                        .ctx
                        .heap
                        .alloc_ordinary(Some(proto), &vm_roots!(self))?;
                    (Value::from_object(inst), Some(inst))
                } else if (flags & (fn_flags::STRICT | fn_flags::ARROW)) == 0
                    && (this_val.is_null() || this_val.is_undefined())
                {
                    (Value::from_object(self.ctx.intrinsics.global_obj), None)
                } else {
                    (this_val, None)
                };
                if !NANO {
                    self.ctx.tier1.record_call(module_id, fn_idx);
                }
                let mut f_flags = if is_derived { FRAME_IS_DERIVED_CTOR } else { 0 };
                if construct_obj.is_some() {
                    f_flags |= FRAME_HAS_CONSTRUCT_OBJ;
                }
                let has_extra = construct_obj.is_some()
                    || !new_target.is_undefined()
                    || captured_args.is_some();
                if has_extra {
                    f_flags |= FRAME_HAS_EXTRA;
                }
                let frame_idx = self.frames.len();
                self.frames.push(CallFrame {
                    module_id,
                    fn_idx,
                    pc: 0,
                    reg_base,
                    frame_size: frame_size as u32,
                    closure: Some(oh),
                    this_val: effective_this,
                    flags: f_flags,
                });
                if has_extra {
                    let extra = self.frame_extra_mut(frame_idx);
                    extra.construct_obj = construct_obj;
                    extra.new_target = new_target;
                    extra.args = captured_args;
                }
                Ok(())
            }
            _ => {
                let end = args_start
                    .checked_add(argc)
                    .ok_or(VmError::InvalidBytecode)?;
                let args = self
                    .regs
                    .get(args_start..end)
                    .ok_or(VmError::InvalidBytecode)?
                    .to_vec();
                self.push_call_with_new_target(
                    callee,
                    this_val,
                    &args,
                    is_construct,
                    new_target,
                    stop_depth,
                )
            }
        }
    }

    #[inline(never)]
    fn run_host_callback(
        &mut self,
        host_id: negu_gc::HostFnId,
        this_val: Value,
        args: &[Value],
    ) -> Result<Value, VmError> {
        if self.ctx.active_native_depth >= self.ctx.max_native_depth {
            return Err(VmError::StackOverflow);
        }
        let cb = alloc::rc::Rc::clone(&self.ctx.host_fns[host_id.0 as usize]);
        let scope = self.root_runner_state(this_val, args);
        let prev_depth = self.ctx.active_call_depth;
        let prev_native_depth = self.ctx.active_native_depth;
        let prev_budget = self.ctx.active_budget;
        self.ctx.active_call_depth = prev_depth + self.frames.len();
        self.ctx.active_native_depth = prev_native_depth + 1;
        self.ctx.active_budget = Some(self.budget);
        let guard = HostCallGuard {
            ctx: self.ctx,
            scope,
            prev_depth,
            prev_native_depth,
            prev_budget,
            budget_out: &mut self.budget,
        };
        let res = cb(guard.ctx, this_val, args);
        drop(guard);
        res
    }

    #[inline(never)]
    fn push_call(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let nt = if is_construct {
            callee
        } else {
            Value::UNDEFINED
        };
        self.push_call_with_new_target(callee, this_val, args, is_construct, nt, stop_depth)
    }

    #[inline(never)]
    fn push_call_with_new_target(
        &mut self,
        callee: Value,
        this_val: Value,
        args: &[Value],
        is_construct: bool,
        new_target: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        self.check_interrupt()?;
        let Some(oh) = callee.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "el valor no es invocable",
                stop_depth,
            )?;
            return Ok(());
        };
        let mut oh = oh;
        let mut this_val = this_val;
        let mut cur_nt = new_target;
        let mut owned_args: Option<Vec<Value>> = None;
        if matches!(
            self.ctx.heap.get_object(oh)?.kind,
            ObjectKind::BoundFunction(_)
        ) {
            let mut chunks: Vec<Vec<Value>> = Vec::new();
            let mut unwrap_steps = 0usize;
            while let ObjectKind::BoundFunction(bf) = &self.ctx.heap.get_object(oh)?.kind {
                if unwrap_steps >= 65_536 {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "Maximum call stack size exceeded",
                        stop_depth,
                    )?;
                    return Ok(());
                }
                unwrap_steps += 1;
                this_val = if is_construct { this_val } else { bf.this_arg };
                let next_target = bf.target;
                if is_construct && cur_nt.as_object() == Some(oh) {
                    cur_nt = Value::from_object(next_target);
                }
                if !bf.bound_args.is_empty() {
                    chunks.push(bf.bound_args.clone());
                }
                oh = next_target;
            }
            let mut combined = Vec::new();
            for chunk in chunks.iter().rev() {
                combined.extend_from_slice(chunk);
            }
            combined.extend_from_slice(args);
            owned_args = Some(combined);
        }
        let args = owned_args.as_deref().unwrap_or(args);
        if self.is_proxy(oh) {
            if let Some(v) = self.proxy_call(oh, this_val, args, is_construct, stop_depth)? {
                self.acc = v;
            }
            return Ok(());
        }
        let host_meta = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::HostObject(h) => Some((h.token, h.callable, h.constructable)),
            _ => None,
        };
        if let Some((token, callable, constructable)) = host_meta {
            if !callable {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "el objeto no es una función",
                    stop_depth,
                )?;
                return Ok(());
            }
            if is_construct && !constructable {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "el objeto no es un constructor",
                    stop_depth,
                )?;
                return Ok(());
            }
            let Some(ops) = self.ctx.host_object_ops(token) else {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "función del host no disponible",
                    stop_depth,
                )?;
                return Ok(());
            };
            let Some(call_op) = ops.call.as_ref() else {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "función del host sin operación de llamada",
                    stop_depth,
                )?;
                return Ok(());
            };
            let (effective_this, construct_obj) = if is_construct {
                let default_proto = self
                    .ctx
                    .heap
                    .get_property(oh, well_known::PROTOTYPE)?
                    .as_object()
                    .unwrap_or(self.ctx.intrinsics.object_proto);
                let proto = self.get_proto_from_new_target(new_target, default_proto)?;
                let inst = self
                    .ctx
                    .heap
                    .alloc_ordinary(Some(proto), &vm_roots!(self))?;
                (Value::from_object(inst), Some(inst))
            } else {
                (this_val, None)
            };
            let scope = self.ctx.roots.open_scope();
            self.ctx.roots.push(Value::from_object(oh));
            self.ctx.roots.push(effective_this);
            self.ctx.roots.push(new_target);
            for &a in args {
                self.ctx.roots.push(a);
            }
            let res = call_op(self.ctx, effective_this, args, is_construct, new_target);
            self.ctx.roots.close_scope(scope);
            match res {
                Ok(v) => {
                    self.acc = match construct_obj {
                        Some(inst) if !v.is_object() => Value::from_object(inst),
                        _ => v,
                    };
                    return Ok(());
                }
                Err(e) => {
                    let _ = self.handle_callback_err(Err(e), stop_depth)?;
                    return Ok(());
                }
            }
        }
        let target = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Function(fd) => fd.target,
            _ => {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "el objeto no es una función",
                    stop_depth,
                )?;
                return Ok(());
            }
        };

        match target {
            FunctionTarget::Bytecode { module_id, fn_idx } => {
                if !self.ctx.is_module_active(module_id) {
                    return Err(VmError::InvalidProgram);
                }
                if self.ctx.active_call_depth + self.frames.len() >= self.ctx.max_call_depth {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "Maximum call stack size exceeded",
                        stop_depth,
                    )?;
                    return Ok(());
                }
                let (frame_size, arity, flags) = {
                    let fd =
                        &self.ctx.modules[module_id as usize].module.functions()[fn_idx as usize];
                    (fd.frame_size as usize, fd.arity as usize, fd.flags)
                };
                if is_construct && (flags & fn_flags::ARROW) != 0 {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Arrow function is not a constructor",
                        stop_depth,
                    )?;
                    return Ok(());
                }
                if !NANO && (flags & (fn_flags::GENERATOR | fn_flags::ASYNC)) != 0 {
                    let is_async = (flags & fn_flags::ASYNC) != 0;
                    let is_gen = (flags & fn_flags::GENERATOR) != 0;
                    self.acc = self.start_generator_or_async(
                        oh, module_id, fn_idx, this_val, args, is_async, is_gen,
                    )?;
                    return Ok(());
                }
                #[cfg(feature = "aot-hooks")]
                if !NANO
                    && (flags & (fn_flags::GENERATOR | fn_flags::ASYNC | fn_flags::DERIVED_CTOR))
                        == 0
                    && cur_nt.is_undefined()
                    && self.try_dispatch_aot(
                        oh,
                        module_id,
                        fn_idx,
                        this_val,
                        args,
                        is_construct,
                        stop_depth,
                    )?
                {
                    return Ok(());
                }
                let captured_args = if (flags & fn_flags::USES_ARGS) != 0 {
                    Some(args.to_vec())
                } else {
                    None
                };
                let reg_base = self.reg_top;
                let new_top = reg_base + frame_size;
                if new_top > self.regs.len() {
                    self.regs.resize(new_top, Value::UNDEFINED);
                }
                let copy_n = arity.min(frame_size).min(args.len());
                if copy_n > 0 {
                    self.regs[reg_base..reg_base + copy_n].copy_from_slice(&args[..copy_n]);
                }
                if copy_n < frame_size {
                    self.regs[reg_base + copy_n..new_top].fill(Value::UNDEFINED);
                }
                self.reg_top = new_top;
                let is_derived = is_construct && (flags & fn_flags::DERIVED_CTOR) != 0;
                let (effective_this, construct_obj) = if is_derived {
                    (Value::HOLE, None)
                } else if is_construct {
                    let default_proto = self
                        .ctx
                        .heap
                        .get_property(oh, well_known::PROTOTYPE)?
                        .as_object()
                        .unwrap_or(self.ctx.intrinsics.object_proto);
                    let proto = self.get_proto_from_new_target(cur_nt, default_proto)?;
                    let inst = self
                        .ctx
                        .heap
                        .alloc_ordinary(Some(proto), &vm_roots!(self))?;
                    (Value::from_object(inst), Some(inst))
                } else if (flags & (fn_flags::STRICT | fn_flags::ARROW)) == 0
                    && (this_val.is_null() || this_val.is_undefined())
                {
                    (Value::from_object(self.ctx.intrinsics.global_obj), None)
                } else {
                    (this_val, None)
                };
                if !NANO {
                    self.ctx.tier1.record_call(module_id, fn_idx);
                }
                let mut f_flags = if is_derived { FRAME_IS_DERIVED_CTOR } else { 0 };
                if construct_obj.is_some() {
                    f_flags |= FRAME_HAS_CONSTRUCT_OBJ;
                }
                let has_extra =
                    construct_obj.is_some() || !cur_nt.is_undefined() || captured_args.is_some();
                if has_extra {
                    f_flags |= FRAME_HAS_EXTRA;
                }
                let frame_idx = self.frames.len();
                self.frames.push(CallFrame {
                    module_id,
                    fn_idx,
                    pc: 0,
                    reg_base,
                    frame_size: frame_size as u32,
                    closure: Some(oh),
                    this_val: effective_this,
                    flags: f_flags,
                });
                if has_extra {
                    let extra = self.frame_extra_mut(frame_idx);
                    extra.construct_obj = construct_obj;
                    extra.new_target = cur_nt;
                    extra.args = captured_args;
                }
                Ok(())
            }
            FunctionTarget::Host(host_id) => {
                match self.run_host_callback(host_id, this_val, args) {
                    Ok(v) => {
                        self.acc = v;
                        Ok(())
                    }
                    Err(e) => {
                        let _ = self.handle_callback_err(Err(e), stop_depth)?;
                        Ok(())
                    }
                }
            }
            FunctionTarget::Native(native_id) => {
                let scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(this_val);
                self.ctx.roots.push(cur_nt);
                for v in args {
                    self.ctx.roots.push(*v);
                }
                let prev_nt = core::mem::replace(&mut self.native_new_target, cur_nt);
                let res = self.call_native(native_id, oh, this_val, args, is_construct, stop_depth);
                self.native_new_target = prev_nt;
                self.ctx.roots.close_scope(scope);
                match res {
                    Ok(v) => {
                        self.acc = v;
                        Ok(())
                    }
                    Err(e) => {
                        let _ = self.handle_callback_err(Err(e), stop_depth)?;
                        Ok(())
                    }
                }
            }
        }
    }

    fn string_argument(&mut self, v: Value, depth: usize) -> Result<String, VmError> {
        let p = self.coerce_primitive(v, stdlib1::PrimitiveHint::String, depth)?;
        if p.is_symbol() {
            return Err(VmError::TypeError);
        }
        Ok(ops::to_string_lossy(&self.ctx.heap, p))
    }
    fn error_to_string(&mut self, recv: Value, depth: usize) -> Result<Value, VmError> {
        if !recv.is_object() {
            return Err(VmError::TypeError);
        }
        let name = self.read_prop_value(recv, well_known::NAME, depth)?;
        let name = if name.is_undefined() {
            String::from("Error")
        } else {
            self.string_argument(name, depth)?
        };
        let msg = self.read_prop_value(recv, well_known::MESSAGE, depth)?;
        let msg = if msg.is_undefined() {
            String::new()
        } else {
            self.string_argument(msg, depth)?
        };
        let text = if name.is_empty() {
            msg
        } else if msg.is_empty() {
            name
        } else {
            alloc::format!("{name}: {msg}")
        };
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(&text, &vm_roots!(self))?,
        ))
    }
    fn construct_error(
        &mut self,
        kind: JsErrorKind,
        aggregate: bool,
        recv: Value,
        args: &[Value],
        depth: usize,
    ) -> Result<Value, VmError> {
        let idx = usize::from(aggregate);
        let message = args.get(idx).copied().unwrap_or(Value::UNDEFINED);
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let msg = if message.is_undefined() {
            String::new()
        } else {
            self.string_argument(message, depth)?
        };
        if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let mh = self.ctx.heap.alloc_str(&msg, &vm_roots!(self))?;
            self.ctx.roots.push(Value::from_string(mh));
            let obj = if let Some(th) = recv.as_object()
                && th != self.ctx.intrinsics.global_obj
                && self
                    .ctx
                    .heap
                    .instance_of(th, self.ctx.intrinsics.error_proto)?
            {
                th
            } else {
                let intr = &self.ctx.intrinsics;
                let default_proto = if aggregate {
                    intr.modern()?.aggregate_error_proto
                } else {
                    match kind {
                        JsErrorKind::TypeError => intr.type_error_proto,
                        JsErrorKind::RangeError => intr.range_error_proto,
                        JsErrorKind::SyntaxError => intr.syntax_error_proto,
                        JsErrorKind::ReferenceError => intr.reference_error_proto,
                        JsErrorKind::EvalError => intr.modern()?.eval_error_proto,
                        JsErrorKind::URIError => intr.modern()?.uri_error_proto,
                        JsErrorKind::Error => intr.error_proto,
                    }
                };
                let proto =
                    self.get_proto_from_new_target(self.native_new_target, default_proto)?;
                self.ctx
                    .heap
                    .alloc_error(Some(proto), kind, mh, &vm_roots!(self))?
            };
            let value = Value::from_object(obj);
            self.ctx.roots.push(value);
            if !message.is_undefined() {
                self.ctx.heap.set_property_attrs(
                    obj,
                    well_known::MESSAGE,
                    Value::from_string(mh),
                    negu_runtime::PropertyAttrs::NON_ENUM,
                    &vm_roots!(self),
                )?
            }
            if let Some(options) = args.get(idx + 1).copied()
                && let Some(h) = options.as_object()
            {
                let cause = self.ctx.atoms.intern_str("cause");
                let has = if self.is_proxy(h) {
                    self.proxy_has(h, cause, depth)?
                } else {
                    self.ctx.heap.has_property(h, cause)?
                };
                if has {
                    let v = self.read_prop_value(options, cause, depth)?;
                    if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                        return Ok(Value::UNDEFINED);
                    }
                    self.ctx.roots.push(v);
                    self.ctx.heap.set_property_attrs(
                        obj,
                        cause,
                        v,
                        negu_runtime::PropertyAttrs::NON_ENUM,
                        &vm_roots!(self),
                    )?
                }
            }
            if !NANO && aggregate {
                let src = args.first().copied().unwrap_or(Value::UNDEFINED);
                let list = self.iterable_array(src, depth)?;
                self.ctx.roots.push(Value::from_object(list));
                self.ctx.heap.set_property_attrs(
                    obj,
                    self.ctx.atoms.intern_str("errors"),
                    Value::from_object(list),
                    negu_runtime::PropertyAttrs::NON_ENUM,
                    &vm_roots!(self),
                )?
            }
            let text = self.format_error_stack(
                if aggregate {
                    "AggregateError"
                } else {
                    kind.as_str()
                },
                &msg,
            );
            let stack = self.ctx.heap.alloc_str(&text, &vm_roots!(self))?;
            if let ObjectKind::Error(e) = &mut self.ctx.heap.get_object_mut(obj)?.kind {
                e.stack = Some(stack);
                return Ok(value);
            }
            self.ctx.roots.push(Value::from_string(stack));
            self.ctx.heap.set_property_attrs(
                obj,
                self.ctx.atoms.intern_str("stack"),
                Value::from_string(stack),
                negu_runtime::PropertyAttrs::NON_ENUM,
                &vm_roots!(self),
            )?;
            Ok(value)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
    fn iterable_array(&mut self, src: Value, depth: usize) -> Result<ObjectHandle, VmError> {
        let out = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &vm_roots!(self))?;
        self.ctx.roots.push(Value::from_object(out));
        if let Some(sh) = src.as_string() {
            let units = self.ctx.heap.flatten_string(sh)?.to_utf16_vec();
            let mut pos = 0usize;
            while let Some((chunk, next_pos)) =
                negu_builtins::string::next_utf16_codepoint(&units, pos)
            {
                let v = Value::from_string(
                    self.ctx
                        .heap
                        .alloc_string(JsString::from_utf16(chunk), &vm_roots!(self))?,
                );
                self.ctx.heap.array_push(out, v, &vm_roots!(self))?;
                pos = next_pos;
            }
        } else {
            self.spread_iterable_into(out, src, depth)?
        }
        Ok(out)
    }
    fn call_native(
        &mut self,
        id: NativeFnId,
        _fn_obj: ObjectHandle,
        mut this_val: Value,
        args: &[Value],
        _is_construct: bool,
        _stop_depth: usize,
    ) -> Result<Value, VmError> {
        if matches!(id.0,40..=48|51..=59|140..=145)
            || matches!(
                id,
                native::STRING_MATCH
                    | native::STRING_SEARCH
                    | native::STRING_LOCALE_COMPARE
                    | native::STRING_MATCH_ALL
                    | native::STRING_SUBSTR
                    | native::STRING_NORMALIZE
            )
        {
            if this_val.is_null() || this_val.is_undefined() {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "String.prototype method called on null or undefined",
                    _stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            if !NANO
                && matches!(
                    id,
                    native::STRING_MATCH
                        | native::STRING_SEARCH
                        | native::STRING_REPLACE
                        | native::STRING_REPLACE_ALL
                        | native::STRING_SPLIT
                        | native::STRING_MATCH_ALL
                )
            {
                let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
                let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
                if matches!(id, native::STRING_REPLACE_ALL | native::STRING_MATCH_ALL)
                    && !arg0.is_null()
                    && !arg0.is_undefined()
                {
                    let is_re = if let Some(h) = arg0.as_object() {
                        let a_m = self
                            .ctx
                            .atoms
                            .intern_symbol(negu_builtins::layer2::sym::MATCH);
                        let mv = self.read_prop_value(arg0, a_m, _stop_depth)?;
                        if !mv.is_undefined() {
                            ops::to_boolean(&self.ctx.heap, mv)
                        } else {
                            matches!(self.ctx.heap.get_object(h)?.kind, ObjectKind::RegExp(_))
                        }
                    } else {
                        false
                    };
                    if is_re {
                        let flags = self.ctx.atoms.intern_str("flags");
                        let f = self.read_prop_value(arg0, flags, _stop_depth)?;
                        if f.is_null()
                            || f.is_undefined()
                            || !self.string_argument(f, _stop_depth)?.contains('g')
                        {
                            self.throw_new_error(
                                JsErrorKind::TypeError,
                                "String.prototype method called with a non-global RegExp argument",
                                _stop_depth,
                            )?;
                            return Ok(Value::UNDEFINED);
                        }
                    }
                }
                if arg0.is_object() {
                    let sym_id = match id {
                        native::STRING_MATCH => Some(negu_builtins::layer2::sym::MATCH),
                        native::STRING_SEARCH => Some(negu_builtins::layer2::sym::SEARCH),
                        native::STRING_REPLACE | native::STRING_REPLACE_ALL => {
                            Some(negu_builtins::layer2::sym::REPLACE)
                        }
                        native::STRING_SPLIT => Some(negu_builtins::layer2::sym::SPLIT),
                        native::STRING_MATCH_ALL => Some(negu_builtins::layer2::sym::MATCH_ALL),
                        _ => None,
                    };
                    if let Some(sid) = sym_id {
                        let sym_atom = self.ctx.atoms.intern_symbol(sid);
                        let method = self.read_prop_value(arg0, sym_atom, _stop_depth)?;
                        if !method.is_undefined() && !method.is_null() {
                            if !async_mod::is_callable(self.ctx, method) {
                                self.throw_new_error(
                                    JsErrorKind::TypeError,
                                    "Symbol method is not a function",
                                    _stop_depth,
                                )?;
                                return Ok(Value::UNDEFINED);
                            }
                            let scope = self.ctx.roots.open_scope();
                            self.ctx.roots.push(arg0);
                            self.ctx.roots.push(method);
                            self.ctx.roots.push(this_val);
                            self.ctx.roots.push(arg1);
                            let call_res = match id {
                                native::STRING_REPLACE
                                | native::STRING_REPLACE_ALL
                                | native::STRING_SPLIT => {
                                    self.invoke_callback(method, arg0, &[this_val, arg1])
                                }
                                _ => self.invoke_callback(method, arg0, &[this_val]),
                            };
                            self.ctx.roots.close_scope(scope);
                            return call_res;
                        }
                    }
                }
            }
            if !this_val.is_string() && id != native::STRING_VALUE_OF {
                let text = self.string_argument(this_val, _stop_depth)?;
                let v = Value::from_string(self.ctx.heap.alloc_str(&text, &vm_roots!(self))?);
                self.ctx.roots.push(v);
                this_val = v;
            }
        }
        if !NANO && id.0 >= 200 {
            if let Some(res) =
                self.call_native_layer2(id, _fn_obj, this_val, args, _is_construct, _stop_depth)
            {
                return res;
            }
            if let Some(res) = self.call_native_async_intl(id, _fn_obj, this_val, args, _stop_depth)
            {
                return res;
            }
        }
        self.call_native_base(id, this_val, args, _is_construct, _stop_depth)
    }
    #[inline(never)]
    fn call_native_base(
        &mut self,
        id: NativeFnId,

        this_val: Value,
        args: &[Value],
        _is_construct: bool,
        _stop_depth: usize,
    ) -> Result<Value, VmError> {
        let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
        let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
        match id {
            native::OBJECT_IS => Ok(Value::from_bool(if arg0.is_number() && arg1.is_number() {
                arg0.same_value(arg1)
            } else {
                ops::strict_eq(&self.ctx.heap, arg0, arg1)?
            })),
            native::OBJECT_KEYS | native::OBJECT_VALUES | native::OBJECT_ENTRIES => {
                self.enumerable_properties(id, arg0, _stop_depth)
            }
            native::OBJECT_ASSIGN => {
                let top = self.frames.len().saturating_sub(1);
                let saved_pc = self.frames.get(top).map(|f| f.pc).unwrap_or(0);
                if arg0.is_null() || arg0.is_undefined() {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Cannot convert undefined or null to object",
                        _stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                }
                let target = if let Some(oh) = arg0.as_object() {
                    oh
                } else if arg0.is_string() {
                    self.ctx.heap.alloc_primitive_wrapper(
                        Some(self.ctx.intrinsics.string_proto),
                        arg0,
                        &vm_roots!(self),
                    )?
                } else if arg0.is_number() {
                    self.ctx.heap.alloc_primitive_wrapper(
                        Some(self.ctx.intrinsics.number_proto),
                        arg0,
                        &vm_roots!(self),
                    )?
                } else if arg0.is_bool() {
                    self.ctx.heap.alloc_primitive_wrapper(
                        Some(self.ctx.intrinsics.boolean_proto),
                        arg0,
                        &vm_roots!(self),
                    )?
                } else if !NANO && arg0.is_symbol() {
                    let proto = self.ctx.intrinsics.modern()?.symbol_proto;
                    self.ctx
                        .heap
                        .alloc_primitive_wrapper(Some(proto), arg0, &vm_roots!(self))?
                } else if !NANO && arg0.is_bigint() {
                    let proto = self.ctx.intrinsics.modern()?.bigint_proto;
                    self.ctx
                        .heap
                        .alloc_primitive_wrapper(Some(proto), arg0, &vm_roots!(self))?
                } else {
                    return Err(VmError::TypeError);
                };
                let scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(Value::from_object(target));
                let res = (|| -> Result<(), VmError> {
                    for &src_v in args.iter().skip(1) {
                        let unwound = self.copy_data_properties(
                            target,
                            src_v,
                            &[],
                            true,
                            top,
                            saved_pc,
                            _stop_depth,
                        )?;
                        if unwound {
                            break;
                        }
                    }
                    Ok(())
                })();
                self.ctx.roots.close_scope(scope);
                res?;
                Ok(Value::from_object(target))
            }
            native::OBJECT_CREATE => {
                let proto = if arg0.is_null() {
                    None
                } else if let Some(oh) = arg0.as_object() {
                    Some(oh)
                } else {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Object prototype may only be an Object or null",
                        _stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                };
                let h = negu_builtins::object::create(
                    &mut self.ctx.heap,
                    &self.ctx.intrinsics,
                    proto,
                    &vm_roots!(self),
                )
                .map_err(|_| VmError::OutOfMemory)?;
                let target = Value::from_object(h);
                if arg1.is_undefined() {
                    Ok(target)
                } else {
                    let scope = self.ctx.roots.open_scope();
                    self.ctx.roots.push(target);
                    let r = self.obj_define_properties(target, arg1, _stop_depth);
                    self.ctx.roots.close_scope(scope);
                    r
                }
            }
            native::OBJECT_GET_PROTO => {
                let obj = arg0.as_object().ok_or(VmError::TypeError)?;
                if self.is_proxy(obj) {
                    return self.proxy_get_proto(obj, _stop_depth);
                }
                Ok(self
                    .ctx
                    .heap
                    .get_prototype(obj)?
                    .map(Value::from_object)
                    .unwrap_or(Value::NULL))
            }
            native::OBJECT_SET_PROTO => {
                let obj = arg0.as_object().ok_or(VmError::TypeError)?;
                if self.is_proxy(obj) {
                    let _ = self.proxy_set_proto(obj, arg1.as_object(), _stop_depth)?;
                    return Ok(arg0);
                }
                self.ctx.heap.set_prototype(obj, arg1.as_object())?;
                Ok(arg0)
            }
            native::OBJECT_HAS_OWN | native::OBJECT_STATIC_HAS_OWN => {
                let (target, key_v) = if id == native::OBJECT_STATIC_HAS_OWN {
                    if arg0.is_null() || arg0.is_undefined() {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Cannot convert undefined or null to object",
                            _stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    (arg0, arg1)
                } else {
                    (this_val, arg0)
                };
                let obj = self.require_object_this(target)?;
                let atom = self.descriptor_key(key_v, _stop_depth)?;
                if self.host_object_meta(obj).is_some()
                    && let Some(has) = self.host_object_has_key(obj, atom, true, _stop_depth)?
                {
                    return Ok(Value::from_bool(has));
                }
                let index = parse_canonical_index(&self.ctx.atoms, atom);
                let present = match &self.ctx.heap.get_object(obj)?.kind {
                    ObjectKind::Array(a) => {
                        atom == well_known::LENGTH || index.is_some_and(|i| a.has(i))
                    }
                    ObjectKind::TypedArray(t) if !NANO => index.is_some_and(|i| i < t.length),
                    ObjectKind::PrimitiveWrapper(v) if let Some(sh) = v.as_string() => {
                        let len = self.ctx.heap.string_len(sh)?;
                        atom == well_known::LENGTH || index.is_some_and(|i| i < len)
                    }
                    _ => false,
                };
                Ok(Value::from_bool(
                    present || self.ctx.heap.has_own_property(obj, atom)?,
                ))
            }
            native::OBJECT_TO_STRING => {
                let tag: String = if this_val.is_undefined() {
                    String::from("[object Undefined]")
                } else if this_val.is_null() {
                    String::from("[object Null]")
                } else if this_val.is_bool() {
                    String::from("[object Boolean]")
                } else if this_val.is_number() {
                    String::from("[object Number]")
                } else if this_val.is_string() {
                    String::from("[object String]")
                } else if this_val.is_symbol() {
                    String::from("[object Symbol]")
                } else if this_val.is_bigint() {
                    String::from("[object BigInt]")
                } else if let Some(oh) = this_val.as_object() {
                    let tag_atom = self
                        .ctx
                        .atoms
                        .intern_symbol(negu_builtins::layer2::sym::TO_STRING_TAG);
                    let custom = self.read_prop_value(this_val, tag_atom, _stop_depth)?;
                    if let Some(sh) = custom.as_string() {
                        let ts = self.ctx.heap.get_string(sh)?.to_utf8_lossy();
                        alloc::format!("[object {ts}]")
                    } else {
                        let label = match &self.ctx.heap.get_object(oh)?.kind {
                            ObjectKind::Array(_) => "Array",
                            ObjectKind::Function(_) | ObjectKind::BoundFunction(_) => "Function",
                            ObjectKind::Error(_) => "Error",
                            ObjectKind::RegExp(_) => "RegExp",
                            ObjectKind::Map(_) => "Map",
                            ObjectKind::Set(_) => "Set",
                            ObjectKind::WeakMap(_) => "WeakMap",
                            ObjectKind::WeakSet(_) => "WeakSet",
                            ObjectKind::WeakRef(_) => "WeakRef",
                            ObjectKind::FinalizationRegistry(_) => "FinalizationRegistry",
                            ObjectKind::Promise(_) => "Promise",
                            ObjectKind::Generator(_) => "Generator",
                            ObjectKind::ArrayBuffer(_) => "ArrayBuffer",
                            ObjectKind::SharedArrayBuffer(_) => "SharedArrayBuffer",
                            ObjectKind::DataView(_) => "DataView",
                            ObjectKind::TypedArray(ta) => ta.kind.name(),
                            ObjectKind::PrimitiveWrapper(v) => {
                                if v.is_bool() {
                                    "Boolean"
                                } else if !NANO
                                    && v.is_number()
                                    && self.ctx.intrinsics.modern().is_ok_and(|m| {
                                        self.ctx.heap.instance_of(oh, m.date_proto).unwrap_or(false)
                                    })
                                {
                                    "Date"
                                } else if v.is_number() {
                                    "Number"
                                } else if v.is_string() {
                                    "String"
                                } else {
                                    "Object"
                                }
                            }
                            _ => "Object",
                        };
                        alloc::format!("[object {label}]")
                    }
                } else {
                    String::from("[object Object]")
                };
                Ok(Value::from_string(
                    self.ctx.heap.alloc_str(&tag, &vm_roots!(self))?,
                ))
            }
            native::ARRAY_IS_ARRAY => {
                let mut value = arg0;
                while let Some(h) = value.as_object().filter(|&h| self.is_proxy(h)) {
                    let Some((target, _)) = self.proxy_parts(h, _stop_depth)? else {
                        return Ok(Value::UNDEFINED);
                    };
                    value = Value::from_object(target);
                }
                Ok(Value::from_bool(negu_builtins::array::is_array(
                    &self.ctx.heap,
                    value,
                )))
            }
            native::ARRAY_PUSH => {
                let arr = this_val.as_object().ok_or(VmError::TypeError)?;
                if self.is_proxy(arr) {
                    return self.proxy_push(arr, args, _stop_depth);
                }
                if !self.ctx.heap.array_len_writable(arr)?
                    || (!self.ctx.heap.is_extensible(arr)?
                        && (!args.is_empty() || self.ctx.heap.is_frozen(arr)?))
                {
                    return Err(VmError::TypeError);
                }
                let mut len = self.ctx.heap.array_len(arr)?;
                for &v in args {
                    len = self.ctx.heap.array_push(arr, v, &vm_roots!(self))?;
                }
                Ok(Value::from_f64(len as f64))
            }
            native::ARRAY_POP => {
                let arr = this_val.as_object().ok_or(VmError::TypeError)?;
                Ok(self.ctx.heap.array_pop(arr)?)
            }
            native::ARRAY_SLICE
            | native::ARRAY_INDEX_OF
            | native::ARRAY_LAST_INDEX_OF
            | native::ARRAY_INCLUDES
            | native::ARRAY_JOIN
            | native::ARRAY_REVERSE
            | native::ARRAY_SORT
            | native::ARRAY_MAP
            | native::ARRAY_FILTER
            | native::ARRAY_FOR_EACH
            | native::ARRAY_REDUCE
            | native::ARRAY_REDUCE_RIGHT
            | native::ARRAY_SOME
            | native::ARRAY_EVERY
            | native::ARRAY_FIND
            | native::ARRAY_FIND_INDEX
            | native::ARRAY_COPY_WITHIN
            | native::ARRAY_FIND_LAST
            | native::ARRAY_FIND_LAST_INDEX
            | native::ARRAY_TO_REVERSED
            | native::ARRAY_TO_SORTED
            | native::ARRAY_TO_SPLICED
            | native::ARRAY_WITH => self.sequence_method(id, this_val, args, false, _stop_depth),
            native::STRING_LOCALE_COMPARE => {
                let rhs = if let Some(h) = arg0.as_string() {
                    self.ctx.heap.flatten_string(h)?.clone()
                } else {
                    JsString::from_utf8(&self.string_argument(arg0, _stop_depth)?)
                };
                let lhs = self
                    .ctx
                    .heap
                    .flatten_string(this_val.as_string().ok_or(VmError::TypeError)?)?;
                Ok(Value::from_int32(lhs.cmp_utf16(&rhs) as i32))
            }
            native::STRING_CHAR_CODE_AT => {
                let sh = this_val.as_string().ok_or(VmError::TypeError)?;
                let idx = ops::to_number(&self.ctx.heap, arg0) as usize;
                let code = self.ctx.heap.flatten_string(sh)?.char_code_at(idx);
                Ok(code
                    .map(|u| Value::from_int32(u as i32))
                    .unwrap_or(Value::NAN))
            }
            native::STRING_CHAR_AT => {
                let sh = this_val.as_string().ok_or(VmError::TypeError)?;
                let idx = ops::to_number(&self.ctx.heap, arg0) as usize;
                let out = match self.ctx.heap.flatten_string(sh)?.char_code_at(idx) {
                    Some(u) => JsString::from_utf16(&[u]),
                    None => JsString::from_utf8(""),
                };
                Ok(Value::from_string(
                    self.ctx.heap.alloc_string(out, &vm_roots!(self))?,
                ))
            }
            native::STRING_SLICE => {
                let sh = this_val.as_string().ok_or(VmError::TypeError)?;
                let len = self.ctx.heap.string_len(sh)? as i64;
                let start = if arg0.is_undefined() {
                    0
                } else {
                    ops::to_number(&self.ctx.heap, arg0) as i64
                };
                let end = if arg1.is_undefined() {
                    len
                } else {
                    ops::to_number(&self.ctx.heap, arg1) as i64
                };
                let s = if start < 0 {
                    (len + start).max(0) as usize
                } else {
                    start.min(len) as usize
                };
                let e = if end < 0 {
                    (len + end).max(0) as usize
                } else {
                    end.min(len) as usize
                };
                let res =
                    negu_builtins::string::slice(&mut self.ctx.heap, sh, s, e, &vm_roots!(self))
                        .map_err(|_| VmError::OutOfMemory)?;
                Ok(Value::from_string(res))
            }
            native::STRING_INDEX_OF => {
                let sh = this_val.as_string().ok_or(VmError::TypeError)?;
                let needle = ops::to_js_string(&mut self.ctx.heap, arg0, &vm_roots!(self))?;
                let from = if arg1.is_undefined() {
                    0
                } else {
                    (ops::to_number(&self.ctx.heap, arg1) as i64).max(0) as usize
                };
                let idx = negu_builtins::string::index_of(&mut self.ctx.heap, sh, needle, from)
                    .map_err(|_| VmError::TypeError)?;
                Ok(Value::from_int32(idx as i32))
            }
            native::STRING_REPEAT => {
                self.check_interrupt()?;
                let sh = this_val.as_string().ok_or(VmError::TypeError)?;
                let n = ops::to_number(&self.ctx.heap, arg0);
                let count = if n.is_nan() || n == 0.0 {
                    0usize
                } else {
                    let t = negu_builtins::math::trunc(n);
                    if n.is_infinite() || t < 0.0 {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "Invalid count value",
                            _stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    t as usize
                };
                let mut budget = self.budget;
                let res = match negu_builtins::string::repeat(
                    &mut self.ctx.heap,
                    sh,
                    count,
                    &mut budget,
                    &vm_roots!(self),
                ) {
                    Ok(r) => r,
                    Err(BuiltinError::Throw(kind, msg)) => {
                        self.budget = budget;
                        self.throw_new_error(kind, msg, _stop_depth)?;
                        return Ok(Value::UNDEFINED);
                    }
                    Err(e) => return Err(map_builtin_err(e)),
                };
                self.budget = budget;
                self.check_interrupt()?;
                Ok(Value::from_string(res))
            }
            native::STRING_TRIM => {
                let sh = this_val.as_string().ok_or(VmError::TypeError)?;
                let res = negu_builtins::string::trim(&mut self.ctx.heap, sh, &vm_roots!(self))
                    .map_err(|_| VmError::OutOfMemory)?;
                Ok(Value::from_string(res))
            }
            native::STRING_TO_LOWER => {
                let text = ops::to_string_lossy(&self.ctx.heap, this_val).to_ascii_lowercase();
                Ok(Value::from_string(
                    self.ctx.heap.alloc_str(&text, &vm_roots!(self))?,
                ))
            }
            native::STRING_TO_UPPER => {
                let text = ops::to_string_lossy(&self.ctx.heap, this_val).to_ascii_uppercase();
                Ok(Value::from_string(
                    self.ctx.heap.alloc_str(&text, &vm_roots!(self))?,
                ))
            }
            native::STRING_SPLIT => self.split_literal(this_val, arg0, arg1),
            native::STRING_FROM_CHAR_CODE => {
                let units: Vec<u16> = args
                    .iter()
                    .map(|&v| ops::to_number(&self.ctx.heap, v) as i32 as u16)
                    .collect();
                Ok(Value::from_string(self.ctx.heap.alloc_string(
                    JsString::from_utf16(&units),
                    &vm_roots!(self),
                )?))
            }
            native::NUMBER_IS_NAN => Ok(Value::from_bool(negu_builtins::number::is_nan(arg0))),
            native::NUMBER_IS_FINITE => {
                Ok(Value::from_bool(negu_builtins::number::is_finite(arg0)))
            }
            native::NUMBER_IS_INTEGER => {
                Ok(Value::from_bool(negu_builtins::number::is_integer(arg0)))
            }
            native::NUMBER_IS_SAFE_INTEGER => Ok(Value::from_bool(
                negu_builtins::number::is_safe_integer(arg0),
            )),
            native::NUMBER_TO_STRING => {
                let prim = if let Some(oh) = this_val.as_object() {
                    if let ObjectKind::PrimitiveWrapper(inner) = self.ctx.heap.get_object(oh)?.kind
                        && inner.is_number()
                    {
                        inner
                    } else {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Number.prototype.toString requires that 'this' be a Number",
                            _stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                } else if this_val.is_number() {
                    this_val
                } else {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Number.prototype.toString requires that 'this' be a Number",
                        _stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                };
                let n = prim.as_number().unwrap_or(f64::NAN);
                let radix = if arg0.is_undefined() {
                    10u32
                } else {
                    let r = ops::to_number(&self.ctx.heap, arg0);
                    if r.is_nan() || !r.is_finite() {
                        0u32
                    } else {
                        negu_runtime::to_int32_bits(r).max(0) as u32
                    }
                };
                match negu_builtins::number::to_string_radix(n, radix) {
                    Ok(s) => Ok(Value::from_string(
                        self.ctx.heap.alloc_str(&s, &vm_roots!(self))?,
                    )),
                    Err(e) => {
                        let _ = map_builtin_err(e);
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "toString() radix argument must be between 2 and 36",
                            _stop_depth,
                        )?;
                        Ok(Value::UNDEFINED)
                    }
                }
            }
            native::MATH_ABS => Ok(Value::from_f64(negu_builtins::math::abs(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_FLOOR => Ok(Value::from_f64(negu_builtins::math::floor(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_CEIL => Ok(Value::from_f64(negu_builtins::math::ceil(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_ROUND => Ok(Value::from_f64(negu_builtins::math::round(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_TRUNC => Ok(Value::from_f64(negu_builtins::math::trunc(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_SQRT => Ok(Value::from_f64(negu_builtins::math::sqrt(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_SIGN => Ok(Value::from_f64(negu_builtins::math::sign(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_IMUL => {
                let a = negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, arg0));
                let b = negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, arg1));
                Ok(Value::from_int32(negu_builtins::math::imul(a, b)))
            }
            native::MATH_CLZ32 => {
                let a = negu_runtime::to_uint32_bits(ops::to_number(&self.ctx.heap, arg0));
                Ok(Value::from_int32(negu_builtins::math::clz32(a) as i32))
            }
            native::MATH_POW => {
                let a = ops::to_number(&self.ctx.heap, arg0);
                let b = ops::to_number(&self.ctx.heap, arg1);
                Ok(Value::from_f64(negu_runtime::pow_f64(a, b)))
            }
            native::MATH_MIN => {
                let mut m = f64::INFINITY;
                for &v in args {
                    let n = ops::to_number(&self.ctx.heap, v);
                    if n.is_nan() {
                        return Ok(Value::NAN);
                    }
                    if n < m {
                        m = n;
                    }
                }
                Ok(Value::from_f64(m))
            }
            native::MATH_MAX => {
                let mut m = f64::NEG_INFINITY;
                for &v in args {
                    let n = ops::to_number(&self.ctx.heap, v);
                    if n.is_nan() {
                        return Ok(Value::NAN);
                    }
                    if n > m {
                        m = n;
                    }
                }
                Ok(Value::from_f64(m))
            }
            native::JSON_PARSE => {
                self.check_interrupt()?;
                let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                let text = self.string_argument(arg0, _stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(Value::UNDEFINED);
                }
                let mut budget = self.budget;
                let res = match negu_builtins::json::parse(
                    &mut self.ctx.heap,
                    &mut self.ctx.atoms,
                    &self.ctx.intrinsics,
                    &text,
                    &mut budget,
                    &vm_roots!(self),
                ) {
                    Ok(v) => v,
                    Err(BuiltinError::Throw(kind, msg)) => {
                        self.budget = budget;
                        self.throw_new_error(kind, msg, _stop_depth)?;
                        return Ok(Value::UNDEFINED);
                    }
                    Err(e) => return Err(map_builtin_err(e)),
                };
                self.budget = budget;
                self.check_interrupt()?;
                if !NANO && let Some(roh) = arg1.as_object() {
                    let is_fn = self.is_proxy(roh)
                        || matches!(
                            self.ctx.heap.get_object(roh)?.kind,
                            ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
                        );
                    if is_fn {
                        return self.json_parse_revive(res, arg1, _stop_depth);
                    }
                }
                Ok(res)
            }
            native::JSON_STRINGIFY => {
                self.check_interrupt()?;
                if NANO {
                    let mut budget = self.budget;
                    let res = match negu_builtins::json::stringify(
                        &self.ctx.heap,
                        &self.ctx.atoms,
                        arg0,
                        &mut budget,
                    ) {
                        Ok(s) => s,
                        Err(BuiltinError::Throw(kind, msg)) => {
                            self.budget = budget;
                            self.throw_new_error(kind, msg, _stop_depth)?;
                            return Ok(Value::UNDEFINED);
                        }
                        Err(e) => return Err(map_builtin_err(e)),
                    };
                    self.budget = budget;
                    self.check_interrupt()?;
                    Ok(Value::from_string(
                        self.ctx.heap.alloc_str(&res, &vm_roots!(self))?,
                    ))
                } else {
                    let arg2 = args.get(2).copied().unwrap_or(Value::UNDEFINED);
                    let res = self.json_stringify_full(arg0, arg1, arg2, _stop_depth)?;
                    self.check_interrupt()?;
                    Ok(res)
                }
            }
            native::FUNCTION_TO_STRING => {
                let Some(oh) = this_val.as_object() else {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Function.prototype.toString requires that 'this' be a Function",
                        _stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                };
                let text = match &self.ctx.heap.get_object(oh)?.kind {
                    ObjectKind::Function(fd) => {
                        let name = self.ctx.atoms.get_utf8_lossy(fd.name).unwrap_or_default();
                        match fd.target {
                            FunctionTarget::Bytecode { .. } => {
                                alloc::format!("function {name}() {{ ... }}")
                            }
                            FunctionTarget::Native(_) | FunctionTarget::Host(_) => {
                                alloc::format!("function {name}() {{ [native code] }}")
                            }
                        }
                    }
                    ObjectKind::BoundFunction(_) => String::from("function () { [native code] }"),
                    ObjectKind::HostObject(h) if h.callable => {
                        let name = self
                            .ctx
                            .heap
                            .get_property(oh, well_known::NAME)
                            .ok()
                            .and_then(|v| v.as_string())
                            .and_then(|sh| {
                                self.ctx.heap.get_string(sh).ok().map(|s| s.into_owned())
                            })
                            .map(|s| s.to_utf8_lossy())
                            .unwrap_or_default();
                        alloc::format!("function {name}() {{ [native code] }}")
                    }
                    _ => {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Function.prototype.toString requires that 'this' be a Function",
                            _stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                };
                Ok(Value::from_string(
                    self.ctx.heap.alloc_str(&text, &vm_roots!(self))?,
                ))
            }
            native::ERROR_CTOR
            | native::TYPE_ERROR_CTOR
            | native::RANGE_ERROR_CTOR
            | native::SYNTAX_ERROR_CTOR
            | native::REF_ERROR_CTOR
            | native::EVAL_ERROR_CTOR
            | native::AGGREGATE_ERROR_CTOR
            | native::URI_ERROR_CTOR => {
                let kind = match id {
                    native::TYPE_ERROR_CTOR => JsErrorKind::TypeError,
                    native::RANGE_ERROR_CTOR => JsErrorKind::RangeError,
                    native::SYNTAX_ERROR_CTOR => JsErrorKind::SyntaxError,
                    native::REF_ERROR_CTOR => JsErrorKind::ReferenceError,
                    native::EVAL_ERROR_CTOR => JsErrorKind::EvalError,
                    native::URI_ERROR_CTOR => JsErrorKind::URIError,
                    _ => JsErrorKind::Error,
                };
                self.construct_error(
                    kind,
                    id == native::AGGREGATE_ERROR_CTOR,
                    this_val,
                    args,
                    _stop_depth,
                )
            }
            native::ERROR_STACK_GET => {
                let h = this_val.as_object().ok_or(VmError::TypeError)?;
                if let ObjectKind::Error(e) = self.ctx.heap.get_object(h)?.kind {
                    return Ok(e.stack.map(Value::from_string).unwrap_or(Value::UNDEFINED));
                }
                Ok(Value::UNDEFINED)
            }
            native::ERROR_STACK_SET => {
                let h = this_val.as_object().ok_or(VmError::TypeError)?;
                if !self.ctx.heap.define_property(
                    h,
                    self.ctx.atoms.intern_str("stack"),
                    arg0,
                    negu_runtime::PropertyAttrs::NON_ENUM,
                    &vm_roots!(self),
                )? {
                    return Err(VmError::TypeError);
                }
                Ok(Value::UNDEFINED)
            }
            native::ERROR_TO_STRING => self.error_to_string(this_val, _stop_depth),
            native::FN_CALL => {
                let recv = arg0;
                let call_args = if args.len() > 1 { &args[1..] } else { &[] };
                self.invoke_callback(this_val, recv, call_args)
            }
            native::FN_APPLY => {
                let recv = arg0;
                let mut call_args = Vec::new();
                if let Some(arr) = arg1.as_object() {
                    if let Ok(len) = self.ctx.heap.array_len(arr) {
                        for i in 0..len {
                            call_args.push(self.ctx.heap.array_get(arr, i)?);
                        }
                    } else {
                        let len_v = self
                            .ctx
                            .heap
                            .get_property(arr, well_known::LENGTH)
                            .unwrap_or(Value::UNDEFINED);
                        let raw_len = ops::to_number(&self.ctx.heap, len_v);
                        if raw_len.is_finite() && raw_len > 0.0 {
                            let len = (raw_len as usize).min(65_536);
                            for i in 0..len {
                                let atom = self.ctx.atoms.intern_str(&alloc::format!("{i}"));
                                call_args.push(
                                    self.ctx
                                        .heap
                                        .get_property(arr, atom)
                                        .unwrap_or(Value::UNDEFINED),
                                );
                            }
                        }
                    }
                }
                self.invoke_callback(this_val, recv, &call_args)
            }
            _ => {
                if let Some(res) =
                    self.call_native_ext(id, this_val, args, _is_construct, _stop_depth)
                {
                    res
                } else if NANO {
                    if id == native::FUNCTION_CTOR {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "compilador deshabilitado",
                            _stop_depth,
                        )?;
                        Ok(Value::UNDEFINED)
                    } else {
                        Err(VmError::TypeError)
                    }
                } else {
                    Err(VmError::TypeError)
                }
            }
        }
    }

    fn private_brand_atom(&mut self, atom: AtomId) -> Option<AtomId> {
        if !self.ctx.atoms.is_private_atom(atom) {
            return None;
        }
        let s = self.ctx.atoms.get_utf8_lossy(atom)?;
        let colon = s.find(':')?;
        let brand = alloc::format!("{}:__brand", &s[..colon]);
        Some(self.ctx.atoms.intern_str(&brand))
    }

    #[inline(never)]
    fn record_global_slot(
        &mut self,
        mod_id: u32,
        a_idx: usize,
        g_shape: negu_runtime::ShapeId,
        epoch: u64,
        slot: usize,
        writable: bool,
    ) {
        if slot > context::GLOBAL_SLOT_MASK as usize {
            return;
        }
        let loaded = &mut self.ctx.modules[mod_id as usize];
        if loaded.global_cache_shape != g_shape || loaded.global_cache_epoch != epoch {
            loaded.global_slots.clear();
            loaded.global_cache_shape = g_shape;
            loaded.global_cache_epoch = epoch;
        }
        if loaded.global_slots.len() <= a_idx {
            loaded
                .global_slots
                .resize(a_idx + 1, context::GLOBAL_SLOT_UNRESOLVED);
        }
        loaded.global_slots[a_idx] = (slot as u32)
            | if writable {
                context::GLOBAL_SLOT_WRITABLE
            } else {
                0
            };
    }

    #[cfg(feature = "aot-hooks")]
    fn read_prop_cached(
        &mut self,
        obj_val: Value,
        atom: AtomId,
        mod_id: u32,
        fn_idx: u32,
        site_pc: usize,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        self.read_prop_cached_inner(obj_val, atom, mod_id, fn_idx, site_pc, stop_depth, false)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn read_prop_cached_inner(
        &mut self,
        obj_val: Value,
        atom: AtomId,
        mod_id: u32,
        fn_idx: u32,
        site_pc: usize,
        stop_depth: usize,
        skip_ic_lookup: bool,
    ) -> Result<Value, VmError> {
        let Some(oh) = obj_val.as_object() else {
            return self.read_prop_value(obj_val, atom, stop_depth);
        };
        if self.ctx.atoms.is_private_atom(atom) {
            return self.read_prop_value(obj_val, atom, stop_depth);
        }
        if self.is_proxy(oh) {
            return self.proxy_get(oh, atom, obj_val, stop_depth);
        }
        if !NANO && self.ctx.tier1.has_ic_capacity() {
            let obj = self.ctx.heap.get_object(oh)?;
            let is_fast_kind = matches!(
                obj.kind,
                ObjectKind::Ordinary
                    | ObjectKind::Array(_)
                    | ObjectKind::Function(_)
                    | ObjectKind::Map(_)
                    | ObjectKind::Set(_)
            );
            if is_fast_kind && atom != well_known::LENGTH {
                let recv_shape = obj.shape;
                let recv_is_dict = self
                    .ctx
                    .heap
                    .shapes
                    .get(recv_shape)
                    .is_some_and(|s| s.is_dictionary);
                let epoch = self.ctx.heap.proto_epoch();
                if !skip_ic_lookup
                    && let Some(hit) = self
                        .ctx
                        .tier1
                        .lookup_get(mod_id, fn_idx, site_pc, recv_shape, epoch)
                {
                    match hit {
                        tier1::GetIcHit::Own(slot) => return Ok(obj.get_slot(slot)),
                        tier1::GetIcHit::Proto {
                            holder,
                            holder_shape,
                            slot,
                        } => {
                            let hobj = self.ctx.heap.get_object(holder)?;
                            if hobj.shape == holder_shape {
                                return Ok(hobj.get_slot(slot));
                            }
                        }
                    }
                }
                // Miss: resolvemos la propiedad y poblamos la IC lateral.
                let mut cur = Some(oh);
                let mut guard = 0usize;
                while let Some(h) = cur {
                    if guard > 256 {
                        break;
                    }
                    guard += 1;
                    let cur_obj = self.ctx.heap.get_object(h)?;
                    let shape = self
                        .ctx
                        .heap
                        .shapes
                        .get(cur_obj.shape)
                        .ok_or(VmError::TypeError)?;
                    if let Some(desc) = shape.lookup(atom) {
                        let val = cur_obj.get_slot(desc.slot as usize);
                        if desc.attrs.is_accessor() {
                            if let Some(ah) = val.as_object()
                                && let ObjectKind::Accessor(acc) =
                                    &self.ctx.heap.get_object(ah)?.kind
                            {
                                let g = acc.getter;
                                return if let Some(g) = g {
                                    let r = self.invoke_callback(g, obj_val, &[]);
                                    self.handle_callback_err(r, stop_depth)
                                } else {
                                    Ok(Value::UNDEFINED)
                                };
                            }
                            return Ok(Value::UNDEFINED);
                        }
                        if let Ok(slot_u16) = u16::try_from(desc.slot) {
                            if h == oh {
                                self.ctx.tier1.record_get_own(
                                    mod_id,
                                    fn_idx,
                                    site_pc,
                                    recv_shape,
                                    slot_u16,
                                    if recv_is_dict { epoch } else { 0 },
                                );
                            } else if !recv_is_dict {
                                self.ctx.tier1.record_get_proto(
                                    mod_id,
                                    fn_idx,
                                    site_pc,
                                    recv_shape,
                                    h,
                                    cur_obj.shape,
                                    slot_u16,
                                    epoch,
                                );
                            }
                        }
                        return Ok(val);
                    }
                    cur = shape.prototype;
                }
                return Ok(Value::UNDEFINED);
            }
        }
        self.read_prop_value(obj_val, atom, stop_depth)
    }

    fn find_accessor_setter(
        &self,
        obj: ObjectHandle,
        atom: AtomId,
    ) -> Result<Option<Option<Value>>, VmError> {
        let mut cur = Some(obj);
        let mut guard = 0usize;
        while let Some(h) = cur {
            if guard > 256 {
                break;
            }
            guard += 1;
            let o = self.ctx.heap.get_object(h)?;
            let shape = self
                .ctx
                .heap
                .shapes
                .get(o.shape)
                .ok_or(VmError::TypeError)?;
            if let Some(desc) = shape.lookup(atom) {
                if desc.attrs.is_accessor() {
                    let slot_v = o.get_slot(desc.slot as usize);
                    let setter = if let Some(ah) = slot_v.as_object()
                        && let ObjectKind::Accessor(acc) = &self.ctx.heap.get_object(ah)?.kind
                    {
                        acc.setter
                    } else {
                        None
                    };
                    return Ok(Some(setter));
                }
                return Ok(None);
            }
            cur = shape.prototype;
        }
        Ok(None)
    }

    #[cfg(feature = "aot-hooks")]
    #[inline(never)]
    pub(crate) fn load_global_cached(
        &mut self,
        atom: AtomId,
        mod_id: u32,
        fn_idx: u32,
        site_pc: usize,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        self.load_global_cached_or_slow(atom, mod_id, fn_idx, site_pc, None, stop_depth, false)
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn store_global_slow(
        &mut self,
        a_idx: usize,
        mod_id: u32,
        fn_idx: u32,
        site_pc: usize,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let g = self.ctx.intrinsics.global_obj;
        let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
        self.frames[top].pc = pc;
        if self.is_strict_fn(mod_id, fn_idx) && !self.ctx.heap.has_property(g, atom)? {
            let name = self
                .ctx
                .atoms
                .get_utf8_lossy(atom)
                .unwrap_or_else(|| String::from("<global>"));
            self.throw_new_error(
                JsErrorKind::ReferenceError,
                &alloc::format!("{name} is not defined"),
                stop_depth,
            )?;
            return Ok(true);
        }
        self.write_prop_inner(
            g,
            atom,
            self.acc,
            mod_id,
            fn_idx,
            site_pc,
            Some(a_idx),
            stop_depth,
            false,
        )?;
        Ok(self.frames.len() - 1 != top || self.frames[top].pc != pc)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn load_global_cached_or_slow(
        &mut self,
        atom: AtomId,
        mod_id: u32,
        fn_idx: u32,
        site_pc: usize,
        a_idx: Option<usize>,
        stop_depth: usize,
        skip_ic_lookup: bool,
    ) -> Result<Value, VmError> {
        let g_oh = self.ctx.intrinsics.global_obj;
        let g_val = Value::from_object(g_oh);
        if self.is_proxy(g_oh) {
            if !self.proxy_has(g_oh, atom, stop_depth)? {
                let name = self
                    .ctx
                    .atoms
                    .get_utf8_lossy(atom)
                    .unwrap_or_else(|| String::from("<global>"));
                self.throw_new_error(
                    JsErrorKind::ReferenceError,
                    &alloc::format!("{name} is not defined"),
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            return self.proxy_get(g_oh, atom, g_val, stop_depth);
        }
        let g_obj = self.ctx.heap.get_object(g_oh)?;
        let recv_shape = g_obj.shape;
        let recv_is_ordinary = matches!(g_obj.kind, ObjectKind::Ordinary);
        let recv_is_dict = self
            .ctx
            .heap
            .shapes
            .get(recv_shape)
            .is_some_and(|s| s.is_dictionary);
        let epoch = self.ctx.heap.proto_epoch();
        if !skip_ic_lookup
            && a_idx.is_none()
            && !NANO
            && self.ctx.tier1.has_ic_capacity()
            && let Some(hit) = self
                .ctx
                .tier1
                .lookup_get(mod_id, fn_idx, site_pc, recv_shape, epoch)
        {
            match hit {
                tier1::GetIcHit::Own(slot) => {
                    return Ok(self.ctx.heap.get_object(g_oh)?.get_slot(slot));
                }
                tier1::GetIcHit::Proto {
                    holder,
                    holder_shape,
                    slot,
                } => {
                    let hobj = self.ctx.heap.get_object(holder)?;
                    if hobj.shape == holder_shape {
                        return Ok(hobj.get_slot(slot));
                    }
                }
            }
        }
        let mut cur = Some(g_oh);
        let mut guard = 0usize;
        while let Some(h) = cur {
            if guard > 256 {
                break;
            }
            guard += 1;
            let cur_obj = self.ctx.heap.get_object(h)?;
            let shape = self
                .ctx
                .heap
                .shapes
                .get(cur_obj.shape)
                .ok_or(VmError::TypeError)?;
            if let Some(desc) = shape.lookup(atom) {
                let val = cur_obj.get_slot(desc.slot as usize);
                if desc.attrs.is_accessor() {
                    if let Some(ah) = val.as_object()
                        && let ObjectKind::Accessor(acc) = &self.ctx.heap.get_object(ah)?.kind
                    {
                        let g = acc.getter;
                        return if let Some(g) = g {
                            let r = self.invoke_callback(g, g_val, &[]);
                            self.handle_callback_err(r, stop_depth)
                        } else {
                            Ok(Value::UNDEFINED)
                        };
                    }
                    return Ok(Value::UNDEFINED);
                }
                let cur_shape = cur_obj.shape;
                let cached_in_module = h == g_oh && recv_is_ordinary && a_idx.is_some();
                if cached_in_module && let Some(ai) = a_idx {
                    let slot = desc.slot as usize;
                    let writable = desc.attrs.is_writable();
                    self.record_global_slot(mod_id, ai, recv_shape, epoch, slot, writable);
                }
                if !cached_in_module
                    && !NANO
                    && self.ctx.tier1.has_ic_capacity()
                    && let Ok(slot_u16) = u16::try_from(desc.slot)
                {
                    if h == g_oh {
                        self.ctx.tier1.record_get_own(
                            mod_id,
                            fn_idx,
                            site_pc,
                            recv_shape,
                            slot_u16,
                            if recv_is_dict { epoch } else { 0 },
                        );
                    } else if !recv_is_dict {
                        self.ctx.tier1.record_get_proto(
                            mod_id, fn_idx, site_pc, recv_shape, h, cur_shape, slot_u16, epoch,
                        );
                    }
                }
                return Ok(val);
            }
            cur = shape.prototype;
        }
        let name = self
            .ctx
            .atoms
            .get_utf8_lossy(atom)
            .unwrap_or_else(|| String::from("<global>"));
        self.throw_new_error(
            JsErrorKind::ReferenceError,
            &alloc::format!("{name} is not defined"),
            stop_depth,
        )?;
        Ok(Value::UNDEFINED)
    }

    pub(crate) fn set_array_length(
        &mut self,
        obj: ObjectHandle,
        val: Value,
        is_strict: bool,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let number_len = match self.coerce_number(val, stop_depth) {
            Ok(n) => n,
            Err(e) => {
                if self.handle_callback_err(Err(e), stop_depth).is_err() {
                    return Err(VmError::TypeError);
                }
                return Ok(false);
            }
        };
        if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
            return Ok(false);
        }
        let new_len = negu_runtime::to_uint32_bits(number_len);
        if !number_len.is_finite() || number_len != (new_len as f64) {
            self.throw_new_error(JsErrorKind::RangeError, "Invalid array length", stop_depth)?;
            return Ok(false);
        }
        let ok = self.ctx.heap.array_set_length(
            obj,
            new_len as usize,
            &self.ctx.atoms,
            &vm_roots!(self),
        )?;
        if !ok && is_strict {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot assign to read only property 'length' or delete non-configurable element",
                stop_depth,
            )?;
        }
        Ok(ok)
    }

    #[allow(clippy::too_many_arguments)]
    fn write_prop_cached(
        &mut self,
        obj: ObjectHandle,
        atom: AtomId,
        val: Value,
        mod_id: u32,
        fn_idx: u32,
        site_pc: usize,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        self.write_prop_inner(
            obj, atom, val, mod_id, fn_idx, site_pc, None, stop_depth, false,
        )
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn write_prop_inner(
        &mut self,
        obj: ObjectHandle,
        atom: AtomId,
        val: Value,
        mod_id: u32,
        fn_idx: u32,
        site_pc: usize,
        global_a_idx: Option<usize>,
        stop_depth: usize,
        skip_ic_lookup: bool,
    ) -> Result<(), VmError> {
        let is_strict = self.is_strict_fn(mod_id, fn_idx);
        if self.is_proxy(obj) {
            let ok = self.proxy_set(obj, atom, val, Value::from_object(obj), stop_depth)?;
            if !ok && is_strict {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Proxy set trap returned falsish",
                    stop_depth,
                )?;
            }
            return Ok(());
        }
        if self.host_object_meta(obj).is_some()
            && let Some(accepted) = self.host_object_set_key(obj, atom, val, stop_depth)?
        {
            if !accepted && is_strict {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot assign to read only property or non-extensible object",
                    stop_depth,
                )?;
            }
            return Ok(());
        }
        if atom == well_known::LENGTH
            && matches!(self.ctx.heap.get_object(obj)?.kind, ObjectKind::Array(_))
        {
            let _ = self.set_array_length(obj, val, is_strict, stop_depth)?;
            return Ok(());
        }
        if let Some(brand) = self.private_brand_atom(atom) {
            let has_own = self.ctx.heap.has_own_property(obj, atom)?;
            if has_own {
                if let Some(setter_opt) = self.find_accessor_setter(obj, atom)? {
                    if let Some(setter) = setter_opt {
                        let r = self.invoke_callback(setter, Value::from_object(obj), &[val]);
                        let _ = self.handle_callback_err(r, stop_depth)?;
                    }
                    return Ok(());
                }
                self.ctx
                    .heap
                    .set_property(obj, atom, val, &vm_roots!(self))?;
                return Ok(());
            }
            if self.ctx.heap.has_own_property(obj, brand)?
                && let Some(setter_opt) = self.find_accessor_setter(obj, atom)?
            {
                if let Some(setter) = setter_opt {
                    let r = self.invoke_callback(setter, Value::from_object(obj), &[val]);
                    let _ = self.handle_callback_err(r, stop_depth)?;
                }
                return Ok(());
            }
            self.throw_new_error(
                JsErrorKind::TypeError,
                "no se puede asignar miembro privado inexistente",
                stop_depth,
            )?;
            return Ok(());
        }
        if let Some(setter_opt) = self.find_accessor_setter(obj, atom)? {
            if let Some(setter) = setter_opt {
                let r = self.invoke_callback(setter, Value::from_object(obj), &[val]);
                let _ = self.handle_callback_err(r, stop_depth)?;
            } else if is_strict {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot set property with only a getter",
                    stop_depth,
                )?;
            }
            return Ok(());
        }
        let is_global_ordinary = obj == self.ctx.intrinsics.global_obj
            && matches!(self.ctx.heap.get_object(obj)?.kind, ObjectKind::Ordinary);
        if (!NANO && self.ctx.tier1.has_ic_capacity())
            || (is_global_ordinary && global_a_idx.is_some())
        {
            let (recv_shape, is_fast_kind, is_proto, extensible) = {
                let o = self.ctx.heap.get_object(obj)?;
                let fast = matches!(
                    o.kind,
                    ObjectKind::Ordinary | ObjectKind::Array(_) | ObjectKind::Function(_)
                );
                (o.shape, fast, o.is_proto(), o.is_extensible())
            };
            if is_fast_kind && !is_proto {
                if !skip_ic_lookup
                    && !(is_global_ordinary && global_a_idx.is_some())
                    && !NANO
                    && self.ctx.tier1.has_ic_capacity()
                    && let Some(hit) = self.ctx.tier1.lookup_set(
                        mod_id,
                        fn_idx,
                        site_pc,
                        recv_shape,
                        self.ctx.heap.proto_epoch(),
                    )
                {
                    match hit {
                        tier1::SetIcHit::Own(slot) => {
                            self.ctx.heap.write_barrier(obj, val);
                            let added = self.ctx.heap.get_object_mut(obj)?.set_slot(slot, val)?;
                            if added == 0 {
                                return Ok(());
                            }
                        }
                        tier1::SetIcHit::Transition { to_shape, slot } => {
                            if extensible {
                                if slot < negu_runtime::INLINE_SLOTS {
                                    self.ctx.heap.write_barrier(obj, val);
                                    let o = self.ctx.heap.get_object_mut(obj)?;
                                    o.shape = to_shape;
                                    o.inline_slots[slot] = val;
                                    return Ok(());
                                }
                                self.inline_store_overflow_transition(obj, to_shape, slot, val)?;
                                return Ok(());
                            }
                        }
                    }
                }
                let prev_epoch = self.ctx.heap.proto_epoch();
                let ok = self.ctx.heap.set_property_attrs_checked(
                    obj,
                    atom,
                    val,
                    negu_runtime::PropertyAttrs::DATA_DEFAULT,
                    &vm_roots!(self),
                )?;
                if !ok {
                    if is_strict {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Cannot assign to read only property or non-extensible object",
                            stop_depth,
                        )?;
                    }
                    return Ok(());
                }
                let after_obj = self.ctx.heap.get_object(obj)?;
                let after_shape = after_obj.shape;
                if let Some(desc) = self
                    .ctx
                    .heap
                    .shapes
                    .get(after_shape)
                    .and_then(|s| s.lookup(atom))
                    && desc.attrs.is_writable()
                    && !desc.attrs.is_accessor()
                {
                    let epoch = self.ctx.heap.proto_epoch();
                    let cached_in_module = is_global_ordinary && global_a_idx.is_some();
                    if cached_in_module
                        && after_shape == recv_shape
                        && epoch == prev_epoch
                        && let Some(ai) = global_a_idx
                    {
                        self.record_global_slot(
                            mod_id,
                            ai,
                            after_shape,
                            epoch,
                            desc.slot as usize,
                            true,
                        );
                    }
                    if !cached_in_module
                        && !NANO
                        && self.ctx.tier1.has_ic_capacity()
                        && let Ok(slot_u16) = u16::try_from(desc.slot)
                    {
                        if after_shape == recv_shape {
                            self.ctx.tier1.record_set_own(
                                mod_id,
                                fn_idx,
                                site_pc,
                                recv_shape,
                                slot_u16,
                                if self
                                    .ctx
                                    .heap
                                    .shapes
                                    .get(recv_shape)
                                    .is_some_and(|s| s.is_dictionary)
                                {
                                    epoch
                                } else {
                                    0
                                },
                            );
                        } else if !self
                            .ctx
                            .heap
                            .shapes
                            .get(after_shape)
                            .is_some_and(|s| s.is_dictionary)
                        {
                            self.ctx.tier1.record_set_transition(
                                mod_id,
                                fn_idx,
                                site_pc,
                                recv_shape,
                                after_shape,
                                slot_u16,
                                epoch,
                            );
                        }
                    }
                }
                return Ok(());
            }
        }
        let ok = self.ctx.heap.set_property_attrs_checked(
            obj,
            atom,
            val,
            negu_runtime::PropertyAttrs::DATA_DEFAULT,
            &vm_roots!(self),
        )?;
        if !ok && is_strict {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot assign to read only property or non-extensible object",
                stop_depth,
            )?;
        }
        Ok(())
    }

    #[inline(never)]
    fn read_prop_value(
        &mut self,
        obj_val: Value,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        self.read_prop_value_inner(obj_val, atom, stop_depth, true)
    }

    #[inline(never)]
    fn read_prop_value_no_host(
        &mut self,
        obj_val: Value,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        self.read_prop_value_inner(obj_val, atom, stop_depth, false)
    }

    #[inline(never)]
    fn read_prop_value_inner(
        &mut self,
        obj_val: Value,
        atom: AtomId,
        stop_depth: usize,
        allow_host: bool,
    ) -> Result<Value, VmError> {
        if let Some(sh) = obj_val.as_string() {
            if atom == well_known::LENGTH {
                let len = self.ctx.heap.string_len(sh)?;
                return Ok(Value::from_f64(len as f64));
            }
            if let Some(idx) = parse_canonical_index(&self.ctx.atoms, atom) {
                let unit = self.ctx.heap.flatten_string(sh)?.char_code_at(idx);
                if let Some(u) = unit {
                    let cs = self
                        .ctx
                        .heap
                        .alloc_string(JsString::from_utf16(&[u]), &vm_roots!(self))?;
                    return Ok(Value::from_string(cs));
                }
            }
            return Ok(self
                .ctx
                .heap
                .get_property(self.ctx.intrinsics.string_proto, atom)?);
        }
        if obj_val.is_number() {
            return Ok(self
                .ctx
                .heap
                .get_property(self.ctx.intrinsics.number_proto, atom)?);
        }
        if obj_val.is_bool() {
            return Ok(self
                .ctx
                .heap
                .get_property(self.ctx.intrinsics.boolean_proto, atom)?);
        }
        if obj_val.is_symbol() {
            return Ok(self
                .ctx
                .heap
                .get_property(self.ctx.intrinsics.modern()?.symbol_proto, atom)?);
        }
        if obj_val.is_bigint() {
            return Ok(self
                .ctx
                .heap
                .get_property(self.ctx.intrinsics.modern()?.bigint_proto, atom)?);
        }
        let Some(oh) = obj_val.as_object() else {
            return Err(VmError::TypeError);
        };
        if self.is_proxy(oh) {
            return self.proxy_get(oh, atom, obj_val, stop_depth);
        }
        if allow_host
            && self.host_object_meta(oh).is_some()
            && let Some(v) = self.host_object_get_key(oh, atom, stop_depth)?
        {
            return Ok(v);
        }
        if let Some(brand) = self.private_brand_atom(atom) {
            let has_own = self.ctx.heap.has_own_property(oh, atom)?;
            let has_brand = self.ctx.heap.has_own_property(oh, brand)?;
            if !has_own && !has_brand {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "miembro privado inexistente en receptor",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            if !has_own && !self.ctx.heap.has_property(oh, atom)? {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "miembro privado inexistente en receptor",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
        }
        if atom == well_known::LENGTH {
            match &self.ctx.heap.get_object(oh)?.kind {
                ObjectKind::Array(_) => {
                    return Ok(Value::from_f64(self.ctx.heap.array_len(oh)? as f64));
                }
                ObjectKind::PrimitiveWrapper(v) => {
                    if let Some(sh) = v.as_string() {
                        return Ok(Value::from_f64(self.ctx.heap.string_len(sh)? as f64));
                    }
                }
                _ => {}
            }
        }
        if let Some(idx) = parse_canonical_index(&self.ctx.atoms, atom) {
            let prim_str = match &self.ctx.heap.get_object(oh)?.kind {
                ObjectKind::TypedArray(_) if !NANO => return self.typed_array_get(oh, idx),
                ObjectKind::Array(_) => {
                    if !self.ctx.heap.has_own_property(oh, atom)?
                        && idx < self.ctx.heap.array_len(oh)?
                    {
                        let v = self.ctx.heap.array_get(oh, idx)?;
                        if !v.is_hole() {
                            return Ok(v);
                        }
                    }
                    None
                }
                ObjectKind::PrimitiveWrapper(v) => v.as_string(),
                _ => None,
            };
            if let Some(sh) = prim_str
                && let Some(u) = self.ctx.heap.flatten_string(sh)?.char_code_at(idx)
            {
                let cs = self
                    .ctx
                    .heap
                    .alloc_string(JsString::from_utf16(&[u]), &vm_roots!(self))?;
                return Ok(Value::from_string(cs));
            }
        }
        let mut cur = Some(oh);
        let mut guard = 0usize;
        while let Some(h) = cur {
            if guard > 256 {
                break;
            }
            guard += 1;
            let o = self.ctx.heap.get_object(h)?;
            let shape = self
                .ctx
                .heap
                .shapes
                .get(o.shape)
                .ok_or(VmError::TypeError)?;
            if let Some(desc) = shape.lookup(atom) {
                let v = o.get_slot(desc.slot as usize);
                if desc.attrs.is_accessor() {
                    if let Some(ah) = v.as_object()
                        && let ObjectKind::Accessor(acc) = &self.ctx.heap.get_object(ah)?.kind
                    {
                        let g = acc.getter;
                        return if let Some(g) = g {
                            let r = self.invoke_callback(g, obj_val, &[]);
                            self.handle_callback_err(r, stop_depth)
                        } else {
                            Ok(Value::UNDEFINED)
                        };
                    }
                    return Ok(Value::UNDEFINED);
                }
                return Ok(v);
            }
            cur = shape.prototype;
        }
        Ok(Value::UNDEFINED)
    }

    #[cold]
    #[inline(never)]
    fn inline_store_overflow_transition(
        &mut self,
        h: ObjectHandle,
        to_shape: negu_runtime::ShapeId,
        slot: usize,
        val: Value,
    ) -> Result<(), VmError> {
        self.ctx
            .heap
            .set_slot_transition(h, to_shape, slot, val, &vm_roots!(self))?;
        Ok(())
    }

    #[inline]
    fn inline_store(
        &mut self,
        h: ObjectHandle,
        module: u32,
        function: u32,
        pc: usize,
        val: Value,
        global: bool,
    ) -> Result<bool, VmError> {
        let epoch = self.ctx.heap.proto_epoch();
        let overflow_tx = {
            let o = self.ctx.heap.get_object_mut(h)?;
            if o.is_proto()
                || !global
                    && !matches!(
                        o.kind,
                        ObjectKind::Ordinary | ObjectKind::Array(_) | ObjectKind::Function(_)
                    )
            {
                return Ok(false);
            }
            let hit = self
                .ctx
                .tier1
                .lookup_set(module, function, pc, o.shape, epoch);
            match hit {
                Some(tier1::SetIcHit::Own(slot)) => {
                    if slot < negu_runtime::INLINE_SLOTS {
                        o.inline_slots[slot] = val;
                    } else if let Some(v) = o
                        .overflow
                        .as_mut()
                        .and_then(|v| v.get_mut(slot - negu_runtime::INLINE_SLOTS))
                    {
                        *v = val;
                    } else {
                        return Ok(false);
                    }
                    None
                }
                Some(tier1::SetIcHit::Transition { to_shape, slot })
                    if !global && o.is_extensible() =>
                {
                    if slot >= negu_runtime::INLINE_SLOTS {
                        Some((to_shape, slot))
                    } else {
                        o.shape = to_shape;
                        o.inline_slots[slot] = val;
                        None
                    }
                }
                _ => return Ok(false),
            }
        };
        if let Some((to_shape, slot)) = overflow_tx {
            self.inline_store_overflow_transition(h, to_shape, slot, val)?;
        } else {
            #[cfg(feature = "gc-cohort-stats")]
            self.ctx.heap.write_barrier(h, val);
        }
        Ok(true)
    }
    #[inline]
    fn frame_extra(&self, idx: usize) -> Option<&FrameExtra> {
        if (self.frames.get(idx)?.flags & FRAME_HAS_EXTRA) == 0 {
            return None;
        }
        self.frame_extras
            .iter()
            .rev()
            .find(|(i, _)| *i == idx)
            .map(|(_, e)| e)
    }

    #[inline]
    fn frame_extra_mut(&mut self, idx: usize) -> &mut FrameExtra {
        self.frames[idx].flags |= FRAME_HAS_EXTRA;
        if let Some(pos) = self.frame_extras.iter().position(|(i, _)| *i == idx) {
            return &mut self.frame_extras[pos].1;
        }
        let pos = self.frame_extras.partition_point(|(i, _)| *i < idx);
        self.frame_extras.insert(pos, (idx, FrameExtra::default()));
        &mut self.frame_extras[pos].1
    }

    #[inline]
    fn pop_frame_extra(&mut self, idx: usize) -> Option<FrameExtra> {
        if let Some((last_idx, _)) = self.frame_extras.last()
            && *last_idx == idx
        {
            return self.frame_extras.pop().map(|(_, e)| e);
        }
        let pos = self.frame_extras.iter().position(|(i, _)| *i == idx)?;
        Some(self.frame_extras.remove(pos).1)
    }

    #[inline]
    fn frame_extra_mut_if_present_pending(&mut self, idx: usize) -> Option<PendingCompletion> {
        if (self.frames.get(idx)?.flags & FRAME_HAS_EXTRA) == 0 {
            return None;
        }
        let pos = self.frame_extras.iter().position(|(i, _)| *i == idx)?;
        self.frame_extras[pos].1.pending.take()
    }

    #[inline]
    fn truncate_frame_extras(&mut self, new_len: usize) {
        while self.frame_extras.last().is_some_and(|(i, _)| *i >= new_len) {
            self.frame_extras.pop();
        }
    }

    #[cold]
    #[inline(never)]
    fn finish_ret_slow(
        &mut self,
        popped: CallFrame,
        popped_idx: usize,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        self.reg_top = popped.reg_base;
        let extra = if (popped.flags & FRAME_HAS_EXTRA) != 0 {
            self.pop_frame_extra(popped_idx)
        } else {
            None
        };
        if let Some(gh) = extra.as_ref().and_then(|e| e.generator_obj)
            && let Ok(ObjectKind::Generator(gd)) =
                self.ctx.heap.get_object_mut(gh).map(|o| &mut o.kind)
        {
            gd.state = negu_gc::GeneratorState::Completed;
        }
        if (popped.flags & FRAME_IS_DERIVED_CTOR) != 0 {
            if !self.acc.is_object() {
                if self.acc.is_hole() || (self.acc.is_undefined() && popped.this_val.is_hole()) {
                    self.throw_new_error(
                        JsErrorKind::ReferenceError,
                        "Must call super constructor in derived class before returning",
                        stop_depth,
                    )?;
                } else if !self.acc.is_undefined() {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Derived constructors may only return object or undefined",
                        stop_depth,
                    )?;
                } else {
                    self.acc = popped.this_val;
                }
            }
        } else if let Some(co) = extra.as_ref().and_then(|e| e.construct_obj)
            && !self.acc.is_object()
        {
            self.acc = Value::from_object(co);
        }
        if self.frames.len() == stop_depth {
            return Ok(true);
        }
        if let Some(caller_idx) = self.frames.len().checked_sub(1)
            && (self.frames[caller_idx].flags & FRAME_SUPER_PENDING) != 0
        {
            self.frames[caller_idx].flags &= !FRAME_SUPER_PENDING;
            if self.acc.is_object() {
                self.frames[caller_idx].this_val = self.acc;
                if let Some(co) = self.acc.as_object() {
                    self.frames[caller_idx].flags |= FRAME_HAS_CONSTRUCT_OBJ;
                    self.frame_extra_mut(caller_idx).construct_obj = Some(co);
                }
            }
        }
        Ok(false)
    }

    #[inline(never)]
    fn load_arguments(&mut self, top: usize) -> Result<(), VmError> {
        let args_copy = self
            .frame_extra(top)
            .and_then(|e| e.args.clone())
            .unwrap_or_default();
        let obj = self
            .ctx
            .heap
            .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &vm_roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(obj));
        let res = (|| -> Result<(), VmError> {
            for (i, &arg) in args_copy.iter().enumerate() {
                let atom = self.ctx.atoms.intern_str(&alloc::format!("{i}"));
                self.ctx.heap.set_property_attrs(
                    obj,
                    atom,
                    arg,
                    negu_runtime::PropertyAttrs::DATA_DEFAULT,
                    &vm_roots!(self),
                )?;
            }
            self.ctx.heap.set_property_attrs(
                obj,
                well_known::LENGTH,
                Value::from_int32(args_copy.len() as i32),
                negu_runtime::PropertyAttrs::NON_ENUM,
                &vm_roots!(self),
            )?;
            if !NANO && let Ok(m) = self.ctx.intrinsics.modern() {
                let a_iter = self
                    .ctx
                    .atoms
                    .intern_symbol(negu_builtins::layer2::sym::ITERATOR);
                self.ctx.heap.set_property_attrs(
                    obj,
                    a_iter,
                    Value::from_object(m.array_values_fn),
                    negu_runtime::PropertyAttrs::NON_ENUM,
                    &vm_roots!(self),
                )?;
            }
            Ok(())
        })();
        self.ctx.roots.close_scope(scope);
        res?;
        self.acc = Value::from_object(obj);
        Ok(())
    }
    #[inline(never)]
    fn run_until_depth(&mut self, stop_depth: usize) -> Result<Value, VmError> {
        if self.ctx.has_step_hooks() {
            self.dispatch_until::<true>(stop_depth, |_, _, _, _, _| false)
        } else {
            self.dispatch_until::<false>(stop_depth, |_, _, _, _, _| false)
        }
    }

    #[cold]
    #[inline(never)]
    fn run_step_hooks(&mut self, mod_id: u32, fn_idx: u32, pc: usize) -> Result<bool, VmError> {
        #[cfg(feature = "debug")]
        if let Some(dbg) = self.ctx.debug_state.as_mut()
            && let Some(hook) = dbg.debug_hook.as_mut()
        {
            let top = self.frames.len() - 1;
            let reg_base = self.frames[top].reg_base;
            let frame = debug::DebugFrame {
                heap: &self.ctx.heap,
                source_map: dbg.source_maps.get(&mod_id),
                locals_info: dbg
                    .debug_locals
                    .get(&mod_id)
                    .and_then(|l| l.fn_locals.get(fn_idx as usize))
                    .map(Vec::as_slice),
                module_id: mod_id,
                function: fn_idx,
                pc,
                depth: self.frames.len(),
                module: &self.ctx.modules[mod_id as usize].module,
                registers: &self.regs[reg_base..reg_base + self.frames[top].frame_size as usize],
                accumulator: self.acc,
            };
            if hook(frame).is_break() {
                return Ok(true);
            }
        }
        if let Some(prof) = self.ctx.alloc_profiler.as_ref() {
            prof.borrow_mut().current_site = Some((mod_id, fn_idx, pc));
        }
        Ok(false)
    }

    #[cold]
    #[inline(never)]
    fn on_periodic_check(
        &mut self,
        budget: usize,
        top: usize,
        mod_id: u32,
        fn_idx: u32,
        pc: usize,
        step_hooks: &mut bool,
    ) -> Result<bool, VmError> {
        self.budget = budget;
        self.check_interrupt()?;
        let mut coop_pause = false;
        if self.ctx.tool_control.has_pending() {
            let req = self.ctx.tool_control.take_pending();
            if (req & context::TOOL_REQ_DETACH_OBSERVER) != 0 {
                self.ctx.clear_observer();
            }
            #[cfg(feature = "debug")]
            if (req & context::TOOL_REQ_DETACH_DEBUG) != 0 {
                self.ctx.clear_debug_hook();
            }
            if (req & context::TOOL_REQ_DISABLE_ALLOC_PROF) != 0 {
                self.ctx.set_alloc_profiling(false);
            }
            *step_hooks = self.ctx.has_step_hooks();
            if (req & context::TOOL_REQ_PAUSE) != 0 {
                coop_pause = true;
            }
        }
        if self.ctx.observer.is_some() && self.ctx.sample_interval > 0 {
            self.sample_ctr = self.sample_ctr.wrapping_add(256);
            if self.sample_ctr >= self.ctx.sample_interval {
                self.sample_ctr = 0;
                if let Some(obs) = self.ctx.observer.as_ref() {
                    obs.borrow_mut().on_sample(mod_id, fn_idx, pc);
                }
            }
        }
        if budget == 0 {
            self.frames[top].pc = pc;
            return Err(VmError::BudgetExceeded);
        }
        Ok(coop_pause)
    }

    #[cold]
    #[inline(never)]
    fn throw_hot_err(
        &mut self,
        kind: JsErrorKind,
        msg: &str,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        self.frames[top].pc = pc;
        self.throw_new_error(kind, msg, stop_depth)?;
        Ok(())
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn dispatch_wide(
        &mut self,
        top: usize,
        mod_id: u32,
        fn_idx: u32,
        reg_base: usize,
        stop_depth: usize,
        site_pc: usize,
        pc: &mut usize,
    ) -> Result<ColdOutcome, VmError> {
        let (code_start, code_end) = {
            let fd = &self.ctx.modules[mod_id as usize].module.functions()[fn_idx as usize];
            (
                fd.code_offset as usize,
                (fd.code_offset + fd.code_len) as usize,
            )
        };
        let code = &self.ctx.modules[mod_id as usize].module.code()[code_start..code_end];
        let opcode = read_u8(code, pc)?;
        let mut reload_frame = false;
        match opcode {
            op::LDK => {
                let k = read_u32_w(code, pc, true)? as usize;
                let loaded = &self.ctx.modules[mod_id as usize];
                self.acc = match loaded.module.constants()[k] {
                    Constant::Undefined => Value::UNDEFINED,
                    Constant::Null => Value::NULL,
                    Constant::Bool(b) => Value::from_bool(b),
                    Constant::Int32(n) => Value::from_int32(n),
                    Constant::Float64(bits) => Value::from_f64(f64::from_bits(bits)),
                    Constant::String(_) => Value::from_string(
                        loaded.string_consts[k].ok_or_else(invalid_bytecode_err)?,
                    ),
                    Constant::BigInt(_) => Value::from_bigint(
                        loaded
                            .bigint_consts
                            .get(k)
                            .copied()
                            .flatten()
                            .ok_or_else(invalid_bytecode_err)?,
                    ),
                    Constant::Function(_) => Value::UNDEFINED,
                };
            }
            op::LDA => {
                let r = reg_base + read_u16_w(code, pc, true)? as usize;
                self.acc = self.regs[r];
            }
            op::STA => {
                let r = reg_base + read_u16_w(code, pc, true)? as usize;
                self.regs[r] = self.acc;
            }
            op::MOV => {
                let dst = reg_base + read_u16_w(code, pc, true)? as usize;
                let src = reg_base + read_u16_w(code, pc, true)? as usize;
                self.regs[dst] = self.regs[src];
            }
            op::LOAD_CELL => {
                let r = reg_base + read_u16_w(code, pc, true)? as usize;
                let cell = self.regs[r].as_object().ok_or_else(type_err)?;
                self.acc = self.ctx.heap.get_upvalue(cell)?;
            }
            op::STORE_CELL => {
                let r = reg_base + read_u16_w(code, pc, true)? as usize;
                let cell = self.regs[r].as_object().ok_or_else(type_err)?;
                self.ctx.heap.set_upvalue(cell, self.acc)?;
            }
            op::LOAD_UPVAL => {
                let u = read_u16_w(code, pc, true)? as usize;
                let cl = self.frames[top].closure.ok_or_else(type_err)?;
                let val = self.ctx.heap.get_closure_upvalue(cl, u)?;
                if val.is_uninitialized() {
                    self.throw_hot_err(
                        JsErrorKind::ReferenceError,
                        "no se puede acceder a la variable antes de inicializarla",
                        top,
                        *pc,
                        stop_depth,
                    )?;
                    reload_frame = true;
                } else {
                    self.acc = val;
                }
            }
            op::STORE_UPVAL => {
                let u = read_u16_w(code, pc, true)? as usize;
                let cl = self.frames[top].closure.ok_or_else(type_err)?;
                if !self.ctx.heap.set_closure_upvalue(cl, u, self.acc)? {
                    self.throw_hot_err(
                        JsErrorKind::ReferenceError,
                        "no se puede acceder a la variable antes de inicializarla",
                        top,
                        *pc,
                        stop_depth,
                    )?;
                    reload_frame = true;
                }
            }
            op::LOAD_GLOBAL => {
                let a_idx = read_u32_w(code, pc, true)? as usize;
                let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
                self.frames[top].pc = *pc;
                self.acc = self.load_global_cached_or_slow(
                    atom,
                    mod_id,
                    fn_idx,
                    site_pc,
                    Some(a_idx),
                    stop_depth,
                    false,
                )?;
                reload_frame = self.did_unwind(top, *pc);
            }
            op::STORE_GLOBAL => {
                let a_idx = read_u32_w(code, pc, true)? as usize;
                reload_frame =
                    self.store_global_slow(a_idx, mod_id, fn_idx, site_pc, top, *pc, stop_depth)?;
            }
            op::INC | op::DEC => {
                let r_rel = read_u16_w(code, pc, true)? as usize;
                self.frames[top].pc = *pc;
                reload_frame = matches!(
                    self.exec_inc_dec(r_rel, opcode == op::INC, stop_depth)?,
                    Some(ColdOutcome::Reload)
                );
            }
            op::ADD
            | op::SUB
            | op::MUL
            | op::DIV
            | op::REM
            | op::BIT_AND
            | op::BIT_OR
            | op::BIT_XOR
            | op::SHL
            | op::SHR
            | op::USHR
            | op::LT
            | op::LE
            | op::GT
            | op::GE
            | op::EQ
            | op::NE
            | op::STRICT_EQ
            | op::STRICT_NE => {
                let r = reg_base + read_u16_w(code, pc, true)? as usize;
                let lhs = self.regs[r];
                self.frames[top].pc = *pc;
                match opcode {
                    op::ADD => self.slow_add(lhs, self.acc, stop_depth)?,
                    op::SUB | op::MUL | op::DIV | op::REM => {
                        self.slow_num_binop(opcode, lhs, self.acc, stop_depth)?
                    }
                    op::LT | op::LE | op::GT | op::GE => {
                        self.slow_cmp(opcode, lhs, self.acc, stop_depth)?
                    }
                    op::EQ | op::NE => {
                        let eq = self.abstract_eq_eval(lhs, self.acc, stop_depth)?;
                        if !self.did_unwind(top, *pc) {
                            self.acc = Value::from_bool(if opcode == op::EQ { eq } else { !eq });
                        }
                    }
                    op::STRICT_EQ | op::STRICT_NE => {
                        let eq = ops::strict_eq(&self.ctx.heap, lhs, self.acc)?;
                        self.acc = Value::from_bool(if opcode == op::STRICT_EQ { eq } else { !eq });
                    }
                    _ => self.slow_bitop(opcode, lhs, self.acc, stop_depth)?,
                }
                reload_frame = self.did_unwind(top, *pc);
            }
            op::LT_JMP_FALSE | op::LE_JMP_FALSE | op::GT_JMP_FALSE | op::GE_JMP_FALSE => {
                let r = reg_base + read_u16_w(code, pc, true)? as usize;
                let target = read_u32(code, pc)? as usize;
                let lhs = self.regs[r];
                let cmp = match opcode {
                    op::LT_JMP_FALSE => op::LT,
                    op::LE_JMP_FALSE => op::LE,
                    op::GT_JMP_FALSE => op::GT,
                    _ => op::GE,
                };
                self.frames[top].pc = *pc;
                self.slow_cmp(cmp, lhs, self.acc, stop_depth)?;
                if self.did_unwind(top, *pc) {
                    reload_frame = true;
                } else if !fast_to_bool(self.acc)
                    .unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, self.acc))
                {
                    if !NANO && target < *pc {
                        self.ctx.tier1.record_back_edge();
                    }
                    *pc = target;
                }
            }
            op::GET_PROP => {
                let a_idx = read_u32_w(code, pc, true)? as usize;
                let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
                if self.acc.is_null() || self.acc.is_undefined() {
                    self.throw_hot_err(
                        JsErrorKind::TypeError,
                        "no se puede leer propiedad de null o undefined",
                        top,
                        *pc,
                        stop_depth,
                    )?;
                    reload_frame = true;
                } else {
                    self.frames[top].pc = *pc;
                    self.acc = self.read_prop_value(self.acc, atom, stop_depth)?;
                    reload_frame = self.did_unwind(top, *pc);
                }
            }
            op::SET_PROP => {
                let r_obj = reg_base + read_u16_w(code, pc, true)? as usize;
                let a_idx = read_u32_w(code, pc, true)? as usize;
                let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
                if let Some(obj) = self.regs[r_obj].as_object() {
                    self.frames[top].pc = *pc;
                    self.write_prop_inner(
                        obj, atom, self.acc, mod_id, fn_idx, site_pc, None, stop_depth, false,
                    )?;
                    reload_frame = self.did_unwind(top, *pc);
                } else if self.regs[r_obj].is_null()
                    || self.regs[r_obj].is_undefined()
                    || self.is_strict_fn(mod_id, fn_idx)
                {
                    self.throw_hot_err(
                        JsErrorKind::TypeError,
                        "no se puede asignar propiedad a un valor no objeto",
                        top,
                        *pc,
                        stop_depth,
                    )?;
                    reload_frame = true;
                }
            }
            op::GET_ELEM => {
                let r_obj = reg_base + read_u16_w(code, pc, true)? as usize;
                let obj_val = self.regs[r_obj];
                let key = self.acc;
                self.frames[top].pc = *pc;
                self.slow_get_elem(obj_val, key, stop_depth)?;
                reload_frame = self.did_unwind(top, *pc);
            }
            op::SET_ELEM => {
                let r_obj = reg_base + read_u16_w(code, pc, true)? as usize;
                let r_key = reg_base + read_u16_w(code, pc, true)? as usize;
                let obj_val = self.regs[r_obj];
                let key = self.regs[r_key];
                self.frames[top].pc = *pc;
                self.slow_set_elem(obj_val, key, self.acc, stop_depth)?;
                reload_frame = self.did_unwind(top, *pc);
            }
            op::CALL | op::CONSTRUCT => {
                let base = reg_base + read_u16_w(code, pc, true)? as usize;
                let argc = read_u16_w(code, pc, true)? as usize;
                let callee = self.acc;
                self.frames[top].pc = *pc;
                self.push_call_from_regs(
                    callee,
                    Value::UNDEFINED,
                    base,
                    argc,
                    opcode == op::CONSTRUCT,
                    stop_depth,
                )?;
                reload_frame = true;
            }
            op::CALL_METHOD => {
                let r_callee = reg_base + read_u16_w(code, pc, true)? as usize;
                let r_recv = reg_base + read_u16_w(code, pc, true)? as usize;
                let argc = read_u16_w(code, pc, true)? as usize;
                let base = r_recv.checked_add(1).ok_or_else(invalid_bytecode_err)?;
                let args_start = if base == r_callee {
                    base.checked_add(1).ok_or_else(invalid_bytecode_err)?
                } else {
                    r_callee.checked_add(1).ok_or_else(invalid_bytecode_err)?
                };
                let callee = self.regs[r_callee];
                let recv = self.regs[r_recv];
                self.frames[top].pc = *pc;
                self.push_call_from_regs(callee, recv, args_start, argc, false, stop_depth)?;
                reload_frame = true;
            }
            _ => {
                return self.dispatch_cold(
                    StepCtx {
                        opcode,
                        wide: true,
                        top,
                        mod_id,
                        fn_idx,
                        reg_base,
                        stop_depth,
                    },
                    pc,
                );
            }
        }
        Ok(if reload_frame {
            ColdOutcome::Reload
        } else {
            ColdOutcome::Continue
        })
    }

    fn dispatch_until<const HOOKS: bool>(
        &mut self,
        stop_depth: usize,
        mut pause: impl FnMut(u32, u32, usize, usize, bool) -> bool,
    ) -> Result<Value, VmError> {
        let mut top = self.frames.len() - 1;
        let (mut mod_id, mut fn_idx, mut reg_base, mut pc) = {
            let f = &self.frames[top];
            (f.module_id, f.fn_idx, f.reg_base, f.pc)
        };
        let mut cur_mod = Arc::clone(&self.ctx.modules[mod_id as usize].module);
        let mut cur_constants = cur_mod.constants();
        let mut code = {
            let fd = &cur_mod.functions()[fn_idx as usize];
            &cur_mod.code()[fd.code_offset as usize..(fd.code_offset + fd.code_len) as usize]
        };
        let tier1_on = !NANO && self.ctx.tier1.is_enabled();
        let g_oh = self.ctx.intrinsics.global_obj;
        let mut step_hooks = HOOKS && self.ctx.has_step_hooks();
        let mut budget = self.budget;
        let mut acc = self.acc;

        macro_rules! sync_call {
            ($e:expr) => {{
                self.acc = acc;
                self.budget = budget;
                match $e {
                    Ok(v) => {
                        budget = self.budget;
                        acc = self.acc;
                        v
                    }
                    Err(e) => return Err(e),
                }
            }};
        }
        macro_rules! sync_val {
            ($e:expr) => {{
                self.acc = acc;
                self.budget = budget;
                match $e {
                    Ok(v) => {
                        budget = self.budget;
                        v
                    }
                    Err(e) => return Err(e),
                }
            }};
        }
        macro_rules! store_next {
            () => {
                if !HOOKS
                    && (budget & 0xFF) != 0
                    && let Some([op::STA, reg]) = code.get(pc..pc + 2)
                {
                    self.regs[reg_base + *reg as usize] = acc;
                    pc += 2;
                    budget -= 1;
                }
            };
        }
        macro_rules! try_hot_same_mod_call {
            ($callee:expr, $this_val:expr, $args_start:expr, $argc:expr) => {{
                let mut entered = false;
                #[cfg(feature = "aot-hooks")]
                let aot_on = self.ctx.aot_dispatcher.is_some();
                #[cfg(not(feature = "aot-hooks"))]
                let aot_on = false;
                if !aot_on
                    && let Some(oh) = $callee.as_object()
                    && let Ok(obj) = self.ctx.heap.get_object(oh)
                    && let ObjectKind::Function(fd_obj) = &obj.kind
                    && let FunctionTarget::Bytecode {
                        module_id: target_mod,
                        fn_idx: target_fn,
                    } = fd_obj.target
                    && target_mod == mod_id
                    && self.ctx.active_call_depth + self.frames.len() < self.ctx.max_call_depth
                {
                    let fd = &cur_mod.functions()[target_fn as usize];
                    if (fd.flags & (fn_flags::GENERATOR | fn_flags::ASYNC | fn_flags::USES_ARGS))
                        == 0
                    {
                        let frame_size = fd.frame_size as usize;
                        let arity = fd.arity as usize;
                        if let Some(end) = $args_start.checked_add($argc)
                            && end <= self.reg_top
                        {
                            let new_base = self.reg_top;
                            let new_top = new_base + frame_size;
                            if new_top > self.regs.len() {
                                self.regs.resize(new_top, Value::UNDEFINED);
                            }
                            let copy_n = arity.min(frame_size).min($argc);
                            if copy_n > 0 {
                                self.regs
                                    .copy_within($args_start..$args_start + copy_n, new_base);
                            }
                            if copy_n < frame_size {
                                self.regs[new_base + copy_n..new_top].fill(Value::UNDEFINED);
                            }
                            let effective_this =
                                if (fd.flags & (fn_flags::STRICT | fn_flags::ARROW)) == 0
                                    && ($this_val.is_null() || $this_val.is_undefined())
                                {
                                    Value::from_object(g_oh)
                                } else {
                                    $this_val
                                };
                            if !NANO && self.ctx.tier1.counters_enabled() {
                                self.ctx.tier1.record_call(target_mod, target_fn);
                            }
                            self.reg_top = new_top;
                            let new_top_idx = self.frames.len();
                            self.frames.push(CallFrame {
                                module_id: target_mod,
                                fn_idx: target_fn,
                                pc: 0,
                                reg_base: new_base,
                                frame_size: frame_size as u32,
                                closure: Some(oh),
                                this_val: effective_this,
                                flags: 0,
                            });
                            top = new_top_idx;
                            fn_idx = target_fn;
                            reg_base = new_base;
                            pc = 0;
                            code = &cur_mod.code()
                                [fd.code_offset as usize..(fd.code_offset + fd.code_len) as usize];
                            entered = true;
                        }
                    }
                }
                entered
            }};
        }
        macro_rules! fetch_u8 {
            () => {
                match read_u8_opt(code, &mut pc) {
                    Some(v) => v,
                    None => {
                        self.acc = acc;
                        self.budget = budget;
                        return Err(invalid_bytecode_err());
                    }
                }
            };
        }
        macro_rules! fetch_u16 {
            () => {
                match read_u16_opt(code, &mut pc) {
                    Some(v) => v,
                    None => {
                        self.acc = acc;
                        self.budget = budget;
                        return Err(invalid_bytecode_err());
                    }
                }
            };
        }
        macro_rules! fetch_u32 {
            () => {
                match read_u32_opt(code, &mut pc) {
                    Some(v) => v,
                    None => {
                        self.acc = acc;
                        self.budget = budget;
                        return Err(invalid_bytecode_err());
                    }
                }
            };
        }
        macro_rules! reload_frame {
            () => {{
                top = self.frames.len() - 1;
                let f = &self.frames[top];
                if mod_id != f.module_id {
                    mod_id = f.module_id;
                    cur_mod = Arc::clone(&self.ctx.modules[mod_id as usize].module);
                    cur_constants = cur_mod.constants();
                }
                fn_idx = f.fn_idx;
                reg_base = f.reg_base;
                pc = f.pc;
                let fd = &cur_mod.functions()[fn_idx as usize];
                code = &cur_mod.code()
                    [fd.code_offset as usize..(fd.code_offset + fd.code_len) as usize];
                if HOOKS {
                    step_hooks = self.ctx.has_step_hooks();
                }
            }};
        }

        macro_rules! try_leaf {
            () => {{
                #[cfg(feature = "jit-hooks")]
                if !NANO
                    && !HOOKS
                    && !self.ctx.has_step_hooks()
                    && !self.ctx.has_observer()
                    && self.frames[top - 1].flags & FRAME_SUPER_PENDING == 0
                    && let Some(hook) = self.ctx.leaf_hook.as_deref()
                {
                    // El pool puede conservar registros de un marco anterior mayor.
                    self.regs.truncate(self.reg_top);
                    self.acc = acc;
                    self.budget = budget;
                    let result = deopt::dispatch_leaf(
                        self.ctx,
                        &mut self.frames,
                        &mut self.regs,
                        &mut self.acc,
                        &mut self.budget,
                        hook,
                    );
                    self.reg_top = self.regs.len();
                    result?;
                    acc = self.acc;
                    budget = self.budget;
                    reload_frame!();
                }
            }};
        }

        loop {
            'dispatch: loop {
                if (budget & 0xFF) == 0 {
                    self.acc = acc;
                    let coop_pause =
                        self.on_periodic_check(budget, top, mod_id, fn_idx, pc, &mut step_hooks)?;
                    if HOOKS && pause(mod_id, fn_idx, pc, self.frames.len(), coop_pause) {
                        self.frames[top].pc = pc;
                        self.budget = budget;
                        return Ok(acc);
                    }
                    if !HOOKS && step_hooks {
                        self.frames[top].pc = pc;
                        self.budget = budget;
                        return self.dispatch_until::<true>(stop_depth, pause);
                    }
                } else if HOOKS && pause(mod_id, fn_idx, pc, self.frames.len(), false) {
                    self.frames[top].pc = pc;
                    self.acc = acc;
                    self.budget = budget;
                    return Ok(acc);
                }
                if HOOKS && step_hooks && sync_call!(self.run_step_hooks(mod_id, fn_idx, pc)) {
                    self.frames[top].pc = pc;
                    self.acc = acc;
                    self.budget = budget;
                    return Err(VmError::Interrupted);
                }
                budget -= 1;

                let site_pc = pc;
                let opcode = fetch_u8!();

                match opcode {
                    op::WIDE => {
                        match sync_call!(self.dispatch_wide(
                            top, mod_id, fn_idx, reg_base, stop_depth, site_pc, &mut pc
                        )) {
                            ColdOutcome::Continue => {}
                            ColdOutcome::Reload => break 'dispatch,
                            ColdOutcome::Return => {
                                self.acc = acc;
                                self.budget = budget;
                                return Ok(acc);
                            }
                        }
                    }
                    op::LD_UNDEF => acc = Value::UNDEFINED,
                    op::LD_NULL => acc = Value::NULL,
                    op::LD_TRUE => acc = Value::TRUE,
                    op::LD_FALSE => acc = Value::FALSE,
                    op::LD_UNINIT => acc = Value::UNINITIALIZED,
                    op::LD_HOLE => acc = Value::HOLE,
                    op::LD_THIS => {
                        let tv = self.frames[top].this_val;
                        if tv.is_hole() {
                            sync_call!(self.throw_hot_err(
                            JsErrorKind::ReferenceError,
                            "Must call super constructor in derived class before accessing 'this'",
                            top,
                            pc,
                            stop_depth,
                        ));
                            break 'dispatch;
                        } else {
                            acc = tv;
                            store_next!();
                        }
                    }
                    op::LD_NEW_TARGET => {
                        acc = self
                            .frame_extra(top)
                            .map_or(Value::UNDEFINED, |e| e.new_target);
                    }
                    op::LD_ARGS => sync_call!(self.load_arguments(top)),
                    op::LDI8 => {
                        acc = Value::from_int32(fetch_u8!() as i8 as i32);
                    }
                    op::LDK => {
                        let k = fetch_u16!() as usize;
                        acc = match cur_constants[k] {
                            Constant::Undefined => Value::UNDEFINED,
                            Constant::Null => Value::NULL,
                            Constant::Bool(b) => Value::from_bool(b),
                            Constant::Int32(n) => Value::from_int32(n),
                            Constant::Float64(bits) => Value::from_f64(f64::from_bits(bits)),
                            Constant::String(_) => {
                                let Some(h) = self.ctx.modules[mod_id as usize].string_consts[k]
                                else {
                                    self.acc = acc;
                                    self.budget = budget;
                                    return Err(invalid_bytecode_err());
                                };
                                Value::from_string(h)
                            }
                            Constant::BigInt(_) => {
                                let Some(h) = self.ctx.modules[mod_id as usize]
                                    .bigint_consts
                                    .get(k)
                                    .copied()
                                    .flatten()
                                else {
                                    self.acc = acc;
                                    self.budget = budget;
                                    return Err(invalid_bytecode_err());
                                };
                                Value::from_bigint(h)
                            }
                            Constant::Function(_) => Value::UNDEFINED,
                        };
                    }
                    op::LDA => {
                        let r = reg_base + fetch_u8!() as usize;
                        acc = self.regs[r];
                        if !HOOKS
                            && (budget & 0xFF) != 0
                            && let Some(a) = acc.as_int32()
                            && let Some([next_op, imm]) = code.get(pc..pc + 2)
                        {
                            if *next_op == op::SUB_I8
                                && let Some(res) = a.checked_sub(*imm as i8 as i32)
                            {
                                acc = Value::from_int32(res);
                                pc += 2;
                                budget -= 1;
                                store_next!();
                            } else if *next_op == op::ADD_I8
                                && let Some(res) = a.checked_add(*imm as i8 as i32)
                            {
                                acc = Value::from_int32(res);
                                pc += 2;
                                budget -= 1;
                                store_next!();
                            }
                        }
                    }
                    op::STA => {
                        let r = reg_base + fetch_u8!() as usize;
                        self.regs[r] = acc;
                    }
                    op::MOV => {
                        let dst = reg_base + fetch_u8!() as usize;
                        let src = reg_base + fetch_u8!() as usize;
                        self.regs[dst] = self.regs[src];
                    }
                    op::LOAD_GLOBAL => {
                        let a_idx = fetch_u16!() as usize;
                        let loaded = &self.ctx.modules[mod_id as usize];
                        let epoch = self.ctx.heap.proto_epoch();
                        if let Ok(obj) = self.ctx.heap.get_object(g_oh)
                            && matches!(obj.kind, ObjectKind::Ordinary)
                            && obj.shape == loaded.global_cache_shape
                            && epoch == loaded.global_cache_epoch
                            && let Some(&entry) = loaded.global_slots.get(a_idx)
                            && entry != context::GLOBAL_SLOT_UNRESOLVED
                        {
                            acc = obj.get_slot((entry & context::GLOBAL_SLOT_MASK) as usize);
                            if !HOOKS && (budget & 0xFF) != 0 {
                                if let Some([op::STA, reg]) = code.get(pc..pc + 2) {
                                    self.regs[reg_base + *reg as usize] = acc;
                                    pc += 2;
                                    budget -= 1;
                                } else if let Some(mut a) = acc.as_int32() {
                                    if let Some([op::INC, reg]) = code.get(pc..pc + 2)
                                        && let Some(n) = a.checked_add(1)
                                    {
                                        self.regs[reg_base + *reg as usize] = acc;
                                        acc = Value::from_int32(n);
                                        pc += 2;
                                        budget -= 1;
                                        continue 'dispatch;
                                    }
                                    if let Some([op::MUL_I8, imm]) = code.get(pc..pc + 2)
                                        && (*imm as i8) > 0
                                        && let Some(p) = a.checked_mul(*imm as i8 as i32)
                                    {
                                        a = p;
                                        acc = Value::from_int32(a);
                                        pc += 2;
                                        budget -= 1;
                                    }
                                    if (budget & 0xFF) != 0
                                        && let Some([op::ADD_I8, imm]) = code.get(pc..pc + 2)
                                        && let Some(s) = a.checked_add(*imm as i8 as i32)
                                    {
                                        a = s;
                                        acc = Value::from_int32(a);
                                        pc += 2;
                                        budget -= 1;
                                    }
                                    if (budget & 0xFF) != 0
                                        && let Some([op::REM_I8, imm]) = code.get(pc..pc + 2)
                                        && a >= 0
                                        && (*imm as i8) > 0
                                    {
                                        acc = Value::from_int32(a % (*imm as i8 as i32));
                                        pc += 2;
                                        budget -= 1;
                                    }
                                }
                            }
                            continue 'dispatch;
                        }
                        let atom = loaded.atom_map[a_idx];
                        self.frames[top].pc = pc;
                        acc = sync_val!(self.load_global_cached_or_slow(
                            atom,
                            mod_id,
                            fn_idx,
                            site_pc,
                            Some(a_idx),
                            stop_depth,
                            false,
                        ));
                        if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                            break 'dispatch;
                        }
                    }
                    op::STORE_GLOBAL => {
                        let a_idx = fetch_u16!() as usize;
                        let loaded = &self.ctx.modules[mod_id as usize];
                        let epoch = self.ctx.heap.proto_epoch();
                        if epoch == loaded.global_cache_epoch
                            && let Some(&entry) = loaded.global_slots.get(a_idx)
                            && entry != context::GLOBAL_SLOT_UNRESOLVED
                            && (entry & context::GLOBAL_SLOT_WRITABLE) != 0
                        {
                            let slot = (entry & context::GLOBAL_SLOT_MASK) as usize;
                            let cache_shape = loaded.global_cache_shape;
                            let wrote = if let Ok(o) = self.ctx.heap.get_object_mut(g_oh)
                                && matches!(o.kind, ObjectKind::Ordinary)
                                && !o.is_proto()
                                && o.shape == cache_shape
                            {
                                if slot < negu_runtime::INLINE_SLOTS {
                                    o.inline_slots[slot] = acc;
                                    true
                                } else if let Some(v) = o
                                    .overflow
                                    .as_mut()
                                    .and_then(|v| v.get_mut(slot - negu_runtime::INLINE_SLOTS))
                                {
                                    *v = acc;
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            };
                            if wrote {
                                #[cfg(feature = "gc-cohort-stats")]
                                self.ctx.heap.write_barrier(g_oh, acc);
                                continue 'dispatch;
                            }
                        }
                        if sync_call!(
                            self.store_global_slow(
                                a_idx, mod_id, fn_idx, site_pc, top, pc, stop_depth
                            )
                        ) {
                            break 'dispatch;
                        }
                    }
                    op::ADD_I8 => {
                        let imm = fetch_u8!() as i8 as i32;
                        let lhs = acc;
                        if let Some(a) = lhs.as_int32()
                            && let Some(r) = a.checked_add(imm)
                        {
                            acc = Value::from_int32(r);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_add(lhs, Value::from_int32(imm), stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::SUB_I8 => {
                        let imm = fetch_u8!() as i8 as i32;
                        let lhs = acc;
                        if let Some(a) = lhs.as_int32()
                            && let Some(r) = a.checked_sub(imm)
                        {
                            acc = Value::from_int32(r);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_num_binop(
                                op::SUB,
                                lhs,
                                Value::from_int32(imm),
                                stop_depth
                            ));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::MUL_I8 => {
                        let imm = fetch_u8!() as i8 as i32;
                        let lhs = acc;
                        if let Some(a) = lhs.as_int32()
                            && (imm > 0 || !(a == 0 && imm < 0 || imm == 0 && a < 0))
                            && let Some(r) = a.checked_mul(imm)
                        {
                            acc = Value::from_int32(r);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_num_binop(
                                op::MUL,
                                lhs,
                                Value::from_int32(imm),
                                stop_depth
                            ));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::REM_I8 => {
                        let imm = fetch_u8!() as i8 as i32;
                        let lhs = acc;
                        if let Some(a) = lhs.as_int32()
                            && ((a >= 0 && imm > 0)
                                || a.checked_rem(imm).is_some_and(|r| a >= 0 || r != 0))
                        {
                            acc = Value::from_int32(a % imm);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_num_binop(
                                op::REM,
                                lhs,
                                Value::from_int32(imm),
                                stop_depth
                            ));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::LT_JMP_FALSE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let target = fetch_u32!() as usize;
                        let lhs = self.regs[r];
                        let take = if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            let cond = a < b;
                            acc = Value::from_bool(cond);
                            !cond
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::LT, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                            !fast_to_bool(acc)
                                .unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, acc))
                        };
                        if take {
                            if !NANO && target < pc {
                                self.ctx.tier1.record_back_edge();
                            }
                            pc = target;
                        }
                    }
                    op::LE_JMP_FALSE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let target = fetch_u32!() as usize;
                        let lhs = self.regs[r];
                        let take = if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            let cond = a <= b;
                            acc = Value::from_bool(cond);
                            !cond
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::LE, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                            !fast_to_bool(acc)
                                .unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, acc))
                        };
                        if take {
                            if !NANO && target < pc {
                                self.ctx.tier1.record_back_edge();
                            }
                            pc = target;
                        }
                    }
                    op::GT_JMP_FALSE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let target = fetch_u32!() as usize;
                        let lhs = self.regs[r];
                        let take = if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            let cond = a > b;
                            acc = Value::from_bool(cond);
                            !cond
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::GT, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                            !fast_to_bool(acc)
                                .unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, acc))
                        };
                        if take {
                            if !NANO && target < pc {
                                self.ctx.tier1.record_back_edge();
                            }
                            pc = target;
                        }
                    }
                    op::GE_JMP_FALSE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let target = fetch_u32!() as usize;
                        let lhs = self.regs[r];
                        let take = if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            let cond = a >= b;
                            acc = Value::from_bool(cond);
                            !cond
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::GE, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                            !fast_to_bool(acc)
                                .unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, acc))
                        };
                        if take {
                            if !NANO && target < pc {
                                self.ctx.tier1.record_back_edge();
                            }
                            pc = target;
                        }
                    }
                    op::ADD => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32())
                            && let Some(sum) = a.checked_add(b)
                        {
                            acc = Value::from_int32(sum);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_add(lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::SUB => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32())
                            && let Some(diff) = a.checked_sub(b)
                        {
                            acc = Value::from_int32(diff);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_num_binop(op::SUB, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::MUL => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32())
                            && !(a == 0 && b < 0)
                            && !(b == 0 && a < 0)
                            && let Some(prod) = a.checked_mul(b)
                        {
                            acc = Value::from_int32(prod);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_num_binop(op::MUL, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::DIV => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32())
                            && b != 0
                            && !(a == i32::MIN && b == -1)
                            && !(a == 0 && b < 0)
                            && a % b == 0
                        {
                            acc = Value::from_int32(a / b);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_num_binop(op::DIV, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::REM => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32())
                            && b != 0
                            && !(a == i32::MIN && b == -1)
                            && !(a < 0 && a % b == 0)
                        {
                            acc = Value::from_int32(a % b);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_num_binop(op::REM, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::BIT_AND | op::BIT_OR | op::BIT_XOR | op::SHL | op::SHR | op::USHR => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            acc = match opcode {
                                op::BIT_AND => Value::from_int32(a & b),
                                op::BIT_OR => Value::from_int32(a | b),
                                op::BIT_XOR => Value::from_int32(a ^ b),
                                op::SHL => Value::from_int32(a.wrapping_shl(b as u32 & 0x1f)),
                                op::SHR => Value::from_int32(a.wrapping_shr(b as u32 & 0x1f)),
                                _ => {
                                    let v = (a as u32).wrapping_shr(b as u32 & 0x1f);
                                    match i32::try_from(v) {
                                        Ok(i) => Value::from_int32(i),
                                        Err(_) => Value::from_f64(v as f64),
                                    }
                                }
                            };
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_bitop(opcode, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::NEG => {
                        if let Some(a) = acc.as_int32()
                            && a != 0
                            && a != i32::MIN
                        {
                            acc = Value::from_int32(-a);
                        } else if sync_call!(self.slow_neg(acc, top, pc, stop_depth)) {
                            break 'dispatch;
                        }
                    }
                    op::LOAD_CELL => {
                        let r = reg_base + fetch_u8!() as usize;
                        let Some(cell) = self.regs[r].as_object() else {
                            self.acc = acc;
                            self.budget = budget;
                            return Err(type_err());
                        };
                        acc = self.ctx.heap.get_upvalue(cell)?;
                    }
                    op::STORE_CELL => {
                        let r = reg_base + fetch_u8!() as usize;
                        let Some(cell) = self.regs[r].as_object() else {
                            self.acc = acc;
                            self.budget = budget;
                            return Err(type_err());
                        };
                        self.ctx.heap.set_upvalue(cell, acc)?;
                    }
                    op::LOAD_UPVAL => {
                        let u = fetch_u8!() as usize;
                        let Some(cl) = self.frames[top].closure else {
                            self.acc = acc;
                            self.budget = budget;
                            return Err(type_err());
                        };
                        let val = self.ctx.heap.get_closure_upvalue(cl, u)?;
                        if val.is_uninitialized() {
                            sync_call!(self.throw_hot_err(
                                JsErrorKind::ReferenceError,
                                "no se puede acceder a la variable antes de inicializarla",
                                top,
                                pc,
                                stop_depth,
                            ));
                            break 'dispatch;
                        } else {
                            acc = val;
                            store_next!();
                        }
                    }
                    op::STORE_UPVAL => {
                        let u = fetch_u8!() as usize;
                        let Some(cl) = self.frames[top].closure else {
                            self.acc = acc;
                            self.budget = budget;
                            return Err(type_err());
                        };
                        if !self.ctx.heap.set_closure_upvalue(cl, u, acc)? {
                            sync_call!(self.throw_hot_err(
                                JsErrorKind::ReferenceError,
                                "no se puede acceder a la variable antes de inicializarla",
                                top,
                                pc,
                                stop_depth,
                            ));
                            break 'dispatch;
                        }
                    }
                    op::POS if acc.is_number() => {}
                    op::INC => {
                        let r = reg_base + fetch_u8!() as usize;
                        if let Some(i) = acc.as_int32() {
                            self.regs[r] = acc;
                            acc = match i.checked_add(1) {
                                Some(n) => Value::from_int32(n),
                                None => Value::from_f64(i as f64 + 1.0),
                            };
                        } else if let Some(f) = acc.as_number() {
                            self.regs[r] = acc;
                            acc = Value::from_f64(f + 1.0);
                        } else {
                            self.frames[top].pc = pc;
                            let r_rel = r - reg_base;
                            if let Some(out) =
                                sync_call!(self.exec_inc_dec(r_rel, true, stop_depth))
                                && out == ColdOutcome::Reload
                            {
                                break 'dispatch;
                            }
                        }
                    }
                    op::DEC => {
                        let r = reg_base + fetch_u8!() as usize;
                        if let Some(i) = acc.as_int32() {
                            self.regs[r] = acc;
                            acc = match i.checked_sub(1) {
                                Some(n) => Value::from_int32(n),
                                None => Value::from_f64(i as f64 - 1.0),
                            };
                        } else if let Some(f) = acc.as_number() {
                            self.regs[r] = acc;
                            acc = Value::from_f64(f - 1.0);
                        } else {
                            self.frames[top].pc = pc;
                            let r_rel = r - reg_base;
                            if let Some(out) =
                                sync_call!(self.exec_inc_dec(r_rel, false, stop_depth))
                                && out == ColdOutcome::Reload
                            {
                                break 'dispatch;
                            }
                        }
                    }
                    op::LOG_NOT => {
                        acc = Value::from_bool(
                            !fast_to_bool(acc)
                                .unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, acc)),
                        );
                    }
                    op::LT => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            acc = Value::from_bool(a < b);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::LT, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::LE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            acc = Value::from_bool(a <= b);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::LE, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::GT => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            acc = Value::from_bool(a > b);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::GT, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::GE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            acc = Value::from_bool(a >= b);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_cmp(op::GE, lhs, acc, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::EQ => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            acc = Value::from_bool(a == b);
                        } else if lhs.is_object() != acc.is_object() {
                            self.frames[top].pc = pc;
                            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                            let eq = sync_call!(self.abstract_eq_eval(lhs, acc, stop_depth));
                            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                                break 'dispatch;
                            } else {
                                acc = Value::from_bool(eq);
                            }
                        } else {
                            let eq = ops::abstract_eq(&self.ctx.heap, lhs, acc)?;
                            acc = Value::from_bool(eq);
                        }
                    }
                    op::NE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            acc = Value::from_bool(a != b);
                        } else if lhs.is_object() != acc.is_object() {
                            self.frames[top].pc = pc;
                            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                            let eq = sync_call!(self.abstract_eq_eval(lhs, acc, stop_depth));
                            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                                break 'dispatch;
                            } else {
                                acc = Value::from_bool(!eq);
                            }
                        } else {
                            let eq = ops::abstract_eq(&self.ctx.heap, lhs, acc)?;
                            acc = Value::from_bool(!eq);
                        }
                    }
                    op::STRICT_EQ => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        let eq = if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            a == b
                        } else {
                            ops::strict_eq(&self.ctx.heap, lhs, acc)?
                        };
                        acc = Value::from_bool(eq);
                    }
                    op::STRICT_NE => {
                        let r = reg_base + fetch_u8!() as usize;
                        let lhs = self.regs[r];
                        let eq = if let (Some(a), Some(b)) = (lhs.as_int32(), acc.as_int32()) {
                            a == b
                        } else {
                            ops::strict_eq(&self.ctx.heap, lhs, acc)?
                        };
                        acc = Value::from_bool(!eq);
                    }
                    op::JMP => {
                        let target = fetch_u32!() as usize;
                        if !NANO && target < pc {
                            self.ctx.tier1.record_back_edge();
                        }
                        pc = target;
                    }
                    op::JMP_FALSE => {
                        let target = fetch_u32!() as usize;
                        if !fast_to_bool(acc)
                            .unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, acc))
                        {
                            if !NANO && target < pc {
                                self.ctx.tier1.record_back_edge();
                            }
                            pc = target;
                        }
                    }
                    op::JMP_TRUE => {
                        let target = fetch_u32!() as usize;
                        if fast_to_bool(acc).unwrap_or_else(|| ops::to_boolean(&self.ctx.heap, acc))
                        {
                            if !NANO && target < pc {
                                self.ctx.tier1.record_back_edge();
                            }
                            pc = target;
                        }
                    }
                    op::JMP_NULLISH => {
                        let target = fetch_u32!() as usize;
                        if !acc.is_null() && !acc.is_undefined() {
                            pc = target;
                        }
                    }
                    op::GET_PROP => {
                        let a_idx = fetch_u16!() as usize;
                        if acc.is_null() || acc.is_undefined() {
                            sync_call!(self.throw_hot_err(
                                JsErrorKind::TypeError,
                                "no se puede leer propiedad de null o undefined",
                                top,
                                pc,
                                stop_depth,
                            ));
                            break 'dispatch;
                        }
                        let mut skip_ic = false;
                        if let Some(oh) = acc.as_object()
                            && let Ok(obj) = self.ctx.heap.get_object(oh)
                        {
                            let is_fast_kind = matches!(
                                obj.kind,
                                ObjectKind::Ordinary
                                    | ObjectKind::Array(_)
                                    | ObjectKind::Function(_)
                                    | ObjectKind::Map(_)
                                    | ObjectKind::Set(_)
                            );
                            if tier1_on && is_fast_kind {
                                if let Some(hit) = self.ctx.tier1.lookup_get(
                                    mod_id,
                                    fn_idx,
                                    site_pc,
                                    obj.shape,
                                    self.ctx.heap.proto_epoch(),
                                ) {
                                    match hit {
                                        tier1::GetIcHit::Own(slot) => {
                                            acc = obj.get_slot(slot);
                                            store_next!();
                                            continue 'dispatch;
                                        }
                                        tier1::GetIcHit::Proto {
                                            holder,
                                            holder_shape,
                                            slot,
                                        } => {
                                            if let Ok(hobj) = self.ctx.heap.get_object(holder)
                                                && hobj.shape == holder_shape
                                            {
                                                acc = hobj.get_slot(slot);
                                                store_next!();
                                                continue 'dispatch;
                                            }
                                        }
                                    }
                                }
                                let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
                                if atom == well_known::LENGTH
                                    && let ObjectKind::Array(arr) = &obj.kind
                                    && arr.len() <= i32::MAX as usize
                                {
                                    acc = Value::from_int32(arr.len() as i32);
                                    store_next!();
                                    continue 'dispatch;
                                }
                                skip_ic = atom != well_known::LENGTH
                                    && !self.ctx.atoms.is_private_atom(atom);
                                self.frames[top].pc = pc;
                                acc = sync_val!(self.read_prop_cached_inner(
                                    acc, atom, mod_id, fn_idx, site_pc, stop_depth, skip_ic,
                                ));
                                if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                    break 'dispatch;
                                }
                                continue 'dispatch;
                            }
                            let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
                            if atom == well_known::LENGTH
                                && let ObjectKind::Array(arr) = &obj.kind
                                && arr.len() <= i32::MAX as usize
                            {
                                acc = Value::from_int32(arr.len() as i32);
                                store_next!();
                                continue 'dispatch;
                            }
                            if !tier1_on
                                && matches!(obj.kind, ObjectKind::Ordinary)
                                && atom != well_known::LENGTH
                                && !self.ctx.atoms.is_private_atom(atom)
                                && let Some(shape) = self.ctx.heap.shapes.get(obj.shape)
                                && let Some(desc) = shape.lookup(atom)
                                && !desc.attrs.is_accessor()
                            {
                                acc = obj.get_slot(desc.slot as usize);
                                store_next!();
                                continue 'dispatch;
                            }
                            self.frames[top].pc = pc;
                            acc = sync_val!(self.read_prop_cached_inner(
                                acc, atom, mod_id, fn_idx, site_pc, stop_depth, skip_ic,
                            ));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                            continue 'dispatch;
                        }
                        let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
                        self.frames[top].pc = pc;
                        acc = sync_val!(self.read_prop_cached_inner(
                            acc, atom, mod_id, fn_idx, site_pc, stop_depth, skip_ic,
                        ));
                        if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                            break 'dispatch;
                        }
                    }
                    op::SET_PROP => {
                        let r_obj = reg_base + fetch_u8!() as usize;
                        let a_idx = fetch_u16!() as usize;
                        if let Some(obj) = self.regs[r_obj].as_object() {
                            if tier1_on
                                && self.inline_store(obj, mod_id, fn_idx, site_pc, acc, false)?
                            {
                                continue 'dispatch;
                            }
                            let atom = self.ctx.modules[mod_id as usize].atom_map[a_idx];
                            let skip_ic = tier1_on && atom != well_known::LENGTH;
                            self.frames[top].pc = pc;
                            sync_call!(self.write_prop_inner(
                                obj, atom, acc, mod_id, fn_idx, site_pc, None, stop_depth, skip_ic,
                            ));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        } else if self.regs[r_obj].is_null()
                            || self.regs[r_obj].is_undefined()
                            || self.is_strict_fn(mod_id, fn_idx)
                        {
                            sync_call!(self.throw_hot_err(
                                JsErrorKind::TypeError,
                                "no se puede asignar propiedad a un valor no objeto",
                                top,
                                pc,
                                stop_depth,
                            ));
                            break 'dispatch;
                        }
                    }
                    op::NEW_OBJ => {
                        if let Some(h) = self
                            .ctx
                            .heap
                            .try_alloc_ordinary_fast(self.ctx.intrinsics.object_base_shape)
                        {
                            acc = Value::from_object(h);
                            store_next!();
                        } else {
                            self.frames[top].pc = pc;
                            acc = sync_val!(self.alloc_plain_obj_slow());
                        }
                    }
                    op::GET_ELEM => {
                        let r_obj = reg_base + fetch_u8!() as usize;
                        let obj_val = self.regs[r_obj];
                        let key = acc;
                        if let Some(oh) = obj_val.as_object()
                            && let Some(idx) = key.as_int32()
                            && idx >= 0
                            && self.ctx.heap.get_object(oh)?.shape
                                == self.ctx.intrinsics.array_base_shape
                            && let ObjectKind::Array(arr) = &self.ctx.heap.get_object(oh)?.kind
                            && arr.has(idx as usize)
                        {
                            acc = arr.get(idx as usize);
                        } else {
                            self.frames[top].pc = pc;
                            sync_call!(self.slow_get_elem(obj_val, key, stop_depth));
                            if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                                break 'dispatch;
                            }
                        }
                    }
                    op::SET_ELEM => {
                        let r_obj = reg_base + fetch_u8!() as usize;
                        let r_key = reg_base + fetch_u8!() as usize;
                        let obj_val = self.regs[r_obj];
                        let key = self.regs[r_key];
                        if let (Some(h), Some(i)) = (obj_val.as_object(), key.as_int32())
                            && i >= 0
                            && self.ctx.heap.get_object(h)?.shape
                                == self.ctx.intrinsics.array_base_shape
                        {
                            let i = i as usize;
                            self.ctx.heap.write_barrier(h, acc);
                            if let ObjectKind::Array(arr) =
                                &mut self.ctx.heap.get_object_mut(h)?.kind
                            {
                                match arr.as_mut() {
                                    ArrayStorage::UnboxedI32(v)
                                        if i < v.len() && acc.as_int32().is_some() =>
                                    {
                                        v[i] = acc.as_int32().unwrap_or_default();
                                        continue 'dispatch;
                                    }
                                    ArrayStorage::Compact64(v)
                                        if i < v.len() && !v[i].is_hole() =>
                                    {
                                        v[i] = acc;
                                        continue 'dispatch;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        self.frames[top].pc = pc;
                        sync_call!(self.slow_set_elem(obj_val, key, acc, stop_depth));
                        if self.frames.len() - 1 != top || self.frames[top].pc != pc {
                            break 'dispatch;
                        }
                    }
                    op::CALL => {
                        let base = reg_base + fetch_u8!() as usize;
                        let argc = fetch_u8!() as usize;
                        let callee = acc;
                        self.frames[top].pc = pc;
                        if try_hot_same_mod_call!(callee, Value::UNDEFINED, base, argc) {
                            try_leaf!();
                            continue 'dispatch;
                        }
                        sync_call!(self.push_call_from_regs(
                            callee,
                            Value::UNDEFINED,
                            base,
                            argc,
                            false,
                            stop_depth,
                        ));
                        if self.frames.len() == top + 2 {
                            let new_top = top + 1;
                            let f = &self.frames[new_top];
                            if f.module_id == mod_id {
                                top = new_top;
                                fn_idx = f.fn_idx;
                                reg_base = f.reg_base;
                                pc = f.pc;
                                let fd = &cur_mod.functions()[fn_idx as usize];
                                code = &cur_mod.code()[fd.code_offset as usize
                                    ..(fd.code_offset + fd.code_len) as usize];
                                continue 'dispatch;
                            }
                        }
                        break 'dispatch;
                    }
                    op::CALL_METHOD => {
                        let r_callee = reg_base + fetch_u8!() as usize;
                        let r_recv = reg_base + fetch_u8!() as usize;
                        let argc = fetch_u8!() as usize;
                        let Some(base) = r_recv.checked_add(1) else {
                            self.acc = acc;
                            self.budget = budget;
                            return Err(invalid_bytecode_err());
                        };
                        let Some(args_start) = (if base == r_callee {
                            base.checked_add(1)
                        } else {
                            r_callee.checked_add(1)
                        }) else {
                            self.acc = acc;
                            self.budget = budget;
                            return Err(invalid_bytecode_err());
                        };
                        let callee = self.regs[r_callee];
                        let recv = self.regs[r_recv];
                        if let Some(h) = callee.as_object()
                            && let Ok(obj) = self.ctx.heap.get_object(h)
                            && let ObjectKind::Function(fd_obj) = &obj.kind
                        {
                            match fd_obj.target {
                                FunctionTarget::Bytecode {
                                    module_id: target_mod,
                                    fn_idx: target_fn,
                                } if target_mod == mod_id
                                    && {
                                        #[cfg(feature = "aot-hooks")]
                                        {
                                            self.ctx.aot_dispatcher.is_none()
                                        }
                                        #[cfg(not(feature = "aot-hooks"))]
                                        {
                                            true
                                        }
                                    }
                                    && self.ctx.active_call_depth + self.frames.len()
                                        < self.ctx.max_call_depth =>
                                {
                                    let fd = &cur_mod.functions()[target_fn as usize];
                                    if (fd.flags
                                        & (fn_flags::GENERATOR
                                            | fn_flags::ASYNC
                                            | fn_flags::USES_ARGS))
                                        == 0
                                        && let Some(end) = args_start.checked_add(argc)
                                        && end <= self.reg_top
                                    {
                                        let frame_size = fd.frame_size as usize;
                                        let arity = fd.arity as usize;
                                        let new_base = self.reg_top;
                                        let new_top = new_base + frame_size;
                                        if new_top > self.regs.len() {
                                            self.regs.resize(new_top, Value::UNDEFINED);
                                        }
                                        let copy_n = arity.min(frame_size).min(argc);
                                        if copy_n > 0 {
                                            self.regs.copy_within(
                                                args_start..args_start + copy_n,
                                                new_base,
                                            );
                                        }
                                        if copy_n < frame_size {
                                            self.regs[new_base + copy_n..new_top]
                                                .fill(Value::UNDEFINED);
                                        }
                                        let effective_this = if (fd.flags
                                            & (fn_flags::STRICT | fn_flags::ARROW))
                                            == 0
                                            && (recv.is_null() || recv.is_undefined())
                                        {
                                            Value::from_object(g_oh)
                                        } else {
                                            recv
                                        };
                                        if !NANO && self.ctx.tier1.counters_enabled() {
                                            self.ctx.tier1.record_call(target_mod, target_fn);
                                        }
                                        self.frames[top].pc = pc;
                                        self.reg_top = new_top;
                                        let new_top_idx = self.frames.len();
                                        self.frames.push(CallFrame {
                                            module_id: target_mod,
                                            fn_idx: target_fn,
                                            pc: 0,
                                            reg_base: new_base,
                                            frame_size: frame_size as u32,
                                            closure: Some(h),
                                            this_val: effective_this,
                                            flags: 0,
                                        });
                                        top = new_top_idx;
                                        fn_idx = target_fn;
                                        reg_base = new_base;
                                        pc = 0;
                                        code = &cur_mod.code()[fd.code_offset as usize
                                            ..(fd.code_offset + fd.code_len) as usize];
                                        try_leaf!();
                                        continue 'dispatch;
                                    }
                                }
                                FunctionTarget::Native(native::ARRAY_PUSH)
                                    if argc == 1 && args_start < self.reg_top =>
                                {
                                    if let Some(arr_h) = recv.as_object()
                                        && let Some(len) = self.ctx.heap.try_array_push_fast(
                                            arr_h,
                                            self.regs[args_start],
                                            self.ctx.intrinsics.array_base_shape,
                                        )
                                    {
                                        acc = if len <= i32::MAX as usize {
                                            Value::from_int32(len as i32)
                                        } else {
                                            Value::from_f64(len as f64)
                                        };
                                        continue 'dispatch;
                                    }
                                }
                                FunctionTarget::Native(id)
                                    if !NANO
                                        && matches!(
                                            id,
                                            native::MAP_GET
                                                | native::MAP_SET
                                                | native::MAP_HAS
                                                | native::MAP_DELETE
                                                | native::SET_ADD
                                                | native::SET_HAS
                                                | native::SET_DELETE
                                        ) =>
                                {
                                    self.frames[top].pc = pc;
                                    self.acc = acc;
                                    self.budget = budget;
                                    self.check_interrupt()?;
                                    if let Some(result) =
                                        self.collection_call(id, recv, args_start, argc)
                                    {
                                        match result {
                                            Ok(v) => {
                                                acc = v;
                                                continue 'dispatch;
                                            }
                                            Err(e) => {
                                                self.handle_callback_err(Err(e), stop_depth)?;
                                                acc = self.acc;
                                                break 'dispatch;
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        self.frames[top].pc = pc;
                        sync_call!(self.push_call_from_regs(
                            callee, recv, args_start, argc, false, stop_depth
                        ));
                        if self.frames.len() == top + 2 {
                            let new_top = top + 1;
                            let f = &self.frames[new_top];
                            if f.module_id == mod_id {
                                top = new_top;
                                fn_idx = f.fn_idx;
                                reg_base = f.reg_base;
                                pc = f.pc;
                                let fd = &cur_mod.functions()[fn_idx as usize];
                                code = &cur_mod.code()[fd.code_offset as usize
                                    ..(fd.code_offset + fd.code_len) as usize];
                                continue 'dispatch;
                            }
                        }
                        break 'dispatch;
                    }
                    op::CONSTRUCT => {
                        let base = reg_base + fetch_u8!() as usize;
                        let argc = fetch_u8!() as usize;
                        let callee = acc;
                        self.frames[top].pc = pc;
                        sync_call!(self.push_call_from_regs(
                            callee,
                            Value::UNDEFINED,
                            base,
                            argc,
                            true,
                            stop_depth,
                        ));
                        break 'dispatch;
                    }
                    op::RET => {
                        let Some(popped) = self.frames.pop() else {
                            self.acc = acc;
                            self.budget = budget;
                            return Err(invalid_bytecode_err());
                        };
                        if popped.flags == 0 {
                            self.reg_top = popped.reg_base;
                            if self.frames.len() == stop_depth {
                                self.acc = acc;
                                self.budget = budget;
                                return Ok(acc);
                            }
                            let caller_idx = self.frames.len() - 1;
                            let caller = &self.frames[caller_idx];
                            if (caller.flags & FRAME_SUPER_PENDING) == 0 {
                                if caller.module_id == mod_id {
                                    top = caller_idx;
                                    fn_idx = caller.fn_idx;
                                    reg_base = caller.reg_base;
                                    pc = caller.pc;
                                    let fd = &cur_mod.functions()[fn_idx as usize];
                                    code = &cur_mod.code()[fd.code_offset as usize
                                        ..(fd.code_offset + fd.code_len) as usize];
                                    continue 'dispatch;
                                }
                                break 'dispatch;
                            }
                        }
                        let popped_idx = self.frames.len();
                        if sync_call!(self.finish_ret_slow(popped, popped_idx, stop_depth)) {
                            self.acc = acc;
                            self.budget = budget;
                            return Ok(acc);
                        }
                        break 'dispatch;
                    }
                    _ => match sync_call!(self.dispatch_cold(
                        StepCtx {
                            opcode,
                            wide: false,
                            top,
                            mod_id,
                            fn_idx,
                            reg_base,
                            stop_depth,
                        },
                        &mut pc,
                    )) {
                        ColdOutcome::Continue => {}
                        ColdOutcome::Reload => break 'dispatch,
                        ColdOutcome::Return => {
                            self.acc = acc;
                            self.budget = budget;
                            return Ok(acc);
                        }
                    },
                }
            }
            reload_frame!();
        }
    }

    #[cold]
    #[inline(never)]
    fn alloc_plain_obj_slow(&mut self) -> Result<Value, VmError> {
        let h = self
            .ctx
            .heap
            .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &vm_roots!(self))?;
        Ok(Value::from_object(h))
    }

    #[cold]
    #[inline(never)]
    fn slow_neg(
        &mut self,
        val: Value,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        if val.is_object() {
            self.frames[top].pc = pc;
            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
            let p = self.coerce_primitive(val, stdlib1::PrimitiveHint::Number, stop_depth)?;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(true);
            }
            if !NANO && let Some(bh) = p.as_bigint() {
                let neg = self.ctx.heap.get_bigint(bh)?.neg();
                self.acc = val;
                self.acc = Value::from_bigint(self.ctx.heap.alloc_bigint(neg, &vm_roots!(self))?);
            } else {
                self.acc = Value::from_f64(-ops::to_number(&self.ctx.heap, p));
            }
        } else if !NANO && let Some(bh) = val.as_bigint() {
            let neg = self.ctx.heap.get_bigint(bh)?.neg();
            self.acc = val;
            self.acc = Value::from_bigint(self.ctx.heap.alloc_bigint(neg, &vm_roots!(self))?);
        } else {
            self.acc = num_ops::neg(val)
                .unwrap_or_else(|| Value::from_f64(-ops::to_number(&self.ctx.heap, val)));
        }
        Ok(false)
    }

    fn abstract_eq_eval(
        &mut self,
        mut lhs: Value,
        mut rhs: Value,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        for _ in 0..4 {
            if lhs.is_null() || lhs.is_undefined() || rhs.is_null() || rhs.is_undefined() {
                break;
            }
            if lhs.is_bool() {
                lhs = Value::from_f64(if lhs.as_bool() == Some(true) {
                    1.0
                } else {
                    0.0
                });
                continue;
            }
            if rhs.is_bool() {
                rhs = Value::from_f64(if rhs.as_bool() == Some(true) {
                    1.0
                } else {
                    0.0
                });
                continue;
            }
            if lhs.is_object() && !rhs.is_object() {
                self.temp = rhs;
                lhs = self.coerce_primitive(lhs, stdlib1::PrimitiveHint::Default, stop_depth)?;
                self.temp = Value::UNDEFINED;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(false);
                }
                continue;
            }
            if rhs.is_object() && !lhs.is_object() {
                self.temp = lhs;
                rhs = self.coerce_primitive(rhs, stdlib1::PrimitiveHint::Default, stop_depth)?;
                self.temp = Value::UNDEFINED;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(false);
                }
                continue;
            }
            break;
        }
        ops::abstract_eq(&self.ctx.heap, lhs, rhs)
    }

    #[inline(never)]
    fn slow_add(
        &mut self,
        mut lhs: Value,
        mut rhs: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        if let (Some(a), Some(b)) = (lhs.as_number(), rhs.as_number()) {
            self.acc = Value::from_f64(a + b);
            return Ok(());
        }
        if let (Some(sa), Some(sb)) = (lhs.as_string(), rhs.as_string()) {
            let joined = self.ctx.heap.concat_strings(sa, sb, &vm_roots!(self))?;
            self.acc = Value::from_string(joined);
            return Ok(());
        }
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        if lhs.is_object() {
            self.temp = rhs;
            lhs = self.coerce_primitive(lhs, stdlib1::PrimitiveHint::Default, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        if rhs.is_object() {
            self.temp = lhs;
            rhs = self.coerce_primitive(rhs, stdlib1::PrimitiveHint::Default, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        if lhs.is_string() || rhs.is_string() {
            let sa = ops::to_js_string(&mut self.ctx.heap, lhs, &vm_roots!(self))?;
            self.temp = Value::from_string(sa);
            let sb = ops::to_js_string(&mut self.ctx.heap, rhs, &vm_roots!(self))?;
            let joined = self.ctx.heap.concat_strings(sa, sb, &vm_roots!(self))?;
            self.temp = Value::UNDEFINED;
            self.acc = Value::from_string(joined);
        } else if lhs.is_bigint() || rhs.is_bigint() {
            if NANO {
                return Err(VmError::TypeError);
            }
            if let Some(bi_res) = self.bigint_binop(op::ADD, lhs, rhs, stop_depth)? {
                self.acc = bi_res;
            }
        } else if let Some(v) = num_ops::add(lhs, rhs) {
            self.acc = v;
        } else {
            let a = ops::to_number(&self.ctx.heap, lhs);
            let b = ops::to_number(&self.ctx.heap, rhs);
            self.acc = Value::from_f64(a + b);
        }
        Ok(())
    }

    #[inline(never)]
    fn slow_num_binop(
        &mut self,
        opcode: u8,
        mut lhs: Value,
        mut rhs: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        if let (Some(a), Some(b)) = (lhs.as_number(), rhs.as_number()) {
            self.acc = Value::from_f64(match opcode {
                op::SUB => a - b,
                op::MUL => a * b,
                op::DIV => a / b,
                op::REM => a % b,
                _ => negu_runtime::pow_f64(a, b),
            });
            return Ok(());
        }
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        if lhs.is_object() {
            self.temp = rhs;
            lhs = self.coerce_primitive(lhs, stdlib1::PrimitiveHint::Number, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        if rhs.is_object() {
            self.temp = lhs;
            rhs = self.coerce_primitive(rhs, stdlib1::PrimitiveHint::Number, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        if lhs.is_bigint() || rhs.is_bigint() {
            if NANO {
                return Err(VmError::TypeError);
            }
            if let Some(bi_res) = self.bigint_binop(opcode, lhs, rhs, stop_depth)? {
                self.acc = bi_res;
            }
            return Ok(());
        }
        self.acc = match opcode {
            op::SUB => num_ops::sub(lhs, rhs).unwrap_or_else(|| {
                Value::from_f64(
                    ops::to_number(&self.ctx.heap, lhs) - ops::to_number(&self.ctx.heap, rhs),
                )
            }),
            op::MUL => num_ops::mul(lhs, rhs).unwrap_or_else(|| {
                Value::from_f64(
                    ops::to_number(&self.ctx.heap, lhs) * ops::to_number(&self.ctx.heap, rhs),
                )
            }),
            op::DIV => num_ops::div(lhs, rhs).unwrap_or_else(|| {
                Value::from_f64(
                    ops::to_number(&self.ctx.heap, lhs) / ops::to_number(&self.ctx.heap, rhs),
                )
            }),
            op::REM => num_ops::rem(lhs, rhs).unwrap_or_else(|| {
                Value::from_f64(
                    ops::to_number(&self.ctx.heap, lhs) % ops::to_number(&self.ctx.heap, rhs),
                )
            }),
            _ => num_ops::pow(lhs, rhs).unwrap_or_else(|| {
                Value::from_f64(negu_runtime::pow_f64(
                    ops::to_number(&self.ctx.heap, lhs),
                    ops::to_number(&self.ctx.heap, rhs),
                ))
            }),
        };
        Ok(())
    }

    #[inline(never)]
    fn slow_cmp(
        &mut self,
        opcode: u8,
        mut lhs: Value,
        mut rhs: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        if let (Some(a), Some(b)) = (lhs.as_number(), rhs.as_number()) {
            self.acc = Value::from_bool(match opcode {
                op::LT => a < b,
                op::LE => a <= b,
                op::GT => a > b,
                _ => a >= b,
            });
            return Ok(());
        }
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        if lhs.is_object() {
            self.temp = rhs;
            lhs = self.coerce_primitive(lhs, stdlib1::PrimitiveHint::Number, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        if rhs.is_object() {
            self.temp = lhs;
            rhs = self.coerce_primitive(rhs, stdlib1::PrimitiveHint::Number, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        let ord = if !NANO && let Some(o) = self.bigint_cmp(lhs, rhs)? {
            Some(o)
        } else if lhs.is_bigint() || rhs.is_bigint() {
            None
        } else if let (Some(sa), Some(sb)) = (lhs.as_string(), rhs.as_string()) {
            self.ctx.heap.flatten_string(sa)?;
            self.ctx.heap.flatten_string(sb)?;
            Some(
                self.ctx
                    .heap
                    .get_string(sa)?
                    .cmp_utf16(self.ctx.heap.get_string(sb)?.as_ref()),
            )
        } else {
            let res = match opcode {
                op::LT => num_ops::lt(lhs, rhs).unwrap_or_else(|| {
                    ops::to_number(&self.ctx.heap, lhs) < ops::to_number(&self.ctx.heap, rhs)
                }),
                op::LE => num_ops::le(lhs, rhs).unwrap_or_else(|| {
                    ops::to_number(&self.ctx.heap, lhs) <= ops::to_number(&self.ctx.heap, rhs)
                }),
                op::GT => num_ops::gt(lhs, rhs).unwrap_or_else(|| {
                    ops::to_number(&self.ctx.heap, lhs) > ops::to_number(&self.ctx.heap, rhs)
                }),
                _ => num_ops::ge(lhs, rhs).unwrap_or_else(|| {
                    ops::to_number(&self.ctx.heap, lhs) >= ops::to_number(&self.ctx.heap, rhs)
                }),
            };
            self.acc = Value::from_bool(res);
            return Ok(());
        };
        let res = match (opcode, ord) {
            (op::LT, Some(o)) => o == core::cmp::Ordering::Less,
            (op::LE, Some(o)) => o != core::cmp::Ordering::Greater,
            (op::GT, Some(o)) => o == core::cmp::Ordering::Greater,
            (op::GE, Some(o)) => o != core::cmp::Ordering::Less,
            _ => false,
        };
        self.acc = Value::from_bool(res);
        Ok(())
    }

    pub(crate) fn eval_in(
        &mut self,
        key: Value,
        obj_val: Value,
        stop_depth: usize,
    ) -> Result<Option<bool>, VmError> {
        let atom = self.key_to_atom(key);
        let Some(obj) = obj_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot use 'in' operator on non-object",
                stop_depth,
            )?;
            return Ok(None);
        };
        let top = self.frames.len().saturating_sub(1);
        let saved_pc = self.frames.get(top).map(|f| f.pc).unwrap_or(0);
        let has = if self.is_proxy(obj) {
            let h = self.proxy_has(obj, atom, stop_depth)?;
            if self.did_unwind(top, saved_pc) {
                return Ok(None);
            }
            h
        } else if self.host_object_meta(obj).is_some()
            && let Some(h) = self.host_object_has_key(obj, atom, false, stop_depth)?
        {
            if self.did_unwind(top, saved_pc) {
                return Ok(None);
            }
            h
        } else if let Some(brand) = self.private_brand_atom(atom) {
            self.ctx.heap.has_own_property(obj, atom)?
                || (self.ctx.heap.has_own_property(obj, brand)?
                    && self.ctx.heap.has_property(obj, atom)?)
        } else if let Some(i) = parse_canonical_index(&self.ctx.atoms, atom) {
            let h = self.has_elem(obj, i, stop_depth)?;
            if self.did_unwind(top, saved_pc) {
                return Ok(None);
            }
            h
        } else {
            self.ctx.heap.has_property(obj, atom)?
        };
        Ok(Some(has))
    }

    pub(crate) fn eval_instanceof(
        &mut self,
        lhs_val: Value,
        rhs_val: Value,
        stop_depth: usize,
    ) -> Result<Option<bool>, VmError> {
        let top = self.frames.len().saturating_sub(1);
        let saved = (self.frames.len(), self.frames[top].pc);
        let Some(ctor) = rhs_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Right-hand side of 'instanceof' is not an object",
                stop_depth,
            )?;
            return Ok(None);
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(lhs_val);
        self.ctx.roots.push(rhs_val);
        let res = (|| -> Result<Option<bool>, VmError> {
            if !NANO {
                let a_hi = self
                    .ctx
                    .atoms
                    .intern_symbol(negu_builtins::layer2::sym::HAS_INSTANCE);
                let inst_fn = self.read_prop_value(rhs_val, a_hi, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != (saved.0, Some(saved.1))
                {
                    return Ok(None);
                }
                if !inst_fn.is_undefined() && !inst_fn.is_null() {
                    if !async_mod::is_callable(self.ctx, inst_fn) {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Symbol.hasInstance is not callable",
                            stop_depth,
                        )?;
                        return Ok(None);
                    }
                    self.ctx.roots.push(inst_fn);
                    let r = self.invoke_callback(inst_fn, rhs_val, &[lhs_val]);
                    let out = self.handle_callback_err(r, stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc))
                        != (saved.0, Some(saved.1))
                    {
                        return Ok(None);
                    }
                    return Ok(Some(ops::to_boolean(&self.ctx.heap, out)));
                }
            }
            let mut cur = ctor;
            let mut callable = false;
            for _ in 0..64 {
                if cur == self.ctx.intrinsics.function_proto {
                    callable = true;
                    break;
                }
                let Ok(obj) = self.ctx.heap.get_object(cur) else {
                    break;
                };
                match &obj.kind {
                    ObjectKind::Function(_) | ObjectKind::BoundFunction(_) => {
                        callable = true;
                        break;
                    }
                    ObjectKind::HostObject(h) if h.callable => {
                        callable = true;
                        break;
                    }
                    ObjectKind::Proxy {
                        target,
                        revoked: false,
                        ..
                    } => {
                        cur = *target;
                    }
                    _ => break,
                }
            }
            if !callable {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Right-hand side of 'instanceof' is not callable",
                    stop_depth,
                )?;
                return Ok(None);
            }
            // ECMA-262 OrdinaryHasInstance: si lhs no es objeto, devuelve false
            // antes de leer `rhs.prototype`.
            let Some(o) = lhs_val.as_object() else {
                return Ok(Some(false));
            };
            let proto_val = self.read_prop_value(rhs_val, well_known::PROTOTYPE, stop_depth)?;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != (saved.0, Some(saved.1)) {
                return Ok(None);
            }
            let Some(proto) = proto_val.as_object() else {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Function has non-object prototype in instanceof check",
                    stop_depth,
                )?;
                return Ok(None);
            };
            let _ = ctor;
            Ok(Some(self.ctx.heap.instance_of(o, proto)?))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[inline(never)]
    fn slow_get_elem(
        &mut self,
        obj_val: Value,
        mut key: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let top = self.frames.len().saturating_sub(1);
        let saved_pc = self.frames.get(top).map(|f| f.pc).unwrap_or(0);
        if obj_val.is_null() || obj_val.is_undefined() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot read properties of null or undefined",
                stop_depth,
            )?;
            return Ok(());
        }
        if !NANO && key.as_object().is_some() {
            key = self.coerce_primitive(key, stdlib1::PrimitiveHint::String, stop_depth)?;
            if self.did_unwind(top, saved_pc) {
                return Ok(());
            }
        }
        if let Some(oh) = obj_val.as_object() {
            if self.is_proxy(oh) {
                let atom = self.key_to_atom(key);
                self.acc = self.proxy_get(oh, atom, obj_val, stop_depth)?;
            } else if matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_))
                && let Some(n) = key.as_number()
                && n >= 0.0
                && negu_builtins::math::trunc(n) == n
            {
                self.acc = self.sequence_get(oh, n as usize, stop_depth)?;
            } else if !NANO
                && matches!(
                    self.ctx.heap.get_object(oh)?.kind,
                    ObjectKind::TypedArray(_)
                )
                && let Some(n) = key.as_number()
                && n >= 0.0
                && negu_builtins::math::trunc(n) == n
            {
                self.acc = self.typed_array_get(oh, n as usize)?;
            } else {
                let atom = self.key_to_atom(key);
                self.acc = self.read_prop_value(obj_val, atom, stop_depth)?;
            }
        } else if let Some(sh) = obj_val.as_string()
            && let Some(n) = key.as_number()
            && n >= 0.0
            && negu_builtins::math::trunc(n) == n
        {
            let unit = self.ctx.heap.flatten_string(sh)?.char_code_at(n as usize);
            self.acc = match unit {
                Some(u) => Value::from_string(
                    self.ctx
                        .heap
                        .alloc_string(JsString::from_utf16(&[u]), &vm_roots!(self))?,
                ),
                None => Value::UNDEFINED,
            };
        } else {
            let atom = self.key_to_atom(key);
            self.acc = self.read_prop_value(obj_val, atom, stop_depth)?;
        }
        Ok(())
    }

    fn write_array_index(
        &mut self,
        obj: ObjectHandle,
        idx: usize,
        val: Value,
    ) -> Result<bool, VmError> {
        let heap = &self.ctx.heap;
        if heap.is_frozen(obj)?
            || (!heap.is_extensible(obj)?
                && !matches!(&heap.get_object(obj)?.kind, ObjectKind::Array(a) if a.has(idx)))
            || (!heap.array_len_writable(obj)? && idx >= heap.array_len(obj)?)
        {
            return Ok(false);
        }
        self.ctx.heap.array_set(obj, idx, val, &vm_roots!(self))?;
        Ok(true)
    }

    fn write_array_key(
        &mut self,
        obj: ObjectHandle,
        atom: AtomId,
        val: Value,
    ) -> Result<Option<bool>, VmError> {
        if matches!(self.ctx.heap.get_object(obj)?.kind, ObjectKind::Array(_))
            && let Some(idx) = parse_canonical_index(&self.ctx.atoms, atom)
            && !self.ctx.heap.has_own_property(obj, atom)?
        {
            return self.write_array_index(obj, idx, val).map(Some);
        }
        Ok(None)
    }

    #[inline(never)]
    fn slow_set_elem(
        &mut self,
        obj_val: Value,
        mut key: Value,
        val: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let is_strict = self.is_strict_top();
        let Some(obj) = obj_val.as_object() else {
            if obj_val.is_null() || obj_val.is_undefined() || is_strict {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "no se puede asignar propiedad a un valor no objeto",
                    stop_depth,
                )?;
            }
            return Ok(());
        };
        if !NANO && key.as_object().is_some() {
            let top = self.frames.len().saturating_sub(1);
            let saved_pc = self.frames.get(top).map(|f| f.pc).unwrap_or(0);
            let scope = self.ctx.roots.open_scope();
            self.ctx.roots.push(obj_val);
            self.ctx.roots.push(val);
            let res = self.coerce_primitive(key, stdlib1::PrimitiveHint::String, stop_depth);
            self.ctx.roots.close_scope(scope);
            key = res?;
            if self.did_unwind(top, saved_pc) {
                return Ok(());
            }
        }
        if self.is_proxy(obj) {
            let atom = self.key_to_atom(key);
            let ok = self.proxy_set(obj, atom, val, Value::from_object(obj), stop_depth)?;
            if !ok && is_strict {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Proxy set trap returned falsish",
                    stop_depth,
                )?;
            }
        } else if matches!(self.ctx.heap.get_object(obj)?.kind, ObjectKind::Array(_))
            && let Some(n) = key.as_number()
            && n >= 0.0
            && negu_builtins::math::trunc(n) == n
        {
            if !self.write_array_index(obj, n as usize, val)? && is_strict {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot assign to read only property or non-extensible object",
                    stop_depth,
                )?;
            }
        } else if !NANO
            && matches!(
                self.ctx.heap.get_object(obj)?.kind,
                ObjectKind::TypedArray(_)
            )
            && let Some(n) = key.as_number()
            && n >= 0.0
            && negu_builtins::math::trunc(n) == n
        {
            if !self.typed_array_set(obj, n as usize, val, stop_depth)? {
                return Ok(());
            }
        } else {
            let atom = self.key_to_atom(key);
            if self.host_object_meta(obj).is_some()
                && let Some(accepted) = self.host_object_set_key(obj, atom, val, stop_depth)?
            {
                if !accepted && is_strict {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Cannot assign to read only property or non-extensible object",
                        stop_depth,
                    )?;
                }
                return Ok(());
            }
            if atom == well_known::LENGTH
                && matches!(self.ctx.heap.get_object(obj)?.kind, ObjectKind::Array(_))
            {
                let _ = self.set_array_length(obj, val, is_strict, stop_depth)?;
                return Ok(());
            }
            if let Some(setter) = self.find_accessor_setter(obj, atom)? {
                if let Some(f) = setter {
                    let r = self.invoke_callback(f, obj_val, &[val]);
                    self.handle_callback_err(r, stop_depth)?;
                } else if is_strict {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "propiedad sin setter",
                        stop_depth,
                    )?;
                }
                return Ok(());
            }
            let ok = match self.write_array_key(obj, atom, val)? {
                Some(ok) => ok,
                None => self.ctx.heap.set_property_attrs_checked(
                    obj,
                    atom,
                    val,
                    negu_runtime::PropertyAttrs::DATA_DEFAULT,
                    &vm_roots!(self),
                )?,
            };
            if !ok && is_strict {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot assign to read only property or non-extensible object",
                    stop_depth,
                )?;
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn slow_bitop(
        &mut self,
        opcode: u8,
        mut lhs: Value,
        mut rhs: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        if lhs.is_object() {
            self.temp = rhs;
            lhs = self.coerce_primitive(lhs, stdlib1::PrimitiveHint::Number, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        if rhs.is_object() {
            self.temp = lhs;
            rhs = self.coerce_primitive(rhs, stdlib1::PrimitiveHint::Number, stop_depth)?;
            self.temp = Value::UNDEFINED;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(());
            }
        }
        if lhs.is_bigint() || rhs.is_bigint() {
            if NANO {
                return Err(VmError::TypeError);
            }
            if let Some(bi_res) = self.bigint_binop(opcode, lhs, rhs, stop_depth)? {
                self.acc = bi_res;
            }
            return Ok(());
        }
        let ln = ops::to_number(&self.ctx.heap, lhs);
        let rn = ops::to_number(&self.ctx.heap, rhs);
        self.acc = match opcode {
            op::BIT_AND => {
                Value::from_int32(negu_runtime::to_int32_bits(ln) & negu_runtime::to_int32_bits(rn))
            }
            op::BIT_OR => {
                Value::from_int32(negu_runtime::to_int32_bits(ln) | negu_runtime::to_int32_bits(rn))
            }
            op::BIT_XOR => {
                Value::from_int32(negu_runtime::to_int32_bits(ln) ^ negu_runtime::to_int32_bits(rn))
            }
            op::SHL => {
                let b = negu_runtime::to_uint32_bits(rn) & 0x1f;
                Value::from_int32(negu_runtime::to_int32_bits(ln).wrapping_shl(b))
            }
            op::SHR => {
                let b = negu_runtime::to_uint32_bits(rn) & 0x1f;
                Value::from_int32(negu_runtime::to_int32_bits(ln).wrapping_shr(b))
            }
            _ => {
                let b = negu_runtime::to_uint32_bits(rn) & 0x1f;
                let v = negu_runtime::to_uint32_bits(ln).wrapping_shr(b);
                match i32::try_from(v) {
                    Ok(i) => Value::from_int32(i),
                    Err(_) => Value::from_f64(v as f64),
                }
            }
        };
        Ok(())
    }

    #[inline(never)]
    fn dispatch_cold(&mut self, s: StepCtx, pc: &mut usize) -> Result<ColdOutcome, VmError> {
        let (code_start, code_end) = {
            let fd = &self.ctx.modules[s.mod_id as usize].module.functions()[s.fn_idx as usize];
            (
                fd.code_offset as usize,
                (fd.code_offset + fd.code_len) as usize,
            )
        };
        let read_reg = |ctx: &VmContext, pc: &mut usize| -> Result<usize, VmError> {
            let c = &ctx.modules[s.mod_id as usize].module.code()[code_start..code_end];
            Ok(s.reg_base + read_u16_w(c, pc, s.wide)? as usize)
        };
        let read_u32w = |ctx: &VmContext, pc: &mut usize| -> Result<u32, VmError> {
            let c = &ctx.modules[s.mod_id as usize].module.code()[code_start..code_end];
            read_u32_w(c, pc, s.wide)
        };
        let read_jmp = |ctx: &VmContext, pc: &mut usize| -> Result<usize, VmError> {
            let c = &ctx.modules[s.mod_id as usize].module.code()[code_start..code_end];
            Ok(read_u32(c, pc)? as usize)
        };
        let mut reload_frame = false;
        match s.opcode {
            op::CHECK_TDZ => {
                let r = read_reg(self.ctx, pc)?;
                if self.regs[r].is_uninitialized() {
                    self.frames[s.top].pc = *pc;
                    self.throw_new_error(
                        JsErrorKind::ReferenceError,
                        "no se puede acceder a la variable antes de inicializarla",
                        s.stop_depth,
                    )?;
                    reload_frame = true;
                }
            }
            op::DECL_GLOBAL => {
                let a_idx = read_u32w(self.ctx, pc)? as usize;
                let atom = self.ctx.modules[s.mod_id as usize].atom_map[a_idx];
                if !self
                    .ctx
                    .heap
                    .has_own_property(self.ctx.intrinsics.global_obj, atom)?
                {
                    self.ctx.heap.set_property(
                        self.ctx.intrinsics.global_obj,
                        atom,
                        Value::UNDEFINED,
                        &vm_roots!(self),
                    )?;
                }
            }
            op::TYPEOF_GLOBAL => {
                let a_idx = read_u32w(self.ctx, pc)? as usize;
                let atom = self.ctx.modules[s.mod_id as usize].atom_map[a_idx];
                let g_oh = self.ctx.intrinsics.global_obj;
                if self.ctx.heap.has_property(g_oh, atom)? {
                    self.frames[s.top].pc = *pc;
                    let val = self.read_prop_value(Value::from_object(g_oh), atom, s.stop_depth)?;
                    if self.did_unwind(s.top, *pc) {
                        return Ok(ColdOutcome::Reload);
                    }
                    let t = ops::typeof_str(&self.ctx.heap, val);
                    self.acc = Value::from_string(self.ctx.heap.alloc_str(t, &vm_roots!(self))?);
                } else {
                    self.acc =
                        Value::from_string(self.ctx.heap.alloc_str("undefined", &vm_roots!(self))?);
                }
            }
            op::MAKE_CELL => {
                let r = read_reg(self.ctx, pc)?;
                let cell = self.ctx.heap.alloc_upvalue(self.acc, &vm_roots!(self))?;
                self.regs[r] = Value::from_object(cell);
            }
            op::POW => {
                let r = read_reg(self.ctx, pc)?;
                let lhs = self.regs[r];
                self.frames[s.top].pc = *pc;
                self.slow_num_binop(s.opcode, lhs, self.acc, s.stop_depth)?;
                reload_frame = true;
            }
            op::POS => {
                self.frames[s.top].pc = *pc;
                let mut val = self.acc;
                if val.is_object() {
                    let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                    val =
                        self.coerce_primitive(val, stdlib1::PrimitiveHint::Number, s.stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(ColdOutcome::Reload);
                    }
                }
                if val.is_bigint() {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "no se puede aplicar + unario a BigInt",
                        s.stop_depth,
                    )?;
                    reload_frame = true;
                } else if val.is_symbol() {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Cannot convert a Symbol value to a number",
                        s.stop_depth,
                    )?;
                    reload_frame = true;
                } else {
                    let n = ops::to_number(&self.ctx.heap, val);
                    self.acc = Value::from_f64(n);
                }
            }
            op::BIT_NOT => {
                self.frames[s.top].pc = *pc;
                let mut val = self.acc;
                if val.is_object() {
                    let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                    val =
                        self.coerce_primitive(val, stdlib1::PrimitiveHint::Number, s.stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(ColdOutcome::Reload);
                    }
                }
                if !NANO && let Some(bh) = val.as_bigint() {
                    let inv = self.ctx.heap.get_bigint(bh)?.bit_not();
                    self.acc =
                        Value::from_bigint(self.ctx.heap.alloc_bigint(inv, &vm_roots!(self))?);
                } else {
                    let n = negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, val));
                    self.acc = Value::from_int32(!n);
                }
            }
            op::TYPEOF => {
                let t = ops::typeof_str(&self.ctx.heap, self.acc);
                self.acc = Value::from_string(self.ctx.heap.alloc_str(t, &vm_roots!(self))?);
            }
            op::IN => {
                let r = read_reg(self.ctx, pc)?;
                let key = self.regs[r];
                let obj_val = self.acc;
                self.frames[s.top].pc = *pc;
                let saved = (self.frames.len(), self.frames[s.top].pc);
                if let Some(has) = self.eval_in(key, obj_val, s.stop_depth)? {
                    self.acc = Value::from_bool(has);
                }
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != (saved.0, Some(saved.1))
                {
                    reload_frame = true;
                }
            }
            op::INSTANCEOF => {
                let r = read_reg(self.ctx, pc)?;
                let lhs_val = self.regs[r];
                let rhs_val = self.acc;
                self.frames[s.top].pc = *pc;
                let res = self.eval_instanceof(lhs_val, rhs_val, s.stop_depth)?;
                reload_frame = true;
                if let Some(b) = res {
                    self.acc = Value::from_bool(b);
                }
            }
            op::ENTER_FINALLY => {
                *pc = read_jmp(self.ctx, pc)?;
            }
            op::END_FINALLY => match self.frame_extra_mut_if_present_pending(s.top) {
                Some(PendingCompletion::Throw(exc)) => {
                    self.frames[s.top].pc = *pc;
                    self.unwind(exc, s.stop_depth)?;
                    reload_frame = true;
                }
                Some(PendingCompletion::Return(value)) => {
                    self.frames[s.top].pc = *pc;
                    if !self.enter_return_finally(s.top, value) {
                        self.acc = value;
                        let popped = self.frames.pop().ok_or(VmError::InvalidBytecode)?;
                        if self.finish_ret_slow(popped, s.top, s.stop_depth)? {
                            return Ok(ColdOutcome::Return);
                        }
                    }
                    reload_frame = true;
                }
                _ => {}
            },
            op::THROW => {
                self.frames[s.top].pc = *pc;
                let exc = self.acc;
                self.unwind(exc, s.stop_depth)?;
                reload_frame = true;
            }
            op::NEW_OBJ => {
                let h = self
                    .ctx
                    .heap
                    .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &vm_roots!(self))?;
                self.acc = Value::from_object(h);
            }
            op::NEW_ARRAY => {
                let h = self
                    .ctx
                    .heap
                    .alloc_array(Some(self.ctx.intrinsics.array_proto), &vm_roots!(self))?;
                self.acc = Value::from_object(h);
            }
            op::ARRAY_PUSH => {
                let r_arr = read_reg(self.ctx, pc)?;
                let arr = self.regs[r_arr].as_object().ok_or(VmError::TypeError)?;
                self.ctx.heap.array_push(arr, self.acc, &vm_roots!(self))?;
            }
            op::ARRAY_SPREAD => {
                let r_arr = read_reg(self.ctx, pc)?;
                let dst = self.regs[r_arr].as_object().ok_or(VmError::TypeError)?;
                if let Some(src) = self.acc.as_object()
                    && let Ok(len) = self.ctx.heap.array_len(src)
                {
                    for i in 0..len {
                        let v = self.ctx.heap.array_get(src, i)?;
                        self.ctx.heap.array_push(dst, v, &vm_roots!(self))?;
                    }
                } else if let Some(sh) = self.acc.as_string() {
                    let units = self.ctx.heap.flatten_string(sh)?.to_utf16_vec();
                    let mut pos = 0usize;
                    while let Some((chunk, next_pos)) =
                        negu_builtins::string::next_utf16_codepoint(&units, pos)
                    {
                        let cs = self
                            .ctx
                            .heap
                            .alloc_string(JsString::from_utf16(chunk), &vm_roots!(self))?;
                        self.ctx
                            .heap
                            .array_push(dst, Value::from_string(cs), &vm_roots!(self))?;
                        pos = next_pos;
                    }
                } else if !NANO {
                    self.frames[s.top].pc = *pc;
                    self.spread_iterable_into(dst, self.acc, s.stop_depth)?;
                    if self.frames.len() - 1 != s.top || self.frames[s.top].pc != *pc {
                        reload_frame = true;
                    }
                }
            }
            op::OBJ_SPREAD => {
                let r_obj = read_reg(self.ctx, pc)?;
                let dst = self.regs[r_obj].as_object().ok_or(VmError::TypeError)?;
                let unwound =
                    self.copy_data_properties(dst, self.acc, &[], false, s.top, *pc, s.stop_depth)?;
                if unwound {
                    reload_frame = true;
                }
            }
            op::CHECK_OBJ_COERCIBLE => {
                if self.acc.is_null() || self.acc.is_undefined() {
                    self.frames[s.top].pc = *pc;
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Cannot destructure null or undefined",
                        s.stop_depth,
                    )?;
                    reload_frame = true;
                }
            }
            op::TO_PROP_KEY => {
                let (k, unwound) =
                    self.coerce_property_key_val(self.acc, s.top, *pc, s.stop_depth)?;
                if unwound {
                    reload_frame = true;
                } else {
                    self.acc = k;
                }
            }
            op::COPY_DATA_PROPS => {
                let r_dst = read_reg(self.ctx, pc)?;
                let r_excl = read_reg(self.ctx, pc)?;
                let dst = self.regs[r_dst].as_object().ok_or(VmError::TypeError)?;
                if self.acc.is_null() || self.acc.is_undefined() {
                    self.frames[s.top].pc = *pc;
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Cannot destructure null or undefined",
                        s.stop_depth,
                    )?;
                    reload_frame = true;
                } else {
                    let mut excluded = Vec::new();
                    if let Some(excl_obj) = self.regs[r_excl].as_object()
                        && let Ok(len) = self.ctx.heap.array_len(excl_obj)
                    {
                        for i in 0..len {
                            let kv = self.ctx.heap.array_get(excl_obj, i)?;
                            excluded.push(self.key_to_atom(kv));
                        }
                    }
                    let unwound = self.copy_data_properties(
                        dst,
                        self.acc,
                        &excluded,
                        false,
                        s.top,
                        *pc,
                        s.stop_depth,
                    )?;
                    if unwound {
                        reload_frame = true;
                    }
                }
            }
            op::DEF_METHOD => {
                let r_obj = read_reg(self.ctx, pc)?;
                let a_idx = read_u32w(self.ctx, pc)? as usize;
                let c = &self.ctx.modules[s.mod_id as usize].module.code()[code_start..code_end];
                let flags = read_u8(c, pc)?;
                let atom = self.ctx.modules[s.mod_id as usize].atom_map[a_idx];
                let obj = self.regs[r_obj].as_object().ok_or(VmError::TypeError)?;
                if flags == 1 || flags == 2 || flags == 4 || flags == 5 {
                    let is_private_acc = flags == 4 || flags == 5;
                    let is_getter = flags == 1 || flags == 4;
                    let (mut getter, mut setter) = (None, None);
                    if let Some((prev_val, prev_attrs)) =
                        self.ctx.heap.get_own_property_descriptor_info(obj, atom)?
                        && prev_attrs.is_accessor()
                        && let Some(ah) = prev_val.as_object()
                        && let ObjectKind::Accessor(acc) = &self.ctx.heap.get_object(ah)?.kind
                    {
                        getter = acc.getter;
                        setter = acc.setter;
                    }
                    if is_getter {
                        getter = Some(self.acc);
                    } else {
                        setter = Some(self.acc);
                    }
                    let acc_h = self
                        .ctx
                        .heap
                        .alloc_accessor(getter, setter, &vm_roots!(self))?;
                    let attr_bits = if is_private_acc {
                        negu_runtime::PropertyAttrs::CONFIGURABLE
                            | negu_runtime::PropertyAttrs::ACCESSOR
                    } else {
                        negu_runtime::PropertyAttrs::ENUMERABLE
                            | negu_runtime::PropertyAttrs::CONFIGURABLE
                            | negu_runtime::PropertyAttrs::ACCESSOR
                    };
                    let _ = self.ctx.heap.define_property(
                        obj,
                        atom,
                        Value::from_object(acc_h),
                        negu_runtime::PropertyAttrs(attr_bits),
                        &vm_roots!(self),
                    )?;
                } else if flags == 3 {
                    let _ = self.ctx.heap.define_property(
                        obj,
                        atom,
                        self.acc,
                        negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::WRITABLE),
                        &vm_roots!(self),
                    )?;
                } else if flags == 6 {
                    let _ = self.ctx.heap.define_property(
                        obj,
                        atom,
                        self.acc,
                        negu_runtime::PropertyAttrs::NON_ENUM,
                        &vm_roots!(self),
                    )?;
                } else if flags == 7 {
                    let _ = self.ctx.heap.define_property(
                        obj,
                        atom,
                        self.acc,
                        negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::CONFIGURABLE),
                        &vm_roots!(self),
                    )?;
                } else {
                    self.ctx
                        .heap
                        .set_property(obj, atom, self.acc, &vm_roots!(self))?;
                }
            }
            op::DEL_PROP => {
                let a_idx = read_u32w(self.ctx, pc)? as usize;
                let atom = self.ctx.modules[s.mod_id as usize].atom_map[a_idx];
                if let Some(obj) = self.acc.as_object() {
                    let is_strict = self.is_strict_fn(s.mod_id, self.frames[s.top].fn_idx);
                    let saved = (self.frames.len(), *pc);
                    self.frames[s.top].pc = *pc;
                    let deleted = if self.is_proxy(obj) {
                        reload_frame = true;
                        match self.proxy_delete(obj, atom, s.stop_depth) {
                            Ok(b) => b,
                            Err(e) => {
                                let _ = self.handle_callback_err(Err(e), s.stop_depth)?;
                                return Ok(ColdOutcome::Reload);
                            }
                        }
                    } else if let Some(d) = self.host_object_delete_key(obj, atom, s.stop_depth)? {
                        d
                    } else {
                        self.ctx.heap.delete_property(obj, atom)?
                    };
                    if (
                        self.frames.len(),
                        self.frames.last().map(|f| f.pc).unwrap_or(0),
                    ) != saved
                    {
                        return Ok(ColdOutcome::Reload);
                    }
                    if !deleted && is_strict {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Cannot delete non-configurable property",
                            s.stop_depth,
                        )?;
                        reload_frame = true;
                    } else {
                        self.acc = Value::from_bool(deleted);
                    }
                } else {
                    self.acc = Value::TRUE;
                }
            }
            op::DEL_ELEM => {
                let r_obj = read_reg(self.ctx, pc)?;
                let obj = self.regs[r_obj].as_object().ok_or(VmError::TypeError)?;
                let key = self.acc;
                let is_strict = self.is_strict_fn(s.mod_id, self.frames[s.top].fn_idx);
                if self.is_proxy(obj) {
                    let atom = self.key_to_atom(key);
                    let saved = (self.frames.len(), *pc);
                    self.frames[s.top].pc = *pc;
                    let deleted = match self.proxy_delete(obj, atom, s.stop_depth) {
                        Ok(b) => b,
                        Err(e) => {
                            let _ = self.handle_callback_err(Err(e), s.stop_depth)?;
                            return Ok(ColdOutcome::Reload);
                        }
                    };
                    reload_frame = true;
                    if (
                        self.frames.len(),
                        self.frames.last().map(|f| f.pc).unwrap_or(0),
                    ) != saved
                    {
                        return Ok(ColdOutcome::Reload);
                    }
                    if !deleted && is_strict {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Cannot delete non-configurable property",
                            s.stop_depth,
                        )?;
                    } else {
                        self.acc = Value::from_bool(deleted);
                    }
                } else {
                    let atom = self.key_to_atom(key);
                    let mut deleted =
                        if let Some(d) = self.host_object_delete_key(obj, atom, s.stop_depth)? {
                            d
                        } else {
                            self.ctx.heap.delete_property(obj, atom)?
                        };
                    if deleted
                        && let Some(i) = parse_canonical_index(&self.ctx.atoms, atom)
                        && let ObjectKind::Array(arr) = &self.ctx.heap.get_object(obj)?.kind
                        && arr.has(i)
                    {
                        deleted = !self.ctx.heap.is_sealed(obj)?;
                        if deleted {
                            self.ctx
                                .heap
                                .array_set(obj, i, Value::HOLE, &vm_roots!(self))?;
                        }
                    }
                    if !deleted && is_strict {
                        self.frames[s.top].pc = *pc;
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Cannot delete non-configurable property",
                            s.stop_depth,
                        )?;
                        reload_frame = true;
                    } else {
                        self.acc = Value::from_bool(deleted);
                    }
                }
            }
            op::SET_PROTO => {
                let r_obj = read_reg(self.ctx, pc)?;
                let obj = self.regs[r_obj].as_object().ok_or(VmError::TypeError)?;
                if self.acc.is_object() || self.acc.is_null() {
                    self.ctx.heap.set_prototype(obj, self.acc.as_object())?;
                }
            }
            op::FOR_IN_INIT => {
                let r_iter = read_reg(self.ctx, pc)?;
                self.frames[s.top].pc = *pc;
                let keys = match self.collect_for_in_keys(self.acc, s.stop_depth) {
                    Ok(k) => {
                        if self.did_unwind(s.top, *pc) {
                            return Ok(ColdOutcome::Reload);
                        }
                        k
                    }
                    Err(e) => {
                        let _ = self.handle_callback_err(Err(e), s.stop_depth)?;
                        return Ok(ColdOutcome::Reload);
                    }
                };
                let id = self.iter_stack.len();
                self.iter_stack.push(IterState::Keys { keys, idx: 0 });
                self.regs[r_iter] = Value::from_int32(id as i32);
            }
            op::FOR_IN_NEXT => {
                let r_iter = read_reg(self.ctx, pc)?;
                let r_val = read_reg(self.ctx, pc)?;
                let id = self.regs[r_iter].as_int32().ok_or(VmError::TypeError)? as usize;
                let next = match self.iter_stack.get_mut(id) {
                    Some(IterState::Keys { keys, idx }) if *idx < keys.len() => {
                        let v = keys[*idx];
                        *idx += 1;
                        Some(v)
                    }
                    _ => None,
                };
                if let Some(v) = next {
                    self.regs[r_val] = v;
                    self.acc = Value::TRUE;
                } else {
                    self.acc = Value::FALSE;
                }
            }
            op::FOR_OF_INIT => {
                let r_iter = read_reg(self.ctx, pc)?;
                self.frames[s.top].pc = *pc;
                let state = match self.for_of_init(self.acc) {
                    Ok(st) => {
                        if self.did_unwind(s.top, *pc) {
                            return Ok(ColdOutcome::Reload);
                        }
                        st
                    }
                    Err(e) => {
                        let _ = self.handle_callback_err(Err(e), s.stop_depth)?;
                        return Ok(ColdOutcome::Reload);
                    }
                };
                let id = self.iter_stack.len();
                self.iter_stack.push(state);
                self.regs[r_iter] = Value::from_int32(id as i32);
            }
            op::FOR_OF_CLOSE => {
                let r_iter = read_reg(self.ctx, pc)?;
                if !NANO && let Some(id) = self.regs[r_iter].as_int32().filter(|&i| i >= 0) {
                    self.frames[s.top].pc = *pc;
                    if let Err(e) = self.close_iter(id as usize, false) {
                        let _ = self.handle_callback_err(Err(e), s.stop_depth)?;
                        return Ok(ColdOutcome::Reload);
                    }
                    if self.did_unwind(s.top, *pc) {
                        return Ok(ColdOutcome::Reload);
                    }
                }
            }
            op::FOR_OF_NEXT => {
                let r_iter = read_reg(self.ctx, pc)?;
                let r_val = read_reg(self.ctx, pc)?;
                let id = self.regs[r_iter].as_int32().ok_or(VmError::TypeError)? as usize;
                let next = match self.iter_stack.get(id).cloned() {
                    Some(IterState::Custom {
                        iter_obj,
                        next_fn,
                        done,
                    }) => {
                        if done {
                            None
                        } else {
                            self.frames[s.top].pc = *pc;
                            let r = self.step_custom_iter(Some(id), iter_obj, next_fn);
                            match r {
                                Ok(v) => {
                                    if self.did_unwind(s.top, *pc) {
                                        return Ok(ColdOutcome::Reload);
                                    }
                                    v
                                }
                                Err(e) => {
                                    let _ = self.handle_callback_err(Err(e), s.stop_depth)?;
                                    return Ok(ColdOutcome::Reload);
                                }
                            }
                        }
                    }
                    Some(IterState::Values { items, idx }) => {
                        if idx < items.len() {
                            let v = items[idx];
                            if let Some(IterState::Values { idx: i, .. }) =
                                self.iter_stack.get_mut(id)
                            {
                                *i += 1;
                            }
                            Some(v)
                        } else {
                            None
                        }
                    }
                    Some(IterState::Array { obj, idx }) => {
                        let len = self.ctx.heap.array_len(obj).unwrap_or(0);
                        if idx < len {
                            let v = self.ctx.heap.array_get(obj, idx)?;
                            if let Some(IterState::Array { idx: i, .. }) =
                                self.iter_stack.get_mut(id)
                            {
                                *i += 1;
                            }
                            Some(if v.is_hole() { Value::UNDEFINED } else { v })
                        } else {
                            None
                        }
                    }
                    Some(IterState::String { str_h, idx }) => {
                        let units = self.ctx.heap.flatten_string(str_h)?.to_utf16_vec();
                        if let Some((chunk, next_idx)) =
                            negu_builtins::string::next_utf16_codepoint(&units, idx)
                        {
                            if let Some(IterState::String { idx: i, .. }) =
                                self.iter_stack.get_mut(id)
                            {
                                *i = next_idx;
                            }
                            let st = self
                                .ctx
                                .heap
                                .alloc_string(JsString::from_utf16(chunk), &vm_roots!(self))?;
                            Some(Value::from_string(st))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(v) = next {
                    self.regs[r_val] = v;
                    self.acc = Value::TRUE;
                } else {
                    self.acc = Value::FALSE;
                }
            }
            op::MAKE_CLOSURE => {
                let child_fn = read_u32w(self.ctx, pc)?;
                let (name_atom, arity, c_flags, upvals_desc) = {
                    let loaded = &self.ctx.modules[s.mod_id as usize];
                    let fd = &loaded.module.functions()[child_fn as usize];
                    let name = if fd.name_atom == negu_bytecode::NO_ATOM {
                        well_known::EMPTY
                    } else {
                        loaded.atom_map[fd.name_atom as usize]
                    };
                    let uvs = loaded.module.upvalues()[fd.upval_offset as usize
                        ..(fd.upval_offset + fd.upvalue_count as u32) as usize]
                        .to_vec();
                    (name, fd.arity as u8, fd.flags, uvs)
                };
                let scope = self.ctx.roots.open_scope();
                let res = (|| {
                    let mut captured = Vec::with_capacity(upvals_desc.len());
                    for u in upvals_desc {
                        if u.is_local {
                            captured.push(self.regs[s.reg_base + u.index as usize]);
                        } else if let Some(cl) = self.frames[s.top].closure {
                            let uv = match &self.ctx.heap.get_object(cl)?.kind {
                                ObjectKind::Function(fd) => fd.upvalues[u.index as usize],
                                _ => Value::UNDEFINED,
                            };
                            captured.push(uv);
                        } else {
                            captured.push(Value::UNDEFINED);
                        }
                    }
                    let fn_obj = self.ctx.heap.alloc_function(
                        Some(self.ctx.intrinsics.function_proto),
                        name_atom,
                        arity,
                        FunctionTarget::Bytecode {
                            module_id: s.mod_id,
                            fn_idx: child_fn,
                        },
                        captured,
                        &vm_roots!(self),
                    )?;
                    self.ctx.roots.push(Value::from_object(fn_obj));
                    let name_js = self
                        .ctx
                        .atoms
                        .get(name_atom)
                        .cloned()
                        .unwrap_or_else(|| JsString::from_utf8(""));
                    let name_sh = self.ctx.heap.alloc_string(name_js, &vm_roots!(self))?;
                    self.ctx.roots.push(Value::from_string(name_sh));
                    let _ = self.ctx.heap.define_property(
                        fn_obj,
                        well_known::LENGTH,
                        Value::from_int32(arity as i32),
                        negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::CONFIGURABLE),
                        &vm_roots!(self),
                    )?;
                    let _ = self.ctx.heap.define_property(
                        fn_obj,
                        well_known::NAME,
                        Value::from_string(name_sh),
                        negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::CONFIGURABLE),
                        &vm_roots!(self),
                    )?;
                    if (c_flags & fn_flags::ARROW) == 0 {
                        let proto_obj = self.ctx.heap.alloc_ordinary(
                            Some(self.ctx.intrinsics.object_proto),
                            &vm_roots!(self),
                        )?;
                        self.ctx.roots.push(Value::from_object(proto_obj));
                        if (c_flags & fn_flags::GENERATOR) == 0 {
                            let _ = self.ctx.heap.define_property(
                                proto_obj,
                                well_known::CONSTRUCTOR,
                                Value::from_object(fn_obj),
                                negu_runtime::PropertyAttrs::NON_ENUM,
                                &vm_roots!(self),
                            )?;
                        }
                        let _ = self.ctx.heap.define_property(
                            fn_obj,
                            well_known::PROTOTYPE,
                            Value::from_object(proto_obj),
                            negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::WRITABLE),
                            &vm_roots!(self),
                        )?;
                    }
                    Ok::<_, VmError>(Value::from_object(fn_obj))
                })();
                self.ctx.roots.close_scope(scope);
                self.acc = res?;
            }
            op::NEW_REGEXP if !NANO => {
                let p_idx = read_u32w(self.ctx, pc)? as usize;
                let f_idx = read_u32w(self.ctx, pc)? as usize;
                let (pat_units, flags_s) = {
                    let loaded = &self.ctx.modules[s.mod_id as usize];
                    let pa = loaded.atom_map[p_idx];
                    let fa = loaded.atom_map[f_idx];
                    let pu = self
                        .ctx
                        .atoms
                        .get(pa)
                        .map(JsString::to_utf16_vec)
                        .unwrap_or_default();
                    let fs = self.ctx.atoms.get_utf8_lossy(fa).unwrap_or_default();
                    (pu, fs)
                };
                self.frames[s.top].pc = *pc;
                self.acc = self.new_regexp_val(&pat_units, &flags_s, s.stop_depth)?;
                reload_frame = true;
            }
            op::CALL_SPREAD | op::CONSTRUCT_SPREAD | op::SUPER_CALL_SPREAD => {
                let is_super = s.opcode == op::SUPER_CALL_SPREAD;
                let is_construct = s.opcode == op::CONSTRUCT_SPREAD || is_super;
                let r_callee = read_reg(self.ctx, pc)?;
                let r_arr = read_reg(self.ctx, pc)?;
                let callee = self.regs[r_callee];
                let recv = if is_super { Value::UNDEFINED } else { self.acc };
                let mut args = Vec::new();
                if let Some(arr) = self.regs[r_arr].as_object() {
                    let len = self.ctx.heap.array_len(arr)?;
                    for i in 0..len {
                        args.push(self.ctx.heap.array_get(arr, i)?);
                    }
                }
                let nt = if is_super {
                    self.frames[s.top].flags |= FRAME_SUPER_PENDING;
                    self.acc
                } else if is_construct {
                    callee
                } else {
                    Value::UNDEFINED
                };
                self.frames[s.top].pc = *pc;
                self.push_call_with_new_target(
                    callee,
                    recv,
                    &args,
                    is_construct,
                    nt,
                    s.stop_depth,
                )?;
                if is_super && self.frames.len() == s.top + 1 && !self.did_unwind(s.top, *pc) {
                    self.frames[s.top].flags &= !FRAME_SUPER_PENDING;
                    if self.acc.is_object() {
                        self.frames[s.top].this_val = self.acc;
                        if let Some(co) = self.acc.as_object() {
                            self.frames[s.top].flags |= FRAME_HAS_CONSTRUCT_OBJ;
                            self.frame_extra_mut(s.top).construct_obj = Some(co);
                        }
                    }
                }
                reload_frame = true;
            }
            op::SUPER_CALL => {
                let code = &self.ctx.modules[s.mod_id as usize].module.code()[code_start..code_end];
                let r_callee = s.reg_base + read_u16_w(code, pc, s.wide)? as usize;
                let r_nt = s.reg_base + read_u16_w(code, pc, s.wide)? as usize;
                let argc = read_u16_w(code, pc, s.wide)? as usize;
                let base = if r_nt + 1 == r_callee {
                    r_nt + 2
                } else {
                    r_callee + 1
                };
                let callee = self.regs[r_callee];
                let nt = self.regs[r_nt];
                self.frames[s.top].flags |= FRAME_SUPER_PENDING;
                self.frames[s.top].pc = *pc;
                self.push_call_from_regs_with_nt(
                    callee,
                    Value::UNDEFINED,
                    base,
                    argc,
                    true,
                    nt,
                    s.stop_depth,
                )?;
                if self.frames.len() == s.top + 1 && !self.did_unwind(s.top, *pc) {
                    self.frames[s.top].flags &= !FRAME_SUPER_PENDING;
                    if self.acc.is_object() {
                        self.frames[s.top].this_val = self.acc;
                        if let Some(co) = self.acc.as_object() {
                            self.frames[s.top].flags |= FRAME_HAS_CONSTRUCT_OBJ;
                            self.frame_extra_mut(s.top).construct_obj = Some(co);
                        }
                    }
                }
                reload_frame = true;
            }
            op::YIELD | op::AWAIT if !NANO => {
                let is_await = s.opcode == op::AWAIT;
                let done =
                    self.suspend_current_generator(s.top, *pc, self.acc, is_await, s.stop_depth)?;
                return Ok(if done {
                    ColdOutcome::Return
                } else {
                    ColdOutcome::Reload
                });
            }
            op::EXPORT_BINDING if !NANO => {
                let a_idx = read_u32w(self.ctx, pc)? as usize;
                let export_atom = self.ctx.modules[s.mod_id as usize].atom_map[a_idx];
                self.export_binding(s.mod_id, export_atom, self.acc);
            }
            op::IMPORT_BINDING if !NANO => {
                let m_idx = read_u32w(self.ctx, pc)? as usize;
                let e_idx = read_u32w(self.ctx, pc)? as usize;
                let spec_atom = self.ctx.modules[s.mod_id as usize].atom_map[m_idx];
                let exp_atom = self.ctx.modules[s.mod_id as usize].atom_map[e_idx];
                self.acc = self.import_binding(s.mod_id, spec_atom, exp_atom)?;
            }
            _ => {
                self.frames[s.top].pc = *pc;
                return Err(VmError::InvalidBytecode);
            }
        }
        Ok(if reload_frame {
            ColdOutcome::Reload
        } else {
            ColdOutcome::Continue
        })
    }

    #[inline(never)]
    fn exec_inc_dec(
        &mut self,
        r_rel: usize,
        is_inc: bool,
        stop_depth: usize,
    ) -> Result<Option<ColdOutcome>, VmError> {
        let top = self.frames.len() - 1;
        let reg_base = self.frames[top].reg_base;
        let r = reg_base + r_rel;
        let saved_pc = self.frames[top].pc;
        let mut val = self.acc;
        if val.is_object() {
            val = self.coerce_primitive(val, stdlib1::PrimitiveHint::Number, stop_depth)?;
            if self.did_unwind(top, saved_pc) {
                return Ok(Some(ColdOutcome::Reload));
            }
        }
        if val.is_symbol() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot convert a Symbol value to a number",
                stop_depth,
            )?;
            return Ok(Some(ColdOutcome::Reload));
        }
        if !NANO && let Some(bh) = val.as_bigint() {
            self.regs[r] = val;
            let cur = self.ctx.heap.get_bigint(bh)?.clone();
            let one = negu_runtime::JsBigInt::from_i64(1);
            let next = if is_inc { cur.add(&one) } else { cur.sub(&one) };
            let nh = self.ctx.heap.alloc_bigint(next, &vm_roots!(self))?;
            self.acc = Value::from_bigint(nh);
            return Ok(Some(ColdOutcome::Continue));
        }
        let n = ops::to_number(&self.ctx.heap, val);
        self.regs[r] = Value::from_f64(n);
        self.acc = Value::from_f64(if is_inc { n + 1.0 } else { n - 1.0 });
        Ok(Some(ColdOutcome::Continue))
    }

    #[inline]
    fn did_unwind(&self, top: usize, pc: usize) -> bool {
        self.frames.len().saturating_sub(1) != top
            || self.frames.get(top).is_some_and(|f| f.pc != pc)
    }

    #[inline(never)]
    fn coerce_property_key_val(
        &mut self,
        key: Value,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<(Value, bool), VmError> {
        if key.is_symbol() || key.is_string() {
            return Ok((key, false));
        }
        if !NANO && key.as_object().is_some() {
            if top < self.frames.len() {
                self.frames[top].pc = pc;
            }
            let prim = self.coerce_primitive(key, stdlib1::PrimitiveHint::String, stop_depth)?;
            if self.did_unwind(top, pc) {
                return Ok((Value::UNDEFINED, true));
            }
            if prim.is_symbol() || prim.is_string() {
                return Ok((prim, false));
            }
            let s = ops::to_string_lossy(&self.ctx.heap, prim);
            let sh = self
                .ctx
                .heap
                .alloc_string(JsString::from_utf8(&s), &vm_roots!(self))?;
            return Ok((Value::from_string(sh), false));
        }
        let s = ops::to_string_lossy(&self.ctx.heap, key);
        let sh = self
            .ctx
            .heap
            .alloc_string(JsString::from_utf8(&s), &vm_roots!(self))?;
        Ok((Value::from_string(sh), false))
    }

    #[inline(never)]
    fn write_prop_strict(
        &mut self,
        obj: ObjectHandle,
        atom: AtomId,
        val: Value,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        self.temp = val;
        if top < self.frames.len() {
            self.frames[top].pc = pc;
        }
        if self.is_proxy(obj) {
            let ok = self.proxy_set(obj, atom, val, Value::from_object(obj), stop_depth)?;
            if self.did_unwind(top, pc) {
                return Ok(true);
            }
            if !ok {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Proxy set trap returned falsish",
                    stop_depth,
                )?;
                return Ok(true);
            }
            return Ok(false);
        }
        if let Some(setter_opt) = self.find_accessor_setter(obj, atom)? {
            if let Some(setter) = setter_opt {
                let r = self.invoke_callback(setter, Value::from_object(obj), &[val]);
                let _ = self.handle_callback_err(r, stop_depth)?;
                return Ok(self.did_unwind(top, pc));
            }
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot set property with only a getter",
                stop_depth,
            )?;
            return Ok(true);
        }
        let is_ro_string_prop = match &self.ctx.heap.get_object(obj)?.kind {
            ObjectKind::PrimitiveWrapper(v) => {
                if let Some(sh) = v.as_string() {
                    let slen = self.ctx.heap.string_len(sh)?;
                    atom == well_known::LENGTH
                        || parse_canonical_index(&self.ctx.atoms, atom).is_some_and(|i| i < slen)
                } else {
                    false
                }
            }
            _ => false,
        };
        if is_ro_string_prop {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot assign to read only property of string",
                stop_depth,
            )?;
            return Ok(true);
        }
        let ok = self.ctx.heap.set_property_attrs_checked(
            obj,
            atom,
            val,
            negu_runtime::PropertyAttrs::DATA_DEFAULT,
            &vm_roots!(self),
        )?;
        if !ok {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot assign to read only property or non-extensible object",
                stop_depth,
            )?;
            return Ok(true);
        }
        Ok(false)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn copy_data_prop_entry(
        &mut self,
        dst: ObjectHandle,
        atom: AtomId,
        val: Value,
        use_set_strict: bool,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        self.temp = val;
        if use_set_strict {
            self.write_prop_strict(dst, atom, val, top, pc, stop_depth)
        } else {
            self.ctx.heap.define_property(
                dst,
                atom,
                val,
                negu_runtime::PropertyAttrs::DATA_DEFAULT,
                &vm_roots!(self),
            )?;
            Ok(false)
        }
    }

    #[inline(never)]
    fn collect_for_in_keys(
        &mut self,
        val: Value,
        stop_depth: usize,
    ) -> Result<Vec<Value>, VmError> {
        let mut keys = Vec::new();
        if val.is_null() || val.is_undefined() {
            return Ok(keys);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(val);
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let res = (|| -> Result<Vec<Value>, VmError> {
            let mut seen = alloc::collections::BTreeSet::new();
            let mut cur = if let Some(sh) = val.as_string() {
                let len = self.ctx.heap.flatten_string(sh)?.len();
                for i in 0..len {
                    let s = i.to_string();
                    let atom = self.ctx.atoms.intern_str(&s);
                    if seen.insert(atom) {
                        let h = self.ctx.heap.alloc_str(&s, &vm_roots!(self))?;
                        let v = Value::from_string(h);
                        self.ctx.roots.push(v);
                        keys.push(v);
                    }
                }
                Some(self.ctx.intrinsics.string_proto)
            } else if val.is_number() {
                Some(self.ctx.intrinsics.number_proto)
            } else if val.is_bool() {
                Some(self.ctx.intrinsics.boolean_proto)
            } else {
                val.as_object()
            };
            let a_gopd = self.ctx.atoms.intern_str("getOwnPropertyDescriptor");
            let a_enum = self.ctx.atoms.intern_str("enumerable");
            let mut hops = 0usize;
            while let Some(oh) = cur {
                if hops >= 256 {
                    break;
                }
                hops += 1;
                self.ctx.roots.push(Value::from_object(oh));
                if !NANO && self.is_proxy(oh) {
                    let owned = self.proxy_own_keys(oh, stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(Vec::new());
                    }
                    self.ctx.roots.push(owned);
                    let len_v = self.read_prop_value(owned, well_known::LENGTH, stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(Vec::new());
                    }
                    let len_n = ops::to_number(&self.ctx.heap, len_v);
                    let len = if len_n.is_nan() || len_n <= 0.0 {
                        0
                    } else {
                        (len_n as usize).min(1_000_000)
                    };
                    let Some((target, handler)) = self.proxy_parts(oh, stop_depth)? else {
                        return Ok(Vec::new());
                    };
                    let trap = self.ctx.heap.get_property(handler, a_gopd)?;
                    self.ctx.roots.push(trap);
                    let has_trap = !trap.is_undefined() && !trap.is_null();
                    let target_enum = if !has_trap {
                        Some(
                            self.object_keys_sorted(target, true)?
                                .into_iter()
                                .collect::<alloc::collections::BTreeSet<_>>(),
                        )
                    } else {
                        None
                    };
                    for i in 0..len {
                        let ia = self.ctx.atoms.intern_str(&i.to_string());
                        let kv = self.read_prop_value(owned, ia, stop_depth)?;
                        if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                            return Ok(Vec::new());
                        }
                        if kv.is_symbol() {
                            continue;
                        }
                        self.ctx.roots.push(kv);
                        let ks = self.string_argument(kv, stop_depth)?;
                        if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                            return Ok(Vec::new());
                        }
                        let atom = self.ctx.atoms.intern_str(&ks);
                        if self.ctx.atoms.is_symbol_atom(atom)
                            || self.ctx.atoms.is_private_atom(atom)
                        {
                            continue;
                        }
                        let (exists, is_enum) = if has_trap {
                            let kv_str =
                                Value::from_string(self.ctx.heap.alloc_str(&ks, &vm_roots!(self))?);
                            self.ctx.roots.push(kv_str);
                            let desc = self.invoke_callback(
                                trap,
                                Value::from_object(handler),
                                &[Value::from_object(target), kv_str],
                            )?;
                            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                                return Ok(Vec::new());
                            }
                            if desc.is_undefined() || desc.is_null() {
                                (false, false)
                            } else {
                                self.ctx.roots.push(desc);
                                let ev = self.read_prop_value(desc, a_enum, stop_depth)?;
                                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                                    return Ok(Vec::new());
                                }
                                (true, ops::to_boolean(&self.ctx.heap, ev))
                            }
                        } else {
                            let ex = self.ctx.heap.has_own_property(target, atom)?
                                || target_enum.as_ref().is_some_and(|s| s.contains(&atom));
                            let en = target_enum.as_ref().is_some_and(|s| s.contains(&atom));
                            (ex, en)
                        };
                        if exists && seen.insert(atom) && is_enum {
                            let h = self.ctx.heap.alloc_str(&ks, &vm_roots!(self))?;
                            let v = Value::from_string(h);
                            self.ctx.roots.push(v);
                            keys.push(v);
                        }
                    }
                    let next_proto = self.proxy_get_proto(oh, stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(Vec::new());
                    }
                    cur = next_proto.as_object();
                } else {
                    let all_keys = self.object_keys_sorted(oh, false)?;
                    let enum_set: alloc::collections::BTreeSet<AtomId> =
                        self.object_keys_sorted(oh, true)?.into_iter().collect();
                    for atom in all_keys {
                        if self.ctx.atoms.is_symbol_atom(atom)
                            || self.ctx.atoms.is_private_atom(atom)
                        {
                            continue;
                        }
                        if seen.insert(atom) && enum_set.contains(&atom) {
                            let st = self
                                .ctx
                                .atoms
                                .get(atom)
                                .cloned()
                                .unwrap_or_else(|| JsString::from_utf8(""));
                            let h = self.ctx.heap.alloc_string(st, &vm_roots!(self))?;
                            let v = Value::from_string(h);
                            self.ctx.roots.push(v);
                            keys.push(v);
                        }
                    }
                    cur = self.ctx.heap.get_prototype(oh)?;
                }
            }
            Ok(keys)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn copy_string_indices(
        &mut self,
        dst: ObjectHandle,
        sh: negu_runtime::StringHandle,
        excluded: &[AtomId],
        use_set_strict: bool,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let len = self.ctx.heap.flatten_string(sh)?.len();
        for i in 0..len {
            let atom = self.ctx.atoms.intern_str(&i.to_string());
            if excluded.contains(&atom) {
                continue;
            }
            let Some(u) = self.ctx.heap.get_string(sh)?.char_code_at(i) else {
                continue;
            };
            let cs = self
                .ctx
                .heap
                .alloc_string(JsString::from_utf16(&[u]), &vm_roots!(self))?;
            if self.copy_data_prop_entry(
                dst,
                atom,
                Value::from_string(cs),
                use_set_strict,
                top,
                pc,
                stop_depth,
            )? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn copy_data_properties(
        &mut self,
        dst: ObjectHandle,
        src_val: Value,
        excluded: &[AtomId],
        use_set_strict: bool,
        top: usize,
        pc: usize,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        if src_val.is_null() || src_val.is_undefined() {
            return Ok(false);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(dst));
        self.ctx.roots.push(src_val);
        let res = (|| -> Result<bool, VmError> {
            if let Some(sh) = src_val.as_string() {
                return self.copy_string_indices(
                    dst,
                    sh,
                    excluded,
                    use_set_strict,
                    top,
                    pc,
                    stop_depth,
                );
            }
            let Some(src) = src_val.as_object() else {
                return Ok(false);
            };
            if !NANO && self.is_proxy(src) {
                if top < self.frames.len() {
                    self.frames[top].pc = pc;
                }
                let keys_val = self.proxy_own_keys(src, stop_depth)?;
                if self.did_unwind(top, pc) {
                    return Ok(true);
                }
                let Some((target, handler)) = self.proxy_parts(src, stop_depth)? else {
                    return Ok(true);
                };
                let mut key_atoms = Vec::new();
                if let Some(ko) = keys_val.as_object()
                    && let Ok(len) = self.ctx.heap.array_len(ko)
                {
                    for i in 0..len {
                        let kv = self.ctx.heap.array_get(ko, i)?;
                        key_atoms.push(self.key_to_atom(kv));
                    }
                }
                let a_gopd = self.ctx.atoms.intern_str("getOwnPropertyDescriptor");
                let a_enum = self.ctx.atoms.intern_str("enumerable");
                for atom in key_atoms {
                    if self.ctx.atoms.is_private_atom(atom) || excluded.contains(&atom) {
                        continue;
                    }
                    let trap = self.ctx.heap.get_property(handler, a_gopd)?;
                    let enumerable = if !trap.is_undefined() && !trap.is_null() {
                        if top < self.frames.len() {
                            self.frames[top].pc = pc;
                        }
                        let key_v = self.key_to_value(atom)?;
                        let r = self.invoke_callback(
                            trap,
                            Value::from_object(handler),
                            &[Value::from_object(target), key_v],
                        );
                        let desc_val = self.handle_callback_err(r, stop_depth)?;
                        if self.did_unwind(top, pc) {
                            return Ok(true);
                        }
                        if desc_val.is_undefined() {
                            false
                        } else if let Some(dh) = desc_val.as_object() {
                            let ev =
                                self.read_prop_value(Value::from_object(dh), a_enum, stop_depth)?;
                            if self.did_unwind(top, pc) {
                                return Ok(true);
                            }
                            ops::to_boolean(&self.ctx.heap, ev)
                        } else {
                            false
                        }
                    } else if let Some((_, attrs)) = self
                        .ctx
                        .heap
                        .get_own_property_descriptor_info(target, atom)?
                    {
                        attrs.is_enumerable()
                    } else if let Some(idx) = parse_canonical_index(&self.ctx.atoms, atom) {
                        match &self.ctx.heap.get_object(target)?.kind {
                            ObjectKind::Array(_) => {
                                idx < self.ctx.heap.array_len(target)?
                                    && !self.ctx.heap.array_get(target, idx)?.is_hole()
                            }
                            ObjectKind::PrimitiveWrapper(v) => {
                                if let Some(sh) = v.as_string() {
                                    idx < self.ctx.heap.string_len(sh)?
                                } else {
                                    false
                                }
                            }
                            ObjectKind::TypedArray(ta) => idx < ta.length,
                            _ => false,
                        }
                    } else {
                        false
                    };
                    if !enumerable {
                        continue;
                    }
                    if top < self.frames.len() {
                        self.frames[top].pc = pc;
                    }
                    let val = self.read_prop_value(src_val, atom, stop_depth)?;
                    if self.did_unwind(top, pc) {
                        return Ok(true);
                    }
                    if self.copy_data_prop_entry(
                        dst,
                        atom,
                        val,
                        use_set_strict,
                        top,
                        pc,
                        stop_depth,
                    )? {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
            let (wrap_str, is_arr, ta_len) = match &self.ctx.heap.get_object(src)?.kind {
                ObjectKind::PrimitiveWrapper(v) => (v.as_string(), false, 0),
                ObjectKind::Array(_) => (None, true, 0),
                ObjectKind::TypedArray(ta) if !NANO => (None, false, ta.length),
                _ => (None, false, 0),
            };
            if let Some(sh) = wrap_str
                && self.copy_string_indices(
                    dst,
                    sh,
                    excluded,
                    use_set_strict,
                    top,
                    pc,
                    stop_depth,
                )?
            {
                return Ok(true);
            }
            if is_arr {
                let len = self.ctx.heap.array_len(src)?;
                for i in 0..len {
                    let atom = self.ctx.atoms.intern_str(&i.to_string());
                    if excluded.contains(&atom) || self.ctx.heap.has_own_property(src, atom)? {
                        continue;
                    }
                    let v = self.ctx.heap.array_get(src, i)?;
                    if v.is_hole() {
                        continue;
                    }
                    if self.copy_data_prop_entry(
                        dst,
                        atom,
                        v,
                        use_set_strict,
                        top,
                        pc,
                        stop_depth,
                    )? {
                        return Ok(true);
                    }
                }
            } else if !NANO && ta_len > 0 {
                for i in 0..ta_len {
                    let atom = self.ctx.atoms.intern_str(&i.to_string());
                    if excluded.contains(&atom) {
                        continue;
                    }
                    let v = self.typed_array_get(src, i)?;
                    if self.copy_data_prop_entry(
                        dst,
                        atom,
                        v,
                        use_set_strict,
                        top,
                        pc,
                        stop_depth,
                    )? {
                        return Ok(true);
                    }
                }
            }
            let keys = self.ctx.heap.own_enumerable_keys(src, &self.ctx.atoms)?;
            for atom in keys {
                if self.ctx.atoms.is_private_atom(atom) || excluded.contains(&atom) {
                    continue;
                }
                let Some((raw_val, attrs)) =
                    self.ctx.heap.get_own_property_descriptor_info(src, atom)?
                else {
                    continue;
                };
                if !attrs.is_enumerable() {
                    continue;
                }
                let val = if attrs.is_accessor() {
                    if top < self.frames.len() {
                        self.frames[top].pc = pc;
                    }
                    let v = self.read_prop_value(src_val, atom, stop_depth)?;
                    if self.did_unwind(top, pc) {
                        return Ok(true);
                    }
                    v
                } else {
                    raw_val
                };
                if self.copy_data_prop_entry(dst, atom, val, use_set_strict, top, pc, stop_depth)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })();
        self.temp = Value::UNDEFINED;
        self.ctx.roots.close_scope(scope);
        res
    }
}

use negu_gc::heap::parse_canonical_index;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColdOutcome {
    Continue,
    Reload,
    Return,
}

#[derive(Clone, Copy)]
struct StepCtx {
    opcode: u8,
    wide: bool,
    top: usize,
    mod_id: u32,
    fn_idx: u32,
    reg_base: usize,
    stop_depth: usize,
}
