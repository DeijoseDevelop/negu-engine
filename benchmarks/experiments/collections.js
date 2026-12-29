function check(c, n, map) {
    let sum = 0;
    for (let i = 0; i < n; ++i) {
        if (map) c.set(i, i);
        else c.add(i);
    }
    for (let i = 0; i < n; ++i) sum += map ? c.get(i) : c.has(i) ? i : 0;
    print(c.size, sum);
}
check(new Map(), 64000, true);
check(new Set(), 64000, false);
