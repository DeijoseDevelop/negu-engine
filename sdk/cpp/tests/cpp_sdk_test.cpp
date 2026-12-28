#include <cassert>
#include <chrono>
#include <iostream>
#include <string>
#include <thread>
#include <vector>

#include "negu.hpp"

int main() {
    assert(negu::Engine::abi_version() == ((1u << 24) | (2u << 16) | 0u));
    assert(negu::Engine::supports_abi_1_2());
    assert(!negu::Engine::version_string().empty());
    assert(negu::Engine::has_compiler());
    (void)negu::Engine::has_intl();

    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 2'000'000u;
    negu::Engine engine(cfg);
    negu::Context ctx(engine);

    // Aritmética, strings, BigInt y movimiento RAII.
    auto v = ctx.eval("20 + 22;");
    assert(v.is_number() && v.as_number() == 42.0);

    auto bi = ctx.eval("99999999999999999999999999n + 1n;");
    assert(bi.is_bigint());
    assert(ctx.to_string(bi) == "100000000000000000000000000");

    // Roundtrip .nbc.
    auto nbc = engine.compile_nbc("let s = 0; for (let i = 1; i <= 5; i++) s += i; s;", true);
    auto mod = engine.load_nbc(nbc);
    auto mod_copy = mod.clone();
    assert(!mod.disassemble().empty());
    assert(ctx.run_module(mod_copy).as_number() == 15.0);

    // Excepciones JS traducidas a negu::Error.
    bool caught = false;
    try {
        (void)ctx.eval("throw new RangeError('boom-cpp');");
    } catch (const negu::Error &e) {
        caught = (e.status() == NEGU_ERR_EXCEPTION) &&
                 std::string(e.what()).find("boom-cpp") != std::string::npos;
    }
    assert(caught);

    // Promise + poll_jobs.
    (void)ctx.eval("var res = 0; Promise.resolve(6).then(x => { res = x * 7; });");
    assert(ctx.pending_jobs() >= 1);
    assert(ctx.poll_jobs(100) >= 1);
    assert(ctx.global_get("res").as_number() == 42.0);

    // Callback nativo C++ con reentrada JS -> C++ -> JS.
    int calls = 0;
    ctx.register_native("hostAdd", 2, [&](negu::Context &c, negu::Value,
                                          const std::vector<negu::Value> &args) {
        calls += 1;
        double a = args[0].as_number();
        double b = args[1].as_number();
        auto extra = c.eval("10;");
        return negu::Value::number(a + b + extra.as_number());
    });
    assert(ctx.eval("hostAdd(12, 20);").as_number() == 42.0);
    assert(calls == 1);

    // Interrupción asíncrona desde std::thread.
    NeguEngineConfig icfg = negu_config_default();
    icfg.instruction_budget = 500'000'000u;
    negu::Engine ieng(icfg);
    negu::Context ictx(ieng);
    auto ih = ictx.create_interrupt_handle();
    std::thread stopper([&]() {
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
        ih.interrupt();
    });
    bool interrupted = false;
    try {
        (void)ictx.eval("try { while (true) {} } catch (e) { 1; }");
    } catch (const negu::Error &e) {
        interrupted = (e.status() == NEGU_ERR_INTERRUPTED);
    }
    stopper.join();
    assert(interrupted);
    ih.clear();
    assert(ictx.eval("7 * 6;").as_number() == 42.0);

    // ABI 1.2.0: capacidades, instalación de módulos y error estructurado.
    auto cc = negu::Engine::compiled_capabilities();
    assert(cc.has_compiler == negu::Engine::has_compiler());
    assert(cc.has_t1 && !cc.has_jit);
    auto ctxc = ctx.capabilities();
    assert(ctxc.modern_stdlib);
    size_t base_progs = ctxc.installed_programs;
    auto pnbc = engine.compile_nbc("globalThis.acc = (globalThis.acc || 0) + 21; globalThis.acc;", true);
    auto pmod = engine.load_nbc(pnbc);
    auto prog = ctx.install_module(pmod);
    pmod.reset();
    assert(ctx.capabilities().installed_programs == base_progs + 1);
    assert(ctx.invoke(prog).as_number() == 21.0);
    assert(ctx.invoke(prog).as_number() == 42.0);
    ctx.uninstall(prog);
    assert(ctx.capabilities().installed_programs == base_progs);
    bool stale = false;
    try {
        (void)ctx.invoke(prog);
    } catch (const negu::Error &e) {
        stale = (e.status() == NEGU_ERR_INVALID_PROGRAM);
    }
    assert(stale);
    auto info = ctx.last_error_info();
    assert(info.status == NEGU_ERR_INVALID_PROGRAM);
    assert(info.kind == NEGU_ERROR_KIND_INVALID_PROGRAM);
    assert(info.resumable && !info.message.empty());
    ctx.clear_error();
    assert(ctx.last_error_info().status == NEGU_OK);

    std::cout << "cpp_sdk_test: ok\n";
    return 0;
}
