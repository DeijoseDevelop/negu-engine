//! Registro de builtins estándar de capa 2 (`ADR-0022`): `Symbol`, `Map`,
//! `Set`, `WeakMap`, `WeakSet`, `BigInt`, `ArrayBuffer`, `DataView`, las 9
//! vistas `TypedArray`, `Proxy`, `Reflect` y `RegExp`.

extern crate alloc;

use negu_gc::{GcError, Heap, NativeFnId, TypedArrayKind};
use negu_runtime::{AtomTable, ObjectHandle, PropertyAttrs, SymbolId, Value};

use crate::{Intrinsics, alloc_native_fn, alloc_native_fn_with_atom, def_native, native};

/// Identificadores estables de los símbolos conocidos (`well-known`).
pub mod sym {
    use negu_runtime::SymbolId;

    pub const ITERATOR: SymbolId = SymbolId(0);
    pub const TO_STRING_TAG: SymbolId = SymbolId(1);
    pub const TO_PRIMITIVE: SymbolId = SymbolId(2);
    pub const HAS_INSTANCE: SymbolId = SymbolId(3);
    pub const ASYNC_ITERATOR: SymbolId = SymbolId(4);
    pub const SPECIES: SymbolId = SymbolId(5);
    pub const MATCH: SymbolId = SymbolId(6);
    pub const REPLACE: SymbolId = SymbolId(7);
    pub const SEARCH: SymbolId = SymbolId(8);
    pub const SPLIT: SymbolId = SymbolId(9);
    pub const MATCH_ALL: SymbolId = SymbolId(10);
    pub const IS_CONCAT_SPREADABLE: SymbolId = SymbolId(11);
    pub const FIRST_USER: u32 = 12;
}

pub const TYPED_ARRAY_KINDS: [TypedArrayKind; 11] = [
    TypedArrayKind::Int8,
    TypedArrayKind::Uint8,
    TypedArrayKind::Uint8Clamped,
    TypedArrayKind::Int16,
    TypedArrayKind::Uint16,
    TypedArrayKind::Int32,
    TypedArrayKind::Uint32,
    TypedArrayKind::Float32,
    TypedArrayKind::Float64,
    TypedArrayKind::BigInt64,
    TypedArrayKind::BigUint64,
];

#[inline]
pub const fn typed_array_ctor_id(idx: usize) -> NativeFnId {
    match idx {
        0..=8 => NativeFnId(native::TYPED_ARRAY_CTOR_BASE + idx as u16),
        9 => native::BIGINT64_ARRAY_CTOR,
        10 => native::BIGUINT64_ARRAY_CTOR,
        _ => native::TYPED_ARRAY_BASE_CTOR,
    }
}

#[inline]
pub const fn typed_array_ctor_index(id: NativeFnId) -> Option<usize> {
    if id.0 >= native::TYPED_ARRAY_CTOR_BASE && id.0 < native::TYPED_ARRAY_CTOR_BASE + 9 {
        Some((id.0 - native::TYPED_ARRAY_CTOR_BASE) as usize)
    } else if id.0 == native::BIGINT64_ARRAY_CTOR.0 {
        Some(9)
    } else if id.0 == native::BIGUINT64_ARRAY_CTOR.0 {
        Some(10)
    } else {
        None
    }
}

pub const TA_METHODS: &[(&str, NativeFnId, u8)] = &[
    ("forEach", native::ARRAY_FOR_EACH, 1),
    ("map", native::ARRAY_MAP, 1),
    ("filter", native::ARRAY_FILTER, 1),
    ("reduce", native::ARRAY_REDUCE, 1),
    ("reduceRight", native::ARRAY_REDUCE_RIGHT, 1),
    ("every", native::ARRAY_EVERY, 1),
    ("some", native::ARRAY_SOME, 1),
    ("find", native::ARRAY_FIND, 1),
    ("findIndex", native::ARRAY_FIND_INDEX, 1),
    ("findLast", native::ARRAY_FIND_LAST, 1),
    ("findLastIndex", native::ARRAY_FIND_LAST_INDEX, 1),
    ("indexOf", native::ARRAY_INDEX_OF, 1),
    ("lastIndexOf", native::ARRAY_LAST_INDEX_OF, 1),
    ("includes", native::ARRAY_INCLUDES, 1),
    ("join", native::ARRAY_JOIN, 1),
    ("toString", native::ARRAY_TO_STRING, 0),
    ("reverse", native::ARRAY_REVERSE, 0),
    ("sort", native::ARRAY_SORT, 1),
    ("copyWithin", native::ARRAY_COPY_WITHIN, 2),
    ("toReversed", native::ARRAY_TO_REVERSED, 0),
    ("toSorted", native::ARRAY_TO_SORTED, 1),
    ("with", native::ARRAY_WITH, 2),
    ("keys", native::ARRAY_KEYS, 0),
    ("values", native::ARRAY_VALUES, 0),
    ("entries", native::ARRAY_ENTRIES, 0),
];
fn def_getter(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    boot: &mut crate::BootstrapCache,
    intrinsics: &Intrinsics,
    target: ObjectHandle,
    prop_name: &str,
    getter_id: NativeFnId,
) -> Result<(), GcError> {
    let atom = atoms.intern_str(prop_name);
    let getter = alloc_native_fn_with_atom(heap, boot, intrinsics, atom, prop_name, getter_id, 0)?;
    let acc = heap.alloc_accessor(Some(Value::from_object(getter)), None, intrinsics)?;
    heap.define_property(
        target,
        atom,
        Value::from_object(acc),
        PropertyAttrs(PropertyAttrs::ACCESSOR | PropertyAttrs::CONFIGURABLE),
        intrinsics,
    )?;
    Ok(())
}

pub(crate) fn bootstrap_layer2(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    boot: &mut crate::BootstrapCache,
    intrinsics: &mut Intrinsics,
) -> Result<(), GcError> {
    let modern = *intrinsics.modern()?;
    let a_proto = negu_runtime::atom::well_known::PROTOTYPE;
    let a_ctor = negu_runtime::atom::well_known::CONSTRUCTOR;
    let global_obj = intrinsics.global_obj;

    // Métodos adicionales de capa 1 que exponen capa 2.
    let a_obj = atoms.intern_str("Object");
    if let Some(obj_ctor) = heap
        .get_own_property(global_obj, a_obj)?
        .and_then(Value::as_object)
    {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            obj_ctor,
            "getOwnPropertySymbols",
            native::OBJECT_GET_OWN_PROP_SYMBOLS,
            1,
        )?;
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            obj_ctor,
            "groupBy",
            native::OBJECT_GROUP_BY,
            2,
        )?;
    }
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        intrinsics.string_proto,
        "match",
        native::STRING_MATCH,
        1,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        intrinsics.string_proto,
        "search",
        native::STRING_SEARCH,
        1,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        intrinsics.string_proto,
        "normalize",
        native::STRING_NORMALIZE,
        0,
    )?;

    // Símbolos conocidos registrados en `AtomTable`.
    let _ = atoms.intern_symbol(sym::ITERATOR);
    let _ = atoms.intern_symbol(sym::TO_STRING_TAG);
    let _ = atoms.intern_symbol(sym::TO_PRIMITIVE);
    let _ = atoms.intern_symbol(sym::HAS_INSTANCE);
    let _ = atoms.intern_symbol(sym::ASYNC_ITERATOR);
    let _ = atoms.intern_symbol(sym::SPECIES);
    let _ = atoms.intern_symbol(sym::MATCH);
    let _ = atoms.intern_symbol(sym::REPLACE);
    let _ = atoms.intern_symbol(sym::SEARCH);
    let _ = atoms.intern_symbol(sym::SPLIT);
    let _ = atoms.intern_symbol(sym::MATCH_ALL);
    let _ = atoms.intern_symbol(sym::IS_CONCAT_SPREADABLE);

    // `Symbol`
    let a_sym = atoms.intern_str("Symbol");
    let sym_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "Symbol",
        native::SYMBOL_CTOR,
        0,
    )?;
    heap.set_property(
        sym_ctor,
        a_proto,
        Value::from_object(modern.symbol_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.symbol_proto,
        a_ctor,
        Value::from_object(sym_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        sym_ctor,
        "for",
        native::SYMBOL_FOR,
        1,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        sym_ctor,
        "keyFor",
        native::SYMBOL_KEY_FOR,
        1,
    )?;
    for (name, id) in [
        ("iterator", sym::ITERATOR),
        ("toStringTag", sym::TO_STRING_TAG),
        ("toPrimitive", sym::TO_PRIMITIVE),
        ("hasInstance", sym::HAS_INSTANCE),
        ("asyncIterator", sym::ASYNC_ITERATOR),
        ("species", sym::SPECIES),
        ("match", sym::MATCH),
        ("replace", sym::REPLACE),
        ("search", sym::SEARCH),
        ("split", sym::SPLIT),
        ("matchAll", sym::MATCH_ALL),
        ("isConcatSpreadable", sym::IS_CONCAT_SPREADABLE),
    ] {
        let atom = atoms.intern_str(name);
        heap.set_property_attrs(
            sym_ctor,
            atom,
            Value::from_symbol(id),
            PropertyAttrs::READONLY,
            intrinsics,
        )?;
    }
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.symbol_proto,
        "toString",
        native::SYMBOL_TO_STRING,
        0,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.symbol_proto,
        "valueOf",
        native::SYMBOL_VALUE_OF,
        0,
    )?;
    heap.set_property(global_obj, a_sym, Value::from_object(sym_ctor), intrinsics)?;

    // `Map`
    let a_map = atoms.intern_str("Map");
    let map_ctor = alloc_native_fn(heap, atoms, boot, intrinsics, "Map", native::MAP_CTOR, 0)?;
    heap.set_property(
        map_ctor,
        a_proto,
        Value::from_object(modern.map_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.map_proto,
        a_ctor,
        Value::from_object(map_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        map_ctor,
        "groupBy",
        native::MAP_GROUP_BY,
        2,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.map_proto,
        "size",
        native::MAP_SIZE,
    )?;
    for (name, id, arity) in [
        ("get", native::MAP_GET, 1),
        ("set", native::MAP_SET, 2),
        ("has", native::MAP_HAS, 1),
        ("delete", native::MAP_DELETE, 1),
        ("clear", native::MAP_CLEAR, 0),
        ("forEach", native::MAP_FOR_EACH, 1),
        ("keys", native::MAP_KEYS, 0),
        ("values", native::MAP_VALUES, 0),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.map_proto,
            name,
            id,
            arity,
        )?;
    }
    let map_entries_fn = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "entries",
        native::MAP_ENTRIES,
        0,
    )?;
    let a_entries = atoms.intern_str("entries");
    heap.set_property_attrs(
        modern.map_proto,
        a_entries,
        Value::from_object(map_entries_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    let a_map_iter = atoms.intern_symbol(sym::ITERATOR);
    heap.set_property_attrs(
        modern.map_proto,
        a_map_iter,
        Value::from_object(map_entries_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    heap.set_property_attrs(
        global_obj,
        a_map,
        Value::from_object(map_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;

    // `Set`
    let a_set = atoms.intern_str("Set");
    let set_ctor = alloc_native_fn(heap, atoms, boot, intrinsics, "Set", native::SET_CTOR, 0)?;
    heap.set_property(
        set_ctor,
        a_proto,
        Value::from_object(modern.set_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.set_proto,
        a_ctor,
        Value::from_object(set_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.set_proto,
        "size",
        native::SET_SIZE,
    )?;
    for (name, id, arity) in [
        ("add", native::SET_ADD, 1),
        ("has", native::SET_HAS, 1),
        ("delete", native::SET_DELETE, 1),
        ("clear", native::SET_CLEAR, 0),
        ("forEach", native::SET_FOR_EACH, 1),
        ("entries", native::SET_ENTRIES, 0),
        ("union", native::SET_UNION, 1),
        ("intersection", native::SET_INTERSECTION, 1),
        ("difference", native::SET_DIFFERENCE, 1),
        ("symmetricDifference", native::SET_SYMMETRIC_DIFFERENCE, 1),
        ("isSubsetOf", native::SET_IS_SUBSET_OF, 1),
        ("isSupersetOf", native::SET_IS_SUPERSET_OF, 1),
        ("isDisjointFrom", native::SET_IS_DISJOINT_FROM, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.set_proto,
            name,
            id,
            arity,
        )?;
    }
    let set_values_fn = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "values",
        native::SET_VALUES,
        0,
    )?;
    let a_set_values = atoms.intern_str("values");
    let a_set_keys = atoms.intern_str("keys");
    heap.set_property_attrs(
        modern.set_proto,
        a_set_values,
        Value::from_object(set_values_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.set_proto,
        a_set_keys,
        Value::from_object(set_values_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.set_proto,
        a_map_iter,
        Value::from_object(set_values_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    heap.set_property_attrs(
        global_obj,
        a_set,
        Value::from_object(set_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;

    // `WeakMap`
    let a_wm = atoms.intern_str("WeakMap");
    let wm_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "WeakMap",
        native::WEAK_MAP_CTOR,
        0,
    )?;
    heap.set_property(
        wm_ctor,
        a_proto,
        Value::from_object(modern.weak_map_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.weak_map_proto,
        a_ctor,
        Value::from_object(wm_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    for (name, id, arity) in [
        ("get", native::WEAK_MAP_GET, 1),
        ("set", native::WEAK_MAP_SET, 2),
        ("has", native::WEAK_MAP_HAS, 1),
        ("delete", native::WEAK_MAP_DELETE, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.weak_map_proto,
            name,
            id,
            arity,
        )?;
    }
    heap.set_property_attrs(
        global_obj,
        a_wm,
        Value::from_object(wm_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;

    // `WeakSet`
    let a_ws = atoms.intern_str("WeakSet");
    let ws_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "WeakSet",
        native::WEAK_SET_CTOR,
        0,
    )?;
    heap.set_property(
        ws_ctor,
        a_proto,
        Value::from_object(modern.weak_set_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.weak_set_proto,
        a_ctor,
        Value::from_object(ws_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    for (name, id, arity) in [
        ("add", native::WEAK_SET_ADD, 1),
        ("has", native::WEAK_SET_HAS, 1),
        ("delete", native::WEAK_SET_DELETE, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.weak_set_proto,
            name,
            id,
            arity,
        )?;
    }
    heap.set_property_attrs(
        global_obj,
        a_ws,
        Value::from_object(ws_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;

    // `BigInt`
    let a_bi = atoms.intern_str("BigInt");
    let bi_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "BigInt",
        native::BIGINT_CTOR,
        1,
    )?;
    heap.set_property(
        bi_ctor,
        a_proto,
        Value::from_object(modern.bigint_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.bigint_proto,
        a_ctor,
        Value::from_object(bi_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        bi_ctor,
        "asIntN",
        native::BIGINT_AS_INT_N,
        2,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        bi_ctor,
        "asUintN",
        native::BIGINT_AS_UINT_N,
        2,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.bigint_proto,
        "toString",
        native::BIGINT_TO_STRING,
        1,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.bigint_proto,
        "valueOf",
        native::BIGINT_VALUE_OF,
        0,
    )?;
    heap.set_property(global_obj, a_bi, Value::from_object(bi_ctor), intrinsics)?;

    // `ArrayBuffer`
    let a_ab = atoms.intern_str("ArrayBuffer");
    let ab_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "ArrayBuffer",
        native::ARRAY_BUFFER_CTOR,
        1,
    )?;
    heap.set_property(
        ab_ctor,
        a_proto,
        Value::from_object(modern.array_buffer_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.array_buffer_proto,
        a_ctor,
        Value::from_object(ab_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        ab_ctor,
        "isView",
        native::ARRAY_BUFFER_IS_VIEW,
        1,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.array_buffer_proto,
        "byteLength",
        native::ARRAY_BUFFER_BYTE_LEN,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.array_buffer_proto,
        "slice",
        native::ARRAY_BUFFER_SLICE,
        2,
    )?;
    heap.set_property(global_obj, a_ab, Value::from_object(ab_ctor), intrinsics)?;

    // `DataView`
    let a_dv = atoms.intern_str("DataView");
    let dv_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "DataView",
        native::DATA_VIEW_CTOR,
        1,
    )?;
    heap.set_property(
        dv_ctor,
        a_proto,
        Value::from_object(modern.data_view_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.data_view_proto,
        a_ctor,
        Value::from_object(dv_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.data_view_proto,
        "byteLength",
        native::VIEW_BYTE_LENGTH,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.data_view_proto,
        "byteOffset",
        native::VIEW_BYTE_OFFSET,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.data_view_proto,
        "buffer",
        native::VIEW_BUFFER,
    )?;
    for (name, id, arity) in [
        ("getInt8", native::DV_GET_I8, 1),
        ("setInt8", native::DV_SET_I8, 2),
        ("getUint8", native::DV_GET_U8, 1),
        ("setUint8", native::DV_SET_U8, 2),
        ("getInt16", native::DV_GET_I16, 1),
        ("setInt16", native::DV_SET_I16, 2),
        ("getUint16", native::DV_GET_U16, 1),
        ("setUint16", native::DV_SET_U16, 2),
        ("getInt32", native::DV_GET_I32, 1),
        ("setInt32", native::DV_SET_I32, 2),
        ("getUint32", native::DV_GET_U32, 1),
        ("setUint32", native::DV_SET_U32, 2),
        ("getFloat32", native::DV_GET_F32, 1),
        ("setFloat32", native::DV_SET_F32, 2),
        ("getFloat64", native::DV_GET_F64, 1),
        ("setFloat64", native::DV_SET_F64, 2),
        ("getBigInt64", native::DV_GET_BIGI64, 1),
        ("setBigInt64", native::DV_SET_BIGI64, 2),
        ("getBigUint64", native::DV_GET_BIGU64, 1),
        ("setBigUint64", native::DV_SET_BIGU64, 2),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.data_view_proto,
            name,
            id,
            arity,
        )?;
    }
    heap.set_property(global_obj, a_dv, Value::from_object(dv_ctor), intrinsics)?;

    // Vistas `TypedArray` (11 tipos, incl. BigInt64Array/BigUint64Array).
    let ta_base = modern.typed_array_base_proto;
    let ta_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "TypedArray",
        native::TYPED_ARRAY_BASE_CTOR,
        0,
    )?;
    intrinsics.modern_mut()?.typed_array_ctor = ta_ctor;
    heap.set_property_attrs(
        ta_ctor,
        a_proto,
        Value::from_object(ta_base),
        PropertyAttrs(0),
        intrinsics,
    )?;
    heap.set_property_attrs(
        ta_base,
        a_ctor,
        Value::from_object(ta_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        ta_ctor,
        "from",
        native::TA_FROM,
        1,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        ta_ctor,
        "of",
        native::TA_OF,
        0,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        intrinsics.string_proto,
        "matchAll",
        native::STRING_MATCH_ALL,
        1,
    )?;
    let tag = atoms.intern_symbol(sym::TO_STRING_TAG);
    let getter = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "get [Symbol.toStringTag]",
        native::TA_TAG,
        0,
    )?;
    let roots = crate::DefNativeRoots {
        intrinsics,
        func: getter,
        name_sh: None,
    };
    let accessor = heap.alloc_accessor(Some(Value::from_object(getter)), None, &roots)?;
    heap.define_property(
        ta_base,
        tag,
        Value::from_object(accessor),
        PropertyAttrs(PropertyAttrs::CONFIGURABLE | PropertyAttrs::ACCESSOR),
        intrinsics,
    )?;
    for (i, &(name, _, arity)) in TA_METHODS.iter().enumerate() {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            ta_base,
            name,
            NativeFnId(native::TA_METHOD_BASE + i as u16),
            arity,
        )?;
    }
    let values = heap.get_property(ta_base, atoms.intern_str("values"))?;
    heap.set_property_attrs(
        ta_base,
        atoms.intern_symbol(sym::ITERATOR),
        values,
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;

    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        ta_base,
        "length",
        native::TA_LENGTH,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        ta_base,
        "byteLength",
        native::VIEW_BYTE_LENGTH,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        ta_base,
        "byteOffset",
        native::VIEW_BYTE_OFFSET,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        ta_base,
        "buffer",
        native::VIEW_BUFFER,
    )?;
    for (name, id, arity) in [
        ("subarray", native::TA_SUBARRAY, 2),
        ("slice", native::TA_SLICE, 2),
        ("set", native::TA_SET, 1),
        ("fill", native::TA_FILL, 1),
        ("at", native::TA_AT, 1),
    ] {
        def_native(heap, atoms, boot, intrinsics, ta_base, name, id, arity)?;
    }
    let a_bpe = atoms.intern_str("BYTES_PER_ELEMENT");
    for (idx, kind) in TYPED_ARRAY_KINDS.iter().enumerate() {
        let a_name = atoms.intern_str(kind.name());
        let proto = modern.typed_array_protos[idx];
        let ctor = alloc_native_fn(
            heap,
            atoms,
            boot,
            intrinsics,
            kind.name(),
            typed_array_ctor_id(idx),
            3,
        )?;
        heap.set_property(ctor, a_proto, Value::from_object(proto), intrinsics)?;
        heap.set_property_attrs(
            proto,
            a_ctor,
            Value::from_object(ctor),
            PropertyAttrs::NON_ENUM,
            intrinsics,
        )?;
        heap.set_prototype(ctor, Some(ta_ctor))?;
        let bpe = Value::from_int32(kind.byte_width() as i32);
        heap.set_property_attrs(ctor, a_bpe, bpe, PropertyAttrs::READONLY, intrinsics)?;
        heap.set_property_attrs(proto, a_bpe, bpe, PropertyAttrs::READONLY, intrinsics)?;
        heap.set_property(global_obj, a_name, Value::from_object(ctor), intrinsics)?;
    }

    // `Proxy`
    let a_proxy = atoms.intern_str("Proxy");
    let proxy_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "Proxy",
        native::PROXY_CTOR,
        2,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        proxy_ctor,
        "revocable",
        native::PROXY_REVOCABLE,
        2,
    )?;
    heap.set_property(
        global_obj,
        a_proxy,
        Value::from_object(proxy_ctor),
        intrinsics,
    )?;

    // `Reflect`
    let reflect_obj = heap.alloc_ordinary(Some(intrinsics.object_proto), intrinsics)?;
    for (name, id, arity) in [
        ("get", native::REFLECT_GET, 2),
        ("set", native::REFLECT_SET, 3),
        ("has", native::REFLECT_HAS, 2),
        ("deleteProperty", native::REFLECT_DELETE, 2),
        ("ownKeys", native::REFLECT_OWN_KEYS, 1),
        (
            "getOwnPropertyDescriptor",
            native::REFLECT_GET_OWN_PROP_DESC,
            2,
        ),
        ("defineProperty", native::REFLECT_DEFINE_PROPERTY, 3),
        ("getPrototypeOf", native::REFLECT_GET_PROTO, 1),
        ("setPrototypeOf", native::REFLECT_SET_PROTO, 2),
        ("isExtensible", native::REFLECT_IS_EXTENSIBLE, 1),
        ("preventExtensions", native::REFLECT_PREVENT_EXT, 1),
        ("apply", native::REFLECT_APPLY, 3),
        ("construct", native::REFLECT_CONSTRUCT, 2),
    ] {
        def_native(heap, atoms, boot, intrinsics, reflect_obj, name, id, arity)?;
    }
    let a_reflect = atoms.intern_str("Reflect");
    heap.set_property(
        global_obj,
        a_reflect,
        Value::from_object(reflect_obj),
        intrinsics,
    )?;

    // `RegExp`
    let a_re = atoms.intern_str("RegExp");
    let re_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "RegExp",
        native::REGEXP_CTOR,
        2,
    )?;
    heap.set_property(
        re_ctor,
        a_proto,
        Value::from_object(modern.regexp_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.regexp_proto,
        a_ctor,
        Value::from_object(re_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.regexp_proto,
        "source",
        native::REGEXP_SOURCE,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.regexp_proto,
        "flags",
        native::REGEXP_FLAGS,
    )?;
    for (name, id) in [
        ("global", native::REGEXP_GLOBAL),
        ("ignoreCase", native::REGEXP_IGNORE_CASE),
        ("multiline", native::REGEXP_MULTILINE),
        ("dotAll", native::REGEXP_DOT_ALL),
        ("unicode", native::REGEXP_UNICODE),
        ("unicodeSets", native::REGEXP_UNICODE_SETS),
        ("sticky", native::REGEXP_STICKY),
        ("hasIndices", native::REGEXP_HAS_INDICES),
    ] {
        def_getter(heap, atoms, boot, intrinsics, modern.regexp_proto, name, id)?;
    }
    for (name, id, arity) in [
        ("test", native::REGEXP_TEST, 1),
        ("exec", native::REGEXP_EXEC, 1),
        ("toString", native::REGEXP_TO_STRING, 0),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.regexp_proto,
            name,
            id,
            arity,
        )?;
    }
    for (sym_id, fn_name, id, arity) in [
        (sym::MATCH, "[Symbol.match]", native::REGEXP_SYM_MATCH, 1),
        (
            sym::REPLACE,
            "[Symbol.replace]",
            native::REGEXP_SYM_REPLACE,
            2,
        ),
        (sym::SEARCH, "[Symbol.search]", native::REGEXP_SYM_SEARCH, 1),
        (sym::SPLIT, "[Symbol.split]", native::REGEXP_SYM_SPLIT, 2),
        (
            sym::MATCH_ALL,
            "[Symbol.matchAll]",
            native::REGEXP_SYM_MATCH_ALL,
            1,
        ),
    ] {
        let key_atom = atoms.intern_symbol(sym_id);
        let name_atom = atoms.intern_str(fn_name);
        let fn_obj =
            alloc_native_fn_with_atom(heap, boot, intrinsics, name_atom, fn_name, id, arity)?;
        heap.define_property(
            modern.regexp_proto,
            key_atom,
            Value::from_object(fn_obj),
            PropertyAttrs(PropertyAttrs::WRITABLE | PropertyAttrs::CONFIGURABLE),
            intrinsics,
        )?;
    }
    heap.set_property(global_obj, a_re, Value::from_object(re_ctor), intrinsics)?;

    // `Promise` (`ADR-0023`)
    let a_prom = atoms.intern_str("Promise");
    let prom_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "Promise",
        native::PROMISE_CTOR,
        1,
    )?;
    heap.set_property(
        prom_ctor,
        a_proto,
        Value::from_object(modern.promise_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.promise_proto,
        a_ctor,
        Value::from_object(prom_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    for (name, id, arity) in [
        ("resolve", native::PROMISE_RESOLVE, 1),
        ("reject", native::PROMISE_REJECT, 1),
        ("all", native::PROMISE_ALL, 1),
        ("race", native::PROMISE_RACE, 1),
        ("allSettled", native::PROMISE_ALL_SETTLED, 1),
        ("any", native::PROMISE_ANY, 1),
    ] {
        def_native(heap, atoms, boot, intrinsics, prom_ctor, name, id, arity)?;
    }
    for (name, id, arity) in [
        ("then", native::PROMISE_THEN, 2),
        ("catch", native::PROMISE_CATCH, 1),
        ("finally", native::PROMISE_FINALLY, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.promise_proto,
            name,
            id,
            arity,
        )?;
    }
    heap.set_property(
        global_obj,
        a_prom,
        Value::from_object(prom_ctor),
        intrinsics,
    )?;

    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.iterator_proto,
        "map",
        native::ITER_MAP,
        1,
    )?;
    // `Generator.prototype` (`ADR-0023`)
    for (name, id, arity) in [
        ("next", native::GEN_NEXT, 1),
        ("return", native::GEN_RETURN, 1),
        ("throw", native::GEN_THROW, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.generator_proto,
            name,
            id,
            arity,
        )?;
    }
    let a_iter = atoms.intern_symbol(sym::ITERATOR);
    let self_iter_fn = alloc_native_fn_with_atom(
        heap,
        boot,
        intrinsics,
        a_iter,
        "[Symbol.iterator]",
        native::GEN_SELF_ITER,
        0,
    )?;
    heap.set_property(
        modern.generator_proto,
        a_iter,
        Value::from_object(self_iter_fn),
        intrinsics,
    )?;
    let a_aiter = atoms.intern_symbol(sym::ASYNC_ITERATOR);
    let self_aiter_fn = alloc_native_fn_with_atom(
        heap,
        boot,
        intrinsics,
        a_aiter,
        "[Symbol.asyncIterator]",
        native::GEN_SELF_ITER,
        0,
    )?;
    heap.set_property(
        modern.generator_proto,
        a_aiter,
        Value::from_object(self_aiter_fn),
        intrinsics,
    )?;

    // `WeakRef` (`ADR-0028`)
    let a_wr = atoms.intern_str("WeakRef");
    let wr_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "WeakRef",
        native::WEAK_REF_CTOR,
        1,
    )?;
    heap.set_property(
        wr_ctor,
        a_proto,
        Value::from_object(modern.weak_ref_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.weak_ref_proto,
        a_ctor,
        Value::from_object(wr_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.weak_ref_proto,
        "deref",
        native::WEAK_REF_DEREF,
        0,
    )?;
    heap.set_property(global_obj, a_wr, Value::from_object(wr_ctor), intrinsics)?;

    // `FinalizationRegistry` (`ADR-0028`)
    let a_fr = atoms.intern_str("FinalizationRegistry");
    let fr_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "FinalizationRegistry",
        native::FINAL_REG_CTOR,
        1,
    )?;
    heap.set_property(
        fr_ctor,
        a_proto,
        Value::from_object(modern.finalization_registry_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.finalization_registry_proto,
        a_ctor,
        Value::from_object(fr_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    for (name, id, arity) in [
        ("register", native::FINAL_REG_REGISTER, 2),
        ("unregister", native::FINAL_REG_UNREGISTER, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.finalization_registry_proto,
            name,
            id,
            arity,
        )?;
    }
    heap.set_property(global_obj, a_fr, Value::from_object(fr_ctor), intrinsics)?;

    // `SharedArrayBuffer` y `Atomics` (`ADR-0028`)
    let a_sab = atoms.intern_str("SharedArrayBuffer");
    let sab_ctor = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "SharedArrayBuffer",
        native::SHARED_ARRAY_BUFFER_CTOR,
        1,
    )?;
    heap.set_property(
        sab_ctor,
        a_proto,
        Value::from_object(modern.shared_array_buffer_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.shared_array_buffer_proto,
        a_ctor,
        Value::from_object(sab_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    def_getter(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.shared_array_buffer_proto,
        "byteLength",
        native::SHARED_ARRAY_BUFFER_BYTE_LEN,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.shared_array_buffer_proto,
        "slice",
        native::SHARED_ARRAY_BUFFER_SLICE,
        2,
    )?;
    heap.set_property(global_obj, a_sab, Value::from_object(sab_ctor), intrinsics)?;

    let a_atomics = atoms.intern_str("Atomics");
    let atomics_obj = heap.alloc_ordinary(Some(intrinsics.object_proto), intrinsics)?;
    for (name, id, arity) in [
        ("load", native::ATOMICS_LOAD, 2),
        ("store", native::ATOMICS_STORE, 3),
        ("add", native::ATOMICS_ADD, 3),
        ("sub", native::ATOMICS_SUB, 3),
        ("and", native::ATOMICS_AND, 3),
        ("or", native::ATOMICS_OR, 3),
        ("xor", native::ATOMICS_XOR, 3),
        ("exchange", native::ATOMICS_EXCHANGE, 3),
        ("compareExchange", native::ATOMICS_COMPARE_EXCHANGE, 4),
        ("isLockFree", native::ATOMICS_IS_LOCK_FREE, 1),
        ("wait", native::ATOMICS_WAIT, 4),
        ("notify", native::ATOMICS_NOTIFY, 3),
    ] {
        def_native(heap, atoms, boot, intrinsics, atomics_obj, name, id, arity)?;
    }
    heap.set_property(
        global_obj,
        a_atomics,
        Value::from_object(atomics_obj),
        intrinsics,
    )?;

    // `Date` (`ADR-0046`): prototipo vive en `ModernIntrinsics` para no alterar Nano.
    let a_date = atoms.intern_str("Date");
    let date_ctor = alloc_native_fn(heap, atoms, boot, intrinsics, "Date", native::DATE_CTOR, 7)?;
    heap.set_property(
        date_ctor,
        a_proto,
        Value::from_object(modern.date_proto),
        intrinsics,
    )?;
    heap.set_property_attrs(
        modern.date_proto,
        a_ctor,
        Value::from_object(date_ctor),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    for (name, id, arity) in [
        ("now", native::DATE_NOW, 0),
        ("parse", native::DATE_PARSE, 1),
        ("UTC", native::DATE_UTC, 7),
    ] {
        def_native(heap, atoms, boot, intrinsics, date_ctor, name, id, arity)?;
    }
    for (name, id, arity) in [
        ("getTime", native::DATE_GET_TIME, 0),
        ("valueOf", native::DATE_VALUE_OF, 0),
        ("setTime", native::DATE_SET_TIME, 1),
        ("getFullYear", native::DATE_GET_FULL_YEAR, 0),
        ("getUTCFullYear", native::DATE_GET_FULL_YEAR, 0),
        ("getMonth", native::DATE_GET_MONTH, 0),
        ("getUTCMonth", native::DATE_GET_MONTH, 0),
        ("getDate", native::DATE_GET_DATE, 0),
        ("getUTCDate", native::DATE_GET_DATE, 0),
        ("getDay", native::DATE_GET_DAY, 0),
        ("getUTCDay", native::DATE_GET_DAY, 0),
        ("getHours", native::DATE_GET_HOURS, 0),
        ("getUTCHours", native::DATE_GET_HOURS, 0),
        ("getMinutes", native::DATE_GET_MINUTES, 0),
        ("getUTCMinutes", native::DATE_GET_MINUTES, 0),
        ("getSeconds", native::DATE_GET_SECONDS, 0),
        ("getUTCSeconds", native::DATE_GET_SECONDS, 0),
        ("getMilliseconds", native::DATE_GET_MILLISECONDS, 0),
        ("getUTCMilliseconds", native::DATE_GET_MILLISECONDS, 0),
        ("getTimezoneOffset", native::DATE_GET_TZ_OFFSET, 0),
        ("setFullYear", native::DATE_SET_FULL_YEAR, 3),
        ("setUTCFullYear", native::DATE_SET_FULL_YEAR, 3),
        ("setMonth", native::DATE_SET_MONTH, 2),
        ("setUTCMonth", native::DATE_SET_MONTH, 2),
        ("setDate", native::DATE_SET_DATE, 1),
        ("setUTCDate", native::DATE_SET_DATE, 1),
        ("setHours", native::DATE_SET_HOURS, 4),
        ("setUTCHours", native::DATE_SET_HOURS, 4),
        ("setMinutes", native::DATE_SET_MINUTES, 3),
        ("setUTCMinutes", native::DATE_SET_MINUTES, 3),
        ("setSeconds", native::DATE_SET_SECONDS, 2),
        ("setUTCSeconds", native::DATE_SET_SECONDS, 2),
        ("setMilliseconds", native::DATE_SET_MILLISECONDS, 1),
        ("setUTCMilliseconds", native::DATE_SET_MILLISECONDS, 1),
        ("toISOString", native::DATE_TO_ISO_STRING, 0),
        ("toUTCString", native::DATE_TO_UTC_STRING, 0),
        ("toGMTString", native::DATE_TO_UTC_STRING, 0),
        ("toString", native::DATE_TO_STRING, 0),
        ("toDateString", native::DATE_TO_DATE_STRING, 0),
        ("toLocaleDateString", native::DATE_TO_LOCALE_DATE_STRING, 0),
        ("toTimeString", native::DATE_TO_TIME_STRING, 0),
        ("toJSON", native::DATE_TO_JSON, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            modern.date_proto,
            name,
            id,
            arity,
        )?;
    }
    let a_tp = atoms.intern_symbol(sym::TO_PRIMITIVE);
    let date_tp_fn = alloc_native_fn_with_atom(
        heap,
        boot,
        intrinsics,
        a_tp,
        "[Symbol.toPrimitive]",
        native::DATE_TO_PRIMITIVE,
        1,
    )?;
    let _ = heap.define_property(
        modern.date_proto,
        a_tp,
        Value::from_object(date_tp_fn),
        PropertyAttrs(PropertyAttrs::CONFIGURABLE),
        intrinsics,
    )?;
    heap.set_property(
        global_obj,
        a_date,
        Value::from_object(date_ctor),
        intrinsics,
    )?;

    // Iteradores de `Array`/`arguments` y `flatMap` (`ADR-0049`).
    let a_values = atoms.intern_str("values");
    let array_values_fn = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "values",
        native::ARRAY_VALUES,
        0,
    )?;
    let _ = heap.define_property(
        intrinsics.array_proto,
        a_values,
        Value::from_object(array_values_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    let _ = heap.define_property(
        intrinsics.array_proto,
        a_iter,
        Value::from_object(array_values_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;
    if let Ok(m) = intrinsics.modern_mut() {
        m.array_values_fn = array_values_fn;
    }
    for (name, id, arity) in [
        ("keys", native::ARRAY_KEYS, 0),
        ("entries", native::ARRAY_ENTRIES, 0),
        ("flatMap", native::ARRAY_FLAT_MAP, 1),
    ] {
        def_native(
            heap,
            atoms,
            boot,
            intrinsics,
            intrinsics.array_proto,
            name,
            id,
            arity,
        )?;
    }

    let string_iter_fn = alloc_native_fn(
        heap,
        atoms,
        boot,
        intrinsics,
        "[Symbol.iterator]",
        native::STRING_ITER,
        0,
    )?;
    let _ = heap.define_property(
        intrinsics.string_proto,
        a_iter,
        Value::from_object(string_iter_fn),
        PropertyAttrs::NON_ENUM,
        intrinsics,
    )?;

    // `EvalError` y `URIError` (`ADR-0050`): viven en `ModernIntrinsics` para no alterar Nano.
    let a_err = atoms.intern_str("Error");
    let err_ctor = heap
        .get_own_property(global_obj, a_err)?
        .and_then(Value::as_object);
    let a_name = negu_runtime::atom::well_known::NAME;
    let a_message = negu_runtime::atom::well_known::MESSAGE;
    let empty_msg = heap.alloc_str("", intrinsics)?;
    for (name, id, proto) in [
        (
            "EvalError",
            native::EVAL_ERROR_CTOR,
            modern.eval_error_proto,
        ),
        ("URIError", native::URI_ERROR_CTOR, modern.uri_error_proto),
        (
            "AggregateError",
            native::AGGREGATE_ERROR_CTOR,
            modern.aggregate_error_proto,
        ),
    ] {
        let atom = atoms.intern_str(name);
        let ctor = alloc_native_fn(
            heap,
            atoms,
            boot,
            intrinsics,
            name,
            id,
            if id == native::AGGREGATE_ERROR_CTOR {
                2
            } else {
                1
            },
        )?;
        if let Some(ec) = err_ctor {
            heap.set_prototype(ctor, Some(ec))?;
        }
        let name_str = boot.intern_name(heap, name, intrinsics)?;
        heap.set_property_attrs(
            proto,
            a_name,
            Value::from_string(name_str),
            PropertyAttrs::NON_ENUM,
            intrinsics,
        )?;
        heap.set_property_attrs(
            proto,
            a_message,
            Value::from_string(empty_msg),
            PropertyAttrs::NON_ENUM,
            intrinsics,
        )?;
        heap.set_property_attrs(
            proto,
            a_ctor,
            Value::from_object(ctor),
            PropertyAttrs::NON_ENUM,
            intrinsics,
        )?;
        heap.set_property(ctor, a_proto, Value::from_object(proto), intrinsics)?;
        heap.set_property(global_obj, atom, Value::from_object(ctor), intrinsics)?;
    }

    // Silencia warning de import si `SymbolId` no se menciona directamente.
    let _: SymbolId = sym::ITERATOR;

    Ok(())
}
