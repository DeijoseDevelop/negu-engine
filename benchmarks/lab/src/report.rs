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

    out.push_str(
        "\nNotas de interpretación:\n\n\
         - Las cifras de pared incluyen arranque de proceso, carga/verificación\n  \
         y ejecución; no separan todavía compilación de ejecución.\n\
         - `first_run` en summary.json captura el arranque con caché de disco fría.\n\
         - Negu solo ejecuta `negu-suma`; no es comparable con las cargas\n  \
         ECMAScript generales y no debe interpretarse como tal.\n\
         - Los datos crudos por ejecución están en raw.json; nunca publicar\n  \
         medias sin dispersión (protocolo sección 21).\n",
    );
    fs::write(path, out)
}
