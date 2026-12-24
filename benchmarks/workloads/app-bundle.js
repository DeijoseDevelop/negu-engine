// Payload sintético determinista: 80 módulos estilo framework, sin eval.
var modules = [];
modules.push((function() {
  function helper0a(x) { return (x * 3 + 0) % 1000; }
  function helper0b(s) { return s + "_v0" + helper0a(s.length); }
  function helper0c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 1;
    return acc % 9973;
  }
  var state0 = { count: 0, tags: ["m0", "grp0"], weight: 0.5 };
  function makeHandler0(base) {
    var captured = base + 0;
    return function(v) { return v + captured + helper0a(base); };
  }
  return {
    id: 0,
    init: function(seed) { state0.count = helper0a(seed); return this; },
    run: function(input) {
      var h = makeHandler0(input);
      return helper0c([input, h(1), h(2)]) + state0.count + helper0b("x").length;
    }
  };
})());
modules.push((function() {
  function helper1a(x) { return (x * 4 + 7) % 1000; }
  function helper1b(s) { return s + "_v1" + helper1a(s.length); }
  function helper1c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 2;
    return acc % 9973;
  }
  var state1 = { count: 0, tags: ["m1", "grp1"], weight: 1.5 };
  function makeHandler1(base) {
    var captured = base + 1;
    return function(v) { return v + captured + helper1a(base); };
  }
  return {
    id: 1,
    init: function(seed) { state1.count = helper1a(seed); return this; },
    run: function(input) {
      var h = makeHandler1(input);
      return helper1c([input, h(1), h(2)]) + state1.count + helper1b("x").length;
    }
  };
})());
modules.push((function() {
  function helper2a(x) { return (x * 5 + 14) % 1000; }
  function helper2b(s) { return s + "_v2" + helper2a(s.length); }
  function helper2c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 3;
    return acc % 9973;
  }
  var state2 = { count: 0, tags: ["m2", "grp2"], weight: 2.5 };
  function makeHandler2(base) {
    var captured = base + 2;
    return function(v) { return v + captured + helper2a(base); };
  }
  return {
    id: 2,
    init: function(seed) { state2.count = helper2a(seed); return this; },
    run: function(input) {
      var h = makeHandler2(input);
      return helper2c([input, h(1), h(2)]) + state2.count + helper2b("x").length;
    }
  };
})());
modules.push((function() {
  function helper3a(x) { return (x * 6 + 21) % 1000; }
  function helper3b(s) { return s + "_v3" + helper3a(s.length); }
  function helper3c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 4;
    return acc % 9973;
  }
  var state3 = { count: 0, tags: ["m3", "grp3"], weight: 3.5 };
  function makeHandler3(base) {
    var captured = base + 3;
    return function(v) { return v + captured + helper3a(base); };
  }
  return {
    id: 3,
    init: function(seed) { state3.count = helper3a(seed); return this; },
    run: function(input) {
      var h = makeHandler3(input);
      return helper3c([input, h(1), h(2)]) + state3.count + helper3b("x").length;
    }
  };
})());
modules.push((function() {
  function helper4a(x) { return (x * 7 + 28) % 1000; }
  function helper4b(s) { return s + "_v4" + helper4a(s.length); }
  function helper4c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 5;
    return acc % 9973;
  }
  var state4 = { count: 0, tags: ["m4", "grp4"], weight: 4.5 };
  function makeHandler4(base) {
    var captured = base + 4;
    return function(v) { return v + captured + helper4a(base); };
  }
  return {
    id: 4,
    init: function(seed) { state4.count = helper4a(seed); return this; },
    run: function(input) {
      var h = makeHandler4(input);
      return helper4c([input, h(1), h(2)]) + state4.count + helper4b("x").length;
    }
  };
})());
modules.push((function() {
  function helper5a(x) { return (x * 8 + 35) % 1000; }
  function helper5b(s) { return s + "_v5" + helper5a(s.length); }
  function helper5c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 6;
    return acc % 9973;
  }
  var state5 = { count: 0, tags: ["m5", "grp0"], weight: 5.5 };
  function makeHandler5(base) {
    var captured = base + 5;
    return function(v) { return v + captured + helper5a(base); };
  }
  return {
    id: 5,
    init: function(seed) { state5.count = helper5a(seed); return this; },
    run: function(input) {
      var h = makeHandler5(input);
      return helper5c([input, h(1), h(2)]) + state5.count + helper5b("x").length;
    }
  };
})());
modules.push((function() {
  function helper6a(x) { return (x * 9 + 42) % 1000; }
  function helper6b(s) { return s + "_v6" + helper6a(s.length); }
  function helper6c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 7;
    return acc % 9973;
  }
  var state6 = { count: 0, tags: ["m6", "grp1"], weight: 6.5 };
  function makeHandler6(base) {
    var captured = base + 6;
    return function(v) { return v + captured + helper6a(base); };
  }
  return {
    id: 6,
    init: function(seed) { state6.count = helper6a(seed); return this; },
    run: function(input) {
      var h = makeHandler6(input);
      return helper6c([input, h(1), h(2)]) + state6.count + helper6b("x").length;
    }
  };
})());
modules.push((function() {
  function helper7a(x) { return (x * 10 + 49) % 1000; }
  function helper7b(s) { return s + "_v7" + helper7a(s.length); }
  function helper7c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 8;
    return acc % 9973;
  }
  var state7 = { count: 0, tags: ["m7", "grp2"], weight: 7.5 };
  function makeHandler7(base) {
    var captured = base + 7;
    return function(v) { return v + captured + helper7a(base); };
  }
  return {
    id: 7,
    init: function(seed) { state7.count = helper7a(seed); return this; },
    run: function(input) {
      var h = makeHandler7(input);
      return helper7c([input, h(1), h(2)]) + state7.count + helper7b("x").length;
    }
  };
})());
modules.push((function() {
  function helper8a(x) { return (x * 11 + 56) % 1000; }
  function helper8b(s) { return s + "_v8" + helper8a(s.length); }
  function helper8c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 9;
    return acc % 9973;
  }
  var state8 = { count: 0, tags: ["m8", "grp3"], weight: 8.5 };
  function makeHandler8(base) {
    var captured = base + 8;
    return function(v) { return v + captured + helper8a(base); };
  }
  return {
    id: 8,
    init: function(seed) { state8.count = helper8a(seed); return this; },
    run: function(input) {
      var h = makeHandler8(input);
      return helper8c([input, h(1), h(2)]) + state8.count + helper8b("x").length;
    }
  };
})());
modules.push((function() {
  function helper9a(x) { return (x * 12 + 63) % 1000; }
  function helper9b(s) { return s + "_v9" + helper9a(s.length); }
  function helper9c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 10;
    return acc % 9973;
  }
  var state9 = { count: 0, tags: ["m9", "grp4"], weight: 9.5 };
  function makeHandler9(base) {
    var captured = base + 9;
    return function(v) { return v + captured + helper9a(base); };
  }
  return {
    id: 9,
    init: function(seed) { state9.count = helper9a(seed); return this; },
    run: function(input) {
      var h = makeHandler9(input);
      return helper9c([input, h(1), h(2)]) + state9.count + helper9b("x").length;
    }
  };
})());
modules.push((function() {
  function helper10a(x) { return (x * 13 + 70) % 1000; }
  function helper10b(s) { return s + "_v10" + helper10a(s.length); }
  function helper10c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 11;
    return acc % 9973;
  }
  var state10 = { count: 0, tags: ["m10", "grp0"], weight: 10.5 };
  function makeHandler10(base) {
    var captured = base + 10;
    return function(v) { return v + captured + helper10a(base); };
  }
  return {
    id: 10,
    init: function(seed) { state10.count = helper10a(seed); return this; },
    run: function(input) {
      var h = makeHandler10(input);
      return helper10c([input, h(1), h(2)]) + state10.count + helper10b("x").length;
    }
  };
})());
modules.push((function() {
  function helper11a(x) { return (x * 14 + 77) % 1000; }
  function helper11b(s) { return s + "_v11" + helper11a(s.length); }
  function helper11c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 12;
    return acc % 9973;
  }
  var state11 = { count: 0, tags: ["m11", "grp1"], weight: 11.5 };
  function makeHandler11(base) {
    var captured = base + 11;
    return function(v) { return v + captured + helper11a(base); };
  }
  return {
    id: 11,
    init: function(seed) { state11.count = helper11a(seed); return this; },
    run: function(input) {
      var h = makeHandler11(input);
      return helper11c([input, h(1), h(2)]) + state11.count + helper11b("x").length;
    }
  };
})());
modules.push((function() {
  function helper12a(x) { return (x * 15 + 84) % 1000; }
  function helper12b(s) { return s + "_v12" + helper12a(s.length); }
  function helper12c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 13;
    return acc % 9973;
  }
  var state12 = { count: 0, tags: ["m12", "grp2"], weight: 12.5 };
  function makeHandler12(base) {
    var captured = base + 12;
    return function(v) { return v + captured + helper12a(base); };
  }
  return {
    id: 12,
    init: function(seed) { state12.count = helper12a(seed); return this; },
    run: function(input) {
      var h = makeHandler12(input);
      return helper12c([input, h(1), h(2)]) + state12.count + helper12b("x").length;
    }
  };
})());
modules.push((function() {
  function helper13a(x) { return (x * 16 + 91) % 1000; }
  function helper13b(s) { return s + "_v13" + helper13a(s.length); }
  function helper13c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 14;
    return acc % 9973;
  }
  var state13 = { count: 0, tags: ["m13", "grp3"], weight: 13.5 };
  function makeHandler13(base) {
    var captured = base + 13;
    return function(v) { return v + captured + helper13a(base); };
  }
  return {
    id: 13,
    init: function(seed) { state13.count = helper13a(seed); return this; },
    run: function(input) {
      var h = makeHandler13(input);
      return helper13c([input, h(1), h(2)]) + state13.count + helper13b("x").length;
    }
  };
})());
modules.push((function() {
  function helper14a(x) { return (x * 17 + 98) % 1000; }
  function helper14b(s) { return s + "_v14" + helper14a(s.length); }
  function helper14c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 15;
    return acc % 9973;
  }
  var state14 = { count: 0, tags: ["m14", "grp4"], weight: 14.5 };
  function makeHandler14(base) {
    var captured = base + 14;
    return function(v) { return v + captured + helper14a(base); };
  }
  return {
    id: 14,
    init: function(seed) { state14.count = helper14a(seed); return this; },
    run: function(input) {
      var h = makeHandler14(input);
      return helper14c([input, h(1), h(2)]) + state14.count + helper14b("x").length;
    }
  };
})());
modules.push((function() {
  function helper15a(x) { return (x * 18 + 105) % 1000; }
  function helper15b(s) { return s + "_v15" + helper15a(s.length); }
  function helper15c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 16;
    return acc % 9973;
  }
  var state15 = { count: 0, tags: ["m15", "grp0"], weight: 15.5 };
  function makeHandler15(base) {
    var captured = base + 15;
    return function(v) { return v + captured + helper15a(base); };
  }
  return {
    id: 15,
    init: function(seed) { state15.count = helper15a(seed); return this; },
    run: function(input) {
      var h = makeHandler15(input);
      return helper15c([input, h(1), h(2)]) + state15.count + helper15b("x").length;
    }
  };
})());
modules.push((function() {
  function helper16a(x) { return (x * 19 + 112) % 1000; }
  function helper16b(s) { return s + "_v16" + helper16a(s.length); }
  function helper16c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 17;
    return acc % 9973;
  }
  var state16 = { count: 0, tags: ["m16", "grp1"], weight: 16.5 };
  function makeHandler16(base) {
    var captured = base + 16;
    return function(v) { return v + captured + helper16a(base); };
  }
  return {
    id: 16,
    init: function(seed) { state16.count = helper16a(seed); return this; },
    run: function(input) {
      var h = makeHandler16(input);
      return helper16c([input, h(1), h(2)]) + state16.count + helper16b("x").length;
    }
  };
})());
modules.push((function() {
  function helper17a(x) { return (x * 20 + 119) % 1000; }
  function helper17b(s) { return s + "_v17" + helper17a(s.length); }
  function helper17c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 18;
    return acc % 9973;
  }
  var state17 = { count: 0, tags: ["m17", "grp2"], weight: 17.5 };
  function makeHandler17(base) {
    var captured = base + 17;
    return function(v) { return v + captured + helper17a(base); };
  }
  return {
    id: 17,
    init: function(seed) { state17.count = helper17a(seed); return this; },
    run: function(input) {
      var h = makeHandler17(input);
      return helper17c([input, h(1), h(2)]) + state17.count + helper17b("x").length;
    }
  };
})());
modules.push((function() {
  function helper18a(x) { return (x * 21 + 126) % 1000; }
  function helper18b(s) { return s + "_v18" + helper18a(s.length); }
  function helper18c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 19;
    return acc % 9973;
  }
  var state18 = { count: 0, tags: ["m18", "grp3"], weight: 18.5 };
  function makeHandler18(base) {
    var captured = base + 18;
    return function(v) { return v + captured + helper18a(base); };
  }
  return {
    id: 18,
    init: function(seed) { state18.count = helper18a(seed); return this; },
    run: function(input) {
      var h = makeHandler18(input);
      return helper18c([input, h(1), h(2)]) + state18.count + helper18b("x").length;
    }
  };
})());
modules.push((function() {
  function helper19a(x) { return (x * 22 + 133) % 1000; }
  function helper19b(s) { return s + "_v19" + helper19a(s.length); }
  function helper19c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 20;
    return acc % 9973;
  }
  var state19 = { count: 0, tags: ["m19", "grp4"], weight: 19.5 };
  function makeHandler19(base) {
    var captured = base + 19;
    return function(v) { return v + captured + helper19a(base); };
  }
  return {
    id: 19,
    init: function(seed) { state19.count = helper19a(seed); return this; },
    run: function(input) {
      var h = makeHandler19(input);
      return helper19c([input, h(1), h(2)]) + state19.count + helper19b("x").length;
    }
  };
})());
modules.push((function() {
  function helper20a(x) { return (x * 23 + 140) % 1000; }
  function helper20b(s) { return s + "_v20" + helper20a(s.length); }
  function helper20c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 21;
    return acc % 9973;
  }
  var state20 = { count: 0, tags: ["m20", "grp0"], weight: 20.5 };
  function makeHandler20(base) {
    var captured = base + 20;
    return function(v) { return v + captured + helper20a(base); };
  }
  return {
    id: 20,
    init: function(seed) { state20.count = helper20a(seed); return this; },
    run: function(input) {
      var h = makeHandler20(input);
      return helper20c([input, h(1), h(2)]) + state20.count + helper20b("x").length;
    }
  };
})());
modules.push((function() {
  function helper21a(x) { return (x * 24 + 147) % 1000; }
  function helper21b(s) { return s + "_v21" + helper21a(s.length); }
  function helper21c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 22;
    return acc % 9973;
  }
  var state21 = { count: 0, tags: ["m21", "grp1"], weight: 21.5 };
  function makeHandler21(base) {
    var captured = base + 21;
    return function(v) { return v + captured + helper21a(base); };
  }
  return {
    id: 21,
    init: function(seed) { state21.count = helper21a(seed); return this; },
    run: function(input) {
      var h = makeHandler21(input);
      return helper21c([input, h(1), h(2)]) + state21.count + helper21b("x").length;
    }
  };
})());
modules.push((function() {
  function helper22a(x) { return (x * 25 + 154) % 1000; }
  function helper22b(s) { return s + "_v22" + helper22a(s.length); }
  function helper22c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 23;
    return acc % 9973;
  }
  var state22 = { count: 0, tags: ["m22", "grp2"], weight: 22.5 };
  function makeHandler22(base) {
    var captured = base + 22;
    return function(v) { return v + captured + helper22a(base); };
  }
  return {
    id: 22,
    init: function(seed) { state22.count = helper22a(seed); return this; },
    run: function(input) {
      var h = makeHandler22(input);
      return helper22c([input, h(1), h(2)]) + state22.count + helper22b("x").length;
    }
  };
})());
modules.push((function() {
  function helper23a(x) { return (x * 26 + 161) % 1000; }
  function helper23b(s) { return s + "_v23" + helper23a(s.length); }
  function helper23c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 24;
    return acc % 9973;
  }
  var state23 = { count: 0, tags: ["m23", "grp3"], weight: 23.5 };
  function makeHandler23(base) {
    var captured = base + 23;
    return function(v) { return v + captured + helper23a(base); };
  }
  return {
    id: 23,
    init: function(seed) { state23.count = helper23a(seed); return this; },
    run: function(input) {
      var h = makeHandler23(input);
      return helper23c([input, h(1), h(2)]) + state23.count + helper23b("x").length;
    }
  };
})());
modules.push((function() {
  function helper24a(x) { return (x * 27 + 168) % 1000; }
  function helper24b(s) { return s + "_v24" + helper24a(s.length); }
  function helper24c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 25;
    return acc % 9973;
  }
  var state24 = { count: 0, tags: ["m24", "grp4"], weight: 24.5 };
  function makeHandler24(base) {
    var captured = base + 24;
    return function(v) { return v + captured + helper24a(base); };
  }
  return {
    id: 24,
    init: function(seed) { state24.count = helper24a(seed); return this; },
    run: function(input) {
      var h = makeHandler24(input);
      return helper24c([input, h(1), h(2)]) + state24.count + helper24b("x").length;
    }
  };
})());
modules.push((function() {
  function helper25a(x) { return (x * 28 + 175) % 1000; }
  function helper25b(s) { return s + "_v25" + helper25a(s.length); }
  function helper25c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 26;
    return acc % 9973;
  }
  var state25 = { count: 0, tags: ["m25", "grp0"], weight: 25.5 };
  function makeHandler25(base) {
    var captured = base + 25;
    return function(v) { return v + captured + helper25a(base); };
  }
  return {
    id: 25,
    init: function(seed) { state25.count = helper25a(seed); return this; },
    run: function(input) {
      var h = makeHandler25(input);
      return helper25c([input, h(1), h(2)]) + state25.count + helper25b("x").length;
    }
  };
})());
modules.push((function() {
  function helper26a(x) { return (x * 29 + 182) % 1000; }
  function helper26b(s) { return s + "_v26" + helper26a(s.length); }
  function helper26c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 27;
    return acc % 9973;
  }
  var state26 = { count: 0, tags: ["m26", "grp1"], weight: 26.5 };
  function makeHandler26(base) {
    var captured = base + 26;
    return function(v) { return v + captured + helper26a(base); };
  }
  return {
    id: 26,
    init: function(seed) { state26.count = helper26a(seed); return this; },
    run: function(input) {
      var h = makeHandler26(input);
      return helper26c([input, h(1), h(2)]) + state26.count + helper26b("x").length;
    }
  };
})());
modules.push((function() {
  function helper27a(x) { return (x * 30 + 189) % 1000; }
  function helper27b(s) { return s + "_v27" + helper27a(s.length); }
  function helper27c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 28;
    return acc % 9973;
  }
  var state27 = { count: 0, tags: ["m27", "grp2"], weight: 27.5 };
  function makeHandler27(base) {
    var captured = base + 27;
    return function(v) { return v + captured + helper27a(base); };
  }
  return {
    id: 27,
    init: function(seed) { state27.count = helper27a(seed); return this; },
    run: function(input) {
      var h = makeHandler27(input);
      return helper27c([input, h(1), h(2)]) + state27.count + helper27b("x").length;
    }
  };
})());
modules.push((function() {
  function helper28a(x) { return (x * 31 + 196) % 1000; }
  function helper28b(s) { return s + "_v28" + helper28a(s.length); }
  function helper28c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 29;
    return acc % 9973;
  }
  var state28 = { count: 0, tags: ["m28", "grp3"], weight: 28.5 };
  function makeHandler28(base) {
    var captured = base + 28;
    return function(v) { return v + captured + helper28a(base); };
  }
  return {
    id: 28,
    init: function(seed) { state28.count = helper28a(seed); return this; },
    run: function(input) {
      var h = makeHandler28(input);
      return helper28c([input, h(1), h(2)]) + state28.count + helper28b("x").length;
    }
  };
})());
modules.push((function() {
  function helper29a(x) { return (x * 32 + 203) % 1000; }
  function helper29b(s) { return s + "_v29" + helper29a(s.length); }
  function helper29c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 30;
    return acc % 9973;
  }
  var state29 = { count: 0, tags: ["m29", "grp4"], weight: 29.5 };
  function makeHandler29(base) {
    var captured = base + 29;
    return function(v) { return v + captured + helper29a(base); };
  }
  return {
    id: 29,
    init: function(seed) { state29.count = helper29a(seed); return this; },
    run: function(input) {
      var h = makeHandler29(input);
      return helper29c([input, h(1), h(2)]) + state29.count + helper29b("x").length;
    }
  };
})());
modules.push((function() {
  function helper30a(x) { return (x * 33 + 210) % 1000; }
  function helper30b(s) { return s + "_v30" + helper30a(s.length); }
  function helper30c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 31;
    return acc % 9973;
  }
  var state30 = { count: 0, tags: ["m30", "grp0"], weight: 30.5 };
  function makeHandler30(base) {
    var captured = base + 30;
    return function(v) { return v + captured + helper30a(base); };
  }
  return {
    id: 30,
    init: function(seed) { state30.count = helper30a(seed); return this; },
    run: function(input) {
      var h = makeHandler30(input);
      return helper30c([input, h(1), h(2)]) + state30.count + helper30b("x").length;
    }
  };
})());
modules.push((function() {
  function helper31a(x) { return (x * 34 + 217) % 1000; }
  function helper31b(s) { return s + "_v31" + helper31a(s.length); }
  function helper31c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 32;
    return acc % 9973;
  }
  var state31 = { count: 0, tags: ["m31", "grp1"], weight: 31.5 };
  function makeHandler31(base) {
    var captured = base + 31;
    return function(v) { return v + captured + helper31a(base); };
  }
  return {
    id: 31,
    init: function(seed) { state31.count = helper31a(seed); return this; },
    run: function(input) {
      var h = makeHandler31(input);
      return helper31c([input, h(1), h(2)]) + state31.count + helper31b("x").length;
    }
  };
})());
modules.push((function() {
  function helper32a(x) { return (x * 35 + 224) % 1000; }
  function helper32b(s) { return s + "_v32" + helper32a(s.length); }
  function helper32c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 33;
    return acc % 9973;
  }
  var state32 = { count: 0, tags: ["m32", "grp2"], weight: 32.5 };
  function makeHandler32(base) {
    var captured = base + 32;
    return function(v) { return v + captured + helper32a(base); };
  }
  return {
    id: 32,
    init: function(seed) { state32.count = helper32a(seed); return this; },
    run: function(input) {
      var h = makeHandler32(input);
      return helper32c([input, h(1), h(2)]) + state32.count + helper32b("x").length;
    }
  };
})());
modules.push((function() {
  function helper33a(x) { return (x * 36 + 231) % 1000; }
  function helper33b(s) { return s + "_v33" + helper33a(s.length); }
  function helper33c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 34;
    return acc % 9973;
  }
  var state33 = { count: 0, tags: ["m33", "grp3"], weight: 33.5 };
  function makeHandler33(base) {
    var captured = base + 33;
    return function(v) { return v + captured + helper33a(base); };
  }
  return {
    id: 33,
    init: function(seed) { state33.count = helper33a(seed); return this; },
    run: function(input) {
      var h = makeHandler33(input);
      return helper33c([input, h(1), h(2)]) + state33.count + helper33b("x").length;
    }
  };
})());
modules.push((function() {
  function helper34a(x) { return (x * 37 + 238) % 1000; }
  function helper34b(s) { return s + "_v34" + helper34a(s.length); }
  function helper34c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 35;
    return acc % 9973;
  }
  var state34 = { count: 0, tags: ["m34", "grp4"], weight: 34.5 };
  function makeHandler34(base) {
    var captured = base + 34;
    return function(v) { return v + captured + helper34a(base); };
  }
  return {
    id: 34,
    init: function(seed) { state34.count = helper34a(seed); return this; },
    run: function(input) {
      var h = makeHandler34(input);
      return helper34c([input, h(1), h(2)]) + state34.count + helper34b("x").length;
    }
  };
})());
modules.push((function() {
  function helper35a(x) { return (x * 38 + 245) % 1000; }
  function helper35b(s) { return s + "_v35" + helper35a(s.length); }
  function helper35c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 36;
    return acc % 9973;
  }
  var state35 = { count: 0, tags: ["m35", "grp0"], weight: 35.5 };
  function makeHandler35(base) {
    var captured = base + 35;
    return function(v) { return v + captured + helper35a(base); };
  }
  return {
    id: 35,
    init: function(seed) { state35.count = helper35a(seed); return this; },
    run: function(input) {
      var h = makeHandler35(input);
      return helper35c([input, h(1), h(2)]) + state35.count + helper35b("x").length;
    }
  };
})());
modules.push((function() {
  function helper36a(x) { return (x * 39 + 252) % 1000; }
  function helper36b(s) { return s + "_v36" + helper36a(s.length); }
  function helper36c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 37;
    return acc % 9973;
  }
  var state36 = { count: 0, tags: ["m36", "grp1"], weight: 36.5 };
  function makeHandler36(base) {
    var captured = base + 36;
    return function(v) { return v + captured + helper36a(base); };
  }
  return {
    id: 36,
    init: function(seed) { state36.count = helper36a(seed); return this; },
    run: function(input) {
      var h = makeHandler36(input);
      return helper36c([input, h(1), h(2)]) + state36.count + helper36b("x").length;
    }
  };
})());
modules.push((function() {
  function helper37a(x) { return (x * 40 + 259) % 1000; }
  function helper37b(s) { return s + "_v37" + helper37a(s.length); }
  function helper37c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 38;
    return acc % 9973;
  }
  var state37 = { count: 0, tags: ["m37", "grp2"], weight: 37.5 };
  function makeHandler37(base) {
    var captured = base + 37;
    return function(v) { return v + captured + helper37a(base); };
  }
  return {
    id: 37,
    init: function(seed) { state37.count = helper37a(seed); return this; },
    run: function(input) {
      var h = makeHandler37(input);
      return helper37c([input, h(1), h(2)]) + state37.count + helper37b("x").length;
    }
  };
})());
modules.push((function() {
  function helper38a(x) { return (x * 41 + 266) % 1000; }
  function helper38b(s) { return s + "_v38" + helper38a(s.length); }
  function helper38c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 39;
    return acc % 9973;
  }
  var state38 = { count: 0, tags: ["m38", "grp3"], weight: 38.5 };
  function makeHandler38(base) {
    var captured = base + 38;
    return function(v) { return v + captured + helper38a(base); };
  }
  return {
    id: 38,
    init: function(seed) { state38.count = helper38a(seed); return this; },
    run: function(input) {
      var h = makeHandler38(input);
      return helper38c([input, h(1), h(2)]) + state38.count + helper38b("x").length;
    }
  };
})());
modules.push((function() {
  function helper39a(x) { return (x * 42 + 273) % 1000; }
  function helper39b(s) { return s + "_v39" + helper39a(s.length); }
  function helper39c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 40;
    return acc % 9973;
  }
  var state39 = { count: 0, tags: ["m39", "grp4"], weight: 39.5 };
  function makeHandler39(base) {
    var captured = base + 39;
    return function(v) { return v + captured + helper39a(base); };
  }
  return {
    id: 39,
    init: function(seed) { state39.count = helper39a(seed); return this; },
    run: function(input) {
      var h = makeHandler39(input);
      return helper39c([input, h(1), h(2)]) + state39.count + helper39b("x").length;
    }
  };
})());
modules.push((function() {
  function helper40a(x) { return (x * 43 + 280) % 1000; }
  function helper40b(s) { return s + "_v40" + helper40a(s.length); }
  function helper40c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 41;
    return acc % 9973;
  }
  var state40 = { count: 0, tags: ["m40", "grp0"], weight: 40.5 };
  function makeHandler40(base) {
    var captured = base + 40;
    return function(v) { return v + captured + helper40a(base); };
  }
  return {
    id: 40,
    init: function(seed) { state40.count = helper40a(seed); return this; },
    run: function(input) {
      var h = makeHandler40(input);
      return helper40c([input, h(1), h(2)]) + state40.count + helper40b("x").length;
    }
  };
})());
modules.push((function() {
  function helper41a(x) { return (x * 44 + 287) % 1000; }
  function helper41b(s) { return s + "_v41" + helper41a(s.length); }
  function helper41c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 42;
    return acc % 9973;
  }
  var state41 = { count: 0, tags: ["m41", "grp1"], weight: 41.5 };
  function makeHandler41(base) {
    var captured = base + 41;
    return function(v) { return v + captured + helper41a(base); };
  }
  return {
    id: 41,
    init: function(seed) { state41.count = helper41a(seed); return this; },
    run: function(input) {
      var h = makeHandler41(input);
      return helper41c([input, h(1), h(2)]) + state41.count + helper41b("x").length;
    }
  };
})());
modules.push((function() {
  function helper42a(x) { return (x * 45 + 294) % 1000; }
  function helper42b(s) { return s + "_v42" + helper42a(s.length); }
  function helper42c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 43;
    return acc % 9973;
  }
  var state42 = { count: 0, tags: ["m42", "grp2"], weight: 42.5 };
  function makeHandler42(base) {
    var captured = base + 42;
    return function(v) { return v + captured + helper42a(base); };
  }
  return {
    id: 42,
    init: function(seed) { state42.count = helper42a(seed); return this; },
    run: function(input) {
      var h = makeHandler42(input);
      return helper42c([input, h(1), h(2)]) + state42.count + helper42b("x").length;
    }
  };
})());
modules.push((function() {
  function helper43a(x) { return (x * 46 + 301) % 1000; }
  function helper43b(s) { return s + "_v43" + helper43a(s.length); }
  function helper43c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 44;
    return acc % 9973;
  }
  var state43 = { count: 0, tags: ["m43", "grp3"], weight: 43.5 };
  function makeHandler43(base) {
    var captured = base + 43;
    return function(v) { return v + captured + helper43a(base); };
  }
  return {
    id: 43,
    init: function(seed) { state43.count = helper43a(seed); return this; },
    run: function(input) {
      var h = makeHandler43(input);
      return helper43c([input, h(1), h(2)]) + state43.count + helper43b("x").length;
    }
  };
})());
modules.push((function() {
  function helper44a(x) { return (x * 47 + 308) % 1000; }
  function helper44b(s) { return s + "_v44" + helper44a(s.length); }
  function helper44c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 45;
    return acc % 9973;
  }
  var state44 = { count: 0, tags: ["m44", "grp4"], weight: 44.5 };
  function makeHandler44(base) {
    var captured = base + 44;
    return function(v) { return v + captured + helper44a(base); };
  }
  return {
    id: 44,
    init: function(seed) { state44.count = helper44a(seed); return this; },
    run: function(input) {
      var h = makeHandler44(input);
      return helper44c([input, h(1), h(2)]) + state44.count + helper44b("x").length;
    }
  };
})());
modules.push((function() {
  function helper45a(x) { return (x * 48 + 315) % 1000; }
  function helper45b(s) { return s + "_v45" + helper45a(s.length); }
  function helper45c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 46;
    return acc % 9973;
  }
  var state45 = { count: 0, tags: ["m45", "grp0"], weight: 45.5 };
  function makeHandler45(base) {
    var captured = base + 45;
    return function(v) { return v + captured + helper45a(base); };
  }
  return {
    id: 45,
    init: function(seed) { state45.count = helper45a(seed); return this; },
    run: function(input) {
      var h = makeHandler45(input);
      return helper45c([input, h(1), h(2)]) + state45.count + helper45b("x").length;
    }
  };
})());
modules.push((function() {
  function helper46a(x) { return (x * 49 + 322) % 1000; }
  function helper46b(s) { return s + "_v46" + helper46a(s.length); }
  function helper46c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 47;
    return acc % 9973;
  }
  var state46 = { count: 0, tags: ["m46", "grp1"], weight: 46.5 };
  function makeHandler46(base) {
    var captured = base + 46;
    return function(v) { return v + captured + helper46a(base); };
  }
  return {
    id: 46,
    init: function(seed) { state46.count = helper46a(seed); return this; },
    run: function(input) {
      var h = makeHandler46(input);
      return helper46c([input, h(1), h(2)]) + state46.count + helper46b("x").length;
    }
  };
})());
modules.push((function() {
  function helper47a(x) { return (x * 50 + 329) % 1000; }
  function helper47b(s) { return s + "_v47" + helper47a(s.length); }
  function helper47c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 48;
    return acc % 9973;
  }
  var state47 = { count: 0, tags: ["m47", "grp2"], weight: 47.5 };
  function makeHandler47(base) {
    var captured = base + 47;
    return function(v) { return v + captured + helper47a(base); };
  }
  return {
    id: 47,
    init: function(seed) { state47.count = helper47a(seed); return this; },
    run: function(input) {
      var h = makeHandler47(input);
      return helper47c([input, h(1), h(2)]) + state47.count + helper47b("x").length;
    }
  };
})());
modules.push((function() {
  function helper48a(x) { return (x * 51 + 336) % 1000; }
  function helper48b(s) { return s + "_v48" + helper48a(s.length); }
  function helper48c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 49;
    return acc % 9973;
  }
  var state48 = { count: 0, tags: ["m48", "grp3"], weight: 48.5 };
  function makeHandler48(base) {
    var captured = base + 48;
    return function(v) { return v + captured + helper48a(base); };
  }
  return {
    id: 48,
    init: function(seed) { state48.count = helper48a(seed); return this; },
    run: function(input) {
      var h = makeHandler48(input);
      return helper48c([input, h(1), h(2)]) + state48.count + helper48b("x").length;
    }
  };
})());
modules.push((function() {
  function helper49a(x) { return (x * 52 + 343) % 1000; }
  function helper49b(s) { return s + "_v49" + helper49a(s.length); }
  function helper49c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 50;
    return acc % 9973;
  }
  var state49 = { count: 0, tags: ["m49", "grp4"], weight: 49.5 };
  function makeHandler49(base) {
    var captured = base + 49;
    return function(v) { return v + captured + helper49a(base); };
  }
  return {
    id: 49,
    init: function(seed) { state49.count = helper49a(seed); return this; },
    run: function(input) {
      var h = makeHandler49(input);
      return helper49c([input, h(1), h(2)]) + state49.count + helper49b("x").length;
    }
  };
})());
modules.push((function() {
  function helper50a(x) { return (x * 53 + 350) % 1000; }
  function helper50b(s) { return s + "_v50" + helper50a(s.length); }
  function helper50c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 51;
    return acc % 9973;
  }
  var state50 = { count: 0, tags: ["m50", "grp0"], weight: 50.5 };
  function makeHandler50(base) {
    var captured = base + 50;
    return function(v) { return v + captured + helper50a(base); };
  }
  return {
    id: 50,
    init: function(seed) { state50.count = helper50a(seed); return this; },
    run: function(input) {
      var h = makeHandler50(input);
      return helper50c([input, h(1), h(2)]) + state50.count + helper50b("x").length;
    }
  };
})());
modules.push((function() {
  function helper51a(x) { return (x * 54 + 357) % 1000; }
  function helper51b(s) { return s + "_v51" + helper51a(s.length); }
  function helper51c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 52;
    return acc % 9973;
  }
  var state51 = { count: 0, tags: ["m51", "grp1"], weight: 51.5 };
  function makeHandler51(base) {
    var captured = base + 51;
    return function(v) { return v + captured + helper51a(base); };
  }
  return {
    id: 51,
    init: function(seed) { state51.count = helper51a(seed); return this; },
    run: function(input) {
      var h = makeHandler51(input);
      return helper51c([input, h(1), h(2)]) + state51.count + helper51b("x").length;
    }
  };
})());
modules.push((function() {
  function helper52a(x) { return (x * 55 + 364) % 1000; }
  function helper52b(s) { return s + "_v52" + helper52a(s.length); }
  function helper52c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 53;
    return acc % 9973;
  }
  var state52 = { count: 0, tags: ["m52", "grp2"], weight: 52.5 };
  function makeHandler52(base) {
    var captured = base + 52;
    return function(v) { return v + captured + helper52a(base); };
  }
  return {
    id: 52,
    init: function(seed) { state52.count = helper52a(seed); return this; },
    run: function(input) {
      var h = makeHandler52(input);
      return helper52c([input, h(1), h(2)]) + state52.count + helper52b("x").length;
    }
  };
})());
modules.push((function() {
  function helper53a(x) { return (x * 56 + 371) % 1000; }
  function helper53b(s) { return s + "_v53" + helper53a(s.length); }
  function helper53c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 54;
    return acc % 9973;
  }
  var state53 = { count: 0, tags: ["m53", "grp3"], weight: 53.5 };
  function makeHandler53(base) {
    var captured = base + 53;
    return function(v) { return v + captured + helper53a(base); };
  }
  return {
    id: 53,
    init: function(seed) { state53.count = helper53a(seed); return this; },
    run: function(input) {
      var h = makeHandler53(input);
      return helper53c([input, h(1), h(2)]) + state53.count + helper53b("x").length;
    }
  };
})());
modules.push((function() {
  function helper54a(x) { return (x * 57 + 378) % 1000; }
  function helper54b(s) { return s + "_v54" + helper54a(s.length); }
  function helper54c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 55;
    return acc % 9973;
  }
  var state54 = { count: 0, tags: ["m54", "grp4"], weight: 54.5 };
  function makeHandler54(base) {
    var captured = base + 54;
    return function(v) { return v + captured + helper54a(base); };
  }
  return {
    id: 54,
    init: function(seed) { state54.count = helper54a(seed); return this; },
    run: function(input) {
      var h = makeHandler54(input);
      return helper54c([input, h(1), h(2)]) + state54.count + helper54b("x").length;
    }
  };
})());
modules.push((function() {
  function helper55a(x) { return (x * 58 + 385) % 1000; }
  function helper55b(s) { return s + "_v55" + helper55a(s.length); }
  function helper55c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 56;
    return acc % 9973;
  }
  var state55 = { count: 0, tags: ["m55", "grp0"], weight: 55.5 };
  function makeHandler55(base) {
    var captured = base + 55;
    return function(v) { return v + captured + helper55a(base); };
  }
  return {
    id: 55,
    init: function(seed) { state55.count = helper55a(seed); return this; },
    run: function(input) {
      var h = makeHandler55(input);
      return helper55c([input, h(1), h(2)]) + state55.count + helper55b("x").length;
    }
  };
})());
modules.push((function() {
  function helper56a(x) { return (x * 59 + 392) % 1000; }
  function helper56b(s) { return s + "_v56" + helper56a(s.length); }
  function helper56c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 57;
    return acc % 9973;
  }
  var state56 = { count: 0, tags: ["m56", "grp1"], weight: 56.5 };
  function makeHandler56(base) {
    var captured = base + 56;
    return function(v) { return v + captured + helper56a(base); };
  }
  return {
    id: 56,
    init: function(seed) { state56.count = helper56a(seed); return this; },
    run: function(input) {
      var h = makeHandler56(input);
      return helper56c([input, h(1), h(2)]) + state56.count + helper56b("x").length;
    }
  };
})());
modules.push((function() {
  function helper57a(x) { return (x * 60 + 399) % 1000; }
  function helper57b(s) { return s + "_v57" + helper57a(s.length); }
  function helper57c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 58;
    return acc % 9973;
  }
  var state57 = { count: 0, tags: ["m57", "grp2"], weight: 57.5 };
  function makeHandler57(base) {
    var captured = base + 57;
    return function(v) { return v + captured + helper57a(base); };
  }
  return {
    id: 57,
    init: function(seed) { state57.count = helper57a(seed); return this; },
    run: function(input) {
      var h = makeHandler57(input);
      return helper57c([input, h(1), h(2)]) + state57.count + helper57b("x").length;
    }
  };
})());
modules.push((function() {
  function helper58a(x) { return (x * 61 + 406) % 1000; }
  function helper58b(s) { return s + "_v58" + helper58a(s.length); }
  function helper58c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 59;
    return acc % 9973;
  }
  var state58 = { count: 0, tags: ["m58", "grp3"], weight: 58.5 };
  function makeHandler58(base) {
    var captured = base + 58;
    return function(v) { return v + captured + helper58a(base); };
  }
  return {
    id: 58,
    init: function(seed) { state58.count = helper58a(seed); return this; },
    run: function(input) {
      var h = makeHandler58(input);
      return helper58c([input, h(1), h(2)]) + state58.count + helper58b("x").length;
    }
  };
})());
modules.push((function() {
  function helper59a(x) { return (x * 62 + 413) % 1000; }
  function helper59b(s) { return s + "_v59" + helper59a(s.length); }
  function helper59c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 60;
    return acc % 9973;
  }
  var state59 = { count: 0, tags: ["m59", "grp4"], weight: 59.5 };
  function makeHandler59(base) {
    var captured = base + 59;
    return function(v) { return v + captured + helper59a(base); };
  }
  return {
    id: 59,
    init: function(seed) { state59.count = helper59a(seed); return this; },
    run: function(input) {
      var h = makeHandler59(input);
      return helper59c([input, h(1), h(2)]) + state59.count + helper59b("x").length;
    }
  };
})());
modules.push((function() {
  function helper60a(x) { return (x * 63 + 420) % 1000; }
  function helper60b(s) { return s + "_v60" + helper60a(s.length); }
  function helper60c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 61;
    return acc % 9973;
  }
  var state60 = { count: 0, tags: ["m60", "grp0"], weight: 60.5 };
  function makeHandler60(base) {
    var captured = base + 60;
    return function(v) { return v + captured + helper60a(base); };
  }
  return {
    id: 60,
    init: function(seed) { state60.count = helper60a(seed); return this; },
    run: function(input) {
      var h = makeHandler60(input);
      return helper60c([input, h(1), h(2)]) + state60.count + helper60b("x").length;
    }
  };
})());
modules.push((function() {
  function helper61a(x) { return (x * 64 + 427) % 1000; }
  function helper61b(s) { return s + "_v61" + helper61a(s.length); }
  function helper61c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 62;
    return acc % 9973;
  }
  var state61 = { count: 0, tags: ["m61", "grp1"], weight: 61.5 };
  function makeHandler61(base) {
    var captured = base + 61;
    return function(v) { return v + captured + helper61a(base); };
  }
  return {
    id: 61,
    init: function(seed) { state61.count = helper61a(seed); return this; },
    run: function(input) {
      var h = makeHandler61(input);
      return helper61c([input, h(1), h(2)]) + state61.count + helper61b("x").length;
    }
  };
})());
modules.push((function() {
  function helper62a(x) { return (x * 65 + 434) % 1000; }
  function helper62b(s) { return s + "_v62" + helper62a(s.length); }
  function helper62c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 63;
    return acc % 9973;
  }
  var state62 = { count: 0, tags: ["m62", "grp2"], weight: 62.5 };
  function makeHandler62(base) {
    var captured = base + 62;
    return function(v) { return v + captured + helper62a(base); };
  }
  return {
    id: 62,
    init: function(seed) { state62.count = helper62a(seed); return this; },
    run: function(input) {
      var h = makeHandler62(input);
      return helper62c([input, h(1), h(2)]) + state62.count + helper62b("x").length;
    }
  };
})());
modules.push((function() {
  function helper63a(x) { return (x * 66 + 441) % 1000; }
  function helper63b(s) { return s + "_v63" + helper63a(s.length); }
  function helper63c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 64;
    return acc % 9973;
  }
  var state63 = { count: 0, tags: ["m63", "grp3"], weight: 63.5 };
  function makeHandler63(base) {
    var captured = base + 63;
    return function(v) { return v + captured + helper63a(base); };
  }
  return {
    id: 63,
    init: function(seed) { state63.count = helper63a(seed); return this; },
    run: function(input) {
      var h = makeHandler63(input);
      return helper63c([input, h(1), h(2)]) + state63.count + helper63b("x").length;
    }
  };
})());
modules.push((function() {
  function helper64a(x) { return (x * 67 + 448) % 1000; }
  function helper64b(s) { return s + "_v64" + helper64a(s.length); }
  function helper64c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 65;
    return acc % 9973;
  }
  var state64 = { count: 0, tags: ["m64", "grp4"], weight: 64.5 };
  function makeHandler64(base) {
    var captured = base + 64;
    return function(v) { return v + captured + helper64a(base); };
  }
  return {
    id: 64,
    init: function(seed) { state64.count = helper64a(seed); return this; },
    run: function(input) {
      var h = makeHandler64(input);
      return helper64c([input, h(1), h(2)]) + state64.count + helper64b("x").length;
    }
  };
})());
modules.push((function() {
  function helper65a(x) { return (x * 68 + 455) % 1000; }
  function helper65b(s) { return s + "_v65" + helper65a(s.length); }
  function helper65c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 66;
    return acc % 9973;
  }
  var state65 = { count: 0, tags: ["m65", "grp0"], weight: 65.5 };
  function makeHandler65(base) {
    var captured = base + 65;
    return function(v) { return v + captured + helper65a(base); };
  }
  return {
    id: 65,
    init: function(seed) { state65.count = helper65a(seed); return this; },
    run: function(input) {
      var h = makeHandler65(input);
      return helper65c([input, h(1), h(2)]) + state65.count + helper65b("x").length;
    }
  };
})());
modules.push((function() {
  function helper66a(x) { return (x * 69 + 462) % 1000; }
  function helper66b(s) { return s + "_v66" + helper66a(s.length); }
  function helper66c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 67;
    return acc % 9973;
  }
  var state66 = { count: 0, tags: ["m66", "grp1"], weight: 66.5 };
  function makeHandler66(base) {
    var captured = base + 66;
    return function(v) { return v + captured + helper66a(base); };
  }
  return {
    id: 66,
    init: function(seed) { state66.count = helper66a(seed); return this; },
    run: function(input) {
      var h = makeHandler66(input);
      return helper66c([input, h(1), h(2)]) + state66.count + helper66b("x").length;
    }
  };
})());
modules.push((function() {
  function helper67a(x) { return (x * 70 + 469) % 1000; }
  function helper67b(s) { return s + "_v67" + helper67a(s.length); }
  function helper67c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 68;
    return acc % 9973;
  }
  var state67 = { count: 0, tags: ["m67", "grp2"], weight: 67.5 };
  function makeHandler67(base) {
    var captured = base + 67;
    return function(v) { return v + captured + helper67a(base); };
  }
  return {
    id: 67,
    init: function(seed) { state67.count = helper67a(seed); return this; },
    run: function(input) {
      var h = makeHandler67(input);
      return helper67c([input, h(1), h(2)]) + state67.count + helper67b("x").length;
    }
  };
})());
modules.push((function() {
  function helper68a(x) { return (x * 71 + 476) % 1000; }
  function helper68b(s) { return s + "_v68" + helper68a(s.length); }
  function helper68c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 69;
    return acc % 9973;
  }
  var state68 = { count: 0, tags: ["m68", "grp3"], weight: 68.5 };
  function makeHandler68(base) {
    var captured = base + 68;
    return function(v) { return v + captured + helper68a(base); };
  }
  return {
    id: 68,
    init: function(seed) { state68.count = helper68a(seed); return this; },
    run: function(input) {
      var h = makeHandler68(input);
      return helper68c([input, h(1), h(2)]) + state68.count + helper68b("x").length;
    }
  };
})());
modules.push((function() {
  function helper69a(x) { return (x * 72 + 483) % 1000; }
  function helper69b(s) { return s + "_v69" + helper69a(s.length); }
  function helper69c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 70;
    return acc % 9973;
  }
  var state69 = { count: 0, tags: ["m69", "grp4"], weight: 69.5 };
  function makeHandler69(base) {
    var captured = base + 69;
    return function(v) { return v + captured + helper69a(base); };
  }
  return {
    id: 69,
    init: function(seed) { state69.count = helper69a(seed); return this; },
    run: function(input) {
      var h = makeHandler69(input);
      return helper69c([input, h(1), h(2)]) + state69.count + helper69b("x").length;
    }
  };
})());
modules.push((function() {
  function helper70a(x) { return (x * 73 + 490) % 1000; }
  function helper70b(s) { return s + "_v70" + helper70a(s.length); }
  function helper70c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 71;
    return acc % 9973;
  }
  var state70 = { count: 0, tags: ["m70", "grp0"], weight: 70.5 };
  function makeHandler70(base) {
    var captured = base + 70;
    return function(v) { return v + captured + helper70a(base); };
  }
  return {
    id: 70,
    init: function(seed) { state70.count = helper70a(seed); return this; },
    run: function(input) {
      var h = makeHandler70(input);
      return helper70c([input, h(1), h(2)]) + state70.count + helper70b("x").length;
    }
  };
})());
modules.push((function() {
  function helper71a(x) { return (x * 74 + 497) % 1000; }
  function helper71b(s) { return s + "_v71" + helper71a(s.length); }
  function helper71c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 72;
    return acc % 9973;
  }
  var state71 = { count: 0, tags: ["m71", "grp1"], weight: 71.5 };
  function makeHandler71(base) {
    var captured = base + 71;
    return function(v) { return v + captured + helper71a(base); };
  }
  return {
    id: 71,
    init: function(seed) { state71.count = helper71a(seed); return this; },
    run: function(input) {
      var h = makeHandler71(input);
      return helper71c([input, h(1), h(2)]) + state71.count + helper71b("x").length;
    }
  };
})());
modules.push((function() {
  function helper72a(x) { return (x * 75 + 504) % 1000; }
  function helper72b(s) { return s + "_v72" + helper72a(s.length); }
  function helper72c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 73;
    return acc % 9973;
  }
  var state72 = { count: 0, tags: ["m72", "grp2"], weight: 72.5 };
  function makeHandler72(base) {
    var captured = base + 72;
    return function(v) { return v + captured + helper72a(base); };
  }
  return {
    id: 72,
    init: function(seed) { state72.count = helper72a(seed); return this; },
    run: function(input) {
      var h = makeHandler72(input);
      return helper72c([input, h(1), h(2)]) + state72.count + helper72b("x").length;
    }
  };
})());
modules.push((function() {
  function helper73a(x) { return (x * 76 + 511) % 1000; }
  function helper73b(s) { return s + "_v73" + helper73a(s.length); }
  function helper73c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 74;
    return acc % 9973;
  }
  var state73 = { count: 0, tags: ["m73", "grp3"], weight: 73.5 };
  function makeHandler73(base) {
    var captured = base + 73;
    return function(v) { return v + captured + helper73a(base); };
  }
  return {
    id: 73,
    init: function(seed) { state73.count = helper73a(seed); return this; },
    run: function(input) {
      var h = makeHandler73(input);
      return helper73c([input, h(1), h(2)]) + state73.count + helper73b("x").length;
    }
  };
})());
modules.push((function() {
  function helper74a(x) { return (x * 77 + 518) % 1000; }
  function helper74b(s) { return s + "_v74" + helper74a(s.length); }
  function helper74c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 75;
    return acc % 9973;
  }
  var state74 = { count: 0, tags: ["m74", "grp4"], weight: 74.5 };
  function makeHandler74(base) {
    var captured = base + 74;
    return function(v) { return v + captured + helper74a(base); };
  }
  return {
    id: 74,
    init: function(seed) { state74.count = helper74a(seed); return this; },
    run: function(input) {
      var h = makeHandler74(input);
      return helper74c([input, h(1), h(2)]) + state74.count + helper74b("x").length;
    }
  };
})());
modules.push((function() {
  function helper75a(x) { return (x * 78 + 525) % 1000; }
  function helper75b(s) { return s + "_v75" + helper75a(s.length); }
  function helper75c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 76;
    return acc % 9973;
  }
  var state75 = { count: 0, tags: ["m75", "grp0"], weight: 75.5 };
  function makeHandler75(base) {
    var captured = base + 75;
    return function(v) { return v + captured + helper75a(base); };
  }
  return {
    id: 75,
    init: function(seed) { state75.count = helper75a(seed); return this; },
    run: function(input) {
      var h = makeHandler75(input);
      return helper75c([input, h(1), h(2)]) + state75.count + helper75b("x").length;
    }
  };
})());
modules.push((function() {
  function helper76a(x) { return (x * 79 + 532) % 1000; }
  function helper76b(s) { return s + "_v76" + helper76a(s.length); }
  function helper76c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 77;
    return acc % 9973;
  }
  var state76 = { count: 0, tags: ["m76", "grp1"], weight: 76.5 };
  function makeHandler76(base) {
    var captured = base + 76;
    return function(v) { return v + captured + helper76a(base); };
  }
  return {
    id: 76,
    init: function(seed) { state76.count = helper76a(seed); return this; },
    run: function(input) {
      var h = makeHandler76(input);
      return helper76c([input, h(1), h(2)]) + state76.count + helper76b("x").length;
    }
  };
})());
modules.push((function() {
  function helper77a(x) { return (x * 80 + 539) % 1000; }
  function helper77b(s) { return s + "_v77" + helper77a(s.length); }
  function helper77c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 78;
    return acc % 9973;
  }
  var state77 = { count: 0, tags: ["m77", "grp2"], weight: 77.5 };
  function makeHandler77(base) {
    var captured = base + 77;
    return function(v) { return v + captured + helper77a(base); };
  }
  return {
    id: 77,
    init: function(seed) { state77.count = helper77a(seed); return this; },
    run: function(input) {
      var h = makeHandler77(input);
      return helper77c([input, h(1), h(2)]) + state77.count + helper77b("x").length;
    }
  };
})());
modules.push((function() {
  function helper78a(x) { return (x * 81 + 546) % 1000; }
  function helper78b(s) { return s + "_v78" + helper78a(s.length); }
  function helper78c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 79;
    return acc % 9973;
  }
  var state78 = { count: 0, tags: ["m78", "grp3"], weight: 78.5 };
  function makeHandler78(base) {
    var captured = base + 78;
    return function(v) { return v + captured + helper78a(base); };
  }
  return {
    id: 78,
    init: function(seed) { state78.count = helper78a(seed); return this; },
    run: function(input) {
      var h = makeHandler78(input);
      return helper78c([input, h(1), h(2)]) + state78.count + helper78b("x").length;
    }
  };
})());
modules.push((function() {
  function helper79a(x) { return (x * 82 + 553) % 1000; }
  function helper79b(s) { return s + "_v79" + helper79a(s.length); }
  function helper79c(arr) {
    var acc = 0;
    for (var k = 0; k < arr.length; k++) acc += arr[k] * 80;
    return acc % 9973;
  }
  var state79 = { count: 0, tags: ["m79", "grp4"], weight: 79.5 };
  function makeHandler79(base) {
    var captured = base + 79;
    return function(v) { return v + captured + helper79a(base); };
  }
  return {
    id: 79,
    init: function(seed) { state79.count = helper79a(seed); return this; },
    run: function(input) {
      var h = makeHandler79(input);
      return helper79c([input, h(1), h(2)]) + state79.count + helper79b("x").length;
    }
  };
})());

var checksum = 0;
for (var m = 0; m < modules.length; m++) {
  modules[m].init(m * 3 + 1);
  checksum += modules[m].run(m + 10) % 100000;
}
print(checksum);

