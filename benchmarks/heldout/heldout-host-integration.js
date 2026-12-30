/* Aplicación reservada AG5 (sellada para AQ): enrutador de solicitudes con
 * limitador de tasa y verificación de token vía capacidades del host (o
 * respaldo determinista puro para verificación standalone en CLI).
 * ES5 puro, compatible con Nano, Core, Full y todos los rivales. */
function __fallbackClockStep(delta) {
    __fbClock = (__fbClock + delta) | 0;
    return __fbClock;
}
function __fallbackVerifyToken(key, nonce) {
    return (((key * 2654435761) ^ (nonce * 40503)) & 255) < 180 ? 1 : 0;
}
var __fbClock = 1000;

function runGateway(reqs) {
    var clockFn = (typeof hostClockStep === "function") ? hostClockStep : __fallbackClockStep;
    var verifyFn = (typeof hostVerifyToken === "function") ? hostVerifyToken : __fallbackVerifyToken;
    var routes = ["/v1/orders", "/v1/health", "/v1/items", "/v1/auth"];
    var buckets = {};
    var allowed = 0;
    var limited = 0;
    var denied = 0;
    var lastTick = 0;
    for (var i = 0; i < reqs; i++) {
        var tick = clockFn((i % 5) + 1);
        lastTick = tick;
        var tenant = "t" + (i & 15);
        var route = routes[(i * 3) & 3];
        var b = buckets[tenant];
        if (!b) {
            b = { tokens: 5, last: tick };
            buckets[tenant] = b;
        }
        if (tick - b.last >= 12) {
            b.tokens = Math.min(5, b.tokens + 2);
            b.last = tick;
        }
        if (route !== "/v1/health" && !verifyFn((i & 15) + 11, i * 17 + 3)) {
            denied++;
            continue;
        }
        if (b.tokens <= 0) {
            limited++;
            continue;
        }
        b.tokens--;
        allowed++;
    }
    return allowed + ":" + limited + ":" + denied + ":" + (lastTick & 0xffff);
}
print(runGateway(1200));
