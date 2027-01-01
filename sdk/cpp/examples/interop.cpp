// Ejemplo C++17 equivalente sobre negu.hpp (ABI 1.3).
#include <cassert>
#include <iostream>
#include <string>
#include <vector>

#include "negu.hpp"

int main() {
    const std::string source =
        "var buffer = new ArrayBuffer(16);"
        "var view = new Uint8Array(buffer, 4, 8);"
        "var ex = { nested: { value: 1 }, list: [1, 2], buffer: buffer, view: view,"
        "  bump: function (d) { return this === ex ? this.nested.value + d : -999; } };"
        "globalThis.ex = ex; ex;";
    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 20'000'000u;
    negu::Engine engine(cfg);
    negu::Context ctx(engine);
    auto bytes = engine.compile_nbc(source);
    negu::Module module = engine.load_nbc(bytes);
    negu::RootScope roots(ctx);
    negu::Object ex(ctx, roots.push(ctx.run_module(module)));

    negu::Object nested(ctx, ex.get("nested"));
    nested.set("value", negu::Value::int32(41));
    negu::Array list(ctx, ex.get("list"));
    assert(list.push(negu::Value::int32(3)) == 3);
    negu::ArrayBuffer buffer(ctx, ex.get("buffer"));
    const std::vector<uint8_t> written{1, 2, 3};
    buffer.write(6, written);
    assert(buffer.read(6, 3) == written);
    negu::TypedArray view(ctx, ex.get("view"));
    assert(view.kind() == NEGU_TYPED_ARRAY_UINT8 && view.byte_offset() == 4);
    negu::Function bump(ctx, ex.get("bump"));
    auto result = bump.call(ex.value(), {negu::Value::int32(1)});
    assert(result.as_number() == 42.0);

    auto host_fn = negu::HostFunction::create(
        ctx, "answer", 0, [](negu::Context &, negu::Value, const std::vector<negu::Value> &) {
            return negu::Value::int32(42);
        });
    assert(host_fn.call().as_number() == 42.0);

    int native_data = 21;
    negu::HostObject::Handlers handlers;
    handlers.get = [&](negu::Value key) -> std::optional<negu::Value> {
        return ctx.to_string(key) == "answer" ? std::optional<negu::Value>(negu::Value::int32(native_data))
                                              : std::nullopt;
    };
    auto host = negu::HostObject::create(ctx, 42, std::move(handlers), &native_data);
    roots.push(host.value());
    assert(host.data<int>(42) == &native_data);
    negu::Object host_view(ctx, host.value());
    assert(host_view.get("answer").as_number() == 21.0);

    std::cout << "interop cpp17: 42\n";
    return 0;
}
