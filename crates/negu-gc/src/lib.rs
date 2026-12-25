//! Heap con handles indexados (`handle_raw`, `ADR-0006`) y recolector de
//! basura Mark-and-Sweep preciso (`ADR-0009`). `#![no_std]` + `alloc`,
//! cero dependencias externas y cero `unsafe`.
#![no_std]

pub mod heap;
pub mod roots;

pub use heap::{
    ArrayStorage, ErrorData, FunctionData, FunctionTarget, GcError, Heap, HeapConfig, HeapObject,
    HeapStats, HostFnId, NativeFnId, ObjectKind, TypedArrayKind,
};
pub use roots::{RootScope, RootStack, TraceRoots, Tracer};
