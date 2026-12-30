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
    frame_extras: Vec<(usize, crate::frame::FrameExtra)>,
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
        vm_roots!(self, all_regs).trace(tracer);
    }
    pub fn collect(&mut self) -> usize {
        self.ctx.heap.collect(&vm_roots!(self, all_regs))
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
    runner.dispatch_until::<true>(0, |m, f, pc, _, _| {
        captured = m == id && f == point.function && pc == point.pc as usize;
        captured
    })?;
    if !captured {
        return Err(VmError::InvalidBytecode);
    }
    let last_thrown = runner.last_thrown;
    runner.regs.truncate(runner.reg_top);
    Ok(DeoptState {
        ctx: runner.ctx,
        budget: runner.budget,
        frames: runner.frames,
        frame_extras: runner.frame_extras,
        regs: runner.regs,
        iter_stack: runner.iter_stack,
        acc: runner.acc,
        temp: runner.temp,
        last_thrown,
        active_joins: runner.active_joins,
    })
}

pub fn execute_from_deopt(state: DeoptState<'_>) -> Result<(Value, usize), VmError> {
    let reg_top = state.regs.len();
    let mut runner = Runner::<false> {
        ctx: state.ctx,
        budget: state.budget,
        frames: state.frames,
        frame_extras: state.frame_extras,
        regs: state.regs,
        reg_top,
        iter_stack: state.iter_stack,
        acc: state.acc,
        temp: state.temp,
        last_thrown: state.last_thrown,
        active_joins: state.active_joins,
        skip_root_handlers: false,
        native_new_target: Value::UNDEFINED,
        sample_ctr: 0,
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

/// Transición experimental de una hoja síncrona. Solo el piloto aislado
/// habilita esta interfaz. El llamador interpretado conserva todas sus raíces.
#[cfg(feature = "jit-hooks")]
pub enum LeafExit {
    Fallback,
    Return,
    Resume(u32),
    Interrupt,
}

#[cfg(feature = "jit-hooks")]
pub struct LeafState<'a> {
    pub module: &'a VerifiedModule,
    pub function: u32,
    pub regs: &'a mut [u64],
    pub acc: u64,
    pub budget: u64,
    pub interrupt: &'a core::sync::atomic::AtomicBool,
}

#[cfg(feature = "jit-hooks")]
impl DeoptState<'_> {
    /// Solo se admite la entrada en PC cero. Una salida parcial debe
    /// devolver el PC pendiente antes de cobrarlo, nunca reiniciar la hoja.
    pub fn run_leaf(
        &mut self,
        run: impl FnOnce(&mut LeafState<'_>) -> LeafExit,
    ) -> Result<(), VmError> {
        if self.frames.is_empty() {
            return Err(VmError::InvalidBytecode);
        }
        if self.ctx.interrupt.is_interrupted() {
            return Err(VmError::Interrupted);
        }
        if self.frames.len() < 2
            || (self.frames[self.frames.len() - 2].flags & crate::frame::FRAME_SUPER_PENDING) != 0
        {
            return Ok(());
        }
        dispatch_leaf(
            self.ctx,
            &mut self.frames,
            &mut self.regs,
            &mut self.acc,
            &mut self.budget,
            run,
        )
    }
}

/// Entrada experimental del host. Conserva los mismos controles, pools y
/// cuota de call_function. Solo la primera hoja puede cambiar de nivel.
#[cfg(feature = "jit-hooks")]
pub fn call_with_leaf(
    ctx: &mut VmContext,
    callee: Value,
    this_val: Value,
    args: &[Value],
    budget: usize,
    run: impl FnOnce(&mut LeafState<'_>) -> LeafExit,
) -> Result<Value, VmError> {
    super::call_with_runner(ctx, callee, this_val, args, budget, |runner| {
        runner.invoke_with_entry(callee, this_val, args, false, |s| {
            dispatch_leaf(
                s.ctx,
                &mut s.frames,
                &mut s.regs,
                &mut s.acc,
                &mut s.budget,
                run,
            )
        })
    })
}

#[cfg(feature = "jit-hooks")]
pub(crate) fn dispatch_leaf(
    ctx: &VmContext,
    frames: &mut Vec<DeoptFrameState>,
    regs_all: &mut Vec<Value>,
    acc: &mut Value,
    budget: &mut usize,
    run: impl FnOnce(&mut LeafState<'_>) -> LeafExit,
) -> Result<(), VmError> {
    let frame = frames.last().ok_or(VmError::InvalidBytecode)?;
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    if frame.pc != 0 || frame.frame_size > 64 || frame.flags != 0 {
        return Ok(());
    }
    let module = &ctx.modules[frame.module_id as usize].module;
    let regs = regs_all
        .get(frame.reg_base..)
        .filter(|r| r.len() == frame.frame_size as usize)
        .ok_or(VmError::InvalidBytecode)?;
    let mut slots = [0; 64];
    for (slot, value) in slots.iter_mut().zip(regs) {
        *slot = value.raw_bits();
    }
    let mut leaf = LeafState {
        module,
        function: frame.fn_idx,
        regs: &mut slots[..regs.len()],
        acc: acc.raw_bits(),
        budget: *budget as u64,
        interrupt: ctx.interrupt.as_atomic(),
    };
    let exit = run(&mut leaf);
    if matches!(exit, LeafExit::Fallback) {
        return Ok(());
    }
    if matches!(exit, LeafExit::Interrupt) || ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    // Una hoja sin asignaciones solo puede devolver referencias ya
    // presentes en su marco. Rechazar handles ajenos y aumentos de cuota.
    let valid = |bits: u64| {
        let v = Value::from_raw_bits_internal(bits);
        v.is_number()
            || v.is_bool()
            || v.is_null()
            || v.is_undefined()
            || v.is_uninitialized()
            || bits == acc.raw_bits()
            || regs.iter().any(|r| r.raw_bits() == bits)
    };
    if leaf.regs.len() != regs.len()
        || leaf.function != frame.fn_idx
        || !core::ptr::eq(leaf.module, module.as_ref())
        || leaf.budget > *budget as u64
        || !valid(leaf.acc)
        || !leaf.regs.iter().copied().all(valid)
    {
        return Err(VmError::InvalidBytecode);
    }
    let base = frame.reg_base;
    match exit {
        LeafExit::Resume(pc) => {
            let fd = &module.functions()[frame.fn_idx as usize];
            let code = &module.code()[fd.code_offset as usize..][..fd.code_len as usize];
            let mut offset = 0;
            while offset < pc as usize {
                let wide = code.get(offset) == Some(&op::WIDE);
                offset += usize::from(wide);
                let instruction = spec(*code.get(offset).ok_or(VmError::InvalidBytecode)?)
                    .ok_or(VmError::InvalidBytecode)?;
                offset += 1 + operands_len(instruction, wide);
            }
            if offset != pc as usize || offset >= code.len() {
                return Err(VmError::InvalidBytecode);
            }
            frames.last_mut().ok_or(VmError::InvalidBytecode)?.pc = offset;
            for (slot, &bits) in regs_all[base..].iter_mut().zip(leaf.regs.iter()) {
                *slot = Value::from_raw_bits_internal(bits);
            }
        }
        LeafExit::Return => {
            if leaf.budget == *budget as u64 {
                return Err(VmError::InvalidBytecode);
            }
            frames.pop();
            regs_all.truncate(base);
        }
        _ => return Err(VmError::InvalidBytecode),
    }
    *acc = Value::from_raw_bits_internal(leaf.acc);
    *budget = leaf.budget as usize;
    Ok(())
}

/// Adaptador de confianza del piloto. Solo para CALL y CALL_METHOD en el mismo módulo.
#[cfg(feature = "jit-hooks")]
pub type LeafHook = dyn Fn(&mut LeafState<'_>) -> LeafExit;

#[cfg(feature = "jit-hooks")]
impl VmContext {
    pub fn set_leaf_hook(&mut self, hook: Option<alloc::boxed::Box<LeafHook>>) {
        self.leaf_hook = hook;
    }
}
