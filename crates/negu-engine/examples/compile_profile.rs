//! Perfil reproducible por etapas de `negu-compiler` (`E1`).
use std::fs;

use negu_engine::CompileOptions;

fn median(mut xs: Vec<u64>) -> u64 {
    xs.sort_unstable();
    xs[xs.len() / 2]
}

fn measure_case(
    name: &str,
    mode: &str,
    source: &str,
    is_module: bool,
    emit_debug: bool,
) -> Result<String, String> {
    let opts = CompileOptions { emit_debug };
    // 1 calentamiento.
    let _ = negu_compiler::compile_with_metrics(source, opts, is_module)
        .map_err(|e| format!("{name} ({mode}): {e}"))?;
    let mut parse_v = Vec::with_capacity(5);
    let mut hir_v = Vec::with_capacity(5);
    let mut cg_v = Vec::with_capacity(5);
    let mut tot_v = Vec::with_capacity(5);
    let mut last = negu_compiler::CompileStageMetrics::default();
    for _ in 0..5 {
        let (_, m) = negu_compiler::compile_with_metrics(source, opts, is_module)
            .map_err(|e| format!("{name} ({mode}): {e}"))?;
        parse_v.push(m.parse_ns);
        hir_v.push(m.hir_ns);
        cg_v.push(m.codegen_ns);
        tot_v.push(m.total_ns);
        last = m;
    }
    Ok(format!(
        "{{\"case\":\"{name}\",\"mode\":\"{mode}\",\"src_bytes\":{},\"parse_ns\":{},\"hir_ns\":{},\"codegen_ns\":{},\"total_ns\":{},\"nbc_bytes\":{},\"atom_count\":{},\"const_count\":{},\"fn_count\":{},\"max_frame_size\":{},\"total_insns\":{},\"wide_insns\":{}}}",
        source.len(),
        median(parse_v),
        median(hir_v),
        median(cg_v),
        median(tot_v),
        last.nbc_bytes,
        last.atom_count,
        last.const_count,
        last.fn_count,
        last.max_frame_size,
        last.total_insns,
        last.wide_insns,
    ))
}

fn main() -> Result<(), String> {
    let mod_src = "\
        import { a, b } from './dep.mjs';
        export let total = a + b;
        export function bump(x) { total += x; return total; }
        export default function read() { return total; }
    ";
    let unicode_src = "\
        const s1 = 'café naïve résumé — 😀🎉🚀';
        const s2 = 'árbol ñandú 日本語テスト 𝄞';
        const s3 = s1 + ':' + s2 + ':' + 'ascii_ident_'.repeat(3);
        const obj = { 'cláve': 1, '😀': 2, normal: 3, another: 4 };
        s3.length + obj.normal + obj.another;
    ";
    let mut deep_src = String::new();
    for _ in 0..40 {
        deep_src.push('{');
    }
    deep_src.push_str("const v = ((((1 + 2) * (3 + 4)) - (5 - 6)) + ((7 * 8) / 2)); v;");
    for _ in 0..40 {
        deep_src.push('}');
    }

    let mut cases: Vec<(String, String, bool)> = Vec::new();
    for name in [
        "startup",
        "fibonacci",
        "closures",
        "richards",
        "deltablue",
        "app-bundle",
    ] {
        let src = fs::read_to_string(format!("benchmarks/workloads/{name}.js"))
            .map_err(|e| format!("{name}: {e}"))?;
        cases.push((name.to_string(), src, false));
    }
    cases.push(("es-module".to_string(), mod_src.to_string(), true));
    cases.push((
        "unicode-strings".to_string(),
        unicode_src.to_string(),
        false,
    ));
    cases.push(("deep-blocks".to_string(), deep_src, false));

    let mut rows = Vec::new();
    for (name, src, is_module) in &cases {
        rows.push(measure_case(name, "debug", src, *is_module, true)?);
        rows.push(measure_case(name, "compact", src, *is_module, false)?);
    }
    println!("[");
    for (i, r) in rows.iter().enumerate() {
        let comma = if i + 1 < rows.len() { "," } else { "" };
        println!("  {r}{comma}");
    }
    println!("]");
    Ok(())
}
