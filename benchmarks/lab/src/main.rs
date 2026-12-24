//! negu-lab — laboratorio comparativo reproducible de Negu Engine (Fase 0).
//!
//! Implementa el protocolo de las secciones 21–22 de la especificación v4.0:
//! referencias fijadas en engines.toml, captura completa del entorno, datos
//! crudos publicados y estadística de mediana/stdev/p95/p99.
//!
//! Subcomandos: setup [motores...] | measure [motores...]

mod manifest;
mod measure;
mod report;
mod setup;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use manifest::Engine;
use measure::Stats;
use report::{EngineMeta, OmittedRow, RowSummary, SectionSizes, fmt_ns, json_escape};
use setup::{build_engine, find_executables, git_head, log};

const WORKLOADS: [&str; 8] = [
    "startup",
    "fibonacci",
    "arithmetic-loop",
    "string-build",
    "array-ops",
    "object-shapes",
    "closures",
    "app-bundle",
];
const COLD_START_RUNS: usize = 30;
const WORKLOAD_RUNS: usize = 10;
const WARMUP_RUNS: usize = 1;
const COMPILE_TIMED_RUNS: usize = 5;

struct DirGuard(PathBuf);

impl Drop for DirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bench_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("benchmarks/")
        .to_path_buf()
}

fn workspace_root() -> PathBuf {
    bench_dir()
        .parent()
        .expect("raíz del workspace")
        .to_path_buf()
}

fn engine_binary(name: &str, engine: &Engine) -> PathBuf {
    if engine.build == "cargo" {
        workspace_root().join("target/release/negu")
    } else {
        bench_dir().join("vendor").join(name).join(&engine.binary)
    }
}

fn read_trimmed(path: &str) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn first_line(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .ok()
        .and_then(|o| {
            let text = if o.stdout.is_empty() {
                o.stderr
            } else {
                o.stdout
            };
            String::from_utf8_lossy(&text)
                .lines()
                .next()
                .map(str::to_string)
        })
        .unwrap_or_else(|| "no disponible".to_string())
}

fn utc_timestamp() -> String {
    Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            format!("epoch:{secs}")
        })
}

fn cpu_model() -> String {
    for line in read_trimmed("/proc/cpuinfo").lines() {
        if let Some((key, value)) = line.split_once(':')
            && key.trim() == "model name"
        {
            return value.trim().to_string();
        }
    }
    "desconocido".to_string()
}

fn binary_sections(path: &Path) -> Option<SectionSizes> {
    let output = Command::new("size").arg(path).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().nth(1)?;
    let mut parts = line.split_whitespace();
    Some(SectionSizes {
        text: parts.next()?.parse().ok()?,
        data: parts.next()?.parse().ok()?,
        bss: parts.next()?.parse().ok()?,
    })
}

fn linked_libs(path: &Path) -> Vec<String> {
    let Ok(output) = Command::new("ldd").arg(path).output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let name = line.split_whitespace().next()?;
            if name.starts_with("linux-vdso") || name.starts_with('/') {
                return None;
            }
            Some(name.to_string())
        })
        .collect()
}

fn cache_value(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key)
            && let Some((_, value)) = rest.split_once('=')
        {
            return Some(value.trim().to_string());
        }
    }
    None
}

fn engine_compiler_and_flags(
    name: &str,
    engine: &Engine,
    vendor: &Path,
    host_gcc: &str,
    host_rustc: &str,
) -> (String, String) {
    match engine.build.as_str() {
        "cargo" => (host_rustc.to_string(), "cargo --release".to_string()),
        "prebuilt" => {
            let prov =
                fs::read_to_string(vendor.join(name).join("PROVENANCE.txt")).unwrap_or_default();
            let compiler = prov
                .lines()
                .find_map(|l| l.strip_prefix("CMAKE_CXX_COMPILER_AR = "))
                .map(|ar| {
                    ar.rsplit('/')
                        .next()
                        .unwrap_or(ar)
                        .replace("gcc-ar-", "gcc-")
                })
                .unwrap_or_else(|| "prebuilt (ver provenance)".to_string());
            let flags = prov
                .lines()
                .find_map(|l| l.strip_prefix("CMAKE_CXX_FLAGS_RELEASE = "))
                .unwrap_or("ver provenance")
                .trim()
                .to_string();
            let intl = prov
                .lines()
                .find_map(|l| l.strip_prefix("HERMES_ENABLE_INTL = "))
                .map(|v| format!(", Intl={}", v.trim()))
                .unwrap_or_default();
            (compiler, format!("{flags}{intl}"))
        }
        "cmake" => {
            let cache = fs::read_to_string(vendor.join(name).join("build/CMakeCache.txt"))
                .unwrap_or_default();
            let flags = cache_value(&cache, "CMAKE_C_FLAGS_RELEASE:")
                .unwrap_or_else(|| "-O3 -DNDEBUG".to_string());
            (host_gcc.to_string(), flags)
        }
        _ if name == "mquickjs" => {
            let flags = fs::read_to_string(vendor.join(name).join(".negu-build-flags"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "Makefile por defecto (desconocido)".to_string());
            (host_gcc.to_string(), flags)
        }
        _ => (host_gcc.to_string(), "Makefile por defecto".to_string()),
    }
}

// ------------------------------------------------------------------ setup

fn cmd_setup(engines: &BTreeMap<String, Engine>, selected: &[String]) -> io::Result<()> {
    let vendor = bench_dir().join("vendor");
    let names: Vec<&String> = if selected.is_empty() {
        engines.keys().collect()
    } else {
        selected.iter().collect()
    };
    for name in names {
        let engine = engines
            .get(name)
            .ok_or_else(|| io::Error::other(format!("motor desconocido: {name}")))?;
        log(&format!("=== setup {name} ({}) ===", engine.reference));
        let sha = build_engine(name, engine, &vendor, &workspace_root())?;
        let binary = engine_binary(name, engine);
        if !binary.exists() {
            let found = find_executables(&vendor.join(name), 10);
            return Err(io::Error::other(format!(
                "{name}: no existe el binario esperado {}\nEjecutables encontrados: {}",
                binary.display(),
                if found.is_empty() {
                    "ninguno".to_string()
                } else {
                    found
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            )));
        }
        log(&format!(
            "{name}: binario verificado en {} ({})",
            binary.display(),
            report::short_sha(&sha)
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------- measure

struct EnvCapture {
    timestamp: String,
    hostname: String,
    os_desc: String,
    kernel: String,
    machine: String,
    cpu: String,
    cores: usize,
    toolchain: Vec<(String, String)>,
}

fn capture_env() -> EnvCapture {
    let toolchain = [
        ("rustc", first_line("rustc", &["-V"])),
        ("gcc", first_line("gcc", &["--version"])),
        (
            "cmake",
            format!(
                "cmake version {} (vendored, toolchain fijado del laboratorio)",
                setup::CMAKE_VERSION
            ),
        ),
        ("ninja", first_line("ninja", &["--version"])),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    EnvCapture {
        timestamp: utc_timestamp(),
        hostname: read_trimmed("/proc/sys/kernel/hostname"),
        os_desc: first_line("uname", &["-o"]),
        kernel: read_trimmed("/proc/sys/kernel/osrelease"),
        machine: std::env::consts::ARCH.to_string(),
        cpu: cpu_model(),
        cores: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        toolchain,
    }
}

fn stats_json(name: &str, s: &Stats) -> String {
    format!(
        "\"{name}\": {{\"n\": {}, \"median\": {:.0}, \"mean\": {:.1}, \"stdev\": {:.1}, \
         \"min\": {:.0}, \"max\": {:.0}, \"p95\": {:.0}, \"p99\": {:.0}}}",
        s.n, s.median, s.mean, s.stdev, s.min, s.max, s.p95, s.p99
    )
}

struct Series {
    walls: Vec<f64>,
    rss: Vec<f64>,
    failures: usize,
    stdout_ref: Option<String>,
    mismatch: bool,
    stdout_truncated: bool,
    stdout_invalid_utf8: bool,
    rss_masked_count: usize,
    parent_rss_max_kib: i64,
    first: Option<(f64, f64)>,
    last_error: String,
}

/// Si `include_first` es verdadero, ejecuta exactamente `runs` muestras
/// incluyendo la primera corrida; en caso contrario ejecuta `runs + WARMUP_RUNS`
/// y descarta la primera como calentamiento.
fn measure_series(
    rss_shim: &Path,
    argv: &[String],
    cwd: Option<&Path>,
    runs: usize,
    include_first: bool,
) -> Series {
    let mut series = Series {
        walls: Vec::new(),
        rss: Vec::new(),
        failures: 0,
        stdout_ref: None,
        mismatch: false,
        stdout_truncated: false,
        stdout_invalid_utf8: false,
        rss_masked_count: 0,
        parent_rss_max_kib: 0,
        first: None,
        last_error: String::new(),
    };
    let total = if include_first {
        runs
    } else {
        runs + WARMUP_RUNS
    };
    for i in 0..total {
        let sample = match measure::measure_once(rss_shim, argv, cwd) {
            Ok(s) => s,
            Err(e) => {
                series.failures += 1;
                series.last_error = e.to_string();
                continue;
            }
        };
        series.parent_rss_max_kib = series.parent_rss_max_kib.max(sample.parent_maxrss_kib);
        if !sample.exit_ok {
            series.failures += 1;
            if !sample.stderr_head.is_empty() {
                series.last_error = sample.stderr_head;
            } else {
                series.last_error = "salida distinta de cero".to_string();
            }
            continue;
        }
        if i == 0 {
            series.first = Some((sample.wall_ns as f64, sample.maxrss_kib as f64));
        }
        match &series.stdout_ref {
            None => series.stdout_ref = Some(sample.stdout),
            Some(expected) if *expected != sample.stdout => series.mismatch = true,
            Some(_) => {}
        }
        series.stdout_truncated |= sample.stdout_truncated;
        series.stdout_invalid_utf8 |= sample.stdout_invalid_utf8;
        if i == 0 && !include_first {
            continue;
        }
        if sample.maxrss_kib <= sample.parent_maxrss_kib {
            series.rss_masked_count += 1;
        }
        series.walls.push(sample.wall_ns as f64);
        series.rss.push(sample.maxrss_kib as f64);
    }
    series
}

/// Compila `source_file` (relativo a `workloads_dir`) a bytecode para evitar
/// embeber rutas absolutas del host en el artefacto. Ejecuta 1 warmup y
/// `COMPILE_TIMED_RUNS` mediciones eliminando el artefacto previo en cada una.
fn compile_bytecode(
    engine: &Engine,
    vendor: &Path,
    name: &str,
    workloads_dir: &Path,
    source_file: &str,
    artifact: &Path,
) -> Option<(f64, u64)> {
    let compile_bin = vendor.join(name).join(&engine.compile_bin);
    if !compile_bin.exists() {
        log(&format!(
            "{name}: sin compilador de bytecode en {compile_bin:?}"
        ));
        return None;
    }
    let artifact_str = artifact.to_string_lossy().to_string();
    let argv: Vec<String> = std::iter::once(compile_bin.to_string_lossy().to_string())
        .chain(engine.compile_args.iter().map(|a| {
            a.replace("{src}", source_file)
                .replace("{out}", &artifact_str)
        }))
        .collect();
    let mut times = Vec::with_capacity(COMPILE_TIMED_RUNS);
    let mut last_bytes = 0u64;
    for i in 0..=COMPILE_TIMED_RUNS {
        let _ = fs::remove_file(artifact);
        let start = Instant::now();
        let ok = Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(workloads_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let elapsed = start.elapsed().as_nanos() as f64;
        let bytes = artifact.metadata().ok().map(|m| m.len()).unwrap_or(0);
        if !ok || bytes == 0 {
            return None;
        }
        last_bytes = bytes;
        if i > 0 {
            times.push(elapsed);
        }
    }
    let s = measure::stats(&times);
    Some((s.median, last_bytes))
}

fn source_argv(name: &str, engine: &Engine, source: &Path) -> Vec<String> {
    let binary = engine_binary(name, engine);
    if engine.build == "cargo" {
        vec![
            binary.to_string_lossy().to_string(),
            "run".to_string(),
            source.to_string_lossy().to_string(),
        ]
    } else {
        std::iter::once(binary.to_string_lossy().to_string())
            .chain(engine.run_args.iter().cloned())
            .chain(std::iter::once(source.to_string_lossy().to_string()))
            .collect()
    }
}

fn bytecode_argv(engine: &Engine, vendor: &Path, name: &str, artifact: &Path) -> Vec<String> {
    let runner = if engine.run_bc_bin.is_empty() {
        engine_binary(name, engine)
    } else {
        vendor.join(name).join(&engine.run_bc_bin)
    };
    std::iter::once(runner.to_string_lossy().to_string())
        .chain(engine.run_bc_args.iter().cloned())
        .chain(std::iter::once(artifact.to_string_lossy().to_string()))
        .collect()
}

fn push_entry(
    rows: &mut BTreeMap<String, RowSummary>,
    omitted: &mut Vec<OmittedRow>,
    summary_json: &mut Vec<String>,
    raw_entries: &mut Vec<String>,
    key: &str,
    series: &Series,
    compile: Option<(f64, u64)>,
) {
    if series.walls.is_empty() {
        let reason = if series.last_error.is_empty() {
            "todas las ejecuciones fallaron".to_string()
        } else {
            series.last_error.clone()
        };
        log(&format!("{key}: omitida ({reason})"));
        omitted.push(OmittedRow {
            key: key.to_string(),
            reason,
        });
        return;
    }
    let wall_stats = measure::stats(&series.walls);
    let rss_stats = measure::stats(&series.rss);
    let stdout = series.stdout_ref.clone().unwrap_or_default();
    rows.insert(
        key.to_string(),
        RowSummary {
            wall: measure::stats(&series.walls),
            rss: measure::stats(&series.rss),
            stdout: stdout.clone(),
            stdout_truncated: series.stdout_truncated,
            stdout_invalid_utf8: series.stdout_invalid_utf8,
            failures: series.failures,
            mismatch: series.mismatch,
            rss_masked_count: series.rss_masked_count,
            parent_rss_max_kib: series.parent_rss_max_kib,
            compile_ns: compile.map(|(ns, _)| ns),
            artifact_bytes: compile.map(|(_, b)| b),
        },
    );
    let first_json = series
        .first
        .map(|(w, r)| format!(", \"first_run_wall_ns\": {w:.0}, \"first_run_maxrss_kib\": {r:.0}"))
        .unwrap_or_default();
    let esc_key = json_escape(key);
    summary_json.push(format!(
        "    \"{esc_key}\": {{{}, {}, \"failures\": {}, \"stdout\": \"{}\", \
         \"stdout_mismatch\": {}, \"stdout_truncated\": {}, \"stdout_invalid_utf8\": {}, \
         \"rss_masked_count\": {}, \"parent_rss_max_kib\": {}{}{}}}",
        stats_json("wall", &wall_stats),
        stats_json("maxrss_kib", &rss_stats),
        series.failures,
        json_escape(&stdout),
        series.mismatch,
        series.stdout_truncated,
        series.stdout_invalid_utf8,
        series.rss_masked_count,
        series.parent_rss_max_kib,
        first_json,
        compile
            .map(|(ns, b)| format!(", \"compile_ns\": {ns:.0}, \"artifact_bytes\": {b}"))
            .unwrap_or_default(),
    ));
    let walls_raw: Vec<String> = series.walls.iter().map(|v| format!("{v:.0}")).collect();
    let rss_raw: Vec<String> = series.rss.iter().map(|v| format!("{v:.0}")).collect();
    raw_entries.push(format!(
        "    {{\"series\": \"{esc_key}\", \"samples_ns\": [{}], \"maxrss_kib\": [{}]}}",
        walls_raw.join(", "),
        rss_raw.join(", "),
    ));
}

fn cmd_measure(engines: &BTreeMap<String, Engine>, selected: &[String]) -> io::Result<()> {
    let vendor = bench_dir().join("vendor");
    let workloads_dir = bench_dir().join("workloads");
    let rss_shim = measure::ensure_rss_shim(
        &workspace_root().join("benchmarks/loaders/rss-run.c"),
        &vendor.join("tools/rss-run"),
    )?;
    let env = capture_env();
    let host_gcc = env
        .toolchain
        .iter()
        .find(|(k, _)| k == "gcc")
        .map(|(_, v)| v.as_str())
        .unwrap_or("gcc");
    let host_rustc = env
        .toolchain
        .iter()
        .find(|(k, _)| k == "rustc")
        .map(|(_, v)| v.as_str())
        .unwrap_or("rustc");

    let mut engine_meta: BTreeMap<String, EngineMeta> = BTreeMap::new();
    let mut provenances: BTreeMap<String, String> = BTreeMap::new();
    for (name, engine) in engines {
        let provenance =
            fs::read_to_string(vendor.join(name).join("PROVENANCE.txt")).unwrap_or_default();
        let mut sha = if engine.build == "cargo" {
            "workspace".to_string()
        } else {
            git_head(&vendor.join(name).join("src"))
        };
        if sha.is_empty() {
            sha = provenance
                .lines()
                .find_map(|l| l.strip_prefix("commit: "))
                .unwrap_or("sin provenance")
                .trim()
                .to_string();
        }
        let binary = engine_binary(name, engine);
        let size = binary.metadata().map(|m| m.len()).unwrap_or(0);
        let sections = binary.exists().then(|| binary_sections(&binary)).flatten();
        let libs = if binary.exists() {
            linked_libs(&binary)
        } else {
            Vec::new()
        };
        let (compiler, flags) =
            engine_compiler_and_flags(name, engine, &vendor, host_gcc, host_rustc);
        let extras = engine
            .extra_measure_files
            .iter()
            .filter_map(|rel| {
                let path = vendor.join(name).join(rel);
                path.metadata().ok().filter(|m| m.is_file()).map(|m| {
                    (
                        Path::new(rel)
                            .file_name()
                            .expect("nombre")
                            .to_string_lossy()
                            .to_string(),
                        m.len(),
                    )
                })
            })
            .collect();
        if !provenance.is_empty() {
            provenances.insert(name.clone(), provenance);
        }
        engine_meta.insert(
            name.to_string(),
            EngineMeta {
                family: engine.family.clone(),
                reference: engine.reference.clone(),
                sha,
                binary_size: size,
                sections,
                compiler,
                flags,
                linked_libs: libs,
                artifacts: extras,
            },
        );
    }

    let bc_dir = std::env::temp_dir().join(format!("negu-lab-bc-{}", std::process::id()));
    fs::create_dir_all(&bc_dir)?;
    let _bc_guard = DirGuard(bc_dir.clone());

    let mut raw_entries: Vec<String> = Vec::new();
    let mut summary_json: Vec<String> = Vec::new();
    let mut rows: BTreeMap<String, RowSummary> = BTreeMap::new();
    let mut omitted: Vec<OmittedRow> = Vec::new();

    for (name, engine) in engines {
        if !selected.is_empty() && !selected.contains(name) {
            continue;
        }
        if !engine_binary(name, engine).exists() {
            log(&format!(
                "{name}: sin binario, se omite (ejecutar setup primero)"
            ));
            continue;
        }
        let workloads: Vec<&str> = if name == "negu" {
            vec!["negu-suma"]
        } else {
            WORKLOADS
                .iter()
                .copied()
                .filter(|w| *w != "startup" || engine.capabilities.iter().any(|c| c == "print"))
                .collect()
        };
        for workload in workloads {
            let source_file = format!("{workload}.js");
            let source = workloads_dir.join(&source_file);
            if !source.exists() {
                continue;
            }
            let argv = source_argv(name, engine, &source);
            let is_cold = matches!(workload, "startup" | "negu-suma");
            let runs = if is_cold {
                COLD_START_RUNS
            } else {
                WORKLOAD_RUNS
            };
            log(&format!("{name} × {workload} (fuente): {runs} ejecuciones"));
            let series = measure_series(&rss_shim, &argv, None, runs, is_cold);
            push_entry(
                &mut rows,
                &mut omitted,
                &mut summary_json,
                &mut raw_entries,
                &format!("{name}/{workload}"),
                &series,
                None,
            );

            if !engine.has_bytecode_pipeline() || engine.build == "cargo" {
                continue;
            }
            let artifact = bc_dir.join(format!("{name}-{workload}.{}", engine.bc_ext));
            let compiled = compile_bytecode(
                engine,
                &vendor,
                name,
                &workloads_dir,
                &source_file,
                &artifact,
            );
            let Some((compile_ns, artifact_bytes)) = compiled else {
                let key = format!("{name}/{workload}@{}", engine.bc_ext);
                log(&format!("{key}: compilación de bytecode fallida, se omite"));
                omitted.push(OmittedRow {
                    key,
                    reason: "compilación a bytecode fallida".to_string(),
                });
                continue;
            };
            log(&format!(
                "{name} × {workload}@{}: {runs} ejecuciones (compilación {}, artefacto {} B)",
                engine.bc_ext,
                fmt_ns(compile_ns),
                artifact_bytes,
            ));
            let bc_argv = bytecode_argv(engine, &vendor, name, &artifact);
            let series_bc = measure_series(&rss_shim, &bc_argv, None, runs, is_cold);
            push_entry(
                &mut rows,
                &mut omitted,
                &mut summary_json,
                &mut raw_entries,
                &format!("{name}/{workload}@{}", engine.bc_ext),
                &series_bc,
                Some((compile_ns, artifact_bytes)),
            );
        }
    }

    let mut source_sizes: BTreeMap<String, u64> = BTreeMap::new();
    for workload in WORKLOADS {
        let f = workloads_dir.join(format!("{workload}.js"));
        if let Ok(meta) = f.metadata() {
            source_sizes.insert(workload.to_string(), meta.len());
        }
    }

    let stamp = env.timestamp.replace(['-', ':'], "") + "_" + &env.hostname;
    let out_dir = bench_dir().join("results").join(&stamp);
    fs::create_dir_all(&out_dir)?;

    let mut environment_json = format!(
        "{{\n  \"timestamp_utc\": \"{}\",\n  \"host\": {{\"hostname\": \"{}\", \
         \"os\": \"{}\", \"kernel\": \"{}\", \"machine\": \"{}\", \
         \"cpu_model\": \"{}\", \"cpu_cores\": {}}},\n  \"toolchain\": {{",
        json_escape(&env.timestamp),
        json_escape(&env.hostname),
        json_escape(&env.os_desc),
        json_escape(&env.kernel),
        json_escape(&env.machine),
        json_escape(&env.cpu),
        env.cores,
    );
    let toolchain_pairs: Vec<String> = env
        .toolchain
        .iter()
        .map(|(k, v)| format!("\"{}\": \"{}\"", json_escape(k), json_escape(v)))
        .collect();
    let _ = write!(
        environment_json,
        "{}}},\n  \"engines\": {{\n",
        toolchain_pairs.join(", ")
    );

    let mut engine_jsons = Vec::new();
    for (name, meta) in &engine_meta {
        let extras_json = if meta.artifacts.is_empty() {
            String::new()
        } else {
            let pairs: Vec<String> = meta
                .artifacts
                .iter()
                .map(|(n, s)| format!("\"{}\": {s}", json_escape(n)))
                .collect();
            format!(", \"artifact_sizes_bytes\": {{{}}}", pairs.join(", "))
        };
        let sections_json = meta
            .sections
            .as_ref()
            .map(|s| {
                format!(
                    ", \"sections_bytes\": {{\"text\": {}, \"data\": {}, \"bss\": {}}}",
                    s.text, s.data, s.bss
                )
            })
            .unwrap_or_default();
        let libs_json: Vec<String> = meta
            .linked_libs
            .iter()
            .map(|l| format!("\"{}\"", json_escape(l)))
            .collect();
        let provenance_json = provenances
            .get(name)
            .map(|p| format!(", \"provenance\": \"{}\"", json_escape(p)))
            .unwrap_or_default();
        engine_jsons.push(format!(
            "    \"{}\": {{\"family\": \"{}\", \"ref\": \"{}\", \"resolved_commit\": \"{}\", \
             \"binary_size_bytes\": {}{sections_json}, \"compiler\": \"{}\", \"flags\": \"{}\", \
             \"linked_libs\": [{}]{extras_json}{provenance_json}}}",
            json_escape(name),
            json_escape(&meta.family),
            json_escape(&meta.reference),
            json_escape(&meta.sha),
            meta.binary_size,
            json_escape(&meta.compiler),
            json_escape(&meta.flags),
            libs_json.join(", "),
        ));
    }
    let _ = writeln!(environment_json, "{}\n  }}\n}}", engine_jsons.join(",\n"));
    fs::write(out_dir.join("environment.json"), environment_json)?;

    fs::write(
        out_dir.join("raw.json"),
        format!("[\n{}\n]\n", raw_entries.join(",\n")),
    )?;
    let omitted_json: Vec<String> = omitted
        .iter()
        .map(|o| {
            format!(
                "    {{\"series\": \"{}\", \"reason\": \"{}\"}}",
                json_escape(&o.key),
                json_escape(&o.reason)
            )
        })
        .collect();
    let summary_body = if omitted_json.is_empty() {
        format!("{{\n{}\n}}\n", summary_json.join(",\n"))
    } else {
        let mut entries = summary_json;
        entries.push(format!(
            "    \"_omitted\": [\n{}\n    ]",
            omitted_json.join(",\n")
        ));
        format!("{{\n{}\n}}\n", entries.join(",\n"))
    };
    fs::write(out_dir.join("summary.json"), summary_body)?;

    let env_md = format!(
        "- Fecha UTC: {}\n- Host: {} ({} núcleos), {}, kernel {}, {}\n\
         - Toolchain del host: {} / {} / {} / ninja {}",
        env.timestamp,
        env.cpu,
        env.cores,
        env.os_desc,
        env.kernel,
        env.machine,
        host_gcc,
        host_rustc,
        env.toolchain
            .iter()
            .find(|(k, _)| k == "cmake")
            .map(|(_, v)| v.as_str())
            .unwrap_or("?"),
        env.toolchain
            .iter()
            .find(|(k, _)| k == "ninja")
            .map(|(_, v)| v.as_str())
            .unwrap_or("?"),
    );
    report::write_markdown(
        &out_dir.join("report.md"),
        &env_md,
        &engine_meta,
        &rows,
        &omitted,
        &source_sizes,
    )?;
    log(&format!("resultados en {}", out_dir.display()));
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!(
            "negu-lab — laboratorio comparativo (Fase 0)\n\
             uso: negu-lab <setup|measure> [motores...]\n\
             sin motores: todos los del manifiesto"
        );
        return Ok(());
    };
    let engines = manifest::load(&bench_dir().join("engines.toml"))
        .map_err(|e| io::Error::other(e.to_string()))?;
    match command.as_str() {
        "setup" => cmd_setup(&engines, &args[1..]),
        "measure" => cmd_measure(&engines, &args[1..]),
        "report" => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "negu-lab report no está implementado aún; ejecutar negu-lab measure",
        )),
        other => Err(io::Error::other(format!("subcomando desconocido: {other}"))),
    }
}
