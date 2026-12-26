use negu_engine::{Engine, Nano};
fn main() {
    for _ in 0..30 {
        let n = Nano::new(1000, Default::default())
            .unwrap()
            .heap_diagnostics();
        let c = Engine::heap_diagnostics(&Engine::new(1000).create_context().unwrap());
        println!(
            "nano {} {} core {} {}",
            n.live_objects, n.allocated_bytes, c.live_objects, c.allocated_bytes
        );
    }
}
