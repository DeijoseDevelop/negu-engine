//! Heap con handles indexados (`handle_raw`, `ADR-0006`) y recolector de
//! basura Mark-and-Sweep preciso (`ADR-0009`). `#![no_std]` + `alloc`,
//! cero dependencias externas y cero `unsafe`.
#![no_std]

pub mod heap;
pub mod ordered;
pub mod roots;

pub use heap::{
    AccessorData, AllocCategory, AllocCategoryStats, AllocationSummary, ArrayStorage,
    BoundFunctionData, DataViewData, ErrorData, FinalizationEntry, FinalizationRegistryData,
    FunctionData, FunctionTarget, GcCycleStats, GcError, GeneratorData, GeneratorState, Heap,
    HeapConfig, HeapDiagnostics, HeapObject, HeapStats, HostFnId, NativeFnId, ObjectKind,
    PromiseData, PromiseReaction, PromiseState, RegExpData, TypedArrayData, TypedArrayKind,
};
#[cfg(feature = "gc-cohort-stats")]
pub use heap::{CohortCategoryStats, CohortCycleSample, CohortStats};
pub use roots::{CombinedRoots, RootScope, RootStack, TraceRoots, Tracer};
