// AN3. Misma secuencia de módulos y callbacks que persistent_bench.rs.
#include <hermes/hermes.h>
#include <jsi/instrumentation.h>
#include <algorithm>
#include <chrono>
#include <fstream>
#include <iostream>
#include <iterator>
#include <vector>

using namespace facebook;
using Clock = std::chrono::steady_clock;
static int64_t elapsed(Clock::time_point start) {
    return std::chrono::duration_cast<std::chrono::nanoseconds>(Clock::now() - start).count();
}

int main(int argc, char **argv) {
    if (argc < 7) return 2;
    int warm = std::stoi(argv[1]);
    double units = std::stod(argv[2]);
    std::vector<std::shared_ptr<jsi::StringBuffer>> images;
    for (int i = 3; i < argc; ++i) {
        std::ifstream input(argv[i], std::ios::binary);
        if (!input) return 3;
        std::string bytes(std::istreambuf_iterator<char>{input}, {});
        images.push_back(std::make_shared<jsi::StringBuffer>(std::move(bytes)));
    }
    auto runtime = facebook::hermes::makeHermesRuntime();
    auto &rt = *runtime;
    auto add = [&](const char *name, int n, jsi::HostFunctionType cb) {
        rt.global().setProperty(rt, name, jsi::Function::createFromHostFunction(
            rt, jsi::PropNameID::forAscii(rt, name), n, std::move(cb)));
    };
    add("hostChecksum", 2, [](auto &, auto &, const jsi::Value *v, size_t n) {
        if (n != 2) throw std::runtime_error("arity");
        uint32_t a = v[0].asNumber(), b = v[1].asNumber();
        return jsi::Value(static_cast<int32_t>(a*31 + b*17 + (a^b)));
    });
    add("hostTransform", 3, [](auto &, auto &, const jsi::Value *v, size_t n) {
        if (n != 3) throw std::runtime_error("arity");
        uint32_t tag = v[0].asNumber(), x = v[1].asNumber(), w = v[2].asNumber();
        return jsi::Value(static_cast<int32_t>((x*(w+1) + tag*13) & 0x7fffffff));
    });
    auto run = [&](size_t i) { return rt.evaluateJavaScript(images.at(i), "batch"); };
    auto start = Clock::now();
    run(0);
    run(1);
    rt.drainMicrotasks(65536);
    auto install = elapsed(start);
    int64_t first = 0;
    std::vector<int64_t> ns;
    for (size_t i = 4; i < images.size(); ++i) {
        start = Clock::now();
        run(i);
        rt.drainMicrotasks(65536);
        run(2);
        auto dt = elapsed(start);
        if (i == 4) first = dt + install;
        if (int(i - 4) >= warm) ns.push_back(dt);
    }
    auto oracle = run(3).asString(rt).utf8(rt);
    auto gc = rt.instrumentation().getHeapInfo(false).at("hermes_numCollections");
    rt.instrumentation().collectGarbage("AN3");
    auto live = rt.instrumentation().getHeapInfo(false).at("hermes_allocatedBytes");
    std::sort(ns.begin(), ns.end());
    auto med = ns.at(ns.size()/2);
    std::cout << R"({"engine":"hermes","oracle":")" << oracle
              << R"(","first_response_ns":)" << first
              << R"(,"batch_median_ns":)" << med
              << R"(,"batch_p95_ns":)" << ns.at(((ns.size()-1)*95+50)/100)
              << R"(,"throughput_ops_s":)" << units * 1e9 / med
              << R"(,"collections":)" << gc
              << R"(,"live_after_gc_bytes":)" << live << "}\n";
}
