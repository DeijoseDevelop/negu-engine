//! Representación intermedia MIR/CFG común para los backends AOT de Negu Engine
//! (`ADR-0032`): lowering desde `VerifiedModule` (`.nbc` v1.2) con análisis de
//! elegibilidad (`Native` vs. `Fallback` al intérprete).
//! Cero dependencias externas y cero `unsafe`.

use std::collections::BTreeSet;

use negu_bytecode::{FunctionDesc, HandlerKind, OperandKind, VerifiedModule, fn_flags, op, spec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackReason {
    Generator,
    Async,
    DerivedCtor,
    UnsupportedOp(u8),
    InvalidBytecode,
}

impl FallbackReason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Generator => "generator",
            Self::Async => "async",
            Self::DerivedCtor => "derived_ctor",
            Self::UnsupportedOp(_) => "unsupported_op",
            Self::InvalidBytecode => "invalid_bytecode",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Generator => String::from("generator"),
            Self::Async => String::from("async"),
            Self::DerivedCtor => String::from("derived_ctor"),
            Self::UnsupportedOp(op) => format!("unsupported_op:0x{op:02x}"),
            Self::InvalidBytecode => String::from("invalid_bytecode"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AotEligibility {
    Native,
    Fallback(FallbackReason),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirOperands {
    None,
    ImmI8(i8),
    Reg(u16),
    RegReg(u16, u16),
    Const(u32),
    Atom(u32),
    AtomAtom(u32, u32),
    FnIdx(u32),
    Upval(u16),
    RegAtom(u16, u32),
    RegAtomFlags(u16, u32, u8),
    RegCount(u16, u16),
    RegRegCount(u16, u16, u16),
    Jump {
        target_pc: u32,
        target_block: u32,
        is_back_edge: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirInst {
    pub pc: u32,
    pub opcode: u8,
    pub wide: bool,
    pub operands: MirOperands,
}

#[derive(Clone, Debug)]
pub struct BasicBlock {
    pub id: u32,
    pub start_pc: u32,
    pub is_handler: bool,
    pub budget_cost: u32,
    pub insts: Vec<MirInst>,
    pub fallthrough: Option<u32>,
}

impl BasicBlock {
    /// Cada PC se cobra una vez aunque se expanda a varias operaciones MIR.
    /// frame_enter paga el PC cero y los saltos que vuelven a él lo vuelven
    /// a pagar únicamente cuando se toman.
    pub fn charged_instructions(&self) -> impl Iterator<Item = (&MirInst, bool)> {
        let mut previous = Some(0);
        self.insts.iter().map(move |inst| {
            let charge = previous != Some(inst.pc);
            previous = Some(inst.pc);
            (inst, charge)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirHandler {
    pub try_start: u32,
    pub try_end: u32,
    pub handler_pc: u32,
    pub handler_block: u32,
    pub catch_reg: u16,
}

#[derive(Clone, Debug)]
pub struct MirFunction {
    pub fn_idx: u32,
    pub arity: u16,
    pub frame_size: u16,
    pub upvalue_count: u16,
    pub flags: u16,
    pub eligibility: AotEligibility,
    pub blocks: Vec<BasicBlock>,
    pub handlers: Vec<MirHandler>,
}

impl MirFunction {
    /// Devuelve el primer manejador `Catch` que cubre `pc`, siguiendo el mismo
    /// orden que `Runner::unwind`.
    pub fn find_catch_handler(&self, pc: u32) -> Option<&MirHandler> {
        self.handlers
            .iter()
            .find(|h| pc >= h.try_start && pc < h.try_end)
    }
}

#[derive(Clone, Debug)]
pub struct MirModule {
    pub entry_fn: u32,
    pub functions: Vec<MirFunction>,
}

impl MirModule {
    pub fn lower(verified: &VerifiedModule) -> Self {
        let mut functions = Vec::with_capacity(verified.functions().len());
        for (idx, fd) in verified.functions().iter().enumerate() {
            functions.push(lower_function(verified, idx as u32, fd));
        }
        Self {
            entry_fn: verified.entry_fn(),
            functions,
        }
    }

    pub fn native_count(&self) -> usize {
        self.functions
            .iter()
            .filter(|f| f.eligibility == AotEligibility::Native)
            .count()
    }
}

fn is_fallback_op(opcode: u8) -> bool {
    matches!(
        opcode,
        op::LD_ARGS
            | op::ENTER_FINALLY
            | op::END_FINALLY
            | op::FOR_IN_INIT
            | op::FOR_IN_NEXT
            | op::FOR_OF_INIT
            | op::FOR_OF_NEXT
            | op::FOR_OF_CLOSE
            | op::LD_NEW_TARGET
            | op::SUPER_CALL
            | op::SUPER_CALL_SPREAD
            | op::YIELD
            | op::AWAIT
            | op::EXPORT_BINDING
            | op::IMPORT_BINDING
    )
}

fn read_u8(code: &[u8], pc: &mut usize) -> Option<u8> {
    let b = *code.get(*pc)?;
    *pc += 1;
    Some(b)
}

fn read_u16_w(code: &[u8], pc: &mut usize, wide: bool) -> Option<u16> {
    if wide {
        let s = code.get(*pc..*pc + 2)?;
        *pc += 2;
        Some(u16::from_le_bytes([s[0], s[1]]))
    } else {
        Some(read_u8(code, pc)? as u16)
    }
}

fn read_u32_w(code: &[u8], pc: &mut usize, wide: bool) -> Option<u32> {
    if wide {
        let s = code.get(*pc..*pc + 4)?;
        *pc += 4;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    } else {
        let s = code.get(*pc..*pc + 2)?;
        *pc += 2;
        Some(u16::from_le_bytes([s[0], s[1]]) as u32)
    }
}

fn read_u32(code: &[u8], pc: &mut usize) -> Option<u32> {
    let s = code.get(*pc..*pc + 4)?;
    *pc += 4;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn is_jump_op(opcode: u8) -> bool {
    matches!(
        opcode,
        op::JMP | op::JMP_FALSE | op::JMP_TRUE | op::JMP_NULLISH
    )
}

fn is_block_terminator(opcode: u8) -> bool {
    matches!(
        opcode,
        op::JMP | op::JMP_FALSE | op::JMP_TRUE | op::JMP_NULLISH | op::RET | op::THROW
    )
}

fn is_unconditional_terminator(opcode: u8) -> bool {
    matches!(opcode, op::JMP | op::RET | op::THROW)
}

fn lower_function(verified: &VerifiedModule, fn_idx: u32, fd: &FunctionDesc) -> MirFunction {
    let base = MirFunction {
        fn_idx,
        arity: fd.arity,
        frame_size: fd.frame_size,
        upvalue_count: fd.upvalue_count,
        flags: fd.flags,
        eligibility: AotEligibility::Native,
        blocks: Vec::new(),
        handlers: Vec::new(),
    };
    if (fd.flags & fn_flags::GENERATOR) != 0 {
        return MirFunction {
            eligibility: AotEligibility::Fallback(FallbackReason::Generator),
            ..base
        };
    }
    if (fd.flags & fn_flags::ASYNC) != 0 {
        return MirFunction {
            eligibility: AotEligibility::Fallback(FallbackReason::Async),
            ..base
        };
    }
    if (fd.flags & fn_flags::DERIVED_CTOR) != 0 {
        return MirFunction {
            eligibility: AotEligibility::Fallback(FallbackReason::DerivedCtor),
            ..base
        };
    }

    let start = fd.code_offset as usize;
    let end = start + fd.code_len as usize;
    let Some(code) = verified.code().get(start..end) else {
        return MirFunction {
            eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
            ..base
        };
    };

    let raw_handlers =
        &verified.exceptions()[fd.exc_start as usize..(fd.exc_start + fd.exc_count) as usize];
    for h in raw_handlers {
        if h.kind == HandlerKind::Finally {
            return MirFunction {
                eligibility: AotEligibility::Fallback(FallbackReason::UnsupportedOp(
                    op::ENTER_FINALLY,
                )),
                ..base
            };
        }
    }

    let mut raw_insts = Vec::new();
    let mut leaders = BTreeSet::new();
    leaders.insert(0u32);
    for h in raw_handlers {
        leaders.insert(h.handler_pc);
    }

    let mut pc = 0usize;
    while pc < code.len() {
        let inst_pc = pc as u32;
        let Some(first) = read_u8(code, &mut pc) else {
            return MirFunction {
                eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                ..base
            };
        };
        let (opcode, wide) = if first == op::WIDE {
            let Some(next) = read_u8(code, &mut pc) else {
                return MirFunction {
                    eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                    ..base
                };
            };
            (next, true)
        } else {
            (first, false)
        };
        if is_fallback_op(opcode) {
            return MirFunction {
                eligibility: AotEligibility::Fallback(FallbackReason::UnsupportedOp(opcode)),
                ..base
            };
        }
        let Some(op_spec) = spec(opcode) else {
            return MirFunction {
                eligibility: AotEligibility::Fallback(FallbackReason::UnsupportedOp(opcode)),
                ..base
            };
        };
        // Un solo cargo de presupuesto por PC aunque el salto genere dos operaciones MIR.
        let mut opcode = match opcode {
            op::ADD_I8 => op::ADD,
            op::SUB_I8 => op::SUB,
            op::MUL_I8 => op::MUL,
            op::REM_I8 => op::REM,
            other => other,
        };
        let operands = match op_spec.operands {
            [OperandKind::Reg, OperandKind::JumpTarget] => {
                let (Some(r), Some(target_pc)) =
                    (read_u16_w(code, &mut pc, wide), read_u32(code, &mut pc))
                else {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                };
                let cmp = match opcode {
                    op::LT_JMP_FALSE => op::LT,
                    op::LE_JMP_FALSE => op::LE,
                    op::GT_JMP_FALSE => op::GT,
                    _ => op::GE,
                };
                raw_insts.push(MirInst {
                    pc: inst_pc,
                    opcode: cmp,
                    wide,
                    operands: MirOperands::Reg(r),
                });
                leaders.insert(target_pc);
                opcode = op::JMP_FALSE;
                MirOperands::Jump {
                    target_pc,
                    target_block: 0,
                    is_back_edge: target_pc <= inst_pc,
                }
            }
            [] => MirOperands::None,
            [OperandKind::ImmI8] => match read_u8(code, &mut pc) {
                Some(b) => MirOperands::ImmI8(b as i8),
                None => {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                }
            },
            [OperandKind::Reg] => match read_u16_w(code, &mut pc, wide) {
                Some(r) => MirOperands::Reg(r),
                None => {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                }
            },
            [OperandKind::Reg, OperandKind::Reg] => {
                match (
                    read_u16_w(code, &mut pc, wide),
                    read_u16_w(code, &mut pc, wide),
                ) {
                    (Some(a), Some(b)) => MirOperands::RegReg(a, b),
                    _ => {
                        return MirFunction {
                            eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                            ..base
                        };
                    }
                }
            }
            [OperandKind::ConstIdx] => match read_u32_w(code, &mut pc, wide) {
                Some(k) => MirOperands::Const(k),
                None => {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                }
            },
            [OperandKind::AtomIdx] => match read_u32_w(code, &mut pc, wide) {
                Some(a) => MirOperands::Atom(a),
                None => {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                }
            },
            [OperandKind::AtomIdx, OperandKind::AtomIdx] => {
                match (
                    read_u32_w(code, &mut pc, wide),
                    read_u32_w(code, &mut pc, wide),
                ) {
                    (Some(a), Some(b)) => MirOperands::AtomAtom(a, b),
                    _ => {
                        return MirFunction {
                            eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                            ..base
                        };
                    }
                }
            }
            [OperandKind::FnIdx] => match read_u32_w(code, &mut pc, wide) {
                Some(f) => MirOperands::FnIdx(f),
                None => {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                }
            },
            [OperandKind::UpvalIdx] => match read_u16_w(code, &mut pc, wide) {
                Some(u) => MirOperands::Upval(u),
                None => {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                }
            },
            [OperandKind::Reg, OperandKind::AtomIdx] => {
                match (
                    read_u16_w(code, &mut pc, wide),
                    read_u32_w(code, &mut pc, wide),
                ) {
                    (Some(r), Some(a)) => MirOperands::RegAtom(r, a),
                    _ => {
                        return MirFunction {
                            eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                            ..base
                        };
                    }
                }
            }
            [OperandKind::Reg, OperandKind::AtomIdx, OperandKind::FlagsU8] => {
                match (
                    read_u16_w(code, &mut pc, wide),
                    read_u32_w(code, &mut pc, wide),
                    read_u8(code, &mut pc),
                ) {
                    (Some(r), Some(a), Some(fl)) => MirOperands::RegAtomFlags(r, a, fl),
                    _ => {
                        return MirFunction {
                            eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                            ..base
                        };
                    }
                }
            }
            [OperandKind::Reg, OperandKind::Count] => {
                match (
                    read_u16_w(code, &mut pc, wide),
                    read_u16_w(code, &mut pc, wide),
                ) {
                    (Some(r), Some(c)) => MirOperands::RegCount(r, c),
                    _ => {
                        return MirFunction {
                            eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                            ..base
                        };
                    }
                }
            }
            [OperandKind::Reg, OperandKind::Reg, OperandKind::Count] => {
                match (
                    read_u16_w(code, &mut pc, wide),
                    read_u16_w(code, &mut pc, wide),
                    read_u16_w(code, &mut pc, wide),
                ) {
                    (Some(r1), Some(r2), Some(c)) => MirOperands::RegRegCount(r1, r2, c),
                    _ => {
                        return MirFunction {
                            eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                            ..base
                        };
                    }
                }
            }
            [OperandKind::JumpTarget] => match read_u32(code, &mut pc) {
                Some(target_pc) => {
                    leaders.insert(target_pc);
                    MirOperands::Jump {
                        target_pc,
                        target_block: 0,
                        is_back_edge: target_pc <= inst_pc,
                    }
                }
                None => {
                    return MirFunction {
                        eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                        ..base
                    };
                }
            },
            _ => {
                return MirFunction {
                    eligibility: AotEligibility::Fallback(FallbackReason::UnsupportedOp(opcode)),
                    ..base
                };
            }
        };
        if is_block_terminator(opcode) && pc < code.len() {
            leaders.insert(pc as u32);
        }
        raw_insts.push(MirInst {
            pc: inst_pc,
            opcode,
            wide,
            operands,
        });
    }

    let handler_pcs: BTreeSet<u32> = raw_handlers.iter().map(|h| h.handler_pc).collect();
    let leader_vec: Vec<u32> = leaders
        .into_iter()
        .filter(|&l| (l as usize) < code.len())
        .collect();
    let block_of = |target_pc: u32| -> Option<u32> {
        leader_vec
            .binary_search(&target_pc)
            .ok()
            .map(|idx| idx as u32)
    };

    let mut blocks: Vec<BasicBlock> = leader_vec
        .iter()
        .enumerate()
        .map(|(i, &start_pc)| BasicBlock {
            id: i as u32,
            start_pc,
            is_handler: handler_pcs.contains(&start_pc),
            budget_cost: 0,
            insts: Vec::new(),
            fallthrough: None,
        })
        .collect();

    let mut cur_blk = 0usize;
    for mut inst in raw_insts {
        while cur_blk + 1 < blocks.len() && inst.pc >= blocks[cur_blk + 1].start_pc {
            cur_blk += 1;
        }
        if is_jump_op(inst.opcode)
            && let MirOperands::Jump {
                target_pc,
                target_block,
                ..
            } = &mut inst.operands
        {
            if let Some(bid) = block_of(*target_pc) {
                *target_block = bid;
            } else {
                return MirFunction {
                    eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                    ..base
                };
            }
        }
        if blocks[cur_blk]
            .insts
            .last()
            .is_none_or(|prev| prev.pc != inst.pc)
        {
            blocks[cur_blk].budget_cost = blocks[cur_blk].budget_cost.saturating_add(1);
        }
        blocks[cur_blk].insts.push(inst);
    }

    for i in 0..blocks.len() {
        let ends_uncond = blocks[i]
            .insts
            .last()
            .is_some_and(|inst| is_unconditional_terminator(inst.opcode));
        if !ends_uncond && i + 1 < blocks.len() {
            blocks[i].fallthrough = Some((i + 1) as u32);
        }
    }

    let mut handlers = Vec::with_capacity(raw_handlers.len());
    for h in raw_handlers {
        let Some(handler_block) = block_of(h.handler_pc) else {
            return MirFunction {
                eligibility: AotEligibility::Fallback(FallbackReason::InvalidBytecode),
                ..base
            };
        };
        handlers.push(MirHandler {
            try_start: h.try_start,
            try_end: h.try_end,
            handler_pc: h.handler_pc,
            handler_block,
            catch_reg: h.catch_reg,
        });
    }

    MirFunction {
        eligibility: AotEligibility::Native,
        blocks,
        handlers,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use negu_compiler::{CompileOptions, compile_and_verify};
    use std::fs;
    use std::path::Path;

    #[test]
    fn lowers_all_eight_workloads_as_native_eligible() {
        let workloads_dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../benchmarks/workloads");
        for name in [
            "startup.js",
            "fibonacci.js",
            "arithmetic-loop.js",
            "string-build.js",
            "array-ops.js",
            "object-shapes.js",
            "closures.js",
            "app-bundle.js",
        ] {
            let src = fs::read_to_string(workloads_dir.join(name)).unwrap();
            let verified = compile_and_verify(&src, CompileOptions { emit_debug: false }).unwrap();
            let mir = MirModule::lower(&verified);
            assert!(!mir.functions.is_empty(), "{name}: módulo vacío");
            assert_eq!(
                mir.native_count(),
                mir.functions.len(),
                "{name}: alguna función cayó en fallback: {:?}",
                mir.functions
                    .iter()
                    .filter(|f| f.eligibility != AotEligibility::Native)
                    .map(|f| (f.fn_idx, f.eligibility))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn marks_generators_async_and_finally_as_fallback() {
        for src in [
            "function* g() { yield 1; }",
            "async function f() { return await 1; }",
            "try { 1; } finally { 2; }",
        ] {
            let verified = compile_and_verify(src, CompileOptions { emit_debug: false }).unwrap();
            let mir = MirModule::lower(&verified);
            assert!(
                mir.functions
                    .iter()
                    .any(|f| f.eligibility != AotEligibility::Native),
                "se esperaba fallback en: {src}"
            );
        }
    }
}
