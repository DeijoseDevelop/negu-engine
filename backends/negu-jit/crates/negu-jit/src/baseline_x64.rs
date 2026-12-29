//! Emisor baseline x86-64 System V y Windows de una sola pasada sin dependencias
//! externas y sin `unsafe` (`ADR-0081`).
//!
//! Convención interna fija (callee-saved preservados en prólogo/epílogo):
//! - `rbx`: `state: *mut JitExecState`
//! - `rbp`: `state.regs: *mut u64`
//! - `r12`: `acc: u64`
//! - `r13`: `budget: u64`
//! - `r14`: `TAG_INT32` (`0xfff9_0000_0000_0000`)

use negu_bytecode::op;
use negu_jit_mir::{JitInst, JitMirFunction, JitOperands};

use crate::abi::{
    CompiledBuffer, EXIT_DEOPT, EXIT_INTERRUPT, EXIT_RETURN, JitBackendKind, JitExecState, OFF_ACC,
    OFF_BUDGET, OFF_EXIT_PC, OFF_EXIT_REASON, OFF_INTERRUPT_PTR, OFF_REGS, PcMapEntry,
    SafepointDesc, TAG_BASE, TAG_INT32, VAL_FALSE, VAL_NULL, VAL_TRUE, VAL_UNDEFINED, VAL_UNINIT,
};
use crate::config::JitError;

const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RBX: u8 = 3;
const RBP: u8 = 5;
// RSI se conserva en Win64. El PC de salida solo vive en la ruta fría.
#[cfg(not(windows))]
const EXIT_PC_REG: u8 = 6;
#[cfg(windows)]
const EXIT_PC_REG: u8 = R8;
#[cfg(not(windows))]
const STATE_ARG: u8 = 7;
#[cfg(windows)]
const STATE_ARG: u8 = RCX;
const R8: u8 = 8;
const R10: u8 = 10;
const R12: u8 = 12;
const R13: u8 = 13;
const R14: u8 = 14;

const CC_O: u8 = 0x0;
const CC_B: u8 = 0x2;
const CC_E: u8 = 0x4;
const CC_NE: u8 = 0x5;
const CC_S: u8 = 0x8;
const CC_L: u8 = 0xC;
const CC_GE: u8 = 0xD;
const CC_LE: u8 = 0xE;
const CC_G: u8 = 0xF;

enum PatchTarget {
    Block(u32),
    Deopt { bc_pc: u32, charged: u32 },
    Interrupt { target_pc: u32 },
    Local,
}

struct JumpPatch {
    imm_offset: usize,
    next_offset: usize,
    target: PatchTarget,
}

struct X64Asm {
    code: Vec<u8>,
    patches: Vec<JumpPatch>,
}

impl X64Asm {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            patches: Vec::new(),
        }
    }

    #[inline]
    fn pos(&self) -> usize {
        self.code.len()
    }

    #[inline]
    fn emit_u8(&mut self, b: u8) {
        self.code.push(b);
    }

    #[inline]
    fn emit_u32(&mut self, v: u32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    fn emit_u64(&mut self, v: u64) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    fn rex(w: bool, r: u8, x: u8, b: u8) -> u8 {
        0x40 | ((w as u8) << 3) | (((r >> 3) & 1) << 2) | (((x >> 3) & 1) << 1) | ((b >> 3) & 1)
    }

    #[inline]
    fn modrm(md: u8, reg: u8, rm: u8) -> u8 {
        (md << 6) | ((reg & 7) << 3) | (rm & 7)
    }

    #[inline]
    fn emit_rex_rr(&mut self, w: bool, reg: u8, rm: u8) {
        if w || reg >= 8 || rm >= 8 {
            self.emit_u8(Self::rex(w, reg, 0, rm));
        }
    }

    #[inline]
    fn emit_disp_mem(&mut self, reg: u8, base: u8, disp: i32) {
        if (-128..=127).contains(&disp) {
            self.emit_u8(Self::modrm(1, reg, base));
            self.emit_u8(disp as i8 as u8);
        } else {
            self.emit_u8(Self::modrm(2, reg, base));
            self.emit_u32(disp as u32);
        }
    }

    fn emit_prologue(&mut self) {
        // 5 pushes + 8-byte return address = 48 B -> RSP alineado a 16 B.
        self.emit_u8(0x53); // push rbx
        self.emit_u8(0x55); // push rbp
        self.code.extend_from_slice(&[0x41, 0x54]); // push r12
        self.code.extend_from_slice(&[0x41, 0x55]); // push r13
        self.code.extend_from_slice(&[0x41, 0x56]); // push r14
        self.mov_rr64(RBX, STATE_ARG);
        self.mov_rm_rbx64(RBP, OFF_REGS as i32);
        self.mov_rm_rbx64(R12, OFF_ACC as i32);
        self.mov_rm_rbx64(R13, OFF_BUDGET as i32);
        self.mov_ri64(R14, TAG_INT32);
    }

    fn emit_epilogue(&mut self) {
        self.code.extend_from_slice(&[0x41, 0x5E]); // pop r14
        self.code.extend_from_slice(&[0x41, 0x5D]); // pop r13
        self.code.extend_from_slice(&[0x41, 0x5C]); // pop r12
        self.emit_u8(0x5D); // pop rbp
        self.emit_u8(0x5B); // pop rbx
        self.emit_u8(0xC3); // ret
    }

    fn mov_rr64(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(true, src, dst);
        self.emit_u8(0x89);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn mov_rr32(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(false, src, dst);
        self.emit_u8(0x89);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn mov_ri64(&mut self, dst: u8, imm: u64) {
        self.emit_rex_rr(true, 0, dst);
        self.emit_u8(0xB8 + (dst & 7));
        self.emit_u64(imm);
    }

    fn mov_ri32(&mut self, dst: u8, imm: u32) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0xB8 + (dst & 7));
        self.emit_u32(imm);
    }

    fn mov_rm_rbx64(&mut self, dst: u8, off: i32) {
        self.emit_rex_rr(true, dst, RBX);
        self.emit_u8(0x8B);
        self.emit_disp_mem(dst, RBX, off);
    }

    fn mov_mr_rbx64(&mut self, off: i32, src: u8) {
        self.emit_rex_rr(true, src, RBX);
        self.emit_u8(0x89);
        self.emit_disp_mem(src, RBX, off);
    }

    fn mov_mr_rbx32(&mut self, off: i32, src: u8) {
        self.emit_rex_rr(false, src, RBX);
        self.emit_u8(0x89);
        self.emit_disp_mem(src, RBX, off);
    }

    fn mov_mi_rbx32(&mut self, off: i32, imm: u32) {
        self.emit_u8(0xC7);
        self.emit_disp_mem(0, RBX, off);
        self.emit_u32(imm);
    }

    fn mov_rm_rbp64(&mut self, dst: u8, slot: u16) {
        self.emit_rex_rr(true, dst, RBP);
        self.emit_u8(0x8B);
        self.emit_disp_mem(dst, RBP, (slot as i32) * 8);
    }

    fn mov_mr_rbp64(&mut self, slot: u16, src: u8) {
        self.emit_rex_rr(true, src, RBP);
        self.emit_u8(0x89);
        self.emit_disp_mem(src, RBP, (slot as i32) * 8);
    }

    fn xor_rr64(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(true, src, dst);
        self.emit_u8(0x31);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn xor_rr32(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(false, src, dst);
        self.emit_u8(0x31);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn or_rr64(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(true, src, dst);
        self.emit_u8(0x09);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn or_rr32(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(false, src, dst);
        self.emit_u8(0x09);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn and_rr32(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(false, src, dst);
        self.emit_u8(0x21);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn add_rr32(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(false, src, dst);
        self.emit_u8(0x01);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn sub_rr32(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(false, src, dst);
        self.emit_u8(0x29);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn sub_rr64(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(true, src, dst);
        self.emit_u8(0x29);
        self.emit_u8(Self::modrm(3, src, dst));
    }

    fn add_r32_imm32(&mut self, dst: u8, imm: i32) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0x81);
        self.emit_u8(Self::modrm(3, 0, dst));
        self.emit_u32(imm as u32);
    }

    fn sub_r32_imm32(&mut self, dst: u8, imm: i32) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0x81);
        self.emit_u8(Self::modrm(3, 5, dst));
        self.emit_u32(imm as u32);
    }

    fn sub_r64_imm32(&mut self, dst: u8, imm: i32) {
        self.emit_rex_rr(true, 0, dst);
        self.emit_u8(0x81);
        self.emit_u8(Self::modrm(3, 5, dst));
        self.emit_u32(imm as u32);
    }

    fn cmp_rr64(&mut self, a: u8, b: u8) {
        self.emit_rex_rr(true, b, a);
        self.emit_u8(0x39);
        self.emit_u8(Self::modrm(3, b, a));
    }

    fn cmp_rr32(&mut self, a: u8, b: u8) {
        self.emit_rex_rr(false, b, a);
        self.emit_u8(0x39);
        self.emit_u8(Self::modrm(3, b, a));
    }

    fn cmp_r64_imm32(&mut self, a: u8, imm: i32) {
        self.emit_rex_rr(true, 0, a);
        self.emit_u8(0x81);
        self.emit_u8(Self::modrm(3, 7, a));
        self.emit_u32(imm as u32);
    }

    fn cmp_r32_imm32(&mut self, a: u8, imm: i32) {
        self.emit_rex_rr(false, 0, a);
        self.emit_u8(0x81);
        self.emit_u8(Self::modrm(3, 7, a));
        self.emit_u32(imm as u32);
    }

    fn test_rr32(&mut self, a: u8, b: u8) {
        self.emit_rex_rr(false, b, a);
        self.emit_u8(0x85);
        self.emit_u8(Self::modrm(3, b, a));
    }

    fn test_rr64(&mut self, a: u8, b: u8) {
        self.emit_rex_rr(true, b, a);
        self.emit_u8(0x85);
        self.emit_u8(Self::modrm(3, b, a));
    }

    fn test_cl(&mut self) {
        self.code.extend_from_slice(&[0x84, 0xC9]); // test cl, cl
    }

    fn shr_r64_imm(&mut self, dst: u8, imm: u8) {
        self.emit_rex_rr(true, 0, dst);
        self.emit_u8(0xC1);
        self.emit_u8(Self::modrm(3, 5, dst));
        self.emit_u8(imm);
    }

    fn shl_r32_cl(&mut self, dst: u8) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0xD3);
        self.emit_u8(Self::modrm(3, 4, dst));
    }

    fn sar_r32_cl(&mut self, dst: u8) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0xD3);
        self.emit_u8(Self::modrm(3, 7, dst));
    }

    fn shr_r32_cl(&mut self, dst: u8) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0xD3);
        self.emit_u8(Self::modrm(3, 5, dst));
    }

    fn imul_rr32(&mut self, dst: u8, src: u8) {
        self.emit_rex_rr(false, dst, src);
        self.emit_u8(0x0F);
        self.emit_u8(0xAF);
        self.emit_u8(Self::modrm(3, dst, src));
    }

    fn cdq(&mut self) {
        self.emit_u8(0x99);
    }

    fn idiv_r32(&mut self, src: u8) {
        self.emit_rex_rr(false, 0, src);
        self.emit_u8(0xF7);
        self.emit_u8(Self::modrm(3, 7, src));
    }

    fn neg_r32(&mut self, dst: u8) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0xF7);
        self.emit_u8(Self::modrm(3, 3, dst));
    }

    fn not_r32(&mut self, dst: u8) {
        self.emit_rex_rr(false, 0, dst);
        self.emit_u8(0xF7);
        self.emit_u8(Self::modrm(3, 2, dst));
    }

    fn setcc_cl(&mut self, cc: u8) {
        self.code.extend_from_slice(&[0x0F, 0x90 + cc, 0xC1]);
    }

    fn cmovcc64(&mut self, cc: u8, dst: u8, src: u8) {
        self.emit_rex_rr(true, dst, src);
        self.emit_u8(0x0F);
        self.emit_u8(0x40 + cc);
        self.emit_u8(Self::modrm(3, dst, src));
    }

    fn cmp_byte_ptr_rax_zero(&mut self) {
        self.code.extend_from_slice(&[0x80, 0x38, 0x00]);
    }

    fn jcc_to(&mut self, cc: u8, target: PatchTarget) {
        self.emit_u8(0x0F);
        self.emit_u8(0x80 + cc);
        let imm_offset = self.pos();
        self.emit_u32(0);
        self.patches.push(JumpPatch {
            imm_offset,
            next_offset: self.pos(),
            target,
        });
    }

    fn jmp_to(&mut self, target: PatchTarget) {
        self.emit_u8(0xE9);
        let imm_offset = self.pos();
        self.emit_u32(0);
        self.patches.push(JumpPatch {
            imm_offset,
            next_offset: self.pos(),
            target,
        });
    }

    fn patch_local(&mut self, patch_idx: usize, dest: usize) -> Result<(), JitError> {
        let p = &self.patches[patch_idx];
        let rel = (dest as i64) - (p.next_offset as i64);
        let rel32 = i32::try_from(rel)
            .map_err(|_| JitError::EmitError(String::from("salto local fuera de rango rel32")))?;
        self.code[p.imm_offset..p.imm_offset + 4].copy_from_slice(&rel32.to_le_bytes());
        Ok(())
    }

    fn box_eax_into_acc(&mut self) {
        // Toda escritura de 32 bits en `eax` limpia bits 32..63 de `rax`.
        self.or_rr64(RAX, R14);
        self.mov_rr64(R12, RAX);
    }

    fn guard_i32(&mut self, reg: u8, bc_pc: u32, charged: u32) {
        self.mov_rr64(R8, reg);
        self.xor_rr64(R8, R14);
        self.shr_r64_imm(R8, 32);
        self.jcc_to(CC_NE, PatchTarget::Deopt { bc_pc, charged });
    }

    /// Evalúa truthiness de `r12` en `cl` (0=falsy, 1=truthy), o deopt.
    fn eval_truthy_cl(&mut self, bc_pc: u32, charged: u32) {
        self.mov_ri64(R8, VAL_FALSE);
        self.cmp_rr64(R12, R8);
        let p_false = self.patches.len();
        self.jcc_to(CC_E, PatchTarget::Local);

        self.mov_ri64(R8, VAL_UNDEFINED);
        self.cmp_rr64(R12, R8);
        let p_undef = self.patches.len();
        self.jcc_to(CC_E, PatchTarget::Local);

        self.mov_ri64(R8, VAL_NULL);
        self.cmp_rr64(R12, R8);
        let p_null = self.patches.len();
        self.jcc_to(CC_E, PatchTarget::Local);

        self.mov_ri64(R8, VAL_TRUE);
        self.cmp_rr64(R12, R8);
        let p_true = self.patches.len();
        self.jcc_to(CC_E, PatchTarget::Local);

        self.guard_i32(R12, bc_pc, charged);
        self.test_rr32(R12, R12);
        self.setcc_cl(CC_NE);
        let p_done_i32 = self.patches.len();
        self.jmp_to(PatchTarget::Local);

        let l_falsy = self.pos();
        self.mov_ri32(RCX, 0);
        let p_done_falsy = self.patches.len();
        self.jmp_to(PatchTarget::Local);

        let l_truthy = self.pos();
        self.mov_ri32(RCX, 1);

        let l_done = self.pos();
        let _ = self.patch_local(p_false, l_falsy);
        let _ = self.patch_local(p_undef, l_falsy);
        let _ = self.patch_local(p_null, l_falsy);
        let _ = self.patch_local(p_true, l_truthy);
        let _ = self.patch_local(p_done_i32, l_done);
        let _ = self.patch_local(p_done_falsy, l_done);
    }

    fn emit_interrupt_check(&mut self, target_pc: u32) {
        self.mov_rm_rbx64(RAX, OFF_INTERRUPT_PTR as i32);
        self.test_rr64(RAX, RAX);
        let p_skip = self.patches.len();
        self.jcc_to(CC_E, PatchTarget::Local);
        self.cmp_byte_ptr_rax_zero();
        self.jcc_to(CC_NE, PatchTarget::Interrupt { target_pc });
        let skip_pos = self.pos();
        let _ = self.patch_local(p_skip, skip_pos);
    }

    fn emit_mul_eax_by_reg(&mut self, rhs: u8, bc_pc: u32, charged: u32) {
        self.mov_rr32(RCX, RAX);
        self.or_rr32(RCX, rhs);
        self.imul_rr32(RAX, rhs);
        self.jcc_to(CC_O, PatchTarget::Deopt { bc_pc, charged });
        self.test_rr32(RAX, RAX);
        let p_nonzero = self.patches.len();
        self.jcc_to(CC_NE, PatchTarget::Local);
        self.test_rr32(RCX, RCX);
        self.jcc_to(CC_S, PatchTarget::Deopt { bc_pc, charged });
        let ok = self.pos();
        let _ = self.patch_local(p_nonzero, ok);
        self.box_eax_into_acc();
    }

    fn emit_rem_eax_by_reg(&mut self, rhs: u8, bc_pc: u32, charged: u32) {
        self.test_rr32(rhs, rhs);
        self.jcc_to(CC_E, PatchTarget::Deopt { bc_pc, charged });
        self.cmp_r32_imm32(RAX, i32::MIN);
        let p_not_min = self.patches.len();
        self.jcc_to(CC_NE, PatchTarget::Local);
        self.cmp_r32_imm32(rhs, -1);
        self.jcc_to(CC_E, PatchTarget::Deopt { bc_pc, charged });
        let not_min = self.pos();
        let _ = self.patch_local(p_not_min, not_min);

        self.mov_rr32(RCX, RAX);
        self.cdq();
        self.idiv_r32(rhs);
        self.test_rr32(RDX, RDX);
        let p_nonzero = self.patches.len();
        self.jcc_to(CC_NE, PatchTarget::Local);
        self.test_rr32(RCX, RCX);
        self.jcc_to(CC_S, PatchTarget::Deopt { bc_pc, charged });
        let ok = self.pos();
        let _ = self.patch_local(p_nonzero, ok);
        self.mov_rr32(RAX, RDX);
        self.box_eax_into_acc();
    }

    fn emit_div_eax_by_reg(&mut self, rhs: u8, bc_pc: u32, charged: u32) {
        self.test_rr32(rhs, rhs);
        self.jcc_to(CC_E, PatchTarget::Deopt { bc_pc, charged });
        self.cmp_r32_imm32(RAX, i32::MIN);
        let p_not_min = self.patches.len();
        self.jcc_to(CC_NE, PatchTarget::Local);
        self.cmp_r32_imm32(rhs, -1);
        self.jcc_to(CC_E, PatchTarget::Deopt { bc_pc, charged });
        let not_min = self.pos();
        let _ = self.patch_local(p_not_min, not_min);

        self.test_rr32(RAX, RAX);
        let p_not_zero = self.patches.len();
        self.jcc_to(CC_NE, PatchTarget::Local);
        self.test_rr32(rhs, rhs);
        self.jcc_to(CC_S, PatchTarget::Deopt { bc_pc, charged });
        let not_zero = self.pos();
        let _ = self.patch_local(p_not_zero, not_zero);

        self.cdq();
        self.idiv_r32(rhs);
        self.test_rr32(RDX, RDX);
        self.jcc_to(CC_NE, PatchTarget::Deopt { bc_pc, charged });
        self.box_eax_into_acc();
    }

    fn emit_cmp_cc(&mut self, opcode: u8) -> u8 {
        match opcode {
            op::LT | op::LT_JMP_FALSE => CC_L,
            op::LE | op::LE_JMP_FALSE => CC_LE,
            op::GT | op::GT_JMP_FALSE => CC_G,
            op::GE | op::GE_JMP_FALSE => CC_GE,
            op::EQ | op::STRICT_EQ => CC_E,
            _ => CC_NE,
        }
    }

    fn emit_bool_from_flags(&mut self, cc: u8) {
        self.mov_ri64(R12, VAL_FALSE);
        self.mov_ri64(R8, VAL_TRUE);
        self.cmovcc64(cc, R12, R8);
    }

    fn emit_branch_after_budget(
        &mut self,
        jump_if_nonzero: bool,
        target_pc: u32,
        target_block: u32,
        is_back_edge: bool,
    ) {
        let skip_cc = if jump_if_nonzero { CC_E } else { CC_NE };
        self.test_cl();
        if is_back_edge {
            let p_skip = self.patches.len();
            self.jcc_to(skip_cc, PatchTarget::Local);
            self.emit_interrupt_check(target_pc);
            self.jmp_to(PatchTarget::Block(target_block));
            let skip = self.pos();
            let _ = self.patch_local(p_skip, skip);
        } else {
            let take_cc = if jump_if_nonzero { CC_NE } else { CC_E };
            self.jcc_to(take_cc, PatchTarget::Block(target_block));
        }
    }

    fn emit_inst(
        &mut self,
        inst: &JitInst,
        block_cost: u32,
        emitted_budget: &mut bool,
    ) -> Result<(), JitError> {
        let pc = inst.pc;
        let charged = inst.idx_in_block;
        match inst.opcode {
            op::LD_UNDEF => self.mov_ri64(R12, VAL_UNDEFINED),
            op::LD_NULL => self.mov_ri64(R12, VAL_NULL),
            op::LD_TRUE => self.mov_ri64(R12, VAL_TRUE),
            op::LD_FALSE => self.mov_ri64(R12, VAL_FALSE),
            op::LD_UNINIT => self.mov_ri64(R12, VAL_UNINIT),
            op::LDI8 => {
                let JitOperands::ImmI8(v) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando LDI8 inválido")));
                };
                self.mov_ri64(R12, TAG_INT32 | (v as i32 as u32 as u64));
            }
            op::LDK => {
                let JitOperands::ConstBits(bits) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando LDK inválido")));
                };
                self.mov_ri64(R12, bits);
            }
            op::LDA => {
                let JitOperands::Reg(r) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando LDA inválido")));
                };
                self.mov_rm_rbp64(R12, r);
            }
            op::STA => {
                let JitOperands::Reg(r) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando STA inválido")));
                };
                self.mov_mr_rbp64(r, R12);
            }
            op::MOV => {
                let JitOperands::RegReg(dst, src) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando MOV inválido")));
                };
                self.mov_rm_rbp64(RAX, src);
                self.mov_mr_rbp64(dst, RAX);
            }
            op::CHECK_TDZ => {
                let JitOperands::Reg(r) = inst.operands else {
                    return Err(JitError::EmitError(String::from(
                        "operando CHECK_TDZ inválido",
                    )));
                };
                self.mov_rm_rbp64(RAX, r);
                self.mov_ri64(R8, VAL_UNINIT);
                self.cmp_rr64(RAX, R8);
                self.jcc_to(CC_E, PatchTarget::Deopt { bc_pc: pc, charged });
            }
            op::ADD | op::SUB | op::MUL | op::DIV | op::REM => {
                let JitOperands::Reg(r) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando binop inválido")));
                };
                self.mov_rm_rbp64(RAX, r);
                self.guard_i32(RAX, pc, charged);
                self.guard_i32(R12, pc, charged);
                match inst.opcode {
                    op::ADD => {
                        self.add_rr32(RAX, R12);
                        self.jcc_to(CC_O, PatchTarget::Deopt { bc_pc: pc, charged });
                        self.box_eax_into_acc();
                    }
                    op::SUB => {
                        self.sub_rr32(RAX, R12);
                        self.jcc_to(CC_O, PatchTarget::Deopt { bc_pc: pc, charged });
                        self.box_eax_into_acc();
                    }
                    op::MUL => self.emit_mul_eax_by_reg(R12, pc, charged),
                    op::DIV => self.emit_div_eax_by_reg(R12, pc, charged),
                    _ => self.emit_rem_eax_by_reg(R12, pc, charged),
                }
            }
            op::ADD_I8 | op::SUB_I8 | op::MUL_I8 | op::REM_I8 => {
                let JitOperands::ImmI8(imm) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando *_I8 inválido")));
                };
                self.guard_i32(R12, pc, charged);
                self.mov_rr32(RAX, R12);
                match inst.opcode {
                    op::ADD_I8 => {
                        self.add_r32_imm32(RAX, imm as i32);
                        self.jcc_to(CC_O, PatchTarget::Deopt { bc_pc: pc, charged });
                        self.box_eax_into_acc();
                    }
                    op::SUB_I8 => {
                        self.sub_r32_imm32(RAX, imm as i32);
                        self.jcc_to(CC_O, PatchTarget::Deopt { bc_pc: pc, charged });
                        self.box_eax_into_acc();
                    }
                    op::MUL_I8 => {
                        self.mov_ri32(R10, imm as i32 as u32);
                        self.emit_mul_eax_by_reg(R10, pc, charged);
                    }
                    _ => {
                        self.mov_ri32(R10, imm as i32 as u32);
                        self.emit_rem_eax_by_reg(R10, pc, charged);
                    }
                }
            }
            op::INC | op::DEC => {
                let JitOperands::Reg(r) = inst.operands else {
                    return Err(JitError::EmitError(String::from(
                        "operando INC/DEC inválido",
                    )));
                };
                self.guard_i32(R12, pc, charged);
                self.mov_rr32(RAX, R12);
                if inst.opcode == op::INC {
                    self.add_r32_imm32(RAX, 1);
                } else {
                    self.sub_r32_imm32(RAX, 1);
                }
                self.jcc_to(CC_O, PatchTarget::Deopt { bc_pc: pc, charged });
                self.mov_mr_rbp64(r, R12);
                self.box_eax_into_acc();
            }
            op::NEG => {
                self.guard_i32(R12, pc, charged);
                self.mov_rr32(RAX, R12);
                self.test_rr32(RAX, RAX);
                self.jcc_to(CC_E, PatchTarget::Deopt { bc_pc: pc, charged });
                self.cmp_r32_imm32(RAX, i32::MIN);
                self.jcc_to(CC_E, PatchTarget::Deopt { bc_pc: pc, charged });
                self.neg_r32(RAX);
                self.box_eax_into_acc();
            }
            op::POS => {
                self.mov_ri64(R8, TAG_BASE);
                self.cmp_rr64(R12, R8);
                let p_float = self.patches.len();
                self.jcc_to(CC_B, PatchTarget::Local);
                self.guard_i32(R12, pc, charged);
                let ok = self.pos();
                let _ = self.patch_local(p_float, ok);
            }
            op::BIT_AND | op::BIT_OR | op::BIT_XOR | op::SHL | op::SHR | op::USHR => {
                let JitOperands::Reg(r) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando bitop inválido")));
                };
                self.mov_rm_rbp64(RAX, r);
                self.guard_i32(RAX, pc, charged);
                self.guard_i32(R12, pc, charged);
                match inst.opcode {
                    op::BIT_AND => self.and_rr32(RAX, R12),
                    op::BIT_OR => self.or_rr32(RAX, R12),
                    op::BIT_XOR => self.xor_rr32(RAX, R12),
                    op::SHL => {
                        self.mov_rr32(RCX, R12);
                        self.shl_r32_cl(RAX);
                    }
                    op::SHR => {
                        self.mov_rr32(RCX, R12);
                        self.sar_r32_cl(RAX);
                    }
                    _ => {
                        self.mov_rr32(RCX, R12);
                        self.shr_r32_cl(RAX);
                        self.test_rr32(RAX, RAX);
                        self.jcc_to(CC_S, PatchTarget::Deopt { bc_pc: pc, charged });
                    }
                }
                self.box_eax_into_acc();
            }
            op::BIT_NOT => {
                self.guard_i32(R12, pc, charged);
                self.mov_rr32(RAX, R12);
                self.not_r32(RAX);
                self.box_eax_into_acc();
            }
            op::LOG_NOT => {
                self.eval_truthy_cl(pc, charged);
                self.test_cl();
                self.emit_bool_from_flags(CC_E);
            }
            op::LT | op::LE | op::GT | op::GE | op::EQ | op::NE | op::STRICT_EQ | op::STRICT_NE => {
                let JitOperands::Reg(r) = inst.operands else {
                    return Err(JitError::EmitError(String::from("operando cmp inválido")));
                };
                self.mov_rm_rbp64(RAX, r);
                self.guard_i32(RAX, pc, charged);
                self.guard_i32(R12, pc, charged);
                self.cmp_rr32(RAX, R12);
                let cc = self.emit_cmp_cc(inst.opcode);
                self.emit_bool_from_flags(cc);
            }
            op::JMP => {
                let JitOperands::Jump {
                    target_pc,
                    target_block,
                    is_back_edge,
                } = inst.operands
                else {
                    return Err(JitError::EmitError(String::from("operando JMP inválido")));
                };
                self.sub_r64_imm32(R13, block_cost as i32);
                *emitted_budget = true;
                if is_back_edge {
                    self.emit_interrupt_check(target_pc);
                }
                self.jmp_to(PatchTarget::Block(target_block));
            }
            op::JMP_FALSE | op::JMP_TRUE => {
                let JitOperands::Jump {
                    target_pc,
                    target_block,
                    is_back_edge,
                } = inst.operands
                else {
                    return Err(JitError::EmitError(String::from(
                        "operando JMP_BOOL inválido",
                    )));
                };
                // Guardias de truthiness antes de cobrar el coste del bloque.
                self.eval_truthy_cl(pc, charged);
                self.sub_r64_imm32(R13, block_cost as i32);
                *emitted_budget = true;
                self.emit_branch_after_budget(
                    inst.opcode == op::JMP_TRUE,
                    target_pc,
                    target_block,
                    is_back_edge,
                );
            }
            op::JMP_NULLISH => {
                let JitOperands::Jump {
                    target_pc,
                    target_block,
                    is_back_edge,
                } = inst.operands
                else {
                    return Err(JitError::EmitError(String::from(
                        "operando JMP_NULLISH inválido",
                    )));
                };
                // `JMP_NULLISH` en `negu-vm` salta cuando NO es null ni undefined.
                self.mov_ri64(R8, VAL_NULL);
                self.cmp_rr64(R12, R8);
                let p_null = self.patches.len();
                self.jcc_to(CC_E, PatchTarget::Local);
                self.mov_ri64(R8, VAL_UNDEFINED);
                self.cmp_rr64(R12, R8);
                self.setcc_cl(CC_E);
                let p_after = self.patches.len();
                self.jmp_to(PatchTarget::Local);
                let l_nullish = self.pos();
                self.mov_ri32(RCX, 1);
                let l_after = self.pos();
                let _ = self.patch_local(p_null, l_nullish);
                let _ = self.patch_local(p_after, l_after);

                self.sub_r64_imm32(R13, block_cost as i32);
                *emitted_budget = true;
                self.emit_branch_after_budget(false, target_pc, target_block, is_back_edge);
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
                        "operando cmp fusionado inválido",
                    )));
                };
                self.mov_rm_rbp64(RAX, reg);
                self.guard_i32(RAX, pc, charged);
                self.guard_i32(R12, pc, charged);
                self.cmp_rr32(RAX, R12);
                let cc = self.emit_cmp_cc(inst.opcode);
                self.setcc_cl(cc);
                self.emit_bool_from_flags(cc);
                self.sub_r64_imm32(R13, block_cost as i32);
                *emitted_budget = true;
                self.emit_branch_after_budget(false, target_pc, target_block, is_back_edge);
            }
            op::RET => {
                self.sub_r64_imm32(R13, block_cost as i32);
                *emitted_budget = true;
                self.mov_mr_rbx64(OFF_ACC as i32, R12);
                self.mov_mr_rbx64(OFF_BUDGET as i32, R13);
                self.mov_mi_rbx32(OFF_EXIT_REASON as i32, EXIT_RETURN);
                self.mov_mi_rbx32(OFF_EXIT_PC as i32, pc);
                self.xor_rr32(RAX, RAX);
                self.emit_epilogue();
            }
            other => {
                return Err(JitError::EmitError(format!(
                    "opcode no soportado en baseline-x64: 0x{other:02x}"
                )));
            }
        }
        Ok(())
    }
}

const CODE_PER_INST: usize = 1024;
const FIXED_CODE: usize = 512;
const PATCHES_PER_INST: usize = 32;

/// Cota conservadora de la suma de reservas, incluidos los mapas que
/// pasan al presupuesto permanente tras publicar. No mide RSS.
pub(crate) fn scratch_bound(len: usize) -> usize {
    const PER_BYTE: usize = negu_jit_mir::MIR_BYTES_PER_INPUT
        + CODE_PER_INST
        + PATCHES_PER_INST * size_of::<JumpPatch>()
        + size_of::<usize>()
        + size_of::<PcMapEntry>()
        + size_of::<SafepointDesc>()
        + size_of::<Option<(usize, u32)>>()
        + size_of::<Option<usize>>();
    len.saturating_mul(PER_BYTE).saturating_add(FIXED_CODE)
}

pub(crate) use compile_baseline_x64 as compile;

/// Compila una `JitMirFunction` validada a código máquina x86-64 System V y Windows.
pub fn compile_baseline_x64(mir: &JitMirFunction) -> Result<CompiledBuffer, JitError> {
    emit_function(
        mir,
        #[cfg(test)]
        None,
    )
}

pub(super) fn emit_function(
    mir: &JitMirFunction,
    #[cfg(test)] stop: Option<u32>,
) -> Result<CompiledBuffer, JitError> {
    mir.validate().map_err(JitError::Ineligible)?;

    fn reserved<T>(count: usize) -> Result<Vec<T>, JitError> {
        let mut v = Vec::new();
        v.try_reserve_exact(count)
            .map_err(|_| JitError::MemoryAllocFailed)?;
        Ok(v)
    }
    let count = mir.inst_count();
    // Incluye guardas, saltos, stubs y trampolines. Sin crecimiento
    // geométrico de vectores durante la emisión.
    let mut asm = X64Asm::new();
    asm.code = reserved(CODE_PER_INST * count + FIXED_CODE)?;
    asm.patches = reserved(PATCHES_PER_INST * count)?;
    let mut block_offsets = reserved(mir.blocks.len())?;
    block_offsets.resize(mir.blocks.len(), 0usize);
    let mut pc_map = reserved(count)?;
    let mut safepoints = reserved(
        mir.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter(|i| i.is_safepoint)
            .count(),
    )?;

    asm.emit_prologue();

    for block in &mir.blocks {
        block_offsets[block.id as usize] = asm.pos();
        // Si el presupuesto restante es menor que el bloque, delega al
        // intérprete en `block.start_pc` para agotar el presupuesto exacto.
        asm.cmp_r64_imm32(R13, block.budget_cost as i32);
        asm.jcc_to(
            CC_B,
            PatchTarget::Deopt {
                bc_pc: block.start_pc,
                charged: 0,
            },
        );
        let mut emitted_budget = false;
        for inst in &block.insts {
            let native_offset = asm.pos() as u32;
            pc_map.push(PcMapEntry {
                completed_in_block: inst.idx_in_block,
                live_regs_mask: mir.live_regs_mask,
                bc_pc: inst.pc,
                native_offset,
            });
            if inst.is_safepoint {
                // El ensayo sale por el mismo trampolín que una guarda fallida.
                #[cfg(test)]
                if stop == Some(inst.pc) {
                    asm.jmp_to(PatchTarget::Deopt {
                        bc_pc: inst.pc,
                        charged: inst.idx_in_block,
                    });
                }
                safepoints.push(SafepointDesc {
                    bc_pc: inst.pc,
                    native_offset,
                    live_regs_mask: mir.live_regs_mask,
                    budget_charged: inst.idx_in_block,
                });
            }
            asm.emit_inst(inst, block.budget_cost, &mut emitted_budget)?;
        }
        if !emitted_budget {
            asm.sub_r64_imm32(R13, block.budget_cost as i32);
            if let Some(ft) = block.fallthrough
                && ft != block.id + 1
            {
                asm.jmp_to(PatchTarget::Block(ft));
            }
        }
    }

    // Stub común de salida por guardia de tipo o presupuesto insuficiente.
    let deopt_stub_pos = asm.pos();
    asm.sub_rr64(R13, RDX);
    asm.mov_mr_rbx64(OFF_ACC as i32, R12);
    asm.mov_mr_rbx64(OFF_BUDGET as i32, R13);
    asm.mov_mi_rbx32(OFF_EXIT_REASON as i32, EXIT_DEOPT);
    asm.mov_mr_rbx32(OFF_EXIT_PC as i32, EXIT_PC_REG);
    asm.mov_ri32(RAX, EXIT_DEOPT);
    asm.emit_epilogue();

    // Stub común de salida por interrupción cooperativa en back-edge.
    let interrupt_stub_pos = asm.pos();
    asm.mov_mr_rbx64(OFF_ACC as i32, R12);
    asm.mov_mr_rbx64(OFF_BUDGET as i32, R13);
    asm.mov_mi_rbx32(OFF_EXIT_REASON as i32, EXIT_INTERRUPT);
    asm.mov_mr_rbx32(OFF_EXIT_PC as i32, EXIT_PC_REG);
    asm.mov_ri32(RAX, EXIT_INTERRUPT);
    asm.emit_epilogue();

    // Trampolines fríos deduplicados por `(bc_pc, charged)` y `target_pc`.
    // Un PC pertenece a un único bloque, con un único coste previo.
    let mut deopt_tramps = reserved(mir.code_len as usize)?;
    let mut int_tramps = reserved(mir.code_len as usize)?;
    deopt_tramps.resize(mir.code_len as usize, None);
    int_tramps.resize(mir.code_len as usize, None);

    let patch_count = asm.patches.len();
    for i in 0..patch_count {
        let dest = match asm.patches[i].target {
            PatchTarget::Local => continue,
            PatchTarget::Block(bid) => block_offsets[bid as usize],
            PatchTarget::Deopt { bc_pc, charged } => {
                if let Some((pos, prior)) = deopt_tramps[bc_pc as usize] {
                    debug_assert_eq!(prior, charged);
                    pos
                } else {
                    let pos = asm.pos();
                    asm.mov_ri32(EXIT_PC_REG, bc_pc);
                    asm.mov_ri32(RDX, charged);
                    let rel = (deopt_stub_pos as i64) - ((asm.pos() + 5) as i64);
                    let rel32 = i32::try_from(rel).map_err(|_| {
                        JitError::EmitError(String::from("stub deopt fuera de rango"))
                    })?;
                    asm.emit_u8(0xE9);
                    asm.emit_u32(rel32 as u32);
                    deopt_tramps[bc_pc as usize] = Some((pos, charged));
                    pos
                }
            }
            PatchTarget::Interrupt { target_pc } => {
                if let Some(pos) = int_tramps[target_pc as usize] {
                    pos
                } else {
                    let pos = asm.pos();
                    asm.mov_ri32(EXIT_PC_REG, target_pc);
                    let rel = (interrupt_stub_pos as i64) - ((asm.pos() + 5) as i64);
                    let rel32 = i32::try_from(rel).map_err(|_| {
                        JitError::EmitError(String::from("stub interrupt fuera de rango"))
                    })?;
                    asm.emit_u8(0xE9);
                    asm.emit_u32(rel32 as u32);
                    int_tramps[target_pc as usize] = Some(pos);
                    pos
                }
            }
        };
        asm.patch_local(i, dest)?;
    }

    // Validación básica de tamaño del `JitExecState` esperado por este backend.
    debug_assert_eq!(core::mem::size_of::<JitExecState>(), 48);

    if asm.code.capacity() > CODE_PER_INST * count + FIXED_CODE
        || asm.patches.capacity() > PATCHES_PER_INST * count
    {
        return Err(JitError::ScratchBudgetExceeded);
    }
    Ok(CompiledBuffer {
        code: asm.code,
        pc_map,
        safepoints,
        backend: JitBackendKind::BaselineX64,
    })
}

#[test]
fn native_leaf_balances_stack_and_saved_registers() {
    let mut asm = X64Asm::new();
    asm.emit_prologue();
    // RBX, RBP, R12, R13, R14. R15 no se usa en el emisor.
    let saves = [0x53, 0x55, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56];
    assert!(asm.code.starts_with(&saves));
    #[cfg(windows)]
    assert_eq!(&asm.code[8..11], &[0x48, 0x89, 0xcb]);
    #[cfg(not(windows))]
    assert_eq!(&asm.code[8..11], &[0x48, 0x89, 0xfb]);
    let pushes = saves.iter().filter(|&&byte| byte != 0x41).count();
    assert_eq!((8 + 8 * pushes) % 16, 0);
    let end = asm.pos();
    asm.emit_epilogue();
    assert_eq!(
        &asm.code[end..],
        &[0x41, 0x5e, 0x41, 0x5d, 0x41, 0x5c, 0x5d, 0x5b, 0xc3]
    );
}
