#!/usr/bin/env bash
# Ejecutar bajo limit-load.sh. Diagnóstico por perfil fuera de la certificación.
set -euo pipefail
bins=$1
out=$2
compiler=$3
mkdir "$out"
exec 2>"$out/log"
set -x
git rev-parse HEAD > "$out/revision"
git diff -- crates > "$out/workspace.patch"
sha256sum "$compiler" "$bins/compile_profile" > "$out/hashes"
rustc -Vv > "$out/environment"
uname -a >> "$out/environment"
lscpu >> "$out/environment"
systemctl --user show negu-load.scope -p MemoryCurrent -p CPUUsageNSec -p MemoryHigh -p MemoryMax >> "$out/environment"
for profile in nano core full; do
    tier=t1 suffix= cli=negu
    case $profile in
        nano) tier=t0 cli=nano ;;
        full) suffix=-full cli=negu-full ;;
    esac
    file=$out/$profile
    sha256sum "$bins/$cli" "$bins/"{phase_bench,multi_instance,vm_work_profile}"$suffix" >> "$out/hashes"
    size "$bins/$cli" > "$file.size"
    readelf -d "$bins/$cli" > "$file.dynamic"
    objdump -Cd "$bins/$cli" | awk '/^[0-9a-f]+ </ {show=/dispatch_until|push_call_from_regs_with_nt/} show' > "$file.asm"
    "$compiler" build benchmarks/workloads/startup.js --target bytecode -o "$file.nbc"
    args=(run "$file.nbc")
    if [[ $profile == nano ]]; then args=("$file.nbc"); fi
    /usr/bin/time -v env LD_DEBUG=statistics "$bins/$cli" "${args[@]}" > "$file.stdout" 2>"$file.loader"
    for mode in empty-proc empty shared; do
        for n in 1 10 100; do
            "$bins/multi_instance$suffix" --profile "$profile" --instances "$n" --mode "$mode" --workload benchmarks/workloads/startup.js --two-cycles >> "$file.memory"
            if [[ $mode == empty-proc ]]; then break; fi
        done
    done
    for w in startup rules-short app-bundle; do
        "$compiler" build "benchmarks/workloads/$w.js" --target bytecode -o "$file-$w.nbc"
        "$bins/phase_bench$suffix" --profile "$profile" --tier "$tier" --nbc "$file-$w.nbc" --single-shot > "$file-$w.phases"
    done
    for w in fibonacci closures arithmetic-loop string-build object-shapes array-ops richards deltablue; do
        "$bins/vm_work_profile$suffix" --profile "$profile" --tier "$tier" --workload "$w" --runs 1 > "$file-$w.vm"
    done
done
"$bins/compile_profile" > "$out/compiler.json"
