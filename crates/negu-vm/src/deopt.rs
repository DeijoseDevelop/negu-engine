//! Contrato de pausa para el host de diagnóstico. El préstamo exclusivo evita
//! mezclar handles de contextos distintos y consumir dos veces una captura.
use super::{Runner, VmContext, VmError, VmRoots};
use alloc::vec::Vec;
use negu_bytecode::{VerifiedModule, op, operands_len, spec};
use negu_gc::{TraceRoots, Tracer};
use negu_runtime::Value;

pub use crate::frame::CallFrame as DeoptFrameState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SafepointEntry {
    pub function: u32,
    pub pc: u32,
    /// Todos los registros etiquetados de 0 a slots (exclusivo).
    pub slots: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StackMap(Vec<SafepointEntry>);
impl StackMap {
    /// Todas las fronteras de instrucción son reanudables en T0.
    pub fn build(module: &VerifiedModule) -> Result<Self, VmError> {
        let mut points = Vec::new();
        for (i, f) in module.functions().iter().enumerate() {
            let start = f.code_offset as usize;
            let code = &module.code()[start..start + f.code_len as usize];
            let mut pc = 0;
            while pc < code.len() {
                points.push(SafepointEntry {
                    function: i as u32,
                    pc: pc as u32,
                    slots: f.frame_size,
                });
                let wide = code[pc] == op::WIDE;
                pc += usize::from(wide);
                let instruction = spec(*code.get(pc).ok_or(VmError::InvalidBytecode)?)
                    .ok_or(VmError::InvalidBytecode)?;
                pc += 1 + operands_len(instruction, wide);
            }
            if pc != code.len() {
                return Err(VmError::InvalidBytecode);
            }
        }
        Ok(Self(points))
    }
    pub fn entries(&self) -> &[SafepointEntry] {
        &self.0
    }
    pub fn verify(&self, module: &VerifiedModule) -> Result<(), VmError> {
        if *self == Self::build(module)? {
            Ok(())
        } else {
            Err(VmError::InvalidBytecode)
        }
    }
}

pub struct DeoptState<'a> {
    ctx: &'a mut VmContext,
    budget: usize,
    regs: Vec<Value>,
    frames: Vec<DeoptFrameState>,
    iter_stack: Vec<crate::frame::IterState>,
    acc: Value,
    temp: Value,
    last_thrown: Option<Value>,
    active_joins: Vec<negu_runtime::ObjectHandle>,
}
impl DeoptState<'_> {
    pub fn frames(&self) -> &[DeoptFrameState] {
        &self.frames
    }
    pub fn registers(&self) -> &[Value] {
        &self.regs
    }
    pub fn budget_left(&self) -> usize {
        self.budget
    }
    pub fn accumulator(&self) -> Value {
        self.acc
    }
    pub fn temp(&self) -> Value {
        self.temp
    }
    pub fn trace_roots(&self, tracer: &mut Tracer<'_>) {
        vm_roots!(self).trace(tracer);
    }
    pub fn collect(&mut self) -> usize {
        self.ctx.heap.collect(&vm_roots!(self))
    }
}

pub fn capture_deopt_at(
    ctx: &mut VmContext,
    id: u32,
    point: SafepointEntry,
    budget: usize,
) -> Result<DeoptState<'_>, VmError> {
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    if ctx.active_budget.is_some() || ctx.tier1.is_enabled() {
        return Err(VmError::TypeError);
    }
    let module = &ctx
        .modules
        .get(id as usize)
        .ok_or(VmError::InvalidBytecode)?
        .module;
    if !StackMap::build(module)?.entries().contains(&point) {
        return Err(VmError::InvalidBytecode);
    }
    let mut runner = super::entry_runner::<false>(ctx, id, budget)?;
    let mut captured = false;
    runner.dispatch_until(0, |m, f, pc, _, _| {
        captured = m == id && f == point.function && pc == point.pc as usize;
        captured
    })?;
    if !captured {
        return Err(VmError::InvalidBytecode);
    }
    Ok(DeoptState {
        ctx: runner.ctx,
        budget: runner.budget,
        frames: runner.frames,
        regs: runner.regs,
        iter_stack: runner.iter_stack,
        acc: runner.acc,
        temp: runner.temp,
        last_thrown: runner.last_thrown,
        active_joins: runner.active_joins,
    })
}

pub fn execute_from_deopt(state: DeoptState<'_>) -> Result<(Value, usize), VmError> {
    let mut runner = Runner::<false> {
        ctx: state.ctx,
        budget: state.budget,
        frames: state.frames,
        regs: state.regs,
        iter_stack: state.iter_stack,
        acc: state.acc,
        temp: state.temp,
        last_thrown: state.last_thrown,
        active_joins: state.active_joins,
        skip_root_handlers: false,
        native_new_target: Value::UNDEFINED,
    };
    let result = runner
        .check_interrupt()
        .and_then(|()| runner.run_until_depth(0));
    runner.ctx.last_budget_left = runner.budget;
    result.map(|v| (v, runner.budget))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WxPolicy {
    Writable,
    Executable,
}
impl WxPolicy {
    /// El host retira los ejecutores antes de escribir y sincroniza la caché al publicar.
    pub fn permits(self, next: Self, quiescent: bool, icache_synced: bool) -> bool {
        match (self, next) {
            (Self::Executable, Self::Writable) => quiescent,
            (Self::Writable, Self::Executable) => icache_synced,
            _ => false,
        }
    }
}
