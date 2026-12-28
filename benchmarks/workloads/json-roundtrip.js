var checksum = 0;
for (var i = 0; i < 50; i++) {
    var payload = {
        id: i,
        name: "item-" + i,
        ok: (i & 1) === 0,
        tags: ["a", "b", "c" + (i % 7)],
        nested: { x: i * 3, y: i + 0.5, z: null }
    };
    var text = JSON.stringify(payload);
    var parsed = JSON.parse(text);
    checksum += parsed.id + parsed.nested.x + parsed.tags.length + text.length;
}
print(checksum);
