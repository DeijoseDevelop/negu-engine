#include <cassert>
#include <chrono>
#include <iostream>
#include <string>
#include <thread>
#include <vector>

#include "negu.hpp"

int main() {
    assert(negu::Engine::abi_version() == NEGU_ABI_VERSION);
    assert(negu::Engine::supports_abi_1_2());
    assert(negu::Engine::supports_abi_1_3());
    assert(!negu::Engine::version_string().empty());
    assert(negu::Engine::has_compiler());
    (void)negu::Engine::has_intl();

    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 2'000'000u;
    negu::Engine engine(cfg);
    negu::Context ctx(engine);

    {
        negu::Context original(engine);
        negu::RootScope roots(original);
        auto obj = negu::Object::create(original);
        roots.push(obj.value());
        negu::Persistent held(original, obj.value());
        auto raw = held.raw();
        negu::Context moved(std::move(original));
        obj.set("answer", negu::Value::int32(42));
        assert(held.get().is_object() && obj.get("answer").as_number() == 42);
        held.reset();
        NeguValue out{};
        assert(negu_ref_get(moved.raw(), raw, &out) == NEGU_ERR_STALE_REFERENCE);
        roots.close();
    }

    // Tanto el retorno anticipado como una adquisición fallida deben
    // restaurar la pila de raíces al salir de los dos ámbitos.
    {
        negu::Context closed(engine);
        closed.reset();
        auto nested = [&](bool fail) {
            negu::RootScope outer(ctx);
            auto value = outer.push(negu::Object::create(ctx).value());
            negu::RootScope inner(ctx);
            inner.push(value);
            if (!fail) return;
            negu::Persistent invalid(closed, negu::Value::int32(1));
        };
        size_t before = 0;
        assert(negu_root_scope_open(ctx.raw(), &before) == NEGU_OK);
        for (bool fail : {false, true}) {
            try {
                nested(fail);
                assert(!fail);
            } catch (const negu::Error &e) {
                assert(fail && e.status() == NEGU_ERR_INVALID_ARG);
            }
            size_t after = 0;
            assert(negu_root_scope_open(ctx.raw(), &after) == NEGU_OK);
            assert(after == before);
            assert(negu_root_scope_close(ctx.raw(), after) == NEGU_OK);
        }
        assert(negu_root_scope_close(ctx.raw(), before) == NEGU_OK);
    }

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


    // ABI 1.3: objetos, arrays, funciones, buffers, PropertyId, HostObject y RAII.
    {
        negu::Object obj = negu::Object::create(ctx);
        negu::Object nested = negu::Object::create(ctx);
        nested.set("value", negu::Value::int32(1));
        obj.set("nested", nested.value());
        negu::Object nested_back(ctx, obj.get("nested"));
        assert(nested_back.get("value").as_number() == 1.0);
        nested_back.set("value", negu::Value::int32(41));
        assert(nested_back.get("value").as_number() == 41.0);
        assert(obj.has("nested"));
        assert(!obj.has("absent"));
        assert(!obj.has("absent", true));
        auto pid = negu::PropertyId::create(ctx, "nested");
        assert(pid.get(obj).kind() == NEGU_VAL_OBJECT);
        assert(pid.has(obj));
        auto value_id = negu::PropertyId::create(ctx, "value");
        value_id.set(nested_back, negu::Value::int32(42));
        assert(nested_back.get("value").as_number() == 42.0);
        assert(value_id.has(nested_back));
        auto keys = obj.keys();
        assert(keys.length() == 1);
        bool present = false;
        auto first_key = keys.get(0, &present);
        assert(present && ctx.to_string(first_key) == "nested");
        auto own_id = negu::PropertyId::create(ctx, "scratch");
        own_id.set(nested_back, negu::Value::int32(7));
        assert(own_id.has(nested_back));
        assert(own_id.erase(nested_back));
        assert(!own_id.has(nested_back));

        negu::Array arr = negu::Array::create(ctx, 3);
        assert(arr.length() == 3);
        arr.get(0, &present);
        assert(!present);
        arr.set(1, negu::Value::undefined());
        auto hole_value = arr.get(1, &present);
        assert(present && hole_value.is_undefined());
        assert(arr.push(negu::Value::int32(30)) == 4);

        negu::String str = negu::String::create(ctx, std::string_view("A\0😀", 6));
        assert(str.str().size() == 6);

        negu::ArrayBuffer ab = negu::ArrayBuffer::create(ctx, 12);
        assert(ab.size() == 12);
        const std::vector<uint8_t> payload = {1, 2, 3, 4};
        ab.write(4, payload);
        auto got = ab.read(4, 4);
        assert(got == payload);
        bool oob = false;
        try {
            (void)ab.read(10, 4);
        } catch (const negu::Error &e) {
            oob = e.status() == NEGU_ERR_OUT_OF_BOUNDS;
        }
        assert(oob);
        auto ta_value = ctx.eval("new Uint8Array(new ArrayBuffer(16), 4, 8);");
        negu::TypedArray ta(ctx, ta_value);
        assert(ta.kind() == NEGU_TYPED_ARRAY_UINT8);
        assert(ta.byte_offset() == 4 && ta.byte_length() == 8 && ta.length() == 8);
        assert(ta.element_size() == 1 && !ta.detached());
        ta.write_bytes(2, payload);
        assert(ta.read_bytes(2, 4) == payload);

        auto js_fn_val = ctx.eval("(function (a, b) { return a + b; })");
        negu::Function js_fn(ctx, js_fn_val);
        assert(js_fn.call(negu::Value::undefined(),
                          {negu::Value::int32(20), negu::Value::int32(22)}).as_number() == 42.0);
        bool not_ctor = false;
        try {
            auto arrow = ctx.eval("(() => 1)");
            negu::Function f(ctx, arrow);
            (void)f.construct();
        } catch (const negu::Error &e) {
            not_ctor = e.status() == NEGU_ERR_NOT_CONSTRUCTABLE;
        }
        assert(not_ctor);

        auto host_fn = negu::HostFunction::create(
            ctx, "hostMul", 2, [](negu::Context &, negu::Value,
                                  const std::vector<negu::Value> &args) {
                return negu::Value::number(args[0].as_number() * args[1].as_number());
            });
        assert(host_fn.call(negu::Value::undefined(),
                            {negu::Value::number(6), negu::Value::number(7)}).as_number() == 42.0);
        bool host_not_ctor = false;
        try {
            (void)host_fn.construct();
        } catch (const negu::Error &e) {
            host_not_ctor = e.status() == NEGU_ERR_NOT_CONSTRUCTABLE;
        }
        assert(host_not_ctor);
        ctx.global_set("hostMul", host_fn.value());
        assert(ctx.eval("hostMul(6, 7);").as_number() == 42.0);

        struct NativeData {
            int answer;
            int finalized;
        };
        static NativeData native{5, 0};
        native.answer = 5;
        native.finalized = 0;
        negu::HostObject::Handlers h;
        h.get = [&](negu::Value key) -> std::optional<negu::Value> {
            if (ctx.to_string(key) == "answer") {
                return negu::Value::int32(native.answer);
            }
            return std::nullopt;
        };
        h.set = [&](negu::Value key, negu::Value value) -> std::optional<bool> {
            if (ctx.to_string(key) == "answer") {
                native.answer = static_cast<int>(value.as_number());
                return true;
            }
            return std::nullopt;
        };
        h.keys = [&](uint32_t) {
            return std::vector<negu::Value>{ctx.make_string("answer")};
        };
        h.finalize = [&]() { native.finalized++; };
        negu::HostObject ho = negu::HostObject::create(ctx, 5100, std::move(h), &native);
        assert(ho.data<NativeData>(5100) == &native);
        negu::Object host_view(ctx, ho.value());
        assert(host_view.get("answer").as_number() == 5.0);
        host_view.set("answer", negu::Value::int32(9));
        assert(host_view.get("answer").as_number() == 9.0);
        ctx.global_set("hostObj", ho.value());
        assert(ctx.eval("Object.keys(hostObj)[0] === 'answer' ? hostObj.answer : -1;")
                   .as_number() == 9.0);
        bool wrong_type = false;
        try {
            (void)ho.data<NativeData>(9999);
        } catch (const negu::Error &e) {
            wrong_type = e.status() == NEGU_ERR_TYPE;
        }
        assert(wrong_type);

        negu::Persistent persistent;
        {
            negu::RootScope outer(ctx);
            auto keep = outer.push(obj.value());
            negu::RootScope inner(ctx);
            auto keep2 = inner.push(arr.value());
            persistent.reset(ctx, keep);
            (void)keep2;
        }
        ctx.gc_collect();
        negu::Object kept(ctx, persistent.get());
        assert(kept.get("nested").kind() == NEGU_VAL_OBJECT);
        persistent.reset();
        bool stale = false;
        try {
            (void)persistent.get();
        } catch (const negu::Error &e) {
            stale = e.status() == NEGU_ERR_INVALID_ARG;
        }
        assert(stale);

        // PropertyId de otro contexto debe rechazarse explícitamente.
        negu::Engine other_engine(cfg);
        negu::Context other_ctx(other_engine);
        negu::Object other_obj = negu::Object::create(other_ctx);
        bool mismatch = false;
        try {
            (void)pid.get(other_obj);
        } catch (const negu::Error &e) {
            mismatch = e.status() == NEGU_ERR_CONTEXT_MISMATCH;
        }
        assert(mismatch);

        struct FinalData { int value; int finalized; };
        FinalData fd{3, 0};
        int finalized = 0;
        {
            negu::Engine e2(cfg);
            negu::Context c2(e2);
            negu::HostObject::Handlers h2;
            h2.get = [&](negu::Value key) -> std::optional<negu::Value> {
                return key.kind() == NEGU_VAL_OBJECT ? std::nullopt : std::nullopt;
            };
            h2.finalize = [&]() { finalized++; };
            auto owned = negu::HostObject::create(c2, 5200, std::move(h2), &fd);
            (void)owned;
        }
        assert(finalized == 1 && fd.finalized == 0);
    }

    std::cout << "cpp_sdk_test: ok\n";
    return 0;
}
