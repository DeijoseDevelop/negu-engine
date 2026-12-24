var a = [];
for (var i = 0; i < 500000; i++) {
  a.push(i % 251);
}
var checksum = 0;
for (var j = 0; j < a.length; j++) {
  checksum += a[j];
}
a.sort(function (x, y) {
  return x - y;
});
print(checksum + ":" + a[0] + ":" + a[a.length - 1] + ":" + a.length);
