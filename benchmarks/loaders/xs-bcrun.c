/* xs-bcrun — cargador mínimo de bytecode precompilado .xsb de Moddable XS (AG6).
 * Lee el formato producido por `xsc -e` (chunks XS_B/VERS/SYMB/CODE) y ejecuta
 * fxRunScript + drenado de promesas sin invocar el parser en tiempo de ejecución.
 */
#include <arpa/inet.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "xsAll.h"
#include "xsScript.h"
#include "xs.h"

void fxAbort(xsMachine *the, int status) {
    if (status == XS_DEBUGGER_EXIT) {
        exit(1);
    }
    if (the->exitStatus) {
        return;
    }
    the->exitStatus = status;
    fxExitToHost(the);
}

void fxConnect(xsMachine *the) { (void)the; }
void fxDisconnect(xsMachine *the) { (void)the; }
void fxReceive(xsMachine *the) { (void)the; }
void fxSend(xsMachine *the, txBoolean more) { (void)the; (void)more; }
txBoolean fxIsReadable(xsMachine *the) { (void)the; return 0; }
txBoolean fxIsConnected(xsMachine *the) { (void)the; return 0; }
void fxCreateMachinePlatform(txMachine *the) {
    the->connection = mxNoSocket;
}
void fxDeleteMachinePlatform(txMachine *the) { (void)the; }
void fxInitializeSharedTimers(void) {}
void fxTerminateSharedTimers(void) {}
void *fxScheduleSharedTimer(txNumber timeout, txNumber interval, txSharedTimerCallback cb, void *refcon, txInteger size) {
    (void)timeout; (void)interval; (void)cb; (void)refcon; (void)size;
    return NULL;
}
void fxRescheduleSharedTimer(txSharedTimer *timer, double timeout, double interval) {
    (void)timer; (void)timeout; (void)interval;
}
void fxUnscheduleSharedTimer(txSharedTimer *timer) {
    (void)timer;
}

void fxQueuePromiseJobs(xsMachine *the) {
    the->promiseJobs = 1;
}

void fxMarkHost(txMachine *the, txMarkRoot markRoot) {
    (void)the;
    (void)markRoot;
}

void fxFulfillModuleFile(txMachine *the) { (void)the; }
void fxRejectModuleFile(txMachine *the) { (void)the; }
txID fxFindModule(txMachine *the, txSlot *realm, txID moduleID, txSlot *slot) {
    (void)the; (void)realm; (void)moduleID; (void)slot;
    return XS_NO_ID;
}
void fxLoadModule(txMachine *the, txSlot *realm, txID moduleID) {
    (void)the; (void)realm; (void)moduleID;
}

static void xs_print_cb(xsMachine *the) {
    xsIntegerValue c = xsToInteger(xsArgc), i;
    xsVars(1);
    xsVar(0) = xsGet(xsGlobal, fxID(the, "String"));
    for (i = 0; i < c; i++) {
        if (i) fputc(' ', stdout);
        xsArg(i) = xsCallFunction1(xsVar(0), xsUndefined, xsArg(i));
        fputs(xsToString(xsArg(i)), stdout);
    }
    fputc('\n', stdout);
}

static void xs_host_checksum_cb(xsMachine *the) {
    int32_t a = xsToInteger(xsArgc) > 0 ? (int32_t)xsToInteger(xsArg(0)) : 0;
    int32_t b = xsToInteger(xsArgc) > 1 ? (int32_t)xsToInteger(xsArg(1)) : 0;
    uint32_t h = (uint32_t)a * 31U + (uint32_t)b * 17U + (uint32_t)(a ^ b);
    xsResult = xsInteger((int32_t)h);
}

static void xs_host_transform_cb(xsMachine *the) {
    int32_t tag = xsToInteger(xsArgc) > 0 ? (int32_t)xsToInteger(xsArg(0)) : 0;
    int32_t val = xsToInteger(xsArgc) > 1 ? (int32_t)xsToInteger(xsArg(1)) : 0;
    int32_t w = xsToInteger(xsArgc) > 2 ? (int32_t)xsToInteger(xsArg(2)) : 0;
    uint32_t r = ((uint32_t)val * ((uint32_t)w + 1U) + (uint32_t)tag * 13U) & 0x7fffffffU;
    xsResult = xsInteger((int32_t)r);
}

static uint32_t read_be32(const uint8_t *p) {
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | (uint32_t)p[3];
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "uso: xs-bcrun <archivo.xsb>\n");
        return 2;
    }
    FILE *f = fopen(argv[1], "rb");
    if (!f) {
        perror("fopen");
        return 2;
    }
    if (fseek(f, 0, SEEK_END) != 0) {
        fclose(f);
        return 2;
    }
    long fsize = ftell(f);
    if (fsize < 16) {
        fprintf(stderr, "archivo .xsb inválido: %s\n", argv[1]);
        fclose(f);
        return 2;
    }
    fseek(f, 0, SEEK_SET);
    uint8_t *buf = (uint8_t *)malloc((size_t)fsize);
    if (!buf || fread(buf, 1, (size_t)fsize, f) != (size_t)fsize) {
        free(buf);
        fclose(f);
        return 2;
    }
    fclose(f);

    uint32_t total = read_be32(buf);
    if (total != (uint32_t)fsize || memcmp(buf + 4, "XS_B", 4) != 0) {
        fprintf(stderr, "cabecera XS_B inválida en %s\n", argv[1]);
        free(buf);
        return 2;
    }

    txScript *script = (txScript *)calloc(1, sizeof(txScript));
    if (!script) {
        free(buf);
        return 2;
    }
    int has_vers = 0, has_symb = 0, has_code = 0;
    size_t off = 8;
    while (off + 8 <= (size_t)fsize) {
        uint32_t clen = read_be32(buf + off);
        if (clen < 8 || off + clen > (size_t)fsize) {
            fprintf(stderr, "chunk .xsb truncado en offset %zu\n", off);
            free(script->symbolsBuffer);
            free(script->codeBuffer);
            free(script);
            free(buf);
            return 2;
        }
        const uint8_t *tag = buf + off + 4;
        uint8_t *payload = buf + off + 8;
        uint32_t plen = clen - 8;
        if (memcmp(tag, "VERS", 4) == 0 && plen >= 4) {
            if (payload[0] != XS_MAJOR_VERSION || payload[1] != XS_MINOR_VERSION || payload[2] != XS_PATCH_VERSION) {
                fprintf(stderr, "versión .xsb incompatible: %u.%u.%u (esperada %d.%d.%d)\n",
                        payload[0], payload[1], payload[2], XS_MAJOR_VERSION, XS_MINOR_VERSION, XS_PATCH_VERSION);
                free(script->symbolsBuffer);
                free(script->codeBuffer);
                free(script);
                free(buf);
                return 2;
            }
            script->version[0] = (txS1)payload[0];
            script->version[1] = (txS1)payload[1];
            script->version[2] = (txS1)payload[2];
            script->version[3] = (txS1)payload[3];
            has_vers = 1;
        } else if (memcmp(tag, "SYMB", 4) == 0) {
            script->symbolsBuffer = (txS1 *)malloc(plen);
            if (!script->symbolsBuffer) { free(script->codeBuffer); free(script); free(buf); return 2; }
            memcpy(script->symbolsBuffer, payload, plen);
            script->symbolsSize = (txSize)plen;
            has_symb = 1;
        } else if (memcmp(tag, "CODE", 4) == 0) {
            script->codeBuffer = (txS1 *)malloc(plen);
            if (!script->codeBuffer) { free(script->symbolsBuffer); free(script); free(buf); return 2; }
            memcpy(script->codeBuffer, payload, plen);
            script->codeSize = (txSize)plen;
            has_code = 1;
        }
        off += clen;
    }
    free(buf);
    if (!has_vers || !has_symb || !has_code) {
        fprintf(stderr, "faltan chunks requeridos en .xsb\n");
        free(script->symbolsBuffer);
        free(script->codeBuffer);
        free(script);
        return 2;
    }

    xsCreation creation = {
        16 * 1024 * 1024,
        16 * 1024 * 1024,
        1 * 1024 * 1024,
        1 * 1024 * 1024,
        256 * 1024,
        1024,
        1024,
        1993,
        127,
        64 * 1024,
        1993,
    };
    xsMachine *machine = xsCreateMachine(&creation, "xs-bcrun", NULL);
    int err = 0;
    xsBeginHost(machine);
    {
        xsTry {
            txSlot *global;
            txSlot *slot;
            txSlot *realm = mxProgram.value.reference->next->value.module.realm;
            mxPush(mxGlobal);
            global = the->stack;
            slot = fxLastProperty(the, fxToInstance(the, global));
            slot = fxNextHostFunctionProperty(the, slot, xs_print_cb, 1, fxID(the, "print"), XS_DONT_ENUM_FLAG);
            slot = fxNextHostFunctionProperty(the, slot, xs_host_checksum_cb, 2, fxID(the, "hostChecksum"), XS_DONT_ENUM_FLAG);
            slot = fxNextHostFunctionProperty(the, slot, xs_host_transform_cb, 3, fxID(the, "hostTransform"), XS_DONT_ENUM_FLAG);
            mxPop();

            /* fxRunScript libera script, symbolsBuffer y codeBuffer vía fxDeleteScript */
            fxRunScript(the, script, mxRealmGlobal(realm), C_NULL, mxRealmClosures(realm)->value.reference, C_NULL, mxProgram.value.reference);
            mxPop();
            while (the->promiseJobs) {
                the->promiseJobs = 0;
                fxRunPromiseJobs(the);
            }
            fxEndJob(the);
        }
        xsCatch {
            fprintf(stderr, "%s\n", xsToString(xsException));
            err = 1;
        }
    }
    xsEndHost(machine);
    xsDeleteMachine(machine);
    fflush(stdout);
    return err;
}
