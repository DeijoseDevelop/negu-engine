#![cfg(feature = "compiler")]

use std::fs;

use negu_engine::{CompileOptions, Engine, ExecutionTier, Value};

fn run_pair(name: &str, src: &str) {
    let opt_nbc = negu_compiler::compile_to_nbc(src, CompileOptions { emit_debug: true }).unwrap();
    let ref_nbc =
        negu_compiler::compile_to_nbc_reference(src, CompileOptions { emit_debug: true }).unwrap();

    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .instruction_budget(500_000_000)
            .execution_tier(tier)
            .build();

        let run_one = |bytes: &[u8]| -> (Result<String, String>, String) {
            let mut ctx = engine.create_context().unwrap();
            ctx.set_random(std::rc::Rc::new(|| 0.5));
            let captured = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
            let cap_cb = std::rc::Rc::clone(&captured);
            Engine::register_native(
                &mut ctx,
                "print",
                1,
                Engine::make_host_callback(move |c, _, args| {
                    for (i, &a) in args.iter().enumerate() {
                        if i > 0 {
                            cap_cb.borrow_mut().push(' ');
                        }
                        cap_cb.borrow_mut().push_str(&c.format_value(a));
                    }
                    cap_cb.borrow_mut().push('\n');
                    Ok(Value::UNDEFINED)
                }),
            )
            .unwrap();
            let mod_v = engine.load_nbc(bytes).unwrap();
            let res = engine
                .run_module(&mut ctx, mod_v)
                .map(|v| ctx.format_value(v))
                .map_err(|e| format!("{e:?}"));
            let _ = engine.poll_jobs(&mut ctx, 10_000);
            (res, captured.borrow().clone())
        };

        let (r_opt, o_opt) = run_one(&opt_nbc);
        let (r_ref, o_ref) = run_one(&ref_nbc);
        assert_eq!(r_opt, r_ref, "retorno divergente en {name} ({tier:?})");
        assert_eq!(o_opt, o_ref, "salida divergente en {name} ({tier:?})");
    }
}

#[test]
fn e3_constant_folding_matches_reference_on_edge_cases() {
    let cases = [
        (
            "neg_zero",
            "JSON.stringify([Object.is(-0, 0), Object.is(-(0), -0), Object.is(0 * -1, -0), Object.is(-0 + 0, 0), Object.is(-0 - 0, -0), 1 / -0, 1 / 0]);",
        ),
        (
            "nan_inf",
            "JSON.stringify([0 / 0, 1 / 0, -1 / 0, (1 ** (1 / 0)) === (1 ** (1 / 0)), (1 ** NaN) === (1 ** NaN), (NaN ** 0), (NaN === NaN), (NaN !== NaN)]);",
        ),
        (
            "bitwise",
            "JSON.stringify([~-1, ~0, (-1) >>> 0, (-1) >> 1, 1 << 33, 5 & 3, 5 | 2, 5 ^ 3]);",
        ),
        (
            "typeof_fold",
            "JSON.stringify([typeof undefined, typeof null, typeof true, typeof 42, typeof 'hi', void (1 + 2)]);",
        ),
        (
            "strings_cond",
            "JSON.stringify(['a' + 'b' + 'c', 'café' + '😀', true ? 1 + 2 : 9, false ? 9 : 4 * 5, (0 && 1) === 0, ('' || 'ok'), (null ?? 'fallback'), (0 ?? 'no')]);",
        ),
        (
            "if_hoisted",
            "if (false) { var hoisted = 123; } if (true) { var kept = 7; } else { var also = 9; } JSON.stringify([typeof hoisted, hoisted, kept, typeof also]);",
        ),
        (
            "tdz_and_eval",
            "var out = []; try { out.push(eval('2 + 3 * 4')); } catch (e) { out.push(e.name); } try { { let x = x + 1; } } catch (e) { out.push(e.name); } JSON.stringify(out);",
        ),
        (
            "strict_and_exc",
            "'use strict'; var s = ''; try { if (1 + 1 === 2) { throw new RangeError('boom'); } } catch (e) { s = e.name + ':' + e.message; } s;",
        ),
    ];
    for (name, src) in cases {
        run_pair(name, src);
    }

    // Confirmar que efectivamente se redujo el bytecode en expresiones constantes puras.
    let folded = negu_compiler::compile_to_nbc(
        "(1 + 2) * (3 + 4) + (10 - 3); 'he' + 'llo';",
        CompileOptions { emit_debug: false },
    )
    .unwrap();
    let plain = negu_compiler::compile_to_nbc_reference(
        "(1 + 2) * (3 + 4) + (10 - 3); 'he' + 'llo';",
        CompileOptions { emit_debug: false },
    )
    .unwrap();
    assert!(
        folded.len() < plain.len(),
        "se esperaba reducción: folded={} plain={}",
        folded.len(),
        plain.len()
    );
}

#[test]
fn e3_constant_folding_matches_reference_on_all_workloads() {
    for name in [
        "startup",
        "fibonacci",
        "arithmetic-loop",
        "string-build",
        "array-ops",
        "object-shapes",
        "closures",
        "app-bundle",
        "richards",
        "deltablue",
        "rules-short",
        "json-roundtrip",
        "host-calls",
        "promises-burst",
        "plugin-sandbox",
        "service-steady",
    ] {
        // En `debug` se ejecutan sólo las cargas rápidas; las 16 completas se verifican en `--release`.
        if cfg!(debug_assertions)
            && !matches!(
                name,
                "startup" | "rules-short" | "host-calls" | "plugin-sandbox" | "service-steady"
            )
        {
            continue;
        }
        let src = fs::read_to_string(format!("../../benchmarks/workloads/{name}.js")).unwrap();
        run_pair(name, &src);
    }
}
