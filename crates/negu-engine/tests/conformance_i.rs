#![cfg(feature = "compiler")]

//! Pruebas mínimas de reproducción y regresión para los lotes `I3`–`I4` (`ADR-0077`).

use negu_engine::{Engine, Error};

fn eval_str(src: &str) -> String {
    let engine = Engine::builder().instruction_budget(20_000_000).build();
    let mut ctx = engine.create_context().expect("context");
    let v = engine.eval_in(&mut ctx, src).expect("eval");
    ctx.format_value(v)
}

#[cfg(feature = "nano")]
fn eval_nano_str(src: &str) -> String {
    let compiler = Engine::new(20_000_000);
    let nbc = compiler.compile_to_nbc_compact(src).expect("nbc");
    let mut nano =
        negu_engine::Nano::new(20_000_000, negu_engine::HeapConfig::default()).expect("nano");
    let v = nano.run(nbc.into()).expect("nano run");
    nano.format_value(v)
}

#[cfg(feature = "fixed-handles")]
fn eval_fixed_nano_str(src: &str) -> String {
    let compiler = Engine::new(20_000_000);
    let nbc = compiler.compile_to_nbc_compact(src).expect("nbc");
    let mut buf = vec![0u8; 64 * 1024];
    let mut nano = negu_engine::FixedNano::new(&mut buf, 20_000_000).expect("fixed nano");
    let prog = nano.install_nbc(&nbc).expect("install");
    let v = nano.invoke(prog).expect("invoke");
    let mut out = [0u8; 256];
    let n = nano.format_value_into(v, &mut out);
    String::from_utf8_lossy(&out[..n]).into_owned()
}

#[test]
fn i3_function_prototype_constructor_and_arrow() {
    let src = r#"
        function Foo() {}
        var x = new Foo();
        var cd = Object.getOwnPropertyDescriptor(Foo.prototype, "constructor");
        var pd = Object.getOwnPropertyDescriptor(Foo, "prototype");
        var a = () => {};
        [
            x.constructor === Foo,
            cd.writable,
            cd.enumerable,
            cd.configurable,
            pd.writable,
            pd.enumerable,
            pd.configurable,
            a.prototype === undefined,
            !("prototype" in a)
        ].join(",");
    "#;
    let expected = "true,true,false,true,true,false,false,true,true";
    assert_eq!(eval_str(src), expected);
    #[cfg(feature = "nano")]
    assert_eq!(eval_nano_str(src), expected);
    #[cfg(feature = "fixed-handles")]
    assert_eq!(eval_fixed_nano_str(src), expected);
}

#[test]
fn i3_unicode_other_id_and_reserved_enum() {
    let src = "var a℘ = 1, a℮ = 2, a፩ = 3, a· = 4; (a℘ + a℮ + a፩ + a·) + ':' + ({ enum: 7 }).enum;";
    assert_eq!(eval_str(src), "10:7");
    let engine = Engine::new(100_000);
    assert!(matches!(
        engine.compile_to_nbc_compact("var enum = 1;"),
        Err(Error::SyntaxError(_))
    ));
    assert!(matches!(
        engine.compile_to_nbc_compact("var import = 1;"),
        Err(Error::SyntaxError(_))
    ));
    assert!(matches!(
        engine.compile_to_nbc_compact("var export = 1;"),
        Err(Error::SyntaxError(_))
    ));
}

#[test]
fn i3_class_methods_and_accessors_non_enumerable() {
    let src = r#"
        class C {
            m() {}
            *g() {}
            get p() { return 1; }
            static s() {}
            ["c"]() {}
        }
        var dm = Object.getOwnPropertyDescriptor(C.prototype, "m");
        var dg = Object.getOwnPropertyDescriptor(C.prototype, "g");
        var dp = Object.getOwnPropertyDescriptor(C.prototype, "p");
        var dc = Object.getOwnPropertyDescriptor(C.prototype, "c");
        var ds = Object.getOwnPropertyDescriptor(C, "s");
        [
            dm.enumerable, dm.writable, dm.configurable,
            dg.enumerable, dp.enumerable,
            dc.enumerable, dc.writable, dc.configurable,
            ds.enumerable, ds.writable, ds.configurable
        ].join(",");
    "#;
    assert_eq!(
        eval_str(src),
        "false,true,true,false,false,false,true,true,false,true,true"
    );
    assert_eq!(
        eval_str(
            "function* g() {} Object.getOwnPropertyNames(g.prototype).length + ':' + Object.getOwnPropertyNames(function*() {}.prototype).length"
        ),
        "0:0"
    );
}

#[test]
fn i4_bigint64_typed_arrays_and_bigint_update() {
    let src = r#"
        var a = new BigInt64Array(2);
        a[0] = -1n;
        a[1] = 9223372036854775808n;
        var u = new BigUint64Array([0n, -1n]);
        var buf = new ArrayBuffer(16);
        var dv = new DataView(buf);
        dv.setBigInt64(0, -1234567890123n, true);
        dv.setBigUint64(8, 18446744073709551615n, true);
        var b2 = new BigInt64Array(buf, 0, 1);
        var mapped = a.map(function(v) { return v; });
        var numErr = "no";
        try { a[0] = 5; } catch (e) { numErr = e.name; }
        var biErr = "no";
        try { new Int32Array(1)[0] = 5n; } catch (e) { biErr = e.name; }
        var k = 1n;
        var p1 = k++;
        var p2 = ++k;
        var p3 = k--;
        var p4 = --k;
        [
            BigInt64Array.BYTES_PER_ELEMENT,
            BigUint64Array.BYTES_PER_ELEMENT,
            a[0].toString(),
            a[1].toString(),
            u[1].toString(),
            dv.getBigInt64(0, true).toString(),
            dv.getBigUint64(8, true).toString(),
            b2[0].toString(),
            mapped.length,
            numErr,
            biErr,
            p1.toString(),
            p2.toString(),
            p3.toString(),
            p4.toString(),
            k.toString()
        ].join(",");
    "#;
    assert_eq!(
        eval_str(src),
        "8,8,-1,-9223372036854775808,18446744073709551615,-1234567890123,18446744073709551615,-1234567890123,2,TypeError,TypeError,1,3,3,1,1"
    );
}

#[test]
fn i4_object_has_own_core_and_nano() {
    let src = r#"
        var err = "no";
        try { Object.hasOwn(null, "a"); } catch (e) { err = e.name; }
        var proto = { a: 1 };
        var child = Object.create(proto);
        child.b = 2;
        [
            Object.hasOwn({ a: 1 }, "a"),
            Object.hasOwn(child, "a"),
            Object.hasOwn(child, "b"),
            Object.hasOwn(Object.create(null), "x"),
            Object.hasOwn([10, 20], 1),
            Object.hasOwn([10, 20], 5),
            err
        ].join(",");
    "#;
    let expected = "true,false,true,false,true,false,TypeError";
    assert_eq!(eval_str(src), expected);
    #[cfg(feature = "nano")]
    assert_eq!(eval_nano_str(src), expected);
    #[cfg(feature = "fixed-handles")]
    assert_eq!(eval_fixed_nano_str(src), expected);
}

#[test]
fn i4_regexp_unicode_properties() {
    let src = r#"
        [
            /\p{ASCII_Hex_Digit}/u.test("f"),
            /\p{ID_Start}/u.test("℘"),
            /\p{General_Category=Letter}/u.test("A"),
            /\p{Any}/u.test("!"),
            /\p{S}/u.test("$"),
            /\p{Z}/u.test(" "),
            /\p{ID_Continue}/u.test("1"),
            /\p{gc=Nd}/u.test("9"),
            /\p{Assigned}/u.test("A")
        ].join(",");
    "#;
    assert_eq!(
        eval_str(src),
        "true,true,true,true,true,true,true,true,true"
    );
}
