'use strict';
const fs = require('node:fs');
globalThis.print = function (...args) {
  const line = args.map((v) => String(v)).join(' ') + '\n';
  fs.writeSync(1, line);
};
globalThis.hostChecksum = function (a, b) {
  const x = a | 0;
  const y = b | 0;
  return (Math.imul(x, 31) + Math.imul(y, 17) + (x ^ y)) | 0;
};
globalThis.hostTransform = function (tag, val, w) {
  const t = tag | 0;
  const v = val | 0;
  const k = w | 0;
  return (Math.imul(v, (k + 1) | 0) + Math.imul(t, 13)) & 0x7fffffff;
};
