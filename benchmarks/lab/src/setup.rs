//! Clonación y compilación reproducible de los motores fijados.
//! Idempotente: reutiliza builds presentes, pero verifica referencias y
//! recompila helpers/motores si cambiaron sus fuentes o banderas.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::manifest::Engine;
use crate::measure;

pub const MQUICKJS_FLAGS: &str =
    "-Wall -O3 -DNDEBUG -MMD -D_GNU_SOURCE -fno-math-errno -fno-trapping-math";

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

fn git_tag_commit(src: &Path, tag: &str) -> String {
    let spec = format!("{tag}^{{commit}}");
    Command::new("git")
        .args(["rev-parse", "--verify", &spec])
        .current_dir(src)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn clone_or_verify(name: &str, engine: &Engine, vendor: &Path) -> io::Result<String> {
    let src = vendor.join(name).join("src");
    let src_str = src
        .to_str()
        .ok_or_else(|| io::Error::other("ruta de fuente no UTF-8"))?;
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
                    src_str,
                ],
                None,
            )?;
        } else {
            run(
                &["git", "clone", "--depth", "1", &engine.repo, src_str],
                None,
            )?;
            // Si el commit fijado ya no es HEAD de la rama por defecto, lo
            // descargamos explícitamente antes de verificar.
            if engine.ref_type == "commit" && git_head(&src) != engine.reference {
                run(
                    &["git", "fetch", "--depth", "1", "origin", &engine.reference],
                    Some(&src),
                )?;
                run(&["git", "checkout", "--detach", "FETCH_HEAD"], Some(&src))?;
            }
        }
    }
    let sha = git_head(&src);
    if engine.ref_type == "commit" && sha != engine.reference {
        return Err(io::Error::other(format!(
            "{name}: la referencia fijada {} no coincide con HEAD {}; \
             actualizar vendor/ o regenerar la línea base con el nuevo commit",
            engine.reference, sha
        )));
    }
    if engine.ref_type == "tag" {
        let tag_sha = git_tag_commit(&src, &engine.reference);
        if tag_sha.is_empty() || tag_sha != sha {
            return Err(io::Error::other(format!(
                "{name}: el tag fijado {} no coincide con HEAD ({sha}); \
                 borrar vendor/{name} y repetir setup",
                engine.reference
            )));
        }
    }
    Ok(sha)
}

/// CMake fijado del laboratorio. Ciertos builds de referencia (p. ej. Hermes
/// clásico v0.13.0) exigen políticas eliminadas en cmake 4.x; se usa cmake
/// 3.31.8 vendored verificado por SHA-256 para todos los builds cmake
/// (uniformidad de toolchain, sección 21).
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

fn is_newer(src: &Path, dst: &Path) -> bool {
    let Ok(src_t) = src.metadata().and_then(|m| m.modified()) else {
        return true;
    };
    let Ok(dst_t) = dst.metadata().and_then(|m| m.modified()) else {
        return true;
    };
    src_t > dst_t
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

fn build_make_mquickjs(vendor: &Path, src: &Path) -> io::Result<()> {
    let marker = vendor.join("mquickjs").join(".negu-build-flags");
    let current_flags = format!("CONFIG_SMALL= CFLAGS={MQUICKJS_FLAGS} LDFLAGS=");
    let previous = fs::read_to_string(&marker).unwrap_or_default();
    let src_str = src.to_str().expect("utf-8");
    if previous.trim() != current_flags {
        log("mquickjs: banderas cambiadas, ejecutando make clean");
        let _ = run(&["make", "-C", src_str, "clean"], None);
    }
    let cflags_arg = format!("CFLAGS={MQUICKJS_FLAGS}");
    run(
        &[
            "nice",
            "-n",
            "19",
            "make",
            "-C",
            src_str,
            "-j",
            &jobs(),
            "CONFIG_SMALL=",
            &cflags_arg,
            "LDFLAGS=",
        ],
        None,
    )?;
    fs::write(&marker, format!("{current_flags}\n"))
}

pub fn build_engine(
    name: &str,
    engine: &Engine,
    vendor: &Path,
    workspace_root: &Path,
) -> io::Result<String> {
    let rss_src = workspace_root.join("benchmarks/loaders/rss-run.c");
    let rss_out = vendor.join("tools/rss-run");
    measure::ensure_rss_shim(&rss_src, &rss_out)?;

    if engine.build == "cargo" {
        run(
            &[
                "cargo",
                "build",
                "--release",
                "--locked",
                "--target-dir",
                "target",
                "-p",
                "negu-cli",
            ],
            Some(workspace_root),
        )?;
        return Ok(git_head(workspace_root));
    }
    if engine.build == "local-c" {
        if name == "jsc" || name == "jsc-jitless" {
            let out = vendor.join("tools/jsc-run");
            let src = workspace_root.join("benchmarks/loaders/jsc-run.c");
            if !out.exists() || is_newer(&src, &out) {
                build_jsc_run(&src, &out)?;
            }
            return Ok(engine.reference.clone());
        }
        if name == "v8-node" || name == "v8-node-jitless" {
            let out = vendor.join("tools/v8-node-run");
            let src = workspace_root.join("benchmarks/loaders/v8-node-run.c");
            let preload = workspace_root.join("benchmarks/loaders/v8-node-preload.cjs");
            if !out.exists() || is_newer(&src, &out) {
                build_v8_node_run(&src, &preload, &out)?;
            }
            return Ok(engine.reference.clone());
        }
        return Err(io::Error::other(format!("local-c desconocido: {name}")));
    }
    if engine.build == "prebuilt" {
        let provenance = vendor.join(name).join("PROVENANCE.txt");
        let text = fs::read_to_string(&provenance).map_err(|_| {
            io::Error::other(format!(
                "{name}: falta {}; importa el binario precompilado siguiendo \
                 benchmarks/README.md antes de medir",
                provenance.display()
            ))
        })?;
        let sha = text
            .lines()
            .find_map(|l| l.strip_prefix("commit: "))
            .map(|s| s.trim().to_string())
            .ok_or_else(|| {
                io::Error::other(format!(
                    "{name}: {} sin línea 'commit: <sha>'",
                    provenance.display()
                ))
            })?;
        if !engine.reference.is_empty() && sha != engine.reference {
            return Err(io::Error::other(format!(
                "{name}: PROVENANCE.txt commit ({sha}) no coincide con engines.toml ({})",
                engine.reference
            )));
        }
        return Ok(sha);
    }
    let sha = clone_or_verify(name, engine, vendor)?;
    let src = vendor.join(name).join("src");
    match engine.build.as_str() {
        "cargo-ext" => run(
            &["cargo", "build", "--locked", "--release", "-p", "boa_cli"],
            Some(&src),
        )?,
        "make-xs" => {
            let root = src.canonicalize()?;
            let env = format!("MODDABLE={}", root.display());
            run(
                &["make", "-f", "xst.mk", "GOAL=release", &env, "-j", &jobs()],
                Some(&root.join("xs/makefiles/lin")),
            )?;
        }
        "cmake" => {
            let cmake = bootstrap_cmake(vendor)?;
            build_cmake(name, &src, &cmake)?;
        }
        "cmake-jerry" => {
            let cmake = bootstrap_cmake(vendor)?;
            build_cmake_jerry(&src, &cmake)?;
        }
        "auto" => {
            if src.join("CMakeLists.txt").exists() {
                let cmake = bootstrap_cmake(vendor)?;
                build_cmake(name, &src, &cmake)?;
            } else if name == "mquickjs" {
                build_make_mquickjs(vendor, &src)?;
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
    if name == "xs" {
        build_xs_xsc(vendor)?;
        build_xs_bcrun(vendor, workspace_root)?;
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

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    false
}

/// Compila el cargador embebido de bytecode (benchmarks/loaders/qjs-bcrun.c)
/// contra libqjs.a con `-O3 -DNDEBUG`, reconstruyéndolo si cambian la fuente
/// o la biblioteca estática.
fn build_qjs_bcrun(vendor: &Path, workspace_root: &Path) -> io::Result<()> {
    let qjs_dir = vendor.join("quickjs-ng");
    let build = qjs_dir.join("build");
    let out = build.join("qjs-bcrun");
    let loader = workspace_root
        .join("benchmarks")
        .join("loaders")
        .join("qjs-bcrun.c");
    let libqjs = build.join("libqjs.a");
    if out.exists() && !is_newer(&loader, &out) && !is_newer(&libqjs, &out) {
        return Ok(());
    }
    run(
        &[
            "gcc",
            "-O3",
            "-DNDEBUG",
            "-Wall",
            "-Wextra",
            "-o",
            out.to_str().expect("utf-8"),
            loader.to_str().expect("utf-8"),
            "-I",
            qjs_dir.join("src").to_str().expect("utf-8"),
            libqjs.to_str().expect("utf-8"),
            build.join("libqjs-libc.a").to_str().expect("utf-8"),
            "-lm",
            "-lpthread",
            "-ldl",
        ],
        None,
    )
}

fn build_jsc_run(src: &Path, out: &Path) -> io::Result<()> {
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "javascriptcoregtk-4.1"])
        .output()?;
    if !flags.status.success() {
        return Err(io::Error::other(
            "pkg-config javascriptcoregtk-4.1 no disponible",
        ));
    }
    let flags_str = String::from_utf8_lossy(&flags.stdout);
    let mut cmd = Command::new("gcc");
    cmd.args(["-O3", "-DNDEBUG", "-Wall", "-Wextra", "-o"])
        .arg(out)
        .arg(src);
    for tok in flags_str.split_whitespace() {
        cmd.arg(tok);
    }
    let status = cmd.status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "falló compilación de jsc-run ({status})"
        )));
    }
    Ok(())
}

fn build_xs_xsc(vendor: &Path) -> io::Result<()> {
    let xs_root = vendor.join("xs/src").canonicalize()?;
    let out_dir = xs_root.join("build/bin/lin/release");
    fs::create_dir_all(&out_dir)?;
    let out = out_dir.join("xsc");
    let src_dir = xs_root.join("xs/sources");
    let tools_dir = xs_root.join("xs/tools");
    let mut cmd = Command::new("gcc");
    cmd.args([
        "-O3",
        "-DNDEBUG",
        "-fno-common",
        "-DmxCompile=1",
        "-Dmx32bitID=1",
        "-DmxKeysGarbageCollection=1",
        "-DmxCESU8=1",
        "-DmxExplicitResourceManagement=1",
        "-DmxImmutableArrayBuffers=1",
        "-DmxModuleStuff=1",
        "-DmxNative=0",
        "-Wno-misleading-indentation",
        "-Wno-implicit-fallthrough",
        "-o",
    ])
    .arg(&out)
    .arg(format!("-I{}", xs_root.join("xs/includes").display()))
    .arg(format!("-I{}", xs_root.join("xs/platforms").display()))
    .arg(format!("-I{}", src_dir.display()))
    .arg(format!("-I{}", tools_dir.display()));
    for name in [
        "xsBigInt.c",
        "xsCode.c",
        "xsCommon.c",
        "xsdtoa.c",
        "xsLexical.c",
        "xsre.c",
        "xsScope.c",
        "xsScript.c",
        "xsSourceMap.c",
        "xsSyntaxical.c",
        "xsTree.c",
    ] {
        cmd.arg(src_dir.join(name));
    }
    cmd.arg(tools_dir.join("xsc.c"))
        .args(["-lm", "-ldl", "-latomic", "-lpthread"]);
    let status = cmd.status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "falló compilación de xsc ({status})"
        )));
    }
    Ok(())
}

fn build_xs_bcrun(vendor: &Path, workspace_root: &Path) -> io::Result<()> {
    let xs_root = vendor.join("xs/src").canonicalize()?;
    let tmp_dir = xs_root.join("build/tmp/lin/release/xst");
    let out = xs_root.join("build/bin/lin/release/xs-bcrun");
    let loader = workspace_root.join("benchmarks/loaders/xs-bcrun.c");
    let mut cmd = Command::new("gcc");
    cmd.args([
        "-O3",
        "-DNDEBUG",
        "-fno-common",
        "-DINCLUDE_XSPLATFORM",
        "-DXSPLATFORM=\"xst.h\"",
        "-DmxDebug=1",
        "-DmxNoConsole=1",
        "-DmxProfile=1",
        "-DmxStringInfoCacheLength=4",
        "-DmxMultipleThreads=1",
        "-o",
    ])
    .arg(&out)
    .arg(&loader)
    .arg(format!("-I{}", xs_root.join("xs/includes").display()))
    .arg(format!("-I{}", xs_root.join("xs/platforms").display()))
    .arg(format!("-I{}", xs_root.join("xs/sources").display()))
    .arg(format!("-I{}", xs_root.join("xs/tools").display()))
    .arg(format!("-I{}", xs_root.join("xs/tools/fdlibm").display()))
    .arg(format!("-I{}", xs_root.join("xs/tools/yaml").display()))
    .arg(format!("-I{}", tmp_dir.display()));
    for entry in fs::read_dir(&tmp_dir)? {
        let p = entry?.path();
        if p.extension().and_then(|s| s.to_str()) != Some("o") {
            continue;
        }
        let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if matches!(
            fname,
            "xst.o" | "xst262.o" | "xstBundle.o" | "xstCoverage.o" | "xstFuzz.o"
        ) {
            continue;
        }
        cmd.arg(p);
    }
    cmd.args(["-ldl", "-lm", "-lpthread", "-latomic"]);
    let status = cmd.status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "falló compilación de xs-bcrun ({status})"
        )));
    }
    Ok(())
}

fn build_v8_node_run(src: &Path, preload: &Path, out: &Path) -> io::Result<()> {
    let preload_abs = preload.canonicalize()?;
    let define = format!("-DV8_NODE_PRELOAD_PATH=\"{}\"", preload_abs.display());
    let status = Command::new("gcc")
        .args(["-O3", "-DNDEBUG", "-Wall", "-Wextra", &define, "-o"])
        .arg(out)
        .arg(src)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "falló compilación de v8-node-run ({status})"
        )));
    }
    Ok(())
}

fn build_cmake_jerry(src: &Path, cmake: &Path) -> io::Result<()> {
    let build = src.parent().expect("vendor/jerryscript/src").join("build");
    if !build.join("build.ninja").exists() {
        let cmake_bin = cmake.to_str().expect("utf-8").to_string();
        run(
            &[
                &cmake_bin,
                "-S",
                src.to_str().expect("utf-8"),
                "-B",
                build.to_str().expect("utf-8"),
                "-G",
                "Ninja",
                "-DCMAKE_BUILD_TYPE=Release",
                "-DJERRY_SNAPSHOT_SAVE=ON",
                "-DJERRY_SNAPSHOT_EXEC=ON",
                "-DJERRY_CMDLINE=ON",
                "-DJERRY_CMDLINE_SNAPSHOT=ON",
                "-DJERRY_ERROR_MESSAGES=ON",
                "-DJERRY_PROFILE=es.next",
                "-DJERRY_CPOINTER_32_BIT=ON",
                "-DJERRY_GLOBAL_HEAP_SIZE=65536",
                "-DCMAKE_C_FLAGS=-O3 -DNDEBUG -Wno-unterminated-string-initialization",
            ],
            None,
        )?;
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
