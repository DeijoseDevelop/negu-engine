// negu.hpp — SDK oficial C++17 header-only sobre la ABI C estable `negu.h` (v1.3.0).
// Sin dependencias externas más allá de la biblioteca estándar de C++17.

#ifndef NEGU_HPP
#define NEGU_HPP

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <stdexcept>
#include <unordered_set>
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
struct HostState;
}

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
    static bool supports_abi_1_3() noexcept {
        uint32_t v = negu_abi_version();
        return (v >> 24) > 1u || ((v >> 24) == 1u && ((v >> 16) & 0xffu) >= 3u);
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
    friend class HostFunction;
    friend struct detail::HostState;

public:
    using NativeCallback = std::function<Value(Context &, Value, const std::vector<Value> &)>;

    explicit Context(const Engine &engine) {
        detail::throw_status(negu_context_new(engine.raw(), &ptr_), nullptr,
                             "no se pudo crear el contexto");
    }

    ~Context() noexcept { reset(); }

    Context(const Context &) = delete;
    Context &operator=(const Context &) = delete;

    Context(Context &&other) noexcept : ptr_(std::exchange(other.ptr_, nullptr)), owned_(other.owned_) {}
    Context &operator=(Context &&other) noexcept {
        if (this != &other) {
            reset();
            ptr_ = std::exchange(other.ptr_, nullptr);
            owned_ = other.owned_;
        }
        return *this;
    }

    void reset() noexcept {
        if (ptr_) {
            if (owned_) (void)negu_context_free(ptr_);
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

    explicit Context(NeguContext *borrowed, bool /*tag*/) noexcept : ptr_(borrowed), owned_(false) {}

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
    bool owned_ = true;
};


namespace detail {

inline NeguValue key_from_string(NeguContext *ctx, std::string_view key) {
    NeguValue out = negu_value_undefined();
    throw_status(negu_value_string(ctx, key.data(), key.size(), &out), ctx,
                 "no se pudo crear la clave");
    return out;
}

inline std::mutex &host_state_mutex() {
    static std::mutex mutex;
    return mutex;
}

inline std::unordered_set<const void *> &host_states() {
    static std::unordered_set<const void *> states;
    return states;
}

struct HostState {
    void *user_data = nullptr;
    std::function<std::optional<Value>(Value)> get;
    std::function<std::optional<bool>(Value, Value)> set;
    std::function<std::optional<bool>(Value)> has;
    std::function<std::optional<bool>(Value)> erase;
    std::function<std::vector<Value>(uint32_t)> keys;
    std::function<void()> finalize;
};

inline NeguStatus host_get_trampoline(NeguContext *ctx, void *data, NeguValue key,
                                      NeguValue *out) {
    (void)ctx;
    auto *st = static_cast<HostState *>(data);
    if (!st || !st->get) {
        return NEGU_ERR_NOT_FOUND;
    }
    try {
        auto result = st->get(Value(key));
        if (!result) {
            return NEGU_ERR_NOT_FOUND;
        }
        if (out) {
            *out = result->raw();
        }
        return NEGU_OK;
    } catch (const Error &e) {
        return e.status();
    } catch (...) {
        return NEGU_ERR_PANIC;
    }
}

inline NeguStatus host_set_trampoline(NeguContext *ctx, void *data, NeguValue key,
                                      NeguValue value) {
    (void)ctx;
    auto *st = static_cast<HostState *>(data);
    if (!st || !st->set) {
        return NEGU_ERR_NOT_FOUND;
    }
    try {
        auto result = st->set(Value(key), Value(value));
        if (!result) {
            return NEGU_ERR_NOT_FOUND;
        }
        return *result ? NEGU_OK : NEGU_ERR_WRITE_REJECTED;
    } catch (const Error &e) {
        return e.status();
    } catch (...) {
        return NEGU_ERR_PANIC;
    }
}

inline NeguStatus host_has_trampoline(NeguContext *ctx, void *data, NeguValue key) {
    (void)ctx;
    auto *st = static_cast<HostState *>(data);
    if (!st || !st->has) {
        return NEGU_ERR_NOT_FOUND;
    }
    try {
        auto result = st->has(Value(key));
        if (!result) {
            return NEGU_ERR_NOT_FOUND;
        }
        return *result ? NEGU_OK : NEGU_ERR_NOT_FOUND;
    } catch (const Error &e) {
        return e.status();
    } catch (...) {
        return NEGU_ERR_PANIC;
    }
}

inline NeguStatus host_delete_trampoline(NeguContext *ctx, void *data, NeguValue key) {
    (void)ctx;
    auto *st = static_cast<HostState *>(data);
    if (!st || !st->erase) {
        return NEGU_ERR_NOT_FOUND;
    }
    try {
        auto result = st->erase(Value(key));
        if (!result) {
            return NEGU_ERR_NOT_FOUND;
        }
        return *result ? NEGU_OK : NEGU_ERR_WRITE_REJECTED;
    } catch (const Error &e) {
        return e.status();
    } catch (...) {
        return NEGU_ERR_PANIC;
    }
}

inline NeguStatus host_keys_trampoline(NeguContext *ctx, void *data, uint32_t flags,
                                       NeguValue *out_keys) {
    auto *st = static_cast<HostState *>(data);
    if (!st || !st->keys) {
        return NEGU_ERR_NOT_FOUND;
    }
    try {
        auto keys = st->keys(flags);
        NeguValue arr = negu_value_undefined();
        throw_status(negu_array_new(ctx, 0, &arr), ctx, "no se pudo crear el array de claves");
        for (const auto &key : keys) {
            size_t len = 0;
            throw_status(negu_array_push(ctx, arr, key.raw(), &len), ctx,
                         "no se pudo añadir la clave del host");
        }
        if (out_keys) {
            *out_keys = arr;
        }
        return NEGU_OK;
    } catch (const Error &e) {
        return e.status();
    } catch (...) {
        return NEGU_ERR_PANIC;
    }
}

inline void host_finalizer_trampoline(void *data) {
    auto *st = static_cast<HostState *>(data);
    if (!st) {
        return;
    }
    {
        std::lock_guard<std::mutex> lock(host_state_mutex());
        host_states().erase(st);
    }
    try {
        if (st->finalize) {
            st->finalize();
        }
    } catch (...) {
    }
    delete st;
}

inline void *resolve_host_data(void *raw) {
    std::lock_guard<std::mutex> lock(host_state_mutex());
    if (host_states().count(raw) != 0) {
        return static_cast<HostState *>(raw)->user_data;
    }
    return raw;
}

}  // namespace detail

// Los wrappers conservan el token opaco, independiente de la dirección del
// Context movible. Solo Persistent mantiene vivo un valor fuera de su ámbito.
class String {
public:
    String(Context &ctx, Value value) : ctx_(ctx.raw()), value_(value) {
        if (value.kind() != NEGU_VAL_STRING) {
            throw Error(NEGU_ERR_TYPE, "el valor no es una cadena");
        }
    }
    static String create(Context &ctx, std::string_view utf8) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_value_string(ctx.raw(), utf8.data(), utf8.size(), &out),
                             ctx.raw(), "no se pudo crear la cadena");
        return String(ctx, Value(out));
    }
    Value value() const noexcept { return value_; }
    std::string str() const {
        NeguBuffer buf{nullptr, 0, 0};
        detail::throw_status(negu_value_to_string(ctx_, value_.raw(), &buf), ctx_,
                             "no se pudo convertir la cadena");
        return detail::take_buffer_string(buf);
    }
    size_t size() const { return str().size(); }
private:
    NeguContext *ctx_;
    Value value_;
};

class Array {
public:
    Array(Context &ctx, Value value) : Array(ctx.raw(), value) {}
    Array(NeguContext *ctx, Value value) : ctx_(ctx), value_(value) {
        size_t length = 0;
        detail::throw_status(negu_array_length(ctx, value.raw(), &length), ctx,
                             "el valor no es un Array");
    }
    static Array create(Context &ctx, size_t length = 0) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_array_new(ctx.raw(), length, &out), ctx.raw(),
                             "no se pudo crear el array");
        return Array(ctx, Value(out));
    }
    Value value() const noexcept { return value_; }
    NeguValue raw() const noexcept { return value_.raw(); }
    size_t length() const {
        size_t out = 0;
        detail::throw_status(negu_array_length(ctx_, value_.raw(), &out), ctx_);
        return out;
    }
    Value get(size_t index, bool *present = nullptr) const {
        NeguValue out = negu_value_undefined();
        bool found = false;
        detail::throw_status(
            negu_array_get(ctx_, value_.raw(), index, &out, &found), ctx_);
        if (present) {
            *present = found;
        }
        return Value(out);
    }
    void set(size_t index, Value value) const {
        detail::throw_status(
            negu_array_set(ctx_, value_.raw(), index, value.raw()), ctx_);
    }
    size_t push(Value value) const {
        size_t out = 0;
        detail::throw_status(
            negu_array_push(ctx_, value_.raw(), value.raw(), &out), ctx_);
        return out;
    }
private:
    NeguContext *ctx_;
    Value value_;
};

class Object {
public:
    Object(Context &ctx, Value value) : ctx_(ctx.raw()), value_(value) {
        if (value.kind() != NEGU_VAL_OBJECT) {
            throw Error(NEGU_ERR_TYPE, "el valor no es un objeto");
        }
    }
    static Object create(Context &ctx) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_object_new(ctx.raw(), &out), ctx.raw(),
                             "no se pudo crear el objeto");
        return Object(ctx, Value(out));
    }
    Value value() const noexcept { return value_; }
    NeguValue raw() const noexcept { return value_.raw(); }
    NeguContext *context() const noexcept { return ctx_; }
    Value get(Value key) const {
        NeguValue out = negu_value_undefined();
        detail::throw_status(
            negu_object_get(ctx_, value_.raw(), key.raw(), &out), ctx_);
        return Value(out);
    }
    Value get(std::string_view key) const {
        return get(Value(detail::key_from_string(ctx_, key)));
    }
    void set(Value key, Value value) const {
        detail::throw_status(
            negu_object_set(ctx_, value_.raw(), key.raw(), value.raw()), ctx_);
    }
    void set(std::string_view key, Value value) const {
        set(Value(detail::key_from_string(ctx_, key)), value);
    }
    bool has(Value key, bool own_only = false) const {
        bool out = false;
        NeguStatus st = own_only
            ? negu_object_has_own(ctx_, value_.raw(), key.raw(), &out)
            : negu_object_has(ctx_, value_.raw(), key.raw(), &out);
        detail::throw_status(st, ctx_);
        return out;
    }
    bool has(std::string_view key, bool own_only = false) const {
        return has(Value(detail::key_from_string(ctx_, key)), own_only);
    }
    bool erase(Value key) const {
        bool out = false;
        detail::throw_status(
            negu_object_delete(ctx_, value_.raw(), key.raw(), &out), ctx_);
        return out;
    }
    bool erase(std::string_view key) const {
        return erase(Value(detail::key_from_string(ctx_, key)));
    }
    Array keys(uint32_t flags = 0) const {
        NeguValue out = negu_value_undefined();
        detail::throw_status(
            negu_object_keys(ctx_, value_.raw(), flags, &out), ctx_);
        return Array(ctx_, Value(out));
    }
    Value prototype() const {
        NeguValue out = negu_value_undefined();
        detail::throw_status(
            negu_object_get_prototype(ctx_, value_.raw(), &out), ctx_);
        return Value(out);
    }
    Value call_method(Value key, const std::vector<Value> &args = {}) const {
        std::vector<NeguValue> raw_args;
        raw_args.reserve(args.size());
        for (const auto &a : args) {
            raw_args.push_back(a.raw());
        }
        NeguValue out = negu_value_undefined();
        detail::throw_status(
            negu_call_method(ctx_, value_.raw(), key.raw(), raw_args.data(),
                             raw_args.size(), &out),
            ctx_);
        return Value(out);
    }
    Value call_method(std::string_view key, const std::vector<Value> &args = {}) const {
        return call_method(Value(detail::key_from_string(ctx_, key)), args);
    }
    void set_prototype(Value proto) const {
        detail::throw_status(
            negu_object_set_prototype(ctx_, value_.raw(), proto.raw()), ctx_);
    }
private:
    NeguContext *ctx_;
    Value value_;
};

class PropertyId {
public:
    PropertyId() noexcept = default;
    static PropertyId create(Context &ctx, Value key) {
        PropertyId id;
        id.ctx_ = ctx.raw();
        detail::throw_status(negu_property_id_new(ctx.raw(), key.raw(), &id.raw_), ctx.raw(),
                             "no se pudo crear PropertyId");
        return id;
    }
    static PropertyId create(Context &ctx, std::string_view key) {
        return create(ctx, Value(detail::key_from_string(ctx.raw(), key)));
    }
    Value get(const Object &obj) const {
        ensure_context(obj);
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_object_get_id(ctx_, obj.raw(), raw_, &out), ctx_);
        return Value(out);
    }
    void set(const Object &obj, Value value) const {
        ensure_context(obj);
        detail::throw_status(
            negu_object_set_id(ctx_, obj.raw(), raw_, value.raw()), ctx_);
    }
    bool has(const Object &obj) const {
        ensure_context(obj);
        bool out = false;
        detail::throw_status(negu_object_has_id(ctx_, obj.raw(), raw_, &out), ctx_);
        return out;
    }
    bool erase(const Object &obj) const {
        ensure_context(obj);
        bool out = false;
        detail::throw_status(
            negu_object_delete_id(ctx_, obj.raw(), raw_, &out), ctx_);
        return out;
    }
    const NeguContext *context() const noexcept { return ctx_; }
private:
    void ensure_context(const Object &obj) const {
        if (!ctx_ || obj.context() != ctx_) {
            throw Error(NEGU_ERR_CONTEXT_MISMATCH, "PropertyId de otro contexto");
        }
    }
    NeguContext *ctx_ = nullptr;
    NeguPropertyId raw_{};
};

class Function {
public:
    Function(Context &ctx, Value value) : ctx_(ctx.raw()), value_(value) {
        bool callable = false;
        detail::throw_status(negu_value_is_callable(ctx.raw(), value.raw(), &callable),
                             ctx.raw(), "el valor no es invocable");
        if (!callable) {
            throw Error(NEGU_ERR_NOT_CALLABLE, "el valor no es invocable");
        }
    }
    Value value() const noexcept { return value_; }
    NeguValue raw() const noexcept { return value_.raw(); }
    Value call(Value this_val = Value::undefined(),
               const std::vector<Value> &args = {}) const {
        std::vector<NeguValue> raw_args;
        raw_args.reserve(args.size());
        for (const auto &a : args) {
            raw_args.push_back(a.raw());
        }
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_call(ctx_, value_.raw(), this_val.raw(),
                                       raw_args.data(), raw_args.size(), &out),
                             ctx_);
        return Value(out);
    }
    Value construct(const std::vector<Value> &args = {}) const {
        std::vector<NeguValue> raw_args;
        raw_args.reserve(args.size());
        for (const auto &a : args) {
            raw_args.push_back(a.raw());
        }
        NeguValue out = negu_value_undefined();
        detail::throw_status(
            negu_construct(ctx_, value_.raw(), raw_args.data(), raw_args.size(), &out),
            ctx_);
        return Value(out);
    }
private:
    NeguContext *ctx_;
    Value value_;
};

class HostFunction {
public:
    using Callback = std::function<Value(Context &, Value, const std::vector<Value> &)>;

    static Function create(Context &ctx, std::string_view name, uint8_t arity, Callback fn) {
        auto *holder = new Holder{std::move(fn)};
        NeguValue out = negu_value_undefined();
        NeguStatus status = negu_function_new(
            ctx.raw(), name.data(), name.size(), arity, &HostFunction::trampoline, holder,
            &HostFunction::finalizer, &out);
        if (status != NEGU_OK) {
            detail::throw_status(status, ctx.raw(),
                                 "no se pudo crear la función del host");
        }
        return Function(ctx, Value(out));
    }

private:
    struct Holder {
        Callback fn;
    };

    static NeguStatus trampoline(NeguContext *ctx, NeguValue this_val, const NeguValue *args,
                                 size_t argc, void *user_data, NeguValue *out_result) {
        try {
            auto *holder = static_cast<Holder *>(user_data);
            std::vector<Value> cpp_args;
            cpp_args.reserve(argc);
            for (size_t i = 0; i < argc; ++i) {
                cpp_args.emplace_back(args[i]);
            }
            Context borrowed(ctx, true);
            Value result = holder->fn(borrowed, Value(this_val), cpp_args);
            borrowed.ptr_ = nullptr;
            if (out_result) {
                *out_result = result.raw();
            }
            return NEGU_OK;
        } catch (const Error &e) {
            return e.status();
        } catch (...) {
            return NEGU_ERR_PANIC;
        }
    }

    static void finalizer(void *user_data) {
        delete static_cast<Holder *>(user_data);
    }
};

class ArrayBuffer {
public:
    ArrayBuffer(Context &ctx, Value value) : ArrayBuffer(ctx.raw(), value) {}
    ArrayBuffer(NeguContext *ctx, Value value) : ctx_(ctx), value_(value) {
        size_t size = 0;
        detail::throw_status(negu_arraybuffer_size(ctx, value.raw(), &size), ctx,
                             "el valor no es un ArrayBuffer");
    }
    static ArrayBuffer create(Context &ctx, size_t byte_length) {
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_arraybuffer_new(ctx.raw(), byte_length, &out), ctx.raw(),
                             "no se pudo crear el ArrayBuffer");
        return ArrayBuffer(ctx, Value(out));
    }
    Value value() const noexcept { return value_; }
    NeguValue raw() const noexcept { return value_.raw(); }
    size_t size() const {
        size_t out = 0;
        detail::throw_status(negu_arraybuffer_size(ctx_, value_.raw(), &out),
                             ctx_);
        return out;
    }
    void write(size_t offset, const void *data, size_t len) const {
        detail::throw_status(negu_arraybuffer_write(ctx_, value_.raw(), offset,
                                                    static_cast<const uint8_t *>(data), len),
                             ctx_);
    }
    void write(size_t offset, const std::vector<uint8_t> &data) const {
        write(offset, data.data(), data.size());
    }
    std::vector<uint8_t> read(size_t offset, size_t len) const {
        std::vector<uint8_t> out(len);
        detail::throw_status(negu_arraybuffer_read(ctx_, value_.raw(), offset,
                                                   out.data(), len),
                             ctx_);
        return out;
    }
private:
    NeguContext *ctx_;
    Value value_;
};

class TypedArray {
public:
    TypedArray(Context &ctx, Value value) : ctx_(ctx.raw()), value_(value) {
        info_ = query();
    }
    static TypedArray from(Context &ctx, Value value) { return TypedArray(ctx, value); }
    Value value() const noexcept { return value_; }
    NeguValue raw() const noexcept { return value_.raw(); }
    const NeguTypedArrayInfo &info() const noexcept { return info_; }
    NeguTypedArrayKind kind() const noexcept {
        return static_cast<NeguTypedArrayKind>(info_.kind);
    }
    size_t byte_offset() const noexcept { return info_.byte_offset; }
    size_t byte_length() const noexcept { return info_.byte_length; }
    size_t length() const noexcept { return info_.length; }
    size_t element_size() const noexcept { return info_.element_size; }
    bool detached() const noexcept { return info_.detached; }
    ArrayBuffer buffer() const { return ArrayBuffer(ctx_, Value(info_.buffer)); }
    std::vector<uint8_t> read_bytes(size_t relative, size_t len) const {
        check_range(relative, len);
        return buffer().read(byte_offset() + relative, len);
    }
    void write_bytes(size_t relative, const void *data, size_t len) const {
        check_range(relative, len);
        buffer().write(byte_offset() + relative, data, len);
    }
    void write_bytes(size_t relative, const std::vector<uint8_t> &data) const {
        write_bytes(relative, data.data(), data.size());
    }
private:
    NeguTypedArrayInfo query() const {
        NeguTypedArrayInfo info{};
        info.struct_size = static_cast<uint32_t>(sizeof(info));
        detail::throw_status(negu_typedarray_info(ctx_, value_.raw(), &info),
                             ctx_, "el valor no es un TypedArray");
        return info;
    }
    void check_range(size_t relative, size_t len) const {
        if (relative > byte_length() || len > byte_length() - relative) {
            throw Error(NEGU_ERR_OUT_OF_BOUNDS, "rango fuera de la vista TypedArray");
        }
    }
    NeguContext *ctx_;
    Value value_;
    NeguTypedArrayInfo info_{};
};

class HostObject {
public:
    struct Handlers {
        std::function<std::optional<Value>(Value)> get;
        std::function<std::optional<bool>(Value, Value)> set;
        std::function<std::optional<bool>(Value)> has;
        std::function<std::optional<bool>(Value)> erase;
        std::function<std::vector<Value>(uint32_t)> keys;
        std::function<void()> finalize;
    };

    HostObject() noexcept = default;
    HostObject(Context &ctx, Value value) : ctx_(ctx.raw()), value_(value) {
        if (value.kind() != NEGU_VAL_OBJECT) {
            throw Error(NEGU_ERR_TYPE, "el valor no es un objeto del host");
        }
    }
    static HostObject create(Context &ctx, uint64_t type_id, Handlers handlers,
                            void *user_data = nullptr);
    Value value() const noexcept { return value_; }
    NeguValue raw() const noexcept { return value_.raw(); }
    void *data_ptr(uint64_t expected_type_id) const {
        void *out = nullptr;
        detail::throw_status(
            negu_host_object_get_data(ctx_, value_.raw(), expected_type_id, &out),
            ctx_, "no es un objeto del host del tipo esperado");
        return out;
    }
    template <typename T>
    T *data(uint64_t expected_type_id) const {
        return static_cast<T *>(detail::resolve_host_data(data_ptr(expected_type_id)));
    }
private:
    NeguContext *ctx_ = nullptr;
    Value value_;
};

inline HostObject HostObject::create(Context &ctx, uint64_t type_id, Handlers handlers,
                                     void *user_data) {
    auto *state = new detail::HostState{user_data, std::move(handlers.get),
                                        std::move(handlers.set), std::move(handlers.has),
                                        std::move(handlers.erase), std::move(handlers.keys),
                                        std::move(handlers.finalize)};
    {
        std::lock_guard<std::mutex> lock(detail::host_state_mutex());
        detail::host_states().insert(state);
    }
    NeguHostObjectOps ops{};
    ops.struct_size = static_cast<uint32_t>(sizeof(ops));
    ops.get = state->get ? &detail::host_get_trampoline : nullptr;
    ops.set = state->set ? &detail::host_set_trampoline : nullptr;
    ops.has = state->has ? &detail::host_has_trampoline : nullptr;
    ops.delete_fn = state->erase ? &detail::host_delete_trampoline : nullptr;
    ops.keys = state->keys ? &detail::host_keys_trampoline : nullptr;
    ops.finalizer = &detail::host_finalizer_trampoline;
    NeguValue out = negu_value_undefined();
    NeguStatus status = negu_host_object_new(ctx.raw(), type_id, state, &ops, &out);
    if (status != NEGU_OK) {
        bool still_registered = false;
        {
            std::lock_guard<std::mutex> lock(detail::host_state_mutex());
            still_registered = detail::host_states().erase(state) != 0;
        }
        if (still_registered) {
            delete state;
        }
        detail::throw_status(status, ctx.raw(), "no se pudo crear el objeto del host");
    }
    return HostObject(ctx, Value(out));
}

class RootScope {
public:
    explicit RootScope(Context &ctx) : ctx_(ctx.raw()) {
        detail::throw_status(negu_root_scope_open(ctx.raw(), &mark_), ctx.raw(),
                             "no se pudo abrir el ámbito de raíces");
        active_ = true;
    }
    ~RootScope() noexcept {
        if (active_ && ctx_) {
            (void)negu_root_scope_close(ctx_, mark_);
        }
    }
    RootScope(const RootScope &) = delete;
    RootScope &operator=(const RootScope &) = delete;
    RootScope(RootScope &&other) noexcept
        : ctx_(other.ctx_), mark_(other.mark_), active_(other.active_) {
        other.active_ = false;
    }
    RootScope &operator=(RootScope &&other) noexcept {
        if (this != &other) {
            if (active_ && ctx_) {
                (void)negu_root_scope_close(ctx_, mark_);
            }
            ctx_ = other.ctx_;
            mark_ = other.mark_;
            active_ = other.active_;
            other.active_ = false;
        }
        return *this;
    }
    Value push(Value value) const {
        if (!active_) throw Error(NEGU_ERR_INVALID_ARG, "ámbito de raíces cerrado");
        detail::throw_status(negu_root_push(ctx_, value.raw()), ctx_);
        return value;
    }
    void close() {
        if (active_ && ctx_) {
            detail::throw_status(negu_root_scope_close(ctx_, mark_), ctx_);
            active_ = false;
        }
    }
private:
    NeguContext *ctx_;
    size_t mark_ = 0;
    bool active_ = false;
};

class Persistent {
public:
    Persistent() noexcept = default;
    Persistent(Context &ctx, Value value) { acquire(ctx, value); }
    ~Persistent() noexcept { reset(); }
    Persistent(const Persistent &) = delete;
    Persistent &operator=(const Persistent &) = delete;
    Persistent(Persistent &&other) noexcept
        : ctx_(other.ctx_), ref_(other.ref_), valid_(other.valid_) {
        other.valid_ = false;
        other.ctx_ = nullptr;
    }
    Persistent &operator=(Persistent &&other) noexcept {
        if (this != &other) {
            reset();
            ctx_ = other.ctx_;
            ref_ = other.ref_;
            valid_ = other.valid_;
            other.valid_ = false;
            other.ctx_ = nullptr;
        }
        return *this;
    }
    void reset(Context &ctx, Value value) {
        reset();
        acquire(ctx, value);
    }
    void reset() noexcept {
        if (valid_ && ctx_) {
            (void)negu_ref_free(ctx_, ref_);
        }
        valid_ = false;
        ctx_ = nullptr;
    }
    bool valid() const noexcept { return valid_; }
    Value get() const {
        if (!valid_ || !ctx_) {
            throw Error(NEGU_ERR_INVALID_ARG, "referencia persistente vacía");
        }
        NeguValue out = negu_value_undefined();
        detail::throw_status(negu_ref_get(ctx_, ref_, &out), ctx_);
        return Value(out);
    }
    const NeguRef &raw() const noexcept { return ref_; }
private:
    void acquire(Context &ctx, Value value) {
        NeguRef ref{};
        detail::throw_status(negu_ref_new(ctx.raw(), value.raw(), &ref), ctx.raw(),
                             "no se pudo crear la referencia persistente");
        ctx_ = ctx.raw();
        ref_ = ref;
        valid_ = true;
    }
    NeguContext *ctx_ = nullptr;
    NeguRef ref_{};
    bool valid_ = false;
};

}  // namespace negu

#endif  // NEGU_HPP
