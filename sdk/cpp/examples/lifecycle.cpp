#include <cassert>
#include <chrono>
#include <iostream>
#include <thread>

#include "negu.hpp"

int main() {
    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 50'000'000u;
    negu::Engine engine(cfg);
    negu::Context ctx(engine);

    if (negu::Engine::supports_abi_1_2()) {
        auto cc = negu::Engine::compiled_capabilities();
        assert(cc.abi_version == negu::Engine::abi_version());
        auto ctxc = ctx.capabilities();
        assert(ctxc.instruction_budget == cfg.instruction_budget);
    }

    auto nbc = engine.compile_nbc("globalThis.sum = (globalThis.sum || 0) + 21; globalThis.sum;", true);
    auto mod = engine.load_nbc(nbc);
    auto prog = ctx.install_module(mod);
    mod.reset();
    assert(ctx.invoke(prog).as_number() == 21.0);
    assert(ctx.invoke(prog).as_number() == 42.0);

    auto ih = ctx.create_interrupt_handle();
    std::thread stopper([&]() {
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
        ih.interrupt();
    });
    bool interrupted = false;
    try {
        (void)ctx.eval("try { while (true) {} } catch (e) { 1; }");
    } catch (const negu::Error &e) {
        interrupted = (e.status() == NEGU_ERR_INTERRUPTED);
    }
    stopper.join();
    assert(interrupted);
    ih.clear();
    assert(ctx.eval("20 + 22;").as_number() == 42.0);
    ctx.uninstall(prog);

    std::cout << "cpp_lifecycle: ok\n";
    return 0;
}
