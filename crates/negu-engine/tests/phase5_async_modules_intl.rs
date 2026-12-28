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

struct RelLoader {
    files: BTreeMap<String, String>,
}

impl ModuleLoader for RelLoader {
    fn resolve(&mut self, specifier: &str, referrer: Option<&str>) -> Result<String, Error> {
        if let Some(rel) = specifier.strip_prefix("./") {
            let dir = referrer
                .and_then(|r| r.rsplit_once('/').map(|(d, _)| d))
                .unwrap_or("");
            let target = if dir.is_empty() {
                rel.to_string()
            } else {
                format!("{dir}/{rel}")
            };
            if self.files.contains_key(&target) {
                return Ok(target);
            }
        } else if let Some(rest) = specifier.strip_prefix("../") {
            let mut parts: Vec<&str> = referrer
                .and_then(|r| r.rsplit_once('/').map(|(d, _)| d))
                .unwrap_or("")
                .split('/')
                .filter(|p| !p.is_empty())
                .collect();
            parts.pop();
            parts.push(rest);
            let target = parts.join("/");
            if self.files.contains_key(&target) {
                return Ok(target);
            }
        } else if self.files.contains_key(specifier) {
            return Ok(specifier.to_string());
        }
        Err(Error::SyntaxError(format!(
            "módulo no encontrado: {specifier} desde {referrer:?}"
        )))
    }

    fn load(&mut self, resolved_id: &str) -> Result<String, Error> {
        self.files
            .get(resolved_id)
            .cloned()
            .ok_or_else(|| Error::SyntaxError(format!("falta {resolved_id}")))
    }
}

#[test]
fn d5_empty_es_module_kind_distinction_and_nano_rejection() {
    let engine = Engine::builder().instruction_budget(100_000).build();
    let mut ctx = engine.create_context().unwrap();
    let empty_mod_nbc = engine.compile_module_to_nbc("1 + 2;").unwrap();
    let verified = engine.load_nbc(&empty_mod_nbc).unwrap();
    assert!(!verified.requires_modern_runtime());
    let val = engine
        .run_program(&mut ctx, negu_engine::ProgramKind::Module, verified.clone())
        .unwrap();
    assert_eq!(val.as_number(), Some(3.0));
    let val2 = engine.eval_es_module_nbc(&mut ctx, &empty_mod_nbc).unwrap();
    assert_eq!(val2.as_number(), Some(3.0));

    #[cfg(feature = "nano")]
    {
        let mut nano = negu_engine::Nano::new(100_000, negu_engine::HeapConfig::default()).unwrap();
        assert_eq!(
            nano.run_program(negu_engine::ProgramKind::Module, verified.clone())
                .err(),
            Some(Error::VerifyError(
                negu_engine::VerifyError::RequiresModernRuntime
            ))
        );
        assert_eq!(
            nano.run_program(negu_engine::ProgramKind::Script, verified)
                .ok()
                .and_then(negu_engine::Value::as_number),
            Some(3.0)
        );
    }
}

#[test]
fn d5_homonymous_relative_imports_diamond_single_eval_cycles_errors_and_isolation() {
    let mut files = BTreeMap::new();
    files.insert("a/util.mjs".into(), "export const who = 'A';".into());
    files.insert("b/util.mjs".into(), "export const who = 'B';".into());
    files.insert(
        "a/entry.mjs".into(),
        "import { who } from './util.mjs'; export const tag = 'from:' + who;".into(),
    );
    files.insert(
        "b/entry.mjs".into(),
        "import { who } from './util.mjs'; export const tag = 'from:' + who;".into(),
    );
    files.insert(
        "root_hom.mjs".into(),
        "import { tag as ta } from './a/entry.mjs'; import { tag as tb } from './b/entry.mjs'; JSON.stringify([ta, tb]);".into(),
    );
    // Diamante: `shared.mjs` sólo debe evaluarse una vez.
    files.insert(
        "shared.mjs".into(),
        "globalThis.sharedRuns = (globalThis.sharedRuns || 0) + 1; export let v = 1; export function bump() { v += 1; }".into(),
    );
    files.insert(
        "left.mjs".into(),
        "import { v, bump } from './shared.mjs'; export function l() { bump(); return v; }".into(),
    );
    files.insert(
        "right.mjs".into(),
        "import { v } from './shared.mjs'; export function r() { return v; }".into(),
    );
    files.insert(
        "diamond.mjs".into(),
        "import { l } from './left.mjs'; import { r } from './right.mjs'; JSON.stringify([globalThis.sharedRuns, l(), r()]);".into(),
    );
    // Ciclo `c1 <-> c2` con live bindings mutuos.
    files.insert(
        "c1.mjs".into(),
        "import { b, setB } from './c2.mjs'; export let a = 1; export function setA(n) { a = n; } export function readFromC1() { setB(20); return b; }".into(),
    );
    files.insert(
        "c2.mjs".into(),
        "import { a, setA } from './c1.mjs'; export let b = 2; export function setB(n) { b = n; } export function readFromC2() { setA(10); return a; }".into(),
    );
    files.insert(
        "cycle.mjs".into(),
        "import { readFromC1 } from './c1.mjs'; import { readFromC2 } from './c2.mjs'; JSON.stringify([readFromC1(), readFromC2()]);".into(),
    );
    // Error repetido en caché.
    files.insert(
        "boom.mjs".into(),
        "globalThis.boomRuns = (globalThis.boomRuns || 0) + 1; throw new Error('boom-once');"
            .into(),
    );
    files.insert(
        "use_boom.mjs".into(),
        "import './boom.mjs'; export const ok = true;".into(),
    );

    let engine = Engine::builder().instruction_budget(500_000).build();
    let mut ctx = engine.create_context().unwrap();
    let mut loader = RelLoader {
        files: files.clone(),
    };

    let hom = engine
        .eval_module(&mut ctx, "root_hom.mjs", &mut loader)
        .unwrap();
    assert_eq!(ctx.format_value(hom), r#"["from:A","from:B"]"#);

    let dia = engine
        .eval_module(&mut ctx, "diamond.mjs", &mut loader)
        .unwrap();
    assert_eq!(ctx.format_value(dia), "[1,2,2]");

    let cyc = engine
        .eval_module(&mut ctx, "cycle.mjs", &mut loader)
        .unwrap();
    assert_eq!(ctx.format_value(cyc), "[20,10]");

    let e1 = engine
        .eval_module(&mut ctx, "use_boom.mjs", &mut loader)
        .unwrap_err();
    let e2 = engine
        .eval_module(&mut ctx, "boom.mjs", &mut loader)
        .unwrap_err();
    let e3 = engine
        .eval_module(&mut ctx, "use_boom.mjs", &mut loader)
        .unwrap_err();
    assert_eq!(e1, e2);
    assert_eq!(e2, e3);
    assert_eq!(
        engine
            .eval_in(&mut ctx, "globalThis.boomRuns;")
            .unwrap()
            .as_number(),
        Some(1.0)
    );

    // Aislamiento entre contextos.
    let mut ctx2 = engine.create_context().unwrap();
    assert!(ctx2.module_eval_record("shared.mjs").is_none());
    let dia2 = engine
        .eval_module(&mut ctx2, "diamond.mjs", &mut loader)
        .unwrap();
    assert_eq!(ctx2.format_value(dia2), "[1,2,2]");
}
