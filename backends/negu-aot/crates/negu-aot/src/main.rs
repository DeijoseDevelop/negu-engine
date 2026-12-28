use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use negu_aot::{AotBackend, BuildOptions, OptLevel, build_native};

const USAGE: &str = "\
Uso:
  negu-aot build <archivo.js|archivo.nbc> [-o <salida>] [--backend <cranelift|llvm>] [--opt <0|2|3|z>] [--emit-ir <ruta>] [--emit-obj <ruta>] [--rt-lib <libnegu_aot_rt.a>] [--report-json <ruta>] [--gc-sections]
";

fn parse_backend(raw: &str) -> Result<AotBackend, String> {
    match raw {
        "cranelift" => Ok(AotBackend::Cranelift),
        "llvm" => Ok(AotBackend::Llvm),
        other => Err(format!(
            "backend desconocido: {other} (esperado: cranelift|llvm)"
        )),
    }
}

fn default_backend() -> AotBackend {
    // ADR-0034: LLVM (`clang -x ir`) lidera ejecución, tamaño de `.o`/binario
    // y cero dependencias Rust; `--backend cranelift` sigue disponible para
    // compilación ~6x más rápida en bundles grandes o entornos sin `clang`.
    AotBackend::Llvm
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        print!("{USAGE}");
        return Ok(());
    }
    if args[0] != "build" {
        return Err(format!("subcomando desconocido: {}\n{USAGE}", args[0]));
    }
    let input = PathBuf::from(
        args.get(1)
            .ok_or_else(|| format!("falta archivo de entrada\n{USAGE}"))?,
    );
    let mut output: Option<PathBuf> = None;
    let mut backend = default_backend();
    let mut opt = OptLevel::O2;
    let mut emit_ir = None;
    let mut emit_obj = None;
    let mut rt_lib = None;
    let mut report_json = None;
    let mut gc_sections = false;

    let mut i = 2usize;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                output = Some(PathBuf::from(args.get(i + 1).ok_or("falta ruta para -o")?));
                i += 2;
            }
            "--backend" => {
                backend = parse_backend(args.get(i + 1).ok_or("falta valor para --backend")?)?;
                i += 2;
            }
            "--opt" => {
                opt = OptLevel::parse(args.get(i + 1).ok_or("falta valor para --opt")?)?;
                i += 2;
            }
            "--emit-ir" => {
                emit_ir = Some(PathBuf::from(
                    args.get(i + 1).ok_or("falta ruta para --emit-ir")?,
                ));
                i += 2;
            }
            "--emit-obj" => {
                emit_obj = Some(PathBuf::from(
                    args.get(i + 1).ok_or("falta ruta para --emit-obj")?,
                ));
                i += 2;
            }
            "--rt-lib" => {
                rt_lib = Some(PathBuf::from(
                    args.get(i + 1).ok_or("falta ruta para --rt-lib")?,
                ));
                i += 2;
            }
            "--report-json" => {
                report_json = Some(PathBuf::from(
                    args.get(i + 1).ok_or("falta ruta para --report-json")?,
                ));
                i += 2;
            }
            "--gc-sections" => {
                gc_sections = true;
                i += 1;
            }
            other => return Err(format!("opción desconocida: {other}\n{USAGE}")),
        }
    }

    let output = output.unwrap_or_else(|| {
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("negu_out");
        let mut p = PathBuf::from(stem);
        if cfg!(windows) {
            p.set_extension("exe");
        }
        p
    });

    let report = build_native(&BuildOptions {
        input,
        output,
        backend,
        opt,
        emit_ir,
        emit_obj,
        rt_lib,
        gc_sections,
    })?;
    if let Some(path) = report_json {
        let json = report.to_json(backend, opt, gc_sections);
        std::fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    eprintln!(
        "[negu-aot] generado {} ({}/{}, fallback={}) obj={}B nbc={}B",
        report.output.display(),
        report.native_fns,
        report.total_fns,
        report.fallback_fns,
        report.object_bytes,
        report.nbc_bytes
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}
