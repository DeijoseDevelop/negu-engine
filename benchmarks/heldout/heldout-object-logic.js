/* Aplicación reservada AG5 (sellada para AQ): máquina de estados de órdenes
 * y reserva/reversión de inventario usando jerarquía de prototipos.
 * ES5 puro, compatible con Nano, Core, Full y todos los rivales. */
function StockItem(sku, avail) {
    this.sku = sku;
    this.avail = avail;
    this.reserved = 0;
    this.shipped = 0;
    this.state = "idle";
}
StockItem.prototype.reserve = function (qty) {
    if (qty <= 0 || this.avail < qty) return false;
    this.avail -= qty;
    this.reserved += qty;
    this.state = "held";
    return true;
};
StockItem.prototype.commit = function (qty) {
    if (this.reserved < qty) return false;
    this.reserved -= qty;
    this.shipped += qty;
    this.state = this.reserved === 0 ? "idle" : "held";
    return true;
};
StockItem.prototype.rollback = function (qty) {
    if (this.reserved < qty) return false;
    this.reserved -= qty;
    this.avail += qty;
    this.state = this.reserved === 0 ? "idle" : "held";
    return true;
};
function PriorityItem(sku, avail, tier) {
    StockItem.call(this, sku, avail);
    this.tier = tier;
}
PriorityItem.prototype = Object.create(StockItem.prototype);
PriorityItem.prototype.constructor = PriorityItem;
PriorityItem.prototype.reserve = function (qty) {
    var limit = this.tier === 2 ? qty : qty + 1;
    if (this.avail < limit) return false;
    return StockItem.prototype.reserve.call(this, qty);
};

function runInventorySim(rounds) {
    var items = [];
    for (var i = 0; i < 64; i++) {
        if ((i & 3) === 0) items.push(new PriorityItem("P" + i, 50 + (i % 40), (i >> 2) & 3));
        else items.push(new StockItem("S" + i, 40 + (i % 35)));
    }
    var okOps = 0;
    var failOps = 0;
    var s = 0x2c4d913;
    for (var r = 0; r < rounds; r++) {
        s = (s * 1103515245 + 12345) & 0x7fffffff;
        var it = items[(s >> 5) & 63];
        var op = (s >> 12) % 3;
        var qty = 1 + ((s >> 16) % 9);
        var ok = (op === 0) ? it.reserve(qty) : ((op === 1) ? it.commit(qty) : it.rollback(qty));
        if (ok) okOps++;
        else failOps++;
    }
    var checksum = 0;
    for (var j = 0; j < items.length; j++) {
        checksum = (checksum + items[j].avail * 3 + items[j].reserved * 5 + items[j].shipped * 7) & 0x7fffffff;
    }
    return okOps + ":" + failOps + ":" + checksum;
}
print(runInventorySim(2500));
