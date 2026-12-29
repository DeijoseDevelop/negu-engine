//! Implementación de builtins de Capa 2 (`ADR-0022`): `Symbol`, `Map`, `Set`,
//! `WeakMap`, `WeakSet`, `BigInt`, `ArrayBuffer`, `DataView`, 9 `TypedArray`,
//! `Proxy`, `Reflect` y `RegExp`. `#![no_std]` + `alloc`, cero `unsafe`.

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

use negu_builtins::layer2::TYPED_ARRAY_KINDS;
use negu_builtins::native;
use negu_builtins::regexp::{self, RegexError};
use negu_bytecode::op;
use negu_gc::{NativeFnId, ObjectKind, TypedArrayKind};
use negu_runtime::{
    AtomId, JsBigInt, JsErrorKind, JsString, ObjectHandle, PropertyAttrs, Value,
    bigint::MAX_BIGINT_BITS,
};

use crate::frame::IterState;
use crate::{Runner, VmError, ops};

macro_rules! roots {
    ($s:expr) => {
        crate::frame::VmRoots {
            intrinsics: &$s.ctx.intrinsics,
            extra: &$s.ctx.roots,
            jobs: &$s.ctx.jobs,
            modules: &$s.ctx.modules,
            module_generations: &$s.ctx.module_generations,
            modern: $s.ctx.modern.as_deref(),
            #[cfg(feature = "aot-hooks")]
            aot_roots: $s.ctx.aot_root_tracer.as_deref(),
            regs: &$s.regs,
            frames: &$s.frames,
            frame_extras: &$s.frame_extras,
            acc: $s.acc,
            temp: $s.temp,
            last_thrown: $s.last_thrown,
            active_joins: &$s.active_joins,
            iter_stack: &$s.iter_stack,
        }
    };
}

fn clamp_u8(n: f64) -> u8 {
    if n.is_nan() || n <= 0.0 {
        0
    } else if n >= 255.0 {
        255
    } else {
        let f = negu_builtins::math::floor(n);
        let d = n - f;
        if d < 0.5 {
            f as u8
        } else if d > 0.5 {
            (f + 1.0) as u8
        } else if (f as u64).is_multiple_of(2) {
            f as u8
        } else {
            (f + 1.0) as u8
        }
    }
}

fn read_ta_elem(bytes: &[u8], kind: TypedArrayKind, byte_offset: usize) -> Option<Value> {
    let w = kind.byte_width();
    let s = bytes.get(byte_offset..byte_offset + w)?;
    Some(match kind {
        TypedArrayKind::Int8 => Value::from_int32(s[0] as i8 as i32),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => Value::from_int32(s[0] as i32),
        TypedArrayKind::Int16 => Value::from_int32(i16::from_le_bytes([s[0], s[1]]) as i32),
        TypedArrayKind::Uint16 => Value::from_int32(u16::from_le_bytes([s[0], s[1]]) as i32),
        TypedArrayKind::Int32 => Value::from_int32(i32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        TypedArrayKind::Uint32 => {
            let v = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            match i32::try_from(v) {
                Ok(i) => Value::from_int32(i),
                Err(_) => Value::from_f64(v as f64),
            }
        }
        TypedArrayKind::Float32 => {
            Value::from_f64(f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64)
        }
        TypedArrayKind::Float64 => Value::from_f64(f64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ])),
        TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => Value::UNDEFINED,
    })
}

fn write_ta_elem(bytes: &mut [u8], kind: TypedArrayKind, byte_offset: usize, n: f64) -> bool {
    let w = kind.byte_width();
    let Some(s) = bytes.get_mut(byte_offset..byte_offset + w) else {
        return false;
    };
    match kind {
        TypedArrayKind::Int8 => s[0] = negu_runtime::to_int32_bits(n) as i8 as u8,
        TypedArrayKind::Uint8 => s[0] = negu_runtime::to_uint32_bits(n) as u8,
        TypedArrayKind::Uint8Clamped => s[0] = clamp_u8(n),
        TypedArrayKind::Int16 => {
            s.copy_from_slice(&(negu_runtime::to_int32_bits(n) as i16).to_le_bytes());
        }
        TypedArrayKind::Uint16 => {
            s.copy_from_slice(&(negu_runtime::to_uint32_bits(n) as u16).to_le_bytes());
        }
        TypedArrayKind::Int32 => {
            s.copy_from_slice(&negu_runtime::to_int32_bits(n).to_le_bytes());
        }
        TypedArrayKind::Uint32 => {
            s.copy_from_slice(&negu_runtime::to_uint32_bits(n).to_le_bytes());
        }
        TypedArrayKind::Float32 => s.copy_from_slice(&(n as f32).to_le_bytes()),
        TypedArrayKind::Float64 => s.copy_from_slice(&n.to_le_bytes()),
        TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => return false,
    }
    true
}

impl<const NANO: bool> Runner<'_, NANO> {
    pub(crate) fn key_to_atom(&mut self, key: Value) -> AtomId {
        if let Some(sym) = key.as_symbol() {
            self.ctx.atoms.intern_symbol(sym)
        } else {
            let s = ops::to_string_lossy(&self.ctx.heap, key);
            self.ctx.atoms.intern_str(&s)
        }
    }

    pub(crate) fn key_to_value(&mut self, atom: AtomId) -> Result<Value, VmError> {
        if let Some(sym) = self.ctx.atoms.symbol_of(atom) {
            return Ok(Value::from_symbol(sym));
        }
        let s = self
            .ctx
            .atoms
            .get(atom)
            .cloned()
            .unwrap_or_else(|| JsString::from_utf8(""));
        Ok(Value::from_string(
            self.ctx.heap.alloc_string(s, &roots!(self))?,
        ))
    }

    pub(crate) fn is_proxy(&self, oh: ObjectHandle) -> bool {
        !NANO
            && self
                .ctx
                .heap
                .get_object(oh)
                .is_ok_and(|o| matches!(o.kind, ObjectKind::Proxy { .. }))
    }

    pub(crate) fn proxy_parts(
        &mut self,
        proxy: ObjectHandle,
        stop_depth: usize,
    ) -> Result<Option<(ObjectHandle, ObjectHandle)>, VmError> {
        match self.ctx.heap.get_object(proxy)?.kind {
            ObjectKind::Proxy {
                target,
                handler,
                revoked,
            } => {
                if revoked {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "no se puede operar sobre un Proxy revocado",
                        stop_depth,
                    )?;
                    Ok(None)
                } else {
                    Ok(Some((target, handler)))
                }
            }
            _ => Ok(None),
        }
    }

    #[inline(never)]
    pub(crate) fn proxy_get(
        &mut self,
        proxy: ObjectHandle,
        atom: AtomId,
        receiver: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let res = self.with_native_depth(|s| {
            let Some((target, handler)) = s.proxy_parts(proxy, stop_depth)? else {
                return Ok(Value::UNDEFINED);
            };
            let a_get = s.ctx.atoms.intern_str("get");
            let trap = s.ctx.heap.get_property(handler, a_get)?;
            if !trap.is_undefined() && !trap.is_null() {
                let key_v = s.key_to_value(atom)?;
                return s.invoke_callback(
                    trap,
                    Value::from_object(handler),
                    &[Value::from_object(target), key_v, receiver],
                );
            }
            s.read_prop_value(Value::from_object(target), atom, stop_depth)
        });
        match res {
            Ok(v) => Ok(v),
            Err(VmError::StackOverflow) => {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                Ok(Value::UNDEFINED)
            }
            Err(e) => Err(e),
        }
    }

    #[inline(never)]
    pub(crate) fn proxy_set(
        &mut self,
        proxy: ObjectHandle,
        atom: AtomId,
        val: Value,
        receiver: Value,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let res = self.with_native_depth(|s| {
            let Some((target, handler)) = s.proxy_parts(proxy, stop_depth)? else {
                return Ok(false);
            };
            let a_set = s.ctx.atoms.intern_str("set");
            let trap = s.ctx.heap.get_property(handler, a_set)?;
            if !trap.is_undefined() && !trap.is_null() {
                let key_v = s.key_to_value(atom)?;
                let res = s.invoke_callback(
                    trap,
                    Value::from_object(handler),
                    &[Value::from_object(target), key_v, val, receiver],
                )?;
                return Ok(ops::to_boolean(&s.ctx.heap, res));
            }
            if s.is_proxy(target) {
                return s.proxy_set(target, atom, val, receiver, stop_depth);
            }
            if atom == crate::well_known::LENGTH
                && matches!(s.ctx.heap.get_object(target)?.kind, ObjectKind::Array(_))
            {
                return s.set_array_length(target, val, false, stop_depth);
            }
            if let Some(ok) = s.write_array_key(target, atom, val)? {
                return Ok(ok);
            }
            Ok(s.ctx.heap.set_property_attrs_checked(
                target,
                atom,
                val,
                PropertyAttrs::DATA_DEFAULT,
                &roots!(s),
            )?)
        });
        match res {
            Ok(v) => Ok(v),
            Err(VmError::StackOverflow) => {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn proxy_has(
        &mut self,
        proxy: ObjectHandle,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let res = self.with_native_depth(|s| {
            let Some((target, handler)) = s.proxy_parts(proxy, stop_depth)? else {
                return Ok(false);
            };
            let a_has = s.ctx.atoms.intern_str("has");
            let trap = s.ctx.heap.get_property(handler, a_has)?;
            if !trap.is_undefined() && !trap.is_null() {
                let key_v = s.key_to_value(atom)?;
                let res = s.invoke_callback(
                    trap,
                    Value::from_object(handler),
                    &[Value::from_object(target), key_v],
                )?;
                return Ok(ops::to_boolean(&s.ctx.heap, res));
            }
            if s.is_proxy(target) {
                return s.proxy_has(target, atom, stop_depth);
            }
            if let ObjectKind::Array(arr) = &s.ctx.heap.get_object(target)?.kind
                && let Some(idx) = crate::parse_canonical_index(&s.ctx.atoms, atom)
                && arr.has(idx)
            {
                return Ok(true);
            }
            Ok(s.ctx.heap.has_property(target, atom)?)
        });
        match res {
            Ok(v) => Ok(v),
            Err(VmError::StackOverflow) => {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn proxy_delete(
        &mut self,
        proxy: ObjectHandle,
        atom: AtomId,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let Some((target, handler)) = self.proxy_parts(proxy, stop_depth)? else {
            return Ok(false);
        };
        let a_del = self.ctx.atoms.intern_str("deleteProperty");
        let trap = self.ctx.heap.get_property(handler, a_del)?;
        if !trap.is_undefined() && !trap.is_null() {
            let key_v = self.key_to_value(atom)?;
            let res = self.invoke_callback(
                trap,
                Value::from_object(handler),
                &[Value::from_object(target), key_v],
            )?;
            return Ok(ops::to_boolean(&self.ctx.heap, res));
        }
        if self.is_proxy(target) {
            return self.proxy_delete(target, atom, stop_depth);
        }
        Ok(self.ctx.heap.delete_property(target, atom)?)
    }

    pub(crate) fn proxy_own_keys(
        &mut self,
        proxy: ObjectHandle,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some((target, handler)) = self.proxy_parts(proxy, stop_depth)? else {
            return Ok(Value::UNDEFINED);
        };
        let a_ok = self.ctx.atoms.intern_str("ownKeys");
        let trap = self.ctx.heap.get_property(handler, a_ok)?;
        if !trap.is_undefined() && !trap.is_null() {
            return self.invoke_callback(
                trap,
                Value::from_object(handler),
                &[Value::from_object(target)],
            );
        }
        self.reflect_own_keys(Value::from_object(target), stop_depth)
    }

    pub(crate) fn proxy_get_proto(
        &mut self,
        proxy: ObjectHandle,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let res = self.with_native_depth(|s| {
            let Some((target, handler)) = s.proxy_parts(proxy, stop_depth)? else {
                return Ok(Value::NULL);
            };
            let a_gp = s.ctx.atoms.intern_str("getPrototypeOf");
            let trap = s.ctx.heap.get_property(handler, a_gp)?;
            if !trap.is_undefined() && !trap.is_null() {
                return s.invoke_callback(
                    trap,
                    Value::from_object(handler),
                    &[Value::from_object(target)],
                );
            }
            Ok(s.ctx
                .heap
                .get_prototype(target)?
                .map(Value::from_object)
                .unwrap_or(Value::NULL))
        });
        match res {
            Ok(v) => Ok(v),
            Err(VmError::StackOverflow) => {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                Ok(Value::NULL)
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn proxy_set_proto(
        &mut self,
        proxy: ObjectHandle,
        proto: Option<ObjectHandle>,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let res = self.with_native_depth(|s| {
            let Some((target, handler)) = s.proxy_parts(proxy, stop_depth)? else {
                return Ok(false);
            };
            let a_sp = s.ctx.atoms.intern_str("setPrototypeOf");
            let trap = s.ctx.heap.get_property(handler, a_sp)?;
            if !trap.is_undefined() && !trap.is_null() {
                let pv = proto.map(Value::from_object).unwrap_or(Value::NULL);
                let res = s.invoke_callback(
                    trap,
                    Value::from_object(handler),
                    &[Value::from_object(target), pv],
                )?;
                return Ok(ops::to_boolean(&s.ctx.heap, res));
            }
            s.ctx.heap.set_prototype(target, proto)?;
            Ok(true)
        });
        match res {
            Ok(v) => Ok(v),
            Err(VmError::StackOverflow) => {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    #[inline(never)]
    pub(crate) fn proxy_call(
        &mut self,
        proxy: ObjectHandle,
        this_val: Value,
        args: &[Value],
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<Option<Value>, VmError> {
        let res = self.with_native_depth(|s| {
            let Some((target, handler)) = s.proxy_parts(proxy, stop_depth)? else {
                return Ok(None);
            };
            let trap_name = if is_construct { "construct" } else { "apply" };
            let a_trap = s.ctx.atoms.intern_str(trap_name);
            let trap = s.ctx.heap.get_property(handler, a_trap)?;
            if !trap.is_undefined() && !trap.is_null() {
                let arr = s
                    .ctx
                    .heap
                    .alloc_array(Some(s.ctx.intrinsics.array_proto), &roots!(s))?;
                for &a in args {
                    s.ctx.heap.array_push(arr, a, &roots!(s))?;
                }
                let call_args = if is_construct {
                    alloc::vec![
                        Value::from_object(target),
                        Value::from_object(arr),
                        Value::from_object(proxy)
                    ]
                } else {
                    alloc::vec![
                        Value::from_object(target),
                        this_val,
                        Value::from_object(arr)
                    ]
                };
                return Ok(Some(s.invoke_callback(
                    trap,
                    Value::from_object(handler),
                    &call_args,
                )?));
            }
            let res = s.invoke_callback(Value::from_object(target), this_val, args)?;
            Ok(Some(res))
        });
        match res {
            Ok(v) => Ok(v),
            Err(VmError::StackOverflow) => {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Maximum call stack size exceeded",
                    stop_depth,
                )?;
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    fn read_ta_value(&mut self, bytes: &[u8], kind: TypedArrayKind) -> Result<Value, VmError> {
        match kind {
            TypedArrayKind::BigInt64 => {
                if bytes.len() < 8 {
                    return Ok(Value::UNDEFINED);
                }
                let v = i64::from_le_bytes([
                    bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                ]);
                let bh = self
                    .ctx
                    .heap
                    .alloc_bigint(JsBigInt::from_i64(v), &roots!(self))?;
                Ok(Value::from_bigint(bh))
            }
            TypedArrayKind::BigUint64 => {
                if bytes.len() < 8 {
                    return Ok(Value::UNDEFINED);
                }
                let v = u64::from_le_bytes([
                    bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                ]);
                let bh = self
                    .ctx
                    .heap
                    .alloc_bigint(JsBigInt::from_u64(v), &roots!(self))?;
                Ok(Value::from_bigint(bh))
            }
            _ => Ok(read_ta_elem(bytes, kind, 0).unwrap_or(Value::UNDEFINED)),
        }
    }

    fn value_to_bigint_le(
        &mut self,
        val: Value,
        stop_depth: usize,
    ) -> Result<Option<[u8; 8]>, VmError> {
        if let Some(bh) = val.as_bigint() {
            let bits = self.ctx.heap.get_bigint(bh)?.to_u64_wrapping();
            return Ok(Some(bits.to_le_bytes()));
        }
        if let Some(b) = val.as_bool() {
            return Ok(Some(u64::from(b).to_le_bytes()));
        }
        if let Some(sh) = val.as_string() {
            let text = self.ctx.heap.get_string(sh)?.to_utf8_lossy();
            return match JsBigInt::parse_str(&text) {
                Some(bi) => Ok(Some(bi.to_u64_wrapping().to_le_bytes())),
                None => {
                    self.throw_new_error(
                        JsErrorKind::SyntaxError,
                        "cadena inválida para BigInt",
                        stop_depth,
                    )?;
                    Ok(None)
                }
            };
        }
        self.throw_new_error(
            JsErrorKind::TypeError,
            "Cannot convert value to a BigInt",
            stop_depth,
        )?;
        Ok(None)
    }

    pub(crate) fn typed_array_get(
        &mut self,
        oh: ObjectHandle,
        idx: usize,
    ) -> Result<Value, VmError> {
        let ObjectKind::TypedArray(ta) = &self.ctx.heap.get_object(oh)?.kind else {
            return Ok(Value::UNDEFINED);
        };
        let (buffer, kind, byte_offset, length) = (ta.buffer, ta.kind, ta.byte_offset, ta.length);
        if idx >= length {
            return Ok(Value::UNDEFINED);
        }
        let w = kind.byte_width();
        let start = byte_offset + idx * w;
        let mut tmp = [0u8; 8];
        match &self.ctx.heap.get_object(buffer)?.kind {
            ObjectKind::ArrayBuffer(bytes) => {
                let Some(slice) = bytes.get(start..start + w) else {
                    return Ok(Value::UNDEFINED);
                };
                tmp[..w].copy_from_slice(slice);
            }
            ObjectKind::SharedArrayBuffer(bytes) => {
                if start + w > bytes.len() {
                    return Ok(Value::UNDEFINED);
                }
                for (i, slot) in tmp[..w].iter_mut().enumerate() {
                    *slot = bytes[start + i].load(core::sync::atomic::Ordering::SeqCst);
                }
            }
            _ => return Ok(Value::UNDEFINED),
        }
        self.read_ta_value(&tmp[..w], kind)
    }

    pub(crate) fn typed_array_set(
        &mut self,
        oh: ObjectHandle,
        idx: usize,
        val: Value,
        stop_depth: usize,
    ) -> Result<bool, VmError> {
        let ObjectKind::TypedArray(ta) = &self.ctx.heap.get_object(oh)?.kind else {
            return Ok(false);
        };
        let (buffer, kind, byte_offset, length) = (ta.buffer, ta.kind, ta.byte_offset, ta.length);
        let w = kind.byte_width();
        let mut tmp = [0u8; 8];
        if kind.is_bigint() {
            let Some(bytes) = self.value_to_bigint_le(val, stop_depth)? else {
                return Ok(false);
            };
            tmp = bytes;
        } else {
            if val.is_bigint() {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot convert a BigInt value to a number",
                    stop_depth,
                )?;
                return Ok(false);
            }
            let n = ops::to_number(&self.ctx.heap, val);
            let _ = write_ta_elem(&mut tmp[..w], kind, 0, n);
        }
        if idx >= length {
            return Ok(true);
        }
        let start = byte_offset + idx * w;
        match &mut self.ctx.heap.get_object_mut(buffer)?.kind {
            ObjectKind::ArrayBuffer(bytes) => {
                if let Some(dst) = bytes.get_mut(start..start + w) {
                    dst.copy_from_slice(&tmp[..w]);
                }
            }
            ObjectKind::SharedArrayBuffer(bytes) if start + w <= bytes.len() => {
                for (i, &b) in tmp[..w].iter().enumerate() {
                    bytes[start + i].store(b, core::sync::atomic::Ordering::SeqCst);
                }
            }
            _ => {}
        }
        Ok(true)
    }

    #[inline(never)]
    pub(crate) fn bigint_binop(
        &mut self,
        opcode: u8,
        lhs: Value,
        rhs: Value,
        stop_depth: usize,
    ) -> Result<Option<Value>, VmError> {
        if !lhs.is_bigint() && !rhs.is_bigint() {
            return Ok(None);
        }
        let (Some(ba), Some(bb)) = (lhs.as_bigint(), rhs.as_bigint()) else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "no se pueden mezclar BigInt y otros tipos en aritmética",
                stop_depth,
            )?;
            return Ok(Some(Value::UNDEFINED));
        };
        let a = self.ctx.heap.get_bigint(ba)?.clone();
        let b = self.ctx.heap.get_bigint(bb)?.clone();
        let out = match opcode {
            op::ADD => a.add(&b),
            op::SUB => a.sub(&b),
            op::MUL => a.mul(&b),
            op::DIV => {
                let Some((q, _)) = a.div_rem(&b) else {
                    self.throw_new_error(JsErrorKind::RangeError, "división por 0n", stop_depth)?;
                    return Ok(Some(Value::UNDEFINED));
                };
                q
            }
            op::REM => {
                let Some((_, r)) = a.div_rem(&b) else {
                    self.throw_new_error(JsErrorKind::RangeError, "módulo por 0n", stop_depth)?;
                    return Ok(Some(Value::UNDEFINED));
                };
                r
            }
            op::POW => {
                if b.is_negative() {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "exponente BigInt negativo",
                        stop_depth,
                    )?;
                    return Ok(Some(Value::UNDEFINED));
                }
                let exp = b.to_i64_saturating();
                if exp > u32::MAX as i64 {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "exponente BigInt fuera de rango",
                        stop_depth,
                    )?;
                    return Ok(Some(Value::UNDEFINED));
                }
                let Some(p) = a.pow_u32(exp as u32) else {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "resultado BigInt excede el límite de bits",
                        stop_depth,
                    )?;
                    return Ok(Some(Value::UNDEFINED));
                };
                p
            }
            op::BIT_AND => a.bit_and(&b),
            op::BIT_OR => a.bit_or(&b),
            op::BIT_XOR => a.bit_xor(&b),
            op::SHL => {
                if b.is_negative() {
                    let shift = b.neg().to_i64_saturating().min(MAX_BIGINT_BITS as i64) as u32;
                    a.shr(shift)
                } else {
                    let shift = b.to_i64_saturating();
                    if shift > MAX_BIGINT_BITS as i64 {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "desplazamiento BigInt excede el límite",
                            stop_depth,
                        )?;
                        return Ok(Some(Value::UNDEFINED));
                    }
                    let Some(s) = a.shl(shift as u32) else {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "resultado BigInt excede el límite de bits",
                            stop_depth,
                        )?;
                        return Ok(Some(Value::UNDEFINED));
                    };
                    s
                }
            }
            op::SHR => {
                if b.is_negative() {
                    let shift = b.neg().to_i64_saturating();
                    if shift > MAX_BIGINT_BITS as i64 {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "desplazamiento BigInt excede el límite",
                            stop_depth,
                        )?;
                        return Ok(Some(Value::UNDEFINED));
                    }
                    let Some(s) = a.shl(shift as u32) else {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "resultado BigInt excede el límite de bits",
                            stop_depth,
                        )?;
                        return Ok(Some(Value::UNDEFINED));
                    };
                    s
                } else {
                    let shift = b.to_i64_saturating().min(MAX_BIGINT_BITS as i64) as u32;
                    a.shr(shift)
                }
            }
            op::USHR => {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "BigInt no soporta desplazamiento sin signo >>>",
                    stop_depth,
                )?;
                return Ok(Some(Value::UNDEFINED));
            }
            _ => return Ok(None),
        };
        let h = self.ctx.heap.alloc_bigint(out, &roots!(self))?;
        Ok(Some(Value::from_bigint(h)))
    }

    pub(crate) fn bigint_cmp(&self, lhs: Value, rhs: Value) -> Result<Option<Ordering>, VmError> {
        if !lhs.is_bigint() && !rhs.is_bigint() {
            return Ok(None);
        }
        match (lhs.as_bigint(), rhs.as_bigint()) {
            (Some(ba), Some(bb)) => Ok(Some(
                self.ctx
                    .heap
                    .get_bigint(ba)?
                    .cmp_val(self.ctx.heap.get_bigint(bb)?),
            )),
            (Some(ba), None) => {
                let n = ops::to_number(&self.ctx.heap, rhs);
                Ok(ops::cmp_bigint_f64(self.ctx.heap.get_bigint(ba)?, n))
            }
            (None, Some(bb)) => {
                let n = ops::to_number(&self.ctx.heap, lhs);
                Ok(ops::cmp_bigint_f64(self.ctx.heap.get_bigint(bb)?, n).map(Ordering::reverse))
            }
            (None, None) => Ok(None),
        }
    }

    #[inline(never)]
    pub(crate) fn for_of_init(&mut self, val: Value) -> Result<IterState, VmError> {
        if val.is_null() || val.is_undefined() {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("value is not iterable"),
                stack: String::new(),
            });
        }
        if !NANO && let Some(custom) = self.try_custom_iter(val)? {
            return Ok(custom);
        }
        if let Some(oh) = val.as_object() {
            enum Kind {
                Array,
                Map(Vec<(Value, Value)>),
                Set(Vec<Value>),
                TypedArray(usize),
                NotIterable,
            }
            let k = match &self.ctx.heap.get_object(oh)?.kind {
                ObjectKind::Array(_) => Kind::Array,
                ObjectKind::Map(entries) if !NANO => Kind::Map(entries.as_ref().clone()),
                ObjectKind::Set(values) if !NANO => Kind::Set(values.as_ref().clone()),
                ObjectKind::TypedArray(ta) if !NANO => Kind::TypedArray(ta.length),
                _ => Kind::NotIterable,
            };
            return match k {
                Kind::Array => Ok(IterState::Array { obj: oh, idx: 0 }),
                Kind::Map(entries) => {
                    let scope = self.ctx.roots.open_scope();
                    let out = (|| -> Result<IterState, VmError> {
                        let mut items = Vec::with_capacity(entries.len());
                        for &(mk, mv) in &entries {
                            self.ctx.roots.push(mk);
                            self.ctx.roots.push(mv);
                        }
                        for (mk, mv) in entries {
                            let pair = self.ctx.heap.alloc_array(
                                Some(self.ctx.intrinsics.array_proto),
                                &roots!(self),
                            )?;
                            let pv = Value::from_object(pair);
                            self.ctx.roots.push(pv);
                            self.ctx.heap.array_push(pair, mk, &roots!(self))?;
                            self.ctx.heap.array_push(pair, mv, &roots!(self))?;
                            items.push(pv);
                        }
                        Ok(IterState::Values { items, idx: 0 })
                    })();
                    self.ctx.roots.close_scope(scope);
                    out
                }
                Kind::Set(values) => Ok(IterState::Values {
                    items: values,
                    idx: 0,
                }),
                Kind::TypedArray(len) => {
                    let mut items = Vec::with_capacity(len);
                    for i in 0..len {
                        items.push(self.typed_array_get(oh, i)?);
                    }
                    Ok(IterState::Values { items, idx: 0 })
                }
                Kind::NotIterable => Err(VmError::UncaughtException {
                    name: String::from("TypeError"),
                    message: String::from("value is not iterable"),
                    stack: String::new(),
                }),
            };
        }
        if let Some(sh) = val.as_string() {
            return Ok(IterState::String { str_h: sh, idx: 0 });
        }
        Err(VmError::UncaughtException {
            name: String::from("TypeError"),
            message: String::from("value is not iterable"),
            stack: String::new(),
        })
    }

    #[inline(never)]
    pub(crate) fn new_regexp_val(
        &mut self,
        pattern: &[u16],
        flags: &str,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if let Err(err) = regexp::compile(pattern, flags) {
            let msg = match err {
                RegexError::Syntax(m) => m,
                RegexError::BudgetExceeded => "presupuesto RegExp excedido",
                RegexError::Interrupted => return Err(VmError::Interrupted),
            };
            self.throw_new_error(JsErrorKind::SyntaxError, msg, stop_depth)?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let ph = self
                .ctx
                .heap
                .alloc_string(JsString::from_utf16(pattern), &roots!(self))?;
            self.ctx.roots.push(Value::from_string(ph));
            let fh = self.ctx.heap.alloc_str(flags, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(fh));
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.modern()?.regexp_proto,
            )?;
            let re = self
                .ctx
                .heap
                .alloc_regexp(Some(proto), ph, fh, &roots!(self))?;
            self.ctx.roots.push(Value::from_object(re));
            let a_li = self.ctx.atoms.intern_str("lastIndex");
            self.ctx
                .heap
                .set_property(re, a_li, Value::from_int32(0), &roots!(self))?;
            Ok(Value::from_object(re))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn set_last_index_checked(
        &mut self,
        oh: ObjectHandle,
        val: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let a_li = self.ctx.atoms.intern_str("lastIndex");
        if let Some((_, attrs)) = self.ctx.heap.get_own_property_descriptor_info(oh, a_li)?
            && !attrs.is_writable()
            && !attrs.is_accessor()
        {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Cannot assign to read only property 'lastIndex'"),
                stack: String::new(),
            });
        }
        let saved_d = self.frames.len();
        let saved_pc = self.frames.last().map(|f| f.pc);
        self.write_prop_cached(oh, a_li, val, 0, 0, 0, stop_depth)?;
        if self.frames.len() != saved_d || self.frames.last().map(|f| f.pc) != saved_pc {
            return Err(VmError::UncaughtException {
                name: String::from("Error"),
                message: String::from("lastIndex setter threw"),
                stack: String::new(),
            });
        }
        Ok(())
    }

    fn exec_regexp_obj(
        &mut self,
        re_obj: ObjectHandle,
        input_units: &[u16],
        use_last_index: bool,
        stop_depth: usize,
    ) -> Result<Option<regexp::RegexMatch>, VmError> {
        let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(re_obj)?.kind else {
            return Ok(None);
        };
        let (pattern, flags) = (re.pattern, re.flags);
        let pat_units: Vec<u16> = self.ctx.heap.get_string(pattern)?.to_utf16_vec();
        let flags_s = self.ctx.heap.get_string(flags)?.to_utf8_lossy();
        let compiled = match regexp::compile(&pat_units, &flags_s) {
            Ok(c) => c,
            Err(RegexError::Syntax(m)) => {
                self.throw_new_error(JsErrorKind::SyntaxError, m, stop_depth)?;
                return Ok(None);
            }
            Err(RegexError::BudgetExceeded) => return Err(VmError::BudgetExceeded),
            Err(RegexError::Interrupted) => return Err(VmError::Interrupted),
        };
        let a_li = self.ctx.atoms.intern_str("lastIndex");
        let start_pos = if use_last_index && (compiled.flags.global || compiled.flags.sticky) {
            let v = self.ctx.heap.get_property(re_obj, a_li)?;
            (ops::to_number(&self.ctx.heap, v).max(0.0)) as usize
        } else {
            0
        };
        let mut budget = self.budget;
        let res = compiled.find(
            input_units,
            start_pos,
            &mut budget,
            self.ctx.interrupt.as_atomic(),
        );
        self.budget = budget;
        match res {
            Ok(Some(m)) => {
                if use_last_index && (compiled.flags.global || compiled.flags.sticky) {
                    self.set_last_index_checked(re_obj, Value::from_f64(m.end as f64), stop_depth)?;
                    if let ObjectKind::RegExp(re) = &mut self.ctx.heap.get_object_mut(re_obj)?.kind
                    {
                        re.last_index = m.end;
                    }
                }
                Ok(Some(m))
            }
            Ok(None) => {
                if use_last_index && (compiled.flags.global || compiled.flags.sticky) {
                    self.set_last_index_checked(re_obj, Value::from_int32(0), stop_depth)?;
                    if let ObjectKind::RegExp(re) = &mut self.ctx.heap.get_object_mut(re_obj)?.kind
                    {
                        re.last_index = 0;
                    }
                }
                Ok(None)
            }
            Err(RegexError::BudgetExceeded) => Err(VmError::BudgetExceeded),
            Err(RegexError::Interrupted) => Err(VmError::Interrupted),
            Err(RegexError::Syntax(m)) => {
                self.throw_new_error(JsErrorKind::SyntaxError, m, stop_depth)?;
                Ok(None)
            }
        }
    }

    pub(crate) fn str_replace_regexp(
        &mut self,
        this_val: Value,
        re_obj: ObjectHandle,
        rep: Value,
        force_all: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let input_s = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_string(input_s));
        self.ctx.roots.push(Value::from_object(re_obj));
        self.ctx.roots.push(rep);
        let res = (|| -> Result<Value, VmError> {
            let input_units = self.ctx.heap.flatten_string(input_s)?.to_utf16_vec();
            let rep_is_fn = rep
                .as_object()
                .and_then(|o| self.ctx.heap.get_object(o).ok())
                .is_some_and(|o| {
                    matches!(
                        o.kind,
                        ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
                    )
                });
            let rep_units: Vec<u16> = if rep_is_fn {
                Vec::new()
            } else {
                ops::to_string_lossy(&self.ctx.heap, rep)
                    .encode_utf16()
                    .collect()
            };
            let global = if let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(re_obj)?.kind {
                self.ctx
                    .heap
                    .get_string(re.flags)?
                    .to_utf8_lossy()
                    .contains('g')
            } else {
                false
            };
            if force_all && !global {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "String.prototype.replaceAll called with a non-global RegExp argument",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            if global {
                let a_li = self.ctx.atoms.intern_str("lastIndex");
                self.set_last_index_checked(re_obj, Value::from_int32(0), stop_depth)?;
                let _ = a_li;
            }
            let replace_all = force_all || global;
            let mut out: Vec<u16> = Vec::new();
            let mut cursor = 0usize;
            loop {
                let Some(m) =
                    self.exec_regexp_obj(re_obj, &input_units[cursor..], !replace_all, stop_depth)?
                else {
                    out.extend_from_slice(&input_units[cursor..]);
                    break;
                };
                let abs_start = cursor + m.start;
                let abs_end = cursor + m.end;
                out.extend_from_slice(&input_units[cursor..abs_start]);
                if rep_is_fn {
                    let cb_scope = self.ctx.roots.open_scope();
                    let cb_res = (|| -> Result<(), VmError> {
                        let mut cb_args = Vec::new();
                        for cap in &m.captures {
                            match cap {
                                Some((s, e)) => {
                                    let u = &input_units[cursor + *s..cursor + *e];
                                    let sh = self
                                        .ctx
                                        .heap
                                        .alloc_string(JsString::from_utf16(u), &roots!(self))?;
                                    let sv = Value::from_string(sh);
                                    self.ctx.roots.push(sv);
                                    cb_args.push(sv);
                                }
                                None => cb_args.push(Value::UNDEFINED),
                            }
                        }
                        cb_args.push(Value::from_f64(abs_start as f64));
                        cb_args.push(Value::from_string(input_s));
                        let r = self.invoke_callback(rep, Value::UNDEFINED, &cb_args)?;
                        let rs = ops::to_string_lossy(&self.ctx.heap, r);
                        out.extend(rs.encode_utf16());
                        Ok(())
                    })();
                    self.ctx.roots.close_scope(cb_scope);
                    cb_res?;
                } else {
                    expand_replacement_utf16(
                        &rep_units,
                        &input_units,
                        abs_start,
                        abs_end,
                        &m.captures,
                        cursor,
                        &m.groups,
                        &mut out,
                    );
                }
                if !replace_all {
                    out.extend_from_slice(&input_units[abs_end..]);
                    break;
                }
                if abs_end == abs_start {
                    if abs_end >= input_units.len() {
                        break;
                    }
                    out.push(input_units[abs_end]);
                    cursor = abs_end + 1;
                } else {
                    cursor = abs_end;
                }
            }
            Ok(Value::from_string(
                self.ctx
                    .heap
                    .alloc_string(JsString::from_utf16(&out), &roots!(self))?,
            ))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn str_split_regexp(
        &mut self,
        this_val: Value,
        re_obj: ObjectHandle,
        limit_val: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let limit = if limit_val.is_undefined() {
            u32::MAX as usize
        } else {
            negu_runtime::to_uint32_bits(ops::to_number(&self.ctx.heap, limit_val)) as usize
        };
        let input_s = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let input_units = self.ctx.heap.flatten_string(input_s)?.to_utf16_vec();
        let arr = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
        if limit == 0 {
            return Ok(Value::from_object(arr));
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(arr));
        let mut count = 0usize;
        let res = (|| -> Result<Value, VmError> {
            let mut cursor = 0usize;
            loop {
                let Some(m) =
                    self.exec_regexp_obj(re_obj, &input_units[cursor..], false, stop_depth)?
                else {
                    let sh = self.ctx.heap.alloc_string(
                        JsString::from_utf16(&input_units[cursor..]),
                        &roots!(self),
                    )?;
                    self.ctx
                        .heap
                        .array_push(arr, Value::from_string(sh), &roots!(self))?;
                    break;
                };
                let abs_start = cursor + m.start;
                let abs_end = cursor + m.end;
                let part = self.ctx.heap.alloc_string(
                    JsString::from_utf16(&input_units[cursor..abs_start]),
                    &roots!(self),
                )?;
                self.ctx
                    .heap
                    .array_push(arr, Value::from_string(part), &roots!(self))?;
                count += 1;
                if count >= limit {
                    return Ok(Value::from_object(arr));
                }
                for cap in m.captures.iter().skip(1) {
                    let v = match cap {
                        Some((s, e)) => {
                            let sh = self.ctx.heap.alloc_string(
                                JsString::from_utf16(&input_units[cursor + *s..cursor + *e]),
                                &roots!(self),
                            )?;
                            Value::from_string(sh)
                        }
                        None => Value::UNDEFINED,
                    };
                    self.ctx.heap.array_push(arr, v, &roots!(self))?;
                    count += 1;
                    if count >= limit {
                        return Ok(Value::from_object(arr));
                    }
                }
                if abs_end == abs_start {
                    cursor = abs_end + 1;
                    if cursor > input_units.len() {
                        break;
                    }
                } else {
                    cursor = abs_end;
                }
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn make_match_array(
        &mut self,
        input_units: &[u16],
        m: &regexp::RegexMatch,
        base: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            for cap in &m.captures {
                match cap {
                    Some((s, e)) => {
                        let sh = self.ctx.heap.alloc_string(
                            JsString::from_utf16(&input_units[*s..*e]),
                            &roots!(self),
                        )?;
                        self.ctx
                            .heap
                            .array_push(arr, Value::from_string(sh), &roots!(self))?;
                    }
                    None => {
                        self.ctx
                            .heap
                            .array_push(arr, Value::UNDEFINED, &roots!(self))?;
                    }
                }
            }
            let a_idx = self.ctx.atoms.intern_str("index");
            self.ctx.heap.set_property(
                arr,
                a_idx,
                Value::from_f64((base + m.start) as f64),
                &roots!(self),
            )?;
            if !m.groups.is_empty() {
                let g_obj = self
                    .ctx
                    .heap
                    .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
                let g_scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(Value::from_object(g_obj));
                for (name, cap) in &m.groups {
                    let ga = self.ctx.atoms.intern_str(name);
                    let val = match cap {
                        Some((s, e)) => Value::from_string(self.ctx.heap.alloc_string(
                            JsString::from_utf16(&input_units[*s..*e]),
                            &roots!(self),
                        )?),
                        None => Value::UNDEFINED,
                    };
                    self.ctx.heap.set_property(g_obj, ga, val, &roots!(self))?;
                }
                let a_groups = self.ctx.atoms.intern_str("groups");
                self.ctx.heap.set_property(
                    arr,
                    a_groups,
                    Value::from_object(g_obj),
                    &roots!(self),
                )?;
                self.ctx.roots.close_scope(g_scope);
            }
            if m.has_indices {
                let ind_arr = self
                    .ctx
                    .heap
                    .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
                let ind_scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(Value::from_object(ind_arr));
                for cap in &m.captures {
                    match cap {
                        Some((s, e)) => {
                            let pair = self.ctx.heap.alloc_array(
                                Some(self.ctx.intrinsics.array_proto),
                                &roots!(self),
                            )?;
                            let p_scope = self.ctx.roots.open_scope();
                            self.ctx.roots.push(Value::from_object(pair));
                            self.ctx.heap.array_push(
                                pair,
                                Value::from_f64((base + s) as f64),
                                &roots!(self),
                            )?;
                            self.ctx.heap.array_push(
                                pair,
                                Value::from_f64((base + e) as f64),
                                &roots!(self),
                            )?;
                            self.ctx.heap.array_push(
                                ind_arr,
                                Value::from_object(pair),
                                &roots!(self),
                            )?;
                            self.ctx.roots.close_scope(p_scope);
                        }
                        None => {
                            self.ctx
                                .heap
                                .array_push(ind_arr, Value::UNDEFINED, &roots!(self))?;
                        }
                    }
                }
                if !m.groups.is_empty() {
                    let ig = self
                        .ctx
                        .heap
                        .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
                    let ig_scope = self.ctx.roots.open_scope();
                    self.ctx.roots.push(Value::from_object(ig));
                    for (name, cap) in &m.groups {
                        let ga = self.ctx.atoms.intern_str(name);
                        let val = match cap {
                            Some((s, e)) => {
                                let pair = self.ctx.heap.alloc_array(
                                    Some(self.ctx.intrinsics.array_proto),
                                    &roots!(self),
                                )?;
                                let p_scope = self.ctx.roots.open_scope();
                                self.ctx.roots.push(Value::from_object(pair));
                                self.ctx.heap.array_push(
                                    pair,
                                    Value::from_f64((base + s) as f64),
                                    &roots!(self),
                                )?;
                                self.ctx.heap.array_push(
                                    pair,
                                    Value::from_f64((base + e) as f64),
                                    &roots!(self),
                                )?;
                                self.ctx.roots.close_scope(p_scope);
                                Value::from_object(pair)
                            }
                            None => Value::UNDEFINED,
                        };
                        self.ctx.heap.set_property(ig, ga, val, &roots!(self))?;
                    }
                    let a_groups = self.ctx.atoms.intern_str("groups");
                    self.ctx.heap.set_property(
                        ind_arr,
                        a_groups,
                        Value::from_object(ig),
                        &roots!(self),
                    )?;
                    self.ctx.roots.close_scope(ig_scope);
                }
                let a_indices = self.ctx.atoms.intern_str("indices");
                self.ctx.heap.set_property(
                    arr,
                    a_indices,
                    Value::from_object(ind_arr),
                    &roots!(self),
                )?;
                self.ctx.roots.close_scope(ind_scope);
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn reflect_own_keys(&mut self, target: Value, stop_depth: usize) -> Result<Value, VmError> {
        let Some(oh) = target.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Reflect.ownKeys requiere un objeto",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let names = self.object_keys_sorted(oh, false)?;
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            let mut syms = Vec::new();
            for atom in names {
                if self.ctx.atoms.is_private_atom(atom) {
                    continue;
                }
                if let Some(sym) = self.ctx.atoms.symbol_of(atom) {
                    syms.push(Value::from_symbol(sym));
                } else {
                    let s = self
                        .ctx
                        .atoms
                        .get(atom)
                        .cloned()
                        .unwrap_or_else(|| JsString::from_utf8(""));
                    let sh = self.ctx.heap.alloc_string(s, &roots!(self))?;
                    self.ctx
                        .heap
                        .array_push(arr, Value::from_string(sh), &roots!(self))?;
                }
            }
            for sv in syms {
                self.ctx.heap.array_push(arr, sv, &roots!(self))?;
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn call_native_layer2(
        &mut self,
        id: NativeFnId,
        fn_obj: ObjectHandle,
        this_val: Value,
        args: &[Value],
        is_construct: bool,
        stop_depth: usize,
    ) -> Option<Result<Value, VmError>> {
        let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
        let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
        let arg2 = args.get(2).copied().unwrap_or(Value::UNDEFINED);

        if let Some((_, method, _)) =
            id.0.checked_sub(native::TA_METHOD_BASE)
                .and_then(|i| negu_builtins::layer2::TA_METHODS.get(i as usize))
        {
            if !this_val
                .as_object()
                .and_then(|h| self.ctx.heap.get_object(h).ok())
                .is_some_and(|o| matches!(o.kind, ObjectKind::TypedArray(_)))
            {
                return Some(Err(VmError::TypeError));
            }
            return Some(match *method {
                native::ARRAY_KEYS => self.alloc_array_iter(this_val, 1),
                native::ARRAY_VALUES => self.alloc_array_iter(this_val, 0),
                native::ARRAY_ENTRIES => self.alloc_array_iter(this_val, 2),
                _ => self.sequence_method(*method, this_val, args, true, stop_depth),
            });
        }
        if let Some(idx) = negu_builtins::layer2::typed_array_ctor_index(id) {
            return Some(self.typed_array_ctor(idx, arg0, arg1, arg2, stop_depth));
        }

        let res = match id {
            native::OBJECT_GET_OWN_PROP_SYMBOLS => {
                let Some(oh) = arg0.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                self.obj_get_own_prop_symbols(oh)
            }
            native::TYPED_ARRAY_BASE_CTOR => self
                .throw_new_error(
                    JsErrorKind::TypeError,
                    "Abstract class TypedArray not directly constructable",
                    stop_depth,
                )
                .map(|_| Value::UNDEFINED),
            native::TA_TAG => {
                if let Some(ObjectKind::TypedArray(ta)) = this_val
                    .as_object()
                    .and_then(|h| self.ctx.heap.get_object(h).ok())
                    .map(|o| &o.kind)
                {
                    let name = ta.kind.name();
                    self.ctx
                        .heap
                        .alloc_str(name, &roots!(self))
                        .map(Value::from_string)
                        .map_err(VmError::from)
                } else {
                    Ok(Value::UNDEFINED)
                }
            }
            native::TA_FROM | native::TA_OF => self.typed_static(id, this_val, args, stop_depth),
            native::STRING_MATCH_ALL => self.match_all(this_val, arg0, stop_depth),
            native::STRING_MATCH => self.str_match(this_val, arg0, stop_depth),
            native::STRING_SEARCH => self.str_search(this_val, arg0, stop_depth),
            native::STRING_NORMALIZE => self.str_normalize(this_val, arg0, stop_depth),

            // --- Symbol ---
            native::SYMBOL_CTOR => {
                if is_construct {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Symbol no es un constructor",
                        stop_depth,
                    )
                    .map(|_| Value::UNDEFINED)
                } else {
                    let desc = if arg0.is_undefined() {
                        None
                    } else {
                        Some(ops::to_string_lossy(&self.ctx.heap, arg0))
                    };
                    Ok(Value::from_symbol(self.ctx.alloc_symbol(desc)))
                }
            }
            native::SYMBOL_FOR => {
                let key = ops::to_string_lossy(&self.ctx.heap, arg0);
                let sym = if let Some(&existing) = self.ctx.modern_mut()?.symbol_registry.get(&key)
                {
                    existing
                } else {
                    let s = self.ctx.alloc_symbol(Some(key.clone()));
                    self.ctx
                        .modern_mut()?
                        .symbol_registry
                        .insert(key.clone(), s);
                    self.ctx.modern_mut()?.symbol_reverse.insert(s, key);
                    s
                };
                Ok(Value::from_symbol(sym))
            }
            native::SYMBOL_KEY_FOR => {
                let Some(sym) = arg0.as_symbol() else {
                    return Some(
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Symbol.keyFor requiere un Symbol",
                            stop_depth,
                        )
                        .map(|_| Value::UNDEFINED),
                    );
                };
                match self.ctx.modern_mut()?.symbol_reverse.get(&sym).cloned() {
                    Some(k) => self
                        .ctx
                        .heap
                        .alloc_str(&k, &roots!(self))
                        .map(Value::from_string)
                        .map_err(VmError::from),
                    None => Ok(Value::UNDEFINED),
                }
            }
            native::SYMBOL_TO_STRING => {
                let sym = this_val.as_symbol();
                let d = sym.and_then(|s| self.ctx.symbol_desc(s)).unwrap_or("");
                let mut out = String::from("Symbol(");
                out.push_str(d);
                out.push(')');
                self.ctx
                    .heap
                    .alloc_str(&out, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }
            native::SYMBOL_VALUE_OF => Ok(this_val),

            // --- Map ---
            native::MAP_CTOR => self.map_ctor(arg0, is_construct, stop_depth),
            native::MAP_SIZE => Ok(this_val
                .as_object()
                .and_then(|o| self.ctx.heap.get_object(o).ok())
                .map(|o| match &o.kind {
                    ObjectKind::Map(e) => Value::from_f64(e.len() as f64),
                    _ => Value::from_int32(0),
                })
                .unwrap_or(Value::from_int32(0))),
            native::MAP_GET => self.map_get(this_val, arg0),
            native::MAP_SET => self.map_set(this_val, arg0, arg1),
            native::MAP_HAS => self.map_has(this_val, arg0),
            native::MAP_DELETE => self.map_delete(this_val, arg0),
            native::MAP_CLEAR => self.map_clear(this_val),
            native::MAP_FOR_EACH => self.map_for_each(this_val, arg0),
            native::MAP_KEYS => self.alloc_collection_iter(this_val, 0, true),
            native::MAP_VALUES => self.alloc_collection_iter(this_val, 1, true),
            native::MAP_ENTRIES => self.alloc_collection_iter(this_val, 2, true),
            native::MAP_ITER_NEXT => self.collection_iter_next(this_val, true),

            // --- Set ---
            native::SET_CTOR => self.set_ctor(arg0, is_construct, stop_depth),
            native::SET_SIZE => Ok(this_val
                .as_object()
                .and_then(|o| self.ctx.heap.get_object(o).ok())
                .map(|o| match &o.kind {
                    ObjectKind::Set(e) => Value::from_f64(e.len() as f64),
                    _ => Value::from_int32(0),
                })
                .unwrap_or(Value::from_int32(0))),
            native::SET_ADD => self.set_add(this_val, arg0),
            native::SET_HAS => self.set_has(this_val, arg0),
            native::SET_DELETE => self.set_delete(this_val, arg0),
            native::SET_CLEAR => self.set_clear(this_val),
            native::SET_FOR_EACH => self.set_for_each(this_val, arg0),
            native::SET_VALUES => self.alloc_collection_iter(this_val, 0, false),
            native::SET_ENTRIES => self.alloc_collection_iter(this_val, 2, false),
            native::SET_ITER_NEXT => self.collection_iter_next(this_val, false),
            native::STRING_ITER => self.alloc_string_iter(this_val),
            native::STRING_ITER_NEXT => self.string_iter_next(this_val),
            native::SET_UNION => self.set_es2025_op(this_val, arg0, 0, stop_depth),
            native::SET_INTERSECTION => self.set_es2025_op(this_val, arg0, 1, stop_depth),
            native::SET_DIFFERENCE => self.set_es2025_op(this_val, arg0, 2, stop_depth),
            native::SET_SYMMETRIC_DIFFERENCE => self.set_es2025_op(this_val, arg0, 3, stop_depth),
            native::SET_IS_SUBSET_OF => self.set_es2025_op(this_val, arg0, 4, stop_depth),
            native::SET_IS_SUPERSET_OF => self.set_es2025_op(this_val, arg0, 5, stop_depth),
            native::SET_IS_DISJOINT_FROM => self.set_es2025_op(this_val, arg0, 6, stop_depth),

            // --- WeakMap / WeakSet ---
            native::WEAK_MAP_CTOR => (|| {
                let default_proto = self.ctx.intrinsics.modern()?.weak_map_proto;
                let proto =
                    self.get_proto_from_new_target(self.native_new_target, default_proto)?;
                self.ctx
                    .heap
                    .alloc_weak_map(Some(proto), &roots!(self))
                    .map(Value::from_object)
                    .map_err(VmError::from)
            })(),
            native::WEAK_MAP_GET => self.wm_get(this_val, arg0),
            native::WEAK_MAP_SET => self.wm_set(this_val, arg0, arg1, stop_depth),
            native::WEAK_MAP_HAS => self.wm_has(this_val, arg0),
            native::WEAK_MAP_DELETE => self.wm_delete(this_val, arg0),
            native::WEAK_SET_CTOR => (|| {
                let default_proto = self.ctx.intrinsics.modern()?.weak_set_proto;
                let proto =
                    self.get_proto_from_new_target(self.native_new_target, default_proto)?;
                self.ctx
                    .heap
                    .alloc_weak_set(Some(proto), &roots!(self))
                    .map(Value::from_object)
                    .map_err(VmError::from)
            })(),
            native::WEAK_SET_ADD => self.ws_add(this_val, arg0, stop_depth),
            native::WEAK_SET_HAS => self.ws_has(this_val, arg0),
            native::WEAK_SET_DELETE => self.ws_delete(this_val, arg0),

            // --- BigInt ---
            native::BIGINT_CTOR => self.bigint_ctor(arg0, is_construct, stop_depth),
            native::BIGINT_AS_INT_N => self.bigint_as_n(arg0, arg1, true, stop_depth),
            native::BIGINT_AS_UINT_N => self.bigint_as_n(arg0, arg1, false, stop_depth),
            native::BIGINT_TO_STRING => self.bigint_to_string(this_val, arg0),
            native::BIGINT_VALUE_OF => Ok(this_val),

            // --- ArrayBuffer / DataView / TypedArray ---
            native::ARRAY_BUFFER_CTOR => self.ab_ctor(arg0, stop_depth),
            native::ARRAY_BUFFER_IS_VIEW => Ok(Value::from_bool(
                arg0.as_object()
                    .and_then(|o| self.ctx.heap.get_object(o).ok())
                    .is_some_and(|o| {
                        matches!(o.kind, ObjectKind::TypedArray(_) | ObjectKind::DataView(_))
                    }),
            )),
            native::ARRAY_BUFFER_BYTE_LEN => Ok(this_val
                .as_object()
                .and_then(|o| self.ctx.heap.get_object(o).ok())
                .map(|o| match &o.kind {
                    ObjectKind::ArrayBuffer(b) => Value::from_f64(b.len() as f64),
                    _ => Value::from_int32(0),
                })
                .unwrap_or(Value::from_int32(0))),
            native::ARRAY_BUFFER_SLICE => self.ab_slice(this_val, arg0, arg1),
            native::DATA_VIEW_CTOR => self.dv_ctor(arg0, arg1, arg2, stop_depth),
            native::VIEW_BYTE_LENGTH => self.view_prop(this_val, 0),
            native::VIEW_BYTE_OFFSET => self.view_prop(this_val, 1),
            native::VIEW_BUFFER => self.view_prop(this_val, 2),
            native::DV_GET_I8 => {
                self.dv_get(this_val, arg0, TypedArrayKind::Int8, true, stop_depth)
            }
            native::DV_SET_I8 => {
                self.dv_set(this_val, arg0, arg1, TypedArrayKind::Int8, true, stop_depth)
            }
            native::DV_GET_U8 => {
                self.dv_get(this_val, arg0, TypedArrayKind::Uint8, true, stop_depth)
            }
            native::DV_SET_U8 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::Uint8,
                true,
                stop_depth,
            ),
            native::DV_GET_I16 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::Int16,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_I16 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::Int16,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::DV_GET_U16 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::Uint16,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_U16 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::Uint16,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::DV_GET_I32 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::Int32,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_I32 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::Int32,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::DV_GET_U32 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::Uint32,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_U32 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::Uint32,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::DV_GET_F32 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::Float32,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_F32 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::Float32,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::DV_GET_F64 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::Float64,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_F64 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::Float64,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::DV_GET_BIGI64 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::BigInt64,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_BIGI64 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::BigInt64,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::DV_GET_BIGU64 => self.dv_get(
                this_val,
                arg0,
                TypedArrayKind::BigUint64,
                arg1_bool(arg1),
                stop_depth,
            ),
            native::DV_SET_BIGU64 => self.dv_set(
                this_val,
                arg0,
                arg1,
                TypedArrayKind::BigUint64,
                arg1_bool(arg2),
                stop_depth,
            ),
            native::TA_LENGTH => self.view_prop(this_val, 3),
            native::TA_SUBARRAY => self.ta_subarray(this_val, arg0, arg1, stop_depth),
            native::TA_SLICE => self.ta_slice(this_val, arg0, arg1, stop_depth),
            native::TA_SET => self.ta_set(this_val, arg0, arg1, stop_depth),
            native::TA_FILL => self.ta_fill(this_val, args, stop_depth),
            native::TA_AT => self.ta_at(this_val, arg0),

            // --- Proxy / Reflect ---
            native::PROXY_CTOR => self.proxy_ctor(arg0, arg1, stop_depth),
            native::PROXY_REVOCABLE => self.proxy_revocable(arg0, arg1, stop_depth),
            native::REFLECT_GET => {
                let Some(oh) = arg0.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let atom = self.key_to_atom(arg1);
                let recv = if arg2.is_undefined() { arg0 } else { arg2 };
                if self.is_proxy(oh) {
                    self.proxy_get(oh, atom, recv, stop_depth)
                } else {
                    self.read_prop_value(Value::from_object(oh), atom, stop_depth)
                }
            }
            native::REFLECT_SET => {
                let Some(oh) = arg0.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let atom = self.key_to_atom(arg1);
                if self.is_proxy(oh) {
                    let recv = args.get(3).copied().unwrap_or(arg0);
                    self.proxy_set(oh, atom, arg2, recv, stop_depth)
                        .map(Value::from_bool)
                } else if atom == negu_runtime::atom::well_known::LENGTH
                    && matches!(
                        self.ctx.heap.get_object(oh).map(|o| &o.kind),
                        Ok(ObjectKind::Array(_))
                    )
                {
                    let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                    let ok = self.set_array_length(oh, arg2, false, stop_depth);
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        Ok(Value::UNDEFINED)
                    } else {
                        ok.map(Value::from_bool)
                    }
                } else {
                    self.ctx
                        .heap
                        .set_property_attrs_checked(
                            oh,
                            atom,
                            arg2,
                            PropertyAttrs::DATA_DEFAULT,
                            &roots!(self),
                        )
                        .map(Value::from_bool)
                        .map_err(VmError::from)
                }
            }
            native::REFLECT_HAS => {
                let Some(oh) = arg0.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let atom = self.key_to_atom(arg1);
                if self.is_proxy(oh) {
                    self.proxy_has(oh, atom, stop_depth).map(Value::from_bool)
                } else {
                    self.ctx
                        .heap
                        .has_property(oh, atom)
                        .map(Value::from_bool)
                        .map_err(VmError::from)
                }
            }
            native::REFLECT_DELETE => {
                let Some(oh) = arg0.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                let atom = self.key_to_atom(arg1);
                if self.is_proxy(oh) {
                    self.proxy_delete(oh, atom, stop_depth)
                        .map(Value::from_bool)
                } else {
                    self.ctx
                        .heap
                        .delete_property(oh, atom)
                        .map(Value::from_bool)
                        .map_err(VmError::from)
                }
            }
            native::REFLECT_OWN_KEYS => self.reflect_own_keys(arg0, stop_depth),
            native::REFLECT_GET_OWN_PROP_DESC => self.reflect_get_own_prop_desc(arg0, arg1),
            native::REFLECT_DEFINE_PROPERTY => self.reflect_define_property(arg0, arg1, arg2),
            native::REFLECT_GET_PROTO => {
                let Some(oh) = arg0.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                if self.is_proxy(oh) {
                    self.proxy_get_proto(oh, stop_depth)
                } else {
                    self.ctx
                        .heap
                        .get_prototype(oh)
                        .map(|p| p.map(Value::from_object).unwrap_or(Value::NULL))
                        .map_err(VmError::from)
                }
            }
            native::REFLECT_SET_PROTO => {
                let Some(oh) = arg0.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                if self.is_proxy(oh) {
                    self.proxy_set_proto(oh, arg1.as_object(), stop_depth)
                        .map(Value::from_bool)
                } else {
                    self.ctx
                        .heap
                        .set_prototype(oh, arg1.as_object())
                        .map(|()| Value::TRUE)
                        .map_err(VmError::from)
                }
            }
            native::REFLECT_IS_EXTENSIBLE => Ok(Value::from_bool(
                arg0.as_object()
                    .and_then(|o| self.ctx.heap.is_extensible(o).ok())
                    .unwrap_or(false),
            )),
            native::REFLECT_PREVENT_EXT => {
                if let Some(o) = arg0.as_object() {
                    let _ = self.ctx.heap.prevent_extensions(o);
                    Ok(Value::TRUE)
                } else {
                    Ok(Value::FALSE)
                }
            }
            native::REFLECT_APPLY => (|| {
                let mut call_args = Vec::new();
                if let Some(arr) = arg2.as_object()
                    && let Ok(len) = self.ctx.heap.array_len(arr)
                {
                    for i in 0..len {
                        call_args.push(self.ctx.heap.array_get(arr, i)?);
                    }
                }
                self.invoke_callback(arg0, arg1, &call_args)
            })(),
            native::REFLECT_CONSTRUCT => (|| {
                let nt = if args.len() >= 3 { arg2 } else { arg0 };
                if !arg0.is_object() || !nt.is_object() {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Reflect.construct target and newTarget must be constructors",
                        stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                }
                let mut call_args = Vec::new();
                if let Some(arr) = arg1.as_object()
                    && let Ok(len) = self.ctx.heap.array_len(arr)
                {
                    for i in 0..len {
                        call_args.push(self.ctx.heap.array_get(arr, i)?);
                    }
                }
                let depth = self.frames.len();
                self.push_call_with_new_target(
                    arg0,
                    Value::UNDEFINED,
                    &call_args,
                    true,
                    nt,
                    depth,
                )?;
                if self.frames.len() > depth {
                    self.run_until_depth(depth)
                } else {
                    Ok(self.acc)
                }
            })(),

            // --- RegExp ---
            native::REGEXP_CTOR => {
                let pat = if arg0.is_undefined() {
                    Vec::new()
                } else {
                    ops::to_string_lossy(&self.ctx.heap, arg0)
                        .encode_utf16()
                        .collect()
                };
                let flags = if arg1.is_undefined() {
                    String::new()
                } else {
                    ops::to_string_lossy(&self.ctx.heap, arg1)
                };
                self.new_regexp_val(&pat, &flags, stop_depth)
            }
            native::REGEXP_SOURCE => self.regexp_prop(this_val, true),
            native::REGEXP_FLAGS => self.regexp_prop(this_val, false),
            native::REGEXP_GLOBAL => self.regexp_flag_getter(this_val, 'g'),
            native::REGEXP_IGNORE_CASE => self.regexp_flag_getter(this_val, 'i'),
            native::REGEXP_MULTILINE => self.regexp_flag_getter(this_val, 'm'),
            native::REGEXP_DOT_ALL => self.regexp_flag_getter(this_val, 's'),
            native::REGEXP_UNICODE => self.regexp_flag_getter(this_val, 'u'),
            native::REGEXP_UNICODE_SETS => self.regexp_flag_getter(this_val, 'v'),
            native::REGEXP_STICKY => self.regexp_flag_getter(this_val, 'y'),
            native::REGEXP_HAS_INDICES => self.regexp_flag_getter(this_val, 'd'),
            native::REGEXP_SYM_MATCH => self.regexp_sym_match(this_val, arg0, stop_depth),
            native::REGEXP_SYM_REPLACE => self.regexp_sym_replace(this_val, arg0, arg1, stop_depth),
            native::REGEXP_SYM_SEARCH => self.regexp_sym_search(this_val, arg0, stop_depth),
            native::REGEXP_SYM_SPLIT => self.regexp_sym_split(this_val, arg0, arg1, stop_depth),
            native::REGEXP_SYM_MATCH_ALL => self.regexp_sym_match_all(this_val, arg0, stop_depth),
            native::REGEXP_TEST => self.regexp_test(this_val, arg0, stop_depth),
            native::REGEXP_EXEC => self.regexp_exec(this_val, arg0, stop_depth),
            native::REGEXP_TO_STRING => {
                let s = ops::to_string_lossy(&self.ctx.heap, this_val);
                self.ctx
                    .heap
                    .alloc_str(&s, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }

            // --- eval / Function (`ADR-0028`) ---
            native::GLOBAL_EVAL => {
                if !arg0.is_string() {
                    Ok(arg0)
                } else {
                    let src = ops::to_string_lossy(&self.ctx.heap, arg0);
                    self.eval_source(&src, stop_depth)
                }
            }
            native::FUNCTION_CTOR => self.function_ctor(args, stop_depth),

            // --- WeakRef / FinalizationRegistry (`ADR-0028`) ---
            native::WEAK_REF_CTOR => {
                let Some(target) = arg0.as_object() else {
                    return Some(
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "WeakRef requiere un objeto",
                            stop_depth,
                        )
                        .map(|_| Value::UNDEFINED),
                    );
                };
                (|| {
                    let default_proto = self.ctx.intrinsics.modern()?.weak_ref_proto;
                    let proto =
                        self.get_proto_from_new_target(self.native_new_target, default_proto)?;
                    self.ctx
                        .heap
                        .alloc_weak_ref(Some(proto), target, &roots!(self))
                        .map(Value::from_object)
                        .map_err(VmError::from)
                })()
            }
            native::WEAK_REF_DEREF => {
                let Some(oh) = this_val.as_object() else {
                    return Some(Err(VmError::TypeError));
                };
                match self.ctx.heap.get_object(oh).map(|o| &o.kind) {
                    Ok(ObjectKind::WeakRef(t)) => {
                        Ok(t.map(Value::from_object).unwrap_or(Value::UNDEFINED))
                    }
                    _ => Err(VmError::TypeError),
                }
            }
            native::FINAL_REG_CTOR => {
                let is_callable = arg0
                    .as_object()
                    .and_then(|o| self.ctx.heap.get_object(o).ok())
                    .is_some_and(|o| {
                        matches!(
                            o.kind,
                            ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
                        )
                    });
                if !is_callable {
                    return Some(
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "FinalizationRegistry requiere una función callback",
                            stop_depth,
                        )
                        .map(|_| Value::UNDEFINED),
                    );
                }
                self.ctx
                    .heap
                    .alloc_finalization_registry(
                        Some(
                            self.ctx
                                .intrinsics
                                .modern()
                                .ok()?
                                .finalization_registry_proto,
                        ),
                        arg0,
                        &roots!(self),
                    )
                    .map(Value::from_object)
                    .map_err(VmError::from)
            }
            native::FINAL_REG_REGISTER => {
                self.final_reg_register(this_val, arg0, arg1, arg2, stop_depth)
            }
            native::FINAL_REG_UNREGISTER => self.final_reg_unregister(this_val, arg0, stop_depth),

            // --- SharedArrayBuffer / Atomics (`ADR-0028`) ---
            native::SHARED_ARRAY_BUFFER_CTOR => self.sab_ctor(arg0, stop_depth),
            native::SHARED_ARRAY_BUFFER_BYTE_LEN => Ok(this_val
                .as_object()
                .and_then(|o| self.ctx.heap.get_object(o).ok())
                .map(|o| match &o.kind {
                    ObjectKind::SharedArrayBuffer(b) => Value::from_f64(b.len() as f64),
                    _ => Value::from_int32(0),
                })
                .unwrap_or(Value::from_int32(0))),
            native::SHARED_ARRAY_BUFFER_SLICE => self.sab_slice(this_val, arg0, arg1),
            native::ATOMICS_LOAD => self.atomics_load(arg0, arg1, stop_depth),
            native::ATOMICS_STORE => self.atomics_store(arg0, arg1, arg2, stop_depth),
            native::ATOMICS_ADD
            | native::ATOMICS_SUB
            | native::ATOMICS_AND
            | native::ATOMICS_OR
            | native::ATOMICS_XOR
            | native::ATOMICS_EXCHANGE => self.atomics_rmw(id, arg0, arg1, arg2, stop_depth),
            native::ATOMICS_COMPARE_EXCHANGE => {
                let rep = args.get(3).copied().unwrap_or(Value::UNDEFINED);
                self.atomics_cmpxchg(arg0, arg1, arg2, rep, stop_depth)
            }
            native::ATOMICS_IS_LOCK_FREE => {
                let n = ops::to_number(&self.ctx.heap, arg0);
                Ok(Value::from_bool(
                    matches!(n as i64, 1 | 2 | 4) && n == (n as i64 as f64),
                ))
            }
            native::ATOMICS_WAIT => self.atomics_wait(arg0, arg1, arg2, stop_depth),
            native::ATOMICS_NOTIFY => Ok(Value::from_int32(0)),

            // --- Date (`ADR-0046`) ---
            native::DATE_CTOR => self.date_ctor(args, is_construct),
            native::DATE_NOW => Ok(Value::from_f64(negu_builtins::date::time_clip(
                self.ctx.now_ms(),
            ))),
            native::DATE_PARSE => {
                let s = ops::to_string_lossy(&self.ctx.heap, arg0);
                Ok(Value::from_f64(negu_builtins::date::parse_date_str(&s)))
            }
            native::DATE_UTC => Ok(Value::from_f64(self.date_from_fields(args))),
            native::DATE_GET_TIME | native::DATE_VALUE_OF => self.date_get_ms(this_val, stop_depth),
            native::DATE_SET_TIME => self.date_set_ms_raw(this_val, arg0, stop_depth),
            native::DATE_GET_FULL_YEAR => self.date_part(this_val, 0, stop_depth),
            native::DATE_GET_MONTH => self.date_part(this_val, 1, stop_depth),
            native::DATE_GET_DATE => self.date_part(this_val, 2, stop_depth),
            native::DATE_GET_DAY => self.date_part(this_val, 3, stop_depth),
            native::DATE_GET_HOURS => self.date_part(this_val, 4, stop_depth),
            native::DATE_GET_MINUTES => self.date_part(this_val, 5, stop_depth),
            native::DATE_GET_SECONDS => self.date_part(this_val, 6, stop_depth),
            native::DATE_GET_MILLISECONDS => self.date_part(this_val, 7, stop_depth),
            native::DATE_GET_TZ_OFFSET => match self.date_get_ms(this_val, stop_depth) {
                Ok(v) => Ok(if v.as_number().is_some_and(f64::is_finite) {
                    Value::from_int32(0)
                } else {
                    Value::NAN
                }),
                Err(e) => Err(e),
            },
            native::DATE_SET_FULL_YEAR => self.date_set_parts(this_val, args, 0, stop_depth),
            native::DATE_SET_MONTH => self.date_set_parts(this_val, args, 1, stop_depth),
            native::DATE_SET_DATE => self.date_set_parts(this_val, args, 2, stop_depth),
            native::DATE_SET_HOURS => self.date_set_parts(this_val, args, 3, stop_depth),
            native::DATE_SET_MINUTES => self.date_set_parts(this_val, args, 4, stop_depth),
            native::DATE_SET_SECONDS => self.date_set_parts(this_val, args, 5, stop_depth),
            native::DATE_SET_MILLISECONDS => self.date_set_parts(this_val, args, 6, stop_depth),
            native::DATE_TO_ISO_STRING => {
                let ms_v = match self.date_get_ms(this_val, stop_depth) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                let ms = ms_v.as_number().unwrap_or(f64::NAN);
                match negu_builtins::date::to_iso_string(ms) {
                    Some(s) => Ok(Value::from_string(
                        match self.ctx.heap.alloc_str(&s, &roots!(self)) {
                            Ok(h) => h,
                            Err(e) => return Some(Err(e.into())),
                        },
                    )),
                    None => {
                        let _ = self.throw_new_error(
                            JsErrorKind::RangeError,
                            "Invalid time value",
                            stop_depth,
                        );
                        Ok(Value::UNDEFINED)
                    }
                }
            }
            native::DATE_TO_UTC_STRING => {
                let ms = match self.date_get_ms(this_val, stop_depth) {
                    Ok(v) => v.as_number().unwrap_or(f64::NAN),
                    Err(e) => return Some(Err(e)),
                };
                let s = negu_builtins::date::to_utc_string(ms);
                self.ctx
                    .heap
                    .alloc_str(&s, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }
            native::DATE_TO_STRING => {
                let ms = match self.date_get_ms(this_val, stop_depth) {
                    Ok(v) => v.as_number().unwrap_or(f64::NAN),
                    Err(e) => return Some(Err(e)),
                };
                let s = negu_builtins::date::to_string(ms);
                self.ctx
                    .heap
                    .alloc_str(&s, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }
            native::DATE_TO_DATE_STRING | native::DATE_TO_LOCALE_DATE_STRING => {
                let ms = match self.date_get_ms(this_val, stop_depth) {
                    Ok(v) => v.as_number().unwrap_or(f64::NAN),
                    Err(e) => return Some(Err(e)),
                };
                let s = if id == native::DATE_TO_LOCALE_DATE_STRING
                    && let Some(p) = negu_builtins::date::decompose(ms)
                {
                    alloc::format!("{}/{}/{}", p.month + 1, p.date, p.year)
                } else {
                    negu_builtins::date::to_date_string(ms)
                };
                self.ctx
                    .heap
                    .alloc_str(&s, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }
            native::DATE_TO_TIME_STRING => {
                let ms = match self.date_get_ms(this_val, stop_depth) {
                    Ok(v) => v.as_number().unwrap_or(f64::NAN),
                    Err(e) => return Some(Err(e)),
                };
                let s = negu_builtins::date::to_time_string(ms);
                self.ctx
                    .heap
                    .alloc_str(&s, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }
            native::DATE_TO_JSON => {
                let ms = match self.date_read_ms_opt(this_val) {
                    Some(v) => v,
                    None => {
                        let n = ops::to_number(&self.ctx.heap, this_val);
                        if !n.is_finite() {
                            return Some(Ok(Value::NULL));
                        }
                        n
                    }
                };
                if !ms.is_finite() {
                    return Some(Ok(Value::NULL));
                }
                match negu_builtins::date::to_iso_string(ms) {
                    Some(s) => self
                        .ctx
                        .heap
                        .alloc_str(&s, &roots!(self))
                        .map(Value::from_string)
                        .map_err(VmError::from),
                    None => Ok(Value::NULL),
                }
            }
            native::DATE_TO_PRIMITIVE => {
                if !this_val.is_object() {
                    let _ = self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Date.prototype[Symbol.toPrimitive] called on non-object",
                        stop_depth,
                    );
                    return Some(Ok(Value::UNDEFINED));
                }
                let hint = ops::to_string_lossy(&self.ctx.heap, arg0);
                match hint.as_str() {
                    "number" => self.date_get_ms(this_val, stop_depth),
                    "string" | "default" => {
                        let ms = match self.date_get_ms(this_val, stop_depth) {
                            Ok(v) => v.as_number().unwrap_or(f64::NAN),
                            Err(e) => return Some(Err(e)),
                        };
                        let s = negu_builtins::date::to_string(ms);
                        self.ctx
                            .heap
                            .alloc_str(&s, &roots!(self))
                            .map(Value::from_string)
                            .map_err(VmError::from)
                    }
                    _ => {
                        let _ = self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Invalid hint",
                            stop_depth,
                        );
                        Ok(Value::UNDEFINED)
                    }
                }
            }
            native::ARRAY_VALUES => self.alloc_array_iter(this_val, 0),
            native::ARRAY_KEYS => self.alloc_array_iter(this_val, 1),
            native::ARRAY_ENTRIES => self.alloc_array_iter(this_val, 2),
            native::ITER_MAP => self.map_iterator(this_val, arg0),
            native::ARRAY_ITER_NEXT => self.array_iter_next(this_val, stop_depth),
            native::ARRAY_FLAT_MAP => self.arr_flat_map(this_val, arg0, stop_depth),
            native::PROXY_REVOKE => {
                let cell_opt = match &self.ctx.heap.get_object(fn_obj) {
                    Ok(o) => match &o.kind {
                        ObjectKind::Function(fd) => fd.upvalues.first().copied(),
                        _ => None,
                    },
                    Err(e) => return Some(Err(VmError::from(*e))),
                };
                if let Some(cell_v) = cell_opt
                    && let Some(cell_h) = cell_v.as_object()
                    && let Ok(proxy_v) = self.ctx.heap.get_upvalue(cell_h)
                {
                    if let Some(proxy_h) = proxy_v.as_object()
                        && let Ok(obj) = self.ctx.heap.get_object_mut(proxy_h)
                        && let ObjectKind::Proxy { revoked, .. } = &mut obj.kind
                    {
                        *revoked = true;
                    }
                    let _ = self.ctx.heap.set_upvalue(cell_h, Value::UNDEFINED);
                }
                Ok(Value::UNDEFINED)
            }
            _ => return None,
        };
        Some(res)
    }

    fn obj_get_own_prop_symbols(&mut self, oh: ObjectHandle) -> Result<Value, VmError> {
        let names = self.ctx.heap.own_property_names(oh, &self.ctx.atoms)?;
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            for atom in names {
                if self.ctx.atoms.is_private_atom(atom) {
                    continue;
                }
                if let Some(sym) = self.ctx.atoms.symbol_of(atom) {
                    self.ctx
                        .heap
                        .array_push(arr, Value::from_symbol(sym), &roots!(self))?;
                }
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn collect_iterable_for_ctor(
        &mut self,
        iter: Value,
        stop_depth: usize,
    ) -> Result<Vec<Value>, VmError> {
        if iter.is_null() || iter.is_undefined() {
            return Ok(Vec::new());
        }
        let state = self.for_of_init(iter)?;
        let id = self.iter_stack.len();
        self.iter_stack.push(state);
        let mut out = Vec::new();
        let res = (|| -> Result<(), VmError> {
            loop {
                let step = match self.iter_stack.get(id).cloned() {
                    Some(IterState::Custom {
                        iter_obj,
                        next_fn,
                        done,
                    }) => {
                        if done {
                            None
                        } else {
                            self.step_custom_iter(Some(id), iter_obj, next_fn)?
                        }
                    }
                    Some(IterState::Array { obj, idx }) => {
                        let len = self.ctx.heap.array_len(obj)?;
                        if idx < len {
                            let v = self.ctx.heap.array_get(obj, idx)?;
                            if let Some(IterState::Array { idx: i, .. }) =
                                self.iter_stack.get_mut(id)
                            {
                                *i = idx + 1;
                            }
                            Some(v)
                        } else {
                            None
                        }
                    }
                    Some(IterState::Values { items, idx }) => {
                        if idx < items.len() {
                            let v = items[idx];
                            if let Some(IterState::Values { idx: i, .. }) =
                                self.iter_stack.get_mut(id)
                            {
                                *i = idx + 1;
                            }
                            Some(v)
                        } else {
                            None
                        }
                    }
                    Some(IterState::String { str_h, idx }) => {
                        let units = self.ctx.heap.flatten_string(str_h)?.to_utf16_vec();
                        if let Some((chunk, next_idx)) =
                            negu_builtins::string::next_utf16_codepoint(&units, idx)
                        {
                            let h = self
                                .ctx
                                .heap
                                .alloc_string(JsString::from_utf16(chunk), &roots!(self))?;
                            if let Some(IterState::String { idx: i, .. }) =
                                self.iter_stack.get_mut(id)
                            {
                                *i = next_idx;
                            }
                            Some(Value::from_string(h))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                match step {
                    Some(v) => {
                        self.ctx.roots.push(v);
                        out.push(v);
                    }
                    None => break,
                }
            }
            let _ = stop_depth;
            Ok(())
        })();
        if res.is_err() {
            let _ = self.close_iter(id, true);
        }
        if self.iter_stack.len() > id {
            self.iter_stack.truncate(id);
        }
        res.map(|()| out)
    }

    fn map_ctor(
        &mut self,
        iter: Value,
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if !is_construct {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Constructor Map requires 'new'",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.modern()?.map_proto,
            )?;
            let m = self.ctx.heap.alloc_map(Some(proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(m));
            let entries = self.collect_iterable_for_ctor(iter, stop_depth)?;
            let a0 = self.ctx.atoms.intern_str("0");
            let a1 = self.ctx.atoms.intern_str("1");
            for entry in entries {
                if !entry.is_object() {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Iterator value is not an entry object",
                        stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                }
                let k = self.read_prop_value(entry, a0, stop_depth)?;
                let v = self.read_prop_value(entry, a1, stop_depth)?;
                let _ = self.map_set(Value::from_object(m), k, v)?;
            }
            Ok(Value::from_object(m))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn map_get(&self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let entries = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Map(e) => e.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for (k, v) in entries {
            if ops::same_value_zero(&self.ctx.heap, k, key)? {
                return Ok(v);
            }
        }
        Ok(Value::UNDEFINED)
    }

    fn map_set(&mut self, this_val: Value, key: Value, val: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let norm_key = if key.as_number() == Some(0.0) {
            Value::from_int32(0)
        } else {
            key
        };
        let entries_len = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Map(e) => e.len(),
            _ => return Err(VmError::TypeError),
        };
        for i in 0..entries_len {
            let k = match &self.ctx.heap.get_object(oh)?.kind {
                ObjectKind::Map(e) => e[i].0,
                _ => return Err(VmError::TypeError),
            };
            if ops::same_value_zero(&self.ctx.heap, k, norm_key)? {
                if let ObjectKind::Map(e) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
                    e[i].1 = val;
                }
                return Ok(this_val);
            }
        }
        self.ctx
            .heap
            .charge_dynamic_bytes(core::mem::size_of::<Value>() * 2, &roots!(self))?;
        if let ObjectKind::Map(e) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
            e.push((norm_key, val));
        }
        Ok(this_val)
    }

    fn map_has(&self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let entries = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Map(e) => e.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for (k, _) in entries {
            if ops::same_value_zero(&self.ctx.heap, k, key)? {
                return Ok(Value::TRUE);
            }
        }
        Ok(Value::FALSE)
    }

    fn map_delete(&mut self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let entries = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Map(e) => e.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for (i, (k, _)) in entries.into_iter().enumerate() {
            if ops::same_value_zero(&self.ctx.heap, k, key)? {
                if let ObjectKind::Map(e) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
                    e.remove(i);
                }
                return Ok(Value::TRUE);
            }
        }
        Ok(Value::FALSE)
    }

    fn map_clear(&mut self, this_val: Value) -> Result<Value, VmError> {
        if let Some(oh) = this_val.as_object()
            && let ObjectKind::Map(e) = &mut self.ctx.heap.get_object_mut(oh)?.kind
        {
            e.clear();
        }
        Ok(Value::UNDEFINED)
    }

    fn map_for_each(&mut self, this_val: Value, cb: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let entries = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Map(e) => e.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for (k, v) in entries {
            self.invoke_callback(cb, Value::UNDEFINED, &[v, k, this_val])?;
        }
        Ok(Value::UNDEFINED)
    }

    fn alloc_collection_iter(
        &mut self,
        this_val: Value,
        mode: i32,
        is_map: bool,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let ok = if is_map {
            matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Map(_))
        } else {
            matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Set(_))
        };
        if !ok {
            return Err(VmError::TypeError);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        let res = (|| -> Result<Value, VmError> {
            let iter = self.ctx.heap.alloc_ordinary(
                Some(self.ctx.intrinsics.modern()?.iterator_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(iter));
            let a_col = self.ctx.atoms.intern_str("\0col");
            let a_idx = self.ctx.atoms.intern_str("\0idx");
            let a_kind = self.ctx.atoms.intern_str("\0kind");
            let a_next = self.ctx.atoms.intern_str("next");
            let a_iter = self
                .ctx
                .atoms
                .intern_symbol(negu_builtins::layer2::sym::ITERATOR);
            self.ctx.heap.set_property_attrs(
                iter,
                a_col,
                this_val,
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_idx,
                Value::from_int32(0),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_kind,
                Value::from_int32(mode),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            let next_id = if is_map {
                native::MAP_ITER_NEXT
            } else {
                native::SET_ITER_NEXT
            };
            let next_fn = self.ctx.heap.alloc_function(
                Some(self.ctx.intrinsics.function_proto),
                a_next,
                0,
                negu_gc::FunctionTarget::Native(next_id),
                Vec::new(),
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_next,
                Value::from_object(next_fn),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            let self_fn = self.ctx.heap.alloc_function(
                Some(self.ctx.intrinsics.function_proto),
                a_iter,
                0,
                negu_gc::FunctionTarget::Native(native::GEN_SELF_ITER),
                Vec::new(),
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_iter,
                Value::from_object(self_fn),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            Ok(Value::from_object(iter))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn collection_iter_next(&mut self, this_val: Value, is_map: bool) -> Result<Value, VmError> {
        let Some(ih) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let a_col = self.ctx.atoms.intern_str("\0col");
        let a_idx = self.ctx.atoms.intern_str("\0idx");
        let a_kind = self.ctx.atoms.intern_str("\0kind");
        let col_v = self.ctx.heap.get_property(ih, a_col)?;
        let idx = ops::to_number(&self.ctx.heap, self.ctx.heap.get_property(ih, a_idx)?) as usize;
        let mode = ops::to_number(&self.ctx.heap, self.ctx.heap.get_property(ih, a_kind)?) as i32;
        let make_res = |s: &mut Self, value: Value, done: bool| -> Result<Value, VmError> {
            let scope = s.ctx.roots.open_scope();
            s.ctx.roots.push(value);
            let r = (|| -> Result<Value, VmError> {
                let obj = s
                    .ctx
                    .heap
                    .alloc_ordinary(Some(s.ctx.intrinsics.object_proto), &roots!(s))?;
                s.ctx.roots.push(Value::from_object(obj));
                let a_val = s.ctx.atoms.intern_str("value");
                let a_done = s.ctx.atoms.intern_str("done");
                s.ctx.heap.set_property(obj, a_val, value, &roots!(s))?;
                s.ctx
                    .heap
                    .set_property(obj, a_done, Value::from_bool(done), &roots!(s))?;
                Ok(Value::from_object(obj))
            })();
            s.ctx.roots.close_scope(scope);
            r
        };
        let Some(coh) = col_v.as_object() else {
            return make_res(self, Value::UNDEFINED, true);
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(ih));
        let out = (|| -> Result<Value, VmError> {
            let item = if is_map {
                let entry = match &self.ctx.heap.get_object(coh)?.kind {
                    ObjectKind::Map(e) => e.get(idx).copied(),
                    _ => return Err(VmError::TypeError),
                };
                let Some((k, v)) = entry else {
                    self.ctx
                        .heap
                        .set_property(ih, a_col, Value::UNDEFINED, &roots!(self))?;
                    return make_res(self, Value::UNDEFINED, true);
                };
                self.ctx.roots.push(k);
                self.ctx.roots.push(v);
                match mode {
                    0 => k,
                    1 => v,
                    _ => {
                        let pair = self
                            .ctx
                            .heap
                            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
                        self.ctx.roots.push(Value::from_object(pair));
                        self.ctx.heap.array_push(pair, k, &roots!(self))?;
                        self.ctx.heap.array_push(pair, v, &roots!(self))?;
                        Value::from_object(pair)
                    }
                }
            } else {
                let val_opt = match &self.ctx.heap.get_object(coh)?.kind {
                    ObjectKind::Set(e) => e.get(idx).copied(),
                    _ => return Err(VmError::TypeError),
                };
                let Some(v) = val_opt else {
                    self.ctx
                        .heap
                        .set_property(ih, a_col, Value::UNDEFINED, &roots!(self))?;
                    return make_res(self, Value::UNDEFINED, true);
                };
                self.ctx.roots.push(v);
                if mode == 2 {
                    let pair = self
                        .ctx
                        .heap
                        .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
                    self.ctx.roots.push(Value::from_object(pair));
                    self.ctx.heap.array_push(pair, v, &roots!(self))?;
                    self.ctx.heap.array_push(pair, v, &roots!(self))?;
                    Value::from_object(pair)
                } else {
                    v
                }
            };
            self.ctx.heap.set_property(
                ih,
                a_idx,
                Value::from_f64((idx + 1) as f64),
                &roots!(self),
            )?;
            make_res(self, item, false)
        })();
        self.ctx.roots.close_scope(scope);
        out
    }

    fn alloc_string_iter(&mut self, this_val: Value) -> Result<Value, VmError> {
        if this_val.is_null() || this_val.is_undefined() {
            return Err(VmError::TypeError);
        }
        let sh = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let s_val = Value::from_string(sh);
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(s_val);
        let res = (|| -> Result<Value, VmError> {
            let iter = self.ctx.heap.alloc_ordinary(
                Some(self.ctx.intrinsics.modern()?.iterator_proto),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(iter));
            let a_str = self.ctx.atoms.intern_str("\0str");
            let a_idx = self.ctx.atoms.intern_str("\0idx");
            let a_next = self.ctx.atoms.intern_str("next");
            let a_iter = self
                .ctx
                .atoms
                .intern_symbol(negu_builtins::layer2::sym::ITERATOR);
            self.ctx.heap.set_property_attrs(
                iter,
                a_str,
                s_val,
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_idx,
                Value::from_int32(0),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            let next_fn = self.ctx.heap.alloc_function(
                Some(self.ctx.intrinsics.function_proto),
                a_next,
                0,
                negu_gc::FunctionTarget::Native(native::STRING_ITER_NEXT),
                Vec::new(),
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_next,
                Value::from_object(next_fn),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            let self_fn = self.ctx.heap.alloc_function(
                Some(self.ctx.intrinsics.function_proto),
                a_iter,
                0,
                negu_gc::FunctionTarget::Native(native::GEN_SELF_ITER),
                Vec::new(),
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_iter,
                Value::from_object(self_fn),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            Ok(Value::from_object(iter))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn str_normalize(
        &mut self,
        this_val: Value,
        form_val: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let res = (|| -> Result<Value, VmError> {
            let sh = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(sh));
            let form = if form_val.is_undefined() {
                negu_builtins::unicode_norm::NormForm::Nfc
            } else {
                let s = self.string_argument(form_val, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(Value::UNDEFINED);
                }
                match s.as_str() {
                    "NFC" => negu_builtins::unicode_norm::NormForm::Nfc,
                    "NFD" => negu_builtins::unicode_norm::NormForm::Nfd,
                    "NFKC" => negu_builtins::unicode_norm::NormForm::Nfkc,
                    "NFKD" => negu_builtins::unicode_norm::NormForm::Nfkd,
                    _ => {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "The normalization form should be one of NFC, NFD, NFKC, NFKD.",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                }
            };
            let units = self.ctx.heap.flatten_string(sh)?.to_utf16_vec();
            let norm = negu_builtins::unicode_norm::normalize_utf16(&units, form);
            let out = self
                .ctx
                .heap
                .alloc_string(JsString::from_utf16(&norm), &roots!(self))?;
            Ok(Value::from_string(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn string_iter_next(&mut self, this_val: Value) -> Result<Value, VmError> {
        let Some(ih) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let a_str = self.ctx.atoms.intern_str("\0str");
        let a_idx = self.ctx.atoms.intern_str("\0idx");
        let s_val = self.ctx.heap.get_property(ih, a_str)?;
        let idx = ops::to_number(&self.ctx.heap, self.ctx.heap.get_property(ih, a_idx)?) as usize;
        let make_res = |s: &mut Self, value: Value, done: bool| -> Result<Value, VmError> {
            let scope = s.ctx.roots.open_scope();
            s.ctx.roots.push(value);
            let r = (|| -> Result<Value, VmError> {
                let obj = s
                    .ctx
                    .heap
                    .alloc_ordinary(Some(s.ctx.intrinsics.object_proto), &roots!(s))?;
                s.ctx.roots.push(Value::from_object(obj));
                let a_val = s.ctx.atoms.intern_str("value");
                let a_done = s.ctx.atoms.intern_str("done");
                s.ctx.heap.set_property(obj, a_val, value, &roots!(s))?;
                s.ctx
                    .heap
                    .set_property(obj, a_done, Value::from_bool(done), &roots!(s))?;
                Ok(Value::from_object(obj))
            })();
            s.ctx.roots.close_scope(scope);
            r
        };
        let Some(sh) = s_val.as_string() else {
            return make_res(self, Value::UNDEFINED, true);
        };
        let flat = self.ctx.heap.flatten_string(sh)?;
        let len = flat.len();
        if idx >= len {
            self.ctx
                .heap
                .set_property(ih, a_str, Value::UNDEFINED, &roots!(self))?;
            return make_res(self, Value::UNDEFINED, true);
        }
        let units = flat.to_utf16_vec();
        let Some((chunk, next_idx)) = negu_builtins::string::next_utf16_codepoint(&units, idx)
        else {
            self.ctx
                .heap
                .set_property(ih, a_str, Value::UNDEFINED, &roots!(self))?;
            return make_res(self, Value::UNDEFINED, true);
        };
        let unit_slice = chunk.to_vec();
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(ih));
        let out = (|| -> Result<Value, VmError> {
            let cs = Value::from_string(
                self.ctx
                    .heap
                    .alloc_string(JsString::from_utf16(&unit_slice), &roots!(self))?,
            );
            self.ctx.heap.set_property(
                ih,
                a_idx,
                Value::from_f64(next_idx as f64),
                &roots!(self),
            )?;
            make_res(self, cs, false)
        })();
        self.ctx.roots.close_scope(scope);
        out
    }

    #[allow(dead_code)]
    fn map_collect(&mut self, this_val: Value, mode: u8) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let entries = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Map(e) => e.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            for &(k, v) in &entries {
                self.ctx.roots.push(k);
                self.ctx.roots.push(v);
            }
            for (k, v) in entries {
                let iter_scope = self.ctx.roots.open_scope();
                let item = match mode {
                    0 => k,
                    1 => v,
                    _ => {
                        let pair = self
                            .ctx
                            .heap
                            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
                        self.ctx.roots.push(Value::from_object(pair));
                        self.ctx.heap.array_push(pair, k, &roots!(self))?;
                        self.ctx.heap.array_push(pair, v, &roots!(self))?;
                        Value::from_object(pair)
                    }
                };
                self.ctx.heap.array_push(arr, item, &roots!(self))?;
                self.ctx.roots.close_scope(iter_scope);
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn set_ctor(
        &mut self,
        iter: Value,
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if !is_construct {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Constructor Set requires 'new'",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.modern()?.set_proto,
            )?;
            let s = self.ctx.heap.alloc_set(Some(proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(s));
            let vals = self.collect_iterable_for_ctor(iter, stop_depth)?;
            for v in vals {
                let _ = self.set_add(Value::from_object(s), v)?;
            }
            Ok(Value::from_object(s))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn set_add(&mut self, this_val: Value, val: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let norm = if val.as_number() == Some(0.0) {
            Value::from_int32(0)
        } else {
            val
        };
        let vals = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Set(v) => v.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for existing in vals {
            if ops::same_value_zero(&self.ctx.heap, existing, norm)? {
                return Ok(this_val);
            }
        }
        self.ctx
            .heap
            .charge_dynamic_bytes(core::mem::size_of::<Value>(), &roots!(self))?;
        if let ObjectKind::Set(v) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
            v.push(norm);
        }
        Ok(this_val)
    }

    fn set_has(&self, this_val: Value, val: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let vals = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Set(v) => v.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for existing in vals {
            if ops::same_value_zero(&self.ctx.heap, existing, val)? {
                return Ok(Value::TRUE);
            }
        }
        Ok(Value::FALSE)
    }

    fn set_record_iter(&mut self, other: Value, keys_fn: Value) -> Result<IterState, VmError> {
        let iter_v = self.invoke_callback(keys_fn, other, &[])?;
        self.ctx.roots.push(iter_v);
        let Some(iter_obj) = iter_v.as_object() else {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Set-like keys() did not return an object"),
                stack: String::new(),
            });
        };
        let a_next = self.ctx.atoms.intern_str("next");
        let next_fn = self.read_prop_value(iter_v, a_next, self.frames.len())?;
        if !crate::async_mod::is_callable(self.ctx, next_fn) {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Set-like iterator next is not callable"),
                stack: String::new(),
            });
        }
        Ok(IterState::Custom {
            iter_obj,
            next_fn,
            done: false,
        })
    }

    fn set_contains_svz(
        heap: &negu_gc::Heap,
        vals: &[Value],
        needle: Value,
    ) -> Result<bool, VmError> {
        for &existing in vals {
            if ops::same_value_zero(heap, existing, needle)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn set_remove_svz(
        heap: &negu_gc::Heap,
        vals: &mut Vec<Value>,
        needle: Value,
    ) -> Result<bool, VmError> {
        for (i, &existing) in vals.iter().enumerate() {
            if ops::same_value_zero(heap, existing, needle)? {
                vals.remove(i);
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[inline]
    fn f64_trunc_no_std(n: f64) -> f64 {
        if n.is_infinite() || n.is_nan() || n.abs() >= 4_503_599_627_370_496.0 {
            n
        } else {
            (n as i64) as f64
        }
    }

    fn get_set_record(
        &mut self,
        other: Value,
        stop_depth: usize,
    ) -> Result<(f64, Value, Value), VmError> {
        if !other.is_object() {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Set operation argument must be an object"),
                stack: String::new(),
            });
        }
        let a_size = self.ctx.atoms.intern_str("size");
        let raw_size = self.read_prop_value(other, a_size, stop_depth)?;
        let prim_size = if raw_size.is_object() {
            self.coerce_primitive(raw_size, crate::stdlib1::PrimitiveHint::Number, stop_depth)?
        } else {
            raw_size
        };
        if prim_size.is_symbol() || prim_size.is_bigint() {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Cannot convert Set-like size to number"),
                stack: String::new(),
            });
        }
        let num_size = ops::to_number(&self.ctx.heap, prim_size);
        if num_size.is_nan() {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Set-like size is NaN"),
                stack: String::new(),
            });
        }
        let int_size = Self::f64_trunc_no_std(num_size);
        if int_size < 0.0 {
            return Err(VmError::UncaughtException {
                name: String::from("RangeError"),
                message: String::from("Set-like size must be non-negative"),
                stack: String::new(),
            });
        }
        let a_has = self.ctx.atoms.intern_str("has");
        let has_fn = self.read_prop_value(other, a_has, stop_depth)?;
        if !crate::async_mod::is_callable(self.ctx, has_fn) {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Set-like has property is not callable"),
                stack: String::new(),
            });
        }
        let a_keys = self.ctx.atoms.intern_str("keys");
        let keys_fn = self.read_prop_value(other, a_keys, stop_depth)?;
        if !crate::async_mod::is_callable(self.ctx, keys_fn) {
            return Err(VmError::UncaughtException {
                name: String::from("TypeError"),
                message: String::from("Set-like keys property is not callable"),
                stack: String::new(),
            });
        }
        Ok((int_size, has_fn, keys_fn))
    }

    fn for_each_set_record_key(
        &mut self,
        other: Value,
        keys_fn: Value,
        mut f: impl FnMut(&mut Self, Value) -> Result<bool, VmError>,
    ) -> Result<(), VmError> {
        let st = self.set_record_iter(other, keys_fn)?;
        let iter_id = self.iter_stack.len();
        self.iter_stack.push(st);
        let r = (|| -> Result<(), VmError> {
            loop {
                let (iter_obj, next_fn) = match self.iter_stack.get(iter_id).cloned() {
                    Some(IterState::Custom {
                        iter_obj,
                        next_fn,
                        done,
                    }) if !done => (iter_obj, next_fn),
                    _ => break,
                };
                let Some(elem) = self.step_custom_iter(Some(iter_id), iter_obj, next_fn)? else {
                    break;
                };
                let elem = if elem.as_number() == Some(0.0) {
                    Value::from_int32(0)
                } else {
                    elem
                };
                self.ctx.roots.push(elem);
                let cont = f(self, elem)?;
                if !cont {
                    let _ = self.close_iter(iter_id, false);
                    break;
                }
            }
            Ok(())
        })();
        self.iter_stack.truncate(iter_id);
        r
    }

    fn set_es2025_op(
        &mut self,
        this_val: Value,
        other: Value,
        op_kind: u8,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(this_oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Method Set.prototype called on incompatible receiver",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let this_vals = match &self.ctx.heap.get_object(this_oh)?.kind {
            ObjectKind::Set(v) => v.as_ref().clone(),
            _ => {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Method Set.prototype called on incompatible receiver",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(other);
        for &v in &this_vals {
            self.ctx.roots.push(v);
        }
        let res = (|| -> Result<Value, VmError> {
            let (other_size, has_fn, keys_fn) = self.get_set_record(other, stop_depth)?;
            self.ctx.roots.push(has_fn);
            self.ctx.roots.push(keys_fn);
            let this_len = this_vals.len() as f64;
            let make_result_set = |s: &mut Self, vals: Vec<Value>| -> Result<Value, VmError> {
                let out = s
                    .ctx
                    .heap
                    .alloc_set(Some(s.ctx.intrinsics.modern()?.set_proto), &roots!(s))?;
                s.ctx.roots.push(Value::from_object(out));
                let byte_cost = vals.len().saturating_mul(core::mem::size_of::<Value>());
                if byte_cost > 0 {
                    s.ctx.heap.charge_dynamic_bytes(byte_cost, &roots!(s))?;
                }
                if let ObjectKind::Set(dst) = &mut s.ctx.heap.get_object_mut(out)?.kind {
                    **dst = vals;
                }
                Ok(Value::from_object(out))
            };
            match op_kind {
                // union
                0 => {
                    let mut out = this_vals.clone();
                    self.for_each_set_record_key(other, keys_fn, |s, elem| {
                        if !Self::set_contains_svz(&s.ctx.heap, &out, elem)? {
                            s.ctx.roots.push(elem);
                            out.push(elem);
                        }
                        Ok(true)
                    })?;
                    make_result_set(self, out)
                }
                // intersection
                1 => {
                    let mut out = Vec::new();
                    if this_len <= other_size {
                        for elem in this_vals {
                            let r = self.invoke_callback(has_fn, other, &[elem])?;
                            if ops::to_boolean(&self.ctx.heap, r)
                                && !Self::set_contains_svz(&self.ctx.heap, &out, elem)?
                            {
                                out.push(elem);
                            }
                        }
                    } else {
                        self.for_each_set_record_key(other, keys_fn, |s, elem| {
                            if Self::set_contains_svz(&s.ctx.heap, &this_vals, elem)?
                                && !Self::set_contains_svz(&s.ctx.heap, &out, elem)?
                            {
                                s.ctx.roots.push(elem);
                                out.push(elem);
                            }
                            Ok(true)
                        })?;
                    }
                    make_result_set(self, out)
                }
                // difference
                2 => {
                    let mut out = this_vals.clone();
                    if this_len <= other_size {
                        for elem in this_vals {
                            let r = self.invoke_callback(has_fn, other, &[elem])?;
                            if ops::to_boolean(&self.ctx.heap, r) {
                                let _ = Self::set_remove_svz(&self.ctx.heap, &mut out, elem)?;
                            }
                        }
                    } else {
                        self.for_each_set_record_key(other, keys_fn, |s, elem| {
                            let _ = Self::set_remove_svz(&s.ctx.heap, &mut out, elem)?;
                            Ok(true)
                        })?;
                    }
                    make_result_set(self, out)
                }
                // symmetricDifference
                3 => {
                    let mut out = this_vals.clone();
                    self.for_each_set_record_key(other, keys_fn, |s, elem| {
                        let in_this = Self::set_contains_svz(&s.ctx.heap, &this_vals, elem)?;
                        if in_this {
                            let _ = Self::set_remove_svz(&s.ctx.heap, &mut out, elem)?;
                        } else if !Self::set_contains_svz(&s.ctx.heap, &out, elem)? {
                            s.ctx.roots.push(elem);
                            out.push(elem);
                        }
                        Ok(true)
                    })?;
                    make_result_set(self, out)
                }
                // isSubsetOf
                4 => {
                    if this_len > other_size {
                        return Ok(Value::FALSE);
                    }
                    for elem in this_vals {
                        let r = self.invoke_callback(has_fn, other, &[elem])?;
                        if !ops::to_boolean(&self.ctx.heap, r) {
                            return Ok(Value::FALSE);
                        }
                    }
                    Ok(Value::TRUE)
                }
                // isSupersetOf
                5 => {
                    if this_len < other_size {
                        return Ok(Value::FALSE);
                    }
                    let mut ok = true;
                    self.for_each_set_record_key(other, keys_fn, |s, elem| {
                        if !Self::set_contains_svz(&s.ctx.heap, &this_vals, elem)? {
                            ok = false;
                            return Ok(false);
                        }
                        Ok(true)
                    })?;
                    Ok(Value::from_bool(ok))
                }
                // isDisjointFrom
                _ => {
                    if this_len <= other_size {
                        for elem in this_vals {
                            let r = self.invoke_callback(has_fn, other, &[elem])?;
                            if ops::to_boolean(&self.ctx.heap, r) {
                                return Ok(Value::FALSE);
                            }
                        }
                        Ok(Value::TRUE)
                    } else {
                        let mut disjoint = true;
                        self.for_each_set_record_key(other, keys_fn, |s, elem| {
                            if Self::set_contains_svz(&s.ctx.heap, &this_vals, elem)? {
                                disjoint = false;
                                return Ok(false);
                            }
                            Ok(true)
                        })?;
                        Ok(Value::from_bool(disjoint))
                    }
                }
            }
        })();
        self.ctx.roots.close_scope(scope);
        match res {
            Ok(v) => Ok(v),
            Err(e) => self.handle_callback_err(Err(e), stop_depth),
        }
    }

    fn set_delete(&mut self, this_val: Value, val: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let vals = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Set(v) => v.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for (i, existing) in vals.into_iter().enumerate() {
            if ops::same_value_zero(&self.ctx.heap, existing, val)? {
                if let ObjectKind::Set(v) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
                    v.remove(i);
                }
                return Ok(Value::TRUE);
            }
        }
        Ok(Value::FALSE)
    }

    fn set_clear(&mut self, this_val: Value) -> Result<Value, VmError> {
        if let Some(oh) = this_val.as_object()
            && let ObjectKind::Set(v) = &mut self.ctx.heap.get_object_mut(oh)?.kind
        {
            v.clear();
        }
        Ok(Value::UNDEFINED)
    }

    fn set_for_each(&mut self, this_val: Value, cb: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let vals = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Set(v) => v.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        for v in vals {
            self.invoke_callback(cb, Value::UNDEFINED, &[v, v, this_val])?;
        }
        Ok(Value::UNDEFINED)
    }

    #[allow(dead_code)]
    fn set_collect(&mut self, this_val: Value, entries: bool) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let vals = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::Set(v) => v.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            for &v in &vals {
                self.ctx.roots.push(v);
            }
            for v in vals {
                let iter_scope = self.ctx.roots.open_scope();
                let item = if entries {
                    let pair = self
                        .ctx
                        .heap
                        .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
                    self.ctx.roots.push(Value::from_object(pair));
                    self.ctx.heap.array_push(pair, v, &roots!(self))?;
                    self.ctx.heap.array_push(pair, v, &roots!(self))?;
                    Value::from_object(pair)
                } else {
                    v
                };
                self.ctx.heap.array_push(arr, item, &roots!(self))?;
                self.ctx.roots.close_scope(iter_scope);
            }
            self.alloc_array_iter(Value::from_object(arr), 0)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn wm_get(&self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let (Some(oh), Some(kh)) = (this_val.as_object(), key.as_object()) else {
            return Ok(Value::UNDEFINED);
        };
        if let ObjectKind::WeakMap(entries) = &self.ctx.heap.get_object(oh)?.kind {
            for &(k, v) in entries.iter() {
                if k == kh {
                    return Ok(v);
                }
            }
        }
        Ok(Value::UNDEFINED)
    }

    fn wm_set(
        &mut self,
        this_val: Value,
        key: Value,
        val: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let Some(kh) = key.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "WeakMap requiere claves objeto",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        if let ObjectKind::WeakMap(entries) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
            if let Some(pair) = entries.iter_mut().find(|(k, _)| *k == kh) {
                pair.1 = val;
            } else {
                entries.push((kh, val));
            }
        }
        Ok(this_val)
    }

    fn wm_has(&self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let (Some(oh), Some(kh)) = (this_val.as_object(), key.as_object()) else {
            return Ok(Value::FALSE);
        };
        if let ObjectKind::WeakMap(entries) = &self.ctx.heap.get_object(oh)?.kind {
            return Ok(Value::from_bool(entries.iter().any(|(k, _)| *k == kh)));
        }
        Ok(Value::FALSE)
    }

    fn wm_delete(&mut self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let (Some(oh), Some(kh)) = (this_val.as_object(), key.as_object()) else {
            return Ok(Value::FALSE);
        };
        if let ObjectKind::WeakMap(entries) = &mut self.ctx.heap.get_object_mut(oh)?.kind
            && let Some(pos) = entries.iter().position(|(k, _)| *k == kh)
        {
            entries.remove(pos);
            return Ok(Value::TRUE);
        }
        Ok(Value::FALSE)
    }

    fn ws_add(&mut self, this_val: Value, key: Value, stop_depth: usize) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let Some(kh) = key.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "WeakSet requiere valores objeto",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        if let ObjectKind::WeakSet(keys) = &mut self.ctx.heap.get_object_mut(oh)?.kind
            && !keys.contains(&kh)
        {
            keys.push(kh);
        }
        Ok(this_val)
    }

    fn ws_has(&self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let (Some(oh), Some(kh)) = (this_val.as_object(), key.as_object()) else {
            return Ok(Value::FALSE);
        };
        if let ObjectKind::WeakSet(keys) = &self.ctx.heap.get_object(oh)?.kind {
            return Ok(Value::from_bool(keys.contains(&kh)));
        }
        Ok(Value::FALSE)
    }

    fn ws_delete(&mut self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let (Some(oh), Some(kh)) = (this_val.as_object(), key.as_object()) else {
            return Ok(Value::FALSE);
        };
        if let ObjectKind::WeakSet(keys) = &mut self.ctx.heap.get_object_mut(oh)?.kind
            && let Some(pos) = keys.iter().position(|&k| k == kh)
        {
            keys.remove(pos);
            return Ok(Value::TRUE);
        }
        Ok(Value::FALSE)
    }

    fn bigint_ctor(
        &mut self,
        arg0: Value,
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if is_construct {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "BigInt no es un constructor",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let bi = if arg0.is_bigint() {
            return Ok(arg0);
        } else if let Some(b) = arg0.as_bool() {
            JsBigInt::from_i64(i64::from(b))
        } else if let Some(i) = arg0.as_int32() {
            JsBigInt::from_i64(i as i64)
        } else if let Some(n) = arg0.as_number() {
            if !n.is_finite() || negu_builtins::math::trunc(n) != n {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "el número no puede convertirse a BigInt",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            JsBigInt::from_i64(n as i64)
        } else if let Some(sh) = arg0.as_string() {
            let text = self.ctx.heap.get_string(sh)?.to_utf8_lossy();
            match JsBigInt::parse_str(&text) {
                Some(v) => v,
                None => {
                    self.throw_new_error(
                        JsErrorKind::SyntaxError,
                        "cadena inválida para BigInt",
                        stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                }
            }
        } else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "valor no convertible a BigInt",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        Ok(Value::from_bigint(
            self.ctx.heap.alloc_bigint(bi, &roots!(self))?,
        ))
    }

    fn bigint_as_n(
        &mut self,
        bits_val: Value,
        bi_val: Value,
        signed: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let bits = ops::to_number(&self.ctx.heap, bits_val).max(0.0) as u32;
        let Some(bh) = bi_val.as_bigint() else {
            self.throw_new_error(JsErrorKind::TypeError, "se esperaba un BigInt", stop_depth)?;
            return Ok(Value::UNDEFINED);
        };
        let bi = self.ctx.heap.get_bigint(bh)?.clone();
        let res = if signed {
            bi.as_int_n(bits)
        } else {
            bi.as_uint_n(bits)
        };
        Ok(Value::from_bigint(
            self.ctx.heap.alloc_bigint(res, &roots!(self))?,
        ))
    }

    fn bigint_to_string(&mut self, this_val: Value, radix_val: Value) -> Result<Value, VmError> {
        let Some(bh) = this_val.as_bigint() else {
            return Err(VmError::TypeError);
        };
        let radix = if radix_val.is_undefined() {
            10u32
        } else {
            ops::to_number(&self.ctx.heap, radix_val) as u32
        };
        let text = self.ctx.heap.get_bigint(bh)?.to_string_radix(radix);
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(&text, &roots!(self))?,
        ))
    }

    fn ab_ctor(&mut self, len_val: Value, stop_depth: usize) -> Result<Value, VmError> {
        let n = ops::to_number(&self.ctx.heap, len_val);
        if n < 0.0 || n.is_infinite() {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "longitud de ArrayBuffer inválida",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let len = if n.is_nan() { 0 } else { n as usize };
        let proto = self.get_proto_from_new_target(
            self.native_new_target,
            self.ctx.intrinsics.modern()?.array_buffer_proto,
        )?;
        let ab = self
            .ctx
            .heap
            .alloc_array_buffer(Some(proto), len, &roots!(self))?;
        Ok(Value::from_object(ab))
    }

    fn ab_slice(
        &mut self,
        this_val: Value,
        start_v: Value,
        end_v: Value,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let bytes = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::ArrayBuffer(b) => b.as_ref().clone(),
            _ => return Err(VmError::TypeError),
        };
        let len = bytes.len() as i64;
        let norm = |v: Value, default: i64| -> usize {
            if v.is_undefined() {
                default as usize
            } else {
                let mut i = ops::to_number(&self.ctx.heap, v) as i64;
                if i < 0 {
                    i += len;
                }
                i.clamp(0, len) as usize
            }
        };
        let s = norm(start_v, 0);
        let e = norm(end_v, len).max(s);
        let new_ab = self.ctx.heap.alloc_array_buffer(
            Some(self.ctx.intrinsics.modern()?.array_buffer_proto),
            e - s,
            &roots!(self),
        )?;
        if let ObjectKind::ArrayBuffer(dst) = &mut self.ctx.heap.get_object_mut(new_ab)?.kind {
            dst.copy_from_slice(&bytes[s..e]);
        }
        Ok(Value::from_object(new_ab))
    }

    fn coerce_number_opt(&mut self, v: Value, stop_depth: usize) -> Result<Option<f64>, VmError> {
        let prim = if v.is_object() {
            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
            let coerced =
                self.coerce_primitive(v, crate::stdlib1::PrimitiveHint::Number, stop_depth)?;
            if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                return Ok(None);
            }
            coerced
        } else {
            v
        };
        if prim.is_symbol() || prim.is_bigint() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot convert value to a number",
                stop_depth,
            )?;
            return Ok(None);
        }
        Ok(Some(ops::to_number(&self.ctx.heap, prim)))
    }

    fn coerce_index(&mut self, v: Value, stop_depth: usize) -> Result<Option<usize>, VmError> {
        let Some(n) = self.coerce_number_opt(v, stop_depth)? else {
            return Ok(None);
        };
        if n.is_nan() || n == 0.0 {
            return Ok(Some(0));
        }
        let ti = negu_builtins::math::trunc(n);
        if !ti.is_finite()
            || !(0.0..=9_007_199_254_740_991.0).contains(&ti)
            || ti > usize::MAX as f64
        {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "Invalid DataView offset or length",
                stop_depth,
            )?;
            return Ok(None);
        }
        Ok(Some(ti as usize))
    }

    fn dv_ctor(
        &mut self,
        buf_v: Value,
        off_v: Value,
        len_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(buf_h) = buf_v.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "DataView requiere ArrayBuffer",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let total = match &self.ctx.heap.get_object(buf_h)?.kind {
            ObjectKind::ArrayBuffer(b) => b.len(),
            ObjectKind::SharedArrayBuffer(b) => b.len(),
            _ => {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "DataView requiere ArrayBuffer",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(buf_v);
        self.ctx.roots.push(len_v);
        let res = (|| -> Result<Value, VmError> {
            let offset = if off_v.is_undefined() {
                0
            } else {
                let Some(idx) = self.coerce_index(off_v, stop_depth)? else {
                    return Ok(Value::UNDEFINED);
                };
                idx
            };
            if offset > total {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "byteOffset fuera de rango",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            let byte_length = if len_v.is_undefined() {
                total - offset
            } else {
                let Some(len) = self.coerce_index(len_v, stop_depth)? else {
                    return Ok(Value::UNDEFINED);
                };
                len
            };
            if offset
                .checked_add(byte_length)
                .is_none_or(|end| end > total)
            {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "byteLength fuera de rango",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.modern()?.data_view_proto,
            )?;
            let dv = self.ctx.heap.alloc_data_view(
                Some(proto),
                buf_h,
                offset,
                byte_length,
                &roots!(self),
            )?;
            Ok(Value::from_object(dv))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn view_prop(&self, this_val: Value, which: u8) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        Ok(match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::TypedArray(ta) => match which {
                0 => Value::from_f64((ta.length * ta.kind.byte_width()) as f64),
                1 => Value::from_f64(ta.byte_offset as f64),
                2 => Value::from_object(ta.buffer),
                _ => Value::from_f64(ta.length as f64),
            },
            ObjectKind::DataView(dv) => match which {
                0 => Value::from_f64(dv.byte_length as f64),
                1 => Value::from_f64(dv.byte_offset as f64),
                2 => Value::from_object(dv.buffer),
                _ => Value::UNDEFINED,
            },
            _ => return Err(VmError::TypeError),
        })
    }

    fn dv_get(
        &mut self,
        this_val: Value,
        off_v: Value,
        kind: TypedArrayKind,
        little_endian: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let ObjectKind::DataView(dv) = &self.ctx.heap.get_object(oh)?.kind else {
            return Err(VmError::TypeError);
        };
        let (buffer, byte_offset, byte_length) = (dv.buffer, dv.byte_offset, dv.byte_length);
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(Value::from_object(buffer));
        let res = (|| -> Result<Value, VmError> {
            let Some(rel) = self.coerce_index(off_v, stop_depth)? else {
                return Ok(Value::UNDEFINED);
            };
            let w = kind.byte_width();
            if rel.checked_add(w).is_none_or(|end| end > byte_length) {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Offset is outside the bounds of the DataView",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            let mut le_buf = [0u8; 8];
            match &self.ctx.heap.get_object(buffer)?.kind {
                ObjectKind::ArrayBuffer(bytes) => {
                    let slice = &bytes[byte_offset + rel..byte_offset + rel + w];
                    if little_endian {
                        le_buf[..w].copy_from_slice(slice);
                    } else {
                        for (i, &b) in slice.iter().rev().enumerate() {
                            le_buf[i] = b;
                        }
                    }
                }
                ObjectKind::SharedArrayBuffer(bytes) => {
                    if little_endian {
                        for (i, slot) in le_buf[..w].iter_mut().enumerate() {
                            *slot = bytes[byte_offset + rel + i]
                                .load(core::sync::atomic::Ordering::SeqCst);
                        }
                    } else {
                        for (i, slot) in le_buf[..w].iter_mut().enumerate() {
                            *slot = bytes[byte_offset + rel + w - 1 - i]
                                .load(core::sync::atomic::Ordering::SeqCst);
                        }
                    }
                }
                _ => return Err(VmError::TypeError),
            }
            self.read_ta_value(&le_buf[..w], kind)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn dv_set(
        &mut self,
        this_val: Value,
        off_v: Value,
        val: Value,
        kind: TypedArrayKind,
        little_endian: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let ObjectKind::DataView(dv) = &self.ctx.heap.get_object(oh)?.kind else {
            return Err(VmError::TypeError);
        };
        let (buffer, byte_offset, byte_length) = (dv.buffer, dv.byte_offset, dv.byte_length);
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(Value::from_object(buffer));
        self.ctx.roots.push(val);
        let res = (|| -> Result<Value, VmError> {
            let Some(rel) = self.coerce_index(off_v, stop_depth)? else {
                return Ok(Value::UNDEFINED);
            };
            let mut le_buf = [0u8; 8];
            if kind.is_bigint() {
                let Some(bytes) = self.value_to_bigint_le(val, stop_depth)? else {
                    return Ok(Value::UNDEFINED);
                };
                le_buf = bytes;
            } else {
                let Some(n) = self.coerce_number_opt(val, stop_depth)? else {
                    return Ok(Value::UNDEFINED);
                };
                let _ = write_ta_elem(&mut le_buf, kind, 0, n);
            }
            let w = kind.byte_width();
            if rel.checked_add(w).is_none_or(|end| end > byte_length) {
                self.throw_new_error(
                    JsErrorKind::RangeError,
                    "Offset is outside the bounds of the DataView",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            match &mut self.ctx.heap.get_object_mut(buffer)?.kind {
                ObjectKind::ArrayBuffer(bytes) => {
                    let dst = &mut bytes[byte_offset + rel..byte_offset + rel + w];
                    if little_endian {
                        dst.copy_from_slice(&le_buf[..w]);
                    } else {
                        for (i, slot) in dst.iter_mut().enumerate() {
                            *slot = le_buf[w - 1 - i];
                        }
                    }
                }
                ObjectKind::SharedArrayBuffer(bytes) => {
                    if little_endian {
                        for (i, &b) in le_buf[..w].iter().enumerate() {
                            bytes[byte_offset + rel + i]
                                .store(b, core::sync::atomic::Ordering::SeqCst);
                        }
                    } else {
                        for i in 0..w {
                            bytes[byte_offset + rel + i]
                                .store(le_buf[w - 1 - i], core::sync::atomic::Ordering::SeqCst);
                        }
                    }
                }
                _ => {}
            }
            Ok(Value::UNDEFINED)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn typed_array_ctor(
        &mut self,
        kind_idx: usize,
        arg0: Value,
        arg1: Value,
        arg2: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let kind = TYPED_ARRAY_KINDS[kind_idx];
        let default_proto = self.ctx.intrinsics.modern()?.typed_array_protos[kind_idx];
        let proto = self.get_proto_from_new_target(self.native_new_target, default_proto)?;
        let w = kind.byte_width();
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Value, VmError> {
            if let Some(oh) = arg0.as_object() {
                let is_ab = matches!(
                    self.ctx.heap.get_object(oh)?.kind,
                    ObjectKind::ArrayBuffer(_) | ObjectKind::SharedArrayBuffer(_)
                );
                if is_ab {
                    let total = match &self.ctx.heap.get_object(oh)?.kind {
                        ObjectKind::ArrayBuffer(b) => b.len(),
                        ObjectKind::SharedArrayBuffer(b) => b.len(),
                        _ => 0,
                    };
                    let offset = if arg1.is_undefined() {
                        0
                    } else {
                        ops::to_number(&self.ctx.heap, arg1).max(0.0) as usize
                    };
                    if offset % w != 0 || offset > total {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "byteOffset inválido para TypedArray",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    let length = if arg2.is_undefined() {
                        (total - offset) / w
                    } else {
                        ops::to_number(&self.ctx.heap, arg2).max(0.0) as usize
                    };
                    if offset.saturating_add(length.saturating_mul(w)) > total {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "longitud inválida para TypedArray",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    return Ok(Value::from_object(self.ctx.heap.alloc_typed_array(
                        Some(proto),
                        oh,
                        kind,
                        offset,
                        length,
                        &roots!(self),
                    )?));
                }
                let oh = if self.ctx.heap.array_len(oh).is_ok() {
                    oh
                } else {
                    let iter = self
                        .ctx
                        .atoms
                        .intern_symbol(negu_builtins::layer2::sym::ITERATOR);
                    if self.ctx.heap.has_property(oh, iter)? {
                        self.iterable_array(arg0, stop_depth)?
                    } else {
                        let len = self.sequence_length(oh, stop_depth)?;
                        let array = self
                            .ctx
                            .heap
                            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
                        self.ctx.roots.push(Value::from_object(array));
                        for i in 0..len {
                            self.sequence_tick()?;
                            let v = self.sequence_get(oh, i, stop_depth)?;
                            self.sequence_append(array, v)?;
                        }
                        array
                    }
                };
                self.ctx.roots.push(Value::from_object(oh));
                if let Ok(len) = self.ctx.heap.array_len(oh) {
                    let buf = self.ctx.heap.alloc_array_buffer(
                        Some(self.ctx.intrinsics.modern()?.array_buffer_proto),
                        len.saturating_mul(w),
                        &roots!(self),
                    )?;
                    self.ctx.roots.push(Value::from_object(buf));
                    let ta = self.ctx.heap.alloc_typed_array(
                        Some(proto),
                        buf,
                        kind,
                        0,
                        len,
                        &roots!(self),
                    )?;
                    self.ctx.roots.push(Value::from_object(ta));
                    for i in 0..len {
                        let v = self.ctx.heap.array_get(oh, i)?;
                        if !self.typed_array_set(ta, i, v, stop_depth)? {
                            return Ok(Value::UNDEFINED);
                        }
                    }
                    return Ok(Value::from_object(ta));
                }
            }
            let len = if arg0.is_undefined() {
                0
            } else {
                ops::to_number(&self.ctx.heap, arg0).max(0.0) as usize
            };
            let buf = self.ctx.heap.alloc_array_buffer(
                Some(self.ctx.intrinsics.modern()?.array_buffer_proto),
                len.saturating_mul(w),
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(buf));
            Ok(Value::from_object(self.ctx.heap.alloc_typed_array(
                Some(proto),
                buf,
                kind,
                0,
                len,
                &roots!(self),
            )?))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn to_relative_index(&self, v: Value, len: usize) -> usize {
        if v.is_undefined() {
            return 0;
        }
        let n = ops::to_number(&self.ctx.heap, v);
        if n.is_nan() {
            return 0;
        }
        let i = Self::f64_trunc_no_std(n);
        let len_f = len as f64;
        if i < 0.0 {
            (len_f + i).max(0.0) as usize
        } else {
            i.min(len_f) as usize
        }
    }

    fn ta_subarray(
        &mut self,
        this_val: Value,
        a0: Value,
        a1: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let ObjectKind::TypedArray(ta) = &self.ctx.heap.get_object(oh)?.kind else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let (buffer, kind, byte_offset, length) = (ta.buffer, ta.kind, ta.byte_offset, ta.length);
        let s = self.to_relative_index(a0, length);
        let e = if a1.is_undefined() {
            length
        } else {
            self.to_relative_index(a1, length)
        }
        .max(s);
        let proto = self.ctx.heap.get_prototype(oh)?;
        Ok(Value::from_object(self.ctx.heap.alloc_typed_array(
            proto,
            buffer,
            kind,
            byte_offset + s * kind.byte_width(),
            e - s,
            &roots!(self),
        )?))
    }

    fn ta_slice(
        &mut self,
        this_val: Value,
        a0: Value,
        a1: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let ObjectKind::TypedArray(ta) = &self.ctx.heap.get_object(oh)?.kind else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let (buffer, kind, byte_offset, length) = (ta.buffer, ta.kind, ta.byte_offset, ta.length);
        let s = self.to_relative_index(a0, length);
        let e = if a1.is_undefined() {
            length
        } else {
            self.to_relative_index(a1, length)
        }
        .max(s);
        let count = e - s;
        let w = kind.byte_width();
        let copy_len = count * w;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        let res = (|| {
            let src_bytes = match &self.ctx.heap.get_object(buffer)?.kind {
                ObjectKind::ArrayBuffer(b) => b[byte_offset + s * w..byte_offset + e * w].to_vec(),
                ObjectKind::SharedArrayBuffer(b) => b[byte_offset + s * w..byte_offset + e * w]
                    .iter()
                    .map(|a| a.load(core::sync::atomic::Ordering::SeqCst))
                    .collect(),
                _ => return Err(VmError::TypeError),
            };
            if !NANO && let Some(target) = self.typed_species(this_val, count, stop_depth)? {
                self.ctx.roots.push(Value::from_object(target));
                for i in 0..count {
                    let v = self.typed_array_get(oh, s + i)?;
                    if !self.typed_array_set(target, i, v, stop_depth)? {
                        return Ok(Value::UNDEFINED);
                    }
                }
                return Ok(Value::from_object(target));
            }
            let new_buf = self.ctx.heap.alloc_array_buffer(
                Some(self.ctx.intrinsics.modern()?.array_buffer_proto),
                copy_len,
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(new_buf));
            if let ObjectKind::ArrayBuffer(dst) = &mut self.ctx.heap.get_object_mut(new_buf)?.kind {
                dst.copy_from_slice(&src_bytes);
            }
            let proto = self.ctx.heap.get_prototype(oh)?;
            Ok(Value::from_object(self.ctx.heap.alloc_typed_array(
                proto,
                new_buf,
                kind,
                0,
                count,
                &roots!(self),
            )?))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn ta_set(
        &mut self,
        this_val: Value,
        src_v: Value,
        off_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let ObjectKind::TypedArray(dst_ta) = &self.ctx.heap.get_object(oh)?.kind else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let dst_len = dst_ta.length;
        let off_f = if off_v.is_undefined() {
            0.0
        } else {
            let n = Self::f64_trunc_no_std(ops::to_number(&self.ctx.heap, off_v));
            if n.is_nan() { 0.0 } else { n }
        };
        if off_f < 0.0 || off_f.is_infinite() {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "offset is out of bounds",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let offset = off_f as usize;
        if src_v.is_null() || src_v.is_undefined() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot convert undefined or null to object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(src_v);
        let res = (|| -> Result<Value, VmError> {
            if let Some(src) = src_v.as_object() {
                if let ObjectKind::TypedArray(ta) = &self.ctx.heap.get_object(src)?.kind {
                    let src_len = ta.length;
                    if offset.checked_add(src_len).is_none_or(|end| end > dst_len) {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "offset is out of bounds",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    // Snapshot values first to handle overlapping views over the same buffer.
                    let mut tmp = Vec::with_capacity(src_len);
                    for i in 0..src_len {
                        tmp.push(self.typed_array_get(src, i)?);
                    }
                    for (i, v) in tmp.into_iter().enumerate() {
                        if !self.typed_array_set(oh, offset + i, v, stop_depth)? {
                            return Ok(Value::UNDEFINED);
                        }
                    }
                } else {
                    let is_arr =
                        matches!(self.ctx.heap.get_object(src)?.kind, ObjectKind::Array(_));
                    let src_len = if is_arr {
                        self.ctx.heap.array_len(src)?
                    } else {
                        let lv = self.read_prop_value(
                            src_v,
                            negu_runtime::atom::well_known::LENGTH,
                            stop_depth,
                        )?;
                        let f = ops::to_number(&self.ctx.heap, lv);
                        if f.is_nan() || f <= 0.0 {
                            0
                        } else {
                            f.min(u32::MAX as f64) as usize
                        }
                    };
                    if offset.checked_add(src_len).is_none_or(|end| end > dst_len) {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "offset is out of bounds",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    for i in 0..src_len {
                        let v = if is_arr {
                            let raw = self.ctx.heap.array_get(src, i)?;
                            if raw.is_hole() { Value::UNDEFINED } else { raw }
                        } else {
                            let a = self.ctx.atoms.intern_str(&alloc::format!("{i}"));
                            self.read_prop_value(src_v, a, stop_depth)?
                        };
                        if !self.typed_array_set(oh, offset + i, v, stop_depth)? {
                            return Ok(Value::UNDEFINED);
                        }
                    }
                }
            }
            Ok(Value::UNDEFINED)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn ta_fill(
        &mut self,
        this_val: Value,
        args: &[Value],
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let ObjectKind::TypedArray(ta) = &self.ctx.heap.get_object(oh)?.kind else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a TypedArray",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let length = ta.length;
        let is_bi = ta.kind.is_bigint();
        let val = args.first().copied().unwrap_or(Value::UNDEFINED);
        let fill_val = if is_bi {
            val
        } else {
            if val.is_bigint() {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot convert a BigInt value to a number",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            Value::from_f64(ops::to_number(&self.ctx.heap, val))
        };
        let start = args
            .get(1)
            .copied()
            .map(|v| self.to_relative_index(v, length))
            .unwrap_or(0);
        let end = args
            .get(2)
            .copied()
            .filter(|v| !v.is_undefined())
            .map(|v| self.to_relative_index(v, length))
            .unwrap_or(length);
        for i in start..end {
            if !self.typed_array_set(oh, i, fill_val, stop_depth)? {
                return Ok(Value::UNDEFINED);
            }
        }
        Ok(this_val)
    }

    fn ta_at(&mut self, this_val: Value, idx_v: Value) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let ObjectKind::TypedArray(ta) = &self.ctx.heap.get_object(oh)?.kind else {
            return Err(VmError::TypeError);
        };
        let length = ta.length;
        let mut idx = ops::to_number(&self.ctx.heap, idx_v) as i64;
        if idx < 0 {
            idx += length as i64;
        }
        if idx < 0 || idx >= length as i64 {
            return Ok(Value::UNDEFINED);
        }
        self.typed_array_get(oh, idx as usize)
    }

    fn proxy_ctor(
        &mut self,
        target: Value,
        handler: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let (Some(th), Some(hh)) = (target.as_object(), handler.as_object()) else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Proxy requiere target y handler objeto",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        Ok(Value::from_object(self.ctx.heap.alloc_proxy(
            th,
            hh,
            &roots!(self),
        )?))
    }

    fn proxy_revocable(
        &mut self,
        target: Value,
        handler: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let proxy_v = self.proxy_ctor(target, handler, stop_depth)?;
            let Some(_proxy_h) = proxy_v.as_object() else {
                return Ok(Value::UNDEFINED);
            };
            self.ctx.roots.push(proxy_v);
            let proxy_cell = self.ctx.heap.alloc_upvalue(proxy_v, &roots!(self))?;
            self.ctx.roots.push(Value::from_object(proxy_cell));
            let a_rev = self.ctx.atoms.intern_str("revoke");
            let revoke_fn = self.ctx.heap.alloc_function(
                Some(self.ctx.intrinsics.function_proto),
                a_rev,
                0,
                negu_gc::FunctionTarget::Native(native::PROXY_REVOKE),
                alloc::vec![Value::from_object(proxy_cell)],
                &roots!(self),
            )?;
            self.ctx.roots.push(Value::from_object(revoke_fn));
            let out = self
                .ctx
                .heap
                .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(out));
            let a_p = self.ctx.atoms.intern_str("proxy");
            self.ctx
                .heap
                .set_property(out, a_p, proxy_v, &roots!(self))?;
            self.ctx
                .heap
                .set_property(out, a_rev, Value::from_object(revoke_fn), &roots!(self))?;
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn reflect_get_own_prop_desc(&mut self, target: Value, key: Value) -> Result<Value, VmError> {
        let Some(oh) = target.as_object() else {
            return Err(VmError::TypeError);
        };
        let atom = self.key_to_atom(key);
        let Some((val, attrs)) = self.ctx.heap.get_own_property_descriptor_info(oh, atom)? else {
            return Ok(Value::UNDEFINED);
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(val);
        let res = (|| {
            let desc = self
                .ctx
                .heap
                .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(desc));
            let a_v = self.ctx.atoms.intern_str("value");
            let a_w = self.ctx.atoms.intern_str("writable");
            let a_e = self.ctx.atoms.intern_str("enumerable");
            let a_c = self.ctx.atoms.intern_str("configurable");
            self.ctx.heap.set_property(desc, a_v, val, &roots!(self))?;
            self.ctx.heap.set_property(
                desc,
                a_w,
                Value::from_bool(attrs.is_writable()),
                &roots!(self),
            )?;
            self.ctx.heap.set_property(
                desc,
                a_e,
                Value::from_bool(attrs.is_enumerable()),
                &roots!(self),
            )?;
            self.ctx.heap.set_property(
                desc,
                a_c,
                Value::from_bool(attrs.is_configurable()),
                &roots!(self),
            )?;
            Ok(Value::from_object(desc))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn reflect_define_property(
        &mut self,
        target: Value,
        key: Value,
        desc: Value,
    ) -> Result<Value, VmError> {
        let (Some(oh), Some(dh)) = (target.as_object(), desc.as_object()) else {
            return Err(VmError::TypeError);
        };
        let atom = self.key_to_atom(key);
        let a_v = self.ctx.atoms.intern_str("value");
        let a_w = self.ctx.atoms.intern_str("writable");
        let a_e = self.ctx.atoms.intern_str("enumerable");
        let a_c = self.ctx.atoms.intern_str("configurable");
        let val = self.ctx.heap.get_property(dh, a_v)?;
        let mut flags = 0u8;
        if ops::to_boolean(&self.ctx.heap, self.ctx.heap.get_property(dh, a_w)?) {
            flags |= PropertyAttrs::WRITABLE;
        }
        if ops::to_boolean(&self.ctx.heap, self.ctx.heap.get_property(dh, a_e)?) {
            flags |= PropertyAttrs::ENUMERABLE;
        }
        if ops::to_boolean(&self.ctx.heap, self.ctx.heap.get_property(dh, a_c)?) {
            flags |= PropertyAttrs::CONFIGURABLE;
        }
        Ok(Value::from_bool(self.ctx.heap.define_property(
            oh,
            atom,
            val,
            PropertyAttrs(flags),
            &roots!(self),
        )?))
    }

    fn regexp_flag_getter(&mut self, this_val: Value, flag: char) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        if oh == self.ctx.intrinsics.modern()?.regexp_proto {
            return Ok(Value::UNDEFINED);
        }
        let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(oh)?.kind else {
            return Err(VmError::TypeError);
        };
        let has = self
            .ctx
            .heap
            .get_string(re.flags)?
            .to_utf8_lossy()
            .contains(flag);
        Ok(Value::from_bool(has))
    }

    fn regexp_has_custom_exec(
        &mut self,
        oh: ObjectHandle,
        stop_depth: usize,
    ) -> Result<Option<Value>, VmError> {
        let a_exec = self.ctx.atoms.intern_str("exec");
        let exec_v = self.read_prop_value(Value::from_object(oh), a_exec, stop_depth)?;
        if let Some(eh) = exec_v.as_object()
            && let ObjectKind::Function(f) = &self.ctx.heap.get_object(eh)?.kind
            && let negu_gc::FunctionTarget::Native(id) = f.target
            && id == native::REGEXP_EXEC
        {
            return Ok(None);
        }
        if crate::async_mod::is_callable(self.ctx, exec_v) {
            return Ok(Some(exec_v));
        }
        Err(VmError::UncaughtException {
            name: String::from("TypeError"),
            message: String::from("RegExp exec method is not callable"),
            stack: String::new(),
        })
    }

    fn regexp_sym_match(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype[Symbol.match] called on non-object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(arg0);
        let res = (|| -> Result<Value, VmError> {
            let is_re = matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_));
            let custom_exec = self.regexp_has_custom_exec(oh, stop_depth)?;
            if is_re && custom_exec.is_none() {
                if let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(oh)?.kind {
                    let fs = self.ctx.heap.get_string(re.flags)?.to_utf8_lossy();
                    if fs.contains('g') {
                        self.set_last_index_checked(oh, Value::from_int32(0), stop_depth)?;
                    }
                }
                return self.str_match(arg0, this_val, stop_depth);
            }
            let exec_fn = match custom_exec {
                Some(f) => f,
                None => return Err(VmError::TypeError),
            };
            self.ctx.roots.push(exec_fn);
            let s_val =
                Value::from_string(ops::to_js_string(&mut self.ctx.heap, arg0, &roots!(self))?);
            self.ctx.roots.push(s_val);
            let a_flags = self.ctx.atoms.intern_str("flags");
            let flags_v = self.read_prop_value(this_val, a_flags, stop_depth)?;
            let flags_s = ops::to_string_lossy(&self.ctx.heap, flags_v);
            if !flags_s.contains('g') {
                let r = self.invoke_callback(exec_fn, this_val, &[s_val])?;
                if !r.is_null() && !r.is_object() {
                    return Err(VmError::UncaughtException {
                        name: String::from("TypeError"),
                        message: String::from("RegExp exec returned non-object"),
                        stack: String::new(),
                    });
                }
                return Ok(r);
            }
            let a_li = self.ctx.atoms.intern_str("lastIndex");
            self.set_last_index_checked(oh, Value::from_int32(0), stop_depth)?;
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            let mut n = 0usize;
            loop {
                let r = self.invoke_callback(exec_fn, this_val, &[s_val])?;
                if r.is_null() {
                    return Ok(if n == 0 {
                        Value::NULL
                    } else {
                        Value::from_object(arr)
                    });
                }
                if !r.is_object() {
                    return Err(VmError::UncaughtException {
                        name: String::from("TypeError"),
                        message: String::from("RegExp exec returned non-object"),
                        stack: String::new(),
                    });
                }
                self.ctx.roots.push(r);
                let a0 = self.ctx.atoms.intern_str("0");
                let m0 = self.read_prop_value(r, a0, stop_depth)?;
                let ms =
                    Value::from_string(ops::to_js_string(&mut self.ctx.heap, m0, &roots!(self))?);
                self.ctx.roots.push(ms);
                self.ctx.heap.array_set(arr, n, ms, &roots!(self))?;
                if ms
                    .as_string()
                    .is_some_and(|sh| self.ctx.heap.string_len(sh).unwrap_or(1) == 0)
                {
                    let cur_v = self.read_prop_value(this_val, a_li, stop_depth)?;
                    let cur = ops::to_number(&self.ctx.heap, cur_v);
                    let next = cur + 1.0;
                    self.set_last_index_checked(oh, Value::from_f64(next), stop_depth)?;
                }
                n += 1;
            }
        })();
        self.ctx.roots.close_scope(scope);
        match res {
            Ok(v) => Ok(v),
            Err(e) => self.handle_callback_err(Err(e), stop_depth),
        }
    }

    fn regexp_sym_replace(
        &mut self,
        this_val: Value,
        arg0: Value,
        arg1: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype[Symbol.replace] called on non-object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(arg0);
        self.ctx.roots.push(arg1);
        let res = (|| -> Result<Value, VmError> {
            let is_re = matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_));
            let custom_exec = self.regexp_has_custom_exec(oh, stop_depth)?;
            if is_re && custom_exec.is_none() {
                return self.str_replace_regexp(arg0, oh, arg1, false, stop_depth);
            }
            let s_val =
                Value::from_string(ops::to_js_string(&mut self.ctx.heap, arg0, &roots!(self))?);
            self.ctx.roots.push(s_val);
            let s_str = ops::to_string_lossy(&self.ctx.heap, s_val);
            let s_units: Vec<u16> = s_str.encode_utf16().collect();
            let exec_fn = match custom_exec {
                Some(f) => f,
                None => return Err(VmError::TypeError),
            };
            self.ctx.roots.push(exec_fn);
            let a_flags = self.ctx.atoms.intern_str("flags");
            let flags_v = self.read_prop_value(this_val, a_flags, stop_depth)?;
            let flags = ops::to_string_lossy(&self.ctx.heap, flags_v);
            let global = flags.contains('g');
            let a_li = self.ctx.atoms.intern_str("lastIndex");
            if global {
                self.ctx
                    .heap
                    .set_property(oh, a_li, Value::from_int32(0), &roots!(self))?;
            }
            let r = self.invoke_callback(exec_fn, this_val, &[s_val])?;
            if r.is_null() {
                return Ok(s_val);
            }
            self.ctx.roots.push(r);
            let a0 = self.ctx.atoms.intern_str("0");
            let a_idx = self.ctx.atoms.intern_str("index");
            let m0_v = self.read_prop_value(r, a0, stop_depth)?;
            self.ctx.roots.push(m0_v);
            let m0 = ops::to_string_lossy(&self.ctx.heap, m0_v);
            let m_units: Vec<u16> = m0.encode_utf16().collect();
            let pos_v = self.read_prop_value(r, a_idx, stop_depth)?;
            let pos = ops::to_number(&self.ctx.heap, pos_v).max(0.0) as usize;
            let pos = pos.min(s_units.len());
            let end = pos.saturating_add(m_units.len()).min(s_units.len());
            let rep_s = if crate::async_mod::is_callable(self.ctx, arg1) {
                let m0_s = Value::from_string(self.ctx.heap.alloc_str(&m0, &roots!(self))?);
                self.ctx.roots.push(m0_s);
                let rv = self.invoke_callback(
                    arg1,
                    Value::UNDEFINED,
                    &[m0_s, Value::from_f64(pos as f64), s_val],
                )?;
                ops::to_string_lossy(&self.ctx.heap, rv)
            } else {
                let a_groups = self.ctx.atoms.intern_str("groups");
                let groups_v = self.read_prop_value(r, a_groups, stop_depth)?;
                if !groups_v.is_undefined() && !groups_v.is_object() {
                    return Err(VmError::UncaughtException {
                        name: String::from("TypeError"),
                        message: String::from("Cannot convert undefined or null to object"),
                        stack: String::new(),
                    });
                }
                ops::to_string_lossy(&self.ctx.heap, arg1)
            };
            let mut out = Vec::with_capacity(s_units.len());
            out.extend_from_slice(&s_units[..pos]);
            out.extend(rep_s.encode_utf16());
            out.extend_from_slice(&s_units[end..]);
            Ok(Value::from_string(
                self.ctx
                    .heap
                    .alloc_string(JsString::from_utf16(&out), &roots!(self))?,
            ))
        })();
        self.ctx.roots.close_scope(scope);
        match res {
            Ok(v) => Ok(v),
            Err(e) => self.handle_callback_err(Err(e), stop_depth),
        }
    }

    fn regexp_sym_search(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype[Symbol.search] called on non-object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(arg0);
        let res = (|| -> Result<Value, VmError> {
            let is_re = matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_));
            let custom_exec = self.regexp_has_custom_exec(oh, stop_depth)?;
            if is_re && custom_exec.is_none() {
                return self.str_search(arg0, this_val, stop_depth);
            }
            let exec_fn = match custom_exec {
                Some(f) => f,
                None => return Err(VmError::TypeError),
            };
            self.ctx.roots.push(exec_fn);
            let s_val =
                Value::from_string(ops::to_js_string(&mut self.ctx.heap, arg0, &roots!(self))?);
            self.ctx.roots.push(s_val);
            let a_li = self.ctx.atoms.intern_str("lastIndex");
            let prev_li = self.read_prop_value(this_val, a_li, stop_depth)?;
            self.ctx.roots.push(prev_li);
            if !ops::strict_eq(&self.ctx.heap, prev_li, Value::from_int32(0))? {
                self.ctx
                    .heap
                    .set_property(oh, a_li, Value::from_int32(0), &roots!(self))?;
            }
            let r = self.invoke_callback(exec_fn, this_val, &[s_val])?;
            self.ctx.roots.push(r);
            if !r.is_null() && !r.is_object() {
                return Err(VmError::UncaughtException {
                    name: String::from("TypeError"),
                    message: String::from("RegExp exec returned non-object"),
                    stack: String::new(),
                });
            }
            let cur_li = self.read_prop_value(this_val, a_li, stop_depth)?;
            if !ops::strict_eq(&self.ctx.heap, cur_li, prev_li)? {
                self.ctx
                    .heap
                    .set_property(oh, a_li, prev_li, &roots!(self))?;
            }
            if r.is_null() {
                return Ok(Value::from_int32(-1));
            }
            let a_idx = self.ctx.atoms.intern_str("index");
            self.read_prop_value(r, a_idx, stop_depth)
        })();
        self.ctx.roots.close_scope(scope);
        match res {
            Ok(v) => Ok(v),
            Err(e) => self.handle_callback_err(Err(e), stop_depth),
        }
    }

    fn regexp_sym_split(
        &mut self,
        this_val: Value,
        arg0: Value,
        arg1: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype[Symbol.split] called on non-object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        if matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_)) {
            return self.str_split_regexp(arg0, oh, arg1, stop_depth);
        }
        self.split_literal(arg0, this_val, arg1)
    }

    fn regexp_sym_match_all(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if !this_val.is_object() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype[Symbol.matchAll] called on non-object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        self.match_all(arg0, this_val, stop_depth)
    }

    fn regexp_prop(&mut self, this_val: Value, is_source: bool) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(oh)?.kind else {
            return Err(VmError::TypeError);
        };
        Ok(Value::from_string(if is_source {
            re.pattern
        } else {
            re.flags
        }))
    }

    fn regexp_test(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype.test requires a RegExp receiver",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        if !matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_)) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype.test requires a RegExp receiver",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let input_units: Vec<u16> = ops::to_string_lossy(&self.ctx.heap, arg0)
            .encode_utf16()
            .collect();
        let hit = self
            .exec_regexp_obj(oh, &input_units, true, stop_depth)?
            .is_some();
        Ok(Value::from_bool(hit))
    }

    fn regexp_exec(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype.exec requires a RegExp receiver",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        if !matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_)) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "RegExp.prototype.exec requires a RegExp receiver",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let input_units: Vec<u16> = ops::to_string_lossy(&self.ctx.heap, arg0)
            .encode_utf16()
            .collect();
        match self.exec_regexp_obj(oh, &input_units, true, stop_depth)? {
            Some(m) => self.make_match_array(&input_units, &m, 0),
            None => Ok(Value::NULL),
        }
    }

    fn match_all(&mut self, recv: Value, pattern: Value, depth: usize) -> Result<Value, VmError> {
        let last = self.ctx.atoms.intern_str("lastIndex");
        let (source, flags, offset) = if let Some(h) = pattern.as_object()
            && let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(h)?.kind
        {
            let flags = self.ctx.heap.get_string(re.flags)?.to_utf8_lossy();
            if !flags.contains('g') {
                return Err(VmError::TypeError);
            }
            (
                self.ctx.heap.get_string(re.pattern)?.to_utf16_vec(),
                flags,
                self.ctx.heap.get_property(h, last)?,
            )
        } else {
            let text = if pattern.is_undefined() {
                String::new()
            } else {
                self.string_argument(pattern, depth)?
            };
            (
                text.encode_utf16().collect(),
                String::from("g"),
                Value::from_int32(0),
            )
        };
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let copy = self.new_regexp_val(&source, &flags, depth)?;
            self.ctx.roots.push(copy);
            self.ctx.roots.push(offset);
            self.ctx.roots.push(recv);
            let h = copy.as_object().ok_or(VmError::TypeError)?;
            self.ctx.heap.set_property(h, last, offset, &roots!(self))?;
            let input = self.ctx.atoms.intern_str("\0input");
            self.ctx.heap.set_property(h, input, recv, &roots!(self))?;
            self.alloc_array_iter(copy, 3)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
    fn str_match(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Value, VmError> {
            let input_units: Vec<u16> = ops::to_string_lossy(&self.ctx.heap, this_val)
                .encode_utf16()
                .collect();
            let re_obj = if let Some(oh) = arg0.as_object()
                && matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_))
            {
                oh
            } else {
                let pat: Vec<u16> = ops::to_string_lossy(&self.ctx.heap, arg0)
                    .encode_utf16()
                    .collect();
                let v = self.new_regexp_val(&pat, "", stop_depth)?;
                let Some(oh) = v.as_object() else {
                    return Ok(Value::NULL);
                };
                oh
            };
            self.ctx.roots.push(Value::from_object(re_obj));
            let global = if let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(re_obj)?.kind {
                self.ctx
                    .heap
                    .get_string(re.flags)?
                    .to_utf8_lossy()
                    .contains('g')
            } else {
                false
            };
            if !global {
                return match self.exec_regexp_obj(re_obj, &input_units, true, stop_depth)? {
                    Some(m) => self.make_match_array(&input_units, &m, 0),
                    None => Ok(Value::NULL),
                };
            }
            let arr = self
                .ctx
                .heap
                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(arr));
            let mut cursor = 0usize;
            let mut found = false;
            while cursor <= input_units.len() {
                let Some(m) =
                    self.exec_regexp_obj(re_obj, &input_units[cursor..], false, stop_depth)?
                else {
                    break;
                };
                found = true;
                let abs_start = cursor + m.start;
                let abs_end = cursor + m.end;
                let sh = self.ctx.heap.alloc_string(
                    JsString::from_utf16(&input_units[abs_start..abs_end]),
                    &roots!(self),
                )?;
                self.ctx
                    .heap
                    .array_push(arr, Value::from_string(sh), &roots!(self))?;
                if abs_end == abs_start {
                    cursor = abs_end + 1;
                } else {
                    cursor = abs_end;
                }
            }
            Ok(if found {
                Value::from_object(arr)
            } else {
                Value::NULL
            })
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn str_search(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let input_units: Vec<u16> = ops::to_string_lossy(&self.ctx.heap, this_val)
            .encode_utf16()
            .collect();
        let re_obj = if let Some(oh) = arg0.as_object()
            && matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::RegExp(_))
        {
            oh
        } else {
            let pat: Vec<u16> = ops::to_string_lossy(&self.ctx.heap, arg0)
                .encode_utf16()
                .collect();
            let v = self.new_regexp_val(&pat, "", stop_depth)?;
            let Some(oh) = v.as_object() else {
                return Ok(Value::from_int32(-1));
            };
            oh
        };
        Ok(
            match self.exec_regexp_obj(re_obj, &input_units, false, stop_depth)? {
                Some(m) => Value::from_f64(m.start as f64),
                None => Value::from_int32(-1),
            },
        )
    }

    fn eval_source(&mut self, source: &str, stop_depth: usize) -> Result<Value, VmError> {
        let Some(compiler) = self
            .ctx
            .modern_mut()
            .ok_or(VmError::InvalidBytecode)?
            .eval_compiler
            .clone()
        else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "compilador deshabilitado",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let module = match compiler(source) {
            Ok(m) => m,
            Err(msg) => {
                self.throw_new_error(JsErrorKind::SyntaxError, &msg, stop_depth)?;
                return Ok(Value::UNDEFINED);
            }
        };
        if self.ctx.active_native_depth >= self.ctx.max_native_depth {
            return Err(VmError::StackOverflow);
        }
        let budget = self.budget;
        let scope = self.root_runner_state(Value::UNDEFINED, &[]);
        let prev_depth = self.ctx.active_call_depth;
        let prev_native_depth = self.ctx.active_native_depth;
        let prev_budget = self.ctx.active_budget;
        self.ctx.active_call_depth = prev_depth + self.frames.len();
        self.ctx.active_native_depth = prev_native_depth + 1;
        self.ctx.active_budget = Some(budget);
        let guard = crate::HostCallGuard {
            ctx: self.ctx,
            scope,
            prev_depth,
            prev_native_depth,
            prev_budget,
            budget_out: &mut self.budget,
        };
        let res = crate::execute_module(guard.ctx, module, budget);
        drop(guard);
        match res {
            Ok(v) => Ok(v),
            Err(VmError::UncaughtException { name, message, .. }) => {
                if let Some(exc) = self.take_last_thrown() {
                    self.unwind(exc, stop_depth)?;
                } else {
                    let kind = match name.as_str() {
                        "TypeError" => JsErrorKind::TypeError,
                        "RangeError" => JsErrorKind::RangeError,
                        "SyntaxError" => JsErrorKind::SyntaxError,
                        "ReferenceError" => JsErrorKind::ReferenceError,
                        "EvalError" => JsErrorKind::EvalError,
                        "URIError" => JsErrorKind::URIError,
                        _ => JsErrorKind::Error,
                    };
                    self.throw_new_error(kind, &message, stop_depth)?;
                }
                Ok(Value::UNDEFINED)
            }
            Err(e) => Err(e),
        }
    }

    fn function_ctor(&mut self, args: &[Value], stop_depth: usize) -> Result<Value, VmError> {
        let mut src = String::from("(function anonymous(");
        if args.len() > 1 {
            for (i, &p) in args[..args.len() - 1].iter().enumerate() {
                if i > 0 {
                    src.push(',');
                }
                src.push_str(&ops::to_string_lossy(&self.ctx.heap, p));
            }
        }
        src.push_str("){\n");
        if let Some(&body) = args.last() {
            src.push_str(&ops::to_string_lossy(&self.ctx.heap, body));
        }
        src.push_str("\n});");
        let fn_val = self.eval_source(&src, stop_depth)?;
        if let Some(fh) = fn_val.as_object() {
            let default_proto = self.ctx.intrinsics.function_proto;
            let proto = self.get_proto_from_new_target(self.native_new_target, default_proto)?;
            if proto != default_proto {
                self.ctx.heap.set_prototype(fh, Some(proto))?;
            }
        }
        Ok(fn_val)
    }

    fn final_reg_register(
        &mut self,
        this_val: Value,
        target_v: Value,
        held: Value,
        token_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let Some(target) = target_v.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "FinalizationRegistry.register requiere objeto objetivo",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let unregister_token = if token_v.is_undefined() {
            None
        } else {
            let Some(tok) = token_v.as_object() else {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "unregisterToken debe ser objeto o undefined",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            };
            Some(tok)
        };
        if let ObjectKind::FinalizationRegistry(fr) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
            fr.entries.push(negu_gc::FinalizationEntry {
                target,
                held_value: held,
                unregister_token,
            });
        } else {
            return Err(VmError::TypeError);
        }
        Ok(Value::UNDEFINED)
    }

    fn final_reg_unregister(
        &mut self,
        this_val: Value,
        token_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let Some(tok) = token_v.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "FinalizationRegistry.unregister requiere objeto token",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let removed = if let ObjectKind::FinalizationRegistry(fr) =
            &mut self.ctx.heap.get_object_mut(oh)?.kind
        {
            let before = fr.entries.len();
            fr.entries.retain(|e| e.unregister_token != Some(tok));
            fr.entries.len() != before
        } else {
            return Err(VmError::TypeError);
        };
        Ok(Value::from_bool(removed))
    }

    fn sab_ctor(&mut self, len_val: Value, stop_depth: usize) -> Result<Value, VmError> {
        let n = ops::to_number(&self.ctx.heap, len_val);
        if n < 0.0 || n.is_infinite() {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "longitud de SharedArrayBuffer inválida",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let len = if n.is_nan() { 0 } else { n as usize };
        let proto = self.get_proto_from_new_target(
            self.native_new_target,
            self.ctx.intrinsics.modern()?.shared_array_buffer_proto,
        )?;
        let sab = self
            .ctx
            .heap
            .alloc_shared_array_buffer(Some(proto), len, &roots!(self))?;
        Ok(Value::from_object(sab))
    }

    fn sab_slice(
        &mut self,
        this_val: Value,
        start_v: Value,
        end_v: Value,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let bytes: Vec<u8> = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::SharedArrayBuffer(b) => b
                .iter()
                .map(|a| a.load(core::sync::atomic::Ordering::SeqCst))
                .collect(),
            _ => return Err(VmError::TypeError),
        };
        let len = bytes.len() as i64;
        let norm = |v: Value, default: i64| -> usize {
            if v.is_undefined() {
                default as usize
            } else {
                let mut i = ops::to_number(&self.ctx.heap, v) as i64;
                if i < 0 {
                    i += len;
                }
                i.clamp(0, len) as usize
            }
        };
        let s = norm(start_v, 0);
        let e = norm(end_v, len).max(s);
        let new_sab = self.ctx.heap.alloc_shared_array_buffer(
            Some(self.ctx.intrinsics.modern()?.shared_array_buffer_proto),
            e - s,
            &roots!(self),
        )?;
        if let ObjectKind::SharedArrayBuffer(dst) = &self.ctx.heap.get_object(new_sab)?.kind {
            for (slot, &b) in dst.iter().zip(bytes[s..e].iter()) {
                slot.store(b, core::sync::atomic::Ordering::SeqCst);
            }
        }
        Ok(Value::from_object(new_sab))
    }

    fn atomics_validate(
        &mut self,
        ta_v: Value,
        idx_v: Value,
        require_shared: bool,
        stop_depth: usize,
    ) -> Result<Option<(ObjectHandle, TypedArrayKind, usize)>, VmError> {
        let Some(oh) = ta_v.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Atomics requiere un TypedArray entero",
                stop_depth,
            )?;
            return Ok(None);
        };
        let (buf, kind, byte_offset, length) = match &self.ctx.heap.get_object(oh)?.kind {
            ObjectKind::TypedArray(ta) => (ta.buffer, ta.kind, ta.byte_offset, ta.length),
            _ => {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Atomics requiere un TypedArray entero",
                    stop_depth,
                )?;
                return Ok(None);
            }
        };
        if matches!(
            kind,
            TypedArrayKind::Uint8Clamped
                | TypedArrayKind::Float32
                | TypedArrayKind::Float64
                | TypedArrayKind::BigInt64
                | TypedArrayKind::BigUint64
        ) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Atomics no soporta Float/Uint8Clamped",
                stop_depth,
            )?;
            return Ok(None);
        }
        let is_shared = matches!(
            self.ctx.heap.get_object(buf)?.kind,
            ObjectKind::SharedArrayBuffer(_)
        );
        if require_shared && !is_shared {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Atomics requiere un SharedArrayBuffer",
                stop_depth,
            )?;
            return Ok(None);
        }
        let idx_f = ops::to_number(&self.ctx.heap, idx_v);
        if idx_f < 0.0 || idx_f as usize >= length {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "índice Atomics fuera de rango",
                stop_depth,
            )?;
            return Ok(None);
        }
        Ok(Some((
            buf,
            kind,
            byte_offset + (idx_f as usize) * kind.byte_width(),
        )))
    }

    fn atomics_read_i64(
        &self,
        buf: ObjectHandle,
        kind: TypedArrayKind,
        start: usize,
    ) -> Result<i64, VmError> {
        let w = kind.byte_width();
        let mut tmp = [0u8; 8];
        match &self.ctx.heap.get_object(buf)?.kind {
            ObjectKind::SharedArrayBuffer(b) => {
                for (i, slot) in tmp[..w].iter_mut().enumerate() {
                    *slot = b[start + i].load(core::sync::atomic::Ordering::SeqCst);
                }
            }
            ObjectKind::ArrayBuffer(b) => tmp[..w].copy_from_slice(&b[start..start + w]),
            _ => return Err(VmError::TypeError),
        }
        Ok(match kind {
            TypedArrayKind::Int8 => tmp[0] as i8 as i64,
            TypedArrayKind::Uint8 => tmp[0] as i64,
            TypedArrayKind::Int16 => i16::from_le_bytes([tmp[0], tmp[1]]) as i64,
            TypedArrayKind::Uint16 => u16::from_le_bytes([tmp[0], tmp[1]]) as i64,
            TypedArrayKind::Int32 => i32::from_le_bytes([tmp[0], tmp[1], tmp[2], tmp[3]]) as i64,
            TypedArrayKind::Uint32 => u32::from_le_bytes([tmp[0], tmp[1], tmp[2], tmp[3]]) as i64,
            _ => 0,
        })
    }

    fn atomics_write_i64(
        &mut self,
        buf: ObjectHandle,
        kind: TypedArrayKind,
        start: usize,
        val: i64,
    ) -> Result<(), VmError> {
        let w = kind.byte_width();
        let tmp = (val as u64).to_le_bytes();
        match &mut self.ctx.heap.get_object_mut(buf)?.kind {
            ObjectKind::SharedArrayBuffer(b) => {
                for (i, &byte) in tmp[..w].iter().enumerate() {
                    b[start + i].store(byte, core::sync::atomic::Ordering::SeqCst);
                }
            }
            ObjectKind::ArrayBuffer(b) => b[start..start + w].copy_from_slice(&tmp[..w]),
            _ => return Err(VmError::TypeError),
        }
        Ok(())
    }

    fn atomics_load(
        &mut self,
        ta_v: Value,
        idx_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some((buf, kind, start)) = self.atomics_validate(ta_v, idx_v, false, stop_depth)?
        else {
            return Ok(Value::UNDEFINED);
        };
        Ok(Value::from_f64(
            self.atomics_read_i64(buf, kind, start)? as f64
        ))
    }

    fn atomics_store(
        &mut self,
        ta_v: Value,
        idx_v: Value,
        val_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some((buf, kind, start)) = self.atomics_validate(ta_v, idx_v, false, stop_depth)?
        else {
            return Ok(Value::UNDEFINED);
        };
        let v = negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, val_v)) as i64;
        self.atomics_write_i64(buf, kind, start, v)?;
        Ok(Value::from_f64(v as f64))
    }

    fn atomics_rmw(
        &mut self,
        id: NativeFnId,
        ta_v: Value,
        idx_v: Value,
        val_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some((buf, kind, start)) = self.atomics_validate(ta_v, idx_v, false, stop_depth)?
        else {
            return Ok(Value::UNDEFINED);
        };
        let old = self.atomics_read_i64(buf, kind, start)?;
        let arg = negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, val_v)) as i64;
        let next = match id {
            native::ATOMICS_ADD => old.wrapping_add(arg),
            native::ATOMICS_SUB => old.wrapping_sub(arg),
            native::ATOMICS_AND => old & arg,
            native::ATOMICS_OR => old | arg,
            native::ATOMICS_XOR => old ^ arg,
            _ => arg,
        };
        self.atomics_write_i64(buf, kind, start, next)?;
        Ok(Value::from_f64(old as f64))
    }

    fn atomics_cmpxchg(
        &mut self,
        ta_v: Value,
        idx_v: Value,
        expected_v: Value,
        replacement_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some((buf, kind, start)) = self.atomics_validate(ta_v, idx_v, false, stop_depth)?
        else {
            return Ok(Value::UNDEFINED);
        };
        let old = self.atomics_read_i64(buf, kind, start)?;
        let expected =
            negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, expected_v)) as i64;
        let replacement =
            negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, replacement_v)) as i64;
        let old_cmp = match kind {
            TypedArrayKind::Int8 => old as i8 as i64,
            TypedArrayKind::Uint8 => old as u8 as i64,
            TypedArrayKind::Int16 => old as i16 as i64,
            TypedArrayKind::Uint16 => old as u16 as i64,
            TypedArrayKind::Int32 => old as i32 as i64,
            TypedArrayKind::Uint32 => old as u32 as i64,
            _ => old,
        };
        let exp_cmp = match kind {
            TypedArrayKind::Int8 => expected as i8 as i64,
            TypedArrayKind::Uint8 => expected as u8 as i64,
            TypedArrayKind::Int16 => expected as i16 as i64,
            TypedArrayKind::Uint16 => expected as u16 as i64,
            TypedArrayKind::Int32 => expected as i32 as i64,
            TypedArrayKind::Uint32 => expected as u32 as i64,
            _ => expected,
        };
        if old_cmp == exp_cmp {
            self.atomics_write_i64(buf, kind, start, replacement)?;
        }
        Ok(Value::from_f64(old as f64))
    }

    fn atomics_wait(
        &mut self,
        ta_v: Value,
        idx_v: Value,
        expected_v: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some((buf, kind, start)) = self.atomics_validate(ta_v, idx_v, true, stop_depth)? else {
            return Ok(Value::UNDEFINED);
        };
        if kind != TypedArrayKind::Int32 {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Atomics.wait requiere Int32Array",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let cur = self.atomics_read_i64(buf, kind, start)? as i32;
        let expected = negu_runtime::to_int32_bits(ops::to_number(&self.ctx.heap, expected_v));
        let label = if cur != expected {
            "not-equal"
        } else {
            "timed-out"
        };
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(label, &roots!(self))?,
        ))
    }
}

fn arg1_bool(v: Value) -> bool {
    v.to_bool_primitive().unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_replacement_utf16(
    rep: &[u16],
    input: &[u16],
    abs_start: usize,
    abs_end: usize,
    captures: &[Option<(usize, usize)>],
    capture_offset: usize,
    groups: &[(String, Option<(usize, usize)>)],
    out: &mut Vec<u16>,
) {
    let n_caps = captures.len().saturating_sub(1);
    let mut i = 0;
    while i < rep.len() {
        if rep[i] != b'$' as u16 || i + 1 >= rep.len() {
            out.push(rep[i]);
            i += 1;
            continue;
        }
        let next = rep[i + 1];
        if next == b'$' as u16 {
            out.push(b'$' as u16);
            i += 2;
        } else if next == b'&' as u16 {
            out.extend_from_slice(&input[abs_start..abs_end]);
            i += 2;
        } else if next == b'`' as u16 {
            out.extend_from_slice(&input[..abs_start]);
            i += 2;
        } else if next == b'\'' as u16 {
            out.extend_from_slice(&input[abs_end..]);
            i += 2;
        } else if next >= b'0' as u16 && next <= b'9' as u16 {
            let d1 = (next - b'0' as u16) as usize;
            let two = if i + 2 < rep.len() && rep[i + 2] >= b'0' as u16 && rep[i + 2] <= b'9' as u16
            {
                Some(d1 * 10 + (rep[i + 2] - b'0' as u16) as usize)
            } else {
                None
            };
            if let Some(nn) = two
                && nn >= 1
                && nn <= n_caps
            {
                if let Some((s, e)) = captures[nn] {
                    out.extend_from_slice(&input[capture_offset + s..capture_offset + e]);
                }
                i += 3;
            } else if d1 >= 1 && d1 <= n_caps {
                if let Some((s, e)) = captures[d1] {
                    out.extend_from_slice(&input[capture_offset + s..capture_offset + e]);
                }
                i += 2;
            } else {
                out.push(b'$' as u16);
                i += 1;
            }
        } else if next == b'<' as u16 && !groups.is_empty() {
            if let Some(rel_end) = rep[i + 2..].iter().position(|&c| c == b'>' as u16) {
                let name = String::from_utf16_lossy(&rep[i + 2..i + 2 + rel_end]);
                if let Some((_, span)) = groups.iter().find(|(k, _)| k == &name) {
                    if let Some((s, e)) = span {
                        out.extend_from_slice(&input[capture_offset + *s..capture_offset + *e]);
                    }
                    i += 3 + rel_end;
                    continue;
                }
            }
            out.push(b'$' as u16);
            i += 1;
        } else {
            out.push(b'$' as u16);
            i += 1;
        }
    }
}

struct JsonStringifyState {
    replacer_fn: Option<Value>,
    prop_list: Option<Vec<String>>,
    gap: String,
    indent: String,
    stack: Vec<ObjectHandle>,
}

impl<'a, const NANO: bool> Runner<'a, NANO> {
    pub(crate) fn json_stringify_full(
        &mut self,
        value: Value,
        replacer: Value,
        space: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let mut replacer_fn = None;
        let mut prop_list = None;
        if let Some(roh) = replacer.as_object() {
            let kind_is_fn = matches!(
                self.ctx.heap.get_object(roh)?.kind,
                ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
            );
            if kind_is_fn {
                replacer_fn = Some(replacer);
            } else if let Ok(len) = self.ctx.heap.array_len(roh) {
                let mut list = Vec::new();
                for i in 0..len {
                    let item = self.ctx.heap.array_get(roh, i)?;
                    if item.is_string() || item.is_number() {
                        let k = ops::to_string_lossy(&self.ctx.heap, item);
                        if !list.contains(&k) {
                            list.push(k);
                        }
                    } else if let Some(io) = item.as_object()
                        && matches!(
                            self.ctx.heap.get_object(io)?.kind,
                            ObjectKind::PrimitiveWrapper(_)
                        )
                    {
                        let k = ops::to_string_lossy(&self.ctx.heap, item);
                        if !list.contains(&k) {
                            list.push(k);
                        }
                    }
                }
                prop_list = Some(list);
            }
        }
        let sp_prim = if let Some(so) = space.as_object() {
            if let ObjectKind::PrimitiveWrapper(inner) = self.ctx.heap.get_object(so)?.kind {
                inner
            } else {
                space
            }
        } else {
            space
        };
        let gap = if sp_prim.is_number() {
            let n = ops::to_number(&self.ctx.heap, sp_prim);
            let count = if n.is_nan() || n <= 0.0 {
                0
            } else {
                (n as usize).min(10)
            };
            " ".repeat(count)
        } else if sp_prim.is_string() {
            let s = ops::to_string_lossy(&self.ctx.heap, sp_prim);
            let u: Vec<u16> = s.encode_utf16().take(10).collect();
            String::from_utf16_lossy(&u)
        } else {
            String::new()
        };
        let holder = self
            .ctx
            .heap
            .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(holder));
        self.ctx.roots.push(value);
        if let Some(rf) = replacer_fn {
            self.ctx.roots.push(rf);
        }
        self.ctx.heap.set_property(
            holder,
            negu_runtime::atom::well_known::EMPTY,
            value,
            &roots!(self),
        )?;
        let mut state = JsonStringifyState {
            replacer_fn,
            prop_list,
            gap,
            indent: String::new(),
            stack: Vec::new(),
        };
        let res = self.json_serialize_val(&mut state, holder, "", value, stop_depth);
        self.ctx.roots.close_scope(scope);
        match res? {
            Some(s) => Ok(Value::from_string(
                self.ctx.heap.alloc_str(&s, &roots!(self))?,
            )),
            None => Ok(Value::UNDEFINED),
        }
    }

    fn json_serialize_val(
        &mut self,
        state: &mut JsonStringifyState,
        holder: ObjectHandle,
        key: &str,
        mut val: Value,
        stop_depth: usize,
    ) -> Result<Option<String>, VmError> {
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(holder));
        self.ctx.roots.push(val);
        let res = (|| -> Result<Option<String>, VmError> {
            self.check_interrupt()?;
            if self.budget == 0 {
                return Err(VmError::BudgetExceeded);
            }
            self.budget -= 1;
            if val.is_object() {
                let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                let a_to_json = self.ctx.atoms.intern_str("toJSON");
                let tj = self.read_prop_value(val, a_to_json, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(None);
                }
                if let Some(tjo) = tj.as_object()
                    && matches!(
                        self.ctx.heap.get_object(tjo)?.kind,
                        ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
                    )
                {
                    self.ctx.roots.push(tj);
                    let key_s = self.ctx.heap.alloc_str(key, &roots!(self))?;
                    self.ctx.roots.push(Value::from_string(key_s));
                    let r = self.invoke_callback(tj, val, &[Value::from_string(key_s)]);
                    val = self.handle_callback_err(r, stop_depth)?;
                    self.ctx.roots.push(val);
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(None);
                    }
                }
            }
            if let Some(rep_fn) = state.replacer_fn {
                let key_s = self.ctx.heap.alloc_str(key, &roots!(self))?;
                self.ctx.roots.push(Value::from_string(key_s));
                val = self.invoke_callback(
                    rep_fn,
                    Value::from_object(holder),
                    &[Value::from_string(key_s), val],
                )?;
                self.ctx.roots.push(val);
            }
            self.json_serialize_val_inner(state, val, stop_depth)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn json_serialize_val_inner(
        &mut self,
        state: &mut JsonStringifyState,
        mut val: Value,
        stop_depth: usize,
    ) -> Result<Option<String>, VmError> {
        if let Some(oh) = val.as_object()
            && let ObjectKind::PrimitiveWrapper(inner) = self.ctx.heap.get_object(oh)?.kind
        {
            if inner.is_number() {
                val = Value::from_f64(ops::to_number(&self.ctx.heap, val));
            } else if inner.is_string() {
                val =
                    Value::from_string(ops::to_js_string(&mut self.ctx.heap, val, &roots!(self))?);
            } else {
                val = inner;
            }
        }
        if val.is_null() {
            return Ok(Some(String::from("null")));
        }
        if let Some(b) = val.as_bool() {
            return Ok(Some(String::from(if b { "true" } else { "false" })));
        }
        if let Some(n) = val.as_number() {
            return Ok(Some(if n.is_finite() {
                negu_runtime::format_number_js(n)
            } else {
                String::from("null")
            }));
        }
        if val.is_bigint() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Do not know how to serialize a BigInt",
                stop_depth,
            )?;
            return Ok(Some(String::new()));
        }
        if let Some(sh) = val.as_string() {
            let s = self.ctx.heap.get_string(sh)?;
            let mut out = String::new();
            negu_builtins::json::push_escaped_str(&mut out, &s.to_utf8_lossy());
            return Ok(Some(out));
        }
        let Some(oh) = val.as_object() else {
            return Ok(None);
        };
        let is_callable = matches!(
            self.ctx.heap.get_object(oh)?.kind,
            ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
        );
        if is_callable {
            return Ok(None);
        }
        if state.stack.contains(&oh) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Converting circular structure to JSON",
                stop_depth,
            )?;
            return Ok(Some(String::new()));
        }
        if state.stack.len() >= 256 {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "JSON stringify depth exceeded",
                stop_depth,
            )?;
            return Ok(Some(String::new()));
        }
        let is_array = self.ctx.heap.array_len(oh).is_ok();
        let is_proxy_revoked = matches!(
            self.ctx.heap.get_object(oh)?.kind,
            ObjectKind::Proxy { revoked: true, .. }
        );
        if is_proxy_revoked {
            self.throw_new_error(JsErrorKind::TypeError, "Proxy revocado", stop_depth)?;
            return Ok(Some(String::new()));
        }
        state.stack.push(oh);
        let stepback = state.indent.clone();
        state.indent.push_str(&state.gap);
        let out = if is_array {
            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
            let len = self.ctx.heap.array_len(oh)?;
            let mut parts = Vec::with_capacity(len);
            for i in 0..len {
                let idx_s = alloc::format!("{i}");
                let idx_atom = self.ctx.atoms.intern_str(&idx_s);
                let elem = if self.ctx.heap.has_own_property(oh, idx_atom)? || self.is_proxy(oh) {
                    let v = self.read_prop_value(Value::from_object(oh), idx_atom, stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        state.indent = stepback;
                        state.stack.pop();
                        return Ok(None);
                    }
                    v
                } else {
                    self.ctx.heap.array_get(oh, i).unwrap_or(Value::UNDEFINED)
                };
                let serialized = self.json_serialize_val(state, oh, &idx_s, elem, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    state.indent = stepback;
                    state.stack.pop();
                    return Ok(None);
                }
                parts.push(serialized.unwrap_or_else(|| String::from("null")));
            }
            if parts.is_empty() {
                String::from("[]")
            } else if state.gap.is_empty() {
                alloc::format!("[{}]", parts.join(","))
            } else {
                let sep = alloc::format!(",\n{}", state.indent);
                alloc::format!("[\n{}{}\n{}]", state.indent, parts.join(&sep), stepback)
            }
        } else {
            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
            let keys: Vec<String> = if let Some(list) = &state.prop_list {
                list.clone()
            } else if self.is_proxy(oh) {
                let r = self.proxy_own_keys(oh, stop_depth);
                let arr_v = self.handle_callback_err(r, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    state.indent = stepback;
                    state.stack.pop();
                    return Ok(None);
                }
                let mut out_keys = Vec::new();
                if let Some(ah) = arr_v.as_object()
                    && let Ok(len) = self.ctx.heap.array_len(ah)
                {
                    for i in 0..len {
                        let kv = self.ctx.heap.array_get(ah, i).unwrap_or(Value::UNDEFINED);
                        if kv.is_string() {
                            out_keys.push(ops::to_string_lossy(&self.ctx.heap, kv));
                        }
                    }
                }
                out_keys
            } else {
                self.ctx
                    .heap
                    .own_enumerable_keys(oh, &self.ctx.atoms)?
                    .into_iter()
                    .filter(|&a| {
                        !self.ctx.atoms.is_symbol_atom(a) && !self.ctx.atoms.is_private_atom(a)
                    })
                    .filter_map(|a| self.ctx.atoms.get_utf8_lossy(a))
                    .collect()
            };
            let mut parts = Vec::new();
            for k in keys {
                let k_atom = self.ctx.atoms.intern_str(&k);
                let prop_v = self.read_prop_value(Value::from_object(oh), k_atom, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    state.indent = stepback;
                    state.stack.pop();
                    return Ok(None);
                }
                if let Some(v_str) = self.json_serialize_val(state, oh, &k, prop_v, stop_depth)? {
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        state.indent = stepback;
                        state.stack.pop();
                        return Ok(None);
                    }
                    let mut entry = String::new();
                    negu_builtins::json::push_escaped_str(&mut entry, &k);
                    if state.gap.is_empty() {
                        entry.push(':');
                    } else {
                        entry.push_str(": ");
                    }
                    entry.push_str(&v_str);
                    parts.push(entry);
                }
            }
            if parts.is_empty() {
                String::from("{}")
            } else if state.gap.is_empty() {
                alloc::format!("{{{}}}", parts.join(","))
            } else {
                let sep = alloc::format!(",\n{}", state.indent);
                alloc::format!("{{\n{}{}\n{}}}", state.indent, parts.join(&sep), stepback)
            }
        };
        state.indent = stepback;
        state.stack.pop();
        Ok(Some(out))
    }

    fn date_from_fields(&self, args: &[Value]) -> f64 {
        let mut y = ops::to_number(&self.ctx.heap, args.first().copied().unwrap_or(Value::NAN));
        let m = ops::to_number(
            &self.ctx.heap,
            args.get(1).copied().unwrap_or(Value::from_int32(0)),
        );
        let dt = ops::to_number(
            &self.ctx.heap,
            args.get(2).copied().unwrap_or(Value::from_int32(1)),
        );
        let h = ops::to_number(
            &self.ctx.heap,
            args.get(3).copied().unwrap_or(Value::from_int32(0)),
        );
        let min = ops::to_number(
            &self.ctx.heap,
            args.get(4).copied().unwrap_or(Value::from_int32(0)),
        );
        let sec = ops::to_number(
            &self.ctx.heap,
            args.get(5).copied().unwrap_or(Value::from_int32(0)),
        );
        let ms = ops::to_number(
            &self.ctx.heap,
            args.get(6).copied().unwrap_or(Value::from_int32(0)),
        );
        if y.is_finite() {
            let yi = negu_builtins::math::trunc(y);
            if (0.0..=99.0).contains(&yi) {
                y = 1900.0 + yi;
            }
        }
        negu_builtins::date::time_clip(negu_builtins::date::make_date(
            negu_builtins::date::make_day(y, m, dt),
            negu_builtins::date::make_time(h, min, sec, ms),
        ))
    }

    fn date_read_ms_opt(&self, this_val: Value) -> Option<f64> {
        let oh = this_val.as_object()?;
        let date_proto = self.ctx.intrinsics.modern().ok()?.date_proto;
        if !self.ctx.heap.instance_of(oh, date_proto).unwrap_or(false) {
            return None;
        }
        match self.ctx.heap.get_object(oh).ok()?.kind {
            ObjectKind::PrimitiveWrapper(v) => Some(v.as_number().unwrap_or(f64::NAN)),
            _ => None,
        }
    }

    fn date_ctor(&mut self, args: &[Value], is_construct: bool) -> Result<Value, VmError> {
        if !is_construct {
            let s =
                negu_builtins::date::to_string(negu_builtins::date::time_clip(self.ctx.now_ms()));
            return Ok(Value::from_string(
                self.ctx.heap.alloc_str(&s, &roots!(self))?,
            ));
        }
        let ms = match args.len() {
            0 => negu_builtins::date::time_clip(self.ctx.now_ms()),
            1 => {
                let v = args[0];
                if let Some(d_ms) = self.date_read_ms_opt(v) {
                    negu_builtins::date::time_clip(d_ms)
                } else if v.is_string() {
                    let s = ops::to_string_lossy(&self.ctx.heap, v);
                    negu_builtins::date::parse_date_str(&s)
                } else {
                    negu_builtins::date::time_clip(ops::to_number(&self.ctx.heap, v))
                }
            }
            _ => self.date_from_fields(args),
        };
        let date_proto = self.get_proto_from_new_target(
            self.native_new_target,
            self.ctx.intrinsics.modern()?.date_proto,
        )?;
        let obj = self.ctx.heap.alloc_primitive_wrapper(
            Some(date_proto),
            Value::from_f64(ms),
            &roots!(self),
        )?;
        Ok(Value::from_object(obj))
    }

    fn date_get_ms(&mut self, this_val: Value, stop_depth: usize) -> Result<Value, VmError> {
        match self.date_read_ms_opt(this_val) {
            Some(ms) => Ok(Value::from_f64(ms)),
            None => {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "this is not a Date object",
                    stop_depth,
                )?;
                Ok(Value::UNDEFINED)
            }
        }
    }

    fn date_set_ms_raw(
        &mut self,
        this_val: Value,
        arg0: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a Date object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        if self.date_read_ms_opt(this_val).is_none() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a Date object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        let num = self.coerce_number_opt(arg0, stop_depth);
        self.ctx.roots.close_scope(scope);
        let Some(raw) = num? else {
            return Ok(Value::UNDEFINED);
        };
        let next = negu_builtins::date::time_clip(raw);
        if let ObjectKind::PrimitiveWrapper(slot) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
            *slot = Value::from_f64(next);
        }
        Ok(Value::from_f64(next))
    }

    fn date_part(
        &mut self,
        this_val: Value,
        which: u8,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let ms = self
            .date_get_ms(this_val, stop_depth)?
            .as_number()
            .unwrap_or(f64::NAN);
        let Some(p) = negu_builtins::date::decompose(ms) else {
            return Ok(Value::NAN);
        };
        let n = match which {
            0 => p.year as f64,
            1 => p.month as f64,
            2 => p.date as f64,
            3 => p.day as f64,
            4 => p.hour as f64,
            5 => p.minute as f64,
            6 => p.second as f64,
            _ => p.ms as f64,
        };
        Ok(Value::from_f64(n))
    }

    fn date_set_parts(
        &mut self,
        this_val: Value,
        args: &[Value],
        kind: u8,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = this_val.as_object() else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a Date object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let Some(cur_ms) = self.date_read_ms_opt(this_val) else {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "this is not a Date object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        };
        let max_args = match kind {
            0 => 3usize,
            1 => 2,
            2 => 1,
            3 => 4,
            4 => 3,
            5 => 2,
            _ => 1,
        };
        let count = args.len().min(max_args);
        let mut coerced = [0.0f64; 4];
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        for &a in args.iter().take(count) {
            self.ctx.roots.push(a);
        }
        for (i, &a) in args.iter().take(count).enumerate() {
            match self.coerce_number_opt(a, stop_depth) {
                Ok(Some(n)) => coerced[i] = n,
                Ok(None) => {
                    self.ctx.roots.close_scope(scope);
                    return Ok(Value::UNDEFINED);
                }
                Err(e) => {
                    self.ctx.roots.close_scope(scope);
                    return Err(e);
                }
            }
        }
        self.ctx.roots.close_scope(scope);
        if count == 0 || (kind != 0 && cur_ms.is_nan()) {
            if let ObjectKind::PrimitiveWrapper(slot) = &mut self.ctx.heap.get_object_mut(oh)?.kind
            {
                *slot = Value::NAN;
            }
            return Ok(Value::NAN);
        }
        let parts = negu_builtins::date::decompose(cur_ms);
        let mut y = parts.map(|p| p.year as f64).unwrap_or(f64::NAN);
        let mut m = parts.map(|p| p.month as f64).unwrap_or(0.0);
        let mut dt = parts.map(|p| p.date as f64).unwrap_or(1.0);
        let mut h = parts.map(|p| p.hour as f64).unwrap_or(0.0);
        let mut min = parts.map(|p| p.minute as f64).unwrap_or(0.0);
        let mut sec = parts.map(|p| p.second as f64).unwrap_or(0.0);
        let mut ms = parts.map(|p| p.ms as f64).unwrap_or(0.0);
        let arg = |i: usize| (i < count).then(|| coerced[i]);
        match kind {
            0 => {
                if y.is_nan() {
                    y = 1970.0;
                }
                if let Some(v) = arg(0) {
                    y = v;
                }
                if let Some(v) = arg(1) {
                    m = v;
                }
                if let Some(v) = arg(2) {
                    dt = v;
                }
            }
            1 => {
                if let Some(v) = arg(0) {
                    m = v;
                }
                if let Some(v) = arg(1) {
                    dt = v;
                }
            }
            2 => {
                if let Some(v) = arg(0) {
                    dt = v;
                }
            }
            3 => {
                if let Some(v) = arg(0) {
                    h = v;
                }
                if let Some(v) = arg(1) {
                    min = v;
                }
                if let Some(v) = arg(2) {
                    sec = v;
                }
                if let Some(v) = arg(3) {
                    ms = v;
                }
            }
            4 => {
                if let Some(v) = arg(0) {
                    min = v;
                }
                if let Some(v) = arg(1) {
                    sec = v;
                }
                if let Some(v) = arg(2) {
                    ms = v;
                }
            }
            5 => {
                if let Some(v) = arg(0) {
                    sec = v;
                }
                if let Some(v) = arg(1) {
                    ms = v;
                }
            }
            _ => {
                if let Some(v) = arg(0) {
                    ms = v;
                }
            }
        }
        let next = negu_builtins::date::time_clip(negu_builtins::date::make_date(
            negu_builtins::date::make_day(y, m, dt),
            negu_builtins::date::make_time(h, min, sec, ms),
        ));
        if let ObjectKind::PrimitiveWrapper(slot) = &mut self.ctx.heap.get_object_mut(oh)?.kind {
            *slot = Value::from_f64(next);
        }
        Ok(Value::from_f64(next))
    }

    fn map_iterator(&mut self, source: Value, mapper: Value) -> Result<Value, VmError> {
        if !source.is_object() || !crate::async_mod::is_callable(self.ctx, mapper) {
            return Err(VmError::TypeError);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(source);
        self.ctx.roots.push(mapper);
        let result = (|| {
            let next_atom = self.ctx.atoms.intern_str("next");
            let next = self.read_prop_value(source, next_atom, self.frames.len())?;
            self.ctx.roots.push(next);
            let iter = self.alloc_array_iter(source, 4)?;
            self.ctx.roots.push(iter);
            let obj = iter.as_object().ok_or(VmError::TypeError)?;
            for (key, val) in [("\0mapper", mapper), ("\0sourceNext", next)] {
                let atom = self.ctx.atoms.intern_str(key);
                self.ctx.heap.set_property_attrs(
                    obj,
                    atom,
                    val,
                    PropertyAttrs::NON_ENUM,
                    &roots!(self),
                )?;
            }
            Ok(iter)
        })();
        self.ctx.roots.close_scope(scope);
        result
    }

    fn alloc_array_iter(&mut self, target: Value, kind: i32) -> Result<Value, VmError> {
        if target.is_null() || target.is_undefined() {
            return Err(VmError::TypeError);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(target);
        let iter = match self.ctx.heap.alloc_ordinary(
            Some(self.ctx.intrinsics.modern()?.iterator_proto),
            &roots!(self),
        ) {
            Ok(h) => h,
            Err(e) => {
                self.ctx.roots.close_scope(scope);
                return Err(VmError::from(e));
            }
        };
        self.ctx.roots.push(Value::from_object(iter));
        let res = (|| -> Result<Value, VmError> {
            let a_arr = self.ctx.atoms.intern_str("\0arr");
            let a_idx = self.ctx.atoms.intern_str("\0idx");
            let a_kind = self.ctx.atoms.intern_str("\0kind");
            let a_next = self.ctx.atoms.intern_str("next");
            let a_iter = self
                .ctx
                .atoms
                .intern_symbol(negu_builtins::layer2::sym::ITERATOR);
            self.ctx.heap.set_property_attrs(
                iter,
                a_arr,
                target,
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_idx,
                Value::from_int32(0),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_kind,
                Value::from_int32(kind),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            let next_fn = self.ctx.heap.alloc_function(
                Some(self.ctx.intrinsics.function_proto),
                a_next,
                0,
                negu_gc::FunctionTarget::Native(native::ARRAY_ITER_NEXT),
                Vec::new(),
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_next,
                Value::from_object(next_fn),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            let self_fn = self.ctx.heap.alloc_function(
                Some(self.ctx.intrinsics.function_proto),
                a_iter,
                0,
                negu_gc::FunctionTarget::Native(native::GEN_SELF_ITER),
                Vec::new(),
                &roots!(self),
            )?;
            self.ctx.heap.set_property_attrs(
                iter,
                a_iter,
                Value::from_object(self_fn),
                PropertyAttrs::NON_ENUM,
                &roots!(self),
            )?;
            Ok(Value::from_object(iter))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn array_iter_next(&mut self, this_val: Value, stop_depth: usize) -> Result<Value, VmError> {
        let Some(ih) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let a_arr = self.ctx.atoms.intern_str("\0arr");
        let a_idx = self.ctx.atoms.intern_str("\0idx");
        let a_kind = self.ctx.atoms.intern_str("\0kind");
        let target = self.ctx.heap.get_property(ih, a_arr)?;
        let idx = ops::to_number(&self.ctx.heap, self.ctx.heap.get_property(ih, a_idx)?) as usize;
        let kind = ops::to_number(&self.ctx.heap, self.ctx.heap.get_property(ih, a_kind)?) as i32;
        let make_res = |s: &mut Self, value: Value, done: bool| -> Result<Value, VmError> {
            let scope = s.ctx.roots.open_scope();
            s.ctx.roots.push(value);
            let r = (|| -> Result<Value, VmError> {
                let obj = s
                    .ctx
                    .heap
                    .alloc_ordinary(Some(s.ctx.intrinsics.object_proto), &roots!(s))?;
                s.ctx.roots.push(Value::from_object(obj));
                let a_val = s.ctx.atoms.intern_str("value");
                let a_done = s.ctx.atoms.intern_str("done");
                s.ctx.heap.set_property(obj, a_val, value, &roots!(s))?;
                s.ctx
                    .heap
                    .set_property(obj, a_done, Value::from_bool(done), &roots!(s))?;
                Ok(Value::from_object(obj))
            })();
            s.ctx.roots.close_scope(scope);
            r
        };
        if kind == 4 {
            let Some(source) = target.as_object() else {
                return make_res(self, Value::UNDEFINED, true);
            };
            let mapper_atom = self.ctx.atoms.intern_str("\0mapper");
            let next_atom = self.ctx.atoms.intern_str("\0sourceNext");
            let mapper = self.ctx.heap.get_property(ih, mapper_atom)?;
            let next = self.ctx.heap.get_property(ih, next_atom)?;
            let scope = self.ctx.roots.open_scope();
            self.ctx.roots.push(target);
            self.ctx.roots.push(mapper);
            let result = (|| {
                self.ctx
                    .heap
                    .set_property(ih, a_arr, Value::UNDEFINED, &roots!(self))?;
                let Some(value) = self.step_custom_iter(None, source, next)? else {
                    return make_res(self, Value::UNDEFINED, true);
                };
                self.ctx.roots.push(value);
                let mapped = self.invoke_callback(
                    mapper,
                    Value::UNDEFINED,
                    &[value, Value::from_f64(idx as f64)],
                )?;
                self.ctx.roots.push(mapped);
                self.ctx.heap.set_property(
                    ih,
                    a_idx,
                    Value::from_f64(idx as f64 + 1.0),
                    &roots!(self),
                )?;
                self.ctx
                    .heap
                    .set_property(ih, a_arr, target, &roots!(self))?;
                make_res(self, mapped, false)
            })();
            self.ctx.roots.close_scope(scope);
            return result;
        }
        if kind == 3 {
            let Some(h) = target.as_object() else {
                return make_res(self, Value::UNDEFINED, true);
            };
            let input = self.ctx.atoms.intern_str("\0input");
            let sh = self
                .ctx
                .heap
                .get_property(h, input)?
                .as_string()
                .ok_or(VmError::TypeError)?;
            let units = self.ctx.heap.flatten_string(sh)?.to_utf16_vec();
            let Some(m) = self.exec_regexp_obj(h, &units, true, stop_depth)? else {
                self.ctx
                    .heap
                    .set_property(ih, a_arr, Value::UNDEFINED, &roots!(self))?;
                return make_res(self, Value::UNDEFINED, true);
            };
            if m.start == m.end {
                let unicode = if let ObjectKind::RegExp(re) = &self.ctx.heap.get_object(h)?.kind {
                    self.ctx
                        .heap
                        .get_string(re.flags)?
                        .to_utf8_lossy()
                        .contains(['u', 'v'])
                } else {
                    false
                };
                let pair = unicode
                    && matches!(
                        units.get(m.end..),
                        Some([0xd800..=0xdbff, 0xdc00..=0xdfff, ..])
                    );
                let next = m.end + if pair { 2 } else { 1 };
                let last = self.ctx.atoms.intern_str("lastIndex");
                self.ctx
                    .heap
                    .set_property(h, last, Value::from_f64(next as f64), &roots!(self))?;
            }
            let value = self.make_match_array(&units, &m, 0)?;
            return make_res(self, value, false);
        }
        let len = if let Some(toh) = target.as_object() {
            if let Ok(n) = self.ctx.heap.array_len(toh) {
                n
            } else {
                let lv = self.read_prop_value(
                    target,
                    negu_runtime::atom::well_known::LENGTH,
                    stop_depth,
                )?;
                (ops::to_number(&self.ctx.heap, lv) as i64).max(0) as usize
            }
        } else if let Some(sh) = target.as_string() {
            self.ctx.heap.string_len(sh).unwrap_or(0)
        } else {
            0
        };
        if idx >= len {
            return make_res(self, Value::UNDEFINED, true);
        }
        self.ctx.heap.set_property_attrs(
            ih,
            a_idx,
            Value::from_f64((idx + 1) as f64),
            PropertyAttrs::NON_ENUM,
            &roots!(self),
        )?;
        let val = if kind == 1 {
            Value::from_f64(idx as f64)
        } else {
            let elem =
                if let Some(toh) = target.as_object() {
                    if self.ctx.heap.array_len(toh).is_ok() {
                        let v = self.ctx.heap.array_get(toh, idx)?;
                        if v.is_hole() { Value::UNDEFINED } else { v }
                    } else {
                        let k = self.ctx.atoms.intern_str(&alloc::format!("{idx}"));
                        self.read_prop_value(target, k, stop_depth)?
                    }
                } else if let Some(sh) = target.as_string() {
                    let flat = self.ctx.heap.flatten_string(sh)?;
                    if let Some(u) = flat.char_code_at(idx) {
                        Value::from_string(self.ctx.heap.alloc_string(
                            negu_runtime::JsString::from_utf16(&[u]),
                            &roots!(self),
                        )?)
                    } else {
                        Value::UNDEFINED
                    }
                } else {
                    Value::UNDEFINED
                };
            if kind == 2 {
                let p_scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(elem);
                let pair_res = (|| {
                    let pair = self
                        .ctx
                        .heap
                        .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
                    self.ctx.roots.push(Value::from_object(pair));
                    self.ctx
                        .heap
                        .array_push(pair, Value::from_f64(idx as f64), &roots!(self))?;
                    self.ctx.heap.array_push(pair, elem, &roots!(self))?;
                    Ok::<_, VmError>(Value::from_object(pair))
                })();
                self.ctx.roots.close_scope(p_scope);
                pair_res?
            } else {
                elem
            }
        };
        make_res(self, val, false)
    }

    fn arr_flat_map(
        &mut self,
        this_val: Value,
        cb: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(arr) = this_val.as_object() else {
            return Err(VmError::TypeError);
        };
        let callable = cb.as_object().is_some_and(|fh| {
            self.is_proxy(fh)
                || matches!(
                    self.ctx.heap.get_object(fh).map(|o| &o.kind),
                    Ok(ObjectKind::Function(_) | ObjectKind::BoundFunction(_))
                )
        });
        if !callable {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "flatMap callback is not a function",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let len = self.ctx.heap.array_len(arr)?;
        let out = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(out));
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let res = (|| -> Result<Value, VmError> {
            for i in 0..len {
                let v = self.ctx.heap.array_get(arr, i)?;
                if v.is_hole() {
                    continue;
                }
                let r = self.invoke_callback(
                    cb,
                    Value::UNDEFINED,
                    &[v, Value::from_f64(i as f64), this_val],
                );
                let mapped = self.handle_callback_err(r, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(Value::UNDEFINED);
                }
                let m_scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(mapped);
                let push_res = (|| -> Result<(), VmError> {
                    if let Some(sub) = mapped.as_object()
                        && let Ok(sub_len) = self.ctx.heap.array_len(sub)
                    {
                        for j in 0..sub_len {
                            let sv = self.ctx.heap.array_get(sub, j)?;
                            if !sv.is_hole() {
                                self.ctx.heap.array_push(out, sv, &roots!(self))?;
                            }
                        }
                    } else {
                        self.ctx.heap.array_push(out, mapped, &roots!(self))?;
                    }
                    Ok(())
                })();
                self.ctx.roots.close_scope(m_scope);
                push_res?;
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn spread_iterable_into(
        &mut self,
        dst: ObjectHandle,
        src: Value,
        stop_depth: usize,
    ) -> Result<(), VmError> {
        let Some(oh) = src.as_object() else {
            self.throw_new_error(JsErrorKind::TypeError, "value is not iterable", stop_depth)?;
            return Ok(());
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(dst));
        self.ctx.roots.push(src);
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let res = (|| -> Result<(), VmError> {
            let custom = match self.try_custom_iter(src) {
                Ok(c) => c,
                Err(e) => {
                    let _ = self.handle_callback_err(Err(e), stop_depth)?;
                    return Ok(());
                }
            };
            if let Some(IterState::Custom {
                iter_obj, next_fn, ..
            }) = custom
            {
                self.ctx.roots.push(Value::from_object(iter_obj));
                self.ctx.roots.push(next_fn);
                let mut steps = 0usize;
                loop {
                    if self.budget == 0 {
                        return Err(VmError::BudgetExceeded);
                    }
                    self.budget -= 1;
                    steps = steps.wrapping_add(1);
                    if (steps & 0xFF) == 0 {
                        self.check_interrupt()?;
                    }
                    let r = self.step_custom_iter(None, iter_obj, next_fn);
                    let next = match r {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = self.handle_callback_err(Err(e), stop_depth)?;
                            return Ok(());
                        }
                    };
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(());
                    }
                    let Some(val) = next else {
                        break;
                    };
                    self.ctx.heap.array_push(dst, val, &roots!(self))?;
                }
                return Ok(());
            }
            enum Kind {
                Map(Vec<(Value, Value)>),
                Set(Vec<Value>),
                TypedArray(usize),
                NotIterable,
            }
            let kind = match &self.ctx.heap.get_object(oh)?.kind {
                ObjectKind::Map(entries) => Kind::Map(entries.as_ref().clone()),
                ObjectKind::Set(values) => Kind::Set(values.as_ref().clone()),
                ObjectKind::TypedArray(ta) => Kind::TypedArray(ta.length),
                _ => Kind::NotIterable,
            };
            match kind {
                Kind::Map(entries) => {
                    for (mk, mv) in entries {
                        let p_scope = self.ctx.roots.open_scope();
                        self.ctx.roots.push(mk);
                        self.ctx.roots.push(mv);
                        let p_res = (|| {
                            let pair = self.ctx.heap.alloc_array(
                                Some(self.ctx.intrinsics.array_proto),
                                &roots!(self),
                            )?;
                            self.ctx.roots.push(Value::from_object(pair));
                            self.ctx.heap.array_push(pair, mk, &roots!(self))?;
                            self.ctx.heap.array_push(pair, mv, &roots!(self))?;
                            self.ctx.heap.array_push(
                                dst,
                                Value::from_object(pair),
                                &roots!(self),
                            )?;
                            Ok::<_, VmError>(())
                        })();
                        self.ctx.roots.close_scope(p_scope);
                        p_res?;
                    }
                }
                Kind::Set(values) => {
                    for v in values {
                        self.ctx.heap.array_push(dst, v, &roots!(self))?;
                    }
                }
                Kind::TypedArray(len) => {
                    for i in 0..len {
                        let v = self.typed_array_get(oh, i)?;
                        self.ctx.heap.array_push(dst, v, &roots!(self))?;
                    }
                }
                Kind::NotIterable => {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "value is not iterable",
                        stop_depth,
                    )?;
                }
            }
            Ok(())
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn json_parse_revive(
        &mut self,
        root: Value,
        reviver: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(root);
        self.ctx.roots.push(reviver);
        let res = (|| -> Result<Value, VmError> {
            let holder = self
                .ctx
                .heap
                .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(holder));
            self.ctx.heap.set_property(
                holder,
                negu_runtime::atom::well_known::EMPTY,
                root,
                &roots!(self),
            )?;
            self.internalize_json_prop(holder, "", reviver, 0, stop_depth)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn internalize_json_prop(
        &mut self,
        holder: ObjectHandle,
        name: &str,
        reviver: Value,
        depth: usize,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if depth >= 256 {
            self.throw_new_error(
                JsErrorKind::RangeError,
                "JSON parse reviver depth exceeded",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(holder));
        self.ctx.roots.push(reviver);
        let res = (|| -> Result<Value, VmError> {
            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
            let k_atom = self.ctx.atoms.intern_str(name);
            let val = self.read_prop_value(Value::from_object(holder), k_atom, stop_depth)?;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(Value::UNDEFINED);
            }
            self.ctx.roots.push(val);
            if let Some(oh) = val.as_object() {
                if let Ok(len) = self.ctx.heap.array_len(oh) {
                    for i in 0..len {
                        let idx_s = alloc::format!("{i}");
                        let new_el =
                            self.internalize_json_prop(oh, &idx_s, reviver, depth + 1, stop_depth)?;
                        if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                            return Ok(Value::UNDEFINED);
                        }
                        if new_el.is_undefined() {
                            self.ctx.heap.array_set(oh, i, Value::HOLE, &roots!(self))?;
                        } else {
                            self.ctx.heap.array_set(oh, i, new_el, &roots!(self))?;
                        }
                    }
                } else {
                    let keys: Vec<String> = self
                        .ctx
                        .heap
                        .own_enumerable_keys(oh, &self.ctx.atoms)?
                        .into_iter()
                        .filter(|&a| {
                            !self.ctx.atoms.is_symbol_atom(a) && !self.ctx.atoms.is_private_atom(a)
                        })
                        .filter_map(|a| self.ctx.atoms.get_utf8_lossy(a))
                        .collect();
                    for k in keys {
                        let new_el =
                            self.internalize_json_prop(oh, &k, reviver, depth + 1, stop_depth)?;
                        if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                            return Ok(Value::UNDEFINED);
                        }
                        let ka = self.ctx.atoms.intern_str(&k);
                        if new_el.is_undefined() {
                            let _ = self.ctx.heap.delete_property(oh, ka)?;
                        } else {
                            let _ = self.ctx.heap.set_property_attrs_checked(
                                oh,
                                ka,
                                new_el,
                                PropertyAttrs::DATA_DEFAULT,
                                &roots!(self),
                            )?;
                        }
                    }
                }
            }
            let ks = self.ctx.heap.alloc_str(name, &roots!(self))?;
            self.ctx.roots.push(Value::from_string(ks));
            let r = self.invoke_callback(
                reviver,
                Value::from_object(holder),
                &[Value::from_string(ks), val],
            );
            self.handle_callback_err(r, stop_depth)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
}
