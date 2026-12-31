#include <jni.h>
#include "negu.h"

#include "../tests/portable/control.h"

JNIEXPORT jint JNICALL Java_dev_negu_Negu_check(JNIEnv *env, jobject owner, jbyteArray image,
                                                jboolean compiler) {
    (void)owner;
    if (!image) return -1;
    jsize len = (*env)->GetArrayLength(env, image);
    jbyte *data = (*env)->GetByteArrayElements(env, image, NULL);
    if (!data) return -1;
    int result = negu_control((const uint8_t *)data, (size_t)len, compiler != 0);
    (*env)->ReleaseByteArrayElements(env, image, data, JNI_ABORT);
    return result;
}

JNIEXPORT jdouble JNICALL Java_dev_negu_Negu_runNumber(JNIEnv *env, jobject owner, jbyteArray image) {
    (void)owner;
    NeguEngine *engine = NULL;
    NeguModule *module = NULL;
    NeguContext *ctx = NULL;
    NeguValue value;
    double number = 0;
    if (!image) return 0;
    jsize len = (*env)->GetArrayLength(env, image);
    jbyte *data = (*env)->GetByteArrayElements(env, image, NULL);
    if (!data) return 0;
    NeguEngineConfig config = negu_config_default();
    NeguStatus status = negu_engine_new(&config, &engine);
    if (!status) status = negu_module_load_nbc(engine, (const uint8_t *)data, (size_t)len, &module);
    (*env)->ReleaseByteArrayElements(env, image, data, JNI_ABORT);
    if (!status) status = negu_context_new(engine, &ctx);
    if (!status) status = negu_run_module(ctx, module, &value);
    if (!status) status = negu_value_as_number(value, &number);
    if (ctx) negu_context_free(ctx);
    if (module) negu_module_free(module);
    if (engine) negu_engine_free(engine);
    if (status) {
        jclass error = (*env)->FindClass(env, "java/lang/IllegalStateException");
        if (error) (*env)->ThrowNew(env, error, status == NEGU_ERR_VERIFY ?
            "Bytecode Negu no valido" : "Fallo al ejecutar el programa numerico Negu");
    }
    return number;
}
