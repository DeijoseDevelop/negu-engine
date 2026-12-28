//! Backend comparativo opcional Cranelift en proceso para la evaluación `M2`
//! (`ADR-0081`). Desactivado por defecto; cero `unsafe`.

#![allow(deprecated)]

use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{AbiParam, Function, InstBuilder, MemFlagsData, Signature, types};
use cranelift_codegen::isa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use negu_bytecode::op;
use negu_jit_mir::{JitMirFunction, JitOperands};
use target_lexicon::Triple;

use crate::abi::{
    CompiledBuffer, EXIT_DEOPT, EXIT_INTERRUPT, EXIT_RETURN, JitBackendKind, OFF_ACC, OFF_BUDGET,
    OFF_EXIT_PC, OFF_EXIT_REASON, OFF_INTERRUPT_PTR, OFF_REGS, PcMapEntry, SafepointDesc, TAG_BASE,
    TAG_INT32, VAL_FALSE, VAL_NULL, VAL_TRUE, VAL_UNDEFINED, VAL_UNINIT,
};
use crate::config::JitError;

fn emit_is_i32(
    b: &mut FunctionBuilder<'_>,
    v: cranelift_codegen::ir::Value,
) -> cranelift_codegen::ir::Value {
    let tag = b.ins().iconst(types::I64, TAG_INT32 as i64);
    let x = b.ins().bxor(v, tag);
    let hi = b.ins().ushr_imm(x, 32);
    b.ins().icmp_imm(IntCC::Equal, hi, 0)
}

fn emit_box_i32(
    b: &mut FunctionBuilder<'_>,
    v32: cranelift_codegen::ir::Value,
) -> cranelift_codegen::ir::Value {
    let ext = b.ins().uextend(types::I64, v32);
    let tag = b.ins().iconst(types::I64, TAG_INT32 as i64);
    b.ins().bor(ext, tag)
}

#[allow(clippy::too_many_arguments)]
fn emit_exit_deopt(
    b: &mut FunctionBuilder<'_>,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    bc_pc: u32,
    charged: u32,
) {
    let flags = MemFlagsData::new();
    let acc = b.use_var(acc_v);
    let bud = b.use_var(bud_v);
    let bud_after = if charged == 0 {
        bud
    } else {
        b.ins().iadd_imm(bud, -(charged as i64))
    };
    b.ins().store(flags, acc, state, OFF_ACC as i32);
    b.ins().store(flags, bud_after, state, OFF_BUDGET as i32);
    let r = b.ins().iconst(types::I32, EXIT_DEOPT as i64);
    let p = b.ins().iconst(types::I32, bc_pc as i64);
    b.ins().store(flags, r, state, OFF_EXIT_REASON as i32);
    b.ins().store(flags, p, state, OFF_EXIT_PC as i32);
    b.ins().return_(&[r]);
}

#[allow(clippy::too_many_arguments)]
fn emit_deopt_if_false(
    b: &mut FunctionBuilder<'_>,
    cond: cranelift_codegen::ir::Value,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    bc_pc: u32,
    charged: u32,
) {
    let ok_blk = b.create_block();
    let fail_blk = b.create_block();
    b.ins().brif(cond, ok_blk, &[], fail_blk, &[]);
    b.switch_to_block(fail_blk);
    emit_exit_deopt(b, state, acc_v, bud_v, bc_pc, charged);
    b.seal_block(fail_blk);
    b.switch_to_block(ok_blk);
    b.seal_block(ok_blk);
}

#[allow(clippy::too_many_arguments)]
fn emit_deopt_if_true(
    b: &mut FunctionBuilder<'_>,
    cond: cranelift_codegen::ir::Value,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    bc_pc: u32,
    charged: u32,
) {
    let fail_blk = b.create_block();
    let ok_blk = b.create_block();
    b.ins().brif(cond, fail_blk, &[], ok_blk, &[]);
    b.switch_to_block(fail_blk);
    emit_exit_deopt(b, state, acc_v, bud_v, bc_pc, charged);
    b.seal_block(fail_blk);
    b.switch_to_block(ok_blk);
    b.seal_block(ok_blk);
}

fn emit_eval_truthy(
    b: &mut FunctionBuilder<'_>,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    bc_pc: u32,
    charged: u32,
) -> cranelift_codegen::ir::Value {
    let acc = b.use_var(acc_v);
    let is_f = b.ins().icmp_imm(IntCC::Equal, acc, VAL_FALSE as i64);
    let is_u = b.ins().icmp_imm(IntCC::Equal, acc, VAL_UNDEFINED as i64);
    let is_n = b.ins().icmp_imm(IntCC::Equal, acc, VAL_NULL as i64);
    let f1 = b.ins().bor(is_f, is_u);
    let is_falsy_imm = b.ins().bor(f1, is_n);
    let is_true_imm = b.ins().icmp_imm(IntCC::Equal, acc, VAL_TRUE as i64);

    let blk_falsy = b.create_block();
    let blk_chk_true = b.create_block();
    let blk_truthy = b.create_block();
    let blk_chk_i32 = b.create_block();
    let blk_done = b.create_block();
    b.append_block_param(blk_done, types::I8);

    b.ins()
        .brif(is_falsy_imm, blk_falsy, &[], blk_chk_true, &[]);

    b.switch_to_block(blk_falsy);
    let z = b.ins().iconst(types::I8, 0);
    b.ins().jump(blk_done, &[z.into()]);
    b.seal_block(blk_falsy);

    b.switch_to_block(blk_chk_true);
    b.ins().brif(is_true_imm, blk_truthy, &[], blk_chk_i32, &[]);
    b.seal_block(blk_chk_true);

    b.switch_to_block(blk_truthy);
    let o = b.ins().iconst(types::I8, 1);
    b.ins().jump(blk_done, &[o.into()]);
    b.seal_block(blk_truthy);

    b.switch_to_block(blk_chk_i32);
    let ok = emit_is_i32(b, acc);
    emit_deopt_if_false(b, ok, state, acc_v, bud_v, bc_pc, charged);
    let v32 = b.ins().ireduce(types::I32, acc);
    let nz = b.ins().icmp_imm(IntCC::NotEqual, v32, 0);
    b.ins().jump(blk_done, &[nz.into()]);
    b.seal_block(blk_chk_i32);

    b.switch_to_block(blk_done);
    let out = b.block_params(blk_done)[0];
    b.seal_block(blk_done);
    out
}

fn emit_interrupt_check(
    b: &mut FunctionBuilder<'_>,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    target_pc: u32,
) {
    let flags = MemFlagsData::new();
    let iptr = b
        .ins()
        .load(types::I64, flags, state, OFF_INTERRUPT_PTR as i32);
    let nonzero = b.ins().icmp_imm(IntCC::NotEqual, iptr, 0);
    let chk_blk = b.create_block();
    let int_blk = b.create_block();
    let cont_blk = b.create_block();
    b.ins().brif(nonzero, chk_blk, &[], cont_blk, &[]);
    b.seal_block(chk_blk);

    b.switch_to_block(chk_blk);
    let flag = b.ins().load(types::I8, flags, iptr, 0);
    let is_set = b.ins().icmp_imm(IntCC::NotEqual, flag, 0);
    b.ins().brif(is_set, int_blk, &[], cont_blk, &[]);

    b.switch_to_block(int_blk);
    let acc = b.use_var(acc_v);
    let bud = b.use_var(bud_v);
    b.ins().store(flags, acc, state, OFF_ACC as i32);
    b.ins().store(flags, bud, state, OFF_BUDGET as i32);
    let r = b.ins().iconst(types::I32, EXIT_INTERRUPT as i64);
    let p = b.ins().iconst(types::I32, target_pc as i64);
    b.ins().store(flags, r, state, OFF_EXIT_REASON as i32);
    b.ins().store(flags, p, state, OFF_EXIT_PC as i32);
    b.ins().return_(&[r]);
    b.seal_block(int_blk);

    b.switch_to_block(cont_blk);
    b.seal_block(cont_blk);
}

#[allow(clippy::too_many_arguments)]
fn emit_mul_checked(
    b: &mut FunctionBuilder<'_>,
    lhs32: cranelift_codegen::ir::Value,
    rhs32: cranelift_codegen::ir::Value,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    bc_pc: u32,
    charged: u32,
) {
    let (prod, ovf) = b.ins().smul_overflow(lhs32, rhs32);
    emit_deopt_if_true(b, ovf, state, acc_v, bud_v, bc_pc, charged);
    let is_zero = b.ins().icmp_imm(IntCC::Equal, prod, 0);
    let either = b.ins().bor(lhs32, rhs32);
    let any_neg = b.ins().icmp_imm(IntCC::SignedLessThan, either, 0);
    let neg_zero = b.ins().band(is_zero, any_neg);
    emit_deopt_if_true(b, neg_zero, state, acc_v, bud_v, bc_pc, charged);
    let boxed = emit_box_i32(b, prod);
    b.def_var(acc_v, boxed);
}

#[allow(clippy::too_many_arguments)]
fn emit_rem_checked(
    b: &mut FunctionBuilder<'_>,
    lhs32: cranelift_codegen::ir::Value,
    rhs32: cranelift_codegen::ir::Value,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    bc_pc: u32,
    charged: u32,
) {
    let rhs_zero = b.ins().icmp_imm(IntCC::Equal, rhs32, 0);
    let lhs_min = b.ins().icmp_imm(IntCC::Equal, lhs32, i32::MIN as i64);
    let rhs_m1 = b.ins().icmp_imm(IntCC::Equal, rhs32, -1);
    let trap_ovf = b.ins().band(lhs_min, rhs_m1);
    let bad = b.ins().bor(rhs_zero, trap_ovf);
    emit_deopt_if_true(b, bad, state, acc_v, bud_v, bc_pc, charged);

    let rem = b.ins().srem(lhs32, rhs32);
    let rem_zero = b.ins().icmp_imm(IntCC::Equal, rem, 0);
    let lhs_neg = b.ins().icmp_imm(IntCC::SignedLessThan, lhs32, 0);
    let neg_zero = b.ins().band(rem_zero, lhs_neg);
    emit_deopt_if_true(b, neg_zero, state, acc_v, bud_v, bc_pc, charged);
    let boxed = emit_box_i32(b, rem);
    b.def_var(acc_v, boxed);
}

#[allow(clippy::too_many_arguments)]
fn emit_div_checked(
    b: &mut FunctionBuilder<'_>,
    lhs32: cranelift_codegen::ir::Value,
    rhs32: cranelift_codegen::ir::Value,
    state: cranelift_codegen::ir::Value,
    acc_v: Variable,
    bud_v: Variable,
    bc_pc: u32,
    charged: u32,
) {
    let rhs_zero = b.ins().icmp_imm(IntCC::Equal, rhs32, 0);
    let lhs_min = b.ins().icmp_imm(IntCC::Equal, lhs32, i32::MIN as i64);
    let rhs_m1 = b.ins().icmp_imm(IntCC::Equal, rhs32, -1);
    let trap_ovf = b.ins().band(lhs_min, rhs_m1);
    let lhs_zero = b.ins().icmp_imm(IntCC::Equal, lhs32, 0);
    let rhs_neg = b.ins().icmp_imm(IntCC::SignedLessThan, rhs32, 0);
    let neg_zero = b.ins().band(lhs_zero, rhs_neg);
    let b1 = b.ins().bor(rhs_zero, trap_ovf);
    let bad = b.ins().bor(b1, neg_zero);
    emit_deopt_if_true(b, bad, state, acc_v, bud_v, bc_pc, charged);

    let rem = b.ins().srem(lhs32, rhs32);
    let exact = b.ins().icmp_imm(IntCC::Equal, rem, 0);
    emit_deopt_if_false(b, exact, state, acc_v, bud_v, bc_pc, charged);
    let q = b.ins().sdiv(lhs32, rhs32);
    let boxed = emit_box_i32(b, q);
    b.def_var(acc_v, boxed);
}

fn int_cc(opcode: u8) -> IntCC {
    match opcode {
        op::LT | op::LT_JMP_FALSE => IntCC::SignedLessThan,
        op::LE | op::LE_JMP_FALSE => IntCC::SignedLessThanOrEqual,
        op::GT | op::GT_JMP_FALSE => IntCC::SignedGreaterThan,
        op::GE | op::GE_JMP_FALSE => IntCC::SignedGreaterThanOrEqual,
        op::EQ | op::STRICT_EQ => IntCC::Equal,
        _ => IntCC::NotEqual,
    }
}

/// Compila una `JitMirFunction` con Cranelift en proceso hacia un búfer crudo
/// de código máquina sin relocalizaciones, para la comparativa `M2`.
pub fn compile_cranelift_inproc(
    mir: &JitMirFunction,
    opt_level: &str,
) -> Result<CompiledBuffer, JitError> {
    mir.validate().map_err(JitError::Ineligible)?;

    let mut flag_builder = settings::builder();
    flag_builder
        .set("opt_level", opt_level)
        .map_err(|e| JitError::EmitError(format!("flag opt_level={opt_level}: {e}")))?;
    let isa_builder =
        isa::lookup(Triple::host()).map_err(|e| JitError::EmitError(format!("isa host: {e}")))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| JitError::EmitError(format!("finish isa: {e}")))?;

    let mut sig = Signature::new(isa.default_call_conv());
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I32));
    let mut func = Function::with_name_signature(Default::default(), sig);

    let mut fb_ctx = FunctionBuilderContext::new();
    let mut pc_map = Vec::with_capacity(mir.inst_count());
    let mut safepoints = Vec::new();
    {
        let mut b = FunctionBuilder::new(&mut func, &mut fb_ctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        let cl_blocks: Vec<_> = (0..mir.blocks.len()).map(|_| b.create_block()).collect();

        b.switch_to_block(entry);
        let state = b.block_params(entry)[0];
        let flags = MemFlagsData::new();
        let regs_ptr = b.ins().load(types::I64, flags, state, OFF_REGS as i32);
        let acc0 = b.ins().load(types::I64, flags, state, OFF_ACC as i32);
        let bud0 = b.ins().load(types::I64, flags, state, OFF_BUDGET as i32);
        let acc_v = b.declare_var(types::I64);
        let bud_v = b.declare_var(types::I64);
        b.def_var(acc_v, acc0);
        b.def_var(bud_v, bud0);
        b.ins().jump(cl_blocks[0], &[]);
        b.seal_block(entry);

        for block in &mir.blocks {
            b.switch_to_block(cl_blocks[block.id as usize]);
            let bud = b.use_var(bud_v);
            let enough = b.ins().icmp_imm(
                IntCC::UnsignedGreaterThanOrEqual,
                bud,
                block.budget_cost as i64,
            );
            emit_deopt_if_false(&mut b, enough, state, acc_v, bud_v, block.start_pc, 0);

            let mut terminated = false;
            for inst in &block.insts {
                pc_map.push(PcMapEntry {
                    completed_in_block: inst.idx_in_block,
                    live_regs_mask: mir.live_regs_mask,
                    bc_pc: inst.pc,
                    native_offset: 0,
                });
                if inst.is_safepoint {
                    safepoints.push(SafepointDesc {
                        bc_pc: inst.pc,
                        native_offset: 0,
                        live_regs_mask: mir.live_regs_mask,
                        budget_charged: inst.idx_in_block,
                    });
                }
                let pc = inst.pc;
                let ch = inst.idx_in_block;
                match inst.opcode {
                    op::LD_UNDEF => {
                        let v = b.ins().iconst(types::I64, VAL_UNDEFINED as i64);
                        b.def_var(acc_v, v);
                    }
                    op::LD_NULL => {
                        let v = b.ins().iconst(types::I64, VAL_NULL as i64);
                        b.def_var(acc_v, v);
                    }
                    op::LD_TRUE => {
                        let v = b.ins().iconst(types::I64, VAL_TRUE as i64);
                        b.def_var(acc_v, v);
                    }
                    op::LD_FALSE => {
                        let v = b.ins().iconst(types::I64, VAL_FALSE as i64);
                        b.def_var(acc_v, v);
                    }
                    op::LD_UNINIT => {
                        let v = b.ins().iconst(types::I64, VAL_UNINIT as i64);
                        b.def_var(acc_v, v);
                    }
                    op::LDI8 => {
                        let JitOperands::ImmI8(n) = inst.operands else {
                            return Err(JitError::EmitError(String::from("LDI8 inválido")));
                        };
                        let v = b
                            .ins()
                            .iconst(types::I64, (TAG_INT32 | (n as i32 as u32 as u64)) as i64);
                        b.def_var(acc_v, v);
                    }
                    op::LDK => {
                        let JitOperands::ConstBits(bits) = inst.operands else {
                            return Err(JitError::EmitError(String::from("LDK inválido")));
                        };
                        let v = b.ins().iconst(types::I64, bits as i64);
                        b.def_var(acc_v, v);
                    }
                    op::LDA => {
                        let JitOperands::Reg(r) = inst.operands else {
                            return Err(JitError::EmitError(String::from("LDA inválido")));
                        };
                        let v = b.ins().load(types::I64, flags, regs_ptr, (r as i32) * 8);
                        b.def_var(acc_v, v);
                    }
                    op::STA => {
                        let JitOperands::Reg(r) = inst.operands else {
                            return Err(JitError::EmitError(String::from("STA inválido")));
                        };
                        let v = b.use_var(acc_v);
                        b.ins().store(flags, v, regs_ptr, (r as i32) * 8);
                    }
                    op::MOV => {
                        let JitOperands::RegReg(dst, src) = inst.operands else {
                            return Err(JitError::EmitError(String::from("MOV inválido")));
                        };
                        let v = b.ins().load(types::I64, flags, regs_ptr, (src as i32) * 8);
                        b.ins().store(flags, v, regs_ptr, (dst as i32) * 8);
                    }
                    op::CHECK_TDZ => {
                        let JitOperands::Reg(r) = inst.operands else {
                            return Err(JitError::EmitError(String::from("CHECK_TDZ inválido")));
                        };
                        let v = b.ins().load(types::I64, flags, regs_ptr, (r as i32) * 8);
                        let is_uninit = b.ins().icmp_imm(IntCC::Equal, v, VAL_UNINIT as i64);
                        emit_deopt_if_true(&mut b, is_uninit, state, acc_v, bud_v, pc, ch);
                    }
                    op::ADD | op::SUB | op::MUL | op::DIV | op::REM => {
                        let JitOperands::Reg(r) = inst.operands else {
                            return Err(JitError::EmitError(String::from("binop inválido")));
                        };
                        let lhs = b.ins().load(types::I64, flags, regs_ptr, (r as i32) * 8);
                        let rhs = b.use_var(acc_v);
                        let ok_l = emit_is_i32(&mut b, lhs);
                        let ok_r = emit_is_i32(&mut b, rhs);
                        let ok = b.ins().band(ok_l, ok_r);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, lhs);
                        let c = b.ins().ireduce(types::I32, rhs);
                        match inst.opcode {
                            op::ADD => {
                                let (sum, ovf) = b.ins().sadd_overflow(a, c);
                                emit_deopt_if_true(&mut b, ovf, state, acc_v, bud_v, pc, ch);
                                let boxed = emit_box_i32(&mut b, sum);
                                b.def_var(acc_v, boxed);
                            }
                            op::SUB => {
                                let (diff, ovf) = b.ins().ssub_overflow(a, c);
                                emit_deopt_if_true(&mut b, ovf, state, acc_v, bud_v, pc, ch);
                                let boxed = emit_box_i32(&mut b, diff);
                                b.def_var(acc_v, boxed);
                            }
                            op::MUL => emit_mul_checked(&mut b, a, c, state, acc_v, bud_v, pc, ch),
                            op::DIV => emit_div_checked(&mut b, a, c, state, acc_v, bud_v, pc, ch),
                            _ => emit_rem_checked(&mut b, a, c, state, acc_v, bud_v, pc, ch),
                        }
                    }
                    op::ADD_I8 | op::SUB_I8 | op::MUL_I8 | op::REM_I8 => {
                        let JitOperands::ImmI8(imm) = inst.operands else {
                            return Err(JitError::EmitError(String::from("*_I8 inválido")));
                        };
                        let lhs = b.use_var(acc_v);
                        let ok = emit_is_i32(&mut b, lhs);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, lhs);
                        let c = b.ins().iconst(types::I32, imm as i64);
                        match inst.opcode {
                            op::ADD_I8 => {
                                let (sum, ovf) = b.ins().sadd_overflow(a, c);
                                emit_deopt_if_true(&mut b, ovf, state, acc_v, bud_v, pc, ch);
                                let boxed = emit_box_i32(&mut b, sum);
                                b.def_var(acc_v, boxed);
                            }
                            op::SUB_I8 => {
                                let (diff, ovf) = b.ins().ssub_overflow(a, c);
                                emit_deopt_if_true(&mut b, ovf, state, acc_v, bud_v, pc, ch);
                                let boxed = emit_box_i32(&mut b, diff);
                                b.def_var(acc_v, boxed);
                            }
                            op::MUL_I8 => {
                                emit_mul_checked(&mut b, a, c, state, acc_v, bud_v, pc, ch)
                            }
                            _ => emit_rem_checked(&mut b, a, c, state, acc_v, bud_v, pc, ch),
                        }
                    }
                    op::INC | op::DEC => {
                        let JitOperands::Reg(r) = inst.operands else {
                            return Err(JitError::EmitError(String::from("INC/DEC inválido")));
                        };
                        let acc = b.use_var(acc_v);
                        let ok = emit_is_i32(&mut b, acc);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, acc);
                        let one = b.ins().iconst(types::I32, 1);
                        let (next, ovf) = if inst.opcode == op::INC {
                            b.ins().sadd_overflow(a, one)
                        } else {
                            b.ins().ssub_overflow(a, one)
                        };
                        emit_deopt_if_true(&mut b, ovf, state, acc_v, bud_v, pc, ch);
                        b.ins().store(flags, acc, regs_ptr, (r as i32) * 8);
                        let boxed = emit_box_i32(&mut b, next);
                        b.def_var(acc_v, boxed);
                    }
                    op::NEG => {
                        let acc = b.use_var(acc_v);
                        let ok = emit_is_i32(&mut b, acc);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, acc);
                        let is_z = b.ins().icmp_imm(IntCC::Equal, a, 0);
                        let is_min = b.ins().icmp_imm(IntCC::Equal, a, i32::MIN as i64);
                        let bad = b.ins().bor(is_z, is_min);
                        emit_deopt_if_true(&mut b, bad, state, acc_v, bud_v, pc, ch);
                        let neg = b.ins().ineg(a);
                        let boxed = emit_box_i32(&mut b, neg);
                        b.def_var(acc_v, boxed);
                    }
                    op::POS => {
                        let acc = b.use_var(acc_v);
                        let is_float =
                            b.ins()
                                .icmp_imm(IntCC::UnsignedLessThan, acc, TAG_BASE as i64);
                        let is_i = emit_is_i32(&mut b, acc);
                        let ok = b.ins().bor(is_float, is_i);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                    }
                    op::BIT_AND | op::BIT_OR | op::BIT_XOR | op::SHL | op::SHR | op::USHR => {
                        let JitOperands::Reg(r) = inst.operands else {
                            return Err(JitError::EmitError(String::from("bitop inválido")));
                        };
                        let lhs = b.ins().load(types::I64, flags, regs_ptr, (r as i32) * 8);
                        let rhs = b.use_var(acc_v);
                        let ok_l = emit_is_i32(&mut b, lhs);
                        let ok_r = emit_is_i32(&mut b, rhs);
                        let ok = b.ins().band(ok_l, ok_r);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, lhs);
                        let c = b.ins().ireduce(types::I32, rhs);
                        let res = match inst.opcode {
                            op::BIT_AND => b.ins().band(a, c),
                            op::BIT_OR => b.ins().bor(a, c),
                            op::BIT_XOR => b.ins().bxor(a, c),
                            op::SHL => {
                                let sh = b.ins().band_imm(c, 31);
                                b.ins().ishl(a, sh)
                            }
                            op::SHR => {
                                let sh = b.ins().band_imm(c, 31);
                                b.ins().sshr(a, sh)
                            }
                            _ => {
                                let sh = b.ins().band_imm(c, 31);
                                let v = b.ins().ushr(a, sh);
                                let neg = b.ins().icmp_imm(IntCC::SignedLessThan, v, 0);
                                emit_deopt_if_true(&mut b, neg, state, acc_v, bud_v, pc, ch);
                                v
                            }
                        };
                        let boxed = emit_box_i32(&mut b, res);
                        b.def_var(acc_v, boxed);
                    }
                    op::BIT_NOT => {
                        let acc = b.use_var(acc_v);
                        let ok = emit_is_i32(&mut b, acc);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, acc);
                        let n = b.ins().bnot(a);
                        let boxed = emit_box_i32(&mut b, n);
                        b.def_var(acc_v, boxed);
                    }
                    op::LOG_NOT => {
                        let truthy = emit_eval_truthy(&mut b, state, acc_v, bud_v, pc, ch);
                        let f_v = b.ins().iconst(types::I64, VAL_FALSE as i64);
                        let t_v = b.ins().iconst(types::I64, VAL_TRUE as i64);
                        let res = b.ins().select(truthy, f_v, t_v);
                        b.def_var(acc_v, res);
                    }
                    op::LT
                    | op::LE
                    | op::GT
                    | op::GE
                    | op::EQ
                    | op::NE
                    | op::STRICT_EQ
                    | op::STRICT_NE => {
                        let JitOperands::Reg(r) = inst.operands else {
                            return Err(JitError::EmitError(String::from("cmp inválido")));
                        };
                        let lhs = b.ins().load(types::I64, flags, regs_ptr, (r as i32) * 8);
                        let rhs = b.use_var(acc_v);
                        let ok_l = emit_is_i32(&mut b, lhs);
                        let ok_r = emit_is_i32(&mut b, rhs);
                        let ok = b.ins().band(ok_l, ok_r);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, lhs);
                        let c = b.ins().ireduce(types::I32, rhs);
                        let cmp = b.ins().icmp(int_cc(inst.opcode), a, c);
                        let t_v = b.ins().iconst(types::I64, VAL_TRUE as i64);
                        let f_v = b.ins().iconst(types::I64, VAL_FALSE as i64);
                        let res = b.ins().select(cmp, t_v, f_v);
                        b.def_var(acc_v, res);
                    }
                    op::JMP => {
                        let JitOperands::Jump {
                            target_pc,
                            target_block,
                            is_back_edge,
                        } = inst.operands
                        else {
                            return Err(JitError::EmitError(String::from("JMP inválido")));
                        };
                        let nb = b.use_var(bud_v);
                        let nb2 = b.ins().iadd_imm(nb, -(block.budget_cost as i64));
                        b.def_var(bud_v, nb2);
                        if is_back_edge {
                            emit_interrupt_check(&mut b, state, acc_v, bud_v, target_pc);
                        }
                        b.ins().jump(cl_blocks[target_block as usize], &[]);
                        terminated = true;
                    }
                    op::JMP_FALSE | op::JMP_TRUE => {
                        let JitOperands::Jump {
                            target_pc,
                            target_block,
                            is_back_edge,
                        } = inst.operands
                        else {
                            return Err(JitError::EmitError(String::from("JMP_BOOL inválido")));
                        };
                        let truthy = emit_eval_truthy(&mut b, state, acc_v, bud_v, pc, ch);
                        let nb = b.use_var(bud_v);
                        let nb2 = b.ins().iadd_imm(nb, -(block.budget_cost as i64));
                        b.def_var(bud_v, nb2);
                        let take = if inst.opcode == op::JMP_TRUE {
                            truthy
                        } else {
                            b.ins().icmp_imm(IntCC::Equal, truthy, 0)
                        };
                        let ft = cl_blocks[block.fallthrough.unwrap_or(0) as usize];
                        if is_back_edge {
                            let edge_blk = b.create_block();
                            b.ins().brif(take, edge_blk, &[], ft, &[]);
                            b.switch_to_block(edge_blk);
                            emit_interrupt_check(&mut b, state, acc_v, bud_v, target_pc);
                            b.ins().jump(cl_blocks[target_block as usize], &[]);
                            b.seal_block(edge_blk);
                        } else {
                            b.ins()
                                .brif(take, cl_blocks[target_block as usize], &[], ft, &[]);
                        }
                        terminated = true;
                    }
                    op::JMP_NULLISH => {
                        let JitOperands::Jump {
                            target_pc,
                            target_block,
                            is_back_edge,
                        } = inst.operands
                        else {
                            return Err(JitError::EmitError(String::from("JMP_NULLISH inválido")));
                        };
                        let acc = b.use_var(acc_v);
                        let is_n = b.ins().icmp_imm(IntCC::Equal, acc, VAL_NULL as i64);
                        let is_u = b.ins().icmp_imm(IntCC::Equal, acc, VAL_UNDEFINED as i64);
                        let is_nullish = b.ins().bor(is_n, is_u);
                        let take = b.ins().icmp_imm(IntCC::Equal, is_nullish, 0);
                        let nb = b.use_var(bud_v);
                        let nb2 = b.ins().iadd_imm(nb, -(block.budget_cost as i64));
                        b.def_var(bud_v, nb2);
                        let ft = cl_blocks[block.fallthrough.unwrap_or(0) as usize];
                        if is_back_edge {
                            let edge_blk = b.create_block();
                            b.ins().brif(take, edge_blk, &[], ft, &[]);
                            b.switch_to_block(edge_blk);
                            emit_interrupt_check(&mut b, state, acc_v, bud_v, target_pc);
                            b.ins().jump(cl_blocks[target_block as usize], &[]);
                            b.seal_block(edge_blk);
                        } else {
                            b.ins()
                                .brif(take, cl_blocks[target_block as usize], &[], ft, &[]);
                        }
                        terminated = true;
                    }
                    op::LT_JMP_FALSE | op::LE_JMP_FALSE | op::GT_JMP_FALSE | op::GE_JMP_FALSE => {
                        let JitOperands::RegJump {
                            reg,
                            target_pc,
                            target_block,
                            is_back_edge,
                        } = inst.operands
                        else {
                            return Err(JitError::EmitError(String::from(
                                "cmp fusionado inválido",
                            )));
                        };
                        let lhs = b.ins().load(types::I64, flags, regs_ptr, (reg as i32) * 8);
                        let rhs = b.use_var(acc_v);
                        let ok_l = emit_is_i32(&mut b, lhs);
                        let ok_r = emit_is_i32(&mut b, rhs);
                        let ok = b.ins().band(ok_l, ok_r);
                        emit_deopt_if_false(&mut b, ok, state, acc_v, bud_v, pc, ch);
                        let a = b.ins().ireduce(types::I32, lhs);
                        let c = b.ins().ireduce(types::I32, rhs);
                        let cmp = b.ins().icmp(int_cc(inst.opcode), a, c);
                        let t_v = b.ins().iconst(types::I64, VAL_TRUE as i64);
                        let f_v = b.ins().iconst(types::I64, VAL_FALSE as i64);
                        let res = b.ins().select(cmp, t_v, f_v);
                        b.def_var(acc_v, res);
                        let nb = b.use_var(bud_v);
                        let nb2 = b.ins().iadd_imm(nb, -(block.budget_cost as i64));
                        b.def_var(bud_v, nb2);
                        let ft = cl_blocks[block.fallthrough.unwrap_or(0) as usize];
                        if is_back_edge {
                            let edge_blk = b.create_block();
                            b.ins().brif(cmp, ft, &[], edge_blk, &[]);
                            b.switch_to_block(edge_blk);
                            emit_interrupt_check(&mut b, state, acc_v, bud_v, target_pc);
                            b.ins().jump(cl_blocks[target_block as usize], &[]);
                            b.seal_block(edge_blk);
                        } else {
                            b.ins()
                                .brif(cmp, ft, &[], cl_blocks[target_block as usize], &[]);
                        }
                        terminated = true;
                    }
                    op::RET => {
                        let nb = b.use_var(bud_v);
                        let nb2 = b.ins().iadd_imm(nb, -(block.budget_cost as i64));
                        let acc = b.use_var(acc_v);
                        b.ins().store(flags, acc, state, OFF_ACC as i32);
                        b.ins().store(flags, nb2, state, OFF_BUDGET as i32);
                        let r = b.ins().iconst(types::I32, EXIT_RETURN as i64);
                        let p = b.ins().iconst(types::I32, pc as i64);
                        b.ins().store(flags, r, state, OFF_EXIT_REASON as i32);
                        b.ins().store(flags, p, state, OFF_EXIT_PC as i32);
                        b.ins().return_(&[r]);
                        terminated = true;
                    }
                    other => {
                        return Err(JitError::EmitError(format!(
                            "opcode no soportado en cranelift-bench: 0x{other:02x}"
                        )));
                    }
                }
            }
            if !terminated {
                let nb = b.use_var(bud_v);
                let nb2 = b.ins().iadd_imm(nb, -(block.budget_cost as i64));
                b.def_var(bud_v, nb2);
                if let Some(ft) = block.fallthrough {
                    b.ins().jump(cl_blocks[ft as usize], &[]);
                } else {
                    emit_exit_deopt(&mut b, state, acc_v, bud_v, block.end_pc, block.budget_cost);
                }
            }
        }

        for cl_blk in cl_blocks {
            b.seal_block(cl_blk);
        }
        b.finalize(isa.frontend_config());
    }

    let mut ctx = cranelift_codegen::Context::for_function(func);
    let mut ctrl = ControlPlane::default();
    let compiled = ctx
        .compile(&*isa, &mut ctrl)
        .map_err(|e| JitError::EmitError(format!("cranelift compile: {e:?}")))?;
    if !compiled.buffer.relocs().is_empty() {
        return Err(JitError::EmitError(String::from(
            "cranelift emitió relocalizaciones no soportadas",
        )));
    }
    Ok(CompiledBuffer {
        code: compiled.code_buffer().to_vec(),
        pc_map,
        safepoints,
        backend: JitBackendKind::CraneliftInProc,
    })
}
