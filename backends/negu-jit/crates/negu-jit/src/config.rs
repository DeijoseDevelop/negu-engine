//! Configuración, contadores y errores del piloto T2 (`ADR-0080`, `ADR-0081`).
//! Cero `unsafe`.

use core::fmt;

use negu_jit_mir::{HARD_MAX_FN_REGS, IneligibleReason, JitLimits};

/// Presupuestos y activación explícita por instancia del motor JIT experimental.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JitConfig {
    pub enabled: bool,
    pub max_code_bytes: usize,
    pub max_compiled_functions: usize,
    pub max_fn_bytecode_bytes: u32,
    pub max_fn_regs: u16,
    pub max_scratch_bytes: usize,
    pub max_metadata_bytes: usize,
}

impl Default for JitConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_code_bytes: 2 * 1024 * 1024,
            max_compiled_functions: 256,
            max_fn_bytecode_bytes: 4096,
            max_fn_regs: HARD_MAX_FN_REGS,
            max_scratch_bytes: 4096 * 4096 + 8192,
            max_metadata_bytes: 4 * 1024 * 1024,
        }
    }
}

impl JitConfig {
    pub const fn limits(&self) -> JitLimits {
        JitLimits {
            max_fn_bytecode_bytes: self.max_fn_bytecode_bytes,
            max_fn_regs: self.max_fn_regs,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JitStats {
    pub compile_attempts: u64,
    pub peak_scratch_estimate: usize,
    pub native_entries: u64,
    pub deopt_exits: u64,
    pub interrupt_exits: u64,
    pub compiled_fns: usize,
    pub ineligible_fns: usize,
    pub code_bytes_used: usize,
    pub metadata_bytes_used: usize,
    pub compile_time_ns: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JitError {
    Disabled,
    NeverEntered,
    ScratchBudgetExceeded,
    UnsupportedPlatform,
    Ineligible(IneligibleReason),
    CodeBudgetExceeded,
    MetadataBudgetExceeded,
    FunctionLimitExceeded,
    MemoryAllocFailed,
    MemoryProtectFailed,
    EmitError(String),
    RegsTooSmall { expected: usize, actual: usize },
    InvalidFunctionId,
}

impl fmt::Display for JitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeverEntered => write!(f, "T2 no llegó a ejecutar código nativo"),
            Self::ScratchBudgetExceeded => {
                write!(f, "presupuesto temporal de compilación T2 excedido")
            }
            Self::Disabled => write!(f, "T2 JIT desactivado por configuración"),
            Self::UnsupportedPlatform => write!(f, "plataforma no habilitada para T2 JIT"),
            Self::Ineligible(r) => write!(f, "función no elegible para T2: {}", r.detail()),
            Self::CodeBudgetExceeded => write!(f, "presupuesto de código T2 excedido"),
            Self::MetadataBudgetExceeded => write!(f, "presupuesto de metadatos T2 excedido"),
            Self::FunctionLimitExceeded => write!(f, "límite de funciones compiladas T2 excedido"),
            Self::MemoryAllocFailed => write!(f, "fallo al reservar memoria RW para código T2"),
            Self::MemoryProtectFailed => write!(f, "fallo al aplicar protección RX W^X"),
            Self::EmitError(msg) => write!(f, "error de emisión T2: {msg}"),
            Self::RegsTooSmall { expected, actual } => {
                write!(
                    f,
                    "registros insuficientes: esperados {expected}, recibidos {actual}"
                )
            }
            Self::InvalidFunctionId => write!(f, "identificador de función compilada inválido"),
        }
    }
}

impl std::error::Error for JitError {}
