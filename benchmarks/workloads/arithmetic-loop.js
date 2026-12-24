var acc = 0;
for (var i = 0; i < 10000000; i++) {
  acc += (i * 3 + 7) % 5;
}
print(acc);
