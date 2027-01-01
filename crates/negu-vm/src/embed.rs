//! Operaciones de interoperabilidad del host sobre la VM (`ADR-0127`).
//!
//! Convierte las operaciones de propiedad, llamada, construcción y objetos del
//! host en puntos de entrada seguros para `negu-engine` y `negu-ffi`, usando
//! exactamente las mismas rutas semánticas que el intérprete T0/T1.

extern crate alloc;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;

use negu_gc::{ObjectKind, TypedArrayKind};
use negu_runtime::atom::well_known;
use negu_runtime::{AtomId, JsString, ObjectHandle, Value};

use crate::context::{VmContext, VmError};
use crate::host::HostObjectOps;
use crate::{Runner, parse_canonical_index};

pub const KEYS_INCLUDE_PROTOTYPE: u32 = 1 << 0;
pub const KEYS_INCLUDE_NON_ENUMERABLE: u32 = 1 << 1;
pub const KEYS_INCLUDE_SYMBOLS: u32 = 1 << 2;

pub struct GetResult {
    pub found: bool,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetOutcome {
    Accepted,
    Rejected,
}

#[derive(Clone, Copy, Debug)]
pub struct TypedArrayInfo {
    pub kind: TypedArrayKind,
    pub element_size: usize,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub length: usize,
    pub buffer: Value,
}

impl<const NANO: bool> Runner<'_, NANO> {
    pub(crate) fn host_object_meta(&self, oh: ObjectHandle) -> Option<(u64, u64, bool, bool)> {
        match &self.ctx.heap.get_object(oh).ok()?.kind {
            ObjectKind::HostObject(h) => Some((h.type_id, h.token, h.callable, h.constructable)),
            _ => None,
        }
    }

    pub(crate) fn host_object_ops_for(&self, oh: ObjectHandle) -> Option<(u64, Rc<HostObjectOps>)> {
        let (_, token, _, _) = self.host_object_meta(oh)?;
        let ops = self.ctx.host_object_ops(token)?;
        Some((token, ops))
    }

    pub(crate) fn host_object_get_key(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<Option<Value>, VmError> {
        let Some((_, ops)) = self.host_object_ops_for(oh) else {
            return Ok(None);
        };
        let Some(op) = ops.get.as_ref() else {
            return Ok(None);
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Option<Value>, VmError> {
            let key = self.key_to_value(atom)?;
            self.ctx.roots.push(Value::from_object(oh));
            self.ctx.roots.push(key);
            match op(self.ctx, Value::from_object(oh), key) {
                Ok(v) => Ok(v),
                Err(err) => {
                    let _ = self.handle_callback_err(Err(err), stop_depth)?;
                    Ok(Some(Value::UNDEFINED))
                }
            }
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn host_object_set_key(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        val: Value,
        stop_depth: usize,
    ) -> Result<Option<bool>, VmError> {
        let Some((_, ops)) = self.host_object_ops_for(oh) else {
            return Ok(None);
        };
        let Some(op) = ops.set.as_ref() else {
            return Ok(None);
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Option<bool>, VmError> {
            let key = self.key_to_value(atom)?;
            self.ctx.roots.push(Value::from_object(oh));
            self.ctx.roots.push(key);
            self.ctx.roots.push(val);
            match op(self.ctx, Value::from_object(oh), key, val) {
                Ok(v) => Ok(v),
                Err(err) => {
                    let _ = self.handle_callback_err(Err(err), stop_depth)?;
                    Ok(Some(true))
                }
            }
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn host_object_has_key(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        own_only: bool,
        stop_depth: usize,
    ) -> Result<Option<bool>, VmError> {
        let Some((_, ops)) = self.host_object_ops_for(oh) else {
            return Ok(None);
        };
        let Some(op) = ops.has.as_ref() else {
            return Ok(None);
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Option<bool>, VmError> {
            let key = self.key_to_value(atom)?;
            self.ctx.roots.push(Value::from_object(oh));
            self.ctx.roots.push(key);
            match op(self.ctx, Value::from_object(oh), key, own_only) {
                Ok(v) => Ok(v),
                Err(err) => {
                    let _ = self.handle_callback_err(Err(err), stop_depth)?;
                    Ok(Some(false))
                }
            }
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn host_object_delete_key(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<Option<bool>, VmError> {
        let Some((_, ops)) = self.host_object_ops_for(oh) else {
            return Ok(None);
        };
        let Some(op) = ops.delete.as_ref() else {
            return Ok(None);
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Option<bool>, VmError> {
            let key = self.key_to_value(atom)?;
            self.ctx.roots.push(Value::from_object(oh));
            self.ctx.roots.push(key);
            match op(self.ctx, Value::from_object(oh), key) {
                Ok(v) => Ok(v),
                Err(err) => {
                    let _ = self.handle_callback_err(Err(err), stop_depth)?;
                    Ok(Some(true))
                }
            }
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn host_object_keys_extra(
        &mut self,
        oh: ObjectHandle,
        flags: u32,
        stop_depth: usize,
    ) -> Result<Vec<AtomId>, VmError> {
        let Some((_, ops)) = self.host_object_ops_for(oh) else {
            return Ok(Vec::new());
        };
        let Some(op) = ops.keys.as_ref() else {
            return Ok(Vec::new());
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Vec<AtomId>, VmError> {
            let recv = Value::from_object(oh);
            self.ctx.roots.push(recv);
            let keys_val = match op(self.ctx, recv, flags) {
                Ok(Some(v)) => v,
                Ok(None) => return Ok(Vec::new()),
                Err(err) => {
                    let _ = self.handle_callback_err(Err(err), stop_depth)?;
                    return Ok(Vec::new());
                }
            };
            self.ctx.roots.push(keys_val);
            let Some(arr) = keys_val.as_object() else {
                return Err(VmError::TypeError);
            };
            let len = self.ctx.heap.array_len(arr)?;
            let mut out = Vec::new();
            for i in 0..len {
                let v = self.ctx.heap.array_get(arr, i)?;
                if v.is_hole() {
                    continue;
                }
                let atom = if let Some(sym) = v.as_symbol() {
                    self.ctx.atoms.intern_symbol(sym)
                } else if let Some(sh) = v.as_string() {
                    let s = self.ctx.heap.get_string(sh)?.into_owned();
                    self.ctx.atoms.intern_js(s)
                } else {
                    return Err(VmError::TypeError);
                };
                out.push(atom);
            }
            Ok(out)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
}

macro_rules! ctx_roots {
    ($ctx:expr) => {
        crate::frame::ContextRoots {
            intrinsics: &$ctx.intrinsics,
            extra: &$ctx.roots,
            jobs: &$ctx.jobs,
            modules: &$ctx.modules,
            module_generations: &$ctx.module_generations,
            modern: $ctx.modern.as_deref(),
            persistent_refs: &$ctx.persistent_refs,
            #[cfg(feature = "aot-hooks")]
            aot_roots: $ctx.aot_root_tracer.as_deref(),
        }
    };
}

fn with_runner<R>(
    ctx: &mut VmContext,
    budget: usize,
    f: impl FnOnce(&mut Runner<'_, false>) -> Result<R, VmError>,
) -> Result<R, VmError> {
    if ctx.interrupt.is_interrupted() {
        return Err(VmError::Interrupted);
    }
    if let Some(m) = ctx.modern.as_mut() {
        m.last_thrown = None;
    }
    let mut regs = core::mem::take(&mut ctx.reg_pool);
    regs.clear();
    let mut frames = core::mem::take(&mut ctx.frame_pool);
    frames.clear();
    let effective_budget = ctx.active_budget.map_or(budget, |b| b.min(budget));
    let mut runner = Runner::<false> {
        ctx,
        budget: effective_budget,
        regs,
        reg_top: 0,
        frames,
        frame_extras: Vec::new(),
        iter_stack: Vec::new(),
        acc: Value::UNDEFINED,
        temp: Value::UNDEFINED,
        last_thrown: None,
        skip_root_handlers: false,
        active_joins: Vec::new(),
        native_new_target: Value::UNDEFINED,
        sample_ctr: 0,
    };
    let result = f(&mut runner);
    let remaining = runner.budget;
    if runner.ctx.active_budget.is_some() {
        runner.ctx.active_budget = Some(remaining);
    }
    runner.ctx.last_budget_left = remaining;
    let Runner {
        ctx,
        mut regs,
        reg_top,
        frames,
        last_thrown,
        ..
    } = runner;
    regs.truncate(reg_top);
    if matches!(result, Err(VmError::UncaughtException { .. }))
        && let Some(m) = ctx.modern.as_mut()
    {
        m.last_thrown = last_thrown;
    }
    ctx.return_exec_pools(regs, frames);
    result
}

fn validate_object(ctx: &mut VmContext, value: Value) -> Result<ObjectHandle, VmError> {
    ctx.validate_value(value)?;
    value.as_object().ok_or(VmError::TypeError)
}

fn key_atom(ctx: &mut VmContext, key: Value) -> Result<AtomId, VmError> {
    ctx.validate_value(key)?;
    if let Some(sym) = key.as_symbol() {
        return Ok(ctx.atoms.intern_symbol(sym));
    }
    let Some(sh) = key.as_string() else {
        return Err(VmError::TypeError);
    };
    let s = ctx.heap.get_string(sh)?.into_owned();
    Ok(ctx.atoms.intern_js(s))
}

fn key_value_from_atom(ctx: &mut VmContext, atom: AtomId) -> Result<Value, VmError> {
    if let Some(sym) = ctx.atoms.symbol_of(atom) {
        return Ok(Value::from_symbol(sym));
    }
    let s = ctx
        .atoms
        .get(atom)
        .cloned()
        .unwrap_or_else(|| JsString::from_utf8(""));
    Ok(Value::from_string(
        ctx.heap.alloc_string(s, &ctx_roots!(ctx))?,
    ))
}

pub fn object_new(ctx: &mut VmContext) -> Result<Value, VmError> {
    let proto = ctx.intrinsics.object_proto;
    let h = ctx.heap.alloc_ordinary(Some(proto), &ctx_roots!(ctx))?;
    Ok(Value::from_object(h))
}

pub fn prototype_get(ctx: &mut VmContext, budget: usize, target: Value) -> Result<Value, VmError> {
    let oh = validate_object(ctx, target)?;
    if matches!(ctx.heap.get_object(oh)?.kind, ObjectKind::Proxy { .. }) {
        let scope = ctx.roots.open_scope();
        ctx.roots.push(target);
        let res = with_runner(ctx, budget, |r| r.proxy_get_proto(oh, 0));
        ctx.roots.close_scope(scope);
        return res;
    }
    let proto = ctx.heap.get_prototype(oh)?;
    Ok(proto.map(Value::from_object).unwrap_or(Value::NULL))
}

pub fn prototype_set(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    proto: Value,
) -> Result<SetOutcome, VmError> {
    let oh = validate_object(ctx, target)?;
    let new_proto = if proto.is_null() {
        None
    } else if proto.is_object() {
        ctx.validate_value(proto)?;
        proto.as_object()
    } else {
        return Err(VmError::TypeError);
    };
    if matches!(ctx.heap.get_object(oh)?.kind, ObjectKind::Proxy { .. }) {
        let scope = ctx.roots.open_scope();
        ctx.roots.push(target);
        ctx.roots.push(proto);
        let res = with_runner(ctx, budget, |r| r.proxy_set_proto(oh, new_proto, 0));
        ctx.roots.close_scope(scope);
        return match res? {
            true => Ok(SetOutcome::Accepted),
            false => Ok(SetOutcome::Rejected),
        };
    }
    match ctx.heap.set_prototype(oh, new_proto) {
        Ok(()) => Ok(SetOutcome::Accepted),
        Err(negu_gc::GcError::InvalidPrototype) => Ok(SetOutcome::Rejected),
        Err(e) => Err(VmError::from(e)),
    }
}

pub fn property_get(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    key: Value,
) -> Result<GetResult, VmError> {
    let oh = validate_object(ctx, target)?;
    let atom = key_atom(ctx, key)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    ctx.roots.push(key);
    let res = with_runner(ctx, budget, |r| r.host_get_property(oh, atom, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn property_get_atom(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    atom: AtomId,
) -> Result<GetResult, VmError> {
    let oh = validate_object(ctx, target)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    let res = with_runner(ctx, budget, |r| r.host_get_property(oh, atom, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn property_set(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    key: Value,
    value: Value,
) -> Result<SetOutcome, VmError> {
    let oh = validate_object(ctx, target)?;
    ctx.validate_value(value)?;
    let atom = key_atom(ctx, key)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    ctx.roots.push(key);
    ctx.roots.push(value);
    let res = with_runner(ctx, budget, |r| r.host_set_property(oh, atom, value, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn property_set_atom(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    atom: AtomId,
    value: Value,
) -> Result<SetOutcome, VmError> {
    let oh = validate_object(ctx, target)?;
    ctx.validate_value(value)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    ctx.roots.push(value);
    let res = with_runner(ctx, budget, |r| r.host_set_property(oh, atom, value, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn property_has(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    key: Value,
    own_only: bool,
) -> Result<bool, VmError> {
    let oh = validate_object(ctx, target)?;
    let atom = key_atom(ctx, key)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    ctx.roots.push(key);
    let res = with_runner(ctx, budget, |r| r.host_has_property(oh, atom, own_only, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn property_has_atom(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    atom: AtomId,
    own_only: bool,
) -> Result<bool, VmError> {
    let oh = validate_object(ctx, target)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    let res = with_runner(ctx, budget, |r| r.host_has_property(oh, atom, own_only, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn property_delete(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    key: Value,
) -> Result<bool, VmError> {
    let oh = validate_object(ctx, target)?;
    let atom = key_atom(ctx, key)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    ctx.roots.push(key);
    let res = with_runner(ctx, budget, |r| r.host_delete_property(oh, atom, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn property_delete_atom(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    atom: AtomId,
) -> Result<bool, VmError> {
    let oh = validate_object(ctx, target)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    let res = with_runner(ctx, budget, |r| r.host_delete_property(oh, atom, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn object_keys(
    ctx: &mut VmContext,
    budget: usize,
    target: Value,
    flags: u32,
) -> Result<Value, VmError> {
    let oh = validate_object(ctx, target)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(target);
    let res = with_runner(ctx, budget, |r| r.host_object_keys(oh, flags, 0));
    ctx.roots.close_scope(scope);
    res
}

pub fn key_atom_id(ctx: &mut VmContext, key: Value) -> Result<AtomId, VmError> {
    key_atom(ctx, key)
}

pub fn key_from_atom(ctx: &mut VmContext, atom: AtomId) -> Result<Value, VmError> {
    key_value_from_atom(ctx, atom)
}

pub fn value_is_callable(ctx: &VmContext, value: Value) -> bool {
    if ctx.validate_value(value).is_err() {
        return false;
    }
    let Some(oh) = value.as_object() else {
        return false;
    };
    let mut cur = oh;
    for _ in 0..64 {
        let Ok(o) = ctx.heap.get_object(cur) else {
            return false;
        };
        match &o.kind {
            ObjectKind::Function(_) | ObjectKind::BoundFunction(_) => return true,
            ObjectKind::HostObject(h) => return h.callable,
            ObjectKind::Proxy {
                target,
                revoked: false,
                ..
            } => cur = *target,
            _ => return false,
        }
    }
    false
}

pub fn value_is_constructable(ctx: &VmContext, value: Value) -> bool {
    if ctx.validate_value(value).is_err() {
        return false;
    }
    let Some(oh) = value.as_object() else {
        return false;
    };
    let mut cur = oh;
    for _ in 0..64 {
        let Ok(o) = ctx.heap.get_object(cur) else {
            return false;
        };
        match &o.kind {
            ObjectKind::Function(fd) => {
                return match fd.target {
                    negu_gc::FunctionTarget::Bytecode { module_id, fn_idx } => ctx
                        .modules
                        .get(module_id as usize)
                        .and_then(|m| m.module.functions().get(fn_idx as usize))
                        .is_some_and(|f| {
                            (f.flags
                                & (negu_bytecode::fn_flags::ARROW
                                    | negu_bytecode::fn_flags::GENERATOR
                                    | negu_bytecode::fn_flags::ASYNC))
                                == 0
                        }),
                    negu_gc::FunctionTarget::Native(_) => true,
                    negu_gc::FunctionTarget::Host(_) => true,
                };
            }
            ObjectKind::BoundFunction(bf) => {
                return value_is_constructable(ctx, Value::from_object(bf.target));
            }
            ObjectKind::HostObject(h) => return h.callable && h.constructable,
            ObjectKind::Proxy {
                target,
                revoked: false,
                ..
            } => cur = *target,
            _ => return false,
        }
    }
    false
}

pub fn call_method(
    ctx: &mut VmContext,
    budget: usize,
    receiver: Value,
    key: Value,
    args: &[Value],
) -> Result<Value, VmError> {
    let oh = validate_object(ctx, receiver)?;
    let atom = key_atom(ctx, key)?;
    let scope = ctx.roots.open_scope();
    ctx.roots.push(receiver);
    ctx.roots.push(key);
    for &a in args {
        ctx.roots.push(a);
    }
    let res = with_runner(ctx, budget, |r| {
        let get = r.host_get_property(oh, atom, 0)?;
        if !get.found || !value_is_callable(r.ctx, get.value) {
            return Err(VmError::TypeError);
        }
        let callee = get.value;
        r.ctx.roots.push(callee);
        let res = r.invoke_callback(callee, receiver, args);
        r.handle_callback_err(res, 0)
    });
    ctx.roots.close_scope(scope);
    res
}

pub fn construct(
    ctx: &mut VmContext,
    budget: usize,
    callee: Value,
    args: &[Value],
) -> Result<Value, VmError> {
    ctx.validate_value(callee)?;
    for &a in args {
        ctx.validate_value(a)?;
    }
    if !value_is_callable(ctx, callee) || !value_is_constructable(ctx, callee) {
        return Err(VmError::TypeError);
    }
    let scope = ctx.roots.open_scope();
    ctx.roots.push(callee);
    for &a in args {
        ctx.roots.push(a);
    }
    let res = with_runner(ctx, budget, |r| {
        r.invoke_function(callee, Value::UNDEFINED, args, true)
    });
    ctx.roots.close_scope(scope);
    res
}

pub fn host_object_new(
    ctx: &mut VmContext,
    type_id: u64,
    token: u64,
    data: usize,
    ops: HostObjectOps,
    finalizer: Option<Box<dyn FnOnce()>>,
) -> Result<Value, VmError> {
    let proto = ctx.intrinsics.object_proto;
    ctx.host_object_register(token, ops, finalizer);
    let h = match ctx.heap.alloc_host_object(
        Some(proto),
        type_id,
        token,
        data,
        false,
        false,
        &ctx_roots!(ctx),
    ) {
        Ok(h) => h,
        Err(_) => {
            let _ = ctx.host_objects.remove(&token);
            return Err(VmError::OutOfMemory);
        }
    };
    Ok(Value::from_object(h))
}

pub fn host_function_new(
    ctx: &mut VmContext,
    name: &str,
    arity: u8,
    token: u64,
    data: usize,
    ops: HostObjectOps,
    finalizer: Option<Box<dyn FnOnce()>>,
) -> Result<Value, VmError> {
    let proto = ctx.intrinsics.function_proto;
    ctx.host_object_register(token, ops, finalizer);
    let h =
        match ctx
            .heap
            .alloc_host_object(Some(proto), 0, token, data, true, false, &ctx_roots!(ctx))
        {
            Ok(h) => h,
            Err(_) => {
                let _ = ctx.host_objects.remove(&token);
                return Err(VmError::OutOfMemory);
            }
        };
    let value = Value::from_object(h);
    let scope = ctx.roots.open_scope();
    ctx.roots.push(value);
    let res = (|| -> Result<(), VmError> {
        let len_atom = well_known::LENGTH;
        let name_atom = well_known::NAME;
        let attrs = negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::CONFIGURABLE);
        let name_sh = ctx.heap.alloc_str(name, &ctx_roots!(ctx))?;
        let roots = ctx_roots!(ctx);
        ctx.heap
            .set_property_attrs(h, len_atom, Value::from_int32(arity as i32), attrs, &roots)?;
        let roots = ctx_roots!(ctx);
        ctx.heap
            .set_property_attrs(h, name_atom, Value::from_string(name_sh), attrs, &roots)?;
        Ok(())
    })();
    ctx.roots.close_scope(scope);
    if let Err(err) = res {
        let _ = ctx.host_objects.remove(&token);
        return Err(err);
    }
    Ok(value)
}

pub fn host_object_type(ctx: &VmContext, value: Value) -> Option<u64> {
    ctx.validate_value(value).ok()?;
    let oh = value.as_object()?;
    let obj = ctx.heap.get_object(oh).ok()?;
    if let ObjectKind::HostObject(h) = &obj.kind
        && !h.callable
    {
        Some(h.type_id)
    } else {
        None
    }
}

pub fn host_object_data(ctx: &VmContext, value: Value, expected_type_id: u64) -> Option<usize> {
    ctx.validate_value(value).ok()?;
    let oh = value.as_object()?;
    let obj = ctx.heap.get_object(oh).ok()?;
    if let ObjectKind::HostObject(h) = &obj.kind
        && !h.callable
        && h.type_id == expected_type_id
    {
        Some(h.data)
    } else {
        None
    }
}

pub fn persistent_ref_new(ctx: &mut VmContext, value: Value) -> Result<(u32, u32), VmError> {
    ctx.validate_value(value)?;
    Ok(ctx.persistent_ref_new(value))
}

pub fn persistent_ref_get(ctx: &VmContext, slot: u32, generation: u32) -> Option<Value> {
    ctx.persistent_ref_get(slot, generation)
}

pub fn persistent_ref_free(ctx: &mut VmContext, slot: u32, generation: u32) -> bool {
    ctx.persistent_ref_free(slot, generation)
}

pub fn array_new(ctx: &mut VmContext, length: usize) -> Result<Value, VmError> {
    let proto = ctx.intrinsics.array_proto;
    let roots = ctx_roots!(ctx);
    let h = ctx.heap.alloc_array(Some(proto), &roots)?;
    if length > 0 {
        let scope = ctx.roots.open_scope();
        ctx.roots.push(Value::from_object(h));
        let res = {
            let roots = ctx_roots!(ctx);
            ctx.heap.array_set_length(h, length, &ctx.atoms, &roots)
        };
        ctx.roots.close_scope(scope);
        res?;
    }
    Ok(Value::from_object(h))
}

pub fn array_length(ctx: &mut VmContext, array: Value) -> Result<usize, VmError> {
    let oh = validate_object(ctx, array)?;
    match &ctx.heap.get_object(oh)?.kind {
        ObjectKind::Array(_) => Ok(ctx.heap.array_len(oh)?),
        _ => Err(VmError::TypeError),
    }
}

pub fn array_get(
    ctx: &mut VmContext,
    budget: usize,
    array: Value,
    index: usize,
) -> Result<GetResult, VmError> {
    let oh = validate_object(ctx, array)?;
    if !matches!(ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_)) {
        return Err(VmError::TypeError);
    }
    let scope = ctx.roots.open_scope();
    ctx.roots.push(array);
    let res = with_runner(ctx, budget, |r| {
        let present = r.has_elem(oh, index, 0)?;
        let value = if present {
            r.sequence_get(oh, index, 0)?
        } else {
            Value::UNDEFINED
        };
        Ok(GetResult {
            found: present,
            value,
        })
    });
    ctx.roots.close_scope(scope);
    res
}

pub fn array_set(
    ctx: &mut VmContext,
    budget: usize,
    array: Value,
    index: usize,
    value: Value,
) -> Result<SetOutcome, VmError> {
    let oh = validate_object(ctx, array)?;
    if !matches!(ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_)) {
        return Err(VmError::TypeError);
    }
    let scope = ctx.roots.open_scope();
    ctx.roots.push(array);
    ctx.roots.push(value);
    let res = with_runner(ctx, budget, |r| {
        let accepted = r.write_array_index(oh, index, value)?;
        Ok(if accepted {
            SetOutcome::Accepted
        } else {
            SetOutcome::Rejected
        })
    });
    ctx.roots.close_scope(scope);
    res
}

pub fn arraybuffer_new(ctx: &mut VmContext, length: usize) -> Result<Value, VmError> {
    let proto = ctx
        .intrinsics
        .modern()
        .map_err(|_| VmError::TypeError)?
        .array_buffer_proto;
    let roots = ctx_roots!(ctx);
    let h = ctx
        .heap
        .alloc_array_buffer(Some(proto), length, &roots)
        .map_err(VmError::from)?;
    Ok(Value::from_object(h))
}

pub fn arraybuffer_size(ctx: &mut VmContext, value: Value) -> Result<usize, VmError> {
    let oh = validate_object(ctx, value)?;
    match &ctx.heap.get_object(oh)?.kind {
        ObjectKind::ArrayBuffer(bytes) => Ok(bytes.len()),
        _ => Err(VmError::TypeError),
    }
}

pub fn arraybuffer_read(
    ctx: &mut VmContext,
    value: Value,
    offset: usize,
    dst: &mut [u8],
) -> Result<(), VmError> {
    let oh = validate_object(ctx, value)?;
    let end = offset.checked_add(dst.len()).ok_or(VmError::TypeError)?;
    let ObjectKind::ArrayBuffer(bytes) = &ctx.heap.get_object(oh)?.kind else {
        return Err(VmError::TypeError);
    };
    let Some(src) = bytes.get(offset..end) else {
        return Err(VmError::TypeError);
    };
    dst.copy_from_slice(src);
    Ok(())
}

pub fn arraybuffer_write(
    ctx: &mut VmContext,
    value: Value,
    offset: usize,
    src: &[u8],
) -> Result<(), VmError> {
    let oh = validate_object(ctx, value)?;
    let end = offset.checked_add(src.len()).ok_or(VmError::TypeError)?;
    let ObjectKind::ArrayBuffer(bytes) = &mut ctx.heap.get_object_mut(oh)?.kind else {
        return Err(VmError::TypeError);
    };
    let Some(dst) = bytes.get_mut(offset..end) else {
        return Err(VmError::TypeError);
    };
    dst.copy_from_slice(src);
    Ok(())
}

pub fn typedarray_info(ctx: &mut VmContext, value: Value) -> Result<TypedArrayInfo, VmError> {
    let oh = validate_object(ctx, value)?;
    let (buffer, kind, byte_offset, length) = match &ctx.heap.get_object(oh)?.kind {
        ObjectKind::TypedArray(ta) => (ta.buffer, ta.kind, ta.byte_offset, ta.length),
        _ => return Err(VmError::TypeError),
    };
    let total = match &ctx.heap.get_object(buffer)?.kind {
        ObjectKind::ArrayBuffer(bytes) => bytes.len(),
        ObjectKind::SharedArrayBuffer(bytes) => bytes.len(),
        _ => return Err(VmError::TypeError),
    };
    let element_size = kind.byte_width();
    let byte_length = length.checked_mul(element_size).ok_or(VmError::TypeError)?;
    if byte_offset
        .checked_add(byte_length)
        .is_none_or(|end| end > total)
    {
        return Err(VmError::TypeError);
    }
    Ok(TypedArrayInfo {
        kind,
        element_size,
        byte_offset,
        byte_length,
        length,
        buffer: Value::from_object(buffer),
    })
}

impl<const NANO: bool> Runner<'_, NANO> {
    pub(crate) fn host_has_property(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        own_only: bool,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        if self.is_proxy(oh) {
            return self.proxy_has(oh, atom, stop_depth);
        }
        if self.host_object_meta(oh).is_some()
            && let Some(h) = self.host_object_has_key(oh, atom, own_only, stop_depth)?
        {
            return Ok(h);
        }
        if atom == well_known::LENGTH
            && matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_))
        {
            return Ok(true);
        }
        if let Some(idx) = parse_canonical_index(&self.ctx.atoms, atom) {
            let kind = &self.ctx.heap.get_object(oh)?.kind;
            match kind {
                ObjectKind::Array(a) => {
                    if a.has(idx) {
                        return Ok(true);
                    }
                }
                ObjectKind::TypedArray(t) if !NANO => {
                    if idx < t.length {
                        return Ok(true);
                    }
                }
                ObjectKind::PrimitiveWrapper(v)
                    if v.as_string().is_some_and(|sh| {
                        self.ctx.heap.string_len(sh).is_ok_and(|len| idx < len)
                    }) =>
                {
                    return Ok(true);
                }
                _ => {}
            }
        }
        let has = if own_only {
            self.ctx.heap.has_own_property(oh, atom)?
        } else {
            self.ctx.heap.has_property(oh, atom)?
        };
        Ok(has)
    }

    pub(crate) fn host_get_property(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<GetResult, VmError> {
        if self.is_proxy(oh) {
            let value = self.proxy_get(oh, atom, Value::from_object(oh), stop_depth)?;
            // Un get de proxy puede sintetizar undefined. Consultar has
            // ejecutaría una segunda trampa observable que JS no pidió.
            return Ok(GetResult { found: true, value });
        }
        if self.host_object_meta(oh).is_some()
            && let Some(value) = self.host_object_get_key(oh, atom, stop_depth)?
        {
            return Ok(GetResult { found: true, value });
        }
        let found = self.host_has_property(oh, atom, false, stop_depth)?;
        let value = if found {
            if self.host_object_meta(oh).is_some() {
                self.read_prop_value_no_host(Value::from_object(oh), atom, stop_depth)?
            } else {
                self.read_prop_value(Value::from_object(oh), atom, stop_depth)?
            }
        } else {
            Value::UNDEFINED
        };
        Ok(GetResult { found, value })
    }

    pub(crate) fn host_set_property(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        value: Value,
        stop_depth: usize,
    ) -> Result<SetOutcome, VmError> {
        if self.is_proxy(oh) {
            let ok = self.proxy_set(oh, atom, value, Value::from_object(oh), stop_depth)?;
            return Ok(if ok {
                SetOutcome::Accepted
            } else {
                SetOutcome::Rejected
            });
        }
        if self.host_object_meta(oh).is_some()
            && let Some(accepted) = self.host_object_set_key(oh, atom, value, stop_depth)?
        {
            return Ok(if accepted {
                SetOutcome::Accepted
            } else {
                SetOutcome::Rejected
            });
        }
        if atom == well_known::LENGTH
            && matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_))
        {
            let ok = self.set_array_length(oh, value, false, stop_depth)?;
            return Ok(if ok {
                SetOutcome::Accepted
            } else {
                SetOutcome::Rejected
            });
        }
        if let Some(idx) = parse_canonical_index(&self.ctx.atoms, atom) {
            if matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_)) {
                let ok = self.write_array_index(oh, idx, value)?;
                return Ok(if ok {
                    SetOutcome::Accepted
                } else {
                    SetOutcome::Rejected
                });
            }
            if !NANO
                && matches!(
                    self.ctx.heap.get_object(oh)?.kind,
                    ObjectKind::TypedArray(_)
                )
            {
                let ok = self.typed_array_set(oh, idx, value, stop_depth)?;
                return Ok(if ok {
                    SetOutcome::Accepted
                } else {
                    SetOutcome::Rejected
                });
            }
        }
        if let Some(setter_opt) = self.find_accessor_setter(oh, atom)? {
            return match setter_opt {
                Some(setter) => {
                    let scope = self.ctx.roots.open_scope();
                    self.ctx.roots.push(Value::from_object(oh));
                    self.ctx.roots.push(value);
                    let r = self.invoke_callback(setter, Value::from_object(oh), &[value]);
                    let r = self.handle_callback_err(r, stop_depth);
                    self.ctx.roots.close_scope(scope);
                    r?;
                    Ok(SetOutcome::Accepted)
                }
                None => Ok(SetOutcome::Rejected),
            };
        }
        let roots = ctx_roots!(self.ctx);
        let ok = self.ctx.heap.set_property_attrs_checked(
            oh,
            atom,
            value,
            negu_runtime::PropertyAttrs::DATA_DEFAULT,
            &roots,
        )?;
        Ok(if ok {
            SetOutcome::Accepted
        } else {
            SetOutcome::Rejected
        })
    }

    pub(crate) fn host_delete_property(
        &mut self,
        oh: ObjectHandle,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        if self.is_proxy(oh) {
            return self.proxy_delete(oh, atom, stop_depth);
        }
        let mut deleted = if let Some(d) = self.host_object_delete_key(oh, atom, stop_depth)? {
            d
        } else {
            self.ctx.heap.delete_property(oh, atom)?
        };
        if deleted
            && let Some(i) = parse_canonical_index(&self.ctx.atoms, atom)
            && let ObjectKind::Array(arr) = &self.ctx.heap.get_object(oh)?.kind
            && arr.has(i)
        {
            deleted = !self.ctx.heap.is_sealed(oh)?;
            if deleted {
                let roots = ctx_roots!(self.ctx);
                self.ctx.heap.array_set(oh, i, Value::HOLE, &roots)?;
            }
        }
        Ok(deleted)
    }

    pub(crate) fn host_object_keys(
        &mut self,
        oh: ObjectHandle,
        flags: u32,
        _stop_depth: usize,
    ) -> Result<Value, VmError> {
        let include_proto = (flags & KEYS_INCLUDE_PROTOTYPE) != 0;
        let include_non_enum = (flags & KEYS_INCLUDE_NON_ENUMERABLE) != 0;
        let include_symbols = (flags & KEYS_INCLUDE_SYMBOLS) != 0;
        if self.is_proxy(oh) && !include_proto && !include_non_enum && !include_symbols {
            return self.enumerable_properties(
                negu_builtins::native::OBJECT_KEYS,
                Value::from_object(oh),
                0,
            );
        }
        let mut atoms: Vec<AtomId> = Vec::new();
        if include_proto {
            let scope = self.ctx.roots.open_scope();
            self.ctx.roots.push(Value::from_object(oh));
            let mut cur = Some(oh);
            let mut guard = 0usize;
            while let Some(h) = cur {
                if guard >= 256 {
                    break;
                }
                guard += 1;
                let keys = self.object_keys_sorted(h, !include_non_enum)?;
                for atom in keys {
                    if !atoms.contains(&atom) {
                        atoms.push(atom);
                    }
                }
                cur = if self.is_proxy(h) {
                    self.proxy_get_proto(h, 0)?.as_object()
                } else {
                    self.ctx.heap.get_prototype(h)?
                };
            }
            self.ctx.roots.close_scope(scope);
        } else {
            atoms = self.object_keys_sorted(oh, !include_non_enum)?;
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(oh));
        let res = (|| -> Result<Value, VmError> {
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &ctx_roots!(self.ctx))?;
            self.ctx.roots.push(Value::from_object(arr));
            for atom in atoms {
                if self.ctx.atoms.is_private_atom(atom) {
                    continue;
                }
                if !include_symbols && self.ctx.atoms.is_symbol_atom(atom) {
                    continue;
                }
                let key = key_value_from_atom(self.ctx, atom)?;
                let value = key;
                self.ctx.roots.push(value);
                let roots = ctx_roots!(self.ctx);
                self.ctx.heap.array_push(arr, value, &roots)?;
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
}
