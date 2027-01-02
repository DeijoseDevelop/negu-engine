#include <jni.h>
#include <time.h>
#include "negu.h"

static jlong now(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) return -1;
    return (jlong)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

static void finalized(void *data) { ++*(int *)data; }

JNIEXPORT jlongArray JNICALL Java_dev_negu_diagnostics_Pilot_nativeSample(
        JNIEnv *env, jobject self, jbyteArray image) {
    (void)self;
    NeguEngine *engine = NULL;
    NeguModule *module = NULL;
    NeguContext *ctx = NULL;
    NeguInstalledProgram program;
    NeguValue result;
    NeguEngineConfig config = negu_config_default();
    NeguHeapStats stats = {.struct_size = sizeof stats};
    NeguHostObjectOps ops = {.struct_size = sizeof ops, .finalizer = finalized};
    int count = 0;
    double value = 0;
    size_t reclaimed = 0;
    jlong times[9];
    jsize len = (*env)->GetArrayLength(env, image);
    jbyte *bytes = (*env)->GetByteArrayElements(env, image, NULL);
    if (!bytes) return NULL;
    jlong t = now();
#define SAMPLE(index, action) do { \
    if ((action) != NEGU_OK) goto fail; \
    jlong end = now(); \
    if (t < 0 || end < t) goto fail; \
    times[index] = end - t; t = end; \
} while (0)
    SAMPLE(0, negu_engine_new(&config, &engine));
    SAMPLE(1, negu_module_load_nbc(engine, (const uint8_t *)bytes, (size_t)len, &module));
    SAMPLE(2, negu_context_new(engine, &ctx));
    SAMPLE(3, negu_module_install(ctx, module, &program));
    SAMPLE(4, negu_program_invoke(ctx, program, &result));
    if (negu_value_as_number(result, &value) || value != 42) goto fail;
    t = now();
    for (int i = 0; i < 100; ++i) {
        if (negu_program_invoke(ctx, program, &result) ||
            negu_value_as_number(result, &value) || value != 42) goto fail;
    }
    times[5] = now() - t;
    t = now();
    SAMPLE(6, negu_gc_collect(ctx, &reclaimed));
    if (negu_context_heap_stats(ctx, &stats)) goto fail;
    times[7] = (jlong)stats.allocated_bytes;
    // El objeto queda vivo al destruir el contexto. El contador sobrevive al cierre.
    if (negu_host_object_new(ctx, 9002, &count, &ops, &result)) goto fail;
    NeguStatus status = negu_context_free(ctx);
    ctx = NULL;
    if (status || count != 1) goto fail;
    times[8] = count;
    negu_module_free(module);
    negu_engine_free(engine);
    (*env)->ReleaseByteArrayElements(env, image, bytes, JNI_ABORT);
    jlongArray array = (*env)->NewLongArray(env, 9);
    if (array) (*env)->SetLongArrayRegion(env, array, 0, 9, times);
    return array;
fail:
    if (ctx) negu_context_free(ctx);
    if (module) negu_module_free(module);
    if (engine) negu_engine_free(engine);
    (*env)->ReleaseByteArrayElements(env, image, bytes, JNI_ABORT);
    return NULL;
}
