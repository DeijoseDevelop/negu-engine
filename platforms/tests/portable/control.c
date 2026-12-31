#include "control.h"
#include "negu.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// El mismo consumidor C11 se enlaza en Android, Apple y escritorio.
static NeguStatus host_value(NeguContext *ctx, NeguValue self, const NeguValue *args,
                             size_t count, void *data, NeguValue *result) {
    (void)self;
    (void)args;
    (void)count;
    (void)data;
    size_t reclaimed = 0;
    *result = negu_value_int32(21);
    return negu_gc_collect(ctx, &reclaimed);
}

static bool equals(NeguValue value, double expected) {
    double number;
    return negu_value_as_number(value, &number) == NEGU_OK && number == expected;
}

#define REQUIRE(test) do { if (!(test)) { failure = __LINE__; goto done; } } while (0)

int negu_control(const uint8_t *bytes, size_t len, bool compiler) {
    int failure = 0;
    NeguEngine *engine = NULL;
    NeguContext *ctx = NULL;
    NeguModule *module = NULL;
    NeguCompiledCapabilities caps = {0};
    caps.struct_size = sizeof caps;
    NeguEngineConfig config = negu_config_default();
    REQUIRE(bytes && len > 1);
    REQUIRE(negu_compiled_capabilities(&caps) == NEGU_OK);
    REQUIRE(caps.abi_version == NEGU_ABI_VERSION && caps.default_profile == NEGU_PROFILE_CORE);
    REQUIRE(!caps.has_aot_hooks && !caps.has_debug && !caps.has_intl && !caps.has_full && !caps.has_nano);
    REQUIRE(caps.has_compiler == compiler && !caps.has_jit && caps.has_t1);
    REQUIRE(negu_engine_new(&config, &engine) == NEGU_OK);
    REQUIRE(negu_module_load_nbc(engine, bytes, len - 1, &module) == NEGU_ERR_VERIFY);
    REQUIRE(negu_module_load_nbc(engine, bytes, len, &module) == NEGU_OK);
    for (int session = 0; session < 2; session++) {
        REQUIRE(negu_context_new(engine, &ctx) == NEGU_OK);
        NeguContextCapabilities actual = {0};
        actual.struct_size = sizeof actual;
        REQUIRE(negu_context_capabilities(ctx, &actual) == NEGU_OK);
        REQUIRE(actual.profile == NEGU_PROFILE_CORE && actual.execution_tier == NEGU_TIER_T1);
        REQUIRE(actual.modern_stdlib && !actual.has_clock && !actual.has_random);
        REQUIRE(actual.has_compiler_eval == compiler);
        REQUIRE(negu_register_native(ctx, "hostValue", 0, host_value, NULL, NULL) == NEGU_OK);
        NeguInstalledProgram program;
        NeguValue value;
        REQUIRE(negu_module_install(ctx, module, &program) == NEGU_OK);
        for (int n = 1; n <= 2 - session; n++) {
            size_t jobs;
            REQUIRE(negu_program_invoke(ctx, program, &value) == NEGU_OK);
            REQUIRE(equals(value, 21 * n));
            NeguBuffer text = {0};
            const uint8_t expected[] = {'A', 0, 0xf0, 0x9f, 0x98, 0x80};
            REQUIRE(negu_global_get(ctx, "text", &value) == NEGU_OK);
            REQUIRE(negu_value_to_string(ctx, value, &text) == NEGU_OK);
            bool matches = text.len == sizeof expected && !memcmp(text.data, expected, sizeof expected);
            negu_free_buffer(text);
            REQUIRE(matches);
            REQUIRE(negu_global_get(ctx, "settled", &value) == NEGU_OK && equals(value, 0));
            REQUIRE(negu_pending_jobs(ctx, &jobs) == NEGU_OK && jobs > 0);
            REQUIRE(negu_poll_jobs(ctx, 16, &jobs) == NEGU_OK && jobs > 0);
            REQUIRE(negu_pending_jobs(ctx, &jobs) == NEGU_OK && jobs == 0);
            REQUIRE(negu_global_get(ctx, "settled", &value) == NEGU_OK && equals(value, 21));
        }
        REQUIRE(negu_program_uninstall(ctx, program) == NEGU_OK);
        REQUIRE(negu_program_invoke(ctx, program, &value) == NEGU_ERR_INVALID_PROGRAM);
        NeguInstalledProgram replacement;
        REQUIRE(negu_module_install(ctx, module, &replacement) == NEGU_OK);
        REQUIRE(negu_program_invoke(ctx, program, &value) == NEGU_ERR_INVALID_PROGRAM);
        REQUIRE(negu_program_uninstall(ctx, replacement) == NEGU_OK);
        NeguStatus released = negu_context_free(ctx);
        ctx = NULL;
        REQUIRE(released == NEGU_OK);
    }
done:
    if (ctx) negu_context_free(ctx);
    if (module) negu_module_free(module);
    if (engine) negu_engine_free(engine);
    return failure;
}

#ifdef NEGU_CONTROL_MAIN
int main(int argc, char **argv) {
    if (argc != 3 || (strcmp(argv[2], "compiler") && strcmp(argv[2], "runtime"))) return 2;
    FILE *file = fopen(argv[1], "rb");
    if (!file) return 2;
    uint8_t *bytes = malloc(65536);
    size_t len = bytes ? fread(bytes, 1, 65536, file) : 0;
    int valid = len && feof(file) && !ferror(file);
    fclose(file);
    int failure = valid ? negu_control(bytes, len, !strcmp(argv[2], "compiler")) : -1;
    free(bytes);
    if (failure) fprintf(stderr, "Control fallido en control.c, línea %d\n", failure);
    else puts("Negu Core T1: 21, 42, 21. Microtareas y cierre correctos.");
    return failure != 0;
}
#endif
