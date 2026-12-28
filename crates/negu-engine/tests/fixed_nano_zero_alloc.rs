#![cfg(all(feature = "fixed-handles", feature = "compiler"))]
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use negu_engine::{
    Engine, FixedCallView, FixedError, FixedHostHandler, FixedInterruptFlag, FixedNano,
    FixedNanoConfig, Nano, Value, VerifyError,
};

struct CountingAlloc;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static REALLOCS: AtomicUsize = AtomicUsize::new(0);
static DEALLOCS: AtomicUsize = AtomicUsize::new(0);
static TEST_LOCK: Mutex<()> = Mutex::new(());

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if COUNTING.load(Ordering::Relaxed) {
            DEALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            REALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, (usize, usize, usize)) {
    ALLOCS.store(0, Ordering::SeqCst);
    REALLOCS.store(0, Ordering::SeqCst);
    DEALLOCS.store(0, Ordering::SeqCst);
    COUNTING.store(true, Ordering::SeqCst);
    let out = f();
    COUNTING.store(false, Ordering::SeqCst);
    let counts = (
        ALLOCS.load(Ordering::SeqCst),
        REALLOCS.load(Ordering::SeqCst),
        DEALLOCS.load(Ordering::SeqCst),
    );
    (out, counts)
}

const GUARD: usize = 64;
const GUARD_BYTE: u8 = 0xA5;

struct GuardedBuf {
    raw: Vec<u8>,
    usable: usize,
}

impl GuardedBuf {
    fn new(usable: usize) -> Self {
        let mut raw = vec![GUARD_BYTE; usable + 2 * GUARD];
        raw[GUARD..GUARD + usable].fill(0);
        Self { raw, usable }
    }

    fn slice_mut(&mut self) -> &mut [u8] {
        &mut self.raw[GUARD..GUARD + self.usable]
    }

    fn check_guards(&self) -> bool {
        self.raw[..GUARD].iter().all(|&b| b == GUARD_BYTE)
            && self.raw[GUARD + self.usable..]
                .iter()
                .all(|&b| b == GUARD_BYTE)
    }
}

struct StackWriter {
    buf: [u8; 256],
    len: usize,
}

impl StackWriter {
    const fn new() -> Self {
        Self {
            buf: [0; 256],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl fmt::Write for StackWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        let avail = self.buf.len().saturating_sub(self.len);
        let n = bytes.len().min(avail);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
        Ok(())
    }
}

struct FixedPrintBuf {
    buf: [u8; 4096],
    len: usize,
    calls: usize,
}

impl FixedPrintBuf {
    const fn new() -> Self {
        Self {
            buf: [0; 4096],
            len: 0,
            calls: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl FixedHostHandler for FixedPrintBuf {
    fn call(
        &mut self,
        id: u16,
        view: &mut FixedCallView<'_, '_>,
        _this_val: Value,
        args: &[Value],
    ) -> Result<Value, FixedError> {
        if id != 0 {
            return Err(FixedError::TypeError);
        }
        self.calls += 1;
        for (i, &arg) in args.iter().enumerate() {
            if i > 0 && self.len < self.buf.len() {
                self.buf[self.len] = b' ';
                self.len += 1;
            }
            if self.len < self.buf.len() {
                let n = view.format_value_into(arg, &mut self.buf[self.len..]);
                self.len += n;
            }
        }
        if self.len < self.buf.len() {
            self.buf[self.len] = b'\n';
            self.len += 1;
        }
        Ok(Value::UNDEFINED)
    }
}

#[test]
fn fixed_nano_full_lifecycle_uses_zero_global_allocs() {
    let _guard = TEST_LOCK.lock().unwrap();
    let compiler = Engine::new(200_000);
    let ok_nbc = compiler
        .compile_to_nbc_compact("function f(x){ return x + 1; } print(f(41)); f(41);")
        .unwrap();
    let exc_nbc = compiler
        .compile_to_nbc_compact("throw new TypeError('boom-fixed');")
        .unwrap();
    let oom_nbc = compiler
        .compile_to_nbc_compact("var a = []; for (var i = 0; i < 4000; i++) a.push({ n: i, s: 'xxxxxxxxxx' }); a.length;")
        .unwrap();
    let rec_nbc = compiler.compile_to_nbc_compact("20 + 22;").unwrap();

    let mut gbuf = GuardedBuf::new(64 * 1024);
    let flag = AtomicBool::new(false);
    let mut host = FixedPrintBuf::new();
    let mut err_w = StackWriter::new();
    let mut fmt_buf = [0u8; 64];

    let ((res_val, err_res, oom_res, rec_val, fmt_len, calls), counts) = measure_allocs(|| {
        let slice = gbuf.slice_mut();
        let cfg = FixedNanoConfig::for_buffer_bytes(slice.len(), 200_000);
        let mut nano =
            FixedNano::with_config(slice, cfg, FixedInterruptFlag::borrowed(&flag)).unwrap();
        nano.register_host_fn("print", 1, 0).unwrap();
        let prog = nano.install_nbc(&ok_nbc).unwrap();
        let v1 = nano.invoke_with_host(prog, &mut host).unwrap();
        let n = nano.format_value_into(v1, &mut fmt_buf);
        let _ = nano.collect_garbage();

        let e_prog = nano.install_nbc(&exc_nbc).unwrap();
        let er = nano.invoke(e_prog).err();
        let _ = nano.write_last_error(&mut err_w);
        nano.uninstall(e_prog).unwrap();

        let oom_r = nano.run_nbc(&oom_nbc, None).err();
        let _ = nano.collect_garbage();
        let rv = nano.run_nbc(&rec_nbc, None).unwrap();
        let calls = host.calls;

        nano.uninstall(prog).unwrap();
        drop(nano);
        (v1, er, oom_r, rv, n, calls)
    });

    assert_eq!(counts, (0, 0, 0), "se detectaron asignaciones globales");
    assert!(gbuf.check_guards(), "zona de guarda 0xA5 alterada");
    assert_eq!(res_val.as_number(), Some(42.0));
    assert_eq!(&fmt_buf[..fmt_len], b"42");
    assert_eq!(calls, 1);
    assert_eq!(host.as_str(), "42\n");
    assert!(matches!(
        err_res,
        Some(FixedError::UncaughtException { .. })
    ));
    assert!(
        err_w.as_str().contains("boom-fixed"),
        "err={}",
        err_w.as_str()
    );
    assert_eq!(oom_res, Some(FixedError::OutOfMemory));
    assert_eq!(rec_val.as_number(), Some(42.0));
}

#[test]
fn fixed_nano_adversarial_inputs_fault_injection_and_isolation_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap();
    let compiler = Engine::new(200_000);
    let ok_nbc = compiler
        .compile_to_nbc_compact("var x = 1; x + 2;")
        .unwrap();
    let mut bad_crc = ok_nbc.clone();
    let last = bad_crc.len() - 1;
    bad_crc[last] ^= 0xFF;
    let modern_samples = [
        compiler.compile_to_nbc_compact("10n + 1n;").unwrap(),
        compiler.compile_to_nbc_compact("/abc/g;").unwrap(),
        compiler
            .compile_to_nbc_compact("async function f(){}")
            .unwrap(),
        compiler
            .compile_to_nbc_compact("function* g(){ yield 1; }")
            .unwrap(),
        compiler
            .compile_module_to_nbc("export const n = 1;")
            .unwrap(),
    ];
    let loop_nbc = compiler
        .compile_to_nbc_compact("var s = 0; for (var i = 0; i < 100000; i++) s += i; s;")
        .unwrap();

    let mut g1 = GuardedBuf::new(64 * 1024);
    let mut g2 = GuardedBuf::new(64 * 1024);
    let flag1 = AtomicBool::new(false);
    let flag2 = AtomicBool::new(false);

    let (results, counts) = measure_allocs(|| {
        let trunc = {
            let mut n = FixedNano::new(g1.slice_mut(), 100_000).unwrap();
            n.install_nbc(&ok_nbc[..12]).err()
        };
        let crc = {
            let mut n = FixedNano::new(g1.slice_mut(), 100_000).unwrap();
            n.install_nbc(&bad_crc).err()
        };
        let mut modern_ok = true;
        {
            let mut n = FixedNano::new(g1.slice_mut(), 100_000).unwrap();
            for m in &modern_samples {
                if n.install_nbc(m).err()
                    != Some(FixedError::Verify(VerifyError::RequiresModernRuntime))
                {
                    modern_ok = false;
                }
            }
        }
        let scratch_err = {
            let mut cfg = FixedNanoConfig::for_buffer_bytes(64 * 1024, 100_000);
            cfg.verify_scratch_bytes = 1;
            let mut n =
                FixedNano::with_config(g1.slice_mut(), cfg, FixedInterruptFlag::none()).unwrap();
            n.install_nbc(&ok_nbc).err()
        };
        // Inyección determinista de fallo en cada reserva durante `install_nbc`.
        let mut rollback_ok = true;
        {
            let mut n = FixedNano::new(g1.slice_mut(), 100_000).unwrap();
            let base_count = n.installed_count();
            for limit in 0..8u32 {
                n.set_fail_after_allocs(Some(limit));
                if let Ok(p) = n.install_nbc(&ok_nbc) {
                    let _ = n.uninstall(p);
                } else if n.installed_count() != base_count {
                    rollback_ok = false;
                }
            }
            n.set_fail_after_allocs(None);
            if n.install_nbc(&ok_nbc).is_err() {
                rollback_ok = false;
            }
        }
        // Dos instancias aisladas con cancelación independiente.
        flag1.store(true, Ordering::Release);
        let mut n1 = FixedNano::with_config(
            g1.slice_mut(),
            FixedNanoConfig::for_buffer_bytes(64 * 1024, 100_000),
            FixedInterruptFlag::borrowed(&flag1),
        )
        .unwrap();
        let mut n2 = FixedNano::with_config(
            g2.slice_mut(),
            FixedNanoConfig::for_buffer_bytes(64 * 1024, 100_000),
            FixedInterruptFlag::borrowed(&flag2),
        )
        .unwrap();
        let p1 = n1.install_nbc(&loop_nbc).unwrap();
        let p2 = n2.install_nbc(&ok_nbc).unwrap();
        let irq_err = n1.invoke(p1).err();
        flag1.store(false, Ordering::Release);
        let cross_err = n1.invoke(p2).err();
        let v2 = n2.invoke(p2).ok().and_then(Value::as_number);
        (
            trunc,
            crc,
            modern_ok,
            scratch_err,
            rollback_ok,
            irq_err,
            cross_err,
            v2,
        )
    });

    assert_eq!(counts, (0, 0, 0), "se detectaron asignaciones globales");
    assert!(
        g1.check_guards() && g2.check_guards(),
        "guarda 0xA5 alterada"
    );
    assert!(matches!(
        results.0,
        Some(FixedError::Verify(VerifyError::Truncated))
    ));
    assert!(matches!(
        results.1,
        Some(FixedError::Verify(VerifyError::BadChecksum))
    ));
    assert!(results.2, "alguna imagen moderna no fue rechazada");
    assert_eq!(results.3, Some(FixedError::ScratchExhausted));
    assert!(results.4, "rollback atómico tras fallo inyectado falló");
    assert_eq!(results.5, Some(FixedError::Interrupted));
    assert_eq!(results.6, Some(FixedError::InvalidProgram));
    assert_eq!(results.7, Some(3.0));
}

#[test]
fn fixed_nano_10000_invocations_steady_state_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap();
    let compiler = Engine::new(200_000);
    let rule = compiler
        .compile_to_nbc_compact(
            "function evalRule(a, b) { return a > 5 ? a + b : b - a; } evalRule(10, 32);",
        )
        .unwrap();
    let mut gbuf = GuardedBuf::new(32 * 1024);

    let ((before, after, ok), counts) = measure_allocs(|| {
        let mut nano = FixedNano::new(gbuf.slice_mut(), 50_000).unwrap();
        let prog = nano.install_nbc(&rule).unwrap();
        let _ = nano.invoke(prog).unwrap();
        let _ = nano.collect_garbage();
        let before = nano.memory_report();
        let mut ok = true;
        for _ in 0..10_000 {
            match nano.invoke(prog) {
                Ok(v) if v.as_number() == Some(42.0) => {}
                _ => ok = false,
            }
        }
        let _ = nano.collect_garbage();
        let after = nano.memory_report();
        nano.uninstall(prog).unwrap();
        (before, after, ok)
    });

    assert_eq!(counts, (0, 0, 0), "se detectaron asignaciones globales");
    assert!(gbuf.check_guards(), "guarda 0xA5 alterada");
    assert!(ok);
    assert_eq!(before.installed_programs, 1);
    assert_eq!(after.installed_programs, 1);
    assert_eq!(after.permanent_roots, before.permanent_roots);
    assert_eq!(after.live_objects, before.live_objects);
    assert_eq!(after.live_strings, before.live_strings);
    assert_eq!(after.payload_used_bytes, before.payload_used_bytes);
}

#[test]
fn fixed_nano_install_nbc_parity_across_buffer_sizes() {
    let _guard = TEST_LOCK.lock().unwrap();
    let compiler = Engine::new(500_000_000);
    let cases = [
        ("startup", 32 * 1024),
        ("rules-short", 32 * 1024),
        ("host-calls", 32 * 1024),
        ("arithmetic-loop", 32 * 1024),
        ("fibonacci", 64 * 1024),
        ("json-roundtrip", 64 * 1024),
        ("plugin-sandbox", 64 * 1024),
        ("service-steady", 128 * 1024),
        ("richards", 256 * 1024),
        ("deltablue", 256 * 1024),
        ("closures", 512 * 1024),
    ];

    for (name, buf_size) in cases {
        let path = format!("../../benchmarks/workloads/{name}.js");
        let src = fs::read_to_string(&path).unwrap();
        let bytes = compiler.compile_to_nbc_compact(&src).unwrap();

        let mut dyn_nano = Nano::new(500_000_000, Default::default()).unwrap();
        let captured = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let cap_cb = std::rc::Rc::clone(&captured);
        dyn_nano
            .register_native(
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
        let dval = dyn_nano.run(Arc::from(bytes.clone())).unwrap();
        let mut expected = captured.borrow().clone();
        if expected.is_empty() && !dval.is_undefined() {
            expected.push_str(&dyn_nano.format_value(dval));
            expected.push('\n');
        }

        let mut gbuf = GuardedBuf::new(buf_size);
        let mut host = FixedPrintBuf::new();
        let mut fmt_buf = [0u8; 4096];
        let ((val, fmt_len), counts) = measure_allocs(|| {
            let mut nano = FixedNano::new(gbuf.slice_mut(), 500_000_000).unwrap();
            nano.register_host_fn("print", 1, 0).unwrap();
            let prog = nano.install_nbc(&bytes).unwrap();
            let v = nano.invoke_with_host(prog, &mut host).unwrap();
            let n = if host.len == 0 && !v.is_undefined() {
                nano.format_value_into(v, &mut fmt_buf)
            } else {
                0
            };
            nano.uninstall(prog).unwrap();
            (v, n)
        });
        assert_eq!(counts, (0, 0, 0), "{name} ({buf_size} B) asignó memoria");
        assert!(gbuf.check_guards(), "{name} ({buf_size} B) alteró guarda");
        let got = if host.len > 0 {
            host.as_str().to_string()
        } else if !val.is_undefined() {
            format!("{}\n", std::str::from_utf8(&fmt_buf[..fmt_len]).unwrap())
        } else {
            String::new()
        };
        assert_eq!(got, expected, "paridad fallida en {name} ({buf_size} B)");
    }
}
