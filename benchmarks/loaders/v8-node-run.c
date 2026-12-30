/* v8-node-run — lanzador mínimo execvp para Node/V8 con preload (AG6).
 * Incluye el arranque de Node; standalone d8 permanece sin evidencia.
 * Uso: v8-node-run [--jitless] <archivo.js>
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#ifndef V8_NODE_PRELOAD_PATH
#error "definir V8_NODE_PRELOAD_PATH"
#endif

int main(int argc, char **argv) {
    char *args[8];
    int n = 0;
    args[n++] = "node";
    if (argc == 3 && strcmp(argv[1], "--jitless") == 0) {
        args[n++] = "--jitless";
        args[n++] = "--require";
        args[n++] = V8_NODE_PRELOAD_PATH;
        args[n++] = argv[2];
    } else if (argc == 2) {
        args[n++] = "--require";
        args[n++] = V8_NODE_PRELOAD_PATH;
        args[n++] = argv[1];
    } else {
        fprintf(stderr, "uso: v8-node-run [--jitless] <archivo.js>\n");
        return 2;
    }
    args[n] = NULL;
    execvp("node", args);
    perror("execvp node");
    return 127;
}
