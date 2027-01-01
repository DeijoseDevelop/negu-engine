/* Consumidor C11 externo de la ABI 1.3: ida y vuelta, objetos, arrays, buffers,
 * funciones, referencias, host objects y casos negativos. */
#define _POSIX_C_SOURCE 200809L
#include "negu.h"
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "INTEROP_FALLO %s:%d: %s\n", __FILE__, __LINE__, #expr); \
    exit(1); } } while (0)

typedef struct HostData {
    int value;
    int finalized;
    int collect_in_get;
} HostData;

static int g_host_finalized = 0;
static int g_fn_finalized = 0;
static int g_collect_calls = 0;
static int g_fail_finalized = 0;

static void fail_finalizer(void *data) {
    (void)data;
    g_fail_finalized++;
}

static NeguStatus host_collect_cb(NeguContext *ctx, NeguValue self, const NeguValue *args,
                                  size_t argc, void *data, NeguValue *out) {
    (void)self; (void)args; (void)argc; (void)data;
    g_collect_calls++;
    size_t reclaimed = 0;
    *out = negu_value_undefined();
    return negu_gc_collect(ctx, &reclaimed);
}

static NeguStatus host_add_cb(NeguContext *ctx, NeguValue self, const NeguValue *args,
                              size_t argc, void *data, NeguValue *out) {
    (void)self; (void)data;
    CHECK(ctx != NULL);
    if (argc != 2) return NEGU_ERR_INVALID_ARG;
    double a = 0, b = 0;
    if (negu_value_as_number(args[0], &a) != NEGU_OK) return NEGU_ERR_TYPE;
    if (negu_value_as_number(args[1], &b) != NEGU_OK) return NEGU_ERR_TYPE;
    *out = negu_value_number(a + b);
    return NEGU_OK;
}

static void host_add_finalizer(void *data) {
    (void)data;
    g_fn_finalized++;
}

static NeguStatus host_plus_one_cb(NeguContext *ctx, NeguValue self, const NeguValue *args,
                                   size_t argc, void *data, NeguValue *out) {
    (void)ctx; (void)self; (void)args; (void)argc;
    HostData *d = (HostData *)data;
    *out = negu_value_int32(d->value + 1);
    return NEGU_OK;
}

static NeguStatus host_get(NeguContext *ctx, void *data, NeguValue key, NeguValue *out) {
    HostData *d = (HostData *)data;
    NeguBuffer buf = {0};
    NeguStatus st = negu_value_to_string(ctx, key, &buf);
    if (st) return st;
    int match = buf.len == 6 && memcmp(buf.data, "answer", 6) == 0;
    negu_free_buffer(buf);
    if (!match) return NEGU_ERR_NOT_FOUND;
    if (d->collect_in_get) {
        size_t reclaimed = 0;
        NeguStatus st = negu_gc_collect(ctx, &reclaimed);
        if (st) return st;
    }
    *out = negu_value_int32(d->value);
    return NEGU_OK;
}

static NeguStatus host_set(NeguContext *ctx, void *data, NeguValue key, NeguValue value) {
    HostData *d = (HostData *)data;
    NeguBuffer buf = {0};
    NeguStatus st = negu_value_to_string(ctx, key, &buf);
    if (st) return st;
    int match = buf.len == 6 && memcmp(buf.data, "answer", 6) == 0;
    negu_free_buffer(buf);
    if (!match) return NEGU_ERR_NOT_FOUND;
    double n = 0;
    if (negu_value_as_number(value, &n) != NEGU_OK) return NEGU_ERR_TYPE;
    d->value = (int)n;
    return NEGU_OK;
}

static NeguStatus host_keys(NeguContext *ctx, void *data, uint32_t flags, NeguValue *out) {
    (void)data; (void)flags;
    size_t scope = 0;
    NeguStatus st = negu_root_scope_open(ctx, &scope);
    if (st) return st;
    st = negu_array_new(ctx, 0, out);
    if (!st) st = negu_root_push(ctx, *out);
    NeguValue key = negu_value_undefined();
    if (!st) st = negu_value_string(ctx, "answer", 6, &key);
    if (!st) st = negu_root_push(ctx, key);
    size_t len = 0;
    if (!st) st = negu_array_push(ctx, *out, key, &len);
    (void)negu_root_scope_close(ctx, scope);
    return st;
}

static void host_finalizer(void *data) {
    HostData *d = (HostData *)data;
    d->finalized++;
    g_host_finalized++;
}

static NeguValue make_key(NeguContext *ctx, const char *s) {
    NeguValue key = negu_value_undefined();
    CHECK(negu_value_string(ctx, s, strlen(s), &key) == NEGU_OK);
    return key;
}

static NeguValue make_key_len(NeguContext *ctx, const char *s, size_t len) {
    NeguValue key = negu_value_undefined();
    CHECK(negu_value_string(ctx, s, len, &key) == NEGU_OK);
    return key;
}

static void expect_number(NeguContext *ctx, NeguValue v, double expected) {
    (void)ctx;
    double n = 0;
    CHECK(negu_value_as_number(v, &n) == NEGU_OK);
    CHECK(n == expected);
}

static NeguValue get_prop(NeguContext *ctx, NeguValue obj, const char *name) {
    NeguValue out = negu_value_undefined();
    NeguValue key = make_key(ctx, name);
    CHECK(negu_object_get(ctx, obj, key, &out) == NEGU_OK);
    return out;
}

static void set_prop(NeguContext *ctx, NeguValue obj, const char *name, NeguValue v) {
    NeguValue key = make_key(ctx, name);
    CHECK(negu_object_set(ctx, obj, key, v) == NEGU_OK);
}

static int keys_contain(NeguContext *ctx, NeguValue array, const char *name) {
    size_t len = 0;
    CHECK(negu_array_length(ctx, array, &len) == NEGU_OK);
    for (size_t i = 0; i < len; i++) {
        NeguValue key;
        bool present = false;
        CHECK(negu_array_get(ctx, array, i, &key, &present) == NEGU_OK);
        if (!present) continue;
        NeguBuffer buf = {0};
        CHECK(negu_value_to_string(ctx, key, &buf) == NEGU_OK);
        int match = buf.len == strlen(name) && memcmp(buf.data, name, buf.len) == 0;
        negu_free_buffer(buf);
        if (match) return 1;
    }
    return 0;
}

static NeguModule *load_module(NeguEngine *engine, const char *dir, const char *name) {
    char path[1024];
    snprintf(path, sizeof path, "%s/%s", dir, name);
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

static void expect_exception(NeguContext *ctx, const char *needle) {
    NeguErrorInfo info = {0};
    info.struct_size = (uint32_t)sizeof info;
    CHECK(negu_context_last_error_info(ctx, &info) == NEGU_OK);
    CHECK(info.status == NEGU_ERR_EXCEPTION);
    CHECK(info.kind == NEGU_ERROR_KIND_EXCEPTION);
    CHECK(info.message.data != NULL);
    CHECK(strstr((const char *)info.message.data, needle) != NULL);
    negu_free_buffer(info.message);
    CHECK(negu_context_clear_error(ctx) == NEGU_OK);
}

typedef struct WrongRefJob {
    NeguContext *ctx;
    NeguRef ref;
    int status;
} WrongRefJob;

static void *wrong_ref_thread(void *raw) {
    WrongRefJob *job = (WrongRefJob *)raw;
    NeguValue out;
    job->status = (int)negu_ref_get(job->ctx, job->ref, &out);
    return NULL;
}

static void test_interop(NeguEngine *engine, NeguModule *module) {
    g_host_finalized = 0;
    g_fn_finalized = 0;
    g_collect_calls = 0;
    g_fail_finalized = 0;
    NeguContext *ctx = NULL;
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    NeguValue surface = negu_value_undefined();
    CHECK(negu_run_module(ctx, module, &surface) == NEGU_OK);
    CHECK(negu_value_kind(surface) == NEGU_VAL_OBJECT);

    NeguRef surface_ref = {0};
    CHECK(negu_ref_new(ctx, surface, &surface_ref) == NEGU_OK);
    CHECK(surface_ref.context_id != 0);

    NeguValue nested = get_prop(ctx, surface, "nested");
    CHECK(negu_value_kind(nested) == NEGU_VAL_OBJECT);
    NeguValue nested_value = get_prop(ctx, nested, "value");
    expect_number(ctx, nested_value, 1);
    set_prop(ctx, nested, "value", negu_value_int32(41));
    nested_value = get_prop(ctx, nested, "value");
    expect_number(ctx, nested_value, 41);

    NeguValue list = get_prop(ctx, surface, "list");
    size_t len = 0;
    CHECK(negu_array_length(ctx, list, &len) == NEGU_OK && len == 3);
    NeguValue elem;
    bool present = false;
    CHECK(negu_array_get(ctx, list, 1, &elem, &present) == NEGU_OK && present);
    expect_number(ctx, elem, 20);
    CHECK(negu_array_set(ctx, list, 1, negu_value_int32(20)) == NEGU_OK);
    CHECK(negu_array_push(ctx, list, negu_value_int32(40), &len) == NEGU_OK && len == 4);
    CHECK(negu_array_get(ctx, list, 3, &elem, &present) == NEGU_OK && present);
    expect_number(ctx, elem, 40);
    CHECK(negu_array_get(ctx, list, 4, &elem, &present) == NEGU_OK && !present);
    CHECK(negu_value_kind(elem) == NEGU_VAL_UNDEFINED);

    /* Holes vs undefined */
    NeguValue hole_array = negu_value_undefined();
    CHECK(negu_array_new(ctx, 3, &hole_array) == NEGU_OK);
    CHECK(negu_array_length(ctx, hole_array, &len) == NEGU_OK && len == 3);
    CHECK(negu_array_get(ctx, hole_array, 0, &elem, &present) == NEGU_OK && !present);
    CHECK(negu_array_set(ctx, hole_array, 1, negu_value_undefined()) == NEGU_OK);
    CHECK(negu_array_get(ctx, hole_array, 1, &elem, &present) == NEGU_OK && present);
    CHECK(negu_value_kind(elem) == NEGU_VAL_UNDEFINED);

    NeguValue buffer = get_prop(ctx, surface, "buffer");
    NeguValue view = get_prop(ctx, surface, "view");
    size_t buffer_size = 0;
    CHECK(negu_arraybuffer_size(ctx, buffer, &buffer_size) == NEGU_OK && buffer_size == 24);
    NeguTypedArrayInfo info = {0};
    info.struct_size = (uint32_t)sizeof info;
    CHECK(negu_typedarray_info(ctx, view, &info) == NEGU_OK);
    CHECK(info.kind == NEGU_TYPED_ARRAY_UINT8);
    CHECK(info.byte_offset == 4 && info.byte_length == 12 && info.length == 12);
    CHECK(info.element_size == 1 && !info.detached);
    CHECK(info.buffer.bits == buffer.bits);
    NeguValue overlap = get_prop(ctx, surface, "overlap");
    NeguValue empty_view = get_prop(ctx, surface, "empty");
    NeguTypedArrayInfo oinfo = {0};
    oinfo.struct_size = (uint32_t)sizeof oinfo;
    CHECK(negu_typedarray_info(ctx, overlap, &oinfo) == NEGU_OK);
    CHECK(oinfo.kind == NEGU_TYPED_ARRAY_UINT8 && oinfo.byte_offset == 6 &&
          oinfo.byte_length == 6 && oinfo.length == 6);
    NeguTypedArrayInfo einfo = {0};
    einfo.struct_size = (uint32_t)sizeof einfo;
    CHECK(negu_typedarray_info(ctx, empty_view, &einfo) == NEGU_OK);
    CHECK(einfo.byte_offset == 4 && einfo.byte_length == 0 && einfo.length == 0);
    CHECK(negu_arraybuffer_read(ctx, buffer, 4, NULL, 0) == NEGU_OK);
    const uint8_t write_bytes[3] = {0x11, 0x22, 0x33};
    CHECK(negu_arraybuffer_write(ctx, buffer, 6, write_bytes, 3) == NEGU_OK);
    uint8_t read_bytes[3] = {0};
    CHECK(negu_arraybuffer_read(ctx, buffer, 6, read_bytes, 3) == NEGU_OK);
    CHECK(memcmp(read_bytes, write_bytes, 3) == 0);
    uint8_t outside[4] = {0};
    CHECK(negu_arraybuffer_read(ctx, buffer, 0, outside, 4) == NEGU_OK);
    for (int i = 0; i < 4; i++) CHECK(outside[i] == 0xEE);
    CHECK(negu_arraybuffer_read(ctx, buffer, 16, outside, 4) == NEGU_OK);
    for (int i = 0; i < 4; i++) CHECK(outside[i] == 0xEE);
    CHECK(negu_arraybuffer_read(ctx, buffer, 4, outside, 2) == NEGU_OK);
    CHECK(outside[0] == 0 && outside[1] == 0);
    CHECK(negu_arraybuffer_read(ctx, buffer, 22, outside, 4) == NEGU_ERR_OUT_OF_BOUNDS);
    CHECK(negu_arraybuffer_write(ctx, buffer, (size_t)-1, write_bytes, 2) == NEGU_ERR_OUT_OF_BOUNDS);
    uint8_t zero[8];
    memset(zero, 0x55, sizeof zero);
    NeguValue zero_buf = negu_value_undefined();
    CHECK(negu_arraybuffer_new(ctx, sizeof zero, &zero_buf) == NEGU_OK);
    CHECK(negu_arraybuffer_read(ctx, zero_buf, 0, zero, sizeof zero) == NEGU_OK);
    for (size_t i = 0; i < sizeof zero; i++) CHECK(zero[i] == 0);

    /* Función retenida a través de GC y receptor original. */
    NeguValue bump = get_prop(ctx, surface, "bump");
    bool callable = false;
    CHECK(negu_value_is_callable(ctx, bump, &callable) == NEGU_OK && callable);
    NeguRef bump_ref = {0};
    CHECK(negu_ref_new(ctx, bump, &bump_ref) == NEGU_OK);
    size_t reclaimed = 0;
    CHECK(negu_gc_collect(ctx, &reclaimed) == NEGU_OK);
    NeguValue surface_again = negu_value_undefined();
    CHECK(negu_ref_get(ctx, surface_ref, &surface_again) == NEGU_OK);
    NeguValue bump_again = negu_value_undefined();
    CHECK(negu_ref_get(ctx, bump_ref, &bump_again) == NEGU_OK);
    NeguValue arg = negu_value_int32(1);
    NeguValue result = negu_value_undefined();
    CHECK(negu_call(ctx, bump_again, surface_again, &arg, 1, &result) == NEGU_OK);
    expect_number(ctx, result, 42);
    NeguValue bump_key = make_key(ctx, "bump");
    CHECK(negu_call_method(ctx, surface_again, bump_key, &arg, 1, &result) == NEGU_OK);
    expect_number(ctx, result, 42);
    NeguValue check_fn = get_prop(ctx, surface_again, "selfCheck");
    NeguValue check_key = make_key(ctx, "selfCheck");
    CHECK(negu_call_method(ctx, surface_again, check_key, NULL, 0, &result) == NEGU_OK);
    expect_number(ctx, result, 1);
    (void)check_fn;

    /* Referencias: liberación, reutilización de ranura y liberación doble. */
    CHECK(negu_ref_free(ctx, bump_ref) == NEGU_OK);
    CHECK(negu_ref_get(ctx, bump_ref, &bump_again) == NEGU_ERR_STALE_REFERENCE);
    CHECK(negu_ref_free(ctx, bump_ref) == NEGU_ERR_STALE_REFERENCE);
    NeguRef reused = {0};
    CHECK(negu_ref_new(ctx, list, &reused) == NEGU_OK);
    CHECK(reused.slot == bump_ref.slot && reused.generation != bump_ref.generation);
    CHECK(negu_ref_get(ctx, bump_ref, &bump_again) == NEGU_ERR_STALE_REFERENCE);
    CHECK(negu_ref_get(ctx, reused, &bump_again) == NEGU_OK);
    CHECK(negu_ref_free(ctx, reused) == NEGU_OK);

    /* Thread y contexto incorrectos; contexto destruido antes de tocar memoria. */
    NeguContext *ctx2 = NULL;
    CHECK(negu_context_new(engine, &ctx2) == NEGU_OK);
    CHECK(negu_ref_get(ctx2, surface_ref, &surface_again) == NEGU_ERR_CONTEXT_MISMATCH);
    WrongRefJob job = {ctx, surface_ref, 0};
    pthread_t thread;
    CHECK(pthread_create(&thread, NULL, wrong_ref_thread, &job) == 0);
    CHECK(pthread_join(thread, NULL) == 0 && job.status == NEGU_ERR_WRONG_THREAD);
    NeguPropertyId cross_id = {0};
    {
        NeguContext *ctx_id = NULL;
        CHECK(negu_context_new(engine, &ctx_id) == NEGU_OK);
        CHECK(negu_property_id_new(ctx, make_key(ctx, "nested"), &cross_id) == NEGU_OK);
        NeguValue other_obj = negu_value_undefined();
        CHECK(negu_object_new(ctx_id, &other_obj) == NEGU_OK);
        CHECK(negu_object_get_id(ctx_id, other_obj, cross_id, &surface_again) == NEGU_ERR_CONTEXT_MISMATCH);
        CHECK(negu_context_free(ctx_id) == NEGU_OK);
    }
    NeguRef dying_ref = {0};
    NeguValue ctx2_obj = negu_value_undefined();
    CHECK(negu_object_new(ctx2, &ctx2_obj) == NEGU_OK);
    CHECK(negu_ref_new(ctx2, ctx2_obj, &dying_ref) == NEGU_OK);
    CHECK(negu_context_free(ctx2) == NEGU_OK);
    CHECK(negu_ref_get(ctx2, dying_ref, &surface_again) == NEGU_ERR_CONTEXT_DESTROYED);
    CHECK(negu_context_free(ctx2) == NEGU_ERR_CONTEXT_DESTROYED);

    /* Funciones del host como valores. */
    NeguValue hf = negu_value_undefined();
    CHECK(negu_function_new(ctx, "hostAdd", 7, 2, host_add_cb, NULL, host_add_finalizer, &hf) == NEGU_OK);
    CHECK(negu_value_is_callable(ctx, hf, &callable) == NEGU_OK && callable);
    NeguValue add_args[2] = {negu_value_int32(20), negu_value_int32(22)};
    NeguValue add_out = negu_value_undefined();
    CHECK(negu_call(ctx, hf, negu_value_undefined(), add_args, 2, &add_out) == NEGU_OK);
    expect_number(ctx, add_out, 42);
    CHECK(negu_construct(ctx, hf, add_args, 2, &add_out) == NEGU_ERR_NOT_CONSTRUCTABLE);
    set_prop(ctx, surface, "hostAdd", hf);
    NeguValue add_key = make_key(ctx, "hostAdd");
    CHECK(negu_call_method(ctx, surface, add_key, add_args, 2, &add_out) == NEGU_OK);
    expect_number(ctx, add_out, 42);

    /* Errores y casos límite mediante edges.nbc */
    NeguModule *edges = load_module(engine, getenv("NEGU_FIXTURES") ? getenv("NEGU_FIXTURES") : ".", "edges.nbc");
    CHECK(negu_register_native(ctx, "hostCollect", 0, host_collect_cb, NULL, NULL) == NEGU_OK);
    CHECK(negu_run_module(ctx, edges, &result) == NEGU_OK);
    expect_number(ctx, result, 1);
    negu_module_free(edges);

    NeguValue throw_obj = negu_value_undefined();
    CHECK(negu_global_get(ctx, "throwObj", &throw_obj) == NEGU_OK);
    NeguValue boom_key = make_key(ctx, "boom");
    CHECK(negu_object_get(ctx, throw_obj, boom_key, &result) == NEGU_ERR_EXCEPTION);
    expect_exception(ctx, "getter-boom");

    NeguValue proxy = negu_value_undefined();
    CHECK(negu_global_get(ctx, "proxyObj", &proxy) == NEGU_OK);
    NeguValue a_key = make_key(ctx, "a");
    CHECK(negu_object_get(ctx, proxy, a_key, &result) == NEGU_OK);
    expect_number(ctx, result, 1);
    CHECK(negu_object_get(ctx, proxy, boom_key, &result) == NEGU_ERR_EXCEPTION);
    expect_exception(ctx, "proxy-boom");
    NeguValue deny_key = make_key(ctx, "deny");
    CHECK(negu_object_set(ctx, proxy, deny_key, negu_value_int32(1)) == NEGU_ERR_WRITE_REJECTED);
    set_prop(ctx, proxy, "b", negu_value_int32(2));
    CHECK(negu_object_get(ctx, proxy, make_key(ctx, "b"), &result) == NEGU_OK);
    expect_number(ctx, result, 2);

    if (negu_has_compiler()) {
        const char script[] =
            "globalThis.trap=new Proxy({}, {get(){return undefined},"
            "has(){throw Error('has-boom')}}); trap;";
        NeguValue trap;
        CHECK(negu_eval(ctx, script, sizeof script - 1, &trap) == NEGU_OK);
        NeguValue key = make_key(ctx, "x");
        CHECK(negu_object_get(ctx, trap, key, &result) == NEGU_OK);
        CHECK(negu_value_kind(result) == NEGU_VAL_UNDEFINED);
        bool present = false;
        CHECK(negu_object_has(ctx, trap, key, &present) == NEGU_ERR_EXCEPTION);
        expect_exception(ctx, "has-boom");
    }

    NeguValue setter = negu_value_undefined();
    CHECK(negu_global_get(ctx, "setterObj", &setter) == NEGU_OK);
    set_prop(ctx, setter, "value", negu_value_int32(5));
    CHECK(negu_object_get(ctx, setter, make_key(ctx, "value"), &result) == NEGU_OK);
    expect_number(ctx, result, 6);

    int before_collect = g_collect_calls;
    NeguValue reentry = negu_value_undefined();
    CHECK(negu_global_get(ctx, "reentryObj", &reentry) == NEGU_OK);
    CHECK(negu_object_get(ctx, reentry, make_key(ctx, "trigger"), &result) == NEGU_OK);
    expect_number(ctx, result, 7);
    CHECK(g_collect_calls == before_collect + 1);

    NeguValue frozen = negu_value_undefined();
    CHECK(negu_global_get(ctx, "frozenObj", &frozen) == NEGU_OK);
    CHECK(negu_object_set(ctx, frozen, make_key(ctx, "x"), negu_value_int32(9)) == NEGU_ERR_WRITE_REJECTED);
    bool deleted = true;
    CHECK(negu_object_delete(ctx, frozen, make_key(ctx, "x"), &deleted) == NEGU_OK);
    CHECK(!deleted);

    /* Ausente vs undefined, null, NUL en clave, símbolos y enumeración. */
    NeguValue undef_obj = negu_value_undefined();
    CHECK(negu_global_get(ctx, "undefObj", &undef_obj) == NEGU_OK);
    NeguValue present_key = make_key(ctx, "present");
    CHECK(negu_object_get(ctx, undef_obj, present_key, &result) == NEGU_OK);
    CHECK(negu_value_kind(result) == NEGU_VAL_UNDEFINED);
    bool found = false;
    CHECK(negu_object_has(ctx, undef_obj, present_key, &found) == NEGU_OK && found);
    CHECK(negu_object_get(ctx, undef_obj, make_key(ctx, "absent"), &result) == NEGU_ERR_NOT_FOUND);
    NeguErrorInfo missing = {0};
    missing.struct_size = (uint32_t)sizeof missing;
    CHECK(negu_context_last_error_info(ctx, &missing) == NEGU_OK);
    CHECK(missing.status == NEGU_ERR_NOT_FOUND && missing.kind == NEGU_ERROR_KIND_NOT_FOUND);
    negu_free_buffer(missing.message);
    CHECK(negu_object_get(ctx, negu_value_int32(1), present_key, &result) == NEGU_ERR_TYPE);
    CHECK(negu_object_get(ctx, undef_obj, negu_value_int32(1), &result) == NEGU_ERR_TYPE);
    set_prop(ctx, undef_obj, "nullKey", negu_value_null());
    CHECK(negu_object_get(ctx, undef_obj, make_key(ctx, "nullKey"), &result) == NEGU_OK);
    CHECK(negu_value_kind(result) == NEGU_VAL_NULL);

    NeguValue nul_obj = negu_value_undefined();
    CHECK(negu_global_get(ctx, "nulObj", &nul_obj) == NEGU_OK);
    NeguValue nul_key = make_key_len(ctx, "a\0b", 3);
    CHECK(negu_object_get(ctx, nul_obj, nul_key, &result) == NEGU_OK);
    expect_number(ctx, result, 5);
    NeguPropertyId nul_id = {0};
    CHECK(negu_property_id_new(ctx, nul_key, &nul_id) == NEGU_OK);
    CHECK(negu_object_get_id(ctx, nul_obj, nul_id, &result) == NEGU_OK);
    expect_number(ctx, result, 5);
    CHECK(negu_object_set_id(ctx, nul_obj, nul_id, negu_value_int32(8)) == NEGU_OK);
    CHECK(negu_object_get(ctx, nul_obj, nul_key, &result) == NEGU_OK);
    expect_number(ctx, result, 8);
    CHECK(negu_object_get_id(ctx2, nul_obj, nul_id, &result) == NEGU_ERR_CONTEXT_DESTROYED);

    NeguValue sym_key = negu_value_undefined();
    CHECK(negu_global_get(ctx, "symValue", &sym_key) == NEGU_OK);
    CHECK(negu_value_kind(sym_key) == NEGU_VAL_SYMBOL);
    NeguValue sym_obj = negu_value_undefined();
    CHECK(negu_global_get(ctx, "symObj", &sym_obj) == NEGU_OK);
    CHECK(negu_object_get(ctx, sym_obj, sym_key, &result) == NEGU_OK);
    expect_number(ctx, result, 9);
    NeguValue plain_keys = negu_value_undefined();
    CHECK(negu_object_keys(ctx, sym_obj, 0, &plain_keys) == NEGU_OK);
    CHECK(keys_contain(ctx, plain_keys, "plain"));
    CHECK(!keys_contain(ctx, plain_keys, "Symbol(clave)"));
    NeguValue all_keys = negu_value_undefined();
    CHECK(negu_object_keys(ctx, sym_obj, NEGU_OBJECT_KEYS_INCLUDE_SYMBOLS, &all_keys) == NEGU_OK);
    CHECK(keys_contain(ctx, all_keys, "plain"));
    CHECK(negu_array_length(ctx, all_keys, &len) == NEGU_OK && len == 2);
    CHECK(negu_array_length(ctx, plain_keys, &len) == NEGU_OK && len == 1);

    NeguValue proto_child = negu_value_undefined();
    NeguValue proto_base = negu_value_undefined();
    CHECK(negu_global_get(ctx, "protoChild", &proto_child) == NEGU_OK);
    CHECK(negu_global_get(ctx, "protoBase", &proto_base) == NEGU_OK);
    NeguValue inherited_key = make_key(ctx, "inherited");
    CHECK(negu_object_has(ctx, proto_child, inherited_key, &found) == NEGU_OK && found);
    CHECK(negu_object_has_own(ctx, proto_child, inherited_key, &found) == NEGU_OK && !found);
    NeguValue own_key = make_key(ctx, "own");
    CHECK(negu_object_has_own(ctx, proto_child, own_key, &found) == NEGU_OK && found);
    NeguValue own_only = negu_value_undefined();
    CHECK(negu_object_keys(ctx, proto_child, 0, &own_only) == NEGU_OK);
    CHECK(!keys_contain(ctx, own_only, "inherited"));
    CHECK(!keys_contain(ctx, own_only, "hidden"));
    NeguValue with_hidden = negu_value_undefined();
    CHECK(negu_object_keys(ctx, proto_child, NEGU_OBJECT_KEYS_INCLUDE_NON_ENUMERABLE, &with_hidden) == NEGU_OK);
    CHECK(keys_contain(ctx, with_hidden, "hidden"));
    NeguValue with_proto = negu_value_undefined();
    CHECK(negu_object_keys(ctx, proto_child, NEGU_OBJECT_KEYS_INCLUDE_PROTOTYPE, &with_proto) == NEGU_OK);
    CHECK(keys_contain(ctx, with_proto, "inherited"));
    CHECK(negu_object_delete(ctx, proto_child, own_key, &deleted) == NEGU_OK && deleted);
    CHECK(negu_object_has_own(ctx, proto_child, own_key, &found) == NEGU_OK && !found);

    /* Prototipos nulos, ciclos y PropertyId. */
    NeguValue obj_a = negu_value_undefined();
    NeguValue obj_b = negu_value_undefined();
    CHECK(negu_object_new(ctx, &obj_a) == NEGU_OK);
    CHECK(negu_object_new(ctx, &obj_b) == NEGU_OK);
    CHECK(negu_object_set_prototype(ctx, obj_a, obj_b) == NEGU_OK);
    NeguValue proto_out = negu_value_undefined();
    CHECK(negu_object_get_prototype(ctx, obj_a, &proto_out) == NEGU_OK);
    CHECK(proto_out.bits == obj_b.bits);
    CHECK(negu_object_set_prototype(ctx, obj_b, obj_a) == NEGU_ERR_WRITE_REJECTED);
    CHECK(negu_object_set_prototype(ctx, obj_b, negu_value_null()) == NEGU_OK);
    CHECK(negu_object_get_prototype(ctx, obj_b, &proto_out) == NEGU_OK);
    CHECK(negu_value_kind(proto_out) == NEGU_VAL_NULL);
    CHECK(negu_object_set_prototype(ctx, obj_b, negu_value_int32(1)) == NEGU_ERR_TYPE);
    NeguPropertyId text_id = {0};
    CHECK(negu_property_id_new(ctx, make_key(ctx, "nested"), &text_id) == NEGU_OK);
    CHECK(negu_object_set_id(ctx, obj_a, text_id, negu_value_int32(17)) == NEGU_OK);
    CHECK(negu_object_get_id(ctx, obj_a, text_id, &result) == NEGU_OK);
    expect_number(ctx, result, 17);
    CHECK(negu_object_has_id(ctx, obj_a, text_id, &found) == NEGU_OK && found);
    CHECK(negu_object_delete_id(ctx, obj_a, text_id, &deleted) == NEGU_OK && deleted);

    /* Objetos del host: callback, enumeración, método JS y finalización. */
    HostData hdata = {7, 0, 0};
    NeguHostObjectOps hobs = {0};
    hobs.struct_size = (uint32_t)sizeof hobs;
    hobs.get = host_get;
    hobs.set = host_set;
    hobs.keys = host_keys;
    hobs.finalizer = host_finalizer;
    NeguValue host_obj = negu_value_undefined();
    CHECK(negu_host_object_new(ctx, 9001, &hdata, &hobs, &host_obj) == NEGU_OK);
    NeguRef host_keep = {0};
    CHECK(negu_ref_new(ctx, host_obj, &host_keep) == NEGU_OK);
    CHECK(negu_object_get(ctx, host_obj, make_key(ctx, "answer"), &result) == NEGU_OK);
    expect_number(ctx, result, 7);
    CHECK(negu_object_set(ctx, host_obj, make_key(ctx, "answer"), negu_value_int32(9)) == NEGU_OK);
    CHECK(negu_object_get(ctx, host_obj, make_key(ctx, "answer"), &result) == NEGU_OK);
    expect_number(ctx, result, 9);
    void *got_data = NULL;
    CHECK(negu_host_object_get_data(ctx, host_obj, 9001, &got_data) == NEGU_OK && got_data == &hdata);
    CHECK(negu_host_object_get_data(ctx, host_obj, 9002, &got_data) == NEGU_ERR_TYPE);
    CHECK(negu_host_object_get_data(ctx, undef_obj, 9001, &got_data) == NEGU_ERR_TYPE);
    uint64_t host_type = 0;
    CHECK(negu_host_object_type(ctx, host_obj, &host_type) == NEGU_OK && host_type == 9001);
    NeguValue use_host = negu_value_undefined();
    CHECK(negu_global_get(ctx, "useHost", &use_host) == NEGU_OK);
    CHECK(negu_call(ctx, use_host, negu_value_undefined(), &host_obj, 1, &result) == NEGU_OK);
    expect_number(ctx, result, 12);
    CHECK(hdata.value == 12);
    hdata.collect_in_get = 1;
    CHECK(negu_object_get(ctx, host_obj, make_key(ctx, "answer"), &result) == NEGU_OK);
    expect_number(ctx, result, 12);
    hdata.collect_in_get = 0;
    NeguValue host_method = negu_value_undefined();
    CHECK(negu_function_new(ctx, "inc", 3, 0, host_plus_one_cb, &hdata, NULL,
                            &host_method) == NEGU_OK);
    set_prop(ctx, host_obj, "inc", host_method);
    CHECK(negu_call_method(ctx, host_obj, make_key(ctx, "inc"), NULL, 0, &result) == NEGU_OK);
    expect_number(ctx, result, 13);
    NeguValue host_keys_arr = negu_value_undefined();
    CHECK(negu_object_keys(ctx, host_obj, 0, &host_keys_arr) == NEGU_OK);
    CHECK(keys_contain(ctx, host_keys_arr, "answer"));
    /* Objeto del host retenido hasta el cierre del contexto. */
    HostData leaked = {3, 0, 0};
    NeguValue leaked_obj = negu_value_undefined();
    CHECK(negu_host_object_new(ctx, 9002, &leaked, &hobs, &leaked_obj) == NEGU_OK);
    NeguHostObjectOps fail_ops = {0};
    fail_ops.struct_size = (uint32_t)sizeof fail_ops;
    fail_ops.finalizer = fail_finalizer;
    CHECK(negu_host_object_new(ctx, 9003, NULL, &fail_ops, NULL) == NEGU_ERR_INVALID_ARG);
    CHECK(g_fail_finalized == 1);
    CHECK(negu_function_new(ctx, "failFn", 6, 0, host_add_cb, NULL, fail_finalizer, NULL) ==
          NEGU_ERR_INVALID_ARG);
    CHECK(g_fail_finalized == 2);

    /* El objeto no raizado debe finalizar al recolectar; el retenido sigue vivo. */
    leaked_obj = negu_value_undefined();
    CHECK(negu_gc_collect(ctx, &reclaimed) == NEGU_OK);
    CHECK(leaked.finalized == 1 && hdata.finalized == 0);
    CHECK(negu_ref_free(ctx, host_keep) == NEGU_OK);
    CHECK(negu_gc_collect(ctx, &reclaimed) == NEGU_OK);
    CHECK(hdata.finalized == 1 && g_host_finalized == 2);

    /* Arrow no constructable; constructor JS normal. */
    NeguValue arrow = negu_value_undefined();
    CHECK(negu_global_get(ctx, "arrowFn", &arrow) == NEGU_OK);
    CHECK(negu_construct(ctx, arrow, NULL, 0, &result) == NEGU_ERR_NOT_CONSTRUCTABLE);
    NeguValue ctor = negu_value_undefined();
    CHECK(negu_global_get(ctx, "Ctor", &ctor) == NEGU_OK);
    NeguValue ctor_arg = negu_value_int32(21);
    CHECK(negu_construct(ctx, ctor, &ctor_arg, 1, &result) == NEGU_OK);
    CHECK(negu_value_kind(result) == NEGU_VAL_OBJECT);
    CHECK(negu_object_get(ctx, result, make_key(ctx, "value"), &elem) == NEGU_OK);
    expect_number(ctx, elem, 21);

    /* BigInt explícito */
    NeguValue big = negu_value_undefined();
    CHECK(negu_global_get(ctx, "bigValue", &big) == NEGU_OK);
    CHECK(negu_value_kind(big) == NEGU_VAL_BIGINT);

    CHECK(negu_ref_free(ctx, surface_ref) == NEGU_OK);
    NeguValue closing_obj = negu_value_undefined();
    CHECK(negu_object_new(ctx, &closing_obj) == NEGU_OK);
    NeguRef live_at_close = {0};
    CHECK(negu_ref_new(ctx, closing_obj, &live_at_close) == NEGU_OK);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    CHECK(g_fn_finalized == 1 && g_host_finalized == 2 && leaked.finalized == 1 && hdata.finalized == 1);
    CHECK(negu_ref_get(ctx, live_at_close, &result) == NEGU_ERR_CONTEXT_DESTROYED);
    (void)check_fn;
}

static void test_quota(NeguEngine *engine_base) {
    (void)engine_base;
    NeguEngineConfig cfg = negu_config_default();
    cfg.heap_limit_bytes = 128u * 1024u;
    cfg.instruction_budget = 5000000u;
    NeguEngine *engine = NULL;
    CHECK(negu_engine_new(&cfg, &engine) == NEGU_OK);
    NeguContext *ctx = NULL;
    CHECK(negu_context_new(engine, &ctx) == NEGU_OK);
    NeguValue buf = negu_value_undefined();
    CHECK(negu_arraybuffer_new(ctx, 1024u * 1024u, &buf) == NEGU_ERR_OOM);
    CHECK(negu_arraybuffer_new(ctx, 1024u, &buf) == NEGU_OK);
    CHECK(negu_context_free(ctx) == NEGU_OK);
    negu_engine_free(engine);
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    CHECK(negu_abi_version() == NEGU_ABI_VERSION);
    CHECK(negu_abi_version() == ((1u << 24) | (3u << 16) | 0u));
    const char *fixtures = getenv("NEGU_FIXTURES") ? getenv("NEGU_FIXTURES") : argv[1];
    for (int tier = 0; tier <= 1; tier++) {
        NeguEngineConfig cfg = negu_config_default();
        cfg.instruction_budget = 50000000u;
        cfg.execution_tier = (uint32_t)tier;
        NeguEngine *engine = NULL;
        CHECK(negu_engine_new(&cfg, &engine) == NEGU_OK);
        NeguModule *module = load_module(engine, fixtures, "interop.nbc");
        test_interop(engine, module);
        negu_module_free(module);
        if (tier == 1) test_quota(engine);
        negu_engine_free(engine);
        printf("interop T%d: ok\n", tier);
    }
    printf("interop: ok\n");
    return 0;
}
