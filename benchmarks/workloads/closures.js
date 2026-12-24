function counter(step) {
  var value = 0;
  return function () {
    value += step;
    return value;
  };
}
var counters = [];
for (var i = 0; i < 1000; i++) {
  counters.push(counter(i % 7 + 1));
}
var checksum = 0;
for (var round = 0; round < 500; round++) {
  for (var c = 0; c < counters.length; c++) {
    checksum += counters[c]() % 13;
  }
}
print(checksum);
