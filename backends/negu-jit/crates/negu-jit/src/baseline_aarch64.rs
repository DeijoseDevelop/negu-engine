//! Hoja AAPCS64 sin pila ni llamadas. x0 conserva el estado, x1 las ranuras,
//! x2 el acumulador, x3 la cuota, w4 el PC y x9 la etiqueta Int32.
//! x5..x8 son temporales. Ninguna guarda modifica la entrada antes de salir.
use crate::{JitError, abi::*};
use negu_bytecode::op;
use negu_jit_mir::{JitInst, JitMirFunction, JitOperands};

const EQ: u32 = 0;
const NE: u32 = 1;
const MI: u32 = 4;
const VS: u32 = 6;
const GE: u32 = 10;
const LT: u32 = 11;
const GT: u32 = 12;
const LE: u32 = 13;

enum Target {
    Block(u32),
    Exit(u32),
}
struct Asm {
    code: Vec<u8>,
    patches: Vec<(usize, Target)>,
}

fn reserved<T>(count: usize) -> Result<Vec<T>, JitError> {
    let mut v = Vec::new();
    v.try_reserve_exact(count)
        .map_err(|_| JitError::MemoryAllocFailed)?;
    Ok(v)
}

// Incluye espacio para todas las guardas, ramas y descriptores por instrucción.
const CODE: usize = 512;
const PATCHES: usize = 16;
pub(crate) fn scratch_bound(len: usize) -> usize {
    let per = negu_jit_mir::MIR_BYTES_PER_INPUT
        + CODE
        + PATCHES * size_of::<(usize, Target)>()
        + size_of::<usize>()
        + size_of::<PcMapEntry>()
        + size_of::<SafepointDesc>();
    len.saturating_mul(per).saturating_add(512)
}

impl Asm {
    fn word(&mut self, bits: u32) {
        self.code.extend(bits.to_le_bytes());
    }
    fn imm(&mut self, reg: u32, value: u64) {
        for chunk in 0..4 {
            let half = ((value >> (16 * chunk)) & 0xffff) as u32;
            if chunk == 0 || half != 0 {
                let op = if chunk == 0 { 0xd2800000 } else { 0xf2800000 }; // MOVZ / MOVK
                self.word(op | chunk << 21 | half << 5 | reg);
            }
        }
    }
    fn load(&mut self, dst: u32, slot: u16) {
        self.word(0xf9400020 | u32::from(slot) << 10 | dst);
    }
    fn store(&mut self, slot: u16, src: u32) {
        self.word(0xf9000020 | u32::from(slot) << 10 | src);
    }
    fn branch(&mut self, target: Target) {
        self.patches.push((self.code.len(), target));
        self.word(0x14000000);
    }
    fn skip(&mut self, cc: u32) -> usize {
        let pos = self.code.len();
        self.word(0x54000000 | cc);
        pos
    }
    // Solo saltos cortos dentro de una misma instrucción MIR.
    fn bind(&mut self, pos: usize) {
        let delta = (self.code.len() - pos) / 4;
        assert!(delta < 1 << 18);
        let word = 0x54000000 | ((delta as u32) << 5) | u32::from(self.code[pos] & 15);
        self.code[pos..pos + 4].copy_from_slice(&word.to_le_bytes());
    }
    fn reject_if(&mut self, cc: u32) {
        let ok = self.skip(cc ^ 1);
        self.branch(Target::Exit(EXIT_DEOPT));
        self.bind(ok);
    }
    fn int(&mut self, reg: u32) {
        self.word(0xca090008 | reg << 5); // eor x8,xN,x9
        self.word(0xd360fd08); // lsr x8,x8,#32
        self.word(0xf100011f); // cmp x8,#0
        self.reject_if(NE);
    }
    fn boxed(&mut self) {
        self.word(0x2a0703e7); // mov w7,w7
        self.word(0xaa070122); // orr x2,x9,x7
    }
    fn boolean(&mut self, cc: u32) {
        self.imm(5, VAL_TRUE);
        self.imm(6, VAL_FALSE);
        self.word(0x9a8600a2 | cc << 12); // csel x2,x5,x6,cc
    }
    fn compare(&mut self, opcode: u8) {
        self.int(5);
        self.int(2);
        self.word(0x6b0200bf); // cmp w5,w2
        self.boolean(match opcode {
            op::LT | op::LT_JMP_FALSE => LT,
            op::LE | op::LE_JMP_FALSE => LE,
            op::GE | op::GE_JMP_FALSE => GE,
            op::GT | op::GT_JMP_FALSE => GT,
            op::EQ | op::STRICT_EQ => EQ,
            _ => NE,
        });
    }
    fn truth(&mut self) {
        // Banderas finales: NE para verdadero, EQ para falso.
        let mut done = [0; 4];
        for (i, v) in [VAL_NULL, VAL_UNDEFINED, VAL_FALSE, VAL_TRUE]
            .into_iter()
            .enumerate()
        {
            self.imm(5, v);
            self.word(0xeb05005f); // cmp x2,x5
            if v == VAL_TRUE {
                let other = self.skip(NE);
                self.word(0xf100013f); // cmp x9,#0
                done[i] = self.skip(NE);
                self.bind(other);
            } else {
                done[i] = self.skip(EQ);
            }
        }
        self.int(2);
        self.word(0x7100005f); // cmp w2,#0
        for pos in done {
            self.bind(pos);
        }
    }
    fn jump(&mut self, block: u32, pc: u32, back: bool, cond: Option<u32>) {
        self.charge();
        let skip = cond.map(|cc| self.skip(cc ^ 1));
        if back {
            self.imm(4, u64::from(pc));
            self.word(0xf9401008); // ldr x8,[x0,#32]
            self.word(0xf100011f); // cmp x8,#0
            let absent = self.skip(EQ);
            self.word(0x08dffd08); // ldarb w8,[x8]
            self.word(0x7100011f); // cmp w8,#0
            let clear = self.skip(EQ);
            self.branch(Target::Exit(EXIT_INTERRUPT));
            self.bind(clear);
            self.bind(absent);
        }
        self.branch(Target::Block(block));
        if let Some(pos) = skip {
            self.bind(pos);
        }
    }
    fn charge(&mut self) {
        self.word(0xd1000463); // sub x3,x3,#1
    }

    fn arithmetic(&mut self, opcode: u8) {
        match opcode {
            op::ADD | op::ADD_I8 | op::SUB | op::SUB_I8 => {
                if matches!(opcode, op::ADD | op::ADD_I8) {
                    self.word(0x2b0600a7); // adds w7,w5,w6
                } else {
                    self.word(0x6b0600a7); // subs w7,w5,w6
                }
                self.reject_if(VS);
            }
            op::MUL | op::MUL_I8 => {
                self.word(0x9b267ca7); // smull x7,w5,w6
                self.word(0xeb27c0ff); // cmp x7,w7,sxtw
                self.reject_if(NE);
                self.word(0x710000ff); // cmp w7,#0
                let nonzero = self.skip(NE);
                self.word(0x4a0600a8); // eor w8,w5,w6
                self.word(0x7100011f); // cmp w8,#0
                self.reject_if(MI);
                self.bind(nonzero);
            }
            op::DIV | op::REM | op::REM_I8 => {
                self.word(0x710000df); // cmp w6,#0
                self.reject_if(EQ);
                self.word(0x93407ca5); // sxtw x5,w5
                self.word(0x93407cc6); // sxtw x6,w6
                self.word(0x9ac60ca7); // sdiv x7,x5,x6
                self.word(0x9b0694e8); // msub x8,x7,x6,x5
                if opcode == op::DIV {
                    self.word(0xf100011f); // cmp x8,#0
                    self.reject_if(NE);
                    self.word(0xeb27c0ff); // cmp x7,w7,sxtw
                    self.reject_if(NE);
                    self.word(0x710000ff); // cmp w7,#0
                    let nonzero = self.skip(NE);
                    self.word(0x710000df); // cmp w6,#0
                    self.reject_if(MI);
                    self.bind(nonzero);
                } else {
                    self.word(0x2a0803e7); // mov w7,w8
                    self.word(0x710000ff); // cmp w7,#0
                    let nonzero = self.skip(NE);
                    self.word(0x710000bf); // cmp w5,#0
                    self.reject_if(MI);
                    self.bind(nonzero);
                }
            }
            op::BIT_AND => {
                self.word(0x0a0600a7); // and w7,w5,w6
            }
            op::BIT_OR => {
                self.word(0x2a0600a7); // orr w7,w5,w6
            }
            op::BIT_XOR => {
                self.word(0x4a0600a7); // eor w7,w5,w6
            }
            op::SHL => {
                self.word(0x1ac620a7); // lslv w7,w5,w6
            }
            op::SHR => {
                self.word(0x1ac628a7); // asrv w7,w5,w6
            }
            op::USHR => {
                self.word(0x1ac624a7); // lsrv w7,w5,w6
                self.word(0x710000ff); // cmp w7,#0
                self.reject_if(MI);
            }
            _ => unreachable!(),
        }
        self.boxed();
    }
    fn inst(&mut self, i: &JitInst) -> Result<(), JitError> {
        use JitOperands as O;
        let opcode = i.opcode;
        match (opcode, i.operands) {
            (op::LD_UNDEF, _) => self.imm(2, VAL_UNDEFINED),
            (op::LD_NULL, _) => self.imm(2, VAL_NULL),
            (op::LD_TRUE, _) => self.imm(2, VAL_TRUE),
            (op::LD_FALSE, _) => self.imm(2, VAL_FALSE),
            (op::LD_UNINIT, _) => self.imm(2, VAL_UNINIT),
            (op::LDI8, O::ImmI8(v)) => self.imm(2, TAG_INT32 | v as i32 as u32 as u64),
            (op::LDK, O::ConstBits(bits)) => self.imm(2, bits),
            (op::LDA, O::Reg(r)) => self.load(2, r),
            (op::STA, O::Reg(r)) => self.store(r, 2),
            (op::MOV, O::RegReg(dst, src)) => {
                self.load(5, src);
                self.store(dst, 5);
            }
            (op::CHECK_TDZ, O::Reg(r)) => {
                self.load(5, r);
                self.imm(6, VAL_UNINIT);
                self.word(0xeb0600bf); // cmp x5,x6
                self.reject_if(EQ);
            }
            (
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
                | op::USHR,
                O::Reg(r),
            ) => {
                self.load(5, r);
                self.int(5);
                self.int(2);
                self.word(0x2a0203e6); // mov w6,w2
                self.arithmetic(opcode);
            }
            (op::ADD_I8 | op::SUB_I8 | op::MUL_I8 | op::REM_I8, O::ImmI8(v)) => {
                self.int(2);
                self.word(0x2a0203e5); // mov w5,w2
                self.imm(6, v as i32 as u32 as u64);
                self.arithmetic(opcode);
            }
            (op::INC | op::DEC, O::Reg(r)) => {
                self.int(2);
                if opcode == op::INC {
                    self.word(0x31000447); // adds w7,w2,#1
                } else {
                    self.word(0x71000447); // subs w7,w2,#1
                }
                self.reject_if(VS);
                self.store(r, 2);
                self.boxed();
            }
            (op::NEG, _) => {
                self.int(2);
                self.word(0x6b0203e7); // negs w7,w2
                self.reject_if(EQ);
                self.reject_if(VS);
                self.boxed();
            }
            (op::POS, _) => self.int(2),
            (op::BIT_NOT, _) => {
                self.int(2);
                self.word(0x2a2203e7); // mvn w7,w2
                self.boxed();
            }
            (op::LOG_NOT, _) => {
                self.truth();
                self.boolean(EQ);
            }
            (
                op::LT | op::LE | op::GT | op::GE | op::EQ | op::NE | op::STRICT_EQ | op::STRICT_NE,
                O::Reg(r),
            ) => {
                self.load(5, r);
                self.compare(opcode);
            }
            (
                _,
                O::RegJump {
                    reg,
                    target_pc,
                    target_block,
                    is_back_edge,
                },
            ) => {
                self.load(5, reg);
                self.compare(opcode);
                self.imm(5, VAL_FALSE);
                self.word(0xeb05005f); // cmp x2,x5
                self.jump(target_block, target_pc, is_back_edge, Some(EQ));
                return Ok(());
            }
            (
                _,
                O::Jump {
                    target_pc,
                    target_block,
                    is_back_edge,
                },
            ) => {
                let cond = match opcode {
                    op::JMP => None,
                    op::JMP_NULLISH => {
                        self.imm(5, VAL_NULL);
                        self.word(0xeb05005f); // cmp x2,x5
                        let null = self.skip(EQ);
                        self.imm(5, VAL_UNDEFINED);
                        self.word(0xeb05005f); // cmp x2,x5
                        self.bind(null);
                        Some(NE)
                    }
                    _ => {
                        self.truth();
                        Some(if opcode == op::JMP_TRUE { NE } else { EQ })
                    }
                };
                self.jump(target_block, target_pc, is_back_edge, cond);
                return Ok(());
            }
            (op::RET, _) => {
                self.charge();
                self.branch(Target::Exit(EXIT_RETURN));
                return Ok(());
            }
            _ => {
                return Err(JitError::EmitError(format!(
                    "MIR AArch64 inválida en {}",
                    i.pc
                )));
            }
        }
        self.charge();
        Ok(())
    }
}

pub(crate) fn compile(mir: &JitMirFunction) -> Result<CompiledBuffer, JitError> {
    emit_function(mir, None)
}

pub(crate) fn emit_function(
    mir: &JitMirFunction,
    stop: Option<u32>,
) -> Result<CompiledBuffer, JitError> {
    mir.validate().map_err(JitError::Ineligible)?;
    let n = mir.inst_count();
    let mut a = Asm {
        code: reserved(n * CODE + 512)?,
        patches: reserved(n * PATCHES)?,
    };
    let mut blocks = reserved(mir.blocks.len())?;
    blocks.resize(mir.blocks.len(), 0);
    let mut pc_map = reserved(n)?;
    let mut safepoints = reserved(n)?;
    a.word(0xd503245f); // bti c
    a.word(0xf9400001); // ldr x1,[x0]
    a.word(0xa9410c02); // ldp x2,x3,[x0,#16]
    a.imm(9, TAG_INT32);
    for block in &mir.blocks {
        blocks[block.id as usize] = a.code.len();
        a.imm(4, block.start_pc.into());
        a.imm(5, block.budget_cost.into());
        a.word(0xeb05007f); // cmp x3,x5
        a.reject_if(3); // LO, cuota insuficiente al inicio del bloque
        for i in &block.insts {
            let native_offset = a.code.len() as u32;
            pc_map.push(PcMapEntry {
                native_offset,
                bc_pc: i.pc,
                completed_in_block: i.idx_in_block,
                live_regs_mask: mir.live_regs_mask,
            });
            a.imm(4, i.pc.into());
            if i.is_safepoint {
                safepoints.push(SafepointDesc {
                    native_offset,
                    bc_pc: i.pc,
                    budget_charged: i.idx_in_block,
                    live_regs_mask: mir.live_regs_mask,
                });
                if stop == Some(i.pc) {
                    a.branch(Target::Exit(EXIT_DEOPT));
                }
            }
            a.inst(i)?;
        }
        if let Some(ft) = block.fallthrough
            && ft != block.id + 1
        {
            a.branch(Target::Block(ft));
        }
    }
    let mut exits = [0; 3];
    for reason in [EXIT_RETURN, EXIT_DEOPT, EXIT_INTERRUPT] {
        exits[reason as usize] = a.code.len();
        a.imm(5, reason.into());
        a.word(0xa9010c02); // stp x2,x3,[x0,#16]
        a.word(0x29051005); // stp w5,w4,[x0,#40]
        a.word(0x2a0503e0); // mov w0,w5
        a.word(0xd65f03c0); // ret
    }
    for (pos, target) in a.patches {
        let dest = match target {
            Target::Block(id) => blocks[id as usize],
            Target::Exit(id) => exits[id as usize],
        };
        let delta = (dest as i64 - pos as i64) / 4;
        if !(-(1 << 25)..1 << 25).contains(&delta) {
            return Err(JitError::EmitError("salto AArch64 fuera de rango".into()));
        }
        let word = 0x14000000 | (delta as u32 & 0x03ffffff);
        a.code[pos..pos + 4].copy_from_slice(&word.to_le_bytes());
    }
    Ok(CompiledBuffer {
        code: a.code,
        pc_map,
        safepoints,
        backend: JitBackendKind::BaselineAarch64,
    })
}
