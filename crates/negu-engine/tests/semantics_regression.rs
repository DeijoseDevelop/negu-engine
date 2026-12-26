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
