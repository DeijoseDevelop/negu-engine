var s = "";
for (var i = 0; i < 100000; i++) {
  s += "ab";
}
var checksum = 0;
for (var j = 0; j < s.length; j += 97) {
  checksum += s.charCodeAt(j);
}
print(s.length + ":" + checksum);
