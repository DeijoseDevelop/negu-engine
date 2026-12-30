/* Control Core/Full AG4: grafo reactivo con 32 señales, 64 computados,
 * 16 efectos y 200 propagaciones por lote. ES5 puro (Core/Full y rivales). */
var __react = null;

function makeSignal(initial) {
    var val = initial;
    var subs = [];
    return {
        get: function () { return val; },
        set: function (next) {
            if (next === val) return;
            val = next;
            for (var i = 0; i < subs.length; i++) subs[i]();
        },
        sub: function (fn) { subs.push(fn); }
    };
}

function setup() {
    var sigs = [];
    var comps = [];
    var effects = [];
    var effAcc = 0;
    for (var i = 0; i < 32; i++) sigs.push(makeSignal(i));
    for (var c = 0; c < 64; c++) {
        (function (idx) {
            var a = sigs[idx & 31];
            var b = sigs[(idx + 7) & 31];
            var comp = makeSignal(a.get() + b.get());
            var recompute = function () { comp.set((a.get() * 3 + b.get()) & 0xffff); };
            a.sub(recompute);
            b.sub(recompute);
            comps.push(comp);
        })(c);
    }
    for (var e = 0; e < 16; e++) {
        (function (idx) {
            var src = comps[idx * 4];
            var eff = function () { effAcc = (effAcc + src.get()) & 0x7fffffff; };
            src.sub(eff);
            effects.push(eff);
        })(e);
    }
    __react = { sigs: sigs, comps: comps, effects: effects, getAcc: function () { return effAcc; }, resetAcc: function () { effAcc = 0; } };
}

function resetState() {
    if (!__react) return;
    __react.resetAcc();
    for (var i = 0; i < 32; i++) __react.sigs[i].set(i);
    __react.resetAcc();
}

function runBatch(batchId) {
    if (!__react) setup();
    resetState();
    var sigs = __react.sigs;
    for (var step = 0; step < 200; step++) {
        var idx = (step * 5 + batchId) & 31;
        sigs[idx].set((sigs[idx].get() + step + 1 + (batchId & 7)) & 0x3ff);
    }
    return __react.getAcc() & 0x7fffffff;
}

function verifyFinal(acc, batches) {
    return (typeof acc === "number" && acc >= 0 && batches > 0) ? 1 : 0;
}
