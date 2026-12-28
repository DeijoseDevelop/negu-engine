/*
 * legacy_abi_client.c — Cliente independiente que NO incluye `negu.h` v1.2.
 * Declara manualmente los structs congelados y símbolos de ABI 1.0.0 y 1.1.0
 * para verificar compatibilidad binaria contra `libnegu` v1.2.0.
 */

#ifdef _WIN32
#  define WIN32_LEAN_AND_MEAN
#  include <windows.h>
#else
#  define _POSIX_C_SOURCE 200809L
#  include <pthread.h>
#  include <time.h>
#endif

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(expr)                                                            \
    do {                                                                       \
        if (!(expr)) {                                                         \
            fprintf(stderr, "LEGACY_FALLO %s:%d: %s\n", __FILE__, __LINE__, #expr); \
            exit(1);                                                           \
        }                                                                      \
    } while (0)

typedef struct NeguEngine NeguEngine;
typedef struct NeguContext NeguContext;
typedef struct NeguModule NeguModule;
typedef struct NeguInterruptHandle NeguInterruptHandle;

typedef struct NeguValue {
    uint64_t bits;
} NeguValue;

typedef struct NeguBuffer {
    uint8_t *data;
    size_t len;
    size_t cap;
} NeguBuffer;

typedef struct NeguEngineConfigV10 {
    uint32_t struct_size;
    uint32_t reserved;
    size_t instruction_budget;
    size_t heap_limit_bytes;
    size_t stack_limit;
    size_t max_jobs;
    size_t max_modules;
} NeguEngineConfigV10;

typedef struct NeguEngineConfigV11 {
    uint32_t struct_size;
    uint32_t reserved;
    size_t instruction_budget;
    size_t heap_limit_bytes;
    size_t stack_limit;
    size_t max_jobs;
    size_t max_modules;
    uint32_t execution_tier;
    uint32_t reserved2;
    size_t ic_budget_bytes;
} NeguEngineConfigV11;

typedef struct NeguHeapStats {
    uint32_t struct_size;
    uint32_t reserved;
    size_t allocated_bytes;
    size_t peak_bytes;
    size_t live_objects;
    size_t live_strings;
    uint64_t collections;
    uint64_t bytes_reclaimed;
    size_t handle_capacity;
    size_t free_handles;
} NeguHeapStats;

typedef int (*NeguNativeFn)(
    NeguContext *ctx,
    NeguValue this_val,
    const NeguValue *args,
    size_t argc,
    void *user_data,
    NeguValue *out_result);
typedef void (*NeguFinalizerFn)(void *user_data);

extern uint32_t negu_abi_version(void);
extern NeguEngineConfigV11 negu_config_default(void);
extern int negu_engine_new(const void *config, NeguEngine **out_engine);
extern void negu_engine_free(NeguEngine *engine);
extern int negu_compile_nbc(
    const NeguEngine *engine, const char *source, size_t source_len, bool strip_debug, NeguBuffer *out_nbc);
extern int negu_module_load_nbc(
    const NeguEngine *engine, const uint8_t *bytes, size_t len, NeguModule **out_module);
extern void negu_module_free(NeguModule *module);
extern int negu_context_new(const NeguEngine *engine, NeguContext **out_ctx);
extern int negu_context_free(NeguContext *ctx);
extern int negu_context_heap_stats(const NeguContext *ctx, NeguHeapStats *out_stats);
extern int negu_eval(NeguContext *ctx, const char *source, size_t source_len, NeguValue *out_result);
extern int negu_run_module(NeguContext *ctx, const NeguModule *module, NeguValue *out_result);
extern int negu_register_native(
    NeguContext *ctx, const char *name, uint8_t arity, NeguNativeFn cb, void *user_data, NeguFinalizerFn fin);
extern int negu_poll_jobs(NeguContext *ctx, size_t max_jobs, size_t *out_executed);
extern int negu_global_get(const NeguContext *ctx, const char *name, NeguValue *out_value);
extern int negu_interrupt_handle_new(const NeguContext *ctx, NeguInterruptHandle **out_handle);
extern void negu_interrupt(const NeguInterruptHandle *handle);
extern void negu_interrupt_clear(const NeguInterruptHandle *handle);
extern void negu_interrupt_handle_free(NeguInterruptHandle *handle);
extern NeguValue negu_value_undefined(void);
extern NeguValue negu_value_int32(int32_t value);
extern int negu_value_as_number(NeguValue value, double *out_number);
extern void negu_free_buffer(NeguBuffer buffer);

static int g_reentrant_free_status = -1;
static int g_finalizer_called = 0;

static int legacy_cb(
    NeguContext *ctx, NeguValue this_val, const NeguValue *args, size_t argc,
    void *user_data, NeguValue *out_result) {
    (void)this_val;
    (void)user_data;
    CHECK(argc == 1);
    g_reentrant_free_status = negu_context_free(ctx);
    double x = 0.0;
    CHECK(negu_value_as_number(args[0], &x) == 0);
    *out_result = negu_value_int32((int32_t)x + 1);
    return 0;
}

static void legacy_fin(void *user_data) {
    (void)user_data;
    g_finalizer_called += 1;
}

#ifndef _WIN32
static void *worker_interrupt(void *raw) {
    struct timespec ts = {0, 20000000L};
    nanosleep(&ts, NULL);
    negu_interrupt((const NeguInterruptHandle *)raw);
    return NULL;
}
#endif

int main(void) {
    uint32_t ver = negu_abi_version();
    CHECK((ver >> 24) == 1u);
    CHECK(((ver >> 16) & 0xffu) >= 1u);

    /* Cliente ABI 1.0.0: struct reducido. */
    NeguEngineConfigV10 c10;
    memset(&c10, 0, sizeof(c10));
    c10.struct_size = (uint32_t)sizeof(c10);
    c10.instruction_budget = 100000u;
    c10.heap_limit_bytes = 16u * 1024u * 1024u;
    c10.stack_limit = 64u;
    c10.max_jobs = 32u;
    c10.max_modules = 16u;

    NeguEngine *e10 = NULL;
    CHECK(negu_engine_new(&c10, &e10) == 0);
    NeguContext *ctx10 = NULL;
    CHECK(negu_context_new(e10, &ctx10) == 0);
    NeguValue v = negu_value_undefined();
    double num = 0.0;
    const char *s10 = "19 + 23;";
    CHECK(negu_eval(ctx10, s10, strlen(s10), &v) == 0);
    CHECK(negu_value_as_number(v, &num) == 0 && num == 42.0);
    CHECK(negu_context_free(ctx10) == 0);
    negu_engine_free(e10);

    /* Cliente ABI 1.1.0: struct completo con execution_tier e ic_budget_bytes. */
    NeguEngineConfigV11 c11 = negu_config_default();
    CHECK(c11.struct_size == (uint32_t)sizeof(c11));
    c11.instruction_budget = 50000000u;
    c11.ic_budget_bytes = 4096u;
    NeguEngine *e11 = NULL;
    CHECK(negu_engine_new(&c11, &e11) == 0);
    NeguContext *ctx11 = NULL;
    CHECK(negu_context_new(e11, &ctx11) == 0);

    const char *msrc = "let s = 0; for (let i = 1; i <= 6; i++) s += i; s;";
    NeguBuffer nbc = {0};
    CHECK(negu_compile_nbc(e11, msrc, strlen(msrc), true, &nbc) == 0);
    NeguModule *mod = NULL;
    CHECK(negu_module_load_nbc(e11, nbc.data, nbc.len, &mod) == 0);
    negu_free_buffer(nbc);
    CHECK(negu_run_module(ctx11, mod, &v) == 0);
    CHECK(negu_value_as_number(v, &num) == 0 && num == 21.0);
    negu_module_free(mod);

    CHECK(negu_register_native(ctx11, "incHost", 1, legacy_cb, NULL, legacy_fin) == 0);
    const char *csrc = "incHost(41);";
    CHECK(negu_eval(ctx11, csrc, strlen(csrc), &v) == 0);
    CHECK(negu_value_as_number(v, &num) == 0 && num == 42.0);
    CHECK(g_reentrant_free_status == 14); /* NEGU_ERR_REENTRANT_FREE */

    const char *psrc = "var pr = 0; Promise.resolve(6).then(x => { pr = x * 7; });";
    CHECK(negu_eval(ctx11, psrc, strlen(psrc), &v) == 0);
    size_t drained = 0;
    CHECK(negu_poll_jobs(ctx11, 10u, &drained) == 0 && drained >= 1u);
    CHECK(negu_global_get(ctx11, "pr", &v) == 0);
    CHECK(negu_value_as_number(v, &num) == 0 && num == 42.0);

    NeguHeapStats st;
    memset(&st, 0, sizeof(st));
    st.struct_size = (uint32_t)sizeof(st);
    CHECK(negu_context_heap_stats(ctx11, &st) == 0 && st.live_objects > 0);

#ifndef _WIN32
    NeguInterruptHandle *ih = NULL;
    CHECK(negu_interrupt_handle_new(ctx11, &ih) == 0);
    pthread_t th;
    CHECK(pthread_create(&th, NULL, worker_interrupt, ih) == 0);
    const char *loop = "try { while (true) {} } catch (e) { 1; }";
    CHECK(negu_eval(ctx11, loop, strlen(loop), &v) == 9); /* NEGU_ERR_INTERRUPTED */
    CHECK(pthread_join(th, NULL) == 0);
    negu_interrupt_clear(ih);
    negu_interrupt_handle_free(ih);
#endif

    CHECK(negu_context_free(ctx11) == 0);
    CHECK(g_finalizer_called == 1);
    negu_engine_free(e11);

    printf("legacy_abi_client: ok (libnegu abi %u.%u.%u)\n",
           ver >> 24, (ver >> 16) & 0xffu, ver & 0xffffu);
    return 0;
}
