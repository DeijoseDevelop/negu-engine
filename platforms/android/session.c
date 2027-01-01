#include <jni.h>
#include <pthread.h>
#include <stdint.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include "negu.h"

typedef struct RefEntry {
    NeguRef ref;
    uint32_t next_free;
    uint64_t generation;
} RefEntry;

typedef struct Session {
    jlong id;
    pthread_t owner;
    NeguContext *ctx;
    NeguInstalledProgram program;
    NeguInterruptHandle *interrupt;
    JavaVM *vm;
    jthrowable failure;
    int installed, busy;
    RefEntry *refs;
    size_t refs_len, refs_cap;
    uint32_t free_head;
    unsigned callback_depth;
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
static atomic_size_t live_refs;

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
    --s->busy;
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

static void release_entry(Session *s, size_t idx) {
    if (idx >= s->refs_len || !s->refs[idx].generation) return;
    s->refs[idx].generation = 0;
    s->refs[idx].next_free = s->free_head;
    s->free_head = (uint32_t)idx + 1;
    atomic_fetch_sub(&live_refs, 1);
    if (s->ctx) (void)negu_ref_free(s->ctx, s->refs[idx].ref);
}

static NeguStatus dispose(Session *s) {
    NeguStatus status = NEGU_OK;
    if (s->installed) status = negu_program_uninstall(s->ctx, s->program);
    if (s->interrupt) negu_interrupt_handle_free(s->interrupt);
    if (s->refs) {
        for (size_t i = 0; i < s->refs_len; i++) release_entry(s, i);
        free(s->refs);
        s->refs = NULL;
    }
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
    jlong count = (jlong)atomic_load(&callbacks) + (jlong)atomic_load(&live_refs);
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

/* --- Sesiones tipadas ABI 1.3 y valores WireValue --- */

typedef struct TypedBinding {
    Session *session;
    jobject callback;
    jmethodID dispatch;
} TypedBinding;

// 24 bits de índice (base uno) y 39 de generación única entre sesiones.
// El agotamiento se rechaza antes de reciclar un identificador.
#define INDEX_BITS 24
#define INDEX_MASK ((1u << INDEX_BITS) - 1u)
static _Atomic uint64_t next_ref = 1;

static jlong store_ref(Session *s, NeguRef ref) {
    uint64_t tag = atomic_load(&next_ref);
    do {
        if (tag > (INT64_MAX >> INDEX_BITS)) return 0;
    } while (!atomic_compare_exchange_weak(&next_ref, &tag, tag + 1));
    size_t idx;
    if (s->free_head) {
        idx = s->free_head - 1;
        s->free_head = s->refs[idx].next_free;
    } else {
        if (s->refs_len == INDEX_MASK) return 0;
        if (s->refs_len == s->refs_cap) {
            size_t next = s->refs_cap ? s->refs_cap * 2 : 16;
            if (next > INDEX_MASK) next = INDEX_MASK;
            RefEntry *grown = realloc(s->refs, next * sizeof *grown);
            if (!grown) return 0;
            s->refs = grown;
            s->refs_cap = next;
        }
        idx = s->refs_len++;
    }
    s->refs[idx] = (RefEntry){.ref = ref, .generation = tag};
    atomic_fetch_add(&live_refs, 1);
    return (jlong)((tag << INDEX_BITS) | (idx + 1));
}

static int lookup_ref(const Session *s, jlong handle, NeguRef *out) {
    size_t idx = ((uint64_t)handle & INDEX_MASK) - 1;
    uint64_t tag = (uint64_t)handle >> INDEX_BITS;
    if (!tag || idx >= s->refs_len || s->refs[idx].generation != tag) return 0;
    if (out) *out = s->refs[idx].ref;
    return 1;
}

static NeguStatus release_handle(Session *s, jlong handle) {
    if (!lookup_ref(s, handle, NULL)) return NEGU_ERR_STALE_REFERENCE;
    release_entry(s, ((uint64_t)handle & INDEX_MASK) - 1);
    return NEGU_OK;
}

static jobject make_wire(JNIEnv *env, jint kind, jint subtype, jboolean boolv, jdouble number,
                         const uint8_t *bytes, size_t bytes_len, jlong handle, const char *text) {
    jclass cls = (*env)->FindClass(env, "dev/negu/WireValue");
    if (!cls) return NULL;
    jmethodID ctor = (*env)->GetMethodID(env, cls, "<init>",
        "(IIZD[BJLjava/lang/String;)V");
    if (!ctor) {
        (*env)->DeleteLocalRef(env, cls);
        return NULL;
    }
    jbyteArray array = NULL;
    if (bytes) {
        if (bytes_len > (size_t)INT32_MAX) {
            (*env)->DeleteLocalRef(env, cls);
            return NULL;
        }
        array = (*env)->NewByteArray(env, (jsize)bytes_len);
        if (!array) return NULL;
        if (bytes_len)
            (*env)->SetByteArrayRegion(env, array, 0, (jsize)bytes_len,
                                       (const jbyte *)bytes);
    }
    jstring jtext = NULL;
    if (text) jtext = (*env)->NewStringUTF(env, text);
    jobject result = (*env)->NewObject(env, cls, ctor, kind, subtype, boolv, number, array,
                                       handle, jtext);
    if (array) (*env)->DeleteLocalRef(env, array);
    if (jtext) (*env)->DeleteLocalRef(env, jtext);
    (*env)->DeleteLocalRef(env, cls);
    return result;
}

static NeguStatus wire_from_value(JNIEnv *env, Session *s, NeguValue value, jobject *out,
                                  jlong *temp_handles, size_t *temp_count, size_t temp_cap) {
    NeguValueKind kind = negu_value_kind(value);
    if (kind == NEGU_VAL_INVALID) return NEGU_ERR_INVALID_ARG;
    *out = NULL;
    if (kind == NEGU_VAL_UNDEFINED)
        return (*out = make_wire(env, 0, 0, JNI_FALSE, 0, NULL, 0, 0, NULL)) ? NEGU_OK : NEGU_ERR_OOM;
    if (kind == NEGU_VAL_NULL)
        return (*out = make_wire(env, 1, 0, JNI_FALSE, 0, NULL, 0, 0, NULL)) ? NEGU_OK : NEGU_ERR_OOM;
    if (kind == NEGU_VAL_BOOL) {
        bool b = false;
        NeguStatus st = negu_value_as_bool(value, &b);
        if (st) return st;
        *out = make_wire(env, 2, 0, b ? JNI_TRUE : JNI_FALSE, 0, NULL, 0, 0, NULL);
        return *out ? NEGU_OK : NEGU_ERR_OOM;
    }
    if (kind == NEGU_VAL_NUMBER) {
        double n = 0;
        NeguStatus st = negu_value_as_number(value, &n);
        if (st) return st;
        *out = make_wire(env, 3, 0, JNI_FALSE, n, NULL, 0, 0, NULL);
        return *out ? NEGU_OK : NEGU_ERR_OOM;
    }
    if (kind == NEGU_VAL_STRING) {
        NeguBuffer buf = {0};
        NeguStatus st = negu_value_to_string(s->ctx, value, &buf);
        if (st) return st;
        *out = make_wire(env, 4, 0, JNI_FALSE, 0, buf.data ? buf.data : (const uint8_t *)"",
                         buf.len, 0, NULL);
        negu_free_buffer(buf);
        return *out ? NEGU_OK : NEGU_ERR_OOM;
    }
    /* Objetos, símbolos y BigInt se enlazan a una referencia persistente. */
    NeguRef ref;
    NeguStatus st = negu_ref_new(s->ctx, value, &ref);
    if (st) return st;
    jlong handle = store_ref(s, ref);
    if (!handle) {
        negu_ref_free(s->ctx, ref);
        return NEGU_ERR_OOM;
    }
    if (temp_handles && temp_count && *temp_count < temp_cap) {
        temp_handles[(*temp_count)++] = handle;
    }
    if (kind == NEGU_VAL_OBJECT) {
        jint subtype = 0;
        bool callable = false;
        size_t dummy = 0;
        uint64_t host_type = 0;
        if (negu_value_is_callable(s->ctx, value, &callable) == NEGU_OK && callable) {
            subtype = 2;
        } else if (negu_array_length(s->ctx, value, &dummy) == NEGU_OK) {
            subtype = 1;
        } else if (negu_arraybuffer_size(s->ctx, value, &dummy) == NEGU_OK) {
            subtype = 3;
        } else if (negu_host_object_type(s->ctx, value, &host_type) == NEGU_OK) {
            subtype = 4;
        }
        (void)negu_context_clear_error(s->ctx);
        *out = make_wire(env, 5, subtype, JNI_FALSE, 0, NULL, 0, handle, NULL);
    } else {
        NeguBuffer buf = {0};
        st = negu_value_to_string(s->ctx, value, &buf);
        if (!st) {
            *out = make_wire(env, kind == NEGU_VAL_SYMBOL ? 6 : 7, 0, JNI_FALSE, 0,
                             buf.data, buf.len, handle, NULL);
            negu_free_buffer(buf);
        }
    }
    if (st || !*out) {
        (void)release_handle(s, handle);
        return st ? st : NEGU_ERR_OOM;
    }
    return NEGU_OK;
}

static NeguStatus decode_wire(JNIEnv *env, Session *s, jobject wire, NeguValue *out) {
    if (!wire) return NEGU_ERR_INVALID_ARG;
    jclass cls = (*env)->GetObjectClass(env, wire);
    if (!cls) return NEGU_ERR_OOM;
    jfieldID f_kind = (*env)->GetFieldID(env, cls, "kind", "I");
    jfieldID f_handle = (*env)->GetFieldID(env, cls, "handle", "J");
    jfieldID f_bool = (*env)->GetFieldID(env, cls, "bool", "Z");
    jfieldID f_number = (*env)->GetFieldID(env, cls, "number", "D");
    jfieldID f_bytes = (*env)->GetFieldID(env, cls, "bytes", "[B");
    if (!f_kind || !f_handle || !f_bool || !f_number || !f_bytes) {
        (*env)->DeleteLocalRef(env, cls);
        return NEGU_ERR_OOM;
    }
    jint kind = (*env)->GetIntField(env, wire, f_kind);
    jlong handle = (*env)->GetLongField(env, wire, f_handle);
    jboolean bv = (*env)->GetBooleanField(env, wire, f_bool);
    jdouble nv = (*env)->GetDoubleField(env, wire, f_number);
    jobject bytes = (*env)->GetObjectField(env, wire, f_bytes);
    (*env)->DeleteLocalRef(env, cls);
    NeguStatus status = NEGU_OK;
    switch (kind) {
        case 0: *out = negu_value_undefined(); break;
        case 1: *out = negu_value_null(); break;
        case 2: *out = negu_value_bool(bv != 0); break;
        case 3: *out = negu_value_number(nv); break;
        case 4: {
            if (!bytes) {
                status = negu_value_string(s->ctx, "", 0, out);
            } else {
                jsize len = (*env)->GetArrayLength(env, (jbyteArray)bytes);
                jbyte *data = (*env)->GetByteArrayElements(env, (jbyteArray)bytes, NULL);
                if (!data) {
                    status = NEGU_ERR_OOM;
                } else {
                    status = negu_value_string(s->ctx, (const char *)data, (size_t)len, out);
                    (*env)->ReleaseByteArrayElements(env, (jbyteArray)bytes, data, JNI_ABORT);
                }
            }
            break;
        }
        case 5:
        case 6:
        case 7: {
            NeguRef ref;
            if (!lookup_ref(s, handle, &ref)) {
                status = NEGU_ERR_STALE_REFERENCE;
            } else {
                status = negu_ref_get(s->ctx, ref, out);
            }
            break;
        }
        default: status = NEGU_ERR_TYPE; break;
    }
    if (bytes) (*env)->DeleteLocalRef(env, bytes);
    return status;
}

static NeguStatus decode_args(JNIEnv *env, Session *s, jobjectArray items, NeguValue **out_vals,
                              size_t *out_count) {
    *out_vals = NULL;
    *out_count = 0;
    if (!items) return NEGU_OK;
    jsize count = (*env)->GetArrayLength(env, items);
    if (count < 0) return NEGU_ERR_INVALID_ARG;
    if (count == 0) return NEGU_OK;
    NeguValue *vals = calloc((size_t)count, sizeof *vals);
    if (!vals) return NEGU_ERR_OOM;
    for (jsize i = 0; i < count; i++) {
        jobject item = (*env)->GetObjectArrayElement(env, items, i);
        NeguStatus st = decode_wire(env, s, item, &vals[i]);
        if (item) (*env)->DeleteLocalRef(env, item);
        if (st) {
            free(vals);
            return st;
        }
        if (negu_root_push(s->ctx, vals[i]) != NEGU_OK) {
            free(vals);
            return NEGU_ERR_OOM;
        }
    }
    *out_vals = vals;
    *out_count = (size_t)count;
    return NEGU_OK;
}

static NeguStatus handle_to_value(Session *s, jlong handle, NeguValue *out) {
    NeguRef ref;
    if (!lookup_ref(s, handle, &ref)) return NEGU_ERR_STALE_REFERENCE;
    return negu_ref_get(s->ctx, ref, out);
}

#define TYPED_ENTER_OR_RETURN(env, id, ret)                                    \
    Session *s = enter(env, id);                                               \
    if (!s) return ret

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_invokeValue(JNIEnv *env, jobject instance,
                                                               jlong id) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue result;
    NeguStatus status = negu_program_invoke(s->ctx, s->program, &result);
    jobject wire = NULL;
    if (!status) status = wire_from_value(env, s, result, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_getGlobalValue(JNIEnv *env, jobject instance,
                                                                  jlong id, jstring name) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    const char *key = name ? (*env)->GetStringUTFChars(env, name, NULL) : NULL;
    NeguValue value;
    jobject wire = NULL;
    NeguStatus status = key ? negu_global_get(s->ctx, key, &value) : NEGU_ERR_OOM;
    if (key) (*env)->ReleaseStringUTFChars(env, name, key);
    if (!status) status = wire_from_value(env, s, value, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_setGlobalValue(JNIEnv *env, jobject instance,
                                                               jlong id, jstring name,
                                                               jobject wire) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, );
    const char *key = name ? (*env)->GetStringUTFChars(env, name, NULL) : NULL;
    NeguValue value;
    NeguStatus status = key ? decode_wire(env, s, wire, &value) : NEGU_ERR_OOM;
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, value);
        if (!status) status = negu_global_set(s->ctx, key, value);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    if (key) (*env)->ReleaseStringUTFChars(env, name, key);
    leave(env, s, status);
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_objectNew(JNIEnv *env, jobject instance,
                                                             jlong id) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue value;
    NeguStatus status = negu_object_new(s->ctx, &value);
    jobject wire = NULL;
    if (!status) status = wire_from_value(env, s, value, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}

// Solo las operaciones de acceso explícitas admiten reentrada y únicamente
// durante un callback tipado en el mismo hilo. drop sigue rechazando busy.
static Session *enter_access(JNIEnv *env, jlong id) {
    pthread_mutex_lock(&lock);
    Session *s = *lookup(id);
    NeguStatus status = validate_owner(s);
    if (status == NEGU_ERR_REENTRANT_FREE && s->callback_depth) status = NEGU_OK;
    if (!status) ++s->busy;
    pthread_mutex_unlock(&lock);
    if (status) fail(env, status);
    return status ? NULL : s;
}

JNIEXPORT jint JNICALL Java_dev_negu_SessionApi_referenceSlots(JNIEnv *env, jobject instance, jlong id) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return 0;
    jint slots = (jint)s->refs_len;
    leave(env, s, NEGU_OK);
    return slots;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_retain(JNIEnv *env, jobject instance,
                                                           jlong id, jlong handle) {
    (void)instance;
    Session *s = enter_access(env, id);
    if (!s) return NULL;
    NeguValue value;
    NeguStatus status = handle_to_value(s, handle, &value);
    jobject wire = NULL;
    if (!status) status = wire_from_value(env, s, value, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_objectGet(JNIEnv *env, jobject instance,
                                                             jlong id, jlong handle,
                                                             jobject key_wire) {
    (void)instance;
    Session *s = enter_access(env, id);
    if (!s) return NULL;
    NeguValue object, key, result;
    NeguStatus status = handle_to_value(s, handle, &object);
    if (!status) status = decode_wire(env, s, key_wire, &key);
    jobject wire = NULL;
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, object);
        if (!status) status = negu_root_push(s->ctx, key);
        if (!status) status = negu_object_get(s->ctx, object, key, &result);
        if (!status) status = wire_from_value(env, s, result, &wire, NULL, NULL, 0);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
    return wire;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_objectSet(JNIEnv *env, jobject instance, jlong id,
                                                          jlong handle, jobject key_wire,
                                                          jobject value_wire) {
    (void)instance;
    Session *s = enter_access(env, id);
    if (!s) return;
    NeguValue object, key, value;
    NeguStatus status = handle_to_value(s, handle, &object);
    if (!status) status = decode_wire(env, s, key_wire, &key);
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, object);
        if (!status) status = negu_root_push(s->ctx, key);
        if (!status) status = decode_wire(env, s, value_wire, &value);
        if (!status) status = negu_root_push(s->ctx, value);
        if (!status) status = negu_object_set(s->ctx, object, key, value);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
}

JNIEXPORT jboolean JNICALL Java_dev_negu_SessionApi_objectHas(JNIEnv *env, jobject instance,
                                                              jlong id, jlong handle,
                                                              jobject key_wire,
                                                              jboolean own) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return JNI_FALSE;
    NeguValue object, key;
    bool found = false;
    NeguStatus status = handle_to_value(s, handle, &object);
    if (!status) status = decode_wire(env, s, key_wire, &key);
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, object);
        if (!status) status = negu_root_push(s->ctx, key);
        if (!status)
            status = own ? negu_object_has_own(s->ctx, object, key, &found)
                         : negu_object_has(s->ctx, object, key, &found);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
    return found ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean JNICALL Java_dev_negu_SessionApi_objectDelete(JNIEnv *env, jobject instance,
                                                                 jlong id, jlong handle,
                                                                 jobject key_wire) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return JNI_FALSE;
    NeguValue object, key;
    bool deleted = false;
    NeguStatus status = handle_to_value(s, handle, &object);
    if (!status) status = decode_wire(env, s, key_wire, &key);
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, object);
        if (!status) status = negu_root_push(s->ctx, key);
        if (!status) status = negu_object_delete(s->ctx, object, key, &deleted);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
    return deleted ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_objectKeys(JNIEnv *env, jobject instance,
                                                              jlong id, jlong handle) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue object, keys;
    NeguStatus status = handle_to_value(s, handle, &object);
    jobject wire = NULL;
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, object);
        if (!status) status = negu_object_keys(s->ctx, object, 0, &keys);
        if (!status) status = wire_from_value(env, s, keys, &wire, NULL, NULL, 0);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
    return wire;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_objectGetPrototype(JNIEnv *env, jobject instance,
                                                                      jlong id, jlong handle) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue object, proto;
    NeguStatus status = handle_to_value(s, handle, &object);
    jobject wire = NULL;
    if (!status) status = negu_object_get_prototype(s->ctx, object, &proto);
    if (!status) status = wire_from_value(env, s, proto, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_objectSetPrototype(JNIEnv *env, jobject instance,
                                                                   jlong id, jlong handle,
                                                                   jobject proto_wire) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, );
    NeguValue object, proto;
    NeguStatus status = handle_to_value(s, handle, &object);
    if (!status) status = decode_wire(env, s, proto_wire, &proto);
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, object);
        if (!status) status = negu_root_push(s->ctx, proto);
        if (!status) status = negu_object_set_prototype(s->ctx, object, proto);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_arrayNew(JNIEnv *env, jobject instance, jlong id,
                                                            jint length) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue value;
    NeguStatus status = length < 0 ? NEGU_ERR_INVALID_ARG
                                   : negu_array_new(s->ctx, (size_t)length, &value);
    jobject wire = NULL;
    if (!status) status = wire_from_value(env, s, value, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}

JNIEXPORT jint JNICALL Java_dev_negu_SessionApi_arrayLength(JNIEnv *env, jobject instance, jlong id,
                                                            jlong handle) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return 0;
    NeguValue array;
    size_t len = 0;
    NeguStatus status = handle_to_value(s, handle, &array);
    if (!status) status = negu_array_length(s->ctx, array, &len);
    if (!status && len > INT32_MAX) status = NEGU_ERR_BUDGET_EXCEEDED;
    leave(env, s, status);
    return status ? 0 : (jint)len;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_arrayGet(JNIEnv *env, jobject instance, jlong id,
                                                            jlong handle, jint index) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue array, result;
    bool present = false;
    jobject wire = NULL;
    NeguStatus status = index < 0 ? NEGU_ERR_OUT_OF_BOUNDS : handle_to_value(s, handle, &array);
    if (!status)
        status = negu_array_get(s->ctx, array, (size_t)index, &result, &present);
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, result);
        if (!status) status = wire_from_value(env, s, result, &wire, NULL, NULL, 0);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
    return wire;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_arraySet(JNIEnv *env, jobject instance, jlong id,
                                                         jlong handle, jint index,
                                                         jobject value_wire) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, );
    NeguValue array, value;
    NeguStatus status = index < 0 ? NEGU_ERR_OUT_OF_BOUNDS : handle_to_value(s, handle, &array);
    if (!status) status = decode_wire(env, s, value_wire, &value);
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, array);
        if (!status) status = negu_root_push(s->ctx, value);
        if (!status) status = negu_array_set(s->ctx, array, (size_t)index, value);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
}

JNIEXPORT jint JNICALL Java_dev_negu_SessionApi_arrayPush(JNIEnv *env, jobject instance, jlong id,
                                                          jlong handle, jobject value_wire) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return 0;
    NeguValue array, value;
    size_t len = 0;
    NeguStatus status = handle_to_value(s, handle, &array);
    if (!status) status = decode_wire(env, s, value_wire, &value);
    if (!status) {
        size_t scope = 0;
        status = negu_root_scope_open(s->ctx, &scope);
        int opened = !status;
        if (!status) status = negu_root_push(s->ctx, array);
        if (!status) status = negu_root_push(s->ctx, value);
        if (!status) status = negu_array_push(s->ctx, array, value, &len);
        if (opened) (void)negu_root_scope_close(s->ctx, scope);
    }
    leave(env, s, status);
    return status ? 0 : (jint)len;
}

static jobject invoke_with_wire_args(JNIEnv *env, jlong id, jlong handle,
                                     jobject this_wire, jlong key_handle_unused,
                                     jobject key_wire, jobjectArray args, int mode) {
    (void)key_handle_unused;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue callee, this_val, key;
    NeguValue *arg_vals = NULL;
    size_t arg_count = 0;
    jobject result_wire = NULL;
    NeguStatus status = handle_to_value(s, handle, &callee);
    size_t scope = 0;
    int opened = 0;
    if (!status) {
        status = negu_root_scope_open(s->ctx, &scope);
        if (!status) opened = 1;
    }
    if (!status) status = negu_root_push(s->ctx, callee);
    if (!status && mode == 1) status = decode_wire(env, s, this_wire, &this_val);
    if (!status && mode == 1) status = negu_root_push(s->ctx, this_val);
    if (!status && mode == 2) {
        status = decode_wire(env, s, key_wire, &key);
        if (!status) status = negu_root_push(s->ctx, key);
    }
    if (!status) status = decode_args(env, s, args, &arg_vals, &arg_count);
    NeguValue result;
    if (!status) {
        if (mode == 0) {
            status = negu_construct(s->ctx, callee, arg_vals, arg_count, &result);
        } else if (mode == 1) {
            status = negu_call(s->ctx, callee, this_val, arg_vals, arg_count, &result);
        } else {
            status = negu_call_method(s->ctx, callee, key, arg_vals, arg_count, &result);
        }
    }
    if (!status) status = wire_from_value(env, s, result, &result_wire, NULL, NULL, 0);
    free(arg_vals);
    if (opened) (void)negu_root_scope_close(s->ctx, scope);
    leave(env, s, status);
    return result_wire;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_callFunction(JNIEnv *env, jobject instance,
                                                                jlong id, jlong handle,
                                                                jobject this_wire,
                                                                jobjectArray args) {
    (void)instance;
    return invoke_with_wire_args(env, id, handle, this_wire, 0, NULL, args, 1);
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_callMethod(JNIEnv *env, jobject instance,
                                                              jlong id, jlong handle,
                                                              jobject key_wire,
                                                              jobjectArray args) {
    (void)instance;
    return invoke_with_wire_args(env, id, handle, NULL, 0, key_wire, args, 2);
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_construct(JNIEnv *env, jobject instance,
                                                             jlong id, jlong handle,
                                                             jobjectArray args) {
    (void)instance;
    return invoke_with_wire_args(env, id, handle, NULL, 0, NULL, args, 0);
}

JNIEXPORT jint JNICALL Java_dev_negu_SessionApi_arrayBufferSize(JNIEnv *env, jobject instance,
                                                                jlong id, jlong handle) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return 0;
    NeguValue value;
    size_t size = 0;
    NeguStatus status = handle_to_value(s, handle, &value);
    if (!status) status = negu_arraybuffer_size(s->ctx, value, &size);
    if (!status && size > INT32_MAX) status = NEGU_ERR_BUDGET_EXCEEDED;
    leave(env, s, status);
    return status ? 0 : (jint)size;
}

JNIEXPORT jbyteArray JNICALL Java_dev_negu_SessionApi_arrayBufferRead(JNIEnv *env,
                                                                      jobject instance, jlong id,
                                                                      jlong handle, jint offset,
                                                                      jint length) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return NULL;
    NeguValue value;
    jbyteArray out = NULL;
    NeguStatus status = (offset < 0 || length < 0) ? NEGU_ERR_OUT_OF_BOUNDS
                                                   : handle_to_value(s, handle, &value);
    size_t bound = 0;
    if (!status) status = negu_arraybuffer_size(s->ctx, value, &bound);
    if (!status && ((size_t)offset > bound || (size_t)length > bound - (size_t)offset))
        status = NEGU_ERR_OUT_OF_BOUNDS;
    if (!status) {
        out = (*env)->NewByteArray(env, length);
        if (!out) status = NEGU_ERR_OOM;
    }
    if (!status && length > 0) {
        jbyte *data = (*env)->GetByteArrayElements(env, out, NULL);
        if (!data) {
            status = NEGU_ERR_OOM;
        } else {
            status = negu_arraybuffer_read(s->ctx, value, (size_t)offset, (uint8_t *)data,
                                           (size_t)length);
            (*env)->ReleaseByteArrayElements(env, out, data, 0);
        }
    } else if (!status && length == 0) {
        status = negu_arraybuffer_read(s->ctx, value, (size_t)offset, NULL, 0);
    }
    leave(env, s, status);
    if (status && out) {
        (*env)->DeleteLocalRef(env, out);
        return NULL;
    }
    return out;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_arrayBufferWrite(JNIEnv *env, jobject instance,
                                                                 jlong id, jlong handle,
                                                                 jint offset, jbyteArray bytes) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, );
    NeguValue value;
    NeguStatus status = (offset < 0 || !bytes) ? NEGU_ERR_INVALID_ARG
                                               : handle_to_value(s, handle, &value);
    jsize len = 0;
    jbyte *data = NULL;
    if (!status) {
        len = (*env)->GetArrayLength(env, bytes);
        if (len > 0) {
            data = (*env)->GetByteArrayElements(env, bytes, NULL);
            if (!data) status = NEGU_ERR_OOM;
        }
    }
    if (!status)
        status = negu_arraybuffer_write(s->ctx, value, (size_t)offset, (const uint8_t *)data,
                                        (size_t)len);
    if (data) (*env)->ReleaseByteArrayElements(env, bytes, data, JNI_ABORT);
    leave(env, s, status);
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_releaseHandle(JNIEnv *env, jobject instance,
                                                              jlong id, jlong handle) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, );
    NeguStatus status = release_handle(s, handle);
    leave(env, s, status);
}

static void release_typed_binding(void *data) {
    TypedBinding *b = data;
    JNIEnv *env = environment(b->session);
    if (env && b->callback) {
        (*env)->DeleteGlobalRef(env, b->callback);
        atomic_fetch_sub(&callbacks, 1);
    }
    free(b);
}

static NeguStatus typed_dispatch(JNIEnv *env, TypedBinding *b, jint op, const NeguValue *args,
                                 size_t count, NeguValue *out) {
    Session *s = b->session;
    jclass wc = (*env)->FindClass(env, "dev/negu/WireValue");
    if (!wc) return NEGU_ERR_OOM;
    jobjectArray inputs = (*env)->NewObjectArray(env, (jsize)count, wc, NULL);
    (*env)->DeleteLocalRef(env, wc);
    if (!inputs) return NEGU_ERR_OOM;
    jlong *temps = count ? calloc(count, sizeof *temps) : NULL;
    if (count && !temps) return NEGU_ERR_OOM;
    size_t temp_count = 0;
    NeguStatus status = NEGU_OK;
    for (size_t i = 0; i < count; i++) {
        jobject wire = NULL;
        status = wire_from_value(env, s, args[i], &wire, temps, &temp_count, count);
        if (status) break;
        (*env)->SetObjectArrayElement(env, inputs, (jsize)i, wire);
        if (wire) (*env)->DeleteLocalRef(env, wire);
        if ((*env)->ExceptionCheck(env)) {
            status = NEGU_ERR_EXCEPTION;
            break;
        }
    }
    jobject answer = NULL;
    if (!status) {
        s->callback_depth++;
        answer = (*env)->CallObjectMethod(env, b->callback, b->dispatch, op, inputs);
        s->callback_depth--;
        if ((*env)->ExceptionCheck(env)) status = NEGU_ERR_EXCEPTION;
        else if (!answer) status = op ? NEGU_ERR_NOT_FOUND : NEGU_ERR_TYPE;
    }
    if (!status) status = decode_wire(env, s, answer, out);
    if (answer) (*env)->DeleteLocalRef(env, answer);
    for (size_t i = 0; i < temp_count; i++) (void)release_handle(s, temps[i]);
    free(temps);
    if (inputs) (*env)->DeleteLocalRef(env, inputs);
    return status;
}

static NeguStatus dispatch_host(NeguContext *ctx, TypedBinding *b, jint op,
                                const NeguValue *args, size_t count, NeguValue *out) {
    Session *s = b->session;
    JNIEnv *env = environment(s);
    if (!env || s->failure || ctx != s->ctx) return NEGU_ERR_EXCEPTION;
    int frame = (*env)->PushLocalFrame(env, (jint)(16 + count * 2)) == JNI_OK;
    NeguStatus status = frame ? typed_dispatch(env, b, op, args, count, out) : NEGU_ERR_OOM;
    jthrowable error = (*env)->ExceptionOccurred(env);
    if (error) {
        (*env)->ExceptionClear(env);
        negu_interrupt(s->interrupt);
    }
    s->failure = frame ? (*env)->PopLocalFrame(env, error) : error;
    return s->failure ? NEGU_ERR_EXCEPTION : status;
}

static NeguStatus typed_callback(NeguContext *ctx, NeguValue self, const NeguValue *args,
                                 size_t count, void *data, NeguValue *out) {
    (void)self;
    return dispatch_host(ctx, data, 0, args, count, out);
}

static TypedBinding *new_binding(JNIEnv *env, Session *s, jobject target) {
    if (!target) return NULL;
    TypedBinding *b = calloc(1, sizeof *b);
    if (!b) return NULL;
    b->session = s;
    jclass type = (*env)->GetObjectClass(env, target);
    if (type)
        b->dispatch = (*env)->GetMethodID(env, type, "dispatch",
            "(I[Ldev/negu/WireValue;)Ldev/negu/WireValue;");
    if (b->dispatch) b->callback = (*env)->NewGlobalRef(env, target);
    if (!b->callback) {
        free(b);
        return NULL;
    }
    atomic_fetch_add(&callbacks, 1);
    return b;
}

JNIEXPORT void JNICALL Java_dev_negu_SessionApi_bindTyped(JNIEnv *env, jobject instance, jlong id,
                                                          jstring name, jobject target) {
    (void)instance;
    Session *s = enter(env, id);
    if (!s) return;
    TypedBinding *b = new_binding(env, s, target);
    NeguStatus status = NEGU_ERR_OOM;
    if (b) {
        const char *key = (*env)->GetStringUTFChars(env, name, NULL);
        if (key) {
            status = negu_register_native(s->ctx, key, 0, typed_callback, b, release_typed_binding);
            (*env)->ReleaseStringUTFChars(env, name, key);
        }
        if (status) release_typed_binding(b);
    }
    leave(env, s, status);
}

static NeguStatus host_get(NeguContext *ctx, void *data, NeguValue key, NeguValue *out) {
    return dispatch_host(ctx, data, 1, &key, 1, out);
}

static NeguStatus host_set(NeguContext *ctx, void *data, NeguValue key, NeguValue value) {
    NeguValue args[] = {key, value}, answer;
    bool accepted = false;
    NeguStatus status = dispatch_host(ctx, data, 2, args, 2, &answer);
    if (!status) status = negu_value_as_bool(answer, &accepted);
    if (status) return status;
    return accepted ? NEGU_OK : NEGU_ERR_WRITE_REJECTED;
}

static NeguStatus host_has(NeguContext *ctx, void *data, NeguValue key) {
    NeguValue answer;
    return dispatch_host(ctx, data, 3, &key, 1, &answer);
}

static NeguStatus host_delete(NeguContext *ctx, void *data, NeguValue key) {
    NeguStatus status = host_has(ctx, data, key);
    return status == NEGU_OK ? NEGU_ERR_WRITE_REJECTED : status;
}

static NeguStatus host_keys(NeguContext *ctx, void *data, uint32_t flags, NeguValue *out) {
    (void)flags;
    size_t mark;
    NeguStatus status = negu_root_scope_open(ctx, &mark);
    if (status) return status;
    status = negu_array_new(ctx, 0, out);
    if (!status) status = negu_root_push(ctx, *out);
    for (int64_t i = 0; !status && i <= INT32_MAX; ++i) {
        NeguValue index = negu_value_int32((int32_t)i), key;
        status = dispatch_host(ctx, data, 4, &index, 1, &key);
        if (status == NEGU_ERR_NOT_FOUND) {
            status = NEGU_OK;
            break;
        }
        if (!status) status = negu_array_push(ctx, *out, key, NULL);
    }
    (void)negu_root_scope_close(ctx, mark);
    return status;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_hostNew(JNIEnv *env, jobject instance,
                                                          jlong id, jobject target) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    TypedBinding *binding = new_binding(env, s, target);
    NeguHostObjectOps ops = {
        .struct_size = sizeof ops, .get = host_get, .set = host_set, .has = host_has,
        .delete_fn = host_delete, .keys = host_keys, .finalizer = release_typed_binding
    };
    NeguValue obj;
    jobject wire = NULL;
    NeguStatus status = binding ? negu_host_object_new(s->ctx, 0x4b4f544c494eULL, binding,
                                                       &ops, &obj) : NEGU_ERR_OOM;
    if (!status) status = wire_from_value(env, s, obj, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}

JNIEXPORT jobject JNICALL Java_dev_negu_SessionApi_bufferNew(JNIEnv *env, jobject instance,
                                                            jlong id, jint size) {
    (void)instance;
    TYPED_ENTER_OR_RETURN(env, id, NULL);
    NeguValue buffer;
    jobject wire = NULL;
    NeguStatus status = size < 0 ? NEGU_ERR_INVALID_ARG :
        negu_arraybuffer_new(s->ctx, (size_t)size, &buffer);
    if (!status) status = wire_from_value(env, s, buffer, &wire, NULL, NULL, 0);
    leave(env, s, status);
    return wire;
}
