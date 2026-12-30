//! Builtins base de capa 1 (especificación v4.0 §15, `ADR-0010`, `ADR-0013`):
//! `Object`, `Function`, `Array`, `String`, `Number`, `Math`, `Error` y `JSON`.
//!
//! No incluye `eval`/`new Function` (Fase 5) ni `Math.random` implícito (§20).
//! `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.
#![no_std]

extern crate alloc;

pub mod array;
pub mod date;
pub mod error;
#[cfg(feature = "intl")]
pub mod intl;
pub mod json;
pub mod layer2;
pub mod math;
pub mod number;
pub mod object;
pub mod regexp;
pub mod string;
pub mod unicode_norm;

use alloc::vec;
use alloc::vec::Vec;
use negu_gc::{GcError, Heap, NativeFnId, TraceRoots, Tracer};
use negu_runtime::{
    AtomTable, DICT_THRESHOLD, JsErrorKind, ObjectHandle, PropertyAttrs, Shape, ShapeId,
    StringHandle, Value,
    atom::{fnv1a_bytes, well_known},
};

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
    pub const OBJECT_GET_OWN_PROP_DESCS: NativeFnId = NativeFnId(478);
    pub const OBJECT_CREATE: NativeFnId = NativeFnId(5);
    pub const OBJECT_GET_PROTO: NativeFnId = NativeFnId(6);
    pub const OBJECT_SET_PROTO: NativeFnId = NativeFnId(7);
    pub const OBJECT_HAS_OWN: NativeFnId = NativeFnId(8);
    pub const OBJECT_TO_STRING: NativeFnId = NativeFnId(9);
    pub const OBJECT_CTOR: NativeFnId = NativeFnId(10);
    pub const OBJECT_VALUE_OF: NativeFnId = NativeFnId(11);
    pub const OBJECT_DEFINE_PROPERTY: NativeFnId = NativeFnId(12);
    pub const OBJECT_GET_OWN_PROP_DESC: NativeFnId = NativeFnId(13);
    pub const OBJECT_GET_OWN_PROP_NAMES: NativeFnId = NativeFnId(14);
    pub const OBJECT_ENTRIES: NativeFnId = NativeFnId(15);
    pub const OBJECT_FROM_ENTRIES: NativeFnId = NativeFnId(16);
    pub const OBJECT_FREEZE: NativeFnId = NativeFnId(17);
    pub const OBJECT_IS_FROZEN: NativeFnId = NativeFnId(18);
    pub const OBJECT_SEAL: NativeFnId = NativeFnId(19);
    pub const OBJECT_IS_SEALED: NativeFnId = NativeFnId(120);
    pub const OBJECT_PREVENT_EXT: NativeFnId = NativeFnId(121);
    pub const OBJECT_IS_EXTENSIBLE: NativeFnId = NativeFnId(122);
    pub const OBJECT_PROP_IS_ENUM: NativeFnId = NativeFnId(123);
    pub const OBJECT_IS_PROTO_OF: NativeFnId = NativeFnId(124);
    pub const OBJECT_DEFINE_PROPERTIES: NativeFnId = NativeFnId(125);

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
    pub const ARRAY_CTOR: NativeFnId = NativeFnId(33);
    pub const ARRAY_SHIFT: NativeFnId = NativeFnId(34);
    pub const ARRAY_UNSHIFT: NativeFnId = NativeFnId(35);
    pub const ARRAY_SPLICE: NativeFnId = NativeFnId(36);
    pub const ARRAY_CONCAT: NativeFnId = NativeFnId(37);
    pub const ARRAY_SOME: NativeFnId = NativeFnId(38);
    pub const ARRAY_EVERY: NativeFnId = NativeFnId(39);
    pub const ARRAY_FIND: NativeFnId = NativeFnId(130);
    pub const ARRAY_FIND_INDEX: NativeFnId = NativeFnId(131);
    pub const ARRAY_FLAT: NativeFnId = NativeFnId(132);
    pub const ARRAY_FILL: NativeFnId = NativeFnId(133);
    pub const ARRAY_AT: NativeFnId = NativeFnId(134);
    pub const ARRAY_REDUCE_RIGHT: NativeFnId = NativeFnId(135);
    pub const ARRAY_LAST_INDEX_OF: NativeFnId = NativeFnId(136);
    pub const ARRAY_TO_STRING: NativeFnId = NativeFnId(137);
    pub const ARRAY_FROM: NativeFnId = NativeFnId(138);
    pub const ARRAY_OF: NativeFnId = NativeFnId(139);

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
    pub const STRING_CTOR: NativeFnId = NativeFnId(50);
    pub const STRING_VALUE_OF: NativeFnId = NativeFnId(51);
    pub const STRING_INCLUDES: NativeFnId = NativeFnId(52);
    pub const STRING_STARTS_WITH: NativeFnId = NativeFnId(53);
    pub const STRING_ENDS_WITH: NativeFnId = NativeFnId(54);
    pub const STRING_SUBSTRING: NativeFnId = NativeFnId(55);
    pub const STRING_PAD_START: NativeFnId = NativeFnId(56);
    pub const STRING_PAD_END: NativeFnId = NativeFnId(57);
    pub const STRING_TRIM_START: NativeFnId = NativeFnId(58);
    pub const STRING_TRIM_END: NativeFnId = NativeFnId(59);
    pub const STRING_LAST_INDEX_OF: NativeFnId = NativeFnId(140);
    pub const STRING_CONCAT: NativeFnId = NativeFnId(141);
    pub const STRING_REPLACE: NativeFnId = NativeFnId(142);
    pub const STRING_REPLACE_ALL: NativeFnId = NativeFnId(143);
    pub const STRING_AT: NativeFnId = NativeFnId(144);
    pub const STRING_CODE_POINT_AT: NativeFnId = NativeFnId(145);
    pub const STRING_FROM_CODE_POINT: NativeFnId = NativeFnId(146);

    pub const NUMBER_IS_NAN: NativeFnId = NativeFnId(60);
    pub const NUMBER_IS_FINITE: NativeFnId = NativeFnId(61);
    pub const NUMBER_IS_INTEGER: NativeFnId = NativeFnId(62);
    pub const NUMBER_IS_SAFE_INTEGER: NativeFnId = NativeFnId(63);
    pub const NUMBER_TO_STRING: NativeFnId = NativeFnId(64);
    pub const NUMBER_CTOR: NativeFnId = NativeFnId(65);
    pub const NUMBER_VALUE_OF: NativeFnId = NativeFnId(66);
    pub const GLOBAL_IS_NAN: NativeFnId = NativeFnId(67);
    pub const GLOBAL_IS_FINITE: NativeFnId = NativeFnId(68);
    pub const GLOBAL_PARSE_INT: NativeFnId = NativeFnId(69);
    pub const GLOBAL_PARSE_FLOAT: NativeFnId = NativeFnId(150);
    pub const GLOBAL_ENCODE_URI: NativeFnId = NativeFnId(151);
    pub const GLOBAL_DECODE_URI: NativeFnId = NativeFnId(152);
    pub const GLOBAL_ENCODE_URI_COMP: NativeFnId = NativeFnId(153);
    pub const GLOBAL_DECODE_URI_COMP: NativeFnId = NativeFnId(154);

    pub const BOOLEAN_CTOR: NativeFnId = NativeFnId(155);
    pub const BOOLEAN_TO_STRING: NativeFnId = NativeFnId(156);
    pub const BOOLEAN_VALUE_OF: NativeFnId = NativeFnId(157);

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
    pub const MATH_SIN: NativeFnId = NativeFnId(160);
    pub const MATH_COS: NativeFnId = NativeFnId(161);
    pub const MATH_TAN: NativeFnId = NativeFnId(162);
    pub const MATH_ASIN: NativeFnId = NativeFnId(163);
    pub const MATH_ACOS: NativeFnId = NativeFnId(164);
    pub const MATH_ATAN: NativeFnId = NativeFnId(165);
    pub const MATH_ATAN2: NativeFnId = NativeFnId(166);
    pub const MATH_EXP: NativeFnId = NativeFnId(167);
    pub const MATH_LOG: NativeFnId = NativeFnId(168);
    pub const MATH_LOG2: NativeFnId = NativeFnId(169);
    pub const MATH_LOG10: NativeFnId = NativeFnId(170);
    pub const MATH_CBRT: NativeFnId = NativeFnId(171);
    pub const MATH_HYPOT: NativeFnId = NativeFnId(172);
    pub const MATH_FROUND: NativeFnId = NativeFnId(173);
    pub const MATH_EXPM1: NativeFnId = NativeFnId(174);
    pub const MATH_LOG1P: NativeFnId = NativeFnId(175);
    pub const MATH_SINH: NativeFnId = NativeFnId(176);
    pub const MATH_COSH: NativeFnId = NativeFnId(177);
    pub const MATH_TANH: NativeFnId = NativeFnId(178);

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
    pub const FN_BIND: NativeFnId = NativeFnId(112);

    // Capa 2 (`ADR-0022`)
    pub const OBJECT_GET_OWN_PROP_SYMBOLS: NativeFnId = NativeFnId(200);
    pub const STRING_MATCH: NativeFnId = NativeFnId(201);
    pub const STRING_SEARCH: NativeFnId = NativeFnId(202);

    pub const SYMBOL_CTOR: NativeFnId = NativeFnId(210);
    pub const SYMBOL_FOR: NativeFnId = NativeFnId(211);
    pub const SYMBOL_KEY_FOR: NativeFnId = NativeFnId(212);
    pub const SYMBOL_TO_STRING: NativeFnId = NativeFnId(213);
    pub const SYMBOL_VALUE_OF: NativeFnId = NativeFnId(214);

    pub const MAP_CTOR: NativeFnId = NativeFnId(220);
    pub const MAP_GET: NativeFnId = NativeFnId(221);
    pub const MAP_SET: NativeFnId = NativeFnId(222);
    pub const MAP_HAS: NativeFnId = NativeFnId(223);
    pub const MAP_DELETE: NativeFnId = NativeFnId(224);
    pub const MAP_CLEAR: NativeFnId = NativeFnId(225);
    pub const MAP_SIZE: NativeFnId = NativeFnId(226);
    pub const MAP_FOR_EACH: NativeFnId = NativeFnId(227);
    pub const MAP_KEYS: NativeFnId = NativeFnId(228);
    pub const MAP_VALUES: NativeFnId = NativeFnId(229);
    pub const MAP_ENTRIES: NativeFnId = NativeFnId(230);

    pub const SET_CTOR: NativeFnId = NativeFnId(231);
    pub const SET_ADD: NativeFnId = NativeFnId(232);
    pub const SET_HAS: NativeFnId = NativeFnId(233);
    pub const SET_DELETE: NativeFnId = NativeFnId(234);
    pub const SET_CLEAR: NativeFnId = NativeFnId(235);
    pub const SET_SIZE: NativeFnId = NativeFnId(236);
    pub const SET_FOR_EACH: NativeFnId = NativeFnId(237);
    pub const SET_VALUES: NativeFnId = NativeFnId(238);
    pub const SET_ENTRIES: NativeFnId = NativeFnId(239);

    pub const WEAK_MAP_CTOR: NativeFnId = NativeFnId(240);
    pub const WEAK_MAP_GET: NativeFnId = NativeFnId(241);
    pub const WEAK_MAP_SET: NativeFnId = NativeFnId(242);
    pub const WEAK_MAP_HAS: NativeFnId = NativeFnId(243);
    pub const WEAK_MAP_DELETE: NativeFnId = NativeFnId(244);

    pub const WEAK_SET_CTOR: NativeFnId = NativeFnId(245);
    pub const WEAK_SET_ADD: NativeFnId = NativeFnId(246);
    pub const WEAK_SET_HAS: NativeFnId = NativeFnId(247);
    pub const WEAK_SET_DELETE: NativeFnId = NativeFnId(248);

    pub const BIGINT_CTOR: NativeFnId = NativeFnId(250);
    pub const BIGINT_AS_INT_N: NativeFnId = NativeFnId(251);
    pub const BIGINT_AS_UINT_N: NativeFnId = NativeFnId(252);
    pub const BIGINT_TO_STRING: NativeFnId = NativeFnId(253);
    pub const BIGINT_VALUE_OF: NativeFnId = NativeFnId(254);

    pub const ARRAY_BUFFER_CTOR: NativeFnId = NativeFnId(260);
    pub const ARRAY_BUFFER_IS_VIEW: NativeFnId = NativeFnId(261);
    pub const ARRAY_BUFFER_BYTE_LEN: NativeFnId = NativeFnId(262);
    pub const ARRAY_BUFFER_SLICE: NativeFnId = NativeFnId(263);

    pub const DATA_VIEW_CTOR: NativeFnId = NativeFnId(265);
    pub const VIEW_BYTE_LENGTH: NativeFnId = NativeFnId(266);
    pub const VIEW_BYTE_OFFSET: NativeFnId = NativeFnId(267);
    pub const VIEW_BUFFER: NativeFnId = NativeFnId(268);
    pub const DV_GET_I8: NativeFnId = NativeFnId(270);
    pub const DV_SET_I8: NativeFnId = NativeFnId(271);
    pub const DV_GET_U8: NativeFnId = NativeFnId(272);
    pub const DV_SET_U8: NativeFnId = NativeFnId(273);
    pub const DV_GET_I16: NativeFnId = NativeFnId(274);
    pub const DV_SET_I16: NativeFnId = NativeFnId(275);
    pub const DV_GET_U16: NativeFnId = NativeFnId(276);
    pub const DV_SET_U16: NativeFnId = NativeFnId(277);
    pub const DV_GET_I32: NativeFnId = NativeFnId(278);
    pub const DV_SET_I32: NativeFnId = NativeFnId(279);
    pub const DV_GET_U32: NativeFnId = NativeFnId(280);
    pub const DV_SET_U32: NativeFnId = NativeFnId(281);
    pub const DV_GET_F32: NativeFnId = NativeFnId(282);
    pub const DV_SET_F32: NativeFnId = NativeFnId(283);
    pub const DV_GET_F64: NativeFnId = NativeFnId(284);
    pub const DV_SET_F64: NativeFnId = NativeFnId(285);

    pub const TYPED_ARRAY_CTOR_BASE: u16 = 290;
    pub const TA_LENGTH: NativeFnId = NativeFnId(300);
    pub const TA_SUBARRAY: NativeFnId = NativeFnId(301);
    pub const TA_SLICE: NativeFnId = NativeFnId(302);
    pub const TA_SET: NativeFnId = NativeFnId(303);
    pub const TA_FILL: NativeFnId = NativeFnId(304);
    pub const TA_AT: NativeFnId = NativeFnId(305);

    pub const PROXY_CTOR: NativeFnId = NativeFnId(310);
    pub const PROXY_REVOCABLE: NativeFnId = NativeFnId(311);

    pub const REFLECT_GET: NativeFnId = NativeFnId(320);
    pub const REFLECT_SET: NativeFnId = NativeFnId(321);
    pub const REFLECT_HAS: NativeFnId = NativeFnId(322);
    pub const REFLECT_DELETE: NativeFnId = NativeFnId(323);
    pub const REFLECT_OWN_KEYS: NativeFnId = NativeFnId(324);
    pub const REFLECT_GET_OWN_PROP_DESC: NativeFnId = NativeFnId(325);
    pub const REFLECT_DEFINE_PROPERTY: NativeFnId = NativeFnId(326);
    pub const REFLECT_GET_PROTO: NativeFnId = NativeFnId(327);
    pub const REFLECT_SET_PROTO: NativeFnId = NativeFnId(328);
    pub const REFLECT_IS_EXTENSIBLE: NativeFnId = NativeFnId(329);
    pub const REFLECT_PREVENT_EXT: NativeFnId = NativeFnId(330);
    pub const REFLECT_APPLY: NativeFnId = NativeFnId(331);
    pub const REFLECT_CONSTRUCT: NativeFnId = NativeFnId(332);

    pub const REGEXP_CTOR: NativeFnId = NativeFnId(340);
    pub const REGEXP_TEST: NativeFnId = NativeFnId(341);
    pub const REGEXP_EXEC: NativeFnId = NativeFnId(342);
    pub const REGEXP_TO_STRING: NativeFnId = NativeFnId(343);
    pub const REGEXP_SOURCE: NativeFnId = NativeFnId(344);
    pub const REGEXP_FLAGS: NativeFnId = NativeFnId(345);

    // Capa 2b: Promise / Generator (`ADR-0023`)
    pub const PROMISE_CTOR: NativeFnId = NativeFnId(360);
    pub const PROMISE_RESOLVE: NativeFnId = NativeFnId(361);
    pub const PROMISE_REJECT: NativeFnId = NativeFnId(362);
    pub const PROMISE_ALL: NativeFnId = NativeFnId(363);
    pub const PROMISE_RACE: NativeFnId = NativeFnId(364);
    pub const PROMISE_ALL_SETTLED: NativeFnId = NativeFnId(365);
    pub const PROMISE_ANY: NativeFnId = NativeFnId(366);
    pub const PROMISE_THEN: NativeFnId = NativeFnId(367);
    pub const PROMISE_CATCH: NativeFnId = NativeFnId(368);
    pub const PROMISE_FINALLY: NativeFnId = NativeFnId(369);

    pub const GEN_NEXT: NativeFnId = NativeFnId(370);
    pub const GEN_RETURN: NativeFnId = NativeFnId(371);
    pub const GEN_THROW: NativeFnId = NativeFnId(372);
    pub const GEN_SELF_ITER: NativeFnId = NativeFnId(373);

    // `Intl` aditivo (`--features intl`, `ADR-0023`)
    pub const INTL_GET_CANONICAL_LOCALES: NativeFnId = NativeFnId(380);
    pub const INTL_LOCALE_CTOR: NativeFnId = NativeFnId(381);
    pub const INTL_LOCALE_TO_STRING: NativeFnId = NativeFnId(382);
    pub const INTL_NUMBER_FORMAT_CTOR: NativeFnId = NativeFnId(383);
    pub const INTL_NF_FORMAT: NativeFnId = NativeFnId(384);
    pub const INTL_COLLATOR_CTOR: NativeFnId = NativeFnId(385);
    pub const INTL_COLLATOR_COMPARE: NativeFnId = NativeFnId(386);
    pub const INTL_PLURAL_RULES_CTOR: NativeFnId = NativeFnId(387);
    pub const INTL_PR_SELECT: NativeFnId = NativeFnId(388);
    pub const INTL_RESOLVED_OPTIONS: NativeFnId = NativeFnId(389);

    // Completitud Fase 5 (`ADR-0028`): eval, Function, WeakRef, FinalizationRegistry, SAB/Atomics
    pub const GLOBAL_EVAL: NativeFnId = NativeFnId(390);
    pub const FUNCTION_CTOR: NativeFnId = NativeFnId(391);
    pub const WEAK_REF_CTOR: NativeFnId = NativeFnId(392);
    pub const WEAK_REF_DEREF: NativeFnId = NativeFnId(393);
    pub const FINAL_REG_CTOR: NativeFnId = NativeFnId(394);
    pub const FINAL_REG_REGISTER: NativeFnId = NativeFnId(395);
    pub const FINAL_REG_UNREGISTER: NativeFnId = NativeFnId(396);
    pub const SHARED_ARRAY_BUFFER_CTOR: NativeFnId = NativeFnId(400);
    pub const SHARED_ARRAY_BUFFER_BYTE_LEN: NativeFnId = NativeFnId(401);
    pub const SHARED_ARRAY_BUFFER_SLICE: NativeFnId = NativeFnId(402);
    pub const ATOMICS_LOAD: NativeFnId = NativeFnId(410);
    pub const ATOMICS_STORE: NativeFnId = NativeFnId(411);
    pub const ATOMICS_ADD: NativeFnId = NativeFnId(412);
    pub const ATOMICS_SUB: NativeFnId = NativeFnId(413);
    pub const ATOMICS_AND: NativeFnId = NativeFnId(414);
    pub const ATOMICS_OR: NativeFnId = NativeFnId(415);
    pub const ATOMICS_XOR: NativeFnId = NativeFnId(416);
    pub const ATOMICS_EXCHANGE: NativeFnId = NativeFnId(417);
    pub const ATOMICS_COMPARE_EXCHANGE: NativeFnId = NativeFnId(418);
    pub const ATOMICS_IS_LOCK_FREE: NativeFnId = NativeFnId(419);
    pub const ATOMICS_WAIT: NativeFnId = NativeFnId(420);
    pub const ATOMICS_NOTIFY: NativeFnId = NativeFnId(421);

    // Conformidad base Test262 (`ADR-0029`)
    pub const OBJECT_TO_LOCALE_STRING: NativeFnId = NativeFnId(430);
    pub const ARRAY_TO_LOCALE_STRING: NativeFnId = NativeFnId(431);
    pub const NUMBER_TO_LOCALE_STRING: NativeFnId = NativeFnId(432);
    pub const NUMBER_TO_FIXED: NativeFnId = NativeFnId(433);
    pub const NUMBER_TO_PRECISION: NativeFnId = NativeFnId(434);
    pub const NUMBER_TO_EXPONENTIAL: NativeFnId = NativeFnId(435);

    // `Date` `#![no_std]` (`ADR-0046`)
    pub const DATE_CTOR: NativeFnId = NativeFnId(440);
    pub const DATE_NOW: NativeFnId = NativeFnId(441);
    pub const DATE_PARSE: NativeFnId = NativeFnId(442);
    pub const DATE_UTC: NativeFnId = NativeFnId(443);
    pub const DATE_GET_TIME: NativeFnId = NativeFnId(444);
    pub const DATE_SET_TIME: NativeFnId = NativeFnId(445);
    pub const DATE_GET_FULL_YEAR: NativeFnId = NativeFnId(446);
    pub const DATE_GET_MONTH: NativeFnId = NativeFnId(447);
    pub const DATE_GET_DATE: NativeFnId = NativeFnId(448);
    pub const DATE_GET_DAY: NativeFnId = NativeFnId(449);
    pub const DATE_GET_HOURS: NativeFnId = NativeFnId(450);
    pub const DATE_GET_MINUTES: NativeFnId = NativeFnId(451);
    pub const DATE_GET_SECONDS: NativeFnId = NativeFnId(452);
    pub const DATE_GET_MILLISECONDS: NativeFnId = NativeFnId(453);
    pub const DATE_GET_TZ_OFFSET: NativeFnId = NativeFnId(454);
    pub const DATE_SET_FULL_YEAR: NativeFnId = NativeFnId(455);
    pub const DATE_SET_MONTH: NativeFnId = NativeFnId(456);
    pub const DATE_SET_DATE: NativeFnId = NativeFnId(457);
    pub const DATE_SET_HOURS: NativeFnId = NativeFnId(458);
    pub const DATE_SET_MINUTES: NativeFnId = NativeFnId(459);
    pub const DATE_SET_SECONDS: NativeFnId = NativeFnId(460);
    pub const DATE_SET_MILLISECONDS: NativeFnId = NativeFnId(461);
    pub const DATE_TO_ISO_STRING: NativeFnId = NativeFnId(462);
    pub const DATE_TO_UTC_STRING: NativeFnId = NativeFnId(463);
    pub const DATE_TO_STRING: NativeFnId = NativeFnId(464);
    pub const DATE_TO_DATE_STRING: NativeFnId = NativeFnId(465);
    pub const DATE_TO_TIME_STRING: NativeFnId = NativeFnId(466);
    pub const DATE_TO_JSON: NativeFnId = NativeFnId(467);
    pub const DATE_VALUE_OF: NativeFnId = NativeFnId(468);
    pub const DATE_TO_PRIMITIVE: NativeFnId = NativeFnId(469);

    pub const ARRAY_VALUES: NativeFnId = NativeFnId(470);
    pub const ARRAY_KEYS: NativeFnId = NativeFnId(471);
    pub const ARRAY_ENTRIES: NativeFnId = NativeFnId(472);
    pub const ARRAY_ITER_NEXT: NativeFnId = NativeFnId(473);
    pub const ARRAY_FLAT_MAP: NativeFnId = NativeFnId(474);
    pub const EVAL_ERROR_CTOR: NativeFnId = NativeFnId(475);
    pub const URI_ERROR_CTOR: NativeFnId = NativeFnId(476);
    pub const AGGREGATE_ERROR_CTOR: NativeFnId = NativeFnId(479);
    pub const ARRAY_COPY_WITHIN: NativeFnId = NativeFnId(480);
    pub const ARRAY_FIND_LAST: NativeFnId = NativeFnId(481);
    pub const ARRAY_FIND_LAST_INDEX: NativeFnId = NativeFnId(482);
    pub const ARRAY_TO_REVERSED: NativeFnId = NativeFnId(483);
    pub const ARRAY_TO_SORTED: NativeFnId = NativeFnId(484);
    pub const ARRAY_TO_SPLICED: NativeFnId = NativeFnId(485);
    pub const ARRAY_WITH: NativeFnId = NativeFnId(486);
    pub const STRING_LOCALE_COMPARE: NativeFnId = NativeFnId(487);
    pub const STRING_MATCH_ALL: NativeFnId = NativeFnId(488);
    pub const TYPED_ARRAY_BASE_CTOR: NativeFnId = NativeFnId(489);
    pub const TA_FROM: NativeFnId = NativeFnId(490);
    pub const TA_OF: NativeFnId = NativeFnId(491);
    pub const TA_TAG: NativeFnId = NativeFnId(492);
    pub const ERROR_STACK_GET: NativeFnId = NativeFnId(493);
    pub const ERROR_STACK_SET: NativeFnId = NativeFnId(494);
    pub const TA_METHOD_BASE: u16 = 500;
    pub const REGEXP_SYM_MATCH: NativeFnId = NativeFnId(530);
    pub const REGEXP_SYM_REPLACE: NativeFnId = NativeFnId(531);
    pub const REGEXP_SYM_SEARCH: NativeFnId = NativeFnId(532);
    pub const REGEXP_SYM_SPLIT: NativeFnId = NativeFnId(533);
    pub const REGEXP_SYM_MATCH_ALL: NativeFnId = NativeFnId(534);
    pub const SET_UNION: NativeFnId = NativeFnId(535);
    pub const SET_INTERSECTION: NativeFnId = NativeFnId(536);
    pub const SET_DIFFERENCE: NativeFnId = NativeFnId(537);
    pub const SET_SYMMETRIC_DIFFERENCE: NativeFnId = NativeFnId(538);
    pub const SET_IS_SUBSET_OF: NativeFnId = NativeFnId(539);
    pub const SET_IS_SUPERSET_OF: NativeFnId = NativeFnId(540);
    pub const SET_IS_DISJOINT_FROM: NativeFnId = NativeFnId(541);
    pub const REGEXP_GLOBAL: NativeFnId = NativeFnId(542);
    pub const REGEXP_IGNORE_CASE: NativeFnId = NativeFnId(543);
    pub const REGEXP_MULTILINE: NativeFnId = NativeFnId(544);
    pub const REGEXP_DOT_ALL: NativeFnId = NativeFnId(545);
    pub const REGEXP_UNICODE: NativeFnId = NativeFnId(546);
    pub const REGEXP_UNICODE_SETS: NativeFnId = NativeFnId(547);
    pub const REGEXP_STICKY: NativeFnId = NativeFnId(548);
    pub const REGEXP_HAS_INDICES: NativeFnId = NativeFnId(549);
    pub const MAP_ITER_NEXT: NativeFnId = NativeFnId(550);
    pub const SET_ITER_NEXT: NativeFnId = NativeFnId(551);
    pub const STRING_ITER: NativeFnId = NativeFnId(552);
    pub const STRING_ITER_NEXT: NativeFnId = NativeFnId(553);
    pub const PROMISE_REACTION_JOB: NativeFnId = NativeFnId(554);
    pub const PROMISE_RESOLVE_FN: NativeFnId = NativeFnId(555);
    pub const PROMISE_REJECT_FN: NativeFnId = NativeFnId(556);
    pub const ASYNC_GEN_RESUME_OK: NativeFnId = NativeFnId(557);
    pub const ASYNC_GEN_RESUME_ERR: NativeFnId = NativeFnId(558);
    pub const ASYNC_RESUME_OK: NativeFnId = NativeFnId(559);
    pub const ASYNC_RESUME_ERR: NativeFnId = NativeFnId(560);
    pub const MODULE_NS_GETTER: NativeFnId = NativeFnId(561);
    pub const PROMISE_FINALLY_OK: NativeFnId = NativeFnId(562);
    pub const PROMISE_FINALLY_ERR: NativeFnId = NativeFnId(563);
    pub const PROMISE_CAP_EXECUTOR: NativeFnId = NativeFnId(564);
    pub const PROMISE_COMB_OK: NativeFnId = NativeFnId(565);
    pub const PROMISE_COMB_ERR: NativeFnId = NativeFnId(566);
    pub const PROXY_REVOKE: NativeFnId = NativeFnId(567);
    pub const MATH_RANDOM: NativeFnId = NativeFnId(568);
    pub const STRING_SUBSTR: NativeFnId = NativeFnId(569);
    pub const STRING_NORMALIZE: NativeFnId = NativeFnId(570);
    pub const OBJECT_STATIC_HAS_OWN: NativeFnId = NativeFnId(571);
    pub const BIGINT64_ARRAY_CTOR: NativeFnId = NativeFnId(572);
    pub const BIGUINT64_ARRAY_CTOR: NativeFnId = NativeFnId(573);
    pub const DV_GET_BIGI64: NativeFnId = NativeFnId(574);
    pub const DV_SET_BIGI64: NativeFnId = NativeFnId(575);
    pub const DV_GET_BIGU64: NativeFnId = NativeFnId(576);
    pub const THENABLE_JOB: NativeFnId = NativeFnId(578);
    pub const DATE_TO_LOCALE_DATE_STRING: NativeFnId = NativeFnId(580);
    pub const ITER_MAP: NativeFnId = NativeFnId(579);
    pub const DV_SET_BIGU64: NativeFnId = NativeFnId(577);
    pub const OBJECT_DEFINE_GETTER: NativeFnId = NativeFnId(581);
    pub const OBJECT_DEFINE_SETTER: NativeFnId = NativeFnId(582);
    pub const OBJECT_LOOKUP_GETTER: NativeFnId = NativeFnId(583);
    pub const MAP_GROUP_BY: NativeFnId = NativeFnId(586);
    pub const OBJECT_GROUP_BY: NativeFnId = NativeFnId(585);
    pub const OBJECT_LOOKUP_SETTER: NativeFnId = NativeFnId(584);
    pub const FUNCTION_TO_STRING: NativeFnId = NativeFnId(477);
}

/// Handles raíz de todos los prototipos, constructores y el objeto global base
/// de capa 1 (trazados por el GC).
#[derive(Clone, Copy, Debug)]
pub struct Intrinsics {
    pub global_obj: ObjectHandle,
    pub object_proto: ObjectHandle,
    pub object_base_shape: negu_runtime::ShapeId,
    pub function_proto: ObjectHandle,
    pub array_proto: ObjectHandle,
    pub array_base_shape: negu_runtime::ShapeId,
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
    modern: Option<ModernIntrinsics>,
}

impl Intrinsics {
    pub fn modern(&self) -> Result<&ModernIntrinsics, GcError> {
        self.modern.as_ref().ok_or(GcError::InvalidHandle)
    }

    pub(crate) fn modern_mut(&mut self) -> Result<&mut ModernIntrinsics, GcError> {
        self.modern.as_mut().ok_or(GcError::InvalidHandle)
    }
}

/// Prototipos creados y trazados juntos sólo cuando se instala la capa 2.
#[derive(Clone, Copy, Debug)]
pub struct ModernIntrinsics {
    // Capa 2 (`ADR-0022`)
    pub symbol_proto: ObjectHandle,
    pub map_proto: ObjectHandle,
    pub set_proto: ObjectHandle,
    pub weak_map_proto: ObjectHandle,
    pub weak_set_proto: ObjectHandle,
    pub weak_ref_proto: ObjectHandle,
    pub finalization_registry_proto: ObjectHandle,
    pub bigint_proto: ObjectHandle,
    pub array_buffer_proto: ObjectHandle,
    pub shared_array_buffer_proto: ObjectHandle,
    pub data_view_proto: ObjectHandle,
    pub typed_array_ctor: ObjectHandle,
    pub typed_array_base_proto: ObjectHandle,
    pub typed_array_protos: [ObjectHandle; 11],
    pub regexp_proto: ObjectHandle,
    pub promise_proto: ObjectHandle,
    pub iterator_proto: ObjectHandle,
    pub generator_proto: ObjectHandle,
    pub date_proto: ObjectHandle,
    pub array_values_fn: ObjectHandle,
    pub eval_error_proto: ObjectHandle,
    pub uri_error_proto: ObjectHandle,
    pub aggregate_error_proto: ObjectHandle,
    #[cfg(feature = "intl")]
    pub intl_locale_proto: ObjectHandle,
    #[cfg(feature = "intl")]
    pub intl_number_format_proto: ObjectHandle,
    #[cfg(feature = "intl")]
    pub intl_collator_proto: ObjectHandle,
    #[cfg(feature = "intl")]
    pub intl_plural_rules_proto: ObjectHandle,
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
        if let Some(modern) = &self.modern {
            modern.trace(tracer);
        }
    }
}

impl TraceRoots for ModernIntrinsics {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.mark_object(self.symbol_proto);
        tracer.mark_object(self.map_proto);
        tracer.mark_object(self.set_proto);
        tracer.mark_object(self.weak_map_proto);
        tracer.mark_object(self.weak_set_proto);
        tracer.mark_object(self.weak_ref_proto);
        tracer.mark_object(self.finalization_registry_proto);
        tracer.mark_object(self.bigint_proto);
        tracer.mark_object(self.array_buffer_proto);
        tracer.mark_object(self.shared_array_buffer_proto);
        tracer.mark_object(self.data_view_proto);
        tracer.mark_object(self.typed_array_base_proto);
        tracer.mark_object(self.typed_array_ctor);
        for &p in &self.typed_array_protos {
            tracer.mark_object(p);
        }
        tracer.mark_object(self.regexp_proto);
        tracer.mark_object(self.promise_proto);
        tracer.mark_object(self.iterator_proto);
        tracer.mark_object(self.generator_proto);
        tracer.mark_object(self.date_proto);
        tracer.mark_object(self.array_values_fn);
        tracer.mark_object(self.eval_error_proto);
        tracer.mark_object(self.uri_error_proto);
        tracer.mark_object(self.aggregate_error_proto);
        #[cfg(feature = "intl")]
        {
            tracer.mark_object(self.intl_locale_proto);
            tracer.mark_object(self.intl_number_format_proto);
            tracer.mark_object(self.intl_collator_proto);
            tracer.mark_object(self.intl_plural_rules_proto);
        }
    }
}

struct DefNativeRoots<'a> {
    intrinsics: &'a Intrinsics,
    func: ObjectHandle,
    name_sh: Option<negu_runtime::StringHandle>,
}

impl TraceRoots for DefNativeRoots<'_> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.intrinsics.trace(tracer);
        tracer.mark_object(self.func);
        if let Some(sh) = self.name_sh {
            tracer.mark_string(sh);
        }
    }
}

pub(crate) struct BootstrapCache {
    fn_shape: ShapeId,
    name_slots: Vec<u32>,
    name_hashes: Vec<u64>,
    name_count: usize,
}

impl BootstrapCache {
    fn new(fn_shape: ShapeId, expected: usize) -> Self {
        let cap = ((expected.saturating_mul(10)) / 7)
            .saturating_add(1)
            .max(64)
            .next_power_of_two();
        Self {
            fn_shape,
            name_slots: vec![u32::MAX; cap],
            name_hashes: vec![0; cap],
            name_count: 0,
        }
    }

    fn intern_name(
        &mut self,
        heap: &mut Heap,
        text: &str,
        roots: &dyn TraceRoots,
    ) -> Result<StringHandle, GcError> {
        let hash = fnv1a_bytes(text.as_bytes());
        let mask = self.name_slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let raw = self.name_slots[idx];
            if raw == u32::MAX {
                break;
            }
            if self.name_hashes[idx] == hash {
                let sh = StringHandle(raw);
                if heap.get_string(sh).is_ok_and(|s| s.eq_str(text)) {
                    return Ok(sh);
                }
            }
            idx = (idx + 1) & mask;
        }
        let sh = heap.alloc_str(text, roots)?;
        if (self.name_count + 1) * 10 >= self.name_slots.len() * 7 {
            let new_len = self.name_slots.len() * 2;
            let mut ns = vec![u32::MAX; new_len];
            let mut nh = vec![0u64; new_len];
            let nmask = new_len - 1;
            for i in 0..self.name_slots.len() {
                if self.name_slots[i] != u32::MAX {
                    let h = self.name_hashes[i];
                    let mut p = (h as usize) & nmask;
                    while ns[p] != u32::MAX {
                        p = (p + 1) & nmask;
                    }
                    ns[p] = self.name_slots[i];
                    nh[p] = h;
                }
            }
            let mut p = (hash as usize) & nmask;
            while ns[p] != u32::MAX {
                p = (p + 1) & nmask;
            }
            ns[p] = sh.0;
            nh[p] = hash;
            self.name_slots = ns;
            self.name_hashes = nh;
        } else {
            self.name_slots[idx] = sh.0;
            self.name_hashes[idx] = hash;
        }
        self.name_count += 1;
        Ok(sh)
    }
}

pub(crate) fn alloc_native_fn_with_atom(
    heap: &mut Heap,
    boot: &mut BootstrapCache,
    intrinsics: &Intrinsics,
    name_atom: negu_runtime::AtomId,
    display_name: &str,
    id: NativeFnId,
    arity: u8,
) -> Result<ObjectHandle, GcError> {
    let name_sh = boot.intern_name(heap, display_name, intrinsics)?;
    let roots = DefNativeRoots {
        intrinsics,
        func: intrinsics.function_proto,
        name_sh: Some(name_sh),
    };
    heap.alloc_native_fn_fast(
        boot.fn_shape,
        intrinsics.function_proto,
        name_atom,
        arity,
        id,
        name_sh,
        &roots,
    )
}

pub(crate) fn alloc_native_fn(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    boot: &mut BootstrapCache,
    intrinsics: &Intrinsics,
    prop_name: &str,
    id: NativeFnId,
    arity: u8,
) -> Result<ObjectHandle, GcError> {
    let atom = atoms.intern_str(prop_name);
    alloc_native_fn_with_atom(heap, boot, intrinsics, atom, prop_name, id, arity)
}

#[allow(clippy::too_many_arguments)]
fn def_native(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    boot: &mut BootstrapCache,
    intrinsics: &Intrinsics,
    target: ObjectHandle,
    prop_name: &str,
    id: NativeFnId,
    arity: u8,
) -> Result<(), GcError> {
    let atom = atoms.intern_str(prop_name);
    let func = alloc_native_fn_with_atom(heap, boot, intrinsics, atom, prop_name, id, arity)?;
    let roots = DefNativeRoots {
        intrinsics,
        func,
        name_sh: None,
    };
    heap.set_property_attrs(
        target,
        atom,
        Value::from_object(func),
        PropertyAttrs::NON_ENUM,
        &roots,
    )
}

/// Inicializa la cadena de prototipos, constructores y el objeto global de capa 1.
pub fn bootstrap(heap: &mut Heap, atoms: &mut AtomTable) -> Result<Intrinsics, GcError> {
    bootstrap_with_library::<true>(heap, atoms)
}

pub fn bootstrap_with_library<const MODERN: bool>(
    heap: &mut Heap,
    atoms: &mut AtomTable,
) -> Result<Intrinsics, GcError> {
    if MODERN {
        heap.reserve_bootstrap(498, 329, 136);
    } else {
        heap.reserve_bootstrap(192, 160, 48);
    }
    let empty_roots = ();
    let object_proto = heap.alloc_ordinary(None, &empty_roots)?;
    let function_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    heap.mark_is_proto(function_proto);
    let fn_root = heap
        .shapes
        .try_create_with_proto(Some(function_proto))
        .ok_or(GcError::OutOfMemory)?;
    let (fn_len_shape, _) = heap
        .shapes
        .transition_add(
            fn_root,
            well_known::LENGTH,
            PropertyAttrs(PropertyAttrs::CONFIGURABLE),
        )
        .ok_or(GcError::OutOfMemory)?;
    let (native_fn_shape, _) = heap
        .shapes
        .transition_add(
            fn_len_shape,
            well_known::NAME,
            PropertyAttrs(PropertyAttrs::CONFIGURABLE),
        )
        .ok_or(GcError::OutOfMemory)?;
    let mut boot = BootstrapCache::new(native_fn_shape, if MODERN { 352 } else { 192 });
    let array_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let empty_str = heap.alloc_str("", &empty_roots)?;
    let string_proto = heap.alloc_primitive_wrapper(
        Some(object_proto),
        Value::from_string(empty_str),
        &empty_roots,
    )?;
    let number_proto =
        heap.alloc_primitive_wrapper(Some(object_proto), Value::from_int32(0), &empty_roots)?;
    let boolean_proto =
        heap.alloc_primitive_wrapper(Some(object_proto), Value::FALSE, &empty_roots)?;
    let error_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let type_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let range_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let syntax_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let reference_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let math_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let json_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let global_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let modern = if MODERN {
        let symbol_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let map_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let set_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let weak_map_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let weak_set_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let weak_ref_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let finalization_registry_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let bigint_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let array_buffer_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let shared_array_buffer_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let data_view_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let typed_array_base_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let typed_array_protos = [
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
            heap.alloc_ordinary(Some(typed_array_base_proto), &empty_roots)?,
        ];
        let regexp_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let promise_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let iterator_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let generator_proto = heap.alloc_ordinary(Some(iterator_proto), &empty_roots)?;
        let date_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        let eval_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
        let uri_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
        #[cfg(feature = "intl")]
        let intl_locale_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        #[cfg(feature = "intl")]
        let intl_number_format_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        #[cfg(feature = "intl")]
        let intl_collator_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
        #[cfg(feature = "intl")]
        let intl_plural_rules_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;

        Some(ModernIntrinsics {
            symbol_proto,
            map_proto,
            set_proto,
            weak_map_proto,
            weak_set_proto,
            weak_ref_proto,
            finalization_registry_proto,
            bigint_proto,
            array_buffer_proto,
            shared_array_buffer_proto,
            data_view_proto,
            typed_array_base_proto,
            typed_array_ctor: object_proto,
            typed_array_protos,
            regexp_proto,
            promise_proto,
            iterator_proto,
            generator_proto,
            date_proto,
            array_values_fn: object_proto,
            eval_error_proto,
            uri_error_proto,
            aggregate_error_proto: heap.alloc_ordinary(Some(error_proto), &empty_roots)?,
            #[cfg(feature = "intl")]
            intl_locale_proto,
            #[cfg(feature = "intl")]
            intl_number_format_proto,
            #[cfg(feature = "intl")]
            intl_collator_proto,
            #[cfg(feature = "intl")]
            intl_plural_rules_proto,
        })
    } else {
        None
    };
    let mut intrinsics = Intrinsics {
        global_obj,
        object_proto,
        object_base_shape: heap
            .shapes
            .try_create_with_proto(Some(object_proto))
            .ok_or(GcError::OutOfMemory)?,
        function_proto,
        array_proto,
        array_base_shape: heap
            .shapes
            .try_create_with_proto(Some(array_proto))
            .ok_or(GcError::OutOfMemory)?,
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
        modern,
    };

    // Formas privadas temporales durante el bootstrap: evita conservar una shape
    // por cada prefijo de propiedades en los prototipos y globales integrados.
    let common = [
        global_obj,
        object_proto,
        function_proto,
        array_proto,
        string_proto,
        number_proto,
        boolean_proto,
        error_proto,
        math_obj,
        json_obj,
    ];
    let extra = modern.map(|m| {
        [
            m.symbol_proto,
            m.map_proto,
            m.set_proto,
            m.weak_map_proto,
            m.weak_set_proto,
            m.weak_ref_proto,
            m.finalization_registry_proto,
            m.bigint_proto,
            m.array_buffer_proto,
            m.shared_array_buffer_proto,
            m.data_view_proto,
            m.typed_array_base_proto,
            m.regexp_proto,
            m.promise_proto,
            m.date_proto,
            m.iterator_proto,
            m.generator_proto,
        ]
    });
    let builders = common.into_iter().chain(extra.into_iter().flatten());
    for handle in builders.clone() {
        let mut private = Shape::empty(heap.get_prototype(handle)?);
        private.is_dictionary = true;
        let id = heap
            .shapes
            .try_alloc_shape(private)
            .ok_or(GcError::OutOfMemory)?;
        heap.get_object_mut(handle)?.shape = id;
    }

    let mut extra_builders: Vec<ObjectHandle> = Vec::with_capacity(4);
    let privatize_ctor = |heap: &mut Heap,
                          handle: ObjectHandle,
                          list: &mut Vec<ObjectHandle>|
     -> Result<(), GcError> {
        let sid = heap.get_object(handle)?.shape;
        let mut private = heap.shapes.get(sid).ok_or(GcError::InvalidHandle)?.clone();
        private.transitions.clear();
        private.is_dictionary = true;
        private.dict = None;
        let id = heap
            .shapes
            .try_alloc_shape(private)
            .ok_or(GcError::OutOfMemory)?;
        heap.get_object_mut(handle)?.shape = id;
        list.push(handle);
        Ok(())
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
        &mut boot,
        &intrinsics,
        global_obj,
        "isNaN",
        native::GLOBAL_IS_NAN,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        global_obj,
        "isFinite",
        native::GLOBAL_IS_FINITE,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        global_obj,
        "parseInt",
        native::GLOBAL_PARSE_INT,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        global_obj,
        "parseFloat",
        native::GLOBAL_PARSE_FLOAT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        global_obj,
        "encodeURI",
        native::GLOBAL_ENCODE_URI,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        global_obj,
        "decodeURI",
        native::GLOBAL_DECODE_URI,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        global_obj,
        "encodeURIComponent",
        native::GLOBAL_ENCODE_URI_COMP,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        global_obj,
        "decodeURIComponent",
        native::GLOBAL_DECODE_URI_COMP,
        1,
    )?;
    if MODERN {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            global_obj,
            "eval",
            native::GLOBAL_EVAL,
            1,
        )?;
    }
    // `Object` y `Object.prototype`.
    let a_proto = well_known::PROTOTYPE;
    let a_ctor = well_known::CONSTRUCTOR;
    let a_obj = atoms.intern_str("Object");
    let object_ctor = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "Object",
        native::OBJECT_CTOR,
        1,
    )?;
    privatize_ctor(heap, object_ctor, &mut extra_builders)?;
    heap.set_property(
        object_ctor,
        a_proto,
        Value::from_object(object_proto),
        &intrinsics,
    )?;
    heap.set_property_attrs(
        object_proto,
        a_ctor,
        Value::from_object(object_ctor),
        PropertyAttrs::NON_ENUM,
        &intrinsics,
    )?;
    for (name, id, arity) in [
        ("is", native::OBJECT_IS, 2),
        ("keys", native::OBJECT_KEYS, 1),
        ("values", native::OBJECT_VALUES, 1),
        ("entries", native::OBJECT_ENTRIES, 1),
        ("fromEntries", native::OBJECT_FROM_ENTRIES, 1),
        ("assign", native::OBJECT_ASSIGN, 2),
        ("create", native::OBJECT_CREATE, 2),
        (
            "getOwnPropertyDescriptors",
            native::OBJECT_GET_OWN_PROP_DESCS,
            1,
        ),
        ("getPrototypeOf", native::OBJECT_GET_PROTO, 1),
        ("setPrototypeOf", native::OBJECT_SET_PROTO, 2),
        ("hasOwn", native::OBJECT_STATIC_HAS_OWN, 2),
        ("defineProperty", native::OBJECT_DEFINE_PROPERTY, 3),
        ("defineProperties", native::OBJECT_DEFINE_PROPERTIES, 2),
        (
            "getOwnPropertyDescriptor",
            native::OBJECT_GET_OWN_PROP_DESC,
            2,
        ),
        ("getOwnPropertyNames", native::OBJECT_GET_OWN_PROP_NAMES, 1),
        ("freeze", native::OBJECT_FREEZE, 1),
        ("isFrozen", native::OBJECT_IS_FROZEN, 1),
        ("seal", native::OBJECT_SEAL, 1),
        ("isSealed", native::OBJECT_IS_SEALED, 1),
        ("preventExtensions", native::OBJECT_PREVENT_EXT, 1),
        ("isExtensible", native::OBJECT_IS_EXTENSIBLE, 1),
    ] {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            object_ctor,
            name,
            id,
            arity,
        )?;
    }
    for (name, id, arity) in [
        ("hasOwnProperty", native::OBJECT_HAS_OWN, 1),
        ("propertyIsEnumerable", native::OBJECT_PROP_IS_ENUM, 1),
        ("isPrototypeOf", native::OBJECT_IS_PROTO_OF, 1),
        ("toString", native::OBJECT_TO_STRING, 0),
        ("toLocaleString", native::OBJECT_TO_LOCALE_STRING, 0),
        ("valueOf", native::OBJECT_VALUE_OF, 0),
        ("__defineGetter__", native::OBJECT_DEFINE_GETTER, 2),
        ("__defineSetter__", native::OBJECT_DEFINE_SETTER, 2),
        ("__lookupGetter__", native::OBJECT_LOOKUP_GETTER, 1),
        ("__lookupSetter__", native::OBJECT_LOOKUP_SETTER, 1),
    ] {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            object_proto,
            name,
            id,
            arity,
        )?;
    }
    heap.set_property(
        global_obj,
        a_obj,
        Value::from_object(object_ctor),
        &intrinsics,
    )?;

    // `Function` y `Function.prototype`.
    let a_fn = atoms.intern_str("Function");
    let fn_ctor = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "Function",
        native::FUNCTION_CTOR,
        1,
    )?;
    heap.set_property(
        fn_ctor,
        a_proto,
        Value::from_object(function_proto),
        &intrinsics,
    )?;
    heap.set_property_attrs(
        function_proto,
        a_ctor,
        Value::from_object(fn_ctor),
        PropertyAttrs::NON_ENUM,
        &intrinsics,
    )?;
    heap.set_property(global_obj, a_fn, Value::from_object(fn_ctor), &intrinsics)?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        function_proto,
        "call",
        native::FN_CALL,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        function_proto,
        "apply",
        native::FN_APPLY,
        2,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        function_proto,
        "bind",
        native::FN_BIND,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        function_proto,
        "toString",
        native::FUNCTION_TO_STRING,
        0,
    )?;

    // `Boolean` y `Boolean.prototype`.
    let a_bool = atoms.intern_str("Boolean");
    let bool_ctor = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "Boolean",
        native::BOOLEAN_CTOR,
        1,
    )?;
    heap.set_property(
        bool_ctor,
        a_proto,
        Value::from_object(boolean_proto),
        &intrinsics,
    )?;
    heap.set_property_attrs(
        boolean_proto,
        a_ctor,
        Value::from_object(bool_ctor),
        PropertyAttrs::NON_ENUM,
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        boolean_proto,
        "toString",
        native::BOOLEAN_TO_STRING,
        0,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        boolean_proto,
        "valueOf",
        native::BOOLEAN_VALUE_OF,
        0,
    )?;
    heap.set_property(
        global_obj,
        a_bool,
        Value::from_object(bool_ctor),
        &intrinsics,
    )?;

    // `Array` y `Array.prototype`.
    let a_arr = atoms.intern_str("Array");
    let array_ctor = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "Array",
        native::ARRAY_CTOR,
        1,
    )?;
    privatize_ctor(heap, array_ctor, &mut extra_builders)?;
    heap.set_property(
        array_ctor,
        a_proto,
        Value::from_object(array_proto),
        &intrinsics,
    )?;
    heap.set_property_attrs(
        array_proto,
        a_ctor,
        Value::from_object(array_ctor),
        PropertyAttrs::NON_ENUM,
        &intrinsics,
    )?;
    for (name, id, arity) in [
        ("isArray", native::ARRAY_IS_ARRAY, 1),
        ("from", native::ARRAY_FROM, 1),
        ("of", native::ARRAY_OF, 0),
    ] {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            array_ctor,
            name,
            id,
            arity,
        )?;
    }
    for (name, id, arity) in [
        ("push", native::ARRAY_PUSH, 1),
        ("pop", native::ARRAY_POP, 0),
        ("shift", native::ARRAY_SHIFT, 0),
        ("unshift", native::ARRAY_UNSHIFT, 1),
        ("splice", native::ARRAY_SPLICE, 2),
        ("concat", native::ARRAY_CONCAT, 1),
        ("slice", native::ARRAY_SLICE, 2),
        ("indexOf", native::ARRAY_INDEX_OF, 1),
        ("lastIndexOf", native::ARRAY_LAST_INDEX_OF, 1),
        ("includes", native::ARRAY_INCLUDES, 1),
        ("join", native::ARRAY_JOIN, 1),
        ("toString", native::ARRAY_TO_STRING, 0),
        ("toLocaleString", native::ARRAY_TO_LOCALE_STRING, 0),
        ("reverse", native::ARRAY_REVERSE, 0),
        ("sort", native::ARRAY_SORT, 1),
        ("map", native::ARRAY_MAP, 1),
        ("filter", native::ARRAY_FILTER, 1),
        ("forEach", native::ARRAY_FOR_EACH, 1),
        ("reduce", native::ARRAY_REDUCE, 1),
        ("reduceRight", native::ARRAY_REDUCE_RIGHT, 1),
        ("some", native::ARRAY_SOME, 1),
        ("every", native::ARRAY_EVERY, 1),
        ("copyWithin", native::ARRAY_COPY_WITHIN, 2),
        ("findLast", native::ARRAY_FIND_LAST, 1),
        ("findLastIndex", native::ARRAY_FIND_LAST_INDEX, 1),
        ("toReversed", native::ARRAY_TO_REVERSED, 0),
        ("toSorted", native::ARRAY_TO_SORTED, 1),
        ("toSpliced", native::ARRAY_TO_SPLICED, 2),
        ("with", native::ARRAY_WITH, 2),
        ("find", native::ARRAY_FIND, 1),
        ("findIndex", native::ARRAY_FIND_INDEX, 1),
        ("flat", native::ARRAY_FLAT, 0),
        ("fill", native::ARRAY_FILL, 1),
        ("at", native::ARRAY_AT, 1),
    ] {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            array_proto,
            name,
            id,
            arity,
        )?;
    }
    heap.set_property(
        global_obj,
        a_arr,
        Value::from_object(array_ctor),
        &intrinsics,
    )?;

    // `String` y `String.prototype`.
    let a_str = atoms.intern_str("String");
    let string_ctor = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "String",
        native::STRING_CTOR,
        1,
    )?;
    privatize_ctor(heap, string_ctor, &mut extra_builders)?;
    heap.set_property(
        string_ctor,
        a_proto,
        Value::from_object(string_proto),
        &intrinsics,
    )?;
    heap.set_property_attrs(
        string_proto,
        a_ctor,
        Value::from_object(string_ctor),
        PropertyAttrs::NON_ENUM,
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        string_ctor,
        "fromCharCode",
        native::STRING_FROM_CHAR_CODE,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        string_ctor,
        "fromCodePoint",
        native::STRING_FROM_CODE_POINT,
        1,
    )?;
    for (name, id, arity) in [
        ("charCodeAt", native::STRING_CHAR_CODE_AT, 1),
        ("charAt", native::STRING_CHAR_AT, 1),
        ("codePointAt", native::STRING_CODE_POINT_AT, 1),
        ("at", native::STRING_AT, 1),
        ("slice", native::STRING_SLICE, 2),
        ("substring", native::STRING_SUBSTRING, 2),
        ("substr", native::STRING_SUBSTR, 2),
        ("indexOf", native::STRING_INDEX_OF, 1),
        ("lastIndexOf", native::STRING_LAST_INDEX_OF, 1),
        ("includes", native::STRING_INCLUDES, 1),
        ("startsWith", native::STRING_STARTS_WITH, 1),
        ("endsWith", native::STRING_ENDS_WITH, 1),
        ("repeat", native::STRING_REPEAT, 1),
        ("padStart", native::STRING_PAD_START, 1),
        ("padEnd", native::STRING_PAD_END, 1),
        ("localeCompare", native::STRING_LOCALE_COMPARE, 1),
        ("trim", native::STRING_TRIM, 0),
        ("trimStart", native::STRING_TRIM_START, 0),
        ("trimEnd", native::STRING_TRIM_END, 0),
        ("toLowerCase", native::STRING_TO_LOWER, 0),
        ("toUpperCase", native::STRING_TO_UPPER, 0),
        ("toLocaleUpperCase", native::STRING_TO_UPPER, 0),
        ("split", native::STRING_SPLIT, 1),
        ("concat", native::STRING_CONCAT, 1),
        ("replace", native::STRING_REPLACE, 2),
        ("replaceAll", native::STRING_REPLACE_ALL, 2),
        ("valueOf", native::STRING_VALUE_OF, 0),
        ("toString", native::STRING_VALUE_OF, 0),
    ] {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            string_proto,
            name,
            id,
            arity,
        )?;
    }
    for (alias, name) in [("trimLeft", "trimStart"), ("trimRight", "trimEnd")] {
        let f = heap.get_property(string_proto, atoms.intern_str(name))?;
        heap.set_property_attrs(
            string_proto,
            atoms.intern_str(alias),
            f,
            PropertyAttrs::NON_ENUM,
            &intrinsics,
        )?;
    }
    heap.set_property(
        global_obj,
        a_str,
        Value::from_object(string_ctor),
        &intrinsics,
    )?;

    // `Number` y `Number.prototype`.
    let a_num = atoms.intern_str("Number");
    let number_ctor = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "Number",
        native::NUMBER_CTOR,
        1,
    )?;
    privatize_ctor(heap, number_ctor, &mut extra_builders)?;
    heap.set_property(
        number_ctor,
        a_proto,
        Value::from_object(number_proto),
        &intrinsics,
    )?;
    heap.set_property_attrs(
        number_proto,
        a_ctor,
        Value::from_object(number_ctor),
        PropertyAttrs::NON_ENUM,
        &intrinsics,
    )?;
    for (name, id, arity) in [
        ("isNaN", native::NUMBER_IS_NAN, 1),
        ("isFinite", native::NUMBER_IS_FINITE, 1),
        ("isInteger", native::NUMBER_IS_INTEGER, 1),
        ("isSafeInteger", native::NUMBER_IS_SAFE_INTEGER, 1),
        ("parseInt", native::GLOBAL_PARSE_INT, 2),
        ("parseFloat", native::GLOBAL_PARSE_FLOAT, 1),
    ] {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            number_ctor,
            name,
            id,
            arity,
        )?;
    }
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        number_proto,
        "toString",
        native::NUMBER_TO_STRING,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        number_proto,
        "toLocaleString",
        native::NUMBER_TO_LOCALE_STRING,
        0,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        number_proto,
        "toFixed",
        native::NUMBER_TO_FIXED,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        number_proto,
        "toPrecision",
        native::NUMBER_TO_PRECISION,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        number_proto,
        "toExponential",
        native::NUMBER_TO_EXPONENTIAL,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        number_proto,
        "valueOf",
        native::NUMBER_VALUE_OF,
        0,
    )?;
    for (name, val) in [
        ("MAX_SAFE_INTEGER", number::MAX_SAFE_INTEGER),
        ("MIN_SAFE_INTEGER", number::MIN_SAFE_INTEGER),
        ("MAX_VALUE", number::MAX_VALUE),
        ("MIN_VALUE", number::MIN_VALUE),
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
        ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2),
        ("LN2", core::f64::consts::LN_2),
        ("LN10", core::f64::consts::LN_10),
        ("LOG2E", core::f64::consts::LOG2_E),
        ("LOG10E", core::f64::consts::LOG10_E),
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
    for (name, id, arity) in [
        ("abs", native::MATH_ABS, 1),
        ("floor", native::MATH_FLOOR, 1),
        ("ceil", native::MATH_CEIL, 1),
        ("round", native::MATH_ROUND, 1),
        ("trunc", native::MATH_TRUNC, 1),
        ("sqrt", native::MATH_SQRT, 1),
        ("cbrt", native::MATH_CBRT, 1),
        ("sin", native::MATH_SIN, 1),
        ("cos", native::MATH_COS, 1),
        ("tan", native::MATH_TAN, 1),
        ("asin", native::MATH_ASIN, 1),
        ("acos", native::MATH_ACOS, 1),
        ("atan", native::MATH_ATAN, 1),
        ("atan2", native::MATH_ATAN2, 2),
        ("exp", native::MATH_EXP, 1),
        ("expm1", native::MATH_EXPM1, 1),
        ("log", native::MATH_LOG, 1),
        ("log1p", native::MATH_LOG1P, 1),
        ("log2", native::MATH_LOG2, 1),
        ("log10", native::MATH_LOG10, 1),
        ("sinh", native::MATH_SINH, 1),
        ("cosh", native::MATH_COSH, 1),
        ("tanh", native::MATH_TANH, 1),
        ("hypot", native::MATH_HYPOT, 2),
        ("fround", native::MATH_FROUND, 1),
        ("min", native::MATH_MIN, 2),
        ("max", native::MATH_MAX, 2),
        ("sign", native::MATH_SIGN, 1),
        ("imul", native::MATH_IMUL, 2),
        ("clz32", native::MATH_CLZ32, 1),
        ("pow", native::MATH_POW, 2),
        ("random", native::MATH_RANDOM, 0),
    ] {
        def_native(
            heap,
            atoms,
            &mut boot,
            &intrinsics,
            math_obj,
            name,
            id,
            arity,
        )?;
    }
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
        &mut boot,
        &intrinsics,
        json_obj,
        "parse",
        native::JSON_PARSE,
        1,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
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
    let a_name = well_known::NAME;
    let a_message = well_known::MESSAGE;
    let a_ctor = well_known::CONSTRUCTOR;
    let empty_msg = heap.alloc_str("", &intrinsics)?;
    let mut base_error_ctor: Option<ObjectHandle> = None;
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
        let ctor = alloc_native_fn(heap, atoms, &mut boot, &intrinsics, name, id, 1)?;
        if let Some(err_ctor) = base_error_ctor {
            heap.set_prototype(ctor, Some(err_ctor))?;
        } else {
            base_error_ctor = Some(ctor);
        }
        let name_str = boot.intern_name(heap, name, &intrinsics)?;
        heap.set_property_attrs(
            proto,
            a_name,
            Value::from_string(name_str),
            PropertyAttrs::NON_ENUM,
            &intrinsics,
        )?;
        heap.set_property_attrs(
            proto,
            a_message,
            Value::from_string(empty_msg),
            PropertyAttrs::NON_ENUM,
            &intrinsics,
        )?;
        heap.set_property_attrs(
            proto,
            a_ctor,
            Value::from_object(ctor),
            PropertyAttrs::NON_ENUM,
            &intrinsics,
        )?;
        heap.set_property(ctor, a_proto, Value::from_object(proto), &intrinsics)?;
        heap.set_property(global_obj, atom, Value::from_object(ctor), &intrinsics)?;
    }
    let get = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "get stack",
        native::ERROR_STACK_GET,
        0,
    )?;
    let set = alloc_native_fn(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        "set stack",
        native::ERROR_STACK_SET,
        1,
    )?;
    let acc = heap.alloc_accessor(
        Some(Value::from_object(get)),
        Some(Value::from_object(set)),
        &intrinsics,
    )?;
    heap.define_property(
        error_proto,
        atoms.intern_str("stack"),
        Value::from_object(acc),
        PropertyAttrs(PropertyAttrs::ACCESSOR | PropertyAttrs::CONFIGURABLE),
        &intrinsics,
    )?;
    def_native(
        heap,
        atoms,
        &mut boot,
        &intrinsics,
        error_proto,
        "toString",
        native::ERROR_TO_STRING,
        0,
    )?;

    if MODERN {
        layer2::bootstrap_layer2(heap, atoms, &mut boot, &mut intrinsics)?;
        #[cfg(feature = "intl")]
        intl::bootstrap_intl(heap, atoms, &mut boot, &intrinsics)?;
    }

    for handle in builders.chain(extra_builders) {
        let id = heap.get_object(handle)?.shape;
        let shape = heap.shapes.get_mut(id).ok_or(GcError::InvalidHandle)?;
        if shape.prop_count() < DICT_THRESHOLD {
            shape.is_dictionary = false;
            shape.dict = None;
        }
    }

    Ok(intrinsics)
}

#[cfg(test)]
mod tests {
    use super::unicode_norm::{NormForm, UNICODE_VERSION, normalize_utf16};
    use alloc::vec;

    #[test]
    fn unicode_norm_covers_forms_overrides_hangul_and_surrogates() {
        assert!(!UNICODE_VERSION.is_empty());
        assert_eq!(
            normalize_utf16(&[b'e' as u16, 0x0301], NormForm::Nfc),
            vec![0x00E9]
        );
        assert_eq!(
            normalize_utf16(&[0x00E9], NormForm::Nfd),
            vec![b'e' as u16, 0x0301]
        );
        assert_eq!(
            normalize_utf16(&[0xFB01], NormForm::Nfkc),
            vec![b'f' as u16, b'i' as u16]
        );
        assert_eq!(
            normalize_utf16(&[0xFB01], NormForm::Nfkd),
            vec![b'f' as u16, b'i' as u16]
        );
        assert_eq!(
            normalize_utf16(&[0x0385], NormForm::Nfd),
            vec![0x00A8, 0x0301]
        );
        assert_eq!(
            normalize_utf16(&[0x0385], NormForm::Nfkd),
            vec![0x0020, 0x0308, 0x0301]
        );
        assert_eq!(
            normalize_utf16(&[0x03D3], NormForm::Nfkd),
            vec![0x03A5, 0x0301]
        );
        assert_eq!(
            normalize_utf16(&[0x03D4], NormForm::Nfkd),
            vec![0x03A5, 0x0308]
        );
        assert_eq!(normalize_utf16(&[0x2000], NormForm::Nfkd), vec![0x0020]);
        assert_eq!(normalize_utf16(&[0x2001], NormForm::Nfkd), vec![0x0020]);
        assert_eq!(
            normalize_utf16(&[0x1112, 0x1161, 0x11AB], NormForm::Nfc),
            vec![0xD55C]
        );
        assert_eq!(
            normalize_utf16(&[0xD55C], NormForm::Nfd),
            vec![0x1112, 0x1161, 0x11AB]
        );
        assert_eq!(
            normalize_utf16(&[0xD800, b'e' as u16, 0x0301, 0xDC00], NormForm::Nfc),
            vec![0xD800, 0x00E9, 0xDC00]
        );
    }

    #[test]
    fn math_random_and_string_helpers() {
        assert_eq!(super::math::normalize_random(-1.0), 0.0);
        assert_eq!(super::math::normalize_random(f64::NAN), 0.0);
        assert_eq!(super::math::normalize_random(f64::INFINITY), 0.0);
        assert_eq!(super::math::normalize_random(1.0), 0.0);
        assert_eq!(super::math::normalize_random(2.25), 0.25);
        assert_eq!(super::string::substr_range(6, -3.0, Some(2.0)), (3, 5));
        assert_eq!(super::string::substr_range(6, 2.0, None), (2, 6));
        assert_eq!(super::string::substr_range(6, 2.0, Some(-1.0)), (2, 2));
        let units = [b'A' as u16, 0xD83D, 0xDE00, 0xD800, b'B' as u16];
        assert_eq!(
            super::string::next_utf16_codepoint(&units, 0),
            Some((&units[0..1], 1))
        );
        assert_eq!(
            super::string::next_utf16_codepoint(&units, 1),
            Some((&units[1..3], 3))
        );
        assert_eq!(
            super::string::next_utf16_codepoint(&units, 3),
            Some((&units[3..4], 4))
        );
        assert_eq!(
            super::string::next_utf16_codepoint(&units, 4),
            Some((&units[4..5], 5))
        );
        assert_eq!(super::string::next_utf16_codepoint(&units, 5), None);
    }
}
