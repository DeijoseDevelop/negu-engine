// Misma secuencia que arithmetic-loop, repartida en 10 000 entradas.
function sumRange(start) {
  var total = 0;
  for (var i = start; i < start + 1000; i++) {
    total += (i * 3 + 7) % 5;
  }
  return total;
}
var acc = 0;
for (var offset = 0; offset < 10000000; offset += 1000) {
  acc += sumRange(offset);
}
print(acc);
