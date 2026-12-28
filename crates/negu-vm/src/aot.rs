//! Contrato seguro (`#![no_std]`, cero `unsafe`) entre el backend opcional
//! `negu-aot` y el runtime compartido de `negu-vm` (`ADR-0032`).
//!
//! Ninguna semántica ECMAScript se duplica fuera de `negu-vm`: los helpers
//! reutilizan directamente `Runner`, `Heap`, `ops` y las ICs de `Tier1State`.

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use negu_bytecode::{Constant, op};
use negu_gc::{ArrayStorage, FunctionTarget, ObjectKind, Tracer};
use negu_runtime::{JsErrorKind, JsString, ObjectHandle, Value, atom::well_known, ops as num_ops};

use crate::context::{VmContext, VmError};
use crate::frame::{CallFrame, ContextRoots};
use crate::{Runner, ops};

/// Resultado de invocar código nativo AOT o un helper del runtime compartido.
#[derive(Clone, Debug)]
pub enum AotCallOutcome {
    Ok(Value),
    Thrown(Value),
    MotorErr(VmError),
}

/// Trazador de raíces vivas en marcos nativos (`AotFrame`) durante cualquier
/// ciclo de GC disparado desde `negu-vm` o `negu-gc`.
pub trait AotRootTracer {
    fn trace_roots(&self, tracer: &mut Tracer<'_>);
}

/// Gancho opcional que permite a `negu-vm` (y builtins como `Array.sort` o
/// reacciones de `Promise`) despachar funciones ya compiladas por `negu-aot`.
pub trait AotDispatcher {
    #[allow(clippy::too_many_arguments)]
    fn invoke(
        &self,
        ctx: &mut VmContext,
        mod_id: u32,
        fn_idx: u32,
        closure: Option<ObjectHandle>,
        this_val: Value,
        args: &[Value],
        budget: &mut usize,
    ) -> Option<AotCallOutcome>;
}

macro_rules! ctx_roots {
    ($ctx:expr) => {
        ContextRoots {
            intrinsics: &$ctx.intrinsics,
            extra: &$ctx.roots,
            jobs: &$ctx.jobs,
            modules: &$ctx.modules,
            module_generations: &$ctx.module_generations,
            modern: $ctx.modern.as_deref(),
            aot_roots: $ctx.aot_root_tracer.as_deref(),
        }
    };
}

#[inline]
fn runner_for<'a>(
    ctx: &'a mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    budget: usize,
) -> Runner<'a> {
    Runner {
        ctx,
        budget,
        regs: Vec::new(),
        frames: vec![CallFrame {
            module_id: mod_id,
            fn_idx,
            pc: site_pc,
            reg_base: 0,
            frame_size: 0,
            closure,
            this_val,
            construct_obj: None,
            new_target: Value::UNDEFINED,
            is_derived_ctor: false,
            super_pending: false,
            generator_obj: None,
            pending: None,
            args: None,
        }],
        iter_stack: Vec::new(),
        acc: Value::UNDEFINED,
        temp: Value::UNDEFINED,
        last_thrown: None,
        skip_root_handlers: true,
        active_joins: Vec::new(),
        native_new_target: Value::UNDEFINED,
    }
}

#[inline]
fn finish_unit(runner: &mut Runner<'_>, res: Result<(), VmError>) -> AotCallOutcome {
    match res {
        Ok(()) => AotCallOutcome::Ok(runner.acc),
        Err(VmError::UncaughtException { .. }) => match runner.last_thrown.take() {
            Some(v) => AotCallOutcome::Thrown(v),
            None => AotCallOutcome::MotorErr(VmError::TypeError),
        },
        Err(e) => AotCallOutcome::MotorErr(e),
    }
}

#[inline]
fn finish_val(runner: &mut Runner<'_>, res: Result<Value, VmError>) -> AotCallOutcome {
    match res {
        Ok(v) => AotCallOutcome::Ok(v),
        Err(VmError::UncaughtException { .. }) => match runner.last_thrown.take() {
            Some(v) => AotCallOutcome::Thrown(v),
            None => AotCallOutcome::MotorErr(VmError::TypeError),
        },
        Err(e) => AotCallOutcome::MotorErr(e),
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn with_runner_unit<F>(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    budget: &mut usize,
    f: F,
) -> AotCallOutcome
where
    F: FnOnce(&mut Runner<'_>) -> Result<(), VmError>,
{
    let mut runner = runner_for(ctx, mod_id, fn_idx, site_pc, closure, this_val, *budget);
    let res = f(&mut runner);
    *budget = runner.budget;
    finish_unit(&mut runner, res)
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn with_runner_val<F>(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    budget: &mut usize,
    f: F,
) -> AotCallOutcome
where
    F: FnOnce(&mut Runner<'_>) -> Result<Value, VmError>,
{
    let mut runner = runner_for(ctx, mod_id, fn_idx, site_pc, closure, this_val, *budget);
    let res = f(&mut runner);
    *budget = runner.budget;
    finish_val(&mut runner, res)
}

/// Resuelve una constante del pool del módulo `mod_id` ya materializada.
#[inline]
pub fn load_const(ctx: &VmContext, mod_id: u32, const_idx: usize) -> Result<Value, VmError> {
    if !ctx.is_module_active(mod_id) {
        return Err(VmError::InvalidProgram);
    }
    let loaded = ctx
        .modules
        .get(mod_id as usize)
        .ok_or(VmError::InvalidBytecode)?;
    let c = loaded
        .module
        .constants()
        .get(const_idx)
        .ok_or(VmError::InvalidBytecode)?;
    Ok(match *c {
        Constant::Undefined => Value::UNDEFINED,
        Constant::Null => Value::NULL,
        Constant::Bool(b) => Value::from_bool(b),
        Constant::Int32(n) => Value::from_int32(n),
        Constant::Float64(bits) => Value::from_f64(f64::from_bits(bits)),
        Constant::String(_) => {
            let h = loaded
                .string_consts
                .get(const_idx)
                .and_then(|o| *o)
                .ok_or(VmError::InvalidBytecode)?;
            Value::from_string(h)
        }
        Constant::BigInt(_) => {
            let h = loaded
                .bigint_consts
                .get(const_idx)
                .and_then(|o| *o)
                .ok_or(VmError::InvalidBytecode)?;
            Value::from_bigint(h)
        }
        Constant::Function(_) => Value::UNDEFINED,
    })
}

#[inline]
pub fn to_bool(ctx: &VmContext, val: Value) -> bool {
    ops::to_boolean(&ctx.heap, val)
}

#[allow(clippy::too_many_arguments)]
pub fn add(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    lhs: Value,
    rhs: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    if !lhs.is_object() && !rhs.is_object() && !lhs.is_bigint() && !rhs.is_bigint() {
        if let (Some(a), Some(b)) = (lhs.as_number(), rhs.as_number())
            && !lhs.is_string()
            && !rhs.is_string()
        {
            return AotCallOutcome::Ok(Value::from_f64(a + b));
        }
        if let (Some(sa), Some(sb)) = (lhs.as_string(), rhs.as_string()) {
            let roots = ctx_roots!(ctx);
            return match ctx.heap.concat_strings(sa, sb, &roots) {
                Ok(h) => AotCallOutcome::Ok(Value::from_string(h)),
                Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
            };
        }
    }
    with_runner_unit(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.slow_add(lhs, rhs, 0),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn num_binop(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    opcode: u8,
    lhs: Value,
    rhs: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    if !lhs.is_bigint()
        && !rhs.is_bigint()
        && let (Some(a), Some(b)) = (lhs.as_number(), rhs.as_number())
    {
        let out = match opcode {
            op::SUB => a - b,
            op::MUL => a * b,
            op::DIV => a / b,
            op::REM => a % b,
            op::POW => negu_runtime::pow_f64(a, b),
            _ => {
                return with_runner_unit(
                    ctx,
                    mod_id,
                    fn_idx,
                    site_pc,
                    closure,
                    this_val,
                    budget,
                    |r| r.slow_num_binop(opcode, lhs, rhs, 0),
                );
            }
        };
        return AotCallOutcome::Ok(Value::from_f64(out));
    }
    with_runner_unit(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.slow_num_binop(opcode, lhs, rhs, 0),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn bitop(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    opcode: u8,
    lhs: Value,
    rhs: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    with_runner_unit(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.slow_bitop(opcode, lhs, rhs, 0),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn cmp(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    opcode: u8,
    lhs: Value,
    rhs: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    with_runner_unit(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.slow_cmp(opcode, lhs, rhs, 0),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn eq(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    lhs: Value,
    rhs: Value,
    strict: bool,
    negate: bool,
    budget: &mut usize,
) -> AotCallOutcome {
    if !strict && lhs.is_object() != rhs.is_object() {
        return with_runner_val(
            ctx,
            mod_id,
            fn_idx,
            site_pc,
            closure,
            this_val,
            budget,
            |r| {
                let b = r.abstract_eq_eval(lhs, rhs, 0)?;
                Ok(Value::from_bool(if negate { !b } else { b }))
            },
        );
    }
    let res = if strict {
        ops::strict_eq(&ctx.heap, lhs, rhs)
    } else {
        ops::abstract_eq(&ctx.heap, lhs, rhs)
    };
    match res {
        Ok(b) => AotCallOutcome::Ok(Value::from_bool(if negate { !b } else { b })),
        Err(e) => AotCallOutcome::MotorErr(e),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn unary(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    opcode: u8,
    val: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    match opcode {
        op::NEG => {
            if val.is_object() {
                return with_runner_val(
                    ctx,
                    mod_id,
                    fn_idx,
                    site_pc,
                    closure,
                    this_val,
                    budget,
                    |r| {
                        let p =
                            r.coerce_primitive(val, crate::stdlib1::PrimitiveHint::Number, 0)?;
                        if let Some(bh) = p.as_bigint() {
                            let neg = r.ctx.heap.get_bigint(bh)?.neg();
                            let roots = ctx_roots!(r.ctx);
                            return Ok(Value::from_bigint(r.ctx.heap.alloc_bigint(neg, &roots)?));
                        }
                        Ok(Value::from_f64(-ops::to_number(&r.ctx.heap, p)))
                    },
                );
            }
            if let Some(bh) = val.as_bigint() {
                let neg = match ctx.heap.get_bigint(bh) {
                    Ok(b) => b.neg(),
                    Err(e) => return AotCallOutcome::MotorErr(VmError::from(e)),
                };
                let roots = ctx_roots!(ctx);
                match ctx.heap.alloc_bigint(neg, &roots) {
                    Ok(h) => AotCallOutcome::Ok(Value::from_bigint(h)),
                    Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
                }
            } else {
                let v = num_ops::neg(val)
                    .unwrap_or_else(|| Value::from_f64(-ops::to_number(&ctx.heap, val)));
                AotCallOutcome::Ok(v)
            }
        }
        op::POS => {
            if val.is_object() {
                return with_runner_val(
                    ctx,
                    mod_id,
                    fn_idx,
                    site_pc,
                    closure,
                    this_val,
                    budget,
                    |r| {
                        let p =
                            r.coerce_primitive(val, crate::stdlib1::PrimitiveHint::Number, 0)?;
                        if p.is_bigint() {
                            r.throw_new_error(
                                JsErrorKind::TypeError,
                                "no se puede aplicar + unario a BigInt",
                                0,
                            )?;
                            return Ok(Value::UNDEFINED);
                        }
                        if p.is_symbol() {
                            r.throw_new_error(
                                JsErrorKind::TypeError,
                                "Cannot convert a Symbol value to a number",
                                0,
                            )?;
                            return Ok(Value::UNDEFINED);
                        }
                        Ok(Value::from_f64(ops::to_number(&r.ctx.heap, p)))
                    },
                );
            }
            if val.is_bigint() {
                return with_runner_val(
                    ctx,
                    mod_id,
                    fn_idx,
                    site_pc,
                    closure,
                    this_val,
                    budget,
                    |r| {
                        r.throw_new_error(
                            JsErrorKind::TypeError,
                            "no se puede aplicar + unario a BigInt",
                            0,
                        )?;
                        Ok(Value::UNDEFINED)
                    },
                );
            }
            if val.is_symbol() {
                return with_runner_val(
                    ctx,
                    mod_id,
                    fn_idx,
                    site_pc,
                    closure,
                    this_val,
                    budget,
                    |r| {
                        r.throw_new_error(
                            JsErrorKind::TypeError,
                            "Cannot convert a Symbol value to a number",
                            0,
                        )?;
                        Ok(Value::UNDEFINED)
                    },
                );
            }
            AotCallOutcome::Ok(Value::from_f64(ops::to_number(&ctx.heap, val)))
        }
        op::BIT_NOT => {
            if val.is_object() {
                return with_runner_val(
                    ctx,
                    mod_id,
                    fn_idx,
                    site_pc,
                    closure,
                    this_val,
                    budget,
                    |r| {
                        let p =
                            r.coerce_primitive(val, crate::stdlib1::PrimitiveHint::Number, 0)?;
                        if let Some(bh) = p.as_bigint() {
                            let inv = r.ctx.heap.get_bigint(bh)?.bit_not();
                            let roots = ctx_roots!(r.ctx);
                            return Ok(Value::from_bigint(r.ctx.heap.alloc_bigint(inv, &roots)?));
                        }
                        let n = negu_runtime::to_int32_bits(ops::to_number(&r.ctx.heap, p));
                        Ok(Value::from_int32(!n))
                    },
                );
            }
            if let Some(bh) = val.as_bigint() {
                let inv = match ctx.heap.get_bigint(bh) {
                    Ok(b) => b.bit_not(),
                    Err(e) => return AotCallOutcome::MotorErr(VmError::from(e)),
                };
                let roots = ctx_roots!(ctx);
                match ctx.heap.alloc_bigint(inv, &roots) {
                    Ok(h) => AotCallOutcome::Ok(Value::from_bigint(h)),
                    Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
                }
            } else {
                let n = negu_runtime::to_int32_bits(ops::to_number(&ctx.heap, val));
                AotCallOutcome::Ok(Value::from_int32(!n))
            }
        }
        op::LOG_NOT => AotCallOutcome::Ok(Value::from_bool(!ops::to_boolean(&ctx.heap, val))),
        op::TYPEOF => {
            let t = ops::typeof_str(&ctx.heap, val);
            let roots = ctx_roots!(ctx);
            match ctx.heap.alloc_str(t, &roots) {
                Ok(h) => AotCallOutcome::Ok(Value::from_string(h)),
                Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
            }
        }
        _ => AotCallOutcome::MotorErr(VmError::InvalidBytecode),
    }
}

/// Ejecuta `ToNumeric(val)` seguido de `±1`/`±1n` para `op::INC` y `op::DEC`.
/// Devuelve `(outcome, old_numeric_value)`.
#[allow(clippy::too_many_arguments)]
pub fn update(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    opcode: u8,
    operand: Value,
    budget: &mut usize,
) -> (AotCallOutcome, Value) {
    let delta = if opcode == op::INC { 1i32 } else { -1i32 };
    let old_slot = core::cell::Cell::new(Value::UNDEFINED);
    let outcome = with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| {
            let mut val = operand;
            if val.is_object() {
                val = r.coerce_primitive(val, crate::stdlib1::PrimitiveHint::Number, 0)?;
            }
            if val.is_symbol() {
                r.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot convert a Symbol value to a number",
                    0,
                )?;
                return Ok(Value::UNDEFINED);
            }
            if let Some(bh) = val.as_bigint() {
                let scope = r.ctx.roots.open_scope();
                r.ctx.roots.push(val);
                let out = (|| {
                    old_slot.set(val);
                    let cur = r.ctx.heap.get_bigint(bh)?.clone();
                    let one = negu_runtime::JsBigInt::from_i64(1);
                    let next = if delta > 0 {
                        cur.add(&one)
                    } else {
                        cur.sub(&one)
                    };
                    let nh = r.ctx.heap.alloc_bigint(next, &ctx_roots!(r.ctx))?;
                    Ok(Value::from_bigint(nh))
                })();
                r.ctx.roots.close_scope(scope);
                return out;
            }
            let n = ops::to_number(&r.ctx.heap, val);
            old_slot.set(Value::from_f64(n));
            Ok(Value::from_f64(n + delta as f64))
        },
    );
    (outcome, old_slot.get())
}

#[allow(clippy::too_many_arguments)]
pub fn op_in(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    key: Value,
    obj_val: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| match r.eval_in(key, obj_val, 0)? {
            Some(has) => Ok(Value::from_bool(has)),
            None => Ok(Value::UNDEFINED),
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn op_instanceof(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    lhs_val: Value,
    ctor_val: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| match r.eval_instanceof(lhs_val, ctor_val, 0)? {
            Some(res) => Ok(Value::from_bool(res)),
            None => Ok(Value::UNDEFINED),
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn load_global(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    atom_idx: u32,
    budget: &mut usize,
) -> AotCallOutcome {
    let Some(atom) = ctx
        .modules
        .get(mod_id as usize)
        .and_then(|m| m.atom_map.get(atom_idx as usize))
        .copied()
    else {
        return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
    };
    let g_oh = ctx.intrinsics.global_obj;
    if ctx.tier1.has_ic_capacity()
        && let Ok(obj) = ctx.heap.get_object(g_oh)
        && let Some(hit) =
            ctx.tier1
                .lookup_get(mod_id, fn_idx, site_pc, obj.shape, ctx.heap.proto_epoch())
    {
        match hit {
            crate::tier1::GetIcHit::Own(slot) => return AotCallOutcome::Ok(obj.get_slot(slot)),
            crate::tier1::GetIcHit::Proto {
                holder,
                holder_shape,
                slot,
            } => {
                if let Ok(hobj) = ctx.heap.get_object(holder)
                    && hobj.shape == holder_shape
                {
                    return AotCallOutcome::Ok(hobj.get_slot(slot));
                }
            }
        }
    }
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.load_global_cached(atom, mod_id, fn_idx, site_pc, 0),
    )
}

/// Intenta resolver `SET_PROP`/`STORE_GLOBAL` directamente mediante la IC T1
/// sin construir `Runner`, manteniendo exactamente las mismas guardas que
/// `Runner::write_prop_cached`.
fn try_set_prop_ic(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    obj: ObjectHandle,
    atom: negu_runtime::AtomId,
    val: Value,
) -> bool {
    if !ctx.tier1.has_ic_capacity() || ctx.atoms.is_private_atom(atom) {
        return false;
    }
    let (recv_shape, is_fast_kind, is_proto, extensible, is_arr_len) =
        match ctx.heap.get_object(obj) {
            Ok(o) => {
                let is_arr = matches!(o.kind, ObjectKind::Array(_));
                let fast = matches!(
                    o.kind,
                    ObjectKind::Ordinary | ObjectKind::Array(_) | ObjectKind::Function(_)
                );
                (
                    o.shape,
                    fast,
                    o.is_proto(),
                    o.is_extensible(),
                    is_arr && atom == negu_runtime::atom::well_known::LENGTH,
                )
            }
            Err(_) => return false,
        };
    if !is_fast_kind || is_proto || is_arr_len {
        return false;
    }
    let Some(hit) =
        ctx.tier1
            .lookup_set(mod_id, fn_idx, site_pc, recv_shape, ctx.heap.proto_epoch())
    else {
        return false;
    };
    match hit {
        crate::tier1::SetIcHit::Own(slot) => {
            ctx.heap.write_barrier(obj, val);
            if let Ok(o) = ctx.heap.get_object_mut(obj)
                && let Ok(0) = o.set_slot(slot, val)
            {
                return true;
            }
        }
        crate::tier1::SetIcHit::Transition { to_shape, slot } => {
            if ctx.heap.proto_epoch() == ctx.base_proto_epoch
                && extensible
                && slot < negu_runtime::INLINE_SLOTS
            {
                ctx.heap.write_barrier(obj, val);
                if let Ok(o) = ctx.heap.get_object_mut(obj) {
                    o.shape = to_shape;
                    o.inline_slots[slot] = val;
                    return true;
                }
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub fn store_global(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    atom_idx: u32,
    val: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    let Some(atom) = ctx
        .modules
        .get(mod_id as usize)
        .and_then(|m| m.atom_map.get(atom_idx as usize))
        .copied()
    else {
        return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
    };
    let g = ctx.intrinsics.global_obj;
    let is_strict = ctx
        .modules
        .get(mod_id as usize)
        .and_then(|m| m.module.functions().get(fn_idx as usize))
        .is_some_and(|f| (f.flags & negu_bytecode::fn_flags::STRICT) != 0);
    if is_strict && !ctx.heap.has_property(g, atom).unwrap_or(false) {
        return with_runner_val(
            ctx,
            mod_id,
            fn_idx,
            site_pc,
            closure,
            this_val,
            budget,
            |r| {
                let name = r
                    .ctx
                    .atoms
                    .get_utf8_lossy(atom)
                    .unwrap_or_else(|| String::from("<global>"));
                r.throw_new_error(
                    JsErrorKind::ReferenceError,
                    &alloc::format!("{name} is not defined"),
                    0,
                )?;
                Ok(Value::UNDEFINED)
            },
        );
    }
    if try_set_prop_ic(ctx, mod_id, fn_idx, site_pc, g, atom, val) {
        return AotCallOutcome::Ok(val);
    }
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| {
            r.write_prop_cached(g, atom, val, mod_id, fn_idx, site_pc, 0)?;
            Ok(val)
        },
    )
}

pub fn decl_global(ctx: &mut VmContext, mod_id: u32, atom_idx: u32) -> AotCallOutcome {
    let Some(atom) = ctx
        .modules
        .get(mod_id as usize)
        .and_then(|m| m.atom_map.get(atom_idx as usize))
        .copied()
    else {
        return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
    };
    let g = ctx.intrinsics.global_obj;
    if ctx.heap.has_own_property(g, atom).unwrap_or(false) {
        return AotCallOutcome::Ok(Value::UNDEFINED);
    }
    let roots = ctx_roots!(ctx);
    match ctx.heap.set_property(g, atom, Value::UNDEFINED, &roots) {
        Ok(()) => AotCallOutcome::Ok(Value::UNDEFINED),
        Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn typeof_global(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    atom_idx: u32,
    budget: &mut usize,
) -> AotCallOutcome {
    let Some(atom) = ctx
        .modules
        .get(mod_id as usize)
        .and_then(|m| m.atom_map.get(atom_idx as usize))
        .copied()
    else {
        return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
    };
    let g = ctx.intrinsics.global_obj;
    if !ctx.heap.has_property(g, atom).unwrap_or(false) {
        let roots = ctx_roots!(ctx);
        return match ctx.heap.alloc_str("undefined", &roots) {
            Ok(h) => AotCallOutcome::Ok(Value::from_string(h)),
            Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
        };
    }
    let fast_val = if let Ok(obj) = ctx.heap.get_object(g)
        && !matches!(obj.kind, ObjectKind::Proxy { .. })
        && let Some(shape) = ctx.heap.shapes.get(obj.shape)
        && let Some(desc) = shape.lookup(atom)
        && !desc.attrs.is_accessor()
    {
        Some(obj.get_slot(desc.slot as usize))
    } else {
        None
    };
    if let Some(val) = fast_val {
        let t = ops::typeof_str(&ctx.heap, val);
        let roots = ctx_roots!(ctx);
        return match ctx.heap.alloc_str(t, &roots) {
            Ok(h) => AotCallOutcome::Ok(Value::from_string(h)),
            Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
        };
    }
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| {
            let val = r.read_prop_value(Value::from_object(g), atom, 0)?;
            let t = ops::typeof_str(&r.ctx.heap, val);
            Ok(Value::from_string(
                r.ctx.heap.alloc_str(t, &ctx_roots!(r.ctx))?,
            ))
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn get_prop(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    obj_val: Value,
    atom_idx: u32,
    budget: &mut usize,
) -> AotCallOutcome {
    let Some(atom) = ctx
        .modules
        .get(mod_id as usize)
        .and_then(|m| m.atom_map.get(atom_idx as usize))
        .copied()
    else {
        return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
    };
    if obj_val.is_null() || obj_val.is_undefined() {
        return with_runner_val(
            ctx,
            mod_id,
            fn_idx,
            site_pc,
            closure,
            this_val,
            budget,
            |r| {
                r.throw_new_error(
                    JsErrorKind::TypeError,
                    "no se puede leer propiedad de null o undefined",
                    0,
                )?;
                Ok(Value::UNDEFINED)
            },
        );
    }
    if atom == well_known::LENGTH {
        if let Some(oh) = obj_val.as_object()
            && let Ok(obj) = ctx.heap.get_object(oh)
            && let ObjectKind::Array(arr) = &obj.kind
        {
            return AotCallOutcome::Ok(Value::from_int32(arr.len() as i32));
        }
        if let Some(sh) = obj_val.as_string()
            && let Ok(len) = ctx.heap.string_len(sh)
        {
            return AotCallOutcome::Ok(Value::from_int32(len as i32));
        }
    }
    if ctx.tier1.has_ic_capacity()
        && atom != well_known::LENGTH
        && !ctx.atoms.is_private_atom(atom)
        && let Some(oh) = obj_val.as_object()
        && let Ok(obj) = ctx.heap.get_object(oh)
        && matches!(
            obj.kind,
            ObjectKind::Ordinary | ObjectKind::Array(_) | ObjectKind::Function(_)
        )
        && let Some(hit) =
            ctx.tier1
                .lookup_get(mod_id, fn_idx, site_pc, obj.shape, ctx.heap.proto_epoch())
    {
        match hit {
            crate::tier1::GetIcHit::Own(slot) => return AotCallOutcome::Ok(obj.get_slot(slot)),
            crate::tier1::GetIcHit::Proto {
                holder,
                holder_shape,
                slot,
            } => {
                if let Ok(hobj) = ctx.heap.get_object(holder)
                    && hobj.shape == holder_shape
                {
                    return AotCallOutcome::Ok(hobj.get_slot(slot));
                }
            }
        }
    }
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.read_prop_cached(obj_val, atom, mod_id, fn_idx, site_pc, 0),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn set_prop(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    obj_val: Value,
    atom_idx: u32,
    val: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    let Some(atom) = ctx
        .modules
        .get(mod_id as usize)
        .and_then(|m| m.atom_map.get(atom_idx as usize))
        .copied()
    else {
        return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
    };
    let Some(obj) = obj_val.as_object() else {
        let is_strict = ctx
            .modules
            .get(mod_id as usize)
            .and_then(|m| m.module.functions().get(fn_idx as usize))
            .is_some_and(|f| (f.flags & negu_bytecode::fn_flags::STRICT) != 0);
        if obj_val.is_null() || obj_val.is_undefined() || is_strict {
            return with_runner_val(
                ctx,
                mod_id,
                fn_idx,
                site_pc,
                closure,
                this_val,
                budget,
                |r| {
                    r.throw_new_error(
                        JsErrorKind::TypeError,
                        "no se puede asignar propiedad a un valor no objeto",
                        0,
                    )?;
                    Ok(Value::UNDEFINED)
                },
            );
        }
        return AotCallOutcome::Ok(val);
    };
    if try_set_prop_ic(ctx, mod_id, fn_idx, site_pc, obj, atom, val) {
        return AotCallOutcome::Ok(val);
    }
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| {
            r.write_prop_cached(obj, atom, val, mod_id, fn_idx, site_pc, 0)?;
            Ok(val)
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn get_elem(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    obj_val: Value,
    key: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    if let Some(oh) = obj_val.as_object()
        && let Some(idx) = key.as_int32()
        && idx >= 0
        && let Ok(obj) = ctx.heap.get_object(oh)
        && let ObjectKind::Array(arr) = &obj.kind
    {
        let i = idx as usize;
        if i < arr.len() {
            let v = match arr.as_ref() {
                ArrayStorage::UnboxedI32(vec) => vec
                    .get(i)
                    .map(|&n| Value::from_int32(n))
                    .unwrap_or(Value::HOLE),
                ArrayStorage::Compact64(vec) => vec.get(i).copied().unwrap_or(Value::HOLE),
                ArrayStorage::Sparse { .. } => match ctx.heap.array_get(oh, i) {
                    Ok(v) => v,
                    Err(e) => return AotCallOutcome::MotorErr(VmError::from(e)),
                },
            };
            if !v.is_hole() {
                return AotCallOutcome::Ok(v);
            }
        }
        if ctx.heap.proto_epoch() == ctx.base_proto_epoch {
            return AotCallOutcome::Ok(Value::UNDEFINED);
        }
    }
    with_runner_unit(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.slow_get_elem(obj_val, key, 0),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn set_elem(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    obj_val: Value,
    key: Value,
    val: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    if let Some(oh) = obj_val.as_object()
        && let Some(idx) = key.as_int32()
        && idx >= 0
        && let Ok(obj) = ctx.heap.get_object(oh)
        && let ObjectKind::Array(arr) = &obj.kind
        && ((idx as usize) < arr.len()
            || ((idx as usize) == arr.len()
                && obj.is_extensible()
                && !obj.is_array_len_readonly()
                && ctx.heap.proto_epoch() == ctx.base_proto_epoch))
        && !matches!(arr.as_ref(), ArrayStorage::Sparse { .. })
        && (obj.is_extensible() || !matches!(ctx.heap.is_frozen(oh), Ok(true)))
    {
        let roots = ctx_roots!(ctx);
        return match ctx.heap.array_set(oh, idx as usize, val, &roots) {
            Ok(()) => AotCallOutcome::Ok(val),
            Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
        };
    }
    with_runner_unit(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| r.slow_set_elem(obj_val, key, val, 0),
    )
}

pub fn new_obj(ctx: &mut VmContext) -> AotCallOutcome {
    let proto = Some(ctx.intrinsics.object_proto);
    let roots = ctx_roots!(ctx);
    match ctx.heap.alloc_ordinary(proto, &roots) {
        Ok(h) => AotCallOutcome::Ok(Value::from_object(h)),
        Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
    }
}

pub fn new_array(ctx: &mut VmContext) -> AotCallOutcome {
    let proto = Some(ctx.intrinsics.array_proto);
    let roots = ctx_roots!(ctx);
    match ctx.heap.alloc_array(proto, &roots) {
        Ok(h) => AotCallOutcome::Ok(Value::from_object(h)),
        Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
    }
}

pub fn array_push(ctx: &mut VmContext, arr_val: Value, elem: Value) -> AotCallOutcome {
    let Some(arr) = arr_val.as_object() else {
        return AotCallOutcome::MotorErr(VmError::TypeError);
    };
    let roots = ctx_roots!(ctx);
    match ctx.heap.array_push(arr, elem, &roots) {
        Ok(_) => AotCallOutcome::Ok(elem),
        Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
    }
}

pub fn make_cell(ctx: &mut VmContext, initial: Value) -> AotCallOutcome {
    let scope = ctx.roots.open_scope();
    ctx.roots.push(initial);
    let res = {
        let roots = ctx_roots!(ctx);
        ctx.heap.alloc_upvalue(initial, &roots)
    };
    ctx.roots.close_scope(scope);
    match res {
        Ok(h) => AotCallOutcome::Ok(Value::from_object(h)),
        Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
    }
}

pub fn load_cell(ctx: &VmContext, cell_val: Value) -> AotCallOutcome {
    let Some(cell) = cell_val.as_object() else {
        return AotCallOutcome::MotorErr(VmError::TypeError);
    };
    match ctx.heap.get_upvalue(cell) {
        Ok(v) => AotCallOutcome::Ok(v),
        Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
    }
}

pub fn store_cell(ctx: &mut VmContext, cell_val: Value, val: Value) -> AotCallOutcome {
    let Some(cell) = cell_val.as_object() else {
        return AotCallOutcome::MotorErr(VmError::TypeError);
    };
    match ctx.heap.set_upvalue(cell, val) {
        Ok(()) => AotCallOutcome::Ok(val),
        Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
    }
}

pub fn load_upval(ctx: &VmContext, closure: Option<ObjectHandle>, uv_idx: u32) -> AotCallOutcome {
    let Some(cl) = closure else {
        return AotCallOutcome::MotorErr(VmError::TypeError);
    };
    let uv = match ctx.heap.get_object(cl).map(|o| &o.kind) {
        Ok(ObjectKind::Function(fd)) => match fd.upvalues.get(uv_idx as usize).copied() {
            Some(v) => v,
            None => return AotCallOutcome::MotorErr(VmError::InvalidBytecode),
        },
        _ => return AotCallOutcome::MotorErr(VmError::TypeError),
    };
    if let Some(cell) = uv.as_object()
        && matches!(
            ctx.heap.get_object(cell).map(|o| &o.kind),
            Ok(ObjectKind::Upvalue(_))
        )
    {
        match ctx.heap.get_upvalue(cell) {
            Ok(v) => AotCallOutcome::Ok(v),
            Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
        }
    } else {
        AotCallOutcome::Ok(uv)
    }
}

pub fn store_upval(
    ctx: &mut VmContext,
    closure: Option<ObjectHandle>,
    uv_idx: u32,
    val: Value,
) -> AotCallOutcome {
    let Some(cl) = closure else {
        return AotCallOutcome::MotorErr(VmError::TypeError);
    };
    let uv = match ctx.heap.get_object(cl).map(|o| &o.kind) {
        Ok(ObjectKind::Function(fd)) => match fd.upvalues.get(uv_idx as usize).copied() {
            Some(v) => v,
            None => return AotCallOutcome::MotorErr(VmError::InvalidBytecode),
        },
        _ => return AotCallOutcome::MotorErr(VmError::TypeError),
    };
    if let Some(cell) = uv.as_object()
        && matches!(
            ctx.heap.get_object(cell).map(|o| &o.kind),
            Ok(ObjectKind::Upvalue(_))
        )
    {
        match ctx.heap.set_upvalue(cell, val) {
            Ok(()) => AotCallOutcome::Ok(val),
            Err(e) => AotCallOutcome::MotorErr(VmError::from(e)),
        }
    } else if let Ok(obj) = ctx.heap.get_object_mut(cl)
        && let ObjectKind::Function(fd) = &mut obj.kind
        && let Some(slot) = fd.upvalues.get_mut(uv_idx as usize)
    {
        *slot = val;
        AotCallOutcome::Ok(val)
    } else {
        AotCallOutcome::MotorErr(VmError::TypeError)
    }
}

#[inline]
fn decode_internal_bits(bits: u64) -> Value {
    if bits == Value::HOLE.raw_bits() {
        Value::HOLE
    } else if bits == Value::UNINITIALIZED.raw_bits() {
        Value::UNINITIALIZED
    } else {
        Value::from_raw_bits_checked(bits).unwrap_or(Value::UNDEFINED)
    }
}

pub fn make_closure(
    ctx: &mut VmContext,
    mod_id: u32,
    child_fn: u32,
    closure: Option<ObjectHandle>,
    caller_regs: &[u64],
) -> AotCallOutcome {
    let (name_atom, arity, c_flags, upvals_desc) = {
        let Some(loaded) = ctx.modules.get(mod_id as usize) else {
            return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
        };
        let Some(fd) = loaded.module.functions().get(child_fn as usize) else {
            return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
        };
        let name = if fd.name_atom == negu_bytecode::NO_ATOM {
            well_known::EMPTY
        } else {
            loaded.atom_map[fd.name_atom as usize]
        };
        let uvs = loaded.module.upvalues()
            [fd.upval_offset as usize..(fd.upval_offset + fd.upvalue_count as u32) as usize]
            .to_vec();
        (name, fd.arity as u8, fd.flags, uvs)
    };
    let mut captured = Vec::with_capacity(upvals_desc.len());
    for u in upvals_desc {
        if u.is_local {
            let bits = caller_regs.get(u.index as usize).copied().unwrap_or(0);
            captured.push(decode_internal_bits(bits));
        } else if let Some(cl) = closure {
            let uv = match ctx.heap.get_object(cl).map(|o| &o.kind) {
                Ok(ObjectKind::Function(fd)) => fd
                    .upvalues
                    .get(u.index as usize)
                    .copied()
                    .unwrap_or(Value::UNDEFINED),
                _ => Value::UNDEFINED,
            };
            captured.push(uv);
        } else {
            captured.push(Value::UNDEFINED);
        }
    }
    let scope = ctx.roots.open_scope();
    for &c in &captured {
        ctx.roots.push(c);
    }
    let res = (|| -> Result<Value, VmError> {
        let fn_obj = {
            let proto = Some(ctx.intrinsics.function_proto);
            let roots = ctx_roots!(ctx);
            ctx.heap.alloc_function(
                proto,
                name_atom,
                arity,
                FunctionTarget::Bytecode {
                    module_id: mod_id,
                    fn_idx: child_fn,
                },
                captured,
                &roots,
            )?
        };
        ctx.roots.push(Value::from_object(fn_obj));
        let name_js = ctx
            .atoms
            .get(name_atom)
            .cloned()
            .unwrap_or_else(|| JsString::from_utf8(""));
        let name_sh = {
            let roots = ctx_roots!(ctx);
            ctx.heap.alloc_string(name_js, &roots)?
        };
        ctx.roots.push(Value::from_string(name_sh));
        let cfg = negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::CONFIGURABLE);
        {
            let roots = ctx_roots!(ctx);
            ctx.heap.define_property(
                fn_obj,
                well_known::LENGTH,
                Value::from_int32(arity as i32),
                cfg,
                &roots,
            )?;
        }
        {
            let roots = ctx_roots!(ctx);
            ctx.heap.define_property(
                fn_obj,
                well_known::NAME,
                Value::from_string(name_sh),
                cfg,
                &roots,
            )?;
        }
        if (c_flags & negu_bytecode::fn_flags::ARROW) == 0 {
            let proto_obj = {
                let op = Some(ctx.intrinsics.object_proto);
                let roots = ctx_roots!(ctx);
                ctx.heap.alloc_ordinary(op, &roots)?
            };
            ctx.roots.push(Value::from_object(proto_obj));
            if (c_flags & negu_bytecode::fn_flags::GENERATOR) == 0 {
                let roots = ctx_roots!(ctx);
                ctx.heap.define_property(
                    proto_obj,
                    well_known::CONSTRUCTOR,
                    Value::from_object(fn_obj),
                    negu_runtime::PropertyAttrs::NON_ENUM,
                    &roots,
                )?;
            }
            {
                let roots = ctx_roots!(ctx);
                ctx.heap.define_property(
                    fn_obj,
                    well_known::PROTOTYPE,
                    Value::from_object(proto_obj),
                    negu_runtime::PropertyAttrs(negu_runtime::PropertyAttrs::WRITABLE),
                    &roots,
                )?;
            }
        }
        Ok(Value::from_object(fn_obj))
    })();
    ctx.roots.close_scope(scope);
    match res {
        Ok(v) => AotCallOutcome::Ok(v),
        Err(e) => AotCallOutcome::MotorErr(e),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn call_value(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    callee: Value,
    call_this: Value,
    args: &[Value],
    is_construct: bool,
    budget: &mut usize,
) -> AotCallOutcome {
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| {
            let stop_depth = r.frames.len();
            r.push_call(callee, call_this, args, is_construct, stop_depth)?;
            if r.frames.len() > stop_depth {
                r.run_until_depth(stop_depth)
            } else {
                Ok(r.acc)
            }
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn exec_cold_at_pc(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    regs: &mut [u64],
    acc: Value,
    budget: &mut usize,
) -> AotCallOutcome {
    let (code_start, code_end) = {
        let Some(fd) = ctx
            .modules
            .get(mod_id as usize)
            .and_then(|m| m.module.functions().get(fn_idx as usize))
        else {
            return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
        };
        (
            fd.code_offset as usize,
            (fd.code_offset + fd.code_len) as usize,
        )
    };
    let mut runner = runner_for(ctx, mod_id, fn_idx, site_pc, closure, this_val, *budget);
    runner.acc = acc;
    runner.regs = regs.iter().map(|&b| decode_internal_bits(b)).collect();
    let res = (|| -> Result<Value, VmError> {
        let mut pc = site_pc;
        let (opcode, wide) = {
            let code = &runner.ctx.modules[mod_id as usize].module.code()[code_start..code_end];
            let first = crate::read_u8(code, &mut pc)?;
            if first == op::WIDE {
                (crate::read_u8(code, &mut pc)?, true)
            } else {
                (first, false)
            }
        };
        let step = crate::StepCtx {
            opcode,
            wide,
            top: 0,
            mod_id,
            reg_base: 0,
            code_start,
            code_end,
            stop_depth: 0,
        };
        match runner.dispatch_cold(step, &mut pc)? {
            crate::ColdOutcome::Reload if runner.frames.len() > 1 => {
                runner.run_until_depth(1)?;
                Ok(runner.acc)
            }
            _ => Ok(runner.acc),
        }
    })();
    for (dst, src) in regs.iter_mut().zip(runner.regs.iter()) {
        *dst = src.raw_bits();
    }
    *budget = runner.budget;
    finish_val(&mut runner, res)
}

#[allow(clippy::too_many_arguments)]
pub fn throw_new_error(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    site_pc: usize,
    closure: Option<ObjectHandle>,
    this_val: Value,
    kind: JsErrorKind,
    message: &str,
    budget: &mut usize,
) -> AotCallOutcome {
    with_runner_val(
        ctx,
        mod_id,
        fn_idx,
        site_pc,
        closure,
        this_val,
        budget,
        |r| {
            r.throw_new_error(kind, message, 0)?;
            Ok(Value::UNDEFINED)
        },
    )
}

/// Ejecuta una función bytecode no compilada en AOT (p. ej. generadores,
/// `async`, `finally`, `for..in`/`for..of`) respetando el presupuesto actual.
#[allow(clippy::too_many_arguments)]
pub fn exec_interpreted_fn(
    ctx: &mut VmContext,
    mod_id: u32,
    fn_idx: u32,
    closure: Option<ObjectHandle>,
    this_val: Value,
    args: &[Value],
    budget: &mut usize,
) -> AotCallOutcome {
    let (frame_size, arity, flags) = {
        let Some(fd) = ctx
            .modules
            .get(mod_id as usize)
            .and_then(|m| m.module.functions().get(fn_idx as usize))
        else {
            return AotCallOutcome::MotorErr(VmError::InvalidBytecode);
        };
        (fd.frame_size as usize, fd.arity as usize, fd.flags)
    };
    let mut runner = Runner::<false> {
        ctx,
        budget: *budget,
        regs: vec![Value::UNDEFINED; frame_size],
        frames: Vec::new(),
        iter_stack: Vec::new(),
        acc: Value::UNDEFINED,
        temp: Value::UNDEFINED,
        last_thrown: None,
        skip_root_handlers: false,
        active_joins: Vec::new(),
        native_new_target: Value::UNDEFINED,
    };
    let res = (|| -> Result<Value, VmError> {
        if (flags & (negu_bytecode::fn_flags::GENERATOR | negu_bytecode::fn_flags::ASYNC)) != 0
            && let Some(cl) = closure
        {
            let is_async = (flags & negu_bytecode::fn_flags::ASYNC) != 0;
            let is_gen = (flags & negu_bytecode::fn_flags::GENERATOR) != 0;
            return runner
                .start_generator_or_async(cl, mod_id, fn_idx, this_val, args, is_async, is_gen);
        }
        let copy_n = arity.min(frame_size).min(args.len());
        runner.regs[..copy_n].copy_from_slice(&args[..copy_n]);
        let captured_args = if (flags & negu_bytecode::fn_flags::USES_ARGS) != 0 {
            Some(args.to_vec())
        } else {
            None
        };
        runner.frames.push(CallFrame {
            module_id: mod_id,
            fn_idx,
            pc: 0,
            reg_base: 0,
            frame_size,
            closure,
            this_val,
            construct_obj: None,
            new_target: Value::UNDEFINED,
            is_derived_ctor: false,
            super_pending: false,
            generator_obj: None,
            pending: None,
            args: captured_args,
        });
        runner.run_until_depth(0)
    })();
    *budget = runner.budget;
    finish_val(&mut runner, res)
}

/// Formatea un error JS no capturado exactamente igual que `Runner::unwind`.
pub fn describe_thrown(ctx: &VmContext, exc_val: Value) -> (String, String) {
    if let Some(oh) = exc_val.as_object() {
        if let Ok(ObjectKind::Error(e)) = ctx.heap.get_object(oh).map(|o| &o.kind) {
            let m = ctx
                .heap
                .get_string(e.message)
                .map(|s| s.to_utf8_lossy())
                .unwrap_or_default();
            return (String::from(e.kind.as_str()), m);
        }
        let name_v = ctx
            .heap
            .get_property(oh, well_known::NAME)
            .unwrap_or(Value::UNDEFINED);
        let msg_v = ctx
            .heap
            .get_property(oh, well_known::MESSAGE)
            .unwrap_or(Value::UNDEFINED);
        let n = if name_v.is_undefined() || name_v.is_null() {
            String::from("Error")
        } else {
            ops::to_string_lossy(&ctx.heap, name_v)
        };
        let m = if msg_v.is_undefined() {
            ops::to_string_lossy(&ctx.heap, exc_val)
        } else {
            ops::to_string_lossy(&ctx.heap, msg_v)
        };
        (n, m)
    } else {
        (
            String::from("Error"),
            ops::to_string_lossy(&ctx.heap, exc_val),
        )
    }
}
