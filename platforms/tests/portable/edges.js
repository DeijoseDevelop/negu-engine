(function () {
    var getterObj = {};
    Object.defineProperty(getterObj, "boom", {
        get: function () { throw new RangeError("getter-boom"); },
        enumerable: true,
        configurable: true
    });
    var setterObj = {};
    Object.defineProperty(setterObj, "value", {
        get: function () { return this.seen; },
        set: function (v) { this.seen = v + 1; },
        enumerable: true,
        configurable: true
    });
    var reentryObj = {};
    Object.defineProperty(reentryObj, "trigger", {
        get: function () { hostCollect(); return 7; },
        enumerable: true,
        configurable: true
    });
    var proxyTarget = { a: 1 };
    var proxy = new Proxy(proxyTarget, {
        get: function (t, k, r) {
            if (k === "boom") throw new TypeError("proxy-boom");
            return Reflect.get(t, k, r);
        },
        set: function (t, k, v, r) {
            if (k === "deny") return false;
            return Reflect.set(t, k, v, r);
        }
    });
    var sym = Symbol("clave");
    var symObj = { plain: 1 };
    symObj[sym] = 9;
    var nulObj = {};
    nulObj["a\u0000b"] = 5;
    var holes = [, undefined, 3];
    var protoBase = { inherited: 7 };
    var protoChild = Object.create(protoBase);
    protoChild.own = 2;
    Object.defineProperty(protoChild, "hidden", {
        value: 4, enumerable: false, configurable: true, writable: true
    });
    var frozen = Object.freeze({ x: 1 });
    var undefObj = { present: undefined };
    var arrow = (x) => x + 1;

    globalThis.throwObj = getterObj;
    globalThis.setterObj = setterObj;
    globalThis.reentryObj = reentryObj;
    globalThis.proxyObj = proxy;
    globalThis.symObj = symObj;
    globalThis.symValue = sym;
    globalThis.nulObj = nulObj;
    globalThis.nulKey = "a\u0000b";
    globalThis.holes = holes;
    globalThis.protoBase = protoBase;
    globalThis.protoChild = protoChild;
    globalThis.frozenObj = frozen;
    globalThis.undefObj = undefObj;
    globalThis.arrowFn = arrow;
    globalThis.bigValue = 123456789012345678901234567890n;
    function Ctor(v) { this.value = v; }
    globalThis.Ctor = Ctor;
    globalThis.useHost = function (o) {
        o.answer = 12;
        var keys = Object.keys(o);
        return o.answer + (keys.length > 0 ? 0 : 100);
    };
    globalThis.typedSubject = { x: 5 };
    globalThis.callTyped = function (v) { return typedEcho(v); };
    return 1;
})();
