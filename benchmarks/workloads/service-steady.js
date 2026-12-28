function handle(req) {
    var key = req.method + ":" + req.path;
    if (key === "GET:/health") return { code: 200, size: 2 };
    if (key === "POST:/items") return { code: 201, size: req.body.length };
    return { code: 404, size: 0 };
}
var ok = 0;
var bytes = 0;
var paths = ["/health", "/items", "/missing", "/items"];
for (var i = 0; i < 150; i++) {
    var body = "";
    for (var k = 0; k < (i % 10); k++) body += "x";
    var res = handle({ method: (i & 1) === 0 ? "GET" : "POST", path: paths[i & 3], body: body });
    if (res.code < 400) ok++;
    bytes += res.size;
}
print(ok + "," + bytes);
