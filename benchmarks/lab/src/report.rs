//! Generación del reporte markdown y utilidades de formato/JSON.
//! El JSON se emite a mano con escapado correcto para no arrastrar serde
//! (ADR-0002); los documentos generados son de estructura fija y conocida.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use crate::measure::Stats;

pub fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

pub fn fmt_ns(ns: f64) -> String {
    if ns >= 1e9 {
        format!("{:.3} s", ns / 1e9)
    } else if ns >= 1e6 {
        format!("{:.2} ms", ns / 1e6)
    } else {
        format!("{:.1} µs", ns / 1e3)
    }
}

pub fn fmt_kib(kib: f64) -> String {
    if kib >= 1024.0 {
        format!("{:.2} MiB", kib / 1024.0)
    } else {
        format!("{kib:.0} KiB")
    }
}

pub struct RowSummary {
    pub wall: Stats,
    pub rss: Stats,
    pub stdout: String,
    pub compile_ns: Option<f64>,
    pub artifact_bytes: Option<u64>,
}

pub struct EngineMeta {
    pub family: String,
    pub reference: String,
    pub sha: String,
    pub binary_size: u64,
    pub artifacts: Vec<(String, u64)>,
}

pub fn write_markdown(
    path: &Path,
    environment: &str,
    engine_meta: &BTreeMap<String, EngineMeta>,
    summary: &BTreeMap<String, RowSummary>,
    source_sizes: &BTreeMap<String, u64>,
) -> io::Result<()> {
    let mut out = String::from("# Línea base del laboratorio — Negu Engine Fase 0\n\n");
    let _ = writeln!(out, "{environment}\n");

    out.push_str("## Referencias fijadas y tamaños de artefacto\n\n");
    out.push_str("| Motor | Familia | Referencia | Commit resuelto | Binario CLI | Artefactos |\n");
    out.push_str("|---|---|---|---|---|---|\n");
    for (name, meta) in engine_meta {
        let size_txt = if meta.binary_size > 0 {
            format!("{:.0} KiB", meta.binary_size as f64 / 1024.0)
        } else {
            "—".to_string()
        };
        let extras_txt = if meta.artifacts.is_empty() {
            "—".to_string()
        } else {
            meta.artifacts
                .iter()
                .map(|(n, s)| format!("{n}: {:.0} KiB", *s as f64 / 1024.0))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            out,
            "| {name} | {} | {} | {} | {size_txt} | {extras_txt} |",
            meta.family,
            meta.reference,
            &meta.sha[..meta.sha.len().min(12)]
        );
    }

    out.push_str("\n## Ejecución (proceso completo; incluye arranque)\n\n");
    out.push_str("| Motor × carga | Mediana | p95 | p99 | Pico RSS (mediana) | Salida |\n");
    out.push_str("|---|---|---|---|---|---|\n");
    for (key, row) in summary {
        let _ = writeln!(
            out,
            "| {key} | {} | {} | {} | {} | `{}` |",
            fmt_ns(row.wall.median),
            fmt_ns(row.wall.p95),
            fmt_ns(row.wall.p99),
            fmt_kib(row.rss.median),
            row.stdout
        );
    }

    // Coste marginal (metodología de baseline sustraído): cada serie menos
    // la serie `startup` de su mismo motor y modo. Aproxima load+eval sin el
    // arranque del proceso/VM — la medida comparable al uso embebido real.
    out.push_str("\n## Coste marginal sobre startup (load+eval sin arranque de proceso)\n\n");
    out.push_str(
        "Cada serie menos la mediana de `startup` de su propio motor y modo.\n\
         Aproximación (resta de medianas, no mediana de restas) — la misma\n\
         metodología que usa la medición de referencia de Elur Universal.\n\n",
    );
    out.push_str("| Motor × carga | Marginal mediana | Marginal p95 |\n");
    out.push_str("|---|---|---|\n");
    for (key, row) in summary {
        let slash = match key.find('/') {
            Some(i) => i,
            None => continue,
        };
        let (engine, rest) = (&key[..slash], &key[slash + 1..]);
        let (workload, mode) = match rest.split_once('@') {
            Some((w, ext)) => (w, format!("@{ext}")),
            None => (rest, String::new()),
        };
        if workload == "startup" {
            continue;
        }
        let baseline_key = format!("{engine}/startup{mode}");
        let Some(baseline) = summary.get(&baseline_key) else {
            continue;
        };
        let marginal = row.wall.median - baseline.wall.median;
        let marginal_p95 = row.wall.p95 - baseline.wall.median;
        let _ = writeln!(
            out,
            "| {key} | {} | {} |",
            fmt_ns(marginal.max(0.0)),
            fmt_ns(marginal_p95.max(0.0))
        );
    }

    out.push_str("\n## Artefactos de bytecode precompilado\n\n");
    out.push_str(
        "| Motor × carga | Compilación (mediana de 3) | Artefacto | Ratio artefacto/fuente |\n",
    );
    out.push_str("|---|---|---|---|\n");
    let mut any_bc = false;
    for (key, row) in summary {
        let (Some(compile_ns), Some(artifact_bytes)) = (row.compile_ns, row.artifact_bytes) else {
            continue;
        };
        any_bc = true;
        let workload = key
            .split('/')
            .nth(1)
            .unwrap_or("")
            .split('@')
            .next()
            .unwrap_or("");
        let ratio = source_sizes
            .get(workload)
            .map(|s| format!("{:.2}×", artifact_bytes as f64 / *s as f64))
            .unwrap_or_else(|| "—".to_string());
        let _ = writeln!(
            out,
            "| {key} | {} | {} B | {ratio} |",
            fmt_ns(compile_ns),
            artifact_bytes
        );
    }
    if !any_bc {
        out.push_str("| — | — | — | — |\n");
    }

    out.push_str("\n## Validación cruzada de salidas\n\n");
    let mut groups: BTreeMap<String, Vec<(&String, &String)>> = BTreeMap::new();
    for (key, row) in summary {
        let workload = key
            .split('/')
            .nth(1)
            .unwrap_or("")
            .split('@')
            .next()
            .unwrap_or("");
        groups
            .entry(workload.to_string())
            .or_default()
            .push((key, &row.stdout));
    }
    for (workload, series) in &groups {
        let reference = series.first().map(|(_, s)| s.as_str()).unwrap_or("");
        let agrees = series
            .iter()
            .filter(|(_, s)| s.as_str() == reference)
            .count();
        if agrees == series.len() {
            let _ = writeln!(
                out,
                "- `{workload}`: consistente — {} series, salida idéntica en todos los motores y modos.",
                series.len()
            );
        } else {
            let _ = writeln!(
                out,
                "- `{workload}`: **DISCREPANCIA** — {}/{} series coinciden; revisar antes de comparar.",
                agrees,
                series.len()
            );
        }
    }

    out.push_str(
        "\nNotas de interpretación:\n\n\
         - Doble dimensión (protocolo sección 21): las series sin sufijo miden\n  \
         fuente contra fuente; las series `@hbc`/`@bc` miden precompilado contra\n  \
         precompilado. Nunca agregar cifras mezclando ambos modos.\n\
         - Las cifras de pared incluyen arranque de proceso, carga del artefacto\n  \
         y ejecución. La compilación a bytecode se mide aparte (tabla de artefactos)\n  \
         y no forma parte de la ejecución precompilada: en producción se compila\n  \
         en tiempo de build, no en el arranque.\n\
         - quickjs-ng ejecuta bytecode mediante `qjs-bcrun`, cargador mínimo\n  \
         construido sobre libqjs.a con la misma secuencia de API que qjs.c\n  \
         (`JS_ReadObject` + `JS_EvalFunction`, la secuencia que\n  \
         `js_std_eval_binary` realiza internamente en quickjs-libc); ver ADR-0003.\n\
         - `first_run` en summary.json captura el arranque con caché de disco fría.\n\
         - El tiempo de pared total incluye el arranque del proceso y la VM\n  \
         (piso observado: ~3.4 ms hermes, ~1.0 ms quickjs-ng, ~0.6 ms mquickjs),\n  \
         que domina las cargas cortas. En uso embebido real ese coste se paga\n  \
         una vez y se amortiza: para comparar throughput de motor usar la\n  \
         tabla de coste marginal, no el total.\n\
         - Negu solo ejecuta `negu-suma`; no es comparable con las cargas\n  \
         ECMAScript generales y no debe interpretarse como tal.\n\
         - Los datos crudos por ejecución están en raw.json; nunca publicar\n  \
         medias sin dispersión (protocolo sección 21).\n",
    );
    fs::write(path, out)
}
