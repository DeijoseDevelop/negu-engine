/* Ejemplo C11 de interoperabilidad ABI 1.3: objeto, array, buffer, función y host object. */
#include "negu.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "FALLO %s:%d: %s\n", __FILE__, __LINE__, #expr); exit(1); \
} } while (0)

static NeguValue key(NeguContext *ctx, const char *name) {
    NeguValue k = negu_value_undefined();
    CHECK(negu_value_string(ctx, name, strlen(name), &k) == NEGU_OK);
    return k;
}

static NeguStatus host_get(NeguContext *ctx, void *data, NeguValue k, NeguValue *out) {
    (void)ctx;
    double n = 0;
    if (negu_value_as_number(k, &n) == NEGU_OK) return NEGU_ERR_NOT_FOUND;
    int *value = data;
    NeguBuffer text = {0};
    if (negu_value_to_string(ctx, k, &text) != NEGU_OK) return NEGU_ERR_TYPE;
    int match = text.len == 6 && memcmp(text.data, "answer", 6) == 0;
    negu_free_buffer(text);
    if (!match) return NEGU_ERR_NOT_FOUND;
    *out = negu_value_int32(*value);
    return NEGU_OK;
}

static NeguStatus host_set(NeguContext *ctx, void *data, NeguValue k, NeguValue val) {
    int *value = data;
    NeguBuffer text = {0};
    if (negu_value_to_string(ctx, k, &text) != NEGU_OK) return NEGU_ERR_TYPE;
    int match = text.len == 6 && memcmp(text.data, "answer", 6) == 0;
    negu_free_buffer(text);
    if (!match) return NEGU_ERR_NOT_FOUND;
    double n = 0;
    if (negu_value_as_number(val, &n) != NEGU_OK) return NEGU_ERR_TYPE;
    *value = (int)n;
    return NEGU_OK;
}

int main(void) {
    const char *source =
        "var buffer = new ArrayBuffer(16);"
        "var view = new Uint8Array(buffer, 4, 8);"
        "var ex = { nested: { value: 1 }, list: [1, 2], buffer: buffer, view: view,"
        "  bump: function (d) { return this === ex ? this.nested.value + d : -999; } };"
        "globalThis.ex = ex; ex;";
    NeguEngineConfig cfg = negu_config_default();
    cfg.instruction_budget = 20000000u;
    NeguEngine *engine = NULL;
    NeguContext *ctx = NULL;
    CHECK(negu_engine_new(&cfg, &engine) == NEGU_OK);
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    NeguBuffer nbc = {0};
    CHECK(negu_compile_nbc(engine, source, strlen(source), true, &nbc) == NEGU_OK);
    NeguModule *module = NULL;
    CHECK(negu_module_load_nbc(engine, nbc.data, nbc.len, &module) == NEGU_OK);
    negu_free_buffer(nbc);
    NeguValue ex = negu_value_undefined();
    CHECK(negu_run_module(ctx, module, &ex) == NEGU_OK);
    negu_module_free(module);
    size_t scope;
    CHECK(negu_root_scope_open(ctx, &scope) == NEGU_OK);
    CHECK(negu_root_push(ctx, ex) == NEGU_OK);

    NeguValue nested = negu_value_undefined();
    CHECK(negu_object_get(ctx, ex, key(ctx, "nested"), &nested) == NEGU_OK);
    CHECK(negu_object_set(ctx, nested, key(ctx, "value"), negu_value_int32(41)) == NEGU_OK);
    NeguValue list = negu_value_undefined();
    CHECK(negu_object_get(ctx, ex, key(ctx, "list"), &list) == NEGU_OK);
    size_t length = 0;
    CHECK(negu_array_push(ctx, list, negu_value_int32(3), &length) == NEGU_OK && length == 3);
    NeguValue buffer = negu_value_undefined();
    CHECK(negu_object_get(ctx, ex, key(ctx, "buffer"), &buffer) == NEGU_OK);
    const uint8_t bytes[3] = {1, 2, 3};
    CHECK(negu_arraybuffer_write(ctx, buffer, 6, bytes, 3) == NEGU_OK);
    uint8_t back[3] = {0};
    CHECK(negu_arraybuffer_read(ctx, buffer, 6, back, 3) == NEGU_OK);
    CHECK(memcmp(bytes, back, 3) == 0);
    NeguValue view = negu_value_undefined();
    CHECK(negu_object_get(ctx, ex, key(ctx, "view"), &view) == NEGU_OK);
    NeguTypedArrayInfo info = {0};
    info.struct_size = (uint32_t)sizeof info;
    CHECK(negu_typedarray_info(ctx, view, &info) == NEGU_OK);
    CHECK(info.kind == NEGU_TYPED_ARRAY_UINT8 && info.byte_offset == 4 && info.length == 8);
    NeguValue arg = negu_value_int32(1);
    NeguValue result = negu_value_undefined();
    CHECK(negu_call_method(ctx, ex, key(ctx, "bump"), &arg, 1, &result) == NEGU_OK);
    double answer = 0;
    CHECK(negu_value_as_number(result, &answer) == NEGU_OK && answer == 42.0);

    int native_answer = 21;
    NeguHostObjectOps ops = {0};
    ops.struct_size = (uint32_t)sizeof ops;
    ops.get = host_get;
    ops.set = host_set;
    NeguValue host = negu_value_undefined();
    CHECK(negu_host_object_new(ctx, 42, &native_answer, &ops, &host) == NEGU_OK);
    CHECK(negu_global_set(ctx, "hostObject", host) == NEGU_OK);
    void *data = NULL;
    CHECK(negu_host_object_get_data(ctx, host, 42, &data) == NEGU_OK && data == &native_answer);

    CHECK(negu_root_scope_close(ctx, scope) == NEGU_OK);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);
    printf("interop c11: 42\n");
    return 0;
}
