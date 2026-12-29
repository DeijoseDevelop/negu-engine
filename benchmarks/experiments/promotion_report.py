"""Análisis emparejado de procesos, nunca de iteraciones como muestras independientes."""
import csv
import json
import math
import random
import statistics as st


def percentile(values, p):
    return sorted(values)[math.ceil(len(values)*p)-1]


def distribution(values):
    return {"median": st.median(values), "sd": st.stdev(values),
            "p95": percentile(values, .95), "p99": percentile(values, .99),
            "max": max(values)}


def interval(pairs):
    rng = random.Random(86087)
    resamples = [st.median(rng.choices(pairs, k=len(pairs))) for _ in range(4000)]
    return [percentile(resamples, .025), percentile(resamples, .975)]


def read(directory, case, run, mode, rss=True):
    stem = directory / f"{case}-{run}-{mode}"
    with stem.with_suffix(".csv").open() as stream:
        head = next(csv.DictReader([next(stream), next(stream)]))
        rows = list(csv.DictReader(stream))
    totals = [int(row["total_ns"]) for row in rows]
    if rss:
        head["rss_kib"] = int(stem.with_suffix(".rss").read_text())
    head["first_ns"] = totals[0]
    head["total_ns"] = totals[-1]
    head["steady_ns"] = st.median(int(row["ns"]) for row in rows[3*len(rows)//4:])
    head["deopt_rate"] = int(head["deopts"])/max(1, int(head["entries"]))
    return {k: float(v) for k, v in head.items() if k != "reason"}, totals, head["reason"]


def compare(control, tested):
    n = len(control[0][1])
    gains = [a["steady_ns"]-b["steady_ns"] for (a, _, _), (b, _, _) in zip(control, tested)]
    savings = [100*(a[-1]-b[-1])/a[-1] for (_, a, _), (_, b, _) in zip(control, tested)]
    gap = [st.median(a[i]-b[i] for (_, a, _), (_, b, _) in zip(control, tested))
           for i in range(n)]
    delta = st.median(gains)
    bounds = interval(gains)
    end_ci = interval(savings)
    extra = predicted = actual = None
    native = all(m["entries"] > 0 for m, _, _ in tested)
    persistent = native and all(m["retired"] == 0 and m["deopts"] == 0 for m, _, _ in tested)
    stable = persistent and n >= 64 and bounds[0] > 0
    if stable:
        extra = math.ceil(st.median(m["publish_ns"] for m, _, _ in tested)/delta)
        warm = int(st.median(m["first_native"] for m, _, _ in tested))-1
        predicted = warm + extra
        # Exigir que no aparezca otra pérdida en los puntos posteriores.
        last_loss = max((i+1 for i, d in enumerate(gap) if d <= 0), default=0)
        crossing = max(warm, last_loss) + 1
        if crossing <= n and end_ci[0] > 0:
            actual = crossing
    positive = actual is not None and st.median(savings) >= 5
    return {"calls": n, "paired_steady_gain_ns": delta, "steady_ci95_ns": bounds,
            "end_saving_pct": st.median(savings), "end_ci95_pct": end_ci,
            "max_extra_ns": max((b[i] - a[i]) - (b[i-1] - a[i-1] if i else 0)
                                for (_, a, _), (_, b, _) in zip(control, tested) for i in range(n)),
            "stable": stable, "additional_calls": extra, "predicted": predicted,
            "observed": actual, "passes": positive}


def summarize(directory, cases, modes):
    summary = {}
    env = json.loads((directory/"environment.json").read_text(encoding="utf-8"))
    aot = json.loads((directory/"aot.json").read_text()) if env.get("aot", True) else None
    with (directory/"curves.csv").open("w", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["case", "mode", "calls", "median_total_ns", "p95_ns", "p99_ns"])
        for case in cases:
            runs = 30 if case == "cold-call" else 12
            groups = {mode: [read(directory, case, i, mode, env.get("rss", True)) for i in range(1, runs+1)]
                      for mode in modes}
            result = {}
            for mode, group in groups.items():
                metrics = {key: distribution([m[key] for m, _, _ in group]) for key in group[0][0]}
                metrics["reason"] = group[0][2]
                result[mode] = metrics
                for i, times in enumerate(zip(*(t for _, t, _ in group)), 1):
                    writer.writerow([case, mode, i, st.median(times), percentile(times, .95),
                                     percentile(times, .99)])
                if mode != "t1":
                    metrics["comparison"] = compare(groups["t1"], group)
                    if mode in ("forced", "auto"):
                        print(case, mode, metrics["comparison"])
            if aot is not None:
                result["aot"] = {"process_ns": distribution(aot[case]["process_ns"]),
                                 "compile_link_ns": aot[case]["compile_link_ns"],
                                 "file_bytes": aot[case]["file_bytes"]}
            summary[case] = result
    (directory/"summary.json").write_text(json.dumps(summary, indent=2))
    write_report(directory, summary, modes)


def write_report(directory, summary, modes):
    env = json.loads((directory/"environment.json").read_text(encoding="utf-8"))
    lines = ["# Coste y amortización de T2", "",
             f"{env['utc']} · {env['cpu']} · {env['platform']} · base {env['base'][:7]}",
             "", "Se excluye la ronda de calentamiento. Hay 30 procesos por modo en cold-call y 12 en cada otra carga. Los percentiles de cola son descriptivos."]

    if not env.get("aot", True):
        lines.extend(["", "Piloto de Windows sin AOT ni medición de RSS. " + env["limits"] +
                      ". Comparar únicamente modos dentro del mismo ejecutor."])

    def table(title, note, columns):
        lines.extend(["", "## " + title, "", note, "", "| " + columns + " |",
                      "|" + "---|" * (columns.count("|")+1)])

    def row(*values):
        lines.append("| " + " | ".join("—" if v is None else str(v) for v in values) + " |")

    def stats(metric):
        return [f"{metric[k]/1000:.3f}" for k in ("median", "sd", "p95", "p99")]

    table("Amortización frente a T1", "Ahorro mediano emparejado al final e intervalo del 95 %. El cruce exige ventaja sostenida y evidencia de ahorro estable. El criterio añade un mínimo del 5 %.",
          "Carga | Modo | Ahorro % | IC 95 % | Adicionales | Prevista | Cruce confirmado | Cumple")
    for case, group in summary.items():
        for mode in modes[1:]:
            c = group[mode]["comparison"]
            lo, hi = c["end_ci95_pct"]
            row(case, mode, round(c["end_saving_pct"], 2), f"[{lo:.2f}, {hi:.2f}]",
                c["additional_calls"], c["predicted"], c["observed"], "sí" if c["passes"] else "no")

    table("Tiempo en µs", "Medianas para primera llamada y compilación con publicación o rechazo. Máximo individual y mayor diferencia con T1 en el mismo índice de la misma ronda. Las cuatro últimas columnas resumen el total por proceso.",
          "Carga | Modo | Primera | Compilación | Máximo | Δ máx. | Total | DE | p95 | p99")
    for case, group in summary.items():
        for mode in modes:
            m = group[mode]
            row(case, mode, stats(m["first_ns"])[0], stats(m["publish_ns"])[0],
                m["max_ns"]["max"]/1000, m.get("comparison", {}).get("max_extra_ns", 0)/1000,
                *stats(m["total_ns"]))

    table("Actividad y memoria", "Medianas por proceso. Cero en inicio indica ausencia de ejecución nativa. Se indican bytes salvo RSS en KiB. Temporal es una cota. El RSS incluye los búferes de medición.",
          "Carga | Modo | Inicio | Entradas | Salidas a VM | Tasa % | GC | Pico JIT | Retirados | Temporal | Pico heap | Pico RSS")
    for case, group in summary.items():
        for mode in modes:
            m = group[mode]
            def values(*keys):
                return [int(m[k]["median"]) for k in keys]
            row(case, mode, *values("first_native", "entries", "deopts"),
                round(100*m["deopt_rate"]["median"], 3) if m["entries"]["median"] else None,
                *values("gc", "peak_jit", "retired", "scratch_bound", "heap_peak"),
                int(m["rss_kib"]["median"]) if env.get("rss", True) else None)

    table("Curvas acumuladas", "Mediana en µs tras N llamadas. El CSV local conserva cada punto.",
          "Carga | N | T1 | Desactivado | Forzado | Automático")
    points = {}
    with (directory/"curves.csv").open() as stream:
        for entry in csv.DictReader(stream):
            n = int(entry["calls"])
            if n in (1, 8, 32, 33, 34, 64, 128, 256, 512, 1024, 1028, 2048, 4096):
                points.setdefault((entry["case"], n), []).append(float(entry["median_total_ns"])/1000)
    for key, times in points.items():
        row(*key, *times)

    if env.get("aot", True):
        table("AOT LLVM O2", "Programa completo con arranque en µs. Una compilación con enlace por carga. El conductor difiere de las llamadas del host.",
              "Carga | Compilación | Bytes | Proceso | DE | p95 | p99")
        for case, group in summary.items():
            m = group["aot"]
            row(case, m["compile_link_ns"]/1000, m["file_bytes"], *stats(m["process_ns"]))
    (directory/"report.md").write_text("\n".join(lines)+"\n", encoding="utf-8")
