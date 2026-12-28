#![cfg(all(feature = "fixed-handles", feature = "compiler"))]

use std::fmt::Write as _;
use std::fs;
use std::sync::Arc;

use negu_engine::{
    Engine, FixedCallView, FixedError, FixedHostHandler, FixedNano, FixedNanoConfig, Nano, Value,
};

struct PrintCapture {
    out: Vec<u8>,
    calls: usize,
}

impl PrintCapture {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            calls: 0,
        }
    }

    fn text(&self) -> &str {
        std::str::from_utf8(&self.out).unwrap_or("")
    }
}

impl FixedHostHandler for PrintCapture {
    fn call(
        &mut self,
        id: u16,
        view: &mut FixedCallView<'_, '_>,
        _this_val: Value,
        args: &[Value],
    ) -> Result<Value, FixedError> {
        if id == 0 {
            self.calls += 1;
            let mut tmp = [0u8; 4096];
            for (i, &arg) in args.iter().enumerate() {
                if i > 0 {
                    self.out.push(b' ');
                }
                let n = view.format_value_into(arg, &mut tmp);
                self.out.extend_from_slice(&tmp[..n]);
            }
            self.out.push(b'\n');
            Ok(Value::UNDEFINED)
        } else {
            Err(FixedError::TypeError)
        }
    }
}

fn run_dynamic_nano(bytes: &[u8]) -> String {
    let mut nano = Nano::new(500_000_000, Default::default()).unwrap();
    let captured = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let cap_cb = std::rc::Rc::clone(&captured);
    nano.register_native(
        "print",
        1,
        Engine::make_host_callback(move |ctx, _, args| {
            let mut line = String::new();
            for (i, &arg) in args.iter().enumerate() {
                if i > 0 {
                    line.push(' ');
                }
                line.push_str(&ctx.format_value(arg));
            }
            line.push('\n');
            cap_cb.borrow_mut().push_str(&line);
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    let val = nano.run(Arc::from(bytes.to_vec())).unwrap();
    let mut out = captured.borrow().clone();
    if out.is_empty() && !val.is_undefined() {
        out.push_str(&nano.format_value(val));
        out.push('\n');
    }
    out
}

fn run_fixed_verified_cfg(
    bytes: &[u8],
    buf_size: usize,
    budget: usize,
    custom_cfg: Option<FixedNanoConfig>,
) -> Result<String, FixedError> {
    let engine = Engine::new(budget);
    let verified = engine.load_nbc(bytes).unwrap();
    let mut buf = vec![0u8; buf_size];
    let mut nano = if let Some(cfg) = custom_cfg {
        FixedNano::with_config(&mut buf, cfg, negu_engine::FixedInterruptFlag::none())?
    } else {
        FixedNano::new(&mut buf, budget)?
    };
    nano.register_host_fn("print", 1, 0)?;
    let prog = nano.install_verified(&verified)?;
    let mut host = PrintCapture::new();
    let val = nano.invoke_with_host(prog, &mut host)?;
    let mut out = host.text().to_string();
    if out.is_empty() && !val.is_undefined() {
        let mut tmp = [0u8; 4096];
        let n = nano.format_value_into(val, &mut tmp);
        out.push_str(std::str::from_utf8(&tmp[..n]).unwrap());
        out.push('\n');
    }
    Ok(out)
}

#[test]
fn fixed_nano_matches_dynamic_on_verified_workloads() {
    let compiler = Engine::new(500_000_000);
    for (name, buf_size) in [
        ("startup", 32 * 1024),
        ("fibonacci", 64 * 1024),
        ("arithmetic-loop", 32 * 1024),
        ("rules-short", 32 * 1024),
        ("host-calls", 32 * 1024),
        ("service-steady", 64 * 1024),
        ("plugin-sandbox", 64 * 1024),
        ("json-roundtrip", 64 * 1024),
        ("richards", 256 * 1024),
        ("deltablue", 256 * 1024),
    ] {
        let path = format!("../../benchmarks/workloads/{name}.js");
        let src = fs::read_to_string(&path).unwrap_or_else(|e| panic!("leer {path}: {e}"));
        let bytes = compiler.compile_to_nbc_compact(&src).unwrap();
        let expected = run_dynamic_nano(&bytes);
        let actual = run_fixed_verified_cfg(&bytes, buf_size, 500_000_000, None)
            .unwrap_or_else(|e| panic!("FixedNano falló en {name} ({buf_size} B): {e:?}"));
        assert_eq!(actual, expected, "divergencia en {name}");
    }
    // `closures.js` retiene 1 000 funciones + 1 000 celdas en un búfer de 512 KiB.
    let closures_src = fs::read_to_string("../../benchmarks/workloads/closures.js").unwrap();
    let closures_nbc = compiler.compile_to_nbc_compact(&closures_src).unwrap();
    let expected = run_dynamic_nano(&closures_nbc);
    let actual = run_fixed_verified_cfg(&closures_nbc, 512 * 1024, 500_000_000, None)
        .unwrap_or_else(|e| panic!("FixedNano falló en closures (512 KiB): {e:?}"));
    assert_eq!(actual, expected, "divergencia en closures");
}

#[test]
fn fixed_nano_reports_oom_and_exceptions_without_allocating_messages() {
    let compiler = Engine::new(100_000);
    // Error de OOM por búfer demasiado pequeño.
    let mut tiny = [0u8; 1024];
    assert_eq!(
        FixedNano::new(&mut tiny, 10_000).err(),
        Some(FixedError::OutOfMemory)
    );

    // Excepción no capturada escrita hacia un destino del host sin crear String.
    let err_nbc = compiler
        .compile_to_nbc_compact("throw new TypeError('boom-fijo');")
        .unwrap();
    let verified = compiler.load_nbc(&err_nbc).unwrap();
    let mut buf = vec![0u8; 32 * 1024];
    let mut nano = FixedNano::new(&mut buf, 10_000).unwrap();
    let prog = nano.install_verified(&verified).unwrap();
    let err = nano.invoke(prog).unwrap_err();
    assert!(matches!(
        err,
        FixedError::UncaughtException {
            kind: negu_runtime::JsErrorKind::TypeError,
            msg_truncated: false,
            ..
        }
    ));
    let mut sink = String::new();
    nano.write_last_error(&mut sink).unwrap();
    assert_eq!(sink, "boom-fijo");
    assert_eq!(nano.last_error_message(), "boom-fijo");

    // OOM al agotar el slab no deja mensaje de error ni corrompe el estado.
    let big_nbc = compiler
        .compile_to_nbc_compact(
            "var s = '0123456789abcdef'; for (var i = 0; i < 16; i++) { s = s + s; } s.length;",
        )
        .unwrap();
    let big_v = compiler.load_nbc(&big_nbc).unwrap();
    let p2 = nano.install_verified(&big_v).unwrap();
    assert_eq!(nano.invoke(p2).err(), Some(FixedError::OutOfMemory));
    // Una ejecución simple posterior debe seguir funcionando.
    let ok_nbc = compiler.compile_to_nbc_compact("20 + 22;").unwrap();
    let ok_v = compiler.load_nbc(&ok_nbc).unwrap();
    let p3 = nano.install_verified(&ok_v).unwrap();
    assert_eq!(nano.invoke(p3).unwrap().as_number(), Some(42.0));
}

#[test]
fn fault_injection_in_init_install_and_invoke() {
    let compiler = Engine::new(100_000);
    let p1_nbc = compiler
        .compile_to_nbc_compact("var prev = 41; prev + 1;")
        .unwrap();
    let p2_nbc = compiler
        .compile_to_nbc_compact(
            "var second = 'alpha_beta_gamma'; var obj = { k1: second, k2: 'delta' }; obj.k1;",
        )
        .unwrap();
    let side_nbc = compiler
        .compile_to_nbc_compact("ticks = 1; log('t1'); var arr = [1, 2, 3, 4]; ticks = 2; log('t2'); var o = { a: arr, b: 'xyz' }; ticks = 3; o.b;")
        .unwrap();
    let p1_v = compiler.load_nbc(&p1_nbc).unwrap();
    let p2_v = compiler.load_nbc(&p2_nbc).unwrap();
    let side_v = compiler.load_nbc(&side_nbc).unwrap();

    // 1. Fallo en inicialización: falla limpia sin pánico.
    for n in 0..40 {
        let mut buf = vec![0u8; 32 * 1024];
        let cfg = FixedNanoConfig::for_buffer_bytes(buf.len(), 10_000);
        let mut arena = negu_vm::fixed::arena::Arena::init(&mut buf, cfg).unwrap();
        arena.fail_after_allocs = Some(n);
        let res = negu_vm::fixed::builtins::bootstrap_nano(&mut arena);
        if n < 20 {
            assert_eq!(res, Err(FixedError::OutOfMemory), "init n={n}");
        }
    }

    // 2. Fallo en instalación del segundo programa: el primero permanece íntegro.
    for n in 0..25 {
        let mut buf = vec![0u8; 32 * 1024];
        let mut nano = FixedNano::new(&mut buf, 10_000).unwrap();
        let p1 = nano.install_verified(&p1_v).unwrap();
        assert_eq!(nano.invoke(p1).unwrap().as_number(), Some(42.0));
        let before = nano.memory_report();

        nano.set_fail_after_allocs(Some(n));
        let res = nano.install_verified(&p2_v);
        nano.set_fail_after_allocs(None);

        if let Err(err) = res {
            assert_eq!(err, FixedError::OutOfMemory);
            assert_eq!(nano.installed_count(), before.installed_programs);
            assert_eq!(nano.memory_report().permanent_roots, before.permanent_roots);
            assert_eq!(nano.invoke(p1).unwrap().as_number(), Some(42.0));
        } else {
            let p2 = res.unwrap();
            let mut tmp = [0u8; 64];
            let v = nano.invoke(p2).unwrap();
            let k = nano.format_value_into(v, &mut tmp);
            assert_eq!(&tmp[..k], b"alpha_beta_gamma");
            assert_eq!(nano.invoke(p1).unwrap().as_number(), Some(42.0));
        }
    }

    // 3. Fallo durante ejecución: efectos previos visibles, sin reejecución automática.
    let init_ticks_nbc = compiler.compile_to_nbc_compact("var ticks = 0;").unwrap();
    let read_ticks_nbc = compiler.compile_to_nbc_compact("ticks;").unwrap();
    let init_v = compiler.load_nbc(&init_ticks_nbc).unwrap();
    let read_v = compiler.load_nbc(&read_ticks_nbc).unwrap();

    for n in 0..20 {
        let mut buf = vec![0u8; 32 * 1024];
        let mut nano = FixedNano::new(&mut buf, 10_000).unwrap();
        nano.register_host_fn("log", 1, 0).unwrap();
        let p_init = nano.install_verified(&init_v).unwrap();
        let p_side = nano.install_verified(&side_v).unwrap();
        let p_read = nano.install_verified(&read_v).unwrap();
        let _ = nano.invoke(p_init).unwrap();

        let mut host = PrintCapture::new();
        nano.set_fail_after_allocs(Some(n));
        let res = nano.invoke_with_host(p_side, &mut host);
        nano.set_fail_after_allocs(None);

        let ticks = nano.invoke(p_read).unwrap().as_number().unwrap() as usize;
        if let Err(err) = res {
            assert_eq!(err, FixedError::OutOfMemory);
            assert!(
                host.calls <= 2,
                "no debe reejecutar automáticamente el script (calls={})",
                host.calls
            );
            assert!(ticks <= 3);
        } else {
            assert_eq!(ticks, 3);
            assert_eq!(host.calls, 2);
        }
    }

    // Verificar reporte de memoria contigua y consistente.
    let mut buf = vec![0u8; 64 * 1024];
    let nano = FixedNano::new(&mut buf, 10_000).unwrap();
    let r = nano.memory_report();
    assert_eq!(
        r.alignment_waste_bytes
            + r.stack_region_bytes
            + r.gc_error_region_bytes
            + r.verify_scratch_bytes
            + r.atom_region_bytes
            + r.heap_tables_bytes
            + r.payload_slab_bytes,
        r.total_bytes
    );
    let _ = write!(&mut String::new(), "{r:?}");
}
