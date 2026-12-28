function addOne(x) {
  return x + 1;
}
var numbers = 0;
var strings = 0;
for (var i = 0; i < 100000; i++) {
  var result = addOne(i < 10000 || i % 2 === 0 ? 4 : "4");
  if (result === 5) numbers++;
  if (result === "41") strings++;
}
print(numbers + "|" + strings);
