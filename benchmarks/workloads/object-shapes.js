var objects = [];
for (var i = 0; i < 200000; i++) {
  objects.push({ x: i, y: i * 2, z: i * 3 });
}
var checksum = 0;
for (var j = 0; j < objects.length; j++) {
  var o = objects[j];
  checksum += o.x + o.y - o.z;
}
print(checksum + ":" + objects.length);
