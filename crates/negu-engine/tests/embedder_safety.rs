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
            "async function* g() { yield* g(); } g().next();",
            "function* g() { return g().next().value; } g().next();",
            "const p = new Proxy({}, { get() { return p.a; } }); p.a;",
            "function g() { return [1].map(() => g()); } g();",
            "function f() { return eval('f()'); } f();",
        ];
        for src in cases {
            let err = engine
                .eval(src)
                .expect_err(&format!("se esperaba StackOverflow para: {src}"));
            assert!(
                matches!(err, Error::StackOverflow),
                "error inesperado para `{src}`: {err:?}"
            );
        }
    });
}
