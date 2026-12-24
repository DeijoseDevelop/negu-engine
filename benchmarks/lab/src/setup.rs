//! Clonación y compilación reproducible de los motores fijados.
//! Idempotente: no recompila builds presentes (borrar vendor/ para reiniciar).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::manifest::Engine;

pub fn log(message: &str) {
    println!("[lab] {message}");
    use std::io::Write;
    let _ = io::stdout().flush();
}

pub fn run(cmd: &[&str], cwd: Option<&Path>) -> io::Result<()> {
    log(&format!("+ {}", cmd.join(" ")));
    let status = Command::new(cmd[0])
        .args(&cmd[1..])
        .current_dir(cwd.unwrap_or(Path::new(".")))
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("falló {} con {status}", cmd[0])))
    }
}

pub fn git_head(src: &Path) -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(src)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn clone_or_verify(name: &str, engine: &Engine, vendor: &Path) -> io::Result<String> {
    let src = vendor.join(name).join("src");
    if src.exists() {
        log(&format!(
            "{name}: fuentes ya presentes, verificando referencia"
        ));
    } else {
        fs::create_dir_all(src.parent().expect("vendor/<nombre>"))?;
        if engine.ref_type == "tag" {
            run(
                &[
                    "git",
                    "clone",
                    "--depth",
                    "1",
                    "--branch",
                    &engine.reference,
                    &engine.repo,
                    src.to_str().expect("ruta utf-8"),
                ],
                None,
            )?;
        } else {
            run(
                &[
                    "git",
                    "clone",
                    "--depth",
                    "1",
                    &engine.repo,
                    src.to_str().expect("ruta utf-8"),
                ],
                None,
            )?;
        }
    }
    let sha = git_head(&src);
    if engine.ref_type == "commit" && sha != engine.reference {
        return Err(io::Error::other(format!(
            "{name}: la referencia fijada {:.12} no coincide con HEAD {:.12}; \
             el upstream se movió, clonar el commit exacto manualmente o \
             actualizar engines.toml con una nueva línea base",
            engine.reference, sha
        )));
    }
    Ok(sha)
}

/// CMake fijado del laboratorio. Hermes v0.13.0 exige comportamientos que
/// cmake 4.x eliminó; en lugar de parchear fuentes ajenas fijadas, el
/// laboratorio usa un cmake 3.31.8 vendored verificado por SHA-256 para
/// TODOS los builds cmake (uniformidad de toolchain, sección 21).
pub const CMAKE_VERSION: &str = "3.31.8";
const CMAKE_SHA256: &str = "630615d8e98ac33eba7fbe472626dff5c899c85af3c024585ae109166a6909d0";

pub fn bootstrap_cmake(vendor: &Path) -> io::Result<PathBuf> {
    let tools = vendor.join("tools");
    let binary = tools
        .join(format!("cmake-{CMAKE_VERSION}-linux-x86_64"))
        .join("bin")
        .join("cmake");
    if binary.exists() {
        return Ok(binary);
    }
    fs::create_dir_all(&tools)?;
    let tarball = tools.join("cmake.tar.gz");
    let url = format!(
        "https://github.com/Kitware/CMake/releases/download/v{CMAKE_VERSION}/cmake-{CMAKE_VERSION}-linux-x86_64.tar.gz"
    );
    log("descargando cmake fijado del laboratorio");
    run(
        &[
            "curl",
            "-fsSL",
            "-o",
            tarball.to_str().expect("utf-8"),
            &url,
        ],
        None,
    )?;

    let output = Command::new("sha256sum").arg(&tarball).output()?;
    let actual = String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string();
    if actual != CMAKE_SHA256 {
        let _ = fs::remove_file(&tarball);
        return Err(io::Error::other(format!(
            "SHA-256 de cmake no coincide: {actual} (esperado {CMAKE_SHA256}); \
             posible corrupción o sustitución de la descarga, tarball eliminado"
        )));
    }
    run(
        &["tar", "-xzf", tarball.to_str().expect("utf-8")],
        Some(&tools),
    )?;
    let _ = fs::remove_file(&tarball);
    if !binary.exists() {
        return Err(io::Error::other("cmake extraído pero binario ausente"));
    }
    Ok(binary)
}

/// Paralelismo limitado y prioridad baja: las referencias se compilan en
/// estaciones de trabajo en uso, no en runners dedicados. NEGU_LAB_JOBS
/// permite forzar otro límite.
fn jobs() -> String {
    std::env::var("NEGU_LAB_JOBS").unwrap_or_else(|_| {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        (cores / 2).max(2).to_string()
    })
}

fn build_cmake(name: &str, src: &Path, cmake: &Path) -> io::Result<()> {
    let build = src.parent().expect("vendor/<nombre>/src").join("build");
    if build.join("build.ninja").exists() {
        log(&format!(
            "{name}: build presente, recompilando incrementalmente"
        ));
    } else {
        let cmake_bin = cmake.to_str().expect("utf-8").to_string();
        let configure = |extra: &[&str]| {
            let mut cmd = vec![
                cmake_bin.as_str(),
                "-S",
                src.to_str().expect("utf-8"),
                "-B",
                build.to_str().expect("utf-8"),
                "-G",
                "Ninja",
                "-DCMAKE_BUILD_TYPE=Release",
            ];
            cmd.extend_from_slice(extra);
            run(&cmd, None)
        };
        if configure(&[]).is_err() {
            if name != "hermes" {
                return Err(io::Error::other(format!(
                    "{name}: configuración cmake fallida"
                )));
            }
            log("hermes: configuración fallida; reintentando sin Intl");
            let _ = fs::remove_dir_all(&build);
            configure(&["-DHERMES_ENABLE_INTL=OFF"])?;
        }
    }
    run(
        &[
            "nice",
            "-n",
            "19",
            "ninja",
            "-C",
            build.to_str().expect("utf-8"),
            "-j",
            &jobs(),
        ],
        None,
    )
}

pub fn build_engine(
    name: &str,
    engine: &Engine,
    vendor: &Path,
    workspace_root: &Path,
) -> io::Result<String> {
    if engine.build == "cargo" {
        run(
            &["cargo", "build", "--release", "-p", "negu-cli"],
            Some(workspace_root),
        )?;
        return Ok("workspace".to_string());
    }
    if engine.build == "prebuilt" {
        // Binario importado manualmente (ver benchmarks/README.md): no se
        // clona ni compila; se exige provenance completo como guardia del
        // protocolo y el sha sale de ahí, no del clon.
        let provenance = vendor.join(name).join("PROVENANCE.txt");
        let text = fs::read_to_string(&provenance).map_err(|_| {
            io::Error::other(format!(
                "{name}: falta {}; importa el binario precompilado siguiendo \
                 benchmarks/README.md antes de medir",
                provenance.display()
            ))
        })?;
        return text
            .lines()
            .find_map(|l| l.strip_prefix("commit: "))
            .map(|s| s.trim().to_string())
            .ok_or_else(|| {
                io::Error::other(format!(
                    "{name}: {} sin línea 'commit: <sha>'",
                    provenance.display()
                ))
            });
    }
    let sha = clone_or_verify(name, engine, vendor)?;
    let src = vendor.join(name).join("src");
    match engine.build.as_str() {
        "cmake" => {
            let cmake = bootstrap_cmake(vendor)?;
            build_cmake(name, &src, &cmake)?;
        }
        "auto" => {
            if src.join("CMakeLists.txt").exists() {
                let cmake = bootstrap_cmake(vendor)?;
                build_cmake(name, &src, &cmake)?;
            } else {
                run(
                    &[
                        "nice",
                        "-n",
                        "19",
                        "make",
                        "-C",
                        src.to_str().expect("utf-8"),
                        "-j",
                        &jobs(),
                    ],
                    None,
                )?;
            }
        }
        other => return Err(io::Error::other(format!("build desconocido: {other}"))),
    }
    if name == "quickjs-ng" {
        build_qjs_bcrun(vendor, workspace_root)?;
    }
    Ok(sha)
}

pub fn find_executables(dir: &Path, limit: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if found.len() >= limit {
            break;
        }
        if let Ok(entries) = fs::read_dir(&current) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if is_executable(&path) {
                    found.push(path);
                }
            }
        }
    }
    found
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Compila el cargador embebido de bytecode (benchmarks/loaders/qjs-bcrun.c)
/// contra libqjs.a: el CLI qjs no ejecuta bytecode crudo, y la medición de
/// la dimensión precompilada exige el mismo despliegue que un embed real.
fn build_qjs_bcrun(vendor: &Path, workspace_root: &Path) -> io::Result<()> {
    let qjs_dir = vendor.join("quickjs-ng");
    let out = qjs_dir.join("build").join("qjs-bcrun");
    if out.exists() {
        return Ok(());
    }
    let loader = workspace_root
        .join("benchmarks")
        .join("loaders")
        .join("qjs-bcrun.c");
    let build = qjs_dir.join("build");
    run(
        &[
            "gcc",
            "-O2",
            "-o",
            out.to_str().expect("utf-8"),
            loader.to_str().expect("utf-8"),
            "-I",
            qjs_dir.join("src").to_str().expect("utf-8"),
            build.join("libqjs.a").to_str().expect("utf-8"),
            build.join("libqjs-libc.a").to_str().expect("utf-8"),
            "-lm",
            "-lpthread",
            "-ldl",
        ],
        None,
    )
}
