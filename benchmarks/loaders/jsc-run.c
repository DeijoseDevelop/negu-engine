/* jsc-run — cargador mínimo de JavaScriptCore (libjavascriptcoregtk-4.1) para AG6.
 * Uso: jsc-run [--jitless] <archivo.js>
 * Registra print, hostChecksum y hostTransform.
 */
#include <jsc/jsc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void jsc_print_cb(GPtrArray *args, gpointer user_data) {
    (void)user_data;
    for (guint i = 0; i < args->len; i++) {
        if (i > 0) fputc(' ', stdout);
        JSCValue *val = g_ptr_array_index(args, i);
        char *s = jsc_value_to_string(val);
        if (s) {
            fputs(s, stdout);
            g_free(s);
        }
    }
    fputc('\n', stdout);
}

static gint32 jsc_host_checksum_cb(gint32 a, gint32 b) {
    uint32_t h = (uint32_t)a * 31U + (uint32_t)b * 17U + (uint32_t)(a ^ b);
    return (gint32)h;
}

static gint32 jsc_host_transform_cb(gint32 tag, gint32 val, gint32 w) {
    uint32_t r = ((uint32_t)val * ((uint32_t)w + 1U) + (uint32_t)tag * 13U) & 0x7fffffffU;
    return (gint32)r;
}

static char *read_source(const char *path, gssize *out_len) {
    FILE *f = fopen(path, "rb");
    if (!f) {
        perror("fopen");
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
    char *buf = malloc((size_t)len + 1);
    if (!buf) {
        fclose(f);
        return NULL;
    }
    if (len > 0 && fread(buf, 1, (size_t)len, f) != (size_t)len) {
        free(buf);
        fclose(f);
        return NULL;
    }
    buf[len] = '\0';
    fclose(f);
    *out_len = (gssize)len;
    return buf;
}

int main(int argc, char **argv) {
    gboolean jitless = FALSE;
    const char *path = NULL;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--jitless") == 0) {
            jitless = TRUE;
        } else if (!path) {
            path = argv[i];
        } else {
            fprintf(stderr, "uso: jsc-run [--jitless] <archivo.js>\n");
            return 2;
        }
    }
    if (!path) {
        fprintf(stderr, "uso: jsc-run [--jitless] <archivo.js>\n");
        return 2;
    }
    if (jitless) {
        if (!jsc_options_set_boolean(JSC_OPTIONS_USE_JIT, FALSE)) {
            fprintf(stderr, "error desactivando JIT en JSC\n");
            return 1;
        }
    }
    gssize src_len = 0;
    char *src = read_source(path, &src_len);
    if (!src) {
        return 2;
    }

    JSCContext *ctx = jsc_context_new();
    JSCValue *print_fn = jsc_value_new_function_variadic(
        ctx, "print", G_CALLBACK(jsc_print_cb), NULL, NULL, G_TYPE_NONE);
    jsc_context_set_value(ctx, "print", print_fn);
    g_object_unref(print_fn);

    JSCValue *chk_fn = jsc_value_new_function(
        ctx, "hostChecksum", G_CALLBACK(jsc_host_checksum_cb), NULL, NULL,
        G_TYPE_INT, 2, G_TYPE_INT, G_TYPE_INT);
    jsc_context_set_value(ctx, "hostChecksum", chk_fn);
    g_object_unref(chk_fn);

    JSCValue *tr_fn = jsc_value_new_function(
        ctx, "hostTransform", G_CALLBACK(jsc_host_transform_cb), NULL, NULL,
        G_TYPE_INT, 3, G_TYPE_INT, G_TYPE_INT, G_TYPE_INT);
    jsc_context_set_value(ctx, "hostTransform", tr_fn);
    g_object_unref(tr_fn);

    JSCValue *res = jsc_context_evaluate_with_source_uri(ctx, src, src_len, path, 1);
    free(src);
    int exit_code = 0;
    JSCException *exc = jsc_context_get_exception(ctx);
    if (exc) {
        char *msg = jsc_exception_to_string(exc);
        fprintf(stderr, "%s\n", msg ? msg : "JSC exception");
        g_free(msg);
        exit_code = 1;
    }
    if (res) g_object_unref(res);
    g_object_unref(ctx);
    fflush(stdout);
    return exit_code;
}
