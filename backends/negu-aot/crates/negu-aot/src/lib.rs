//! Compilador nativo AOT opcional de Negu Engine (`ADR-0033`).
//! Soporta dos backends sobre el mismo CFG (`negu-aot-mir`) y el mismo runtime
//! estático (`negu-aot-rt`): Cranelift (en proceso, tras feature `cranelift`) y
//! LLVM (emisión de LLVM IR `.ll` + `clang`, cero dependencias Rust).

#[cfg(feature = "cranelift")]
pub mod backend_cranelift;
pub mod backend_llvm;
pub mod link;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use negu_aot_mir::{AotEligibility, MirModule};
use negu_bytecode::{AtomEntry, NBC_MAGIC, NO_ATOM, VerifiedModule, decode_and_verify};
use negu_compiler::{CompileOptions, compile_to_nbc};

pub const VAL_UNDEFINED: u64 = 0xfff8_0000_0000_0000;
pub const VAL_NULL: u64 = 0xfff8_0000_0000_0001;
pub const VAL_FALSE: u64 = 0xfff8_0000_0000_0002;
pub const VAL_TRUE: u64 = 0xfff8_0000_0000_0003;
pub const VAL_UNINIT: u64 = 0xfff8_0000_0000_0004;
pub const VAL_HOLE: u64 = 0xfff8_0000_0000_0005;
pub const TAG_BASE: u64 = 0xfff8_0000_0000_0000;
pub const TAG_INT32: u64 = 0xfff9_0000_0000_0000;
pub const TAG_MASK: u64 = 0xffff_0000_0000_0000;
pub const CANONICAL_NAN: u64 = 0x7ff8_0000_0000_0000;
pub const AOT_OK: i32 = 0;
pub const AOT_THROWN: i32 = 1;
pub const AOT_FRAME_BYTES: u32 = 48;
pub const RT_OFFSET_GLOBAL_SHAPE: i32 = 32;
pub const RT_OFFSET_GLOBAL_OVF_PTR: i32 = 40;
pub const RT_OFFSET_GLOBAL_IC_PTR: i32 = 48;
pub const GLOBAL_IC_STRIDE: i32 = 16;
pub const GLOBAL_IC_OFFSET_LOAD_SHAPE: i32 = 0;
pub const GLOBAL_IC_OFFSET_STORE_SHAPE: i32 = 4;
pub const GLOBAL_IC_OFFSET_OVF_SLOT: i32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AotBackend {
    Cranelift,
    Llvm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    O0,
    O2,
    O3,
    Oz,
}

impl OptLevel {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "0" | "O0" => Ok(Self::O0),
            "2" | "O2" => Ok(Self::O2),
            "3" | "O3" => Ok(Self::O3),
            "z" | "s" | "Oz" => Ok(Self::Oz),
            other => Err(format!(
                "nivel de optimización inválido: {other} (esperado 0|2|3|z)"
            )),
        }
    }

    pub fn as_clang_flag(self) -> &'static str {
        match self {
            Self::O0 => "-O0",
            Self::O2 => "-O2",
            Self::O3 => "-O3",
            Self::Oz => "-Oz",
        }
    }
}

pub struct BuildOptions {
    pub input: PathBuf,
    pub output: PathBuf,
    pub backend: AotBackend,
    pub opt: OptLevel,
    pub emit_ir: Option<PathBuf>,
    pub emit_obj: Option<PathBuf>,
    pub rt_lib: Option<PathBuf>,
    pub gc_sections: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionReport {
    pub fn_idx: u32,
    pub name: Option<String>,
    pub eligible: bool,
    pub fallback_reason: Option<String>,
    pub blocks: usize,
    pub insts: usize,
}

pub struct BuildReport {
    pub output: PathBuf,
    pub object_bytes: usize,
    pub nbc_bytes: usize,
    pub total_fns: usize,
    pub native_fns: usize,
    pub fallback_fns: usize,
    pub functions: Vec<FunctionReport>,
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn atom_to_string(entry: &AtomEntry) -> String {
    match entry {
        AtomEntry::Latin1(bytes) => bytes.iter().map(|&b| b as char).collect(),
        AtomEntry::Utf16(units) => String::from_utf16_lossy(units),
    }
}

impl BuildReport {
    pub fn to_json(&self, backend: AotBackend, opt: OptLevel, gc_sections: bool) -> String {
        let backend_name = match backend {
            AotBackend::Cranelift => "cranelift",
            AotBackend::Llvm => "llvm",
        };
        let opt_name = match opt {
            OptLevel::O0 => "O0",
            OptLevel::O2 => "O2",
            OptLevel::O3 => "O3",
            OptLevel::Oz => "Oz",
        };
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!(
            "  \"output\": \"{}\",\n",
            json_escape(&self.output.display().to_string())
        ));
        out.push_str(&format!("  \"backend\": \"{backend_name}\",\n"));
        out.push_str(&format!("  \"opt\": \"{opt_name}\",\n"));
        out.push_str(&format!("  \"gc_sections\": {gc_sections},\n"));
        out.push_str(&format!("  \"object_bytes\": {},\n", self.object_bytes));
        out.push_str(&format!("  \"nbc_bytes\": {},\n", self.nbc_bytes));
        out.push_str(&format!("  \"total_fns\": {},\n", self.total_fns));
        out.push_str(&format!("  \"native_fns\": {},\n", self.native_fns));
        out.push_str(&format!("  \"fallback_fns\": {},\n", self.fallback_fns));
        out.push_str("  \"functions\": [\n");
        for (i, f) in self.functions.iter().enumerate() {
            let name_json = match &f.name {
                Some(n) => format!("\"{}\"", json_escape(n)),
                None => String::from("null"),
            };
            let reason_json = match &f.fallback_reason {
                Some(r) => format!("\"{}\"", json_escape(r)),
                None => String::from("null"),
            };
            let comma = if i + 1 < self.functions.len() {
                ","
            } else {
                ""
            };
            out.push_str(&format!(
                "    {{\"fn_idx\":{},\"name\":{name_json},\"eligible\":{},\"fallback_reason\":{reason_json},\"blocks\":{},\"insts\":{}}}{comma}\n",
                f.fn_idx, f.eligible, f.blocks, f.insts
            ));
        }
        out.push_str("  ]\n}\n");
        out
    }
}

fn load_input_nbc(path: &Path) -> Result<Vec<u8>, String> {
    let raw = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let is_nbc = raw.len() >= 4 && raw[..4] == NBC_MAGIC
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("nbc"));
    if is_nbc {
        let _ = decode_and_verify(&raw).map_err(|e| format!("bytecode inválido: {e:?}"))?;
        Ok(raw)
    } else {
        let src = String::from_utf8(raw).map_err(|e| format!("UTF-8 inválido: {e}"))?;
        compile_to_nbc(&src, CompileOptions { emit_debug: false })
            .map_err(|e| format!("error de compilación: {e}"))
    }
}

fn temp_path(prefix: &str, ext: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("{prefix}_{}_{nanos}.{ext}", std::process::id()))
}

pub fn build_native(opts: &BuildOptions) -> Result<BuildReport, String> {
    let nbc_bytes = load_input_nbc(&opts.input)?;
    let verified: VerifiedModule =
        decode_and_verify(&nbc_bytes).map_err(|e| format!("verificación .nbc falló: {e:?}"))?;
    let mir = MirModule::lower(&verified);
    let native_fns = mir.native_count();
    let total_fns = mir.functions.len();
    let fallback_fns = total_fns.saturating_sub(native_fns);
    let functions = mir
        .functions
        .iter()
        .map(|f| {
            let name = verified
                .functions()
                .get(f.fn_idx as usize)
                .filter(|fd| fd.name_atom != NO_ATOM)
                .and_then(|fd| verified.atoms().get(fd.name_atom as usize))
                .map(atom_to_string);
            let (eligible, fallback_reason) = match f.eligibility {
                AotEligibility::Native => (true, None),
                AotEligibility::Fallback(reason) => (false, Some(reason.detail())),
            };
            let insts = f.blocks.iter().map(|b| b.insts.len()).sum();
            FunctionReport {
                fn_idx: f.fn_idx,
                name,
                eligible,
                fallback_reason,
                blocks: f.blocks.len(),
                insts,
            }
        })
        .collect();

    let obj_path = opts
        .emit_obj
        .clone()
        .unwrap_or_else(|| temp_path("negu_aot_obj", "o"));
    let delete_obj = opts.emit_obj.is_none();

    let obj_bytes = match opts.backend {
        #[cfg(feature = "cranelift")]
        AotBackend::Cranelift => {
            let (bytes, ir_text) =
                backend_cranelift::compile_module(&mir, &verified, &nbc_bytes, opts.opt)?;
            if let Some(ir_path) = &opts.emit_ir {
                fs::write(ir_path, ir_text).map_err(|e| format!("{}: {e}", ir_path.display()))?;
            }
            fs::write(&obj_path, &bytes).map_err(|e| format!("{}: {e}", obj_path.display()))?;
            bytes.len()
        }
        #[cfg(not(feature = "cranelift"))]
        AotBackend::Cranelift => {
            return Err("este binario negu-aot fue compilado sin la feature `cranelift`".into());
        }
        AotBackend::Llvm => {
            let ll_ir = backend_llvm::emit_llvm_ir(&mir, &verified, &nbc_bytes)?;
            let ll_path = opts
                .emit_ir
                .clone()
                .unwrap_or_else(|| temp_path("negu_aot_ir", "ll"));
            let delete_ll = opts.emit_ir.is_none();
            fs::write(&ll_path, &ll_ir).map_err(|e| format!("{}: {e}", ll_path.display()))?;
            let compile_res =
                backend_llvm::compile_ir_to_object(&ll_path, &obj_path, opts.opt, opts.gc_sections);
            if delete_ll {
                let _ = fs::remove_file(&ll_path);
            }
            compile_res?;
            fs::metadata(&obj_path)
                .map(|m| m.len() as usize)
                .unwrap_or(0)
        }
    };

    let rt_lib = link::locate_rt_lib(opts.rt_lib.as_deref())?;
    let link_res = link::link_executable(&obj_path, &rt_lib, &opts.output, opts.gc_sections);
    if delete_obj {
        let _ = fs::remove_file(&obj_path);
    }
    link_res?;

    Ok(BuildReport {
        output: opts.output.clone(),
        object_bytes: obj_bytes,
        nbc_bytes: nbc_bytes.len(),
        total_fns,
        native_fns,
        fallback_fns,
        functions,
    })
}
