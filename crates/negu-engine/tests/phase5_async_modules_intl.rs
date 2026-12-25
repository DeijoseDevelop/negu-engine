#![cfg(feature = "compiler")]

use std::collections::BTreeMap;

use negu_engine::{Engine, Error, ModuleLoader};

struct MemLoader {
    files: BTreeMap<String, String>,
}

impl ModuleLoader for MemLoader {
    fn resolve(&mut self, specifier: &str, _referrer: Option<&str>) -> Result<String, Error> {
        let clean = specifier.trim_start_matches("./").to_string();
        if self.files.contains_key(&clean) {
            Ok(clean)
        } else {
            Err(Error::SyntaxError(format!(
                "módulo no encontrado: {specifier}"
            )))
        }
    }

    fn load(&mut self, resolved_id: &str) -> Result<String, Error> {
        self.files
            .get(resolved_id)
            .cloned()
            .ok_or_else(|| Error::SyntaxError(format!("módulo no encontrado: {resolved_id}")))
    }
}

#[test]
fn promises_run_microtasks_only_on_poll_jobs() {
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    engine
        .eval_in(
            &mut ctx,
            r#"
            var log = [];
            const p = new Promise(function(resolve) {
                log.push("sync");
                resolve(10);
            });
            p.then(function(x) { log.push("then1:" + x); return x + 5; })
             .then(function(y) { log.push("then2:" + y); });
            log.push("after");
            "#,
        )
        .unwrap();

    // Antes de poll_jobs, ninguna reacción .then se ha ejecutado.
    let before = engine.eval_in(&mut ctx, "JSON.stringify(log);").unwrap();
    assert_eq!(ctx.format_value(before), r#"["sync","after"]"#);
    assert!(ctx.pending_jobs() >= 1);

    let drained = engine.poll_jobs(&mut ctx, 100).unwrap();
    assert!(drained >= 2);
    let after = engine.eval_in(&mut ctx, "JSON.stringify(log);").unwrap();
    assert_eq!(
        ctx.format_value(after),
        r#"["sync","after","then1:10","then2:15"]"#
    );

    engine
        .eval_in(
            &mut ctx,
            r#"
            var comb = "";
            Promise.all([Promise.resolve(1), 2, Promise.resolve(3)])
                .then(function(xs) { comb += "all=" + xs.join(","); });
            Promise.allSettled([Promise.resolve("ok"), Promise.reject("no")])
                .then(function(xs) { comb += "|settled=" + xs[0].status + ":" + xs[1].status; });
            Promise.race([Promise.resolve("fast"), new Promise(function(){})])
                .then(function(v) { comb += "|race=" + v; });
            Promise.any([Promise.reject("e1"), Promise.resolve("win")])
                .then(function(v) { comb += "|any=" + v; });
            "#,
        )
        .unwrap();
    let _ = engine.poll_jobs(&mut ctx, 100).unwrap();
    let comb = engine.eval_in(&mut ctx, "comb;").unwrap();
    let s = ctx.format_value(comb);
    assert!(s.contains("all=1,2,3"), "got {s}");
    assert!(s.contains("settled=fulfilled:rejected"), "got {s}");
    assert!(s.contains("race=fast"), "got {s}");
    assert!(s.contains("any=win"), "got {s}");
}

#[test]
fn generators_yield_star_and_custom_symbol_iterator() {
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            function* inner() {
                yield 2;
                yield 3;
            }
            function* gen() {
                yield 1;
                yield* inner();
                yield 4;
            }
            let vals = [];
            for (const x of gen()) { vals.push(x); }

            const range = {
                from: 10,
                to: 12,
                [Symbol.iterator]() {
                    let cur = this.from;
                    let end = this.to;
                    return {
                        next() {
                            if (cur <= end) { return { value: cur++, done: false }; }
                            return { value: undefined, done: true };
                        }
                    };
                }
            };
            let custom = [];
            for (const y of range) { custom.push(y); }

            JSON.stringify([vals, custom]);
            "#,
        )
        .unwrap();
    assert_eq!(ctx.format_value(out), "[[1,2,3,4],[10,11,12]]");
}

#[test]
fn async_await_resolves_through_microtask_queue() {
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    engine
        .eval_in(
            &mut ctx,
            r#"
            var result = 0;
            async function compute(n) {
                const a = await Promise.resolve(n);
                const b = await 5;
                return a + b;
            }
            compute(37).then(function(v) { result = v; });
            "#,
        )
        .unwrap();
    assert_eq!(
        engine.eval_in(&mut ctx, "result;").unwrap().as_number(),
        Some(0.0)
    );
    let _ = engine.poll_jobs(&mut ctx, 100).unwrap();
    assert_eq!(
        engine.eval_in(&mut ctx, "result;").unwrap().as_number(),
        Some(42.0)
    );
}

#[test]
fn es_modules_support_live_bindings_and_namespace_imports() {
    let mut files = BTreeMap::new();
    files.insert(
        "counter.mjs".into(),
        r#"
        export let count = 1;
        export function inc() { count = count + 1; return count; }
        export default function label() { return "cnt=" + count; }
        "#
        .into(),
    );
    files.insert(
        "main.mjs".into(),
        r#"
        import label, { count, inc } from "./counter.mjs";
        import * as ns from "./counter.mjs";
        const a = count;
        const b = inc();
        const c = count;
        const d = ns.count;
        const e = label();
        JSON.stringify([a, b, c, d, e]);
        "#
        .into(),
    );
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    let mut loader = MemLoader { files };
    let val = engine
        .eval_module(&mut ctx, "main.mjs", &mut loader)
        .unwrap();
    assert_eq!(ctx.format_value(val), r#"[1,2,2,2,"cnt=2"]"#);
}

#[test]
fn es_modules_export_star_forwards_live_bindings_and_skips_default() {
    let mut files = BTreeMap::new();
    files.insert(
        "base.mjs".into(),
        r#"
        export let total = 10;
        export function add(n) { total = total + n; return total; }
        export default "secret";
        "#
        .into(),
    );
    files.insert(
        "barrel.mjs".into(),
        r#"
        export * from "./base.mjs";
        export const tag = "barrel";
        "#
        .into(),
    );
    files.insert(
        "entry.mjs".into(),
        r#"
        import { total, add, tag } from "./barrel.mjs";
        import * as all from "./barrel.mjs";
        const before = total;
        const after = add(5);
        JSON.stringify([before, after, total, all.total, tag, "default" in all]);
        "#
        .into(),
    );
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    let mut loader = MemLoader { files };
    let val = engine
        .eval_module(&mut ctx, "entry.mjs", &mut loader)
        .unwrap();
    assert_eq!(ctx.format_value(val), r#"[10,15,15,15,"barrel",false]"#);
}

#[test]
fn promises_and_async_await_survive_forced_gc_cycles() {
    let engine = Engine::builder().instruction_budget(2_000_000).build();
    let mut ctx = engine.create_context().unwrap();
    engine
        .eval_in(
            &mut ctx,
            r#"
            var finalOut = "";
            function churn(n) {
                let acc = [];
                for (let i = 0; i < n; i++) {
                    acc.push({ idx: i, text: "garbage-item-" + i });
                }
                return acc.length;
            }
            async function work(x) {
                const a = await Promise.resolve({ val: x });
                churn(60);
                const pair = await Promise.all([
                    Promise.resolve(a.val + 1),
                    new Promise(function(resolve) {
                        churn(40);
                        resolve(a.val + 2);
                    }),
                ]);
                return pair[0] + ":" + pair[1];
            }
            work(10).then(function(s) { finalOut = s; });
            "#,
        )
        .unwrap();
    ctx.collect_garbage();
    engine
        .eval_in(
            &mut ctx,
            "var tmp = []; for (let i = 0; i < 120; i++) { tmp.push({ k: i }); } tmp = null;",
        )
        .unwrap();
    ctx.collect_garbage();
    let _ = engine.poll_jobs(&mut ctx, 500).unwrap();
    ctx.collect_garbage();
    let out = engine.eval_in(&mut ctx, "finalOut;").unwrap();
    assert_eq!(ctx.format_value(out), "11:12");
}

#[test]
fn uncaught_throw_in_generator_does_not_corrupt_caller_regs() {
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            function* boom() {
                yield 1;
                throw new Error("gen-boom");
            }
            function caller() {
                let a = 10;
                let b = 20;
                let g = boom();
                let first = g.next().value;
                let caught = "";
                try {
                    g.next();
                } catch (e) {
                    caught = e.message;
                }
                return [a, b, first, caught].join("|");
            }
            caller();
            "#,
        )
        .unwrap();
    assert_eq!(ctx.format_value(out), "10|20|1|gen-boom");
}

#[test]
fn throw_in_promise_executor_does_not_corrupt_caller_regs() {
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    engine
        .eval_in(
            &mut ctx,
            r#"
            var rejectedMsg = "";
            function run() {
                let x = 7;
                let y = 6;
                const p = new Promise(function() {
                    throw new Error("p-boom");
                });
                p.catch(function(err) {
                    rejectedMsg = err.message;
                });
                return x * y;
            }
            var prod = run();
            "#,
        )
        .unwrap();
    assert_eq!(
        engine.eval_in(&mut ctx, "prod;").unwrap().as_number(),
        Some(42.0)
    );
    let _ = engine.poll_jobs(&mut ctx, 100).unwrap();
    let msg = engine.eval_in(&mut ctx, "rejectedMsg;").unwrap();
    assert_eq!(ctx.format_value(msg), "p-boom");
}

#[cfg(feature = "intl")]
#[test]
fn intl_additive_feature_works_without_external_deps() {
    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            const loc = new Intl.Locale("es_es");
            const nfEn = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
            const nfEs = new Intl.NumberFormat("es-ES");
            const col = new Intl.Collator("es", { sensitivity: "base" });
            const pr = new Intl.PluralRules("en");
            const prOrd = new Intl.PluralRules("en", { type: "ordinal" });
            JSON.stringify([
                Intl.getCanonicalLocales(["en_us", "zh_hans_cn"]),
                loc.baseName,
                loc.language,
                loc.region,
                nfEn.format(1234.5),
                nfEs.format(1234.5),
                col.compare("árbol", "ARBOL"),
                pr.select(1),
                pr.select(2),
                prOrd.select(2)
            ]);
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        r#"[["en-US","zh-Hans-CN"],"es-ES","es","ES","$1,234.50","1.234,5",0,"one","other","two"]"#
    );
}
