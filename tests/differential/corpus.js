// Corpus diferencial determinista: debe producir salida byte a byte idéntica
// en QuickJS-ng (`qjs`), Negu CLI (`negu run`) y Negu AOT (`negu build --target native`).

function emit(name, value) {
    print(name + "=" + value);
}

// 1. Closures en for (let) — ámbito por iteración, mutación y continue
var forLetFns = [];
for (let i = 0; i < 3; i++) {
    forLetFns.push(() => i);
}
emit("for_let_basic", forLetFns.map(f => f()).join(","));

var forLetMut = [];
for (let i = 0; i < 3; i++) {
    forLetMut.push(() => i);
    if (i === 1) {
        i = 10;
    }
}
emit("for_let_mut", forLetMut.map(f => f()).join(","));

var forLetCont = [];
for (let i = 0; i < 4; i++) {
    if (i === 2) {
        continue;
    }
    forLetCont.push(() => i);
}
emit("for_let_cont", forLetCont.map(f => f()).join(","));

var forLetDestr = [];
for (let [a, b] = [1, 10]; a <= 3; a++, b += 10) {
    forLetDestr.push(() => a + b);
}
emit("for_let_destr", forLetDestr.map(f => f()).join(","));

var forOfFns = [];
for (let x of [4, 5, 6]) {
    forOfFns.push(() => x);
}
emit("for_of_let", forOfFns.map(f => f()).join(","));

// 2. Closures anidadas y hoisting
function makeCounter() {
    let n = 0;
    return { inc() { n += 1; return n; }, get() { return n; } };
}
var cnt = makeCounter();
cnt.inc();
cnt.inc();
emit("counter", cnt.get());

function hoistCheck() {
    const r = early();
    function early() { return hidden; }
    var hidden = 7;
    return String(r) + ":" + hidden;
}
emit("hoist", hoistCheck());

// 3. Arrow functions: this léxico, rechazo de new
var receiver = {
    x: 21,
    get() {
        const inner = () => () => this.x;
        return inner()();
    },
    callDetached() {
        const f = () => this.x;
        return f.call({ x: 999 });
    },
};
emit("arrow_this", receiver.get() + ":" + receiver.callDetached());

var arrowNewErr = "";
try {
    const A = () => {};
    new A();
} catch (e) {
    arrowNewErr = e.name;
}
emit("arrow_new", arrowNewErr);

// 4. Etiquetas break/continue y bloque etiquetado
var lblBreak = "";
outer: for (let i = 0; i < 3; i++) {
    for (let j = 0; j < 3; j++) {
        if (i === 1 && j === 1) break outer;
        lblBreak += i + "" + j + ",";
    }
}
emit("label_break", lblBreak);

var lblCont = "";
out2: for (let i = 0; i < 3; i++) {
    for (let j = 0; j < 3; j++) {
        if (j === 1) continue out2;
        lblCont += i + "" + j + ",";
    }
}
emit("label_continue", lblCont);

var lblBlk = 0;
blk: {
    lblBlk = 1;
    break blk;
    lblBlk = 2;
}
emit("label_block", lblBlk);

// 5. arguments, ...rest y Function.prototype.apply
function sumArgs() {
    let s = 0;
    for (let i = 0; i < arguments.length; i++) s += arguments[i];
    return s;
}
function arrowArgs() {
    return (() => arguments[0] + arguments[1])(9, 9);
}
function restDemo(a, ...rest) {
    return a + ":" + rest.join(",");
}
function fwd() {
    return sumArgs.apply(null, arguments);
}
emit("args", sumArgs(1, 2, 3) + ":" + arrowArgs(10, 20) + ":" + restDemo(1, 2, 3));
emit("apply", fwd(4, 5, 6) + ":" + sumArgs.apply(null, { 0: 2, 1: 3, length: 2 }));

// 6. TDZ de bloque, let sin inicializador y expresión de función nombrada
var tdzErr = "";
try {
    let x = 1;
    { const b = x; let x = 2; }
} catch (e) {
    tdzErr = e.name;
}
emit("block_tdz", tdzErr);

let uninit;
emit("uninit_let", String(uninit));

const fact = function f(n) { return n <= 1 ? 1 : n * f(n - 1); };
emit("named_fn", fact(5) + ":" + (function named() { return typeof named; })());

// 7. delete y Object.create(null)
var delObj = { a: 1, b: 2 };
emit("delete", delete delObj.a);
delObj.c = 3;
emit("delete_after", ("a" in delObj) + ":" + Object.keys(delObj).join(",") + ":" + delObj.b + ":" + delObj.c);

var nullObj = Object.create(null);
nullObj.k = 9;
emit("create_null", ("toString" in nullObj) + ":" + String(Object.getPrototypeOf(nullObj)) + ":" + nullObj.k);

// 8. Seguridad de pila: generador reentrante
var genErr = "";
function* reent() {
    git.next();
    yield 1;
}
var git = reent();
try {
    git.next();
} catch (e) {
    genErr = e.name;
}
emit("gen_reentrant", genErr);

// 9. Number.prototype.toString(radix)
emit(
    "num_radix",
    [
        (255).toString(16),
        (10).toString(2),
        (35).toString(36),
        (-255).toString(16),
        (0).toString(16),
        (2.5).toString(2),
    ].join(",")
);

var radixErr = "";
try {
    (10).toString(37);
} catch (e) {
    radixErr = e.name;
}
emit("num_radix_err", radixErr);

// 10. String.prototype.replace / replaceAll / split
emit("str_replace_re", "hello world".replace(/(\w+)\s+(\w+)/, "$2 $1"));
emit("str_replace_lit", "abc".replace("b", "$$-$&-$`-$'"));
emit("str_replace_all", "a1b2".replaceAll(/(\d)/g, "[$1]"));
emit("str_replace_named", "a1b2".replace(/(?<n>\d)/g, "<$<n>>"));
emit("str_replace_cb", "a1b2".replace("1", (m, off) => m + "@" + off));
emit("str_split_cap", "a1b2c".split(/(\d)/).join(","));
emit("str_split_lim", "a1b2c".split(/(\d)/, 3).join(","));

// 11. JSON.stringify
var jObj = {
    a: 1,
    b: undefined,
    f: () => 2,
    c: { toJSON(k) { return "J:" + k; } },
    arr: [1, undefined, () => 0, 2],
};
emit("json_tojson", JSON.stringify(jObj));
emit("json_arr_rep", JSON.stringify({ a: 1, b: 2, c: 3 }, ["c", "a"]));
emit("json_fn_rep", JSON.stringify({ a: 1, b: 2 }, (k, v) => typeof v === "number" ? v * 2 : v));
emit("json_space", JSON.stringify({ a: 1 }, null, 2).replace(/\n/g, "\\n"));
emit("json_fn_root", String(JSON.stringify(() => {})));

// 12. Clases, super, herencia estática y subclases de Error
class Animal {
    constructor(name) { this.name = name; }
    speak() { return this.name + "!"; }
    static kind() { return "animal"; }
}
class Dog extends Animal {
    constructor(name, breed) {
        super(name);
        this.breed = breed;
    }
    speak() { return super.speak() + ":" + this.breed; }
    static kind() { return super.kind() + ":dog"; }
}
class QuietDog extends Animal {}
var dog = new Dog("Rex", "lab");
emit("class_super", dog.speak() + "|" + Dog.kind() + "|" + new QuietDog("Bo").speak());

class CustomError extends Error {
    constructor(msg) {
        super(msg);
        this.name = "CustomError";
    }
}
var ce = new CustomError("fallo");
emit("error_sub", (ce instanceof CustomError) + ":" + (ce instanceof Error) + ":" + ce.name + ":" + ce.message + ":" + ce.toString());

class DefaultErr extends Error {}
var de = new DefaultErr("boom");
emit("error_default", de.name + ":" + de.message + ":" + (typeof ce.stack === "string" && ce.stack.length > 0));

// 13. Optional chaining, destructuring assignment y tagged templates
var opt = { a: { b: 42 }, x: 10, m(d) { return this.x + d; } };
var nil = null;
var optDel = { k: 1 };
emit("opt_chain", [opt?.a?.b, String(nil?.a?.b), opt?.m?.(5), String(opt?.nope?.()), delete nil?.k, delete optDel?.k, "k" in optDel, true ? .5 : 1].join(","));

let swA = 1, swB = 2;
[swA, swB] = [swB, swA];
let dp = 0, dq = 0, dr = [];
[dp, dq = 9, ...dr] = [5, undefined, 7, 8];
let doa = 0, dob = 0, dorest = {};
({ a: doa, b: dob = 99, ...dorest } = { a: 3, c: 4 });
emit("destr_assign", [swA, swB, dp, dq, dr.join(";"), doa, dob, Object.keys(dorest).join(";")].join(","));

function tag(strings, x, y) {
    return strings[0] + "<" + x + ">" + strings[1] + "<" + y + ">" + strings.raw[0];
}
var th = {
    prefix: "H:",
    t(strings, v) { return this.prefix + strings[0] + v + strings.raw[1]; },
};
emit("tagged_tpl", tag`hi\n${1}:${2}`.replace(/\n/g, "\\n") + "|" + th.t`a=${5}\nb`);

// 14. Date determinista (sin Date.now())
var d0 = new Date(0);
var dIso = new Date("2024-02-29T12:34:56.789Z");
var dUtc = new Date(Date.UTC(2020, 0, 15, 8, 30, 0, 500));
var dMut = new Date(Date.UTC(2021, 5, 1, 0, 0, 0));
dMut.setUTCFullYear(2022, 6, 2);
var dInv = new Date("not-a-date");
emit("date_iso", d0.toISOString() + "|" + dIso.getUTCFullYear() + "-" + dIso.getUTCMonth() + "-" + dIso.getUTCDate() + "|" + dUtc.toISOString() + "|" + dMut.toISOString());
emit("date_inv", isNaN(dInv.getTime()) + "|" + dInv.toString() + "|" + String(dInv.toJSON()));

// 15. ToPrimitive / valueOf / Number('0x1F') / 0b / 0o (ADR-0049)
var tpObj = { valueOf() { return 10; }, toString() { return "99"; } };
var tpExotic = {
    [Symbol.toPrimitive](hint) {
        if (hint === "number") return 21;
        if (hint === "string") return "S";
        return 5;
    },
};
var tpNum = new Number(3);
tpNum.valueOf = () => 40;
emit("date_sub", new Date(1000) - new Date(0));
emit("top_prim", [
    tpObj - 3,
    tpObj * 2,
    tpObj < 20,
    tpObj == 10,
    +tpObj,
    ~tpObj,
    Number(tpObj),
    tpExotic + 1,
    tpExotic * 2,
    String(tpExotic),
    tpNum + 2,
].join(","));
emit("num_parse", [
    Number("0x1F"),
    Number("0b101"),
    Number("0o77"),
    +" 0x10 ",
    Number(""),
    isNaN(Number("0x")),
    isNaN(Number("inf")),
    isNaN(Number("1_0")),
].join(","));

// 16. Iterables en arguments, spread, Array.{values,keys,entries,flatMap}
function argsIter() {
    let s = 0;
    for (const x of arguments) s += x;
    return s + ":" + [...arguments].join(",");
}
emit("args_iter", argsIter(2, 4, 6));
emit("arr_iters", [
    [...[10, 20].values()].join(","),
    [...[10, 20].keys()].join(","),
    [...[10, 20].entries()].map(p => p[0] + "=" + p[1]).join(","),
    [1, 2, 3].flatMap(x => [x, x * 10]).join(","),
    [...new Set([4, 5, 4])].join(","),
].join("|"));

// 17. JSON.stringify con getters y JSON.parse con reviver
var jGetter = { get a() { return 42; }, b: 7 };
var jRev = JSON.parse('{"a":1,"b":2,"drop":3}', (k, v) => k === "drop" ? undefined : (typeof v === "number" ? v * 2 : v));
emit("json_getter_rev", JSON.stringify(jGetter) + "|" + jRev.a + ":" + jRev.b + ":" + ("drop" in jRev));

// 18. Campos de clase con arrows capturando this
class FieldNoCtor {
    x = 42;
    h = () => this.x;
}
class FieldWithCtor {
    y = 10;
    g = () => this.y;
    constructor(v) { this.y = v; }
}
class FieldBase {
    constructor(v) { this.b = v; }
}
class FieldSub extends FieldBase {
    s = () => this.b * 2;
}
emit("class_field_this", [new FieldNoCtor().h(), new FieldWithCtor(9).g(), new FieldSub(7).s()].join(","));

// 19. Metadatos de constructores, EvalError/URIError y modo estricto (ADR-0050)
var eEval = new EvalError("e");
var eUri = new URIError("u");
var decodeErr = "";
try { decodeURI("%"); } catch (e) { decodeErr = e.name; }
emit("ctor_meta", [
    TypeError.name + ":" + TypeError.length,
    Object.name + ":" + Object.length,
    Date.name + ":" + Date.length,
    EvalError.name + ":" + (eEval instanceof Error),
    URIError.name + ":" + (eUri instanceof Error),
    Object.getPrototypeOf(TypeError) === Error,
    decodeErr,
].join("|"));

function strictThisCheck() { "use strict"; return this === undefined; }
var stUndef = "", stFreeze = "", stDel = "", stSyntax = "";
try { (function() { "use strict"; undeclaredDiffXYZ = 1; })(); } catch (e) { stUndef = e.name; }
try { (function() { "use strict"; const o = Object.freeze({ a: 1 }); o.a = 2; })(); } catch (e) { stFreeze = e.name; }
try { (function() { "use strict"; const o = {}; Object.defineProperty(o, "k", { value: 1, configurable: false }); delete o.k; })(); } catch (e) { stDel = e.name; }
try { eval("'use strict'; var z = 1; delete z;"); } catch (e) { stSyntax = e.name; }
emit("strict_mode", [strictThisCheck(), stUndef, stFreeze, stDel, stSyntax].join(","));

// 20. Seguridad embebible (ADR-0048): RangeError atrapable, bind encadenado, 1+1+..., flat cíclico
var recCaught = "";
function recBoom() { return recBoom(); }
try { recBoom(); } catch (e) { recCaught = e.name; }
var bFn = function(v) { return v; };
for (var bi = 0; bi < 1000; bi++) { bFn = bFn.bind(null); }
var cycFlat = "";
var cycArr = [1];
cycArr.push(cycArr);
try { cycArr.flat(Infinity); } catch (e) { cycFlat = e.name; }
emit("safety_range", recCaught + ":" + bFn(42) + ":" + eval(new Array(2000).fill("1").join("+")) + ":" + cycFlat);

// 21. Alcance de `var` en bloques/bucles/catch/static{} (ADR-0053)
function varBlockChecks() {
    if (1) { var vbIf = 1; }
    for (var vbFor = 0; vbFor < 3 && true; vbFor++) {}
    for (var vbForOr = 0; vbForOr < 4 || false; vbForOr++) {}
    for (var vbIn in { p: 1, q: 2 }) {}
    for (var vbOf of [7, 8]) {}
    try { var vbTry = 9; } catch (e) {} finally { var vbFin = 10; }
    try { throw 1; } catch (e) { var e = 2; var vbCE = e; }
    if (1) { var vbCap = 5; var vbFn = () => vbCap; }
    vbCap = 12;
    return [vbIf, vbFor, vbForOr, vbIn, vbOf, vbTry, vbFin, typeof e, vbCE, vbCap, vbFn()].join(",");
}
class StaticBlockVar {
    static {
        if (1) { var sbX = 3; var sbG = () => sbX; }
        sbX = 6;
        this.v = sbX + ":" + sbG();
    }
}
try { throw 1; } catch (topCE) { var topCE = 2; var topCERes = topCE; }
emit("var_scope", varBlockChecks() + "|" + StaticBlockVar.v + "|" + typeof sbX + "|" + typeof topCE + ":" + topCERes);

// 22. Preservación de registros en `...rest` y desestructuración (ADR-0053)
function restRegOk(...r) {
    let a = 1, b = 2, c = 3, d = 4, e = 5, g = 6;
    return JSON.stringify([r, a, b, c, d, e, g]);
}
function catchDestrOk() {
    try { throw { a: 1, b: 2, c: 3 }; } catch ({ a, ...r }) {
        let x = 99, y = 88;
        return JSON.stringify({ a, r, x, y });
    }
}
function paramDestrOk({ a, ...r }, z) {
    let x = 99, y = 88;
    return JSON.stringify({ a, r, z, x, y });
}
emit("destr_regs", restRegOk(10, 20) + "|" + catchDestrOk() + "|" + paramDestrOk({ a: 1, b: 2 }, 7));

// 23. Object rest, spread, Object.assign y claves computadas (ADR-0053)
var orObj = { a: 1, b: 2, c: 3 };
var { a: orA, ...orR1 } = orObj;
var orK = "a";
var { [orK]: orX, 0: orY, ...orR2 } = { a: 1, b: 2, 0: 3 };
var orGC = 0;
var orG = { get a() { orGC++; return 1; }, b: 2 };
var { a: orGA, ...orR3 } = orG;
var orKC = 0;
var orKey = { toString() { orKC++; return "a"; } };
var { [orKey]: orKV, ...orR4 } = { a: 10, b: 20 };
var orS1 = Symbol("s1"), orS2 = Symbol("s2");
var { [orS1]: orSV, ...orR5 } = { [orS1]: 1, [orS2]: 2, z: 3 };
var { ...orStr } = "ab";
var { 0: orArr0, ...orArrR } = [10, 20, 30];
var orNullErr = "";
try { var { ...orNull } = null; } catch (e) { orNullErr = e.name; }
var orOg = { get a() { return 42; }, b: 2 };
var orSp = { ...orOg };
var orAsg = Object.assign({}, orOg, "xy");
emit("obj_rest", [
    orA + ":" + JSON.stringify(orR1),
    orX + ":" + orY + ":" + JSON.stringify(orR2),
    orGC + ":" + orGA + ":" + JSON.stringify(orR3),
    orKC + ":" + orKV + ":" + JSON.stringify(orR4),
    orSV + ":" + (orS1 in orR5) + ":" + orR5[orS2] + ":" + orR5.z,
    JSON.stringify(orStr),
    orArr0 + ":" + JSON.stringify(orArrR),
    orNullErr,
    JSON.stringify(orSp),
    orAsg.a + "," + orAsg.b + "," + orAsg[0] + "," + orAsg[1],
    ({ a: 42 })[{ toString() { return "a"; } }],
].join("|"));

// 24. Promesas (microtasks drenadas antes de salir)
Promise.resolve(123).then(v => emit("promise_micro", v));

// 25. Orden de claves, descriptores y errores
emit("ordered_keys", JSON.stringify(orAsg));
var descSym = Symbol("key");
var descObj = Object.create(null, {
    [descSym]: {value: 8},
    x: {get value() { return 3; }, enumerable: true}
});
emit("descriptors", [Object.keys(descObj), descObj.x,
    Object.getOwnPropertyDescriptors(descObj)[descSym].value].join("|"));
var aggregate = new AggregateError(new Set([1, 2]), "fail", {cause: 3});
emit("aggregate", [aggregate instanceof Error, aggregate.toString(),
    aggregate.errors.join("-"), aggregate.cause, Object.keys(aggregate).length].join("|"));
Promise.any([Promise.reject(1), Promise.reject(2)]).catch(e =>
    emit("any_errors", (e instanceof AggregateError) + ":" + e.errors.join(",")));

// 26. Secuencias, huecos, iteradores y comparación de cadenas
var sparseMap = Array.prototype.map.call({0: "a", 2: "c", length: 3}, x => x + x);
emit("array_like", [sparseMap.join("-"), 1 in sparseMap, Object.keys(sparseMap)].join("|"));
emit("array_copy", [1, 2, 3].toSpliced(1, 1, 8).with(-1, 5).toReversed().join(","));
var numeric = Float64Array.of(NaN, 3, -0, 0, -1).sort();
emit("typed_sort", [numeric.join(","), 1 / numeric[1], numeric.includes(NaN)].join("|"));
var typed = Uint8Array.from([1, 2, 3], x => x + 1).filter(x => x > 2).map(x => x * 2);
emit("typed_iter", [typed[Symbol.toStringTag], [...typed.keys()], [...typed.values()]].join("|"));
emit("string_methods", [" x ".trimLeft(), "b".localeCompare("a"), [..."aba".matchAll(/a/g)].length].join("|"));

// 27. Fase B: escapes Unicode, métodos de objeto, destructuring con iteradores,
// BigInt ++/--, RegExp [Symbol.*], Set ES2025, Array/TypedArray y Promise.all
var \u0062val = 7;
var bEsc = { v\u0061r: 12 };
var bAccK = "prop";
var bObj = {
    *gen() { yield 3; yield 4; },
    async af() { return 5; },
    get [bAccK]() { return 8; },
    set [bAccK](v) { this._p = v; },
};
bObj.prop = 15;
var bClosed = 0;
function bIter() {
    var i = 0;
    return {
        [Symbol.iterator]() {
            return {
                next() { return i < 4 ? { value: ++i, done: false } : { value: undefined, done: true }; },
                return() { bClosed++; return { done: true }; },
            };
        },
    };
}
var [bD1, bD2] = bIter();
var bNullErr = "";
try { var [] = null; } catch (e) { bNullErr = e.name; }
let bBi = 2n;
let bBiOld = bBi++;
let bBiPre = ++bBi;
let bBiDec = --bBi;
var bRe = /(?<g>a)/gimsyd;
var bCustomM = {
    [Symbol.match](x) { return "M:" + x; },
    [Symbol.search]() { return 55; },
    [Symbol.replace](x, y) { return "R:" + x + ":" + y; },
    [Symbol.split](x, l) { return [x, l]; },
};
var bSetA = new Set([1, 2, 3]);
var bSetB = new Set([2, 3, 4]);
var bLike = { size: 2, has(v) { return v === 2 || v === 4; }, *keys() { yield 2; yield 4; } };
var bAf = Array.from(bIter(), function (x) { return x + this.o; }, { o: 10 });
var bSp = { 0: "p", 1: "q", length: 2, [Symbol.isConcatSpreadable]: true };
var bTa = new Uint8Array([1, 2, 3, 4, 5]);
bTa.set(bTa.subarray(0, 3), 1);
var bTaRange = "";
try { bTa.set([1, 2, 3], 4); } catch (e) { bTaRange = e.name; }
emit("phase_b_core", [
    bval, bEsc.var, [...bObj.gen()].join(","), bObj.prop, bObj._p,
    bD1, bD2, bClosed, bNullErr,
    bBiOld.toString(), bBiPre.toString(), bBiDec.toString(), bBi.toString(),
    bRe.global, bRe.ignoreCase, bRe.multiline, bRe.dotAll, bRe.sticky, bRe.hasIndices,
    "z".match(bCustomM), "z".search(bCustomM), "z".replace(bCustomM, "!"), "z".split(bCustomM, 2).join(","),
    [...bSetA.union(bSetB)].join(","),
    [...bSetA.intersection(bSetB)].join(","),
    [...bSetA.difference(bSetB)].join(","),
    [...bSetA.symmetricDifference(bSetB)].join(","),
    bSetA.isSupersetOf(bLike),
    bSetA.isDisjointFrom(new Set([9])),
    bAf.join(","), [0].concat(bSp).join(","),
    bTa.join(","), new Uint8Array([0, 0, 0, 0]).fill(7, 1, 3).join(","), bTaRange,
].join("|"));
Promise.all(new Set([Promise.resolve(1), 2])).then(v => emit("phase_b_pall", v.join(",")));

// 28. AU1: truncado/ampliación de array.length, ReferenceError en globales y Array.from(Set)
var au1Arr = [1, 2, 3];
au1Arr.length = 0;
var au1After0 = [au1Arr.length, 0 in au1Arr].join(",");
au1Arr.length = 2;
var au1After2 = [au1Arr.length, 0 in au1Arr].join(",");
var au1RefErr = "";
try { (function () { return au1NoExiste; })(); } catch (e) { au1RefErr = e.name; }
var au1SetFrom = Array.from(new Set([1, 2, 2]));
emit("au1_core", [au1After0, au1After2, au1RefErr, typeof au1NoExiste, au1SetFrom.length, au1SetFrom.join(",")].join("|"));

// 29. AU3-A: flechas con rest/coma final, of/static contextuales, __proto__ en literal y cadenas .then()
var au3aProto = { x: 42 };
var au3aO1 = { __proto__: au3aProto };
var au3aO2 = { __proto__: 42 };
var au3aO3 = { ["__proto__"]: au3aProto };
var __proto__ = au3aProto;
var au3aO4 = { __proto__ };
var au3aO5 = { __proto__() { return 9; } };
var of = 10;
var static = 20;
var au3aForOfSum = 0;
for (let of of [1, 2, 3]) { au3aForOfSum += of; }
var au3aNest = (function f0(a) { return (function f1(b) { return (function f2(c) { return (function f3(d) { return a + b + c + d; })(4); })(3); })(2); })(1);
emit("au3a_core", [
    ((...a) => a.length)(1, 2),
    ((a, b,) => a + b)(3, 4),
    of, static, au3aForOfSum,
    Object.getPrototypeOf(au3aO1) === au3aProto,
    au3aO1.x,
    Object.getPrototypeOf(au3aO2) === Object.prototype,
    Object.getPrototypeOf(au3aO3) === Object.prototype,
    au3aO3.__proto__ === au3aProto,
    Object.getPrototypeOf(au3aO4) === Object.prototype,
    au3aO4.__proto__ === au3aProto,
    au3aO5.__proto__(),
    au3aNest,
].join("|"));
var au3aPr = Promise.resolve(0);
for (var au3aI = 0; au3aI < 300; au3aI++) { au3aPr = au3aPr.then(x => x + 1); }
au3aPr.then(x => emit("au3a_then", x));

// 30. AU3-B: new.target y subclases de Array, Map, Set y Error
function Au3bF() { return new.target; }
class Au3bA {
    constructor() {
        this.nt = new.target;
        this.nta = (() => new.target)();
    }
}
class Au3bB extends Au3bA {}
var au3bA = new Au3bA();
var au3bB = new Au3bB();
var au3bRc = Reflect.construct(Au3bA, [], Au3bB);
class Au3bArr extends Array {
    constructor(...xs) { super(...xs); this.tag = "a"; }
    sum() { var s = 0; for (var i = 0; i < this.length; i++) s += this[i]; return s; }
}
var au3bMa = new Au3bArr(1, 2, 3);
au3bMa.push(4);
class Au3bMap extends Map { constructor(e) { super(e); } }
var au3bMm = new Au3bMap(new Set([["k", 7]]));
class Au3bSet extends Set { constructor(v) { super(v); } }
var au3bMs = new Au3bSet("aba");
emit("au3b_core", [
    Au3bF() === undefined,
    new Au3bF() === Au3bF,
    au3bA.nt === Au3bA,
    au3bA.nta === Au3bA,
    au3bB.nt === Au3bB,
    au3bRc.nt === Au3bB,
    au3bRc instanceof Au3bB,
    au3bMa instanceof Au3bArr,
    au3bMa instanceof Array,
    au3bMa.length,
    au3bMa.sum(),
    au3bMa.tag,
    au3bMm instanceof Au3bMap,
    au3bMm.get("k"),
    au3bMs instanceof Au3bSet,
    au3bMs.size,
].join("|"));

// 31. AU3-C: Math.random, substr, normalize, for..in, JSON.parse y Unicode
var au3cRand = Math.random();
var au3cProto = { p1: 1, shadowed: 2, p2: 3 };
var au3cObj = { 2: "b", 0: "a", own: 4 };
Object.setPrototypeOf(au3cObj, au3cProto);
Object.defineProperty(au3cObj, "shadowed", { value: 99, enumerable: false });
Object.defineProperty(au3cObj, "hidden", { value: 100, enumerable: false });
var au3cKeys = [];
for (var au3cK in au3cObj) au3cKeys.push(au3cK);
var au3cSKeys = [];
for (var au3cSK in "hi") au3cSKeys.push(au3cSK);
var au3cPx = new Proxy({ a: 1, b: 2 }, {
    ownKeys: function() { return ["b", "a"]; },
    getOwnPropertyDescriptor: function(t, k) {
        return { value: t[k], enumerable: k === "b", configurable: true };
    }
});
var au3cPKeys = [];
for (var au3cPK in au3cPx) au3cPKeys.push(au3cPK);
var au3cJsonErr = "";
try { JSON.parse("{bad"); } catch (e) { au3cJsonErr = e.name; }
var au3cEmoji = "A😀B";
var au3cFo = [];
for (var au3cCh of au3cEmoji) au3cFo.push(au3cCh.codePointAt(0));
var au3cLone = "X\ud800Y";
emit("au3c_compat", [
    typeof au3cRand === "number" && au3cRand >= 0 && au3cRand < 1,
    "abcdef".substr(1, 2),
    "abcdef".substr(-3, 2),
    "abcdef".substr(2, 0),
    "e\u0301".normalize() === "\u00e9",
    "\ufb01".normalize("NFKC") === "fi",
    "\u0385".normalize("NFKD") === " \u0308\u0301",
    au3cKeys.join(","),
    au3cSKeys.join(","),
    au3cPKeys.join(","),
    au3cJsonErr,
    au3cEmoji.length,
    au3cFo.join(","),
    [...au3cEmoji].length,
    Array.from(au3cEmoji).length,
    [...au3cLone].map(function(c) { return c.charCodeAt(0); }).join(","),
].join("|"));
