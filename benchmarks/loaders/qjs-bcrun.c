/* qjs-bcrun — cargador mínimo de bytecode QuickJS-ng para el laboratorio.
 * Replica el despliegue embebido real (JS_ReadObject + JS_EvalFunction +
 * js_std_loop) que el CLI qjs no ofrece. Sin opciones: qjs-bcrun <archivo.bc>
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include "quickjs.h"
#include "quickjs-libc.h"

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "uso: qjs-bcrun <archivo.bc>\n");
        return 2;
    }
    FILE *f = fopen(argv[1], "rb");
    if (!f) {
        perror("fopen");
        return 2;
    }
    if (fseek(f, 0, SEEK_END) != 0) {
        perror("fseek");
        fclose(f);
        return 2;
    }
    long len = ftell(f);
    if (len <= 0) {
        fprintf(stderr, "archivo vacío o ilegible: %s\n", argv[1]);
        fclose(f);
        return 2;
    }
    if (fseek(f, 0, SEEK_SET) != 0) {
        perror("fseek");
        fclose(f);
        return 2;
    }
    uint8_t *buf = malloc((size_t)len);
    if (!buf || fread(buf, 1, (size_t)len, f) != (size_t)len) {
        fprintf(stderr, "error leyendo %s\n", argv[1]);
        free(buf);
        fclose(f);
        return 2;
    }
    fclose(f);

    JSRuntime *rt = JS_NewRuntime();
    if (!rt) {
        fprintf(stderr, "error creando JSRuntime\n");
        free(buf);
        return 1;
    }
    js_std_init_handlers(rt);
    JSContext *ctx = JS_NewContext(rt);
    if (!ctx) {
        fprintf(stderr, "error creando JSContext\n");
        js_std_free_handlers(rt);
        JS_FreeRuntime(rt);
        free(buf);
        return 1;
    }
    js_std_add_helpers(ctx, 0, NULL);

    JSValue obj = JS_ReadObject(ctx, buf, (size_t)len, JS_READ_OBJ_BYTECODE);
    free(buf);
    int ret = 0;
    if (JS_IsException(obj)) {
        js_std_dump_error(ctx);
        ret = 1;
    } else if (JS_VALUE_GET_TAG(obj) == JS_TAG_MODULE) {
        if (JS_ResolveModule(ctx, obj) < 0) {
            js_std_dump_error(ctx);
            JS_FreeValue(ctx, obj);
            ret = 1;
        } else {
            if (js_module_set_import_meta(ctx, obj, false, true) < 0) {
                js_std_dump_error(ctx);
                JS_FreeValue(ctx, obj);
                ret = 1;
            } else {
                JSValue val = JS_EvalFunction(ctx, obj);
                if (JS_IsException(val)) {
                    js_std_dump_error(ctx);
                    ret = 1;
                } else {
                    JS_FreeValue(ctx, val);
                    if (js_std_loop(ctx) != 0) {
                        js_std_dump_error(ctx);
                        ret = 1;
                    }
                }
            }
        }
    } else {
        JSValue val = JS_EvalFunction(ctx, obj);
        if (JS_IsException(val)) {
            js_std_dump_error(ctx);
            ret = 1;
        } else {
            JS_FreeValue(ctx, val);
            if (js_std_loop(ctx) != 0) {
                js_std_dump_error(ctx);
                ret = 1;
            }
        }
    }
    js_std_free_handlers(rt);
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    return ret;
}
