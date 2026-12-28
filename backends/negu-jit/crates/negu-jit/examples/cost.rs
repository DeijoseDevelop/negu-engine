//! P3/P4. Un proceso por muestra. Emitir los datos después de medir evita
//! incluir escritura de CSV, validación o el oráculo T0 en la latencia.
#[path = "support/site.rs"]
mod site;
use negu_engine::{
    Engine, ExecutionTier, Value,
    deopt::{LeafExit, call_with_leaf},
};
use negu_jit::JitConfig;
use site::Site;
use std::{cell::Cell, path::Path, rc::Rc, time::Instant};

const BUDGET: usize = 500_000_000;
const THRESHOLD: u64 = 32;

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let case = args[1].as_str();
    let mode = args[2].as_str();
    let (symbol, calls) = match case {
        "tiny-calls" | "type-switch" => ("addOne", 4096),
        "cold-call" => ("addOne", 1),
        "arithmetic-calls" => ("sumRange", 256),
        "fibonacci" => ("fib", 128),
        "app-bundle" | "arithmetic-loop" => ("", 1),
        _ => panic!("carga desconocida"),
    };
    let top = symbol.is_empty();
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../benchmarks/workloads")
        .join(format!("{case}.js"));
    let src = std::fs::read_to_string(input).unwrap();
    // Para llamadas del host se instala la declaración original sin el
    // conductor JS. Las dos cargas de nivel superior se ejecutan completas.
    let src = if top {
        src.as_str()
    } else {
        &src[..=src.find("\n}").unwrap() + 1]
    };
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(BUDGET)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let module = engine
        .load_nbc(&engine.compile_to_nbc(src).unwrap())
        .unwrap();
    let prog = engine.install_module(&mut ctx, module.clone()).unwrap();
    let printed = Rc::new(Cell::new(Value::UNDEFINED));
    let out = printed.clone();
    ctx.register_native(
        "print",
        1,
        Engine::make_host_callback(move |_, _, args| {
            out.set(args[0]);
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    let callee = if top {
        Value::UNDEFINED
    } else {
        engine.invoke(&mut ctx, prog).unwrap();
        ctx.get_global(symbol).unwrap()
    };
    let text = ctx.alloc_string_utf8("4").unwrap();
    ctx.set_global("inputText", text).unwrap();
    let active = matches!(mode, "auto" | "forced");
    let mut site = Site::new(
        module,
        1,
        JitConfig {
            enabled: active,
            max_compiled_functions: 1,
            ..Default::default()
        },
        if mode == "forced" { 0 } else { THRESHOLD },
    );
    let initial = ctx.heap.stats();
    let mut samples = Vec::with_capacity(calls);
    let mut sum = 0u64;
    let mut budget_used = 0usize;
    let mut peak = 0;
    let mut switches = 0;
    for i in 0..calls {
        let arg = match case {
            "cold-call" => Value::from_int32(41),
            "tiny-calls" => Value::from_int32(i as i32),
            "arithmetic-calls" => Value::from_int32((i * 1000) as i32),
            "type-switch" if i >= calls / 4 && i % 2 == 1 => text,
            "fibonacci" => Value::from_int32(10),
            _ => Value::from_int32(4),
        };
        let start = Instant::now();
        if i > 0 && i % (calls / 4).max(1) == 0 {
            ctx.collect_garbage();
        }
        let result = if top {
            engine.invoke(&mut ctx, prog).unwrap();
            printed.get()
        } else if mode == "t1" {
            engine
                .call_function(&mut ctx, callee, Value::UNDEFINED, &[arg])
                .unwrap()
        } else {
            call_with_leaf(&mut ctx, callee, Value::UNDEFINED, &[arg], BUDGET, |leaf| {
                if active {
                    site.enter(leaf)
                } else {
                    LeafExit::Fallback
                }
            })
            .unwrap()
        };
        let cost = BUDGET - ctx.last_budget_left;
        if active && !top {
            site.observe(cost as u64);
        }
        let elapsed = start.elapsed().as_nanos() as u64;
        sum += elapsed;
        peak = peak.max(elapsed);
        budget_used += cost;
        let expected = match case {
            "tiny-calls" => i + 1,
            "cold-call" => 42,
            "arithmetic-calls" => 2000,
            "type-switch" if arg.is_string() => {
                assert_eq!(ctx.format_value(result), "41");
                switches += 1;
                41
            }
            "type-switch" => 5,
            "fibonacci" => 55,
            "app-bundle" => 426718,
            "arithmetic-loop" => 20000000,
            _ => unreachable!(),
        };
        if !arg.is_string() {
            assert_eq!(result.as_number(), Some(expected as f64));
        }
        let stats = site.jit.stats();
        samples.push((
            elapsed,
            sum,
            stats.native_entries,
            stats.deopt_exits,
            budget_used,
        ));
    }
    let heap = ctx.heap.stats();
    let stats = site.jit.stats();
    if active && !top && case != "fibonacci" && (mode == "forced" || calls > THRESHOLD as usize) {
        site.jit.require_native_entry().unwrap();
    } else {
        assert_eq!(stats.native_entries, 0);
    }
    if case == "type-switch" && active {
        assert_eq!(stats.deopt_exits, 2);
    }
    let reason = if top {
        "top-level".into()
    } else {
        site.rejection()
    };
    println!(
        "first_native,publish_ns,max_ns,attempts,entries,deopts,peak_jit,retired,scratch_bound,heap_peak,gc,strings,reason"
    );
    println!(
        "{},{},{peak},{},{},{},{},{},{},{},{},{switches},{}",
        site.first_native.unwrap_or(0),
        site.publish_ns,
        stats.compile_attempts,
        stats.native_entries,
        stats.deopt_exits,
        site.peak_bytes,
        site.retired_bytes,
        stats.peak_scratch_estimate,
        heap.peak_bytes,
        heap.collections - initial.collections,
        reason.replace(',', " ")
    );
    println!("n,ns,total_ns,entries,deopts,budget_used");
    for (i, (elapsed, total, entries, deopts, used)) in samples.into_iter().enumerate() {
        println!("{},{elapsed},{total},{entries},{deopts},{used}", i + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use negu_engine::VmError;

    #[test]
    fn host_budget_survives_native_return_guard_and_interruption() {
        let e = Engine::builder()
            .execution_tier(ExecutionTier::T1)
            .instruction_budget(BUDGET)
            .build();
        let mut c = e.create_context().unwrap();
        let m = e
            .load_nbc(&e.compile_to_nbc("function f(x){return x+1;} f;").unwrap())
            .unwrap();
        let f = e.run_module(&mut c, m.clone()).unwrap();
        let mut site = Site::new(
            m,
            1,
            JitConfig {
                enabled: true,
                ..Default::default()
            },
            0,
        );
        let text = c.alloc_string_utf8("4").unwrap();
        c.set_global("text", text).unwrap();
        for arg in [Value::from_int32(4), text] {
            let reference = e
                .call_function(&mut c, f, Value::UNDEFINED, &[arg])
                .unwrap();
            let expected = c.format_value(reference);
            let cost = BUDGET - c.last_budget_left;
            let actual =
                call_with_leaf(&mut c, f, Value::UNDEFINED, &[arg], cost, |l| site.enter(l))
                    .unwrap();
            assert_eq!(c.format_value(actual), expected);
            assert_eq!(c.last_budget_left, 0);
        }
        assert_eq!(site.jit.stats().native_entries, 2);
        assert_eq!(site.jit.stats().deopt_exits, 1);
        let result = call_with_leaf(
            &mut c,
            f,
            Value::UNDEFINED,
            &[Value::from_int32(4)],
            1,
            |l| site.enter(l),
        );
        assert!(matches!(result, Err(VmError::BudgetExceeded)));
        c.interrupt_handle().request_interrupt();
        let result = call_with_leaf(&mut c, f, Value::UNDEFINED, &[], 10, |_| {
            panic!("entrada inesperada")
        });
        assert!(matches!(result, Err(VmError::Interrupted)));
    }
}
