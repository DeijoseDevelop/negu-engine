//! Generación del reporte markdown y utilidades de formato/JSON.
//! El JSON se emite a mano con escapado completo para no arrastrar serde
//! (ADR-0002 / ADR-0004).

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

pub fn fmt_signed_ns(ns: f64) -> String {
    if ns < 0.0 {
        format!("-{}", fmt_ns(-ns))
    } else {
        format!("+{}", fmt_ns(ns))
    }
}

pub fn fmt_kib(kib: f64) -> String {
    if kib >= 1024.0 {
        format!("{:.2} MiB", kib / 1024.0)
    } else {
        format!("{kib:.0} KiB")
    }
}

pub fn short_sha(sha: &str) -> String {
    sha.chars().take(12).collect()
}

pub struct SectionSizes {
    pub text: u64,
    pub data: u64,
    pub bss: u64,
}

impl SectionSizes {
    pub fn total(&self) -> u64 {
        self.text + self.data + self.bss
    }
}

pub struct RowSummary {
    pub wall: Stats,
    pub rss: Stats,
    pub stdout: String,
    pub stdout_truncated: bool,
    pub stdout_invalid_utf8: bool,
    pub failures: usize,
    pub mismatch: bool,
    pub rss_masked_count: usize,
    pub parent_rss_max_kib: i64,
    pub compile_ns: Option<f64>,
    pub artifact_bytes: Option<u64>,
}

pub struct OmittedRow {
    pub key: String,
    pub reason: String,
}

pub struct EngineMeta {
    pub family: String,
    pub reference: String,
    pub sha: String,
    pub binary_size: u64,
    pub sections: Option<SectionSizes>,
    pub compiler: String,
    pub flags: String,
    pub linked_libs: Vec<String>,
    pub artifacts: Vec<(String, u64)>,
}

fn split_key(key: &str) -> (&str, &str, String) {
    let Some((engine, rest)) = key.split_once('/') else {
        return (key, "", String::new());
    };
    match rest.split_once('@') {
        Some((w, ext)) => (engine, w, format!("@{ext}")),
        None => (engine, rest, String::new()),
    }
}

pub fn render_markdown(
    environment: &str,
    engine_meta: &BTreeMap<String, EngineMeta>,
    summary: &BTreeMap<String, RowSummary>,
    omitted: &[OmittedRow],
    source_sizes: &BTreeMap<String, u64>,
) -> String {
    let mut out = String::from("# Línea base del laboratorio — Negu Engine Fase 0\n\n");
    let _ = writeln!(out, "{environment}\n");

    out.push_str("## Referencias fijadas, toolchain real y tamaños\n\n");
    out.push_str(
        "| Motor | Familia | Referencia | Commit | Archivo CLI | text+data+bss | Compilador / flags | Artefactos | Libs dinámicas |\n",
    );
    out.push_str("|---|---|---|---|---|---|---|---|---|\n");
    for (name, meta) in engine_meta {
        let size_txt = if meta.binary_size > 0 {
            format!("{:.0} KiB", meta.binary_size as f64 / 1024.0)
        } else {
            "—".to_string()
        };
        let sections_txt = match &meta.sections {
            Some(s) => format!(
                "{:.0} KiB ({}/{}/{})",
                s.total() as f64 / 1024.0,
                s.text,
                s.data,
                s.bss
            ),
            None => "—".to_string(),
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
        let libs_txt = if meta.linked_libs.is_empty() {
            "—".to_string()
        } else {
            meta.linked_libs.join(", ")
        };
        let _ = writeln!(
            out,
            "| {name} | {} | {} | {} | {size_txt} | {sections_txt} | {} / `{}` | {extras_txt} | {libs_txt} |",
            meta.family,
            meta.reference,
            short_sha(&meta.sha),
            meta.compiler,
            meta.flags,
        );
    }

    out.push_str("\n## Ejecución (proceso completo; incluye arranque)\n\n");
    out.push_str(
        "| Motor × carga | n | Mediana | stdev | p95 | p99 | Pico RSS (mediana) | Fallos | Salida |\n",
    );
    out.push_str("|---|---|---|---|---|---|---|---|---|\n");
    for (key, row) in summary {
        let rss_flag = if row.rss_masked_count > 0 { "*" } else { "" };
        let trunc_flag = if row.stdout_truncated { "…" } else { "" };
        let utf8_flag = if row.stdout_invalid_utf8 {
            " [utf8?]"
        } else {
            ""
        };
        let preview: String = row.stdout.chars().take(60).collect();
        let _ = writeln!(
            out,
            "| {key} | {} | {} | {} | {} | {} | {}{} | {} | `{}{}`{} |",
            row.wall.n,
            fmt_ns(row.wall.median),
            fmt_ns(row.wall.stdev),
            fmt_ns(row.wall.p95),
            fmt_ns(row.wall.p99),
            fmt_kib(row.rss.median),
            rss_flag,
            row.failures,
            preview,
            trunc_flag,
            utf8_flag,
        );
    }
    if summary.values().any(|r| r.rss_masked_count > 0) {
        let max_parent = summary
            .values()
            .map(|r| r.parent_rss_max_kib)
            .max()
            .unwrap_or(0);
        let _ = writeln!(
            out,
            "\n`*` Indica que al menos una muestra quedó en o por debajo del RSS propio del \
             lanzador `rss-run` (máximo observado: {}), por lo que podría estar enmascarada.",
            fmt_kib(max_parent as f64)
        );
    }

    if !omitted.is_empty() {
        out.push_str("\n## Series omitidas o fallidas\n\n");
        out.push_str("| Motor × carga | Motivo |\n");
        out.push_str("|---|---|\n");
        for item in omitted {
            let _ = writeln!(out, "| {} | `{}` |", item.key, item.reason);
        }
    }

    out.push_str("\n## Coste marginal sobre startup (referencia aproximada)\n\n");
    out.push_str(
        "Resta sin truncar de `mediana(carga) − mediana(startup)` por motor y modo.\n\
         No sustituye a una medición in-process: valores negativos o menores que el\n\
         `stdev` de `startup` se marcan explícitamente como **dentro del ruido**.\n\n",
    );
    out.push_str("| Motor × carga | Marginal mediana | Marginal p95 | stdev startup | Nota |\n");
    out.push_str("|---|---|---|---|---|\n");
    for (key, row) in summary {
        let (engine, workload, mode) = split_key(key);
        if workload.is_empty() || workload == "startup" {
            continue;
        }
        let baseline_key = format!("{engine}/startup{mode}");
        let Some(baseline) = summary.get(&baseline_key) else {
            continue;
        };
        let marginal = row.wall.median - baseline.wall.median;
        let marginal_p95 = row.wall.p95 - baseline.wall.median;
        let note = if marginal.abs() <= baseline.wall.stdev {
            "dentro del ruido"
        } else if marginal < 0.0 {
            "negativo (ruido/jitter)"
        } else {
            "—"
        };
        let _ = writeln!(
            out,
            "| {key} | {} | {} | {} | {note} |",
            fmt_signed_ns(marginal),
            fmt_signed_ns(marginal_p95),
            fmt_ns(baseline.wall.stdev),
        );
    }

    out.push_str("\n## Artefactos de bytecode precompilado\n\n");
    out.push_str(
        "| Motor × carga | Compilación (mediana de 5, 1 warmup) | Fuente | Artefacto | Ratio artefacto/fuente |\n",
    );
    out.push_str("|---|---|---|---|---|\n");
    let mut any_bc = false;
    for (key, row) in summary {
        let (Some(compile_ns), Some(artifact_bytes)) = (row.compile_ns, row.artifact_bytes) else {
            continue;
        };
        any_bc = true;
        let (_, workload, _) = split_key(key);
        let (src_txt, ratio) = source_sizes
            .get(workload)
            .map(|s| {
                (
                    format!("{s} B"),
                    format!("{:.2}×", artifact_bytes as f64 / *s as f64),
                )
            })
            .unwrap_or_else(|| ("—".to_string(), "—".to_string()));
        let _ = writeln!(
            out,
            "| {key} | {} | {src_txt} | {} B | {ratio} |",
            fmt_ns(compile_ns),
            artifact_bytes,
        );
    }
    if !any_bc {
        out.push_str("| — | — | — | — | — |\n");
    }

    out.push_str("\n## Validación cruzada de salidas\n\n");
    let mut groups: BTreeMap<String, Vec<(&String, &RowSummary)>> = BTreeMap::new();
    for (key, row) in summary {
        let (_, workload, _) = split_key(key);
        groups
            .entry(workload.to_string())
            .or_default()
            .push((key, row));
    }
    let mut omitted_by_workload: BTreeMap<String, usize> = BTreeMap::new();
    for item in omitted {
        let (_, workload, _) = split_key(&item.key);
        *omitted_by_workload.entry(workload.to_string()).or_default() += 1;
    }
    for (workload, series) in &groups {
        let reference = series.first().map(|(_, r)| r.stdout.as_str()).unwrap_or("");
        let agrees = series.iter().filter(|(_, r)| r.stdout == reference).count();
        let internal_mismatches: usize = series.iter().filter(|(_, r)| r.mismatch).count();
        let total_failures: usize = series.iter().map(|(_, r)| r.failures).sum();
        let truncated_series: usize = series.iter().filter(|(_, r)| r.stdout_truncated).count();
        let bad_utf8_series: usize = series.iter().filter(|(_, r)| r.stdout_invalid_utf8).count();
        let omitted_count = omitted_by_workload.get(workload).copied().unwrap_or(0);

        let mut issues = Vec::new();
        if agrees != series.len() {
            issues.push(format!("salida cruzada {agrees}/{}", series.len()));
        }
        if internal_mismatches > 0 {
            issues.push(format!(
                "discrepancia interna en {internal_mismatches} series"
            ));
        }
        if total_failures > 0 {
            issues.push(format!("{total_failures} ejecuciones fallidas"));
        }
        if truncated_series > 0 {
            issues.push(format!("{truncated_series} series con stdout truncado"));
        }
        if bad_utf8_series > 0 {
            issues.push(format!("{bad_utf8_series} series con UTF-8 inválido"));
        }
        if omitted_count > 0 {
            issues.push(format!("{omitted_count} series omitidas"));
        }

        if !issues.is_empty() {
            let _ = writeln!(out, "- `{workload}`: **REVISAR** — {}.", issues.join("; "));
        } else if series.len() == 1 {
            let _ = writeln!(
                out,
                "- `{workload}`: solo 1 serie ejecutada (sin comparación cruzada posible)."
            );
        } else {
            let _ = writeln!(
                out,
                "- `{workload}`: consistente — {} series, salida idéntica en todos los motores y modos.",
                series.len()
            );
        }
    }

    let floors: Vec<String> = summary
        .iter()
        .filter(|(k, _)| split_key(k).1 == "startup")
        .map(|(k, r)| format!("{k}: {} (±{})", fmt_ns(r.wall.median), fmt_ns(r.wall.stdev)))
        .collect();
    let floors_txt = if floors.is_empty() {
        "sin datos de startup en esta corrida".to_string()
    } else {
        floors.join(", ")
    };

    let _ = writeln!(
        out,
        "\nNotas de interpretación:\n\n\
         - Doble dimensión (protocolo sección 21): las series sin sufijo miden\n  \
         fuente contra fuente; las series `@hbc`/`@bc` miden precompilado contra\n  \
         precompilado. Nunca agregar cifras mezclando ambos modos.\n\
         - Pisos de arranque observados en esta corrida: {floors_txt}.\n\
         - El pico RSS se captura desde `rss-run` (C mínimo) para evitar la herencia\n  \
         de `hiwater_rss` del proceso Rust padre en Linux (ADR-0004).\n\
         - La compilación a bytecode se ejecuta con `cwd = workloads/` y nombre de\n  \
         archivo relativo para no embeber rutas absolutas del host en el artefacto.\n\
         - `first_run` en summary.json captura la primera ejecución del proceso en\n  \
         esta corrida; no vacía la caché de página del SO.\n\
         - En modo fuente, Hermes usa `-O` por defecto (mismo nivel de optimización\n  \
         que `hermesc -O`).\n\
         - Negu ejecuta las 8 cargas con el nivel adaptativo T1 por defecto\n  \
         (ADR-0020) tanto desde fuente como desde `.nbc` verificado.\n\
         - Los datos crudos por ejecución están en raw.json; nunca publicar medias\n  \
         sin dispersión (protocolo sección 21)."
    );
    out
}

pub fn write_markdown(
    path: &Path,
    environment: &str,
    engine_meta: &BTreeMap<String, EngineMeta>,
    summary: &BTreeMap<String, RowSummary>,
    omitted: &[OmittedRow],
    source_sizes: &BTreeMap<String, u64>,
) -> io::Result<()> {
    let md = render_markdown(environment, engine_meta, summary, omitted, source_sizes);
    fs::write(path, md)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::stats;

    fn sample_row(wall_ns: f64, stdout: &str) -> RowSummary {
        RowSummary {
            wall: stats(&[wall_ns, wall_ns + 100_000.0]),
            rss: stats(&[2048.0, 2048.0]),
            stdout: stdout.to_string(),
            stdout_truncated: false,
            stdout_invalid_utf8: false,
            failures: 0,
            mismatch: false,
            rss_masked_count: 0,
            parent_rss_max_kib: 1400,
            compile_ns: None,
            artifact_bytes: None,
        }
    }

    #[test]
    fn json_escape_handles_controls_and_quotes() {
        assert_eq!(json_escape("a\"b\\c\n\x01"), "a\\\"b\\\\c\\n\\u0001");
    }

    #[test]
    fn short_sha_is_utf8_safe() {
        assert_eq!(short_sha("áéíóú123456789"), "áéíóú1234567");
    }

    #[test]
    fn render_reports_negative_marginal_and_validation_issues() {
        let mut summary = BTreeMap::new();
        summary.insert("eng/startup@bc".to_string(), sample_row(4_000_000.0, "3"));
        let mut app = sample_row(3_900_000.0, "42");
        app.mismatch = true;
        app.failures = 1;
        app.stdout_truncated = true;
        summary.insert("eng/app-bundle@bc".to_string(), app);
        summary.insert("negu/negu-suma".to_string(), sample_row(700_000.0, "3"));

        let omitted = vec![OmittedRow {
            key: "mqjs/object-shapes".to_string(),
            reason: "out of memory".to_string(),
        }];
        let md = render_markdown(
            "env",
            &BTreeMap::new(),
            &summary,
            &omitted,
            &BTreeMap::new(),
        );
        assert!(md.contains("-100.0 µs"));
        assert!(md.contains("negativo (ruido/jitter)"));
        assert!(md.contains("discrepancia interna en 1 series"));
        assert!(md.contains("1 ejecuciones fallidas"));
        assert!(md.contains("1 series con stdout truncado"));
        assert!(md.contains("solo 1 serie ejecutada"));
        assert!(md.contains("mqjs/object-shapes"));
        assert!(md.contains("out of memory"));
        assert!(md.contains("eng/startup@bc:"));
    }
}
