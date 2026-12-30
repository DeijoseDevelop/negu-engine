/* Aplicación reservada AG5 (sellada para AQ): tokenizador y formateador de
 * marcado ligero con escape HTML, normalización de espacios y ajuste de línea.
 * ES5 puro, compatible con Nano, Core, Full y todos los rivales. */
function escapeHtmlLite(str) {
    var out = "";
    for (var i = 0; i < str.length; i++) {
        var ch = str.charAt(i);
        if (ch === "<") out += "&lt;";
        else if (ch === ">") out += "&gt;";
        else if (ch === "&") out += "&amp;";
        else out += ch;
    }
    return out;
}
function wrapWords(text, width) {
    var parts = text.split(" ");
    var lines = [];
    var cur = "";
    for (var i = 0; i < parts.length; i++) {
        var w = parts[i];
        if (!w.length) continue;
        if (!cur.length) cur = w;
        else if (cur.length + 1 + w.length <= width) cur += " " + w;
        else {
            lines.push(cur);
            cur = w;
        }
    }
    if (cur.length) lines.push(cur);
    return lines;
}
function renderDocs(copies) {
    var corpus = [
        "# Title A & B",
        "Plain paragraph with <tag> values and multiple   spaces to collapse.",
        "- item one & two",
        "- item three <four>",
        "Closing note with repeated words words and steady formatting."
    ];
    var totalLines = 0;
    var hash = 2166136261 | 0;
    for (var c = 0; c < copies; c++) {
        for (var i = 0; i < corpus.length; i++) {
            var raw = corpus[i] + " #" + (c & 15);
            var tag = "p";
            if (raw.charAt(0) === "#") {
                tag = "h1";
                raw = raw.slice(2);
            } else if (raw.charAt(0) === "-") {
                tag = "li";
                raw = raw.slice(2);
            }
            var esc = escapeHtmlLite(raw);
            var lines = wrapWords(esc, 28 + (c & 7));
            totalLines += lines.length;
            var joined = "<" + tag + ">" + lines.join("|") + "</" + tag + ">";
            for (var k = 0; k < joined.length; k++) {
                hash ^= joined.charCodeAt(k);
                hash = (hash + (hash << 1) + (hash << 4) + (hash << 7) + (hash << 8) + (hash << 24)) | 0;
            }
        }
    }
    return totalLines + ":" + (hash & 0x7fffffff);
}
print(renderDocs(40));
