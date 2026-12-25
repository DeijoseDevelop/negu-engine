//! Runtime estático compartido para ejecutables nativos generados por
//! `negu-aot` (`ADR-0032`).
//!
//! La ABI de punteros opacos, `AotFrame` y los símbolos `extern "C"` residen
//! exclusivamente en `abi.rs` (único módulo con `unsafe` en `backends/negu-aot/`).

pub mod abi;

use core::cell::Cell;
use core::sync::atomic::AtomicBool;

/// Código de retorno de funciones nativas AOT.
pub const AOT_OK: i32 = 0;
pub const AOT_THROWN: i32 = 1;
pub const AOT_MOTOR_ERR: i32 = 2;

/// Desplazamiento del campo `budget` en `AotRtHeader` (siempre `0`).
pub const RT_OFFSET_BUDGET: i32 = 0;

/// Marco enlazado en la pila nativa para trazado preciso de GC (`AotRootTracer`).
#[repr(C)]
pub struct AotFrame {
    pub prev: *mut AotFrame,
    pub regs: *mut u64,
    pub len: u32,
    pub mod_id: u32,
    pub fn_idx: u32,
    pub closure_bits: u64,
    pub this_bits: u64,
}

/// Cabecera de estado mutable al inicio de `AotState` para acceso rápido inline
/// desde código generado por Cranelift o LLVM.
#[repr(C)]
pub struct AotRtHeader {
    pub budget: usize,
    pub interrupt_ptr: *const AtomicBool,
    pub top_frame: Cell<*mut AotFrame>,
    pub depth: u32,
    pub max_depth: u32,
}

/// Firma ABI C de toda función compilada nativamente por `negu-aot`.
pub type AotNativeFn = extern "C" fn(
    rt: *mut abi::AotState,
    closure_bits: u64,
    this_bits: u64,
    args_ptr: *const u64,
    argc: u32,
    out_ret: *mut u64,
) -> i32;

/// Entrada en la tabla estática `NEGU_AOT_FN_TABLE` embebida en el binario.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AotFnEntry {
    pub fn_idx: u32,
    pub reserved: u32,
    pub func: Option<AotNativeFn>,
}

const _: () = {
    assert!(core::mem::offset_of!(AotRtHeader, budget) == RT_OFFSET_BUDGET as usize);
    assert!(core::mem::size_of::<AotFnEntry>() == 16);
};
