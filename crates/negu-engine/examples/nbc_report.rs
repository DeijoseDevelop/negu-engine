//! Reporte reproducible del formato `.nbc` (D1 / D6).
use negu_bytecode::{SectionKind, decode_and_verify, op, opcodes};
use negu_engine::Engine;
use std::fs;

fn inspect_nbc(name: &str, mode: &str, bytes: &[u8]) -> Result<String, String> {
    let v = decode_and_verify(bytes).map_err(|e| format!("{name} ({mode}): {e:?}"))?;
    let mut sec = [0u64; 8];
    for s in v.sections() {
        let idx = s.kind as usize;
        if idx < sec.len() {
            sec[idx] = s.len;
        }
    }
    let dir_bytes = 34usize + v.sections().len() * 20;
    let mut total_insns = 0usize;
    let mut wide_insns = 0usize;
    let mut max_fn_code = 0usize;
    for f in v.functions() {
        let clen = f.code_len as usize;
        if clen > max_fn_code {
            max_fn_code = clen;
        }
        let code = &v.code()[f.code_offset as usize..(f.code_offset + f.code_len) as usize];
        let mut pc = 0usize;
        while pc < code.len() {
            let first = code[pc];
            pc += 1;
            let (opcode, wide) = if first == op::WIDE {
                let n = code[pc];
                pc += 1;
                wide_insns += 1;
                (n, true)
            } else {
                (first, false)
            };
            total_insns += 1;
            let s = opcodes::spec(opcode).ok_or("bad opcode")?;
            pc += opcodes::operands_len(s, wide);
        }
    }
    let scratch_req = max_fn_code.div_ceil(8);
    let owned_meta_est = v.atoms().len() * 32
        + v.constants().len() * 16
        + v.functions().len() * 36
        + v.upvalues().len() * 4
        + v.exceptions().len() * 16
        + v.debug().len() * 16;
    let wide_pct = if total_insns == 0 {
        0.0
    } else {
        (wide_insns as f64) * 100.0 / (total_insns as f64)
    };
    Ok(format!(
        "{{\"workload\":\"{name}\",\"mode\":\"{mode}\",\"total_bytes\":{},\"header_and_dir_bytes\":{dir_bytes},\"atoms_bytes\":{},\"constants_bytes\":{},\"functions_bytes\":{},\"code_bytes\":{},\"exceptions_bytes\":{},\"modules_bytes\":{},\"debug_bytes\":{},\"atom_count\":{},\"const_count\":{},\"fn_count\":{},\"upval_count\":{},\"exc_count\":{},\"debug_count\":{},\"total_insns\":{total_insns},\"wide_insns\":{wide_insns},\"wide_pct\":{wide_pct:.2},\"verify_scratch_bytes\":{scratch_req},\"owned_meta_est_bytes\":{owned_meta_est}}}",
        bytes.len(),
        sec[SectionKind::Atoms as usize],
        sec[SectionKind::Constants as usize],
        sec[SectionKind::Functions as usize],
        sec[SectionKind::Code as usize],
        sec[SectionKind::Exceptions as usize],
        sec[SectionKind::Modules as usize],
        sec[SectionKind::Debug as usize],
        v.atoms().len(),
        v.constants().len(),
        v.functions().len(),
        v.upvalues().len(),
        v.exceptions().len(),
        v.debug().len(),
    ))
}

fn main() -> Result<(), String> {
    let engine = Engine::new(100_000);
    let workloads = [
        "startup",
        "fibonacci",
        "arithmetic-loop",
        "string-build",
        "array-ops",
        "object-shapes",
        "closures",
        "app-bundle",
        "richards",
        "deltablue",
        "rules-short",
        "json-roundtrip",
        "host-calls",
        "promises-burst",
        "plugin-sandbox",
        "service-steady",
    ];
    let mut rows = Vec::new();
    for name in workloads {
        let src = fs::read_to_string(format!("benchmarks/workloads/{name}.js"))
            .map_err(|e| format!("{name}: {e}"))?;
        let dbg = engine
            .compile_to_nbc(&src)
            .map_err(|e| format!("{name} dbg: {e:?}"))?;
        let cmp = engine
            .compile_to_nbc_compact(&src)
            .map_err(|e| format!("{name} cmp: {e:?}"))?;
        rows.push(inspect_nbc(name, "debug", &dbg)?);
        rows.push(inspect_nbc(name, "compact", &cmp)?);
    }
    println!("[");
    for (i, r) in rows.iter().enumerate() {
        let comma = if i + 1 < rows.len() { "," } else { "" };
        println!("  {r}{comma}");
    }
    println!("]");
    Ok(())
}
