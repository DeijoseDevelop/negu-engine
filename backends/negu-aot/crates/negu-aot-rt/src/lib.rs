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
/// Desplazamientos en bytes de la caché inline de globales en `AotRtHeader` (64 bits).
pub const RT_OFFSET_GLOBAL_SHAPE: i32 = 32;
pub const RT_OFFSET_GLOBAL_OVF_LEN: i32 = 36;
pub const RT_OFFSET_GLOBAL_OVF_PTR: i32 = 40;
pub const RT_OFFSET_GLOBAL_IC_PTR: i32 = 48;

/// Geometría de cada entrada de la caché por átomo de globales.
pub const GLOBAL_IC_STRIDE: i32 = 16;
pub const GLOBAL_IC_OFFSET_LOAD_SHAPE: i32 = 0;
pub const GLOBAL_IC_OFFSET_STORE_SHAPE: i32 = 4;
pub const GLOBAL_IC_OFFSET_OVF_SLOT: i32 = 8;

/// Entrada por átomo del módulo para acelerar `LOAD_GLOBAL`/`STORE_GLOBAL`
/// sobre slots de `overflow` del objeto global sin cruzar la ABI C.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GlobalIcSlot {
    pub load_shape: u32,
    pub store_shape: u32,
    pub ovf_slot: u32,
    pub _pad: u32,
}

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
    pub global_shape: u32,
    pub global_ovf_len: u32,
    pub global_ovf_ptr: *mut u64,
    pub global_ic_ptr: *mut GlobalIcSlot,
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
    assert!(core::mem::size_of::<GlobalIcSlot>() == GLOBAL_IC_STRIDE as usize);
    assert!(
        core::mem::offset_of!(GlobalIcSlot, load_shape) == GLOBAL_IC_OFFSET_LOAD_SHAPE as usize
    );
    assert!(
        core::mem::offset_of!(GlobalIcSlot, store_shape) == GLOBAL_IC_OFFSET_STORE_SHAPE as usize
    );
    assert!(core::mem::offset_of!(GlobalIcSlot, ovf_slot) == GLOBAL_IC_OFFSET_OVF_SLOT as usize);
};

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::offset_of!(AotRtHeader, global_shape) == RT_OFFSET_GLOBAL_SHAPE as usize);
    assert!(
        core::mem::offset_of!(AotRtHeader, global_ovf_len) == RT_OFFSET_GLOBAL_OVF_LEN as usize
    );
    assert!(
        core::mem::offset_of!(AotRtHeader, global_ovf_ptr) == RT_OFFSET_GLOBAL_OVF_PTR as usize
    );
    assert!(core::mem::offset_of!(AotRtHeader, global_ic_ptr) == RT_OFFSET_GLOBAL_IC_PTR as usize);
};
