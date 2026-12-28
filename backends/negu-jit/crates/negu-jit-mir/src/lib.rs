//! Representación intermedia MIR/CFG por función para el piloto T2 de Negu
//! Engine (`ADR-0080`, `ADR-0081`): lowering incremental desde
//! `VerifiedModule` (`.nbc` v1.2) sin recorrer el módulo completo.
//! Cero dependencias externas y cero `unsafe`.

use std::collections::BTreeMap;

use negu_bytecode::{Constant, OperandKind, VerifiedModule, fn_flags, op, spec};
use negu_runtime::Value;

/// Límite máximo duro de registros por función en el piloto (`u64` live mask).
pub const HARD_MAX_FN_REGS: u16 = 64;

/// Límites por función fijados para el piloto T2 (`ADR-0080`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JitLimits {
    pub max_fn_bytecode_bytes: u32,
    pub max_fn_regs: u16,
}

impl Default for JitLimits {
    fn default() -> Self {
        Self {
            max_fn_bytecode_bytes: 4096,
            max_fn_regs: HARD_MAX_FN_REGS,
        }
    }
}

/// Motivo exacto por el cual una función queda en el intérprete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IneligibleReason {
    MemoryAllocFailed,
    FunctionOutOfRange,
    Generator,
    Async,
    DerivedCtor,
    UsesArguments,
    HasUpvalues,
    HasExceptionHandlers,
    BytecodeTooLarge { len: u32, max: u32 },
    FrameTooLarge { regs: u16, max: u16 },
    UnsupportedConstant { const_idx: u32 },
    UnsupportedOpcode(u8),
    InvalidBytecode,
}

impl IneligibleReason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::MemoryAllocFailed => "memory_alloc_failed",
            Self::FunctionOutOfRange => "function_out_of_range",
            Self::Generator => "generator",
            Self::Async => "async",
            Self::DerivedCtor => "derived_ctor",
            Self::UsesArguments => "uses_arguments",
            Self::HasUpvalues => "has_upvalues",
            Self::HasExceptionHandlers => "has_exception_handlers",
            Self::BytecodeTooLarge { .. } => "bytecode_too_large",
            Self::FrameTooLarge { .. } => "frame_too_large",
            Self::UnsupportedConstant { .. } => "unsupported_constant",
            Self::UnsupportedOpcode(_) => "unsupported_opcode",
            Self::InvalidBytecode => "invalid_bytecode",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::BytecodeTooLarge { len, max } => format!("bytecode_too_large:{len}>{max}"),
            Self::FrameTooLarge { regs, max } => format!("frame_too_large:{regs}>{max}"),
            Self::UnsupportedConstant { const_idx } => {
                format!("unsupported_constant:{const_idx}")
            }
            Self::UnsupportedOpcode(opcode) => format!("unsupported_opcode:0x{opcode:02x}"),
            other => String::from(other.code()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JitEligibility {
    Eligible,
    Ineligible(IneligibleReason),
}

/// Operandos normalizados de una instrucción del subconjunto piloto T2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JitOperands {
    None,
    ImmI8(i8),
    Reg(u16),
    RegReg(u16, u16),
    ConstBits(u64),
    Jump {
        target_pc: u32,
        target_block: u32,
        is_back_edge: bool,
    },
    RegJump {
        reg: u16,
        target_pc: u32,
        target_block: u32,
        is_back_edge: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JitInst {
    pub pc: u32,
    pub next_pc: u32,
    pub opcode: u8,
    pub wide: bool,
    pub idx_in_block: u32,
    pub operands: JitOperands,
    pub is_safepoint: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JitBlock {
    pub id: u32,
    pub start_pc: u32,
    pub end_pc: u32,
    pub budget_cost: u32,
    pub is_loop_header: bool,
    pub insts: Vec<JitInst>,
    pub fallthrough: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct JitMirFunction {
    pub fn_idx: u32,
    pub arity: u16,
    pub frame_size: u16,
    pub flags: u16,
    pub code_len: u32,
    pub eligibility: JitEligibility,
    pub blocks: Vec<JitBlock>,
    pub pc_to_block: Vec<Option<u32>>,
    pub live_regs_mask: u64,
}

impl JitMirFunction {
    fn ineligible(
        fn_idx: u32,
        arity: u16,
        frame_size: u16,
        flags: u16,
        code_len: u32,
        reason: IneligibleReason,
    ) -> Self {
        Self {
            fn_idx,
            arity,
            frame_size,
            flags,
            code_len,
            eligibility: JitEligibility::Ineligible(reason),
            blocks: Vec::new(),
            pc_to_block: Vec::new(),
            live_regs_mask: 0,
        }
    }

    /// Comprueba los invariantes estructurales antes de emitir código nativo.
    pub fn validate(&self) -> Result<(), IneligibleReason> {
        match self.eligibility {
            JitEligibility::Ineligible(reason) => return Err(reason),
            JitEligibility::Eligible => {}
        }
        if self.frame_size > HARD_MAX_FN_REGS {
            return Err(IneligibleReason::FrameTooLarge {
                regs: self.frame_size,
                max: HARD_MAX_FN_REGS,
            });
        }
        if self.blocks.is_empty() {
            return Err(IneligibleReason::InvalidBytecode);
        }
        let block_count = self.blocks.len();
        for (expected_id, block) in self.blocks.iter().enumerate() {
            if block.id as usize != expected_id || block.insts.is_empty() {
                return Err(IneligibleReason::InvalidBytecode);
            }
            let Ok(inst_count) = u32::try_from(block.insts.len()) else {
                return Err(IneligibleReason::InvalidBytecode);
            };
            if block.budget_cost != inst_count {
                return Err(IneligibleReason::InvalidBytecode);
            }
            if let Some(ft) = block.fallthrough
                && (ft as usize) >= block_count
            {
                return Err(IneligibleReason::InvalidBytecode);
            }
            for (i, inst) in block.insts.iter().enumerate() {
                if inst.idx_in_block as usize != i {
                    return Err(IneligibleReason::InvalidBytecode);
                }
                if !is_supported_opcode(inst.opcode) {
                    return Err(IneligibleReason::UnsupportedOpcode(inst.opcode));
                }
                match inst.operands {
                    JitOperands::Reg(r) => {
                        if r >= self.frame_size {
                            return Err(IneligibleReason::InvalidBytecode);
                        }
                    }
                    JitOperands::RegReg(a, b) => {
                        if a >= self.frame_size || b >= self.frame_size {
                            return Err(IneligibleReason::InvalidBytecode);
                        }
                    }
                    JitOperands::Jump { target_block, .. } => {
                        if (target_block as usize) >= block_count {
                            return Err(IneligibleReason::InvalidBytecode);
                        }
                    }
                    JitOperands::RegJump {
                        reg, target_block, ..
                    } => {
                        if reg >= self.frame_size || (target_block as usize) >= block_count {
                            return Err(IneligibleReason::InvalidBytecode);
                        }
                    }
                    JitOperands::None | JitOperands::ImmI8(_) | JitOperands::ConstBits(_) => {}
                }
            }
        }
        Ok(())
    }

    pub fn inst_count(&self) -> usize {
        self.blocks.iter().map(|b| b.insts.len()).sum()
    }
}

/// Informe agregado de elegibilidad para todas las funciones de un módulo.
#[derive(Clone, Debug)]
pub struct ModuleEligibilityReport {
    pub total_fns: usize,
    pub eligible_fns: usize,
    pub ineligible_fns: usize,
    pub by_reason: BTreeMap<String, usize>,
    pub per_fn: Vec<(u32, JitEligibility)>,
}

impl ModuleEligibilityReport {
    pub fn eligible_percent(&self) -> f64 {
        if self.total_fns == 0 {
            0.0
        } else {
            (self.eligible_fns as f64) * 100.0 / (self.total_fns as f64)
        }
    }
}

#[inline]
pub const fn is_supported_opcode(opcode: u8) -> bool {
    matches!(
        opcode,
        op::LD_UNDEF
            | op::LD_NULL
            | op::LD_TRUE
            | op::LD_FALSE
            | op::LD_UNINIT
            | op::LDI8
            | op::LDK
            | op::LDA
            | op::STA
            | op::MOV
            | op::CHECK_TDZ
            | op::ADD
            | op::SUB
            | op::MUL
            | op::DIV
            | op::REM
            | op::ADD_I8
            | op::SUB_I8
            | op::MUL_I8
            | op::REM_I8
            | op::INC
            | op::DEC
            | op::NEG
            | op::POS
            | op::BIT_AND
            | op::BIT_OR
            | op::BIT_XOR
            | op::SHL
            | op::SHR
            | op::USHR
            | op::BIT_NOT
            | op::LOG_NOT
            | op::LT
            | op::LE
            | op::GT
            | op::GE
            | op::EQ
            | op::NE
            | op::STRICT_EQ
            | op::STRICT_NE
            | op::JMP
            | op::JMP_FALSE
            | op::JMP_TRUE
            | op::JMP_NULLISH
            | op::LT_JMP_FALSE
            | op::LE_JMP_FALSE
            | op::GT_JMP_FALSE
            | op::GE_JMP_FALSE
            | op::RET
    )
}

#[inline]
const fn is_branch_or_terminator(opcode: u8) -> bool {
    matches!(
        opcode,
        op::JMP
            | op::JMP_FALSE
            | op::JMP_TRUE
            | op::JMP_NULLISH
            | op::LT_JMP_FALSE
            | op::LE_JMP_FALSE
            | op::GT_JMP_FALSE
            | op::GE_JMP_FALSE
            | op::RET
    )
}

#[inline]
const fn is_uncond_terminator(opcode: u8) -> bool {
    matches!(opcode, op::JMP | op::RET)
}

#[inline]
const fn is_guarded_op(opcode: u8) -> bool {
    matches!(
        opcode,
        op::CHECK_TDZ
            | op::ADD
            | op::SUB
            | op::MUL
            | op::DIV
            | op::REM
            | op::ADD_I8
            | op::SUB_I8
            | op::MUL_I8
            | op::REM_I8
            | op::INC
            | op::DEC
            | op::NEG
            | op::POS
            | op::BIT_AND
            | op::BIT_OR
            | op::BIT_XOR
            | op::SHL
            | op::SHR
            | op::USHR
            | op::BIT_NOT
            | op::LOG_NOT
            | op::LT
            | op::LE
            | op::GT
            | op::GE
            | op::EQ
            | op::NE
            | op::STRICT_EQ
            | op::STRICT_NE
            | op::JMP_FALSE
            | op::JMP_TRUE
            | op::LT_JMP_FALSE
            | op::LE_JMP_FALSE
            | op::GT_JMP_FALSE
            | op::GE_JMP_FALSE
    )
}

#[inline]
fn inline_const_bits(c: Constant) -> Option<u64> {
    match c {
        Constant::Undefined => Some(Value::UNDEFINED.raw_bits()),
        Constant::Null => Some(Value::NULL.raw_bits()),
        Constant::Bool(b) => Some(Value::from_bool(b).raw_bits()),
        Constant::Int32(n) => Some(Value::from_int32(n).raw_bits()),
        Constant::Float64(bits) => Some(Value::from_f64(f64::from_bits(bits)).raw_bits()),
        Constant::String(_) | Constant::Function(_) | Constant::BigInt(_) => None,
    }
}

fn read_u8(code: &[u8], pc: &mut usize) -> Option<u8> {
    let b = *code.get(*pc)?;
    *pc += 1;
    Some(b)
}

fn read_u16_w(code: &[u8], pc: &mut usize, wide: bool) -> Option<u16> {
    if wide {
        let bytes: [u8; 2] = code.get(*pc..*pc + 2)?.try_into().ok()?;
        *pc += 2;
        Some(u16::from_le_bytes(bytes))
    } else {
        Some(read_u8(code, pc)? as u16)
    }
}

fn read_u32_w(code: &[u8], pc: &mut usize, wide: bool) -> Option<u32> {
    if wide {
        let bytes: [u8; 4] = code.get(*pc..*pc + 4)?.try_into().ok()?;
        *pc += 4;
        Some(u32::from_le_bytes(bytes))
    } else {
        let bytes: [u8; 2] = code.get(*pc..*pc + 2)?.try_into().ok()?;
        *pc += 2;
        Some(u16::from_le_bytes(bytes) as u32)
    }
}

fn read_u32(code: &[u8], pc: &mut usize) -> Option<u32> {
    let bytes: [u8; 4] = code.get(*pc..*pc + 4)?.try_into().ok()?;
    *pc += 4;
    Some(u32::from_le_bytes(bytes))
}

struct RawInst {
    pc: u32,
    next_pc: u32,
    opcode: u8,
    wide: bool,
    operands: RawOperands,
}

enum RawOperands {
    None,
    ImmI8(i8),
    Reg(u16),
    RegReg(u16, u16),
    ConstBits(u64),
    Jump(u32),
    RegJump(u16, u32),
}

/// Construye el MIR de una sola función de `VerifiedModule` sin recorrer las
/// demás funciones del módulo (`M3`).
pub fn lower_function(module: &VerifiedModule, fn_idx: u32, limits: JitLimits) -> JitMirFunction {
    let Some(fd) = module.functions().get(fn_idx as usize) else {
        return JitMirFunction::ineligible(
            fn_idx,
            0,
            0,
            0,
            0,
            IneligibleReason::FunctionOutOfRange,
        );
    };

    let arity = fd.arity;
    let frame_size = fd.frame_size;
    let flags = fd.flags;
    let code_len = fd.code_len;
    let rej =
        |reason| JitMirFunction::ineligible(fn_idx, arity, frame_size, flags, code_len, reason);

    if (flags & fn_flags::GENERATOR) != 0 {
        return rej(IneligibleReason::Generator);
    }
    if (flags & fn_flags::ASYNC) != 0 {
        return rej(IneligibleReason::Async);
    }
    if (flags & fn_flags::DERIVED_CTOR) != 0 {
        return rej(IneligibleReason::DerivedCtor);
    }
    if (flags & fn_flags::USES_ARGS) != 0 {
        return rej(IneligibleReason::UsesArguments);
    }
    if fd.upvalue_count > 0 {
        return rej(IneligibleReason::HasUpvalues);
    }
    if fd.exc_count > 0 {
        return rej(IneligibleReason::HasExceptionHandlers);
    }
    if code_len > limits.max_fn_bytecode_bytes {
        return rej(IneligibleReason::BytecodeTooLarge {
            len: code_len,
            max: limits.max_fn_bytecode_bytes,
        });
    }
    let effective_max_regs = limits.max_fn_regs.min(HARD_MAX_FN_REGS);
    if frame_size > effective_max_regs {
        return rej(IneligibleReason::FrameTooLarge {
            regs: frame_size,
            max: effective_max_regs,
        });
    }

    let Some(code_end) = fd.code_offset.checked_add(code_len) else {
        return rej(IneligibleReason::InvalidBytecode);
    };
    let all_code = module.code();
    let Some(fn_code) = all_code.get(fd.code_offset as usize..code_end as usize) else {
        return rej(IneligibleReason::InvalidBytecode);
    };
    if fn_code.is_empty() {
        return rej(IneligibleReason::InvalidBytecode);
    }

    // Cada byte inicia como máximo una instrucción y un bloque. Las
    // tablas densas permiten reservar de forma falible antes de decodificar.
    let n = fn_code.len();
    let mut raw_insts = Vec::new();
    let mut leaders = Vec::new();
    let mut loop_headers = Vec::new();
    let mut pc_to_block = Vec::new();
    if raw_insts.try_reserve_exact(n).is_err()
        || leaders.try_reserve_exact(n).is_err()
        || loop_headers.try_reserve_exact(n).is_err()
        || pc_to_block.try_reserve_exact(n).is_err()
    {
        return rej(IneligibleReason::MemoryAllocFailed);
    }
    leaders.resize(n, false);
    loop_headers.resize(n, false);
    pc_to_block.resize(n, None);
    let mut live_regs_mask = 0u64;
    leaders[0] = true;

    let constants = module.constants();
    let mut pc = 0usize;
    while pc < fn_code.len() {
        let Ok(inst_pc) = u32::try_from(pc) else {
            return rej(IneligibleReason::InvalidBytecode);
        };
        let Some(first) = read_u8(fn_code, &mut pc) else {
            return rej(IneligibleReason::InvalidBytecode);
        };
        let (opcode, wide) = if first == op::WIDE {
            let Some(next) = read_u8(fn_code, &mut pc) else {
                return rej(IneligibleReason::InvalidBytecode);
            };
            (next, true)
        } else {
            (first, false)
        };
        if !is_supported_opcode(opcode) {
            return rej(IneligibleReason::UnsupportedOpcode(opcode));
        }
        let Some(s) = spec(opcode) else {
            return rej(IneligibleReason::InvalidBytecode);
        };

        let operands = match s.operands {
            [] => RawOperands::None,
            [OperandKind::ImmI8] => {
                let Some(b) = read_u8(fn_code, &mut pc) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                RawOperands::ImmI8(b as i8)
            }
            [OperandKind::ConstIdx] => {
                let Some(k) = read_u32_w(fn_code, &mut pc, wide) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                let Some(&c) = constants.get(k as usize) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                let Some(bits) = inline_const_bits(c) else {
                    return rej(IneligibleReason::UnsupportedConstant { const_idx: k });
                };
                RawOperands::ConstBits(bits)
            }
            [OperandKind::Reg] => {
                let Some(r) = read_u16_w(fn_code, &mut pc, wide) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                if r >= frame_size {
                    return rej(IneligibleReason::InvalidBytecode);
                }
                live_regs_mask |= 1u64 << r;
                RawOperands::Reg(r)
            }
            [OperandKind::Reg, OperandKind::Reg] => {
                let Some(a) = read_u16_w(fn_code, &mut pc, wide) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                let Some(b) = read_u16_w(fn_code, &mut pc, wide) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                if a >= frame_size || b >= frame_size {
                    return rej(IneligibleReason::InvalidBytecode);
                }
                live_regs_mask |= (1u64 << a) | (1u64 << b);
                RawOperands::RegReg(a, b)
            }
            [OperandKind::JumpTarget] => {
                let Some(target) = read_u32(fn_code, &mut pc) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                if (target as usize) >= fn_code.len() {
                    return rej(IneligibleReason::InvalidBytecode);
                }
                leaders[target as usize] = true;
                if target <= inst_pc {
                    loop_headers[target as usize] = true;
                }
                RawOperands::Jump(target)
            }
            [OperandKind::Reg, OperandKind::JumpTarget] => {
                let Some(r) = read_u16_w(fn_code, &mut pc, wide) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                if r >= frame_size {
                    return rej(IneligibleReason::InvalidBytecode);
                }
                let Some(target) = read_u32(fn_code, &mut pc) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                if (target as usize) >= fn_code.len() {
                    return rej(IneligibleReason::InvalidBytecode);
                }
                live_regs_mask |= 1u64 << r;
                leaders[target as usize] = true;
                if target <= inst_pc {
                    loop_headers[target as usize] = true;
                }
                RawOperands::RegJump(r, target)
            }
            _ => return rej(IneligibleReason::UnsupportedOpcode(opcode)),
        };

        let Ok(next_pc) = u32::try_from(pc) else {
            return rej(IneligibleReason::InvalidBytecode);
        };
        if is_branch_or_terminator(opcode) && pc < fn_code.len() {
            leaders[pc] = true;
        }
        raw_insts.push(RawInst {
            pc: inst_pc,
            next_pc,
            opcode,
            wide,
            operands,
        });
    }

    if raw_insts.is_empty() {
        return rej(IneligibleReason::InvalidBytecode);
    }

    let mut count = 0;
    for raw in &raw_insts {
        if leaders[raw.pc as usize] {
            count += 1;
        }
        pc_to_block[raw.pc as usize] = Some(count - 1);
    }
    let mut blocks: Vec<JitBlock> = Vec::new();
    if blocks.try_reserve_exact(count as usize).is_err() {
        return rej(IneligibleReason::MemoryAllocFailed);
    }
    let target_block_at = |pc: u32| pc_to_block[pc as usize].filter(|_| leaders[pc as usize]);
    let mut cur_block_idx = 0usize;
    let mut cur_insts: Vec<JitInst> = Vec::new();
    let mut cur_start_pc = 0u32;

    for (raw_i, raw) in raw_insts.iter().enumerate() {
        if raw_i > 0 && leaders[raw.pc as usize] {
            let prev = &raw_insts[raw_i - 1];
            let fallthrough = if is_uncond_terminator(prev.opcode) {
                None
            } else {
                target_block_at(raw.pc)
            };
            let Ok(budget_cost) = u32::try_from(cur_insts.len()) else {
                return rej(IneligibleReason::InvalidBytecode);
            };
            blocks.push(JitBlock {
                id: cur_block_idx as u32,
                start_pc: cur_start_pc,
                end_pc: raw.pc,
                budget_cost,
                is_loop_header: loop_headers[cur_start_pc as usize],
                insts: cur_insts,
                fallthrough,
            });
            cur_block_idx += 1;
            cur_insts = Vec::new();
            cur_start_pc = raw.pc;
        }

        if cur_insts.is_empty() {
            let len = 1 + raw_insts[raw_i + 1..]
                .iter()
                .take_while(|next| !leaders[next.pc as usize])
                .count();
            if cur_insts.try_reserve_exact(len).is_err() {
                return rej(IneligibleReason::MemoryAllocFailed);
            }
        }

        let (operands, is_back_edge) = match raw.operands {
            RawOperands::None => (JitOperands::None, false),
            RawOperands::ImmI8(v) => (JitOperands::ImmI8(v), false),
            RawOperands::Reg(r) => (JitOperands::Reg(r), false),
            RawOperands::RegReg(a, b) => (JitOperands::RegReg(a, b), false),
            RawOperands::ConstBits(bits) => (JitOperands::ConstBits(bits), false),
            RawOperands::Jump(target_pc) => {
                let Some(target_block) = target_block_at(target_pc) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                let back = target_pc <= raw.pc;
                (
                    JitOperands::Jump {
                        target_pc,
                        target_block,
                        is_back_edge: back,
                    },
                    back,
                )
            }
            RawOperands::RegJump(reg, target_pc) => {
                let Some(target_block) = target_block_at(target_pc) else {
                    return rej(IneligibleReason::InvalidBytecode);
                };
                let back = target_pc <= raw.pc;
                (
                    JitOperands::RegJump {
                        reg,
                        target_pc,
                        target_block,
                        is_back_edge: back,
                    },
                    back,
                )
            }
        };
        let Ok(idx_in_block) = u32::try_from(cur_insts.len()) else {
            return rej(IneligibleReason::InvalidBytecode);
        };
        cur_insts.push(JitInst {
            pc: raw.pc,
            next_pc: raw.next_pc,
            opcode: raw.opcode,
            wide: raw.wide,
            idx_in_block,
            operands,
            is_safepoint: is_back_edge
                || is_branch_or_terminator(raw.opcode)
                || is_guarded_op(raw.opcode),
        });
    }

    if !cur_insts.is_empty() {
        let Ok(budget_cost) = u32::try_from(cur_insts.len()) else {
            return rej(IneligibleReason::InvalidBytecode);
        };
        blocks.push(JitBlock {
            id: cur_block_idx as u32,
            start_pc: cur_start_pc,
            end_pc: code_len,
            budget_cost,
            is_loop_header: loop_headers[cur_start_pc as usize],
            insts: cur_insts,
            fallthrough: None,
        });
    }

    let mir = JitMirFunction {
        fn_idx,
        arity,
        frame_size,
        flags,
        code_len,
        eligibility: JitEligibility::Eligible,
        blocks,
        pc_to_block,
        live_regs_mask,
    };
    if let Err(reason) = mir.validate() {
        return rej(reason);
    }
    mir
}

/// Evalúa elegibilidad de todas las funciones del módulo sin retener su MIR.
pub fn analyze_module_eligibility(
    module: &VerifiedModule,
    limits: JitLimits,
) -> ModuleEligibilityReport {
    let total_fns = module.functions().len();
    let mut eligible_fns = 0usize;
    let mut ineligible_fns = 0usize;
    let mut by_reason: BTreeMap<String, usize> = BTreeMap::new();
    let mut per_fn = Vec::with_capacity(total_fns);

    for idx in 0..total_fns {
        let mir = lower_function(module, idx as u32, limits);
        match mir.eligibility {
            JitEligibility::Eligible => eligible_fns += 1,
            JitEligibility::Ineligible(reason) => {
                ineligible_fns += 1;
                *by_reason.entry(reason.detail()).or_insert(0) += 1;
            }
        }
        per_fn.push((idx as u32, mir.eligibility));
    }

    ModuleEligibilityReport {
        total_fns,
        eligible_fns,
        ineligible_fns,
        by_reason,
        per_fn,
    }
}

/// Límite de almacenamiento solicitado por byte de entrada. Una instrucción
/// ocupa al menos un byte y cada bloque contiene al menos una instrucción.
pub const MIR_BYTES_PER_INPUT: usize = size_of::<RawInst>()
    + 2 * size_of::<bool>()
    + size_of::<Option<u32>>()
    + size_of::<JitBlock>()
    + size_of::<JitInst>();

#[cfg(test)]
mod tests {
    use super::*;
    use negu_bytecode::decode_and_verify;
    use negu_compiler::{CompileOptions, compile_to_nbc};

    fn compile_src(src: &str) -> VerifiedModule {
        let bytes = compile_to_nbc(src, CompileOptions { emit_debug: false }).expect("compile");
        decode_and_verify(&bytes).expect("verify")
    }

    #[test]
    fn lowers_single_function_without_global_mir() {
        let m = compile_src(
            "function add1(x) { return x + 1; }
             function caller(x) { return add1(x); }
             caller(41);",
        );
        let add1_idx = (0..m.functions().len() as u32)
            .find(|&i| {
                matches!(
                    lower_function(&m, i, JitLimits::default()).eligibility,
                    JitEligibility::Eligible
                )
            })
            .expect("add1 elegible");
        let mir = lower_function(&m, add1_idx, JitLimits::default());
        assert_eq!(mir.eligibility, JitEligibility::Eligible);
        assert!(mir.validate().is_ok());
        assert!(mir.live_regs_mask & 1 != 0);

        let report = analyze_module_eligibility(&m, JitLimits::default());
        assert_eq!(report.total_fns, 3);
        assert_eq!(report.eligible_fns, 1);
        assert_eq!(report.ineligible_fns, 2);
        assert!((report.eligible_percent() - (100.0 / 3.0)).abs() < 1e-6);
    }

    #[test]
    fn rejects_ineligible_functions_with_exact_reasons() {
        let m = compile_src(
            "function ok(a, b) { let s = a + b; while (s > 0) { s = s - 1; } return s; }
             function* gen() { yield 1; }
             async function af() { return 1; }
             function usesArgs() { return arguments.length; }
             function hasTry() { try { return 1; } catch (e) { return 2; } }
             function makeClosure(x) { return function() { return x; }; }
             ok(3, 4);",
        );
        let report = analyze_module_eligibility(&m, JitLimits::default());
        assert_eq!(report.eligible_fns, 1);
        assert!(report.by_reason.contains_key("generator"));
        assert!(report.by_reason.contains_key("async"));
        assert!(report.by_reason.contains_key("uses_arguments"));
        assert!(report.by_reason.contains_key("has_exception_handlers"));
        assert!(report.by_reason.contains_key("has_upvalues"));

        let ok_mir = lower_function(&m, 999, JitLimits::default());
        assert_eq!(
            ok_mir.eligibility,
            JitEligibility::Ineligible(IneligibleReason::FunctionOutOfRange)
        );
    }

    #[test]
    fn enforces_bytecode_and_register_limits() {
        let m = compile_src("function f(a, b) { return a + b; } f(1, 2);");
        let report_tight_code = analyze_module_eligibility(
            &m,
            JitLimits {
                max_fn_bytecode_bytes: 1,
                max_fn_regs: 64,
            },
        );
        assert_eq!(report_tight_code.eligible_fns, 0);
        assert!(
            report_tight_code
                .by_reason
                .keys()
                .any(|k| k.starts_with("bytecode_too_large:"))
        );

        let report_tight_regs = analyze_module_eligibility(
            &m,
            JitLimits {
                max_fn_bytecode_bytes: 4096,
                max_fn_regs: 0,
            },
        );
        assert_eq!(report_tight_regs.eligible_fns, 0);
        assert!(
            report_tight_regs
                .by_reason
                .keys()
                .any(|k| k.starts_with("frame_too_large:"))
        );
    }
}
