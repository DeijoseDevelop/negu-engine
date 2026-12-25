#![cfg(feature = "compiler")]

//! Pruebas de conformidad ECMAScript Capa 1 (`ADR-0021`): constructores,
//! `PrimitiveWrapper`, `Boolean`, `ToPrimitive`, getters/setters,
//! descriptores (`defineProperty`/`getOwnPropertyDescriptor`/`freeze`/`seal`),
//! `Function.prototype.bind`, métodos de `Array`/`String`/`Math`, `TypeError`
//! capturable y equivalencia T0 vs T1.

use negu_engine::{Engine, ExecutionTier};

fn check_both_tiers(src: &str, expected: &str) {
    for (label, tier) in [("T0", ExecutionTier::T0), ("T1", ExecutionTier::T1)] {
        let engine = Engine::builder()
            .instruction_budget(20_000_000)
            .execution_tier(tier)
            .build();
        let mut ctx = engine.create_context().unwrap();
        let val = engine.eval_in(&mut ctx, src).unwrap();
        assert_eq!(ctx.format_value(val), expected, "{label} falló para: {src}");
    }
}

#[test]
fn constructors_primitive_wrappers_and_globals() {
    check_both_tiers(
        "Boolean(0) + ':' + Boolean('x') + ':' + typeof new Boolean(false) + ':' + (new Boolean(true)).valueOf() + ':' + (new Boolean(false)).toString();",
        "false:true:object:true:false",
    );
    check_both_tiers(
        "Number('42') + ':' + String(123) + ':' + (new String('abc')).length + ':' + parseInt('0xff', 16) + ':' + parseFloat('3.25em');",
        "42:123:3:255:3.25",
    );
    check_both_tiers(
        "Array(3).length + ':' + Array(1, 2, 3).join('-') + ':' + Object.keys(Object(null)).length;",
        "3:1-2-3:0",
    );
    check_both_tiers(
        "isNaN('x') + ':' + Number.isNaN('x') + ':' + isFinite('10') + ':' + Number.isFinite('10');",
        "true:false:true:false",
    );
    check_both_tiers(
        "decodeURIComponent(encodeURIComponent('a b&c=1'));",
        "a b&c=1",
    );
}

#[test]
fn to_primitive_bind_and_catchable_type_errors() {
    check_both_tiers(
        "var o = { valueOf: function() { return 10; } }; (o + 5) + ':' + ({ toString: function() { return 'hi'; } } + '!');",
        "15:hi!",
    );
    check_both_tiers(
        "function add(a, b) { return this.base + a + b; } var f = add.bind({ base: 100 }, 20); f(3);",
        "123",
    );
    check_both_tiers(
        "var caught = ''; try { var x = null; x.foo; } catch (e) { caught = e.name; } caught;",
        "TypeError",
    );
}

#[test]
fn accessors_descriptors_freeze_and_seal() {
    check_both_tiers(
        "var obj = { _v: 2, get v() { return this._v * 3; }, set v(x) { this._v = x + 1; } }; obj.v = 4; obj.v + ':' + obj._v;",
        "15:5",
    );
    check_both_tiers(
        "\
        var o = { a: 1 };
        Object.defineProperty(o, 'ro', { value: 7, writable: false, enumerable: false, configurable: false });
        o.ro = 99;
        var d = Object.getOwnPropertyDescriptor(o, 'ro');
        o.ro + ':' + d.writable + ':' + d.enumerable + ':' + d.configurable + ':' + Object.keys(o).join(',');",
        "7:false:false:false:a",
    );
    check_both_tiers(
        "\
        var f = { x: 1 };
        Object.freeze(f);
        f.x = 2; f.y = 3;
        var s = { x: 1 };
        Object.seal(s);
        s.x = 9; s.y = 4;
        f.x + ':' + Object.isFrozen(f) + ':' + s.x + ':' + Object.isSealed(s) + ':' + Object.isExtensible(s);",
        "1:true:9:true:false",
    );
    check_both_tiers(
        "var e = Object.entries({ a: 1, b: 2 }); Object.fromEntries(e).b + ':' + e.length;",
        "2:2",
    );
}

#[test]
fn array_string_and_math_layer1_methods() {
    check_both_tiers(
        "var a = [1, 2, 3]; var s = a.shift(); a.unshift(9); var sp = a.splice(1, 1, 7, 8); [s, a.join(','), sp.join(',')].join('|');",
        "1|9,7,8,3|2",
    );
    check_both_tiers(
        "[1, [2, [3]]].flat(2).join(',') + ':' + [1, 2, 3].at(-1) + ':' + [2, 4, 6].every(function(x){return x%2===0;}) + ':' + [1, 3, 5].some(function(x){return x===3;}) + ':' + [4, 5, 6].find(function(x){return x>4;});",
        "1,2,3:3:true:true:5",
    );
    check_both_tiers(
        "['a', 'b', 'c'].concat(['d']).reduceRight(function(acc, x){return acc + x;}, '') + ':' + Array.from('xy').join('-') + ':' + Array.of(5, 6).join('+');",
        "dcba:x-y:5+6",
    );
    check_both_tiers(
        "'hola'.includes('ol') + ':' + 'hola'.startsWith('ho') + ':' + 'hola'.endsWith('la') + ':' + '7'.padStart(3, '0') + ':' + 'a-b-a'.replaceAll('a', 'x') + ':' + '  hi  '.trimStart() + '|' + '  hi  '.trimEnd();",
        "true:true:true:007:x-b-x:hi  |  hi",
    );
    check_both_tiers(
        "(Math.abs(Math.sin(Math.PI / 2) - 1) < 1e-12) + ':' + (Math.abs(Math.cos(0) - 1) < 1e-12) + ':' + (Math.abs(Math.log(Math.E) - 1) < 1e-12) + ':' + Math.hypot(3, 4) + ':' + Math.cbrt(27);",
        "true:true:true:5:3",
    );
}
