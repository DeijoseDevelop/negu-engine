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
use negu_gc::{FunctionTarget, NativeFnId, ObjectKind};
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
            ObjectKind::Array(_) => self.ctx.heap.array_set(h, i, v, &vm_roots!(self))?,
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
        let mut values = Vec::new();
        for i in 0..len {
            self.sequence_tick()?;
            if out != h || self.has_elem(h, i, depth)? {
                if values.len() >= self.ctx.heap.config().heap_limit_bytes / size_of::<Value>() {
                    return Err(VmError::OutOfMemory);
                }
                let v = self.sequence_get(h, i, depth)?;
                self.ctx.roots.push(v);
                values.try_reserve(1).map_err(|_| VmError::OutOfMemory)?;
                values.push(v)
            }
        }
        // Mezcla estable e iterativa. Un comparador JS puede lanzar o mutar el receptor.
        let mut tmp = Vec::new();
        tmp.try_reserve_exact(values.len())
            .map_err(|_| VmError::OutOfMemory)?;
        let mut width = 1;
        while width < values.len() {
            tmp.clear();
            for chunk in values.chunks(width * 2) {
                let mid = width.min(chunk.len());
                let (mut i, mut j) = (0, mid);
                while i < mid && j < chunk.len() {
                    self.sequence_tick()?;
                    let (a, b) = (chunk[i], chunk[j]);
                    let order = if a.is_undefined() || b.is_undefined() {
                        a.is_undefined().cmp(&b.is_undefined())
                    } else if !compare.is_undefined() {
                        let n = self.invoke_callback(compare, Value::UNDEFINED, &[a, b])?;
                        self.coerce_number(n, depth)?
                            .partial_cmp(&0.)
                            .unwrap_or(Ordering::Equal)
                    } else if typed {
                        let a = ops::to_number(&self.ctx.heap, a);
                        let b = ops::to_number(&self.ctx.heap, b);
                        if a.is_nan() || b.is_nan() {
                            a.is_nan().cmp(&b.is_nan())
                        } else {
                            a.total_cmp(&b)
                        }
                    } else {
                        JsString::from_utf8(&self.string_argument(a, depth)?)
                            .cmp_utf16(&JsString::from_utf8(&self.string_argument(b, depth)?))
                    };
                    if order.is_gt() {
                        tmp.push(b);
                        j += 1
                    } else {
                        tmp.push(a);
                        i += 1
                    }
                }
                tmp.extend_from_slice(&chunk[i..mid]);
                tmp.extend_from_slice(&chunk[j..]);
            }
            core::mem::swap(&mut values, &mut tmp);
            width *= 2;
        }
        for i in 0..len {
            self.sequence_put(out, i, values.get(i).copied().unwrap_or(Value::HOLE), depth)?
        }
        Ok(())
    }
}
