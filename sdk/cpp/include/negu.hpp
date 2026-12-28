// negu.hpp — SDK oficial C++17 header-only sobre la ABI C estable `negu.h` (v1.2.0).
// Sin dependencias externas más allá de la biblioteca estándar de C++17.

#ifndef NEGU_HPP
#define NEGU_HPP

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "negu.h"

namespace negu {

class Error : public std::runtime_error {
public:
    Error(NeguStatus status, std::string message)
        : std::runtime_error(std::move(message)), status_(status) {}

    NeguStatus status() const noexcept { return status_; }

private:
    NeguStatus status_;
};

namespace detail {

inline std::string take_buffer_string(NeguBuffer buf) {
    if (!buf.data) {
        return {};
    }
    std::string out(reinterpret_cast<const char *>(buf.data), buf.len);
    negu_free_buffer(buf);
    return out;
}

inline std::vector<uint8_t> take_buffer_bytes(NeguBuffer buf) {
    if (!buf.data) {
        return {};
    }
    std::vector<uint8_t> out(buf.data, buf.data + buf.len);
    negu_free_buffer(buf);
    return out;
}

inline void throw_status(NeguStatus st, const NeguContext *ctx = nullptr,
                         const char *fallback = "error de Negu Engine") {
    if (st == NEGU_OK) {
        return;
    }
    if (ctx != nullptr) {
        NeguBuffer buf{nullptr, 0, 0};
        if (negu_context_last_error(ctx, &buf) == NEGU_OK && buf.data != nullptr) {
            std::string msg = take_buffer_string(buf);
            if (!msg.empty()) {
                throw Error(st, std::move(msg));
            }
        }
    }
    throw Error(st, fallback);
}

}  // namespace detail

class Value {
public:
    Value() noexcept : raw_(negu_value_undefined()) {}
    explicit Value(NeguValue raw) noexcept : raw_(raw) {}

    static Value undefined() noexcept { return Value(negu_value_undefined()); }
    static Value null() noexcept { return Value(negu_value_null()); }
    static Value boolean(bool v) noexcept { return Value(negu_value_bool(v)); }
    static Value int32(int32_t v) noexcept { return Value(negu_value_int32(v)); }
    static Value number(double v) noexcept { return Value(negu_value_number(v)); }

    NeguValue raw() const noexcept { return raw_; }
    NeguValueKind kind() const noexcept { return negu_value_kind(raw_); }

    bool is_undefined() const noexcept { return kind() == NEGU_VAL_UNDEFINED; }
    bool is_null() const noexcept { return kind() == NEGU_VAL_NULL; }
    bool is_bool() const noexcept { return kind() == NEGU_VAL_BOOL; }
    bool is_number() const noexcept { return kind() == NEGU_VAL_NUMBER; }
    bool is_string() const noexcept { return kind() == NEGU_VAL_STRING; }
    bool is_object() const noexcept { return kind() == NEGU_VAL_OBJECT; }
    bool is_symbol() const noexcept { return kind() == NEGU_VAL_SYMBOL; }
    bool is_bigint() const noexcept { return kind() == NEGU_VAL_BIGINT; }

    bool as_bool() const {
        bool out = false;
        detail::throw_status(negu_value_as_bool(raw_, &out), nullptr, "el valor no es booleano");
        return out;
    }

    double as_number() const {
        double out = 0.0;
        detail::throw_status(negu_value_as_number(raw_, &out), nullptr, "el valor no es numérico");
        return out;
    }

private:
    NeguValue raw_;
};

class Module {
public:
    Module() noexcept = default;
    explicit Module(NeguModule *ptr) noexcept : ptr_(ptr) {}
    ~Module() noexcept { reset(); }

    Module(const Module &) = delete;
    Module &operator=(const Module &) = delete;

    Module(Module &&other) noexcept : ptr_(std::exchange(other.ptr_, nullptr)) {}
    Module &operator=(Module &&other) noexcept {
        if (this != &other) {
            reset();
            ptr_ = std::exchange(other.ptr_, nullptr);
        }
        return *this;
    }

    void reset() noexcept {
        if (ptr_) {
            negu_module_free(ptr_);
            ptr_ = nullptr;
        }
    }

    NeguModule *raw() const noexcept { return ptr_; }

    Module clone() const {
        if (!ptr_) {
            throw Error(NEGU_ERR_INVALID_ARG, "módulo nulo");
        }
        NeguModule *copy = negu_module_clone(ptr_);
        if (!copy) {
            throw Error(NEGU_ERR_INVALID_ARG, "no se pudo clonar el módulo");
        }
        return Module(copy);
    }

    std::string disassemble() const {
        NeguBuffer buf{nullptr, 0, 0};
        detail::throw_status(negu_module_disassemble(ptr_, &buf), nullptr, "falló desensamblado");
        return detail::take_buffer_string(buf);
    }

private:
    NeguModule *ptr_ = nullptr;
};

class InterruptHandle {
public:
    InterruptHandle() noexcept = default;
    explicit InterruptHandle(NeguInterruptHandle *ptr) noexcept : ptr_(ptr) {}
    ~InterruptHandle() noexcept { reset(); }

    InterruptHandle(const InterruptHandle &) = delete;
    InterruptHandle &operator=(const InterruptHandle &) = delete;

    InterruptHandle(InterruptHandle &&other) noexcept
        : ptr_(std::exchange(other.ptr_, nullptr)) {}
    InterruptHandle &operator=(InterruptHandle &&other) noexcept {
        if (this != &other) {
            reset();
            ptr_ = std::exchange(other.ptr_, nullptr);
        }
        return *this;
    }

    void reset() noexcept {
        if (ptr_) {
            negu_interrupt_handle_free(ptr_);
            ptr_ = nullptr;
        }
    }

    void interrupt() const noexcept {
        if (ptr_) {
            negu_interrupt(ptr_);
        }
    }

    void clear() const noexcept {
        if (ptr_) {
            negu_interrupt_clear(ptr_);
        }
    }

    bool is_interrupted() const noexcept {
        return ptr_ != nullptr && negu_is_interrupted(ptr_);
    }

private:
    NeguInterruptHandle *ptr_ = nullptr;
};

class Context;

class Engine {
public:
    explicit Engine(const NeguEngineConfig &cfg = negu_config_default()) {
        detail::throw_status(negu_engine_new(&cfg, &ptr_), nullptr, "no se pudo crear el motor");
    }

    ~Engine() noexcept { reset(); }

    Engine(const Engine &) = delete;
    Engine &operator=(const Engine &) = delete;

    Engine(Engine &&other) noexcept : ptr_(std::exchange(other.ptr_, nullptr)) {}
    Engine &operator=(Engine &&other) noexcept {
        if (this != &other) {
            reset();
            ptr_ = std::exchange(other.ptr_, nullptr);
        }
        return *this;
    }

    void reset() noexcept {
        if (ptr_) {
            negu_engine_free(ptr_);
            ptr_ = nullptr;
        }
    }

    NeguEngine *raw() const noexcept { return ptr_; }

    static uint32_t abi_version() noexcept { return negu_abi_version(); }
    static bool supports_abi_1_2() noexcept {
        uint32_t v = negu_abi_version();
        return (v >> 24) > 1u || ((v >> 24) == 1u && ((v >> 16) & 0xffu) >= 2u);
    }
    static std::string_view version_string() noexcept { return negu_version_string(); }
    static bool has_compiler() noexcept { return negu_has_compiler(); }
    static bool has_intl() noexcept { return negu_has_intl(); }

#if NEGU_ABI_VERSION >= ((1u << 24) | (2u << 16))
    static NeguCompiledCapabilities compiled_capabilities() {
        if (!supports_abi_1_2()) {
            throw Error(NEGU_ERR_INVALID_ARG, "libnegu no expone ABI 1.2.0");
        }
        NeguCompiledCapabilities caps{};
        caps.struct_size = static_cast<uint32_t>(sizeof(caps));
        detail::throw_status(negu_compiled_capabilities(&caps), nullptr,
                             "no se pudieron consultar capacidades compiladas");
        return caps;
    }
#endif

    std::vector<uint8_t> compile_nbc(std::string_view source, bool strip_debug = false) const {
        NeguBuffer buf{nullptr, 0, 0};
        detail::throw_status(
            negu_compile_nbc(ptr_, source.data(), source.size(), strip_debug, &buf),
            nullptr,
            "error compilando bytecode .nbc");
        return detail::take_buffer_bytes(buf);
    }

    Module load_nbc(const std::vector<uint8_t> &bytes) const {
        NeguModule *mod = nullptr;
        detail::throw_status(
            negu_module_load_nbc(ptr_, bytes.data(), bytes.size(), &mod),
            nullptr,
            "bytecode .nbc inválido");
        return Module(mod);
    }

private:
    NeguEngine *ptr_ = nullptr;
};

class Context {
public:
    using NativeCallback = std::function<Value(Context &, Value, const std::vector<Value> &)>;

    explicit Context(const Engine &engine) {
        detail::throw_status(negu_context_new(engine.raw(), &ptr_), nullptr,
                             "no se pudo crear el contexto");
    }

    ~Context() noexcept { reset(); }

    Context(const Context &) = delete;
    Context &operator=(const Context &) = delete;

    Context(Context &&other) noexcept : ptr_(std::exchange(other.ptr_, nullptr)) {}
    Context &operator=(Context &&other) noexcept {
        if (this != &other) {
            reset();
            ptr_ = std::exchange(other.ptr_, nullptr);
        }
        return *this;
    }

    void reset() noexcept {
        if (ptr_) {
            (void)negu_context_free(ptr_);
            ptr_ = nullptr;
        }
    }

    NeguContext *raw() const noexcept { return ptr_; }

    Value eval(std::string_view source) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_eval(ptr_, source.data(), source.size(), &out), ptr_);
        return Value(out);
    }

    Value run_module(const Module &mod) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_run_module(ptr_, mod.raw(), &out), ptr_);
        return Value(out);
    }

    Value call(Value callee, Value this_val, const std::vector<Value> &args = {}) {
        std::vector<NeguValue> raw_args;
        raw_args.reserve(args.size());
        for (const auto &a : args) {
            raw_args.push_back(a.raw());
        }
        NeguValue out = negu_value_undefined();
        detail::throw_status(
            negu_call(ptr_, callee.raw(), this_val.raw(), raw_args.data(), raw_args.size(), &out),
            ptr_);
        return Value(out);
    }

    void register_native(const std::string &name, uint8_t arity, NativeCallback fn) {
        auto holder = std::make_unique<NativeHolder>(NativeHolder{std::move(fn)});
        NeguStatus st = negu_register_native(
            ptr_, name.c_str(), arity, &Context::native_trampoline, holder.get(),
            &Context::native_finalizer);
        if (st != NEGU_OK) {
            detail::throw_status(st, ptr_);
        }
        (void)holder.release();
    }

    void enqueue_job(Value callee, Value this_val = Value::undefined(),
                     const std::vector<Value> &args = {}) {
        std::vector<NeguValue> raw_args;
        raw_args.reserve(args.size());
        for (const auto &a : args) {
            raw_args.push_back(a.raw());
        }
        detail::throw_status(
            negu_enqueue_job(ptr_, callee.raw(), this_val.raw(), raw_args.data(), raw_args.size()),
            ptr_);
    }

    size_t poll_jobs(size_t max_jobs = 1000) {
        size_t executed = 0;
        detail::throw_status(negu_poll_jobs(ptr_, max_jobs, &executed), ptr_);
        return executed;
    }

    size_t pending_jobs() const {
        size_t pending = 0;
        detail::throw_status(negu_pending_jobs(ptr_, &pending), ptr_);
        return pending;
    }

    InterruptHandle create_interrupt_handle() const {
        NeguInterruptHandle *ih = nullptr;
        detail::throw_status(negu_interrupt_handle_new(ptr_, &ih), ptr_);
        return InterruptHandle(ih);
    }

    Value global_get(const std::string &name) const {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_global_get(ptr_, name.c_str(), &out), ptr_);
        return Value(out);
    }

    void global_set(const std::string &name, Value val) {
        detail::throw_status(negu_global_set(ptr_, name.c_str(), val.raw()), ptr_);
    }

    Value make_string(std::string_view utf8) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_value_string(ptr_, utf8.data(), utf8.size(), &out), ptr_);
        return Value(out);
    }

    std::string to_string(Value val) const {
        NeguBuffer buf{nullptr, 0, 0};
        detail::throw_status(negu_value_to_string(ptr_, val.raw(), &buf), ptr_);
        return detail::take_buffer_string(buf);
    }

    size_t gc_collect() {
        size_t reclaimed = 0;
        detail::throw_status(negu_gc_collect(ptr_, &reclaimed), ptr_);
        return reclaimed;
    }

    NeguHeapStats heap_stats() const {
        NeguHeapStats stats{};
        stats.struct_size = static_cast<uint32_t>(sizeof(stats));
        detail::throw_status(negu_context_heap_stats(ptr_, &stats), ptr_);
        return stats;
    }

#if NEGU_ABI_VERSION >= ((1u << 24) | (2u << 16))
    struct ErrorInfo {
        NeguStatus status;
        uint32_t kind;
        bool resumable;
        std::string message;
    };

    NeguContextCapabilities capabilities() const {
        if (!Engine::supports_abi_1_2()) {
            throw Error(NEGU_ERR_INVALID_ARG, "libnegu no expone ABI 1.2.0");
        }
        NeguContextCapabilities caps{};
        caps.struct_size = static_cast<uint32_t>(sizeof(caps));
        detail::throw_status(negu_context_capabilities(ptr_, &caps), ptr_,
                             "no se pudieron consultar capacidades del contexto");
        return caps;
    }

    NeguInstalledProgram install_module(const Module &mod) {
        if (!Engine::supports_abi_1_2()) {
            throw Error(NEGU_ERR_INVALID_ARG, "libnegu no expone ABI 1.2.0");
        }
        NeguInstalledProgram prog{};
        detail::throw_status(negu_module_install(ptr_, mod.raw(), &prog), ptr_);
        return prog;
    }

    Value invoke(NeguInstalledProgram prog) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_program_invoke(ptr_, prog, &out), ptr_);
        return Value(out);
    }

    void uninstall(NeguInstalledProgram prog) {
        detail::throw_status(negu_program_uninstall(ptr_, prog), ptr_);
    }

    ErrorInfo last_error_info() const {
        NeguErrorInfo raw{};
        raw.struct_size = static_cast<uint32_t>(sizeof(raw));
        detail::throw_status(negu_context_last_error_info(ptr_, &raw), ptr_);
        return ErrorInfo{
            static_cast<NeguStatus>(raw.status),
            raw.kind,
            raw.resumable != 0,
            detail::take_buffer_string(raw.message),
        };
    }

    void clear_error() {
        detail::throw_status(negu_context_clear_error(ptr_), ptr_);
    }
#endif

private:
    struct NativeHolder {
        NativeCallback fn;
    };

    explicit Context(NeguContext *borrowed, bool /*tag*/) noexcept : ptr_(borrowed) {}

    static NeguStatus native_trampoline(NeguContext *ctx, NeguValue this_val,
                                        const NeguValue *args, size_t argc, void *user_data,
                                        NeguValue *out_result) {
        try {
            auto *holder = static_cast<NativeHolder *>(user_data);
            std::vector<Value> cpp_args;
            cpp_args.reserve(argc);
            for (size_t i = 0; i < argc; ++i) {
                cpp_args.emplace_back(args[i]);
            }
            Context borrowed(ctx, true);
            Value res = holder->fn(borrowed, Value(this_val), cpp_args);
            borrowed.ptr_ = nullptr;
            if (out_result) {
                *out_result = res.raw();
            }
            return NEGU_OK;
        } catch (const Error &err) {
            return err.status();
        } catch (...) {
            return NEGU_ERR_PANIC;
        }
    }

    static void native_finalizer(void *user_data) {
        delete static_cast<NativeHolder *>(user_data);
    }

    NeguContext *ptr_ = nullptr;
};

}  // namespace negu

#endif  // NEGU_HPP
