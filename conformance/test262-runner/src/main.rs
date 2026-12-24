//! Corredor Test262 mínimo de Negu Engine (cero dependencias externas, cero
//! `unsafe`, `ADR-0014`). Emite conteos transparentes `passed / failed /
//! skipped / crashed` desglosados por directorio.

use std::collections::BTreeMap;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use negu_engine::{Engine, Error};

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

fn run_single_test(
    engine: &Engine,
    src: &str,
    harness: &str,
    strict: bool,
    fm: &Frontmatter,
) -> Result<bool, ()> {
    let mut full = String::new();
    if strict {
        full.push_str("\"use strict\";\n");
    }
    full.push_str(harness);
    full.push('\n');
    full.push_str(src);

    let outcome = catch_unwind(AssertUnwindSafe(|| engine.eval(&full)));
    let Ok(res) = outcome else {
        return Err(());
    };

    match (&fm.neg_phase, &fm.neg_type, res) {
        (None, None, Ok(_)) => Ok(true),
        (Some(phase), Some(ty), Err(err)) => {
            let ok = match phase.as_str() {
                "parse" | "resolution" => matches!(err, Error::SyntaxError(_)),
                "runtime" => match err {
                    Error::UncaughtException { ref name, .. } => name == ty,
                    Error::TypeError => ty == "TypeError",
                    Error::StackOverflow => ty == "RangeError",
                    _ => false,
                },
                _ => false,
            };
            Ok(ok)
        }
        (Some(_), None, Err(_)) => Ok(true),
        _ => Ok(false),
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

fn cmd_run(filter: Option<&str>, json_out: Option<&str>) -> Result<(), String> {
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
    let dirs = load_toml_array(cfg_path, "dirs")?;
    let unsupported = load_toml_array(cfg_path, "unsupported_features")?;

    let engine = Engine::builder()
        .instruction_budget(200_000)
        .heap_limit(8 * 1024 * 1024)
        .stack_limit(128)
        .build();

    let mut by_dir: BTreeMap<String, Stats> = BTreeMap::new();
    let mut total = Stats::default();

    for d in dirs {
        if let Some(f) = filter
            && !d.contains(f)
        {
            continue;
        }
        let mut files = Vec::new();
        collect_js_files(&vendor.join("test").join(&d), &mut files);
        files.sort();
        let st = by_dir.entry(d).or_default();
        for path in files {
            let Ok(src) = fs::read_to_string(&path) else {
                st.skipped += 1;
                total.skipped += 1;
                continue;
            };
            let fm = parse_frontmatter(&src);
            if fm.flags.iter().any(|f| f == "module" || f == "async")
                || fm
                    .features
                    .iter()
                    .any(|f| unsupported.iter().any(|u| u == f))
            {
                st.skipped += 1;
                total.skipped += 1;
                continue;
            }
            let mut h = if fm.flags.iter().any(|f| f == "raw") {
                String::new()
            } else {
                base_harness.clone()
            };
            for inc in &fm.includes {
                if let Ok(extra) = fs::read_to_string(vendor.join("harness").join(inc)) {
                    h.push_str(&extra);
                    h.push('\n');
                }
            }
            let strict = fm.flags.iter().any(|f| f == "onlyStrict");
            match run_single_test(&engine, &src, &h, strict, &fm) {
                Ok(true) => {
                    st.passed += 1;
                    total.passed += 1;
                }
                Ok(false) => {
                    st.failed += 1;
                    total.failed += 1;
                }
                Err(()) => {
                    st.crashed += 1;
                    total.crashed += 1;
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

    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let res = match refs.as_slice() {
        ["setup"] => cmd_setup(),
        ["run"] => cmd_run(None, None),
        ["run", "--filter", f] => cmd_run(Some(f), None),
        ["run", "--json", out] => cmd_run(None, Some(out)),
        ["run", "--filter", f, "--json", out] => cmd_run(Some(f), Some(out)),
        _ => Err("uso: negu-test262 <setup|run [--filter <dir>] [--json <out.json>]>".into()),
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
        let unsupported = load_toml_array(path, "unsupported_features").unwrap();
        assert!(dirs.iter().any(|d| d == "built-ins/Array"));
        assert!(unsupported.iter().any(|f| f == "BigInt"));
        assert!(unsupported.iter().any(|f| f == "regexp-lookbehind"));
    }
}
