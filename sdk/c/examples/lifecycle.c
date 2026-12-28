/*
 * lifecycle.c — Ejemplo alineado SDK C11:
 * crear -> consultar capacidades -> compilar/cargar .nbc -> instalar y ejecutar
 * -> interrumpir desde hilo auxiliar -> recuperar -> desinstalar y destruir.
 */

#define _POSIX_C_SOURCE 200809L
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "negu.h"

#define CHECK(expr)                                                            \
    do {                                                                       \
        if (!(expr)) {                                                         \
            fprintf(stderr, "FALLO %s:%d: %s\n", __FILE__, __LINE__, #expr);   \
            exit(1);                                                           \
        }                                                                      \
    } while (0)

static void *stop_after_delay(void *raw) {
    struct timespec ts = {0, 20000000L};
    nanosleep(&ts, NULL);
    negu_interrupt((const NeguInterruptHandle *)raw);
    return NULL;
}

int main(void) {
    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 50000000u;
    NeguEngine *engine = NULL;
    CHECK(negu_engine_new(&cfg, &engine) == NEGU_OK);

    NeguContext *ctx = NULL;
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);

    uint32_t abi = negu_abi_version();
    bool has_abi_12 = ((abi >> 24) > 1u) ||
                      (((abi >> 24) == 1u) && (((abi >> 16) & 0xffu) >= 2u));
#if NEGU_ABI_VERSION >= ((1u << 24) | (2u << 16))
    if (has_abi_12) {
        NeguCompiledCapabilities cc = {0};
        cc.struct_size = (uint32_t)sizeof(cc);
        CHECK(negu_compiled_capabilities(&cc) == NEGU_OK);
        NeguContextCapabilities ctxc = {0};
        ctxc.struct_size = (uint32_t)sizeof(ctxc);
        CHECK(negu_context_capabilities(ctx, &ctxc) == NEGU_OK);
        CHECK(ctxc.instruction_budget == cfg.instruction_budget);
    }
#endif

    const char *src = "globalThis.total = (globalThis.total || 0) + 21; globalThis.total;";
    NeguBuffer nbc = {0};
    CHECK(negu_compile_nbc(engine, src, strlen(src), true, &nbc) == NEGU_OK);
    NeguModule *mod = NULL;
    CHECK(negu_module_load_nbc(engine, nbc.data, nbc.len, &mod) == NEGU_OK);
    negu_free_buffer(nbc);

    NeguValue val = negu_value_undefined();
    double num = 0.0;
#if NEGU_ABI_VERSION >= ((1u << 24) | (2u << 16))
    NeguInstalledProgram prog = {0};
    if (has_abi_12) {
        CHECK(negu_module_install(ctx, mod, &prog) == NEGU_OK);
        negu_module_free(mod);
        CHECK(negu_program_invoke(ctx, prog, &val) == NEGU_OK);
        CHECK(negu_program_invoke(ctx, prog, &val) == NEGU_OK);
    } else
#endif
    {
        CHECK(negu_run_module(ctx, mod, &val) == NEGU_OK);
        CHECK(negu_run_module(ctx, mod, &val) == NEGU_OK);
        negu_module_free(mod);
    }
    CHECK(negu_value_as_number(val, &num) == NEGU_OK && num == 42.0);

    NeguInterruptHandle *ih = NULL;
    CHECK(negu_interrupt_handle_new(ctx, &ih) == NEGU_OK);
    pthread_t th;
    CHECK(pthread_create(&th, NULL, stop_after_delay, ih) == 0);
    const char *spin = "try { while (true) {} } catch (e) { 1; }";
    CHECK(negu_eval(ctx, spin, strlen(spin), &val) == NEGU_ERR_INTERRUPTED);
    CHECK(pthread_join(th, NULL) == 0);
    negu_interrupt_clear(ih);
    negu_interrupt_handle_free(ih);

    const char *recover = "20 + 22;";
    CHECK(negu_eval(ctx, recover, strlen(recover), &val) == NEGU_OK);
    CHECK(negu_value_as_number(val, &num) == NEGU_OK && num == 42.0);

#if NEGU_ABI_VERSION >= ((1u << 24) | (2u << 16))
    if (has_abi_12) {
        CHECK(negu_program_uninstall(ctx, prog) == NEGU_OK);
    }
#endif
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);
    printf("c_lifecycle: ok (abi %u.%u.%u)\n",
           abi >> 24, (abi >> 16) & 0xffu, abi & 0xffffu);
    return 0;
}
