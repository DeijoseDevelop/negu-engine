#![cfg(feature = "fixed-handles")]
use negu_engine::{Error, Nano};

#[test]
fn nano_bootstrap_respects_object_limit() {
    let baseline = Nano::new(10000, Default::default()).unwrap();
    let count = baseline.heap_diagnostics().live_objects;
    assert!(matches!(
        Nano::with_fixed_handles(10000, Default::default(), count - 1, 512),
        Err(Error::OutOfMemory)
    ));
    let nano = Nano::with_fixed_handles(10000, Default::default(), count, 512).unwrap();
    assert_eq!(nano.heap_diagnostics().live_objects, count);
}

#[cfg(feature = "compiler")]
#[test]
fn external_bytecode_runs_with_preallocated_tables() {
    let engine = negu_engine::Engine::new(10000);
    let bytes = engine
        .compile_to_nbc_compact("JSON.stringify([1,2]);")
        .unwrap();
    let mut nano = Nano::with_fixed_handles(10000, Default::default(), 256, 512).unwrap();
    let reserved = nano.handle_storage_bytes();
    let value = nano.run(bytes.into()).unwrap();
    assert_eq!(nano.format_value(value), "[1,2]");
    nano.collect_garbage();
    assert_eq!(nano.handle_storage_bytes(), reserved);
}

#[cfg(feature = "compiler")]
#[test]
fn failed_module_does_not_pin_partial_literals() {
    let engine = negu_engine::Engine::new(10000);
    let bytes = engine
        .compile_to_nbc_compact("['first','second','third'];")
        .unwrap();
    let strings = Nano::new(10000, Default::default())
        .unwrap()
        .heap_diagnostics()
        .live_strings;
    let mut nano = Nano::with_fixed_handles(10000, Default::default(), 256, strings + 1).unwrap();
    nano.collect_garbage();
    let before = nano.heap_diagnostics().live_strings;
    assert!(matches!(nano.run(bytes.into()), Err(Error::OutOfMemory)));
    nano.collect_garbage();
    assert_eq!(nano.heap_diagnostics().live_strings, before);
    let retry = engine.compile_to_nbc_compact("'retry';").unwrap();
    let value = nano.run(retry.into()).unwrap();
    assert_eq!(nano.format_value(value), "retry");
}
#[test]
fn fixed_tables() {
    assert!(matches!(
        Nano::with_fixed_budget(10000, Default::default(), 512, 512, 1),
        Err(Error::OutOfMemory)
    ));
    let mut nano = Nano::with_fixed_budget(10000, Default::default(), 512, 512, 1024).unwrap();
    let bytes = nano.fixed_storage_bytes();
    eprintln!("Tablas {bytes} B");
    nano.collect_garbage();
    assert_eq!(nano.fixed_storage_bytes(), bytes);
}

#[cfg(feature = "compiler")]
#[test]
fn indirect_storage_grows_independently_of_fixed_tables() {
    let e = negu_engine::Engine::new(10000);
    let bytes = e
        .compile_to_nbc_compact("var a=[1,2,3,4]; var o={a:1,b:2,c:3,d:4,e:5,f:6};")
        .unwrap();
    let mut n = Nano::with_fixed_budget(10000, Default::default(), 512, 512, 1024).unwrap();
    let before = n.memory_breakdown();
    n.run(bytes.into()).unwrap();
    let (fixed, indirect) = n.memory_breakdown();
    eprintln!("Tablas {fixed} B, indirecta {} -> {indirect} B", before.1);
    assert_eq!(fixed, before.0);
    assert!(indirect > before.1);
    assert_eq!(indirect, n.heap_diagnostics().indirect_storage_bytes);
}
