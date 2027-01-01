//! Implementación de la ABI C estable (`libnegu` / `negu.h`, `ADR-0017`).

pub mod abi;
pub mod state;

pub use abi::*;
pub use state::{
    ABI_VERSION, ABI_VERSION_MAJOR, ABI_VERSION_MINOR, ABI_VERSION_PATCH, NeguBuffer,
    NeguCompiledCapabilities, NeguContextCapabilities, NeguEngineConfig, NeguEngineConfigV10,
    NeguErrorInfo, NeguHeapStats, NeguHostDeleteFn, NeguHostFinalizerFn, NeguHostGetFn,
    NeguHostHasFn, NeguHostKeysFn, NeguHostObjectOps, NeguHostSetFn, NeguInstalledProgram,
    NeguPropertyId, NeguRef, NeguStatus, NeguTypedArrayInfo, NeguTypedArrayKind, NeguValue,
    NeguValueKind,
};
