/* Aplicación reservada AG5 (sellada para AQ): pipeline ETL de facturas,
 * líneas fiscales, agrupación por categoría y conciliación determinista.
 * ES5 puro, compatible con Nano, Core, Full y todos los rivales. */
function runInvoicePipeline(batchCount) {
    var rates = [0, 5, 10, 19, 21];
    var cats = ["cloud", "storage", "compute", "network", "support", "audit"];
    var totalCents = 0;
    var totalTax = 0;
    var byCat = {};
    for (var c = 0; c < cats.length; c++) byCat[cats[c]] = 0;
    var seed = 0x51a7f31;
    var invoices = 0;
    for (var b = 0; b < batchCount; b++) {
        for (var i = 0; i < 80; i++) {
            seed = (seed * 1664525 + 1013904223) & 0x7fffffff;
            var lines = 1 + (seed & 3);
            var invSub = 0;
            var invTax = 0;
            for (var l = 0; l < lines; l++) {
                seed = (seed * 1664525 + 1013904223) & 0x7fffffff;
                var cat = cats[(seed >> 4) % cats.length];
                var qty = 1 + ((seed >> 9) % 12);
                var unit = 100 + ((seed >> 13) % 4900);
                var disc = ((seed >> 20) & 7) === 0 ? 10 : 0;
                var net = qty * unit;
                if (disc > 0) net = Math.floor((net * (100 - disc)) / 100);
                var rate = rates[(seed >> 23) % rates.length];
                var tax = Math.floor((net * rate + 50) / 100);
                byCat[cat] += net + tax;
                invSub += net;
                invTax += tax;
            }
            totalCents += invSub;
            totalTax += invTax;
            invoices++;
        }
    }
    var catDigest = 0;
    for (var k = 0; k < cats.length; k++) {
        catDigest = (catDigest + (byCat[cats[k]] % 100003) * (k + 1)) & 0x7fffffff;
    }
    return invoices + ":" + (totalCents % 1000000007) + ":" + (totalTax % 1000000007) + ":" + catDigest;
}
print(runInvoicePipeline(10));
