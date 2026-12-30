/* Programa persistente de desarrollo AG4: 16 plugins con estado procesando
 * 400 eventos tipados por lote con manejo de errores y reinicio de estado.
 * ES5 puro (compatible con Nano). */
var __pluginHost = null;

function makePlugin(id) {
    var st = { id: id, hits: 0, total: 0, errs: 0, lastKind: 0 };
    return {
        handle: function (ev) {
            st.hits = (st.hits + 1) | 0;
            st.lastKind = ev.kind;
            if (ev.payload < 0) {
                st.errs = (st.errs + 1) | 0;
                throw new Error("bad_ev");
            }
            var delta = (ev.kind === 0)
                ? (ev.payload + st.id)
                : ((ev.kind === 1) ? (ev.payload * 2 - st.id) : (ev.payload ^ (st.hits & 15)));
            st.total = (st.total + delta) & 0x7fffffff;
            return (st.total + st.hits) & 0xffff;
        },
        reset: function () {
            st.hits = 0;
            st.total = 0;
            st.errs = 0;
            st.lastKind = 0;
        },
        summary: function () {
            return (st.total + st.errs * 7 + st.lastKind) & 0x7fffffff;
        }
    };
}

function setup() {
    var plugins = [];
    for (var i = 0; i < 16; i++) {
        plugins.push(makePlugin(i + 1));
    }
    __pluginHost = { plugins: plugins };
}

function resetState() {
    if (!__pluginHost) return;
    for (var i = 0; i < __pluginHost.plugins.length; i++) {
        __pluginHost.plugins[i].reset();
    }
}

function runBatch(batchId) {
    if (!__pluginHost) setup();
    resetState();
    var plugins = __pluginHost.plugins;
    var acc = 0;
    var errs = 0;
    for (var i = 0; i < 400; i++) {
        var idx = (i + batchId) & 15;
        var ev = {
            kind: (i + batchId) % 3,
            payload: (i % 19 === 0) ? -1 : ((i * 13 + batchId * 7) % 251)
        };
        try {
            acc = (acc + plugins[idx].handle(ev)) | 0;
        } catch (e) {
            errs++;
        }
    }
    var sum = 0;
    for (var p = 0; p < plugins.length; p++) {
        sum = (sum + plugins[p].summary()) | 0;
    }
    return ((acc & 0x3fffff) + (sum & 0x3fffff) + errs * 31) & 0x7fffffff;
}

function verifyFinal(acc, batches) {
    return (typeof acc === "number" && acc >= 0 && batches > 0) ? 1 : 0;
}
