//! Tablas ROM de métodos capa 1 y builtins esenciales cero-`alloc` para `FixedNano`.
//!
//! Los métodos nativos de prototipos y constructores se resuelven directamente
//! desde tablas estáticas en ROM mientras no sean sombreados por una propiedad
//! propia mutable, reduciendo la huella inicial muy por debajo de 4 KiB.

use negu_builtins::{math, native};
use negu_gc::NativeFnId;
use negu_runtime::{AtomId, JsErrorKind, ObjectHandle, PropertyAttrs, StringHandle, Value};

use crate::fixed::arena::{
    Arena, FixedError, FixedObjKind, NONE_U32, OBJ_FLAG_CONSTRUCTOR, OBJ_FLAG_EXTENSIBLE,
    OBJ_FLAG_ROM_PROTO, OFF_KIND_A, OFF_KIND_B, OFF_KIND_C, OFF_VAL0, OFF_VAL1, ROM_ATOMS,
    format_f64_into, lookup_rom_str, rd_u32, rd_val, wr_u32, wr_val,
};
use crate::fixed::vm::FixedVm;

/// Identificadores de tabla ROM de prototipos/constructores.
pub const ROM_OBJECT_PROTO: u32 = 1;
pub const ROM_OBJECT_CTOR: u32 = 2;
pub const ROM_FUNCTION_PROTO: u32 = 3;
pub const ROM_ARRAY_PROTO: u32 = 4;
pub const ROM_ARRAY_CTOR: u32 = 5;
pub const ROM_STRING_PROTO: u32 = 6;
pub const ROM_STRING_CTOR: u32 = 7;
pub const ROM_NUMBER_PROTO: u32 = 8;
pub const ROM_NUMBER_CTOR: u32 = 9;
pub const ROM_BOOLEAN_PROTO: u32 = 10;
pub const ROM_MATH_OBJ: u32 = 11;
pub const ROM_JSON_OBJ: u32 = 12;
pub const ROM_ERROR_PROTO: u32 = 13;
pub const ROM_GLOBAL_OBJ: u32 = 14;

pub struct RomMethod {
    pub name: &'static str,
    pub id: NativeFnId,
    pub arity: u8,
}

const OBJECT_PROTO_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "hasOwnProperty",
        id: native::OBJECT_HAS_OWN,
        arity: 1,
    },
    RomMethod {
        name: "toString",
        id: native::OBJECT_TO_STRING,
        arity: 0,
    },
    RomMethod {
        name: "valueOf",
        id: native::OBJECT_VALUE_OF,
        arity: 0,
    },
    RomMethod {
        name: "isPrototypeOf",
        id: native::OBJECT_IS_PROTO_OF,
        arity: 1,
    },
    RomMethod {
        name: "propertyIsEnumerable",
        id: native::OBJECT_PROP_IS_ENUM,
        arity: 1,
    },
];

const OBJECT_CTOR_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "is",
        id: native::OBJECT_IS,
        arity: 2,
    },
    RomMethod {
        name: "keys",
        id: native::OBJECT_KEYS,
        arity: 1,
    },
    RomMethod {
        name: "values",
        id: native::OBJECT_VALUES,
        arity: 1,
    },
    RomMethod {
        name: "entries",
        id: native::OBJECT_ENTRIES,
        arity: 1,
    },
    RomMethod {
        name: "assign",
        id: native::OBJECT_ASSIGN,
        arity: 2,
    },
    RomMethod {
        name: "create",
        id: native::OBJECT_CREATE,
        arity: 2,
    },
    RomMethod {
        name: "getPrototypeOf",
        id: native::OBJECT_GET_PROTO,
        arity: 1,
    },
    RomMethod {
        name: "setPrototypeOf",
        id: native::OBJECT_SET_PROTO,
        arity: 2,
    },
    RomMethod {
        name: "hasOwn",
        id: native::OBJECT_STATIC_HAS_OWN,
        arity: 2,
    },
    RomMethod {
        name: "defineProperty",
        id: native::OBJECT_DEFINE_PROPERTY,
        arity: 3,
    },
    RomMethod {
        name: "defineProperties",
        id: native::OBJECT_DEFINE_PROPERTIES,
        arity: 2,
    },
    RomMethod {
        name: "getOwnPropertyDescriptor",
        id: native::OBJECT_GET_OWN_PROP_DESC,
        arity: 2,
    },
    RomMethod {
        name: "getOwnPropertyNames",
        id: native::OBJECT_GET_OWN_PROP_NAMES,
        arity: 1,
    },
    RomMethod {
        name: "fromEntries",
        id: native::OBJECT_FROM_ENTRIES,
        arity: 1,
    },
    RomMethod {
        name: "freeze",
        id: native::OBJECT_FREEZE,
        arity: 1,
    },
    RomMethod {
        name: "isFrozen",
        id: native::OBJECT_IS_FROZEN,
        arity: 1,
    },
    RomMethod {
        name: "seal",
        id: native::OBJECT_SEAL,
        arity: 1,
    },
    RomMethod {
        name: "isSealed",
        id: native::OBJECT_IS_SEALED,
        arity: 1,
    },
    RomMethod {
        name: "preventExtensions",
        id: native::OBJECT_PREVENT_EXT,
        arity: 1,
    },
    RomMethod {
        name: "isExtensible",
        id: native::OBJECT_IS_EXTENSIBLE,
        arity: 1,
    },
];

const FUNCTION_PROTO_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "call",
        id: native::FN_CALL,
        arity: 1,
    },
    RomMethod {
        name: "apply",
        id: native::FN_APPLY,
        arity: 2,
    },
    RomMethod {
        name: "bind",
        id: native::FN_BIND,
        arity: 1,
    },
    RomMethod {
        name: "toString",
        id: native::FUNCTION_TO_STRING,
        arity: 0,
    },
];

const ARRAY_PROTO_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "push",
        id: native::ARRAY_PUSH,
        arity: 1,
    },
    RomMethod {
        name: "pop",
        id: native::ARRAY_POP,
        arity: 0,
    },
    RomMethod {
        name: "shift",
        id: native::ARRAY_SHIFT,
        arity: 0,
    },
    RomMethod {
        name: "unshift",
        id: native::ARRAY_UNSHIFT,
        arity: 1,
    },
    RomMethod {
        name: "slice",
        id: native::ARRAY_SLICE,
        arity: 2,
    },
    RomMethod {
        name: "splice",
        id: native::ARRAY_SPLICE,
        arity: 2,
    },
    RomMethod {
        name: "concat",
        id: native::ARRAY_CONCAT,
        arity: 1,
    },
    RomMethod {
        name: "join",
        id: native::ARRAY_JOIN,
        arity: 1,
    },
    RomMethod {
        name: "toString",
        id: native::ARRAY_TO_STRING,
        arity: 0,
    },
    RomMethod {
        name: "reverse",
        id: native::ARRAY_REVERSE,
        arity: 0,
    },
    RomMethod {
        name: "sort",
        id: native::ARRAY_SORT,
        arity: 1,
    },
    RomMethod {
        name: "indexOf",
        id: native::ARRAY_INDEX_OF,
        arity: 1,
    },
    RomMethod {
        name: "lastIndexOf",
        id: native::ARRAY_LAST_INDEX_OF,
        arity: 1,
    },
    RomMethod {
        name: "includes",
        id: native::ARRAY_INCLUDES,
        arity: 1,
    },
    RomMethod {
        name: "map",
        id: native::ARRAY_MAP,
        arity: 1,
    },
    RomMethod {
        name: "filter",
        id: native::ARRAY_FILTER,
        arity: 1,
    },
    RomMethod {
        name: "forEach",
        id: native::ARRAY_FOR_EACH,
        arity: 1,
    },
    RomMethod {
        name: "reduce",
        id: native::ARRAY_REDUCE,
        arity: 1,
    },
    RomMethod {
        name: "reduceRight",
        id: native::ARRAY_REDUCE_RIGHT,
        arity: 1,
    },
    RomMethod {
        name: "some",
        id: native::ARRAY_SOME,
        arity: 1,
    },
    RomMethod {
        name: "every",
        id: native::ARRAY_EVERY,
        arity: 1,
    },
    RomMethod {
        name: "find",
        id: native::ARRAY_FIND,
        arity: 1,
    },
    RomMethod {
        name: "findIndex",
        id: native::ARRAY_FIND_INDEX,
        arity: 1,
    },
    RomMethod {
        name: "flat",
        id: native::ARRAY_FLAT,
        arity: 0,
    },
    RomMethod {
        name: "fill",
        id: native::ARRAY_FILL,
        arity: 1,
    },
    RomMethod {
        name: "at",
        id: native::ARRAY_AT,
        arity: 1,
    },
];

const ARRAY_CTOR_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "isArray",
        id: native::ARRAY_IS_ARRAY,
        arity: 1,
    },
    RomMethod {
        name: "from",
        id: native::ARRAY_FROM,
        arity: 1,
    },
    RomMethod {
        name: "of",
        id: native::ARRAY_OF,
        arity: 0,
    },
];

const STRING_PROTO_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "charCodeAt",
        id: native::STRING_CHAR_CODE_AT,
        arity: 1,
    },
    RomMethod {
        name: "charAt",
        id: native::STRING_CHAR_AT,
        arity: 1,
    },
    RomMethod {
        name: "codePointAt",
        id: native::STRING_CODE_POINT_AT,
        arity: 1,
    },
    RomMethod {
        name: "at",
        id: native::STRING_AT,
        arity: 1,
    },
    RomMethod {
        name: "slice",
        id: native::STRING_SLICE,
        arity: 2,
    },
    RomMethod {
        name: "substring",
        id: native::STRING_SUBSTRING,
        arity: 2,
    },
    RomMethod {
        name: "substr",
        id: native::STRING_SUBSTR,
        arity: 2,
    },
    RomMethod {
        name: "indexOf",
        id: native::STRING_INDEX_OF,
        arity: 1,
    },
    RomMethod {
        name: "lastIndexOf",
        id: native::STRING_LAST_INDEX_OF,
        arity: 1,
    },
    RomMethod {
        name: "includes",
        id: native::STRING_INCLUDES,
        arity: 1,
    },
    RomMethod {
        name: "startsWith",
        id: native::STRING_STARTS_WITH,
        arity: 1,
    },
    RomMethod {
        name: "endsWith",
        id: native::STRING_ENDS_WITH,
        arity: 1,
    },
    RomMethod {
        name: "repeat",
        id: native::STRING_REPEAT,
        arity: 1,
    },
    RomMethod {
        name: "padStart",
        id: native::STRING_PAD_START,
        arity: 1,
    },
    RomMethod {
        name: "padEnd",
        id: native::STRING_PAD_END,
        arity: 1,
    },
    RomMethod {
        name: "trim",
        id: native::STRING_TRIM,
        arity: 0,
    },
    RomMethod {
        name: "trimStart",
        id: native::STRING_TRIM_START,
        arity: 0,
    },
    RomMethod {
        name: "trimEnd",
        id: native::STRING_TRIM_END,
        arity: 0,
    },
    RomMethod {
        name: "trimLeft",
        id: native::STRING_TRIM_START,
        arity: 0,
    },
    RomMethod {
        name: "trimRight",
        id: native::STRING_TRIM_END,
        arity: 0,
    },
    RomMethod {
        name: "toLowerCase",
        id: native::STRING_TO_LOWER,
        arity: 0,
    },
    RomMethod {
        name: "toUpperCase",
        id: native::STRING_TO_UPPER,
        arity: 0,
    },
    RomMethod {
        name: "split",
        id: native::STRING_SPLIT,
        arity: 1,
    },
    RomMethod {
        name: "concat",
        id: native::STRING_CONCAT,
        arity: 1,
    },
    RomMethod {
        name: "replace",
        id: native::STRING_REPLACE,
        arity: 2,
    },
    RomMethod {
        name: "replaceAll",
        id: native::STRING_REPLACE_ALL,
        arity: 2,
    },
    RomMethod {
        name: "valueOf",
        id: native::STRING_VALUE_OF,
        arity: 0,
    },
    RomMethod {
        name: "toString",
        id: native::STRING_VALUE_OF,
        arity: 0,
    },
];

const STRING_CTOR_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "fromCharCode",
        id: native::STRING_FROM_CHAR_CODE,
        arity: 1,
    },
    RomMethod {
        name: "fromCodePoint",
        id: native::STRING_FROM_CODE_POINT,
        arity: 1,
    },
];

const NUMBER_PROTO_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "toString",
        id: native::NUMBER_TO_STRING,
        arity: 1,
    },
    RomMethod {
        name: "toFixed",
        id: native::NUMBER_TO_FIXED,
        arity: 1,
    },
    RomMethod {
        name: "valueOf",
        id: native::NUMBER_VALUE_OF,
        arity: 0,
    },
];

const NUMBER_CTOR_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "isNaN",
        id: native::NUMBER_IS_NAN,
        arity: 1,
    },
    RomMethod {
        name: "isFinite",
        id: native::NUMBER_IS_FINITE,
        arity: 1,
    },
    RomMethod {
        name: "isInteger",
        id: native::NUMBER_IS_INTEGER,
        arity: 1,
    },
    RomMethod {
        name: "isSafeInteger",
        id: native::NUMBER_IS_SAFE_INTEGER,
        arity: 1,
    },
    RomMethod {
        name: "parseInt",
        id: native::GLOBAL_PARSE_INT,
        arity: 2,
    },
    RomMethod {
        name: "parseFloat",
        id: native::GLOBAL_PARSE_FLOAT,
        arity: 1,
    },
];

const BOOLEAN_PROTO_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "toString",
        id: native::BOOLEAN_TO_STRING,
        arity: 0,
    },
    RomMethod {
        name: "valueOf",
        id: native::BOOLEAN_VALUE_OF,
        arity: 0,
    },
];

const MATH_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "abs",
        id: native::MATH_ABS,
        arity: 1,
    },
    RomMethod {
        name: "floor",
        id: native::MATH_FLOOR,
        arity: 1,
    },
    RomMethod {
        name: "ceil",
        id: native::MATH_CEIL,
        arity: 1,
    },
    RomMethod {
        name: "round",
        id: native::MATH_ROUND,
        arity: 1,
    },
    RomMethod {
        name: "trunc",
        id: native::MATH_TRUNC,
        arity: 1,
    },
    RomMethod {
        name: "sqrt",
        id: native::MATH_SQRT,
        arity: 1,
    },
    RomMethod {
        name: "cbrt",
        id: native::MATH_CBRT,
        arity: 1,
    },
    RomMethod {
        name: "sin",
        id: native::MATH_SIN,
        arity: 1,
    },
    RomMethod {
        name: "cos",
        id: native::MATH_COS,
        arity: 1,
    },
    RomMethod {
        name: "tan",
        id: native::MATH_TAN,
        arity: 1,
    },
    RomMethod {
        name: "asin",
        id: native::MATH_ASIN,
        arity: 1,
    },
    RomMethod {
        name: "acos",
        id: native::MATH_ACOS,
        arity: 1,
    },
    RomMethod {
        name: "atan",
        id: native::MATH_ATAN,
        arity: 1,
    },
    RomMethod {
        name: "atan2",
        id: native::MATH_ATAN2,
        arity: 2,
    },
    RomMethod {
        name: "exp",
        id: native::MATH_EXP,
        arity: 1,
    },
    RomMethod {
        name: "expm1",
        id: native::MATH_EXPM1,
        arity: 1,
    },
    RomMethod {
        name: "log",
        id: native::MATH_LOG,
        arity: 1,
    },
    RomMethod {
        name: "log1p",
        id: native::MATH_LOG1P,
        arity: 1,
    },
    RomMethod {
        name: "log2",
        id: native::MATH_LOG2,
        arity: 1,
    },
    RomMethod {
        name: "log10",
        id: native::MATH_LOG10,
        arity: 1,
    },
    RomMethod {
        name: "sinh",
        id: native::MATH_SINH,
        arity: 1,
    },
    RomMethod {
        name: "cosh",
        id: native::MATH_COSH,
        arity: 1,
    },
    RomMethod {
        name: "tanh",
        id: native::MATH_TANH,
        arity: 1,
    },
    RomMethod {
        name: "hypot",
        id: native::MATH_HYPOT,
        arity: 2,
    },
    RomMethod {
        name: "fround",
        id: native::MATH_FROUND,
        arity: 1,
    },
    RomMethod {
        name: "min",
        id: native::MATH_MIN,
        arity: 2,
    },
    RomMethod {
        name: "max",
        id: native::MATH_MAX,
        arity: 2,
    },
    RomMethod {
        name: "sign",
        id: native::MATH_SIGN,
        arity: 1,
    },
    RomMethod {
        name: "imul",
        id: native::MATH_IMUL,
        arity: 2,
    },
    RomMethod {
        name: "clz32",
        id: native::MATH_CLZ32,
        arity: 1,
    },
    RomMethod {
        name: "pow",
        id: native::MATH_POW,
        arity: 2,
    },
    RomMethod {
        name: "random",
        id: native::MATH_RANDOM,
        arity: 0,
    },
];

const JSON_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "parse",
        id: native::JSON_PARSE,
        arity: 1,
    },
    RomMethod {
        name: "stringify",
        id: native::JSON_STRINGIFY,
        arity: 1,
    },
];

const ERROR_PROTO_METHODS: &[RomMethod] = &[RomMethod {
    name: "toString",
    id: native::ERROR_TO_STRING,
    arity: 0,
}];

const GLOBAL_METHODS: &[RomMethod] = &[
    RomMethod {
        name: "isNaN",
        id: native::GLOBAL_IS_NAN,
        arity: 1,
    },
    RomMethod {
        name: "isFinite",
        id: native::GLOBAL_IS_FINITE,
        arity: 1,
    },
    RomMethod {
        name: "parseInt",
        id: native::GLOBAL_PARSE_INT,
        arity: 2,
    },
    RomMethod {
        name: "parseFloat",
        id: native::GLOBAL_PARSE_FLOAT,
        arity: 1,
    },
];

fn rom_methods(rom_id: u32) -> &'static [RomMethod] {
    match rom_id {
        ROM_OBJECT_PROTO => OBJECT_PROTO_METHODS,
        ROM_OBJECT_CTOR => OBJECT_CTOR_METHODS,
        ROM_FUNCTION_PROTO => FUNCTION_PROTO_METHODS,
        ROM_ARRAY_PROTO => ARRAY_PROTO_METHODS,
        ROM_ARRAY_CTOR => ARRAY_CTOR_METHODS,
        ROM_STRING_PROTO => STRING_PROTO_METHODS,
        ROM_STRING_CTOR => STRING_CTOR_METHODS,
        ROM_NUMBER_PROTO => NUMBER_PROTO_METHODS,
        ROM_NUMBER_CTOR => NUMBER_CTOR_METHODS,
        ROM_BOOLEAN_PROTO => BOOLEAN_PROTO_METHODS,
        ROM_MATH_OBJ => MATH_METHODS,
        ROM_JSON_OBJ => JSON_METHODS,
        ROM_ERROR_PROTO => ERROR_PROTO_METHODS,
        ROM_GLOBAL_OBJ => GLOBAL_METHODS,
        _ => &[],
    }
}

pub fn lookup_rom_member(rom_id: u32, atom: AtomId) -> Option<(NativeFnId, u8)> {
    let idx = atom.0 as usize;
    if idx >= ROM_ATOMS.len() {
        return None;
    }
    let name = ROM_ATOMS[idx];
    for m in rom_methods(rom_id) {
        if m.name == name {
            return Some((m.id, m.arity));
        }
    }
    None
}

pub fn lookup_rom_const(rom_id: u32, atom: AtomId) -> Option<Value> {
    let idx = atom.0 as usize;
    if idx >= ROM_ATOMS.len() {
        return None;
    }
    match (rom_id, ROM_ATOMS[idx]) {
        (ROM_GLOBAL_OBJ, "NaN") => Some(Value::NAN),
        (ROM_GLOBAL_OBJ, "Infinity") => Some(Value::from_f64(f64::INFINITY)),
        (ROM_GLOBAL_OBJ, "undefined") => Some(Value::UNDEFINED),
        (ROM_MATH_OBJ, "E") => Some(Value::from_f64(core::f64::consts::E)),
        (ROM_MATH_OBJ, "PI") => Some(Value::from_f64(core::f64::consts::PI)),
        (ROM_MATH_OBJ, "SQRT2") => Some(Value::from_f64(core::f64::consts::SQRT_2)),
        (ROM_MATH_OBJ, "SQRT1_2") => Some(Value::from_f64(core::f64::consts::FRAC_1_SQRT_2)),
        (ROM_MATH_OBJ, "LN2") => Some(Value::from_f64(core::f64::consts::LN_2)),
        (ROM_MATH_OBJ, "LN10") => Some(Value::from_f64(core::f64::consts::LN_10)),
        (ROM_MATH_OBJ, "LOG2E") => Some(Value::from_f64(core::f64::consts::LOG2_E)),
        (ROM_MATH_OBJ, "LOG10E") => Some(Value::from_f64(core::f64::consts::LOG10_E)),
        (ROM_NUMBER_CTOR, "MAX_SAFE_INTEGER") => {
            Some(Value::from_f64(negu_builtins::number::MAX_SAFE_INTEGER))
        }
        (ROM_NUMBER_CTOR, "MIN_SAFE_INTEGER") => {
            Some(Value::from_f64(negu_builtins::number::MIN_SAFE_INTEGER))
        }
        (ROM_NUMBER_CTOR, "MAX_VALUE") => Some(Value::from_f64(negu_builtins::number::MAX_VALUE)),
        (ROM_NUMBER_CTOR, "MIN_VALUE") => Some(Value::from_f64(negu_builtins::number::MIN_VALUE)),
        (ROM_NUMBER_CTOR, "EPSILON") => Some(Value::from_f64(negu_builtins::number::EPSILON)),
        (ROM_NUMBER_CTOR, "POSITIVE_INFINITY") => Some(Value::from_f64(f64::INFINITY)),
        (ROM_NUMBER_CTOR, "NEGATIVE_INFINITY") => Some(Value::from_f64(f64::NEG_INFINITY)),
        (ROM_NUMBER_CTOR, "NaN") => Some(Value::NAN),
        _ => None,
    }
}

pub fn lookup_rom_global_obj(arena: &Arena<'_>, atom: AtomId) -> Option<Value> {
    let idx = atom.0 as usize;
    if idx >= ROM_ATOMS.len() {
        return None;
    }
    match ROM_ATOMS[idx] {
        "Object" => Some(Value::from_object(arena.object_ctor)),
        "Function" => Some(Value::from_object(arena.function_ctor)),
        "Array" => Some(Value::from_object(arena.array_ctor)),
        "String" => Some(Value::from_object(arena.string_ctor)),
        "Number" => Some(Value::from_object(arena.number_ctor)),
        "Boolean" => Some(Value::from_object(arena.boolean_ctor)),
        "Math" => Some(Value::from_object(arena.math_obj)),
        "JSON" => Some(Value::from_object(arena.json_obj)),
        "Error" => Some(Value::from_object(arena.error_ctor)),
        "TypeError" => Some(Value::from_object(arena.type_error_ctor)),
        "RangeError" => Some(Value::from_object(arena.range_error_ctor)),
        "SyntaxError" => Some(Value::from_object(arena.syntax_error_ctor)),
        "ReferenceError" => Some(Value::from_object(arena.reference_error_ctor)),
        "globalThis" => Some(Value::from_object(arena.global_obj)),
        _ => None,
    }
}

fn alloc_native_obj(
    arena: &mut Arena<'_>,
    id: NativeFnId,
    arity: u8,
    name: AtomId,
    is_ctor: bool,
) -> Result<ObjectHandle, FixedError> {
    let h = arena.alloc_object(Some(arena.function_proto), FixedObjKind::NativeFn)?;
    let off = arena.obj_off(h);
    wr_u32(arena.buf, off + OFF_KIND_A, id.0 as u32);
    wr_u32(arena.buf, off + OFF_KIND_B, arity as u32);
    wr_u32(arena.buf, off + OFF_KIND_C, name.0);
    if is_ctor {
        let fl = arena.obj_flags(h) | OBJ_FLAG_CONSTRUCTOR;
        arena.set_obj_flags(h, fl);
    }
    Ok(h)
}

pub fn materialize_native(
    arena: &mut Arena<'_>,
    id: NativeFnId,
    arity: u8,
    name: AtomId,
) -> Result<Value, FixedError> {
    Ok(Value::from_object(alloc_native_obj(
        arena, id, arity, name, false,
    )?))
}

/// Crea exclusivamente los ~24 objetos raíz esenciales (< 2 KiB en el slab).
/// Los métodos de prototipos/constructores y constantes viven en ROM.
pub fn bootstrap_nano(arena: &mut Arena<'_>) -> Result<(), FixedError> {
    arena.empty_str = arena.alloc_string_raw(false, b"")?;
    let a_proto = lookup_rom_str("prototype").unwrap_or(AtomId(1));
    let a_ctor = lookup_rom_str("constructor").unwrap_or(AtomId(2));

    arena.object_proto = arena.alloc_object(None, FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.object_proto, ROM_OBJECT_PROTO);
    arena.set_obj_flags(arena.object_proto, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.function_proto = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.function_proto, ROM_FUNCTION_PROTO);
    arena.set_obj_flags(
        arena.function_proto,
        OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO,
    );

    arena.array_proto = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.array_proto, ROM_ARRAY_PROTO);
    arena.set_obj_flags(arena.array_proto, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.string_proto = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.string_proto, ROM_STRING_PROTO);
    arena.set_obj_flags(arena.string_proto, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.number_proto = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.number_proto, ROM_NUMBER_PROTO);
    arena.set_obj_flags(arena.number_proto, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.boolean_proto = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.boolean_proto, ROM_BOOLEAN_PROTO);
    arena.set_obj_flags(
        arena.boolean_proto,
        OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO,
    );

    arena.error_proto = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.error_proto, ROM_ERROR_PROTO);
    arena.set_obj_flags(arena.error_proto, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.type_error_proto = arena.alloc_object(Some(arena.error_proto), FixedObjKind::Ordinary)?;
    arena.range_error_proto =
        arena.alloc_object(Some(arena.error_proto), FixedObjKind::Ordinary)?;
    arena.syntax_error_proto =
        arena.alloc_object(Some(arena.error_proto), FixedObjKind::Ordinary)?;
    arena.reference_error_proto =
        arena.alloc_object(Some(arena.error_proto), FixedObjKind::Ordinary)?;

    arena.global_obj = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.global_obj, ROM_GLOBAL_OBJ);
    arena.set_obj_flags(arena.global_obj, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.math_obj = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.math_obj, ROM_MATH_OBJ);
    arena.set_obj_flags(arena.math_obj, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.json_obj = arena.alloc_object(Some(arena.object_proto), FixedObjKind::Ordinary)?;
    arena.set_obj_rom_id(arena.json_obj, ROM_JSON_OBJ);
    arena.set_obj_flags(arena.json_obj, OBJ_FLAG_EXTENSIBLE | OBJ_FLAG_ROM_PROTO);

    arena.object_ctor = alloc_native_obj(
        arena,
        native::OBJECT_CTOR,
        1,
        lookup_rom_str("Object").unwrap_or(AtomId(13)),
        true,
    )?;
    arena.set_obj_rom_id(arena.object_ctor, ROM_OBJECT_CTOR);
    arena.set_obj_flags(
        arena.object_ctor,
        arena.obj_flags(arena.object_ctor) | OBJ_FLAG_ROM_PROTO,
    );
    arena.set_own_prop(
        arena.object_ctor,
        a_proto,
        Value::from_object(arena.object_proto),
        PropertyAttrs::READONLY,
        true,
    )?;
    arena.set_own_prop(
        arena.object_proto,
        a_ctor,
        Value::from_object(arena.object_ctor),
        PropertyAttrs::NON_ENUM,
        true,
    )?;

    arena.function_ctor = alloc_native_obj(
        arena,
        native::FUNCTION_CTOR,
        1,
        lookup_rom_str("Function").unwrap_or(AtomId(14)),
        true,
    )?;
    arena.set_own_prop(
        arena.function_ctor,
        a_proto,
        Value::from_object(arena.function_proto),
        PropertyAttrs::READONLY,
        true,
    )?;
    arena.set_own_prop(
        arena.function_proto,
        a_ctor,
        Value::from_object(arena.function_ctor),
        PropertyAttrs::NON_ENUM,
        true,
    )?;

    arena.array_ctor = alloc_native_obj(
        arena,
        native::ARRAY_CTOR,
        1,
        lookup_rom_str("Array").unwrap_or(AtomId(15)),
        true,
    )?;
    arena.set_obj_rom_id(arena.array_ctor, ROM_ARRAY_CTOR);
    arena.set_obj_flags(
        arena.array_ctor,
        arena.obj_flags(arena.array_ctor) | OBJ_FLAG_ROM_PROTO,
    );
    arena.set_own_prop(
        arena.array_ctor,
        a_proto,
        Value::from_object(arena.array_proto),
        PropertyAttrs::READONLY,
        true,
    )?;
    arena.set_own_prop(
        arena.array_proto,
        a_ctor,
        Value::from_object(arena.array_ctor),
        PropertyAttrs::NON_ENUM,
        true,
    )?;

    arena.string_ctor = alloc_native_obj(
        arena,
        native::STRING_CTOR,
        1,
        lookup_rom_str("String").unwrap_or(AtomId(16)),
        true,
    )?;
    arena.set_obj_rom_id(arena.string_ctor, ROM_STRING_CTOR);
    arena.set_obj_flags(
        arena.string_ctor,
        arena.obj_flags(arena.string_ctor) | OBJ_FLAG_ROM_PROTO,
    );
    arena.set_own_prop(
        arena.string_ctor,
        a_proto,
        Value::from_object(arena.string_proto),
        PropertyAttrs::READONLY,
        true,
    )?;
    arena.set_own_prop(
        arena.string_proto,
        a_ctor,
        Value::from_object(arena.string_ctor),
        PropertyAttrs::NON_ENUM,
        true,
    )?;

    arena.number_ctor = alloc_native_obj(
        arena,
        native::NUMBER_CTOR,
        1,
        lookup_rom_str("Number").unwrap_or(AtomId(17)),
        true,
    )?;
    arena.set_obj_rom_id(arena.number_ctor, ROM_NUMBER_CTOR);
    arena.set_obj_flags(
        arena.number_ctor,
        arena.obj_flags(arena.number_ctor) | OBJ_FLAG_ROM_PROTO,
    );
    arena.set_own_prop(
        arena.number_ctor,
        a_proto,
        Value::from_object(arena.number_proto),
        PropertyAttrs::READONLY,
        true,
    )?;
    arena.set_own_prop(
        arena.number_proto,
        a_ctor,
        Value::from_object(arena.number_ctor),
        PropertyAttrs::NON_ENUM,
        true,
    )?;

    arena.boolean_ctor = alloc_native_obj(
        arena,
        native::BOOLEAN_CTOR,
        1,
        lookup_rom_str("Boolean").unwrap_or(AtomId(18)),
        true,
    )?;
    arena.set_own_prop(
        arena.boolean_ctor,
        a_proto,
        Value::from_object(arena.boolean_proto),
        PropertyAttrs::READONLY,
        true,
    )?;
    arena.set_own_prop(
        arena.boolean_proto,
        a_ctor,
        Value::from_object(arena.boolean_ctor),
        PropertyAttrs::NON_ENUM,
        true,
    )?;

    let a_name = lookup_rom_str("name").unwrap_or(AtomId(5));
    let a_msg = lookup_rom_str("message").unwrap_or(AtomId(4));
    let empty_val = Value::from_string(arena.empty_str);

    for (name, id, proto, slot) in [
        ("Error", native::ERROR_CTOR, arena.error_proto, 0usize),
        (
            "TypeError",
            native::TYPE_ERROR_CTOR,
            arena.type_error_proto,
            1,
        ),
        (
            "RangeError",
            native::RANGE_ERROR_CTOR,
            arena.range_error_proto,
            2,
        ),
        (
            "SyntaxError",
            native::SYNTAX_ERROR_CTOR,
            arena.syntax_error_proto,
            3,
        ),
        (
            "ReferenceError",
            native::REF_ERROR_CTOR,
            arena.reference_error_proto,
            4,
        ),
    ] {
        let atom = lookup_rom_str(name).unwrap_or(AtomId(21));
        let ctor = alloc_native_obj(arena, id, 1, atom, true)?;
        if slot > 0 {
            arena.set_obj_proto(ctor, Some(arena.error_ctor));
        }
        arena.set_own_prop(
            ctor,
            a_proto,
            Value::from_object(proto),
            PropertyAttrs::READONLY,
            true,
        )?;
        arena.set_own_prop(
            proto,
            a_ctor,
            Value::from_object(ctor),
            PropertyAttrs::NON_ENUM,
            true,
        )?;
        let ns = arena.alloc_string_raw(false, name.as_bytes())?;
        arena.set_own_prop(
            proto,
            a_name,
            Value::from_string(ns),
            PropertyAttrs::NON_ENUM,
            true,
        )?;
        arena.set_own_prop(proto, a_msg, empty_val, PropertyAttrs::NON_ENUM, true)?;
        match slot {
            0 => arena.error_ctor = ctor,
            1 => arena.type_error_ctor = ctor,
            2 => arena.range_error_ctor = ctor,
            3 => arena.syntax_error_ctor = ctor,
            _ => arena.reference_error_ctor = ctor,
        }
    }
    Ok(())
}

// --- Utilidades de coerción/cadena sin `alloc` ---

fn ascii_lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b + 32 } else { b }
}

fn ascii_upper(b: u8) -> u8 {
    if b.is_ascii_lowercase() { b - 32 } else { b }
}

fn is_ws_u16(u: u16) -> bool {
    matches!(
        u,
        0x0009 | 0x000A | 0x000B | 0x000C | 0x000D | 0x0020 | 0x00A0 | 0x1680 | 0x2000
            ..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

pub fn to_int32(n: f64) -> i32 {
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let two32 = 4_294_967_296.0f64;
    let t = negu_builtins::math::trunc(n) % two32;
    let m = if t < 0.0 { t + two32 } else { t };
    if m >= 2_147_483_648.0 {
        (m - two32) as i32
    } else {
        m as i32
    }
}

pub fn to_uint32(n: f64) -> u32 {
    to_int32(n) as u32
}

pub fn to_integer_or_inf(n: f64) -> f64 {
    if n.is_nan() || n == 0.0 {
        0.0
    } else if n.is_infinite() {
        n
    } else {
        negu_builtins::math::trunc(n)
    }
}

fn parse_radix_int(bytes: &[u8], radix_arg: f64) -> f64 {
    let mut i = 0;
    while i < bytes.len() && is_ws_u16(bytes[i] as u16) {
        i += 1;
    }
    let mut neg = false;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        neg = bytes[i] == b'-';
        i += 1;
    }
    let mut r = to_int32(radix_arg);
    let strip_prefix = if r == 0 {
        r = 10;
        true
    } else if r == 16 {
        true
    } else if !(2..=36).contains(&r) {
        return f64::NAN;
    } else {
        false
    };
    if strip_prefix
        && i + 1 < bytes.len()
        && bytes[i] == b'0'
        && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
    {
        r = 16;
        i += 2;
    }
    let ru = r as u32;
    let mut acc = 0.0f64;
    let mut any = false;
    while i < bytes.len() {
        let b = bytes[i];
        let d = match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'a'..=b'z' => (b - b'a' + 10) as u32,
            b'A'..=b'Z' => (b - b'A' + 10) as u32,
            _ => break,
        };
        if d >= ru {
            break;
        }
        any = true;
        acc = acc * (ru as f64) + (d as f64);
        i += 1;
    }
    if !any {
        f64::NAN
    } else if neg {
        -acc
    } else {
        acc
    }
}

fn parse_float_bytes(bytes: &[u8]) -> f64 {
    let mut i = 0;
    while i < bytes.len() && is_ws_u16(bytes[i] as u16) {
        i += 1;
    }
    let rest = &bytes[i..];
    if rest.starts_with(b"Infinity") || rest.starts_with(b"+Infinity") {
        return f64::INFINITY;
    }
    if rest.starts_with(b"-Infinity") {
        return f64::NEG_INFINITY;
    }
    let mut end = 0;
    if end < rest.len() && (rest[end] == b'+' || rest[end] == b'-') {
        end += 1;
    }
    let mut digits = false;
    while end < rest.len() && rest[end].is_ascii_digit() {
        digits = true;
        end += 1;
    }
    if end < rest.len() && rest[end] == b'.' {
        end += 1;
        while end < rest.len() && rest[end].is_ascii_digit() {
            digits = true;
            end += 1;
        }
    }
    if !digits {
        return f64::NAN;
    }
    let saved = end;
    if end < rest.len() && (rest[end] == b'e' || rest[end] == b'E') {
        end += 1;
        if end < rest.len() && (rest[end] == b'+' || rest[end] == b'-') {
            end += 1;
        }
        let exp_s = end;
        while end < rest.len() && rest[end].is_ascii_digit() {
            end += 1;
        }
        if end == exp_s {
            end = saved;
        }
    }
    core::str::from_utf8(&rest[..end])
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(f64::NAN)
}

fn format_num_radix(n: f64, radix: u32, out: &mut [u8]) -> usize {
    if !n.is_finite() || radix == 10 {
        return format_f64_into(n, out);
    }
    let neg = n < 0.0;
    let mut v = if neg { -n } else { n };
    let mut int_part = math::trunc(v) as u64;
    let mut tmp = [0u8; 80];
    let mut p = 0;
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if int_part == 0 {
        tmp[p] = b'0';
        p += 1;
    } else {
        while int_part > 0 && p < tmp.len() {
            tmp[p] = DIGITS[(int_part % radix as u64) as usize];
            int_part /= radix as u64;
            p += 1;
        }
    }
    let mut pos = 0;
    if neg && pos < out.len() {
        out[pos] = b'-';
        pos += 1;
    }
    for i in (0..p).rev() {
        if pos < out.len() {
            out[pos] = tmp[i];
            pos += 1;
        }
    }
    let _ = v;
    v -= math::trunc(v);
    if v > 0.0 && pos + 1 < out.len() {
        out[pos] = b'.';
        pos += 1;
        for _ in 0..8 {
            v *= radix as f64;
            let d = math::floor(v) as usize;
            if pos < out.len() {
                out[pos] = DIGITS[d.min(35)];
                pos += 1;
            }
            v -= d as f64;
            if v == 0.0 {
                break;
            }
        }
    }
    pos
}

fn str_to_ascii_slice(arena: &Arena<'_>, sh: StringHandle, buf: &mut [u8]) -> usize {
    let len = arena.str_len(sh).min(buf.len());
    for (i, slot) in buf.iter_mut().take(len).enumerate() {
        *slot = arena.str_code_unit(sh, i).unwrap_or(0) as u8;
    }
    len
}

fn js_str_index_of(
    arena: &Arena<'_>,
    hay: StringHandle,
    needle: StringHandle,
    from: usize,
) -> Option<usize> {
    let hlen = arena.str_len(hay);
    let nlen = arena.str_len(needle);
    let start = from.min(hlen);
    if nlen == 0 {
        return Some(start);
    }
    if nlen > hlen.saturating_sub(start) {
        return None;
    }
    let limit = hlen - nlen;
    'outer: for i in start..=limit {
        for j in 0..nlen {
            if arena.str_code_unit(hay, i + j) != arena.str_code_unit(needle, j) {
                continue 'outer;
            }
        }
        return Some(i);
    }
    None
}

fn js_str_last_index_of(
    arena: &Arena<'_>,
    hay: StringHandle,
    needle: StringHandle,
    from: usize,
) -> Option<usize> {
    let hlen = arena.str_len(hay);
    let nlen = arena.str_len(needle);
    if nlen > hlen {
        return None;
    }
    let start = from.min(hlen - nlen);
    if nlen == 0 {
        return Some(start);
    }
    'outer: for i in (0..=start).rev() {
        for j in 0..nlen {
            if arena.str_code_unit(hay, i + j) != arena.str_code_unit(needle, j) {
                continue 'outer;
            }
        }
        return Some(i);
    }
    None
}

fn js_str_slice(
    arena: &mut Arena<'_>,
    sh: StringHandle,
    start: usize,
    end: usize,
) -> Result<StringHandle, FixedError> {
    let len = arena.str_len(sh);
    let s = start.min(len);
    let e = end.min(len);
    if s >= e {
        return Ok(arena.empty_str);
    }
    let mark = arena.root_len;
    arena.push_root(Value::from_string(sh))?;
    let is_u16 = arena.str_is_utf16(sh);
    let res = if !is_u16 {
        let mut tmp = [0u8; 256];
        let n = e - s;
        if n <= tmp.len() {
            let bytes = arena.str_bytes(sh);
            tmp[..n].copy_from_slice(&bytes[s..e]);
            arena.alloc_string_raw(false, &tmp[..n])
        } else {
            let rel =
                arena.alloc_slab_block(crate::fixed::arena::OWNER_STRING, NONE_U32, n, true)?;
            let src = arena.slab_payload_abs(rd_u32(arena.buf, arena.str_off(sh) + 8)) + s;
            let dst = arena.slab_payload_abs(rel);
            arena.buf.copy_within(src..src + n, dst);
            let h = finish_raw_str(arena, rel, false, n, n);
            if h.is_err() {
                arena.free_slab_block(rel);
            }
            h
        }
    } else {
        let n = e - s;
        let byte_len = n.checked_mul(2).ok_or(FixedError::OutOfMemory)?;
        let rel =
            arena.alloc_slab_block(crate::fixed::arena::OWNER_STRING, NONE_U32, byte_len, true)?;
        let src = arena.slab_payload_abs(rd_u32(arena.buf, arena.str_off(sh) + 8)) + s * 2;
        let dst = arena.slab_payload_abs(rel);
        arena.buf.copy_within(src..src + byte_len, dst);
        let h = finish_raw_str(arena, rel, true, n, byte_len);
        if h.is_err() {
            arena.free_slab_block(rel);
        }
        h
    };
    arena.truncate_roots(mark);
    res
}

fn finish_raw_str(
    arena: &mut Arena<'_>,
    rel: u32,
    is_u16: bool,
    units: usize,
    byte_len: usize,
) -> Result<StringHandle, FixedError> {
    if arena.free_str_head == NONE_U32 {
        arena.collect_and_compact();
        if arena.free_str_head == NONE_U32 {
            return Err(FixedError::OutOfMemory);
        }
    }
    let idx = arena.free_str_head;
    wr_u32(arena.buf, arena.layout.slab_off + rel as usize + 4, idx);
    let off = arena.layout.strings_off + (idx as usize) * crate::fixed::arena::STR_SLOT_BYTES;
    let next = rd_u32(arena.buf, off + 4);
    arena.buf[off] = 1;
    arena.buf[off + 1] = u8::from(is_u16);
    wr_u32(arena.buf, off + 4, units as u32);
    wr_u32(arena.buf, off + 8, rel);
    wr_u32(arena.buf, off + 12, byte_len as u32);
    arena.free_str_head = next;
    arena.live_strings += 1;
    Ok(StringHandle(idx))
}

// --- Despacho principal de builtins de capa 1 ---

pub fn call_native(
    vm: &mut FixedVm<'_, '_, '_>,
    id: NativeFnId,
    this_val: Value,
    args: &[Value],
) -> Result<Value, FixedError> {
    let a0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    let a1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let a2 = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    match id {
        // --- Object ---
        native::OBJECT_CTOR => {
            if a0.is_null() || a0.is_undefined() {
                return Ok(Value::from_object(vm.arena.alloc_object(
                    Some(vm.arena.object_proto),
                    FixedObjKind::Ordinary,
                )?));
            }
            if a0.is_object() {
                return Ok(a0);
            }
            let proto = if a0.is_string() {
                vm.arena.string_proto
            } else if a0.is_number() {
                vm.arena.number_proto
            } else {
                vm.arena.boolean_proto
            };
            let h = vm
                .arena
                .alloc_object(Some(proto), FixedObjKind::PrimitiveWrapper)?;
            let off = vm.arena.obj_off(h);
            wr_val(vm.arena.buf, off + OFF_VAL0, a0);
            Ok(Value::from_object(h))
        }
        native::OBJECT_IS => Ok(Value::from_bool(a0.same_value(a1))),
        native::OBJECT_CREATE => {
            let proto = if a0.is_null() {
                None
            } else if let Some(h) = a0.as_object() {
                Some(h)
            } else {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Object prototype must be an object or null",
                ));
            };
            let obj = vm.arena.alloc_object(proto, FixedObjKind::Ordinary)?;
            if let Some(props) = a1.as_object() {
                let mark = vm.arena.root_len;
                vm.arena.push_root(Value::from_object(obj))?;
                vm.arena.push_root(Value::from_object(props))?;
                let res = define_properties_from(vm, obj, props);
                vm.arena.truncate_roots(mark);
                res?;
            }
            Ok(Value::from_object(obj))
        }
        native::OBJECT_GET_PROTO => {
            if let Some(h) = a0.as_object() {
                Ok(vm
                    .arena
                    .obj_proto(h)
                    .map_or(Value::NULL, Value::from_object))
            } else if a0.is_string() {
                Ok(Value::from_object(vm.arena.string_proto))
            } else if a0.is_number() {
                Ok(Value::from_object(vm.arena.number_proto))
            } else if a0.is_bool() {
                Ok(Value::from_object(vm.arena.boolean_proto))
            } else {
                Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Cannot convert undefined or null to object",
                ))
            }
        }
        native::OBJECT_SET_PROTO => {
            let Some(h) = a0.as_object() else {
                return Ok(a0);
            };
            let proto = if a1.is_null() {
                None
            } else if let Some(p) = a1.as_object() {
                Some(p)
            } else {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Object prototype must be an object or null",
                ));
            };
            vm.arena.set_obj_proto(h, proto);
            Ok(a0)
        }
        native::OBJECT_HAS_OWN | native::OBJECT_STATIC_HAS_OWN => {
            let (obj, key_v) = if id == native::OBJECT_STATIC_HAS_OWN {
                if a0.is_null() || a0.is_undefined() {
                    return Err(vm.throw_error(
                        JsErrorKind::TypeError,
                        "Cannot convert undefined or null to object",
                    ));
                }
                (a0, a1)
            } else {
                (this_val, a0)
            };
            let Some(h) = obj.as_object() else {
                return Ok(Value::FALSE);
            };
            let atom = vm.to_prop_key(key_v)?;
            if vm.arena.obj_kind(h) == FixedObjKind::Array {
                if atom == AtomId(0) {
                    return Ok(Value::TRUE);
                }
                if let Some(i) = vm.parse_atom_index(atom) {
                    return Ok(Value::from_bool(vm.arena.array_has(h, i)));
                }
            }
            if vm.arena.obj_kind(h) == FixedObjKind::Function
                && atom == negu_runtime::atom::well_known::PROTOTYPE
                && !vm.is_arrow_fn(h)
            {
                return Ok(Value::TRUE);
            }
            Ok(Value::from_bool(vm.arena.find_own_prop(h, atom).is_some()))
        }
        native::OBJECT_KEYS
        | native::OBJECT_VALUES
        | native::OBJECT_ENTRIES
        | native::OBJECT_GET_OWN_PROP_NAMES => {
            let enum_only = id != native::OBJECT_GET_OWN_PROP_NAMES;
            let Some(h) = a0.as_object() else {
                return Ok(Value::from_object(
                    vm.arena
                        .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?,
                ));
            };
            let out = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(h))?;
            vm.arena.push_root(Value::from_object(out))?;
            let r = (|| -> Result<(), FixedError> {
                if vm.arena.obj_kind(h) == FixedObjKind::Array {
                    let alen = vm.arena.array_len(h);
                    for i in 0..alen {
                        if vm.arena.array_has(h, i) {
                            let val = match id {
                                native::OBJECT_KEYS | native::OBJECT_GET_OWN_PROP_NAMES => {
                                    let mut nbuf = [0u8; 16];
                                    let n = format_f64_into(i as f64, &mut nbuf);
                                    Value::from_string(
                                        vm.arena.alloc_string_raw(false, &nbuf[..n])?,
                                    )
                                }
                                native::OBJECT_VALUES => vm.arena.array_get(h, i),
                                _ => {
                                    let pair = vm.arena.alloc_object(
                                        Some(vm.arena.array_proto),
                                        FixedObjKind::Array,
                                    )?;
                                    let mut nbuf = [0u8; 16];
                                    let n = format_f64_into(i as f64, &mut nbuf);
                                    let ks = Value::from_string(
                                        vm.arena.alloc_string_raw(false, &nbuf[..n])?,
                                    );
                                    let v = vm.arena.array_get(h, i);
                                    vm.arena.array_push(pair, ks)?;
                                    vm.arena.array_push(pair, v)?;
                                    Value::from_object(pair)
                                }
                            };
                            vm.arena.array_push(out, val)?;
                        }
                    }
                    if !enum_only {
                        let ls = Value::from_string(vm.arena.alloc_string_raw(false, b"length")?);
                        vm.arena.array_push(out, ls)?;
                    }
                }
                let nprops = vm.arena.own_prop_count(h);
                for i in 0..nprops {
                    let Some((atom, attrs, val)) = vm.arena.own_prop_at(h, i) else {
                        break;
                    };
                    if enum_only && !attrs.is_enumerable() {
                        continue;
                    }
                    let elem = match id {
                        native::OBJECT_KEYS | native::OBJECT_GET_OWN_PROP_NAMES => {
                            Value::from_string(vm.arena.alloc_string_from_atom(atom)?)
                        }
                        native::OBJECT_VALUES => {
                            if attrs.is_accessor() {
                                vm.read_accessor(val, Value::from_object(h))?
                            } else {
                                val
                            }
                        }
                        _ => {
                            let pair = vm
                                .arena
                                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
                            let ks = Value::from_string(vm.arena.alloc_string_from_atom(atom)?);
                            let v = if attrs.is_accessor() {
                                vm.read_accessor(val, Value::from_object(h))?
                            } else {
                                val
                            };
                            vm.arena.array_push(pair, ks)?;
                            vm.arena.array_push(pair, v)?;
                            Value::from_object(pair)
                        }
                    };
                    vm.arena.array_push(out, elem)?;
                }
                Ok(())
            })();
            vm.arena.truncate_roots(mark);
            r?;
            Ok(Value::from_object(out))
        }
        native::OBJECT_ASSIGN => {
            let Some(target) = a0.as_object() else {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Cannot convert undefined or null to object",
                ));
            };
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(target))?;
            let r = (|| -> Result<(), FixedError> {
                for &src_v in args.iter().skip(1) {
                    let Some(src) = src_v.as_object() else {
                        continue;
                    };
                    let nprops = vm.arena.own_prop_count(src);
                    for i in 0..nprops {
                        let Some((atom, attrs, val)) = vm.arena.own_prop_at(src, i) else {
                            break;
                        };
                        if !attrs.is_enumerable() {
                            continue;
                        }
                        let v = if attrs.is_accessor() {
                            vm.read_accessor(val, Value::from_object(src))?
                        } else {
                            val
                        };
                        vm.set_prop_atom(target, atom, v)?;
                    }
                }
                Ok(())
            })();
            vm.arena.truncate_roots(mark);
            r?;
            Ok(Value::from_object(target))
        }
        native::OBJECT_DEFINE_PROPERTY => {
            let Some(obj) = a0.as_object() else {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Object.defineProperty called on non-object",
                ));
            };
            let atom = vm.to_prop_key(a1)?;
            let Some(desc) = a2.as_object() else {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Property description must be an object",
                ));
            };
            define_property_from_desc(vm, obj, atom, desc)?;
            Ok(Value::from_object(obj))
        }
        native::OBJECT_DEFINE_PROPERTIES => {
            let Some(obj) = a0.as_object() else {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Object.defineProperties called on non-object",
                ));
            };
            if let Some(props) = a1.as_object() {
                define_properties_from(vm, obj, props)?;
            }
            Ok(Value::from_object(obj))
        }
        native::OBJECT_GET_OWN_PROP_DESC => {
            let Some(obj) = a0.as_object() else {
                return Ok(Value::UNDEFINED);
            };
            let atom = vm.to_prop_key(a1)?;
            if atom == negu_runtime::atom::well_known::PROTOTYPE
                && vm.arena.obj_kind(obj) == FixedObjKind::Function
            {
                let _ = vm.ensure_fn_prototype(obj)?;
            }
            let Some((_, attrs, val)) = vm.arena.find_own_prop(obj, atom) else {
                return Ok(Value::UNDEFINED);
            };
            let out = vm
                .arena
                .alloc_object(Some(vm.arena.object_proto), FixedObjKind::Ordinary)?;
            let a_enum = lookup_rom_str("enumerable").unwrap_or(AtomId(1));
            let a_conf = lookup_rom_str("configurable").unwrap_or(AtomId(1));
            if attrs.is_accessor() {
                let (g, s) = if let Some(acc) = val.as_object() {
                    let off = vm.arena.obj_off(acc);
                    (
                        rd_val(vm.arena.buf, off + OFF_VAL0),
                        rd_val(vm.arena.buf, off + OFF_VAL1),
                    )
                } else {
                    (Value::UNDEFINED, Value::UNDEFINED)
                };
                vm.arena.set_own_prop(
                    out,
                    lookup_rom_str("get").unwrap_or(AtomId(1)),
                    g,
                    PropertyAttrs::DATA_DEFAULT,
                    true,
                )?;
                vm.arena.set_own_prop(
                    out,
                    lookup_rom_str("set").unwrap_or(AtomId(1)),
                    s,
                    PropertyAttrs::DATA_DEFAULT,
                    true,
                )?;
            } else {
                vm.arena.set_own_prop(
                    out,
                    lookup_rom_str("value").unwrap_or(AtomId(6)),
                    val,
                    PropertyAttrs::DATA_DEFAULT,
                    true,
                )?;
                vm.arena.set_own_prop(
                    out,
                    lookup_rom_str("writable").unwrap_or(AtomId(1)),
                    Value::from_bool(attrs.is_writable()),
                    PropertyAttrs::DATA_DEFAULT,
                    true,
                )?;
            }
            vm.arena.set_own_prop(
                out,
                a_enum,
                Value::from_bool(attrs.is_enumerable()),
                PropertyAttrs::DATA_DEFAULT,
                true,
            )?;
            vm.arena.set_own_prop(
                out,
                a_conf,
                Value::from_bool(attrs.is_configurable()),
                PropertyAttrs::DATA_DEFAULT,
                true,
            )?;
            Ok(Value::from_object(out))
        }
        native::OBJECT_FREEZE | native::OBJECT_SEAL | native::OBJECT_PREVENT_EXT => {
            if let Some(h) = a0.as_object() {
                let fl = vm.arena.obj_flags(h) & !OBJ_FLAG_EXTENSIBLE;
                vm.arena.set_obj_flags(h, fl);
                if id == native::OBJECT_FREEZE && vm.arena.obj_kind(h) == FixedObjKind::Array {
                    vm.arena
                        .set_obj_flags(h, fl | crate::fixed::arena::OBJ_FLAG_ARRAY_LEN_RO);
                }
                if id != native::OBJECT_PREVENT_EXT {
                    let n = vm.arena.own_prop_count(h);
                    for i in 0..n {
                        if let Some((atom, attrs, val)) = vm.arena.own_prop_at(h, i) {
                            let new_a = if id == native::OBJECT_FREEZE {
                                PropertyAttrs(
                                    attrs.0
                                        & !(PropertyAttrs::WRITABLE | PropertyAttrs::CONFIGURABLE),
                                )
                            } else {
                                PropertyAttrs(attrs.0 & !PropertyAttrs::CONFIGURABLE)
                            };
                            let _ = vm.arena.set_own_prop(h, atom, val, new_a, true)?;
                        }
                    }
                }
            }
            Ok(a0)
        }
        native::OBJECT_IS_EXTENSIBLE => {
            Ok(Value::from_bool(a0.as_object().is_some_and(|h| {
                (vm.arena.obj_flags(h) & OBJ_FLAG_EXTENSIBLE) != 0
            })))
        }
        native::OBJECT_IS_FROZEN | native::OBJECT_IS_SEALED => {
            let Some(h) = a0.as_object() else {
                return Ok(Value::TRUE);
            };
            if (vm.arena.obj_flags(h) & OBJ_FLAG_EXTENSIBLE) != 0 {
                return Ok(Value::FALSE);
            }
            let n = vm.arena.own_prop_count(h);
            for i in 0..n {
                if let Some((_, attrs, _)) = vm.arena.own_prop_at(h, i) {
                    if attrs.is_configurable()
                        || (id == native::OBJECT_IS_FROZEN
                            && !attrs.is_accessor()
                            && attrs.is_writable())
                    {
                        return Ok(Value::FALSE);
                    }
                }
            }
            Ok(Value::TRUE)
        }
        native::OBJECT_IS_PROTO_OF => {
            let Some(mut cur) = a0.as_object() else {
                return Ok(Value::FALSE);
            };
            let Some(target) = this_val.as_object() else {
                return Ok(Value::FALSE);
            };
            while let Some(p) = vm.arena.obj_proto(cur) {
                if p == target {
                    return Ok(Value::TRUE);
                }
                cur = p;
            }
            Ok(Value::FALSE)
        }
        native::OBJECT_PROP_IS_ENUM => {
            let Some(h) = this_val.as_object() else {
                return Ok(Value::FALSE);
            };
            let atom = vm.to_prop_key(a0)?;
            Ok(Value::from_bool(
                vm.arena
                    .find_own_prop(h, atom)
                    .is_some_and(|(_, a, _)| a.is_enumerable()),
            ))
        }
        native::OBJECT_VALUE_OF => Ok(this_val),
        native::OBJECT_TO_STRING => {
            let tag = if this_val.is_undefined() {
                "[object Undefined]"
            } else if this_val.is_null() {
                "[object Null]"
            } else if this_val.is_bool() {
                "[object Boolean]"
            } else if this_val.is_number() {
                "[object Number]"
            } else if this_val.is_string() {
                "[object String]"
            } else if let Some(h) = this_val.as_object() {
                match vm.arena.obj_kind(h) {
                    FixedObjKind::Array => "[object Array]",
                    FixedObjKind::Function
                    | FixedObjKind::NativeFn
                    | FixedObjKind::HostFn
                    | FixedObjKind::BoundFunction => "[object Function]",
                    FixedObjKind::Error => "[object Error]",
                    _ => "[object Object]",
                }
            } else {
                "[object Object]"
            };
            Ok(Value::from_string(
                vm.arena.alloc_string_raw(false, tag.as_bytes())?,
            ))
        }
        native::OBJECT_FROM_ENTRIES => {
            let out = vm
                .arena
                .alloc_object(Some(vm.arena.object_proto), FixedObjKind::Ordinary)?;
            if let Some(arr) = a0.as_object()
                && vm.arena.obj_kind(arr) == FixedObjKind::Array
            {
                let len = vm.arena.array_len(arr);
                for i in 0..len {
                    if let Some(pair) = vm.arena.array_get(arr, i).as_object()
                        && vm.arena.obj_kind(pair) == FixedObjKind::Array
                    {
                        let k = vm.arena.array_get(pair, 0);
                        let v = vm.arena.array_get(pair, 1);
                        let atom = vm.to_prop_key(k)?;
                        vm.arena
                            .set_own_prop(out, atom, v, PropertyAttrs::DATA_DEFAULT, true)?;
                    }
                }
            }
            Ok(Value::from_object(out))
        }

        // --- Function ---
        native::FUNCTION_CTOR => Err(vm.throw_error(
            JsErrorKind::TypeError,
            "Function constructor is disabled in Nano",
        )),
        native::FN_CALL => {
            let call_args = if args.len() > 1 { &args[1..] } else { &[] };
            vm.call_value(this_val, a0, call_args)
        }
        native::FN_APPLY => {
            let mut tmp = [Value::UNDEFINED; 16];
            let mut count = 0usize;
            if let Some(arr) = a1.as_object()
                && vm.arena.obj_kind(arr) == FixedObjKind::Array
            {
                let n = vm.arena.array_len(arr).min(tmp.len());
                for (i, slot) in tmp.iter_mut().take(n).enumerate() {
                    *slot = vm.arena.array_get(arr, i);
                }
                count = n;
            }
            vm.call_value(this_val, a0, &tmp[..count])
        }
        native::FN_BIND => {
            let Some(tgt) = this_val.as_object() else {
                return Err(
                    vm.throw_error(JsErrorKind::TypeError, "Bind must be called on a function")
                );
            };
            let bargs = if args.len() > 1 { &args[1..] } else { &[] };
            let bh = vm
                .arena
                .alloc_object(Some(vm.arena.function_proto), FixedObjKind::BoundFunction)?;
            let off = vm.arena.obj_off(bh);
            wr_u32(vm.arena.buf, off + OFF_KIND_A, tgt.0);
            wr_u32(vm.arena.buf, off + OFF_KIND_B, bargs.len() as u32);
            wr_val(vm.arena.buf, off + OFF_VAL0, a0);
            if !bargs.is_empty() {
                let rel = vm.arena.alloc_slab_block(
                    crate::fixed::arena::OWNER_OBJ_BOUND,
                    bh.0,
                    bargs.len() * 8,
                    true,
                )?;
                let base = vm.arena.slab_payload_abs(rel);
                for (i, &v) in bargs.iter().enumerate() {
                    wr_val(vm.arena.buf, base + i * 8, v);
                }
                wr_u32(
                    vm.arena.buf,
                    vm.arena.obj_off(bh) + crate::fixed::arena::OFF_KIND_OFF,
                    rel,
                );
            }
            Ok(Value::from_object(bh))
        }
        native::FUNCTION_TO_STRING => Ok(Value::from_string(
            vm.arena
                .alloc_string_raw(false, b"function () { [native code] }")?,
        )),

        // --- Array ---
        native::ARRAY_IS_ARRAY => {
            Ok(Value::from_bool(a0.as_object().is_some_and(|h| {
                vm.arena.obj_kind(h) == FixedObjKind::Array
            })))
        }
        native::ARRAY_CTOR => {
            let arr = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            if args.len() == 1 && a0.is_number() {
                let n = a0.as_number().unwrap_or(0.0);
                let len = to_uint32(n);
                if (len as f64) != n {
                    return Err(vm.throw_error(JsErrorKind::RangeError, "Invalid array length"));
                }
                let _ = vm.arena.array_set_len(arr, len as usize)?;
            } else {
                for &v in args {
                    vm.arena.array_push(arr, v)?;
                }
            }
            Ok(Value::from_object(arr))
        }
        native::ARRAY_OF => {
            let arr = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            for &v in args {
                vm.arena.array_push(arr, v)?;
            }
            Ok(Value::from_object(arr))
        }
        native::ARRAY_FROM => {
            let arr = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            let map_fn = if a1.is_undefined() { None } else { Some(a1) };
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(arr))?;
            vm.arena.push_root(a0)?;
            let r = (|| -> Result<(), FixedError> {
                if let Some(sh) = a0.as_string() {
                    let len = vm.arena.str_len(sh);
                    let mut i = 0;
                    while i < len {
                        let u0 = vm.arena.str_code_unit(sh, i).unwrap_or(0);
                        let (ch_str, next_i) = if (0xD800..=0xDBFF).contains(&u0)
                            && i + 1 < len
                            && let Some(u1) = vm.arena.str_code_unit(sh, i + 1)
                            && (0xDC00..=0xDFFF).contains(&u1)
                        {
                            let mut b = [0u8; 4];
                            b[0..2].copy_from_slice(&u0.to_le_bytes());
                            b[2..4].copy_from_slice(&u1.to_le_bytes());
                            (vm.arena.alloc_string_raw(true, &b)?, i + 2)
                        } else if u0 <= 0xFF {
                            (vm.arena.alloc_string_raw(false, &[u0 as u8])?, i + 1)
                        } else {
                            (vm.arena.alloc_string_raw(true, &u0.to_le_bytes())?, i + 1)
                        };
                        let elem = if let Some(mf) = map_fn {
                            vm.call_value(
                                mf,
                                Value::UNDEFINED,
                                &[
                                    Value::from_string(ch_str),
                                    Value::from_int32(vm.arena.array_len(arr) as i32),
                                ],
                            )?
                        } else {
                            Value::from_string(ch_str)
                        };
                        vm.arena.array_push(arr, elem)?;
                        i = next_i;
                    }
                } else if let Some(src) = a0.as_object() {
                    let len = if vm.arena.obj_kind(src) == FixedObjKind::Array {
                        vm.arena.array_len(src)
                    } else {
                        let lv = vm.get_prop_atom(src, AtomId(0))?;
                        to_uint32(vm.to_number(lv)) as usize
                    };
                    for i in 0..len {
                        let v = if vm.arena.obj_kind(src) == FixedObjKind::Array {
                            vm.arena.array_get(src, i)
                        } else {
                            let mut nb = [0u8; 16];
                            let n = format_f64_into(i as f64, &mut nb);
                            let ka = vm.arena.intern_atom(false, &nb[..n])?;
                            vm.get_prop_atom(src, ka)?
                        };
                        let elem = if let Some(mf) = map_fn {
                            vm.call_value(mf, Value::UNDEFINED, &[v, Value::from_int32(i as i32)])?
                        } else {
                            v
                        };
                        vm.arena.array_push(arr, elem)?;
                    }
                }
                Ok(())
            })();
            vm.arena.truncate_roots(mark);
            r?;
            Ok(Value::from_object(arr))
        }
        native::ARRAY_PUSH => {
            let Some(arr) = this_val.as_object() else {
                return Err(vm.throw_error(JsErrorKind::TypeError, "Not an array"));
            };
            for &v in args {
                vm.arena.array_push(arr, v)?;
            }
            Ok(Value::from_int32(vm.arena.array_len(arr) as i32))
        }
        native::ARRAY_POP => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::UNDEFINED);
            };
            Ok(vm.arena.array_pop(arr))
        }
        native::ARRAY_SHIFT => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::UNDEFINED);
            };
            let len = vm.arena.array_len(arr);
            if len == 0 {
                return Ok(Value::UNDEFINED);
            }
            let first = vm.arena.array_get(arr, 0);
            for i in 1..len {
                let v = vm.arena.array_get(arr, i);
                vm.arena.array_set(arr, i - 1, v)?;
            }
            vm.arena.array_truncate(arr, len - 1);
            Ok(first)
        }
        native::ARRAY_UNSHIFT => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::from_int32(0));
            };
            let old_len = vm.arena.array_len(arr);
            let add = args.len();
            if add > 0 {
                for i in (0..old_len).rev() {
                    let v = vm.arena.array_get(arr, i);
                    vm.arena.array_set(arr, i + add, v)?;
                }
                for (i, &v) in args.iter().enumerate() {
                    vm.arena.array_set(arr, i, v)?;
                }
            }
            Ok(Value::from_int32((old_len + add) as i32))
        }
        native::ARRAY_SLICE => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::from_object(
                    vm.arena
                        .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?,
                ));
            };
            let len = vm.arena.array_len(arr) as i64;
            let s = resolve_rel(vm.to_number(a0), len);
            let e = if a1.is_undefined() {
                len
            } else {
                resolve_rel(vm.to_number(a1), len)
            };
            let out = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            for i in s..e {
                let v = vm.arena.array_get(arr, i as usize);
                vm.arena.array_push(out, v)?;
            }
            Ok(Value::from_object(out))
        }
        native::ARRAY_JOIN | native::ARRAY_TO_STRING => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::from_string(vm.arena.empty_str));
            };
            let sep = if id == native::ARRAY_TO_STRING || a0.is_undefined() {
                vm.arena.alloc_string_raw(false, b",")?
            } else {
                vm.to_string_handle(a0)?
            };
            let len = vm.arena.array_len(arr);
            let mut acc = vm.arena.empty_str;
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(arr))?;
            vm.arena.push_root(Value::from_string(sep))?;
            let r = (|| -> Result<(), FixedError> {
                for i in 0..len {
                    if i > 0 {
                        let tmp = vm.arena.str_concat(acc, sep)?;
                        acc = tmp;
                    }
                    let elem = vm.arena.array_get(arr, i);
                    if !elem.is_null() && !elem.is_undefined() {
                        let es = vm.to_string_handle(elem)?;
                        let tmp = vm.arena.str_concat(acc, es)?;
                        acc = tmp;
                    }
                }
                Ok(())
            })();
            vm.arena.truncate_roots(mark);
            r?;
            Ok(Value::from_string(acc))
        }
        native::ARRAY_INDEX_OF | native::ARRAY_LAST_INDEX_OF | native::ARRAY_INCLUDES => {
            let Some(arr) = this_val.as_object() else {
                return Ok(if id == native::ARRAY_INCLUDES {
                    Value::FALSE
                } else {
                    Value::from_int32(-1)
                });
            };
            let len = vm.arena.array_len(arr) as i64;
            if id == native::ARRAY_LAST_INDEX_OF {
                let start = if args.len() >= 2 {
                    let n = to_integer_or_inf(vm.to_number(a1)) as i64;
                    if n >= 0 { n.min(len - 1) } else { len + n }
                } else {
                    len - 1
                };
                if start >= 0 {
                    for i in (0..=start).rev() {
                        if vm.arena.array_has(arr, i as usize)
                            && vm.strict_eq(vm.arena.array_get(arr, i as usize), a0)
                        {
                            return Ok(Value::from_int32(i as i32));
                        }
                    }
                }
                return Ok(Value::from_int32(-1));
            }
            let start = if args.len() >= 2 {
                resolve_rel(vm.to_number(a1), len)
            } else {
                0
            };
            for i in start..len {
                if vm.arena.array_has(arr, i as usize) {
                    let v = vm.arena.array_get(arr, i as usize);
                    let eq = if id == native::ARRAY_INCLUDES {
                        v.same_value(a0)
                            || (v.as_number() == Some(0.0) && a0.as_number() == Some(0.0))
                            || (v.is_string()
                                && a0.is_string()
                                && vm
                                    .arena
                                    .str_eq(v.as_string().unwrap(), a0.as_string().unwrap()))
                    } else {
                        vm.strict_eq(v, a0)
                    };
                    if eq {
                        return Ok(if id == native::ARRAY_INCLUDES {
                            Value::TRUE
                        } else {
                            Value::from_int32(i as i32)
                        });
                    }
                }
            }
            Ok(if id == native::ARRAY_INCLUDES {
                Value::FALSE
            } else {
                Value::from_int32(-1)
            })
        }
        native::ARRAY_REVERSE => {
            if let Some(arr) = this_val.as_object() {
                let len = vm.arena.array_len(arr);
                let mut l = 0;
                let mut r = len;
                while l + 1 < r {
                    r -= 1;
                    let lv = vm.arena.array_get(arr, l);
                    let rv = vm.arena.array_get(arr, r);
                    vm.arena.array_set(arr, l, rv)?;
                    vm.arena.array_set(arr, r, lv)?;
                    l += 1;
                }
            }
            Ok(this_val)
        }
        native::ARRAY_SORT => {
            let Some(arr) = this_val.as_object() else {
                return Ok(this_val);
            };
            let cmp = if a0.is_undefined() { None } else { Some(a0) };
            let len = vm.arena.array_len(arr);
            // Inserción in-place cero-`alloc` (suficiente para arrays Nano acotados).
            for i in 1..len {
                let key = vm.arena.array_get(arr, i);
                let mut j = i;
                while j > 0 {
                    let prev = vm.arena.array_get(arr, j - 1);
                    let ord = if let Some(cf) = cmp {
                        let res = vm.call_value(cf, Value::UNDEFINED, &[prev, key])?;
                        vm.to_number(res)
                    } else {
                        let ps = vm.to_string_handle(prev)?;
                        let ks = vm.to_string_handle(key)?;
                        cmp_js_strings(vm.arena, ps, ks) as f64
                    };
                    if ord > 0.0 {
                        vm.arena.array_set(arr, j, prev)?;
                        j -= 1;
                    } else {
                        break;
                    }
                }
                vm.arena.array_set(arr, j, key)?;
            }
            Ok(Value::from_object(arr))
        }
        native::ARRAY_CONCAT => {
            let out = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(out))?;
            let r = (|| -> Result<(), FixedError> {
                push_concat_item(vm, out, this_val)?;
                for &v in args {
                    push_concat_item(vm, out, v)?;
                }
                Ok(())
            })();
            vm.arena.truncate_roots(mark);
            r?;
            Ok(Value::from_object(out))
        }
        native::ARRAY_SPLICE => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::from_object(
                    vm.arena
                        .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?,
                ));
            };
            let len = vm.arena.array_len(arr) as i64;
            let start = resolve_rel(vm.to_number(a0), len) as usize;
            let del = if args.len() < 2 {
                (len as usize).saturating_sub(start)
            } else {
                let n = to_integer_or_inf(vm.to_number(a1)).max(0.0) as usize;
                n.min((len as usize).saturating_sub(start))
            };
            let removed = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            for i in 0..del {
                let v = vm.arena.array_get(arr, start + i);
                vm.arena.array_push(removed, v)?;
            }
            let ins = if args.len() > 2 { &args[2..] } else { &[] };
            let new_len = (len as usize) - del + ins.len();
            if ins.len() > del {
                let shift = ins.len() - del;
                for i in (start + del..len as usize).rev() {
                    let v = vm.arena.array_get(arr, i);
                    vm.arena.array_set(arr, i + shift, v)?;
                }
            } else if ins.len() < del {
                let shift = del - ins.len();
                for i in start + del..len as usize {
                    let v = vm.arena.array_get(arr, i);
                    vm.arena.array_set(arr, i - shift, v)?;
                }
                vm.arena.array_truncate(arr, new_len);
            }
            for (i, &v) in ins.iter().enumerate() {
                vm.arena.array_set(arr, start + i, v)?;
            }
            Ok(Value::from_object(removed))
        }
        native::ARRAY_FILL => {
            let Some(arr) = this_val.as_object() else {
                return Ok(this_val);
            };
            let len = vm.arena.array_len(arr) as i64;
            let s = resolve_rel(vm.to_number(a1), len);
            let e = if a2.is_undefined() {
                len
            } else {
                resolve_rel(vm.to_number(a2), len)
            };
            for i in s..e {
                vm.arena.array_set(arr, i as usize, a0)?;
            }
            Ok(Value::from_object(arr))
        }
        native::ARRAY_AT => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::UNDEFINED);
            };
            let len = vm.arena.array_len(arr) as i64;
            let mut idx = to_integer_or_inf(vm.to_number(a0)) as i64;
            if idx < 0 {
                idx += len;
            }
            if idx < 0 || idx >= len {
                Ok(Value::UNDEFINED)
            } else {
                Ok(vm.arena.array_get(arr, idx as usize))
            }
        }
        native::ARRAY_FLAT => {
            let Some(arr) = this_val.as_object() else {
                return Ok(Value::from_object(
                    vm.arena
                        .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?,
                ));
            };
            let depth = if a0.is_undefined() {
                1
            } else {
                to_integer_or_inf(vm.to_number(a0)).max(0.0) as usize
            };
            let out = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            flatten_into(vm, arr, out, depth)?;
            Ok(Value::from_object(out))
        }
        native::ARRAY_MAP
        | native::ARRAY_FILTER
        | native::ARRAY_FOR_EACH
        | native::ARRAY_SOME
        | native::ARRAY_EVERY
        | native::ARRAY_FIND
        | native::ARRAY_FIND_INDEX => {
            let Some(arr) = this_val.as_object() else {
                return Err(vm.throw_error(JsErrorKind::TypeError, "Not an array"));
            };
            let len = vm.arena.array_len(arr);
            let out = if matches!(id, native::ARRAY_MAP | native::ARRAY_FILTER) {
                Some(
                    vm.arena
                        .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?,
                )
            } else {
                None
            };
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(arr))?;
            if let Some(o) = out {
                vm.arena.push_root(Value::from_object(o))?;
            }
            let r = (|| -> Result<Value, FixedError> {
                for i in 0..len {
                    if !vm.arena.array_has(arr, i) {
                        continue;
                    }
                    let v = vm.arena.array_get(arr, i);
                    let res = vm.call_value(
                        a0,
                        a1,
                        &[v, Value::from_int32(i as i32), Value::from_object(arr)],
                    )?;
                    let truthy = vm.to_bool(res);
                    match id {
                        native::ARRAY_MAP => {
                            vm.arena.array_push(out.unwrap(), res)?;
                        }
                        native::ARRAY_FILTER => {
                            if truthy {
                                vm.arena.array_push(out.unwrap(), v)?;
                            }
                        }
                        native::ARRAY_SOME if truthy => return Ok(Value::TRUE),
                        native::ARRAY_EVERY if !truthy => return Ok(Value::FALSE),
                        native::ARRAY_FIND if truthy => return Ok(v),
                        native::ARRAY_FIND_INDEX if truthy => {
                            return Ok(Value::from_int32(i as i32));
                        }
                        _ => {}
                    };
                }
                Ok(match id {
                    native::ARRAY_MAP | native::ARRAY_FILTER => Value::from_object(out.unwrap()),
                    native::ARRAY_SOME => Value::FALSE,
                    native::ARRAY_EVERY => Value::TRUE,
                    native::ARRAY_FIND => Value::UNDEFINED,
                    native::ARRAY_FIND_INDEX => Value::from_int32(-1),
                    _ => Value::UNDEFINED,
                })
            })();
            vm.arena.truncate_roots(mark);
            r
        }
        native::ARRAY_REDUCE | native::ARRAY_REDUCE_RIGHT => {
            let Some(arr) = this_val.as_object() else {
                return Err(vm.throw_error(JsErrorKind::TypeError, "Not an array"));
            };
            let len = vm.arena.array_len(arr);
            let mut has_acc = args.len() >= 2;
            let mut acc = a1;
            let is_right = id == native::ARRAY_REDUCE_RIGHT;
            for step in 0..len {
                let i = if is_right { len - 1 - step } else { step };
                if !vm.arena.array_has(arr, i) {
                    continue;
                }
                let v = vm.arena.array_get(arr, i);
                if !has_acc {
                    acc = v;
                    has_acc = true;
                } else {
                    acc = vm.call_value(
                        a0,
                        Value::UNDEFINED,
                        &[acc, v, Value::from_int32(i as i32), Value::from_object(arr)],
                    )?;
                }
            }
            if !has_acc {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Reduce of empty array with no initial value",
                ));
            }
            Ok(acc)
        }

        // --- String ---
        native::STRING_CTOR => {
            if args.is_empty() {
                return Ok(Value::from_string(vm.arena.empty_str));
            }
            Ok(Value::from_string(vm.to_string_handle(a0)?))
        }
        native::STRING_VALUE_OF => {
            if let Some(sh) = this_val.as_string() {
                Ok(Value::from_string(sh))
            } else if let Some(h) = this_val.as_object()
                && vm.arena.obj_kind(h) == FixedObjKind::PrimitiveWrapper
            {
                Ok(rd_val(vm.arena.buf, vm.arena.obj_off(h) + OFF_VAL0))
            } else {
                Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "String.prototype.valueOf requires a String",
                ))
            }
        }
        native::STRING_CHAR_AT => {
            let s = vm.to_string_handle(this_val)?;
            let idx = to_integer_or_inf(vm.to_number(a0));
            if idx < 0.0 || idx >= vm.arena.str_len(s) as f64 {
                return Ok(Value::from_string(vm.arena.empty_str));
            }
            let u = vm.arena.str_code_unit(s, idx as usize).unwrap_or(0);
            if u <= 0xFF {
                Ok(Value::from_string(
                    vm.arena.alloc_string_raw(false, &[u as u8])?,
                ))
            } else {
                Ok(Value::from_string(
                    vm.arena.alloc_string_raw(true, &u.to_le_bytes())?,
                ))
            }
        }
        native::STRING_CHAR_CODE_AT => {
            let s = vm.to_string_handle(this_val)?;
            let idx = to_integer_or_inf(vm.to_number(a0));
            if idx < 0.0 || idx >= vm.arena.str_len(s) as f64 {
                return Ok(Value::NAN);
            }
            Ok(Value::from_int32(
                vm.arena.str_code_unit(s, idx as usize).unwrap_or(0) as i32,
            ))
        }
        native::STRING_CODE_POINT_AT => {
            let s = vm.to_string_handle(this_val)?;
            let idx = to_integer_or_inf(vm.to_number(a0));
            let len = vm.arena.str_len(s);
            if idx < 0.0 || idx >= len as f64 {
                return Ok(Value::UNDEFINED);
            }
            let i = idx as usize;
            let first = vm.arena.str_code_unit(s, i).unwrap_or(0) as u32;
            if (0xD800..=0xDBFF).contains(&first)
                && i + 1 < len
                && let Some(second) = vm.arena.str_code_unit(s, i + 1).map(|u| u as u32)
                && (0xDC00..=0xDFFF).contains(&second)
            {
                return Ok(Value::from_int32(
                    (0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)) as i32,
                ));
            }
            Ok(Value::from_int32(first as i32))
        }
        native::STRING_AT => {
            let s = vm.to_string_handle(this_val)?;
            let len = vm.arena.str_len(s) as i64;
            let mut idx = to_integer_or_inf(vm.to_number(a0)) as i64;
            if idx < 0 {
                idx += len;
            }
            if idx < 0 || idx >= len {
                return Ok(Value::UNDEFINED);
            }
            let u = vm.arena.str_code_unit(s, idx as usize).unwrap_or(0);
            if u <= 0xFF {
                Ok(Value::from_string(
                    vm.arena.alloc_string_raw(false, &[u as u8])?,
                ))
            } else {
                Ok(Value::from_string(
                    vm.arena.alloc_string_raw(true, &u.to_le_bytes())?,
                ))
            }
        }
        native::STRING_FROM_CHAR_CODE => {
            let mut buf = [0u8; 128];
            let mut is_u16 = false;
            for &v in args {
                let u = to_uint32(vm.to_number(v)) as u16;
                if u > 0xFF {
                    is_u16 = true;
                }
            }
            let n = args.len().min(64);
            let mut pos = 0;
            for &v in &args[..n] {
                let u = to_uint32(vm.to_number(v)) as u16;
                if is_u16 {
                    let b = u.to_le_bytes();
                    buf[pos] = b[0];
                    buf[pos + 1] = b[1];
                    pos += 2;
                } else {
                    buf[pos] = u as u8;
                    pos += 1;
                }
            }
            Ok(Value::from_string(
                vm.arena.alloc_string_raw(is_u16, &buf[..pos])?,
            ))
        }
        native::STRING_FROM_CODE_POINT => {
            let mut buf = [0u8; 128];
            let mut pos = 0;
            let mut is_u16 = false;
            for &v in args {
                let n = vm.to_number(v);
                if !n.is_finite() || math::trunc(n) != n || !(0.0..=1_114_111.0).contains(&n) {
                    return Err(vm.throw_error(JsErrorKind::RangeError, "Invalid code point"));
                }
                let cp = n as u32;
                if cp > 0xFF {
                    is_u16 = true;
                }
            }
            for &v in args {
                let cp = vm.to_number(v) as u32;
                let Some(ch) = char::from_u32(cp) else {
                    return Err(vm.throw_error(JsErrorKind::RangeError, "Invalid code point"));
                };
                if is_u16 {
                    let mut u = [0u16; 2];
                    for &mut cu in ch.encode_utf16(&mut u) {
                        if pos + 2 <= buf.len() {
                            buf[pos..pos + 2].copy_from_slice(&cu.to_le_bytes());
                            pos += 2;
                        }
                    }
                } else if pos < buf.len() {
                    buf[pos] = cp as u8;
                    pos += 1;
                }
            }
            Ok(Value::from_string(
                vm.arena.alloc_string_raw(is_u16, &buf[..pos])?,
            ))
        }
        native::STRING_SLICE => {
            let s = vm.to_string_handle(this_val)?;
            let len = vm.arena.str_len(s) as i64;
            let st = resolve_rel(vm.to_number(a0), len) as usize;
            let en = if a1.is_undefined() {
                len
            } else {
                resolve_rel(vm.to_number(a1), len)
            } as usize;
            Ok(Value::from_string(js_str_slice(vm.arena, s, st, en)?))
        }
        native::STRING_SUBSTRING => {
            let s = vm.to_string_handle(this_val)?;
            let len = vm.arena.str_len(s);
            let mut clamp = |v: Value, def: usize| {
                if v.is_undefined() {
                    def
                } else {
                    to_integer_or_inf(vm.to_number(v)).clamp(0.0, len as f64) as usize
                }
            };
            let a = clamp(a0, 0);
            let b = clamp(a1, len);
            Ok(Value::from_string(js_str_slice(
                vm.arena,
                s,
                a.min(b),
                a.max(b),
            )?))
        }
        native::STRING_SUBSTR => {
            let s = vm.to_string_handle(this_val)?;
            let len = vm.arena.str_len(s);
            let opt_len = if a1.is_undefined() {
                None
            } else {
                Some(vm.to_number(a1))
            };
            let (st, en) = negu_builtins::string::substr_range(len, vm.to_number(a0), opt_len);
            Ok(Value::from_string(js_str_slice(vm.arena, s, st, en)?))
        }
        native::STRING_INDEX_OF | native::STRING_INCLUDES | native::STRING_LAST_INDEX_OF => {
            let s = vm.to_string_handle(this_val)?;
            let needle = vm.to_string_handle(a0)?;
            if id == native::STRING_LAST_INDEX_OF {
                let from = if a1.is_undefined() {
                    usize::MAX
                } else {
                    let n = vm.to_number(a1);
                    if n.is_nan() {
                        usize::MAX
                    } else {
                        to_integer_or_inf(n).max(0.0) as usize
                    }
                };
                return Ok(Value::from_int32(
                    js_str_last_index_of(vm.arena, s, needle, from).map_or(-1, |i| i as i32),
                ));
            }
            let from = to_integer_or_inf(vm.to_number(a1)).max(0.0) as usize;
            let pos = js_str_index_of(vm.arena, s, needle, from);
            if id == native::STRING_INCLUDES {
                Ok(Value::from_bool(pos.is_some()))
            } else {
                Ok(Value::from_int32(pos.map_or(-1, |i| i as i32)))
            }
        }
        native::STRING_STARTS_WITH => {
            let s = vm.to_string_handle(this_val)?;
            let p = vm.to_string_handle(a0)?;
            let pos =
                to_integer_or_inf(vm.to_number(a1)).clamp(0.0, vm.arena.str_len(s) as f64) as usize;
            let plen = vm.arena.str_len(p);
            if pos + plen > vm.arena.str_len(s) {
                return Ok(Value::FALSE);
            }
            Ok(Value::from_bool((0..plen).all(|i| {
                vm.arena.str_code_unit(s, pos + i) == vm.arena.str_code_unit(p, i)
            })))
        }
        native::STRING_ENDS_WITH => {
            let s = vm.to_string_handle(this_val)?;
            let p = vm.to_string_handle(a0)?;
            let len = vm.arena.str_len(s);
            let end = if a1.is_undefined() {
                len
            } else {
                to_integer_or_inf(vm.to_number(a1)).clamp(0.0, len as f64) as usize
            };
            let plen = vm.arena.str_len(p);
            if plen > end {
                return Ok(Value::FALSE);
            }
            let start = end - plen;
            Ok(Value::from_bool((0..plen).all(|i| {
                vm.arena.str_code_unit(s, start + i) == vm.arena.str_code_unit(p, i)
            })))
        }
        native::STRING_TRIM | native::STRING_TRIM_START | native::STRING_TRIM_END => {
            let s = vm.to_string_handle(this_val)?;
            let len = vm.arena.str_len(s);
            let mut st = 0;
            let mut en = len;
            if id != native::STRING_TRIM_END {
                while st < en && is_ws_u16(vm.arena.str_code_unit(s, st).unwrap_or(0)) {
                    st += 1;
                }
            }
            if id != native::STRING_TRIM_START {
                while en > st && is_ws_u16(vm.arena.str_code_unit(s, en - 1).unwrap_or(0)) {
                    en -= 1;
                }
            }
            Ok(Value::from_string(js_str_slice(vm.arena, s, st, en)?))
        }
        native::STRING_TO_LOWER | native::STRING_TO_UPPER => {
            let s = vm.to_string_handle(this_val)?;
            let len = vm.arena.str_len(s);
            let is_u16 = vm.arena.str_is_utf16(s);
            let blen = if is_u16 { len * 2 } else { len };
            if blen == 0 {
                return Ok(Value::from_string(vm.arena.empty_str));
            }
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_string(s))?;
            let rel = vm.arena.alloc_slab_block(
                crate::fixed::arena::OWNER_STRING,
                NONE_U32,
                blen,
                true,
            )?;
            let dst = vm.arena.slab_payload_abs(rel);
            for i in 0..len {
                let u = vm.arena.str_code_unit(s, i).unwrap_or(0);
                let out = if u < 128 {
                    (if id == native::STRING_TO_LOWER {
                        ascii_lower(u as u8)
                    } else {
                        ascii_upper(u as u8)
                    }) as u16
                } else {
                    u
                };
                if is_u16 {
                    wr_u32_or_u16(vm.arena.buf, dst + i * 2, out);
                } else {
                    vm.arena.buf[dst + i] = out as u8;
                }
            }
            let res = finish_raw_str(vm.arena, rel, is_u16, len, blen);
            if res.is_err() {
                vm.arena.free_slab_block(rel);
            }
            vm.arena.truncate_roots(mark);
            Ok(Value::from_string(res?))
        }
        native::STRING_REPEAT => {
            let s = vm.to_string_handle(this_val)?;
            let n = to_integer_or_inf(vm.to_number(a0));
            if n < 0.0 || n.is_infinite() {
                return Err(vm.throw_error(JsErrorKind::RangeError, "Invalid count value"));
            }
            let count = n as usize;
            let mut acc = vm.arena.empty_str;
            for _ in 0..count {
                acc = vm.arena.str_concat(acc, s)?;
            }
            Ok(Value::from_string(acc))
        }
        native::STRING_PAD_START | native::STRING_PAD_END => {
            let s = vm.to_string_handle(this_val)?;
            let target = to_integer_or_inf(vm.to_number(a0)).max(0.0) as usize;
            let slen = vm.arena.str_len(s);
            if target <= slen {
                return Ok(Value::from_string(s));
            }
            let fill = if a1.is_undefined() {
                vm.arena.alloc_string_raw(false, b" ")?
            } else {
                vm.to_string_handle(a1)?
            };
            if vm.arena.str_len(fill) == 0 {
                return Ok(Value::from_string(s));
            }
            let need = target - slen;
            let mut pad = vm.arena.empty_str;
            while vm.arena.str_len(pad) < need {
                pad = vm.arena.str_concat(pad, fill)?;
            }
            let pad = js_str_slice(vm.arena, pad, 0, need)?;
            let res = if id == native::STRING_PAD_START {
                vm.arena.str_concat(pad, s)?
            } else {
                vm.arena.str_concat(s, pad)?
            };
            Ok(Value::from_string(res))
        }
        native::STRING_CONCAT => {
            let mut acc = vm.to_string_handle(this_val)?;
            for &v in args {
                let s = vm.to_string_handle(v)?;
                acc = vm.arena.str_concat(acc, s)?;
            }
            Ok(Value::from_string(acc))
        }
        native::STRING_SPLIT => {
            let s = vm.to_string_handle(this_val)?;
            let out = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            if a0.is_undefined() {
                vm.arena.array_push(out, Value::from_string(s))?;
                return Ok(Value::from_object(out));
            }
            let sep = vm.to_string_handle(a0)?;
            let slen = vm.arena.str_len(s);
            let seplen = vm.arena.str_len(sep);
            if seplen == 0 {
                for i in 0..slen {
                    let ch = js_str_slice(vm.arena, s, i, i + 1)?;
                    vm.arena.array_push(out, Value::from_string(ch))?;
                }
                return Ok(Value::from_object(out));
            }
            let mut pos = 0;
            while let Some(found) = js_str_index_of(vm.arena, s, sep, pos) {
                let part = js_str_slice(vm.arena, s, pos, found)?;
                vm.arena.array_push(out, Value::from_string(part))?;
                pos = found + seplen;
            }
            let tail = js_str_slice(vm.arena, s, pos, slen)?;
            vm.arena.array_push(out, Value::from_string(tail))?;
            Ok(Value::from_object(out))
        }
        native::STRING_REPLACE | native::STRING_REPLACE_ALL => {
            let s = vm.to_string_handle(this_val)?;
            let needle = vm.to_string_handle(a0)?;
            let repl = vm.to_string_handle(a1)?;
            let all = id == native::STRING_REPLACE_ALL;
            let nlen = vm.arena.str_len(needle);
            let slen = vm.arena.str_len(s);
            let mut out = vm.arena.empty_str;
            let mut pos = 0;
            while let Some(found) = js_str_index_of(vm.arena, s, needle, pos) {
                let pre = js_str_slice(vm.arena, s, pos, found)?;
                out = vm.arena.str_concat(out, pre)?;
                out = vm.arena.str_concat(out, repl)?;
                pos = found + nlen.max(1);
                if !all {
                    break;
                }
                if nlen == 0 && found == slen {
                    break;
                }
            }
            let tail = js_str_slice(vm.arena, s, pos, slen)?;
            out = vm.arena.str_concat(out, tail)?;
            Ok(Value::from_string(out))
        }

        // --- Number / Boolean / Globals ---
        native::NUMBER_CTOR => Ok(if args.is_empty() {
            Value::from_int32(0)
        } else {
            Value::from_f64(vm.to_number(a0))
        }),
        native::NUMBER_VALUE_OF => {
            if this_val.is_number() {
                Ok(this_val)
            } else if let Some(h) = this_val.as_object()
                && vm.arena.obj_kind(h) == FixedObjKind::PrimitiveWrapper
            {
                Ok(rd_val(vm.arena.buf, vm.arena.obj_off(h) + OFF_VAL0))
            } else {
                Err(vm.throw_error(JsErrorKind::TypeError, "Not a Number"))
            }
        }
        native::NUMBER_IS_NAN => Ok(Value::from_bool(a0.is_number() && a0.is_nan())),
        native::NUMBER_IS_FINITE => {
            Ok(Value::from_bool(a0.as_number().is_some_and(f64::is_finite)))
        }
        native::NUMBER_IS_INTEGER => Ok(Value::from_bool(
            a0.as_number()
                .is_some_and(|n| n.is_finite() && math::trunc(n) == n),
        )),
        native::NUMBER_IS_SAFE_INTEGER => Ok(Value::from_bool(a0.as_number().is_some_and(|n| {
            n.is_finite()
                && math::trunc(n) == n
                && n.abs() <= negu_builtins::number::MAX_SAFE_INTEGER
        }))),
        native::NUMBER_TO_STRING => {
            let n = vm.to_number(this_val);
            let r = if a0.is_undefined() {
                10
            } else {
                to_int32(vm.to_number(a0))
            };
            if !(2..=36).contains(&r) {
                return Err(vm.throw_error(
                    JsErrorKind::RangeError,
                    "toString() radix argument must be between 2 and 36",
                ));
            }
            let mut buf = [0u8; 96];
            let len = format_num_radix(n, r as u32, &mut buf);
            Ok(Value::from_string(
                vm.arena.alloc_string_raw(false, &buf[..len])?,
            ))
        }
        native::NUMBER_TO_FIXED => {
            let n = vm.to_number(this_val);
            let d = if a0.is_undefined() {
                0
            } else {
                to_int32(vm.to_number(a0))
            };
            if !(0..=20).contains(&d) {
                return Err(vm.throw_error(
                    JsErrorKind::RangeError,
                    "toFixed() digits argument must be between 0 and 20",
                ));
            }
            let mut buf = [0u8; 96];
            let len = format_fixed(n, d as usize, &mut buf);
            Ok(Value::from_string(
                vm.arena.alloc_string_raw(false, &buf[..len])?,
            ))
        }
        native::BOOLEAN_CTOR => Ok(Value::from_bool(vm.to_bool(a0))),
        native::BOOLEAN_VALUE_OF => {
            if this_val.is_bool() {
                Ok(this_val)
            } else if let Some(h) = this_val.as_object()
                && vm.arena.obj_kind(h) == FixedObjKind::PrimitiveWrapper
            {
                Ok(rd_val(vm.arena.buf, vm.arena.obj_off(h) + OFF_VAL0))
            } else {
                Err(vm.throw_error(JsErrorKind::TypeError, "Not a Boolean"))
            }
        }
        native::BOOLEAN_TO_STRING => {
            let b = vm.to_bool(this_val);
            Ok(Value::from_string(vm.arena.alloc_string_raw(
                false,
                if b { b"true" } else { b"false" },
            )?))
        }
        native::GLOBAL_IS_NAN => Ok(Value::from_bool(vm.to_number(a0).is_nan())),
        native::GLOBAL_IS_FINITE => Ok(Value::from_bool(vm.to_number(a0).is_finite())),
        native::GLOBAL_PARSE_INT => {
            let sh = vm.to_string_handle(a0)?;
            let mut buf = [0u8; 128];
            let n = str_to_ascii_slice(vm.arena, sh, &mut buf);
            Ok(Value::from_f64(parse_radix_int(
                &buf[..n],
                vm.to_number(a1),
            )))
        }
        native::GLOBAL_PARSE_FLOAT => {
            let sh = vm.to_string_handle(a0)?;
            let mut buf = [0u8; 128];
            let n = str_to_ascii_slice(vm.arena, sh, &mut buf);
            Ok(Value::from_f64(parse_float_bytes(&buf[..n])))
        }

        // --- Math ---
        native::MATH_ABS => Ok(Value::from_f64(math::abs(vm.to_number(a0)))),
        native::MATH_FLOOR => Ok(Value::from_f64(math::floor(vm.to_number(a0)))),
        native::MATH_CEIL => Ok(Value::from_f64(math::ceil(vm.to_number(a0)))),
        native::MATH_ROUND => Ok(Value::from_f64(math::round(vm.to_number(a0)))),
        native::MATH_TRUNC => Ok(Value::from_f64(math::trunc(vm.to_number(a0)))),
        native::MATH_SQRT => Ok(Value::from_f64(math::sqrt(vm.to_number(a0)))),
        native::MATH_CBRT => Ok(Value::from_f64(math::cbrt(vm.to_number(a0)))),
        native::MATH_SIN => Ok(Value::from_f64(math::sin(vm.to_number(a0)))),
        native::MATH_COS => Ok(Value::from_f64(math::cos(vm.to_number(a0)))),
        native::MATH_TAN => Ok(Value::from_f64(math::tan(vm.to_number(a0)))),
        native::MATH_ASIN => Ok(Value::from_f64(math::asin(vm.to_number(a0)))),
        native::MATH_ACOS => Ok(Value::from_f64(math::acos(vm.to_number(a0)))),
        native::MATH_ATAN => Ok(Value::from_f64(math::atan(vm.to_number(a0)))),
        native::MATH_ATAN2 => Ok(Value::from_f64(math::atan2(
            vm.to_number(a0),
            vm.to_number(a1),
        ))),
        native::MATH_EXP => Ok(Value::from_f64(math::exp(vm.to_number(a0)))),
        native::MATH_EXPM1 => Ok(Value::from_f64(math::expm1(vm.to_number(a0)))),
        native::MATH_LOG => Ok(Value::from_f64(math::log(vm.to_number(a0)))),
        native::MATH_LOG1P => Ok(Value::from_f64(math::log1p(vm.to_number(a0)))),
        native::MATH_LOG2 => Ok(Value::from_f64(math::log2(vm.to_number(a0)))),
        native::MATH_LOG10 => Ok(Value::from_f64(math::log10(vm.to_number(a0)))),
        native::MATH_SINH => Ok(Value::from_f64(math::sinh(vm.to_number(a0)))),
        native::MATH_COSH => Ok(Value::from_f64(math::cosh(vm.to_number(a0)))),
        native::MATH_TANH => Ok(Value::from_f64(math::tanh(vm.to_number(a0)))),
        native::MATH_FROUND => Ok(Value::from_f64(math::fround(vm.to_number(a0)))),
        native::MATH_SIGN => Ok(Value::from_f64(math::sign(vm.to_number(a0)))),
        native::MATH_IMUL => Ok(Value::from_int32(math::imul(
            to_int32(vm.to_number(a0)),
            to_int32(vm.to_number(a1)),
        ))),
        native::MATH_CLZ32 => Ok(Value::from_int32(
            math::clz32(to_uint32(vm.to_number(a0))) as i32
        )),
        native::MATH_POW => Ok(Value::from_f64(negu_runtime::pow_f64(
            vm.to_number(a0),
            vm.to_number(a1),
        ))),
        native::MATH_MIN => {
            let mut m = f64::INFINITY;
            for &v in args {
                let x = vm.to_number(v);
                if x.is_nan() {
                    return Ok(Value::NAN);
                }
                if x < m || (x == 0.0 && m == 0.0 && x.is_sign_negative()) {
                    m = x;
                }
            }
            Ok(Value::from_f64(m))
        }
        native::MATH_MAX => {
            let mut m = f64::NEG_INFINITY;
            for &v in args {
                let x = vm.to_number(v);
                if x.is_nan() {
                    return Ok(Value::NAN);
                }
                if x > m || (x == 0.0 && m == 0.0 && !x.is_sign_negative()) {
                    m = x;
                }
            }
            Ok(Value::from_f64(m))
        }
        native::MATH_HYPOT => {
            let mut sum = 0.0f64;
            for &v in args {
                let x = vm.to_number(v);
                sum += x * x;
            }
            Ok(Value::from_f64(math::sqrt(sum)))
        }
        native::MATH_RANDOM => {
            if let Some(rng) = vm.rng {
                Ok(Value::from_f64(math::normalize_random(rng())))
            } else {
                Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Math.random requires a host entropy source",
                ))
            }
        }

        // --- JSON (cero-`alloc`, recursión acotada) ---
        native::JSON_STRINGIFY => {
            if a0.is_undefined() {
                return Ok(Value::UNDEFINED);
            }
            let mut out = vm.arena.empty_str;
            json_stringify_into(vm, a0, &mut out, 0)?;
            Ok(Value::from_string(out))
        }
        native::JSON_PARSE => {
            let sh = vm.to_string_handle(a0)?;
            let mut pos = 0usize;
            let val = json_parse_value(vm, sh, &mut pos, 0)?;
            json_skip_ws(vm.arena, sh, &mut pos);
            if pos != vm.arena.str_len(sh) {
                return Err(vm.throw_error(
                    JsErrorKind::SyntaxError,
                    "Unexpected trailing token in JSON",
                ));
            }
            Ok(val)
        }

        // --- Errors ---
        native::ERROR_CTOR
        | native::TYPE_ERROR_CTOR
        | native::RANGE_ERROR_CTOR
        | native::SYNTAX_ERROR_CTOR
        | native::REF_ERROR_CTOR => {
            let (kind, proto) = match id {
                native::TYPE_ERROR_CTOR => (JsErrorKind::TypeError, vm.arena.type_error_proto),
                native::RANGE_ERROR_CTOR => (JsErrorKind::RangeError, vm.arena.range_error_proto),
                native::SYNTAX_ERROR_CTOR => {
                    (JsErrorKind::SyntaxError, vm.arena.syntax_error_proto)
                }
                native::REF_ERROR_CTOR => {
                    (JsErrorKind::ReferenceError, vm.arena.reference_error_proto)
                }
                _ => (JsErrorKind::Error, vm.arena.error_proto),
            };
            let msg = if a0.is_undefined() {
                vm.arena.empty_str
            } else {
                vm.to_string_handle(a0)?
            };
            let h = vm.arena.alloc_object(Some(proto), FixedObjKind::Error)?;
            let off = vm.arena.obj_off(h);
            wr_u32(vm.arena.buf, off + OFF_KIND_A, msg.0);
            wr_u32(vm.arena.buf, off + OFF_KIND_B, kind as u32);
            wr_u32(vm.arena.buf, off + OFF_KIND_C, NONE_U32);
            let a_msg = lookup_rom_str("message").unwrap_or(AtomId(4));
            vm.arena.set_own_prop(
                h,
                a_msg,
                Value::from_string(msg),
                PropertyAttrs::NON_ENUM,
                true,
            )?;
            Ok(Value::from_object(h))
        }
        native::ERROR_TO_STRING => {
            let Some(h) = this_val.as_object() else {
                return Err(vm.throw_error(
                    JsErrorKind::TypeError,
                    "Error.prototype.toString requires an object",
                ));
            };
            let name = vm.get_prop_atom(h, lookup_rom_str("name").unwrap_or(AtomId(5)))?;
            let msg = vm.get_prop_atom(h, lookup_rom_str("message").unwrap_or(AtomId(4)))?;
            let ns = if name.is_undefined() {
                vm.arena.alloc_string_raw(false, b"Error")?
            } else {
                vm.to_string_handle(name)?
            };
            let ms = if msg.is_undefined() {
                vm.arena.empty_str
            } else {
                vm.to_string_handle(msg)?
            };
            if vm.arena.str_len(ms) == 0 {
                Ok(Value::from_string(ns))
            } else {
                let sep = vm.arena.alloc_string_raw(false, b": ")?;
                let tmp = vm.arena.str_concat(ns, sep)?;
                Ok(Value::from_string(vm.arena.str_concat(tmp, ms)?))
            }
        }
        _ => Err(vm.throw_error(
            JsErrorKind::TypeError,
            "Unsupported native builtin in FixedNano",
        )),
    }
}

#[inline]
fn wr_u32_or_u16(buf: &mut [u8], off: usize, v: u16) {
    let b = v.to_le_bytes();
    buf[off] = b[0];
    buf[off + 1] = b[1];
}

fn resolve_rel(n: f64, len: i64) -> i64 {
    let i = to_integer_or_inf(n);
    if i.is_infinite() {
        return if i < 0.0 { 0 } else { len };
    }
    let idx = i as i64;
    if idx < 0 {
        (len + idx).max(0)
    } else {
        idx.min(len)
    }
}

fn format_fixed(n: f64, digits: usize, out: &mut [u8]) -> usize {
    if !n.is_finite() {
        return format_f64_into(n, out);
    }
    let neg = n < 0.0;
    let abs = if neg { -n } else { n };
    let mut scale = 1.0f64;
    for _ in 0..digits {
        scale *= 10.0;
    }
    let rounded = math::floor(abs * scale + 0.5);
    let int_part = math::floor(rounded / scale) as u64;
    let frac_part = (rounded - (int_part as f64) * scale) as u64;
    let mut pos = 0;
    if neg && pos < out.len() {
        out[pos] = b'-';
        pos += 1;
    }
    let mut tmp = [0u8; 32];
    let mut p = 0;
    let mut x = int_part;
    if x == 0 {
        tmp[p] = b'0';
        p += 1;
    } else {
        while x > 0 {
            tmp[p] = b'0' + (x % 10) as u8;
            x /= 10;
            p += 1;
        }
    }
    for i in (0..p).rev() {
        if pos < out.len() {
            out[pos] = tmp[i];
            pos += 1;
        }
    }
    if digits > 0 && pos < out.len() {
        out[pos] = b'.';
        pos += 1;
        let mut f = frac_part;
        let mut fbuf = [b'0'; 24];
        for i in (0..digits).rev() {
            fbuf[i] = b'0' + (f % 10) as u8;
            f /= 10;
        }
        let take = digits.min(out.len() - pos);
        out[pos..pos + take].copy_from_slice(&fbuf[..take]);
        pos += take;
    }
    pos
}

fn cmp_js_strings(arena: &Arena<'_>, a: StringHandle, b: StringHandle) -> i32 {
    let la = arena.str_len(a);
    let lb = arena.str_len(b);
    let min_l = la.min(lb);
    for i in 0..min_l {
        let ca = arena.str_code_unit(a, i).unwrap_or(0);
        let cb = arena.str_code_unit(b, i).unwrap_or(0);
        if ca != cb {
            return if ca < cb { -1 } else { 1 };
        }
    }
    if la < lb {
        -1
    } else if la > lb {
        1
    } else {
        0
    }
}

fn push_concat_item(
    vm: &mut FixedVm<'_, '_, '_>,
    out: ObjectHandle,
    item: Value,
) -> Result<(), FixedError> {
    if let Some(h) = item.as_object()
        && vm.arena.obj_kind(h) == FixedObjKind::Array
    {
        let n = vm.arena.array_len(h);
        for i in 0..n {
            let v = vm.arena.array_get(h, i);
            vm.arena.array_push(out, v)?;
        }
        return Ok(());
    }
    vm.arena.array_push(out, item)?;
    Ok(())
}

fn flatten_into(
    vm: &mut FixedVm<'_, '_, '_>,
    src: ObjectHandle,
    out: ObjectHandle,
    depth: usize,
) -> Result<(), FixedError> {
    let len = vm.arena.array_len(src);
    for i in 0..len {
        if !vm.arena.array_has(src, i) {
            continue;
        }
        let v = vm.arena.array_get(src, i);
        if depth > 0
            && let Some(inner) = v.as_object()
            && vm.arena.obj_kind(inner) == FixedObjKind::Array
        {
            flatten_into(vm, inner, out, depth - 1)?;
        } else {
            vm.arena.array_push(out, v)?;
        }
    }
    Ok(())
}

fn define_property_from_desc(
    vm: &mut FixedVm<'_, '_, '_>,
    obj: ObjectHandle,
    atom: AtomId,
    desc: ObjectHandle,
) -> Result<(), FixedError> {
    let get_v = vm
        .arena
        .find_own_prop(desc, lookup_rom_str("get").unwrap_or(AtomId(1)))
        .map(|(_, _, v)| v);
    let set_v = vm
        .arena
        .find_own_prop(desc, lookup_rom_str("set").unwrap_or(AtomId(1)))
        .map(|(_, _, v)| v);
    let existing = vm.arena.find_own_prop(obj, atom).map(|(_, a, v)| (a, v));
    let e_flag = vm
        .arena
        .find_own_prop(desc, lookup_rom_str("enumerable").unwrap_or(AtomId(1)))
        .map(|(_, _, v)| vm.to_bool(v));
    let c_flag = vm
        .arena
        .find_own_prop(desc, lookup_rom_str("configurable").unwrap_or(AtomId(1)))
        .map(|(_, _, v)| vm.to_bool(v));
    if get_v.is_some() || set_v.is_some() {
        let acc = vm.arena.alloc_object(None, FixedObjKind::Accessor)?;
        let off = vm.arena.obj_off(acc);
        wr_val(
            vm.arena.buf,
            off + OFF_VAL0,
            get_v.unwrap_or(Value::UNDEFINED),
        );
        wr_val(
            vm.arena.buf,
            off + OFF_VAL1,
            set_v.unwrap_or(Value::UNDEFINED),
        );
        let mut bits = PropertyAttrs::ACCESSOR;
        if e_flag.unwrap_or_else(|| existing.is_some_and(|(a, _)| a.is_enumerable())) {
            bits |= PropertyAttrs::ENUMERABLE;
        }
        if c_flag.unwrap_or_else(|| existing.is_some_and(|(a, _)| a.is_configurable())) {
            bits |= PropertyAttrs::CONFIGURABLE;
        }
        let _ = vm.arena.set_own_prop(
            obj,
            atom,
            Value::from_object(acc),
            PropertyAttrs(bits),
            true,
        )?;
    } else {
        let val = vm
            .arena
            .find_own_prop(desc, lookup_rom_str("value").unwrap_or(AtomId(6)))
            .map(|(_, _, v)| v)
            .unwrap_or_else(|| existing.map_or(Value::UNDEFINED, |(_, v)| v));
        let w_flag = vm
            .arena
            .find_own_prop(desc, lookup_rom_str("writable").unwrap_or(AtomId(1)))
            .map(|(_, _, v)| vm.to_bool(v));
        let mut bits = 0u8;
        if w_flag.unwrap_or_else(|| existing.is_some_and(|(a, _)| a.is_writable())) {
            bits |= PropertyAttrs::WRITABLE;
        }
        if e_flag.unwrap_or_else(|| existing.is_some_and(|(a, _)| a.is_enumerable())) {
            bits |= PropertyAttrs::ENUMERABLE;
        }
        if c_flag.unwrap_or_else(|| existing.is_some_and(|(a, _)| a.is_configurable())) {
            bits |= PropertyAttrs::CONFIGURABLE;
        }
        let _ = vm
            .arena
            .set_own_prop(obj, atom, val, PropertyAttrs(bits), true)?;
    }
    Ok(())
}

fn define_properties_from(
    vm: &mut FixedVm<'_, '_, '_>,
    obj: ObjectHandle,
    props: ObjectHandle,
) -> Result<(), FixedError> {
    let n = vm.arena.own_prop_count(props);
    for i in 0..n {
        if let Some((atom, attrs, val)) = vm.arena.own_prop_at(props, i)
            && attrs.is_enumerable()
            && let Some(desc) = val.as_object()
        {
            define_property_from_desc(vm, obj, atom, desc)?;
        }
    }
    Ok(())
}

// --- JSON sin `alloc` ---

fn json_append_str(
    arena: &mut Arena<'_>,
    out: &mut StringHandle,
    raw: &[u8],
) -> Result<(), FixedError> {
    let mark = arena.root_len;
    arena.push_root(Value::from_string(*out))?;
    let r = (|| {
        let s = arena.alloc_string_raw(false, raw)?;
        *out = arena.str_concat(*out, s)?;
        Ok(())
    })();
    arena.truncate_roots(mark);
    r
}

fn json_append_escaped(
    arena: &mut Arena<'_>,
    out: &mut StringHandle,
    sh: StringHandle,
) -> Result<(), FixedError> {
    let mark = arena.root_len;
    arena.push_root(Value::from_string(sh))?;
    let out_slot = mark + 1;
    let r = (|| {
        arena.push_root(Value::from_string(*out))?;
        let sync = |a: &mut Arena<'_>, v: StringHandle| {
            crate::fixed::arena::wr_val(
                a.buf,
                a.layout.roots_off + out_slot * 8,
                Value::from_string(v),
            );
        };
        json_append_str(arena, out, b"\"")?;
        sync(arena, *out);
        let len = arena.str_len(sh);
        let mut chunk = [0u8; 64];
        let mut cpos = 0usize;
        let flush = |a: &mut Arena<'_>,
                     out: &mut StringHandle,
                     chunk: &[u8],
                     cpos: &mut usize|
         -> Result<(), FixedError> {
            if *cpos > 0 {
                json_append_str(a, out, &chunk[..*cpos])?;
                *cpos = 0;
                crate::fixed::arena::wr_val(
                    a.buf,
                    a.layout.roots_off + out_slot * 8,
                    Value::from_string(*out),
                );
            }
            Ok(())
        };
        for i in 0..len {
            let u = arena.str_code_unit(sh, i).unwrap_or(0);
            match u {
                0x22 | 0x5C | 0x08 | 0x0C | 0x0A | 0x0D | 0x09 => {
                    flush(arena, out, &chunk, &mut cpos)?;
                    let esc: &[u8] = match u {
                        0x22 => b"\\\"",
                        0x5C => b"\\\\",
                        0x08 => b"\\b",
                        0x0C => b"\\f",
                        0x0A => b"\\n",
                        0x0D => b"\\r",
                        _ => b"\\t",
                    };
                    json_append_str(arena, out, esc)?;
                    sync(arena, *out);
                }
                0..=0x1F => {
                    flush(arena, out, &chunk, &mut cpos)?;
                    const HEX: &[u8] = b"0123456789abcdef";
                    let esc = [
                        b'\\',
                        b'u',
                        b'0',
                        b'0',
                        HEX[((u >> 4) & 0xf) as usize],
                        HEX[(u & 0xf) as usize],
                    ];
                    json_append_str(arena, out, &esc)?;
                    sync(arena, *out);
                }
                0x20..=0xFF => {
                    if cpos >= chunk.len() {
                        flush(arena, out, &chunk, &mut cpos)?;
                    }
                    chunk[cpos] = u as u8;
                    cpos += 1;
                }
                _ => {
                    flush(arena, out, &chunk, &mut cpos)?;
                    let ch = arena.alloc_string_raw(true, &u.to_le_bytes())?;
                    *out = arena.str_concat(*out, ch)?;
                    sync(arena, *out);
                }
            }
        }
        flush(arena, out, &chunk, &mut cpos)?;
        json_append_str(arena, out, b"\"")
    })();
    arena.truncate_roots(mark);
    r
}

fn json_stringify_into(
    vm: &mut FixedVm<'_, '_, '_>,
    val: Value,
    out: &mut StringHandle,
    depth: usize,
) -> Result<(), FixedError> {
    if depth >= 32 {
        return Err(vm.throw_error(JsErrorKind::RangeError, "Maximum JSON depth exceeded"));
    }
    if val.is_null() {
        return json_append_str(vm.arena, out, b"null");
    }
    if let Some(b) = val.as_bool() {
        return json_append_str(vm.arena, out, if b { b"true" } else { b"false" });
    }
    if let Some(n) = val.as_number() {
        if !n.is_finite() {
            return json_append_str(vm.arena, out, b"null");
        }
        let mut nb = [0u8; 64];
        let k = format_f64_into(n, &mut nb);
        return json_append_str(vm.arena, out, &nb[..k]);
    }
    if let Some(sh) = val.as_string() {
        return json_append_escaped(vm.arena, out, sh);
    }
    let Some(h) = val.as_object() else {
        return json_append_str(vm.arena, out, b"null");
    };
    let mark = vm.arena.root_len;
    let out_slot = mark;
    vm.arena.push_root(Value::from_string(*out))?;
    vm.arena.push_root(Value::from_object(h))?;
    let r = (|| -> Result<(), FixedError> {
        let mut cur = *out;
        let sync = |arena: &mut Arena<'_>, cur: StringHandle, out: &mut StringHandle| {
            *out = cur;
            crate::fixed::arena::wr_val(
                arena.buf,
                arena.layout.roots_off + out_slot * 8,
                Value::from_string(cur),
            );
        };
        if vm.arena.obj_kind(h) == FixedObjKind::Array {
            json_append_str(vm.arena, &mut cur, b"[")?;
            sync(vm.arena, cur, out);
            let len = vm.arena.array_len(h);
            for i in 0..len {
                if i > 0 {
                    json_append_str(vm.arena, &mut cur, b",")?;
                    sync(vm.arena, cur, out);
                }
                let elem = vm.arena.array_get(h, i);
                if elem.is_undefined() {
                    json_append_str(vm.arena, &mut cur, b"null")?;
                } else {
                    json_stringify_into(vm, elem, &mut cur, depth + 1)?;
                }
                sync(vm.arena, cur, out);
            }
            json_append_str(vm.arena, &mut cur, b"]")?;
            sync(vm.arena, cur, out);
            Ok(())
        } else {
            json_append_str(vm.arena, &mut cur, b"{")?;
            sync(vm.arena, cur, out);
            let n = vm.arena.own_prop_count(h);
            let mut first = true;
            for i in 0..n {
                let Some((atom, attrs, v)) = vm.arena.own_prop_at(h, i) else {
                    break;
                };
                if !attrs.is_enumerable() {
                    continue;
                }
                let rv = if attrs.is_accessor() {
                    vm.read_accessor(v, Value::from_object(h))?
                } else {
                    v
                };
                if rv.is_undefined()
                    || rv.as_object().is_some_and(|o| {
                        matches!(
                            vm.arena.obj_kind(o),
                            FixedObjKind::Function
                                | FixedObjKind::NativeFn
                                | FixedObjKind::HostFn
                                | FixedObjKind::BoundFunction
                        )
                    })
                {
                    continue;
                }
                if !first {
                    json_append_str(vm.arena, &mut cur, b",")?;
                    sync(vm.arena, cur, out);
                }
                first = false;
                let ks = vm.arena.alloc_string_from_atom(atom)?;
                json_append_escaped(vm.arena, &mut cur, ks)?;
                sync(vm.arena, cur, out);
                json_append_str(vm.arena, &mut cur, b":")?;
                sync(vm.arena, cur, out);
                json_stringify_into(vm, rv, &mut cur, depth + 1)?;
                sync(vm.arena, cur, out);
            }
            json_append_str(vm.arena, &mut cur, b"}")?;
            sync(vm.arena, cur, out);
            Ok(())
        }
    })();
    vm.arena.truncate_roots(mark);
    r
}

fn json_skip_ws(arena: &Arena<'_>, sh: StringHandle, pos: &mut usize) {
    let len = arena.str_len(sh);
    while *pos < len {
        let u = arena.str_code_unit(sh, *pos).unwrap_or(0);
        if matches!(u, 0x20 | 0x09 | 0x0A | 0x0D) {
            *pos += 1;
        } else {
            break;
        }
    }
}

fn json_expect_kw(arena: &Arena<'_>, sh: StringHandle, pos: &mut usize, kw: &[u8]) -> bool {
    if *pos + kw.len() > arena.str_len(sh) {
        return false;
    }
    for (i, &b) in kw.iter().enumerate() {
        if arena.str_code_unit(sh, *pos + i) != Some(b as u16) {
            return false;
        }
    }
    *pos += kw.len();
    true
}

fn json_parse_string(
    vm: &mut FixedVm<'_, '_, '_>,
    sh: StringHandle,
    pos: &mut usize,
) -> Result<StringHandle, FixedError> {
    let len = vm.arena.str_len(sh);
    if *pos >= len || vm.arena.str_code_unit(sh, *pos) != Some(b'"' as u16) {
        return Err(vm.throw_error(JsErrorKind::SyntaxError, "Expected string in JSON"));
    }
    *pos += 1;
    let mut buf = [0u8; 256];
    let mut bpos = 0;
    let mut acc = vm.arena.empty_str;
    while *pos < len {
        let u = vm.arena.str_code_unit(sh, *pos).unwrap_or(0);
        *pos += 1;
        if u == b'"' as u16 {
            if bpos > 0 {
                let part = vm.arena.alloc_string_raw(false, &buf[..bpos])?;
                acc = vm.arena.str_concat(acc, part)?;
            }
            return Ok(acc);
        }
        let ch = if u == b'\\' as u16 {
            if *pos >= len {
                return Err(vm.throw_error(JsErrorKind::SyntaxError, "Unterminated escape in JSON"));
            }
            let e = vm.arena.str_code_unit(sh, *pos).unwrap_or(0);
            *pos += 1;
            match e {
                0x22 => b'"' as u16,
                0x5C => b'\\' as u16,
                0x2F => b'/' as u16,
                0x62 => 0x08,
                0x66 => 0x0C,
                0x6E => 0x0A,
                0x72 => 0x0D,
                0x74 => 0x09,
                0x75 => {
                    if *pos + 4 > len {
                        return Err(vm.throw_error(JsErrorKind::SyntaxError, "Invalid \\u escape"));
                    }
                    let mut v = 0u16;
                    for _ in 0..4 {
                        let d = vm.arena.str_code_unit(sh, *pos).unwrap_or(0);
                        *pos += 1;
                        let nib = match d {
                            0x30..=0x39 => d - 0x30,
                            0x41..=0x46 => d - 0x41 + 10,
                            0x61..=0x66 => d - 0x61 + 10,
                            _ => {
                                return Err(
                                    vm.throw_error(JsErrorKind::SyntaxError, "Invalid hex digit")
                                );
                            }
                        };
                        v = (v << 4) | nib;
                    }
                    v
                }
                _ => return Err(vm.throw_error(JsErrorKind::SyntaxError, "Invalid escape in JSON")),
            }
        } else if u < 0x20 {
            return Err(vm.throw_error(JsErrorKind::SyntaxError, "Control char in JSON string"));
        } else {
            u
        };
        if ch <= 0xFF {
            if bpos >= buf.len() {
                let part = vm.arena.alloc_string_raw(false, &buf[..bpos])?;
                acc = vm.arena.str_concat(acc, part)?;
                bpos = 0;
            }
            buf[bpos] = ch as u8;
            bpos += 1;
        } else {
            if bpos > 0 {
                let part = vm.arena.alloc_string_raw(false, &buf[..bpos])?;
                acc = vm.arena.str_concat(acc, part)?;
                bpos = 0;
            }
            let part = vm.arena.alloc_string_raw(true, &ch.to_le_bytes())?;
            acc = vm.arena.str_concat(acc, part)?;
        }
    }
    Err(vm.throw_error(JsErrorKind::SyntaxError, "Unterminated string in JSON"))
}

fn json_parse_value(
    vm: &mut FixedVm<'_, '_, '_>,
    sh: StringHandle,
    pos: &mut usize,
    depth: usize,
) -> Result<Value, FixedError> {
    if depth >= 32 {
        return Err(vm.throw_error(JsErrorKind::SyntaxError, "JSON nesting too deep"));
    }
    json_skip_ws(vm.arena, sh, pos);
    let len = vm.arena.str_len(sh);
    if *pos >= len {
        return Err(vm.throw_error(JsErrorKind::SyntaxError, "Unexpected end of JSON"));
    }
    let ch = vm.arena.str_code_unit(sh, *pos).unwrap_or(0);
    match ch {
        0x22 => Ok(Value::from_string(json_parse_string(vm, sh, pos)?)),
        0x74 if json_expect_kw(vm.arena, sh, pos, b"true") => Ok(Value::TRUE),
        0x66 if json_expect_kw(vm.arena, sh, pos, b"false") => Ok(Value::FALSE),
        0x6E if json_expect_kw(vm.arena, sh, pos, b"null") => Ok(Value::NULL),
        0x5B => {
            *pos += 1;
            let arr = vm
                .arena
                .alloc_object(Some(vm.arena.array_proto), FixedObjKind::Array)?;
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(arr))?;
            let r = (|| -> Result<(), FixedError> {
                json_skip_ws(vm.arena, sh, pos);
                if *pos < len && vm.arena.str_code_unit(sh, *pos) == Some(b']' as u16) {
                    *pos += 1;
                    return Ok(());
                }
                loop {
                    let elem = json_parse_value(vm, sh, pos, depth + 1)?;
                    vm.arena.array_push(arr, elem)?;
                    json_skip_ws(vm.arena, sh, pos);
                    match vm.arena.str_code_unit(sh, *pos) {
                        Some(0x2C) => *pos += 1,
                        Some(0x5D) => {
                            *pos += 1;
                            return Ok(());
                        }
                        _ => {
                            return Err(vm.throw_error(
                                JsErrorKind::SyntaxError,
                                "Expected ',' or ']' in JSON array",
                            ));
                        }
                    }
                }
            })();
            vm.arena.truncate_roots(mark);
            r?;
            Ok(Value::from_object(arr))
        }
        0x7B => {
            *pos += 1;
            let obj = vm
                .arena
                .alloc_object(Some(vm.arena.object_proto), FixedObjKind::Ordinary)?;
            let mark = vm.arena.root_len;
            vm.arena.push_root(Value::from_object(obj))?;
            let r = (|| -> Result<(), FixedError> {
                json_skip_ws(vm.arena, sh, pos);
                if *pos < len && vm.arena.str_code_unit(sh, *pos) == Some(b'}' as u16) {
                    *pos += 1;
                    return Ok(());
                }
                loop {
                    json_skip_ws(vm.arena, sh, pos);
                    let ks = json_parse_string(vm, sh, pos)?;
                    let ka = vm.arena.intern_string_handle(ks)?;
                    json_skip_ws(vm.arena, sh, pos);
                    if vm.arena.str_code_unit(sh, *pos) != Some(b':' as u16) {
                        return Err(
                            vm.throw_error(JsErrorKind::SyntaxError, "Expected ':' in JSON object")
                        );
                    }
                    *pos += 1;
                    let val = json_parse_value(vm, sh, pos, depth + 1)?;
                    vm.arena
                        .set_own_prop(obj, ka, val, PropertyAttrs::DATA_DEFAULT, true)?;
                    json_skip_ws(vm.arena, sh, pos);
                    match vm.arena.str_code_unit(sh, *pos) {
                        Some(0x2C) => *pos += 1,
                        Some(0x7D) => {
                            *pos += 1;
                            return Ok(());
                        }
                        _ => {
                            return Err(vm.throw_error(
                                JsErrorKind::SyntaxError,
                                "Expected ',' or '}' in JSON object",
                            ));
                        }
                    }
                }
            })();
            vm.arena.truncate_roots(mark);
            r?;
            Ok(Value::from_object(obj))
        }
        _ => {
            let mut nbuf = [0u8; 64];
            let mut np = 0;
            while *pos < len && np < nbuf.len() {
                let u = vm.arena.str_code_unit(sh, *pos).unwrap_or(0);
                if matches!(u, 0x2D | 0x2B | 0x2E | 0x65 | 0x45 | 0x30..=0x39) {
                    nbuf[np] = u as u8;
                    np += 1;
                    *pos += 1;
                } else {
                    break;
                }
            }
            let s = core::str::from_utf8(&nbuf[..np])
                .map_err(|_| vm.throw_error(JsErrorKind::SyntaxError, "Invalid number in JSON"))?;
            let n = s
                .parse::<f64>()
                .map_err(|_| vm.throw_error(JsErrorKind::SyntaxError, "Invalid number in JSON"))?;
            if n.is_finite()
                && math::trunc(n) == n
                && (i32::MIN as f64..=i32::MAX as f64).contains(&n)
                && !(n == 0.0 && n.is_sign_negative())
            {
                Ok(Value::from_int32(n as i32))
            } else {
                Ok(Value::from_f64(n))
            }
        }
    }
}
