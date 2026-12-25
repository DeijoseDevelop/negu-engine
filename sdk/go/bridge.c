#include <stdint.h>
#include <stdlib.h>
#include "negu.h"

extern NeguStatus neguGoTrampoline(
    NeguContext *ctx,
    NeguValue this_val,
    NeguValue *args,
    size_t argc,
    uintptr_t handle_id,
    NeguValue *out_result);

extern void neguGoFinalizer(uintptr_t handle_id);

static NeguStatus negu_c_trampoline(
    NeguContext *ctx,
    NeguValue this_val,
    const NeguValue *args,
    size_t argc,
    void *user_data,
    NeguValue *out_result) {
    if (user_data == NULL) {
        return NEGU_ERR_INVALID_ARG;
    }
    uintptr_t id = *(uintptr_t *)user_data;
    return neguGoTrampoline(ctx, this_val, (NeguValue *)args, argc, id, out_result);
}

static void negu_c_finalizer(void *user_data) {
    if (user_data == NULL) {
        return;
    }
    uintptr_t id = *(uintptr_t *)user_data;
    free(user_data);
    neguGoFinalizer(id);
}

NeguStatus negu_go_register_native(
    NeguContext *ctx,
    const char *name,
    uint8_t arity,
    uintptr_t handle_id) {
    uintptr_t *slot = (uintptr_t *)malloc(sizeof(uintptr_t));
    if (slot == NULL) {
        return NEGU_ERR_OOM;
    }
    *slot = handle_id;
    NeguStatus st = negu_register_native(
        ctx, name, arity, negu_c_trampoline, slot, negu_c_finalizer);
    if (st != NEGU_OK) {
        free(slot);
    }
    return st;
}
