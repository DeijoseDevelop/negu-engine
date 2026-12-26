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
