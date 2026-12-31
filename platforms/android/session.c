#include <jni.h>
#include <pthread.h>
#include <stdint.h>
#include <stdatomic.h>
#include <stdlib.h>
#include "negu.h"

typedef struct Session {
    jlong id;
    pthread_t owner;
    NeguContext *ctx;
    NeguInstalledProgram program;
    NeguInterruptHandle *interrupt;
    JavaVM *vm;
    jthrowable failure;
    int installed, busy;
    struct Session *next;
} Session;

typedef struct {
    Session *session;
    jobject callback;
    jmethodID dispatch;
} Binding;

// El identificador no se recicla. El mutex protege solo registro e interrupción,
// nunca una llamada a JS ni al host. El propietario es el único que puede retirar.
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static Session *sessions;
static jlong generation;
static atomic_size_t callbacks;

static Session **lookup(jlong id) {
    Session **slot = &sessions;
    while (*slot && (*slot)->id != id) slot = &(*slot)->next;
    return slot;
}

static void fail(JNIEnv *env, NeguStatus status) {
    if ((*env)->ExceptionCheck(env)) return;
    jclass type = (*env)->FindClass(env, "dev/negu/NeguException");
    if (!type) return;
    jmethodID init = (*env)->GetMethodID(env, type, "<init>", "(I)V");
    if (!init) return;
    jthrowable error = (*env)->NewObject(env, type, init, (jint)status);
    if (error) (*env)->Throw(env, error);
}

static NeguStatus validate_owner(const Session *s) {
    return !s ? NEGU_ERR_INVALID_ARG :
        !pthread_equal(s->owner, pthread_self()) ? NEGU_ERR_WRONG_THREAD :
        s->busy ? NEGU_ERR_REENTRANT_FREE : NEGU_OK;
}

static Session *enter(JNIEnv *env, jlong id) {
    pthread_mutex_lock(&lock);
    Session *s = *lookup(id);
    NeguStatus status = validate_owner(s);
    if (!status) s->busy = 1;
    pthread_mutex_unlock(&lock);
    if (status) fail(env, status);
    return status ? NULL : s;
}

static void leave(JNIEnv *env, Session *s, NeguStatus status) {
    s->busy = 0;
    if (s->failure) {
        // Referencia local del marco JNI exterior, válida solo hasta su retorno.
        (*env)->Throw(env, s->failure);
        s->failure = NULL;
    } else if (status != NEGU_OK) {
        fail(env, status);
    }
}

static JNIEnv *environment(Session *s) {
    JNIEnv *env = NULL;
    if ((*s->vm)->GetEnv(s->vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK) return NULL;
    return env;
}

static void release_binding(void *data) {
    Binding *b = data;
    JNIEnv *env = environment(b->session);
    if (env && b->callback) {
        (*env)->DeleteGlobalRef(env, b->callback);
        atomic_fetch_sub(&callbacks, 1);
    }
    free(b);
}

static NeguStatus encode(JNIEnv *env, Session *s, NeguValue value, jbyteArray *bytes) {
    NeguBuffer buffer = {0};
    NeguStatus status = negu_value_to_string(s->ctx, value, &buffer);
    if (status) return status;
    *bytes = buffer.len <= INT32_MAX ? (*env)->NewByteArray(env, (jsize)buffer.len) : NULL;
    if (*bytes && buffer.len)
        (*env)->SetByteArrayRegion(env, *bytes, 0, (jsize)buffer.len, (const jbyte *)buffer.data);
    negu_free_buffer(buffer);
    return *bytes && !(*env)->ExceptionCheck(env) ? NEGU_OK : NEGU_ERR_OOM;
}

static NeguStatus dispatch(JNIEnv *env, Binding *b, const NeguValue *args,
                           size_t count, NeguValue *out) {
    if (count > INT32_MAX) return NEGU_ERR_INVALID_ARG;
    jclass bytes = (*env)->FindClass(env, "[B");
    if (!bytes) return NEGU_ERR_OOM;
    jobjectArray inputs = (*env)->NewObjectArray(env, (jsize)count, bytes, NULL);
    if (!inputs) return NEGU_ERR_OOM;
    for (size_t i = 0; i < count; i++) {
        jbyteArray text;
        NeguStatus status = encode(env, b->session, args[i], &text);
        if (status) return status;
        (*env)->SetObjectArrayElement(env, inputs, (jsize)i, text);
        (*env)->DeleteLocalRef(env, text);
        if ((*env)->ExceptionCheck(env)) return NEGU_ERR_EXCEPTION;
    }
    jobject answer = (*env)->CallObjectMethod(env, b->callback, b->dispatch, inputs);
    if ((*env)->ExceptionCheck(env)) return NEGU_ERR_EXCEPTION;
    if (!answer) {
        *out = negu_value_undefined();
        return NEGU_OK;
    }
    if ((*env)->IsInstanceOf(env, answer, bytes)) {
        jsize len = (*env)->GetArrayLength(env, answer);
        if (!len) return negu_value_string(b->session->ctx, "", 0, out);
        jbyte *data = (*env)->GetByteArrayElements(env, answer, NULL);
        if (!data) return NEGU_ERR_OOM;
        NeguStatus status = negu_value_string(b->session->ctx, (const char *)data, (size_t)len, out);
        (*env)->ReleaseByteArrayElements(env, answer, data, JNI_ABORT);
        return status;
    }
    jclass number = (*env)->FindClass(env, "java/lang/Double");
    if (!number || !(*env)->IsInstanceOf(env, answer, number)) return NEGU_ERR_TYPE;
    jmethodID method = (*env)->GetMethodID(env, number, "doubleValue", "()D");
    if (!method) return NEGU_ERR_TYPE;
    double value = (*env)->CallDoubleMethod(env, answer, method);
    if ((*env)->ExceptionCheck(env)) return NEGU_ERR_EXCEPTION;
    *out = negu_value_number(value);
    return NEGU_OK;
}

static NeguStatus callback(NeguContext *ctx, NeguValue self, const NeguValue *args,
                           size_t count, void *data, NeguValue *out) {
    (void)self;
    Binding *b = data;
    Session *s = b->session;
    JNIEnv *env = environment(s);
    if (!env || s->failure || ctx != s->ctx) return NEGU_ERR_EXCEPTION;
    int frame = (*env)->PushLocalFrame(env, 12) == JNI_OK;
    NeguStatus status = frame ? dispatch(env, b, args, count, out) : NEGU_ERR_OOM;
    jthrowable error = (*env)->ExceptionOccurred(env);
    if (error) {
        (*env)->ExceptionClear(env);
        negu_interrupt(s->interrupt);
    }
    s->failure = frame ? (*env)->PopLocalFrame(env, error) : error;
    return s->failure ? NEGU_ERR_EXCEPTION : status;
}

static NeguStatus dispose(Session *s) {
    NeguStatus status = NEGU_OK;
    if (s->installed) status = negu_program_uninstall(s->ctx, s->program);
    if (s->interrupt) negu_interrupt_handle_free(s->interrupt);
    if (s->ctx) {
        NeguStatus closed = negu_context_free(s->ctx);
        if (closed) status = closed;
    }
    free(s);
    return status;
}

JNIEXPORT jlong JNICALL Java_dev_negu_SessionApi_open(
        JNIEnv *env, jobject instance, jbyteArray image, jint budget) {
    (void)instance;
    if (!image || budget <= 0) {
        fail(env, NEGU_ERR_INVALID_ARG);
        return 0;
    }
    Session *s = calloc(1, sizeof *s);
    if (!s) {
        fail(env, NEGU_ERR_OOM);
        return 0;
    }
    s->owner = pthread_self();
    NeguEngine *engine = NULL;
    NeguModule *module = NULL;
    NeguEngineConfig config = negu_config_default();
    config.instruction_budget = (size_t)budget;
    NeguStatus status = (*env)->GetJavaVM(env, &s->vm) == JNI_OK ?
        negu_engine_new(&config, &engine) : NEGU_ERR_INVALID_ARG;
    if (!status) {
        jsize len = (*env)->GetArrayLength(env, image);
        jbyte *bytes = (*env)->GetByteArrayElements(env, image, NULL);
        status = bytes ? negu_module_load_nbc(engine, (const uint8_t *)bytes, (size_t)len,
                                              &module) : NEGU_ERR_OOM;
        if (bytes) (*env)->ReleaseByteArrayElements(env, image, bytes, JNI_ABORT);
    }
    if (!status) status = negu_context_new(engine, &s->ctx);
    if (!status) status = negu_interrupt_handle_new(s->ctx, &s->interrupt);
    if (!status) {
        status = negu_module_install(s->ctx, module, &s->program);
        s->installed = !status;
    }
    if (module) negu_module_free(module);
    if (engine) negu_engine_free(engine);
    if (!status) {
        pthread_mutex_lock(&lock);
        if (generation == INT64_MAX) status = NEGU_ERR_MODULE_LIMIT;
        else {
            s->id = ++generation;
            s->next = sessions;
            sessions = s;
        }
        pthread_mutex_unlock(&lock);
    }
    if (status) {
        dispose(s);
        fail(env, status);
        return 0;
    }
    return s->id;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_bind(
        JNIEnv *env, jobject instance, jlong id, jstring name, jobject target) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return;
    Binding *b = calloc(1, sizeof *b);
    NeguStatus status = NEGU_ERR_OOM;
    if (b) {
        b->session = s;
        jclass type = (*env)->GetObjectClass(env, target);
        if (type) b->dispatch = (*env)->GetMethodID(env, type, "dispatch", "([[B)Ljava/lang/Object;");
        if (b->dispatch) b->callback = (*env)->NewGlobalRef(env, target);
        if (b->callback) atomic_fetch_add(&callbacks, 1);
        // Los nombres se validan como identificadores ASCII en Kotlin.
        const char *key = b->callback ? (*env)->GetStringUTFChars(env, name, NULL) : NULL;
        if (key) {
            status = negu_register_native(s->ctx, key, 0, callback, b, release_binding);
            (*env)->ReleaseStringUTFChars(env, name, key);
        }
        if (status) release_binding(b);
    }
    leave(env, s, status);
}

JNIEXPORT jdouble JNICALL Java_dev_negu_SessionApi_invoke(
        JNIEnv *env, jobject instance, jlong id) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return 0;
    NeguValue result;
    double number = 0;
    NeguStatus status = negu_program_invoke(s->ctx, s->program, &result);
    if (!status) status = negu_value_as_number(result, &number);
    leave(env, s, status);
    return number;
}

JNIEXPORT jbyteArray JNICALL Java_dev_negu_SessionApi_read(
        JNIEnv *env, jobject instance, jlong id, jstring name) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return NULL;
    NeguValue value;
    jbyteArray bytes = NULL;
    const char *key = (*env)->GetStringUTFChars(env, name, NULL);
    NeguStatus status = key ? negu_global_get(s->ctx, key, &value) : NEGU_ERR_OOM;
    if (key) (*env)->ReleaseStringUTFChars(env, name, key);
    if (!status) status = encode(env, s, value, &bytes);
    leave(env, s, status);
    return bytes;
}

JNIEXPORT jlong JNICALL Java_dev_negu_SessionApi_jobs(
        JNIEnv *env, jobject instance, jlong id, jint limit) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return 0;
    size_t count = 0;
    NeguStatus status = limit > 0 ? negu_poll_jobs(s->ctx, (size_t)limit, &count)
                                 : negu_pending_jobs(s->ctx, &count);
    leave(env, s, status);
    return (jlong)count;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_signal(
        JNIEnv *env, jobject instance, jlong id, jboolean interrupt) {
    (void)env; (void)instance;
    pthread_mutex_lock(&lock);
    Session *s = *lookup(id);
    if (s) {
        if (interrupt) negu_interrupt(s->interrupt);
        else negu_interrupt_clear(s->interrupt);
    }
    pthread_mutex_unlock(&lock);
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_drop(
        JNIEnv *env, jobject instance, jlong id) {
    (void)instance;
    pthread_mutex_lock(&lock);
    Session **slot = lookup(id);
    Session *s = *slot;
    NeguStatus status = validate_owner(s);
    if (!status) *slot = s->next;
    pthread_mutex_unlock(&lock);
    if (!status) status = dispose(s);
    if (status) fail(env, status);
}

JNIEXPORT jlong JNICALL Java_dev_negu_SessionApi_liveHandles(JNIEnv *env, jobject instance) {
    (void)env; (void)instance;
    pthread_mutex_lock(&lock);
    jlong count = (jlong)atomic_load(&callbacks);
    for (Session *s = sessions; s; s = s->next) count++;
    pthread_mutex_unlock(&lock);
    return count;
}

JNIEXPORT jlong JNICALL Java_dev_negu_SessionApi_collect(
        JNIEnv *env, jobject instance, jlong id) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return 0;
    size_t reclaimed = 0;
    NeguStatus status = negu_gc_collect(s->ctx, &reclaimed);
    leave(env, s, status);
    return (jlong)reclaimed;
}
