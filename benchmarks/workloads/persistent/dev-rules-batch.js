/* Programa persistente de desarrollo AG4: evaluación por lotes de 24 reglas
 * sobre 250 registros deterministas. ES5 puro (compatible con Nano). */
var __rulesState = null;

function setup() {
    var tiers = ["bronze", "silver", "gold", "platinum"];
    var regions = ["north", "south", "east", "west"];
    var rules = [];
    for (var r = 0; r < 24; r++) {
        rules.push({
            id: r,
            minAge: 18 + (r % 15),
            minScore: 40 + (r * 7) % 50,
            tierMask: 1 << (r & 3),
            regionMask: 1 << ((r + 1) & 3),
            bonus: (r % 5) * 3 - 4,
            flagLimit: 1 + (r % 4),
            weight: 1 + (r % 7)
        });
    }
    __rulesState = { tiers: tiers, regions: regions, rules: rules, processed: 0 };
}

function resetState() {
    if (__rulesState) {
        __rulesState.processed = 0;
    }
}

function evalRecordRules(rec, rules) {
    var decision = 0;
    var score = rec.baseScore;
    var tierBit = 1 << rec.tierIdx;
    var regBit = 1 << rec.regionIdx;
    for (var k = 0; k < rules.length; k++) {
        var rule = rules[k];
        if (rec.active && rec.age >= rule.minAge && score >= rule.minScore) {
            if ((rule.tierMask & tierBit) !== 0 || (rule.regionMask & regBit) !== 0) {
                score = (score + rule.bonus) | 0;
                if (rec.flags <= rule.flagLimit) {
                    decision = (decision + rule.weight) | 0;
                } else {
                    decision = (decision - 1) | 0;
                }
            }
        }
    }
    return ((decision & 255) + (score & 127)) | 0;
}

function runBatch(batchId) {
    if (!__rulesState) setup();
    var rules = __rulesState.rules;
    var acc = 0;
    var seed = ((batchId | 0) * 1103515245 + 12345) & 0x7fffffff;
    for (var i = 0; i < 250; i++) {
        seed = (seed * 1103515245 + 12345) & 0x7fffffff;
        var rec = {
            active: (seed & 3) !== 0,
            age: 14 + ((seed >> 2) % 45),
            baseScore: 25 + ((seed >> 8) % 80),
            tierIdx: (seed >> 15) & 3,
            regionIdx: (seed >> 17) & 3,
            flags: (seed >> 19) % 6
        };
        acc = (acc + evalRecordRules(rec, rules)) | 0;
    }
    __rulesState.processed += 250;
    return acc & 0x7fffffff;
}

function verifyFinal(acc, batches) {
    return (typeof acc === "number" && acc >= 0 && batches > 0) ? 1 : 0;
}
