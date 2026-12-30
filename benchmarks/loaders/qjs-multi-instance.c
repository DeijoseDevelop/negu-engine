/* qjs-multi-instance — densidad multi-instancia para QuickJS-ng (AG3).
 * Modos: empty-proc | empty | separate (JSRuntime+JSContext por instancia)
 *        | shared-rt (N JSContext dentro de un único JSRuntime).
 */
#include "qjs_mem_probe.h"
#include "quickjs-libc.h"

typedef struct CycleRes {
    int ram_stop;
    double elapsed_ms;
    double avg_live_b;
    double avg_peak_b;
    QjsSmaps after_run;
    QjsSmaps after_gc;
    QjsSmaps after_drop;
} CycleRes;

static int compile_to_bc_buf(const uint8_t *src, size_t len, const char *fname, uint8_t **out_buf, size_t *out_len) {
    JSRuntime *rt = JS_NewRuntime();
    if (!rt) return -1;
    JSContext *ctx = JS_NewContext(rt);
    if (!ctx) {
        JS_FreeRuntime(rt);
        return -1;
    }
    JSValue obj = JS_Eval(ctx, (const char *)src, len, fname, JS_EVAL_TYPE_GLOBAL | JS_EVAL_FLAG_COMPILE_ONLY);
    if (JS_IsException(obj)) {
        js_std_dump_error(ctx);
        JS_FreeContext(ctx);
        JS_FreeRuntime(rt);
        return -1;
    }
    size_t sz = 0;
    uint8_t *bc = JS_WriteObject(ctx, &sz, obj, JS_WRITE_OBJ_BYTECODE);
    JS_FreeValue(ctx, obj);
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    if (!bc) return -1;
    *out_buf = (uint8_t *)malloc(sz);
    if (!*out_buf) {
        free(bc);
        return -1;
    }
    memcpy(*out_buf, bc, sz);
    *out_len = sz;
    return 0;
}

static CycleRes run_cycle(const char *mode, int instances, const uint8_t *bc, size_t bc_len, int invoke_persistent) {
    CycleRes res;
    memset(&res, 0, sizeof(res));
    unsigned long long t0 = qjs_now_ns();
    int is_empty = (strcmp(mode, "empty") == 0);
    int is_shared_rt = (strcmp(mode, "shared-rt") == 0);

    JSRuntime **rts = NULL;
    JSContext **ctxs = calloc((size_t)instances, sizeof(JSContext *));
    QjsMemTracker shared_tr;
    qjs_mem_reset(&shared_tr);
    JSRuntime *shared_rt = NULL;
    QjsMemTracker *trs = NULL;

    if (is_shared_rt) {
        shared_rt = JS_NewRuntime2(&QJS_PROBE_MF, &shared_tr);
        if (!shared_rt) {
            res.ram_stop = 1;
            free(ctxs);
            return res;
        }
        js_std_init_handlers(shared_rt);
    } else {
        rts = calloc((size_t)instances, sizeof(JSRuntime *));
        trs = calloc((size_t)instances, sizeof(QjsMemTracker));
    }

    int created = 0;
    double sum_live = 0.0, sum_peak = 0.0;
    for (int i = 0; i < instances; i++) {
        if (i % 50 == 0 && !qjs_mem_available_ok()) {
            res.ram_stop = 1;
            break;
        }
        JSRuntime *rt = shared_rt;
        if (!is_shared_rt) {
            qjs_mem_reset(&trs[i]);
            rt = JS_NewRuntime2(&QJS_PROBE_MF, &trs[i]);
            if (!rt) {
                res.ram_stop = 1;
                break;
            }
            js_std_init_handlers(rt);
            rts[i] = rt;
        }
        JSContext *ctx = JS_NewContext(rt);
        if (!ctx) {
            res.ram_stop = 1;
            if (!is_shared_rt) {
                js_std_free_handlers(rt);
                JS_FreeRuntime(rt);
                rts[i] = NULL;
            }
            break;
        }
        ctxs[i] = ctx;
        created++;
        if (!is_empty && bc && bc_len > 0) {
            qjs_register_pure_globals(ctx);
            JSValue obj = JS_ReadObject(ctx, bc, bc_len, JS_READ_OBJ_BYTECODE);
            if (!JS_IsException(obj)) {
                JSValue v = JS_EvalFunction(ctx, obj);
                JS_FreeValue(ctx, v);
                if (invoke_persistent) {
                    const char *call = "if (typeof setup === 'function') setup(); if (typeof runBatch === 'function') runBatch(0);";
                    JSValue v2 = JS_Eval(ctx, call, strlen(call), "<batch>", JS_EVAL_TYPE_GLOBAL);
                    JS_FreeValue(ctx, v2);
                }
                qjs_drain_jobs(rt);
            }
        }
        if (!is_shared_rt) {
            sum_live += (double)trs[i].live_bytes;
            sum_peak += (double)trs[i].peak_bytes;
        }
    }

    if (res.ram_stop) {
        for (int i = 0; i < created; i++) {
            if (ctxs[i]) JS_FreeContext(ctxs[i]);
            if (!is_shared_rt && rts[i]) {
                js_std_free_handlers(rts[i]);
                JS_FreeRuntime(rts[i]);
            }
        }
        if (shared_rt) {
            js_std_free_handlers(shared_rt);
            JS_FreeRuntime(shared_rt);
        }
        free(ctxs);
        free(rts);
        free(trs);
        return res;
    }

    res.after_run = qjs_read_smaps_self();
    if (is_shared_rt) {
        JS_RunGC(shared_rt);
        res.avg_live_b = (double)shared_tr.live_bytes / (double)(instances > 0 ? instances : 1);
        res.avg_peak_b = (double)shared_tr.peak_bytes / (double)(instances > 0 ? instances : 1);
    } else {
        for (int i = 0; i < created; i++) {
            JS_RunGC(rts[i]);
        }
        res.avg_live_b = sum_live / (double)(instances > 0 ? instances : 1);
        res.avg_peak_b = sum_peak / (double)(instances > 0 ? instances : 1);
    }
    res.after_gc = qjs_read_smaps_self();
    res.elapsed_ms = (double)(qjs_now_ns() - t0) / 1e6;

    for (int i = 0; i < created; i++) {
        if (ctxs[i]) JS_FreeContext(ctxs[i]);
        if (!is_shared_rt && rts[i]) {
            js_std_free_handlers(rts[i]);
            JS_FreeRuntime(rts[i]);
        }
    }
    if (shared_rt) {
        js_std_free_handlers(shared_rt);
        JS_FreeRuntime(shared_rt);
    }
    res.after_drop = qjs_read_smaps_self();
    free(ctxs);
    free(rts);
    free(trs);
    return res;
}

int main(int argc, char **argv) {
    QjsSmaps base = qjs_read_smaps_self();
    const char *mode = "separate";
    const char *workload = NULL;
    int instances = 100;
    int two_cycles = 0;
    int invoke_persistent = 0;

    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--mode") == 0 && i + 1 < argc) {
            mode = argv[++i];
        } else if (strcmp(argv[i], "--workload") == 0 && i + 1 < argc) {
            workload = argv[++i];
        } else if (strcmp(argv[i], "--instances") == 0 && i + 1 < argc) {
            instances = atoi(argv[++i]);
        } else if (strcmp(argv[i], "--two-cycles") == 0) {
            two_cycles = 1;
        } else if (strcmp(argv[i], "--invoke-persistent") == 0) {
            invoke_persistent = 1;
        } else {
            fprintf(stderr, "opción desconocida: %s\n", argv[i]);
            return 2;
        }
    }

    if (strcmp(mode, "empty-proc") == 0) {
        printf("{\"engine\":\"quickjs-ng\",\"mode\":\"empty-proc\",\"instances\":0,\"status\":\"ok\","
               "\"base_rss_kib\":%llu,\"base_pss_kib\":%llu,\"base_private_dirty_kib\":%llu}\n",
               base.ok ? base.rss_kib : 0ULL,
               base.ok ? base.pss_kib : 0ULL,
               base.ok ? base.private_dirty_kib : 0ULL);
        return 0;
    }

    uint8_t *bc = NULL;
    size_t bc_len = 0;
    if (strcmp(mode, "empty") != 0 && workload) {
        size_t slen = 0;
        uint8_t *src = qjs_read_file(workload, &slen);
        if (!src) {
            fprintf(stderr, "error leyendo %s\n", workload);
            return 2;
        }
        if (compile_to_bc_buf(src, slen, workload, &bc, &bc_len) != 0) {
            free(src);
            return 1;
        }
        free(src);
    }

    CycleRes c1 = run_cycle(mode, instances, bc, bc_len, invoke_persistent);
    if (c1.ram_stop) {
        printf("{\"engine\":\"quickjs-ng\",\"mode\":\"%s\",\"instances\":%d,\"status\":\"pending_ram_limit\"}\n", mode, instances);
        free(bc);
        return 0;
    }
    CycleRes c2;
    memset(&c2, 0, sizeof(c2));
    if (two_cycles) {
        c2 = run_cycle(mode, instances, bc, bc_len, invoke_persistent);
        if (c2.ram_stop) {
            printf("{\"engine\":\"quickjs-ng\",\"mode\":\"%s\",\"instances\":%d,\"status\":\"pending_ram_limit\"}\n", mode, instances);
            free(bc);
            return 0;
        }
    }

    unsigned long long gc_delta_dirty = (c1.after_gc.ok && base.ok && c1.after_gc.private_dirty_kib >= base.private_dirty_kib)
        ? c1.after_gc.private_dirty_kib - base.private_dirty_kib : 0ULL;
    unsigned long long gc_delta_pss = (c1.after_gc.ok && base.ok && c1.after_gc.pss_kib >= base.pss_kib)
        ? c1.after_gc.pss_kib - base.pss_kib : 0ULL;
    double inc_dirty = (double)gc_delta_dirty / (double)(instances > 0 ? instances : 1);

    printf("{\"engine\":\"quickjs-ng\",\"mode\":\"%s\",\"instances\":%d,\"status\":\"ok\",\"shared_image_bytes\":%zu,"
           "\"total_ms\":%.3f,\"avg_alloc_b\":%.0f,\"avg_peak_b\":%.0f,"
           "\"base_rss_kib\":%llu,\"base_pss_kib\":%llu,\"base_private_dirty_kib\":%llu,"
           "\"run_rss_kib\":%llu,\"run_pss_kib\":%llu,\"run_private_dirty_kib\":%llu,"
           "\"gc_rss_kib\":%llu,\"gc_pss_kib\":%llu,\"gc_private_dirty_kib\":%llu,"
           "\"drop_rss_kib\":%llu,\"drop_pss_kib\":%llu,\"drop_private_dirty_kib\":%llu,"
           "\"gc_delta_dirty_kib\":%llu,\"gc_delta_pss_kib\":%llu,\"incremental_dirty_kib_per_ctx\":%.2f",
           mode, instances, bc_len, c1.elapsed_ms, c1.avg_live_b, c1.avg_peak_b,
           base.rss_kib, base.pss_kib, base.private_dirty_kib,
           c1.after_run.rss_kib, c1.after_run.pss_kib, c1.after_run.private_dirty_kib,
           c1.after_gc.rss_kib, c1.after_gc.pss_kib, c1.after_gc.private_dirty_kib,
           c1.after_drop.rss_kib, c1.after_drop.pss_kib, c1.after_drop.private_dirty_kib,
           gc_delta_dirty, gc_delta_pss, inc_dirty);
    if (two_cycles) {
        unsigned long long c2_run_d = c2.after_run.private_dirty_kib >= base.private_dirty_kib ? c2.after_run.private_dirty_kib - base.private_dirty_kib : 0ULL;
        unsigned long long c2_gc_d = c2.after_gc.private_dirty_kib >= base.private_dirty_kib ? c2.after_gc.private_dirty_kib - base.private_dirty_kib : 0ULL;
        unsigned long long c2_drop_d = c2.after_drop.private_dirty_kib >= base.private_dirty_kib ? c2.after_drop.private_dirty_kib - base.private_dirty_kib : 0ULL;
        printf(",\"cycle2_ms\":%.3f,\"cycle2_run_delta_dirty_kib\":%llu,\"cycle2_gc_delta_dirty_kib\":%llu,\"cycle2_drop_delta_dirty_kib\":%llu",
               c2.elapsed_ms, c2_run_d, c2_gc_d, c2_drop_d);
    }
    printf("}\n");
    free(bc);
    return 0;
}
