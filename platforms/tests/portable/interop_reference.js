// Referencia JS ejecutable del ensayo de interoperabilidad: reproduce sobre el
// mismo objeto las operaciones que el host C11/C++17/Kotlin realizan por la ABI.
(function () {
    var buffer = new ArrayBuffer(24);
    var all = new Uint8Array(buffer);
    all.fill(0xEE);
    var view = new Uint8Array(buffer, 4, 12);
    for (var i = 0; i < 12; i++) view[i] = 0;
    var surface = {
        nested: { value: 1 },
        list: [10, 20, 30],
        buffer: buffer,
        view: view,
        bump: function (delta) {
            return this === surface ? this.nested.value + delta : -999;
        }
    };
    surface.selfCheck = function () {
        var outside = true;
        for (var j = 0; j < 4; j++) if (all[j] !== 0xEE) outside = false;
        for (var k = 16; k < 24; k++) if (all[k] !== 0xEE) outside = false;
        var untouched = true;
        for (var p = 4; p < 16; p++) {
            if (p < 6 || p > 8) if (all[p] !== 0) untouched = false;
        }
        var written = all[6] === 0x11 && all[7] === 0x22 && all[8] === 0x33;
        var listOk = surface.list.length === 4 && surface.list[0] === 10 &&
            surface.list[1] === 20 && surface.list[2] === 30 && surface.list[3] === 40;
        return outside && untouched && written && listOk &&
            surface.nested.value === 41 && surface.bump(1) === 42 ? 1 : 0;
    };
    // Operaciones equivalentes del host:
    surface.nested.value = 41;
    surface.list.push(40);
    new Uint8Array(surface.buffer, 6, 3).set([0x11, 0x22, 0x33]);
    if (surface.bump(1) !== 42) return 0;
    return surface.selfCheck();
})();
