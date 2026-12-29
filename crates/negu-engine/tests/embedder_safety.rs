#![cfg(feature = "compiler")]

use std::thread;

use negu_engine::{Engine, Error};

fn run_on_1mib_stack<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn reentrant_generator_throws_type_error_instead_of_aborting() {
    run_on_1mib_stack(|| {
        let engine = Engine::new(500_000);
        let mut ctx = engine.create_context().unwrap();
        let out = engine
            .eval_in(
                &mut ctx,
                r#"
                var caught = "";
                function* g() {
                    it.next();
                    yield 1;
                }
                var it = g();
                try {
                    it.next();
                } catch (e) {
                    caught = e.name + ":" + e.message;
                }
                caught;
                "#,
            )
            .unwrap();
        assert_eq!(
            ctx.format_value(out),
            "TypeError:Generator is already running"
        );
    });
}

#[test]
fn recursive_generators_proxies_and_callbacks_never_abort_on_1mib_stack() {
    run_on_1mib_stack(|| {
        let engine = Engine::new(500_000);
        let cases = [
            "function* g() { yield* g(); } g().next();",
            "function* g() { yield g().next().value; } g().next();",
            "function* g() { return g().next().value; } g().next();",
            "const p = new Proxy({}, { get() { return p.a; } }); p.a;",
            "function g() { return [1].map(() => g()); } g();",
            "function f() { return eval('f()'); } f();",
        ];
        for src in cases {
            let err = engine
                .eval(src)
                .expect_err(&format!("se esperaba RangeError para: {src}"));
            assert!(
                matches!(&err, Error::UncaughtException { name, .. } if name == "RangeError"),
                "error inesperado para `{src}`: {err:?}"
            );
        }

        // En generadores asíncronos, el desbordamiento rechaza la promesa con RangeError.
        let mut ctx = engine.create_context().unwrap();
        let _ = engine
            .eval_in(
                &mut ctx,
                r#"
                var rejected = "";
                async function* g() { yield* g(); }
                g().next().catch(function(e) { rejected = e.name; });
                "#,
            )
            .unwrap();
        // En release (`DEFAULT_MAX_NATIVE_DEPTH = 128`), `yield*` en `async function*`
        // espera cada promesa de `next()` (ECMA-262 §15.5.5) y necesita >128 jobs.
        let _ = engine.poll_jobs(&mut ctx, 1024);
        let res = engine.eval_in(&mut ctx, "rejected").unwrap();
        assert_eq!(ctx.format_value(res), "RangeError");
    });
}

#[test]
fn cyclic_structures_deep_syntax_bind_and_catchable_overflow_stay_safe() {
    run_on_1mib_stack(|| {
        let engine = Engine::builder()
            .instruction_budget(2_000_000)
            .heap_limit(16 * 1024 * 1024)
            .stack_limit(128)
            .build();
        let mut ctx = engine.create_context().unwrap();

        // join() sobre arreglo cíclico no aborta (ECMA-262 §23.1.3.15 retorna "").
        let joined = engine
            .eval_in(&mut ctx, "var a = [1]; a.push(a); a.join(',');")
            .unwrap();
        assert_eq!(ctx.format_value(joined), "1,");

        // flat(Infinity) sobre arreglo cíclico respeta límite y lanza RangeError atrapable.
        let flat_err = engine
            .eval_in(
                &mut ctx,
                "var b = [1]; b.push(b); var r = ''; try { b.flat(Infinity); } catch (e) { r = e.name; } r;",
            )
            .unwrap();
        assert_eq!(ctx.format_value(flat_err), "RangeError");

        // Stack overflow atrapable con try/catch.
        let caught = engine
            .eval_in(
                &mut ctx,
                "var s = ''; function rec() { return rec(); } try { rec(); } catch (e) { s = e.name; } s;",
            )
            .unwrap();
        assert_eq!(ctx.format_value(caught), "RangeError");

        // Cadenas largas de bind() no desbordan la pila nativa.
        let bind_out = engine
            .eval_in(
                &mut ctx,
                "function base(x) { return x; } var f = base; for (var i = 0; i < 50000; i++) { f = f.bind(null); } f(42);",
            )
            .unwrap();
        assert_eq!(ctx.format_value(bind_out), "42");

        // Cadena de 10 000 sumas `1+1+...+1` no desborda parser/HIR/codegen/Drop.
        let sum_src = vec!["1"; 10_000].join("+");
        let sum_out = engine.eval_in(&mut ctx, &sum_src).unwrap();
        assert_eq!(ctx.format_value(sum_out), "10000");

        // Expresiones profundamente anidadas rechazan con SyntaxError limpio.
        let parens = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        assert!(matches!(engine.eval(&parens), Err(Error::SyntaxError(_))));
        let bangs = format!("{}true", "!".repeat(500));
        assert!(matches!(engine.eval(&bangs), Err(Error::SyntaxError(_))));
        let ifs = format!("{}1;", "if(true)".repeat(500));
        assert!(matches!(engine.eval(&ifs), Err(Error::SyntaxError(_))));
    });
}

#[test]
fn eight_thousand_globals_and_properties_stay_fast() {
    let mut globals = String::new();
    for i in 0..8_000 {
        globals.push_str(&format!("var g{i}={i};\n"));
    }
    globals.push_str("g7999;");
    let engine = Engine::new(2_000_000);
    let t0 = std::time::Instant::now();
    let out = engine.eval(&globals).unwrap();
    let dt = t0.elapsed();
    assert_eq!(out.as_number(), Some(7999.0));
    assert!(
        dt.as_secs_f64() < 2.0,
        "8000 var globales tardó demasiado: {dt:?}"
    );

    let mut props = String::from("var o={};");
    for i in 0..8_000 {
        props.push_str(&format!("o.p{i}={i};"));
    }
    props.push_str("o.p7999;");
    let t1 = std::time::Instant::now();
    let out2 = engine.eval(&props).unwrap();
    let dt2 = t1.elapsed();
    assert_eq!(out2.as_number(), Some(7999.0));
    assert!(
        dt2.as_secs_f64() < 2.0,
        "8000 propiedades de objeto tardó demasiado: {dt2:?}"
    );
}
