use negu_engine::Nano;

fn main() {
    for _ in 0..30 {
        let dynamic = Nano::new(10000, Default::default()).unwrap();
        let stats = dynamic.heap_diagnostics();
        let fixed = Nano::with_fixed_handles(10000, Default::default(), 192, 256).unwrap();
        println!(
            "{} {} {} {} {}",
            stats.live_objects,
            stats.live_strings,
            stats.allocated_bytes,
            dynamic.handle_storage_bytes(),
            fixed.handle_storage_bytes()
        );
    }
}
