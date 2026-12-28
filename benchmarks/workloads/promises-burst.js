var acc = 0;
var count = 0;
for (var i = 1; i <= 200; i++) {
    (function(n) {
        Promise.resolve(n).then(function(v) {
            acc += v;
            count++;
            if (count === 200) {
                print(acc);
            }
        });
    })(i);
}
