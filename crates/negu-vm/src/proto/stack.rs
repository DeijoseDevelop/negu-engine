//! Prototipo A — VM de pila (operandos implícitos en la pila de evaluación).

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use negu_runtime::Value;

use super::ir::{BinOp, Expr, IrFunction, IrModule, Stmt};
use super::{
    BytecodeMetrics, CellHandle, ExecResult, MAX_CALL_DEPTH, Store, VmError, cold_err, exec_binop,
    patch_u32, read_i8, read_u8, read_u16, read_u32, sort_array_with_cmp,
};

mod op {
    pub const CONST_I8: u8 = 0x01;
    pub const CONST_K: u8 = 0x02;
    pub const LOAD_LOCAL: u8 = 0x03;
    pub const STORE_LOCAL: u8 = 0x04;
    pub const LOAD_BOXED: u8 = 0x05;
    pub const STORE_BOXED: u8 = 0x06;
    pub const LOAD_UPVAL: u8 = 0x07;
    pub const STORE_UPVAL: u8 = 0x08;
    pub const POP: u8 = 0x09;
    pub const ADD: u8 = 0x10;
    pub const SUB: u8 = 0x11;
    pub const MUL: u8 = 0x12;
    pub const DIV: u8 = 0x13;
    pub const REM: u8 = 0x14;
    pub const LT: u8 = 0x15;
    pub const LE: u8 = 0x16;
    pub const NEG: u8 = 0x17;
    pub const JMP: u8 = 0x20;
    pub const JMP_FALSE: u8 = 0x21;
    pub const CALL: u8 = 0x22;
    pub const CALL_VALUE: u8 = 0x23;
    pub const RET: u8 = 0x24;
    pub const NEW_OBJ3: u8 = 0x30;
    pub const GET_FIELD: u8 = 0x31;
    pub const NEW_ARRAY: u8 = 0x32;
    pub const ARRAY_PUSH: u8 = 0x33;
    pub const ARRAY_LEN: u8 = 0x34;
    pub const ARRAY_GET: u8 = 0x35;
    pub const ARRAY_SORT: u8 = 0x36;
    pub const MAKE_CLOSURE: u8 = 0x37;
}

pub struct CompiledFunc {
    pub param_count: u8,
    pub local_count: u8,
    pub boxed_locals: Box<[u8]>,
    pub code: Box<[u8]>,
    pub max_stack: usize,
}

pub struct StackProgram {
    pub functions: Box<[CompiledFunc]>,
    pub constants: Box<[Value]>,
    pub entry: u16,
}

impl StackProgram {
    pub fn metrics(&self) -> BytecodeMetrics {
        let code_bytes: usize = self.functions.iter().map(|f| f.code.len()).sum();
        let max_frame_slots = self
            .functions
            .iter()
            .map(|f| f.local_count as usize + f.max_stack)
            .max()
            .unwrap_or(0);
        BytecodeMetrics {
            code_bytes,
            const_count: self.constants.len(),
            func_count: self.functions.len(),
            max_frame_slots,
        }
    }
}

struct ConstPool(Vec<Value>);

impl ConstPool {
    fn intern(&mut self, val: Value) -> u16 {
        let bits = val.raw_bits();
        if let Some(pos) = self.0.iter().position(|v| v.raw_bits() == bits) {
            return pos as u16;
        }
        let idx = self.0.len() as u16;
        self.0.push(val);
        idx
    }
}

struct Compiler<'a> {
    consts: &'a mut ConstPool,
    boxed: &'a [u8],
    code: Vec<u8>,
    depth: usize,
    max_depth: usize,
}

impl<'a> Compiler<'a> {
    fn push(&mut self, n: usize) {
        self.depth += n;
        if self.depth > self.max_depth {
            self.max_depth = self.depth;
        }
    }
    fn pop(&mut self, n: usize) {
        self.depth = self.depth.saturating_sub(n);
    }
    fn is_boxed(&self, idx: u8) -> bool {
        self.boxed.contains(&idx)
    }

    fn emit_u16(&mut self, v: u16) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }
    fn emit_u32(&mut self, v: u32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }
    fn emit_jmp_placeholder(&mut self, opc: u8) -> usize {
        self.code.push(opc);
        let pos = self.code.len();
        self.emit_u32(0);
        pos
    }

    fn emit_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::ConstI32(n) => {
                if let Ok(imm) = i8::try_from(*n) {
                    self.code.push(op::CONST_I8);
                    self.code.push(imm as u8);
                } else {
                    let k = self.consts.intern(Value::from_int32(*n));
                    self.code.push(op::CONST_K);
                    self.emit_u16(k);
                }
                self.push(1);
            }
            Expr::ConstF64(n) => {
                let k = self.consts.intern(Value::from_f64(*n));
                self.code.push(op::CONST_K);
                self.emit_u16(k);
                self.push(1);
            }
            Expr::Local(idx) => {
                self.code.push(if self.is_boxed(*idx) {
                    op::LOAD_BOXED
                } else {
                    op::LOAD_LOCAL
                });
                self.code.push(*idx);
                self.push(1);
            }
            Expr::Upval(idx) => {
                self.code.push(op::LOAD_UPVAL);
                self.code.push(*idx);
                self.push(1);
            }
            Expr::Bin(bin_op, a, b) => {
                self.emit_expr(a);
                self.emit_expr(b);
                let opc = match bin_op {
                    BinOp::Add => op::ADD,
                    BinOp::Sub => op::SUB,
                    BinOp::Mul => op::MUL,
                    BinOp::Div => op::DIV,
                    BinOp::Rem => op::REM,
                    BinOp::Lt => op::LT,
                    BinOp::Le => op::LE,
                };
                self.code.push(opc);
                self.pop(1);
            }
            Expr::Neg(a) => {
                self.emit_expr(a);
                self.code.push(op::NEG);
            }
            Expr::Call { func, args } => {
                for arg in args {
                    self.emit_expr(arg);
                }
                self.code.push(op::CALL);
                self.emit_u16(*func);
                self.code.push(args.len() as u8);
                self.pop(args.len());
                self.push(1);
            }
            Expr::CallValue { callee, args } => {
                self.emit_expr(callee);
                for arg in args {
                    self.emit_expr(arg);
                }
                self.code.push(op::CALL_VALUE);
                self.code.push(args.len() as u8);
                self.pop(args.len() + 1);
                self.push(1);
            }
            Expr::NewObj3(fields) => {
                for f in fields {
                    self.emit_expr(f);
                }
                self.code.push(op::NEW_OBJ3);
                self.pop(2);
            }
            Expr::GetField { obj, slot } => {
                self.emit_expr(obj);
                self.code.push(op::GET_FIELD);
                self.code.push(*slot);
            }
            Expr::NewArray => {
                self.code.push(op::NEW_ARRAY);
                self.push(1);
            }
            Expr::ArrayLen(arr) => {
                self.emit_expr(arr);
                self.code.push(op::ARRAY_LEN);
            }
            Expr::ArrayGet { arr, idx } => {
                self.emit_expr(arr);
                self.emit_expr(idx);
                self.code.push(op::ARRAY_GET);
                self.pop(1);
            }
            Expr::MakeClosure { func, captures } => {
                self.code.push(op::MAKE_CLOSURE);
                self.emit_u16(*func);
                self.code.push(captures.len() as u8);
                self.code.extend_from_slice(captures);
                self.push(1);
            }
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::SetLocal(idx, expr) => {
                self.emit_expr(expr);
                self.code.push(if self.is_boxed(*idx) {
                    op::STORE_BOXED
                } else {
                    op::STORE_LOCAL
                });
                self.code.push(*idx);
                self.pop(1);
            }
            Stmt::SetUpval(idx, expr) => {
                self.emit_expr(expr);
                self.code.push(op::STORE_UPVAL);
                self.code.push(*idx);
                self.pop(1);
            }
            Stmt::ArrayPush { arr, val } => {
                self.code.push(op::LOAD_LOCAL);
                self.code.push(*arr);
                self.push(1);
                self.emit_expr(val);
                self.code.push(op::ARRAY_PUSH);
                self.pop(2);
            }
            Stmt::ArraySort { arr, cmp_func } => {
                self.code.push(op::ARRAY_SORT);
                self.code.push(*arr);
                self.emit_u16(*cmp_func);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                self.emit_expr(cond);
                let jf = self.emit_jmp_placeholder(op::JMP_FALSE);
                self.pop(1);
                for s in then_body {
                    self.emit_stmt(s);
                }
                if else_body.is_empty() {
                    let end = self.code.len() as u32;
                    patch_u32(&mut self.code, jf, end);
                } else {
                    let je = self.emit_jmp_placeholder(op::JMP);
                    let else_start = self.code.len() as u32;
                    patch_u32(&mut self.code, jf, else_start);
                    for s in else_body {
                        self.emit_stmt(s);
                    }
                    let end = self.code.len() as u32;
                    patch_u32(&mut self.code, je, end);
                }
            }
            Stmt::While { cond, body } => {
                let start = self.code.len() as u32;
                self.emit_expr(cond);
                let jf = self.emit_jmp_placeholder(op::JMP_FALSE);
                self.pop(1);
                for s in body {
                    self.emit_stmt(s);
                }
                let back = self.emit_jmp_placeholder(op::JMP);
                patch_u32(&mut self.code, back, start);
                let end = self.code.len() as u32;
                patch_u32(&mut self.code, jf, end);
            }
            Stmt::Return(expr) => {
                self.emit_expr(expr);
                self.code.push(op::RET);
                self.pop(1);
            }
            Stmt::Expr(expr) => {
                self.emit_expr(expr);
                self.code.push(op::POP);
                self.pop(1);
            }
        }
    }
}

pub fn compile(module: &IrModule) -> StackProgram {
    let mut consts = ConstPool(Vec::new());
    let functions = module
        .functions
        .iter()
        .map(|f: &IrFunction| {
            let mut c = Compiler {
                consts: &mut consts,
                boxed: &f.boxed_locals,
                code: Vec::new(),
                depth: 0,
                max_depth: 0,
            };
            for stmt in &f.body {
                c.emit_stmt(stmt);
            }
            if c.code.last().copied() != Some(op::RET) {
                c.code.push(op::CONST_I8);
                c.code.push(0);
                c.code.push(op::RET);
                c.push(1);
            }
            CompiledFunc {
                param_count: f.param_count,
                local_count: f.local_count,
                boxed_locals: f.boxed_locals.clone().into_boxed_slice(),
                code: c.code.into_boxed_slice(),
                max_stack: c.max_depth,
            }
        })
        .collect();
    StackProgram {
        functions,
        constants: consts.0.into_boxed_slice(),
        entry: module.entry,
    }
}

struct Frame {
    func_id: u16,
    pc: usize,
    base: usize,
    upvalues: Option<Box<[CellHandle]>>,
    cells: Option<Box<[CellHandle]>>,
}

#[inline]
fn pop_val(stack: &mut Vec<Value>) -> Result<Value, VmError> {
    stack.pop().ok_or(VmError::InvalidBytecode)
}

#[inline]
fn binop_step(stack: &mut Vec<Value>, bin_op: BinOp) -> Result<(), VmError> {
    let rhs = pop_val(stack)?;
    let lhs = pop_val(stack)?;
    stack.push(exec_binop(bin_op, lhs, rhs)?);
    Ok(())
}

fn push_frame(
    program: &StackProgram,
    store: &mut Store,
    stack: &mut Vec<Value>,
    frames: &mut Vec<Frame>,
    func_id: u16,
    argc: usize,
    upvalues: Option<Box<[CellHandle]>>,
) -> Result<(), VmError> {
    if frames.len() >= MAX_CALL_DEPTH {
        return Err(VmError::StackOverflow);
    }
    let func = program
        .functions
        .get(func_id as usize)
        .ok_or(VmError::InvalidBytecode)?;
    if argc != func.param_count as usize || stack.len() < argc {
        return Err(VmError::InvalidBytecode);
    }
    let base = stack.len() - argc;
    let total_locals = func.local_count as usize;
    stack.resize(base + total_locals, Value::UNDEFINED);
    let cells = if func.boxed_locals.is_empty() {
        None
    } else {
        let mut c = vec![CellHandle(0); total_locals];
        for &idx in &func.boxed_locals {
            let slot = idx as usize;
            let init = stack.get(base + slot).copied().unwrap_or(Value::UNDEFINED);
            c[slot] = store.alloc_cell(init);
        }
        Some(c.into_boxed_slice())
    };
    frames.push(Frame {
        func_id,
        pc: 0,
        base,
        upvalues,
        cells,
    });
    Ok(())
}

#[inline(never)]
pub fn exec_stack_loop<const COUNT: bool>(
    program: &StackProgram,
    store: &mut Store,
    entry_func: u16,
    args: &[Value],
    budget: &mut usize,
) -> Result<ExecResult, VmError> {
    let mut stack: Vec<Value> = Vec::with_capacity(64);
    stack.extend_from_slice(args);
    let mut frames: Vec<Frame> = Vec::with_capacity(32);
    if let Err(e) = push_frame(
        program,
        store,
        &mut stack,
        &mut frames,
        entry_func,
        args.len(),
        None,
    ) {
        return cold_err(e);
    }
    let mut dispatches = 0u64;
    let consts = &program.constants;
    let funcs = &program.functions;

    loop {
        let frame = frames.last_mut().ok_or(VmError::InvalidBytecode)?;
        let code = &funcs[frame.func_id as usize].code;
        let opcode = read_u8(code, &mut frame.pc)?;
        if COUNT {
            dispatches += 1;
        }
        match opcode {
            op::CONST_I8 => {
                let imm = read_i8(code, &mut frame.pc)?;
                stack.push(Value::from_int32(imm as i32));
            }
            op::CONST_K => {
                let k = read_u16(code, &mut frame.pc)? as usize;
                let v = *consts.get(k).ok_or(VmError::InvalidBytecode)?;
                stack.push(v);
            }
            op::LOAD_LOCAL => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let v = *stack
                    .get(frame.base + idx)
                    .ok_or(VmError::InvalidBytecode)?;
                stack.push(v);
            }
            op::STORE_LOCAL => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let v = pop_val(&mut stack)?;
                let slot = stack
                    .get_mut(frame.base + idx)
                    .ok_or(VmError::InvalidBytecode)?;
                *slot = v;
            }
            op::LOAD_BOXED => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let cell = frame
                    .cells
                    .as_ref()
                    .and_then(|c| c.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                stack.push(store.get_cell(cell)?);
            }
            op::STORE_BOXED => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let v = pop_val(&mut stack)?;
                let cell = frame
                    .cells
                    .as_ref()
                    .and_then(|c| c.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                store.set_cell(cell, v)?;
            }
            op::LOAD_UPVAL => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let cell = frame
                    .upvalues
                    .as_ref()
                    .and_then(|u| u.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                stack.push(store.get_cell(cell)?);
            }
            op::STORE_UPVAL => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let v = pop_val(&mut stack)?;
                let cell = frame
                    .upvalues
                    .as_ref()
                    .and_then(|u| u.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                store.set_cell(cell, v)?;
            }
            op::POP => {
                let _ = pop_val(&mut stack)?;
            }
            op::ADD => binop_step(&mut stack, BinOp::Add)?,
            op::SUB => binop_step(&mut stack, BinOp::Sub)?,
            op::MUL => binop_step(&mut stack, BinOp::Mul)?,
            op::DIV => binop_step(&mut stack, BinOp::Div)?,
            op::REM => binop_step(&mut stack, BinOp::Rem)?,
            op::LT => binop_step(&mut stack, BinOp::Lt)?,
            op::LE => binop_step(&mut stack, BinOp::Le)?,
            op::NEG => {
                let v = pop_val(&mut stack)?;
                stack.push(negu_runtime::ops::neg(v).ok_or(VmError::TypeError)?);
            }
            op::JMP => {
                let target = read_u32(code, &mut frame.pc)? as usize;
                if target <= frame.pc {
                    if *budget == 0 {
                        return cold_err(VmError::BudgetExceeded);
                    }
                    *budget -= 1;
                }
                frame.pc = target;
            }
            op::JMP_FALSE => {
                let target = read_u32(code, &mut frame.pc)? as usize;
                let cond = pop_val(&mut stack)?;
                if !cond.to_bool_primitive().ok_or(VmError::TypeError)? {
                    frame.pc = target;
                }
            }
            op::CALL => {
                let target = read_u16(code, &mut frame.pc)?;
                let argc = read_u8(code, &mut frame.pc)? as usize;
                if *budget == 0 {
                    return cold_err(VmError::BudgetExceeded);
                }
                *budget -= 1;
                push_frame(program, store, &mut stack, &mut frames, target, argc, None)?;
            }
            op::CALL_VALUE => {
                let argc = read_u8(code, &mut frame.pc)? as usize;
                if *budget == 0 {
                    return cold_err(VmError::BudgetExceeded);
                }
                *budget -= 1;
                let callee_pos = stack
                    .len()
                    .checked_sub(argc + 1)
                    .ok_or(VmError::InvalidBytecode)?;
                let callee = stack.remove(callee_pos);
                let handle = callee.as_object().ok_or(VmError::TypeError)?;
                let clo = store.get_closure(handle)?;
                let func_id = clo.func_id;
                let upvals = clo.upvalues.clone();
                push_frame(
                    program,
                    store,
                    &mut stack,
                    &mut frames,
                    func_id,
                    argc,
                    Some(upvals),
                )?;
            }
            op::RET => {
                let ret = pop_val(&mut stack)?;
                let finished = frames.pop().ok_or(VmError::InvalidBytecode)?;
                stack.truncate(finished.base);
                if frames.is_empty() {
                    return Ok(ExecResult {
                        value: ret,
                        dispatches,
                    });
                }
                stack.push(ret);
            }
            op::NEW_OBJ3 => {
                let z = pop_val(&mut stack)?;
                let y = pop_val(&mut stack)?;
                let x = pop_val(&mut stack)?;
                let h = store.alloc_obj3(x, y, z)?;
                stack.push(Value::from_object(h));
            }
            op::GET_FIELD => {
                let slot = read_u8(code, &mut frame.pc)?;
                let obj = pop_val(&mut stack)?.as_object().ok_or(VmError::TypeError)?;
                stack.push(store.get_field(obj, slot)?);
            }
            op::NEW_ARRAY => {
                let h = store.alloc_array()?;
                stack.push(Value::from_object(h));
            }
            op::ARRAY_PUSH => {
                let val = pop_val(&mut stack)?;
                let arr = pop_val(&mut stack)?.as_object().ok_or(VmError::TypeError)?;
                store.array_push(arr, val)?;
            }
            op::ARRAY_LEN => {
                let arr = pop_val(&mut stack)?.as_object().ok_or(VmError::TypeError)?;
                stack.push(Value::from_int32(store.array_len(arr)? as i32));
            }
            op::ARRAY_GET => {
                let idx_v = pop_val(&mut stack)?;
                let arr = pop_val(&mut stack)?.as_object().ok_or(VmError::TypeError)?;
                let idx = idx_v.as_number().ok_or(VmError::TypeError)? as usize;
                stack.push(store.array_get(arr, idx)?);
            }
            op::ARRAY_SORT => {
                let arr_idx = read_u8(code, &mut frame.pc)? as usize;
                let cmp_func = read_u16(code, &mut frame.pc)?;
                let arr = stack
                    .get(frame.base + arr_idx)
                    .copied()
                    .ok_or(VmError::InvalidBytecode)?
                    .as_object()
                    .ok_or(VmError::TypeError)?;
                sort_array_with_cmp(store, arr, |st, a, b| {
                    if *budget == 0 {
                        return Err(VmError::BudgetExceeded);
                    }
                    *budget -= 1;
                    let r = exec_stack_loop::<COUNT>(program, st, cmp_func, &[a, b], budget)?;
                    if COUNT {
                        dispatches += r.dispatches;
                    }
                    Ok(r.value)
                })?;
            }
            op::MAKE_CLOSURE => {
                let target = read_u16(code, &mut frame.pc)?;
                let count = read_u8(code, &mut frame.pc)? as usize;
                let mut captures = Vec::with_capacity(count);
                for _ in 0..count {
                    let local_idx = read_u8(code, &mut frame.pc)? as usize;
                    let cell = frame
                        .cells
                        .as_ref()
                        .and_then(|c| c.get(local_idx).copied())
                        .ok_or(VmError::InvalidHandle)?;
                    captures.push(cell);
                }
                let h = store.alloc_closure(target, captures.into_boxed_slice())?;
                stack.push(Value::from_object(h));
            }
            _ => return cold_err(VmError::InvalidBytecode),
        }
    }
}

pub fn execute<const COUNT: bool>(
    program: &StackProgram,
    mut budget: usize,
) -> Result<ExecResult, VmError> {
    let mut store = Store::new();
    exec_stack_loop::<COUNT>(program, &mut store, program.entry, &[], &mut budget)
}
