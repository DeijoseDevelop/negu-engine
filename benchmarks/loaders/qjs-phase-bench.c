/* qjs-phase-bench — sonda de fases y bytes exactos para QuickJS-ng (AG3).
 * Uso:
 *   qjs-phase-bench --calibrate
 *   qjs-phase-bench --file <ruta> --mode bytecode|source [--runs N]
 */
#include "qjs_mem_probe.h"
#include "quickjs-libc.h"
#include <math.h>

static int cmp_u64(const void *a, const void *b) {
    unsigned long long x = *(const unsigned long long *)a;
    unsigned long long y = *(const unsigned long long *)b;
    return (x > y) - (x < y);
}

static unsigned long long median_u64(unsigned long long *vals, size_t n) {
    if (n == 0) return 0;
    qsort(vals, n, sizeof(unsigned long long), cmp_u64);
    size_t mid = n / 2;
    return (n % 2 == 0) ? (vals[mid - 1] + vals[mid]) / 2ULL : vals[mid];
}

static int run_calibration(void) {
    const size_t A = 262144, B = 524288, C = 1048576, D = 2097152;
    const double expected_peak_delta = (double)(A + C + D);

    /* (a) Traza directa sobre JSMallocFunctions */
    QjsMemTracker dt;
    qjs_mem_reset(&dt);
    void *pa = qjs_probe_malloc(&dt, A);
    void *pb = qjs_probe_malloc(&dt, B);
    void *pc = qjs_probe_malloc(&dt, C);
    qjs_probe_free(&dt, pb);
    void *pd = qjs_probe_malloc(&dt, D);
    size_t direct_peak = dt.peak_bytes;
    size_t direct_live_d = dt.live_bytes;
    qjs_probe_free(&dt, pa);
    qjs_probe_free(&dt, pc);
    qjs_probe_free(&dt, pd);
    double direct_err = fabs((double)direct_peak - expected_peak_delta) / expected_peak_delta * 100.0;

    /* (b) Misma traza en JS mediante ArrayBuffer */
    QjsMemTracker jt;
    qjs_mem_reset(&jt);
    JSRuntime *rt = JS_NewRuntime2(&QJS_PROBE_MF, &jt);
    if (!rt) return 1;
    JSContext *ctx = JS_NewContext(rt);
    if (!ctx) {
        JS_FreeRuntime(rt);
        return 1;
    }
    JS_RunGC(rt);
    size_t base_live = jt.live_bytes;
    size_t base_peak = jt.peak_bytes;
    const char *s1 = "var _a = new ArrayBuffer(262144); var _b = new ArrayBuffer(524288); var _c = new ArrayBuffer(1048576);";
    const char *s2 = "_b = null;";
    const char *s3 = "var _d = new ArrayBuffer(2097152);";
    const char *s4 = "_a = null; _c = null; _d = null;";
    JSValue v = JS_Eval(ctx, s1, strlen(s1), "<cal1>", JS_EVAL_TYPE_GLOBAL);
    JS_FreeValue(ctx, v);
    JS_RunGC(rt);
    size_t after_abc = jt.live_bytes;
    v = JS_Eval(ctx, s2, strlen(s2), "<cal2>", JS_EVAL_TYPE_GLOBAL);
    JS_FreeValue(ctx, v);
    JS_RunGC(rt);
    size_t after_free_b = jt.live_bytes;
    v = JS_Eval(ctx, s3, strlen(s3), "<cal3>", JS_EVAL_TYPE_GLOBAL);
    JS_FreeValue(ctx, v);
    size_t after_d = jt.live_bytes;
    size_t peak_after_d = jt.peak_bytes;
    v = JS_Eval(ctx, s4, strlen(s4), "<cal4>", JS_EVAL_TYPE_GLOBAL);
    JS_FreeValue(ctx, v);
    JS_RunGC(rt);
    size_t after_all_free = jt.live_bytes;

    size_t base_ref = base_peak > base_live ? base_peak : base_live;
    size_t js_peak_delta = peak_after_d > base_ref ? peak_after_d - base_ref : 0;
    size_t js_live_delta = after_d > base_live ? after_d - base_live : 0;
    double js_err = fabs((double)js_peak_delta - expected_peak_delta) / expected_peak_delta * 100.0;
    int pass = (direct_err <= 1.0 && js_err <= 1.0 && jt.corrupt_count == 0 && dt.live_bytes == 0);

    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    size_t after_rt_free = jt.live_bytes;

    printf("{\"engine\":\"quickjs-ng\",\"direct_expected_peak_bytes\":%.0f,\"direct_peak_bytes\":%zu,"
           "\"direct_live_d_bytes\":%zu,\"direct_after_free_bytes\":%zu,\"direct_rel_error_pct\":%.6f,"
           "\"js_base_live_bytes\":%zu,\"js_base_peak_bytes\":%zu,\"js_after_abc_bytes\":%zu,"
           "\"js_after_free_b_bytes\":%zu,\"js_freed_b_delta_bytes\":%zu,\"js_after_d_bytes\":%zu,"
           "\"js_peak_after_d_bytes\":%zu,\"js_after_all_free_bytes\":%zu,\"after_rt_free_bytes\":%zu,"
           "\"expected_peak_delta_bytes\":%.0f,\"measured_live_delta_bytes\":%zu,\"measured_peak_delta_bytes\":%zu,"
           "\"rel_error_pct\":%.6f,\"corrupt_count\":%llu,\"pass\":%s}\n",
           expected_peak_delta, direct_peak, direct_live_d, dt.live_bytes, direct_err,
           base_live, base_peak, after_abc, after_free_b,
           after_abc > after_free_b ? after_abc - after_free_b : 0,
           after_d, peak_after_d, after_all_free, after_rt_free,
           expected_peak_delta, js_live_delta, js_peak_delta, js_err,
           (unsigned long long)jt.corrupt_count, pass ? "true" : "false");
    return pass ? 0 : 1;
}

int main(int argc, char **argv) {
    unsigned long long t_main = qjs_now_ns();
    if (argc == 2 && strcmp(argv[1], "--noop") == 0) {
        return 0;
    }
    const char *file = NULL;
    const char *mode = "bytecode";
    int runs = 5;
    int calibrate = 0;
    int single_shot = 0;

    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--calibrate") == 0) {
            calibrate = 1;
        } else if (strcmp(argv[i], "--single-shot") == 0) {
            single_shot = 1;
        } else if (strcmp(argv[i], "--file") == 0 && i + 1 < argc) {
            file = argv[++i];
        } else if (strcmp(argv[i], "--mode") == 0 && i + 1 < argc) {
            mode = argv[++i];
        } else if (strcmp(argv[i], "--runs") == 0 && i + 1 < argc) {
            runs = atoi(argv[++i]);
        } else {
            fprintf(stderr, "opción desconocida: %s\n", argv[i]);
            return 2;
        }
    }
    if (calibrate) {
        return run_calibration();
    }
    if (!file || runs < 1) {
        fprintf(stderr, "uso: qjs-phase-bench --file <ruta> --mode bytecode|source [--runs N] [--single-shot] | --calibrate | --noop\n");
        return 2;
    }
    int is_bc = (strcmp(mode, "bytecode") == 0);

    if (single_shot) {
        unsigned long long t0 = qjs_now_ns();
        size_t input_len = 0;
        uint8_t *buf = qjs_read_file(file, &input_len);
        unsigned long long read_file_ns = qjs_now_ns() - t0;
        if (!buf) {
            fprintf(stderr, "error leyendo %s\n", file);
            return 2;
        }

        QjsMemTracker tr;
        qjs_mem_reset(&tr);

        unsigned long long tc = qjs_now_ns();
        JSRuntime *rt = JS_NewRuntime2(&QJS_PROBE_MF, &tr);
        if (!rt) {
            free(buf);
            return 1;
        }
        js_std_init_handlers(rt);
        JSContext *ctx = JS_NewContext(rt);
        if (!ctx) {
            js_std_free_handlers(rt);
            JS_FreeRuntime(rt);
            free(buf);
            return 1;
        }
        unsigned long long create_ns = qjs_now_ns() - tc;

        unsigned long long trg = qjs_now_ns();
        qjs_register_pure_globals(ctx);
        unsigned long long reg_ns = qjs_now_ns() - trg;

        unsigned long long tl = qjs_now_ns();
        JSValue compiled = is_bc
            ? JS_ReadObject(ctx, buf, input_len, JS_READ_OBJ_BYTECODE)
            : JS_Eval(ctx, (const char *)buf, input_len, file, JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY);
        unsigned long long load_ns = qjs_now_ns() - tl;
        if (JS_IsException(compiled)) {
            js_std_dump_error(ctx);
            JS_FreeContext(ctx);
            js_std_free_handlers(rt);
            JS_FreeRuntime(rt);
            free(buf);
            return 1;
        }

        unsigned long long trun = qjs_now_ns();
        if (JS_VALUE_GET_TAG(compiled) == JS_TAG_MODULE) {
            if (JS_ResolveModule(ctx, compiled) < 0 || js_module_set_import_meta(ctx, compiled, 0, 1) < 0) {
                js_std_dump_error(ctx);
                JS_FreeValue(ctx, compiled);
                JS_FreeContext(ctx);
                js_std_free_handlers(rt);
                JS_FreeRuntime(rt);
                free(buf);
                return 1;
            }
        }
        JSValue res = JS_EvalFunction(ctx, compiled);
        if (JS_IsException(res)) {
            js_std_dump_error(ctx);
            JS_FreeContext(ctx);
            js_std_free_handlers(rt);
            JS_FreeRuntime(rt);
            free(buf);
            return 1;
        }
        JS_FreeValue(ctx, res);
        unsigned long long run_ns = qjs_now_ns() - trun;

        unsigned long long tp = qjs_now_ns();
        int dj = qjs_drain_jobs(rt);
        unsigned long long poll_ns = qjs_now_ns() - tp;
        if (dj < 0) {
            js_std_dump_error(ctx);
            JS_FreeContext(ctx);
            js_std_free_handlers(rt);
            JS_FreeRuntime(rt);
            free(buf);
            return 1;
        }

        unsigned long long td = qjs_now_ns();
        js_std_free_handlers(rt);
        JS_FreeContext(ctx);
        JS_FreeRuntime(rt);
        free(buf);
        unsigned long long destroy_ns = qjs_now_ns() - td;

        unsigned long long phases_sum_ns =
            read_file_ns + create_ns + reg_ns + load_ns + run_ns + poll_ns + destroy_ns;
        unsigned long long main_total_ns = qjs_now_ns() - t_main;

        printf("{\"engine\":\"quickjs-ng\",\"mode\":\"%s\",\"input_bytes\":%zu,"
               "\"read_file_ns\":%llu,\"context_create_ns\":%llu,\"register_host_ns\":%llu,"
               "\"load_or_compile_ns\":%llu,\"run_ns\":%llu,\"poll_jobs_ns\":%llu,"
               "\"destroy_ns\":%llu,\"phases_sum_ns\":%llu,\"main_total_ns\":%llu}\n",
               mode, input_len, read_file_ns, create_ns, reg_ns,
               load_ns, run_ns, poll_ns, destroy_ns, phases_sum_ns, main_total_ns);
        return 0;
    }

    unsigned long long t0 = qjs_now_ns();
    size_t input_len = 0;
    uint8_t *buf = qjs_read_file(file, &input_len);
    unsigned long long read_file_ns = qjs_now_ns() - t0;
    if (!buf) {
        fprintf(stderr, "error leyendo %s\n", file);
        return 2;
    }

    unsigned long long *create_s = calloc((size_t)runs, sizeof(unsigned long long));
    unsigned long long *reg_s = calloc((size_t)runs, sizeof(unsigned long long));
    unsigned long long *load_s = calloc((size_t)runs, sizeof(unsigned long long));
    unsigned long long *run_s = calloc((size_t)runs, sizeof(unsigned long long));
    unsigned long long *poll_s = calloc((size_t)runs, sizeof(unsigned long long));
    unsigned long long *destroy_s = calloc((size_t)runs, sizeof(unsigned long long));
    unsigned long long first_response_ns = 0, main_total_ns = 0;
    size_t live_after_create = 0, live_after_load = 0, live_before_gc = 0;
    size_t peak_before_gc = 0, live_after_gc = 0;
    uint64_t total_req = 0, total_freed = 0, after_rt_free = 0;
    int64_t mu_used = 0, mu_obj = 0, mu_str = 0, mu_atom = 0, mu_shape = 0;
    QjsSmaps sm;
    memset(&sm, 0, sizeof(sm));

    for (int r = 0; r < runs; r++) {
        QjsMemTracker tr;
        qjs_mem_reset(&tr);

        unsigned long long tc = qjs_now_ns();
        JSRuntime *rt = JS_NewRuntime2(&QJS_PROBE_MF, &tr);
        if (!rt) return 1;
        js_std_init_handlers(rt);
        JSContext *ctx = JS_NewContext(rt);
        if (!ctx) return 1;
        create_s[r] = qjs_now_ns() - tc;
        if (r == 0) live_after_create = tr.live_bytes;

        unsigned long long trg = qjs_now_ns();
        qjs_register_pure_globals(ctx);
        reg_s[r] = qjs_now_ns() - trg;

        unsigned long long tl = qjs_now_ns();
        JSValue compiled = is_bc
            ? JS_ReadObject(ctx, buf, input_len, JS_READ_OBJ_BYTECODE)
            : JS_Eval(ctx, (const char *)buf, input_len, file, JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY);
        load_s[r] = qjs_now_ns() - tl;
        if (JS_IsException(compiled)) {
            js_std_dump_error(ctx);
            JS_FreeContext(ctx);
            js_std_free_handlers(rt);
            JS_FreeRuntime(rt);
            free(buf);
            return 1;
        }
        if (r == 0) live_after_load = tr.live_bytes;

        unsigned long long trun = qjs_now_ns();
        JSValue res;
        if (JS_VALUE_GET_TAG(compiled) == JS_TAG_MODULE) {
            if (JS_ResolveModule(ctx, compiled) < 0 || js_module_set_import_meta(ctx, compiled, 0, 1) < 0) {
                js_std_dump_error(ctx);
                JS_FreeValue(ctx, compiled);
                return 1;
            }
        }
        res = JS_EvalFunction(ctx, compiled);
        run_s[r] = qjs_now_ns() - trun;
        if (JS_IsException(res)) {
            js_std_dump_error(ctx);
            return 1;
        }
        JS_FreeValue(ctx, res);

        unsigned long long tp = qjs_now_ns();
        int dj = qjs_drain_jobs(rt);
        poll_s[r] = qjs_now_ns() - tp;
        if (dj < 0) {
            js_std_dump_error(ctx);
            return 1;
        }

        if (r == 0) {
            first_response_ns = load_s[r] + run_s[r] + poll_s[r];
            main_total_ns = qjs_now_ns() - t_main;
            live_before_gc = tr.live_bytes;
            peak_before_gc = tr.peak_bytes;
            total_req = tr.total_requested_bytes;
            total_freed = tr.total_freed_bytes;
            JS_RunGC(rt);
            live_after_gc = tr.live_bytes;
            JSMemoryUsage mu;
            JS_ComputeMemoryUsage(rt, &mu);
            mu_used = mu.memory_used_size;
            mu_obj = mu.obj_size;
            mu_str = mu.str_size;
            mu_atom = mu.atom_size;
            mu_shape = mu.shape_size;
            sm = qjs_read_smaps_self();
        }

        unsigned long long td = qjs_now_ns();
        js_std_free_handlers(rt);
        JS_FreeContext(ctx);
        JS_FreeRuntime(rt);
        destroy_s[r] = qjs_now_ns() - td;
        if (r == 0) after_rt_free = tr.live_bytes;
    }

    printf("{\"engine\":\"quickjs-ng\",\"mode\":\"%s\",\"file\":\"%s\",\"runs\":%d,"
           "\"input_bytes\":%zu,\"read_file_ns\":%llu,"
           "\"context_create_ns\":%llu,\"register_host_ns\":%llu,"
           "\"load_or_compile_ns\":%llu,\"first_response_ns\":%llu,"
           "\"steady_ns\":%llu,\"poll_jobs_ns\":%llu,\"main_total_ns\":%llu,"
           "\"destroy_ns\":%llu,"
           "\"live_after_create_bytes\":%zu,\"live_after_load_bytes\":%zu,"
           "\"live_bytes\":%zu,\"peak_bytes\":%zu,\"live_after_gc_bytes\":%zu,"
           "\"total_requested_bytes\":%llu,\"total_freed_bytes\":%llu,"
           "\"after_rt_free_bytes\":%llu,"
           "\"qjs_memory_used_size\":%lld,\"qjs_obj_size\":%lld,\"qjs_str_size\":%lld,"
           "\"qjs_atom_size\":%lld,\"qjs_shape_size\":%lld,"
           "\"rss_kib\":%llu,\"pss_kib\":%llu,\"private_dirty_kib\":%llu}\n",
           mode, file, runs, input_len, read_file_ns,
           median_u64(create_s, (size_t)runs),
           median_u64(reg_s, (size_t)runs),
           median_u64(load_s, (size_t)runs),
           first_response_ns,
           median_u64(run_s, (size_t)runs),
           median_u64(poll_s, (size_t)runs),
           main_total_ns,
           median_u64(destroy_s, (size_t)runs),
           live_after_create, live_after_load,
           live_before_gc, peak_before_gc, live_after_gc,
           (unsigned long long)total_req, (unsigned long long)total_freed,
           (unsigned long long)after_rt_free,
           (long long)mu_used, (long long)mu_obj, (long long)mu_str,
           (long long)mu_atom, (long long)mu_shape,
           sm.ok ? sm.rss_kib : 0ULL,
           sm.ok ? sm.pss_kib : 0ULL,
           sm.ok ? sm.private_dirty_kib : 0ULL);

    free(create_s);
    free(reg_s);
    free(load_s);
    free(run_s);
    free(poll_s);
    free(destroy_s);
    free(buf);
    return 0;
}
