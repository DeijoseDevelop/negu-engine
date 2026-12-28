function addOne(x) {
  return x + 1;
}
var value = 0;
for (var i = 0; i < 100000; i++) {
  value = addOne(value);
}
print(value);
