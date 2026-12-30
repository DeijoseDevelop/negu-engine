#![cfg(feature = "compiler")]

use std::cell::RefCell;
use std::rc::Rc;

use negu_engine::{Engine, Error, Value};

fn run_await_series(heap_limit: usize, rounds: usize, iters: usize) -> Vec<String> {
    let engine = Engine::builder()
        .instruction_budget(200_000_000)
        .heap_limit(heap_limit)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let base_host_fns = ctx.host_fns.len();
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let log_c = Rc::clone(&log);
    Engine::register_native(
        &mut ctx,
        "record",
        1,
        Engine::make_host_callback(move |ctx, _this, args| {
            let s = args
                .iter()
                .map(|&v| ctx.format_value(v))
                .collect::<Vec<_>>()
                .join(" ");
            log_c.borrow_mut().push(s);
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    let host_fns_after_reg = ctx.host_fns.len();
    assert_eq!(host_fns_after_reg, base_host_fns + 1);

    let src = format!(
        r#"
        var progress = 0;
        var resolved = false;
        async function runBatch(n) {{
            for (let i = 0; i < n; i++) {{
                await 1;
                progress = i + 1;
            }}
            return progress;
        }}
        function startRound() {{
            progress = 0;
            resolved = false;
            runBatch({iters}).then(function(v) {{
                resolved = true;
                record("done", v);
            }}, function(e) {{
                record("err", String(e));
            }});
        }}
        "#
    );
    let nbc = engine.compile_to_nbc_compact(&src).unwrap();
    let module = engine.load_nbc(&nbc).unwrap();
    engine.run_module(&mut ctx, module).unwrap();

    let mut samples = Vec::new();
    for round in 0..rounds {
        let prev_logs = log.borrow().len();
        engine.eval_in(&mut ctx, "startRound();").unwrap();
        let mut polls = 0usize;
        loop {
            let ran = engine.poll_jobs(&mut ctx, 512).unwrap();
            if ran == 0 {
                break;
            }
            polls += ran;
            if polls % 20_000 < 512 {
                let before = ctx.heap_diagnostics();
                ctx.collect_garbage();
                let after = ctx.heap_diagnostics();
                samples.push(format!(
                    "{{\"round\":{},\"polls\":{},\"before_bytes\":{},\"after_bytes\":{},\"live_objs\":{},\"live_strs\":{},\"host_fns\":{},\"jobs\":{}}}",
                    round + 1,
                    polls,
                    before.allocated_bytes,
                    after.allocated_bytes,
                    after.live_objects,
                    after.live_strings,
                    ctx.host_fns.len(),
                    ctx.jobs.len()
                ));
                assert_eq!(
                    ctx.host_fns.len(),
                    host_fns_after_reg,
                    "host_fns grew during await loop! round={} polls={}",
                    round + 1,
                    polls
                );
            }
        }
        assert_eq!(ctx.jobs.len(), 0, "residual jobs after round {}", round + 1);
        assert_eq!(
            log.borrow().len(),
            prev_logs + 1,
            "round {} did not resolve",
            round + 1
        );
        assert_eq!(
            log.borrow()[prev_logs],
            format!("done {iters}"),
            "round {} wrong count",
            round + 1
        );
        ctx.collect_garbage();
        let d = ctx.heap_diagnostics();
        samples.push(format!(
            "{{\"round\":{},\"end\":true,\"after_bytes\":{},\"live_objs\":{},\"live_strs\":{},\"host_fns\":{},\"jobs\":{}}}",
            round + 1,
            d.allocated_bytes,
            d.live_objects,
            d.live_strings,
            ctx.host_fns.len(),
            ctx.jobs.len()
        ));
    }
    samples
}

#[test]
fn au2_await_100k_three_rounds_64m_and_256m() {
    let s64 = run_await_series(64 * 1024 * 1024, 3, 100_000);
    let s256 = run_await_series(256 * 1024 * 1024, 1, 100_000);
    assert!(!s64.is_empty() && !s256.is_empty());

    // Confirm no monotonic unbounded growth across rounds 1 -> 3 after GC
    let end_bytes: Vec<usize> = s64
        .iter()
        .filter(|l| l.contains("\"end\":true"))
        .map(|l| {
            let k = "\"after_bytes\":";
            let start = l.find(k).unwrap() + k.len();
            let end = start + l[start..].find(',').unwrap();
            l[start..end].parse::<usize>().unwrap()
        })
        .collect();
    assert_eq!(end_bytes.len(), 3);
    assert!(
        end_bytes[2] <= end_bytes[0] + 64 * 1024,
        "heap grew across 3x100k await rounds: {end_bytes:?}"
    );

    let out_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("benchmarks/results");
    if out_dir.exists() {
        let json = format!(
            "{{\n  \"mib_64_3x100k\": [\n    {}\n  ],\n  \"mib_256_1x100k\": [\n    {}\n  ]\n}}\n",
            s64.join(",\n    "),
            s256.join(",\n    ")
        );
        let _ = std::fs::write(out_dir.join("au2-await-series.json"), json);
    }
}

#[test]
fn au2_await_controls_rejected_and_cancelled() {
    let engine = Engine::builder()
        .instruction_budget(5_000_000)
        .heap_limit(64 * 1024 * 1024)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let host_before = ctx.host_fns.len();
    let out = Rc::new(RefCell::new(Vec::<String>::new()));
    let out_c = Rc::clone(&out);
    Engine::register_native(
        &mut ctx,
        "log",
        1,
        Engine::make_host_callback(move |ctx, _, args| {
            out_c.borrow_mut().push(ctx.format_value(args[0]));
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    let host_reg = ctx.host_fns.len();
    assert_eq!(host_reg, host_before + 1);

    engine
        .eval_in(
            &mut ctx,
            r#"
            async function rej() {
                try { await Promise.reject("boom"); } catch (e) { log("caught:" + e); }
            }
            rej();
            var rev = Proxy.revocable({ a: 1 }, {});
            log("p1:" + rev.proxy.a);
            rev.revoke();
            try { log(rev.proxy.a); } catch (e) { log("revoked:" + e.name); }
            "#,
        )
        .unwrap();
    while engine.poll_jobs(&mut ctx, 64).unwrap() > 0 {}
    assert_eq!(
        *out.borrow(),
        vec!["p1:1", "revoked:TypeError", "caught:boom"]
    );
    assert_eq!(ctx.host_fns.len(), host_reg);
}

#[test]
fn au2_job_queue_capacity_4096_and_finalizer_retention() {
    let engine = Engine::builder()
        .instruction_budget(50_000_000)
        .max_jobs(4096)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let ran = Rc::new(RefCell::new(Vec::<i32>::new()));
    let ran_c = Rc::clone(&ran);
    Engine::register_native(
        &mut ctx,
        "push",
        1,
        Engine::make_host_callback(move |_, _, args| {
            ran_c
                .borrow_mut()
                .push(args[0].as_number().map(|n| n as i32).unwrap_or(-1));
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();

    // 4095 and 4096 fit; 4097 returns JobQueueFull
    engine
        .eval_in(
            &mut ctx,
            "for (var i = 0; i < 4095; i++) Promise.resolve(i).then(function(x){ push(x); });",
        )
        .unwrap();
    assert_eq!(ctx.jobs.len(), 4095);
    engine
        .eval_in(
            &mut ctx,
            "Promise.resolve(4095).then(function(x){ push(x); });",
        )
        .unwrap();
    assert_eq!(ctx.jobs.len(), 4096);
    let full_err = engine.eval_in(
        &mut ctx,
        "Promise.resolve(4096).then(function(x){ push(x); });",
    );
    assert!(matches!(full_err, Err(Error::JobQueueFull)));
    assert_eq!(ctx.jobs.len(), 4096);

    // Drain preserves FIFO order and recovers queue for subsequent jobs
    let drained = engine.poll_jobs(&mut ctx, usize::MAX).unwrap();
    assert_eq!(drained, 4096);
    assert_eq!(ran.borrow().len(), 4096);
    assert_eq!(ran.borrow()[0], 0);
    assert_eq!(ran.borrow()[4095], 4095);

    // Finalizers must NOT be lost when job queue is full
    let fin_ran = Rc::new(RefCell::new(Vec::<i32>::new()));
    let fin_c = Rc::clone(&fin_ran);
    Engine::register_native(
        &mut ctx,
        "fin",
        1,
        Engine::make_host_callback(move |_, _, args| {
            fin_c
                .borrow_mut()
                .push(args[0].as_number().map(|n| n as i32).unwrap_or(-1));
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    engine
        .eval_in(
            &mut ctx,
            r#"
            var reg = new FinalizationRegistry(function(held) { fin(held); });
            (function() {
                var a = { id: 1 };
                var b = { id: 2 };
                reg.register(a, 101);
                reg.register(b, 202);
            })();
            for (var j = 0; j < 4096; j++) Promise.resolve(j).then(function(){});
            "#,
        )
        .unwrap();
    assert_eq!(ctx.jobs.len(), 4096);
    ctx.collect_garbage();
    assert_eq!(
        ctx.drain_finalizers_to_jobs(),
        Err(negu_engine::VmError::JobQueueFull)
    );
    // Drain the 4096 promise jobs, then drain again: BOTH finalizers must still run!
    while engine.poll_jobs(&mut ctx, usize::MAX).unwrap() > 0 {}
    let mut got = fin_ran.borrow().clone();
    got.sort();
    assert_eq!(got, vec![101, 202]);
}

#[test]
fn one_million_await_suspensions_bounded_heap() {
    let total_iters: usize = std::env::var("NEGU_AWAIT_STRESS_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let per_window = (total_iters / 4).max(1);
    let budget = per_window.saturating_mul(2_000).max(50_000_000);
    let engine = Engine::builder()
        .instruction_budget(budget)
        .heap_limit(64 * 1024 * 1024)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let done = Rc::new(RefCell::new(Vec::<usize>::new()));
    let done_c = Rc::clone(&done);
    Engine::register_native(
        &mut ctx,
        "report_done",
        1,
        Engine::make_host_callback(move |_, _, args| {
            done_c
                .borrow_mut()
                .push(args[0].as_number().map(|n| n as usize).unwrap_or(0));
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    let src = format!(
        r#"
        async function spin(n) {{
            var s = 0;
            for (let i = 0; i < n; i++) {{
                await 1;
                s = i + 1;
            }}
            return s;
        }}
        function runWindow() {{
            spin({per_window}).then(function(v) {{ report_done(v); }});
        }}
        "#
    );
    let nbc = engine.compile_to_nbc_compact(&src).unwrap();
    let module = engine.load_nbc(&nbc).unwrap();
    engine.run_module(&mut ctx, module).unwrap();

    let mut live_after = Vec::with_capacity(4);
    for w in 0..4 {
        engine.eval_in(&mut ctx, "runWindow();").unwrap();
        while engine.poll_jobs(&mut ctx, 512).unwrap() > 0 {}
        assert_eq!(ctx.jobs.len(), 0, "residual jobs after window {}", w + 1);
        ctx.collect_garbage();
        let d = ctx.heap_diagnostics();
        println!(
            "await_window,{},iters={},allocated={},peak={},live_objs={},live_strs={},collections={}",
            w + 1,
            per_window,
            d.allocated_bytes,
            d.peak_bytes,
            d.live_objects,
            d.live_strings,
            d.total_collections
        );
        live_after.push(d.allocated_bytes);
    }
    assert_eq!(*done.borrow(), vec![per_window; 4]);
    assert!(
        live_after[3] <= live_after[0] + 64 * 1024,
        "heap grew monotonically across 4 await windows: {live_after:?}"
    );
}

#[test]
#[ignore = "AI4: ejecutar en release con --ignored --nocapture"]
fn ai4_await_four_windows() {
    let engine = Engine::builder()
        .instruction_budget(200_000_000)
        .heap_limit(64 * 1024 * 1024)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let start = std::time::Instant::now();
    ctx.heap.set_clock(Some(Rc::new(move || {
        start.elapsed().as_secs_f64() * 1000.0
    })));
    engine
        .eval_in(
            &mut ctx,
            "var count = 0; async function batch() { for (let i=0;i<250000;i++) count += await 1; }",
        )
        .unwrap();
    let bytes = engine.compile_to_nbc_compact("batch();").unwrap();
    let program = engine
        .install_module(&mut ctx, engine.load_nbc(&bytes).unwrap())
        .unwrap();
    let query = engine.compile_to_nbc_compact("count;").unwrap();
    let read_count = engine
        .install_module(&mut ctx, engine.load_nbc(&query).unwrap())
        .unwrap();
    let mut second = 0;
    for window in 1..=4 {
        let before = ctx.heap.total_gc_pause_us();
        engine.invoke(&mut ctx, program).unwrap();
        while engine.poll_jobs(&mut ctx, 512).unwrap() != 0 {}
        assert!(ctx.jobs.is_empty());
        let count = engine.invoke(&mut ctx, read_count).unwrap();
        assert_eq!(ctx.format_value(count), (window * 250_000).to_string());
        ctx.collect_garbage();
        let d = ctx.heap_diagnostics();
        let pause = ctx.heap.total_gc_pause_us() - before;
        println!(
            "window={window} live={} peak_cumulative={} objects={} strings={} pause_us={pause}",
            d.allocated_bytes, d.peak_bytes, d.live_objects, d.live_strings
        );
        if window == 2 {
            second = d.allocated_bytes;
        }
        if window == 4 {
            assert!(d.allocated_bytes * 100 <= second * 102);
        }
    }
}
