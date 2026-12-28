//! Barrido reproducible de `FixedNano::install_nbc` sobre `[32, 64, 128, 256, 512] KiB` (`C4`).
use std::fs;
use std::sync::Arc;

use negu_engine::{Engine, FixedCallView, FixedError, FixedHostHandler, FixedNano, Nano, Value};

struct PrintBuf {
    out: Vec<u8>,
}

impl FixedHostHandler for PrintBuf {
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
    }
}

fn run_dynamic(bytes: &[u8]) -> Result<String, String> {
    let mut nano = Nano::new(500_000_000, Default::default()).map_err(|e| format!("{e:?}"))?;
    let cap = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let cap_cb = std::rc::Rc::clone(&cap);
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
    .map_err(|e| format!("{e:?}"))?;
    let val = nano
        .run(Arc::from(bytes.to_vec()))
        .map_err(|e| format!("{e:?}"))?;
    let mut out = cap.borrow().clone();
    if out.is_empty() && !val.is_undefined() {
        out.push_str(&nano.format_value(val));
        out.push('\n');
    }
    Ok(out)
}

fn main() -> Result<(), String> {
    let compiler = Engine::new(500_000_000);
    let workloads = [
        "startup",
        "arithmetic-loop",
        "rules-short",
        "host-calls",
        "fibonacci",
        "service-steady",
        "plugin-sandbox",
        "json-roundtrip",
        "richards",
        "deltablue",
        "closures",
    ];
    let sizes_kib = [32usize, 64, 128, 256, 512];
    let mut rows = Vec::new();

    for name in workloads {
        let src = fs::read_to_string(format!("benchmarks/workloads/{name}.js"))
            .map_err(|e| format!("{name}: {e}"))?;
        let bytes = compiler
            .compile_to_nbc_compact(&src)
            .map_err(|e| format!("{name}: {e:?}"))?;
        let expected = run_dynamic(&bytes)?;
        let nbc_bytes = bytes.len();

        for &kib in &sizes_kib {
            let mut buf = vec![0u8; kib * 1024];
            let mut nano = match FixedNano::new(&mut buf, 500_000_000) {
                Ok(n) => n,
                Err(e) => {
                    rows.push(format!(
                        "{{\"workload\":\"{name}\",\"buffer_kib\":{kib},\"nbc_bytes\":{nbc_bytes},\"status\":\"Err({e:?})\",\"parity\":false}}"
                    ));
                    continue;
                }
            };
            if let Err(e) = nano.register_host_fn("print", 1, 0) {
                rows.push(format!(
                    "{{\"workload\":\"{name}\",\"buffer_kib\":{kib},\"nbc_bytes\":{nbc_bytes},\"status\":\"Err({e:?})\",\"parity\":false}}"
                ));
                continue;
            }
            let prog = match nano.install_nbc(&bytes) {
                Ok(p) => p,
                Err(e) => {
                    rows.push(format!(
                        "{{\"workload\":\"{name}\",\"buffer_kib\":{kib},\"nbc_bytes\":{nbc_bytes},\"status\":\"Err({e:?})\",\"parity\":false}}"
                    ));
                    continue;
                }
            };
            let mut host = PrintBuf { out: Vec::new() };
            let res = nano.invoke_with_host(prog, &mut host);
            let rep = nano.memory_report();
            let _ = nano.uninstall(prog);
            match res {
                Ok(v) => {
                    let got = if !host.out.is_empty() {
                        String::from_utf8_lossy(&host.out).into_owned()
                    } else if !v.is_undefined() {
                        let mut tmp = [0u8; 4096];
                        let n = nano.format_value_into(v, &mut tmp);
                        format!("{}\n", String::from_utf8_lossy(&tmp[..n]))
                    } else {
                        String::new()
                    };
                    let parity = got == expected;
                    rows.push(format!(
                        "{{\"workload\":\"{name}\",\"buffer_kib\":{kib},\"nbc_bytes\":{nbc_bytes},\"status\":\"Ok\",\"parity\":{parity},\"payload_used_bytes\":{},\"peak_payload_bytes\":{},\"payload_slab_bytes\":{},\"live_objects\":{},\"max_objects\":{},\"live_strings\":{},\"max_strings\":{},\"gc_cycles\":{},\"verify_scratch_bytes\":{}}}",
                        rep.payload_used_bytes,
                        rep.peak_payload_bytes,
                        rep.payload_slab_bytes,
                        rep.live_objects,
                        rep.max_objects,
                        rep.live_strings,
                        rep.max_strings,
                        rep.gc_cycles,
                        rep.verify_scratch_bytes,
                    ));
                }
                Err(e) => {
                    rows.push(format!(
                        "{{\"workload\":\"{name}\",\"buffer_kib\":{kib},\"nbc_bytes\":{nbc_bytes},\"status\":\"Err({e:?})\",\"parity\":false,\"peak_payload_bytes\":{},\"gc_cycles\":{}}}",
                        rep.peak_payload_bytes, rep.gc_cycles
                    ));
                }
            }
        }
    }

    println!("[");
    for (i, r) in rows.iter().enumerate() {
        let comma = if i + 1 < rows.len() { "," } else { "" };
        println!("  {r}{comma}");
    }
    println!("]");
    Ok(())
}
