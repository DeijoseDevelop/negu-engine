//! Backend AOT Cranelift: genera archivos objeto `.o` en proceso desde el
//! mismo MIR común (`negu-aot-mir`) y runtime (`negu-aot-rt`) (`ADR-0033`).
//! Aislado tras la feature `cranelift` de `backends/negu-aot/` (jamás en el
//! workspace raíz). Cero `unsafe`.

#![allow(deprecated)]

use std::collections::BTreeMap;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    AbiParam, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind, types,
};
use cranelift_codegen::isa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use negu_aot_mir::{AotEligibility, MirFunction, MirInst, MirModule, MirOperands};
use negu_bytecode::{Constant, VerifiedModule, op};
use target_lexicon::Triple;

use crate::{
    AOT_FRAME_BYTES, AOT_OK, AOT_THROWN, CANONICAL_NAN, GLOBAL_IC_OFFSET_LOAD_SHAPE,
    GLOBAL_IC_OFFSET_OVF_SLOT, GLOBAL_IC_OFFSET_STORE_SHAPE, GLOBAL_IC_STRIDE, OptLevel,
    RT_OFFSET_GLOBAL_IC_PTR, RT_OFFSET_GLOBAL_OVF_PTR, RT_OFFSET_GLOBAL_SHAPE, TAG_BASE, TAG_INT32,
    TAG_MASK, VAL_FALSE, VAL_HOLE, VAL_NULL, VAL_TRUE, VAL_UNDEFINED, VAL_UNINIT,
};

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

struct RtFuncs {
    main_entry: FuncId,
    frame_enter: FuncId,
    frame_leave: FuncId,
    check_budget: FuncId,
    take_exc: FuncId,
    throw_val: FuncId,
    throw_tdz: FuncId,
    load_const: FuncId,
    to_bool: FuncId,
    add: FuncId,
    num_binop: FuncId,
    bitop: FuncId,
    cmp: FuncId,
    eq: FuncId,
    unary: FuncId,
    update: FuncId,
    op_in: FuncId,
    op_instanceof: FuncId,
    load_global: FuncId,
    store_global: FuncId,
    decl_global: FuncId,
    typeof_global: FuncId,
    get_prop: FuncId,
    set_prop: FuncId,
    get_elem: FuncId,
    set_elem: FuncId,
    new_obj: FuncId,
    new_array: FuncId,
    array_push: FuncId,
    make_cell: FuncId,
    load_cell: FuncId,
    store_cell: FuncId,
    load_upval: FuncId,
    store_upval: FuncId,
    make_closure: FuncId,
    call: FuncId,
    exec_cold: FuncId,
}

fn decl_import(
    module: &mut ObjectModule,
    name: &str,
    params: &[types::Type],
    ret: Option<types::Type>,
) -> Result<FuncId, String> {
    let mut sig = module.make_signature();
    for &p in params {
        sig.params.push(AbiParam::new(p));
    }
    if let Some(r) = ret {
        sig.returns.push(AbiParam::new(r));
    }
    module
        .declare_function(name, Linkage::Import, &sig)
        .map_err(|e| format!("declarar {name}: {e}"))
}

fn declare_rt(module: &mut ObjectModule, ptr: types::Type) -> Result<RtFuncs, String> {
    let i8t = types::I8;
    let i32t = types::I32;
    let i64t = types::I64;
    Ok(RtFuncs {
        main_entry: decl_import(
            module,
            "negu_aot_main_entry",
            &[i32t, ptr, ptr, i64t, ptr, i64t],
            Some(i32t),
        )?,
        frame_enter: decl_import(
            module,
            "negu_aot_rt_frame_enter",
            &[ptr, ptr, ptr, i32t, i32t, i64t, i64t],
            Some(i32t),
        )?,
        frame_leave: decl_import(module, "negu_aot_rt_frame_leave", &[ptr, ptr], None)?,
        check_budget: decl_import(module, "negu_aot_rt_check_budget", &[ptr, i32t], Some(i32t))?,
        take_exc: decl_import(module, "negu_aot_rt_take_exc", &[ptr], Some(i64t))?,
        throw_val: decl_import(module, "negu_aot_rt_throw_val", &[ptr, i64t], Some(i32t))?,
        throw_tdz: decl_import(
            module,
            "negu_aot_rt_throw_tdz",
            &[ptr, i32t, i32t],
            Some(i32t),
        )?,
        load_const: decl_import(
            module,
            "negu_aot_rt_load_const",
            &[ptr, i32t, ptr],
            Some(i32t),
        )?,
        to_bool: decl_import(module, "negu_aot_rt_to_bool", &[ptr, i64t], Some(i32t))?,
        add: decl_import(
            module,
            "negu_aot_rt_add",
            &[ptr, i32t, i32t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        num_binop: decl_import(
            module,
            "negu_aot_rt_num_binop",
            &[ptr, i32t, i32t, i8t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        bitop: decl_import(
            module,
            "negu_aot_rt_bitop",
            &[ptr, i32t, i32t, i8t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        cmp: decl_import(
            module,
            "negu_aot_rt_cmp",
            &[ptr, i32t, i32t, i8t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        eq: decl_import(
            module,
            "negu_aot_rt_eq",
            &[ptr, i32t, i32t, i8t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        unary: decl_import(
            module,
            "negu_aot_rt_unary",
            &[ptr, i32t, i32t, i8t, i64t, ptr],
            Some(i32t),
        )?,
        update: decl_import(
            module,
            "negu_aot_rt_update",
            &[ptr, i32t, i32t, i8t, i64t, ptr, ptr],
            Some(i32t),
        )?,
        op_in: decl_import(
            module,
            "negu_aot_rt_in",
            &[ptr, i32t, i32t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        op_instanceof: decl_import(
            module,
            "negu_aot_rt_instanceof",
            &[ptr, i32t, i32t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        load_global: decl_import(
            module,
            "negu_aot_rt_load_global",
            &[ptr, i32t, i32t, i32t, ptr],
            Some(i32t),
        )?,
        store_global: decl_import(
            module,
            "negu_aot_rt_store_global",
            &[ptr, i32t, i32t, i32t, i64t, ptr],
            Some(i32t),
        )?,
        decl_global: decl_import(module, "negu_aot_rt_decl_global", &[ptr, i32t], Some(i32t))?,
        typeof_global: decl_import(
            module,
            "negu_aot_rt_typeof_global",
            &[ptr, i32t, i32t, i32t, ptr],
            Some(i32t),
        )?,
        get_prop: decl_import(
            module,
            "negu_aot_rt_get_prop",
            &[ptr, i32t, i32t, i64t, i32t, ptr],
            Some(i32t),
        )?,
        set_prop: decl_import(
            module,
            "negu_aot_rt_set_prop",
            &[ptr, i32t, i32t, i64t, i32t, i64t, ptr],
            Some(i32t),
        )?,
        get_elem: decl_import(
            module,
            "negu_aot_rt_get_elem",
            &[ptr, i32t, i32t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        set_elem: decl_import(
            module,
            "negu_aot_rt_set_elem",
            &[ptr, i32t, i32t, i64t, i64t, i64t, ptr],
            Some(i32t),
        )?,
        new_obj: decl_import(module, "negu_aot_rt_new_obj", &[ptr, ptr], Some(i32t))?,
        new_array: decl_import(module, "negu_aot_rt_new_array", &[ptr, ptr], Some(i32t))?,
        array_push: decl_import(
            module,
            "negu_aot_rt_array_push",
            &[ptr, i64t, i64t],
            Some(i32t),
        )?,
        make_cell: decl_import(
            module,
            "negu_aot_rt_make_cell",
            &[ptr, i64t, ptr],
            Some(i32t),
        )?,
        load_cell: decl_import(
            module,
            "negu_aot_rt_load_cell",
            &[ptr, i64t, ptr],
            Some(i32t),
        )?,
        store_cell: decl_import(
            module,
            "negu_aot_rt_store_cell",
            &[ptr, i64t, i64t],
            Some(i32t),
        )?,
        load_upval: decl_import(
            module,
            "negu_aot_rt_load_upval",
            &[ptr, i32t, ptr],
            Some(i32t),
        )?,
        store_upval: decl_import(
            module,
            "negu_aot_rt_store_upval",
            &[ptr, i32t, i64t],
            Some(i32t),
        )?,
        make_closure: decl_import(
            module,
            "negu_aot_rt_make_closure",
            &[ptr, i32t, ptr, i32t, ptr],
            Some(i32t),
        )?,
        call: decl_import(
            module,
            "negu_aot_rt_call",
            &[ptr, i32t, i32t, i64t, i64t, ptr, i32t, i32t, ptr],
            Some(i32t),
        )?,
        exec_cold: decl_import(
            module,
            "negu_aot_rt_exec_cold",
            &[ptr, i32t, i32t, ptr, i32t, i64t, ptr],
            Some(i32t),
        )?,
    })
}

pub fn compile_module(
    mir: &MirModule,
    verified: &VerifiedModule,
    nbc_bytes: &[u8],
    opt: OptLevel,
) -> Result<(Vec<u8>, String), String> {
    compile_for_target(mir, verified, nbc_bytes, opt, Triple::host())
}

fn compile_for_target(
    mir: &MirModule,
    verified: &VerifiedModule,
    nbc_bytes: &[u8],
    opt: OptLevel,
    target: Triple,
) -> Result<(Vec<u8>, String), String> {
    let mut flag_builder = settings::builder();
    let cl_opt = match opt {
        OptLevel::O0 => "none",
        OptLevel::O2 | OptLevel::O3 => "speed",
        OptLevel::Oz => "speed_and_size",
    };
    flag_builder
        .set("opt_level", cl_opt)
        .map_err(|e| format!("opt_level: {e}"))?;
    let arm64_coff = matches!(
        target.architecture,
        target_lexicon::Architecture::Aarch64(_)
    ) && target.binary_format == target_lexicon::BinaryFormat::Coff;
    let isa_builder = isa::lookup(target).map_err(|e| format!("ISA no soportada: {e}"))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| format!("finalizar ISA: {e}"))?;
    let ptr = isa.pointer_type();
    let fe_cfg = isa.frontend_config();

    let obj_builder =
        ObjectBuilder::new(isa, "negu_aot", cranelift_module::default_libcall_names())
            .map_err(|e| format!("ObjectBuilder: {e}"))?;
    let mut module = ObjectModule::new(obj_builder);
    let rt = declare_rt(&mut module, ptr)?;

    let mut fn_sig = module.make_signature();
    fn_sig.params.push(AbiParam::new(ptr));
    fn_sig.params.push(AbiParam::new(types::I64));
    fn_sig.params.push(AbiParam::new(types::I64));
    fn_sig.params.push(AbiParam::new(ptr));
    fn_sig.params.push(AbiParam::new(types::I32));
    fn_sig.params.push(AbiParam::new(ptr));
    fn_sig.returns.push(AbiParam::new(types::I32));

    let mut native_funcs: Vec<(u32, FuncId)> = Vec::new();
    for f in &mir.functions {
        if f.eligibility == AotEligibility::Native {
            let id = module
                .declare_function(&format!("negu_fn_{}", f.fn_idx), Linkage::Local, &fn_sig)
                .map_err(|e| format!("declarar negu_fn_{}: {e}", f.fn_idx))?;
            native_funcs.push((f.fn_idx, id));
        }
    }

    let mut fb_ctx = FunctionBuilderContext::new();
    let mut ctx = module.make_context();
    let mut ir_dump = String::new();
    let mut fn_idx_to_id: BTreeMap<u32, FuncId> = native_funcs.iter().copied().collect();

    for f in &mir.functions {
        if f.eligibility != AotEligibility::Native {
            continue;
        }
        let fid = fn_idx_to_id.remove(&f.fn_idx).ok_or("FuncId faltante")?;
        ctx.func.signature = fn_sig.clone();
        compile_function(
            &mut module,
            &mut ctx,
            &mut fb_ctx,
            &rt,
            ptr,
            fe_cfg,
            f,
            verified,
        )?;
        ir_dump.push_str(&format!(
            "; === negu_fn_{} ===\n{}\n",
            f.fn_idx,
            ctx.func.display()
        ));
        module
            .define_function(fid, &mut ctx)
            .map_err(|e| format!("definir negu_fn_{}: {e:?}", f.fn_idx))?;
        module.clear_context(&mut ctx);
    }

    // Datos embebidos `.nbc`.
    let nbc_data = module
        .declare_data("NEGU_AOT_NBC", Linkage::Local, false, false)
        .map_err(|e| format!("declarar NEGU_AOT_NBC: {e}"))?;
    let mut dd = DataDescription::new();
    dd.define(nbc_bytes.to_vec().into_boxed_slice());
    module
        .define_data(nbc_data, &dd)
        .map_err(|e| format!("definir NEGU_AOT_NBC: {e}"))?;

    // Tabla estática `NEGU_AOT_FNS`.
    let table_data = module
        .declare_data("NEGU_AOT_FNS", Linkage::Local, false, false)
        .map_err(|e| format!("declarar NEGU_AOT_FNS: {e}"))?;
    let entry_count = native_funcs.len();
    let mut tbytes = vec![0u8; entry_count.max(1) * 16];
    let mut tdd = DataDescription::new();
    for (i, &(fn_idx, _)) in native_funcs.iter().enumerate() {
        let off = i * 16;
        tbytes[off..off + 4].copy_from_slice(&fn_idx.to_le_bytes());
    }
    tdd.define(tbytes.into_boxed_slice());
    for (i, &(_, fid)) in native_funcs.iter().enumerate() {
        let gv = module.declare_func_in_data(fid, &mut tdd);
        tdd.write_function_addr((i * 16 + 8) as u32, gv);
    }
    module
        .define_data(table_data, &tdd)
        .map_err(|e| format!("definir NEGU_AOT_FNS: {e}"))?;

    // `main(argc, argv) -> i32`.
    let mut main_sig = module.make_signature();
    main_sig.params.push(AbiParam::new(types::I32));
    main_sig.params.push(AbiParam::new(ptr));
    main_sig.returns.push(AbiParam::new(types::I32));
    let main_id = module
        .declare_function("main", Linkage::Export, &main_sig)
        .map_err(|e| format!("declarar main: {e}"))?;
    ctx.func.signature = main_sig;
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        b.seal_block(entry);
        let argc = b.block_params(entry)[0];
        let argv = b.block_params(entry)[1];
        let nbc_gv = module.declare_data_in_func(nbc_data, b.func);
        let fns_gv = module.declare_data_in_func(table_data, b.func);
        if arm64_coff {
            // cranelift-object 0.138.2 no traduce ADRP+ADD a COFF. La forma
            // lejana conserva los símbolos locales y usa ARM64_ADDR64.
            for gv in [nbc_gv, fns_gv] {
                let cranelift_codegen::ir::GlobalValueData::Symbol { colocated, .. } =
                    &mut b.func.global_values[gv]
                else {
                    return Err("referencia COFF sin símbolo de datos".into());
                };
                *colocated = false;
            }
        }
        let nbc_ptr = b.ins().symbol_value(ptr, nbc_gv);
        let nbc_len = b.ins().iconst(types::I64, nbc_bytes.len() as i64);
        let fns_ptr = b.ins().symbol_value(ptr, fns_gv);
        let fns_len = b.ins().iconst(types::I64, entry_count as i64);
        let main_entry_ref = module.declare_func_in_func(rt.main_entry, b.func);
        let call = b.ins().call(
            main_entry_ref,
            &[argc, argv, nbc_ptr, nbc_len, fns_ptr, fns_len],
        );
        let ret = b.inst_results(call)[0];
        b.ins().return_(&[ret]);
        b.finalize(fe_cfg);
    }
    module
        .define_function(main_id, &mut ctx)
        .map_err(|e| format!("definir main: {e}"))?;
    module.clear_context(&mut ctx);

    let product = module.finish();
    let bytes = product.emit().map_err(|e| format!("emitir .o: {e}"))?;
    Ok((bytes, ir_dump))
}

struct ClEmitter<'a, 'b> {
    module: &'a mut ObjectModule,
    b: FunctionBuilder<'b>,
    rt: &'a RtFuncs,
    ptr: types::Type,
    func: &'a MirFunction,
    verified: &'a VerifiedModule,
    v_rt: cranelift_codegen::ir::Value,
    v_this: cranelift_codegen::ir::Value,
    v_out_ret: cranelift_codegen::ir::Value,
    ss_frame: cranelift_codegen::ir::StackSlot,
    ss_regs: cranelift_codegen::ir::StackSlot,
    ss_acc: cranelift_codegen::ir::StackSlot,
    blocks: Vec<cranelift_codegen::ir::Block>,
    cur_terminated: bool,
}

impl<'a, 'b> ClEmitter<'a, 'b> {
    fn rt_ref(&mut self, id: FuncId) -> cranelift_codegen::ir::FuncRef {
        self.module.declare_func_in_func(id, self.b.func)
    }

    fn regs_ptr(&mut self) -> cranelift_codegen::ir::Value {
        self.b.ins().stack_addr(self.ptr, self.ss_regs, 0)
    }

    fn reg_addr(&mut self, r: u16) -> cranelift_codegen::ir::Value {
        self.b
            .ins()
            .stack_addr(self.ptr, self.ss_regs, (r as i32) * 8)
    }

    fn frame_ptr(&mut self) -> cranelift_codegen::ir::Value {
        self.b.ins().stack_addr(self.ptr, self.ss_frame, 0)
    }

    fn acc_ptr(&mut self) -> cranelift_codegen::ir::Value {
        self.b.ins().stack_addr(self.ptr, self.ss_acc, 0)
    }

    fn load_reg(&mut self, r: u16) -> cranelift_codegen::ir::Value {
        self.b
            .ins()
            .stack_load(self.ptr, types::I64, self.ss_regs, (r as i32) * 8)
    }

    fn store_reg(&mut self, r: u16, v: cranelift_codegen::ir::Value) {
        self.b
            .ins()
            .stack_store(self.ptr, v, self.ss_regs, (r as i32) * 8);
    }

    fn load_acc(&mut self) -> cranelift_codegen::ir::Value {
        self.b
            .ins()
            .stack_load(self.ptr, types::I64, self.ss_acc, 0)
    }

    fn store_acc(&mut self, v: cranelift_codegen::ir::Value) {
        self.b.ins().stack_store(self.ptr, v, self.ss_acc, 0);
    }

    fn box_i32(&mut self, v: cranelift_codegen::ir::Value) -> cranelift_codegen::ir::Value {
        let z = self.b.ins().uextend(types::I64, v);
        self.b.ins().bor_imm(z, TAG_INT32 as i64)
    }

    fn both_i32(
        &mut self,
        lhs: cranelift_codegen::ir::Value,
        rhs: cranelift_codegen::ir::Value,
    ) -> cranelift_codegen::ir::Value {
        let lt = self.b.ins().band_imm(lhs, TAG_MASK as i64);
        let rt = self.b.ins().band_imm(rhs, TAG_MASK as i64);
        let c1 = self.b.ins().icmp_imm(IntCC::Equal, lt, TAG_INT32 as i64);
        let c2 = self.b.ins().icmp_imm(IntCC::Equal, rt, TAG_INT32 as i64);
        self.b.ins().band(c1, c2)
    }

    fn check_status(&mut self, st: cranelift_codegen::ir::Value, pc: u32) {
        let ok = self.b.ins().icmp_imm(IntCC::Equal, st, AOT_OK as i64);
        let cont = self.b.create_block();
        let err = self.b.create_block();
        self.b.ins().brif(ok, cont, &[], err, &[]);
        self.b.switch_to_block(err);
        if let Some(h) = self.func.find_catch_handler(pc).copied() {
            let is_js = self.b.ins().icmp_imm(IntCC::Equal, st, AOT_THROWN as i64);
            let to_catch = self.b.create_block();
            let to_motor = self.b.create_block();
            self.b.ins().brif(is_js, to_catch, &[], to_motor, &[]);
            self.b.switch_to_block(to_catch);
            let take_ref = self.rt_ref(self.rt.take_exc);
            let c = self.b.ins().call(take_ref, &[self.v_rt]);
            let exc = self.b.inst_results(c)[0];
            self.store_reg(h.catch_reg, exc);
            self.b
                .ins()
                .jump(self.blocks[h.handler_block as usize], &[]);
            self.b.switch_to_block(to_motor);
            let fp = self.frame_ptr();
            let lv = self.rt_ref(self.rt.frame_leave);
            self.b.ins().call(lv, &[self.v_rt, fp]);
            self.b.ins().return_(&[st]);
        } else {
            let fp = self.frame_ptr();
            let lv = self.rt_ref(self.rt.frame_leave);
            self.b.ins().call(lv, &[self.v_rt, fp]);
            self.b.ins().return_(&[st]);
        }
        self.b.switch_to_block(cont);
    }

    fn emit_budget_check(&mut self, cost: u32, pc: u32) {
        let bud = self
            .b
            .ins()
            .load(types::I64, MemFlagsData::new(), self.v_rt, 0);
        let ok = self
            .b
            .ins()
            .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, bud, cost as i64);
        let m = self.b.ins().band_imm(bud, 1023);
        let tick = self.b.ins().icmp_imm(IntCC::NotEqual, m, 0);
        let fast = self.b.ins().band(ok, tick);
        let b_fast = self.b.create_block();
        let b_slow = self.b.create_block();
        let b_done = self.b.create_block();
        self.b.ins().brif(fast, b_fast, &[], b_slow, &[]);
        self.b.switch_to_block(b_slow);
        let c_val = self.b.ins().iconst(types::I32, cost as i64);
        let cb_ref = self.rt_ref(self.rt.check_budget);
        let call = self.b.ins().call(cb_ref, &[self.v_rt, c_val]);
        let st = self.b.inst_results(call)[0];
        self.check_status(st, pc);
        self.b.ins().jump(b_done, &[]);
        self.b.switch_to_block(b_fast);
        let nb = self.b.ins().iadd_imm(bud, -(cost as i64));
        self.b.ins().store(MemFlagsData::new(), nb, self.v_rt, 0);
        self.b.ins().jump(b_done, &[]);
        self.b.switch_to_block(b_done);
    }

    fn emit_truthy(&mut self, v: cranelift_codegen::ir::Value) -> cranelift_codegen::ir::Value {
        let c_f = self.b.ins().icmp_imm(IntCC::Equal, v, VAL_FALSE as i64);
        let c_n = self.b.ins().icmp_imm(IntCC::Equal, v, VAL_NULL as i64);
        let c_u = self.b.ins().icmp_imm(IntCC::Equal, v, VAL_UNDEFINED as i64);
        let c_z = self.b.ins().icmp_imm(IntCC::Equal, v, TAG_INT32 as i64);
        let f1 = self.b.ins().bor(c_f, c_n);
        let f2 = self.b.ins().bor(c_u, c_z);
        let falsy = self.b.ins().bor(f1, f2);
        let b_falsy = self.b.create_block();
        let b_chk = self.b.create_block();
        let b_true = self.b.create_block();
        let b_slow = self.b.create_block();
        let b_end = self.b.create_block();
        self.b.append_block_param(b_end, types::I8);
        self.b.ins().brif(falsy, b_falsy, &[], b_chk, &[]);
        self.b.switch_to_block(b_falsy);
        let z8 = self.b.ins().iconst(types::I8, 0);
        self.b.ins().jump(b_end, &[z8.into()]);
        self.b.switch_to_block(b_chk);
        let is_t = self.b.ins().icmp_imm(IntCC::Equal, v, VAL_TRUE as i64);
        let tag = self.b.ins().band_imm(v, TAG_MASK as i64);
        let is_i = self.b.ins().icmp_imm(IntCC::Equal, tag, TAG_INT32 as i64);
        let truthy = self.b.ins().bor(is_t, is_i);
        self.b.ins().brif(truthy, b_true, &[], b_slow, &[]);
        self.b.switch_to_block(b_true);
        let o8 = self.b.ins().iconst(types::I8, 1);
        self.b.ins().jump(b_end, &[o8.into()]);
        self.b.switch_to_block(b_slow);
        let tb_ref = self.rt_ref(self.rt.to_bool);
        let call = self.b.ins().call(tb_ref, &[self.v_rt, v]);
        let r32 = self.b.inst_results(call)[0];
        let r8 = self.b.ins().icmp_imm(IntCC::NotEqual, r32, 0);
        self.b.ins().jump(b_end, &[r8.into()]);
        self.b.switch_to_block(b_end);
        self.b.block_params(b_end)[0]
    }

    fn emit_inst(&mut self, inst: &MirInst) {
        let fn_idx = self.b.ins().iconst(types::I32, self.func.fn_idx as i64);
        let pc_val = self.b.ins().iconst(types::I32, inst.pc as i64);
        let pc = inst.pc;
        match inst.opcode {
            op::LD_UNDEF => {
                let v = self.b.ins().iconst(types::I64, VAL_UNDEFINED as i64);
                self.store_acc(v);
            }
            op::LD_NULL => {
                let v = self.b.ins().iconst(types::I64, VAL_NULL as i64);
                self.store_acc(v);
            }
            op::LD_TRUE => {
                let v = self.b.ins().iconst(types::I64, VAL_TRUE as i64);
                self.store_acc(v);
            }
            op::LD_FALSE => {
                let v = self.b.ins().iconst(types::I64, VAL_FALSE as i64);
                self.store_acc(v);
            }
            op::LD_UNINIT => {
                let v = self.b.ins().iconst(types::I64, VAL_UNINIT as i64);
                self.store_acc(v);
            }
            op::LD_HOLE => {
                let v = self.b.ins().iconst(types::I64, VAL_HOLE as i64);
                self.store_acc(v);
            }
            op::LD_THIS => self.store_acc(self.v_this),
            op::LDI8 => {
                if let MirOperands::ImmI8(n) = inst.operands {
                    let bits = TAG_INT32 | (n as i32 as u32 as u64);
                    let v = self.b.ins().iconst(types::I64, bits as i64);
                    self.store_acc(v);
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
                        let v = self.b.ins().iconst(types::I64, bits as i64);
                        self.store_acc(v);
                    } else {
                        let kv = self.b.ins().iconst(types::I32, k as i64);
                        let ap = self.acc_ptr();
                        let r = self.rt_ref(self.rt.load_const);
                        let c = self.b.ins().call(r, &[self.v_rt, kv, ap]);
                        let st = self.b.inst_results(c)[0];
                        self.check_status(st, pc);
                    }
                }
            }
            op::LDA => {
                if let MirOperands::Reg(r) = inst.operands {
                    let v = self.load_reg(r);
                    self.store_acc(v);
                }
            }
            op::STA => {
                if let MirOperands::Reg(r) = inst.operands {
                    let v = self.load_acc();
                    self.store_reg(r, v);
                }
            }
            op::MOV => {
                if let MirOperands::RegReg(dst, src) = inst.operands {
                    let v = self.load_reg(src);
                    self.store_reg(dst, v);
                }
            }
            op::CHECK_TDZ => {
                if let MirOperands::Reg(r) = inst.operands {
                    let v = self.load_reg(r);
                    let is_u = self.b.ins().icmp_imm(IntCC::Equal, v, VAL_UNINIT as i64);
                    let bad = self.b.create_block();
                    let ok = self.b.create_block();
                    self.b.ins().brif(is_u, bad, &[], ok, &[]);
                    self.b.switch_to_block(bad);
                    let rf = self.rt_ref(self.rt.throw_tdz);
                    let c = self.b.ins().call(rf, &[self.v_rt, fn_idx, pc_val]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(ok, &[]);
                    self.b.switch_to_block(ok);
                }
            }
            op::ADD | op::SUB | op::MUL => {
                if let MirOperands::Reg(_) | MirOperands::ImmI8(_) = inst.operands {
                    let (lhs, rhs) = match inst.operands {
                        MirOperands::Reg(r) => (self.load_reg(r), self.load_acc()),
                        MirOperands::ImmI8(n) => {
                            let bits = TAG_INT32 | (n as i32 as u32 as u64);
                            (
                                self.load_acc(),
                                self.b.ins().iconst(types::I64, bits as i64),
                            )
                        }
                        _ => unreachable!(),
                    };
                    let bi = self.both_i32(lhs, rhs);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(bi, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let a = self.b.ins().ireduce(types::I32, lhs);
                    let b = self.b.ins().ireduce(types::I32, rhs);
                    let (res, ov) = match inst.opcode {
                        op::ADD => self.b.ins().sadd_overflow(a, b),
                        op::SUB => self.b.ins().ssub_overflow(a, b),
                        _ => self.b.ins().smul_overflow(a, b),
                    };
                    let bad = if inst.opcode == op::MUL {
                        let az = self.b.ins().icmp_imm(IntCC::Equal, a, 0);
                        let bn = self.b.ins().icmp_imm(IntCC::SignedLessThan, b, 0);
                        let bz = self.b.ins().icmp_imm(IntCC::Equal, b, 0);
                        let an = self.b.ins().icmp_imm(IntCC::SignedLessThan, a, 0);
                        let z1 = self.b.ins().band(az, bn);
                        let z2 = self.b.ins().band(bz, an);
                        let nz = self.b.ins().bor(z1, z2);
                        self.b.ins().bor(ov, nz)
                    } else {
                        ov
                    };
                    let sf = self.b.create_block();
                    self.b.ins().brif(bad, slow, &[], sf, &[]);
                    self.b.switch_to_block(sf);
                    let boxed = self.box_i32(res);
                    self.store_acc(boxed);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let ap = self.acc_ptr();
                    let st = if inst.opcode == op::ADD {
                        let rf = self.rt_ref(self.rt.add);
                        let c = self
                            .b
                            .ins()
                            .call(rf, &[self.v_rt, fn_idx, pc_val, lhs, rhs, ap]);
                        self.b.inst_results(c)[0]
                    } else {
                        let opv = self.b.ins().iconst(types::I8, inst.opcode as i64);
                        let rf = self.rt_ref(self.rt.num_binop);
                        let c = self
                            .b
                            .ins()
                            .call(rf, &[self.v_rt, fn_idx, pc_val, opv, lhs, rhs, ap]);
                        self.b.inst_results(c)[0]
                    };
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::DIV => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.load_reg(r);
                    let rhs = self.load_acc();
                    let bi = self.both_i32(lhs, rhs);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(bi, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let a = self.b.ins().ireduce(types::I32, lhs);
                    let b = self.b.ins().ireduce(types::I32, rhs);
                    let bnz = self.b.ins().icmp_imm(IntCC::NotEqual, b, 0);
                    let amin = self.b.ins().icmp_imm(IntCC::Equal, a, i32::MIN as i64);
                    let bm1 = self.b.ins().icmp_imm(IntCC::Equal, b, -1);
                    let ov = self.b.ins().band(amin, bm1);
                    let az = self.b.ins().icmp_imm(IntCC::Equal, a, 0);
                    let bn = self.b.ins().icmp_imm(IntCC::SignedLessThan, b, 0);
                    let nz = self.b.ins().band(az, bn);
                    let bad = self.b.ins().bor(ov, nz);
                    let ok1 = self.b.ins().bnot(bad);
                    let ok = self.b.ins().band(bnz, ok1);
                    let db = self.b.create_block();
                    self.b.ins().brif(ok, db, &[], slow, &[]);
                    self.b.switch_to_block(db);
                    let rem = self.b.ins().srem(a, b);
                    let ex = self.b.ins().icmp_imm(IntCC::Equal, rem, 0);
                    let sf = self.b.create_block();
                    self.b.ins().brif(ex, sf, &[], slow, &[]);
                    self.b.switch_to_block(sf);
                    let q = self.b.ins().sdiv(a, b);
                    let boxed = self.box_i32(q);
                    self.store_acc(boxed);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let opv = self.b.ins().iconst(types::I8, op::DIV as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.num_binop);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, opv, lhs, rhs, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::REM => {
                if let MirOperands::Reg(_) | MirOperands::ImmI8(_) = inst.operands {
                    let (lhs, rhs) = match inst.operands {
                        MirOperands::Reg(r) => (self.load_reg(r), self.load_acc()),
                        MirOperands::ImmI8(n) => {
                            let bits = TAG_INT32 | (n as i32 as u32 as u64);
                            (
                                self.load_acc(),
                                self.b.ins().iconst(types::I64, bits as i64),
                            )
                        }
                        _ => unreachable!(),
                    };
                    let bi = self.both_i32(lhs, rhs);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(bi, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let a = self.b.ins().ireduce(types::I32, lhs);
                    let b = self.b.ins().ireduce(types::I32, rhs);
                    let ap = self.b.ins().icmp_imm(IntCC::SignedGreaterThanOrEqual, a, 0);
                    let bp = self.b.ins().icmp_imm(IntCC::SignedGreaterThan, b, 0);
                    let ok = self.b.ins().band(ap, bp);
                    let rb = self.b.create_block();
                    self.b.ins().brif(ok, rb, &[], slow, &[]);
                    self.b.switch_to_block(rb);
                    let rm = self.b.ins().srem(a, b);
                    let boxed = self.box_i32(rm);
                    self.store_acc(boxed);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let opv = self.b.ins().iconst(types::I8, op::REM as i64);
                    let acc_p = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.num_binop);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, opv, lhs, rhs, acc_p]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::POW => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.load_reg(r);
                    let rhs = self.load_acc();
                    let opv = self.b.ins().iconst(types::I8, op::POW as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.num_binop);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, opv, lhs, rhs, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::BIT_AND | op::BIT_OR | op::BIT_XOR | op::SHL | op::SHR | op::USHR => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.load_reg(r);
                    let rhs = self.load_acc();
                    let bi = self.both_i32(lhs, rhs);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(bi, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let a = self.b.ins().ireduce(types::I32, lhs);
                    let b = self.b.ins().ireduce(types::I32, rhs);
                    let res = match inst.opcode {
                        op::BIT_AND => self.b.ins().band(a, b),
                        op::BIT_OR => self.b.ins().bor(a, b),
                        op::BIT_XOR => self.b.ins().bxor(a, b),
                        op::SHL => {
                            let m = self.b.ins().band_imm(b, 31);
                            self.b.ins().ishl(a, m)
                        }
                        op::SHR => {
                            let m = self.b.ins().band_imm(b, 31);
                            self.b.ins().sshr(a, m)
                        }
                        _ => {
                            let m = self.b.ins().band_imm(b, 31);
                            self.b.ins().ushr(a, m)
                        }
                    };
                    if inst.opcode == op::USHR {
                        let fits = self
                            .b
                            .ins()
                            .icmp_imm(IntCC::SignedGreaterThanOrEqual, res, 0);
                        let sf = self.b.create_block();
                        self.b.ins().brif(fits, sf, &[], slow, &[]);
                        self.b.switch_to_block(sf);
                    }
                    let boxed = self.box_i32(res);
                    self.store_acc(boxed);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let opv = self.b.ins().iconst(types::I8, inst.opcode as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.bitop);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, opv, lhs, rhs, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::LT | op::LE | op::GT | op::GE => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.load_reg(r);
                    let rhs = self.load_acc();
                    let bi = self.both_i32(lhs, rhs);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(bi, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let a = self.b.ins().ireduce(types::I32, lhs);
                    let b = self.b.ins().ireduce(types::I32, rhs);
                    let cc = match inst.opcode {
                        op::LT => IntCC::SignedLessThan,
                        op::LE => IntCC::SignedLessThanOrEqual,
                        op::GT => IntCC::SignedGreaterThan,
                        _ => IntCC::SignedGreaterThanOrEqual,
                    };
                    let cond = self.b.ins().icmp(cc, a, b);
                    let vt = self.b.ins().iconst(types::I64, VAL_TRUE as i64);
                    let vf = self.b.ins().iconst(types::I64, VAL_FALSE as i64);
                    let sel = self.b.ins().select(cond, vt, vf);
                    self.store_acc(sel);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let opv = self.b.ins().iconst(types::I8, inst.opcode as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.cmp);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, opv, lhs, rhs, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::EQ | op::NE | op::STRICT_EQ | op::STRICT_NE => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.load_reg(r);
                    let rhs = self.load_acc();
                    let bi = self.both_i32(lhs, rhs);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(bi, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let cc = if matches!(inst.opcode, op::EQ | op::STRICT_EQ) {
                        IntCC::Equal
                    } else {
                        IntCC::NotEqual
                    };
                    let cond = self.b.ins().icmp(cc, lhs, rhs);
                    let vt = self.b.ins().iconst(types::I64, VAL_TRUE as i64);
                    let vf = self.b.ins().iconst(types::I64, VAL_FALSE as i64);
                    let sel = self.b.ins().select(cond, vt, vf);
                    self.store_acc(sel);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let opv = self.b.ins().iconst(types::I8, inst.opcode as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.eq);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, opv, lhs, rhs, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::NEG => {
                let v = self.load_acc();
                let tag = self.b.ins().band_imm(v, TAG_MASK as i64);
                let isi = self.b.ins().icmp_imm(IntCC::Equal, tag, TAG_INT32 as i64);
                let fast = self.b.create_block();
                let slow = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(isi, fast, &[], slow, &[]);
                self.b.switch_to_block(fast);
                let i = self.b.ins().ireduce(types::I32, v);
                let nz = self.b.ins().icmp_imm(IntCC::NotEqual, i, 0);
                let nm = self.b.ins().icmp_imm(IntCC::NotEqual, i, i32::MIN as i64);
                let ok = self.b.ins().band(nz, nm);
                let sf = self.b.create_block();
                self.b.ins().brif(ok, sf, &[], slow, &[]);
                self.b.switch_to_block(sf);
                let neg = self.b.ins().ineg(i);
                let boxed = self.box_i32(neg);
                self.store_acc(boxed);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(slow);
                let opv = self.b.ins().iconst(types::I8, op::NEG as i64);
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.unary);
                let c = self
                    .b
                    .ins()
                    .call(rf, &[self.v_rt, fn_idx, pc_val, opv, v, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
            op::INC | op::DEC => {
                let MirOperands::Reg(r) = inst.operands else {
                    return;
                };
                let is_inc = inst.opcode == op::INC;
                let v = self.load_acc();
                let tag = self.b.ins().band_imm(v, TAG_MASK as i64);
                let is_i32 = self.b.ins().icmp_imm(IntCC::Equal, tag, TAG_INT32 as i64);
                let i = self.b.ins().ireduce(types::I32, v);
                let lim = if is_inc {
                    i32::MAX as i64
                } else {
                    i32::MIN as i64
                };
                let ok_lim = self.b.ins().icmp_imm(IntCC::NotEqual, i, lim);
                let is_fast = self.b.ins().band(is_i32, ok_lim);
                let fast = self.b.create_block();
                let slow = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(is_fast, fast, &[], slow, &[]);
                self.b.switch_to_block(fast);
                self.store_reg(r, v);
                let res_i = self.b.ins().iadd_imm(i, if is_inc { 1 } else { -1 });
                let boxed = self.box_i32(res_i);
                self.store_acc(boxed);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(slow);
                let opv = self.b.ins().iconst(types::I8, inst.opcode as i64);
                let rp = self
                    .b
                    .ins()
                    .stack_addr(self.ptr, self.ss_regs, (r as i32) * 8);
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.update);
                let c = self
                    .b
                    .ins()
                    .call(rf, &[self.v_rt, fn_idx, pc_val, opv, v, rp, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
            op::POS => {
                let v = self.load_acc();
                let is_f64 = self
                    .b
                    .ins()
                    .icmp_imm(IntCC::UnsignedLessThan, v, TAG_BASE as i64);
                let tag = self.b.ins().band_imm(v, TAG_MASK as i64);
                let is_i32 = self.b.ins().icmp_imm(IntCC::Equal, tag, TAG_INT32 as i64);
                let is_num = self.b.ins().bor(is_f64, is_i32);
                let slow = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(is_num, done, &[], slow, &[]);
                self.b.switch_to_block(slow);
                let opv = self.b.ins().iconst(types::I8, op::POS as i64);
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.unary);
                let c = self
                    .b
                    .ins()
                    .call(rf, &[self.v_rt, fn_idx, pc_val, opv, v, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
            op::BIT_NOT => {
                let v = self.load_acc();
                let tag = self.b.ins().band_imm(v, TAG_MASK as i64);
                let is_i32 = self.b.ins().icmp_imm(IntCC::Equal, tag, TAG_INT32 as i64);
                let fast = self.b.create_block();
                let slow = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(is_i32, fast, &[], slow, &[]);
                self.b.switch_to_block(fast);
                let i = self.b.ins().ireduce(types::I32, v);
                let inv = self.b.ins().bxor_imm(i, -1);
                let boxed = self.box_i32(inv);
                self.store_acc(boxed);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(slow);
                let opv = self.b.ins().iconst(types::I8, op::BIT_NOT as i64);
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.unary);
                let c = self
                    .b
                    .ins()
                    .call(rf, &[self.v_rt, fn_idx, pc_val, opv, v, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
            op::LOG_NOT => {
                let v = self.load_acc();
                let is_true = self.emit_truthy(v);
                let vf = self.b.ins().iconst(types::I64, VAL_FALSE as i64);
                let vt = self.b.ins().iconst(types::I64, VAL_TRUE as i64);
                let sel = self.b.ins().select(is_true, vf, vt);
                self.store_acc(sel);
            }
            op::TYPEOF => {
                let v = self.load_acc();
                let opv = self.b.ins().iconst(types::I8, inst.opcode as i64);
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.unary);
                let c = self
                    .b
                    .ins()
                    .call(rf, &[self.v_rt, fn_idx, pc_val, opv, v, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
            }
            op::IN => {
                if let MirOperands::Reg(r) = inst.operands {
                    let key = self.load_reg(r);
                    let obj = self.load_acc();
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.op_in);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, key, obj, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::INSTANCEOF => {
                if let MirOperands::Reg(r) = inst.operands {
                    let lhs = self.load_reg(r);
                    let ctor = self.load_acc();
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.op_instanceof);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, lhs, ctor, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::LOAD_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let gs = self.b.ins().load(
                        types::I32,
                        MemFlagsData::new(),
                        self.v_rt,
                        RT_OFFSET_GLOBAL_SHAPE,
                    );
                    let icp = self.b.ins().load(
                        self.ptr,
                        MemFlagsData::new(),
                        self.v_rt,
                        RT_OFFSET_GLOBAL_IC_PTR,
                    );
                    let entry = self
                        .b
                        .ins()
                        .iadd_imm(icp, (a as i64) * (GLOBAL_IC_STRIDE as i64));
                    let ics = self.b.ins().load(
                        types::I32,
                        MemFlagsData::new(),
                        entry,
                        GLOBAL_IC_OFFSET_LOAD_SHAPE,
                    );
                    let nz = self.b.ins().icmp_imm(IntCC::NotEqual, gs, 0);
                    let eq = self.b.ins().icmp(IntCC::Equal, gs, ics);
                    let hit = self.b.ins().band(nz, eq);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(hit, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let slot32 = self.b.ins().load(
                        types::I32,
                        MemFlagsData::new(),
                        entry,
                        GLOBAL_IC_OFFSET_OVF_SLOT,
                    );
                    let slot64 = self.b.ins().uextend(types::I64, slot32);
                    let byte_off = self.b.ins().ishl_imm(slot64, 3);
                    let ovfp = self.b.ins().load(
                        self.ptr,
                        MemFlagsData::new(),
                        self.v_rt,
                        RT_OFFSET_GLOBAL_OVF_PTR,
                    );
                    let vp = self.b.ins().iadd(ovfp, byte_off);
                    let val = self.b.ins().load(types::I64, MemFlagsData::new(), vp, 0);
                    self.store_acc(val);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let av = self.b.ins().iconst(types::I32, a as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.load_global);
                    let c = self.b.ins().call(rf, &[self.v_rt, fn_idx, pc_val, av, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::STORE_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let v = self.load_acc();
                    let gs = self.b.ins().load(
                        types::I32,
                        MemFlagsData::new(),
                        self.v_rt,
                        RT_OFFSET_GLOBAL_SHAPE,
                    );
                    let icp = self.b.ins().load(
                        self.ptr,
                        MemFlagsData::new(),
                        self.v_rt,
                        RT_OFFSET_GLOBAL_IC_PTR,
                    );
                    let entry = self
                        .b
                        .ins()
                        .iadd_imm(icp, (a as i64) * (GLOBAL_IC_STRIDE as i64));
                    let ics = self.b.ins().load(
                        types::I32,
                        MemFlagsData::new(),
                        entry,
                        GLOBAL_IC_OFFSET_STORE_SHAPE,
                    );
                    let nz = self.b.ins().icmp_imm(IntCC::NotEqual, gs, 0);
                    let eq = self.b.ins().icmp(IntCC::Equal, gs, ics);
                    let hit = self.b.ins().band(nz, eq);
                    let fast = self.b.create_block();
                    let slow = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().brif(hit, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let slot32 = self.b.ins().load(
                        types::I32,
                        MemFlagsData::new(),
                        entry,
                        GLOBAL_IC_OFFSET_OVF_SLOT,
                    );
                    let slot64 = self.b.ins().uextend(types::I64, slot32);
                    let byte_off = self.b.ins().ishl_imm(slot64, 3);
                    let ovfp = self.b.ins().load(
                        self.ptr,
                        MemFlagsData::new(),
                        self.v_rt,
                        RT_OFFSET_GLOBAL_OVF_PTR,
                    );
                    let vp = self.b.ins().iadd(ovfp, byte_off);
                    self.b.ins().store(MemFlagsData::new(), v, vp, 0);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(slow);
                    let av = self.b.ins().iconst(types::I32, a as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.store_global);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, av, v, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(done);
                }
            }
            op::DECL_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let av = self.b.ins().iconst(types::I32, a as i64);
                    let rf = self.rt_ref(self.rt.decl_global);
                    let c = self.b.ins().call(rf, &[self.v_rt, av]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::TYPEOF_GLOBAL => {
                if let MirOperands::Atom(a) = inst.operands {
                    let av = self.b.ins().iconst(types::I32, a as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.typeof_global);
                    let c = self.b.ins().call(rf, &[self.v_rt, fn_idx, pc_val, av, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::GET_PROP => {
                if let MirOperands::Atom(a) = inst.operands {
                    let v = self.load_acc();
                    let av = self.b.ins().iconst(types::I32, a as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.get_prop);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, v, av, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::SET_PROP => {
                if let MirOperands::RegAtom(r, a) = inst.operands {
                    let obj = self.load_reg(r);
                    let v = self.load_acc();
                    let av = self.b.ins().iconst(types::I32, a as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.set_prop);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, obj, av, v, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::GET_ELEM => {
                if let MirOperands::Reg(r) = inst.operands {
                    let obj = self.load_reg(r);
                    let key = self.load_acc();
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.get_elem);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, obj, key, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::SET_ELEM => {
                if let MirOperands::RegReg(r_obj, r_key) = inst.operands {
                    let obj = self.load_reg(r_obj);
                    let key = self.load_reg(r_key);
                    let v = self.load_acc();
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.set_elem);
                    let c = self
                        .b
                        .ins()
                        .call(rf, &[self.v_rt, fn_idx, pc_val, obj, key, v, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::NEW_OBJ => {
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.new_obj);
                let c = self.b.ins().call(rf, &[self.v_rt, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
            }
            op::NEW_ARRAY => {
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.new_array);
                let c = self.b.ins().call(rf, &[self.v_rt, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
            }
            op::ARRAY_PUSH => {
                if let MirOperands::Reg(r) = inst.operands {
                    let arr = self.load_reg(r);
                    let v = self.load_acc();
                    let rf = self.rt_ref(self.rt.array_push);
                    let c = self.b.ins().call(rf, &[self.v_rt, arr, v]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::MAKE_CELL => {
                if let MirOperands::Reg(r) = inst.operands {
                    let init = self.load_acc();
                    let rp = self.reg_addr(r);
                    let rf = self.rt_ref(self.rt.make_cell);
                    let c = self.b.ins().call(rf, &[self.v_rt, init, rp]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::LOAD_CELL => {
                if let MirOperands::Reg(r) = inst.operands {
                    let cell = self.load_reg(r);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.load_cell);
                    let c = self.b.ins().call(rf, &[self.v_rt, cell, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::STORE_CELL => {
                if let MirOperands::Reg(r) = inst.operands {
                    let cell = self.load_reg(r);
                    let v = self.load_acc();
                    let rf = self.rt_ref(self.rt.store_cell);
                    let c = self.b.ins().call(rf, &[self.v_rt, cell, v]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::LOAD_UPVAL => {
                if let MirOperands::Upval(u) = inst.operands {
                    let uv = self.b.ins().iconst(types::I32, u as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.load_upval);
                    let c = self.b.ins().call(rf, &[self.v_rt, uv, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::STORE_UPVAL => {
                if let MirOperands::Upval(u) = inst.operands {
                    let v = self.load_acc();
                    let uv = self.b.ins().iconst(types::I32, u as i64);
                    let rf = self.rt_ref(self.rt.store_upval);
                    let c = self.b.ins().call(rf, &[self.v_rt, uv, v]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::MAKE_CLOSURE => {
                if let MirOperands::FnIdx(child) = inst.operands {
                    let cv = self.b.ins().iconst(types::I32, child as i64);
                    let rp = self.regs_ptr();
                    let rlen = self.b.ins().iconst(types::I32, self.func.frame_size as i64);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.make_closure);
                    let c = self.b.ins().call(rf, &[self.v_rt, cv, rp, rlen, ap]);
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::CALL => {
                if let MirOperands::RegCount(base, argc) = inst.operands {
                    let callee = self.load_acc();
                    let this_sent = self.b.ins().iconst(types::I64, -1);
                    let ap_args = self.reg_addr(base);
                    let argcv = self.b.ins().iconst(types::I32, argc as i64);
                    let is_c = self.b.ins().iconst(types::I32, 0);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.call);
                    let c = self.b.ins().call(
                        rf,
                        &[
                            self.v_rt, fn_idx, pc_val, callee, this_sent, ap_args, argcv, is_c, ap,
                        ],
                    );
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
                }
            }
            op::CONSTRUCT => {
                if let MirOperands::RegCount(base, argc) = inst.operands {
                    let callee = self.load_acc();
                    let this_u = self.b.ins().iconst(types::I64, VAL_UNDEFINED as i64);
                    let ap_args = self.reg_addr(base);
                    let argcv = self.b.ins().iconst(types::I32, argc as i64);
                    let is_c = self.b.ins().iconst(types::I32, 1);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.call);
                    let c = self.b.ins().call(
                        rf,
                        &[
                            self.v_rt, fn_idx, pc_val, callee, this_u, ap_args, argcv, is_c, ap,
                        ],
                    );
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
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
                    let args_idx =
                        (args_start as usize).min(self.func.frame_size.max(1) as usize - 1) as u16;
                    let callee = self.load_reg(r_callee);
                    let recv = self.load_reg(r_recv);
                    let ap_args = self.reg_addr(args_idx);
                    let argcv = self.b.ins().iconst(types::I32, argc as i64);
                    let is_c = self.b.ins().iconst(types::I32, 0);
                    let ap = self.acc_ptr();
                    let rf = self.rt_ref(self.rt.call);
                    let c = self.b.ins().call(
                        rf,
                        &[
                            self.v_rt, fn_idx, pc_val, callee, recv, ap_args, argcv, is_c, ap,
                        ],
                    );
                    let st = self.b.inst_results(c)[0];
                    self.check_status(st, pc);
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
                    self.b.ins().jump(self.blocks[target_block as usize], &[]);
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
                    let v = self.load_acc();
                    let is_t = self.emit_truthy(v);
                    let fall = self.b.create_block();
                    let target = self.blocks[target_block as usize];
                    let take = if inst.opcode == op::JMP_TRUE {
                        is_t
                    } else {
                        let z = self.b.ins().iconst(types::I8, 0);
                        self.b.ins().icmp(IntCC::Equal, is_t, z)
                    };
                    if target_pc == 0 {
                        let tk = self.b.create_block();
                        self.b.ins().brif(take, tk, &[], fall, &[]);
                        self.b.switch_to_block(tk);
                        self.emit_budget_check(1, target_pc);
                        self.b.ins().jump(target, &[]);
                    } else {
                        self.b.ins().brif(take, target, &[], fall, &[]);
                    }
                    self.b.switch_to_block(fall);
                }
            }
            op::JMP_NULLISH => {
                if let MirOperands::Jump {
                    target_block,
                    target_pc,
                    ..
                } = inst.operands
                {
                    let v = self.load_acc();
                    let iu = self.b.ins().icmp_imm(IntCC::Equal, v, VAL_UNDEFINED as i64);
                    let in_ = self.b.ins().icmp_imm(IntCC::Equal, v, VAL_NULL as i64);
                    let nul = self.b.ins().bor(iu, in_);
                    let fall = self.b.create_block();
                    let target = self.blocks[target_block as usize];
                    if target_pc == 0 {
                        let tk = self.b.create_block();
                        self.b.ins().brif(nul, tk, &[], fall, &[]);
                        self.b.switch_to_block(tk);
                        self.emit_budget_check(1, target_pc);
                        self.b.ins().jump(target, &[]);
                    } else {
                        self.b.ins().brif(nul, target, &[], fall, &[]);
                    }
                    self.b.switch_to_block(fall);
                }
            }
            op::RET => {
                let v = self.load_acc();
                self.b
                    .ins()
                    .store(MemFlagsData::new(), v, self.v_out_ret, 0);
                let fp = self.frame_ptr();
                let lv = self.rt_ref(self.rt.frame_leave);
                self.b.ins().call(lv, &[self.v_rt, fp]);
                let ok = self.b.ins().iconst(types::I32, AOT_OK as i64);
                self.b.ins().return_(&[ok]);
                self.cur_terminated = true;
            }
            op::THROW => {
                let v = self.load_acc();
                let rf = self.rt_ref(self.rt.throw_val);
                let c = self.b.ins().call(rf, &[self.v_rt, v]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
                self.b
                    .ins()
                    .trap(cranelift_codegen::ir::TrapCode::unwrap_user(1));
                self.cur_terminated = true;
            }
            _ => {
                let v = self.load_acc();
                let rp = self.regs_ptr();
                let rlen = self.b.ins().iconst(types::I32, self.func.frame_size as i64);
                let ap = self.acc_ptr();
                let rf = self.rt_ref(self.rt.exec_cold);
                let c = self
                    .b
                    .ins()
                    .call(rf, &[self.v_rt, fn_idx, pc_val, rp, rlen, v, ap]);
                let st = self.b.inst_results(c)[0];
                self.check_status(st, pc);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compile_function(
    module: &mut ObjectModule,
    ctx: &mut cranelift_codegen::Context,
    fb_ctx: &mut FunctionBuilderContext,
    rt: &RtFuncs,
    ptr: types::Type,
    fe_cfg: cranelift_codegen::isa::TargetFrontendConfig,
    func: &MirFunction,
    verified: &VerifiedModule,
) -> Result<(), String> {
    let fsize = func.frame_size.max(1);
    let mut b = FunctionBuilder::new(&mut ctx.func, fb_ctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    let ss_frame = b.create_sized_stack_slot(StackSlotData::new(
        StackSlotKind::ExplicitSlot,
        AOT_FRAME_BYTES,
        3,
    ));
    let ss_regs = b.create_sized_stack_slot(StackSlotData::new(
        StackSlotKind::ExplicitSlot,
        (fsize as u32) * 8,
        3,
    ));
    let ss_acc = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));
    let blocks: Vec<_> = func.blocks.iter().map(|_| b.create_block()).collect();

    b.switch_to_block(entry);
    let params = b.block_params(entry);
    let v_rt = params[0];
    let v_cl = params[1];
    let v_this = params[2];
    let v_args = params[3];
    let v_argc = params[4];
    let v_out_ret = params[5];

    let v_undef = b.ins().iconst(types::I64, VAL_UNDEFINED as i64);
    b.ins().stack_store(ptr, v_undef, ss_acc, 0);
    for r in 0..fsize {
        b.ins().stack_store(ptr, v_undef, ss_regs, (r as i32) * 8);
    }
    let copy_max = (func.arity as usize).min(func.frame_size as usize);
    for a in 0..copy_max {
        let has_a = b
            .ins()
            .icmp_imm(IntCC::UnsignedGreaterThan, v_argc, a as i64);
        let cp = b.create_block();
        let nc = b.create_block();
        b.ins().brif(has_a, cp, &[], nc, &[]);
        b.switch_to_block(cp);
        let av = b
            .ins()
            .load(types::I64, MemFlagsData::new(), v_args, (a as i32) * 8);
        b.ins().stack_store(ptr, av, ss_regs, (a as i32) * 8);
        b.ins().jump(nc, &[]);
        b.switch_to_block(nc);
    }
    let fp = b.ins().stack_addr(ptr, ss_frame, 0);
    let rp = b.ins().stack_addr(ptr, ss_regs, 0);
    let rlen = b.ins().iconst(types::I32, fsize as i64);
    let fn_id_v = b.ins().iconst(types::I32, func.fn_idx as i64);
    let fe_ref = module.declare_func_in_func(rt.frame_enter, b.func);
    let fe_call = b
        .ins()
        .call(fe_ref, &[v_rt, fp, rp, rlen, fn_id_v, v_cl, v_this]);
    let fe_st = b.inst_results(fe_call)[0];
    let fe_ok = b.ins().icmp_imm(IntCC::Equal, fe_st, AOT_OK as i64);
    let ent_fail = b.create_block();
    b.ins().brif(fe_ok, blocks[0], &[], ent_fail, &[]);
    b.switch_to_block(ent_fail);
    b.ins().return_(&[fe_st]);

    let mut em = ClEmitter {
        module,
        b,
        rt,
        ptr,
        func,
        verified,
        v_rt,
        v_this,
        v_out_ret,
        ss_frame,
        ss_regs,
        ss_acc,
        blocks,
        cur_terminated: false,
    };

    for (bi, blk) in func.blocks.iter().enumerate() {
        em.b.switch_to_block(em.blocks[bi]);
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
                em.b.ins().jump(em.blocks[ft as usize], &[]);
            } else {
                let v = em.load_acc();
                em.b.ins().store(MemFlagsData::new(), v, em.v_out_ret, 0);
                let fp = em.frame_ptr();
                let lv = em.rt_ref(em.rt.frame_leave);
                em.b.ins().call(lv, &[em.v_rt, fp]);
                let ok = em.b.ins().iconst(types::I32, AOT_OK as i64);
                em.b.ins().return_(&[ok]);
            }
        }
    }
    em.b.seal_all_blocks();
    em.b.finalize(fe_cfg);
    Ok(())
}

#[cfg(all(
    test,
    any(
        feature = "coff-arm64-test",
        all(target_os = "windows", target_arch = "aarch64")
    )
))]
#[test]
fn emits_arm64_coff_with_embedded_bytecode_and_function_table() {
    let bytes = negu_compiler::compile_to_nbc(
        "function inc(x){return x+1;} inc(4);",
        negu_compiler::CompileOptions { emit_debug: false },
    )
    .unwrap();
    let verified = negu_bytecode::decode_and_verify(&bytes).unwrap();
    let mir = MirModule::lower(&verified);
    assert_eq!(mir.native_count(), 2);
    let target = "aarch64-pc-windows-msvc".parse().unwrap();
    let (object, _) = compile_for_target(&mir, &verified, &bytes, OptLevel::O2, target).unwrap();
    assert_eq!(object[..2], 0xaa64u16.to_le_bytes());
    assert!(object.windows(bytes.len()).any(|window| window == bytes));
}
