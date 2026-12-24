//! Máquina virtual de acumulador (ISA virtual definitiva, ADR-0007) sobre
//! `Compact64` (ADR-0005). Núcleo `#![no_std]` + `alloc`, cero `unsafe`.
#![no_std]

extern crate alloc;

use alloc::vec;
use negu_bytecode::{Program, op};
use negu_runtime::{Value, ops};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmError {
    BudgetExceeded,
    TypeError,
    InvalidBytecode,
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

/// Ejecuta un programa de bytecode de acumulador respetando el presupuesto de
/// instrucciones despachadas.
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
        // i = 0; while (i < 5) { i = i + 1; } return i;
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
