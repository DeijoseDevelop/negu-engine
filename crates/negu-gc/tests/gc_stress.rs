use negu_gc::{ArrayStorage, GcError, Heap, HeapConfig, ObjectKind, RootStack};
use negu_runtime::{AtomId, Value};

#[test]
fn collects_cycles_and_preserves_rooted_objects() {
    let mut heap = Heap::new(HeapConfig::default());
    let mut roots = RootStack::new();
    let next = AtomId(1);

    let a = heap.alloc_ordinary(None, &roots).unwrap();
    let b = heap.alloc_ordinary(None, &roots).unwrap();
    heap.set_property(a, next, Value::from_object(b), &roots)
        .unwrap();
    heap.set_property(b, next, Value::from_object(a), &roots)
        .unwrap();
    assert_eq!(heap.stats().live_objects, 2);

    // Con raíz viva, el ciclo sobrevive a la colección.
    roots.push(Value::from_object(a));
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, 2);

    // Al soltar la raíz, el ciclo completo se recolecta.
    roots.pop();
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, 0);
    assert_eq!(heap.stats().allocated_bytes, 0);
}

#[test]
fn deep_graph_marks_iteratively_without_stack_overflow() {
    let mut heap = Heap::new(HeapConfig {
        heap_limit_bytes: 64 * 1024 * 1024,
        initial_gc_threshold: 64 * 1024 * 1024,
        growth_factor_pct: 200,
    });
    let mut roots = RootStack::new();
    let link = AtomId(1);
    #[cfg(miri)]
    const DEPTH: usize = 500;
    #[cfg(not(miri))]
    const DEPTH: usize = 50_000;

    let mut head = heap.alloc_ordinary(None, &roots).unwrap();
    roots.push(Value::from_object(head));
    for _ in 0..DEPTH {
        let next = heap.alloc_ordinary(None, &roots).unwrap();
        heap.set_property(head, link, Value::from_object(next), &roots)
            .unwrap();
        head = next;
    }
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, DEPTH + 1);

    roots.pop();
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, 0);
}

#[test]
fn oom_injection_never_panics_and_preserves_live_state() {
    let mut roots = RootStack::new();
    #[cfg(miri)]
    const OOM_STEP: usize = 256;
    #[cfg(not(miri))]
    const OOM_STEP: usize = 64;
    for limit in (0..2048).step_by(OOM_STEP) {
        let mut heap = Heap::new(HeapConfig {
            heap_limit_bytes: limit,
            initial_gc_threshold: limit.max(1) / 2,
            growth_factor_pct: 200,
        });
        let scope = roots.open_scope();
        let mut ok_count = 0usize;
        let mut saw_oom = false;
        for i in 0..64 {
            match heap.alloc_ordinary(None, &roots) {
                Ok(h) => {
                    roots.push(Value::from_object(h));
                    let _ = heap.set_property(h, AtomId(1), Value::from_int32(i), &roots);
                    ok_count += 1;
                }
                Err(GcError::OutOfMemory) => {
                    saw_oom = true;
                    break;
                }
                Err(other) => panic!("error inesperado: {other:?}"),
            }
        }
        assert!(saw_oom, "limit={limit} debió disparar OOM");
        assert_eq!(heap.stats().live_objects, ok_count);
        roots.close_scope(scope);
        heap.collect(&roots);
        assert_eq!(heap.stats().live_objects, 0);
    }
}

#[test]
fn recycles_handles_without_unbounded_table_growth() {
    let mut heap = Heap::new(HeapConfig {
        heap_limit_bytes: 16 * 1024 * 1024,
        initial_gc_threshold: 4096,
        growth_factor_pct: 200,
    });
    let roots = RootStack::new();
    #[cfg(miri)]
    const ITERS: usize = 500;
    #[cfg(not(miri))]
    const ITERS: usize = 20_000;
    for _ in 0..ITERS {
        let _ = heap.alloc_ordinary(None, &roots).unwrap();
    }
    let stats = heap.stats();
    assert!(
        stats.handle_capacity < 512,
        "tabla de handles creció demasiado: {}",
        stats.handle_capacity
    );
    assert!(stats.collections > 0);
}

#[test]
fn array_storage_transitions_unboxed_compact_and_sparse() {
    let mut heap = Heap::new(HeapConfig::default());
    let mut roots = RootStack::new();
    let arr = heap.alloc_array(None, &roots).unwrap();
    roots.push(Value::from_object(arr));

    heap.array_push(arr, Value::from_int32(10), &roots).unwrap();
    assert!(matches!(
        &heap.get_object(arr).unwrap().kind,
        ObjectKind::Array(s) if matches!(s.as_ref(), ArrayStorage::UnboxedI32(_))
    ));

    heap.array_push(arr, Value::from_f64(1.5), &roots).unwrap();
    assert!(matches!(
        &heap.get_object(arr).unwrap().kind,
        ObjectKind::Array(s) if matches!(s.as_ref(), ArrayStorage::Compact64(_))
    ));

    heap.array_set(arr, 4096, Value::from_int32(99), &roots)
        .unwrap();
    assert!(matches!(
        &heap.get_object(arr).unwrap().kind,
        ObjectKind::Array(s) if matches!(s.as_ref(), ArrayStorage::Sparse { .. })
    ));
    assert_eq!(heap.array_len(arr).unwrap(), 4097);
    assert_eq!(heap.array_get(arr, 4096).unwrap().as_int32(), Some(99));
    assert!(heap.array_get(arr, 2000).unwrap().is_undefined());
}

#[test]
fn array_set_checks_oom_before_mutating() {
    let mut heap = Heap::new(HeapConfig {
        heap_limit_bytes: core::mem::size_of::<negu_gc::HeapObject>()
            + core::mem::size_of::<ArrayStorage>()
            + 32,
        initial_gc_threshold: 64,
        growth_factor_pct: 200,
    });
    let mut roots = RootStack::new();
    let arr = heap.alloc_array(None, &roots).unwrap();
    roots.push(Value::from_object(arr));
    heap.array_push(arr, Value::from_int32(1), &roots).unwrap();
    let len_before = heap.array_len(arr).unwrap();
    let bytes_before = heap.stats().allocated_bytes;

    let res = heap.array_set(arr, 100, Value::from_int32(42), &roots);
    assert_eq!(res, Err(GcError::OutOfMemory));
    assert_eq!(heap.array_len(arr).unwrap(), len_before);
    assert_eq!(heap.stats().allocated_bytes, bytes_before);
}

#[test]
fn weak_map_ephemerons_release_dead_keys_and_cycles() {
    let mut heap = Heap::new(HeapConfig::default());
    let mut roots = RootStack::new();
    let link = AtomId(1);

    let wm = heap.alloc_weak_map(None, &roots).unwrap();
    roots.push(Value::from_object(wm));

    // Caso 1: clave muerta libera su valor aunque WeakMap siga vivo.
    let key1 = heap.alloc_ordinary(None, &roots).unwrap();
    let val1 = heap.alloc_ordinary(None, &roots).unwrap();
    if let ObjectKind::WeakMap(entries) = &mut heap.get_object_mut(wm).unwrap().kind {
        entries.push((key1, Value::from_object(val1)));
    }
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, 1);

    // Caso 2: ciclo k -> v -> k a través de WeakMap se recolecta si cae raíz de k.
    let key2 = heap.alloc_ordinary(None, &roots).unwrap();
    roots.push(Value::from_object(key2));
    let val2 = heap.alloc_ordinary(None, &roots).unwrap();
    heap.set_property(val2, link, Value::from_object(key2), &roots)
        .unwrap();
    if let ObjectKind::WeakMap(entries) = &mut heap.get_object_mut(wm).unwrap().kind {
        entries.push((key2, Value::from_object(val2)));
    }
    // Con raíz viva en key2, tanto key2 como val2 sobreviven por ephemeron.
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, 3);

    // Al soltar key2, ni key2 ni val2 sobreviven.
    roots.pop();
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, 1);
    match &heap.get_object(wm).unwrap().kind {
        ObjectKind::WeakMap(entries) => assert!(entries.is_empty()),
        _ => panic!("esperaba WeakMap"),
    }
}

#[test]
fn weak_map_ephemeron_chain_propagates_to_fixed_point() {
    let mut heap = Heap::new(HeapConfig::default());
    let mut roots = RootStack::new();
    let wm = heap.alloc_weak_map(None, &roots).unwrap();
    roots.push(Value::from_object(wm));

    let k1 = heap.alloc_ordinary(None, &roots).unwrap();
    let k2 = heap.alloc_ordinary(None, &roots).unwrap();
    let k3 = heap.alloc_ordinary(None, &roots).unwrap();
    if let ObjectKind::WeakMap(entries) = &mut heap.get_object_mut(wm).unwrap().kind {
        // Orden inverso para obligar a varias pasadas de punto fijo.
        entries.push((k2, Value::from_object(k3)));
        entries.push((k1, Value::from_object(k2)));
    }
    roots.push(Value::from_object(k1));
    heap.collect(&roots);
    assert_eq!(heap.stats().live_objects, 4);
}

#[test]
fn object_kind_stays_compact_and_reports_heap_object_size() {
    let kind_size = core::mem::size_of::<ObjectKind>();
    let obj_size = core::mem::size_of::<negu_gc::HeapObject>();
    assert!(kind_size <= 16, "ObjectKind creció a {kind_size} B");
    assert!(obj_size <= 96, "HeapObject creció a {obj_size} B");
    println!("sizeof(ObjectKind)={kind_size} sizeof(HeapObject)={obj_size}");
}

#[cfg(feature = "fixed-handles")]
#[test]
fn shape_limit_is_atomic_and_cached_transitions_remain_available() {
    let mut heap = Heap::with_fixed_budget(HeapConfig::default(), 8, 8, 2).unwrap();
    let roots = RootStack::new();
    let a = heap.alloc_ordinary(None, &roots).unwrap();
    let b = heap.alloc_ordinary(None, &roots).unwrap();
    let key = AtomId(22);
    heap.set_property(a, key, Value::TRUE, &roots).unwrap();
    heap.set_property(b, key, Value::FALSE, &roots).unwrap();
    let before = heap.stats().allocated_bytes;
    assert_eq!(
        heap.alloc_ordinary(Some(a), &roots),
        Err(GcError::OutOfMemory)
    );
    assert_eq!(heap.set_prototype(b, Some(a)), Err(GcError::OutOfMemory));
    assert!(!heap.get_object(a).unwrap().is_proto);
    assert_eq!(heap.delete_property(a, key), Err(GcError::OutOfMemory));
    assert_eq!(heap.freeze(a), Err(GcError::OutOfMemory));
    assert_eq!(heap.seal(a), Err(GcError::OutOfMemory));
    assert!(heap.get_object(a).unwrap().extensible);
    assert!(
        heap.get_own_property(a, key)
            .unwrap()
            .unwrap()
            .same_value(Value::TRUE)
    );
    assert_eq!(heap.stats().allocated_bytes, before);
}
