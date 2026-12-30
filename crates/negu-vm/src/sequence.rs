//! Algoritmos compartidos de Array y TypedArray. La capa moderna valida el
//! receptor antes de usar los métodos genéricos.
use super::{Runner, VmError, VmRoots, ops, well_known};
use crate::async_mod::is_callable;
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use core::cmp::Ordering;
use negu_builtins::{layer2::TYPED_ARRAY_KINDS, native::*};
use negu_gc::{ArrayStorage, FunctionTarget, NativeFnId, ObjectKind};
use negu_runtime::{JsErrorKind, JsString, ObjectHandle, PropertyAttrs, Value};

fn relative(n: f64, len: usize) -> usize {
    let i = n as i64;
    if i < 0 {
        len.saturating_sub(usize::try_from(i.unsigned_abs()).unwrap_or(usize::MAX))
    } else {
        (i as u64).min(len as u64) as usize
    }
}
fn to_length(n: f64) -> usize {
    n.clamp(0., 9_007_199_254_740_991.) as usize
}

impl<const NANO: bool> Runner<'_, NANO> {
    pub(crate) fn sequence_tick(&mut self) -> Result<(), VmError> {
        self.budget = self.budget.checked_sub(1).ok_or(VmError::BudgetExceeded)?;
        if self.budget & 255 == 0 {
            self.check_interrupt()?
        }
        Ok(())
    }
    pub(crate) fn sequence_length(
        &mut self,
        h: ObjectHandle,
        depth: usize,
    ) -> Result<usize, VmError> {
        match &self.ctx.heap.get_object(h)?.kind {
            ObjectKind::Array(a) => Ok(a.len()),
            ObjectKind::TypedArray(t) if !NANO => Ok(t.length),
            _ => {
                let v = self.read_prop_value(Value::from_object(h), well_known::LENGTH, depth)?;
                if v.is_symbol() || v.is_bigint() {
                    return Err(VmError::TypeError);
                }
                Ok(to_length(self.coerce_number(v, depth)?))
            }
        }
    }
    pub(crate) fn has_elem(
        &mut self,
        h: ObjectHandle,
        i: usize,
        depth: usize,
    ) -> Result<bool, VmError> {
        match &self.ctx.heap.get_object(h)?.kind {
            ObjectKind::Array(a) if a.has(i) => return Ok(true),
            ObjectKind::TypedArray(t) if !NANO => return Ok(i < t.length),
            ObjectKind::PrimitiveWrapper(v)
                if let Some(sh) = v.as_string()
                    && i < self.ctx.heap.string_len(sh)? =>
            {
                return Ok(true);
            }
            _ => {}
        }
        let key = if self.is_proxy(h) {
            self.ctx.atoms.intern_str(&i.to_string())
        } else if let Some(k) = self.ctx.atoms.lookup_str(&i.to_string()) {
            k
        } else {
            return Ok(false);
        };
        if self.is_proxy(h) {
            return self.proxy_has(h, key, depth);
        }
        Ok(self.ctx.heap.has_property(h, key)?)
    }
    pub(crate) fn sequence_get(
        &mut self,
        h: ObjectHandle,
        i: usize,
        depth: usize,
    ) -> Result<Value, VmError> {
        match &self.ctx.heap.get_object(h)?.kind {
            ObjectKind::Array(a) if a.has(i) => {
                if let Some(k) = self.ctx.atoms.lookup_str(&i.to_string())
                    && self.ctx.heap.has_own_property(h, k)?
                {
                    return self.read_prop_value(Value::from_object(h), k, depth);
                }
                return Ok(a.get(i));
            }
            ObjectKind::TypedArray(_) if !NANO => return self.typed_array_get(h, i),
            _ => {}
        }
        let key = self.ctx.atoms.intern_str(&i.to_string());
        self.read_prop_value(Value::from_object(h), key, depth)
    }
    pub(crate) fn proxy_push(
        &mut self,
        h: ObjectHandle,
        args: &[Value],
        depth: usize,
    ) -> Result<Value, VmError> {
        let receiver = Value::from_object(h);
        let length = self.proxy_get(h, well_known::LENGTH, receiver, depth)?;
        if length.is_symbol() || length.is_bigint() {
            return Err(VmError::TypeError);
        }
        const MAX_LENGTH: u64 = (1 << 53) - 1;
        let mut len = (self.coerce_number(length, depth)? as u64).min(MAX_LENGTH);
        if args.len() as u64 > MAX_LENGTH - len {
            return Err(VmError::TypeError);
        }
        for &v in args {
            let key = self.ctx.atoms.intern_str(&len.to_string());
            if !self.proxy_set(h, key, v, receiver, depth)? {
                return Err(VmError::TypeError);
            }
            len += 1;
        }
        let result = Value::from_f64(len as f64);
        if !self.proxy_set(h, well_known::LENGTH, result, receiver, depth)? {
            return Err(VmError::TypeError);
        }
        Ok(result)
    }

    fn sequence_put(
        &mut self,
        h: ObjectHandle,
        i: usize,
        v: Value,
        depth: usize,
    ) -> Result<(), VmError> {
        match &self.ctx.heap.get_object(h)?.kind {
            ObjectKind::Array(_)
                if self.ctx.heap.get_object(h)?.shape == self.ctx.intrinsics.array_base_shape
                    && self.ctx.heap.get_object(h)?.is_extensible()
                    && !self.ctx.heap.get_object(h)?.is_proto() =>
            {
                self.ctx.heap.array_set(h, i, v, &vm_roots!(self))?
            }
            ObjectKind::TypedArray(_) if !NANO => {
                let _ = self.typed_array_set(h, i, v, depth)?;
            }
            _ => {
                let k = self.ctx.atoms.intern_str(&i.to_string());
                if v.is_hole() {
                    if !self.ctx.heap.delete_property(h, k)? {
                        return Err(VmError::TypeError);
                    }
                } else if self.is_proxy(h) {
                    if !self.proxy_set(h, k, v, Value::from_object(h), depth)? {
                        return Err(VmError::TypeError);
                    }
                } else if let Some(set) = self.find_accessor_setter(h, k)? {
                    self.invoke_callback(
                        set.ok_or(VmError::TypeError)?,
                        Value::from_object(h),
                        &[v],
                    )?;
                } else if !self.ctx.heap.set_property_attrs_checked(
                    h,
                    k,
                    v,
                    PropertyAttrs::DATA_DEFAULT,
                    &vm_roots!(self),
                )? {
                    return Err(VmError::TypeError);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn sequence_array(&mut self) -> Result<ObjectHandle, VmError> {
        let h = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &vm_roots!(self))?;
        self.ctx.roots.push(Value::from_object(h));
        Ok(h)
    }
    pub(crate) fn sequence_append(&mut self, h: ObjectHandle, v: Value) -> Result<(), VmError> {
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(v);
        let res = self.ctx.heap.array_push(h, v, &vm_roots!(self));
        self.ctx.roots.close_scope(scope);
        res?;
        Ok(())
    }
    pub(crate) fn typed_static(
        &mut self,
        id: NativeFnId,
        recv: Value,
        args: &[Value],
        depth: usize,
    ) -> Result<Value, VmError> {
        let Some(ObjectKind::Function(f)) = recv
            .as_object()
            .and_then(|h| self.ctx.heap.get_object(h).ok())
            .map(|o| &o.kind)
        else {
            return Err(VmError::TypeError);
        };
        let FunctionTarget::Native(ctor) = f.target else {
            return Err(VmError::TypeError);
        };
        let index =
            negu_builtins::layer2::typed_array_ctor_index(ctor).ok_or(VmError::TypeError)?;
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let out = self.sequence_array()?;
            if id == TA_OF {
                for &v in args {
                    self.sequence_append(out, v)?
                }
            } else {
                let src = args.first().copied().unwrap_or(Value::UNDEFINED);
                let map = args.get(1).copied().unwrap_or(Value::UNDEFINED);
                let this_arg = args.get(2).copied().unwrap_or(Value::UNDEFINED);
                if !map.is_undefined() && !is_callable(self.ctx, map) {
                    return Err(VmError::TypeError);
                }
                let iter = self
                    .ctx
                    .atoms
                    .intern_symbol(negu_builtins::layer2::sym::ITERATOR);
                let iterable = src.is_string()
                    || if let Some(h) = src.as_object() {
                        self.ctx.heap.has_property(h, iter)?
                            || matches!(
                                self.ctx.heap.get_object(h)?.kind,
                                ObjectKind::Set(_) | ObjectKind::Map(_)
                            )
                    } else {
                        false
                    };
                let h = if iterable {
                    self.iterable_array(src, depth)?
                } else {
                    self.require_object_this(src)?
                };
                self.ctx.roots.push(Value::from_object(h));
                let len = self.sequence_length(h, depth)?;
                for i in 0..len {
                    self.sequence_tick()?;
                    let mut v = self.sequence_get(h, i, depth)?;
                    if !map.is_undefined() {
                        let cb_scope = self.ctx.roots.open_scope();
                        self.ctx.roots.push(v);
                        let mapped =
                            self.invoke_callback(map, this_arg, &[v, Value::from_f64(i as f64)]);
                        self.ctx.roots.close_scope(cb_scope);
                        v = mapped?;
                    }
                    self.sequence_append(out, v)?;
                }
            }
            self.typed_array_ctor(
                index,
                Value::from_object(out),
                Value::UNDEFINED,
                Value::UNDEFINED,
                depth,
            )
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn typed_species(
        &mut self,
        recv: Value,
        len: usize,
        depth: usize,
    ) -> Result<Option<ObjectHandle>, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let key = self.ctx.atoms.intern_str("constructor");
            let ctor = self.read_prop_value(recv, key, depth)?;
            if ctor.is_undefined() {
                return Ok(None);
            }
            if !ctor.is_object() {
                return Err(VmError::TypeError);
            }
            self.ctx.roots.push(ctor);
            let species = self
                .ctx
                .atoms
                .intern_symbol(negu_builtins::layer2::sym::SPECIES);
            let f = self.read_prop_value(ctor, species, depth)?;
            if f.is_undefined() || f.is_null() {
                return Ok(None);
            }
            if !is_callable(self.ctx, f) {
                return Err(VmError::TypeError);
            }
            self.ctx.roots.push(f);
            let v =
                self.invoke_function(f, Value::UNDEFINED, &[Value::from_f64(len as f64)], true)?;
            self.ctx.roots.push(v);
            let obj = v.as_object().ok_or(VmError::TypeError)?;
            if !matches!(&self.ctx.heap.get_object(obj)?.kind,ObjectKind::TypedArray(t) if t.length>=len)
            {
                return Err(VmError::TypeError);
            }
            Ok(Some(obj))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
    pub(crate) fn sequence_method(
        &mut self,
        id: NativeFnId,
        recv: Value,
        args: &[Value],
        typed: bool,
        depth: usize,
    ) -> Result<Value, VmError> {
        let outer_scope = self.ctx.roots.open_scope();
        let res = self.sequence_method_inner(id, recv, args, typed, depth);
        self.ctx.roots.close_scope(outer_scope);
        res
    }
    fn sequence_method_inner(
        &mut self,
        id: NativeFnId,
        recv: Value,
        args: &[Value],
        typed: bool,
        depth: usize,
    ) -> Result<Value, VmError> {
        if matches!(id, ARRAY_SORT | ARRAY_TO_SORTED)
            && let Some(&cmp) = args.first()
            && !cmp.is_undefined()
            && !is_callable(self.ctx, cmp)
        {
            return Err(VmError::TypeError);
        }
        let h = self.require_object_this(recv)?;
        let receiver = Value::from_object(h);
        self.ctx.roots.push(receiver);
        let arg = |n: usize| args.get(n).copied().unwrap_or(Value::UNDEFINED);
        let first = arg(0);
        let second = arg(1);
        if matches!(id, ARRAY_JOIN | ARRAY_TO_STRING) {
            let sep = if id == ARRAY_TO_STRING || first.is_undefined() {
                String::from(",")
            } else {
                self.string_argument(first, depth)?
            };
            let text = self.join_array(h, &sep)?;
            return Ok(Value::from_string(
                self.ctx.heap.alloc_str(&text, &vm_roots!(self))?,
            ));
        }
        let len = self.sequence_length(h, depth)?;
        let custom_map = if typed && id == ARRAY_MAP && is_callable(self.ctx, first) {
            self.typed_species(receiver, len, depth)?
        } else {
            None
        };
        let out = match id {
            ARRAY_REVERSE | ARRAY_COPY_WITHIN => {
                let (dst, src, n) = if id == ARRAY_REVERSE {
                    (0, 0, len / 2)
                } else {
                    let d = relative(self.coerce_number(first, depth)?, len);
                    let s = relative(self.coerce_number(second, depth)?, len);
                    let e = if arg(2).is_undefined() {
                        len
                    } else {
                        relative(self.coerce_number(arg(2), depth)?, len)
                    };
                    (d, s, e.saturating_sub(s).min(len - d))
                };
                for j in 0..n {
                    self.sequence_tick()?;
                    let i = if dst > src { n - 1 - j } else { j };
                    let from = src + i;
                    let to = if id == ARRAY_REVERSE {
                        len - 1 - i
                    } else {
                        dst + i
                    };
                    let v = if self.has_elem(h, from, depth)? {
                        self.sequence_get(h, from, depth)?
                    } else {
                        Value::HOLE
                    };
                    let scope = self.ctx.roots.open_scope();
                    self.ctx.roots.push(v);
                    if id == ARRAY_REVERSE {
                        let w = if self.has_elem(h, to, depth)? {
                            self.sequence_get(h, to, depth)?
                        } else {
                            Value::HOLE
                        };
                        self.ctx.roots.push(w);
                        self.sequence_put(h, from, w, depth)?;
                    }
                    self.sequence_put(h, to, v, depth)?;
                    self.ctx.roots.close_scope(scope);
                }
                return Ok(receiver);
            }
            ARRAY_SLICE | ARRAY_TO_SPLICED | ARRAY_TO_REVERSED | ARRAY_WITH => {
                let out = self.sequence_array()?;
                let mut start = 0;
                let mut end = len;
                let mut replacement = None;
                if id == ARRAY_WITH {
                    let n = self.coerce_number(first, depth)? as i64;
                    let pos = if n < 0 { len as i64 + n } else { n };
                    if pos < 0 || pos as u64 >= len as u64 {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "índice fuera del arreglo",
                            depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    replacement = Some(pos as usize);
                }
                if id == ARRAY_SLICE || id == ARRAY_TO_SPLICED {
                    start = relative(self.coerce_number(first, depth)?, len);
                    if id == ARRAY_TO_SPLICED {
                        end = match args.len() {
                            0 => 0,
                            1 => len,
                            _ => start
                                .saturating_add(to_length(self.coerce_number(second, depth)?))
                                .min(len),
                        };
                        for i in 0..start {
                            self.sequence_tick()?;
                            let v = self.sequence_get(h, i, depth)?;
                            self.sequence_append(out, v)?
                        }
                        for &v in args.iter().skip(2) {
                            self.sequence_append(out, v)?
                        }
                        start = end;
                        end = len;
                    } else if !second.is_undefined() {
                        end = relative(self.coerce_number(second, depth)?, len)
                    }
                }
                for j in start..end {
                    self.sequence_tick()?;
                    let i = if id == ARRAY_TO_REVERSED {
                        len - j - 1
                    } else {
                        j
                    };
                    let v = if replacement == Some(i) {
                        second
                    } else if id == ARRAY_SLICE && !self.has_elem(h, i, depth)? {
                        Value::HOLE
                    } else {
                        self.sequence_get(h, i, depth)?
                    };
                    self.sequence_append(out, v)?
                }
                out
            }
            ARRAY_SORT | ARRAY_TO_SORTED => {
                if id == ARRAY_SORT && len <= 1 {
                    return Ok(receiver);
                }
                let out = if id == ARRAY_SORT {
                    h
                } else {
                    self.sequence_array()?
                };
                self.sort_sequence(h, out, len, first, typed, depth)?;
                if id == ARRAY_SORT {
                    return Ok(receiver);
                }
                out
            }
            ARRAY_INCLUDES | ARRAY_INDEX_OF | ARRAY_LAST_INDEX_OF => {
                let back = id == ARRAY_LAST_INDEX_OF;
                let n = if len == 0 || args.len() < 2 {
                    if back {
                        len.saturating_sub(1) as i64
                    } else {
                        0
                    }
                } else {
                    self.coerce_number(second, depth)? as i64
                };
                let start = relative(n as f64, len);
                let count = if back {
                    if n < -(len as i64) {
                        0
                    } else {
                        start.saturating_add(1).min(len)
                    }
                } else {
                    len - start
                };
                for j in 0..count {
                    if j & 255 == 0 {
                        self.sequence_tick()?;
                    }
                    let i = if back { count - j - 1 } else { start + j };
                    if id != ARRAY_INCLUDES && !self.has_elem(h, i, depth)? {
                        continue;
                    }
                    let v = self.sequence_get(h, i, depth)?;
                    if id == ARRAY_INCLUDES {
                        if ops::same_value_zero(&self.ctx.heap, v, first)? {
                            return Ok(Value::TRUE);
                        }
                    } else if ops::strict_eq(&self.ctx.heap, v, first)? {
                        return Ok(Value::from_f64(i as f64));
                    }
                }
                return Ok(if id == ARRAY_INCLUDES {
                    Value::FALSE
                } else {
                    Value::from_int32(-1)
                });
            }
            _ => {
                if !is_callable(self.ctx, first) {
                    return Err(VmError::TypeError);
                }
                let out = if matches!(id, ARRAY_MAP | ARRAY_FILTER) {
                    self.sequence_array()?
                } else {
                    h
                };
                let back = matches!(
                    id,
                    ARRAY_REDUCE_RIGHT | ARRAY_FIND_LAST | ARRAY_FIND_LAST_INDEX
                );
                let find = matches!(
                    id,
                    ARRAY_FIND | ARRAY_FIND_INDEX | ARRAY_FIND_LAST | ARRAY_FIND_LAST_INDEX
                );
                let mut acc = args.get(1).copied();
                let accumulator_scope = self.ctx.roots.open_scope();
                for j in 0..len {
                    self.sequence_tick()?;
                    let i = if back { len - 1 - j } else { j };
                    let index = Value::from_f64(i as f64);
                    if !find && !self.has_elem(h, i, depth)? {
                        if id == ARRAY_MAP {
                            self.sequence_append(out, Value::HOLE)?
                        }
                        continue;
                    }
                    let v = self.sequence_get(h, i, depth)?;
                    if matches!(id, ARRAY_REDUCE | ARRAY_REDUCE_RIGHT) {
                        let next = if let Some(a) = acc {
                            self.invoke_callback(first, Value::UNDEFINED, &[a, v, index, receiver])?
                        } else {
                            v
                        };
                        self.ctx.roots.close_scope(accumulator_scope);
                        self.ctx.roots.push(next);
                        acc = Some(next);
                        continue;
                    }
                    let scope = self.ctx.roots.open_scope();
                    self.ctx.roots.push(v);
                    let result = self.invoke_callback(first, second, &[v, index, receiver])?;
                    let yes = ops::to_boolean(&self.ctx.heap, result);
                    match id {
                        ARRAY_MAP => self.sequence_append(out, result)?,
                        ARRAY_FILTER if yes => self.sequence_append(out, v)?,
                        ARRAY_EVERY if !yes => return Ok(Value::FALSE),
                        ARRAY_SOME if yes => return Ok(Value::TRUE),
                        ARRAY_FIND | ARRAY_FIND_LAST if yes => return Ok(v),
                        ARRAY_FIND_INDEX | ARRAY_FIND_LAST_INDEX if yes => return Ok(index),
                        _ => {}
                    }
                    self.ctx.roots.close_scope(scope)
                }
                match id {
                    ARRAY_REDUCE | ARRAY_REDUCE_RIGHT => return acc.ok_or(VmError::TypeError),
                    ARRAY_EVERY => return Ok(Value::TRUE),
                    ARRAY_SOME => return Ok(Value::FALSE),
                    ARRAY_FIND_INDEX | ARRAY_FIND_LAST_INDEX => return Ok(Value::from_int32(-1)),
                    ARRAY_MAP | ARRAY_FILTER => out,
                    _ => return Ok(Value::UNDEFINED),
                }
            }
        };
        if !NANO
            && typed
            && let ObjectKind::TypedArray(t) = &self.ctx.heap.get_object(h)?.kind
        {
            let kind = t.kind;
            let count = self.ctx.heap.array_len(out)?;
            let custom = if id == ARRAY_FILTER {
                self.typed_species(receiver, count, depth)?
            } else {
                custom_map
            };
            if let Some(target) = custom {
                self.ctx.roots.push(Value::from_object(target));
                for i in 0..count {
                    let v = self.ctx.heap.array_get(out, i)?;
                    if !self.typed_array_set(target, i, v, depth)? {
                        return Ok(Value::UNDEFINED);
                    }
                }
                return Ok(Value::from_object(target));
            }
            let idx = TYPED_ARRAY_KINDS
                .iter()
                .position(|k| *k == kind)
                .ok_or(VmError::TypeError)?;
            self.typed_array_ctor(
                idx,
                Value::from_object(out),
                Value::UNDEFINED,
                Value::UNDEFINED,
                depth,
            )
        } else {
            Ok(Value::from_object(out))
        }
    }
    #[inline]
    fn needs_root(v: Value) -> bool {
        v.is_object() || v.is_string() || v.is_bigint() || v.is_symbol()
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn call_js_cmp2(
        &mut self,
        oh: ObjectHandle,
        module_id: u32,
        fn_idx: u32,
        frame_size: usize,
        arity: usize,
        flags: u16,
        a: Value,
        b: Value,
        depth: usize,
    ) -> Result<Ordering, VmError> {
        use super::{FRAME_HAS_EXTRA, fn_flags, frame::CallFrame};
        let res = self.with_native_depth(|s| {
            s.check_interrupt()?;
            let stop_depth = s.frames.len();
            if s.ctx.active_call_depth + stop_depth >= s.ctx.max_call_depth {
                s.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                return Ok(s.acc);
            }
            if !NANO {
                s.ctx.tier1.record_call(module_id, fn_idx);
            }
            let saved_regs_len = s.reg_top;
            let reg_base = saved_regs_len;
            let new_top = reg_base + frame_size;
            if new_top > s.regs.len() {
                s.regs.resize(new_top, Value::UNDEFINED);
            }
            if frame_size > 0 {
                s.regs[reg_base..new_top].fill(Value::UNDEFINED);
            }
            if arity >= 1 && frame_size >= 1 {
                s.regs[reg_base] = a;
            }
            if arity >= 2 && frame_size >= 2 {
                s.regs[reg_base + 1] = b;
            }
            s.reg_top = new_top;
            let effective_this = if (flags & (fn_flags::STRICT | fn_flags::ARROW)) == 0 {
                Value::from_object(s.ctx.intrinsics.global_obj)
            } else {
                Value::UNDEFINED
            };
            let uses_args = (flags & fn_flags::USES_ARGS) != 0;
            let f_flags = if uses_args { FRAME_HAS_EXTRA } else { 0 };
            s.frames.push(CallFrame {
                module_id,
                fn_idx,
                pc: 0,
                reg_base,
                frame_size: frame_size as u32,
                closure: Some(oh),
                this_val: effective_this,
                flags: f_flags,
            });
            if uses_args {
                s.frame_extra_mut(stop_depth).args = Some(alloc::vec![a, b]);
            }
            let run_res = s.run_until_depth(stop_depth);
            if run_res.is_err() {
                s.frames.truncate(stop_depth);
                s.truncate_frame_extras(stop_depth);
                s.reg_top = saved_regs_len;
            }
            run_res
        })?;
        let n = if let Some(i) = res.as_int32() {
            return Ok(i.cmp(&0));
        } else if let Some(f) = res.as_number() {
            f
        } else {
            self.coerce_number(res, depth)?
        };
        Ok(n.partial_cmp(&0.0).unwrap_or(Ordering::Equal))
    }

    #[allow(clippy::too_many_arguments)]
    fn sort_sequence(
        &mut self,
        h: ObjectHandle,
        out: ObjectHandle,
        len: usize,
        compare: Value,
        typed: bool,
        depth: usize,
    ) -> Result<(), VmError> {
        let root_scope = self.ctx.roots.open_scope();
        let res = self.sort_sequence_inner(h, out, len, compare, typed, depth);
        self.ctx.roots.close_scope(root_scope);
        res
    }

    #[allow(clippy::too_many_arguments)]
    fn sort_sequence_inner(
        &mut self,
        h: ObjectHandle,
        out: ObjectHandle,
        len: usize,
        compare: Value,
        typed: bool,
        depth: usize,
    ) -> Result<(), VmError> {
        let max_vals = self.ctx.heap.config().heap_limit_bytes / size_of::<Value>();
        let mut values = Vec::new();
        let plain_dense = if out == h && !typed && !self.is_proxy(h) {
            let obj = self.ctx.heap.get_object(h)?;
            if obj.shape == self.ctx.intrinsics.array_base_shape && !obj.is_proto() {
                match &obj.kind {
                    ObjectKind::Array(arr) => match arr.as_ref() {
                        ArrayStorage::UnboxedI32(v) if v.len() == len => Some((true, v.len())),
                        ArrayStorage::Compact64(v)
                            if v.len() == len && v.iter().all(|x| !x.is_hole()) =>
                        {
                            Some((false, v.len()))
                        }
                        _ => None,
                    },
                    _ => None,
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some((is_i32, n)) = plain_dense {
            if n > max_vals {
                return Err(VmError::OutOfMemory);
            }
            self.budget = self.budget.checked_sub(n).ok_or(VmError::BudgetExceeded)?;
            self.check_interrupt()?;
            values.try_reserve(n).map_err(|_| VmError::OutOfMemory)?;
            if is_i32 {
                if let ObjectKind::Array(arr) = &self.ctx.heap.get_object(h)?.kind
                    && let ArrayStorage::UnboxedI32(v) = arr.as_ref()
                {
                    for &x in v {
                        values.push(Value::from_int32(x));
                    }
                }
            } else {
                let mut refs = 0usize;
                if let ObjectKind::Array(arr) = &self.ctx.heap.get_object(h)?.kind
                    && let ArrayStorage::Compact64(v) = arr.as_ref()
                {
                    for &x in v {
                        if !x.is_hole() {
                            if Self::needs_root(x) {
                                refs += 1;
                            }
                            values.push(x);
                        }
                    }
                }
                if refs > 0 {
                    for &x in &values {
                        if Self::needs_root(x) {
                            self.ctx.roots.push(x);
                        }
                    }
                }
            }
        } else {
            for i in 0..len {
                self.sequence_tick()?;
                if out != h || self.has_elem(h, i, depth)? {
                    if values.len() >= max_vals {
                        return Err(VmError::OutOfMemory);
                    }
                    let v = self.sequence_get(h, i, depth)?;
                    if Self::needs_root(v) {
                        self.ctx.roots.push(v);
                    }
                    values.try_reserve(1).map_err(|_| VmError::OutOfMemory)?;
                    values.push(v)
                }
            }
        }

        // Fast JS comparator metadata (desactivado con aot_dispatcher activo).
        let fast_cmp = if !compare.is_undefined() {
            #[cfg(feature = "aot-hooks")]
            let aot_active = self.ctx.aot_dispatcher.is_some();
            #[cfg(not(feature = "aot-hooks"))]
            let aot_active = false;
            if !aot_active
                && let Some(oh) = compare.as_object()
                && !self.is_proxy(oh)
                && let ObjectKind::Function(fd) = &self.ctx.heap.get_object(oh)?.kind
                && let FunctionTarget::Bytecode { module_id, fn_idx } = fd.target
                && self.ctx.is_module_active(module_id)
            {
                let f = &self.ctx.modules[module_id as usize].module.functions()[fn_idx as usize];
                if (f.flags
                    & (super::fn_flags::GENERATOR
                        | super::fn_flags::ASYNC
                        | super::fn_flags::DERIVED_CTOR))
                    == 0
                {
                    Some((
                        oh,
                        module_id,
                        fn_idx,
                        f.frame_size as usize,
                        f.arity as usize,
                        f.flags,
                    ))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let cmp_ctx = SortCmp {
            compare,
            fast_cmp,
            typed,
            depth,
        };

        // TimSort estable con rachas naturales y fusión por el lado más corto.
        let total = values.len();
        if total > 1 {
            const MIN_RUN: usize = 16;
            let mut tmp = Vec::new();
            tmp.try_reserve_exact(total / 2 + 1)
                .map_err(|_| VmError::OutOfMemory)?;
            let mut runs: Vec<(usize, usize)> = Vec::new();
            let mut lo = 0usize;
            while lo < total {
                let mut hi = lo + 1;
                if hi < total {
                    if self
                        .compare_sort_vals(&cmp_ctx, values[lo], values[hi])?
                        .is_gt()
                    {
                        hi += 1;
                        while hi < total
                            && self
                                .compare_sort_vals(&cmp_ctx, values[hi - 1], values[hi])?
                                .is_gt()
                        {
                            hi += 1;
                        }
                        values[lo..hi].reverse();
                    } else {
                        hi += 1;
                        while hi < total
                            && !self
                                .compare_sort_vals(&cmp_ctx, values[hi - 1], values[hi])?
                                .is_gt()
                        {
                            hi += 1;
                        }
                    }
                }
                let run_end = (lo + MIN_RUN).min(total);
                if hi < run_end {
                    let mut i = hi;
                    while i < run_end {
                        let pivot = values[i];
                        let mut left = lo;
                        let mut right = i;
                        while left < right {
                            let mid = left + (right - left) / 2;
                            if self
                                .compare_sort_vals(&cmp_ctx, values[mid], pivot)?
                                .is_gt()
                            {
                                right = mid;
                            } else {
                                left = mid + 1;
                            }
                        }
                        if left < i {
                            values.copy_within(left..i, left + 1);
                            values[left] = pivot;
                        }
                        i += 1;
                    }
                    hi = run_end;
                }
                runs.push((lo, hi - lo));
                self.collapse_runs(&mut values, &mut tmp, &mut runs, &cmp_ctx, false)?;
                lo = hi;
            }
            self.collapse_runs(&mut values, &mut tmp, &mut runs, &cmp_ctx, true)?;
        }

        if !typed
            && !self.is_proxy(out)
            && self.ctx.heap.replace_array_from_sorted(
                out,
                &values,
                len,
                self.ctx.intrinsics.array_base_shape,
                &vm_roots!(self),
            )?
        {
            return Ok(());
        }
        for i in 0..len {
            self.sequence_put(out, i, values.get(i).copied().unwrap_or(Value::HOLE), depth)?
        }
        Ok(())
    }

    fn collapse_runs(
        &mut self,
        values: &mut [Value],
        tmp: &mut Vec<Value>,
        runs: &mut Vec<(usize, usize)>,
        cmp_ctx: &SortCmp,
        force_all: bool,
    ) -> Result<(), VmError> {
        while runs.len() > 1 {
            let n = runs.len();
            if !force_all {
                let need_merge = if n >= 3 && runs[n - 3].1 <= runs[n - 2].1 + runs[n - 1].1 {
                    true
                } else {
                    runs[n - 2].1 <= runs[n - 1].1
                };
                if !need_merge {
                    break;
                }
            }
            let idx = if n >= 3 && runs[n - 3].1 < runs[n - 1].1 {
                n - 3
            } else {
                n - 2
            };
            let (ls, ll) = runs[idx];
            let (_, rl) = runs[idx + 1];
            self.merge_runs(values, tmp, ls, ll, rl, cmp_ctx)?;
            runs[idx] = (ls, ll + rl);
            runs.remove(idx + 1);
        }
        Ok(())
    }

    #[inline(never)]
    fn compare_sort_vals(
        &mut self,
        ctx: &SortCmp,
        a: Value,
        b: Value,
    ) -> Result<Ordering, VmError> {
        self.sequence_tick()?;
        if a.is_undefined() || b.is_undefined() {
            return Ok(a.is_undefined().cmp(&b.is_undefined()));
        }
        if let Some((oh, mod_id, fn_idx, frame_size, arity, flags)) = ctx.fast_cmp {
            self.call_js_cmp2(
                oh, mod_id, fn_idx, frame_size, arity, flags, a, b, ctx.depth,
            )
        } else if !ctx.compare.is_undefined() {
            let n = self.invoke_callback(ctx.compare, Value::UNDEFINED, &[a, b])?;
            Ok(self
                .coerce_number(n, ctx.depth)?
                .partial_cmp(&0.)
                .unwrap_or(Ordering::Equal))
        } else if ctx.typed {
            let a = ops::to_number(&self.ctx.heap, a);
            let b = ops::to_number(&self.ctx.heap, b);
            if a.is_nan() || b.is_nan() {
                Ok(a.is_nan().cmp(&b.is_nan()))
            } else {
                Ok(a.total_cmp(&b))
            }
        } else {
            Ok(JsString::from_utf8(&self.string_argument(a, ctx.depth)?)
                .cmp_utf16(&JsString::from_utf8(&self.string_argument(b, ctx.depth)?)))
        }
    }

    #[inline(never)]
    fn merge_runs(
        &mut self,
        values: &mut [Value],
        tmp: &mut Vec<Value>,
        left_start: usize,
        left_len: usize,
        right_len: usize,
        ctx: &SortCmp,
    ) -> Result<(), VmError> {
        let mid = left_start + left_len;
        let end = mid + right_len;
        if !self
            .compare_sort_vals(ctx, values[mid - 1], values[mid])?
            .is_gt()
        {
            return Ok(());
        }
        if left_len <= right_len {
            tmp.clear();
            tmp.extend_from_slice(&values[left_start..mid]);
            let (mut i, mut j, mut dst) = (0usize, mid, left_start);
            while i < left_len && j < end {
                if self.compare_sort_vals(ctx, tmp[i], values[j])?.is_gt() {
                    values[dst] = values[j];
                    j += 1;
                } else {
                    values[dst] = tmp[i];
                    i += 1;
                }
                dst += 1;
            }
            if i < left_len {
                values[dst..dst + (left_len - i)].copy_from_slice(&tmp[i..left_len]);
            }
        } else {
            tmp.clear();
            tmp.extend_from_slice(&values[mid..end]);
            let (mut i, mut j, mut dst) = (left_len, right_len, end);
            while i > 0 && j > 0 {
                dst -= 1;
                if self
                    .compare_sort_vals(ctx, values[left_start + i - 1], tmp[j - 1])?
                    .is_gt()
                {
                    i -= 1;
                    values[dst] = values[left_start + i];
                } else {
                    j -= 1;
                    values[dst] = tmp[j];
                }
            }
            if j > 0 {
                values[left_start..left_start + j].copy_from_slice(&tmp[..j]);
            }
        }
        Ok(())
    }
}

struct SortCmp {
    compare: Value,
    fast_cmp: Option<(ObjectHandle, u32, u32, usize, usize, u16)>,
    typed: bool,
    depth: usize,
}
