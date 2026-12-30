/* Sonda de memoria y smaps para QuickJS-ng (AG3).
 * Envuelve JSMallocFunctions con cabecera de 16 B alineada para contabilizar
 * bytes exactos solicitados, liberados, vivos y pico antes de GC.
 */
#ifndef NEGU_QJS_MEM_PROBE_H
#define NEGU_QJS_MEM_PROBE_H

#define _POSIX_C_SOURCE 200809L
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "quickjs.h"

#define QJS_PROBE_MAGIC 0x4e454755514a5331ULL

typedef struct QjsAllocHdr {
    size_t requested;
    uint64_t magic;
} QjsAllocHdr;

typedef struct QjsMemTracker {
    size_t live_bytes;
    size_t peak_bytes;
    uint64_t total_requested_bytes;
    uint64_t total_freed_bytes;
    uint64_t alloc_count;
    uint64_t free_count;
    uint64_t realloc_count;
    uint64_t corrupt_count;
} QjsMemTracker;

typedef struct QjsSmaps {
    int ok;
    unsigned long long rss_kib;
    unsigned long long pss_kib;
    unsigned long long private_dirty_kib;
} QjsSmaps;

static inline unsigned long long qjs_now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (unsigned long long)ts.tv_sec * 1000000000ULL + (unsigned long long)ts.tv_nsec;
}

static inline void qjs_mem_reset(QjsMemTracker *t) {
    memset(t, 0, sizeof(*t));
}

static inline void qjs_mem_add(QjsMemTracker *t, size_t n) {
    t->live_bytes += n;
    t->total_requested_bytes += (uint64_t)n;
    if (t->live_bytes > t->peak_bytes) {
        t->peak_bytes = t->live_bytes;
    }
}

static inline void qjs_mem_sub(QjsMemTracker *t, size_t n) {
    if (n <= t->live_bytes) {
        t->live_bytes -= n;
    } else {
        t->corrupt_count++;
        t->live_bytes = 0;
    }
    t->total_freed_bytes += (uint64_t)n;
}

static void *qjs_probe_malloc(void *opaque, size_t size) {
    QjsMemTracker *t = (QjsMemTracker *)opaque;
    if (size > SIZE_MAX - sizeof(QjsAllocHdr)) {
        return NULL;
    }
    QjsAllocHdr *h = (QjsAllocHdr *)malloc(sizeof(QjsAllocHdr) + size);
    if (!h) {
        return NULL;
    }
    h->requested = size;
    h->magic = QJS_PROBE_MAGIC;
    t->alloc_count++;
    qjs_mem_add(t, size);
    return (void *)(h + 1);
}

static void *qjs_probe_calloc(void *opaque, size_t count, size_t size) {
    if (count == 0 || size == 0) {
        return NULL;
    }
    if (count > SIZE_MAX / size) {
        return NULL;
    }
    size_t total = count * size;
    void *ptr = qjs_probe_malloc(opaque, total);
    if (ptr) {
        memset(ptr, 0, total);
    }
    return ptr;
}

static void qjs_probe_free(void *opaque, void *ptr) {
    if (!ptr) {
        return;
    }
    QjsMemTracker *t = (QjsMemTracker *)opaque;
    QjsAllocHdr *h = ((QjsAllocHdr *)ptr) - 1;
    if (h->magic != QJS_PROBE_MAGIC) {
        t->corrupt_count++;
        return;
    }
    size_t req = h->requested;
    h->magic = 0;
    t->free_count++;
    qjs_mem_sub(t, req);
    free(h);
}

static size_t qjs_probe_usable_size(const void *ptr) {
    if (!ptr) {
        return 0;
    }
    const QjsAllocHdr *h = ((const QjsAllocHdr *)ptr) - 1;
    return h->magic == QJS_PROBE_MAGIC ? h->requested : 0;
}

static void *qjs_probe_realloc(void *opaque, void *ptr, size_t size) {
    if (!ptr) {
        return qjs_probe_malloc(opaque, size);
    }
    if (size == 0) {
        qjs_probe_free(opaque, ptr);
        return NULL;
    }
    QjsMemTracker *t = (QjsMemTracker *)opaque;
    QjsAllocHdr *h = ((QjsAllocHdr *)ptr) - 1;
    if (h->magic != QJS_PROBE_MAGIC) {
        t->corrupt_count++;
        return NULL;
    }
    if (size > SIZE_MAX - sizeof(QjsAllocHdr)) {
        return NULL;
    }
    size_t old_req = h->requested;
    QjsAllocHdr *nh = (QjsAllocHdr *)realloc(h, sizeof(QjsAllocHdr) + size);
    if (!nh) {
        return NULL;
    }
    nh->requested = size;
    nh->magic = QJS_PROBE_MAGIC;
    t->realloc_count++;
    qjs_mem_sub(t, old_req);
    qjs_mem_add(t, size);
    return (void *)(nh + 1);
}

static const JSMallocFunctions QJS_PROBE_MF = {
    qjs_probe_calloc,
    qjs_probe_malloc,
    qjs_probe_free,
    qjs_probe_realloc,
    qjs_probe_usable_size,
};

static inline QjsSmaps qjs_read_smaps_self(void) {
    QjsSmaps s;
    memset(&s, 0, sizeof(s));
    FILE *f = fopen("/proc/self/smaps_rollup", "r");
    if (!f) {
        return s;
    }
    char line[256];
    int got = 0;
    while (fgets(line, sizeof(line), f)) {
        unsigned long long v = 0;
        if (sscanf(line, "Rss: %llu kB", &v) == 1) {
            s.rss_kib = v;
            got |= 1;
        } else if (sscanf(line, "Pss: %llu kB", &v) == 1) {
            s.pss_kib = v;
            got |= 2;
        } else if (sscanf(line, "Private_Dirty: %llu kB", &v) == 1) {
            s.private_dirty_kib = v;
            got |= 4;
        }
    }
    fclose(f);
    s.ok = (got == 7);
    return s;
}

static inline int qjs_mem_available_ok(void) {
    FILE *f = fopen("/proc/meminfo", "r");
    if (!f) {
        return 1;
    }
    unsigned long long avail = 0, total = 0;
    char line[256];
    while (fgets(line, sizeof(line), f)) {
        unsigned long long v = 0;
        if (sscanf(line, "MemAvailable: %llu kB", &v) == 1) {
            avail = v;
        } else if (sscanf(line, "MemTotal: %llu kB", &v) == 1) {
            total = v;
        }
    }
    fclose(f);
    return avail >= (4ULL * 1024ULL * 1024ULL) && (total == 0 || avail * 5ULL >= total);
}

static inline uint8_t *qjs_read_file(const char *path, size_t *out_len) {
    FILE *f = fopen(path, "rb");
    if (!f) {
        return NULL;
    }
    if (fseek(f, 0, SEEK_END) != 0) {
        fclose(f);
        return NULL;
    }
    long len = ftell(f);
    if (len < 0) {
        fclose(f);
        return NULL;
    }
    if (fseek(f, 0, SEEK_SET) != 0) {
        fclose(f);
        return NULL;
    }
    uint8_t *buf = (uint8_t *)malloc((size_t)len + 1);
    if (!buf) {
        fclose(f);
        return NULL;
    }
    if (len > 0 && fread(buf, 1, (size_t)len, f) != (size_t)len) {
        free(buf);
        fclose(f);
        return NULL;
    }
    buf[len] = 0;
    fclose(f);
    *out_len = (size_t)len;
    return buf;
}

static inline JSValue qjs_noop_print(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
    (void)ctx;
    (void)this_val;
    (void)argc;
    (void)argv;
    return JS_UNDEFINED;
}

static inline JSValue qjs_host_checksum(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
    (void)this_val;
    int32_t a = 0, b = 0;
    if (argc > 0) JS_ToInt32(ctx, &a, argv[0]);
    if (argc > 1) JS_ToInt32(ctx, &b, argv[1]);
    uint32_t h = (uint32_t)a * 31U + (uint32_t)b * 17U + (uint32_t)(a ^ b);
    return JS_NewInt32(ctx, (int32_t)h);
}

static inline JSValue qjs_host_transform(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
    (void)this_val;
    int32_t tag = 0, val = 0, w = 0;
    if (argc > 0) JS_ToInt32(ctx, &tag, argv[0]);
    if (argc > 1) JS_ToInt32(ctx, &val, argv[1]);
    if (argc > 2) JS_ToInt32(ctx, &w, argv[2]);
    uint32_t r = ((uint32_t)val * ((uint32_t)w + 1U) + (uint32_t)tag * 13U) & 0x7fffffffU;
    return JS_NewInt32(ctx, (int32_t)r);
}

static inline void qjs_register_pure_globals(JSContext *ctx) {
    JSValue g = JS_GetGlobalObject(ctx);
    JS_SetPropertyStr(ctx, g, "print", JS_NewCFunction(ctx, qjs_noop_print, "print", 1));
    JS_SetPropertyStr(ctx, g, "hostChecksum", JS_NewCFunction(ctx, qjs_host_checksum, "hostChecksum", 2));
    JS_SetPropertyStr(ctx, g, "hostTransform", JS_NewCFunction(ctx, qjs_host_transform, "hostTransform", 3));
    JS_FreeValue(ctx, g);
}

static inline int qjs_drain_jobs(JSRuntime *rt) {
    JSContext *pctx = NULL;
    int drained = 0;
    int err;
    while ((err = JS_ExecutePendingJob(rt, &pctx)) > 0) {
        drained++;
        if (drained > 65536) {
            return -2;
        }
    }
    return err < 0 ? -1 : drained;
}

#endif
