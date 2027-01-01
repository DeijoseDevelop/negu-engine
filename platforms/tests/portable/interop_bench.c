/* Medición reproducible de operaciones de interoperabilidad ABI 1.3.
 * Requiere variante compiler para instalar los auxiliares JS actuales.
 * Salida CSV: operacion,muestra,iteraciones,ns_totales,bytes_por_iteracion */
#define _POSIX_C_SOURCE 200809L
#include "negu.h"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "BENCH_FALLO %s:%d: %s\n", __FILE__, __LINE__, #expr); exit(1); } } while (0)

#define SAMPLES 30

static double now_ns(void) {
    struct timespec ts;
    CHECK(clock_gettime(CLOCK_MONOTONIC, &ts) == 0);
    return (double)ts.tv_sec * 1e9 + (double)ts.tv_nsec;
}

static void row(const char *op, int sample, size_t iters, double ns, size_t bytes) {
    printf("%s,%d,%zu,%.0f,%zu\n", op, sample, iters, ns, bytes);
}

static NeguValue get_str(NeguContext *ctx, const char *s, size_t len) {
    NeguValue v = negu_value_undefined();
    CHECK(negu_value_string(ctx, s, len, &v) == NEGU_OK);
    return v;
}

static NeguModule *load_module(NeguEngine *engine, const char *dir) {
    char path[1024];
    snprintf(path, sizeof path, "%s/interop.nbc", dir);
    FILE *file = fopen(path, "rb");
    CHECK(file != NULL);
    uint8_t *bytes = malloc(65536);
    CHECK(bytes != NULL);
    size_t len = fread(bytes, 1, 65536, file);
    CHECK(len > 0 && feof(file) && !ferror(file));
    fclose(file);
    NeguModule *module = NULL;
    CHECK(negu_module_load_nbc(engine, bytes, len, &module) == NEGU_OK);
    free(bytes);
    return module;
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 50000000u;
    NeguEngine *engine = NULL;
    CHECK(negu_engine_new(&cfg, &engine) == NEGU_OK);
    NeguContext *ctx = NULL;
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    NeguModule *module = load_module(engine, argv[1]);
    NeguValue surface = negu_value_undefined();
    CHECK(negu_run_module(ctx, module, &surface) == NEGU_OK);

    const char *helpers =
        "globalThis.benchGetNested = function(o){ return o.nested.value; };"
        "globalThis.benchGetOne = function(o){ return o.nested; };"
        "globalThis.benchSetNested = function(o,v){ o.nested.value = v; };"
        "globalThis.benchArrayGet = function(a,i){ return a[i]; };"
        "globalThis.benchCallMethod = function(o){ return o.bump(1); };";
    NeguValue ignored = negu_value_undefined();
    CHECK(negu_eval(ctx, helpers, strlen(helpers), &ignored) == NEGU_OK);

    size_t scope = 0;
    CHECK(negu_root_scope_open(ctx, &scope) == NEGU_OK);
    CHECK(negu_root_push(ctx, surface) == NEGU_OK);

    NeguValue nested = negu_value_undefined();
    NeguValue key_nested = get_str(ctx, "nested", 6);
    NeguValue key_value = get_str(ctx, "value", 5);
    CHECK(negu_root_push(ctx, key_nested) == NEGU_OK);
    CHECK(negu_root_push(ctx, key_value) == NEGU_OK);
    CHECK(negu_object_get(ctx, surface, key_nested, &nested) == NEGU_OK);
    CHECK(negu_root_push(ctx, nested) == NEGU_OK);

    NeguValue helper_get = negu_value_undefined();
    CHECK(negu_global_get(ctx, "benchGetNested", &helper_get) == NEGU_OK);
    CHECK(negu_root_push(ctx, helper_get) == NEGU_OK);
    NeguValue helper_one = negu_value_undefined();
    CHECK(negu_global_get(ctx, "benchGetOne", &helper_one) == NEGU_OK);
    CHECK(negu_root_push(ctx, helper_one) == NEGU_OK);
    NeguValue helper_set = negu_value_undefined();
    CHECK(negu_global_get(ctx, "benchSetNested", &helper_set) == NEGU_OK);
    CHECK(negu_root_push(ctx, helper_set) == NEGU_OK);
    NeguValue helper_array = negu_value_undefined();
    CHECK(negu_global_get(ctx, "benchArrayGet", &helper_array) == NEGU_OK);
    CHECK(negu_root_push(ctx, helper_array) == NEGU_OK);
    NeguValue helper_method = negu_value_undefined();
    CHECK(negu_global_get(ctx, "benchCallMethod", &helper_method) == NEGU_OK);
    CHECK(negu_root_push(ctx, helper_method) == NEGU_OK);

    NeguPropertyId id_nested = {0};
    NeguPropertyId id_value = {0};
    CHECK(negu_property_id_new(ctx, key_nested, &id_nested) == NEGU_OK);
    CHECK(negu_property_id_new(ctx, key_value, &id_value) == NEGU_OK);

    NeguValue list = negu_value_undefined();
    NeguValue key_list = get_str(ctx, "list", 4);
    CHECK(negu_root_push(ctx, key_list) == NEGU_OK);
    CHECK(negu_object_get(ctx, surface, key_list, &list) == NEGU_OK);
    CHECK(negu_root_push(ctx, list) == NEGU_OK);
    NeguValue elem;
    bool present = false;

    const size_t iters = 5000;
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue out = negu_value_undefined();
            CHECK(negu_call(ctx, helper_get, negu_value_undefined(), &surface, 1, &out) == NEGU_OK);
        }
        row("get_nested_helper", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue n = negu_value_undefined();
            NeguValue out = negu_value_undefined();
            CHECK(negu_object_get_id(ctx, surface, id_nested, &n) == NEGU_OK);
            CHECK(negu_object_get_id(ctx, n, id_value, &out) == NEGU_OK);
        }
        row("get_nested_property_id", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue n = negu_value_undefined();
            NeguValue out = negu_value_undefined();
            CHECK(negu_object_get(ctx, surface, key_nested, &n) == NEGU_OK);
            CHECK(negu_object_get(ctx, n, key_value, &out) == NEGU_OK);
        }
        row("get_nested_string", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue out = negu_value_undefined();
            CHECK(negu_call(ctx, helper_one, negu_value_undefined(), &surface, 1, &out) == NEGU_OK);
        }
        row("get_one_helper", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue out = negu_value_undefined();
            CHECK(negu_object_get_id(ctx, surface, id_nested, &out) == NEGU_OK);
        }
        row("get_one_property_id", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue out = negu_value_undefined();
            CHECK(negu_object_get(ctx, surface, key_nested, &out) == NEGU_OK);
        }
        row("get_one_string", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        NeguValue v = negu_value_int32((int32_t)(s + 1));
        for (size_t i = 0; i < iters; i++) {
            CHECK(negu_call(ctx, helper_set, negu_value_undefined(), (NeguValue[]){surface, v}, 2,
                            &ignored) == NEGU_OK);
        }
        row("set_nested_helper", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue n = negu_value_undefined();
            CHECK(negu_object_get_id(ctx, surface, id_nested, &n) == NEGU_OK);
            CHECK(negu_object_set_id(ctx, n, id_value, negu_value_int32(41)) == NEGU_OK);
        }
        row("set_nested_property_id", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue idx = negu_value_int32(1);
            CHECK(negu_call(ctx, helper_array, negu_value_undefined(),
                            (NeguValue[]){list, idx}, 2, &ignored) == NEGU_OK);
        }
        row("array_get_helper", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            CHECK(negu_array_get(ctx, list, 1, &elem, &present) == NEGU_OK);
        }
        row("array_get_direct", s, iters, now_ns() - t0, 0);
    }
    NeguValue key_bump = get_str(ctx, "bump", 4);
    CHECK(negu_root_push(ctx, key_bump) == NEGU_OK);
    NeguValue bump = negu_value_undefined();
    CHECK(negu_object_get(ctx, surface, key_bump, &bump) == NEGU_OK);
    CHECK(negu_root_push(ctx, bump) == NEGU_OK);
    NeguRef bump_ref = {0};
    CHECK(negu_ref_new(ctx, bump, &bump_ref) == NEGU_OK);
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue o = negu_value_undefined();
            CHECK(negu_call(ctx, helper_method, negu_value_undefined(), &surface, 1, &o) == NEGU_OK);
        }
        row("call_method_helper", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue arg = negu_value_int32(1);
            NeguValue o = negu_value_undefined();
            CHECK(negu_call_method(ctx, surface, key_bump, &arg, 1, &o) == NEGU_OK);
        }
        row("call_method_direct", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue f = negu_value_undefined();
            CHECK(negu_ref_get(ctx, bump_ref, &f) == NEGU_OK);
            NeguValue arg = negu_value_int32(1);
            NeguValue o = negu_value_undefined();
            CHECK(negu_call(ctx, f, surface, &arg, 1, &o) == NEGU_OK);
        }
        row("call_ref_function", s, iters, now_ns() - t0, 0);
    }
    for (int s = 0; s < SAMPLES; s++) {
        double t0 = now_ns();
        for (size_t i = 0; i < iters; i++) {
            NeguValue o = negu_value_undefined();
            CHECK(negu_ref_get(ctx, bump_ref, &o) == NEGU_OK);
        }
        row("ref_get", s, iters, now_ns() - t0, 0);
    }

    NeguValue buffer = negu_value_undefined();
    CHECK(negu_arraybuffer_new(ctx, 65536, &buffer) == NEGU_OK);
    CHECK(negu_root_push(ctx, buffer) == NEGU_OK);
    size_t buf_size = 0;
    CHECK(negu_arraybuffer_size(ctx, buffer, &buf_size) == NEGU_OK);
    uint8_t *src = calloc(buf_size, 1);
    uint8_t *dst = calloc(buf_size, 1);
    CHECK(src && dst);
    memset(src, 0x5A, buf_size);
    size_t sizes[] = {1, 64, 1024, 4096, 65536};
    for (size_t k = 0; k < sizeof sizes / sizeof sizes[0]; k++) {
        size_t size = sizes[k];
        if (size > buf_size) continue;
        size_t n = (4u * 1024u * 1024u) / size;
        if (n < 64) n = 64;
        if (n > 50000) n = 50000;
        for (int s = 0; s < SAMPLES; s++) {
            double t0 = now_ns();
            for (size_t i = 0; i < n; i++) {
                CHECK(negu_arraybuffer_read(ctx, buffer, 0, dst, size) == NEGU_OK);
            }
            double ns = now_ns() - t0;
            char name[64];
            snprintf(name, sizeof name, "buffer_read_%zu", size);
            row(name, s, n, ns, size);
        }
        for (int s = 0; s < SAMPLES; s++) {
            double t0 = now_ns();
            for (size_t i = 0; i < n; i++) {
                CHECK(negu_arraybuffer_write(ctx, buffer, 0, src, size) == NEGU_OK);
            }
            double ns = now_ns() - t0;
            char name[64];
            snprintf(name, sizeof name, "buffer_write_%zu", size);
            row(name, s, n, ns, size);
        }
    }
    free(src);
    free(dst);
    CHECK(negu_ref_free(ctx, bump_ref) == NEGU_OK);
    CHECK(negu_root_scope_close(ctx, scope) == NEGU_OK);

    /* Memoria incremental y tamaño de objetos representativos. */
    NeguHeapStats heap0 = {0}, heap1 = {0};
    heap0.struct_size = (uint32_t)sizeof heap0;
    heap1.struct_size = (uint32_t)sizeof heap1;
    CHECK(negu_context_heap_stats(ctx, &heap0) == NEGU_OK);
    NeguValue arr = negu_value_undefined();
    CHECK(negu_array_new(ctx, 1000, &arr) == NEGU_OK);
    CHECK(negu_context_heap_stats(ctx, &heap1) == NEGU_OK);
    printf("heap_array_1000_bytes,%zu\n", heap1.allocated_bytes >= heap0.allocated_bytes
        ? heap1.allocated_bytes - heap0.allocated_bytes : 0);

    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_module_free(module);
    negu_engine_free(engine);
    return 0;
}
