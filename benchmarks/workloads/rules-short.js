function evaluateRule(r) {
    var score = 0;
    if (r.active && r.age >= 18) score += 20;
    if (r.tier === "gold") score += 50;
    else if (r.tier === "silver") score += 25;
    if (r.flags > 2) score -= r.flags * 5;
    return score >= 40 ? "allow:" + score : "review:" + score;
}
var allow = 0;
var sum = 0;
for (var i = 0; i < 200; i++) {
    var rec = {
        active: (i % 3) !== 0,
        age: 15 + (i % 30),
        tier: (i % 5 === 0) ? "gold" : ((i % 2 === 0) ? "silver" : "bronze"),
        flags: i % 5
    };
    var res = evaluateRule(rec);
    if (res.charAt(0) === "a") allow++;
    sum += res.length;
}
print(allow + "," + sum);
