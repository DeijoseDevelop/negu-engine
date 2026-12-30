/* qjs-persistent-bench — arnés espejo para programas persistentes AG4.
 * Sin E/S en el bucle caliente; mide primera respuesta, lotes, trabajo/s,
 * bytes exactos vía QjsMemTracker y smaps_rollup.
 */
#include "qjs_mem_probe.h"
#include "quickjs-libc.h"

static int cmp_u64(const void *a, const void *b) {
    unsigned long long x = *(const unsigned long long *)a;
    unsigned long long y = *(const unsigned long long *)b;
    return (x > y) - (x < y);
}

static unsigned long long pct_u64(const unsigned long long *sorted, size_t n, double p) {
    if (n == 0) return 0;
    size_t idx = (size_t)((double)(n - 1) * p / 100.0 + 0.5);
    if (idx >= n) idx = n - 1;
    return sorted[idx];
}

int main(int argc, char **argv) {
    unsigned long long t_main = qjs_now_ns();
    const char *program = NULL;
    int warmup = 2;
    int batches = 20;
    double work_units = 1.0;

    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--program") == 0 && i + 1 < argc) {
            program = argv[++i];
        } else if (strcmp(argv[i], "--warmup") == 0 && i + 1 < argc) {
            warmup = atoi(argv[++i]);
        } else if (strcmp(argv[i], "--batches") == 0 && i + 1 < argc) {
            batches = atoi(argv[++i]);
        } else if (strcmp(argv[i], "--work-units") == 0 && i + 1 < argc) {
            work_units = atof(argv[++i]);
        } else {
            fprintf(stderr, "opción desconocida: %s\n", argv[i]);
            return 2;
        }
    }
    if (!program || batches < 1) {
        fprintf(stderr, "uso: qjs-persistent-bench --program <ruta> --warmup W --batches B [--work-units U]\n");
        return 2;
    }

    size_t src_len = 0;
    uint8_t *src = qjs_read_file(program, &src_len);
    if (!src) {
        fprintf(stderr, "error leyendo %s\n", program);
        return 2;
    }

    QjsMemTracker tr;
    qjs_mem_reset(&tr);
    unsigned long long t_c = qjs_now_ns();
    JSRuntime *rt = JS_NewRuntime2(&QJS_PROBE_MF, &tr);
    if (!rt) {
        free(src);
        return 1;
    }
    js_std_init_handlers(rt);
    JSContext *ctx = JS_NewContext(rt);
    if (!ctx) {
        js_std_free_handlers(rt);
        JS_FreeRuntime(rt);
        free(src);
        return 1;
    }
    unsigned long long create_ns = qjs_now_ns() - t_c;
    size_t live_after_create = tr.live_bytes;
    qjs_register_pure_globals(ctx);

    /* Precompilar programa y drivers de lote fuera del cronómetro por lote */
    JSValue prog_bc = JS_Eval(ctx, (const char *)src, src_len, program, JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY);
    free(src);
    if (JS_IsException(prog_bc)) {
        js_std_dump_error(ctx);
        return 1;
    }
    size_t total_b = (size_t)(warmup + batches);
    JSValue *batch_bcs = calloc(total_b, sizeof(JSValue));
    char snippet[256];
    for (size_t b = 0; b < total_b; b++) {
        snprintf(snippet, sizeof(snippet),
                 "var __pb_r = runBatch(%zu); if (typeof readBatchResult !== 'function') __pb_acc = (__pb_acc + __pb_r) | 0;",
                 b);
        batch_bcs[b] = JS_Eval(ctx, snippet, strlen(snippet), "<batch>", JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY);
    }
    const char *setup_s = "var __pb_acc = 0; if (typeof setup === 'function') setup();";
    JSValue setup_bc = JS_Eval(ctx, setup_s, strlen(setup_s), "<setup>", JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY);
    const char *read_s = "if (typeof readBatchResult === 'function') __pb_acc = (__pb_acc + readBatchResult()) | 0; __pb_acc & 0x7fffffff;";
    JSValue read_bc = JS_Eval(ctx, read_s, strlen(read_s), "<read>", JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY);

    unsigned long long t_i = qjs_now_ns();
    JSValue v = JS_EvalFunction(ctx, prog_bc);
    if (JS_IsException(v)) {
        js_std_dump_error(ctx);
        return 1;
    }
    JS_FreeValue(ctx, v);
    v = JS_EvalFunction(ctx, setup_bc);
    if (JS_IsException(v)) {
        js_std_dump_error(ctx);
        return 1;
    }
    JS_FreeValue(ctx, v);
    if (qjs_drain_jobs(rt) < 0) {
        js_std_dump_error(ctx);
        return 1;
    }
    unsigned long long install_ns = qjs_now_ns() - t_i;
    size_t live_after_install = tr.live_bytes;

    unsigned long long *batch_ns = calloc((size_t)batches, sizeof(unsigned long long));
    unsigned long long first_response_ns = 0;
    for (size_t b = 0; b < total_b; b++) {
        unsigned long long tb = qjs_now_ns();
        JSValue r = JS_EvalFunction(ctx, batch_bcs[b]);
        if (JS_IsException(r)) {
            js_std_dump_error(ctx);
            return 1;
        }
        JS_FreeValue(ctx, r);
        if (qjs_drain_jobs(rt) < 0) {
            js_std_dump_error(ctx);
            return 1;
        }
        JSValue rr = JS_EvalFunction(ctx, JS_DupValue(ctx, read_bc));
        if (JS_IsException(rr)) {
            js_std_dump_error(ctx);
            return 1;
        }
        JS_FreeValue(ctx, rr);
        unsigned long long dt = qjs_now_ns() - tb;
        if (b == 0) first_response_ns = install_ns + dt;
        if ((int)b >= warmup) batch_ns[(int)b - warmup] = dt;
    }
    JS_FreeValue(ctx, read_bc);
    unsigned long long total_ns = qjs_now_ns() - t_main;

    snprintf(snippet, sizeof(snippet),
             "var __pb_final = __pb_acc & 0x7fffffff; (typeof verifyFinal === 'function' ? verifyFinal(__pb_final, %zu) : 1) + ':' + __pb_final;",
             total_b);
    JSValue ov = JS_Eval(ctx, snippet, strlen(snippet), "<verify>", JS_EVAL_TYPE_GLOBAL);
    const char *ostr = JS_ToCString(ctx, ov);
    char oracle[128];
    snprintf(oracle, sizeof(oracle), "%s", ostr ? ostr : "0:err");
    if (ostr) JS_FreeCString(ctx, ostr);
    JS_FreeValue(ctx, ov);

    size_t peak_bytes = tr.peak_bytes;
    JS_RunGC(rt);
    size_t live_after_gc = tr.live_bytes;
    QjsSmaps sm = qjs_read_smaps_self();

    qsort(batch_ns, (size_t)batches, sizeof(unsigned long long), cmp_u64);
    unsigned long long med_ns = pct_u64(batch_ns, (size_t)batches, 50.0);
    unsigned long long p95_ns = pct_u64(batch_ns, (size_t)batches, 95.0);
    unsigned long long p99_ns = pct_u64(batch_ns, (size_t)batches, 99.0);
    double throughput = med_ns > 0 ? work_units / ((double)med_ns / 1e9) : 0.0;
    int ok = (oracle[0] == '1' && oracle[1] == ':');

    const char *slash = strrchr(program, '/');
    const char *base = slash ? slash + 1 : program;
    printf("{\"engine\":\"quickjs-ng\",\"profile\":\"default\",\"program\":\"%s\","
           "\"warmup\":%d,\"batches\":%d,\"work_units_per_batch\":%.0f,"
           "\"create_ns\":%llu,\"install_ns\":%llu,\"first_response_ns\":%llu,"
           "\"batch_median_ns\":%llu,\"batch_p95_ns\":%llu,\"batch_p99_ns\":%llu,"
           "\"throughput_ops_s\":%.2f,\"total_ns\":%llu,"
           "\"live_after_create_bytes\":%zu,\"live_after_install_bytes\":%zu,"
           "\"peak_bytes\":%zu,\"live_after_gc_bytes\":%zu,"
           "\"rss_kib\":%llu,\"pss_kib\":%llu,\"private_dirty_kib\":%llu,"
           "\"oracle\":\"%s\",\"ok\":%s}\n",
           base, warmup, batches, work_units,
           create_ns, install_ns, first_response_ns,
           med_ns, p95_ns, p99_ns,
           throughput, total_ns,
           live_after_create, live_after_install,
           peak_bytes, live_after_gc,
           sm.ok ? sm.rss_kib : 0ULL,
           sm.ok ? sm.pss_kib : 0ULL,
           sm.ok ? sm.private_dirty_kib : 0ULL,
           oracle, ok ? "true" : "false");

    free(batch_ns);
    free(batch_bcs);
    js_std_free_handlers(rt);
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    return ok ? 0 : 1;
}
