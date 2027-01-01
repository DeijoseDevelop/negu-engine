// Consumidor C++17 externo sobre negu.hpp (ABI 1.3).
#include "negu.hpp"
#include <cassert>
#include <cstdint>
#include <fstream>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

static std::vector<uint8_t> read_file(const std::string &path) {
    std::ifstream in(path, std::ios::binary);
    assert(in.good());
    return std::vector<uint8_t>(std::istreambuf_iterator<char>(in),
                                std::istreambuf_iterator<char>());
}

static void expect_status(NeguStatus expected, const std::function<void()> &fn) {
    bool caught = false;
    try {
        fn();
    } catch (const negu::Error &e) {
        caught = true;
        assert(e.status() == expected);
    }
    assert(caught);
}

struct HostNative {
    int value = 7;
    int finalized = 0;
};

static void run(const std::string &dir, uint32_t tier) {
    assert(negu::Engine::abi_version() == NEGU_ABI_VERSION);
    assert(negu::Engine::supports_abi_1_3());

    NeguEngineConfig cfg = negu_config_default();
    cfg.execution_tier = tier;
    cfg.instruction_budget = 50'000'000u;
    negu::Engine engine(cfg);
    negu::Context ctx(engine);

    // Interoperabilidad: objeto anidado, array, vista binaria y función.
    auto mod = engine.load_nbc(read_file(dir + "/interop.nbc"));
    auto surface_val = ctx.run_module(mod);
    assert(surface_val.kind() == NEGU_VAL_OBJECT);
    negu::Object surface(ctx, surface_val);
    negu::Persistent keep(ctx, surface_val);
    {
        negu::RootScope scope(ctx);
        (void)scope.push(keep.get());
        auto nested = negu::Object(ctx, surface.get("nested"));
        assert(nested.get("value").as_number() == 1.0);
        nested.set("value", negu::Value::int32(41));
        assert(nested.get("value").as_number() == 41.0);
        auto list = negu::Array(ctx, surface.get("list"));
        assert(list.length() == 3);
        assert(list.push(negu::Value::int32(40)) == 4);
        assert(list.get(3).as_number() == 40.0);
        bool present = false;
        list.get(9, &present);
        assert(!present);

        auto buffer = negu::ArrayBuffer(ctx, surface.get("buffer"));
        assert(buffer.size() == 24);
        const std::vector<uint8_t> written = {0x11, 0x22, 0x33};
        buffer.write(6, written);
        assert(buffer.read(6, 3) == written);
        expect_status(NEGU_ERR_OUT_OF_BOUNDS, [&] { (void)buffer.read(22, 4); });
        uint8_t outside[4] = {0};
        buffer.write(0, outside, 0);
        auto left = buffer.read(0, 4);
        for (auto b : left) assert(b == 0xEE);

        auto view = negu::TypedArray(ctx, surface.get("view"));
        assert(view.kind() == NEGU_TYPED_ARRAY_UINT8);
        assert(view.byte_offset() == 4 && view.byte_length() == 12);
        assert(view.length() == 12 && view.element_size() == 1 && !view.detached());
        assert(view.buffer().size() == 24);
        assert(view.read_bytes(2, 3) == written);

        auto bump = negu::Function(ctx, surface.get("bump"));
        (void)ctx.gc_collect();
        auto original = keep.get();
        auto result = bump.call(original, {negu::Value::int32(1)});
        assert(result.as_number() == 42.0);
        assert(ctx.to_string(surface.call_method("selfCheck")) == "1");

        auto method_result = surface.call_method("bump", {negu::Value::int32(1)});
        assert(method_result.as_number() == 42.0);
    }

    // Edges: callbacks, errores, NUL/emoji, símbolos, bigint, host objects.
    int collect_calls = 0;
    ctx.register_native("hostCollect", 0, [&](negu::Context &, negu::Value,
                                               const std::vector<negu::Value> &) {
        collect_calls++;
        return negu::Value::undefined();
    });
    auto edges = engine.load_nbc(read_file(dir + "/edges.nbc"));
    (void)ctx.run_module(edges);
    negu::Object throw_obj(ctx, ctx.global_get("throwObj"));
    expect_status(NEGU_ERR_EXCEPTION, [&] { (void)throw_obj.get("boom"); });
    auto info = ctx.last_error_info();
    assert(info.kind == NEGU_ERROR_KIND_EXCEPTION);
    assert(info.message.find("getter-boom") != std::string::npos);
    ctx.clear_error();

    negu::Object reentry(ctx, ctx.global_get("reentryObj"));
    assert(reentry.get("trigger").as_number() == 7.0);
    assert(collect_calls == 1);

    negu::Object undef(ctx, ctx.global_get("undefObj"));
    auto present_val = undef.get("present");
    assert(present_val.is_undefined() && undef.has("present"));
    expect_status(NEGU_ERR_NOT_FOUND, [&] { (void)undef.get("absent"); });

    negu::Object nul_obj(ctx, ctx.global_get("nulObj"));
    assert(nul_obj.get(std::string_view("a\0b", 3)).as_number() == 5.0);
    auto nul_id = negu::PropertyId::create(ctx, std::string_view("a\0b", 3));
    assert(nul_id.get(nul_obj).as_number() == 5.0);
    nul_id.set(nul_obj, negu::Value::int32(8));
    assert(nul_id.get(nul_obj).as_number() == 8.0);

    auto symbol = ctx.global_get("symValue");
    assert(symbol.kind() == NEGU_VAL_SYMBOL);
    negu::Object sym_obj(ctx, ctx.global_get("symObj"));
    assert(sym_obj.get(symbol).as_number() == 9.0);
    auto sym_keys = sym_obj.keys(NEGU_OBJECT_KEYS_INCLUDE_SYMBOLS);
    assert(sym_keys.length() == 2);
    auto big = ctx.global_get("bigValue");
    assert(big.kind() == NEGU_VAL_BIGINT);
    assert(ctx.to_string(big) == "123456789012345678901234567890");

    negu::Object frozen(ctx, ctx.global_get("frozenObj"));
    expect_status(NEGU_ERR_WRITE_REJECTED, [&] {
        frozen.set("x", negu::Value::int32(2));
    });
    auto arrow = negu::Function(ctx, ctx.global_get("arrowFn"));
    expect_status(NEGU_ERR_NOT_CONSTRUCTABLE, [&] { (void)arrow.construct(); });
    auto ctor = negu::Function(ctx, ctx.global_get("Ctor"));
    auto instance = ctor.construct({negu::Value::int32(21)});
    negu::Object inst(ctx, instance);
    assert(inst.get("value").as_number() == 21.0);

    // Callback tipado en C++ con argumento objeto y cadena NUL/emoji.
    auto typed_echo = negu::HostFunction::create(
        ctx, "typedEcho", 1,
        [](negu::Context &c, negu::Value, const std::vector<negu::Value> &args) {
            if (args.size() == 1 && args[0].kind() == NEGU_VAL_STRING) {
                return args[0];
            }
            if (args.size() == 1 && args[0].kind() == NEGU_VAL_OBJECT) {
                return args[0];
            }
            return c.make_string("?");
        });
    ctx.global_set("typedEcho", typed_echo.value());
    auto call_typed = negu::Function(ctx, ctx.global_get("callTyped"));
    auto subject = ctx.global_get("typedSubject");
    auto returned = call_typed.call(negu::Value::undefined(), {subject});
    negu::Object returned_obj(ctx, returned);
    assert(returned_obj.get("x").as_number() == 5.0);
    auto text_out = call_typed.call(negu::Value::undefined(),
                                    {ctx.make_string(std::string_view("A\0\xF0\x9F\x98\x80", 6))});
    assert(ctx.to_string(text_out) == std::string("A\0\xF0\x9F\x98\x80", 6));

    // HostObject con datos opacos y finalizador único.
    auto hdata = std::make_shared<HostNative>();
    auto finalized = std::make_shared<int>(0);
    auto ctx_ptr = &ctx;
    negu::HostObject::Handlers handlers;
    handlers.get = [hdata, ctx_ptr](negu::Value key) -> std::optional<negu::Value> {
        if (ctx_ptr->to_string(key) == "answer") return negu::Value::int32(hdata->value);
        return std::nullopt;
    };
    handlers.set = [hdata, ctx_ptr](negu::Value key, negu::Value value) -> std::optional<bool> {
        if (ctx_ptr->to_string(key) != "answer") return std::nullopt;
        hdata->value = static_cast<int>(value.as_number());
        return true;
    };
    handlers.keys = [ctx_ptr](uint32_t) {
        return std::vector<negu::Value>{ctx_ptr->make_string("answer")};
    };
    handlers.finalize = [finalized] { (*finalized)++; };
    {
        auto host = negu::HostObject::create(ctx, 7001, std::move(handlers), hdata.get());
        assert(host.data<HostNative>(7001) == hdata.get());
        negu::Object host_view(ctx, host.value());
        assert(host_view.get("answer").as_number() == 7.0);
        host_view.set("answer", negu::Value::int32(12));
        assert(host_view.get("answer").as_number() == 12.0);
        auto keys = host_view.keys();
        assert(keys.length() == 1 && ctx.to_string(keys.get(0)) == "answer");
        auto use_host = negu::Function(ctx, ctx.global_get("useHost"));
        assert(use_host.call(negu::Value::undefined(), {host.value()}).as_number() == 12.0);
    }

    expect_status(NEGU_ERR_CONTEXT_MISMATCH, [&] {
        negu::Engine other_engine(cfg);
        negu::Context other_ctx(other_engine);
        negu::Object other_obj = negu::Object::create(other_ctx);
        (void)nul_id.get(other_obj);
    });

    // Cierre: los HostObject vivos se finalizan exactamente una vez.
    keep.reset();
    ctx.reset();
    assert(*finalized == 1);
    std::cout << "cpp_interop T" << tier << ": ok\n";
}

int main(int argc, char **argv) {
    assert(argc == 2);
    run(argv[1], NEGU_TIER_T0);
    run(argv[1], NEGU_TIER_T1);
    return 0;
}
