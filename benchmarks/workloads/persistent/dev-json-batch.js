/* Programa persistente de desarrollo AG4: transformación y roundtrip de
 * 60 documentos JSON estructurados por lote. ES5 puro (compatible con Nano). */
var __jsonState = null;

function setup() {
    __jsonState = {
        prefixes: ["alpha", "beta", "gamma", "delta"],
        docs: 0
    };
}

function resetState() {
    if (__jsonState) __jsonState.docs = 0;
}

function hashText(s) {
    var h = 2166136261 | 0;
    for (var i = 0; i < s.length; i++) {
        h ^= s.charCodeAt(i);
        h = (h + (h << 1) + (h << 4) + (h << 7) + (h << 8) + (h << 24)) | 0;
    }
    return h & 0x7fffffff;
}

function runBatch(batchId) {
    if (!__jsonState) setup();
    var prefixes = __jsonState.prefixes;
    var acc = 0;
    for (var i = 0; i < 60; i++) {
        var idx = batchId * 60 + i;
        var doc = {
            id: idx,
            kind: prefixes[i & 3],
            ok: (i & 1) === 0,
            metrics: { count: (i * 7) % 97, ratio: (i % 10) * 0.25 },
            tags: ["t" + (i & 7), "b" + (batchId & 3), "g" + (i % 5)],
            items: [
                { sku: "S" + (i % 13), qty: (i % 4) + 1 },
                { sku: "P" + (i % 11), qty: (batchId % 3) + 1 }
            ]
        };
        var raw = JSON.stringify(doc);
        var parsed = JSON.parse(raw);
        var sumQty = parsed.items[0].qty + parsed.items[1].qty;
        var out = JSON.stringify({
            id: parsed.id,
            k: parsed.kind,
            q: sumQty,
            n: parsed.tags.length
        });
        acc = (acc + (hashText(out) & 0xffff) + parsed.metrics.count + sumQty) | 0;
    }
    __jsonState.docs += 60;
    return acc & 0x7fffffff;
}

function verifyFinal(acc, batches) {
    return (typeof acc === "number" && acc >= 0 && batches > 0) ? 1 : 0;
}
