//! Builtins base de capa 1 (especificación v4.0 §15, `ADR-0010`, `ADR-0013`):
//! `Object`, `Function`, `Array`, `String`, `Number`, `Math`, `Error` y `JSON`.
//!
//! No incluye `eval`/`new Function` (Fase 5) ni `Math.random` implícito (§20).
//! `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.
#![no_std]

extern crate alloc;

pub mod array;
pub mod error;
pub mod json;
pub mod math;
pub mod number;
pub mod object;
pub mod string;

use alloc::vec::Vec;
use negu_gc::{FunctionTarget, GcError, Heap, NativeFnId, TraceRoots, Tracer};
use negu_runtime::{AtomTable, JsErrorKind, ObjectHandle, PropertyAttrs, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinError {
    Gc(GcError),
    Throw(JsErrorKind, &'static str),
    BudgetExceeded,
}

impl From<GcError> for BuiltinError {
    fn from(err: GcError) -> Self {
        Self::Gc(err)
    }
}

/// Identificadores cerrados de funciones nativas de capa 1 invocables desde JS.
pub mod native {
    use negu_gc::NativeFnId;

    pub const OBJECT_IS: NativeFnId = NativeFnId(1);
    pub const OBJECT_KEYS: NativeFnId = NativeFnId(2);
    pub const OBJECT_VALUES: NativeFnId = NativeFnId(3);
    pub const OBJECT_ASSIGN: NativeFnId = NativeFnId(4);
    pub const OBJECT_CREATE: NativeFnId = NativeFnId(5);
    pub const OBJECT_GET_PROTO: NativeFnId = NativeFnId(6);
    pub const OBJECT_SET_PROTO: NativeFnId = NativeFnId(7);
    pub const OBJECT_HAS_OWN: NativeFnId = NativeFnId(8);
    pub const OBJECT_TO_STRING: NativeFnId = NativeFnId(9);

    pub const ARRAY_IS_ARRAY: NativeFnId = NativeFnId(20);
    pub const ARRAY_PUSH: NativeFnId = NativeFnId(21);
    pub const ARRAY_POP: NativeFnId = NativeFnId(22);
    pub const ARRAY_SLICE: NativeFnId = NativeFnId(23);
    pub const ARRAY_INDEX_OF: NativeFnId = NativeFnId(24);
    pub const ARRAY_INCLUDES: NativeFnId = NativeFnId(25);
    pub const ARRAY_JOIN: NativeFnId = NativeFnId(26);
    pub const ARRAY_REVERSE: NativeFnId = NativeFnId(27);
    pub const ARRAY_SORT: NativeFnId = NativeFnId(28);
    pub const ARRAY_MAP: NativeFnId = NativeFnId(29);
    pub const ARRAY_FILTER: NativeFnId = NativeFnId(30);
    pub const ARRAY_FOR_EACH: NativeFnId = NativeFnId(31);
    pub const ARRAY_REDUCE: NativeFnId = NativeFnId(32);

    pub const STRING_CHAR_CODE_AT: NativeFnId = NativeFnId(40);
    pub const STRING_CHAR_AT: NativeFnId = NativeFnId(41);
    pub const STRING_SLICE: NativeFnId = NativeFnId(42);
    pub const STRING_INDEX_OF: NativeFnId = NativeFnId(43);
    pub const STRING_REPEAT: NativeFnId = NativeFnId(44);
    pub const STRING_TRIM: NativeFnId = NativeFnId(45);
    pub const STRING_TO_LOWER: NativeFnId = NativeFnId(46);
    pub const STRING_TO_UPPER: NativeFnId = NativeFnId(47);
    pub const STRING_SPLIT: NativeFnId = NativeFnId(48);
    pub const STRING_FROM_CHAR_CODE: NativeFnId = NativeFnId(49);

    pub const NUMBER_IS_NAN: NativeFnId = NativeFnId(60);
    pub const NUMBER_IS_FINITE: NativeFnId = NativeFnId(61);
    pub const NUMBER_IS_INTEGER: NativeFnId = NativeFnId(62);
    pub const NUMBER_IS_SAFE_INTEGER: NativeFnId = NativeFnId(63);
    pub const NUMBER_TO_STRING: NativeFnId = NativeFnId(64);

    pub const MATH_ABS: NativeFnId = NativeFnId(70);
    pub const MATH_FLOOR: NativeFnId = NativeFnId(71);
    pub const MATH_CEIL: NativeFnId = NativeFnId(72);
    pub const MATH_ROUND: NativeFnId = NativeFnId(73);
    pub const MATH_TRUNC: NativeFnId = NativeFnId(74);
    pub const MATH_SQRT: NativeFnId = NativeFnId(75);
    pub const MATH_MIN: NativeFnId = NativeFnId(76);
    pub const MATH_MAX: NativeFnId = NativeFnId(77);
    pub const MATH_SIGN: NativeFnId = NativeFnId(78);
    pub const MATH_IMUL: NativeFnId = NativeFnId(79);
    pub const MATH_CLZ32: NativeFnId = NativeFnId(80);
    pub const MATH_POW: NativeFnId = NativeFnId(81);

    pub const JSON_PARSE: NativeFnId = NativeFnId(90);
    pub const JSON_STRINGIFY: NativeFnId = NativeFnId(91);

    pub const ERROR_CTOR: NativeFnId = NativeFnId(100);
    pub const TYPE_ERROR_CTOR: NativeFnId = NativeFnId(101);
    pub const RANGE_ERROR_CTOR: NativeFnId = NativeFnId(102);
    pub const SYNTAX_ERROR_CTOR: NativeFnId = NativeFnId(103);
    pub const REF_ERROR_CTOR: NativeFnId = NativeFnId(104);
    pub const ERROR_TO_STRING: NativeFnId = NativeFnId(105);

    pub const FN_CALL: NativeFnId = NativeFnId(110);
    pub const FN_APPLY: NativeFnId = NativeFnId(111);
}

/// Handles raíz de todos los prototipos, constructores y el objeto global base
/// de capa 1 (trazados por el GC).
#[derive(Clone, Copy, Debug)]
pub struct Intrinsics {
    pub global_obj: ObjectHandle,
    pub object_proto: ObjectHandle,
    pub function_proto: ObjectHandle,
    pub array_proto: ObjectHandle,
    pub string_proto: ObjectHandle,
    pub number_proto: ObjectHandle,
    pub boolean_proto: ObjectHandle,
    pub error_proto: ObjectHandle,
    pub type_error_proto: ObjectHandle,
    pub range_error_proto: ObjectHandle,
    pub syntax_error_proto: ObjectHandle,
    pub reference_error_proto: ObjectHandle,
    pub math_obj: ObjectHandle,
    pub json_obj: ObjectHandle,
}

impl TraceRoots for Intrinsics {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.mark_object(self.global_obj);
        tracer.mark_object(self.object_proto);
        tracer.mark_object(self.function_proto);
        tracer.mark_object(self.array_proto);
        tracer.mark_object(self.string_proto);
        tracer.mark_object(self.number_proto);
        tracer.mark_object(self.boolean_proto);
        tracer.mark_object(self.error_proto);
        tracer.mark_object(self.type_error_proto);
        tracer.mark_object(self.range_error_proto);
        tracer.mark_object(self.syntax_error_proto);
        tracer.mark_object(self.reference_error_proto);
        tracer.mark_object(self.math_obj);
        tracer.mark_object(self.json_obj);
    }
}

fn def_native(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    intrinsics: &Intrinsics,
    target: ObjectHandle,
    prop_name: &str,
    id: NativeFnId,
    arity: u8,
) -> Result<(), GcError> {
    let atom = atoms.intern_str(prop_name);
    let func = heap.alloc_function(
        Some(intrinsics.function_proto),
        atom,
        arity,
        FunctionTarget::Native(id),
        Vec::new(),
        intrinsics,
    )?;
    heap.set_property_attrs(
        target,
        atom,
        Value::from_object(func),
        PropertyAttrs::DATA_DEFAULT,
        intrinsics,
    )
}

/// Inicializa la cadena de prototipos, constructores y el objeto global de capa 1.
pub fn bootstrap(heap: &mut Heap, atoms: &mut AtomTable) -> Result<Intrinsics, GcError> {
    let empty_roots = ();
    let object_proto = heap.alloc_ordinary(None, &empty_roots)?;
    let function_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let array_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let string_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let number_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let boolean_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let error_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let type_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let range_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let syntax_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let reference_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let math_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let json_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let global_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;

    let intrinsics = Intrinsics {
        global_obj,
        object_proto,
        function_proto,
        array_proto,
        string_proto,
        number_proto,
        boolean_proto,
        error_proto,
        type_error_proto,
        range_error_proto,
        syntax_error_proto,
        reference_error_proto,
        math_obj,
        json_obj,
    };

    // Globales básicas.
    let a_undefined = atoms.intern_str("undefined");
    let a_nan = atoms.intern_str("NaN");
    let a_inf = atoms.intern_str("Infinity");
    let a_gthis = atoms.intern_str("globalThis");
    heap.set_property_attrs(
        global_obj,
        a_undefined,
        Value::UNDEFINED,
        PropertyAttrs::READONLY,
        &intrinsics,
    )?;
    heap.set_property_attrs(
        global_obj,
        a_nan,
        Value::NAN,
        PropertyAttrs::READONLY,
        &intrinsics,
    )?;
    heap.set_property_attrs(
        global_obj,
        a_inf,
        Value::from_f64(f64::INFINITY),
        PropertyAttrs::READONLY,
        &intrinsics,
    )?;
    heap.set_property(
        global_obj,
        a_gthis,
        Value::from_object(global_obj),
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        global_obj,
        "isNaN",
        native::NUMBER_IS_NAN,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        global_obj,
        "isFinite",
        native::NUMBER_IS_FINITE,
        1,
    )?;

    // `Object` y `Object.prototype`.
    let object_ctor = heap.alloc_ordinary(Some(function_proto), &intrinsics)?;
    let a_proto = atoms.intern_str("prototype");
    let a_obj = atoms.intern_str("Object");
    heap.set_property(
        object_ctor,
        a_proto,
        Value::from_object(object_proto),
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_ctor,
        "is",
        native::OBJECT_IS,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_ctor,
        "keys",
        native::OBJECT_KEYS,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_ctor,
        "values",
        native::OBJECT_VALUES,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_ctor,
        "assign",
        native::OBJECT_ASSIGN,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_ctor,
        "create",
        native::OBJECT_CREATE,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_ctor,
        "getPrototypeOf",
        native::OBJECT_GET_PROTO,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_ctor,
        "setPrototypeOf",
        native::OBJECT_SET_PROTO,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_proto,
        "hasOwnProperty",
        native::OBJECT_HAS_OWN,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        object_proto,
        "toString",
        native::OBJECT_TO_STRING,
        0,
    )?;
    heap.set_property(
        global_obj,
        a_obj,
        Value::from_object(object_ctor),
        &intrinsics,
    )?;

    // `Function.prototype`.
    def_native(
        heap,
        atoms,
        &intrinsics,
        function_proto,
        "call",
        native::FN_CALL,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        function_proto,
        "apply",
        native::FN_APPLY,
        2,
    )?;

    // `Array` y `Array.prototype`.
    let array_ctor = heap.alloc_ordinary(Some(function_proto), &intrinsics)?;
    let a_arr = atoms.intern_str("Array");
    heap.set_property(
        array_ctor,
        a_proto,
        Value::from_object(array_proto),
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_ctor,
        "isArray",
        native::ARRAY_IS_ARRAY,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "push",
        native::ARRAY_PUSH,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "pop",
        native::ARRAY_POP,
        0,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "slice",
        native::ARRAY_SLICE,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "indexOf",
        native::ARRAY_INDEX_OF,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "includes",
        native::ARRAY_INCLUDES,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "join",
        native::ARRAY_JOIN,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "reverse",
        native::ARRAY_REVERSE,
        0,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "sort",
        native::ARRAY_SORT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "map",
        native::ARRAY_MAP,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "filter",
        native::ARRAY_FILTER,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "forEach",
        native::ARRAY_FOR_EACH,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        array_proto,
        "reduce",
        native::ARRAY_REDUCE,
        1,
    )?;
    heap.set_property(
        global_obj,
        a_arr,
        Value::from_object(array_ctor),
        &intrinsics,
    )?;

    // `String` y `String.prototype`.
    let string_ctor = heap.alloc_ordinary(Some(function_proto), &intrinsics)?;
    let a_str = atoms.intern_str("String");
    heap.set_property(
        string_ctor,
        a_proto,
        Value::from_object(string_proto),
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_ctor,
        "fromCharCode",
        native::STRING_FROM_CHAR_CODE,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "charCodeAt",
        native::STRING_CHAR_CODE_AT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "charAt",
        native::STRING_CHAR_AT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "slice",
        native::STRING_SLICE,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "indexOf",
        native::STRING_INDEX_OF,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "repeat",
        native::STRING_REPEAT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "trim",
        native::STRING_TRIM,
        0,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "toLowerCase",
        native::STRING_TO_LOWER,
        0,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "toUpperCase",
        native::STRING_TO_UPPER,
        0,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        string_proto,
        "split",
        native::STRING_SPLIT,
        1,
    )?;
    heap.set_property(
        global_obj,
        a_str,
        Value::from_object(string_ctor),
        &intrinsics,
    )?;

    // `Number` y `Number.prototype`.
    let number_ctor = heap.alloc_ordinary(Some(function_proto), &intrinsics)?;
    let a_num = atoms.intern_str("Number");
    heap.set_property(
        number_ctor,
        a_proto,
        Value::from_object(number_proto),
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        number_ctor,
        "isNaN",
        native::NUMBER_IS_NAN,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        number_ctor,
        "isFinite",
        native::NUMBER_IS_FINITE,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        number_ctor,
        "isInteger",
        native::NUMBER_IS_INTEGER,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        number_ctor,
        "isSafeInteger",
        native::NUMBER_IS_SAFE_INTEGER,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        number_proto,
        "toString",
        native::NUMBER_TO_STRING,
        1,
    )?;
    for (name, val) in [
        ("MAX_SAFE_INTEGER", number::MAX_SAFE_INTEGER),
        ("MIN_SAFE_INTEGER", number::MIN_SAFE_INTEGER),
        ("EPSILON", number::EPSILON),
        ("POSITIVE_INFINITY", f64::INFINITY),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
        ("NaN", f64::NAN),
    ] {
        let atom = atoms.intern_str(name);
        heap.set_property_attrs(
            number_ctor,
            atom,
            Value::from_f64(val),
            PropertyAttrs::READONLY,
            &intrinsics,
        )?;
    }
    heap.set_property(
        global_obj,
        a_num,
        Value::from_object(number_ctor),
        &intrinsics,
    )?;

    // `Math` (sin `Math.random` implícito, §20).
    let constants = [
        ("E", core::f64::consts::E),
        ("PI", core::f64::consts::PI),
        ("SQRT2", core::f64::consts::SQRT_2),
        ("LN2", core::f64::consts::LN_2),
        ("LN10", core::f64::consts::LN_10),
    ];
    for (name, val) in constants {
        let atom = atoms.intern_str(name);
        heap.set_property_attrs(
            math_obj,
            atom,
            Value::from_f64(val),
            PropertyAttrs::READONLY,
            &intrinsics,
        )?;
    }
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "abs",
        native::MATH_ABS,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "floor",
        native::MATH_FLOOR,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "ceil",
        native::MATH_CEIL,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "round",
        native::MATH_ROUND,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "trunc",
        native::MATH_TRUNC,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "sqrt",
        native::MATH_SQRT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "min",
        native::MATH_MIN,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "max",
        native::MATH_MAX,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "sign",
        native::MATH_SIGN,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "imul",
        native::MATH_IMUL,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "clz32",
        native::MATH_CLZ32,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        math_obj,
        "pow",
        native::MATH_POW,
        2,
    )?;
    let a_math = atoms.intern_str("Math");
    heap.set_property(
        global_obj,
        a_math,
        Value::from_object(math_obj),
        &intrinsics,
    )?;

    // `JSON`.
    def_native(
        heap,
        atoms,
        &intrinsics,
        json_obj,
        "parse",
        native::JSON_PARSE,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &intrinsics,
        json_obj,
        "stringify",
        native::JSON_STRINGIFY,
        1,
    )?;
    let a_json = atoms.intern_str("JSON");
    heap.set_property(
        global_obj,
        a_json,
        Value::from_object(json_obj),
        &intrinsics,
    )?;

    // Constructores de `Error`.
    for (name, id, proto) in [
        ("Error", native::ERROR_CTOR, error_proto),
        ("TypeError", native::TYPE_ERROR_CTOR, type_error_proto),
        ("RangeError", native::RANGE_ERROR_CTOR, range_error_proto),
        ("SyntaxError", native::SYNTAX_ERROR_CTOR, syntax_error_proto),
        (
            "ReferenceError",
            native::REF_ERROR_CTOR,
            reference_error_proto,
        ),
    ] {
        let atom = atoms.intern_str(name);
        let ctor = heap.alloc_function(
            Some(function_proto),
            atom,
            1,
            FunctionTarget::Native(id),
            Vec::new(),
            &intrinsics,
        )?;
        heap.set_property(ctor, a_proto, Value::from_object(proto), &intrinsics)?;
        heap.set_property(global_obj, atom, Value::from_object(ctor), &intrinsics)?;
    }
    def_native(
        heap,
        atoms,
        &intrinsics,
        error_proto,
        "toString",
        native::ERROR_TO_STRING,
        0,
    )?;

    Ok(intrinsics)
}
