/*
 * c_abi.c — Arnés de verificación C11 para la ABI pública `negu.h` (`libnegu`).
 *
 * Compatible con Linux (gcc/clang + pthread), macOS (clang + pthread) y
 * Windows (MSVC cl.exe + Win32 threads).
 */

#ifdef _WIN32
#  define WIN32_LEAN_AND_MEAN
#  include <windows.h>
#else
#  define _POSIX_C_SOURCE 200809L
#  include <pthread.h>
#  include <time.h>
#endif

#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "negu.h"

#define CHECK(expr)                                                            \
    do {                                                                       \
        if (!(expr)) {                                                         \
            fprintf(stderr, "FALLO %s:%d: %s\n", __FILE__, __LINE__, #expr);   \
            exit(1);                                                           \
        }                                                                      \
    } while (0)

static void sleep_ms(unsigned ms) {
#ifdef _WIN32
    Sleep((DWORD)ms);
#else
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000u);
    ts.tv_nsec = (long)((ms % 1000u) * 1000000UL);
    nanosleep(&ts, NULL);
#endif
}

typedef struct ThreadArg {
    void (*fn)(void *);
    void *ctx;
} ThreadArg;

#ifdef _WIN32
typedef HANDLE TestThread;
static DWORD WINAPI thread_trampoline(LPVOID param) {
    ThreadArg *arg = (ThreadArg *)param;
    arg->fn(arg->ctx);
    return 0;
}
static void thread_start(TestThread *t, ThreadArg *arg) {
    *t = CreateThread(NULL, 0, thread_trampoline, arg, 0, NULL);
    CHECK(*t != NULL);
}
static void thread_join(TestThread t) {
    CHECK(WaitForSingleObject(t, INFINITE) == WAIT_OBJECT_0);
    CloseHandle(t);
}
#else
typedef pthread_t TestThread;
static void *thread_trampoline(void *param) {
    ThreadArg *arg = (ThreadArg *)param;
    arg->fn(arg->ctx);
    return NULL;
}
static void thread_start(TestThread *t, ThreadArg *arg) {
    CHECK(pthread_create(t, NULL, thread_trampoline, arg) == 0);
}
static void thread_join(TestThread t) {
    CHECK(pthread_join(t, NULL) == 0);
}
#endif

static NeguStatus last_arg(NeguContext *ctx, NeguValue self, const NeguValue *args,
                           size_t argc, void *user_data, NeguValue *out) {
    (void)ctx;
    (void)self;
    size_t *calls = user_data;
    ++*calls;
    *out = argc ? args[argc - 1] : negu_value_undefined();
    return NEGU_OK;
}

static NeguStatus eval_cstr(NeguContext *ctx, const char *src, NeguValue *out) {
    return negu_eval(ctx, src, strlen(src), out);
}

static void assert_buffer_eq(NeguBuffer buf, const char *expected) {
    CHECK(buf.data != NULL);
    CHECK(buf.len == strlen(expected));
    CHECK(buf.data[buf.len] == '\0');
    CHECK(strcmp((const char *)buf.data, expected) == 0);
}

/* --- Escenario 4: hilo compartiendo NeguModule* y verificación WRONG_THREAD --- */
typedef struct SharedModJob {
    const NeguEngine *engine;
    const NeguModule *module;
    double result;
    int status;
} SharedModJob;

static void run_shared_module_worker(void *raw) {
    SharedModJob *job = (SharedModJob *)raw;
    NeguContext *ctx = NULL;
    NeguStatus st = negu_context_new(job->engine, &ctx);
    CHECK(st == NEGU_OK);
    NeguValue val = negu_value_undefined();
    st = negu_run_module(ctx, job->module, &val);
    job->status = (int)st;
    CHECK(st == NEGU_OK);
    CHECK(negu_value_as_number(val, &job->result) == NEGU_OK);
    CHECK(negu_context_free(ctx) == NEGU_OK);
}

typedef struct WrongThreadJob {
    NeguContext *foreign_ctx;
    int eval_status;
    int free_status;
} WrongThreadJob;

static void probe_wrong_thread(void *raw) {
    WrongThreadJob *job = (WrongThreadJob *)raw;
    NeguValue out = negu_value_undefined();
    NeguContextCapabilities caps = {0};
    caps.struct_size = (uint32_t)sizeof(caps);
    NeguErrorInfo einfo = {0};
    einfo.struct_size = (uint32_t)sizeof(einfo);
    job->eval_status = (int)eval_cstr(job->foreign_ctx, "1 + 1;", &out);
    CHECK(negu_context_capabilities(job->foreign_ctx, &caps) == NEGU_ERR_WRONG_THREAD);
    CHECK(negu_context_last_error_info(job->foreign_ctx, &einfo) == NEGU_ERR_WRONG_THREAD);
    CHECK(negu_context_clear_error(job->foreign_ctx) == NEGU_ERR_WRONG_THREAD);
    job->free_status = (int)negu_context_free(job->foreign_ctx);
}

/* --- Escenario 5: callback C con reentrada JS->C->JS, GC y finalizador --- */
typedef struct BounceState {
    int calls;
    int finalizer_calls;
    NeguStatus reentrant_free_status;
} BounceState;

static void bounce_finalizer(void *user_data) {
    BounceState *state = (BounceState *)user_data;
    state->finalizer_calls += 1;
}

static NeguStatus bounce_native(
    NeguContext *ctx,
    NeguValue this_val,
    const NeguValue *args,
    size_t argc,
    void *user_data,
    NeguValue *out_result) {
    (void)this_val;
    BounceState *state = (BounceState *)user_data;
    state->calls += 1;
    CHECK(argc == 2);

    if (state->calls == 1) {
        state->reentrant_free_status = negu_context_free(ctx);
    }

    double n = 0.0;
    CHECK(negu_value_as_number(args[1], &n) == NEGU_OK);

    size_t scope = 0;
    CHECK(negu_root_scope_open(ctx, &scope) == NEGU_OK);
    NeguValue keep_str = negu_value_undefined();
    const char *label = "raiz-c-viva";
    CHECK(negu_value_string(ctx, label, strlen(label), &keep_str) == NEGU_OK);
    CHECK(negu_root_push(ctx, keep_str) == NEGU_OK);

    size_t reclaimed = 0;
    CHECK(negu_gc_collect(ctx, &reclaimed) == NEGU_OK);

    NeguBuffer sbuf = {0};
    CHECK(negu_value_to_string(ctx, keep_str, &sbuf) == NEGU_OK);
    assert_buffer_eq(sbuf, label);
    negu_free_buffer(sbuf);

    if (n <= 0.0) {
        *out_result = negu_value_int32(0);
    } else {
        NeguValue next_arg = negu_value_int32((int32_t)n - 1);
        NeguStatus st = negu_call(ctx, args[0], negu_value_undefined(), &next_arg, 1, out_result);
        CHECK(negu_root_scope_close(ctx, scope) == NEGU_OK);
        return st;
    }

    CHECK(negu_root_scope_close(ctx, scope) == NEGU_OK);
    return NEGU_OK;
}

/* --- Escenario 7: interrupción desde segundo hilo --- */
static void interrupt_worker(void *raw) {
    NeguInterruptHandle *ih = (NeguInterruptHandle *)raw;
    sleep_ms(20);
    negu_interrupt(ih);
}

int main(void) {
    /* 1. Versión, introspección, configuración por defecto y validación de nulos. */
    CHECK(negu_abi_version() == NEGU_ABI_VERSION);
    CHECK(negu_abi_version() == ((1u << 24) | (3u << 16) | 0u));
    CHECK(negu_version_string() != NULL && strlen(negu_version_string()) > 0);
    CHECK(negu_has_compiler() == true);
    bool has_intl = negu_has_intl();
    (void)has_intl;

    /* Compatibilidad retroactiva ABI 1.0.0 -> 1.1.0 sin lectura fuera de límites. */
    typedef struct NeguEngineConfigV10 {
        uint32_t struct_size;
        uint32_t reserved;
        size_t instruction_budget;
        size_t heap_limit_bytes;
        size_t stack_limit;
        size_t max_jobs;
        size_t max_modules;
    } NeguEngineConfigV10;
    NeguEngineConfigV10 v10_cfg;
    memset(&v10_cfg, 0, sizeof(v10_cfg));
    v10_cfg.struct_size = (uint32_t)sizeof(v10_cfg);
    v10_cfg.instruction_budget = 50000u;
    v10_cfg.heap_limit_bytes = 8u * 1024u * 1024u;
    v10_cfg.stack_limit = 64u;
    v10_cfg.max_jobs = 16u;
    v10_cfg.max_modules = 16u;
    NeguEngine *v10_eng = NULL;
    CHECK(negu_engine_new((const NeguEngineConfig *)&v10_cfg, &v10_eng) == NEGU_OK);
    NeguContext *v10_ctx = NULL;
    CHECK(negu_context_new(v10_eng, &v10_ctx) == NEGU_OK);
    NeguValue v10_val = negu_value_undefined();
    double v10_num = 0.0;
    CHECK(eval_cstr(v10_ctx, "20 + 22;", &v10_val) == NEGU_OK);
    CHECK(negu_value_as_number(v10_val, &v10_num) == NEGU_OK && v10_num == 42.0);
    CHECK(negu_context_free(v10_ctx) == NEGU_OK);
    negu_engine_free(v10_eng);

    NeguEngineConfig mid_cfg = negu_config_default();
    mid_cfg.struct_size = (uint32_t)sizeof(NeguEngineConfigV10) + 4u;
    NeguEngine *engine = NULL;
    CHECK(negu_engine_new(&mid_cfg, &engine) == NEGU_ERR_INVALID_ARG);

    NeguEngineConfig bad_cfg = negu_config_default();
    bad_cfg.struct_size = 4u;
    CHECK(negu_engine_new(&bad_cfg, &engine) == NEGU_ERR_INVALID_ARG);
    bad_cfg = negu_config_default();
    bad_cfg.execution_tier = 99u;
    CHECK(negu_engine_new(&bad_cfg, &engine) == NEGU_ERR_INVALID_ARG);
    CHECK(negu_engine_new(NULL, NULL) == NEGU_ERR_INVALID_ARG);
    CHECK(negu_eval(NULL, "1", 1, NULL) == NEGU_ERR_INVALID_ARG);

    NeguEngineConfig cfg = negu_config_default();
    CHECK(cfg.struct_size == (uint32_t)sizeof(NeguEngineConfig));
    CHECK(cfg.execution_tier == NEGU_TIER_T1);
    cfg.instruction_budget = 500000u;
    cfg.max_jobs = 3u;
    cfg.ic_budget_bytes = 4096u;
    CHECK(negu_engine_new(&cfg, &engine) == NEGU_OK);

    NeguContext *ctx = NULL;
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);

    /* 2. Evaluación básica, strings, closures, excepciones y last_error. */
    NeguValue val = negu_value_undefined();
    double num = 0.0;
    CHECK(eval_cstr(ctx, "1 + 2 * 3;", &val) == NEGU_OK);
    CHECK(negu_value_kind(val) == NEGU_VAL_NUMBER);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK);
    CHECK(num == 7.0);

    CHECK(eval_cstr(ctx, "function mk(a){ return function(b){ return a + b; }; } mk(10)(5);", &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK);
    CHECK(num == 15.0);

    CHECK(eval_cstr(ctx, "throw new TypeError('fallo-c');", &val) == NEGU_ERR_EXCEPTION);
    NeguBuffer err_buf = {0};
    CHECK(negu_context_last_error(ctx, &err_buf) == NEGU_OK);
    CHECK(err_buf.data != NULL && strstr((const char *)err_buf.data, "fallo-c") != NULL);
    negu_free_buffer(err_buf);

    /* 3. Compilación .nbc, carga, desensamblado y ejecución equivalente. */
    const char *mod_src = "var s = 0; for (var i = 1; i <= 10; i++) { s += i; } s;";
    NeguBuffer nbc = {0};
    CHECK(negu_compile_nbc(engine, mod_src, strlen(mod_src), false, &nbc) == NEGU_OK);
    CHECK(nbc.data != NULL && nbc.len > 34);

    NeguModule *mod = NULL;
    CHECK(negu_module_load_nbc(engine, nbc.data, nbc.len, &mod) == NEGU_OK);
    negu_free_buffer(nbc);

    NeguBuffer disasm = {0};
    CHECK(negu_module_disassemble(mod, &disasm) == NEGU_OK);
    CHECK(disasm.data != NULL && disasm.len > 0);
    negu_free_buffer(disasm);

    CHECK(negu_run_module(ctx, mod, &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK);
    CHECK(num == 55.0);

    /* 4. Compartición de NeguModule* entre 2 hilos OS y rechazo WRONG_THREAD. */
    NeguModule *mod_copy = negu_module_clone(mod);
    CHECK(mod_copy != NULL);
    SharedModJob j1 = {engine, mod, 0.0, -1};
    SharedModJob j2 = {engine, mod_copy, 0.0, -1};
    TestThread t1, t2;
    ThreadArg a1 = {run_shared_module_worker, &j1};
    ThreadArg a2 = {run_shared_module_worker, &j2};
    thread_start(&t1, &a1);
    thread_start(&t2, &a2);
    thread_join(t1);
    thread_join(t2);
    CHECK(j1.result == 55.0 && j2.result == 55.0);
    negu_module_free(mod_copy);
    negu_module_free(mod);

    WrongThreadJob wj = {ctx, -1, -1};
    TestThread tw;
    ThreadArg aw = {probe_wrong_thread, &wj};
    thread_start(&tw, &aw);
    thread_join(tw);
    CHECK(wj.eval_status == (int)NEGU_ERR_WRONG_THREAD);
    CHECK(wj.free_status == (int)NEGU_ERR_WRONG_THREAD);

    /* 5. Callback nativo C + reentrada JS->C->JS + GC + NEGU_ERR_REENTRANT_FREE + finalizador. */
    size_t arg_calls = 0;
    NeguValue last;
    CHECK(negu_register_native(ctx, "last", 0, last_arg, &arg_calls, NULL) == NEGU_OK);
    CHECK(negu_global_get(ctx, "last", &last) == NEGU_OK);
    NeguValue args[5];
    for (size_t n = 0; n <= 5; ++n) {
        if (n) args[n - 1] = negu_value_int32((int32_t)n);
        CHECK(negu_call(ctx, last, negu_value_undefined(), args, n, &val) == NEGU_OK);
        CHECK(val.bits == (n ? args[n - 1] : negu_value_undefined()).bits);
        if (n) {
            NeguValue saved = args[n - 1];
            args[n - 1].bits = UINT64_MAX;
            CHECK(negu_call(ctx, last, negu_value_undefined(), args, n, &val) == NEGU_ERR_INVALID_ARG);
            args[n - 1] = saved;
        }
        CHECK(arg_calls == n + 1);
    }
    BounceState bstate = {0, 0, NEGU_OK};
    CHECK(negu_register_native(ctx, "bounce", 2, bounce_native, &bstate, bounce_finalizer) == NEGU_OK);
    const char *bounce_src =
        "function step(n) {"
        "  var obj = { label: 'n-' + n };"
        "  if (n === 0) return obj.label;"
        "  return obj.label + '|' + bounce(step, n);"
        "}"
        "step(3);";
    CHECK(eval_cstr(ctx, bounce_src, &val) == NEGU_OK);
    NeguBuffer btxt = {0};
    CHECK(negu_value_to_string(ctx, val, &btxt) == NEGU_OK);
    assert_buffer_eq(btxt, "n-3|n-2|n-1|n-0");
    negu_free_buffer(btxt);
    CHECK(bstate.calls == 3);
    CHECK(bstate.reentrant_free_status == NEGU_ERR_REENTRANT_FREE);

    /* 6. Cola de jobs FIFO y límite NEGU_ERR_JOB_QUEUE_FULL. */
    CHECK(eval_cstr(ctx, "var log = ''; function pushLog(x) { log += x; } pushLog;", &val) == NEGU_OK);
    NeguValue arg_a = negu_value_undefined();
    NeguValue arg_b = negu_value_undefined();
    NeguValue arg_c = negu_value_undefined();
    CHECK(negu_value_string(ctx, "a", 1, &arg_a) == NEGU_OK);
    CHECK(negu_value_string(ctx, "b", 1, &arg_b) == NEGU_OK);
    CHECK(negu_value_string(ctx, "c", 1, &arg_c) == NEGU_OK);
    CHECK(negu_enqueue_job(ctx, val, negu_value_undefined(), &arg_a, 1) == NEGU_OK);
    CHECK(negu_enqueue_job(ctx, val, negu_value_undefined(), &arg_b, 1) == NEGU_OK);
    CHECK(negu_enqueue_job(ctx, val, negu_value_undefined(), &arg_c, 1) == NEGU_OK);
    CHECK(negu_enqueue_job(ctx, val, negu_value_undefined(), &arg_a, 1) == NEGU_ERR_JOB_QUEUE_FULL);
    size_t pending = 0;
    CHECK(negu_pending_jobs(ctx, &pending) == NEGU_OK && pending == 3);
    size_t executed = 0;
    CHECK(negu_poll_jobs(ctx, 10, &executed) == NEGU_OK && executed == 3);
    CHECK(negu_global_get(ctx, "log", &val) == NEGU_OK);
    NeguBuffer log_buf = {0};
    CHECK(negu_value_to_string(ctx, val, &log_buf) == NEGU_OK);
    assert_buffer_eq(log_buf, "abc");
    negu_free_buffer(log_buf);

    /* 7. Interrupción desde otro hilo rompiendo try/catch + recuperación. */
    NeguInterruptHandle *ih = NULL;
    CHECK(negu_interrupt_handle_new(ctx, &ih) == NEGU_OK);
    NeguEngineConfig long_cfg = negu_config_default();
    long_cfg.instruction_budget = 500000000u;
    NeguEngine *long_eng = NULL;
    CHECK(negu_engine_new(&long_cfg, &long_eng) == NEGU_OK);
    NeguContext *long_ctx = NULL;
    CHECK(negu_context_new(long_eng, &long_ctx) == NEGU_OK);
    NeguInterruptHandle *long_ih = NULL;
    CHECK(negu_interrupt_handle_new(long_ctx, &long_ih) == NEGU_OK);

    TestThread ti;
    ThreadArg ai = {interrupt_worker, long_ih};
    thread_start(&ti, &ai);
    CHECK(eval_cstr(long_ctx, "try { while (true) {} } catch (e) { 99; }", &val) == NEGU_ERR_INTERRUPTED);
    thread_join(ti);
    CHECK(negu_is_interrupted(long_ih) == true);
    negu_interrupt_clear(long_ih);
    CHECK(eval_cstr(long_ctx, "20 + 22;", &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK && num == 42.0);

    negu_interrupt_handle_free(long_ih);
    CHECK(negu_context_free(long_ctx) == NEGU_OK);
    negu_engine_free(long_eng);
    negu_interrupt_handle_free(ih);

    /* 8. Heap stats, globales, presupuesto, stack overflow y OOM. */
    NeguValue gnum = negu_value_number(3.5);
    CHECK(negu_global_set(ctx, "hostVal", gnum) == NEGU_OK);
    CHECK(eval_cstr(ctx, "hostVal * 2;", &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK && num == 7.0);

    NeguHeapStats stats;
    memset(&stats, 0, sizeof(stats));
    stats.struct_size = (uint32_t)sizeof(stats);
    CHECK(negu_context_heap_stats(ctx, &stats) == NEGU_OK);
    CHECK(stats.live_objects > 0 && stats.collections >= 1);

    /* Liberar contexto debe ejecutar el finalizador exactamente una vez. */
    CHECK(negu_context_free(ctx) == NEGU_OK);
    CHECK(bstate.finalizer_calls == 1);
    negu_engine_free(engine);

    NeguEngineConfig tight = negu_config_default();
    tight.instruction_budget = 100u;
    CHECK(negu_engine_new(&tight, &engine) == NEGU_OK);
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    CHECK(eval_cstr(ctx, "while (true) {}", &val) == NEGU_ERR_BUDGET_EXCEEDED);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);

    NeguEngineConfig stack_cfg = negu_config_default();
    stack_cfg.stack_limit = 8u;
    CHECK(negu_engine_new(&stack_cfg, &engine) == NEGU_OK);
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    CHECK(eval_cstr(ctx, "function r(){ return r(); } r();", &val) == NEGU_ERR_STACK_OVERFLOW);
    NeguBuffer so_err = {0};
    CHECK(negu_context_last_error(ctx, &so_err) == NEGU_OK);
    CHECK(so_err.data != NULL && strstr((const char *)so_err.data, "RangeError") != NULL);
    negu_free_buffer(so_err);
    CHECK(eval_cstr(ctx, "try { function r(){ return r(); } r(); } catch (e) { e.name; }", &val) == NEGU_OK);
    NeguBuffer so_name = {0};
    CHECK(negu_value_to_string(ctx, val, &so_name) == NEGU_OK);
    assert_buffer_eq(so_name, "RangeError");
    negu_free_buffer(so_name);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);

    NeguEngineConfig oom_cfg = negu_config_default();
    oom_cfg.heap_limit_bytes = 128u * 1024u;
    CHECK(negu_engine_new(&oom_cfg, &engine) == NEGU_OK);
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    CHECK(eval_cstr(ctx, "var a = []; while (true) { a.push({ x: 'payload-grande' }); }", &val) == NEGU_ERR_OOM);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);

    /* 9. ABI 1.1.0: T0 vs T1, NEGU_VAL_BIGINT y Promise + negu_poll_jobs. */
    NeguEngineConfig t0_cfg = negu_config_default();
    t0_cfg.execution_tier = NEGU_TIER_T0;
    t0_cfg.ic_budget_bytes = 4096u;
    CHECK(negu_engine_new(&t0_cfg, &engine) == NEGU_OK);
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    CHECK(eval_cstr(ctx, "123456789012345678901234567890n;", &val) == NEGU_OK);
    CHECK(negu_value_kind(val) == NEGU_VAL_BIGINT);
    NeguBuffer bi_buf = {0};
    CHECK(negu_value_to_string(ctx, val, &bi_buf) == NEGU_OK);
    assert_buffer_eq(bi_buf, "123456789012345678901234567890");
    negu_free_buffer(bi_buf);
    CHECK(eval_cstr(ctx, "var out = 0; Promise.resolve(21).then(function(x) { out = x * 2; });", &val) == NEGU_OK);
    size_t drained = 0;
    CHECK(negu_poll_jobs(ctx, 100u, &drained) == NEGU_OK && drained >= 1u);
    CHECK(negu_global_get(ctx, "out", &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK && num == 42.0);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);

    /* 10. ABI 1.2.0: capacidades, refcount, programa instalado y errores estructurados. */
    NeguCompiledCapabilities bad_cc = {0};
    bad_cc.struct_size = 8u;
    CHECK(negu_compiled_capabilities(&bad_cc) == NEGU_ERR_INVALID_ARG);
    NeguCompiledCapabilities cc = {0};
    cc.struct_size = (uint32_t)sizeof(cc);
    CHECK(negu_compiled_capabilities(&cc) == NEGU_OK);
    CHECK(cc.abi_version == NEGU_ABI_VERSION);
    CHECK(cc.has_compiler == negu_has_compiler());
    CHECK(cc.has_intl == negu_has_intl());
    CHECK(cc.has_t1 == true && cc.has_jit == false);

    NeguEngineConfig c12 = negu_config_default();
    c12.instruction_budget = 200000u;
    c12.ic_budget_bytes = 8192u;
    CHECK(negu_engine_new(&c12, &engine) == NEGU_OK);
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    NeguContext *ctx2 = NULL;
    CHECK(negu_context_new(engine, &ctx2) == NEGU_OK);

    NeguContextCapabilities bad_ctxc = {0};
    bad_ctxc.struct_size = 8u;
    CHECK(negu_context_capabilities(ctx, &bad_ctxc) == NEGU_ERR_INVALID_ARG);
    NeguContextCapabilities ctxc = {0};
    ctxc.struct_size = (uint32_t)sizeof(ctxc);
    CHECK(negu_context_capabilities(ctx, &ctxc) == NEGU_OK);
    CHECK(ctxc.modern_stdlib == true && ctxc.has_modules == true);
    CHECK(ctxc.execution_tier == NEGU_TIER_T1);
    CHECK(ctxc.instruction_budget == 200000u);
    CHECK(ctxc.ic_budget_bytes == 8192u);
    CHECK(ctxc.installed_programs == 0u);

    const char *prog_src = "globalThis.cnt = (globalThis.cnt || 0) + 7; globalThis.cnt;";
    NeguBuffer pnbc = {0};
    CHECK(negu_compile_nbc(engine, prog_src, strlen(prog_src), true, &pnbc) == NEGU_OK);
    NeguModule *pmod = NULL;
    CHECK(negu_module_load_nbc(engine, pnbc.data, pnbc.len, &pmod) == NEGU_OK);
    negu_free_buffer(pnbc);
    size_t refs = 0;
    CHECK(negu_module_ref_count(pmod, &refs) == NEGU_OK && refs == 1u);
    NeguModule *pmod2 = negu_module_clone(pmod);
    CHECK(negu_module_ref_count(pmod, &refs) == NEGU_OK && refs == 2u);
    negu_module_free(pmod2);
    CHECK(negu_module_ref_count(pmod, &refs) == NEGU_OK && refs == 1u);

    NeguInstalledProgram prog = {0};
    CHECK(negu_module_install(ctx, pmod, &prog) == NEGU_OK);
    negu_module_free(pmod); /* El programa instalado retiene su propia referencia Arc. */

    CHECK(negu_context_capabilities(ctx, &ctxc) == NEGU_OK && ctxc.installed_programs == 1u);
    CHECK(negu_program_invoke(ctx, prog, &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK && num == 7.0);
    CHECK(negu_program_invoke(ctx, prog, &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK && num == 14.0);
    /* Rechazo en otro contexto distinto. */
    CHECK(negu_program_invoke(ctx2, prog, &val) == NEGU_ERR_INVALID_PROGRAM);
    NeguErrorInfo bad_ei = {0};
    bad_ei.struct_size = 8u;
    CHECK(negu_context_last_error_info(ctx2, &bad_ei) == NEGU_ERR_INVALID_ARG);
    NeguErrorInfo ei = {0};
    ei.struct_size = (uint32_t)sizeof(ei);
    CHECK(negu_context_last_error_info(ctx2, &ei) == NEGU_OK);
    CHECK(ei.status == (uint32_t)NEGU_ERR_INVALID_PROGRAM);
    CHECK(ei.kind == NEGU_ERROR_KIND_INVALID_PROGRAM);
    CHECK(ei.resumable == 1u && ei.message.data != NULL && ei.message.len > 0);
    negu_free_buffer(ei.message);
    CHECK(negu_context_clear_error(ctx2) == NEGU_OK);
    memset(&ei, 0, sizeof(ei));
    ei.struct_size = (uint32_t)sizeof(ei);
    CHECK(negu_context_last_error_info(ctx2, &ei) == NEGU_OK);
    CHECK(ei.status == (uint32_t)NEGU_OK && ei.kind == NEGU_ERROR_KIND_NONE);
    negu_free_buffer(ei.message);

    /* Desinstalar invalida el handle generacional. */
    CHECK(negu_program_uninstall(ctx, prog) == NEGU_OK);
    CHECK(negu_program_invoke(ctx, prog, &val) == NEGU_ERR_INVALID_PROGRAM);
    CHECK(negu_program_uninstall(ctx, prog) == NEGU_ERR_INVALID_PROGRAM);
    CHECK(negu_context_capabilities(ctx, &ctxc) == NEGU_OK && ctxc.installed_programs == 0u);

    CHECK(negu_context_free(ctx2) == NEGU_OK);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);

    printf("c_abi: ok\n");
    return 0;
}
