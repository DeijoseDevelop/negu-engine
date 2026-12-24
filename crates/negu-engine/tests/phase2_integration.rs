use negu_builtins::{BuiltinError, array, error, json, math, object, string};
use negu_bytecode::op;
use negu_engine::{Engine, Error, Program, Value};
use negu_runtime::JsErrorKind;

#[test]
fn vm_context_executes_object_and_array_bytecodes_with_shapes_and_gc() {
    let engine = Engine::new(1000);
    let mut ctx = engine.create_context().unwrap();
    let x = ctx.atoms.intern_str("x");
    let [x_lo, x_hi] = (x.0 as u16).to_le_bytes();

    // obj = {}; obj.x = 41; acc = obj.x + 1; return acc;
    let prog = Program {
        code: Box::new([
            op::NEW_OBJ,
            op::STA,
            0, // r0 = obj
            op::LDI8,
            41,
            op::SET_PROP,
            0,
            x_lo,
            x_hi,
            op::LDA,
            0,
            op::GET_PROP,
            x_lo,
            x_hi,
            op::STA,
            1, // r1 = 41
            op::LDI8,
            1,
            op::ADD,
            1,
            op::RET,
        ]),
        constants: Box::new([]),
        frame_size: 2,
    };
    let res = engine.run_with_context(&mut ctx, &prog).unwrap();
    assert_eq!(res.as_int32(), Some(42));
}

#[test]
fn vm_context_enforces_oom_limit_without_panicking() {
    let engine = Engine::new(1000).with_heap_limit(1024);
    let mut ctx = engine.create_context().unwrap();
    // Intenta asignar muchos objetos hasta agotar el heap de 1024 B.
    let prog = Program {
        code: Box::new([
            op::LDI8,
            0,
            op::STA,
            0, // r0 = i
            op::NEW_ARRAY,
            op::STA,
            1, // r1 = arr (mantiene vivos los objetos)
            op::NEW_OBJ,
            op::SET_ELEM,
            1,
            0, // arr[i] = obj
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
            0, // loop en 7
        ]),
        constants: Box::new([]),
        frame_size: 2,
    };
    assert_eq!(
        engine.run_with_context(&mut ctx, &prog).err(),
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
