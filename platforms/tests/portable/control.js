globalThis.total = (globalThis.total || 0) + hostValue();
globalThis.settled = 0;
Promise.resolve(hostValue()).then(function (value) { globalThis.settled = value; });
globalThis.text = "A\u0000😀";
globalThis.total;
