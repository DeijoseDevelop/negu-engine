//! Estructura unificada de `CallFrame` y trazado preciso de raíces (`VmRoots`).

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use negu_builtins::Intrinsics;
use negu_gc::{RootStack, TraceRoots, Tracer};
use negu_runtime::{ObjectHandle, Value};

#[cfg(feature = "aot-hooks")]
use crate::aot::AotRootTracer;
use crate::context::{Job, LoadedModule};

/// Estado pendiente al ejecutar un bloque `finally`.
#[derive(Clone, Copy, Debug)]
pub enum PendingCompletion {
    Throw(Value),
    Return(Value),
    Normal,
}

/// Banderas compactas de `CallFrame` (`ADR-0100`).
pub const FRAME_HAS_EXTRA: u8 = 1 << 0;
pub const FRAME_IS_DERIVED_CTOR: u8 = 1 << 1;
pub const FRAME_SUPER_PENDING: u8 = 1 << 2;
pub const FRAME_HAS_CONSTRUCT_OBJ: u8 = 1 << 3;
pub const FRAME_HAS_GENERATOR_OBJ: u8 = 1 << 4;

/// Estado frío por marco, almacenado de forma dispersa en `Runner::frame_extras`.
#[derive(Clone, Debug)]
pub struct FrameExtra {
    pub construct_obj: Option<ObjectHandle>,
    pub new_target: Value,
    pub generator_obj: Option<ObjectHandle>,
    pub pending: Option<PendingCompletion>,
    pub args: Option<Vec<Value>>,
}

impl Default for FrameExtra {
    fn default() -> Self {
        Self {
            construct_obj: None,
            new_target: Value::UNDEFINED,
            generator_obj: None,
            pending: None,
            args: None,
        }
    }
}

/// Marco de llamada compacto de la VM de acumulador (base de stack maps y safepoints, §11).
#[derive(Clone, Copy, Debug)]
pub struct CallFrame {
    pub module_id: u32,
    pub fn_idx: u32,
    pub pc: usize,
    pub reg_base: usize,
    pub frame_size: u32,
    pub closure: Option<ObjectHandle>,
    pub this_val: Value,
    pub flags: u8,
}

/// Trazador de raíces de un `VmContext` fuera de un ciclo de intérprete activo.
pub struct ContextRoots<'a> {
    pub intrinsics: &'a Intrinsics,
    pub extra: &'a RootStack,
    pub jobs: &'a VecDeque<Job>,
    pub modules: &'a [LoadedModule],
    pub module_generations: &'a [u32],
    pub modern: Option<&'a crate::context::ModernContextState>,
    pub persistent_refs: &'a [Option<Value>],
    #[cfg(feature = "aot-hooks")]
    pub aot_roots: Option<&'a dyn AotRootTracer>,
}

fn trace_modules(modules: &[LoadedModule], module_generations: &[u32], tracer: &mut Tracer<'_>) {
    for (i, m) in modules.iter().enumerate() {
        if module_generations.get(i).is_some_and(|&g| (g & 1) == 1) {
            for sh in m.string_consts.iter().flatten() {
                tracer.mark_string(*sh);
            }
            for bh in m.bigint_consts.iter().flatten() {
                tracer.mark_bigint(*bh);
            }
        }
    }
}

fn trace_modern(modern: Option<&crate::context::ModernContextState>, tracer: &mut Tracer<'_>) {
    if let Some(m) = modern {
        for exports in &m.module_exports {
            for &v in exports.values() {
                tracer.mark_value(v);
            }
        }
        if let Some((star_obj, _)) = m.last_star_import {
            tracer.mark_object(star_obj);
        }
        if let Some(v) = m.last_thrown {
            tracer.mark_value(v);
        }
    }
}

impl<'a> TraceRoots for ContextRoots<'a> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.intrinsics.trace(tracer);
        self.extra.trace(tracer);
        for job in self.jobs {
            tracer.mark_value(job.callee);
            tracer.mark_value(job.this_val);
            for &arg in &job.args {
                tracer.mark_value(arg);
            }
        }
        trace_modules(self.modules, self.module_generations, tracer);
        trace_modern(self.modern, tracer);
        for value in self.persistent_refs.iter().flatten() {
            tracer.mark_value(*value);
        }
        #[cfg(feature = "aot-hooks")]
        if let Some(aot) = self.aot_roots {
            aot.trace_roots(tracer);
        }
    }
}

/// Trazador completo de raíces activas durante un ciclo de GC.
pub struct VmRoots<'a> {
    pub intrinsics: &'a Intrinsics,
    pub extra: &'a RootStack,
    pub jobs: &'a VecDeque<Job>,
    pub modules: &'a [LoadedModule],
    pub module_generations: &'a [u32],
    pub modern: Option<&'a crate::context::ModernContextState>,
    pub persistent_refs: &'a [Option<Value>],
    #[cfg(feature = "aot-hooks")]
    pub aot_roots: Option<&'a dyn AotRootTracer>,
    pub regs: &'a [Value],
    pub frames: &'a [CallFrame],
    pub frame_extras: &'a [(usize, FrameExtra)],
    pub acc: Value,
    pub temp: Value,
    pub last_thrown: Option<Value>,
    pub active_joins: &'a [ObjectHandle],
    pub iter_stack: &'a [IterState],
}

impl<'a> TraceRoots for VmRoots<'a> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.intrinsics.trace(tracer);
        self.extra.trace(tracer);
        for job in self.jobs {
            tracer.mark_value(job.callee);
            tracer.mark_value(job.this_val);
            for &arg in &job.args {
                tracer.mark_value(arg);
            }
        }
        trace_modules(self.modules, self.module_generations, tracer);
        trace_modern(self.modern, tracer);
        for value in self.persistent_refs.iter().flatten() {
            tracer.mark_value(*value);
        }
        #[cfg(feature = "aot-hooks")]
        if let Some(aot) = self.aot_roots {
            aot.trace_roots(tracer);
        }
        tracer.mark_value(self.acc);
        tracer.mark_value(self.temp);
        if let Some(v) = self.last_thrown {
            tracer.mark_value(v);
        }
        for &h in self.active_joins {
            tracer.mark_object(h);
        }
        for &v in self.regs {
            tracer.mark_value(v);
        }
        for f in self.frames {
            if let Some(c) = f.closure {
                tracer.mark_object(c);
            }
            tracer.mark_value(f.this_val);
        }
        for (_, extra) in self.frame_extras {
            if let Some(co) = extra.construct_obj {
                tracer.mark_object(co);
            }
            tracer.mark_value(extra.new_target);
            if let Some(go) = extra.generator_obj {
                tracer.mark_object(go);
            }
            if let Some(PendingCompletion::Throw(v) | PendingCompletion::Return(v)) = extra.pending
            {
                tracer.mark_value(v);
            }
            if let Some(args) = &extra.args {
                for &a in args {
                    tracer.mark_value(a);
                }
            }
        }
        for it in self.iter_stack {
            match it {
                IterState::Keys { keys, .. } => {
                    for &k in keys {
                        tracer.mark_value(k);
                    }
                }
                IterState::Values { items, .. } => {
                    for &v in items {
                        tracer.mark_value(v);
                    }
                }
                IterState::Array { obj, .. } => tracer.mark_object(*obj),
                IterState::String { str_h, .. } => tracer.mark_string(*str_h),
                IterState::Custom {
                    iter_obj, next_fn, ..
                } => {
                    tracer.mark_object(*iter_obj);
                    tracer.mark_value(*next_fn);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum IterState {
    Keys {
        keys: Vec<Value>,
        idx: usize,
    },
    Values {
        items: Vec<Value>,
        idx: usize,
    },
    Array {
        obj: ObjectHandle,
        idx: usize,
    },
    String {
        str_h: negu_runtime::StringHandle,
        idx: usize,
    },
    Custom {
        iter_obj: ObjectHandle,
        next_fn: Value,
        done: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::CallFrame;
    use core::mem::size_of;

    #[test]
    fn call_frame_stays_compact_and_copy() {
        assert!(size_of::<CallFrame>() <= 48, "{}", size_of::<CallFrame>());
        assert!(!core::mem::needs_drop::<CallFrame>());
    }
}
