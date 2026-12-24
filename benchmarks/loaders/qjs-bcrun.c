/* qjs-bcrun — cargador mínimo de bytecode QuickJS-ng para el laboratorio.
 * Replica el despliegue embebido real (JS_ReadObject + JS_EvalFunction)
 * que el CLI qjs no ofrece. Sin opciones: bcrun <archivo.bc>
 */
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
    if (!f) { perror("fopen"); return 2; }
    fseek(f, 0, SEEK_END);
    long len = ftell(f);
    fseek(f, 0, SEEK_SET);
    uint8_t *buf = malloc(len);
    if (!buf || fread(buf, 1, len, f) != (size_t)len) {
        fprintf(stderr, "error leyendo %s\n", argv[1]);
        return 2;
    }
    fclose(f);

    JSRuntime *rt = JS_NewRuntime();
    js_std_init_handlers(rt);
    JSContext *ctx = JS_NewContext(rt);
    js_std_add_helpers(ctx, 0, NULL);

    JSValue obj = JS_ReadObject(ctx, buf, len, JS_READ_OBJ_BYTECODE);
    free(buf);
    int ret = 0;
    if (JS_IsException(obj)) {
        js_std_dump_error(ctx);
        ret = 1;
    } else {
        JSValue val = JS_EvalFunction(ctx, obj);
        if (JS_IsException(val)) {
            js_std_dump_error(ctx);
            ret = 1;
        }
        JS_FreeValue(ctx, val);
    }
    js_std_free_handlers(rt);
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    return ret;
}
