use negu_builtins::{BuiltinError, array, error, json, math, object, string};
use negu_bytecode::{AtomEntry, FunctionDesc, Module, NO_ATOM, NO_PARENT_FN, encode, op};
use negu_engine::{Engine, Error, Value};
use negu_runtime::JsErrorKind;

fn wrap_nbc(code: Vec<u8>, atoms: Vec<AtomEntry>, frame_size: u16) -> Vec<u8> {
    encode(&Module {
        features: 0,
        entry_fn: 0,
        atoms,
        constants: vec![],
        functions: vec![FunctionDesc {
            name_atom: NO_ATOM,
            arity: 0,
            frame_size,
            upvalue_count: 0,
            flags: 0,
            parent_fn: NO_PARENT_FN,
            code_offset: 0,
            code_len: code.len() as u32,
            upval_offset: 0,
            exc_start: 0,
            exc_count: 0,
        }],
        upvalues: vec![],
        code,
        exceptions: vec![],
        imports: vec![],
        exports: vec![],
        debug: vec![],
    })
    .unwrap()
}

#[test]
fn vm_context_executes_object_and_array_bytecodes_with_shapes_and_gc() {
    let engine = Engine::new(1000);
    let mut ctx = engine.create_context().unwrap();

    // obj = {}; obj.x = 41; acc = obj.x + 1; return acc;
    let raw = wrap_nbc(
        vec![
            op::NEW_OBJ,
            op::STA,
            0,
            op::LDI8,
            41,
            op::SET_PROP,
            0,
            0,
            0,
            op::LDA,
            0,
            op::GET_PROP,
            0,
            0,
            op::STA,
            1,
            op::LDI8,
            1,
            op::ADD,
            1,
            op::RET,
        ],
        vec![AtomEntry::from_utf8("x")],
        2,
    );
    let module = engine.load_nbc(&raw).unwrap();
    let res = engine.run_module(&mut ctx, module).unwrap();
    assert_eq!(res.as_int32(), Some(42));
}

#[test]
fn vm_context_enforces_oom_limit_without_panicking() {
    // Aísla el presupuesto del bucle del coste de instalar los builtins.
    let initial = Engine::new(10_000).create_context().unwrap();
    let startup = Engine::heap_diagnostics(&initial).peak_bytes;
    let engine = Engine::new(10_000).with_heap_limit(startup + 8 * 1024);
    let mut ctx = engine.create_context().unwrap();
    // Intenta asignar muchos objetos hasta agotar el heap.
    let raw = wrap_nbc(
        vec![
            op::LDI8,
            0,
            op::STA,
            0,
            op::NEW_ARRAY,
            op::STA,
            1,
            op::NEW_OBJ,
            op::SET_ELEM,
            1,
            0,
            op::LDI8,
            1,
            op::ADD,
            0,
            op::STA,
            0,
            op::JMP,
            7,
            0,
            0,
            0,
        ],
        vec![],
        2,
    );
    let module = engine.load_nbc(&raw).unwrap();
    assert_eq!(
        engine.run_module(&mut ctx, module).err(),
        Some(Error::OutOfMemory)
    );
}

#[test]
fn builtins_json_object_array_string_math_and_error_work_together() {
    let engine = Engine::new(10_000);
    let mut ctx = engine.create_context().unwrap();
    let mut budget = 10_000usize;

    let parsed = json::parse(
        &mut ctx.heap,
        &mut ctx.atoms,
        &ctx.intrinsics,
        r#"{"a": 1, "b": [3, 1, 2], "s": "hola"}"#,
        &mut budget,
        &ctx.intrinsics,
    )
    .unwrap();
    ctx.roots.push(parsed);
    let root_obj = parsed.as_object().unwrap();

    // Object.keys + Object.is
    let keys = object::keys(
        &mut ctx.heap,
        &ctx.atoms,
        &ctx.intrinsics,
        root_obj,
        &ctx.intrinsics,
    )
    .unwrap();
    assert_eq!(ctx.heap.array_len(keys).unwrap(), 3);
    assert!(object::is(Value::NAN, Value::NAN));
    assert!(!object::is(Value::from_f64(-0.0), Value::from_f64(0.0)));

    // Array.sort con comparador dinámico
    let b_atom = ctx.atoms.intern_str("b");
    let arr = ctx
        .heap
        .get_property(root_obj, b_atom)
        .unwrap()
        .as_object()
        .unwrap();
    array::sort_with_comparator(&mut ctx.heap, arr, &mut budget, &mut |_h, x, y| {
        Ok(x.as_number().unwrap() - y.as_number().unwrap())
    })
    .unwrap();
    let out = json::stringify(&ctx.heap, &ctx.atoms, parsed, &mut budget).unwrap();
    assert_eq!(out, r#"{"a":1,"b":[1,2,3],"s":"hola"}"#);

    // Detección de ciclos en JSON.stringify
    let c_atom = ctx.atoms.intern_str("self");
    ctx.heap
        .set_property(root_obj, c_atom, parsed, &ctx.roots)
        .unwrap();
    let cyc = json::stringify(&ctx.heap, &ctx.atoms, parsed, &mut budget);
    assert_eq!(
        cyc.err(),
        Some(BuiltinError::Throw(
            JsErrorKind::TypeError,
            "estructura JSON circular"
        ))
    );

    // Límite de profundidad en JSON.parse
    let deep = "[".repeat(300) + &"]".repeat(300);
    let deep_res = json::parse(
        &mut ctx.heap,
        &mut ctx.atoms,
        &ctx.intrinsics,
        &deep,
        &mut budget,
        &ctx.intrinsics,
    );
    assert!(matches!(
        deep_res.err(),
        Some(BuiltinError::Throw(JsErrorKind::RangeError, _))
    ));

    // String.repeat con guardia de presupuesto
    let s = ctx.heap.alloc_str("ab", &ctx.roots).unwrap();
    let rep = string::repeat(&mut ctx.heap, s, 3, &mut budget, &ctx.roots).unwrap();
    assert!(ctx.heap.get_string(rep).unwrap().eq_str("ababab"));
    let mut tiny_budget = 2usize;
    assert_eq!(
        string::repeat(&mut ctx.heap, s, 10, &mut tiny_budget, &ctx.roots).err(),
        Some(BuiltinError::BudgetExceeded)
    );

    // Math y Error
    assert!((math::floor(-1.2) - (-2.0)).abs() < 1e-12);
    assert_eq!(math::imul(-1, 5), -5);
    let err_obj = error::create(
        &mut ctx.heap,
        &ctx.atoms,
        &ctx.intrinsics,
        JsErrorKind::TypeError,
        "fallo controlado",
        &ctx.roots,
    )
    .unwrap();
    let name_atom = ctx.atoms.intern_str("name");
    let name_sh = ctx
        .heap
        .get_property(err_obj, name_atom)
        .unwrap()
        .as_string()
        .unwrap();
    assert!(ctx.heap.get_string(name_sh).unwrap().eq_str("TypeError"));
}

#[test]
fn fused_comparisons_verify_registers_and_instruction_boundaries() {
    for code in op::LT_JMP_FALSE..=op::GE_JMP_FALSE {
        for (r, pc) in [(1, 6), (0, 2)] {
            let invalid = wrap_nbc(vec![code, r, pc, 0, 0, 0, op::RET], vec![], 1);
            assert!(Engine::new(100).load_nbc(&invalid).is_err());
        }
    }
}
