//! Inspección síncrona y sesiones pausables/reanudables controladas por el host
//! (`J4`, `ADR-0078`). Los préstamos caducan al volver a la VM.
pub use crate::source_map::{OriginalLocation, SourceMap};
use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::ops::ControlFlow;
pub use negu_bytecode::LocalVarSpan;
use negu_bytecode::VerifiedModule;
use negu_runtime::Value;

use crate::deopt::StackMap;
use crate::frame::{CallFrame, IterState, VmRoots};
use crate::{InstalledProgram, Runner, VmContext, VmError};

#[derive(Clone, Debug, Default)]
pub struct DebugLocalInfo {
    pub fn_locals: Vec<Vec<LocalVarSpan>>,
}

/// Estado de un enlace léxico visible en el PC actual (incl. TDZ vía `initialized`).
#[derive(Clone, Copy, Debug)]
pub struct LocalBinding<'a> {
    pub name: &'a str,
    pub value: Value,
    pub initialized: bool,
}

/// Vista del marco activo antes de ejecutar la instrucción en `pc`.
pub struct DebugFrame<'a> {
    pub(crate) heap: &'a negu_gc::Heap,
    pub(crate) source_map: Option<&'a SourceMap>,
    pub(crate) locals_info: Option<&'a [LocalVarSpan]>,
    pub module_id: u32,
    pub function: u32,
    pub pc: usize,
    pub depth: usize,
    pub registers: &'a [Value],
    pub accumulator: Value,
    pub module: &'a VerifiedModule,
}

impl<'a> DebugFrame<'a> {
    pub fn original_location(&self) -> Option<OriginalLocation<'a>> {
        let (l, c) = self.location()?;
        self.source_map?.lookup(l, c)
    }
    fn local(&self, reg: u16) -> Option<Value> {
        let value = *self.registers.get(reg as usize)?;
        Some(
            value
                .as_object()
                .and_then(|h| self.heap.get_upvalue(h).ok())
                .unwrap_or(value),
        )
    }
    pub fn local_by_name(&self, name: &str) -> Option<Value> {
        let span = self.visible().find(|s| s.name == name)?;
        self.local(span.reg)
    }
    pub fn locals(&self) -> Vec<(&'a str, Value)> {
        let mut seen = BTreeSet::new();
        self.visible()
            .filter(|s| seen.insert(s.name.as_str()))
            .filter_map(|s| Some((s.name.as_str(), self.local(s.reg)?)))
            .collect()
    }
    pub fn local_bindings(&self) -> Vec<LocalBinding<'a>> {
        let mut seen = BTreeSet::new();
        self.visible()
            .filter(|s| seen.insert(s.name.as_str()))
            .filter_map(|s| {
                let value = self.local(s.reg)?;
                Some(LocalBinding {
                    name: s.name.as_str(),
                    value,
                    initialized: !value.is_uninitialized(),
                })
            })
            .collect()
    }
    fn visible(&self) -> impl Iterator<Item = &'a LocalVarSpan> {
        // El emisor cierra primero el ámbito más interno.
        let pc = self.pc;
        self.locals_info
            .unwrap_or_default()
            .iter()
            .filter(move |s| (s.start_pc as usize..s.end_pc as usize).contains(&pc))
    }

    /// Línea y columna de la sentencia, si el productor conservó la sección DEBUG.
    pub fn location(&self) -> Option<(u32, u32)> {
        self.module
            .lookup_location(self.function, u32::try_from(self.pc).ok()?)
    }
}

pub(crate) type DebugHook = dyn FnMut(DebugFrame<'_>) -> ControlFlow<()>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugStepMode {
    Continue,
    StepInto,
    StepOver { target_depth: usize },
    StepOut { target_depth: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugStopReason {
    Breakpoint { mod_id: u32, fn_idx: u32, pc: usize },
    Step,
    CooperativeRequest,
}

#[allow(clippy::large_enum_variant)]
pub enum RunOutcome<'a> {
    Completed(Value),
    Paused(PausedSession<'a>),
}

/// Estado exclusivo de una sesión depurable pausada en T0 o T1.
pub struct PausedSession<'a> {
    ctx: &'a mut VmContext,
    budget: usize,
    regs: Vec<Value>,
    frames: Vec<CallFrame>,
    frame_extras: Vec<(usize, crate::frame::FrameExtra)>,
    iter_stack: Vec<IterState>,
    acc: Value,
    temp: Value,
    last_thrown: Option<Value>,
    active_joins: Vec<negu_runtime::ObjectHandle>,
    skip_root_handlers: bool,
    native_new_target: Value,
    stop_reason: DebugStopReason,
    breakpoints: BTreeSet<(u32, u32, usize)>,
}

fn validate_breakpoint(
    ctx: &VmContext,
    mod_id: u32,
    fn_idx: u32,
    pc: usize,
) -> Result<(), VmError> {
    if !ctx.is_module_active(mod_id) {
        return Err(VmError::InvalidProgram);
    }
    let module = &ctx.modules[mod_id as usize].module;
    let map = StackMap::build(module)?;
    if map
        .entries()
        .iter()
        .any(|e| e.function == fn_idx && e.pc as usize == pc)
    {
        Ok(())
    } else {
        Err(VmError::InvalidBytecode)
    }
}

fn run_debug_session<'a>(
    mut runner: Runner<'a, false>,
    breakpoints: BTreeSet<(u32, u32, usize)>,
    step_mode: DebugStepMode,
    skip_first: bool,
) -> Result<RunOutcome<'a>, VmError> {
    let mut stop_reason: Option<DebugStopReason> = None;
    let mut skipped = false;
    let res = runner.dispatch_until::<true>(0, |m, f, pc, depth, coop| {
        if skip_first && !skipped {
            skipped = true;
            return false;
        }
        if coop {
            stop_reason = Some(DebugStopReason::CooperativeRequest);
            return true;
        }
        if breakpoints.contains(&(m, f, pc)) {
            stop_reason = Some(DebugStopReason::Breakpoint {
                mod_id: m,
                fn_idx: f,
                pc,
            });
            return true;
        }
        let step_hit = match step_mode {
            DebugStepMode::Continue => false,
            DebugStepMode::StepInto => true,
            DebugStepMode::StepOver { target_depth } => depth <= target_depth,
            DebugStepMode::StepOut { target_depth } => depth < target_depth,
        };
        if step_hit {
            stop_reason = Some(DebugStopReason::Step);
            return true;
        }
        false
    });
    match res {
        Ok(val) => {
            if let Some(reason) = stop_reason {
                let last_thrown = runner.last_thrown;
                runner.regs.truncate(runner.reg_top);
                Ok(RunOutcome::Paused(PausedSession {
                    ctx: runner.ctx,
                    budget: runner.budget,
                    regs: runner.regs,
                    frames: runner.frames,
                    frame_extras: runner.frame_extras,
                    iter_stack: runner.iter_stack,
                    acc: runner.acc,
                    temp: runner.temp,
                    last_thrown,
                    active_joins: runner.active_joins,
                    skip_root_handlers: runner.skip_root_handlers,
                    native_new_target: runner.native_new_target,
                    stop_reason: reason,
                    breakpoints,
                    // step_mode consumed; next call sets a new one.
                }))
            } else {
                let remaining = runner.budget;
                if runner.ctx.active_budget.is_some() {
                    runner.ctx.active_budget = Some(remaining);
                }
                runner.ctx.last_budget_left = remaining;
                let Runner {
                    ctx, regs, frames, ..
                } = runner;
                ctx.return_exec_pools(regs, frames);
                Ok(RunOutcome::Completed(val))
            }
        }
        Err(err) => {
            let remaining = runner.budget;
            runner.ctx.last_budget_left = remaining;
            let Runner {
                ctx, regs, frames, ..
            } = runner;
            ctx.return_exec_pools(regs, frames);
            Err(err)
        }
    }
}

pub fn debug_start_loaded<'a>(
    ctx: &'a mut VmContext,
    mod_id: u32,
    budget: usize,
    breakpoints: &[(u32, u32, usize)],
    step_mode: DebugStepMode,
) -> Result<RunOutcome<'a>, VmError> {
    if let Err(reason) = ctx.check_resumable() {
        return Err(VmError::NonResumable(reason));
    }
    let mut bp_set = BTreeSet::new();
    for &(m, f, pc) in breakpoints {
        validate_breakpoint(ctx, m, f, pc)?;
        bp_set.insert((m, f, pc));
    }
    let runner = super::entry_runner::<false>(ctx, mod_id, budget)?;
    run_debug_session(runner, bp_set, step_mode, false)
}

pub fn debug_start_program<'a>(
    ctx: &'a mut VmContext,
    program: InstalledProgram,
    budget: usize,
    breakpoints: &[(u32, u32, usize)],
    step_mode: DebugStepMode,
) -> Result<RunOutcome<'a>, VmError> {
    if let Err(reason) = ctx.check_resumable() {
        return Err(VmError::NonResumable(reason));
    }
    let mod_id = ctx.validate_program(program)?;
    debug_start_loaded(ctx, mod_id, budget, breakpoints, step_mode)
}

impl<'a> PausedSession<'a> {
    #[inline]
    pub fn stop_reason(&self) -> DebugStopReason {
        self.stop_reason
    }

    #[inline]
    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    #[inline]
    pub fn budget_left(&self) -> usize {
        self.budget
    }

    #[inline]
    pub fn accumulator(&self) -> Value {
        self.acc
    }

    fn build_frame(&self, idx: usize) -> DebugFrame<'_> {
        let f = &self.frames[idx];
        let dbg = self.ctx.debug_state.as_ref();
        DebugFrame {
            heap: &self.ctx.heap,
            source_map: dbg.and_then(|d| d.source_maps.get(&f.module_id)),
            locals_info: dbg
                .and_then(|d| d.debug_locals.get(&f.module_id))
                .and_then(|l| l.fn_locals.get(f.fn_idx as usize))
                .map(Vec::as_slice),
            module_id: f.module_id,
            function: f.fn_idx,
            pc: f.pc,
            depth: idx + 1,
            registers: &self.regs[f.reg_base..f.reg_base + f.frame_size as usize],
            accumulator: self.acc,
            module: &self.ctx.modules[f.module_id as usize].module,
        }
    }

    pub fn frame(&self) -> DebugFrame<'_> {
        self.build_frame(self.frames.len() - 1)
    }

    pub fn frames(&self) -> Vec<DebugFrame<'_>> {
        (0..self.frames.len())
            .map(|i| self.build_frame(i))
            .collect()
    }

    pub fn collect_garbage(&mut self) -> usize {
        self.ctx.heap.collect(&vm_roots!(self, all_regs))
    }

    pub fn add_breakpoint(&mut self, mod_id: u32, fn_idx: u32, pc: usize) -> Result<(), VmError> {
        validate_breakpoint(self.ctx, mod_id, fn_idx, pc)?;
        self.breakpoints.insert((mod_id, fn_idx, pc));
        Ok(())
    }

    pub fn remove_breakpoint(&mut self, mod_id: u32, fn_idx: u32, pc: usize) -> bool {
        self.breakpoints.remove(&(mod_id, fn_idx, pc))
    }

    fn resume_with(self, step_mode: DebugStepMode) -> Result<RunOutcome<'a>, VmError> {
        if self.ctx.interrupt.is_interrupted() {
            self.abort();
            return Err(VmError::Interrupted);
        }
        let reg_top = self.regs.len();
        let runner = Runner::<false> {
            ctx: self.ctx,
            budget: self.budget,
            regs: self.regs,
            reg_top,
            frames: self.frames,
            frame_extras: self.frame_extras,
            iter_stack: self.iter_stack,
            acc: self.acc,
            temp: self.temp,
            last_thrown: self.last_thrown,
            active_joins: self.active_joins,
            skip_root_handlers: self.skip_root_handlers,
            native_new_target: self.native_new_target,
            sample_ctr: 0,
        };
        run_debug_session(runner, self.breakpoints, step_mode, true)
    }

    pub fn continue_run(self) -> Result<RunOutcome<'a>, VmError> {
        self.resume_with(DebugStepMode::Continue)
    }

    pub fn step_into(self) -> Result<RunOutcome<'a>, VmError> {
        self.resume_with(DebugStepMode::StepInto)
    }

    pub fn step_over(self) -> Result<RunOutcome<'a>, VmError> {
        let target_depth = self.frames.len();
        self.resume_with(DebugStepMode::StepOver { target_depth })
    }

    pub fn step_out(self) -> Result<RunOutcome<'a>, VmError> {
        let target_depth = self.frames.len();
        self.resume_with(DebugStepMode::StepOut { target_depth })
    }

    pub fn abort(self) {
        self.ctx.last_budget_left = self.budget;
        self.ctx.return_exec_pools(self.regs, self.frames);
    }
}
