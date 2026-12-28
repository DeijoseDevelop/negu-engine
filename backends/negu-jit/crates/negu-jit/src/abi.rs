//! Contrato binario entre el runtime Rust y el código nativo emitido por T2
//! (`ADR-0081`). Cero `unsafe`.

use core::sync::atomic::AtomicBool;

use negu_runtime::Value;

pub const CANONICAL_NAN: u64 = negu_runtime::CANONICAL_NAN_BITS;
pub const TAG_BASE: u64 = 0xfff8_0000_0000_0000;
pub const TAG_INT32: u64 = 0xfff9_0000_0000_0000;
pub const VAL_UNDEFINED: u64 = Value::UNDEFINED.raw_bits();
pub const VAL_NULL: u64 = Value::NULL.raw_bits();
pub const VAL_FALSE: u64 = Value::FALSE.raw_bits();
pub const VAL_TRUE: u64 = Value::TRUE.raw_bits();
pub const VAL_UNINIT: u64 = Value::UNINITIALIZED.raw_bits();

pub const EXIT_RETURN: u32 = 0;
pub const EXIT_DEOPT: u32 = 1;
pub const EXIT_INTERRUPT: u32 = 2;

pub const OFF_REGS: usize = core::mem::offset_of!(JitExecState, regs);
pub const OFF_REGS_LEN: usize = core::mem::offset_of!(JitExecState, regs_len);
pub const OFF_ACC: usize = core::mem::offset_of!(JitExecState, acc);
pub const OFF_BUDGET: usize = core::mem::offset_of!(JitExecState, budget);
pub const OFF_INTERRUPT_PTR: usize = core::mem::offset_of!(JitExecState, interrupt_ptr);
pub const OFF_EXIT_REASON: usize = core::mem::offset_of!(JitExecState, exit_reason);
pub const OFF_EXIT_PC: usize = core::mem::offset_of!(JitExecState, exit_pc);

/// Estado de ejecución compartido por valor/puntero con cada función T2.
///
/// En los fallos de guarda, `regs`, `acc` y `budget` contienen exactamente el
/// estado previo a la instrucción `exit_pc` para reanudar sin repetir efectos.
#[repr(C)]
pub struct JitExecState {
    pub regs: *mut u64,
    pub regs_len: u32,
    pub _pad0: u32,
    pub acc: u64,
    pub budget: u64,
    pub interrupt_ptr: *const AtomicBool,
    pub exit_reason: u32,
    pub exit_pc: u32,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::size_of::<JitExecState>() == 48);
    assert!(OFF_REGS == 0);
    assert!(OFF_REGS_LEN == 8);
    assert!(OFF_ACC == 16);
    assert!(OFF_BUDGET == 24);
    assert!(OFF_INTERRUPT_PTR == 32);
    assert!(OFF_EXIT_REASON == 40);
    assert!(OFF_EXIT_PC == 44);
    assert!(Value::from_int32(0).raw_bits() == TAG_INT32);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JitBackendKind {
    BaselineX64,
    BaselineAarch64,
    CraneliftInProc,
}

impl JitBackendKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BaselineAarch64 => "baseline-aarch64",
            Self::BaselineX64 => "baseline-x64",
            Self::CraneliftInProc => "cranelift-inproc",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcMapEntry {
    /// Instrucciones completadas en el bloque antes de este PC.
    pub completed_in_block: u32,
    /// Máscara conservadora de las ranuras del marco, relativas a la base de registros.
    pub live_regs_mask: u64,
    pub bc_pc: u32,
    pub native_offset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SafepointDesc {
    pub bc_pc: u32,
    pub native_offset: u32,
    pub live_regs_mask: u64,
    pub budget_charged: u32,
}

/// Artefacto compilado listo para publicarse en memoria ejecutable W^X.
#[derive(Clone, Debug)]
pub struct CompiledBuffer {
    pub code: Vec<u8>,
    pub pc_map: Vec<PcMapEntry>,
    pub safepoints: Vec<SafepointDesc>,
    pub backend: JitBackendKind,
}

impl CompiledBuffer {
    pub fn metadata_bytes(&self) -> usize {
        self.pc_map.capacity() * core::mem::size_of::<PcMapEntry>()
            + self.safepoints.capacity() * core::mem::size_of::<SafepointDesc>()
    }
}
