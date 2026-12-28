function makePlugin(id) {
    var state = Object.create(null);
    state.id = id;
    state.hits = 0;
    return function(input) {
        state.hits++;
        if (input < 0) throw new Error("neg");
        return (state.id * 31 + input + state.hits) | 0;
    };
}
var digest = 0;
var errs = 0;
var plugins = [];
for (var i = 0; i < 16; i++) plugins.push(makePlugin(i + 1));
for (var j = 0; j < 200; j++) {
    var p = plugins[j & 15];
    try {
        digest = (digest + p((j % 17 === 0) ? -1 : j)) | 0;
    } catch (e) {
        errs++;
    }
}
print(digest + "," + errs);
