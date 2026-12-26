#![cfg(feature = "compiler")]

//! Pruebas de regresión semántica (`ADR-0044`):
//! closures en `for (let)`, orden de análisis léxico (`hir`), `this` léxico
//! en arrow functions, etiquetas `break`/`continue`, `arguments` y `...rest`,
//! TDZ en bloques, expresiones de función nombradas, `delete`,
//! `Object.create(null)` y `Function.prototype.apply`.

use negu_engine::Engine;

fn eval_str(src: &str) -> String {
    let engine = Engine::builder().instruction_budget(1_000_000).build();
    let mut ctx = engine.create_context().unwrap();
    let v = engine.eval_in(&mut ctx, src).expect("eval ok");
    ctx.format_value(v)
}

fn eval_err_name(src: &str) -> String {
    let engine = Engine::builder().instruction_budget(1_000_000).build();
    let mut ctx = engine.create_context().unwrap();
    match engine.eval_in(&mut ctx, src) {
        Err(negu_engine::Error::UncaughtException { name, .. }) => name,
        other => panic!("esperaba excepción JS, obtuvo: {other:?}"),
    }
}

#[test]
fn for_let_creates_per_iteration_bindings() {
    let src = r#"
        const fns = [];
        for (let i = 0; i < 3; i++) {
            fns.push(() => i);
        }
        const top = fns.map(f => f()).join(",");

        function inFn() {
            const arr = [];
            for (let i = 0; i < 4; i++) {
                if (i === 1) {
                    arr.push(() => i);
                    continue;
                }
                const old = i;
                if (i === 2) {
                    i = 2;
                    arr.push(() => i + old);
                } else {
                    arr.push(() => i);
                }
            }
            return arr.map(f => f()).join(",");
        }

        const initCap = [];
        for (let i = 0, getI = () => i; i < 3; i++) {
            initCap.push(getI() + ":" + (() => i)());
        }

        const destr = [];
        for (let [a, b] = [1, 10]; a <= 3; a++, b += 10) {
            destr.push(() => a + b);
        }

        const fof = [];
        for (let x of [7, 8, 9]) {
            fof.push(() => x);
        }

        const fin = [];
        const obj = { p: 1, q: 2 };
        for (let k in obj) {
            fin.push(() => k);
        }

        [
            top,
            inFn(),
            initCap.join(","),
            destr.map(f => f()).join(","),
            fof.map(f => f()).join(","),
            fin.map(f => f()).join(","),
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "0,1,2|0,1,4,3|0:0,0:1,0:2|11,22,33|7,8,9|p,q"
    );
}

#[test]
fn for_let_body_mutation_and_continue_do_not_clobber_prev_closure() {
    let src = r#"
        const out = [];
        for (let i = 0; i < 3; i++) {
            out.push(() => i);
            if (i === 1) {
                i = 10;
                continue;
            }
            i += 0;
        }
        // i=0 -> closure captures cell_0 (0); next=cell_1 (0) -> update -> 1
        // i=1 -> closure captures cell_1 (1); body mutates cell_1=10; continue -> cell_2=10 -> update -> 11
        out.map(f => f()).join(",");
    "#;
    assert_eq!(eval_str(src), "0,10");
}

#[test]
fn nested_closures_hoisting_and_class_captures_stay_aligned() {
    let src = r#"
        function counter() {
            let n = 0;
            return {
                inc() { n += 1; return n; },
                get() { return n; },
            };
        }
        const c = counter();
        c.inc();
        c.inc();

        function testLocalMut() {
            let x = 1;
            const read = () => x;
            x = 42;
            return read();
        }

        function testParamMut(p) {
            const get = () => p;
            p = p * 3;
            return get();
        }

        function sibs() {
            let v = 10;
            return [() => { v += 5; return v; }, () => v];
        }
        const [a, b] = sibs();
        const sRes = a() + ":" + b();

        function grandparent(g) {
            return function parent(p) {
                return function child() { return g + p; };
            };
        }

        function hoistOrder() {
            const r = early();
            function early() { return hidden; }
            var hidden = 99;
            const later = () => hidden;
            hidden = 77;
            return r + ":" + later();
        }

        class Box {
            constructor(v) {
                this.get = () => v;
                this.set = (nv) => { v = nv; };
            }
            add(d) {
                const fn = () => this.get() + d;
                return fn();
            }
        }
        const box = new Box(5);
        box.set(8);

        [
            c.get(),
            testLocalMut(),
            testParamMut(7),
            sRes,
            grandparent(3)(4)(),
            hoistOrder(),
            box.add(2),
        ].join("|");
    "#;
    assert_eq!(eval_str(src), "2|42|21|15:15|7|undefined:77|10");
}

#[test]
fn arrow_functions_inherit_lexical_this_and_reject_new() {
    let src = r#"
        const obj = {
            x: 10,
            getX() {
                const inner = () => () => this.x;
                return inner()();
            },
            detached() {
                const f = () => this.x;
                return f.call({ x: 999 });
            },
        };

        class K {
            static val = 55;
            static res = 0;
            static {
                const f = () => this.val;
                this.res = f();
            }
        }

        [obj.getX(), obj.detached(), K.res].join("|");
    "#;
    assert_eq!(eval_str(src), "10|10|55");

    assert_eq!(eval_err_name("const A = () => {}; new A();"), "TypeError");
}

#[test]
fn labeled_break_continue_and_labeled_block_work() {
    let src = r#"
        let s1 = "";
        outer: for (let i = 0; i < 3; i++) {
            for (let j = 0; j < 3; j++) {
                if (i === 1 && j === 1) break outer;
                s1 += i + "" + j + ",";
            }
        }

        let s2 = "";
        out2: for (let i = 0; i < 3; i++) {
            for (let j = 0; j < 3; j++) {
                if (j === 1) continue out2;
                s2 += i + "" + j + ",";
            }
        }

        let s3 = 0;
        blk: {
            s3 = 1;
            break blk;
            s3 = 2;
        }

        let s4 = "";
        l1: l2: for (let i = 0; i < 3; i++) {
            if (i === 2) break l1;
            s4 += i;
        }

        [s1, s2, s3, s4].join("|");
    "#;
    assert_eq!(eval_str(src), "00,01,02,10,|00,10,20,|1|01");
}

#[test]
fn arguments_rest_and_fn_apply_work() {
    let src = r#"
        function sumArgs() {
            let total = 0;
            for (let i = 0; i < arguments.length; i++) {
                total += arguments[i];
            }
            return total;
        }

        function arrowArgs() {
            const get = () => arguments[0] + arguments[1] + ":" + arguments.length;
            return get(99, 100);
        }

        function restFn(a, ...rest) {
            return a + ":" + rest.join(",");
        }

        function forward() {
            return sumArgs.apply(null, arguments);
        }

        const like = sumArgs.apply(null, { 0: 3, 1: 4, 2: 5, length: 3 });

        [sumArgs(1, 2, 3), arrowArgs(10, 20), restFn(1, 2, 3, 4), forward(4, 5, 6), like].join("|");
    "#;
    assert_eq!(eval_str(src), "6|30:2|1:2,3,4|15|12");
}

#[test]
fn block_tdz_uninitialized_let_and_named_fn_expr() {
    assert_eq!(
        eval_err_name("let x = 1; { const b = x; let x = 2; }"),
        "ReferenceError"
    );
    assert_eq!(
        eval_err_name("let x = 1; { x = 2; let x = 3; }"),
        "ReferenceError"
    );
    assert_eq!(
        eval_err_name("let x = 1; { const f = () => x; const r = f(); let x = 2; }"),
        "ReferenceError"
    );
    let src = r#"
        let u;
        const fact = function f(n) { return n <= 1 ? 1 : n * f(n - 1); };
        const t = function named() { return typeof named; };
        const inner = function g() { return () => typeof g; };
        [String(u), fact(5), t(), inner()()].join("|");
    "#;
    assert_eq!(eval_str(src), "undefined|120|function|function");
}

#[test]
fn delete_updates_shape_without_slot_collision_and_object_create_null() {
    let src = r#"
        const o = { a: 1, b: 2 };
        const del = delete o.a;
        o.c = 3;
        const hasA = "a" in o;
        const keys = Object.keys(o).join(",");
        const vals = o.b + ":" + o.c;

        const n = Object.create(null);
        n.k = 7;
        const hasToString = "toString" in n;
        const proto = Object.getPrototypeOf(n);

        [del, hasA, keys, vals, hasToString, proto === null, String(proto), n.k].join("|");
    "#;
    assert_eq!(eval_str(src), "true|false|b,c|2:3|false|true|null|7");
}

#[test]
fn number_to_string_radix_and_errors() {
    let src = r#"
        [
            (255).toString(16),
            (10).toString(2),
            (35).toString(36),
            (-255).toString(16),
            (0).toString(16),
            (-0).toString(16),
            (2.5).toString(2),
            (new Number(255)).toString(16),
            (255).toString(),
            (NaN).toString(16),
            (Infinity).toString(16),
        ].join("|");
    "#;
    assert_eq!(eval_str(src), "ff|1010|z|-ff|0|0|10.1|ff|255|NaN|Infinity");
    assert_eq!(eval_err_name("(10).toString(1);"), "RangeError");
    assert_eq!(eval_err_name("(10).toString(37);"), "RangeError");
}

#[test]
fn string_replace_patterns_and_split_captures() {
    let src = r#"
        const r1 = "hello world".replace(/(\w+)\s+(\w+)/, "$2 $1");
        const r2 = "abc".replace("b", "$$-$&-$`-$'");
        const r3 = "a1b2".replaceAll(/(\d)/g, "[$1]");
        const r4 = "a1b2".replace(/(?<n>\d)/g, "<$<n>>");
        const r5 = "a1b2".replace("1", (m, off) => m + "@" + off);
        const s1 = "a1b2c".split(/(\d)/).join(",");
        const s2 = "a1b2c".split(/(\d)/, 3).join(",");
        const s3 = "abc".split(/a(b)?/, 5).map(v => v === undefined ? "U" : v).join(",");
        const s4 = "abc".split(/b/, 0).length;
        [r1, r2, r3, r4, r5, s1, s2, s3, s4].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "world hello|a$-b-a-cc|a[1]b[2]|a<1>b<2>|a1@1b2|a,1,b,2,c|a,1,b|,b,c|0"
    );
    assert_eq!(eval_err_name(r#""abc".replaceAll(/a/, "x");"#), "TypeError");
}

#[test]
fn json_stringify_to_json_replacer_and_space() {
    let src = r#"
        const obj = {
            a: 1,
            b: undefined,
            f: () => 2,
            c: { toJSON(k) { return "J:" + k; } },
            arr: [1, undefined, () => 0, 2],
        };
        const j1 = JSON.stringify(obj);
        const j2 = JSON.stringify({ a: 1, b: 2, c: 3 }, ["c", "a"]);
        const j3 = JSON.stringify({ a: 1, b: 2 }, (k, v) => typeof v === "number" ? v * 10 : v);
        const j4 = JSON.stringify({ a: 1 }, null, 2);
        const j5 = JSON.stringify(() => {});
        const j6 = JSON.stringify({ a: 1 }, null, ">>");
        [j1, j2, j3, j4, String(j5), j6].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "{\"a\":1,\"c\":\"J:c\",\"arr\":[1,null,null,2]}|{\"c\":3,\"a\":1}|{\"a\":10,\"b\":20}|{\n  \"a\": 1\n}|undefined|{\n>>\"a\": 1\n}"
    );
}

#[test]
fn super_static_inheritance_error_subclass_and_stack() {
    let src = r#"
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
        const d = new Dog("Rex", "lab");
        const q = new QuietDog("Bo");

        class CustomError extends Error {
            constructor(msg) {
                super(msg);
                this.name = "CustomError";
            }
        }
        const ce = new CustomError("fallo");

        class DefaultErr extends Error {}
        const de = new DefaultErr("boom");

        function boom() {
            throw new TypeError("oops");
        }
        let caughtStack = "";
        try {
            boom();
        } catch (e) {
            caughtStack = String(e.stack);
        }

        [
            d.speak(),
            Dog.kind(),
            q.speak(),
            ce instanceof CustomError,
            ce instanceof Error,
            ce.name,
            ce.message,
            ce.toString(),
            de.name,
            de.message,
            ce.stack.includes("CustomError"),
            caughtStack.includes("boom"),
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "Rex!:lab|animal:dog|Bo!|true|true|CustomError|fallo|CustomError: fallo|Error|boom|true|true"
    );
}

#[test]
fn optional_chaining_destructuring_assign_and_tagged_templates() {
    let src = r#"
        const obj = {
            a: { b: 42 },
            x: 10,
            m(d) { return this.x + d; },
        };
        const missing = null;
        const delObj = { k: 1 };
        const d1 = delete missing?.k;
        const d2 = delete delObj?.k;

        const tern = true ? .5 : 1;

        let a = 1, b = 2;
        [a, b] = [b, a];
        let p = 0, q = 0, r = [];
        [p, q = 9, ...r] = [5, undefined, 7, 8];
        let oa = 0, ob = 0, orest = {};
        ({ a: oa, b: ob = 99, ...orest } = { a: 3, c: 4 });
        let sd = 0;
        ({ sd = 17 } = {});

        function tag(strings, x, y) {
            return strings[0] + "<" + x + ">" + strings[1] + "<" + y + ">" + strings.raw[0];
        }
        const host = {
            prefix: "H:",
            t(strings, v) { return this.prefix + strings[0] + v + strings.raw[1]; },
        };
        const t1 = tag`hi\n${1}:${2}`;
        const t2 = host.t`a=${5}\nb`;

        [
            obj?.a?.b,
            String(missing?.a?.b),
            obj?.m?.(5),
            String(obj?.nope?.()),
            d1,
            d2,
            "k" in delObj,
            tern,
            a + ":" + b,
            p + ":" + q + ":" + r.join(","),
            oa + ":" + ob + ":" + Object.keys(orest).join(","),
            sd,
            t1,
            t2,
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "42|undefined|15|undefined|true|true|false|0.5|2:1|5:9:7,8|3:99:c|17|hi\n<1>:<2>hi\\n|H:a=5\\nb"
    );
}

#[test]
fn date_nostd_clock_injection_and_object_kind_size() {
    let engine = Engine::builder().instruction_budget(1_000_000).build();
    let mut ctx = engine.create_context().unwrap();
    ctx.set_clock(std::rc::Rc::new(|| 1_700_000_000_123.0));
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            const epoch = new Date(0);
            const parsed = new Date("2024-02-29T12:34:56.789Z");
            const utc = Date.UTC(2020, 0, 15, 8, 30, 0, 500);
            const mutD = new Date(Date.UTC(2021, 5, 1, 0, 0, 0));
            mutD.setUTCFullYear(2022, 6, 2);
            const inv = new Date("not-a-date");
            let isoErr = "";
            try { inv.toISOString(); } catch (e) { isoErr = e.name; }
            const twoDigit = new Date(Date.UTC(99, 0, 1)).getUTCFullYear();
            [
                Date.now(),
                epoch.toISOString(),
                parsed.getUTCFullYear(),
                parsed.getUTCMonth(),
                parsed.getUTCDate(),
                parsed.getUTCHours(),
                parsed.getUTCDay(),
                new Date(utc).toISOString(),
                mutD.toISOString(),
                isNaN(inv.getTime()),
                inv.toString(),
                String(inv.toJSON()),
                isoErr,
                twoDigit,
            ].join("|");
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "1700000000123|1970-01-01T00:00:00.000Z|2024|1|29|12|4|2020-01-15T08:30:00.500Z|2022-07-02T00:00:00.000Z|true|Invalid Date|null|RangeError|1999"
    );
    assert!(core::mem::size_of::<negu_gc::ObjectKind>() <= 16);
}

#[test]
fn top_primitive_value_of_and_number_parsing_match_ecmascript() {
    let src = r#"
        const dDiff = new Date(1000) - new Date(0);
        const dAdd = typeof (new Date(0) + "");
        const custom = { valueOf() { return 10; }, toString() { return "99"; } };
        const strOnly = { toString() { return "7"; } };
        const exotic = {
            [Symbol.toPrimitive](hint) {
                if (hint === "number") return 21;
                if (hint === "string") return "S";
                return 5;
            }
        };
        const primNum = new Number(3);
        primNum.valueOf = () => 40;
        let badErr = "";
        try { ({ valueOf() { return {}; }, toString() { return {}; } }) + 1; } catch (e) { badErr = e.name; }
        let symErr = "";
        try { Number(Symbol("x")); } catch (e) { symErr = e.name; }
        [
            dDiff,
            dAdd,
            custom - 3,
            custom * 2,
            custom / 2,
            custom < 20,
            custom == 10,
            +custom,
            ~custom,
            Number(custom),
            strOnly - 2,
            exotic + 1,
            exotic * 2,
            String(exotic),
            primNum + 2,
            badErr,
            symErr,
            Number("0x1F"),
            Number("0b101"),
            Number("0o77"),
            +" 0x10 ",
            Number(""),
            Number("   "),
            isNaN(Number("0x")),
            isNaN(Number("inf")),
            isNaN(Number("1_0")),
            Number("Infinity"),
            Number("-Infinity"),
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "1000|string|7|20|5|true|true|10|-11|10|5|6|42|S|42|TypeError|TypeError|31|5|63|16|0|0|true|true|true|Infinity|-Infinity"
    );
}

#[test]
fn arguments_iterables_json_getters_reviver_and_class_field_arrows() {
    let src = r#"
        function sumArgs() {
            let s = 0;
            for (const x of arguments) s += x;
            return s + ":" + [...arguments].join(",");
        }
        const vals = [...[10, 20].values()].join(",");
        const keys = [...[10, 20].keys()].join(",");
        const ents = [...[10, 20].entries()].map(p => p[0] + "=" + p[1]).join(",");
        const fm = [1, 2, 3].flatMap(x => [x, x * 10]).join(",");
        const setSpread = [...new Set([4, 5, 4])].join(",");

        const getterObj = { get a() { return 42; }, b: 7 };
        const jsonOut = JSON.stringify(getterObj);
        let getterErr = "";
        try { JSON.stringify({ get boom() { throw new RangeError("boom"); } }); } catch (e) { getterErr = e.name; }
        const proxyJson = JSON.stringify(new Proxy({ x: 1 }, { get(t, k) { return k === "x" ? 9 : t[k]; } }));
        const revived = JSON.parse('{"a":1,"b":2,"drop":3}', (k, v) => k === "drop" ? undefined : (typeof v === "number" ? v * 2 : v));

        class NoCtor {
            x = 42;
            h = () => this.x;
        }
        class WithCtor {
            y = 10;
            g = () => this.y;
            constructor(v) { this.y = v; }
        }
        class Base {
            constructor(v) { this.b = v; }
        }
        class Sub extends Base {
            s = () => this.b * 2;
        }

        [
            sumArgs(1, 2, 3),
            vals,
            keys,
            ents,
            fm,
            setSpread,
            jsonOut,
            getterErr,
            proxyJson,
            revived.a + ":" + revived.b + ":" + ("drop" in revived),
            new NoCtor().h(),
            new WithCtor(9).g(),
            new Sub(7).s(),
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "6:1,2,3|10,20|0,1|0=10,1=20|1,10,2,20,3,30|4,5|{\"a\":42,\"b\":7}|RangeError|{\"x\":9}|2:4:false|42|9|14"
    );
}

#[test]
fn builtin_metadata_error_subtypes_and_strict_receivers() {
    let src = r#"
        const e1 = new EvalError("bad");
        const e2 = new URIError("uri");
        let uriErr = "";
        try { decodeURI("%"); } catch (e) { uriErr = e.name; }
        let numValErr = "";
        try { Number.prototype.valueOf.call("a"); } catch (e) { numValErr = e.name; }
        let numStrErr = "";
        try { Number.prototype.toString.call("a"); } catch (e) { numStrErr = e.name; }
        let boolStrErr = "";
        try { Boolean.prototype.toString.call(1); } catch (e) { boolStrErr = e.name; }
        let fnStrErr = "";
        try { Function.prototype.toString.call({}); } catch (e) { fnStrErr = e.name; }
        function sample() {}
        [
            TypeError.name + ":" + TypeError.length,
            RangeError.name + ":" + RangeError.length,
            EvalError.name + ":" + (e1 instanceof Error) + ":" + (e1 instanceof EvalError),
            URIError.name + ":" + (e2 instanceof Error) + ":" + (e2 instanceof URIError),
            Object.getPrototypeOf(TypeError) === Error,
            Object.getPrototypeOf(URIError) === Error,
            Object.name + ":" + Object.length,
            Array.name + ":" + Array.length,
            Date.name + ":" + Date.length,
            Map.name + ":" + Map.length,
            Promise.name + ":" + Promise.length,
            Function.prototype.toString.call(sample).indexOf("sample") >= 0,
            Function.prototype.toString.call(Object).indexOf("native code") >= 0,
            uriErr,
            numValErr,
            numStrErr,
            boolStrErr,
            fnStrErr,
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "TypeError:1|RangeError:1|EvalError:true:true|URIError:true:true|true|true|Object:1|Array:1|Date:7|Map:0|Promise:1|true|true|URIError|TypeError|TypeError|TypeError|TypeError"
    );
}

#[test]
fn strict_mode_enforces_runtime_and_compile_time_rules() {
    let src = r#"
        function sloppyThis() { return this !== undefined; }
        function strictThis() { "use strict"; return this === undefined; }
        let undefErr = "";
        try { (function() { "use strict"; undeclaredGlobalXYZ = 1; })(); } catch (e) { undefErr = e.name; }
        let roErr = "";
        try { (function() { "use strict"; const o = Object.freeze({ a: 1 }); o.a = 2; })(); } catch (e) { roErr = e.name; }
        let getOnlyErr = "";
        try { (function() { "use strict"; const o = { get x() { return 1; } }; o.x = 2; })(); } catch (e) { getOnlyErr = e.name; }
        let delErr = "";
        try { (function() { "use strict"; const o = {}; Object.defineProperty(o, "k", { value: 1, configurable: false }); delete o.k; })(); } catch (e) { delErr = e.name; }
        let primErr = "";
        try { (function() { "use strict"; (1).x = 2; })(); } catch (e) { primErr = e.name; }
        let arrFrozenErr = "";
        try { (function() { "use strict"; const a = Object.freeze([1]); a[0] = 2; })(); } catch (e) { arrFrozenErr = e.name; }
        [
            sloppyThis(),
            strictThis(),
            undefErr,
            roErr,
            getOnlyErr,
            delErr,
            primErr,
            arrFrozenErr,
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "true|true|ReferenceError|TypeError|TypeError|TypeError|TypeError|TypeError"
    );

    let engine = Engine::new(100_000);
    for bad in [
        "'use strict'; var x = 1; delete x;",
        "'use strict'; function f(a, a) {}",
        "'use strict'; var eval = 1;",
        "'use strict'; var arguments = 1;",
        "'use strict'; eval = 1;",
        "'use strict'; arguments++;",
        "'use strict'; try {} catch (eval) {}",
    ] {
        assert!(
            matches!(engine.eval(bad), Err(negu_engine::Error::SyntaxError(_))),
            "esperaba SyntaxError para: {bad}"
        );
    }

    // Regression: throwing inside Proxy deleteProperty trap in strict mode must unwind cleanly.
    let p_err = eval_str(
        r#"
        "use strict";
        let out = "";
        const p = new Proxy({}, { deleteProperty() { throw new RangeError("trap"); } });
        try { delete p.a; } catch (e) { out = e.name; }
        out;
        "#,
    );
    assert_eq!(p_err, "RangeError");
}

#[test]
fn var_in_blocks_hoists_to_function_and_static_block_and_catch_annex_b() {
    let src = r#"
        function inIf() { if (1) { var y = 1; } return y; }
        function inForSimple() { for (var i = 0; i < 3; i++) {} return i; }
        function inForAnd() { for (var i = 0; i < 3 && true; i++) {} return i; }
        function inForOr() { for (var i = 0; i < 3 || false; i++) {} return i; }
        function inForMeasure() {
            var doDeterministic = false;
            var elapsed = 0;
            for (var i = 0; (doDeterministic ? i < 10 : elapsed < 2); i++) {
                elapsed += 1;
            }
            var data = { runs: 0 };
            data.runs += i;
            return data.runs;
        }
        function inForIn() { for (var k in { a: 1, b: 2 }) {} return k; }
        function inForOf() { for (var x of [10, 20]) {} return x; }
        function inTry() { try { var t = 7; } catch (e) { var c = 8; } finally { var f = 9; } return t + ":" + c + ":" + f; }
        function inSwitch(v) { switch (v) { case 1: var s = 11; break; } return s; }
        function inBlock() { { var b = 42; } return b; }
        function closureInBlock() {
            if (1) {
                var y = 10;
                var g = () => y;
            }
            y = 20;
            return y + ":" + g();
        }
        function catchVarInit() {
            try { throw 1; } catch (e) { var e = 2; var x = e; }
            return typeof e + ":" + e + ":" + x;
        }
        function catchVarNoInit() {
            try { throw 1; } catch (e) { var e; var x = e; }
            return typeof e + ":" + e + ":" + x;
        }
        function forVarVsLetClosures() {
            var fv = [];
            for (var i = 0; i < 3; i++) fv.push(() => i);
            var fl = [];
            for (let j = 0; j < 3; j++) fl.push(() => j);
            return fv.map(f => f()).join(",") + "/" + fl.map(f => f()).join(",");
        }
        class C {
            static {
                if (1) {
                    var sx = 1;
                    var sg = () => sx;
                }
                sx = 5;
                this.v = sx + ":" + sg();
            }
        }
        [
            inIf(),
            inForSimple(),
            inForAnd(),
            inForOr(),
            inForMeasure(),
            inForIn(),
            inForOf(),
            inTry(),
            inSwitch(1),
            inBlock(),
            closureInBlock(),
            catchVarInit(),
            catchVarNoInit(),
            forVarVsLetClosures(),
            C.v,
            typeof sx,
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "1|3|3|3|2|b|20|7:undefined:9|11|42|20:20|undefined:undefined:2|undefined:undefined:1|3,3,3/0,1,2|5:5|undefined"
    );

    // Script-level catch (e) { var e = 2; } (ECMA-262 Annex B.3.5)
    let top_catch = eval_str(
        r#"
        try { throw 1; } catch (e) { var e = 2; var x = e; }
        typeof e + ":" + e + ":" + x;
        "#,
    );
    assert_eq!(top_catch, "undefined:undefined:2");
}

#[test]
fn destructuring_and_rest_params_do_not_clobber_registers() {
    let src = r#"
        function restParam(...r) {
            let a = 1, b = 2, c = 3, d = 4, e = 5, g = 6;
            return JSON.stringify([r, a, b, c, d, e, g]);
        }
        function catchDestr() {
            try { throw { a: 1, b: 2, c: 3 }; } catch ({ a, ...r }) {
                let x = 99, y = 88;
                return JSON.stringify({ a, r, x, y });
            }
        }
        function forOfDestr() {
            var out = [];
            for (let { a, ...r } of [{ a: 1, b: 2 }, { a: 3, c: 4 }]) {
                let x = 99;
                out.push(a + ":" + JSON.stringify(r) + ":" + x);
            }
            return out.join("|");
        }
        function paramDestr({ a, ...r }, z) {
            let x = 99, y = 88;
            return JSON.stringify({ a, r, z, x, y });
        }
        function arrDefaults() {
            let [a = 1, b = a] = [];
            return a + ":" + b;
        }
        [
            restParam(10, 20),
            catchDestr(),
            forOfDestr(),
            paramDestr({ a: 1, b: 2 }, 7),
            arrDefaults(),
        ].join("||");
    "#;
    assert_eq!(
        eval_str(src),
        "[[10,20],1,2,3,4,5,6]||{\"a\":1,\"r\":{\"b\":2,\"c\":3},\"x\":99,\"y\":88}||1:{\"b\":2}:99|3:{\"c\":4}:99||{\"a\":1,\"r\":{\"b\":2},\"z\":7,\"x\":99,\"y\":88}||1:1"
    );
    assert_eq!(eval_err_name("let [a = b, b = 1] = [];"), "ReferenceError");
}

#[test]
fn object_rest_spread_assign_and_computed_keys() {
    let src = r#"
        var obj1 = { a: 1, b: 2, c: 3 };
        var { a, ...r1 } = obj1;

        var a2, r2;
        ({ a: a2, ...r2 } = obj1);

        var k = "a";
        var obj2 = { a: 1, b: 2, 0: 3 };
        var { [k]: x1, 0: y1, ...r3 } = obj2;

        var x2, y2, r4;
        ({ [k]: x2, 0: y2, ...r4 } = obj2);

        var s = Symbol("s");
        var s2 = Symbol("s2");
        var obj3 = { [s]: 1, [s2]: 2, a: 3 };
        var { [s]: sv, ...r5 } = obj3;

        var gc = 0;
        var oGetter = { get a() { gc++; return 1; }, b: 2 };
        var { a: ga, ...r6 } = oGetter;

        var kc = 0;
        var keyObj = { toString() { kc++; return "a"; } };
        var { [keyObj]: kv, ...r7 } = { a: 10, b: 20 };

        var pLog = [];
        var proxy = new Proxy({ a: 1, b: 2 }, {
            ownKeys(t) { pLog.push("keys"); return Reflect.ownKeys(t); },
            get(t, p) { pLog.push("get:" + String(p)); return t[p]; },
        });
        var { a: pa, ...r8 } = proxy;

        var { ...rs1 } = "ab";
        var { "0": ch0, ...rs2 } = "ab";
        var { 0: el0, ...ra } = [10, 20, 30];

        var og = { get a() { return 42; }, b: 2 };
        var sp = { ...og };
        var asg = Object.assign({}, og, "xy");
        var computedRead = ({ a: 42 })[{ toString() { return "a"; } }];

        [
            JSON.stringify({ a, r1 }),
            JSON.stringify({ a2, r2 }),
            JSON.stringify({ x1, y1, r3 }),
            JSON.stringify({ x2, y2, r4 }),
            sv + ":" + (s in r5) + ":" + (s2 in r5) + ":" + r5[s2] + ":" + r5.a,
            gc + ":" + ga + ":" + JSON.stringify(r6),
            kc + ":" + kv + ":" + JSON.stringify(r7),
            pa + ":" + JSON.stringify(r8) + ":" + pLog.join(","),
            JSON.stringify(rs1),
            ch0 + ":" + JSON.stringify(rs2),
            el0 + ":" + JSON.stringify(ra),
            JSON.stringify(sp),
            JSON.stringify(asg),
            computedRead,
        ].join("|");
    "#;
    assert_eq!(
        eval_str(src),
        "{\"a\":1,\"r1\":{\"b\":2,\"c\":3}}|{\"a2\":1,\"r2\":{\"b\":2,\"c\":3}}|{\"x1\":1,\"y1\":3,\"r3\":{\"b\":2}}|{\"x2\":1,\"y2\":3,\"r4\":{\"b\":2}}|1:false:true:2:3|1:1:{\"b\":2}|1:10:{\"b\":20}|1:{\"b\":2}:get:a,keys,get:b|{\"0\":\"a\",\"1\":\"b\"}|a:{\"1\":\"b\"}|10:{\"1\":20,\"2\":30}|{\"a\":42,\"b\":2}|{\"0\":\"x\",\"1\":\"y\",\"a\":42,\"b\":2}|42"
    );

    for bad in [
        "var {} = null;",
        "var { ...r } = null;",
        "var { ...r } = undefined;",
        "var { 0: x } = null;",
        "Object.assign(null, {});",
    ] {
        assert_eq!(
            eval_err_name(bad),
            "TypeError",
            "esperaba TypeError para: {bad}"
        );
    }
}

#[test]
fn profile_object_descriptors() {
    for (src, want) in [
        (
            "Object.keys({a:1,12:1,2:1,'01':1,4294967294:1,4294967295:1}).join(',')",
            "2,12,4294967294,a,01,4294967295",
        ),
        (
            "var s=Symbol();var o=Object.create(null,{[s]:{value:8},x:{get value(){return 3}}});Object.getOwnPropertyDescriptors(o)[s].value+o.x",
            "11",
        ),
        (
            "var o={};try{Object.defineProperties(o,{a:{value:2},b:{get:2}})}catch(e){} 'a' in o",
            "false",
        ),
        (
            "var o={};Object.defineProperty(o,{toString(){return 'x'}},{value:2,writable:true});Object.defineProperty(o,'x',{writable:false});o.x=4;o.x",
            "2",
        ),
        (
            "Object.getOwnPropertyDescriptor('abc',1).value+Object.getOwnPropertyDescriptor([1],'length').value",
            "b1",
        ),
        (
            "Object.getOwnPropertyDescriptor(new Proxy({},{getOwnPropertyDescriptor(){return {value:7,configurable:true}}}),'foo').value",
            "7",
        ),
    ] {
        assert_eq!(eval_str(src), want, "{src}")
    }
}
#[test]
fn profile_errors() {
    assert_eq!(
        eval_str(
            "var e=new TypeError('x',{get cause(){return 42}});e.cause+':'+Object.keys(e).length"
        ),
        "42:0"
    );
    assert_eq!(
        eval_str(
            "Error.prototype.toString.call({get name(){return ''},get message(){return 'ok'}})"
        ),
        "ok"
    );
    assert_eq!(
        eval_str(
            "var e=new AggregateError(new Set([1,2]),'x',{cause:3});[e instanceof Error,e.errors.join('-'),e.cause,e.name].join(',')"
        ),
        "true,1-2,3,AggregateError"
    );
    let e = Engine::new(100000);
    let mut ctx = e.create_context().unwrap();
    e.eval_in(&mut ctx,"var result='';Promise.any([Promise.reject(1),Promise.reject(2)]).catch(e=>result=(e instanceof AggregateError)+':'+e.errors.join(','))").unwrap();
    e.poll_jobs(&mut ctx, 100).unwrap();
    let v = e.eval_in(&mut ctx, "result").unwrap();
    assert_eq!(ctx.format_value(v), "true:1,2");
}
#[test]
fn profile_typed_arrays() {
    for (src, want) in [
        (
            "var T=Object.getPrototypeOf(Int8Array);[T.name,T.prototype===Object.getPrototypeOf(Int8Array.prototype),T.prototype[Symbol.toStringTag],Int8Array.of(1)[Symbol.toStringTag]].join(',')",
            "TypedArray,true,,Int8Array",
        ),
        (
            "Uint8Array.from([1,2,3],x=>x+1).filter(x=>x>2).map(x=>x*2).toReversed().join(',')",
            "8,6",
        ),
        (
            "var a=new Float64Array([NaN,3,-0,0,-1]).sort();[a.join(','),1/a[1],a.findLastIndex(x=>x===0),a.includes(NaN)].join('|')",
            "-1,0,0,3,NaN|-Infinity|2|true",
        ),
        (
            "var a=Int16Array.of(3,1,2);[a.toSorted((a,b)=>b-a),a.with(0,4),a.copyWithin(1,0,2),[...a.keys()],[...a.values()]].join('|')",
            "3,2,1|4,1,2|3,3,1|0,1,2|3,3,1",
        ),
    ] {
        assert_eq!(eval_str(src), want, "{src}")
    }
}
#[test]
fn profile_array_like_and_strings() {
    for (src, want) in [
        (
            "var a={0:'a',2:'c',length:3};var m=Array.prototype.map.call(a,x=>x+x);[m.join('-'),1 in m,Array.prototype.reduceRight.call(a,(x,y)=>x+y)].join('|')",
            "aa--cc|false|ca",
        ),
        (
            "var a=[1,2,3];[a.toReversed(),a.toSorted(),a.with(-1,5),a.toSpliced(1,1,8),a.findLast(x=>x<3),a.copyWithin(1,0,2)].join('|')",
            "3,2,1|1,2,3|1,2,5|1,8,3|2|1,1,2",
        ),
        (
            "var p=String.prototype;[p.trimLeft===p.trimStart,p.trimRight===p.trimEnd,'b'.localeCompare('a'),[...'aba'.matchAll(/a/g)].length].join(',')",
            "true,true,1,2",
        ),
        (
            "var caught=false;try{String.prototype.trim.call(null)}catch(e){caught=e instanceof TypeError}caught",
            "true",
        ),
    ] {
        assert_eq!(eval_str(src), want, "{src}")
    }
}

#[test]
fn sparse_undefined_is_present() {
    assert_eq!(
        eval_str(
            "var a=[];a[3]=undefined;a[4000]=undefined;[1 in a,3 in a,4000 in a,a.indexOf(undefined),a.lastIndexOf(undefined)].join(',')"
        ),
        "false,true,true,3,4000"
    );
}

#[test]
fn enumerable_indices_and_getters() {
    assert_eq!(
        eval_str(
            "var a=[];a[2]='x';a.b='b';[Object.keys(a),Object.values(a),Object.entries({get a(){return 2}})[0],Object.keys('ab')].join('|')"
        ),
        "2,b|x,b|a,2|0,1"
    );
}

#[test]
fn array_indices_and_descriptor_deletion() {
    assert_eq!(
        eval_str(
            "var a=[1,2]; Object.defineProperty(a,'1',{configurable:true,get(){return 3}}); Object.defineProperty(a,'0',{get(){delete a[1];return 0}}); [a.hasOwnProperty('length'),a[1],a.indexOf(3),a.hasOwnProperty(1),[undefined].hasOwnProperty(0)].join(',')"
        ),
        "true,3,-1,false,true"
    );
}

#[test]
fn descriptor_shrinks_array_storage() {
    assert_eq!(
        eval_str(
            "var a=[0,1];Object.defineProperties(a,{length:{value:1}});[a.length,a.hasOwnProperty(1),a.join()].join('|')"
        ),
        "1|false|0"
    );
}
