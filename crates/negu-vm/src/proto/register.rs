//! Prototipo B — VM de registros (instrucciones de 3 direcciones).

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
    pub const LOAD_I8: u8 = 0x01;
    pub const LOAD_K: u8 = 0x02;
    pub const MOV: u8 = 0x03;
    pub const LOAD_BOXED: u8 = 0x04;
    pub const STORE_BOXED: u8 = 0x05;
    pub const LOAD_UPVAL: u8 = 0x06;
    pub const STORE_UPVAL: u8 = 0x07;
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
    pub frame_size: u8,
    pub boxed_locals: Box<[u8]>,
    pub code: Box<[u8]>,
}

pub struct RegisterProgram {
    pub functions: Box<[CompiledFunc]>,
    pub constants: Box<[Value]>,
    pub entry: u16,
}

impl RegisterProgram {
    pub fn metrics(&self) -> BytecodeMetrics {
        let code_bytes: usize = self.functions.iter().map(|f| f.code.len()).sum();
        let max_frame_slots = self
            .functions
            .iter()
            .map(|f| f.frame_size as usize)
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
    next_temp: u8,
    max_reg: u8,
}

impl<'a> Compiler<'a> {
    fn is_boxed(&self, idx: u8) -> bool {
        self.boxed.contains(&idx)
    }
    fn alloc_temp(&mut self) -> u8 {
        let r = self.next_temp;
        self.next_temp = self
            .next_temp
            .checked_add(1)
            .expect("overflow de registros");
        if self.next_temp > self.max_reg {
            self.max_reg = self.next_temp;
        }
        r
    }
    fn reserve_temps(&mut self, count: u8) -> u8 {
        let base = self.next_temp;
        self.next_temp = self
            .next_temp
            .checked_add(count)
            .expect("overflow de registros");
        if self.next_temp > self.max_reg {
            self.max_reg = self.next_temp;
        }
        base
    }
    fn restore_temp(&mut self, saved: u8) {
        self.next_temp = saved;
    }
    fn emit_u16(&mut self, v: u16) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }
    fn emit_u32(&mut self, v: u32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }
    fn emit_jmp_placeholder(&mut self, opc: u8, cond: Option<u8>) -> usize {
        self.code.push(opc);
        if let Some(r) = cond {
            self.code.push(r);
        }
        let pos = self.code.len();
        self.emit_u32(0);
        pos
    }

    /// Evalúa `expr` y devuelve el registro que contiene su resultado. Si
    /// `dst_hint` está presente y es un local no-boxed, escribe directo ahí.
    fn emit_expr(&mut self, expr: &Expr, dst_hint: Option<u8>) -> u8 {
        if let Expr::Local(idx) = expr
            && !self.is_boxed(*idx)
        {
            if let Some(dst) = dst_hint
                && dst != *idx
            {
                self.code.extend_from_slice(&[op::MOV, dst, *idx]);
                return dst;
            }
            return *idx;
        }
        let dst = dst_hint.unwrap_or_else(|| self.alloc_temp());
        match expr {
            Expr::ConstI32(n) => {
                if let Ok(imm) = i8::try_from(*n) {
                    self.code.extend_from_slice(&[op::LOAD_I8, dst, imm as u8]);
                } else {
                    let k = self.consts.intern(Value::from_int32(*n));
                    self.code.push(op::LOAD_K);
                    self.code.push(dst);
                    self.emit_u16(k);
                }
            }
            Expr::ConstF64(n) => {
                let k = self.consts.intern(Value::from_f64(*n));
                self.code.push(op::LOAD_K);
                self.code.push(dst);
                self.emit_u16(k);
            }
            Expr::Local(idx) => {
                self.code.extend_from_slice(&[op::LOAD_BOXED, dst, *idx]);
            }
            Expr::Upval(idx) => {
                self.code.extend_from_slice(&[op::LOAD_UPVAL, dst, *idx]);
            }
            Expr::Bin(bin_op, a, b) => {
                let saved = self.next_temp;
                let ra = self.emit_expr(a, None);
                let rb = self.emit_expr(b, None);
                let opc = match bin_op {
                    BinOp::Add => op::ADD,
                    BinOp::Sub => op::SUB,
                    BinOp::Mul => op::MUL,
                    BinOp::Div => op::DIV,
                    BinOp::Rem => op::REM,
                    BinOp::Lt => op::LT,
                    BinOp::Le => op::LE,
                };
                self.code.extend_from_slice(&[opc, dst, ra, rb]);
                self.restore_temp(saved);
            }
            Expr::Neg(a) => {
                let saved = self.next_temp;
                let ra = self.emit_expr(a, None);
                self.code.extend_from_slice(&[op::NEG, dst, ra]);
                self.restore_temp(saved);
            }
            Expr::Call { func, args } => {
                let saved = self.next_temp;
                let base = self.reserve_temps(args.len() as u8);
                for (i, arg) in args.iter().enumerate() {
                    let target = base + i as u8;
                    let r = self.emit_expr(arg, Some(target));
                    if r != target {
                        self.code.extend_from_slice(&[op::MOV, target, r]);
                    }
                }
                self.code.push(op::CALL);
                self.code.push(dst);
                self.emit_u16(*func);
                self.code.push(base);
                self.code.push(args.len() as u8);
                self.restore_temp(saved);
            }
            Expr::CallValue { callee, args } => {
                let saved = self.next_temp;
                let rc = self.emit_expr(callee, None);
                let base = self.reserve_temps(args.len() as u8);
                for (i, arg) in args.iter().enumerate() {
                    let target = base + i as u8;
                    let r = self.emit_expr(arg, Some(target));
                    if r != target {
                        self.code.extend_from_slice(&[op::MOV, target, r]);
                    }
                }
                self.code
                    .extend_from_slice(&[op::CALL_VALUE, dst, rc, base, args.len() as u8]);
                self.restore_temp(saved);
            }
            Expr::NewObj3([f0, f1, f2]) => {
                let saved = self.next_temp;
                let r0 = self.emit_expr(f0, None);
                let r1 = self.emit_expr(f1, None);
                let r2 = self.emit_expr(f2, None);
                self.code
                    .extend_from_slice(&[op::NEW_OBJ3, dst, r0, r1, r2]);
                self.restore_temp(saved);
            }
            Expr::GetField { obj, slot } => {
                let saved = self.next_temp;
                let ro = self.emit_expr(obj, None);
                self.code
                    .extend_from_slice(&[op::GET_FIELD, dst, ro, *slot]);
                self.restore_temp(saved);
            }
            Expr::NewArray => {
                self.code.extend_from_slice(&[op::NEW_ARRAY, dst]);
            }
            Expr::ArrayLen(arr) => {
                let saved = self.next_temp;
                let ra = self.emit_expr(arr, None);
                self.code.extend_from_slice(&[op::ARRAY_LEN, dst, ra]);
                self.restore_temp(saved);
            }
            Expr::ArrayGet { arr, idx } => {
                let saved = self.next_temp;
                let ra = self.emit_expr(arr, None);
                let ri = self.emit_expr(idx, None);
                self.code.extend_from_slice(&[op::ARRAY_GET, dst, ra, ri]);
                self.restore_temp(saved);
            }
            Expr::MakeClosure { func, captures } => {
                self.code.push(op::MAKE_CLOSURE);
                self.code.push(dst);
                self.emit_u16(*func);
                self.code.push(captures.len() as u8);
                self.code.extend_from_slice(captures);
            }
        }
        dst
    }

    fn emit_stmt(&mut self, stmt: &Stmt) {
        let saved = self.next_temp;
        match stmt {
            Stmt::SetLocal(idx, expr) => {
                if self.is_boxed(*idx) {
                    let r = self.emit_expr(expr, None);
                    self.code.extend_from_slice(&[op::STORE_BOXED, *idx, r]);
                } else {
                    let r = self.emit_expr(expr, Some(*idx));
                    if r != *idx {
                        self.code.extend_from_slice(&[op::MOV, *idx, r]);
                    }
                }
            }
            Stmt::SetUpval(idx, expr) => {
                let r = self.emit_expr(expr, None);
                self.code.extend_from_slice(&[op::STORE_UPVAL, *idx, r]);
            }
            Stmt::ArrayPush { arr, val } => {
                let rv = self.emit_expr(val, None);
                self.code.extend_from_slice(&[op::ARRAY_PUSH, *arr, rv]);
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
                let rc = self.emit_expr(cond, None);
                let jf = self.emit_jmp_placeholder(op::JMP_FALSE, Some(rc));
                self.restore_temp(saved);
                for s in then_body {
                    self.emit_stmt(s);
                }
                if else_body.is_empty() {
                    let end = self.code.len() as u32;
                    patch_u32(&mut self.code, jf, end);
                } else {
                    let je = self.emit_jmp_placeholder(op::JMP, None);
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
                let rc = self.emit_expr(cond, None);
                let jf = self.emit_jmp_placeholder(op::JMP_FALSE, Some(rc));
                self.restore_temp(saved);
                for s in body {
                    self.emit_stmt(s);
                }
                let back = self.emit_jmp_placeholder(op::JMP, None);
                patch_u32(&mut self.code, back, start);
                let end = self.code.len() as u32;
                patch_u32(&mut self.code, jf, end);
            }
            Stmt::Return(expr) => {
                let r = self.emit_expr(expr, None);
                self.code.extend_from_slice(&[op::RET, r]);
            }
            Stmt::Expr(expr) => {
                let _ = self.emit_expr(expr, None);
            }
        }
        self.restore_temp(saved);
    }
}

pub fn compile(module: &IrModule) -> RegisterProgram {
    let mut consts = ConstPool(Vec::new());
    let functions = module
        .functions
        .iter()
        .map(|f: &IrFunction| {
            let mut c = Compiler {
                consts: &mut consts,
                boxed: &f.boxed_locals,
                code: Vec::new(),
                next_temp: f.local_count,
                max_reg: f.local_count,
            };
            for stmt in &f.body {
                c.emit_stmt(stmt);
            }
            if c.code.last().copied().is_none() || f.body.is_empty() {
                let r = c.alloc_temp();
                c.code.extend_from_slice(&[op::LOAD_I8, r, 0, op::RET, r]);
            }
            CompiledFunc {
                param_count: f.param_count,
                local_count: f.local_count,
                frame_size: c.max_reg.max(1),
                boxed_locals: f.boxed_locals.clone().into_boxed_slice(),
                code: c.code.into_boxed_slice(),
            }
        })
        .collect();
    RegisterProgram {
        functions,
        constants: consts.0.into_boxed_slice(),
        entry: module.entry,
    }
}

struct Frame {
    func_id: u16,
    pc: usize,
    base: usize,
    dst_reg: usize,
    upvalues: Option<Box<[CellHandle]>>,
    cells: Option<Box<[CellHandle]>>,
}

#[allow(clippy::too_many_arguments)]
fn push_frame(
    program: &RegisterProgram,
    store: &mut Store,
    regs: &mut Vec<Value>,
    frames: &mut Vec<Frame>,
    func_id: u16,
    args: &[Value],
    dst_reg: usize,
    upvalues: Option<Box<[CellHandle]>>,
) -> Result<(), VmError> {
    if frames.len() >= MAX_CALL_DEPTH {
        return Err(VmError::StackOverflow);
    }
    let func = program
        .functions
        .get(func_id as usize)
        .ok_or(VmError::InvalidBytecode)?;
    if args.len() != func.param_count as usize {
        return Err(VmError::InvalidBytecode);
    }
    let base = regs.len();
    let frame_size = func.frame_size as usize;
    regs.resize(base + frame_size, Value::UNDEFINED);
    regs[base..base + args.len()].copy_from_slice(args);
    let cells = if func.boxed_locals.is_empty() {
        None
    } else {
        let mut c = vec![CellHandle(0); func.local_count as usize];
        for &idx in &func.boxed_locals {
            let slot = idx as usize;
            c[slot] = store.alloc_cell(regs[base + slot]);
        }
        Some(c.into_boxed_slice())
    };
    frames.push(Frame {
        func_id,
        pc: 0,
        base,
        dst_reg,
        upvalues,
        cells,
    });
    Ok(())
}

#[inline(never)]
pub fn exec_register_loop<const COUNT: bool>(
    program: &RegisterProgram,
    store: &mut Store,
    entry_func: u16,
    args: &[Value],
    budget: &mut usize,
) -> Result<ExecResult, VmError> {
    let mut regs: Vec<Value> = Vec::with_capacity(128);
    let mut frames: Vec<Frame> = Vec::with_capacity(32);
    if let Err(e) = push_frame(
        program,
        store,
        &mut regs,
        &mut frames,
        entry_func,
        args,
        0,
        None,
    ) {
        return cold_err(e);
    }
    let mut dispatches = 0u64;
    let consts = &program.constants;
    let funcs = &program.functions;
    let mut arg_buf: [Value; 16] = [Value::UNDEFINED; 16];

    loop {
        let frame = frames.last_mut().ok_or(VmError::InvalidBytecode)?;
        let code = &funcs[frame.func_id as usize].code;
        let opcode = read_u8(code, &mut frame.pc)?;
        let base = frame.base;
        if COUNT {
            dispatches += 1;
        }
        match opcode {
            op::LOAD_I8 => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let imm = read_i8(code, &mut frame.pc)?;
                regs[base + dst] = Value::from_int32(imm as i32);
            }
            op::LOAD_K => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let k = read_u16(code, &mut frame.pc)? as usize;
                regs[base + dst] = *consts.get(k).ok_or(VmError::InvalidBytecode)?;
            }
            op::MOV => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let src = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = regs[base + src];
            }
            op::LOAD_BOXED => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let cell = frame
                    .cells
                    .as_ref()
                    .and_then(|c| c.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                regs[base + dst] = store.get_cell(cell)?;
            }
            op::STORE_BOXED => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let src = read_u8(code, &mut frame.pc)? as usize;
                let cell = frame
                    .cells
                    .as_ref()
                    .and_then(|c| c.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                store.set_cell(cell, regs[base + src])?;
            }
            op::LOAD_UPVAL => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let cell = frame
                    .upvalues
                    .as_ref()
                    .and_then(|u| u.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                regs[base + dst] = store.get_cell(cell)?;
            }
            op::STORE_UPVAL => {
                let idx = read_u8(code, &mut frame.pc)? as usize;
                let src = read_u8(code, &mut frame.pc)? as usize;
                let cell = frame
                    .upvalues
                    .as_ref()
                    .and_then(|u| u.get(idx).copied())
                    .ok_or(VmError::InvalidHandle)?;
                store.set_cell(cell, regs[base + src])?;
            }
            op::ADD => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                let b = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = exec_binop(BinOp::Add, regs[base + a], regs[base + b])?;
            }
            op::SUB => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                let b = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = exec_binop(BinOp::Sub, regs[base + a], regs[base + b])?;
            }
            op::MUL => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                let b = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = exec_binop(BinOp::Mul, regs[base + a], regs[base + b])?;
            }
            op::DIV => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                let b = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = exec_binop(BinOp::Div, regs[base + a], regs[base + b])?;
            }
            op::REM => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                let b = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = exec_binop(BinOp::Rem, regs[base + a], regs[base + b])?;
            }
            op::LT => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                let b = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = exec_binop(BinOp::Lt, regs[base + a], regs[base + b])?;
            }
            op::LE => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                let b = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = exec_binop(BinOp::Le, regs[base + a], regs[base + b])?;
            }
            op::NEG => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let a = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] =
                    negu_runtime::ops::neg(regs[base + a]).ok_or(VmError::TypeError)?;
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
                let cond_r = read_u8(code, &mut frame.pc)? as usize;
                let target = read_u32(code, &mut frame.pc)? as usize;
                if !regs[base + cond_r]
                    .to_bool_primitive()
                    .ok_or(VmError::TypeError)?
                {
                    frame.pc = target;
                }
            }
            op::CALL => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let target = read_u16(code, &mut frame.pc)?;
                let arg_base = read_u8(code, &mut frame.pc)? as usize;
                let argc = read_u8(code, &mut frame.pc)? as usize;
                if *budget == 0 {
                    return cold_err(VmError::BudgetExceeded);
                }
                *budget -= 1;
                if argc > arg_buf.len() {
                    return cold_err(VmError::InvalidBytecode);
                }
                arg_buf[..argc].copy_from_slice(&regs[base + arg_base..base + arg_base + argc]);
                push_frame(
                    program,
                    store,
                    &mut regs,
                    &mut frames,
                    target,
                    &arg_buf[..argc],
                    base + dst,
                    None,
                )?;
            }
            op::CALL_VALUE => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let rc = read_u8(code, &mut frame.pc)? as usize;
                let arg_base = read_u8(code, &mut frame.pc)? as usize;
                let argc = read_u8(code, &mut frame.pc)? as usize;
                if *budget == 0 {
                    return cold_err(VmError::BudgetExceeded);
                }
                *budget -= 1;
                if argc > arg_buf.len() {
                    return cold_err(VmError::InvalidBytecode);
                }
                let handle = regs[base + rc].as_object().ok_or(VmError::TypeError)?;
                let clo = store.get_closure(handle)?;
                let func_id = clo.func_id;
                let upvals = clo.upvalues.clone();
                arg_buf[..argc].copy_from_slice(&regs[base + arg_base..base + arg_base + argc]);
                push_frame(
                    program,
                    store,
                    &mut regs,
                    &mut frames,
                    func_id,
                    &arg_buf[..argc],
                    base + dst,
                    Some(upvals),
                )?;
            }
            op::RET => {
                let src = read_u8(code, &mut frame.pc)? as usize;
                let ret = regs[base + src];
                let finished = frames.pop().ok_or(VmError::InvalidBytecode)?;
                regs.truncate(finished.base);
                if frames.is_empty() {
                    return Ok(ExecResult {
                        value: ret,
                        dispatches,
                    });
                }
                regs[finished.dst_reg] = ret;
            }
            op::NEW_OBJ3 => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let r0 = read_u8(code, &mut frame.pc)? as usize;
                let r1 = read_u8(code, &mut frame.pc)? as usize;
                let r2 = read_u8(code, &mut frame.pc)? as usize;
                let h = store.alloc_obj3(regs[base + r0], regs[base + r1], regs[base + r2])?;
                regs[base + dst] = Value::from_object(h);
            }
            op::GET_FIELD => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let ro = read_u8(code, &mut frame.pc)? as usize;
                let slot = read_u8(code, &mut frame.pc)?;
                let obj = regs[base + ro].as_object().ok_or(VmError::TypeError)?;
                regs[base + dst] = store.get_field(obj, slot)?;
            }
            op::NEW_ARRAY => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                regs[base + dst] = Value::from_object(store.alloc_array()?);
            }
            op::ARRAY_PUSH => {
                let ra = read_u8(code, &mut frame.pc)? as usize;
                let rv = read_u8(code, &mut frame.pc)? as usize;
                let arr = regs[base + ra].as_object().ok_or(VmError::TypeError)?;
                store.array_push(arr, regs[base + rv])?;
            }
            op::ARRAY_LEN => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let ra = read_u8(code, &mut frame.pc)? as usize;
                let arr = regs[base + ra].as_object().ok_or(VmError::TypeError)?;
                regs[base + dst] = Value::from_int32(store.array_len(arr)? as i32);
            }
            op::ARRAY_GET => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
                let ra = read_u8(code, &mut frame.pc)? as usize;
                let ri = read_u8(code, &mut frame.pc)? as usize;
                let arr = regs[base + ra].as_object().ok_or(VmError::TypeError)?;
                let idx = regs[base + ri].as_number().ok_or(VmError::TypeError)? as usize;
                regs[base + dst] = store.array_get(arr, idx)?;
            }
            op::ARRAY_SORT => {
                let ra = read_u8(code, &mut frame.pc)? as usize;
                let cmp_func = read_u16(code, &mut frame.pc)?;
                let arr = regs[base + ra].as_object().ok_or(VmError::TypeError)?;
                sort_array_with_cmp(store, arr, |st, a, b| {
                    if *budget == 0 {
                        return Err(VmError::BudgetExceeded);
                    }
                    *budget -= 1;
                    let r = exec_register_loop::<COUNT>(program, st, cmp_func, &[a, b], budget)?;
                    if COUNT {
                        dispatches += r.dispatches;
                    }
                    Ok(r.value)
                })?;
            }
            op::MAKE_CLOSURE => {
                let dst = read_u8(code, &mut frame.pc)? as usize;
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
                regs[base + dst] = Value::from_object(h);
            }
            _ => return cold_err(VmError::InvalidBytecode),
        }
    }
}

pub fn execute<const COUNT: bool>(
    program: &RegisterProgram,
    mut budget: usize,
) -> Result<ExecResult, VmError> {
    let mut store = Store::new();
    exec_register_loop::<COUNT>(program, &mut store, program.entry, &[], &mut budget)
}
