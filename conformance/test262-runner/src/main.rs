//! Corredor Test262 mínimo de Negu Engine (cero dependencias externas, cero
//! `unsafe`, `ADR-0014`). Emite conteos transparentes `passed / failed /
//! skipped / crashed` desglosados por directorio.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;

use negu_engine::{Engine, Error, ModuleLoader, Value};

struct Test262ModuleLoader {
    vendor_root: PathBuf,
    entry_dir: PathBuf,
}

impl Test262ModuleLoader {
    fn new(vendor_root: PathBuf, test_path: &Path) -> Self {
        let root_canon = fs::canonicalize(&vendor_root).unwrap_or(vendor_root);
        let entry_dir = test_path
            .parent()
            .and_then(|p| fs::canonicalize(p).ok())
            .unwrap_or_else(|| root_canon.clone());
        Self {
            vendor_root: root_canon,
            entry_dir,
        }
    }
}

impl ModuleLoader for Test262ModuleLoader {
    fn resolve(&mut self, specifier: &str, referrer: Option<&str>) -> Result<String, Error> {
        let base = referrer
            .and_then(|r| Path::new(r).parent())
            .unwrap_or(&self.entry_dir);
        let candidate = base.join(specifier);
        let canon = fs::canonicalize(&candidate)
            .map_err(|_| Error::SyntaxError(format!("módulo no encontrado: {specifier}")))?;
        if !canon.starts_with(&self.vendor_root) {
            return Err(Error::SyntaxError(format!(
                "importación fuera de test262: {specifier}"
            )));
        }
        Ok(canon.to_string_lossy().into_owned())
    }

    fn load(&mut self, resolved_id: &str) -> Result<String, Error> {
        fs::read_to_string(resolved_id)
            .map_err(|_| Error::SyntaxError(format!("no se pudo leer módulo: {resolved_id}")))
    }
}

#[derive(Default)]
struct Frontmatter {
    flags: Vec<String>,
    features: Vec<String>,
    includes: Vec<String>,
    neg_phase: Option<String>,
    neg_type: Option<String>,
}

#[derive(Default, Clone, Copy)]
struct Stats {
    passed: usize,
    failed: usize,
    skipped: usize,
    crashed: usize,
}

fn parse_frontmatter(src: &str) -> Frontmatter {
    let mut fm = Frontmatter::default();
    let Some(start) = src.find("/*---") else {
        return fm;
    };
    let Some(end) = src[start..].find("---*/") else {
        return fm;
    };
    let yaml = &src[start + 5..start + end];
    let mut section = "";
    let mut in_neg = false;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            in_neg = false;
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = k.trim();
                let val = v.trim();
                section = key;
                if key == "negative" {
                    in_neg = true;
                } else if val.starts_with('[') && val.ends_with(']') {
                    let list = val[1..val.len() - 1]
                        .split(',')
                        .map(|s| s.trim().trim_matches(['\'', '"']).to_string())
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>();
                    match key {
                        "flags" => fm.flags = list,
                        "features" => fm.features = list,
                        "includes" => fm.includes = list,
                        _ => {}
                    }
                }
            }
            continue;
        }
        if in_neg {
            if let Some((k, v)) = trimmed.split_once(':') {
                let val = v.trim().trim_matches(['\'', '"']).to_string();
                match k.trim() {
                    "phase" => fm.neg_phase = Some(val),
                    "type" => fm.neg_type = Some(val),
                    _ => {}
                }
            }
        } else if let Some(item) = trimmed.strip_prefix('-') {
            let val = item.trim().trim_matches(['\'', '"']).to_string();
            match section {
                "flags" => fm.flags.push(val),
                "features" => fm.features.push(val),
                "includes" => fm.includes.push(val),
                _ => {}
            }
        }
    }
    fm
}

fn collect_js_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_js_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "js") {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.contains("_FIXTURE") {
                out.push(path);
            }
        }
    }
}

fn is_falsy_done_arg(ctx: &negu_engine::VmContext, err: Value) -> bool {
    err.is_undefined()
        || err.is_null()
        || err.as_bool() == Some(false)
        || err.as_number().is_some_and(|n| n == 0.0 || n.is_nan())
        || (err.is_string() && ctx.format_value(err).is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TestOutcome {
    Pass,
    Fail { category: String, detail: String },
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn normalize_detail(s: &str) -> String {
    s.lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(120)
        .collect()
}

fn classify_error(err: &Error) -> (String, String) {
    match err {
        Error::SyntaxError(msg) => ("syntax_error".into(), normalize_detail(msg)),
        Error::UncaughtException { name, message, .. } => {
            (format!("uncaught:{name}"), normalize_detail(message))
        }
        Error::BudgetExceeded => ("budget_exceeded".into(), String::new()),
        Error::StackOverflow => ("stack_overflow".into(), String::new()),
        Error::OutOfMemory => ("oom".into(), String::new()),
        Error::TypeError => ("vm_type_error".into(), String::new()),
        other => (
            "other_error".into(),
            normalize_detail(&format!("{other:?}")),
        ),
    }
}

fn match_negative(fm: &Frontmatter, err: &Error) -> bool {
    match (&fm.neg_phase, &fm.neg_type) {
        (Some(phase), Some(ty)) => match phase.as_str() {
            "parse" | "resolution" => matches!(err, Error::SyntaxError(_)),
            "runtime" => match err {
                Error::UncaughtException { name, .. } => name == ty,
                Error::TypeError => ty == "TypeError",
                Error::StackOverflow => ty == "RangeError",
                _ => false,
            },
            _ => false,
        },
        (Some(_), None) => true,
        _ => false,
    }
}

fn classify_failure(fm: &Frontmatter, err: Option<&Error>) -> TestOutcome {
    match (&fm.neg_phase, err) {
        (None, Some(e)) => {
            let (category, detail) = classify_error(e);
            TestOutcome::Fail { category, detail }
        }
        (Some(_), None) => TestOutcome::Fail {
            category: "expected_negative_succeeded".into(),
            detail: format!(
                "{}:{}",
                fm.neg_phase.as_deref().unwrap_or("?"),
                fm.neg_type.as_deref().unwrap_or("*")
            ),
        },
        (Some(_), Some(e)) => {
            let expected = format!(
                "{}:{}",
                fm.neg_phase.as_deref().unwrap_or("?"),
                fm.neg_type.as_deref().unwrap_or("*")
            );
            let (got_cat, got_msg) = classify_error(e);
            TestOutcome::Fail {
                category: "wrong_negative_error".into(),
                detail: format!("expected {expected}, got {got_cat} ({got_msg})"),
            }
        }
        (None, None) => TestOutcome::Fail {
            category: "other_error".into(),
            detail: String::new(),
        },
    }
}

#[derive(Default)]
struct FailureReport {
    total_failed: usize,
    by_category: BTreeMap<String, usize>,
    by_flags: BTreeMap<String, usize>,
    by_feature: BTreeMap<String, usize>,
    by_dir_category: BTreeMap<String, usize>,
    messages: BTreeMap<String, (usize, Vec<String>)>,
}

impl FailureReport {
    fn record(&mut self, dir: &str, rel: &str, fm: &Frontmatter, category: String, detail: String) {
        self.total_failed += 1;
        *self.by_category.entry(category.clone()).or_insert(0) += 1;
        *self
            .by_dir_category
            .entry(format!("{dir}|{category}"))
            .or_insert(0) += 1;
        let is_strict = fm.flags.iter().any(|f| f == "onlyStrict");
        let is_module = fm.flags.iter().any(|f| f == "module");
        let is_async = fm.flags.iter().any(|f| f == "async");
        let is_raw = fm.flags.iter().any(|f| f == "raw");
        if is_strict {
            *self.by_flags.entry("strict".into()).or_insert(0) += 1;
        } else {
            *self.by_flags.entry("sloppy".into()).or_insert(0) += 1;
        }
        if is_module {
            *self.by_flags.entry("module".into()).or_insert(0) += 1;
        }
        if is_async {
            *self.by_flags.entry("async".into()).or_insert(0) += 1;
        }
        if is_raw {
            *self.by_flags.entry("raw".into()).or_insert(0) += 1;
        }
        for feat in &fm.features {
            *self.by_feature.entry(feat.clone()).or_insert(0) += 1;
        }
        let key = if detail.is_empty() {
            category
        } else {
            format!("{category}: {detail}")
        };
        let entry = self.messages.entry(key).or_insert((0, Vec::new()));
        entry.0 += 1;
        if entry.1.len() < 3 {
            entry.1.push(rel.to_string());
        }
    }

    fn to_json(&self) -> String {
        fn write_map(out: &mut String, name: &str, map: &BTreeMap<String, usize>, comma: bool) {
            out.push_str(&format!("  \"{name}\": {{\n"));
            for (i, (k, v)) in map.iter().enumerate() {
                let c = if i + 1 == map.len() { "" } else { "," };
                out.push_str(&format!("    \"{}\": {v}{c}\n", json_escape(k)));
            }
            out.push_str(if comma { "  },\n" } else { "  }\n" });
        }
        let mut out = format!("{{\n  \"total_failed\": {},\n", self.total_failed);
        write_map(&mut out, "by_category", &self.by_category, true);
        write_map(&mut out, "by_flags", &self.by_flags, true);
        write_map(&mut out, "by_feature", &self.by_feature, true);
        write_map(&mut out, "by_dir_category", &self.by_dir_category, true);
        let mut top: Vec<(&String, &(usize, Vec<String>))> = self.messages.iter().collect();
        top.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(b.0)));
        top.truncate(60);
        out.push_str("  \"top_messages\": [\n");
        for (i, (k, (cnt, samples))) in top.iter().enumerate() {
            let c = if i + 1 == top.len() { "" } else { "," };
            let samp = samples
                .iter()
                .map(|s| format!("\"{}\"", json_escape(s)))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                "    {{\"key\": \"{}\", \"count\": {cnt}, \"samples\": [{samp}]}}{c}\n",
                json_escape(k)
            ));
        }
        out.push_str("  ]\n}\n");
        out
    }
}

fn make_test_rng() -> Rc<dyn Fn() -> f64> {
    let state = std::cell::Cell::new(0x1234_5678_9abc_def0u64);
    Rc::new(move || {
        let mut z = state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        state.set(z);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        ((z >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    })
}

#[allow(clippy::too_many_arguments)]
fn run_single_test(
    engine: &Engine,
    vendor_root: &Path,
    test_path: &Path,
    src: &str,
    harness: &str,
    strict: bool,
    is_async: bool,
    is_module: bool,
    fm: &Frontmatter,
) -> Result<TestOutcome, ()> {
    if is_module {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut ctx = engine.create_context()?;
            ctx.set_clock(Rc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64() * 1000.0)
                    .unwrap_or(0.0)
            }));
            ctx.set_random(make_test_rng());
            let done_state: Rc<RefCell<Option<Option<String>>>> = Rc::new(RefCell::new(None));
            if is_async {
                let done_flag = Rc::clone(&done_state);
                Engine::register_native(
                    &mut ctx,
                    "$DONE",
                    1,
                    Engine::make_host_callback(move |ctx, _this, args| {
                        let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
                        let mut st = done_flag.borrow_mut();
                        if st.is_none() {
                            if is_falsy_done_arg(ctx, arg) {
                                *st = Some(None);
                            } else {
                                *st = Some(Some(ctx.format_value(arg)));
                            }
                        }
                        Ok(Value::UNDEFINED)
                    }),
                )?;
            }
            if !harness.trim().is_empty() {
                let _ = engine.eval_in(&mut ctx, harness)?;
            }
            let entry_id = fs::canonicalize(test_path)
                .unwrap_or_else(|_| test_path.to_path_buf())
                .to_string_lossy()
                .into_owned();
            let mut loader = Test262ModuleLoader::new(vendor_root.to_path_buf(), test_path);
            let eval_res = engine.eval_module(&mut ctx, &entry_id, &mut loader);
            let final_res = if is_async {
                match eval_res {
                    Ok(_) => engine.poll_jobs(&mut ctx, 10_000).map(|_| ()),
                    Err(e) => Err(e),
                }
            } else {
                eval_res.map(|_| ())
            };
            let done = done_state.borrow().clone();
            Ok::<_, Error>((final_res, done))
        }));
        let Ok(Ok((final_res, done))) = outcome else {
            return Err(());
        };
        return match (&fm.neg_phase, final_res) {
            (None, Ok(())) if !is_async || matches!(done, Some(None)) => Ok(TestOutcome::Pass),
            (None, Ok(())) => Ok(match done {
                Some(Some(msg)) => TestOutcome::Fail {
                    category: "async_rejected".into(),
                    detail: normalize_detail(&msg),
                },
                _ => TestOutcome::Fail {
                    category: "async_not_settled".into(),
                    detail: String::new(),
                },
            }),
            (Some(_), Err(err)) if match_negative(fm, &err) => Ok(TestOutcome::Pass),
            (_, Err(err)) => Ok(classify_failure(fm, Some(&err))),
            (Some(_), Ok(())) => Ok(classify_failure(fm, None)),
        };
    }

    let mut full = String::new();
    if strict {
        full.push_str("\"use strict\";\n");
    }
    full.push_str(harness);
    full.push('\n');
    full.push_str(src);

    if is_async {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut ctx = engine.create_context()?;
            ctx.set_clock(Rc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64() * 1000.0)
                    .unwrap_or(0.0)
            }));
            ctx.set_random(make_test_rng());
            let done_state: Rc<RefCell<Option<Option<String>>>> = Rc::new(RefCell::new(None));
            let done_flag = Rc::clone(&done_state);
            Engine::register_native(
                &mut ctx,
                "$DONE",
                1,
                Engine::make_host_callback(move |ctx, _this, args| {
                    let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
                    let mut st = done_flag.borrow_mut();
                    if st.is_none() {
                        if is_falsy_done_arg(ctx, arg) {
                            *st = Some(None);
                        } else {
                            *st = Some(Some(ctx.format_value(arg)));
                        }
                    }
                    Ok(Value::UNDEFINED)
                }),
            )?;
            let eval_res = engine.eval_in(&mut ctx, &full);
            let final_res = match eval_res {
                Ok(_) => engine.poll_jobs(&mut ctx, 10_000).map(|_| ()),
                Err(e) => Err(e),
            };
            let done = done_state.borrow().clone();
            Ok::<_, Error>((final_res, done))
        }));
        let Ok(Ok((final_res, done))) = outcome else {
            return Err(());
        };
        return match (&fm.neg_phase, final_res) {
            (None, Ok(())) if matches!(done, Some(None)) => Ok(TestOutcome::Pass),
            (None, Ok(())) => Ok(match done {
                Some(Some(msg)) => TestOutcome::Fail {
                    category: "async_rejected".into(),
                    detail: normalize_detail(&msg),
                },
                _ => TestOutcome::Fail {
                    category: "async_not_settled".into(),
                    detail: String::new(),
                },
            }),
            (Some(_), Err(err)) if match_negative(fm, &err) => Ok(TestOutcome::Pass),
            (_, Err(err)) => Ok(classify_failure(fm, Some(&err))),
            (Some(_), Ok(())) => Ok(classify_failure(fm, None)),
        };
    }

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut ctx = engine.create_context()?;
        ctx.set_clock(Rc::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64() * 1000.0)
                .unwrap_or(0.0)
        }));
        ctx.set_random(make_test_rng());
        engine.eval_in(&mut ctx, &full)
    }));
    let Ok(res) = outcome else {
        return Err(());
    };

    match (&fm.neg_phase, res) {
        (None, Ok(_)) => Ok(TestOutcome::Pass),
        (Some(_), Err(err)) if match_negative(fm, &err) => Ok(TestOutcome::Pass),
        (_, Err(err)) => Ok(classify_failure(fm, Some(&err))),
        (Some(_), Ok(_)) => Ok(classify_failure(fm, None)),
    }
}

fn cmd_setup() -> Result<(), String> {
    let vendor = PathBuf::from("conformance/vendor/test262");
    if vendor.exists() {
        println!("test262 ya está presente en {vendor:?}");
        return Ok(());
    }
    if let Some(parent) = vendor.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let status = Command::new("git")
        .args([
            "clone",
            "--depth",
            "1",
            "https://github.com/tc39/test262.git",
        ])
        .arg(&vendor)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("falló git clone de tc39/test262".into());
    }
    Ok(())
}

fn load_base_harness(vendor: &Path) -> String {
    let sta = fs::read_to_string(vendor.join("harness/sta.js")).unwrap_or_default();
    let assert_js = fs::read_to_string(vendor.join("harness/assert.js")).unwrap_or_default();
    format!("{sta}\n{assert_js}\n")
}

fn load_toml_array(path: &Path, key: &str) -> Result<Vec<String>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
    let mut out = Vec::new();
    let mut in_array = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !in_array {
            if let Some((k, rest)) = line.split_once('=')
                && k.trim() == key
            {
                let v = rest.trim();
                if let Some(after) = v.strip_prefix('[') {
                    if let Some(inner) = after.strip_suffix(']') {
                        for item in inner.split(',') {
                            let s = item.trim().trim_matches(['"', '\'']);
                            if !s.is_empty() {
                                out.push(s.to_string());
                            }
                        }
                        return Ok(out);
                    }
                    in_array = true;
                }
            }
            continue;
        }
        if line.starts_with(']') {
            break;
        }
        let s = line.trim_end_matches(',').trim().trim_matches(['"', '\'']);
        if !s.is_empty() {
            out.push(s.to_string());
        }
    }
    Ok(out)
}

fn outside_nano(feature: &str) -> bool {
    [
        "Symbol",
        "BigInt",
        "Promise",
        "Proxy",
        "Reflect",
        "WeakMap",
        "WeakSet",
        "WeakRef",
        "FinalizationRegistry",
        "Map",
        "Set",
        "RegExp",
        "regexp",
        "TypedArray",
        "TypedArrays",
        "ArrayBuffer",
        "SharedArrayBuffer",
        "DataView",
        "Atomics",
        "async",
        "generator",
        "dynamic-import",
        "import.meta",
        "Intl",
        "AggregateError",
        "class",
        "modules",
    ]
    .iter()
    .any(|prefix| feature.starts_with(prefix))
}

fn run_nano(
    engine: &Engine,
    src: &str,
    harness: &str,
    strict: bool,
    fm: &Frontmatter,
) -> Option<Result<TestOutcome, ()>> {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<Option<Value>, Error> {
        let directive = if strict { "\"use strict\";\n" } else { "" };
        let bytes = engine.compile_to_nbc_compact(&format!("{directive}{harness}\n{src}"))?;
        let module = engine.load_nbc(&bytes)?;
        if module.requires_modern_runtime() {
            return Ok(None);
        }
        let mut nano = negu_engine::Nano::new(
            200_000,
            negu_engine::HeapConfig {
                heap_limit_bytes: 8 * 1024 * 1024,
                ..Default::default()
            },
        )?;
        nano.run_module(module).map(Some)
    }));
    match result {
        Ok(Ok(None)) => None,
        Ok(Ok(Some(_))) if fm.neg_phase.is_none() => Some(Ok(TestOutcome::Pass)),
        Ok(Ok(Some(_))) => Some(Ok(classify_failure(fm, None))),
        Ok(Err(e)) if match_negative(fm, &e) => Some(Ok(TestOutcome::Pass)),
        Ok(Err(e)) => Some(Ok(classify_failure(fm, Some(&e)))),
        Err(_) => Some(Err(())),
    }
}

struct RunOptions<'a> {
    nano: bool,
    dirs_key: &'a str,
    filter: Option<&'a str>,
    json_out: Option<&'a str>,
    write_passlist: Option<&'a str>,
    failures_json: Option<&'a str>,
    compare_passlist: Option<&'a str>,
    write_status_tsv: Option<&'a str>,
}

fn cmd_run(opts: RunOptions<'_>) -> Result<(), String> {
    let RunOptions {
        nano,
        dirs_key,
        filter,
        json_out,
        write_passlist,
        failures_json,
        compare_passlist,
        write_status_tsv,
    } = opts;
    let vendor = PathBuf::from("conformance/vendor/test262");
    if !vendor.join("test").exists() {
        return Err(
            "falta conformance/vendor/test262; ejecuta primero `negu-test262 setup`".into(),
        );
    }
    let sta = fs::read_to_string(vendor.join("harness/sta.js")).unwrap_or_default();
    let assert_js = fs::read_to_string(vendor.join("harness/assert.js")).unwrap_or_default();
    let base_harness = format!("{sta}\n{assert_js}\n");

    let cfg_path = Path::new("conformance/test262.toml");
    let dirs = load_toml_array(cfg_path, dirs_key)?;
    let unsupported = load_toml_array(cfg_path, "unsupported_features")?;

    let engine = Engine::builder()
        .instruction_budget(200_000)
        .heap_limit(8 * 1024 * 1024)
        .stack_limit(128)
        .build();

    let mut by_dir: BTreeMap<String, Stats> = BTreeMap::new();
    let mut total = Stats::default();
    let mut passed_rel: Vec<String> = Vec::new();
    let mut status_rows: Vec<(String, &'static str, String)> = Vec::new();
    let mut failure_report = FailureReport::default();
    let test_root = vendor.join("test");
    let track_passed = write_passlist.is_some() || compare_passlist.is_some();
    let track_status = write_status_tsv.is_some();

    for d in dirs {
        if let Some(f) = filter
            && !d.contains(f)
        {
            continue;
        }
        let mut files = Vec::new();
        collect_js_files(&vendor.join("test").join(&d), &mut files);
        files.sort();
        let dir_name = d.clone();
        let st = by_dir.entry(d).or_default();
        for path in files {
            let rel = path
                .strip_prefix(&test_root)
                .ok()
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let Ok(src) = fs::read_to_string(&path) else {
                st.skipped += 1;
                total.skipped += 1;
                if track_status && !rel.is_empty() {
                    status_rows.push((rel, "skipped", "read_error".into()));
                }
                continue;
            };
            let fm = parse_frontmatter(&src);
            let is_async = fm.flags.iter().any(|f| f == "async");
            let is_module = fm.flags.iter().any(|f| f == "module");
            let skip_reason = if nano && is_async {
                Some("nano:flag:async".to_string())
            } else if nano && is_module {
                Some("nano:flag:module".to_string())
            } else if nano && let Some(f) = fm.features.iter().find(|f| outside_nano(f)) {
                Some(format!("nano:feature:{f}"))
            } else {
                fm.features
                    .iter()
                    .find(|f| unsupported.iter().any(|u| u == *f))
                    .map(|f| format!("unsupported:feature:{f}"))
            };
            if let Some(reason) = skip_reason {
                st.skipped += 1;
                total.skipped += 1;
                if track_status && !rel.is_empty() {
                    status_rows.push((rel, "skipped", reason));
                }
                continue;
            }
            let mut h = if fm.flags.iter().any(|f| f == "raw") {
                String::new()
            } else {
                base_harness.clone()
            };
            for inc in &fm.includes {
                if is_async && inc == "doneprintHandle.js" {
                    continue;
                }
                if let Ok(extra) = fs::read_to_string(vendor.join("harness").join(inc)) {
                    h.push_str(&extra);
                    h.push('\n');
                }
            }
            let strict = fm.flags.iter().any(|f| f == "onlyStrict");
            let result = if nano {
                let Some(result) = run_nano(&engine, &src, &h, strict, &fm) else {
                    st.skipped += 1;
                    total.skipped += 1;
                    if track_status && !rel.is_empty() {
                        status_rows.push((rel, "skipped", "nano:requires_modern_runtime".into()));
                    }
                    continue;
                };
                result
            } else {
                run_single_test(
                    &engine, &vendor, &path, &src, &h, strict, is_async, is_module, &fm,
                )
            };
            match result {
                Ok(TestOutcome::Pass) => {
                    st.passed += 1;
                    total.passed += 1;
                    if track_passed && !rel.is_empty() {
                        passed_rel.push(rel.clone());
                    }
                    if track_status && !rel.is_empty() {
                        status_rows.push((rel, "passed", "ok".into()));
                    }
                }
                Ok(TestOutcome::Fail { category, detail }) => {
                    st.failed += 1;
                    total.failed += 1;
                    if track_status && !rel.is_empty() {
                        status_rows.push((rel.clone(), "failed", category.clone()));
                    }
                    if failures_json.is_some() {
                        failure_report.record(&dir_name, &rel, &fm, category, detail);
                    }
                }
                Err(()) => {
                    st.crashed += 1;
                    total.crashed += 1;
                    if track_status && !rel.is_empty() {
                        status_rows.push((rel.clone(), "crashed", "panic".into()));
                    }
                    if failures_json.is_some() {
                        failure_report.record(&dir_name, &rel, &fm, "crash".into(), String::new());
                    }
                }
            }
        }
    }

    println!("| Directorio | Passed | Failed | Skipped | Crashed |");
    println!("|---|---:|---:|---:|---:|");
    for (dir, s) in &by_dir {
        println!(
            "| `{dir}` | {} | {} | {} | {} |",
            s.passed, s.failed, s.skipped, s.crashed
        );
    }
    println!(
        "| **Total** | **{}** | **{}** | **{}** | **{}** |",
        total.passed, total.failed, total.skipped, total.crashed
    );

    if let Some(out_path) = json_out {
        if let Some(parent) = Path::new(out_path).parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut j = String::from("{\n  \"directories\": {\n");
        for (idx, (dir, s)) in by_dir.iter().enumerate() {
            let comma = if idx + 1 == by_dir.len() { "" } else { "," };
            j.push_str(&format!(
                "    \"{dir}\": {{\"passed\": {}, \"failed\": {}, \"skipped\": {}, \"crashed\": {}}}{comma}\n",
                s.passed, s.failed, s.skipped, s.crashed
            ));
        }
        j.push_str(&format!(
            "  }},\n  \"total\": {{\"passed\": {}, \"failed\": {}, \"skipped\": {}, \"crashed\": {}}}\n}}\n",
            total.passed, total.failed, total.skipped, total.crashed
        ));
        fs::write(out_path, j).map_err(|e| e.to_string())?;
    }

    if let Some(pl_path) = write_passlist {
        passed_rel.sort();
        if let Some(parent) = Path::new(pl_path).parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut content = String::new();
        for p in &passed_rel {
            content.push_str(p);
            content.push('\n');
        }
        fs::write(pl_path, content).map_err(|e| e.to_string())?;
        println!(
            "Passlist escrita: {pl_path} ({} pruebas aprobadas)",
            passed_rel.len()
        );
    }

    if let Some(tsv_path) = write_status_tsv {
        status_rows.sort_by(|a, b| a.0.cmp(&b.0));
        if let Some(parent) = Path::new(tsv_path).parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut content = String::new();
        for (id, status, reason) in &status_rows {
            let clean_reason = reason.replace(['\t', '\r', '\n'], " ");
            content.push_str(id);
            content.push('\t');
            content.push_str(status);
            content.push('\t');
            content.push_str(&clean_reason);
            content.push('\n');
        }
        fs::write(tsv_path, content).map_err(|e| e.to_string())?;
        println!(
            "Estado por identificador escrito: {tsv_path} ({} archivos)",
            status_rows.len()
        );
    }

    if let Some(fail_path) = failures_json {
        if let Some(parent) = Path::new(fail_path).parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(fail_path, failure_report.to_json()).map_err(|e| e.to_string())?;
    }

    if let Some(old_path) = compare_passlist {
        let old_text = fs::read_to_string(old_path).map_err(|e| format!("{old_path}: {e}"))?;
        let old_set: BTreeSet<String> = old_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect();
        let new_set: BTreeSet<String> = passed_rel.iter().cloned().collect();
        let common = old_set.intersection(&new_set).count();
        let gained: Vec<&String> = new_set.difference(&old_set).collect();
        let lost: Vec<&String> = old_set.difference(&new_set).collect();
        println!(
            "Compare vs {old_path}: common={common} gained={} lost={}",
            gained.len(),
            lost.len()
        );
        for g in gained.iter().take(20) {
            println!("  GAINED: {g}");
        }
        for l in lost.iter().take(20) {
            println!("  LOST: {l}");
        }
    }

    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TestProfile {
    Nano,
    Core,
    Full,
}

fn parse_profile(s: &str) -> Result<TestProfile, String> {
    match s {
        "nano" => Ok(TestProfile::Nano),
        "core" => Ok(TestProfile::Core),
        "full" => {
            if cfg!(feature = "full") {
                Ok(TestProfile::Full)
            } else {
                Err(
                    "se requiere compilar negu-test262 con `--features full` para --profile full"
                        .into(),
                )
            }
        }
        _ => Err("se esperaba --profile nano|core|full".into()),
    }
}

fn cmd_check_passlist(profile: TestProfile, passlist_path: &str) -> Result<(), String> {
    let nano = profile == TestProfile::Nano;
    let vendor = PathBuf::from("conformance/vendor/test262");
    if !vendor.exists() {
        return Err("test262 no encontrado; ejecuta `negu-test262 setup`".into());
    }
    let text = fs::read_to_string(passlist_path).map_err(|e| format!("{passlist_path}: {e}"))?;
    let entries: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    if entries.is_empty() {
        return Err(format!("passlist vacía: {passlist_path}"));
    }
    let base_harness = load_base_harness(&vendor);
    let engine = Engine::builder()
        .instruction_budget(200_000)
        .heap_limit(8 * 1024 * 1024)
        .stack_limit(128)
        .build();
    let mut passed = 0usize;
    let mut regressions = Vec::new();
    for rel in &entries {
        let path = vendor.join("test").join(rel);
        let Ok(src) = fs::read_to_string(&path) else {
            regressions.push(format!("MISSING: {rel}"));
            continue;
        };
        let fm = parse_frontmatter(&src);
        let is_async = fm.flags.iter().any(|f| f == "async");
        let is_module = fm.flags.iter().any(|f| f == "module");
        let mut h = if fm.flags.iter().any(|f| f == "raw") {
            String::new()
        } else {
            base_harness.clone()
        };
        for inc in &fm.includes {
            if is_async && inc == "doneprintHandle.js" {
                continue;
            }
            if let Ok(extra) = fs::read_to_string(vendor.join("harness").join(inc)) {
                h.push_str(&extra);
                h.push('\n');
            }
        }
        let strict = fm.flags.iter().any(|f| f == "onlyStrict");
        let res = if nano {
            match run_nano(&engine, &src, &h, strict, &fm) {
                Some(r) => r,
                None => {
                    regressions.push(format!("SKIPPED: {rel}"));
                    continue;
                }
            }
        } else {
            run_single_test(
                &engine, &vendor, &path, &src, &h, strict, is_async, is_module, &fm,
            )
        };
        match res {
            Ok(TestOutcome::Pass) => passed += 1,
            Ok(TestOutcome::Fail { .. }) => regressions.push(format!("FAIL: {rel}")),
            Err(()) => regressions.push(format!("CRASH: {rel}")),
        }
    }
    println!(
        "Passlist {passlist_path} ({profile:?}): {passed}/{} aprobadas, {} regresiones",
        entries.len(),
        regressions.len()
    );
    if !regressions.is_empty() {
        for r in regressions.iter().take(40) {
            eprintln!("  {r}");
        }
        return Err(format!(
            "regresión detectada en {} pruebas de la passlist",
            regressions.len()
        ));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.as_slice() == ["setup"] {
        return match cmd_setup() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("negu-test262: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let res = if args.first().map(String::as_str) == Some("run") {
        let mut profile = TestProfile::Core;
        let mut dirs_key = "dirs";
        let mut filter: Option<&str> = None;
        let mut json_out: Option<&str> = None;
        let mut write_passlist: Option<&str> = None;
        let mut check_passlist: Option<&str> = None;
        let mut failures_json: Option<&str> = None;
        let mut compare_passlist: Option<&str> = None;
        let mut write_status_tsv: Option<&str> = None;
        let mut i = 1;
        let mut parse_err = None;
        while i < args.len() {
            match args[i].as_str() {
                "--profile" => {
                    match args.get(i + 1).map(String::as_str) {
                        Some(p) => match parse_profile(p) {
                            Ok(tp) => profile = tp,
                            Err(e) => {
                                parse_err = Some(e);
                                break;
                            }
                        },
                        None => {
                            parse_err = Some("se esperaba --profile nano|core|full".into());
                            break;
                        }
                    }
                    i += 2;
                }
                "--expanded" => {
                    dirs_key = "dirs_expanded";
                    i += 1;
                }
                "--dirs-key" => match args.get(i + 1) {
                    Some(k) => {
                        dirs_key = k.as_str();
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --dirs-key".to_string());
                        break;
                    }
                },
                "--filter" => match args.get(i + 1) {
                    Some(f) => {
                        filter = Some(f.as_str());
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --filter".to_string());
                        break;
                    }
                },
                "--json" => match args.get(i + 1) {
                    Some(o) => {
                        json_out = Some(o.as_str());
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --json".to_string());
                        break;
                    }
                },
                "--write-passlist" => match args.get(i + 1) {
                    Some(o) => {
                        write_passlist = Some(o.as_str());
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --write-passlist".to_string());
                        break;
                    }
                },
                "--check-passlist" => match args.get(i + 1) {
                    Some(o) => {
                        check_passlist = Some(o.as_str());
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --check-passlist".to_string());
                        break;
                    }
                },
                "--failures-json" => match args.get(i + 1) {
                    Some(o) => {
                        failures_json = Some(o.as_str());
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --failures-json".to_string());
                        break;
                    }
                },
                "--compare-passlist" => match args.get(i + 1) {
                    Some(o) => {
                        compare_passlist = Some(o.as_str());
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --compare-passlist".to_string());
                        break;
                    }
                },
                "--write-status-tsv" => match args.get(i + 1) {
                    Some(o) => {
                        write_status_tsv = Some(o.as_str());
                        i += 2;
                    }
                    None => {
                        parse_err = Some("falta valor para --write-status-tsv".to_string());
                        break;
                    }
                },
                other => {
                    parse_err = Some(format!("opción desconocida: {other}"));
                    break;
                }
            }
        }
        if let Some(e) = parse_err {
            Err(e)
        } else if let Some(pl) = check_passlist {
            cmd_check_passlist(profile, pl)
        } else {
            cmd_run(RunOptions {
                nano: profile == TestProfile::Nano,
                dirs_key,
                filter,
                json_out,
                write_passlist,
                failures_json,
                compare_passlist,
                write_status_tsv,
            })
        }
    } else {
        Err(
            "uso: negu-test262 <setup|run [--profile nano|core|full] [--expanded] [--dirs-key <clave>] [--filter <dir>] [--json <out.json>] [--write-passlist <file>] [--check-passlist <file>] [--failures-json <file>] [--compare-passlist <file>] [--write-status-tsv <file>]>"
                .into(),
        )
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("negu-test262: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_dirs_and_features_from_test262_toml() {
        let path = Path::new("../test262.toml");
        let dirs = load_toml_array(path, "dirs").unwrap();
        let expanded = load_toml_array(path, "dirs_expanded").unwrap();
        let unsupported = load_toml_array(path, "unsupported_features").unwrap();
        assert_eq!(dirs.len(), 17);
        assert_eq!(expanded.len(), 31);
        assert!(dirs.iter().any(|d| d == "built-ins/Array"));
        assert!(expanded.iter().any(|d| d == "built-ins/Promise"));
        assert!(expanded.iter().any(|d| d == "built-ins/Date"));
        assert!(!unsupported.iter().any(|f| f == "BigInt"));
        assert!(!unsupported.iter().any(|f| f == "Promise"));
        assert!(!unsupported.iter().any(|f| f == "WeakRef"));
        assert!(!unsupported.iter().any(|f| f == "regexp-lookbehind"));
        assert!(unsupported.iter().any(|f| f == "Intl"));
    }

    #[test]
    fn module_loader_blocks_escape_outside_vendor_root() {
        let vendor = Path::new("../vendor/test262");
        if !vendor.exists() {
            return;
        }
        let dummy = vendor.join("test/language/comments/S7.4_A1_T1.js");
        let mut loader = Test262ModuleLoader::new(vendor.to_path_buf(), &dummy);
        assert!(loader.resolve("../../../../Cargo.toml", None).is_err());
    }

    #[test]
    fn parses_supported_profiles() {
        assert_eq!(parse_profile("nano"), Ok(TestProfile::Nano));
        assert_eq!(parse_profile("core"), Ok(TestProfile::Core));
        if cfg!(feature = "full") {
            assert_eq!(parse_profile("full"), Ok(TestProfile::Full));
        } else {
            assert!(parse_profile("full").is_err());
        }
        assert!(parse_profile("invalid").is_err());
    }

    #[test]
    fn classifies_failures_and_escapes_json() {
        let mut fm = Frontmatter::default();
        let err = Error::UncaughtException {
            name: "TypeError".into(),
            message: "bad \"msg\"\nline2".into(),
            stack: String::new(),
        };
        assert_eq!(
            classify_failure(&fm, Some(&err)),
            TestOutcome::Fail {
                category: "uncaught:TypeError".into(),
                detail: "bad \"msg\"".into(),
            }
        );
        fm.neg_phase = Some("parse".into());
        fm.neg_type = Some("SyntaxError".into());
        assert_eq!(
            classify_failure(&fm, None),
            TestOutcome::Fail {
                category: "expected_negative_succeeded".into(),
                detail: "parse:SyntaxError".into(),
            }
        );
        let mut rep = FailureReport::default();
        rep.record(
            "language/statements",
            "language/statements/a.js",
            &fm,
            "syntax_error".into(),
            "bad \"tok\"\t\x01".into(),
        );
        let j = rep.to_json();
        assert!(j.contains("\"total_failed\": 1"));
        assert!(j.contains("bad \\\"tok\\\"\\t\\u0001"));
    }
}
