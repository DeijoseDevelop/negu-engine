// Sonda de la ABI 1.2 en Linux. Cada lote conserva sus muestras en CSV.
#define _POSIX_C_SOURCE 200809L
#include "negu.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

static uint64_t now(void) {
    struct timespec t;
    assert(clock_gettime(CLOCK_MONOTONIC, &t) == 0);
    return (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

static NeguStatus bounce(NeguContext *ctx, NeguValue self, const NeguValue *args,
                         size_t argc, void *data, NeguValue *out) {
    assert(argc == 1);
    return negu_call(ctx, *(NeguValue *)data, self, args, argc, out);
}

static void check_number(NeguValue v, double expected) {
    double n;
    assert(negu_value_as_number(v, &n) == NEGU_OK && n == expected);
}

#define SAMPLE(label, count, expr, status) do { \
    uint64_t t = now(); \
    for (int i = 0; i < (count); ++i) assert((expr) == (status)); \
    printf("%s,%d,%d,%llu\n", label, r, count, (unsigned long long)(now() - t)); \
} while (0)

int main(void) {
    NeguEngine *engine;
    NeguEngineConfig config = negu_config_default();
    assert(negu_engine_new(&config, &engine) == NEGU_OK);
    NeguBuffer image;
    NeguModule *module;
    assert(negu_compile_nbc(engine, "40+2", 4, true, &image) == NEGU_OK);
    assert(negu_module_load_nbc(engine, image.data, image.len, &module) == NEGU_OK);
    negu_free_buffer(image);
    puts("case,round,count,ns");
    for (int r = 0; r < 31; ++r) {
        NeguContext *ctx;
        NeguValue result, id, fail, nested, undef = negu_value_undefined(), args[9];
        for (int j = 0; j < 9; ++j) args[j] = negu_value_int32(42);
        assert(negu_context_new(engine, &ctx) == NEGU_OK);
        const char *src = "function id(x){return x;} function fail(){throw 1;}";
        assert(negu_eval(ctx, src, strlen(src), &result) == NEGU_OK);
        assert(negu_global_get(ctx, "id", &id) == NEGU_OK);
        assert(negu_global_get(ctx, "fail", &fail) == NEGU_OK);
        assert(negu_register_native(ctx, "nested", 1, bounce, &id, NULL) == NEGU_OK);
        assert(negu_global_get(ctx, "nested", &nested) == NEGU_OK);
        NeguInstalledProgram program;
        assert(negu_module_install(ctx, module, &program) == NEGU_OK);
        SAMPLE("abi", 10000, negu_abi_version(), NEGU_ABI_VERSION);
        SAMPLE("empty", 1000, negu_call(ctx,id,undef,NULL,0,&result), NEGU_OK);
        SAMPLE("one", 1000, negu_call(ctx,id,undef,args,1,&result), NEGU_OK);
        check_number(result,42);
        SAMPLE("nine", 1000, negu_call(ctx,id,undef,args,9,&result), NEGU_OK);
        check_number(result,42);
        SAMPLE("reentry", 1000, negu_call(ctx,nested,undef,args,1,&result), NEGU_OK);
        check_number(result,42);
        SAMPLE("throw", 100, negu_call(ctx,fail,undef,NULL,0,&result), NEGU_ERR_EXCEPTION);
        SAMPLE("installed", 1000, negu_program_invoke(ctx,program,&result), NEGU_OK);
        check_number(result,42);
        for (int j = 0; j < 100; ++j)
            assert(negu_enqueue_job(ctx,id,undef,args,1) == NEGU_OK);
        size_t done;
        SAMPLE("drain100", 1, negu_poll_jobs(ctx,100,&done), NEGU_OK);
        assert(done == 100);
        assert(negu_program_uninstall(ctx,program) == NEGU_OK);
        SAMPLE("destroy", 1, negu_context_free(ctx), NEGU_OK);
    }
    negu_module_free(module);
    negu_engine_free(engine);
}
