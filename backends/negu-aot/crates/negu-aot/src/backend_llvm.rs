//! Backend AOT LLVM: emite LLVM IR textual verificable (`.ll`) desde el MIR
//! común (`negu-aot-mir`) y compila a `.o` mediante `clang` (`ADR-0033`).
//! Cero dependencias externas en Rust y cero `unsafe`.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use negu_aot_mir::{AotEligibility, MirFunction, MirInst, MirModule, MirOperands};
use negu_bytecode::{Constant, VerifiedModule, op};

use crate::{
    AOT_OK, AOT_THROWN, CANONICAL_NAN, GLOBAL_IC_OFFSET_LOAD_SHAPE, GLOBAL_IC_OFFSET_OVF_SLOT,
    GLOBAL_IC_OFFSET_STORE_SHAPE, GLOBAL_IC_STRIDE, OptLevel, RT_OFFSET_GLOBAL_IC_PTR,
    RT_OFFSET_GLOBAL_OVF_PTR, RT_OFFSET_GLOBAL_SHAPE, TAG_BASE, TAG_INT32, TAG_MASK, VAL_FALSE,
    VAL_HOLE, VAL_NULL, VAL_TRUE, VAL_UNDEFINED, VAL_UNINIT,
};

fn host_triple(clang: &str) -> Option<String> {
    if let Some(target) = crate::link::MSVC_TARGET {
        return Some(target.into());
    }
    let out = Command::new(clang).arg("-dumpmachine").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

pub fn compile_ir_to_object(
    ll_path: &Path,
    obj_path: &Path,
    opt: OptLevel,
    gc_sections: bool,
) -> Result<(), String> {
    let clang = std::env::var("CLANG").unwrap_or_else(|_| String::from("clang"));
    let mut cmd = Command::new(&clang);
    if let Some(target) = crate::link::MSVC_TARGET {
        cmd.arg(format!("--target={target}"));
    }
    cmd.arg(opt.as_clang_flag()).arg("-Wno-override-module");
    if gc_sections {
        cmd.arg("-ffunction-sections").arg("-fdata-sections");
    }
    cmd.arg("-c")
        .arg("-x")
        .arg("ir")
        .arg(ll_path)
        .arg("-o")
        .arg(obj_path);
    let out = cmd
        .output()
        .map_err(|e| format!("no se pudo ejecutar `{clang}`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "falló compilación LLVM IR ({}): {stderr}",
            out.status
        ));
    }
    Ok(())
}

fn const_inline_bits(c: Constant) -> Option<u64> {
    match c {
        Constant::Undefined => Some(VAL_UNDEFINED),
        Constant::Null => Some(VAL_NULL),
        Constant::Bool(b) => Some(if b { VAL_TRUE } else { VAL_FALSE }),
        Constant::Int32(n) => Some(TAG_INT32 | (n as u32 as u64)),
        Constant::Float64(bits) => {
            let f = f64::from_bits(bits);
            if f.is_nan() {
                Some(CANONICAL_NAN)
            } else {
                Some(f.to_bits())
            }
        }
        Constant::String(_) | Constant::BigInt(_) | Constant::Function(_) => None,
    }
}

pub fn emit_llvm_ir(
    mir: &MirModule,
    verified: &VerifiedModule,
    nbc_bytes: &[u8],
) -> Result<String, String> {
    let clang = std::env::var("CLANG").unwrap_or_else(|_| String::from("clang"));
    let mut out = String::with_capacity(nbc_bytes.len() * 4 + 8192);
    writeln!(out, "; Generado por negu-aot (backend LLVM IR)").ok();
    if let Some(triple) = host_triple(&clang) {
        writeln!(out, "target triple = \"{triple}\"").ok();
    }
    writeln!(out, "%AotFnEntry = type {{ i32, i32, ptr }}").ok();
    writeln!(
        out,
        "declare i32 @negu_aot_main_entry(i32, ptr, ptr, i64, ptr, i64)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_frame_enter(ptr, ptr, ptr, i32, i32, i64, i64)"
    )
    .ok();
    writeln!(out, "declare void @negu_aot_rt_frame_leave(ptr, ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_check_budget(ptr, i32) cold").ok();
    writeln!(out, "declare i64 @negu_aot_rt_take_exc(ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_throw_val(ptr, i64) cold").ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_throw_tdz(ptr, i32, i32) cold"
    )
    .ok();
    writeln!(out, "declare i32 @negu_aot_rt_load_const(ptr, i32, ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_to_bool(ptr, i64)").ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_add(ptr, i32, i32, i64, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_num_binop(ptr, i32, i32, i8, i64, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_bitop(ptr, i32, i32, i8, i64, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_cmp(ptr, i32, i32, i8, i64, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_eq(ptr, i32, i32, i8, i64, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_unary(ptr, i32, i32, i8, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_update(ptr, i32, i32, i8, i64, ptr, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_in(ptr, i32, i32, i64, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_instanceof(ptr, i32, i32, i64, i64, ptr) cold"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_load_global(ptr, i32, i32, i32, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_store_global(ptr, i32, i32, i32, i64, ptr)"
    )
    .ok();
    writeln!(out, "declare i32 @negu_aot_rt_decl_global(ptr, i32)").ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_typeof_global(ptr, i32, i32, i32, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_get_prop(ptr, i32, i32, i64, i32, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_set_prop(ptr, i32, i32, i64, i32, i64, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_get_elem(ptr, i32, i32, i64, i64, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_set_elem(ptr, i32, i32, i64, i64, i64, ptr)"
    )
    .ok();
    writeln!(out, "declare i32 @negu_aot_rt_new_obj(ptr, ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_new_array(ptr, ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_array_push(ptr, i64, i64)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_make_cell(ptr, i64, ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_load_cell(ptr, i64, ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_store_cell(ptr, i64, i64)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_load_upval(ptr, i32, ptr)").ok();
    writeln!(out, "declare i32 @negu_aot_rt_store_upval(ptr, i32, i64)").ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_make_closure(ptr, i32, ptr, i32, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_call(ptr, i32, i32, i64, i64, ptr, i32, i32, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare i32 @negu_aot_rt_exec_cold(ptr, i32, i32, ptr, i32, i64, ptr)"
    )
    .ok();
    writeln!(
        out,
        "declare {{ i32, i1 }} @llvm.sadd.with.overflow.i32(i32, i32)"
    )
    .ok();
    writeln!(
        out,
        "declare {{ i32, i1 }} @llvm.ssub.with.overflow.i32(i32, i32)"
    )
    .ok();
    writeln!(
        out,
        "declare {{ i32, i1 }} @llvm.smul.with.overflow.i32(i32, i32)"
    )
    .ok();

    // Sección de bytes `.nbc` embebidos.
    write!(
        out,
        "@NEGU_AOT_NBC = private unnamed_addr constant [{} x i8] c\"",
        nbc_bytes.len()
    )
    .ok();
    for &b in nbc_bytes {
        write!(out, "\\{b:02X}").ok();
    }
    writeln!(out, "\"").ok();

    let mut native_entries = Vec::new();
    for f in &mir.functions {
        if f.eligibility == AotEligibility::Native {
            emit_function(&mut out, f, verified)?;
            native_entries.push(f.fn_idx);
        }
    }

    // Tabla estática de funciones nativas.
    writeln!(
        out,
        "@NEGU_AOT_FNS = private unnamed_addr constant [{} x %AotFnEntry] [",
        native_entries.len().max(1)
    )
    .ok();
    if native_entries.is_empty() {
        writeln!(out, "  %AotFnEntry {{ i32 0, i32 0, ptr null }}").ok();
    } else {
        for (i, fn_idx) in native_entries.iter().enumerate() {
            let comma = if i + 1 < native_entries.len() {
                ","
            } else {
                ""
            };
            writeln!(
                out,
                "  %AotFnEntry {{ i32 {fn_idx}, i32 0, ptr @negu_fn_{fn_idx} }}{comma}"
            )
            .ok();
        }
    }
    writeln!(out, "]").ok();

    writeln!(out, "define i32 @main(i32 %argc, ptr %argv) {{").ok();
    writeln!(
        out,
        "  %r = call i32 @negu_aot_main_entry(i32 %argc, ptr %argv, ptr @NEGU_AOT_NBC, i64 {}, ptr @NEGU_AOT_FNS, i64 {})",
        nbc_bytes.len(),
        native_entries.len()
    )
    .ok();
    writeln!(out, "  ret i32 %r").ok();
    writeln!(out, "}}").ok();
    Ok(out)
}

struct FnEmitter<'a> {
    out: &'a mut String,
    func: &'a MirFunction,
    verified: &'a VerifiedModule,
    next_tmp: usize,
    cur_terminated: bool,
}

impl<'a> FnEmitter<'a> {
    fn tmp(&mut self, prefix: &str) -> String {
        let id = self.next_tmp;
        self.next_tmp += 1;
        format!("%{prefix}{id}")
    }

    fn emit_load_reg(&mut self, r: u16) -> String {
        let p = self.tmp("rp");
        let v = self.tmp("rv");
        writeln!(
            self.out,
            "  {p} = getelementptr inbounds [{} x i64], ptr %regs, i64 0, i64 {r}",
            self.func.frame_size.max(1)
        )
        .ok();
        writeln!(self.out, "  {v} = load i64, ptr {p}, align 8").ok();
        v
    }

    fn emit_store_reg(&mut self, r: u16, val: &str) {
        let p = self.tmp("rp");
        writeln!(
            self.out,
            "  {p} = getelementptr inbounds [{} x i64], ptr %regs, i64 0, i64 {r}",
            self.func.frame_size.max(1)
        )
        .ok();
        writeln!(self.out, "  store i64 {val}, ptr {p}, align 8").ok();
    }

    fn emit_load_acc(&mut self) -> String {
        let v = self.tmp("acc");
        writeln!(self.out, "  {v} = load i64, ptr %acc, align 8").ok();
        v
    }

    fn emit_store_acc(&mut self, val: &str) {
        writeln!(self.out, "  store i64 {val}, ptr %acc, align 8").ok();
    }

    fn emit_check_status(&mut self, st: &str, pc: u32) {
        let ok = self.tmp("ok");
        let cont = self.tmp("cont");
        let err = self.tmp("err");
        writeln!(self.out, "  {ok} = icmp eq i32 {st}, {AOT_OK}").ok();
        writeln!(
            self.out,
            "  br i1 {ok}, label %{}, label %{}",
            &cont[1..],
            &err[1..]
        )
        .ok();
        writeln!(self.out, "{}:", &err[1..]).ok();
        if let Some(h) = self.func.find_catch_handler(pc).copied() {
            let is_js = self.tmp("isjs");
            let catch_lbl = self.tmp("to_catch");
            let motor_lbl = self.tmp("to_motor");
            writeln!(self.out, "  {is_js} = icmp eq i32 {st}, {AOT_THROWN}").ok();
            writeln!(
                self.out,
                "  br i1 {is_js}, label %{}, label %{}",
                &catch_lbl[1..],
                &motor_lbl[1..]
            )
            .ok();
            writeln!(self.out, "{}:", &catch_lbl[1..]).ok();
            let exc = self.tmp("exc");
            writeln!(
                self.out,
                "  {exc} = call i64 @negu_aot_rt_take_exc(ptr %rt)"
            )
            .ok();
            self.emit_store_reg(h.catch_reg, &exc);
            writeln!(self.out, "  br label %bb{}", h.handler_block).ok();
            writeln!(self.out, "{}:", &motor_lbl[1..]).ok();
            writeln!(
                self.out,
                "  call void @negu_aot_rt_frame_leave(ptr %rt, ptr %frame)"
            )
            .ok();
            writeln!(self.out, "  ret i32 {st}").ok();
        } else {
            writeln!(
                self.out,
                "  call void @negu_aot_rt_frame_leave(ptr %rt, ptr %frame)"
            )
            .ok();
            writeln!(self.out, "  ret i32 {st}").ok();
        }
        writeln!(self.out, "{}:", &cont[1..]).ok();
    }

    fn emit_budget_check(&mut self, cost: u32, pc: u32) {
        let b = self.tmp("bud");
        let ok = self.tmp("bok");
        let nb = self.tmp("nbud");
        let masked = self.tmp("bm");
        let tick = self.tmp("btick");
        let fast = self.tmp("bfast");
        let slow = self.tmp("bslow");
        let done = self.tmp("bdone");
        writeln!(self.out, "  {b} = load i64, ptr %rt, align 8").ok();
        writeln!(self.out, "  {ok} = icmp uge i64 {b}, {cost}").ok();
        writeln!(self.out, "  {masked} = and i64 {b}, 1023").ok();
        writeln!(self.out, "  {tick} = icmp ne i64 {masked}, 0").ok();
        writeln!(self.out, "  {fast} = and i1 {ok}, {tick}").ok();
        let slow_l = self.tmp("sl");
        writeln!(
            self.out,
            "  br i1 {fast}, label %{}, label %{}",
            &done[1..],
            &slow_l[1..]
        )
        .ok();
        writeln!(self.out, "{}:", &slow_l[1..]).ok();
        let st = self.tmp("bst");
        writeln!(
            self.out,
            "  {st} = call i32 @negu_aot_rt_check_budget(ptr %rt, i32 {cost})"
        )
        .ok();
        let _ = slow;
        self.emit_check_status(&st, pc);
        let after_slow = self.tmp("bas");
        writeln!(self.out, "  br label %{}", &after_slow[1..]).ok();
        writeln!(self.out, "{}:", &done[1..]).ok();
        writeln!(self.out, "  {nb} = sub i64 {b}, {cost}").ok();
        writeln!(self.out, "  store i64 {nb}, ptr %rt, align 8").ok();
        writeln!(self.out, "  br label %{}", &after_slow[1..]).ok();
        writeln!(self.out, "{}:", &after_slow[1..]).ok();
    }

    fn emit_i32_check(&mut self, lhs: &str, rhs: &str) -> String {
        let lt = self.tmp("lt");
        let rt = self.tmp("rt");
        let lok = self.tmp("lok");
        let rok = self.tmp("rok");
        let both = self.tmp("bi");
        writeln!(self.out, "  {lt} = and i64 {lhs}, {TAG_MASK}").ok();
        writeln!(self.out, "  {rt} = and i64 {rhs}, {TAG_MASK}").ok();
        writeln!(self.out, "  {lok} = icmp eq i64 {lt}, {TAG_INT32}").ok();
        writeln!(self.out, "  {rok} = icmp eq i64 {rt}, {TAG_INT32}").ok();
        writeln!(self.out, "  {both} = and i1 {lok}, {rok}").ok();
        both
    }

    fn box_i32(&mut self, val: &str) -> String {
        let z = self.tmp("zx");
        let b = self.tmp("bx");
        writeln!(self.out, "  {z} = zext i32 {val} to i64").ok();
        writeln!(self.out, "  {b} = or i64 {z}, {TAG_INT32}").ok();
        b
    }

    fn emit_inst(&mut self, inst: &MirInst) {
        let fn_idx = self.func.fn_idx;
        let pc = inst.pc;
        match inst.opcode {
            op::LD_UNDEF => self.emit_store_acc(&VAL_UNDEFINED.to_string()),
            op::LD_NULL => self.emit_store_acc(&VAL_NULL.to_string()),
            op::LD_TRUE => self.emit_store_acc(&VAL_TRUE.to_string()),
            op::LD_FALSE => self.emit_store_acc(&VAL_FALSE.to_string()),
            op::LD_UNINIT => self.emit_store_acc(&VAL_UNINIT.to_string()),
            op::LD_HOLE => self.emit_store_acc(&VAL_HOLE.to_string()),
            op::LD_THIS => self.emit_store_acc("%this_bits"),
            op::LDI8 => {
                if let MirOperands::ImmI8(n) = inst.operands {
                    let bits = TAG_INT32 | (n as i32 as u32 as u64);
                    self.emit_store_acc(&bits.to_string());
                }
            }
            op::LDK => {
                if let MirOperands::Const(k) = inst.operands {
                    if let Some(bits) = self
                        .verified
                        .constants()
                        .get(k as usize)
                        .copied()
                        .and_then(const_inline_bits)
                    {
                        self.emit_store_acc(&bits.to_string());
                    } else {
                        let st = self.tmp("st");
                        writeln!(
                            self.out,
                            "  {st} = call i32 @negu_aot_rt_load_const(ptr %rt, i32 {k}, ptr %acc)"
                        )
                        .ok();
                        self.emit_check_status(&st, pc);
                    }
                }
            }
            op::LDA => {
                if let MirOperands::Reg(r) = inst.operands {
                    let v = self.emit_load_reg(r);
                    self.emit_store_acc(&v);
                }
            }
            op::STA => {
                if let MirOperands::Reg(r) = inst.operands {
                    let v = self.emit_load_acc();
                    self.emit_store_reg(r, &v);
                }
            }
            op::MOV => {
                if let MirOperands::RegReg(dst, src) = inst.operands {
                    let v = self.emit_load_reg(src);
                    self.emit_store_reg(dst, &v);
                }
            }
            op::CHECK_TDZ => {
                if let MirOperands::Reg(r) = inst.operands {
                    let v = self.emit_load_reg(r);
                    let is_u = self.tmp("tdz");
                    let bad = self.tmp("tdz_bad");
                    let ok = self.tmp("tdz_ok");
                    writeln!(self.out, "  {is_u} = icmp eq i64 {v}, {VAL_UNINIT}").ok();
                    writeln!(
                        self.out,
                        "  br i1 {is_u}, label %{}, label %{}",
                        &bad[1..],
                        &ok[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &bad[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_throw_tdz(ptr %rt, i32 {fn_idx}, i32 {pc})"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &ok[1..]).ok();
                    writeln!(self.out, "{}:", &ok[1..]).ok();
                }
            }
            op::ADD | op::SUB | op::MUL => {
                if let MirOperands::Reg(_) | MirOperands::ImmI8(_) = inst.operands {
                    let (lhs, rhs) = match inst.operands {
                        MirOperands::Reg(r) => (self.emit_load_reg(r), self.emit_load_acc()),
                        MirOperands::ImmI8(n) => {
                            let bits = TAG_INT32 | (n as i32 as u32 as u64);
                            (self.emit_load_acc(), bits.to_string())
                        }
                        _ => unreachable!(),
                    };
                    let both = self.emit_i32_check(&lhs, &rhs);
                    let fast = self.tmp("fast");
                    let slow = self.tmp("slow");
                    let done = self.tmp("done");
                    writeln!(
                        self.out,
                        "  br i1 {both}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let a = self.tmp("ai");
                    let b = self.tmp("bi");
                    writeln!(self.out, "  {a} = trunc i64 {lhs} to i32").ok();
                    writeln!(self.out, "  {b} = trunc i64 {rhs} to i32").ok();
                    let intr = match inst.opcode {
                        op::ADD => "@llvm.sadd.with.overflow.i32",
                        op::SUB => "@llvm.ssub.with.overflow.i32",
                        _ => "@llvm.smul.with.overflow.i32",
                    };
                    let ok_ov = if inst.opcode == op::MUL {
                        // Guard `-0.0` when multiplying zero by negative integer.
                        let az = self.tmp("az");
                        let bn = self.tmp("bn");
                        let bz = self.tmp("bz");
                        let an = self.tmp("an");
                        let z1 = self.tmp("z1");
                        let z2 = self.tmp("z2");
                        let negz = self.tmp("nz");
                        writeln!(self.out, "  {az} = icmp eq i32 {a}, 0").ok();
                        writeln!(self.out, "  {bn} = icmp slt i32 {b}, 0").ok();
                        writeln!(self.out, "  {bz} = icmp eq i32 {b}, 0").ok();
                        writeln!(self.out, "  {an} = icmp slt i32 {a}, 0").ok();
                        writeln!(self.out, "  {z1} = and i1 {az}, {bn}").ok();
                        writeln!(self.out, "  {z2} = and i1 {bz}, {an}").ok();
                        writeln!(self.out, "  {negz} = or i1 {z1}, {z2}").ok();
                        let pair = self.tmp("ovp");
                        let res = self.tmp("res");
                        let ov = self.tmp("ov");
                        let bad = self.tmp("bad");
                        let good = self.tmp("good");
                        writeln!(
                            self.out,
                            "  {pair} = call {{ i32, i1 }} {intr}(i32 {a}, i32 {b})"
                        )
                        .ok();
                        writeln!(self.out, "  {res} = extractvalue {{ i32, i1 }} {pair}, 0").ok();
                        writeln!(self.out, "  {ov} = extractvalue {{ i32, i1 }} {pair}, 1").ok();
                        writeln!(self.out, "  {bad} = or i1 {ov}, {negz}").ok();
                        writeln!(self.out, "  {good} = xor i1 {bad}, true").ok();
                        (res, good)
                    } else {
                        let pair = self.tmp("ovp");
                        let res = self.tmp("res");
                        let ov = self.tmp("ov");
                        let good = self.tmp("good");
                        writeln!(
                            self.out,
                            "  {pair} = call {{ i32, i1 }} {intr}(i32 {a}, i32 {b})"
                        )
                        .ok();
                        writeln!(self.out, "  {res} = extractvalue {{ i32, i1 }} {pair}, 0").ok();
                        writeln!(self.out, "  {ov} = extractvalue {{ i32, i1 }} {pair}, 1").ok();
                        writeln!(self.out, "  {good} = xor i1 {ov}, true").ok();
                        (res, good)
                    };
                    let store_fast = self.tmp("sf");
                    writeln!(
                        self.out,
                        "  br i1 {}, label %{}, label %{}",
                        ok_ov.1,
                        &store_fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &store_fast[1..]).ok();
                    let boxed = self.box_i32(&ok_ov.0);
                    self.emit_store_acc(&boxed);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    if inst.opcode == op::ADD {
                        writeln!(
                            self.out,
                            "  {st} = call i32 @negu_aot_rt_add(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {lhs}, i64 {rhs}, ptr %acc)"
                        )
                        .ok();
                    } else {
                        writeln!(
                            self.out,
                            "  {st} = call i32 @negu_aot_rt_num_binop(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {lhs}, i64 {rhs}, ptr %acc)",
                            inst.opcode
                        )
                        .ok();
                    }
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::DIV => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.emit_load_reg(r);
                    let rhs = self.emit_load_acc();
                    let both = self.emit_i32_check(&lhs, &rhs);
                    let fast = self.tmp("fast");
                    let slow = self.tmp("slow");
                    let done = self.tmp("done");
                    writeln!(
                        self.out,
                        "  br i1 {both}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let a = self.tmp("ai");
                    let b = self.tmp("bi");
                    writeln!(self.out, "  {a} = trunc i64 {lhs} to i32").ok();
                    writeln!(self.out, "  {b} = trunc i64 {rhs} to i32").ok();
                    let bnz = self.tmp("bnz");
                    let amin = self.tmp("amin");
                    let bm1 = self.tmp("bm1");
                    let ovd = self.tmp("ovd");
                    let az = self.tmp("az");
                    let bn = self.tmp("bn");
                    let nz = self.tmp("nz");
                    let bad1 = self.tmp("bd1");
                    let bad2 = self.tmp("bd2");
                    let okd = self.tmp("okd");
                    writeln!(self.out, "  {bnz} = icmp ne i32 {b}, 0").ok();
                    writeln!(self.out, "  {amin} = icmp eq i32 {a}, -2147483648").ok();
                    writeln!(self.out, "  {bm1} = icmp eq i32 {b}, -1").ok();
                    writeln!(self.out, "  {ovd} = and i1 {amin}, {bm1}").ok();
                    writeln!(self.out, "  {az} = icmp eq i32 {a}, 0").ok();
                    writeln!(self.out, "  {bn} = icmp slt i32 {b}, 0").ok();
                    writeln!(self.out, "  {nz} = and i1 {az}, {bn}").ok();
                    writeln!(self.out, "  {bad1} = or i1 {ovd}, {nz}").ok();
                    writeln!(self.out, "  {bad2} = xor i1 {bad1}, true").ok();
                    writeln!(self.out, "  {okd} = and i1 {bnz}, {bad2}").ok();
                    let div_blk = self.tmp("divb");
                    writeln!(
                        self.out,
                        "  br i1 {okd}, label %{}, label %{}",
                        &div_blk[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &div_blk[1..]).ok();
                    let rem = self.tmp("rm");
                    let exact = self.tmp("ex");
                    let store_f = self.tmp("sf");
                    writeln!(self.out, "  {rem} = srem i32 {a}, {b}").ok();
                    writeln!(self.out, "  {exact} = icmp eq i32 {rem}, 0").ok();
                    writeln!(
                        self.out,
                        "  br i1 {exact}, label %{}, label %{}",
                        &store_f[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &store_f[1..]).ok();
                    let q = self.tmp("q");
                    writeln!(self.out, "  {q} = sdiv i32 {a}, {b}").ok();
                    let boxed = self.box_i32(&q);
                    self.emit_store_acc(&boxed);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_num_binop(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {lhs}, i64 {rhs}, ptr %acc)",
                        op::DIV
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::REM => {
                if let MirOperands::Reg(_) | MirOperands::ImmI8(_) = inst.operands {
                    let (lhs, rhs) = match inst.operands {
                        MirOperands::Reg(r) => (self.emit_load_reg(r), self.emit_load_acc()),
                        MirOperands::ImmI8(n) => {
                            let bits = TAG_INT32 | (n as i32 as u32 as u64);
                            (self.emit_load_acc(), bits.to_string())
                        }
                        _ => unreachable!(),
                    };
                    let both = self.emit_i32_check(&lhs, &rhs);
                    let fast = self.tmp("fast");
                    let slow = self.tmp("slow");
                    let done = self.tmp("done");
                    writeln!(
                        self.out,
                        "  br i1 {both}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let a = self.tmp("ai");
                    let b = self.tmp("bi");
                    writeln!(self.out, "  {a} = trunc i64 {lhs} to i32").ok();
                    writeln!(self.out, "  {b} = trunc i64 {rhs} to i32").ok();
                    let ap = self.tmp("ap");
                    let bp = self.tmp("bp");
                    let okr = self.tmp("okr");
                    let do_rem = self.tmp("drm");
                    writeln!(self.out, "  {ap} = icmp sge i32 {a}, 0").ok();
                    writeln!(self.out, "  {bp} = icmp sgt i32 {b}, 0").ok();
                    writeln!(self.out, "  {okr} = and i1 {ap}, {bp}").ok();
                    writeln!(
                        self.out,
                        "  br i1 {okr}, label %{}, label %{}",
                        &do_rem[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &do_rem[1..]).ok();
                    let rm = self.tmp("rm");
                    writeln!(self.out, "  {rm} = srem i32 {a}, {b}").ok();
                    let boxed = self.box_i32(&rm);
                    self.emit_store_acc(&boxed);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_num_binop(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {lhs}, i64 {rhs}, ptr %acc)",
                        op::REM
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::POW => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.emit_load_reg(r);
                    let rhs = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_num_binop(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {lhs}, i64 {rhs}, ptr %acc)",
                        op::POW
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::BIT_AND | op::BIT_OR | op::BIT_XOR | op::SHL | op::SHR | op::USHR => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.emit_load_reg(r);
                    let rhs = self.emit_load_acc();
                    let both = self.emit_i32_check(&lhs, &rhs);
                    let fast = self.tmp("fast");
                    let slow = self.tmp("slow");
                    let done = self.tmp("done");
                    writeln!(
                        self.out,
                        "  br i1 {both}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let a = self.tmp("ai");
                    let b = self.tmp("bi");
                    writeln!(self.out, "  {a} = trunc i64 {lhs} to i32").ok();
                    writeln!(self.out, "  {b} = trunc i64 {rhs} to i32").ok();
                    let res = self.tmp("bres");
                    match inst.opcode {
                        op::BIT_AND => writeln!(self.out, "  {res} = and i32 {a}, {b}").ok(),
                        op::BIT_OR => writeln!(self.out, "  {res} = or i32 {a}, {b}").ok(),
                        op::BIT_XOR => writeln!(self.out, "  {res} = xor i32 {a}, {b}").ok(),
                        op::SHL => {
                            let m = self.tmp("bm");
                            writeln!(self.out, "  {m} = and i32 {b}, 31").ok();
                            writeln!(self.out, "  {res} = shl i32 {a}, {m}").ok()
                        }
                        op::SHR => {
                            let m = self.tmp("bm");
                            writeln!(self.out, "  {m} = and i32 {b}, 31").ok();
                            writeln!(self.out, "  {res} = ashr i32 {a}, {m}").ok()
                        }
                        _ => {
                            let m = self.tmp("bm");
                            writeln!(self.out, "  {m} = and i32 {b}, 31").ok();
                            writeln!(self.out, "  {res} = lshr i32 {a}, {m}").ok()
                        }
                    };
                    if inst.opcode == op::USHR {
                        let fits = self.tmp("fits");
                        let sf = self.tmp("sf");
                        writeln!(self.out, "  {fits} = icmp sge i32 {res}, 0").ok();
                        writeln!(
                            self.out,
                            "  br i1 {fits}, label %{}, label %{}",
                            &sf[1..],
                            &slow[1..]
                        )
                        .ok();
                        writeln!(self.out, "{}:", &sf[1..]).ok();
                    }
                    let boxed = self.box_i32(&res);
                    self.emit_store_acc(&boxed);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_bitop(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {lhs}, i64 {rhs}, ptr %acc)",
                        inst.opcode
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::LT | op::LE | op::GT | op::GE => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.emit_load_reg(r);
                    let rhs = self.emit_load_acc();
                    let both = self.emit_i32_check(&lhs, &rhs);
                    let fast = self.tmp("fast");
                    let slow = self.tmp("slow");
                    let done = self.tmp("done");
                    writeln!(
                        self.out,
                        "  br i1 {both}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let a = self.tmp("ai");
                    let b = self.tmp("bi");
                    let cmp = self.tmp("cmp");
                    let sel = self.tmp("sel");
                    writeln!(self.out, "  {a} = trunc i64 {lhs} to i32").ok();
                    writeln!(self.out, "  {b} = trunc i64 {rhs} to i32").ok();
                    let pred = match inst.opcode {
                        op::LT => "slt",
                        op::LE => "sle",
                        op::GT => "sgt",
                        _ => "sge",
                    };
                    writeln!(self.out, "  {cmp} = icmp {pred} i32 {a}, {b}").ok();
                    writeln!(
                        self.out,
                        "  {sel} = select i1 {cmp}, i64 {VAL_TRUE}, i64 {VAL_FALSE}"
                    )
                    .ok();
                    self.emit_store_acc(&sel);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_cmp(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {lhs}, i64 {rhs}, ptr %acc)",
                        inst.opcode
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::EQ | op::NE | op::STRICT_EQ | op::STRICT_NE => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.emit_load_reg(r);
                    let rhs = self.emit_load_acc();
                    let both = self.emit_i32_check(&lhs, &rhs);
                    let fast = self.tmp("fast");
                    let slow = self.tmp("slow");
                    let done = self.tmp("done");
                    writeln!(
                        self.out,
                        "  br i1 {both}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let cmp = self.tmp("eqc");
                    let sel = self.tmp("sel");
                    let pred = if matches!(inst.opcode, op::EQ | op::STRICT_EQ) {
                        "eq"
                    } else {
                        "ne"
                    };
                    writeln!(self.out, "  {cmp} = icmp {pred} i64 {lhs}, {rhs}").ok();
                    writeln!(
                        self.out,
                        "  {sel} = select i1 {cmp}, i64 {VAL_TRUE}, i64 {VAL_FALSE}"
                    )
                    .ok();
                    self.emit_store_acc(&sel);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_eq(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {lhs}, i64 {rhs}, ptr %acc)",
                        inst.opcode
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::NEG => {
                let v = self.emit_load_acc();
                let t = self.tmp("nt");
                let isi = self.tmp("ni");
                let fast = self.tmp("fast");
                let slow = self.tmp("slow");
                let done = self.tmp("done");
                writeln!(self.out, "  {t} = and i64 {v}, {TAG_MASK}").ok();
                writeln!(self.out, "  {isi} = icmp eq i64 {t}, {TAG_INT32}").ok();
                writeln!(
                    self.out,
                    "  br i1 {isi}, label %{}, label %{}",
                    &fast[1..],
                    &slow[1..]
                )
                .ok();
                writeln!(self.out, "{}:", &fast[1..]).ok();
                let i = self.tmp("i");
                let nz = self.tmp("nz");
                let nmin = self.tmp("nmin");
                let ok = self.tmp("nok");
                let sf = self.tmp("sf");
                writeln!(self.out, "  {i} = trunc i64 {v} to i32").ok();
                writeln!(self.out, "  {nz} = icmp ne i32 {i}, 0").ok();
                writeln!(self.out, "  {nmin} = icmp ne i32 {i}, -2147483648").ok();
                writeln!(self.out, "  {ok} = and i1 {nz}, {nmin}").ok();
                writeln!(
                    self.out,
                    "  br i1 {ok}, label %{}, label %{}",
                    &sf[1..],
                    &slow[1..]
                )
                .ok();
                writeln!(self.out, "{}:", &sf[1..]).ok();
                let neg = self.tmp("neg");
                writeln!(self.out, "  {neg} = sub i32 0, {i}").ok();
                let boxed = self.box_i32(&neg);
                self.emit_store_acc(&boxed);
                writeln!(self.out, "  br label %{}", &done[1..]).ok();
                writeln!(self.out, "{}:", &slow[1..]).ok();
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_unary(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {v}, ptr %acc)",
                    op::NEG
                )
                .ok();
                self.emit_check_status(&st, pc);
                writeln!(self.out, "  br label %{}", &done[1..]).ok();
                writeln!(self.out, "{}:", &done[1..]).ok();
            }
            op::INC | op::DEC => {
                let MirOperands::Reg(r) = inst.operands else {
                    return;
                };
                let is_inc = inst.opcode == op::INC;
                let v = self.emit_load_acc();
                let tag = self.tmp("ut");
                let is_i32 = self.tmp("ui");
                let i = self.tmp("uv");
                let lim = if is_inc { i32::MAX } else { i32::MIN };
                let ok_lim = self.tmp("ul");
                let fast = self.tmp("ufast");
                let slow = self.tmp("uslow");
                let done = self.tmp("udone");
                let is_fast = self.tmp("uf");
                writeln!(self.out, "  {tag} = and i64 {v}, {TAG_MASK}").ok();
                writeln!(self.out, "  {is_i32} = icmp eq i64 {tag}, {TAG_INT32}").ok();
                writeln!(self.out, "  {i} = trunc i64 {v} to i32").ok();
                writeln!(self.out, "  {ok_lim} = icmp ne i32 {i}, {lim}").ok();
                writeln!(self.out, "  {is_fast} = and i1 {is_i32}, {ok_lim}").ok();
                writeln!(
                    self.out,
                    "  br i1 {is_fast}, label %{}, label %{}",
                    &fast[1..],
                    &slow[1..]
                )
                .ok();
                writeln!(self.out, "{}:", &fast[1..]).ok();
                self.emit_store_reg(r, &v);
                let res_i = self.tmp("ur");
                let delta = if is_inc { 1 } else { -1 };
                writeln!(self.out, "  {res_i} = add i32 {i}, {delta}").ok();
                let boxed = self.box_i32(&res_i);
                self.emit_store_acc(&boxed);
                writeln!(self.out, "  br label %{}", &done[1..]).ok();
                writeln!(self.out, "{}:", &slow[1..]).ok();
                let rp = self.tmp("urp");
                writeln!(
                    self.out,
                    "  {rp} = getelementptr inbounds [{} x i64], ptr %regs, i64 0, i64 {r}",
                    self.func.frame_size.max(1)
                )
                .ok();
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_update(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {v}, ptr {rp}, ptr %acc)",
                    inst.opcode
                )
                .ok();
                self.emit_check_status(&st, pc);
                writeln!(self.out, "  br label %{}", &done[1..]).ok();
                writeln!(self.out, "{}:", &done[1..]).ok();
            }
            op::POS => {
                let v = self.emit_load_acc();
                let is_f64 = self.tmp("pf");
                let tag = self.tmp("pt");
                let is_i32 = self.tmp("pi");
                let is_num = self.tmp("pn");
                let slow = self.tmp("slow");
                let done = self.tmp("done");
                writeln!(self.out, "  {is_f64} = icmp ult i64 {v}, {TAG_BASE}").ok();
                writeln!(self.out, "  {tag} = and i64 {v}, {TAG_MASK}").ok();
                writeln!(self.out, "  {is_i32} = icmp eq i64 {tag}, {TAG_INT32}").ok();
                writeln!(self.out, "  {is_num} = or i1 {is_f64}, {is_i32}").ok();
                writeln!(
                    self.out,
                    "  br i1 {is_num}, label %{}, label %{}",
                    &done[1..],
                    &slow[1..]
                )
                .ok();
                writeln!(self.out, "{}:", &slow[1..]).ok();
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_unary(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {v}, ptr %acc)",
                    op::POS
                )
                .ok();
                self.emit_check_status(&st, pc);
                writeln!(self.out, "  br label %{}", &done[1..]).ok();
                writeln!(self.out, "{}:", &done[1..]).ok();
            }
            op::BIT_NOT => {
                let v = self.emit_load_acc();
                let tag = self.tmp("bt");
                let is_i32 = self.tmp("bi");
                let fast = self.tmp("fast");
                let slow = self.tmp("slow");
                let done = self.tmp("done");
                writeln!(self.out, "  {tag} = and i64 {v}, {TAG_MASK}").ok();
                writeln!(self.out, "  {is_i32} = icmp eq i64 {tag}, {TAG_INT32}").ok();
                writeln!(
                    self.out,
                    "  br i1 {is_i32}, label %{}, label %{}",
                    &fast[1..],
                    &slow[1..]
                )
                .ok();
                writeln!(self.out, "{}:", &fast[1..]).ok();
                let i = self.tmp("i");
                let inv = self.tmp("inv");
                writeln!(self.out, "  {i} = trunc i64 {v} to i32").ok();
                writeln!(self.out, "  {inv} = xor i32 {i}, -1").ok();
                let boxed = self.box_i32(&inv);
                self.emit_store_acc(&boxed);
                writeln!(self.out, "  br label %{}", &done[1..]).ok();
                writeln!(self.out, "{}:", &slow[1..]).ok();
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_unary(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {v}, ptr %acc)",
                    op::BIT_NOT
                )
                .ok();
                self.emit_check_status(&st, pc);
                writeln!(self.out, "  br label %{}", &done[1..]).ok();
                writeln!(self.out, "{}:", &done[1..]).ok();
            }
            op::LOG_NOT => {
                let v = self.emit_load_acc();
                let is_true = self.emit_truthy(&v);
                let sel = self.tmp("notv");
                writeln!(
                    self.out,
                    "  {sel} = select i1 {is_true}, i64 {VAL_FALSE}, i64 {VAL_TRUE}"
                )
                .ok();
                self.emit_store_acc(&sel);
            }
            op::TYPEOF => {
                let v = self.emit_load_acc();
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_unary(ptr %rt, i32 {fn_idx}, i32 {pc}, i8 {}, i64 {v}, ptr %acc)",
                    inst.opcode
                )
                .ok();
                self.emit_check_status(&st, pc);
            }
            op::IN => {
                if let MirOperands::Reg(r) = inst.operands {
                    let key = self.emit_load_reg(r);
                    let obj = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_in(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {key}, i64 {obj}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::INSTANCEOF => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.emit_load_reg(r);
                    let ctor = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_instanceof(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {lhs}, i64 {ctor}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::LOAD_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let gsp = self.tmp("gsp");
                    let gs = self.tmp("gs");
                    let icpp = self.tmp("icpp");
                    let icp = self.tmp("icp");
                    let ic_byte_off = (a as i64) * (GLOBAL_IC_STRIDE as i64);
                    let ice = self.tmp("ice");
                    let ic_shp_off = ic_byte_off + (GLOBAL_IC_OFFSET_LOAD_SHAPE as i64);
                    let ics = self.tmp("ics");
                    let nz = self.tmp("gnz");
                    let eq = self.tmp("geq");
                    let hit = self.tmp("ghit");
                    let fast = self.tmp("gfast");
                    let slow = self.tmp("gslow");
                    let done = self.tmp("gdone");
                    writeln!(
                        self.out,
                        "  {gsp} = getelementptr inbounds i8, ptr %rt, i64 {RT_OFFSET_GLOBAL_SHAPE}"
                    )
                    .ok();
                    writeln!(self.out, "  {gs} = load i32, ptr {gsp}, align 4").ok();
                    writeln!(
                        self.out,
                        "  {icpp} = getelementptr inbounds i8, ptr %rt, i64 {RT_OFFSET_GLOBAL_IC_PTR}"
                    )
                    .ok();
                    writeln!(self.out, "  {icp} = load ptr, ptr {icpp}, align 8").ok();
                    writeln!(
                        self.out,
                        "  {ice} = getelementptr inbounds i8, ptr {icp}, i64 {ic_shp_off}"
                    )
                    .ok();
                    writeln!(self.out, "  {ics} = load i32, ptr {ice}, align 4").ok();
                    writeln!(self.out, "  {nz} = icmp ne i32 {gs}, 0").ok();
                    writeln!(self.out, "  {eq} = icmp eq i32 {gs}, {ics}").ok();
                    writeln!(self.out, "  {hit} = and i1 {nz}, {eq}").ok();
                    writeln!(
                        self.out,
                        "  br i1 {hit}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let slotp = self.tmp("gslp");
                    let slot32 = self.tmp("gsl");
                    let slot64 = self.tmp("gsl64");
                    let ovfpp = self.tmp("govpp");
                    let ovfp = self.tmp("govp");
                    let vp = self.tmp("gvp");
                    let val = self.tmp("gv");
                    let slot_off = ic_byte_off + (GLOBAL_IC_OFFSET_OVF_SLOT as i64);
                    writeln!(
                        self.out,
                        "  {slotp} = getelementptr inbounds i8, ptr {icp}, i64 {slot_off}"
                    )
                    .ok();
                    writeln!(self.out, "  {slot32} = load i32, ptr {slotp}, align 4").ok();
                    writeln!(self.out, "  {slot64} = zext i32 {slot32} to i64").ok();
                    writeln!(
                        self.out,
                        "  {ovfpp} = getelementptr inbounds i8, ptr %rt, i64 {RT_OFFSET_GLOBAL_OVF_PTR}"
                    )
                    .ok();
                    writeln!(self.out, "  {ovfp} = load ptr, ptr {ovfpp}, align 8").ok();
                    writeln!(
                        self.out,
                        "  {vp} = getelementptr inbounds i64, ptr {ovfp}, i64 {slot64}"
                    )
                    .ok();
                    writeln!(self.out, "  {val} = load i64, ptr {vp}, align 8").ok();
                    self.emit_store_acc(&val);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_load_global(ptr %rt, i32 {fn_idx}, i32 {pc}, i32 {a}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::STORE_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let v = self.emit_load_acc();
                    let gsp = self.tmp("gsp");
                    let gs = self.tmp("gs");
                    let icpp = self.tmp("icpp");
                    let icp = self.tmp("icp");
                    let ic_byte_off = (a as i64) * (GLOBAL_IC_STRIDE as i64);
                    let ice = self.tmp("ice");
                    let ic_shp_off = ic_byte_off + (GLOBAL_IC_OFFSET_STORE_SHAPE as i64);
                    let ics = self.tmp("ics");
                    let nz = self.tmp("gnz");
                    let eq = self.tmp("geq");
                    let hit = self.tmp("ghit");
                    let fast = self.tmp("gfast");
                    let slow = self.tmp("gslow");
                    let done = self.tmp("gdone");
                    writeln!(
                        self.out,
                        "  {gsp} = getelementptr inbounds i8, ptr %rt, i64 {RT_OFFSET_GLOBAL_SHAPE}"
                    )
                    .ok();
                    writeln!(self.out, "  {gs} = load i32, ptr {gsp}, align 4").ok();
                    writeln!(
                        self.out,
                        "  {icpp} = getelementptr inbounds i8, ptr %rt, i64 {RT_OFFSET_GLOBAL_IC_PTR}"
                    )
                    .ok();
                    writeln!(self.out, "  {icp} = load ptr, ptr {icpp}, align 8").ok();
                    writeln!(
                        self.out,
                        "  {ice} = getelementptr inbounds i8, ptr {icp}, i64 {ic_shp_off}"
                    )
                    .ok();
                    writeln!(self.out, "  {ics} = load i32, ptr {ice}, align 4").ok();
                    writeln!(self.out, "  {nz} = icmp ne i32 {gs}, 0").ok();
                    writeln!(self.out, "  {eq} = icmp eq i32 {gs}, {ics}").ok();
                    writeln!(self.out, "  {hit} = and i1 {nz}, {eq}").ok();
                    writeln!(
                        self.out,
                        "  br i1 {hit}, label %{}, label %{}",
                        &fast[1..],
                        &slow[1..]
                    )
                    .ok();
                    writeln!(self.out, "{}:", &fast[1..]).ok();
                    let slotp = self.tmp("gslp");
                    let slot32 = self.tmp("gsl");
                    let slot64 = self.tmp("gsl64");
                    let ovfpp = self.tmp("govpp");
                    let ovfp = self.tmp("govp");
                    let vp = self.tmp("gvp");
                    let slot_off = ic_byte_off + (GLOBAL_IC_OFFSET_OVF_SLOT as i64);
                    writeln!(
                        self.out,
                        "  {slotp} = getelementptr inbounds i8, ptr {icp}, i64 {slot_off}"
                    )
                    .ok();
                    writeln!(self.out, "  {slot32} = load i32, ptr {slotp}, align 4").ok();
                    writeln!(self.out, "  {slot64} = zext i32 {slot32} to i64").ok();
                    writeln!(
                        self.out,
                        "  {ovfpp} = getelementptr inbounds i8, ptr %rt, i64 {RT_OFFSET_GLOBAL_OVF_PTR}"
                    )
                    .ok();
                    writeln!(self.out, "  {ovfp} = load ptr, ptr {ovfpp}, align 8").ok();
                    writeln!(
                        self.out,
                        "  {vp} = getelementptr inbounds i64, ptr {ovfp}, i64 {slot64}"
                    )
                    .ok();
                    writeln!(self.out, "  store i64 {v}, ptr {vp}, align 8").ok();
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &slow[1..]).ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_store_global(ptr %rt, i32 {fn_idx}, i32 {pc}, i32 {a}, i64 {v}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                    writeln!(self.out, "  br label %{}", &done[1..]).ok();
                    writeln!(self.out, "{}:", &done[1..]).ok();
                }
            }
            op::DECL_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_decl_global(ptr %rt, i32 {a})"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::TYPEOF_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_typeof_global(ptr %rt, i32 {fn_idx}, i32 {pc}, i32 {a}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::GET_PROP => {
                if let MirOperands::Atom(a) = inst.operands {
                    let v = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_get_prop(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {v}, i32 {a}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::SET_PROP => {
                if let MirOperands::RegAtom(r, a) = inst.operands {
                    let obj = self.emit_load_reg(r);
                    let v = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_set_prop(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {obj}, i32 {a}, i64 {v}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::GET_ELEM => {
                if let MirOperands::Reg(r) = inst.operands {
                    let obj = self.emit_load_reg(r);
                    let key = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_get_elem(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {obj}, i64 {key}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::SET_ELEM => {
                if let MirOperands::RegReg(r_obj, r_key) = inst.operands {
                    let obj = self.emit_load_reg(r_obj);
                    let key = self.emit_load_reg(r_key);
                    let v = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_set_elem(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {obj}, i64 {key}, i64 {v}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::NEW_OBJ => {
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_new_obj(ptr %rt, ptr %acc)"
                )
                .ok();
                self.emit_check_status(&st, pc);
            }
            op::NEW_ARRAY => {
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_new_array(ptr %rt, ptr %acc)"
                )
                .ok();
                self.emit_check_status(&st, pc);
            }
            op::ARRAY_PUSH => {
                if let MirOperands::Reg(r) = inst.operands {
                    let arr = self.emit_load_reg(r);
                    let v = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_array_push(ptr %rt, i64 {arr}, i64 {v})"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::MAKE_CELL => {
                if let MirOperands::Reg(r) = inst.operands {
                    let init = self.emit_load_acc();
                    let cp = self.tmp("cp");
                    writeln!(
                        self.out,
                        "  {cp} = getelementptr inbounds [{} x i64], ptr %regs, i64 0, i64 {r}",
                        self.func.frame_size.max(1)
                    )
                    .ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_make_cell(ptr %rt, i64 {init}, ptr {cp})"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::LOAD_CELL => {
                if let MirOperands::Reg(r) = inst.operands {
                    let cell = self.emit_load_reg(r);
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_load_cell(ptr %rt, i64 {cell}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::STORE_CELL => {
                if let MirOperands::Reg(r) = inst.operands {
                    let cell = self.emit_load_reg(r);
                    let v = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_store_cell(ptr %rt, i64 {cell}, i64 {v})"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::LOAD_UPVAL => {
                if let MirOperands::Upval(u) = inst.operands {
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_load_upval(ptr %rt, i32 {u}, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::STORE_UPVAL => {
                if let MirOperands::Upval(u) = inst.operands {
                    let v = self.emit_load_acc();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_store_upval(ptr %rt, i32 {u}, i64 {v})"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::MAKE_CLOSURE => {
                if let MirOperands::FnIdx(child) = inst.operands {
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_make_closure(ptr %rt, i32 {child}, ptr %regs, i32 {}, ptr %acc)",
                        self.func.frame_size
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::CALL => {
                if let MirOperands::RegCount(base, argc) = inst.operands {
                    let callee = self.emit_load_acc();
                    let ap = self.tmp("ap");
                    writeln!(
                        self.out,
                        "  {ap} = getelementptr inbounds [{} x i64], ptr %regs, i64 0, i64 {base}",
                        self.func.frame_size.max(1)
                    )
                    .ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_call(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {callee}, i64 -1, ptr {ap}, i32 {argc}, i32 0, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::CONSTRUCT => {
                if let MirOperands::RegCount(base, argc) = inst.operands {
                    let callee = self.emit_load_acc();
                    let ap = self.tmp("ap");
                    writeln!(
                        self.out,
                        "  {ap} = getelementptr inbounds [{} x i64], ptr %regs, i64 0, i64 {base}",
                        self.func.frame_size.max(1)
                    )
                    .ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_call(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {callee}, i64 {VAL_UNDEFINED}, ptr {ap}, i32 {argc}, i32 1, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::CALL_METHOD => {
                if let MirOperands::RegRegCount(r_callee, r_recv, argc) = inst.operands {
                    let base = r_recv + 1;
                    let args_start = if base == r_callee {
                        base + 1
                    } else {
                        r_callee + 1
                    };
                    let callee = self.emit_load_reg(r_callee);
                    let recv = self.emit_load_reg(r_recv);
                    let ap = self.tmp("ap");
                    let args_idx =
                        (args_start as usize).min(self.func.frame_size.max(1) as usize - 1);
                    writeln!(
                        self.out,
                        "  {ap} = getelementptr inbounds [{} x i64], ptr %regs, i64 0, i64 {args_idx}",
                        self.func.frame_size.max(1)
                    )
                    .ok();
                    let st = self.tmp("st");
                    writeln!(
                        self.out,
                        "  {st} = call i32 @negu_aot_rt_call(ptr %rt, i32 {fn_idx}, i32 {pc}, i64 {callee}, i64 {recv}, ptr {ap}, i32 {argc}, i32 0, ptr %acc)"
                    )
                    .ok();
                    self.emit_check_status(&st, pc);
                }
            }
            op::JMP => {
                if let MirOperands::Jump {
                    target_block,
                    target_pc,
                    ..
                } = inst.operands
                {
                    if target_pc == 0 {
                        self.emit_budget_check(1, target_pc);
                    }
                    writeln!(self.out, "  br label %bb{target_block}").ok();
                    self.cur_terminated = true;
                }
            }
            op::JMP_FALSE | op::JMP_TRUE => {
                if let MirOperands::Jump {
                    target_block,
                    target_pc,
                    ..
                } = inst.operands
                {
                    let v = self.emit_load_acc();
                    let is_true = self.emit_truthy(&v);
                    let take = if inst.opcode == op::JMP_TRUE {
                        is_true
                    } else {
                        let inv = self.tmp("inv");
                        writeln!(self.out, "  {inv} = xor i1 {is_true}, true").ok();
                        inv
                    };
                    let fall = self.tmp("fall");
                    if target_pc == 0 {
                        let taken = self.tmp("tk");
                        writeln!(
                            self.out,
                            "  br i1 {take}, label %{}, label %{}",
                            &taken[1..],
                            &fall[1..]
                        )
                        .ok();
                        writeln!(self.out, "{}:", &taken[1..]).ok();
                        self.emit_budget_check(1, target_pc);
                        writeln!(self.out, "  br label %bb{target_block}").ok();
                    } else {
                        writeln!(
                            self.out,
                            "  br i1 {take}, label %bb{target_block}, label %{}",
                            &fall[1..]
                        )
                        .ok();
                    }
                    writeln!(self.out, "{}:", &fall[1..]).ok();
                }
            }
            op::JMP_NULLISH => {
                if let MirOperands::Jump {
                    target_block,
                    target_pc,
                    ..
                } = inst.operands
                {
                    let v = self.emit_load_acc();
                    let iu = self.tmp("iu");
                    let in_ = self.tmp("in");
                    let nul = self.tmp("nul");
                    let fall = self.tmp("fall");
                    writeln!(self.out, "  {iu} = icmp eq i64 {v}, {VAL_UNDEFINED}").ok();
                    writeln!(self.out, "  {in_} = icmp eq i64 {v}, {VAL_NULL}").ok();
                    writeln!(self.out, "  {nul} = or i1 {iu}, {in_}").ok();
                    if target_pc == 0 {
                        let tk = self.tmp("tk");
                        writeln!(
                            self.out,
                            "  br i1 {nul}, label %{}, label %{}",
                            &tk[1..],
                            &fall[1..]
                        )
                        .ok();
                        writeln!(self.out, "{}:", &tk[1..]).ok();
                        self.emit_budget_check(1, target_pc);
                        writeln!(self.out, "  br label %bb{target_block}").ok();
                    } else {
                        writeln!(
                            self.out,
                            "  br i1 {nul}, label %bb{target_block}, label %{}",
                            &fall[1..]
                        )
                        .ok();
                    }
                    writeln!(self.out, "{}:", &fall[1..]).ok();
                }
            }
            op::RET => {
                let v = self.emit_load_acc();
                writeln!(self.out, "  store i64 {v}, ptr %out_ret, align 8").ok();
                writeln!(
                    self.out,
                    "  call void @negu_aot_rt_frame_leave(ptr %rt, ptr %frame)"
                )
                .ok();
                writeln!(self.out, "  ret i32 {AOT_OK}").ok();
                self.cur_terminated = true;
            }
            op::THROW => {
                let v = self.emit_load_acc();
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_throw_val(ptr %rt, i64 {v})"
                )
                .ok();
                self.emit_check_status(&st, pc);
                writeln!(self.out, "  unreachable").ok();
                self.cur_terminated = true;
            }
            _ => {
                let v = self.emit_load_acc();
                let st = self.tmp("st");
                writeln!(
                    self.out,
                    "  {st} = call i32 @negu_aot_rt_exec_cold(ptr %rt, i32 {fn_idx}, i32 {pc}, ptr %regs, i32 {}, i64 {v}, ptr %acc)",
                    self.func.frame_size
                )
                .ok();
                self.emit_check_status(&st, pc);
            }
        }
    }

    fn emit_truthy(&mut self, v: &str) -> String {
        let f_false = self.tmp("ff");
        let f_null = self.tmp("fn");
        let f_undef = self.tmp("fu");
        let f_z = self.tmp("fz");
        let f1 = self.tmp("f1");
        let f2 = self.tmp("f2");
        let falsy = self.tmp("falsy");
        let is_t = self.tmp("ist");
        let tag = self.tmp("tag");
        let is_i = self.tmp("isi");
        let truthy = self.tmp("truthy");
        let out_ptr = self.tmp("bp");
        let b_falsy = self.tmp("bf");
        let b_chk = self.tmp("bc");
        let b_true = self.tmp("bt");
        let b_slow = self.tmp("bs");
        let b_end = self.tmp("be");
        writeln!(self.out, "  {out_ptr} = alloca i1, align 1").ok();
        writeln!(self.out, "  {f_false} = icmp eq i64 {v}, {VAL_FALSE}").ok();
        writeln!(self.out, "  {f_null} = icmp eq i64 {v}, {VAL_NULL}").ok();
        writeln!(self.out, "  {f_undef} = icmp eq i64 {v}, {VAL_UNDEFINED}").ok();
        writeln!(self.out, "  {f_z} = icmp eq i64 {v}, {TAG_INT32}").ok();
        writeln!(self.out, "  {f1} = or i1 {f_false}, {f_null}").ok();
        writeln!(self.out, "  {f2} = or i1 {f_undef}, {f_z}").ok();
        writeln!(self.out, "  {falsy} = or i1 {f1}, {f2}").ok();
        writeln!(
            self.out,
            "  br i1 {falsy}, label %{}, label %{}",
            &b_falsy[1..],
            &b_chk[1..]
        )
        .ok();
        writeln!(self.out, "{}:", &b_falsy[1..]).ok();
        writeln!(self.out, "  store i1 false, ptr {out_ptr}").ok();
        writeln!(self.out, "  br label %{}", &b_end[1..]).ok();
        writeln!(self.out, "{}:", &b_chk[1..]).ok();
        writeln!(self.out, "  {is_t} = icmp eq i64 {v}, {VAL_TRUE}").ok();
        writeln!(self.out, "  {tag} = and i64 {v}, {TAG_MASK}").ok();
        writeln!(self.out, "  {is_i} = icmp eq i64 {tag}, {TAG_INT32}").ok();
        writeln!(self.out, "  {truthy} = or i1 {is_t}, {is_i}").ok();
        writeln!(
            self.out,
            "  br i1 {truthy}, label %{}, label %{}",
            &b_true[1..],
            &b_slow[1..]
        )
        .ok();
        writeln!(self.out, "{}:", &b_true[1..]).ok();
        writeln!(self.out, "  store i1 true, ptr {out_ptr}").ok();
        writeln!(self.out, "  br label %{}", &b_end[1..]).ok();
        writeln!(self.out, "{}:", &b_slow[1..]).ok();
        let sb = self.tmp("sb");
        let sbool = self.tmp("sbool");
        writeln!(
            self.out,
            "  {sb} = call i32 @negu_aot_rt_to_bool(ptr %rt, i64 {v})"
        )
        .ok();
        writeln!(self.out, "  {sbool} = icmp ne i32 {sb}, 0").ok();
        writeln!(self.out, "  store i1 {sbool}, ptr {out_ptr}").ok();
        writeln!(self.out, "  br label %{}", &b_end[1..]).ok();
        writeln!(self.out, "{}:", &b_end[1..]).ok();
        let res = self.tmp("br");
        writeln!(self.out, "  {res} = load i1, ptr {out_ptr}").ok();
        res
    }
}

fn emit_function(
    out: &mut String,
    func: &MirFunction,
    verified: &VerifiedModule,
) -> Result<(), String> {
    let fsize = func.frame_size.max(1);
    writeln!(
        out,
        "define internal i32 @negu_fn_{}(ptr %rt, i64 %closure_bits, i64 %this_bits, ptr %args_ptr, i32 %argc, ptr %out_ret) {{",
        func.fn_idx
    )
    .ok();
    writeln!(out, "entry:").ok();
    writeln!(out, "  %frame = alloca [48 x i8], align 8").ok();
    writeln!(out, "  %regs = alloca [{fsize} x i64], align 8").ok();
    writeln!(out, "  %acc = alloca i64, align 8").ok();
    writeln!(out, "  store i64 {VAL_UNDEFINED}, ptr %acc, align 8").ok();
    for r in 0..fsize {
        writeln!(
            out,
            "  %init_p{r} = getelementptr inbounds [{fsize} x i64], ptr %regs, i64 0, i64 {r}"
        )
        .ok();
        writeln!(out, "  store i64 {VAL_UNDEFINED}, ptr %init_p{r}, align 8").ok();
    }
    let copy_max = (func.arity as usize).min(func.frame_size as usize);
    for a in 0..copy_max {
        writeln!(out, "  %has_a{a} = icmp ugt i32 %argc, {a}").ok();
        writeln!(out, "  br i1 %has_a{a}, label %cp_a{a}, label %nc_a{a}").ok();
        writeln!(out, "cp_a{a}:").ok();
        writeln!(
            out,
            "  %ap{a} = getelementptr inbounds i64, ptr %args_ptr, i64 {a}"
        )
        .ok();
        writeln!(out, "  %av{a} = load i64, ptr %ap{a}, align 8").ok();
        writeln!(
            out,
            "  %dp{a} = getelementptr inbounds [{fsize} x i64], ptr %regs, i64 0, i64 {a}"
        )
        .ok();
        writeln!(out, "  store i64 %av{a}, ptr %dp{a}, align 8").ok();
        writeln!(out, "  br label %nc_a{a}").ok();
        writeln!(out, "nc_a{a}:").ok();
    }
    writeln!(
        out,
        "  %ent_st = call i32 @negu_aot_rt_frame_enter(ptr %rt, ptr %frame, ptr %regs, i32 {fsize}, i32 {}, i64 %closure_bits, i64 %this_bits)",
        func.fn_idx
    )
    .ok();
    writeln!(out, "  %ent_ok = icmp eq i32 %ent_st, {AOT_OK}").ok();
    writeln!(out, "  br i1 %ent_ok, label %bb0, label %ent_fail").ok();
    writeln!(out, "ent_fail:").ok();
    writeln!(out, "  ret i32 %ent_st").ok();

    let mut em = FnEmitter {
        out,
        func,
        verified,
        next_tmp: 0,
        cur_terminated: false,
    };
    for blk in &func.blocks {
        writeln!(em.out, "bb{}:", blk.id).ok();
        em.cur_terminated = false;
        for (inst, charge) in blk.charged_instructions() {
            if em.cur_terminated {
                break;
            }
            if charge {
                em.emit_budget_check(1, inst.pc);
            }
            em.emit_inst(inst);
        }
        if !em.cur_terminated {
            if let Some(ft) = blk.fallthrough {
                writeln!(em.out, "  br label %bb{ft}").ok();
            } else {
                let v = em.emit_load_acc();
                writeln!(em.out, "  store i64 {v}, ptr %out_ret, align 8").ok();
                writeln!(
                    em.out,
                    "  call void @negu_aot_rt_frame_leave(ptr %rt, ptr %frame)"
                )
                .ok();
                writeln!(em.out, "  ret i32 {AOT_OK}").ok();
            }
        }
    }
    writeln!(out, "}}\n").ok();
    Ok(())
}
