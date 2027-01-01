//! Implementación de builtins extendidos de Capa 1 (`ADR-0021`).
//! Mantiene `lib.rs` compacto y legible; `#![no_std]` + `alloc`, cero `unsafe`.

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use negu_builtins::native;
use negu_gc::{NativeFnId, ObjectKind};
use negu_runtime::{
    AtomId, JsErrorKind, JsString, ObjectHandle, PropertyAttrs, Value, atom::well_known,
};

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
            persistent_refs: &$s.ctx.persistent_refs,
            #[cfg(feature = "aot-hooks")]
            aot_roots: $s.ctx.aot_root_tracer.as_deref(),
            regs: &$s.regs[..$s.reg_top],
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimitiveHint {
    Default,
    Number,
    String,
}

#[derive(Default)]
struct Descriptor {
    enumerable: Option<bool>,
    configurable: Option<bool>,
    value: Option<Value>,
    writable: Option<bool>,
    get: Option<Value>,
    set: Option<Value>,
}
impl<const NANO: bool> Runner<'_, NANO> {
    pub(crate) fn call_native_ext(
        &mut self,
        id: NativeFnId,
        this_val: Value,
        args: &[Value],
        is_construct: bool,
        stop_depth: usize,
    ) -> Option<Result<Value, VmError>> {
        let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
        let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
        let arg2 = args.get(2).copied().unwrap_or(Value::UNDEFINED);
        let res = match id {
            // --- Constructores Capa 1 ---
            native::OBJECT_CTOR => self.ctor_object(arg0),
            native::ARRAY_CTOR => self.ctor_array(args),
            native::STRING_CTOR => self.ctor_string(args, is_construct, stop_depth),
            native::NUMBER_CTOR => self.ctor_number(args, is_construct, stop_depth),
            native::BOOLEAN_CTOR => self.ctor_boolean(arg0, is_construct),
            native::BOOLEAN_TO_STRING => self.prim_bool_to_string(this_val),
            native::BOOLEAN_VALUE_OF => self.prim_value_of(this_val, true),
            native::NUMBER_VALUE_OF => self.prim_value_of(this_val, false),
            native::NUMBER_TO_LOCALE_STRING => {
                let n = match self.prim_value_of(this_val, false) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                let s = negu_builtins::number::to_string(n).unwrap_or_default();
                self.ctx
                    .heap
                    .alloc_str(&s, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }
            native::NUMBER_TO_FIXED => self.num_format_method(this_val, arg0, 0, stop_depth),
            native::NUMBER_TO_EXPONENTIAL => self.num_format_method(this_val, arg0, 1, stop_depth),
            native::NUMBER_TO_PRECISION => self.num_format_method(this_val, arg0, 2, stop_depth),
            native::OBJECT_TO_LOCALE_STRING => {
                if this_val.is_null() || this_val.is_undefined() {
                    return Some(
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "no se puede convertir null o undefined a objeto",
                            stop_depth,
                        )
                        .map(|_| Value::UNDEFINED),
                    );
                }
                let ts = self
                    .read_prop_value(this_val, well_known::TO_STRING, stop_depth)
                    .unwrap_or(Value::UNDEFINED);
                if ts.is_object() {
                    self.invoke_callback(ts, this_val, &[])
                } else {
                    let s = ops::to_string_lossy(&self.ctx.heap, this_val);
                    self.ctx
                        .heap
                        .alloc_str(&s, &roots!(self))
                        .map(Value::from_string)
                        .map_err(VmError::from)
                }
            }
            native::ARRAY_TO_LOCALE_STRING => self.arr_to_string(this_val),
            native::STRING_VALUE_OF => self.prim_string_value_of(this_val),
            native::OBJECT_VALUE_OF => Ok(this_val),

            // --- Globales ---
            native::GLOBAL_IS_NAN => {
                let n = self.coerce_number(arg0, stop_depth);
                n.map(|v| Value::from_bool(v.is_nan()))
            }
            native::GLOBAL_IS_FINITE => {
                let n = self.coerce_number(arg0, stop_depth);
                n.map(|v| Value::from_bool(v.is_finite()))
            }
            native::GLOBAL_PARSE_INT => {
                let s = ops::to_string_lossy(&self.ctx.heap, arg0);
                let radix = ops::to_number(&self.ctx.heap, arg1);
                Ok(Value::from_f64(negu_builtins::number::parse_int(&s, radix)))
            }
            native::GLOBAL_PARSE_FLOAT => {
                let s = ops::to_string_lossy(&self.ctx.heap, arg0);
                Ok(Value::from_f64(negu_builtins::number::parse_float(&s)))
            }
            native::GLOBAL_ENCODE_URI | native::GLOBAL_ENCODE_URI_COMP => {
                let s = ops::to_string_lossy(&self.ctx.heap, arg0);
                let enc =
                    negu_builtins::string::encode_uri(&s, id == native::GLOBAL_ENCODE_URI_COMP);
                self.ctx
                    .heap
                    .alloc_str(&enc, &roots!(self))
                    .map(Value::from_string)
                    .map_err(VmError::from)
            }
            native::GLOBAL_DECODE_URI | native::GLOBAL_DECODE_URI_COMP => {
                let s = ops::to_string_lossy(&self.ctx.heap, arg0);
                match negu_builtins::string::decode_uri(&s, id == native::GLOBAL_DECODE_URI_COMP) {
                    Ok(dec) => self
                        .ctx
                        .heap
                        .alloc_str(&dec, &roots!(self))
                        .map(Value::from_string)
                        .map_err(VmError::from),
                    Err(_) => {
                        return Some(
                            self.throw_new_error(
                                JsErrorKind::URIError,
                                "URI malformed",
                                stop_depth,
                            )
                            .map(|_| Value::UNDEFINED),
                        );
                    }
                }
            }

            // --- Function.prototype.bind ---
            native::FN_BIND => {
                let Some(target) = this_val.as_object() else {
                    let _ = self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Function.prototype.bind called on non-callable",
                        stop_depth,
                    );
                    return Some(Ok(Value::UNDEFINED));
                };
                let is_callable = self.is_proxy(target)
                    || matches!(
                        self.ctx.heap.get_object(target).map(|o| &o.kind),
                        Ok(ObjectKind::Function(_) | ObjectKind::BoundFunction(_))
                    );
                if !is_callable {
                    let _ = self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Function.prototype.bind called on non-callable",
                        stop_depth,
                    );
                    return Some(Ok(Value::UNDEFINED));
                }
                let (real_target, real_this, mut bound_args) =
                    match self.ctx.heap.get_object(target).map(|o| &o.kind) {
                        Ok(ObjectKind::BoundFunction(bf)) => {
                            (bf.target, bf.this_arg, bf.bound_args.clone())
                        }
                        _ => (target, arg0, Vec::new()),
                    };
                let extra = if args.len() > 1 { &args[1..] } else { &[] };
                let added_bytes = bound_args
                    .len()
                    .saturating_add(extra.len())
                    .saturating_mul(core::mem::size_of::<Value>());
                let limit = self.ctx.heap.config().heap_limit_bytes;
                if self.ctx.heap.allocated_bytes().saturating_add(added_bytes) > limit {
                    self.ctx.heap.collect(&roots!(self));
                    if self.ctx.heap.allocated_bytes().saturating_add(added_bytes) > limit {
                        return Some(Err(VmError::OutOfMemory));
                    }
                }
                bound_args.extend_from_slice(extra);
                self.ctx
                    .heap
                    .alloc_bound_function(
                        Some(self.ctx.intrinsics.function_proto),
                        real_target,
                        real_this,
                        bound_args,
                        &roots!(self),
                    )
                    .map(Value::from_object)
                    .map_err(VmError::from)
            }

            // --- Object.* ---
            native::OBJECT_DEFINE_PROPERTY => {
                self.obj_define_property(arg0, arg1, arg2, stop_depth)
            }
            native::OBJECT_DEFINE_PROPERTIES => self.obj_define_properties(arg0, arg1, stop_depth),
            native::OBJECT_GET_OWN_PROP_DESC => self.obj_get_own_prop_desc(arg0, arg1, stop_depth),
            native::OBJECT_GET_OWN_PROP_DESCS => self.obj_descriptors(arg0, stop_depth),
            native::OBJECT_GET_OWN_PROP_NAMES => self.obj_get_own_prop_names(arg0),
            native::OBJECT_FROM_ENTRIES => self.obj_from_entries(arg0, stop_depth),
            native::OBJECT_FREEZE => self.obj_freeze(arg0),
            native::OBJECT_IS_FROZEN => Ok(Value::from_bool(
                arg0.as_object()
                    .and_then(|o| self.ctx.heap.is_frozen(o).ok())
                    .unwrap_or(true),
            )),
            native::OBJECT_SEAL => self.obj_seal(arg0),
            native::OBJECT_IS_SEALED => Ok(Value::from_bool(
                arg0.as_object()
                    .and_then(|o| self.ctx.heap.is_sealed(o).ok())
                    .unwrap_or(true),
            )),
            native::OBJECT_PREVENT_EXT => {
                if let Some(o) = arg0.as_object() {
                    let _ = self.ctx.heap.prevent_extensions(o);
                }
                Ok(arg0)
            }
            native::OBJECT_IS_EXTENSIBLE => Ok(Value::from_bool(
                arg0.as_object()
                    .and_then(|o| self.ctx.heap.is_extensible(o).ok())
                    .unwrap_or(false),
            )),
            native::OBJECT_PROP_IS_ENUM => self.obj_prop_is_enum(this_val, arg0),
            native::OBJECT_IS_PROTO_OF => self.obj_is_proto_of(this_val, arg0),
            native::OBJECT_DEFINE_GETTER | native::OBJECT_DEFINE_SETTER => self
                .obj_define_accessor(
                    this_val,
                    arg0,
                    arg1,
                    id == native::OBJECT_DEFINE_GETTER,
                    stop_depth,
                ),
            native::OBJECT_LOOKUP_GETTER | native::OBJECT_LOOKUP_SETTER => self
                .obj_lookup_accessor(
                    this_val,
                    arg0,
                    id == native::OBJECT_LOOKUP_GETTER,
                    stop_depth,
                ),

            // --- Array.* ---
            native::ARRAY_SHIFT => self.arr_shift(this_val),
            native::ARRAY_UNSHIFT => self.arr_unshift(this_val, args),
            native::ARRAY_SPLICE => self.arr_splice(this_val, args),
            native::ARRAY_CONCAT => self.arr_concat(this_val, args, stop_depth),
            native::ARRAY_FLAT => self.arr_flat(this_val, arg0, stop_depth),
            native::ARRAY_FILL => self.arr_fill(this_val, args),
            native::ARRAY_AT => self.arr_at(this_val, arg0),
            native::ARRAY_TO_STRING => self.arr_to_string(this_val),
            native::ARRAY_FROM => self.arr_from(
                this_val,
                arg0,
                arg1,
                args.get(2).copied().unwrap_or(Value::UNDEFINED),
                stop_depth,
            ),
            native::ARRAY_OF => self.arr_of(args),

            // --- String.* ---
            native::STRING_INCLUDES => self.str_search_bool(this_val, arg0, arg1, 0),
            native::STRING_STARTS_WITH => self.str_search_bool(this_val, arg0, arg1, 1),
            native::STRING_ENDS_WITH => self.str_search_bool(this_val, arg0, arg1, 2),
            native::STRING_SUBSTRING => self.str_substring(this_val, arg0, arg1),
            native::STRING_SUBSTR => self.str_substr(this_val, arg0, arg1),
            native::STRING_PAD_START => self.str_pad(this_val, arg0, arg1, true),
            native::STRING_PAD_END => self.str_pad(this_val, arg0, arg1, false),
            native::STRING_TRIM_START => self.str_trim_side(this_val, true),
            native::STRING_TRIM_END => self.str_trim_side(this_val, false),
            native::STRING_LAST_INDEX_OF => self.str_last_index_of(this_val, arg0, arg1),
            native::STRING_CONCAT => self.str_concat(this_val, args),
            native::STRING_REPLACE => self.str_replace(this_val, arg0, arg1, false, stop_depth),
            native::STRING_REPLACE_ALL => self.str_replace(this_val, arg0, arg1, true, stop_depth),
            native::STRING_AT => self.str_at(this_val, arg0),
            native::STRING_CODE_POINT_AT => self.str_code_point_at(this_val, arg0),
            native::STRING_FROM_CODE_POINT => self.str_from_code_point(args),

            // --- Math.* ---
            native::MATH_SIN => Ok(Value::from_f64(negu_builtins::math::sin(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_COS => Ok(Value::from_f64(negu_builtins::math::cos(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_TAN => Ok(Value::from_f64(negu_builtins::math::tan(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_ASIN => Ok(Value::from_f64(negu_builtins::math::asin(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_ACOS => Ok(Value::from_f64(negu_builtins::math::acos(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_ATAN => Ok(Value::from_f64(negu_builtins::math::atan(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_ATAN2 => Ok(Value::from_f64(negu_builtins::math::atan2(
                ops::to_number(&self.ctx.heap, arg0),
                ops::to_number(&self.ctx.heap, arg1),
            ))),
            native::MATH_EXP => Ok(Value::from_f64(negu_builtins::math::exp(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_EXPM1 => Ok(Value::from_f64(negu_builtins::math::expm1(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_LOG => Ok(Value::from_f64(negu_builtins::math::log(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_LOG1P => Ok(Value::from_f64(negu_builtins::math::log1p(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_LOG2 => Ok(Value::from_f64(negu_builtins::math::log2(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_LOG10 => Ok(Value::from_f64(negu_builtins::math::log10(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_CBRT => Ok(Value::from_f64(negu_builtins::math::cbrt(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_HYPOT => {
                let vals: Vec<f64> = args
                    .iter()
                    .map(|&v| ops::to_number(&self.ctx.heap, v))
                    .collect();
                Ok(Value::from_f64(negu_builtins::math::hypot(&vals)))
            }
            native::MATH_FROUND => Ok(Value::from_f64(negu_builtins::math::fround(
                ops::to_number(&self.ctx.heap, arg0),
            ))),
            native::MATH_SINH => Ok(Value::from_f64(negu_builtins::math::sinh(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_COSH => Ok(Value::from_f64(negu_builtins::math::cosh(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_TANH => Ok(Value::from_f64(negu_builtins::math::tanh(ops::to_number(
                &self.ctx.heap,
                arg0,
            )))),
            native::MATH_RANDOM => {
                if let Some(v) = self.ctx.next_random() {
                    Ok(Value::from_f64(v))
                } else {
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Math.random requiere una fuente RNG inyectada por el host",
                        stop_depth,
                    )
                    .map(|_| Value::UNDEFINED)
                }
            }
            _ => return None,
        };
        Some(res)
    }

    pub(crate) fn coerce_primitive(
        &mut self,
        val: Value,
        hint: PrimitiveHint,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let Some(oh) = val.as_object() else {
            return Ok(val);
        };
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(val);
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let res = (|| -> Result<Value, VmError> {
            if !NANO {
                let a_tp = self
                    .ctx
                    .atoms
                    .intern_symbol(negu_builtins::layer2::sym::TO_PRIMITIVE);
                let exotic = self.read_prop_value(val, a_tp, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(Value::UNDEFINED);
                }
                if !exotic.is_undefined() && !exotic.is_null() {
                    let callable = exotic.as_object().is_some_and(|fh| {
                        self.is_proxy(fh)
                            || matches!(
                                self.ctx.heap.get_object(fh).map(|o| &o.kind),
                                Ok(ObjectKind::Function(_) | ObjectKind::BoundFunction(_))
                            )
                    });
                    if !callable {
                        self.throw_new_error(
                            JsErrorKind::TypeError,
                            "Symbol.toPrimitive is not a function",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    self.ctx.roots.push(exotic);
                    let hint_str = match hint {
                        PrimitiveHint::Default => "default",
                        PrimitiveHint::Number => "number",
                        PrimitiveHint::String => "string",
                    };
                    let hs = self.ctx.heap.alloc_str(hint_str, &roots!(self))?;
                    let hv = Value::from_string(hs);
                    self.ctx.roots.push(hv);
                    let r = self.invoke_callback(exotic, val, &[hv]);
                    let out = self.handle_callback_err(r, stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(Value::UNDEFINED);
                    }
                    if !out.is_object() {
                        return Ok(out);
                    }
                    self.throw_new_error(
                        JsErrorKind::TypeError,
                        "Cannot convert object to primitive value",
                        stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                }
            }
            let methods = if hint == PrimitiveHint::String {
                ["toString", "valueOf"]
            } else {
                ["valueOf", "toString"]
            };
            for m in methods {
                let atom = self.ctx.atoms.intern_str(m);
                let func = self.read_prop_value(Value::from_object(oh), atom, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(Value::UNDEFINED);
                }
                if let Some(fh) = func.as_object()
                    && (self.is_proxy(fh)
                        || matches!(
                            self.ctx.heap.get_object(fh)?.kind,
                            ObjectKind::Function(_) | ObjectKind::BoundFunction(_)
                        ))
                {
                    let r = self.invoke_callback(func, val, &[]);
                    let out = self.handle_callback_err(r, stop_depth)?;
                    if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                        return Ok(Value::UNDEFINED);
                    }
                    if !out.is_object() {
                        return Ok(out);
                    }
                }
            }
            if NANO
                && let Ok(ObjectKind::PrimitiveWrapper(prim)) =
                    self.ctx.heap.get_object(oh).map(|o| &o.kind)
            {
                return Ok(*prim);
            }
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot convert object to primitive value",
                stop_depth,
            )?;
            Ok(Value::UNDEFINED)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn coerce_number(&mut self, val: Value, stop_depth: usize) -> Result<f64, VmError> {
        let p = self.coerce_primitive(val, PrimitiveHint::Number, stop_depth)?;
        if p.is_symbol() || p.is_bigint() {
            return Err(VmError::TypeError);
        }
        Ok(ops::to_number(&self.ctx.heap, p))
    }

    fn ctor_object(&mut self, arg0: Value) -> Result<Value, VmError> {
        let proto = self
            .get_proto_from_new_target(self.native_new_target, self.ctx.intrinsics.object_proto)?;
        if !self.native_new_target.is_undefined() && proto != self.ctx.intrinsics.object_proto {
            return Ok(Value::from_object(
                self.ctx.heap.alloc_ordinary(Some(proto), &roots!(self))?,
            ));
        }
        if arg0.is_object() {
            return Ok(arg0);
        }
        if arg0.is_null() || arg0.is_undefined() {
            return Ok(Value::from_object(
                self.ctx.heap.alloc_ordinary(Some(proto), &roots!(self))?,
            ));
        }
        let proto = if arg0.is_bool() {
            self.ctx.intrinsics.boolean_proto
        } else if arg0.is_number() {
            self.ctx.intrinsics.number_proto
        } else if arg0.is_string() {
            self.ctx.intrinsics.string_proto
        } else {
            self.ctx.intrinsics.object_proto
        };
        Ok(Value::from_object(self.ctx.heap.alloc_primitive_wrapper(
            Some(proto),
            arg0,
            &roots!(self),
        )?))
    }

    fn ctor_array(&mut self, args: &[Value]) -> Result<Value, VmError> {
        let proto = self
            .get_proto_from_new_target(self.native_new_target, self.ctx.intrinsics.array_proto)?;
        let arr = self.ctx.heap.alloc_array(Some(proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(arr));
        let res = (|| {
            if args.len() == 1
                && let Some(n) = args[0].as_number()
            {
                if n.is_finite() && n >= 0.0 && negu_builtins::math::trunc(n) == n {
                    let len = n as usize;
                    for _ in 0..len.min(1_000_000) {
                        self.ctx.heap.array_push(arr, Value::HOLE, &roots!(self))?;
                    }
                    return Ok(Value::from_object(arr));
                }
                return Err(VmError::UncaughtException {
                    name: String::from("RangeError"),
                    message: String::from("longitud de array inválida"),
                    stack: String::new(),
                });
            }
            for &a in args {
                self.ctx.heap.array_push(arr, a, &roots!(self))?;
            }
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn ctor_string(
        &mut self,
        args: &[Value],
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let s_val = if args.is_empty() {
            Value::from_string(self.ctx.heap.alloc_str("", &roots!(self))?)
        } else {
            let arg0 = args[0];
            if !is_construct && arg0.is_undefined() {
                Value::from_string(self.ctx.heap.alloc_str("undefined", &roots!(self))?)
            } else {
                let p = self.coerce_primitive(arg0, PrimitiveHint::String, stop_depth)?;
                if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                    return Ok(Value::UNDEFINED);
                }
                Value::from_string(ops::to_js_string(&mut self.ctx.heap, p, &roots!(self))?)
            }
        };
        if is_construct {
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.string_proto,
            )?;
            Ok(Value::from_object(self.ctx.heap.alloc_primitive_wrapper(
                Some(proto),
                s_val,
                &roots!(self),
            )?))
        } else {
            Ok(s_val)
        }
    }

    fn ctor_number(
        &mut self,
        args: &[Value],
        is_construct: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let n = if args.is_empty() {
            0.0
        } else {
            let arg0 = args[0];
            let p = self.coerce_primitive(arg0, PrimitiveHint::Number, stop_depth)?;
            if (self.frames.len(), self.frames.last().map(|f| f.pc)) != saved {
                return Ok(Value::UNDEFINED);
            }
            if p.is_symbol() {
                self.throw_new_error(
                    JsErrorKind::TypeError,
                    "Cannot convert a Symbol value to a number",
                    stop_depth,
                )?;
                return Ok(Value::UNDEFINED);
            }
            if let Some(bh) = p.as_bigint() {
                self.ctx
                    .heap
                    .get_bigint(bh)?
                    .to_string_radix(10)
                    .parse::<f64>()
                    .unwrap_or(f64::NAN)
            } else {
                ops::to_number(&self.ctx.heap, p)
            }
        };
        let v = Value::from_f64(n);
        if is_construct {
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.number_proto,
            )?;
            Ok(Value::from_object(self.ctx.heap.alloc_primitive_wrapper(
                Some(proto),
                v,
                &roots!(self),
            )?))
        } else {
            Ok(v)
        }
    }

    fn ctor_boolean(&mut self, arg0: Value, is_construct: bool) -> Result<Value, VmError> {
        let b = Value::from_bool(ops::to_boolean(&self.ctx.heap, arg0));
        if is_construct {
            let proto = self.get_proto_from_new_target(
                self.native_new_target,
                self.ctx.intrinsics.boolean_proto,
            )?;
            Ok(Value::from_object(self.ctx.heap.alloc_primitive_wrapper(
                Some(proto),
                b,
                &roots!(self),
            )?))
        } else {
            Ok(b)
        }
    }

    fn prim_bool_to_string(&mut self, this_val: Value) -> Result<Value, VmError> {
        let b = if let Some(b) = this_val.as_bool() {
            b
        } else if let Some(oh) = this_val.as_object()
            && let ObjectKind::PrimitiveWrapper(v) = self.ctx.heap.get_object(oh)?.kind
            && let Some(b) = v.as_bool()
        {
            b
        } else {
            return Err(VmError::TypeError);
        };
        let txt = if b { "true" } else { "false" };
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(txt, &roots!(self))?,
        ))
    }

    fn prim_value_of(&self, this_val: Value, want_bool: bool) -> Result<Value, VmError> {
        if (want_bool && this_val.is_bool()) || (!want_bool && this_val.is_number()) {
            return Ok(this_val);
        }
        if let Some(oh) = this_val.as_object()
            && let ObjectKind::PrimitiveWrapper(v) = self.ctx.heap.get_object(oh)?.kind
            && ((want_bool && v.is_bool()) || (!want_bool && v.is_number()))
        {
            return Ok(v);
        }
        Err(VmError::TypeError)
    }

    fn prim_string_value_of(&self, this_val: Value) -> Result<Value, VmError> {
        if this_val.is_string() {
            return Ok(this_val);
        }
        if let Some(oh) = this_val.as_object()
            && let ObjectKind::PrimitiveWrapper(v) = self.ctx.heap.get_object(oh)?.kind
            && v.is_string()
        {
            return Ok(v);
        }
        Err(VmError::TypeError)
    }

    pub(crate) fn descriptor_key(&mut self, key: Value, depth: usize) -> Result<AtomId, VmError> {
        let key = self.coerce_primitive(key, PrimitiveHint::String, depth)?;
        Ok(self.key_to_atom(key))
    }
    fn parse_descriptor(&mut self, desc: Value, depth: usize) -> Result<Descriptor, VmError> {
        let obj = desc.as_object().ok_or(VmError::TypeError)?;
        self.ctx.roots.push(desc);
        let mut d = Descriptor::default();
        for field in [
            "enumerable",
            "configurable",
            "value",
            "writable",
            "get",
            "set",
        ] {
            let k = self.ctx.atoms.intern_str(field);
            let has = if self.is_proxy(obj) {
                self.proxy_has(obj, k, depth)?
            } else {
                self.ctx.heap.has_property(obj, k)?
            };
            if !has {
                continue;
            }
            let v = self.read_prop_value(desc, k, depth)?;
            self.ctx.roots.push(v);
            match field {
                "enumerable" => d.enumerable = Some(ops::to_boolean(&self.ctx.heap, v)),
                "configurable" => d.configurable = Some(ops::to_boolean(&self.ctx.heap, v)),
                "value" => d.value = Some(v),
                "writable" => d.writable = Some(ops::to_boolean(&self.ctx.heap, v)),
                _ => {
                    if !v.is_undefined() && !crate::async_mod::is_callable(self.ctx, v) {
                        return Err(VmError::TypeError);
                    }
                    if field == "get" {
                        d.get = Some(v)
                    } else {
                        d.set = Some(v)
                    }
                }
            }
        }
        if (d.value.is_some() || d.writable.is_some()) && (d.get.is_some() || d.set.is_some()) {
            return Err(VmError::TypeError);
        }
        Ok(d)
    }
    fn apply_descriptor(
        &mut self,
        obj: ObjectHandle,
        key: AtomId,
        d: Descriptor,
        depth: usize,
    ) -> Result<(), VmError> {
        let existing = self.ctx.heap.get_own_property_descriptor_info(obj, key)?;
        if key == well_known::LENGTH
            && matches!(self.ctx.heap.get_object(obj)?.kind, ObjectKind::Array(_))
        {
            let requested = if let Some(v) = d.value {
                let number = self.coerce_number(v, depth)?;
                if number != number as u32 as f64 {
                    return Err(VmError::UncaughtException {
                        name: String::from("RangeError"),
                        message: String::from("longitud de array inválida"),
                        stack: String::new(),
                    });
                }
                Some(number as usize)
            } else {
                None
            };
            let len = self.ctx.heap.array_len(obj)?;
            let new_len = requested.unwrap_or(len);
            let writable = existing.is_none_or(|(_, attrs)| attrs.is_writable())
                && self.ctx.heap.array_len_writable(obj)?
                && !self.ctx.heap.is_frozen(obj)?;
            if d.get.is_some()
                || d.set.is_some()
                || d.configurable == Some(true)
                || d.enumerable == Some(true)
                || !writable && (d.writable == Some(true) || new_len != len)
            {
                return Err(VmError::TypeError);
            }
            if new_len != len
                && !self
                    .ctx
                    .heap
                    .array_set_length(obj, new_len, &self.ctx.atoms, &roots!(self))?
            {
                return Err(VmError::TypeError);
            }
            if writable && d.writable == Some(false) {
                self.ctx.heap.set_array_len_readonly(obj)?;
                let _ = self.ctx.heap.define_property(
                    obj,
                    key,
                    Value::from_f64(new_len as f64),
                    PropertyAttrs(0),
                    &roots!(self),
                )?;
            }
            return Ok(());
        }
        let (old, prev) = existing.unwrap_or((Value::UNDEFINED, PropertyAttrs(0)));
        let accessor = d.get.is_some()
            || d.set.is_some()
            || (prev.is_accessor() && d.value.is_none() && d.writable.is_none());
        let mut attrs = PropertyAttrs(0);
        if d.enumerable.unwrap_or(prev.is_enumerable()) {
            attrs.0 |= PropertyAttrs::ENUMERABLE
        }
        if d.configurable.unwrap_or(prev.is_configurable()) {
            attrs.0 |= PropertyAttrs::CONFIGURABLE
        }
        let locked = existing.is_some() && !prev.is_configurable();
        if locked
            && (attrs.is_configurable()
                || attrs.is_enumerable() != prev.is_enumerable()
                || accessor != prev.is_accessor())
        {
            return Err(VmError::TypeError);
        }
        let value = if accessor {
            attrs.0 |= PropertyAttrs::ACCESSOR;
            let (g, s) = if prev.is_accessor()
                && let Some(h) = old.as_object()
                && let ObjectKind::Accessor(a) = &self.ctx.heap.get_object(h)?.kind
            {
                (
                    a.getter.unwrap_or(Value::UNDEFINED),
                    a.setter.unwrap_or(Value::UNDEFINED),
                )
            } else {
                (Value::UNDEFINED, Value::UNDEFINED)
            };
            let get = d.get.unwrap_or(g);
            let set = d.set.unwrap_or(s);
            if locked {
                return if get.same_value(g) && set.same_value(s) {
                    Ok(())
                } else {
                    Err(VmError::TypeError)
                };
            }
            Value::from_object(self.ctx.heap.alloc_accessor(
                (!get.is_undefined()).then_some(get),
                (!set.is_undefined()).then_some(set),
                &roots!(self),
            )?)
        } else {
            if d.writable.unwrap_or(prev.is_writable()) {
                attrs.0 |= PropertyAttrs::WRITABLE
            }
            let v = d.value.unwrap_or(if prev.is_accessor() {
                Value::UNDEFINED
            } else {
                old
            });
            if locked {
                if !prev.is_writable() {
                    return if !attrs.is_writable()
                        && (v.same_value(old)
                            || v.is_string() && ops::strict_eq(&self.ctx.heap, v, old)?)
                    {
                        Ok(())
                    } else {
                        Err(VmError::TypeError)
                    };
                }
                if attrs.is_writable() {
                    self.ctx.heap.set_property(obj, key, v, &roots!(self))?;
                    return Ok(());
                }
            }
            v
        };
        self.ctx.roots.push(value);
        if !self
            .ctx
            .heap
            .define_property(obj, key, value, attrs, &roots!(self))?
        {
            return Err(VmError::TypeError);
        }
        if let Some(i) = crate::parse_canonical_index(&self.ctx.atoms, key)
            && let Ok(len) = self.ctx.heap.array_len(obj)
            && i >= len
        {
            self.ctx
                .heap
                .array_set(obj, i, Value::HOLE, &roots!(self))?;
        }
        Ok(())
    }
    fn obj_define_property(
        &mut self,
        target: Value,
        key: Value,
        desc: Value,
        depth: usize,
    ) -> Result<Value, VmError> {
        let obj = target.as_object().ok_or(VmError::TypeError)?;
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        let key = self.descriptor_key(key, depth)?;
        if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
            return Ok(Value::UNDEFINED);
        }
        let d = self.parse_descriptor(desc, depth)?;
        if saved == (self.frames.len(), self.frames.last().map(|f| f.pc)) {
            self.apply_descriptor(obj, key, d, depth)?
        }
        Ok(target)
    }
    fn num_format_method(
        &mut self,
        this_val: Value,
        arg0: Value,
        mode: u8,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let nv = self.prim_value_of(this_val, false)?;
        let n = nv.as_number().unwrap_or(f64::NAN);
        let prec = if arg0.is_undefined() {
            None
        } else {
            let p_val = if arg0.is_object() {
                let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
                let scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(nv);
                let res = self.coerce_primitive(arg0, PrimitiveHint::Number, stop_depth);
                self.ctx.roots.close_scope(scope);
                let v = res?;
                if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                    return Ok(Value::UNDEFINED);
                }
                v
            } else {
                arg0
            };
            if p_val.is_symbol() || p_val.is_bigint() {
                return Err(VmError::TypeError);
            }
            Some(ops::to_number(&self.ctx.heap, p_val))
        };
        let text = match mode {
            0 => {
                let d = prec.unwrap_or(0.0) as i32;
                if !(0..=100).contains(&d) {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "toFixed() fuera de rango (0..100)",
                        stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                }
                negu_builtins::number::to_fixed(n, d as usize)
            }
            1 => {
                let d = match prec {
                    None => None,
                    Some(raw) => {
                        let v = raw as i32;
                        if !(0..=100).contains(&v) {
                            self.throw_new_error(
                                JsErrorKind::RangeError,
                                "toExponential() fuera de rango (0..100)",
                                stop_depth,
                            )?;
                            return Ok(Value::UNDEFINED);
                        }
                        Some(v as usize)
                    }
                };
                negu_builtins::number::to_exponential(n, d)
            }
            _ => match prec {
                None => negu_builtins::number::to_string(nv).unwrap_or_default(),
                Some(raw) => {
                    let p = raw as i32;
                    if !(1..=100).contains(&p) {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "toPrecision() fuera de rango (1..100)",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    negu_builtins::number::to_precision(n, p as usize)
                }
            },
        };
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(&text, &roots!(self))?,
        ))
    }

    pub(crate) fn require_object_this(&mut self, v: Value) -> Result<ObjectHandle, VmError> {
        if v.is_null() || v.is_undefined() {
            return Err(VmError::TypeError);
        }
        let value = self.ctor_object(v)?;
        self.ctx.roots.push(value);
        value.as_object().ok_or(VmError::TypeError)
    }
    pub(crate) fn object_keys_sorted(
        &mut self,
        obj: ObjectHandle,
        enumerable: bool,
    ) -> Result<Vec<AtomId>, VmError> {
        let mut keys = if enumerable {
            self.ctx.heap.own_enumerable_keys(obj, &self.ctx.atoms)?
        } else {
            self.ctx.heap.own_property_names(obj, &self.ctx.atoms)?
        };
        if matches!(
            self.ctx.heap.get_object(obj)?.kind,
            ObjectKind::HostObject(_)
        ) {
            let flags = if enumerable {
                0
            } else {
                crate::embed::KEYS_INCLUDE_NON_ENUMERABLE | crate::embed::KEYS_INCLUDE_SYMBOLS
            };
            for atom in self.host_object_keys_extra(obj, flags, 0)? {
                if !keys.contains(&atom) {
                    keys.push(atom);
                }
            }
        }
        let mut indices = Vec::new();
        let length = match &self.ctx.heap.get_object(obj)?.kind {
            ObjectKind::Array(a) => {
                match a.as_ref() {
                    negu_gc::ArrayStorage::Sparse { entries, .. } => indices.extend(
                        entries
                            .iter()
                            .filter(|(_, v)| !v.is_hole())
                            .map(|(&i, _)| i as usize),
                    ),
                    _ => indices.extend((0..a.len()).filter(|&i| !a.get(i).is_hole())),
                }
                true
            }
            ObjectKind::PrimitiveWrapper(v) if v.is_string() => {
                indices.extend(
                    0..self
                        .ctx
                        .heap
                        .string_len(v.as_string().ok_or(VmError::TypeError)?)?,
                );
                true
            }
            _ => return Ok(keys),
        };
        if length && !enumerable {
            keys.retain(|k| *k != well_known::LENGTH);
            keys.insert(0, well_known::LENGTH)
        }
        for i in indices {
            let k = self.ctx.atoms.intern_str(&i.to_string());
            if !self.ctx.heap.has_own_property(obj, k)? {
                keys.push(k)
            }
        }
        negu_gc::heap::sort_ordinary_own_keys(&self.ctx.atoms, &mut keys);
        Ok(keys)
    }
    pub(crate) fn obj_define_properties(
        &mut self,
        target: Value,
        props: Value,
        depth: usize,
    ) -> Result<Value, VmError> {
        let obj = target.as_object().ok_or(VmError::TypeError)?;
        let source = self.require_object_this(props)?;
        let mut pairs = Vec::new();
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        for key in self.object_keys_sorted(source, true)? {
            let desc = self.read_prop_value(Value::from_object(source), key, depth)?;
            if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                return Ok(Value::UNDEFINED);
            }
            pairs.push((key, self.parse_descriptor(desc, depth)?));
            if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                return Ok(Value::UNDEFINED);
            }
        }
        for (key, d) in pairs {
            self.apply_descriptor(obj, key, d, depth)?
        }
        Ok(target)
    }
    fn obj_descriptors(&mut self, target: Value, depth: usize) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let obj = self.require_object_this(target)?;
            self.ctx.roots.push(Value::from_object(obj));
            let out = self
                .ctx
                .heap
                .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(out));
            for key in self.object_keys_sorted(obj, false)? {
                let value = self.descriptor_for(obj, key, depth)?;
                if !value.is_undefined() {
                    self.ctx.heap.set_property(out, key, value, &roots!(self))?
                }
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
    fn obj_get_own_prop_desc(
        &mut self,
        target: Value,
        key: Value,
        depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            let obj = self.require_object_this(target)?;
            self.ctx.roots.push(Value::from_object(obj));
            let atom = self.descriptor_key(key, depth)?;
            self.descriptor_for(obj, atom, depth)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }
    fn descriptor_for(
        &mut self,
        mut obj: ObjectHandle,
        atom: AtomId,
        depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| {
            while self.is_proxy(obj) {
                self.check_interrupt()?;
                let Some((target, handler)) = self.proxy_parts(obj, depth)? else {
                    return Ok(Value::UNDEFINED);
                };
                let name = self.ctx.atoms.intern_str("getOwnPropertyDescriptor");
                let trap = self.read_prop_value(Value::from_object(handler), name, depth)?;
                if !trap.is_undefined() && !trap.is_null() {
                    self.ctx.roots.push(trap);
                    let key = self.key_to_value(atom)?;
                    self.ctx.roots.push(key);
                    let res = self.invoke_callback(
                        trap,
                        Value::from_object(handler),
                        &[Value::from_object(target), key],
                    )?;
                    if !res.is_undefined() && !res.is_object() {
                        return Err(VmError::TypeError);
                    }
                    return Ok(res);
                }
                obj = target;
            }
            let index = crate::parse_canonical_index(&self.ctx.atoms, atom);
            let (val, attrs) =
                if let Some(pair) = self.ctx.heap.get_own_property_descriptor_info(obj, atom)? {
                    pair
                } else {
                    match &self.ctx.heap.get_object(obj)?.kind {
                        ObjectKind::Array(a) if atom == well_known::LENGTH => {
                            let w = self.ctx.heap.array_len_writable(obj)?;
                            (
                                Value::from_f64(a.len() as f64),
                                PropertyAttrs(if w { PropertyAttrs::WRITABLE } else { 0 }),
                            )
                        }
                        ObjectKind::Array(a) if index.is_some_and(|i| a.has(i)) => (
                            a.get(index.unwrap_or_default()),
                            PropertyAttrs::DATA_DEFAULT,
                        ),
                        ObjectKind::PrimitiveWrapper(v) if v.is_string() => {
                            let string = *v;
                            let len = self
                                .ctx
                                .heap
                                .string_len(string.as_string().ok_or(VmError::TypeError)?)?;
                            if atom == well_known::LENGTH {
                                (Value::from_f64(len as f64), PropertyAttrs(0))
                            } else if index.is_some_and(|i| i < len) {
                                (
                                    self.read_prop_value(string, atom, depth)?,
                                    PropertyAttrs::READONLY,
                                )
                            } else {
                                return Ok(Value::UNDEFINED);
                            }
                        }
                        _ => return Ok(Value::UNDEFINED),
                    }
                };
            self.ctx.roots.push(val);
            let desc = self
                .ctx
                .heap
                .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
            self.ctx.roots.push(Value::from_object(desc));
            let a_e = self.ctx.atoms.intern_str("enumerable");
            let a_c = self.ctx.atoms.intern_str("configurable");
            if attrs.is_accessor() {
                let a_get = self.ctx.atoms.intern_str("get");
                let a_set = self.ctx.atoms.intern_str("set");
                let (g, s) = if let Some(ah) = val.as_object()
                    && let ObjectKind::Accessor(acc) = &self.ctx.heap.get_object(ah)?.kind
                {
                    (
                        acc.getter.unwrap_or(Value::UNDEFINED),
                        acc.setter.unwrap_or(Value::UNDEFINED),
                    )
                } else {
                    (Value::UNDEFINED, Value::UNDEFINED)
                };
                self.ctx.heap.set_property(desc, a_get, g, &roots!(self))?;
                self.ctx.heap.set_property(desc, a_set, s, &roots!(self))?;
            } else {
                let a_val = self.ctx.atoms.intern_str("value");
                let a_w = self.ctx.atoms.intern_str("writable");
                self.ctx
                    .heap
                    .set_property(desc, a_val, val, &roots!(self))?;
                self.ctx.heap.set_property(
                    desc,
                    a_w,
                    Value::from_bool(attrs.is_writable()),
                    &roots!(self),
                )?;
            }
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

    fn obj_get_own_prop_names(&mut self, target: Value) -> Result<Value, VmError> {
        let obj = self.require_object_this(target)?;
        let names = self.object_keys_sorted(obj, false)?;
        let arr = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(arr));
        let res = (|| {
            for atom in names {
                if self.ctx.atoms.is_symbol_atom(atom) || self.ctx.atoms.is_private_atom(atom) {
                    continue;
                }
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
            Ok(Value::from_object(arr))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn enumerable_properties(
        &mut self,
        id: NativeFnId,
        target: Value,
        depth: usize,
    ) -> Result<Value, VmError> {
        let obj = self.require_object_this(target)?;
        if id == native::OBJECT_KEYS && self.is_proxy(obj) {
            return self.proxy_own_keys(obj, depth);
        }
        let out = self.sequence_array()?;
        let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
        for atom in self.object_keys_sorted(obj, true)? {
            if self.ctx.atoms.is_symbol_atom(atom) || self.ctx.atoms.is_private_atom(atom) {
                continue;
            }
            let scope = self.ctx.roots.open_scope();
            let dest = if id == native::OBJECT_ENTRIES {
                self.sequence_array()?
            } else {
                out
            };
            if id != native::OBJECT_VALUES {
                let key = self
                    .ctx
                    .atoms
                    .get(atom)
                    .cloned()
                    .ok_or(VmError::TypeError)?;
                let name = self.ctx.heap.alloc_string(key, &roots!(self))?;
                self.sequence_append(dest, Value::from_string(name))?;
            }
            if id != native::OBJECT_KEYS {
                let value = if let Some(i) = crate::parse_canonical_index(&self.ctx.atoms, atom) {
                    self.sequence_get(obj, i, depth)?
                } else {
                    self.read_prop_value(Value::from_object(obj), atom, depth)?
                };
                if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                    return Ok(Value::UNDEFINED);
                }
                self.sequence_append(dest, value)?;
            }
            if dest != out {
                self.sequence_append(out, Value::from_object(dest))?;
            }
            self.ctx.roots.close_scope(scope);
        }
        Ok(Value::from_object(out))
    }

    fn obj_from_entries(&mut self, iterable: Value, stop_depth: usize) -> Result<Value, VmError> {
        if iterable.is_null() || iterable.is_undefined() {
            return Err(VmError::TypeError);
        }
        let out = self
            .ctx
            .heap
            .alloc_ordinary(Some(self.ctx.intrinsics.object_proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(out));
        let res = (|| {
            let arr = if NANO {
                iterable.as_object().ok_or(VmError::TypeError)?
            } else {
                self.iterable_array(iterable, stop_depth)?
            };
            let zero = self.ctx.atoms.intern_str("0");
            let one = self.ctx.atoms.intern_str("1");
            for i in 0..self.ctx.heap.array_len(arr)? {
                let entry = self.ctx.heap.array_get(arr, i)?;
                if !entry.is_object() {
                    return Err(VmError::TypeError);
                }
                let scope = self.ctx.roots.open_scope();
                let step = (|| {
                    let k = self.read_prop_value(entry, zero, stop_depth)?;
                    self.ctx.roots.push(k);
                    let v = self.read_prop_value(entry, one, stop_depth)?;
                    self.ctx.roots.push(v);
                    let atom = self.descriptor_key(k, stop_depth)?;
                    self.ctx.heap.set_property(out, atom, v, &roots!(self))?;
                    Ok::<_, VmError>(())
                })();
                self.ctx.roots.close_scope(scope);
                step?;
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn obj_freeze(&mut self, target: Value) -> Result<Value, VmError> {
        if let Some(o) = target.as_object() {
            let _ = self.ctx.heap.freeze(o);
        }
        Ok(target)
    }

    fn obj_seal(&mut self, target: Value) -> Result<Value, VmError> {
        if let Some(o) = target.as_object() {
            let _ = self.ctx.heap.seal(o);
        }
        Ok(target)
    }

    fn obj_prop_is_enum(&mut self, this_val: Value, key: Value) -> Result<Value, VmError> {
        let Some(obj) = this_val.as_object() else {
            return Ok(Value::FALSE);
        };
        let key_s = ops::to_string_lossy(&self.ctx.heap, key);
        let Some(atom) = self.ctx.atoms.lookup_str(&key_s) else {
            return Ok(Value::FALSE);
        };
        let is_enum = self
            .ctx
            .heap
            .get_own_property_descriptor_info(obj, atom)?
            .is_some_and(|(_, a)| a.is_enumerable());
        Ok(Value::from_bool(is_enum))
    }

    fn obj_define_accessor(
        &mut self,
        this_val: Value,
        key: Value,
        func: Value,
        is_getter: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if !crate::async_mod::is_callable(self.ctx, func) {
            return Err(VmError::TypeError);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(func);
        let res = (|| -> Result<Value, VmError> {
            let obj = self.require_object_this(this_val)?;
            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
            let atom = self.descriptor_key(key, stop_depth)?;
            if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                return Ok(Value::UNDEFINED);
            }
            let d = Descriptor {
                enumerable: Some(true),
                configurable: Some(true),
                get: is_getter.then_some(func),
                set: (!is_getter).then_some(func),
                ..Descriptor::default()
            };
            self.apply_descriptor(obj, atom, d, stop_depth)?;
            Ok(Value::UNDEFINED)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn obj_lookup_accessor(
        &mut self,
        this_val: Value,
        key: Value,
        is_getter: bool,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let scope = self.ctx.roots.open_scope();
        let res = (|| -> Result<Value, VmError> {
            let mut cur = Some(self.require_object_this(this_val)?);
            let saved = (self.frames.len(), self.frames.last().map(|f| f.pc));
            let atom = self.descriptor_key(key, stop_depth)?;
            if saved != (self.frames.len(), self.frames.last().map(|f| f.pc)) {
                return Ok(Value::UNDEFINED);
            }
            let mut steps = 0usize;
            while let Some(obj) = cur {
                if steps > 1024 {
                    break;
                }
                steps += 1;
                if let Some((val, attrs)) =
                    self.ctx.heap.get_own_property_descriptor_info(obj, atom)?
                {
                    if attrs.is_accessor()
                        && let Some(ah) = val.as_object()
                        && let ObjectKind::Accessor(acc) = &self.ctx.heap.get_object(ah)?.kind
                    {
                        let found = if is_getter { acc.getter } else { acc.setter };
                        return Ok(found.unwrap_or(Value::UNDEFINED));
                    }
                    return Ok(Value::UNDEFINED);
                }
                cur = self.ctx.heap.get_prototype(obj)?;
            }
            Ok(Value::UNDEFINED)
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn obj_is_proto_of(&self, this_val: Value, other: Value) -> Result<Value, VmError> {
        let (Some(proto), Some(obj)) = (this_val.as_object(), other.as_object()) else {
            return Ok(Value::FALSE);
        };
        Ok(Value::from_bool(self.ctx.heap.instance_of(obj, proto)?))
    }

    fn arr_shift(&mut self, this_val: Value) -> Result<Value, VmError> {
        let arr = this_val.as_object().ok_or(VmError::TypeError)?;
        let len = self.ctx.heap.array_len(arr)?;
        if len == 0 {
            return Ok(Value::UNDEFINED);
        }
        let first = self.ctx.heap.array_get(arr, 0)?;
        for i in 1..len {
            let v = self.ctx.heap.array_get(arr, i)?;
            self.ctx.heap.array_set(arr, i - 1, v, &roots!(self))?;
        }
        let _ = self.ctx.heap.array_pop(arr)?;
        Ok(first)
    }

    fn arr_unshift(&mut self, this_val: Value, args: &[Value]) -> Result<Value, VmError> {
        let arr = this_val.as_object().ok_or(VmError::TypeError)?;
        let len = self.ctx.heap.array_len(arr)?;
        let k = args.len();
        for _ in 0..k {
            self.ctx
                .heap
                .array_push(arr, Value::UNDEFINED, &roots!(self))?;
        }
        for i in (0..len).rev() {
            let v = self.ctx.heap.array_get(arr, i)?;
            self.ctx.heap.array_set(arr, i + k, v, &roots!(self))?;
        }
        for (i, &val) in args.iter().enumerate() {
            self.ctx.heap.array_set(arr, i, val, &roots!(self))?;
        }
        Ok(Value::from_f64((len + k) as f64))
    }

    fn arr_splice(&mut self, this_val: Value, args: &[Value]) -> Result<Value, VmError> {
        let arr = this_val.as_object().ok_or(VmError::TypeError)?;
        let len = self.ctx.heap.array_len(arr)?;
        let start_raw = ops::to_number(
            &self.ctx.heap,
            args.first().copied().unwrap_or(Value::UNDEFINED),
        ) as i64;
        let start = if start_raw < 0 {
            (len as i64 + start_raw).max(0) as usize
        } else {
            (start_raw as usize).min(len)
        };
        let del_count = if args.len() < 2 {
            len - start
        } else {
            let dc = ops::to_number(&self.ctx.heap, args[1]) as i64;
            (dc.max(0) as usize).min(len - start)
        };
        let items = if args.len() > 2 { &args[2..] } else { &[] };
        let removed = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(removed));
        let res = (|| {
            let mut all = Vec::with_capacity(len);
            for i in 0..len {
                let v = self.ctx.heap.array_get(arr, i)?;
                self.ctx.roots.push(v);
                all.push(v);
            }
            for &v in &all[start..start + del_count] {
                self.ctx.heap.array_push(removed, v, &roots!(self))?;
            }
            all.splice(start..start + del_count, items.iter().copied());
            self.ctx.heap.array_set_len(arr, 0)?;
            for v in all {
                self.ctx.heap.array_push(arr, v, &roots!(self))?;
            }
            Ok(Value::from_object(removed))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn is_concat_spreadable(&mut self, v: Value, stop_depth: usize) -> Result<bool, VmError> {
        let Some(oh) = v.as_object() else {
            return Ok(false);
        };
        if !NANO {
            let sym = self
                .ctx
                .atoms
                .intern_symbol(negu_builtins::layer2::sym::IS_CONCAT_SPREADABLE);
            let flag = self.read_prop_value(v, sym, stop_depth)?;
            if !flag.is_undefined() {
                return Ok(ops::to_boolean(&self.ctx.heap, flag));
            }
        }
        let mut current = oh;
        loop {
            match self.ctx.heap.get_object(current)?.kind {
                ObjectKind::Array(_) => return Ok(true),
                ObjectKind::Proxy { revoked: true, .. } => return Err(VmError::TypeError),
                ObjectKind::Proxy { target, .. } => current = target,
                _ => return Ok(false),
            }
            self.sequence_tick()?;
        }
    }

    fn arr_concat(
        &mut self,
        this_val: Value,
        args: &[Value],
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        if this_val.is_null() || this_val.is_undefined() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Array.prototype.concat called on null or undefined",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        for &a in args {
            self.ctx.roots.push(a);
        }
        let res = (|| {
            let mut out_is_array = true;
            let out = if !NANO
                && let Some(th) = this_val.as_object()
                && matches!(self.ctx.heap.get_object(th)?.kind, ObjectKind::Array(_))
            {
                let a_ctor = self.ctx.atoms.intern_str("constructor");
                let ctor = self.read_prop_value(this_val, a_ctor, stop_depth)?;
                if ctor.is_object() {
                    let a_arr = self.ctx.atoms.intern_str("Array");
                    let intrinsic_arr = self
                        .ctx
                        .heap
                        .get_own_property(self.ctx.intrinsics.global_obj, a_arr)?;
                    if ctor.raw_bits() != intrinsic_arr.map(Value::raw_bits).unwrap_or(0) {
                        self.ctx.roots.push(ctor);
                        let a_sp = self
                            .ctx
                            .atoms
                            .intern_symbol(negu_builtins::layer2::sym::SPECIES);
                        let sp = self.read_prop_value(ctor, a_sp, stop_depth)?;
                        if !sp.is_undefined() && !sp.is_null() {
                            if !crate::async_mod::is_callable(self.ctx, sp) {
                                return Err(VmError::TypeError);
                            }
                            self.ctx.roots.push(sp);
                            let v = self.invoke_function(
                                sp,
                                Value::UNDEFINED,
                                &[Value::from_int32(0)],
                                true,
                            )?;
                            let obj = v.as_object().ok_or(VmError::TypeError)?;
                            out_is_array =
                                matches!(self.ctx.heap.get_object(obj)?.kind, ObjectKind::Array(_));
                            obj
                        } else {
                            self.ctx
                                .heap
                                .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?
                        }
                    } else {
                        self.ctx
                            .heap
                            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?
                    }
                } else if !ctor.is_undefined() {
                    return Err(VmError::TypeError);
                } else {
                    self.ctx
                        .heap
                        .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?
                }
            } else {
                self.ctx
                    .heap
                    .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?
            };
            self.ctx.roots.push(Value::from_object(out));
            let mut n = 0usize;
            let mut append = |s: &mut Self, v: Value| -> Result<(), VmError> {
                if s.is_concat_spreadable(v, stop_depth)? {
                    let oh = v.as_object().ok_or(VmError::TypeError)?;
                    // ToLength debe conservar los 53 bits incluso en wasm32.
                    let len = if let ObjectKind::Array(arr) = &s.ctx.heap.get_object(oh)?.kind {
                        arr.len() as u64
                    } else {
                        let lv = s.read_prop_value(v, well_known::LENGTH, stop_depth)?;
                        if lv.is_symbol() || lv.is_bigint() {
                            return Err(VmError::TypeError);
                        }
                        s.coerce_number(lv, stop_depth)?
                            .clamp(0., 9_007_199_254_740_991.) as u64
                    };
                    if len > 9_007_199_254_740_991 - n as u64 {
                        return Err(VmError::TypeError);
                    }
                    for i in 0..len {
                        s.sequence_tick()?;
                        let i = usize::try_from(i).map_err(|_| VmError::TypeError)?;
                        if s.has_elem(oh, i, stop_depth)? {
                            let el = s.sequence_get(oh, i, stop_depth)?;
                            s.ctx.roots.push(el);
                            if out_is_array {
                                s.ctx.heap.array_set(out, n, el, &roots!(s))?;
                            } else {
                                let na = s.ctx.atoms.intern_str(&n.to_string());
                                s.ctx.heap.set_property(out, na, el, &roots!(s))?;
                            }
                        }
                        n = n.saturating_add(1);
                    }
                } else {
                    if out_is_array {
                        s.ctx.heap.array_set(out, n, v, &roots!(s))?;
                    } else {
                        let na = s.ctx.atoms.intern_str(&n.to_string());
                        s.ctx.heap.set_property(out, na, v, &roots!(s))?;
                    }
                    n = n.saturating_add(1);
                }
                Ok(())
            };
            append(self, this_val)?;
            for &a in args {
                append(self, a)?;
            }
            if out_is_array {
                let cur_len = self.ctx.heap.array_len(out)?;
                if n > cur_len {
                    self.ctx
                        .heap
                        .array_set(out, n - 1, Value::HOLE, &roots!(self))?;
                } else {
                    let _ = self.ctx.heap.array_set_len(out, n);
                }
            } else {
                let _ = self.ctx.heap.set_property(
                    out,
                    well_known::LENGTH,
                    Value::from_f64(n as f64),
                    &roots!(self),
                );
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn arr_flat(
        &mut self,
        this_val: Value,
        depth_val: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let arr = this_val.as_object().ok_or(VmError::TypeError)?;
        let depth = if depth_val.is_undefined() {
            1usize
        } else {
            (ops::to_number(&self.ctx.heap, depth_val) as i64).max(0) as usize
        };
        let out = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(out));
        let res = (|| {
            let mut stack: Vec<(negu_runtime::ObjectHandle, usize, usize)> =
                alloc::vec![(arr, 0, depth)];
            let mut steps = 0usize;
            while let Some((cur, idx, rem)) = stack.pop() {
                if self.budget == 0 {
                    return Err(VmError::BudgetExceeded);
                }
                self.budget -= 1;
                steps = steps.wrapping_add(1);
                if (steps & 0xFF) == 0 {
                    self.check_interrupt()?;
                }
                let len = self.ctx.heap.array_len(cur)?;
                if idx >= len {
                    continue;
                }
                if stack.len() >= self.ctx.max_call_depth {
                    self.throw_new_error(
                        JsErrorKind::RangeError,
                        "Maximum call stack size exceeded",
                        stop_depth,
                    )?;
                    return Ok(Value::UNDEFINED);
                }
                stack.push((cur, idx + 1, rem));
                let v = self.ctx.heap.array_get(cur, idx)?;
                if v.is_hole() {
                    continue;
                }
                if rem > 0
                    && let Some(sub) = v.as_object()
                    && matches!(self.ctx.heap.get_object(sub)?.kind, ObjectKind::Array(_))
                {
                    if stack.len() >= self.ctx.max_call_depth {
                        self.throw_new_error(
                            JsErrorKind::RangeError,
                            "Maximum call stack size exceeded",
                            stop_depth,
                        )?;
                        return Ok(Value::UNDEFINED);
                    }
                    stack.push((sub, 0, rem - 1));
                } else {
                    self.ctx.heap.array_push(out, v, &roots!(self))?;
                }
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn arr_fill(&mut self, this_val: Value, args: &[Value]) -> Result<Value, VmError> {
        let arr = this_val.as_object().ok_or(VmError::TypeError)?;
        let len = self.ctx.heap.array_len(arr)? as i64;
        let fill_v = args.first().copied().unwrap_or(Value::UNDEFINED);
        let s_raw = args
            .get(1)
            .map(|&v| ops::to_number(&self.ctx.heap, v) as i64)
            .unwrap_or(0);
        let e_raw = args
            .get(2)
            .filter(|v| !v.is_undefined())
            .map(|&v| ops::to_number(&self.ctx.heap, v) as i64)
            .unwrap_or(len);
        let s = if s_raw < 0 {
            (len + s_raw).max(0)
        } else {
            s_raw.min(len)
        } as usize;
        let e = if e_raw < 0 {
            (len + e_raw).max(0)
        } else {
            e_raw.min(len)
        } as usize;
        for i in s..e {
            self.ctx.heap.array_set(arr, i, fill_v, &roots!(self))?;
        }
        Ok(this_val)
    }

    fn arr_at(&self, this_val: Value, idx_val: Value) -> Result<Value, VmError> {
        let arr = this_val.as_object().ok_or(VmError::TypeError)?;
        let len = self.ctx.heap.array_len(arr)? as i64;
        let mut idx = ops::to_number(&self.ctx.heap, idx_val) as i64;
        if idx < 0 {
            idx += len;
        }
        if idx < 0 || idx >= len {
            return Ok(Value::UNDEFINED);
        }
        let v = self.ctx.heap.array_get(arr, idx as usize)?;
        Ok(if v.is_hole() { Value::UNDEFINED } else { v })
    }

    fn arr_to_string(&mut self, this_val: Value) -> Result<Value, VmError> {
        let s = if let Some(arr) = this_val.as_object()
            && matches!(self.ctx.heap.get_object(arr)?.kind, ObjectKind::Array(_))
        {
            self.join_array(arr, ",")?
        } else {
            ops::to_string_lossy(&self.ctx.heap, this_val)
        };
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(&s, &roots!(self))?,
        ))
    }

    fn arr_from(
        &mut self,
        this_val: Value,
        src: Value,
        map_fn: Value,
        this_arg: Value,
        stop_depth: usize,
    ) -> Result<Value, VmError> {
        let has_map = !map_fn.is_undefined();
        if has_map && !crate::async_mod::is_callable(self.ctx, map_fn) {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Array.from mapFn must be a function",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        if src.is_null() || src.is_undefined() {
            self.throw_new_error(
                JsErrorKind::TypeError,
                "Cannot convert undefined or null to object",
                stop_depth,
            )?;
            return Ok(Value::UNDEFINED);
        }
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(this_val);
        self.ctx.roots.push(src);
        self.ctx.roots.push(map_fn);
        self.ctx.roots.push(this_arg);
        let res = (|| {
            let a_arr = self.ctx.atoms.intern_str("Array");
            let intrinsic_arr = self
                .ctx
                .heap
                .get_own_property(self.ctx.intrinsics.global_obj, a_arr)?;
            let custom_ctor = this_val.raw_bits()
                != intrinsic_arr.map(Value::raw_bits).unwrap_or(0)
                && crate::async_mod::is_callable(self.ctx, this_val);
            let alloc_out = |s: &mut Self,
                             len_opt: Option<usize>|
             -> Result<(ObjectHandle, bool), VmError> {
                if custom_ctor {
                    let args_slice: [Value; 1];
                    let call_args = if let Some(l) = len_opt {
                        args_slice = [Value::from_f64(l as f64)];
                        &args_slice[..]
                    } else {
                        &[]
                    };
                    let v = s.invoke_function(this_val, Value::UNDEFINED, call_args, true)?;
                    let oh = v.as_object().ok_or(VmError::TypeError)?;
                    let is_arr = matches!(s.ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_));
                    Ok((oh, is_arr))
                } else {
                    let oh = s
                        .ctx
                        .heap
                        .alloc_array(Some(s.ctx.intrinsics.array_proto), &roots!(s))?;
                    Ok((oh, true))
                }
            };
            if !NANO && !src.is_null() && !src.is_undefined() {
                let iter_opt = match self.try_custom_iter(src) {
                    Ok(opt) => opt,
                    Err(e) => {
                        let _ = self.handle_callback_err(Err(e), stop_depth)?;
                        return Ok(Value::UNDEFINED);
                    }
                };
                if let Some(iter_state) = iter_opt {
                    let (out, out_is_arr) = alloc_out(self, None)?;
                    self.ctx.roots.push(Value::from_object(out));
                    let iter_id = self.iter_stack.len();
                    self.iter_stack.push(iter_state);
                    let mut i = 0usize;
                    let loop_res = (|| -> Result<(), VmError> {
                        loop {
                            let (iter_obj, next_fn) = match self.iter_stack.get(iter_id).cloned() {
                                Some(crate::frame::IterState::Custom {
                                    iter_obj,
                                    next_fn,
                                    done,
                                }) if !done => (iter_obj, next_fn),
                                _ => break,
                            };
                            let Some(item) =
                                self.step_custom_iter(Some(iter_id), iter_obj, next_fn)?
                            else {
                                break;
                            };
                            let iter_scope = self.ctx.roots.open_scope();
                            self.ctx.roots.push(item);
                            let step_r = (|| -> Result<(), VmError> {
                                let val = if has_map {
                                    match self.invoke_callback(
                                        map_fn,
                                        this_arg,
                                        &[item, Value::from_f64(i as f64)],
                                    ) {
                                        Ok(m) => {
                                            self.ctx.roots.push(m);
                                            m
                                        }
                                        Err(e) => {
                                            let _ = self.close_iter(iter_id, true);
                                            return Err(e);
                                        }
                                    }
                                } else {
                                    item
                                };
                                if out_is_arr {
                                    self.ctx.heap.array_set(out, i, val, &roots!(self))?;
                                } else {
                                    let na = self.ctx.atoms.intern_str(&i.to_string());
                                    self.ctx.heap.set_property(out, na, val, &roots!(self))?;
                                }
                                Ok(())
                            })();
                            self.ctx.roots.close_scope(iter_scope);
                            step_r?;
                            i = i.saturating_add(1);
                        }
                        Ok(())
                    })();
                    self.iter_stack.truncate(iter_id);
                    if let Err(e) = loop_res {
                        let _ = self.handle_callback_err(Err(e), stop_depth)?;
                        return Ok(Value::UNDEFINED);
                    }
                    if out_is_arr {
                        let _ = self.ctx.heap.array_set_len(out, i);
                    } else {
                        let _ = self.ctx.heap.set_property(
                            out,
                            well_known::LENGTH,
                            Value::from_f64(i as f64),
                            &roots!(self),
                        );
                    }
                    return Ok(Value::from_object(out));
                }
            }
            if let Some(sh) = src.as_string() {
                let flat = self.ctx.heap.flatten_string(sh)?;
                let units: Vec<u16> = (0..flat.len())
                    .filter_map(|i| flat.char_code_at(i))
                    .collect();
                let mut cps: Vec<&[u16]> = Vec::new();
                let mut pos = 0usize;
                while pos < units.len() {
                    let step = if pos + 1 < units.len()
                        && (0xD800..=0xDBFF).contains(&units[pos])
                        && (0xDC00..=0xDFFF).contains(&units[pos + 1])
                    {
                        2
                    } else {
                        1
                    };
                    cps.push(&units[pos..pos + step]);
                    pos += step;
                }
                let (out, out_is_arr) = alloc_out(self, Some(cps.len()))?;
                self.ctx.roots.push(Value::from_object(out));
                for (i, slice) in cps.into_iter().enumerate() {
                    let iter_scope = self.ctx.roots.open_scope();
                    let r = (|| {
                        let cs = Value::from_string(
                            self.ctx
                                .heap
                                .alloc_string(JsString::from_utf16(slice), &roots!(self))?,
                        );
                        self.ctx.roots.push(cs);
                        let val = if has_map {
                            let mapped = self.invoke_callback(
                                map_fn,
                                this_arg,
                                &[cs, Value::from_f64(i as f64)],
                            )?;
                            self.ctx.roots.push(mapped);
                            mapped
                        } else {
                            cs
                        };
                        if out_is_arr {
                            self.ctx.heap.array_set(out, i, val, &roots!(self))?;
                        } else {
                            let na = self.ctx.atoms.intern_str(&i.to_string());
                            self.ctx.heap.set_property(out, na, val, &roots!(self))?;
                        }
                        Ok::<_, VmError>(())
                    })();
                    self.ctx.roots.close_scope(iter_scope);
                    r?;
                }
                return Ok(Value::from_object(out));
            }
            let len = if let Some(oh) = src.as_object() {
                if matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_)) {
                    self.ctx.heap.array_len(oh)?
                } else {
                    let lv = self.read_prop_value(src, well_known::LENGTH, stop_depth)?;
                    let f = ops::to_number(&self.ctx.heap, lv);
                    if f.is_nan() || f <= 0.0 {
                        0
                    } else {
                        f.min(u32::MAX as f64) as usize
                    }
                }
            } else {
                0
            };
            let (out, out_is_arr) = alloc_out(self, Some(len))?;
            self.ctx.roots.push(Value::from_object(out));
            if let Some(oh) = src.as_object() {
                let is_arr = matches!(self.ctx.heap.get_object(oh)?.kind, ObjectKind::Array(_));
                for i in 0..len {
                    self.sequence_tick()?;
                    let iter_scope = self.ctx.roots.open_scope();
                    let r = (|| {
                        let item = if is_arr {
                            let v = self.ctx.heap.array_get(oh, i)?;
                            if v.is_hole() { Value::UNDEFINED } else { v }
                        } else {
                            let atom = self.ctx.atoms.intern_str(&i.to_string());
                            self.read_prop_value(src, atom, stop_depth)?
                        };
                        self.ctx.roots.push(item);
                        let val = if has_map {
                            let mapped = self.invoke_callback(
                                map_fn,
                                this_arg,
                                &[item, Value::from_f64(i as f64)],
                            )?;
                            self.ctx.roots.push(mapped);
                            mapped
                        } else {
                            item
                        };
                        if out_is_arr {
                            self.ctx.heap.array_set(out, i, val, &roots!(self))?;
                        } else {
                            let na = self.ctx.atoms.intern_str(&i.to_string());
                            self.ctx.heap.set_property(out, na, val, &roots!(self))?;
                        }
                        Ok::<_, VmError>(())
                    })();
                    self.ctx.roots.close_scope(iter_scope);
                    r?;
                }
            }
            if !out_is_arr {
                let _ = self.ctx.heap.set_property(
                    out,
                    well_known::LENGTH,
                    Value::from_f64(len as f64),
                    &roots!(self),
                );
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn arr_of(&mut self, args: &[Value]) -> Result<Value, VmError> {
        let out = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(out));
        let res = (|| {
            for &a in args {
                self.ctx.heap.array_push(out, a, &roots!(self))?;
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    pub(crate) fn split_literal(
        &mut self,
        receiver: Value,
        separator: Value,
        limit: Value,
    ) -> Result<Value, VmError> {
        if receiver.is_null()
            || receiver.is_undefined()
            || receiver.is_symbol()
            || separator.is_symbol()
        {
            return Err(VmError::TypeError);
        }
        let limit = if limit.is_undefined() {
            u32::MAX
        } else {
            negu_runtime::to_uint32_bits(ops::to_number(&self.ctx.heap, limit))
        } as usize;
        let string = |value: Value| -> Result<JsString, VmError> {
            match value.as_string() {
                Some(handle) => Ok(self.ctx.heap.get_string(handle)?.into_owned()),
                None => Ok(JsString::from_utf8(&ops::to_string_lossy(
                    &self.ctx.heap,
                    value,
                ))),
            }
        };
        let text = string(receiver)?;
        let sep = if separator.is_undefined() {
            None
        } else {
            Some(string(separator)?)
        };
        let out = self
            .ctx
            .heap
            .alloc_array(Some(self.ctx.intrinsics.array_proto), &roots!(self))?;
        // El array aún no está en el acumulador durante las asignaciones de cada parte.
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_object(out));
        let result = (|| {
            let mut start = 0;
            for _ in 0..limit {
                self.check_interrupt()?;
                let (end, next) = match &sep {
                    Some(s) if s.is_empty() => {
                        if start == text.len() {
                            break;
                        }
                        (start + 1, Some(start + 1))
                    }
                    Some(s) => match text.index_of(s, start) {
                        Some(i) => (i, Some(i + s.len())),
                        None => (text.len(), None),
                    },
                    None => (text.len(), None),
                };
                let part = self
                    .ctx
                    .heap
                    .alloc_string(text.slice_utf16(start, end), &roots!(self))?;
                let value = Value::from_string(part);
                let part_scope = self.ctx.roots.open_scope();
                self.ctx.roots.push(value);
                let pushed = self.ctx.heap.array_push(out, value, &roots!(self));
                self.ctx.roots.close_scope(part_scope);
                pushed?;
                let Some(index) = next else {
                    break;
                };
                start = index;
            }
            Ok(Value::from_object(out))
        })();
        self.ctx.roots.close_scope(scope);
        result
    }

    fn str_search_bool(
        &self,
        this_val: Value,
        search: Value,
        pos_val: Value,
        mode: u8,
    ) -> Result<Value, VmError> {
        let hay = ops::to_string_lossy(&self.ctx.heap, this_val);
        let needle = ops::to_string_lossy(&self.ctx.heap, search);
        let ok = match mode {
            0 => {
                let from = (ops::to_number(&self.ctx.heap, pos_val) as i64).max(0) as usize;
                hay.get(from.min(hay.len())..)
                    .is_some_and(|s| s.contains(&needle))
            }
            1 => {
                let from = (ops::to_number(&self.ctx.heap, pos_val) as i64).max(0) as usize;
                hay.get(from.min(hay.len())..)
                    .is_some_and(|s| s.starts_with(&needle))
            }
            _ => {
                let end = if pos_val.is_undefined() {
                    hay.len()
                } else {
                    (ops::to_number(&self.ctx.heap, pos_val) as i64).max(0) as usize
                };
                hay.get(..end.min(hay.len()))
                    .is_some_and(|s| s.ends_with(&needle))
            }
        };
        Ok(Value::from_bool(ok))
    }

    fn str_substring(&mut self, this_val: Value, a0: Value, a1: Value) -> Result<Value, VmError> {
        let sh = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let len = self.ctx.heap.string_len(sh)? as i64;
        let clamp = |v: Value, default: i64| -> usize {
            if v.is_undefined() {
                default as usize
            } else {
                let n = ops::to_number(&self.ctx.heap, v);
                if n.is_nan() {
                    0
                } else {
                    (n as i64).clamp(0, len) as usize
                }
            }
        };
        let mut s = clamp(a0, 0);
        let mut e = clamp(a1, len);
        if s > e {
            core::mem::swap(&mut s, &mut e);
        }
        let res = negu_builtins::string::slice(&mut self.ctx.heap, sh, s, e, &roots!(self))
            .map_err(|_| VmError::OutOfMemory)?;
        Ok(Value::from_string(res))
    }

    fn str_substr(&mut self, this_val: Value, a0: Value, a1: Value) -> Result<Value, VmError> {
        let sh = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let len = self.ctx.heap.string_len(sh)?;
        let start = ops::to_number(&self.ctx.heap, a0);
        let length = if a1.is_undefined() {
            None
        } else {
            Some(ops::to_number(&self.ctx.heap, a1))
        };
        let (s, e) = negu_builtins::string::substr_range(len, start, length);
        let res = negu_builtins::string::slice(&mut self.ctx.heap, sh, s, e, &roots!(self))
            .map_err(|_| VmError::OutOfMemory)?;
        Ok(Value::from_string(res))
    }

    fn str_pad(
        &mut self,
        this_val: Value,
        target_len_val: Value,
        fill_val: Value,
        start: bool,
    ) -> Result<Value, VmError> {
        let text = ops::to_string_lossy(&self.ctx.heap, this_val);
        let cur = text.chars().count();
        let target = (ops::to_number(&self.ctx.heap, target_len_val) as i64).max(0) as usize;
        if target <= cur {
            return Ok(Value::from_string(
                self.ctx.heap.alloc_str(&text, &roots!(self))?,
            ));
        }
        let fill = if fill_val.is_undefined() {
            String::from(" ")
        } else {
            ops::to_string_lossy(&self.ctx.heap, fill_val)
        };
        if fill.is_empty() {
            return Ok(Value::from_string(
                self.ctx.heap.alloc_str(&text, &roots!(self))?,
            ));
        }
        let needed = target - cur;
        let mut pad = String::new();
        while pad.chars().count() < needed {
            for ch in fill.chars() {
                if pad.chars().count() >= needed {
                    break;
                }
                pad.push(ch);
            }
        }
        let out = if start {
            pad.push_str(&text);
            pad
        } else {
            let mut s = text;
            s.push_str(&pad);
            s
        };
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(&out, &roots!(self))?,
        ))
    }

    fn str_trim_side(&mut self, this_val: Value, start: bool) -> Result<Value, VmError> {
        let text = ops::to_string_lossy(&self.ctx.heap, this_val);
        let trimmed = if start {
            text.trim_start().trim_start_matches('\u{feff}')
        } else {
            text.trim_end().trim_end_matches('\u{feff}')
        };
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(trimmed, &roots!(self))?,
        ))
    }

    fn str_last_index_of(
        &self,
        this_val: Value,
        search: Value,
        pos_val: Value,
    ) -> Result<Value, VmError> {
        let hay = ops::to_string_lossy(&self.ctx.heap, this_val);
        let needle = ops::to_string_lossy(&self.ctx.heap, search);
        let limit = if pos_val.is_undefined() {
            hay.len()
        } else {
            let n = ops::to_number(&self.ctx.heap, pos_val);
            if n.is_nan() {
                hay.len()
            } else {
                (n.max(0.0) as usize).min(hay.len())
            }
        };
        let end = limit.saturating_add(needle.len()).min(hay.len());
        let idx = hay[..end].rfind(&needle).map(|i| i as i32).unwrap_or(-1);
        Ok(Value::from_int32(idx))
    }

    fn str_concat(&mut self, this_val: Value, args: &[Value]) -> Result<Value, VmError> {
        let mut out = ops::to_string_lossy(&self.ctx.heap, this_val);
        for &a in args {
            out.push_str(&ops::to_string_lossy(&self.ctx.heap, a));
        }
        Ok(Value::from_string(
            self.ctx.heap.alloc_str(&out, &roots!(self))?,
        ))
    }

    fn str_replace(
        &mut self,
        this_val: Value,
        search: Value,
        replacement: Value,
        _all: bool,
        _stop_depth: usize,
    ) -> Result<Value, VmError> {
        let all = _all;
        let input_s = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let scope = self.ctx.roots.open_scope();
        self.ctx.roots.push(Value::from_string(input_s));
        let res = (|| {
            let input_units = self.ctx.heap.flatten_string(input_s)?.to_utf16_vec();
            let needle_s = ops::to_js_string(&mut self.ctx.heap, search, &roots!(self))?;
            let needle_units = self.ctx.heap.flatten_string(needle_s)?.to_utf16_vec();
            let rep_is_fn = replacement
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
                let rs = ops::to_js_string(&mut self.ctx.heap, replacement, &roots!(self))?;
                self.ctx.heap.flatten_string(rs)?.to_utf16_vec()
            };
            let mut out: Vec<u16> = Vec::new();
            let mut cursor = 0usize;
            let find_next = |hay: &[u16], pat: &[u16], from: usize| -> Option<usize> {
                if pat.is_empty() {
                    return (from <= hay.len()).then_some(from);
                }
                if from + pat.len() > hay.len() {
                    return None;
                }
                hay[from..]
                    .windows(pat.len())
                    .position(|w| w == pat)
                    .map(|p| from + p)
            };
            while let Some(pos) = find_next(&input_units, &needle_units, cursor) {
                let end = pos + needle_units.len();
                out.extend_from_slice(&input_units[cursor..pos]);
                if rep_is_fn {
                    let matched_h = self.ctx.heap.alloc_string(
                        JsString::from_utf16(&input_units[pos..end]),
                        &roots!(self),
                    )?;
                    let r = self.invoke_callback(
                        replacement,
                        Value::UNDEFINED,
                        &[
                            Value::from_string(matched_h),
                            Value::from_f64(pos as f64),
                            Value::from_string(input_s),
                        ],
                    )?;
                    let rs = ops::to_string_lossy(&self.ctx.heap, r);
                    out.extend(rs.encode_utf16());
                } else {
                    crate::stdlib2::expand_replacement_utf16(
                        &rep_units,
                        &input_units,
                        pos,
                        end,
                        &[],
                        0,
                        &[],
                        &mut out,
                    );
                }
                if !all {
                    out.extend_from_slice(&input_units[end..]);
                    return Ok(Value::from_string(
                        self.ctx
                            .heap
                            .alloc_string(JsString::from_utf16(&out), &roots!(self))?,
                    ));
                }
                if needle_units.is_empty() {
                    if pos >= input_units.len() {
                        return Ok(Value::from_string(
                            self.ctx
                                .heap
                                .alloc_string(JsString::from_utf16(&out), &roots!(self))?,
                        ));
                    }
                    out.push(input_units[pos]);
                    cursor = pos + 1;
                } else {
                    cursor = end;
                }
            }
            out.extend_from_slice(&input_units[cursor..]);
            Ok(Value::from_string(
                self.ctx
                    .heap
                    .alloc_string(JsString::from_utf16(&out), &roots!(self))?,
            ))
        })();
        self.ctx.roots.close_scope(scope);
        res
    }

    fn str_at(&mut self, this_val: Value, idx_val: Value) -> Result<Value, VmError> {
        let sh = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let mut idx = ops::to_number(&self.ctx.heap, idx_val) as i64;
        let flat = self.ctx.heap.flatten_string(sh)?;
        let len = flat.len() as i64;
        if idx < 0 {
            idx += len;
        }
        if idx < 0 || idx >= len {
            return Ok(Value::UNDEFINED);
        }
        let Some(u) = flat.char_code_at(idx as usize) else {
            return Ok(Value::UNDEFINED);
        };
        Ok(Value::from_string(
            self.ctx
                .heap
                .alloc_string(JsString::from_utf16(&[u]), &roots!(self))?,
        ))
    }

    fn str_code_point_at(&mut self, this_val: Value, idx_val: Value) -> Result<Value, VmError> {
        let sh = ops::to_js_string(&mut self.ctx.heap, this_val, &roots!(self))?;
        let idx = (ops::to_number(&self.ctx.heap, idx_val) as i64).max(0) as usize;
        Ok(self
            .ctx
            .heap
            .flatten_string(sh)?
            .code_point_at(idx)
            .map(|cp| Value::from_f64(cp as f64))
            .unwrap_or(Value::UNDEFINED))
    }

    fn str_from_code_point(&mut self, args: &[Value]) -> Result<Value, VmError> {
        let mut units = Vec::new();
        for &a in args {
            let cp = ops::to_number(&self.ctx.heap, a) as u32;
            if let Some(ch) = char::from_u32(cp) {
                let mut buf = [0u16; 2];
                units.extend_from_slice(ch.encode_utf16(&mut buf));
            }
        }
        Ok(Value::from_string(self.ctx.heap.alloc_string(
            JsString::from_utf16(&units),
            &roots!(self),
        )?))
    }
}
