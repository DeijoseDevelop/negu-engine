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

// 15. Promesas (microtasks drenadas antes de salir)
Promise.resolve(123).then(v => emit("promise_micro", v));
