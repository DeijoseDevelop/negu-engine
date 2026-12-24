//! Máquina virtual de acumulador (ISA virtual definitiva, ADR-0007) sobre
//! `Compact64` (ADR-0005), `negu-gc` (ADR-0009) y `negu-builtins` (ADR-0010).
//! Núcleo `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.
#![no_std]

extern crate alloc;

use alloc::vec;
use negu_builtins::{Intrinsics, bootstrap};
use negu_bytecode::{Program, op};
use negu_gc::{GcError, Heap, HeapConfig, HeapStats, RootStack, TraceRoots, Tracer};
use negu_runtime::{AtomId, AtomTable, Value, ops};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmError {
    BudgetExceeded,
    TypeError,
    InvalidBytecode,
    OutOfMemory,
}

impl From<GcError> for VmError {
    fn from(err: GcError) -> Self {
        match err {
            GcError::OutOfMemory | GcError::HandleTableExhausted => Self::OutOfMemory,
            GcError::InvalidHandle => Self::TypeError,
        }
    }
}

/// Estado mutable de una instancia de VM (aislado por instancia, §19).
pub struct VmContext {
    pub heap: Heap,
    pub atoms: AtomTable,
    pub intrinsics: Intrinsics,
    pub roots: RootStack,
}

impl VmContext {
    pub fn new(config: HeapConfig) -> Result<Self, VmError> {
        let mut heap = Heap::new(config);
        let mut atoms = AtomTable::with_builtins();
        let intrinsics = bootstrap(&mut heap, &mut atoms)?;
        Ok(Self {
            heap,
            atoms,
            intrinsics,
            roots: RootStack::new(),
        })
    }

    pub fn heap_stats(&self) -> HeapStats {
        self.heap.stats()
    }
}

struct FrameRoots<'a> {
    intrinsics: &'a Intrinsics,
    extra: &'a RootStack,
    regs: &'a [Value],
    acc: Value,
}

impl<'a> TraceRoots for FrameRoots<'a> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.intrinsics.trace(tracer);
        self.extra.trace(tracer);
        tracer.mark_value(self.acc);
        for &v in self.regs {
            tracer.mark_value(v);
        }
    }
}

#[inline]
fn read_u8(code: &[u8], pc: &mut usize) -> Result<u8, VmError> {
    let b = *code.get(*pc).ok_or(VmError::InvalidBytecode)?;
    *pc += 1;
    Ok(b)
}

#[inline]
fn read_u16(code: &[u8], pc: &mut usize) -> Result<u16, VmError> {
    let bytes = code.get(*pc..*pc + 2).ok_or(VmError::InvalidBytecode)?;
    *pc += 2;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

#[inline]
fn read_u32(code: &[u8], pc: &mut usize) -> Result<u32, VmError> {
    let bytes = code.get(*pc..*pc + 4).ok_or(VmError::InvalidBytecode)?;
    *pc += 4;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Ejecuta un programa de bytecode de acumulador puro (sin asignaciones en heap).
pub fn execute(program: &Program, mut budget: usize) -> Result<Value, VmError> {
    let code = &program.code;
    let constants = &program.constants;
    let mut regs = vec![Value::UNDEFINED; program.frame_size as usize];
    let mut acc = Value::UNDEFINED;
    let mut pc = 0usize;

    loop {
        if budget == 0 {
            return Err(VmError::BudgetExceeded);
        }
        budget -= 1;

        match read_u8(code, &mut pc)? {
            op::LDI8 => {
                let imm = read_u8(code, &mut pc)? as i8;
                acc = Value::from_int32(imm as i32);
            }
            op::LDK => {
                let k = read_u16(code, &mut pc)? as usize;
                let bits = *constants.get(k).ok_or(VmError::InvalidBytecode)?;
                acc = Value::from_f64(f64::from_bits(bits));
            }
            op::LDA => {
                let r = read_u8(code, &mut pc)? as usize;
                acc = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
            }
            op::STA => {
                let r = read_u8(code, &mut pc)? as usize;
                *regs.get_mut(r).ok_or(VmError::InvalidBytecode)? = acc;
            }
            op::ADD => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::add(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::SUB => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::sub(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::MUL => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::mul(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::DIV => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::div(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::REM => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::rem(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::LT => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = Value::from_bool(ops::lt(lhs, acc).ok_or(VmError::TypeError)?);
            }
            op::LE => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = Value::from_bool(ops::le(lhs, acc).ok_or(VmError::TypeError)?);
            }
            op::NEG => {
                acc = ops::neg(acc).ok_or(VmError::TypeError)?;
            }
            op::STRICT_EQ => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = Value::from_bool(lhs.strict_eq(acc));
            }
            op::JMP => {
                let target = read_u32(code, &mut pc)? as usize;
                if target > code.len() {
                    return Err(VmError::InvalidBytecode);
                }
                pc = target;
            }
            op::JMP_FALSE => {
                let target = read_u32(code, &mut pc)? as usize;
                if target > code.len() {
                    return Err(VmError::InvalidBytecode);
                }
                if !acc.to_bool_primitive().ok_or(VmError::TypeError)? {
                    pc = target;
                }
            }
            op::RET => return Ok(acc),
            _ => return Err(VmError::InvalidBytecode),
        }
    }
}

/// Ejecuta un programa de bytecode de acumulador sobre un `VmContext` con
/// heap, GC preciso (trazando `regs`, `acc`, `intrinsics` y `roots`), shapes
/// y arrays.
pub fn execute_with_context(
    ctx: &mut VmContext,
    program: &Program,
    mut budget: usize,
) -> Result<Value, VmError> {
    let code = &program.code;
    let constants = &program.constants;
    let mut regs = vec![Value::UNDEFINED; program.frame_size as usize];
    let mut acc = Value::UNDEFINED;
    let mut pc = 0usize;

    loop {
        if budget == 0 {
            return Err(VmError::BudgetExceeded);
        }
        budget -= 1;

        match read_u8(code, &mut pc)? {
            op::LDI8 => {
                let imm = read_u8(code, &mut pc)? as i8;
                acc = Value::from_int32(imm as i32);
            }
            op::LDK => {
                let k = read_u16(code, &mut pc)? as usize;
                let bits = *constants.get(k).ok_or(VmError::InvalidBytecode)?;
                acc = Value::from_f64(f64::from_bits(bits));
            }
            op::LDA => {
                let r = read_u8(code, &mut pc)? as usize;
                acc = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
            }
            op::STA => {
                let r = read_u8(code, &mut pc)? as usize;
                *regs.get_mut(r).ok_or(VmError::InvalidBytecode)? = acc;
            }
            op::ADD => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::add(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::SUB => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::sub(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::MUL => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::mul(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::DIV => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::div(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::REM => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = ops::rem(lhs, acc).ok_or(VmError::TypeError)?;
            }
            op::LT => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = Value::from_bool(ops::lt(lhs, acc).ok_or(VmError::TypeError)?);
            }
            op::LE => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                acc = Value::from_bool(ops::le(lhs, acc).ok_or(VmError::TypeError)?);
            }
            op::NEG => {
                acc = ops::neg(acc).ok_or(VmError::TypeError)?;
            }
            op::STRICT_EQ => {
                let r = read_u8(code, &mut pc)? as usize;
                let lhs = *regs.get(r).ok_or(VmError::InvalidBytecode)?;
                if let (Some(a), Some(b)) = (lhs.as_string(), acc.as_string()) {
                    let eq = ctx.heap.get_string(a)? == ctx.heap.get_string(b)?;
                    acc = Value::from_bool(eq);
                } else {
                    acc = Value::from_bool(lhs.strict_eq(acc));
                }
            }
            op::JMP => {
                let target = read_u32(code, &mut pc)? as usize;
                if target > code.len() {
                    return Err(VmError::InvalidBytecode);
                }
                pc = target;
            }
            op::JMP_FALSE => {
                let target = read_u32(code, &mut pc)? as usize;
                if target > code.len() {
                    return Err(VmError::InvalidBytecode);
                }
                let truthy = if let Some(sh) = acc.as_string() {
                    !ctx.heap.get_string(sh)?.is_empty()
                } else {
                    acc.to_bool_primitive().ok_or(VmError::TypeError)?
                };
                if !truthy {
                    pc = target;
                }
            }
            op::NEW_OBJ => {
                let frame_roots = FrameRoots {
                    intrinsics: &ctx.intrinsics,
                    extra: &ctx.roots,
                    regs: &regs,
                    acc,
                };
                let h = ctx
                    .heap
                    .alloc_ordinary(Some(ctx.intrinsics.object_proto), &frame_roots)?;
                acc = Value::from_object(h);
            }
            op::NEW_ARRAY => {
                let frame_roots = FrameRoots {
                    intrinsics: &ctx.intrinsics,
                    extra: &ctx.roots,
                    regs: &regs,
                    acc,
                };
                let h = ctx
                    .heap
                    .alloc_array(Some(ctx.intrinsics.array_proto), &frame_roots)?;
                acc = Value::from_object(h);
            }
            op::GET_PROP => {
                let atom = AtomId(read_u16(code, &mut pc)? as u32);
                let obj = acc.as_object().ok_or(VmError::TypeError)?;
                acc = ctx.heap.get_property(obj, atom)?;
            }
            op::SET_PROP => {
                let r_obj = read_u8(code, &mut pc)? as usize;
                let atom = AtomId(read_u16(code, &mut pc)? as u32);
                let obj = regs
                    .get(r_obj)
                    .ok_or(VmError::InvalidBytecode)?
                    .as_object()
                    .ok_or(VmError::TypeError)?;
                let frame_roots = FrameRoots {
                    intrinsics: &ctx.intrinsics,
                    extra: &ctx.roots,
                    regs: &regs,
                    acc,
                };
                ctx.heap.set_property(obj, atom, acc, &frame_roots)?;
            }
            op::GET_ELEM => {
                let r_arr = read_u8(code, &mut pc)? as usize;
                let arr = regs
                    .get(r_arr)
                    .ok_or(VmError::InvalidBytecode)?
                    .as_object()
                    .ok_or(VmError::TypeError)?;
                let idx = acc.as_number().ok_or(VmError::TypeError)? as usize;
                acc = ctx.heap.array_get(arr, idx)?;
            }
            op::SET_ELEM => {
                let r_arr = read_u8(code, &mut pc)? as usize;
                let r_idx = read_u8(code, &mut pc)? as usize;
                let arr = regs
                    .get(r_arr)
                    .ok_or(VmError::InvalidBytecode)?
                    .as_object()
                    .ok_or(VmError::TypeError)?;
                let idx = regs
                    .get(r_idx)
                    .ok_or(VmError::InvalidBytecode)?
                    .as_number()
                    .ok_or(VmError::TypeError)? as usize;
                let frame_roots = FrameRoots {
                    intrinsics: &ctx.intrinsics,
                    extra: &ctx.roots,
                    regs: &regs,
                    acc,
                };
                ctx.heap.array_set(arr, idx, acc, &frame_roots)?;
            }
            op::RET => return Ok(acc),
            _ => return Err(VmError::InvalidBytecode),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;

    #[test]
    fn enforces_exact_instruction_budget() {
        let single = Program {
            code: Box::new([op::LDI8, 7, op::RET]),
            constants: Box::new([]),
            frame_size: 0,
        };
        assert_eq!(execute(&single, 1).err(), Some(VmError::BudgetExceeded));
        assert_eq!(execute(&single, 2).ok().and_then(Value::as_int32), Some(7));

        let sum = Program {
            code: Box::new([
                op::LDI8,
                1,
                op::STA,
                0,
                op::LDI8,
                2,
                op::ADD,
                0,
                op::STA,
                0,
                op::LDI8,
                3,
                op::ADD,
                0,
                op::RET,
            ]),
            constants: Box::new([]),
            frame_size: 1,
        };
        assert_eq!(execute(&sum, 7).err(), Some(VmError::BudgetExceeded));
        assert_eq!(execute(&sum, 8).ok().and_then(Value::as_int32), Some(6));
    }

    #[test]
    fn preserves_left_to_right_ieee754_addition_and_overflow() {
        let precision = Program {
            code: Box::new([
                op::LDK,
                0,
                0,
                op::STA,
                0,
                op::LDI8,
                1,
                op::ADD,
                0,
                op::STA,
                0,
                op::LDI8,
                1,
                op::ADD,
                0,
                op::RET,
            ]),
            constants: Box::new([9_007_199_254_740_992.0f64.to_bits()]),
            frame_size: 1,
        };
        assert_eq!(
            execute(&precision, 16).ok().and_then(Value::as_number),
            Some(9_007_199_254_740_992.0)
        );

        let overflow = Program {
            code: Box::new([
                op::LDK,
                0,
                0,
                op::STA,
                0,
                op::LDK,
                0,
                0,
                op::ADD,
                0,
                op::RET,
            ]),
            constants: Box::new([f64::MAX.to_bits()]),
            frame_size: 1,
        };
        let n = execute(&overflow, 8)
            .ok()
            .and_then(Value::as_number)
            .unwrap();
        assert!(n.is_infinite() && n.is_sign_positive());
    }

    #[test]
    fn executes_loop_with_backward_jump_and_rejects_bad_bytecode() {
        let valid_loop = Program {
            code: Box::new([
                op::LDI8,
                0,
                op::STA,
                0, // 0..4
                op::LDI8,
                5,
                op::STA,
                1, // 4..8
                op::LDA,
                0,
                op::STA,
                2, // 8..12
                op::LDA,
                1,
                op::LT,
                2, // 12..16
                op::JMP_FALSE,
                36,
                0,
                0,
                0, // 16..21 -> 36
                op::LDA,
                0,
                op::STA,
                2, // 21..25
                op::LDI8,
                1,
                op::ADD,
                2, // 25..29
                op::STA,
                0, // 29..31
                op::JMP,
                8,
                0,
                0,
                0, // 31..36 -> 8
                op::LDA,
                0,
                op::RET, // 36..39
            ]),
            constants: Box::new([]),
            frame_size: 3,
        };
        assert_eq!(
            execute(&valid_loop, 200).ok().and_then(Value::as_int32),
            Some(5)
        );
        assert_eq!(
            execute(&valid_loop, 20).err(),
            Some(VmError::BudgetExceeded)
        );

        let bad_jmp = Program {
            code: Box::new([op::JMP, 99, 0, 0, 0]),
            constants: Box::new([]),
            frame_size: 0,
        };
        assert_eq!(execute(&bad_jmp, 5).err(), Some(VmError::InvalidBytecode));

        let bad_reg = Program {
            code: Box::new([op::LDA, 3, op::RET]),
            constants: Box::new([]),
            frame_size: 1,
        };
        assert_eq!(execute(&bad_reg, 5).err(), Some(VmError::InvalidBytecode));
    }
}
