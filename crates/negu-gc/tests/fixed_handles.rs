#![cfg(feature = "fixed-handles")]
use negu_gc::{GcError, Heap};

#[test]
fn fixed_slots_recycle_without_growth_or_failed_charges() {
    let mut heap = Heap::with_fixed_handles(Default::default(), 1, 1).unwrap();
    let bytes = heap.handle_storage_bytes();
    assert!(bytes > 0);
    for _ in 0..30 {
        heap.alloc_ordinary(None, &()).unwrap();
        heap.alloc_str("a", &()).unwrap();
        let used = heap.stats().allocated_bytes;
        assert!(matches!(
            heap.alloc_ordinary(None, &()),
            Err(GcError::HandleTableExhausted)
        ));
        assert!(matches!(
            heap.alloc_str("b", &()),
            Err(GcError::HandleTableExhausted)
        ));
        assert_eq!(heap.stats().allocated_bytes, used);
        heap.collect(&());
        assert_eq!(heap.handle_storage_bytes(), bytes);
    }
}

#[test]
fn rejects_unrepresentable_capacity() {
    assert!(Heap::with_fixed_handles(Default::default(), 0, usize::MAX).is_err());
}
