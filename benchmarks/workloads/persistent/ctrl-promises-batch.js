/* Control Core/Full AG4: 200 cadenas Promise.resolve().then() por lote,
 * drenadas externamente por el host (poll_jobs / JS_ExecutePendingJob). */
var __promAcc = 0;
var __promDone = 0;

function setup() {
    __promAcc = 0;
    __promDone = 0;
}

function resetState() {
    __promAcc = 0;
    __promDone = 0;
}

function runBatch(batchId) {
    __promAcc = 0;
    __promDone = 0;
    for (var i = 1; i <= 200; i++) {
        (function (n) {
            Promise.resolve(n + (batchId & 15))
                .then(function (v) {
                    return v * 2 + 1;
                })
                .then(function (v2) {
                    __promAcc = (__promAcc + v2) | 0;
                    __promDone++;
                });
        })(i);
    }
    return (batchId & 15) + 1;
}

function readBatchResult() {
    return (__promDone === 200) ? (__promAcc & 0x7fffffff) : -1;
}

function verifyFinal(acc, batches) {
    return (typeof acc === "number" && acc > 0 && batches > 0) ? 1 : 0;
}
