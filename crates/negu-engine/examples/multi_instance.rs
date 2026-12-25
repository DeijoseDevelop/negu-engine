//! Estudio empírico de densidad multi-instancia (Fase 4, `ADR-0018`):
//! mantiene vivos simultáneamente `N` `VmContext`s ejecutando una misma carga
//! `.nbc`, comparando módulo compartido (`Arc<VerifiedModule>`) frente a módulos
//! separados (`load_nbc` independiente por contexto).

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use negu_engine::{Engine, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Empty,
    Shared,
    Separate,
}

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut instances: usize = 100;
    let mut workload = PathBuf::from("benchmarks/workloads/app-bundle.js");
    let mut mode = Mode::Shared;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--instances" => {
                instances = args
                    .get(i + 1)
                    .ok_or("falta valor para --instances")?
                    .parse()
                    .map_err(|e| format!("--instances inválido: {e}"))?;
                i += 2;
            }
            "--workload" => {
                workload = PathBuf::from(args.get(i + 1).ok_or("falta ruta para --workload")?);
                i += 2;
            }
            "--mode" => {
                mode = match args.get(i + 1).ok_or("falta valor para --mode")?.as_str() {
                    "empty" => Mode::Empty,
                    "shared" => Mode::Shared,
                    "separate" => Mode::Separate,
                    other => return Err(format!("modo inválido: {other}")),
                };
                i += 2;
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }

    let engine = Engine::builder().instruction_budget(50_000_000).build();
    let (nbc_len, shared_module) = if mode == Mode::Empty {
        (0usize, None)
    } else {
        let source = fs::read_to_string(&workload).map_err(|e| format!("{workload:?}: {e}"))?;
        let nbc = engine
            .compile_to_nbc_compact(&source)
            .map_err(|e| format!("{e:?}"))?;
        let shared = engine.load_nbc(&nbc).map_err(|e| format!("{e:?}"))?;
        (nbc.len(), Some((nbc, shared)))
    };

    let start = Instant::now();
    let mut contexts = Vec::with_capacity(instances);
    let mut last_out = String::new();
    let mut total_alloc_bytes = 0usize;
    let mut total_peak_bytes = 0usize;

    for idx in 0..instances {
        let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
        if let Some((ref nbc, ref shared)) = shared_module {
            let captured = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
            let captured_c = std::rc::Rc::clone(&captured);
            Engine::register_native(
                &mut ctx,
                "print",
                1,
                Engine::make_host_callback(move |ctx, _this, args| {
                    let mut out = captured_c.borrow_mut();
                    for (j, &v) in args.iter().enumerate() {
                        if j > 0 {
                            out.push(' ');
                        }
                        out.push_str(&ctx.format_value(v));
                    }
                    Ok(Value::UNDEFINED)
                }),
            )
            .map_err(|e| format!("{e:?}"))?;

            let module = match mode {
                Mode::Shared => std::sync::Arc::clone(shared),
                Mode::Separate => engine.load_nbc(nbc).map_err(|e| format!("{e:?}"))?,
                Mode::Empty => unreachable!(),
            };
            let val = engine
                .run_module(&mut ctx, module)
                .map_err(|e| format!("{e:?}"))?;
            let out = {
                let s = captured.borrow();
                if s.is_empty() {
                    ctx.format_value(val)
                } else {
                    s.clone()
                }
            };
            if idx == 0 {
                last_out = out;
            } else if out != last_out {
                return Err(format!(
                    "divergencia en instancia {idx}: {out} != {last_out}"
                ));
            }
        } else if idx == 0 {
            last_out = String::from("empty");
        }
        let stats = ctx.heap_stats();
        total_alloc_bytes += stats.allocated_bytes;
        total_peak_bytes += stats.peak_bytes;
        contexts.push(ctx);
    }

    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    let mode_name = match mode {
        Mode::Empty => "empty",
        Mode::Shared => "shared",
        Mode::Separate => "separate",
    };
    println!(
        "mode={mode_name} instances={instances} nbc_bytes={nbc_len} total_ms={elapsed_ms:.3} avg_alloc_b={} avg_peak_b={} result={last_out}",
        total_alloc_bytes / instances.max(1),
        total_peak_bytes / instances.max(1),
    );
    drop(contexts);
    Ok(())
}
