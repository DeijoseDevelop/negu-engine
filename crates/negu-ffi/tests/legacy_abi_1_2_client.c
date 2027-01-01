/* Cliente independiente con la cabecera congelada de la ABI 1.2.0 (sin negu.h v1.3).
 * Verifica que una biblioteca candidata 1.3 conserva símbolos, layouts y comportamiento. */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "LEGACY12_FALLO %s:%d: %s\n", __FILE__, __LINE__, #expr); \
    exit(1); } } while (0)

typedef struct NeguEngine NeguEngine;
typedef struct NeguContext NeguContext;
typedef struct NeguModule NeguModule;
typedef struct NeguInterruptHandle NeguInterruptHandle;
typedef struct NeguValue { uint64_t bits; } NeguValue;
typedef struct NeguBuffer { uint8_t *data; size_t len; size_t cap; } NeguBuffer;

typedef struct NeguEngineConfig {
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
} NeguEngineConfig;

typedef struct NeguCompiledCapabilities {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t default_profile;
    uint32_t fixed_heap_status;
    bool has_compiler, has_nano, has_full, has_debug, has_intl;
    bool has_fixed_handles, has_aot_hooks, has_t1, has_jit;
    uint8_t reserved[7];
} NeguCompiledCapabilities;

typedef struct NeguContextCapabilities {
    uint32_t struct_size;
    uint32_t profile;
    uint32_t execution_tier;
    uint32_t fixed_heap_status;
    bool modern_stdlib;
    bool has_compiler_eval;
    bool has_modules;
    bool has_intl;
    bool has_debug_hook;
    bool has_observer;
    bool has_clock;
    bool has_random;
    size_t instruction_budget;
    size_t last_budget_left;
    size_t ic_budget_bytes;
    size_t heap_limit_bytes;
    size_t stack_limit;
    size_t max_jobs;
    size_t max_modules;
    size_t installed_programs;
} NeguContextCapabilities;

typedef struct NeguInstalledProgram {
    uint64_t context_id;
    uint32_t slot;
    uint32_t generation;
} NeguInstalledProgram;

typedef struct NeguErrorInfo {
    uint32_t struct_size;
    uint32_t status;
    uint32_t kind;
    uint32_t resumable;
    NeguBuffer message;
} NeguErrorInfo;

typedef int (*NeguNativeFn)(NeguContext *, NeguValue, const NeguValue *, size_t, void *, NeguValue *);
typedef void (*NeguFinalizerFn)(void *);

extern uint32_t negu_abi_version(void);
extern NeguEngineConfig negu_config_default(void);
extern int negu_engine_new(const NeguEngineConfig *, NeguEngine **);
extern void negu_engine_free(NeguEngine *);
extern int negu_compile_nbc(const NeguEngine *, const char *, size_t, bool, NeguBuffer *);
extern void negu_free_buffer(NeguBuffer);
extern int negu_module_load_nbc(const NeguEngine *, const uint8_t *, size_t, NeguModule **);
extern void negu_module_free(NeguModule *);
extern int negu_module_ref_count(const NeguModule *, size_t *);
extern int negu_context_new(const NeguEngine *, NeguContext **);
extern int negu_context_free(NeguContext *);
extern int negu_compiled_capabilities(NeguCompiledCapabilities *);
extern int negu_context_capabilities(const NeguContext *, NeguContextCapabilities *);
extern int negu_module_install(NeguContext *, const NeguModule *, NeguInstalledProgram *);
extern int negu_program_invoke(NeguContext *, NeguInstalledProgram, NeguValue *);
extern int negu_program_uninstall(NeguContext *, NeguInstalledProgram);
extern int negu_context_last_error_info(const NeguContext *, NeguErrorInfo *);
extern int negu_context_clear_error(NeguContext *);
extern int negu_value_as_number(NeguValue, double *);
extern int negu_register_native(NeguContext *, const char *, uint8_t, NeguNativeFn, void *, NeguFinalizerFn);
extern int negu_eval(NeguContext *, const char *, size_t, NeguValue *);

extern NeguValue negu_value_undefined(void);

static int fin_count = 0;
static void fin(void *data) { (void)data; fin_count++; }

static int cb(NeguContext *ctx, NeguValue self, const NeguValue *args, size_t argc,
              void *data, NeguValue *out) {
    (void)ctx; (void)self; (void)args; (void)argc;
    CHECK(*(int *)data == 7);
    *out = negu_value_undefined();
    return 0;
}

int main(void) {
    _Static_assert(sizeof(NeguInstalledProgram) == 16, "installed program");
    _Static_assert(sizeof(NeguErrorInfo) == 40, "error info");
    _Static_assert(sizeof(NeguCompiledCapabilities) == 32, "caps");
    _Static_assert(sizeof(NeguContextCapabilities) == 88, "context caps");
    uint32_t ver = negu_abi_version();
    CHECK((ver >> 24) == 1u);
    uint32_t minor = (ver >> 16) & 0xffu;
    CHECK(minor >= 2u);

    NeguCompiledCapabilities cc = {0};
    cc.struct_size = (uint32_t)sizeof cc;
    CHECK(negu_compiled_capabilities(&cc) == 0);
    CHECK(cc.abi_version == ver);
    CHECK(cc.default_profile == 1u && cc.has_t1 && !cc.has_jit);

    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 20000000u;
    NeguEngine *engine = NULL;
    CHECK(negu_engine_new(&cfg, &engine) == 0);
    NeguContext *ctx = NULL;
    CHECK(negu_context_new(engine, &ctx) == 0);
    NeguContextCapabilities ctxc = {0};
    ctxc.struct_size = (uint32_t)sizeof ctxc;
    CHECK(negu_context_capabilities(ctx, &ctxc) == 0);
    CHECK(ctxc.profile == 1u && ctxc.execution_tier == 1u);
    CHECK(ctxc.modern_stdlib && ctxc.has_modules);

    int marker = 7;
    CHECK(negu_register_native(ctx, "marker", 0, cb, &marker, fin) == 0);
    const char *src = "globalThis.n = (globalThis.n || 0) + 21; globalThis.n;";
    NeguBuffer nbc = {0};
    CHECK(negu_compile_nbc(engine, src, strlen(src), true, &nbc) == 0);
    NeguModule *mod = NULL;
    CHECK(negu_module_load_nbc(engine, nbc.data, nbc.len, &mod) == 0);
    negu_free_buffer(nbc);
    size_t refs = 0;
    CHECK(negu_module_ref_count(mod, &refs) == 0 && refs == 1);

    NeguInstalledProgram prog = {0};
    CHECK(negu_module_install(ctx, mod, &prog) == 0);
    negu_module_free(mod);
    NeguValue out;
    double n = 0;
    CHECK(negu_program_invoke(ctx, prog, &out) == 0);
    CHECK(negu_value_as_number(out, &n) == 0 && n == 21.0);
    CHECK(negu_program_invoke(ctx, prog, &out) == 0);
    CHECK(negu_value_as_number(out, &n) == 0 && n == 42.0);
    CHECK(negu_program_uninstall(ctx, prog) == 0);
    CHECK(negu_program_invoke(ctx, prog, &out) == 16); /* NEGU_ERR_INVALID_PROGRAM */
    NeguErrorInfo info = {0};
    info.struct_size = (uint32_t)sizeof info;
    CHECK(negu_context_last_error_info(ctx, &info) == 0);
    CHECK(info.status == 16u && info.kind == 7u && info.message.len > 0);
    negu_free_buffer(info.message);
    CHECK(negu_context_clear_error(ctx) == 0);

    const char *call = "marker();";
    CHECK(negu_eval(ctx, call, strlen(call), &out) == 0);
    CHECK(negu_context_free(ctx) == 0 && fin_count == 1);
    negu_engine_free(engine);
    printf("legacy_1_2_client: ok (abi %u.%u)\n", ver >> 24, minor);
    return 0;
}
