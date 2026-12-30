/* Programa persistente de desarrollo AG4: puente puro host<->JS con 2500
 * cruces por lote (2000 hostChecksum + 500 hostTransform) sin E/S.
 * ES5 puro (compatible con Nano). */
var __bridgeState = null;

function setup() {
    __bridgeState = { bias: 17, weights: [2, 3, 5, 7, 11, 13, 17, 19] };
}

function resetState() {
    if (__bridgeState) __bridgeState.bias = 17;
}

function runBatch(batchId) {
    if (!__bridgeState) setup();
    var weights = __bridgeState.weights;
    var acc = __bridgeState.bias + (batchId & 31);
    for (var i = 0; i < 2000; i++) {
        acc = hostChecksum(acc & 0xffff, (i * 7 + batchId) & 0xffff) & 0x7fffffff;
    }
    for (var j = 0; j < 500; j++) {
        acc = (acc + hostTransform(j & 7, (acc + j) & 0x3ff, weights[j & 7])) & 0x7fffffff;
    }
    return acc & 0x7fffffff;
}

function verifyFinal(acc, batches) {
    return (typeof acc === "number" && acc >= 0 && batches > 0) ? 1 : 0;
}
