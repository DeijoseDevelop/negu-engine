// Consumidor POSIX aislado. Cada fallo termina únicamente el proceso de prueba.
#include "negu.h"
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #expr); exit(1); \
} } while (0)

_Static_assert(sizeof(NeguValue) == 8 && sizeof(NeguInstalledProgram) == 16, "ABI");
_Static_assert(offsetof(NeguInstalledProgram, generation) == 12, "generation");
#if SIZE_MAX == UINT64_MAX
_Static_assert(sizeof(NeguEngineConfig) == 64, "config");
_Static_assert(offsetof(NeguEngineConfig, execution_tier) == 48, "tier");
_Static_assert(offsetof(NeguEngineConfig, ic_budget_bytes) == 56, "ic");
_Static_assert(sizeof(NeguCompiledCapabilities) == 32, "compiled");
_Static_assert(sizeof(NeguContextCapabilities) == 88, "context");
_Static_assert(sizeof(NeguErrorInfo) == 40 && offsetof(NeguErrorInfo, message) == 16, "error");
#endif

static NeguModule *load(NeguEngine *engine, const char *name, NeguStatus expected) {
    uint8_t data[4096];
    FILE *file = fopen(name, "rb");
    CHECK(file);
    size_t len = fread(data, 1, sizeof data, file);
    CHECK(len && feof(file) && !ferror(file));
    fclose(file);
    NeguModule *module = NULL;
    CHECK(negu_module_load_nbc(engine, data, len, &module) == expected);
    CHECK((module != NULL) == (expected == NEGU_OK));
    return module;
}

static void expect_number(NeguValue value) {
    double n;
    CHECK(negu_value_as_number(value, &n) == NEGU_OK && n == 42);
}

static void run(NeguEngine *engine, const char *name, NeguStatus expected) {
    NeguContext *ctx;
    NeguValue value;
    NeguModule *module = load(engine, name, NEGU_OK);
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    NeguStatus status = negu_run_module(ctx, module, &value);
    if (status != expected) fprintf(stderr, "%s devolvió %d, esperado %d\n", name, status, expected);
    CHECK(status == expected);
    if (status == NEGU_OK) expect_number(value);
    else {
        NeguErrorInfo detail = {.struct_size = sizeof detail};
        CHECK(negu_context_last_error_info(ctx, &detail) == NEGU_OK);
        CHECK(detail.status == NEGU_ERR_EXCEPTION && detail.kind == NEGU_ERROR_KIND_EXCEPTION);
        CHECK(detail.message.len > 0);
        negu_free_buffer(detail.message);
    }
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_module_free(module);
}

typedef struct {
    NeguContext *owner;
    NeguInterruptHandle *handle;
    pthread_t worker;
    unsigned finalized;
} Session;

static void *wrong_thread(void *arg) {
    size_t count;
    CHECK(negu_pending_jobs(arg, &count) == NEGU_ERR_WRONG_THREAD);
    CHECK(negu_context_free(arg) == NEGU_ERR_WRONG_THREAD);
    return NULL;
}

static void *cancel(void *arg) {
    negu_interrupt(arg);
    return NULL;
}

static NeguStatus started(NeguContext *ctx, NeguValue self, const NeguValue *args,
                          size_t count, void *data, NeguValue *out) {
    (void)self; (void)args; (void)count;
    Session *s = data;
    CHECK(ctx == s->owner && negu_context_free(ctx) == NEGU_ERR_REENTRANT_FREE);
    *out = negu_value_undefined();
    CHECK(!pthread_create(&s->worker, NULL, cancel, s->handle));
    return NEGU_OK;
}

static void finalize(void *data) {
    ((Session *)data)->finalized++;
}

static void lifecycle(NeguEngine *engine) {
    NeguModule *loop = load(engine, "interrupt.nbc", NEGU_OK);
    NeguInstalledProgram late = {0};
    for (int i = 0; i < 100; i++) {
        Session s = {0};
        NeguValue value;
        CHECK(negu_context_new(engine, &s.owner) == NEGU_OK);
        if (i) CHECK(negu_program_invoke(s.owner, late, &value) == NEGU_ERR_INVALID_PROGRAM);
        CHECK(!pthread_create(&s.worker, NULL, wrong_thread, s.owner));
        CHECK(!pthread_join(s.worker, NULL));
        CHECK(negu_interrupt_handle_new(s.owner, &s.handle) == NEGU_OK);
        CHECK(negu_register_native(s.owner, "started", 0, started, &s, finalize) == NEGU_OK);
        CHECK(negu_module_install(s.owner, loop, &late) == NEGU_OK);
        CHECK(negu_program_invoke(s.owner, late, &value) == NEGU_ERR_INTERRUPTED);
        CHECK(!pthread_join(s.worker, NULL));
        CHECK(negu_program_uninstall(s.owner, late) == NEGU_OK);
        CHECK(negu_context_free(s.owner) == NEGU_OK && s.finalized == 1);
        negu_interrupt(s.handle);
        negu_interrupt_handle_free(s.handle);
    }
    negu_module_free(loop);
}

int main(int argc, char **argv) {
    CHECK(argc == 2 && negu_abi_version() == NEGU_ABI_VERSION);
    bool compiler = !strcmp(argv[1], "compiler");
    CHECK(compiler == negu_has_compiler());
    NeguEngineConfig config = negu_config_default();
    NeguEngine *engine;
    config.instruction_budget = 50000000;
    CHECK(negu_engine_new(&config, &engine) == NEGU_OK);
    load(engine, "v13.nbc", NEGU_ERR_VERIFY);
    load(engine, "v20.nbc", NEGU_ERR_VERIFY);
    load(engine, "corrupt.nbc", NEGU_ERR_VERIFY);
    run(engine, "v10.nbc", NEGU_OK);
    run(engine, "v11.nbc", NEGU_OK);
    run(engine, "v12.nbc", NEGU_OK);
    run(engine, "modern.nbc", NEGU_OK);
    run(engine, "exception.nbc", NEGU_ERR_EXCEPTION);
    run(engine, "eval.nbc", compiler ? NEGU_OK : NEGU_ERR_EXCEPTION);
    run(engine, "function.nbc", compiler ? NEGU_OK : NEGU_ERR_EXCEPTION);
    run(engine, "number.nbc", NEGU_OK);
    NeguContext *ctx;
    NeguValue value;
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    CHECK(negu_eval(ctx, "6 * 7;", 6, &value) == (compiler ? NEGU_OK : NEGU_ERR_COMPILER_DISABLED));
    if (compiler) expect_number(value);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    lifecycle(engine);
    negu_engine_free(engine);
    return 0;
}
