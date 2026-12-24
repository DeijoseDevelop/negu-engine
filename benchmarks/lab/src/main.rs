//! negu-lab — laboratorio comparativo reproducible de Negu Engine (Fase 0).
//!
//! Implementa el protocolo de las secciones 21–22 de la especificación v4.0:
//! referencias fijadas en engines.toml, captura completa del entorno, datos
//! crudos publicados y estadística de mediana/p95/p99.
//!
//! Subcomandos: setup [motores...] | measure [motores...] | report <dir>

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
use std::time::{SystemTime, UNIX_EPOCH};

use manifest::Engine;
use measure::Stats;
use report::{EngineMeta, RowSummary, fmt_ns, json_escape};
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
            "{name}: binario verificado en {} ({sha:.12})",
            binary.display()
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
        (
            "build_type",
            "CMake Release (-O3 -DNDEBUG) / cargo --release".to_string(),
        ),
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
    stdout_ref: String,
    mismatch: bool,
    first: Option<(f64, f64)>,
}

/// Ejecuta `runs` mediciones más una extra: la primera captura la caché de
/// disco fría y, salvo en cargas de arranque (`include_first`), se descarta
/// como calentamiento.
fn measure_series(argv: &[String], runs: usize, include_first: bool) -> Series {
    let mut series = Series {
        walls: Vec::new(),
        rss: Vec::new(),
        failures: 0,
        stdout_ref: String::new(),
        mismatch: false,
        first: None,
    };
    for i in 0..runs + WARMUP_RUNS {
        let sample = match measure::measure_once(argv) {
            Ok(s) => s,
            Err(_) => {
                series.failures += 1;
                continue;
            }
        };
        if !sample.exit_ok {
            series.failures += 1;
            continue;
        }
        if i == 0 {
            series.first = Some((sample.wall_ns as f64, sample.maxrss_kib as f64));
            series.stdout_ref = sample.stdout.clone();
            if include_first {
                series.walls.push(sample.wall_ns as f64);
                series.rss.push(sample.maxrss_kib as f64);
            }
            continue;
        }
        if sample.stdout != series.stdout_ref {
            series.mismatch = true;
        }
        series.walls.push(sample.wall_ns as f64);
        series.rss.push(sample.maxrss_kib as f64);
    }
    series
}

/// Compila `source` a bytecode con la plantilla del manifiesto ({src}/{out})
/// y devuelve (ns de compilación mediana de 3, bytes del artefacto).
fn compile_bytecode(
    engine: &Engine,
    vendor: &Path,
    name: &str,
    source: &Path,
    artifact: &Path,
) -> Option<(f64, u64)> {
    let compile_bin = vendor.join(name).join(&engine.compile_bin);
    if !compile_bin.exists() {
        log(&format!(
            "{name}: sin compilador de bytecode en {compile_bin:?}"
        ));
        return None;
    }
    let argv: Vec<String> = std::iter::once(compile_bin.to_string_lossy().to_string())
        .chain(engine.compile_args.iter().map(|a| {
            a.replace("{src}", &source.to_string_lossy())
                .replace("{out}", &artifact.to_string_lossy())
        }))
        .collect();
    let mut times = Vec::new();
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let ok = Command::new(&argv[0])
            .args(&argv[1..])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok || !artifact.exists() {
            return None;
        }
        times.push(start.elapsed().as_nanos() as f64);
    }
    let bytes = artifact.metadata().ok()?.len();
    times.sort_by(f64::total_cmp);
    Some((times[1], bytes))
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
    summary_json: &mut Vec<String>,
    raw_entries: &mut Vec<String>,
    key: &str,
    series: &Series,
    compile: Option<(f64, u64)>,
) {
    if series.walls.is_empty() {
        log(&format!("{key}: todas las ejecuciones fallaron, se omite"));
        return;
    }
    let wall_stats = measure::stats(&series.walls);
    let rss_stats = measure::stats(&series.rss);
    rows.insert(
        key.to_string(),
        RowSummary {
            wall: measure::stats(&series.walls),
            rss: measure::stats(&series.rss),
            stdout: series.stdout_ref.clone(),
            compile_ns: compile.map(|(ns, _)| ns),
            artifact_bytes: compile.map(|(_, b)| b),
        },
    );
    let first_json = series
        .first
        .map(|(w, r)| format!(", \"first_run_wall_ns\": {w:.0}, \"first_run_maxrss_kib\": {r:.0}"))
        .unwrap_or_default();
    summary_json.push(format!(
        "    \"{key}\": {{{}, {}, \"failures\": {}, \"stdout\": \"{}\", \"stdout_mismatch\": {}{}{}}}",
        stats_json("wall", &wall_stats),
        stats_json("maxrss_kib", &rss_stats),
        series.failures,
        json_escape(&series.stdout_ref),
        series.mismatch,
        first_json,
        compile
            .map(|(ns, b)| format!(", \"compile_ns\": {ns:.0}, \"artifact_bytes\": {b}"))
            .unwrap_or_default(),
    ));
    let walls_raw: Vec<String> = series.walls.iter().map(|v| format!("{v:.0}")).collect();
    let rss_raw: Vec<String> = series.rss.iter().map(|v| format!("{v:.0}")).collect();
    raw_entries.push(format!(
        "    {{\"series\": \"{key}\", \"samples_ns\": [{}], \"maxrss_kib\": [{}]}}",
        walls_raw.join(", "),
        rss_raw.join(", "),
    ));
}

fn cmd_measure(engines: &BTreeMap<String, Engine>, selected: &[String]) -> io::Result<()> {
    let vendor = bench_dir().join("vendor");
    let workloads_dir = bench_dir().join("workloads");
    let env = capture_env();

    // Metadatos de motores: nombre → (familia, ref, sha, tamaño binario, artefactos)
    let mut engine_meta: BTreeMap<String, EngineMeta> = BTreeMap::new();
    for (name, engine) in engines {
        let mut sha = if engine.build == "cargo" {
            "workspace".to_string()
        } else {
            git_head(&vendor.join(name).join("src"))
        };
        let provenance =
            fs::read_to_string(vendor.join(name).join("PROVENANCE.txt")).unwrap_or_default();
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
        engine_meta.insert(
            name.to_string(),
            EngineMeta {
                family: engine.family.clone(),
                reference: engine.reference.clone(),
                sha,
                binary_size: size,
                artifacts: extras,
            },
        );
    }

    let mut raw_entries: Vec<String> = Vec::new();
    let mut summary_json: Vec<String> = Vec::new();
    let mut rows: BTreeMap<String, RowSummary> = BTreeMap::new();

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
            let source = workloads_dir.join(format!("{workload}.js"));
            if !source.exists() {
                continue;
            }
            let binary = engine_binary(name, engine);
            let argv: Vec<String> = if engine.build == "cargo" {
                vec![
                    binary.to_string_lossy().to_string(),
                    "run".to_string(),
                    source.to_string_lossy().to_string(),
                ]
            } else {
                vec![
                    binary.to_string_lossy().to_string(),
                    source.to_string_lossy().to_string(),
                ]
            };
            let is_cold = matches!(workload, "startup" | "negu-suma");
            let runs = if is_cold {
                COLD_START_RUNS
            } else {
                WORKLOAD_RUNS
            };
            log(&format!("{name} × {workload} (fuente): {runs} ejecuciones"));
            let series = measure_series(&argv, runs, is_cold);
            push_entry(
                &mut rows,
                &mut summary_json,
                &mut raw_entries,
                &format!("{name}/{workload}"),
                &series,
                None,
            );

            if !engine.has_bytecode_pipeline() || engine.build == "cargo" {
                continue;
            }
            let bc_dir = std::env::temp_dir().join(format!("negu-lab-bc-{}", std::process::id()));
            fs::create_dir_all(&bc_dir)?;
            let artifact = bc_dir.join(format!("{name}-{workload}.{}", engine.bc_ext));
            let compiled = compile_bytecode(engine, &vendor, name, &source, &artifact);
            let Some((compile_ns, artifact_bytes)) = compiled else {
                log(&format!(
                    "{name} × {workload}: compilación de bytecode fallida, se omite"
                ));
                continue;
            };
            log(&format!(
                "{name} × {workload}@{}: {runs} ejecuciones (compilación {}, artefacto {} B)",
                engine.bc_ext,
                fmt_ns(compile_ns),
                artifact_bytes,
            ));
            let bc_argv = bytecode_argv(engine, &vendor, name, &artifact);
            let series_bc = measure_series(&bc_argv, runs, is_cold);
            push_entry(
                &mut rows,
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

    // Documentos de salida
    let stamp = utc_timestamp().replace(['-', ':'], "") + "_" + &env.hostname;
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
        .map(|(k, v)| format!("\"{k}\": \"{}\"", json_escape(v)))
        .collect();
    let _ = write!(
        environment_json,
        "{}}},\n  \"engines\": {{",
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
        let provenance =
            fs::read_to_string(vendor.join(name).join("PROVENANCE.txt")).unwrap_or_default();
        let provenance_json = if provenance.is_empty() {
            String::new()
        } else {
            format!(", \"provenance\": \"{}\"", json_escape(&provenance))
        };
        engine_jsons.push(format!(
            "    \"{name}\": {{\"family\": \"{}\", \"ref\": \"{}\", \
             \"resolved_commit\": \"{}\", \"binary_size_bytes\": {}{extras_json}{provenance_json}}}",
            meta.family, meta.reference, meta.sha, meta.binary_size
        ));
    }
    let _ = writeln!(environment_json, "{}}}\n}}", engine_jsons.join(",\n"));
    fs::write(out_dir.join("environment.json"), environment_json)?;

    fs::write(
        out_dir.join("raw.json"),
        format!("[\n{}\n]\n", raw_entries.join(",\n")),
    )?;
    fs::write(
        out_dir.join("summary.json"),
        format!("{{\n{}\n}}\n", summary_json.join(",\n")),
    )?;

    let env_md = format!(
        "- Fecha UTC: {}\n- Host: {} ({} núcleos), {}, kernel {}, {}\n\
         - Toolchain: {} / {} / {}\n- Flags: {}",
        env.timestamp,
        env.cpu,
        env.cores,
        env.os_desc,
        env.kernel,
        env.machine,
        env.toolchain
            .iter()
            .find(|(k, _)| k == "gcc")
            .map(|(_, v)| v.as_str())
            .unwrap_or("?"),
        env.toolchain
            .iter()
            .find(|(k, _)| k == "rustc")
            .map(|(_, v)| v.as_str())
            .unwrap_or("?"),
        env.toolchain
            .iter()
            .find(|(k, _)| k == "cmake")
            .map(|(_, v)| v.as_str())
            .unwrap_or("?"),
        env.toolchain
            .iter()
            .find(|(k, _)| k == "build_type")
            .map(|(_, v)| v.as_str())
            .unwrap_or("?"),
    );
    report::write_markdown(
        &out_dir.join("report.md"),
        &env_md,
        &engine_meta,
        &rows,
        &source_sizes,
    )?;
    let bc_tmp = std::env::temp_dir().join(format!("negu-lab-bc-{}", std::process::id()));
    let _ = fs::remove_dir_all(&bc_tmp);
    log(&format!("resultados en {}", out_dir.display()));
    Ok(())
}

// ---------------------------------------------------------------- report

fn cmd_report(args: &[String]) -> io::Result<()> {
    let dir = args
        .first()
        .ok_or_else(|| io::Error::other("uso: negu-lab report <directorio-de-resultados>"))?;
    log(&format!(
        "la regeneración de reportes lee environment/summary JSON; \
         por ahora usar measure de nuevo si el formato cambió (dir: {dir})"
    ));
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!(
            "negu-lab — laboratorio comparativo (Fase 0)\n\
             uso: negu-lab <setup|measure|report> [motores...]\n\
             sin motores: todos los del manifiesto"
        );
        return Ok(());
    };
    let engines = manifest::load(&bench_dir().join("engines.toml"))
        .map_err(|e| io::Error::other(e.to_string()))?;
    match command.as_str() {
        "setup" => cmd_setup(&engines, &args[1..]),
        "measure" => cmd_measure(&engines, &args[1..]),
        "report" => cmd_report(&args[1..]),
        other => Err(io::Error::other(format!("subcomando desconocido: {other}"))),
    }
}
