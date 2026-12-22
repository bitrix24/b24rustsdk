#!/usr/bin/env bash
# Run every synthetic benchmark in release mode and write one JSON line per
# bench (name, median_ns, p95_ns, min_ns, allocs, bytes, peak_bytes, iters,
# samples and throughput) to the output file.
#
#   tools/bench.sh OUT.jsonl [FILTER]
#
# FILTER is a substring of bench names (for example `pager/` or `batch`).
# Allocation counts are per iteration and deterministic for CPU benches;
# timings are the noisy signal. Close other heavy processes before running.
set -euo pipefail

if [[ $# -lt 1 ]]; then
    echo "usage: $0 OUT.jsonl [FILTER]" >&2
    exit 2
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$1"
filter="${2:-}"
case "$out" in
    /*) ;;
    *) out="$PWD/$out" ;;
esac
mkdir -p "$(dirname "$out")"
: > "$out"

benches=(cpu_batch cpu_response cpu_app e2e_call e2e_batch e2e_pager e2e_multipart e2e_blocking)

# The 1000-connection fan-out needs more descriptors than some shells allow.
ulimit -n 65536 2>/dev/null || ulimit -n 8192 2>/dev/null || true
# Benches do not need stripped binaries; skipping strip avoids a toolchain step.
export CARGO_PROFILE_BENCH_STRIP=false
export B24_BENCH_OUT="$out"

# The 1000-call fan-out leaves thousands of client sockets in TIME_WAIT. On
# macOS that can exhaust the ephemeral port range, and the next bench then
# fails with AddrNotAvailable. Wait (up to 2 minutes) for them to drain.
wait_for_ports() {
    local i n
    for i in $(seq 1 120); do
        n=$(netstat -an -p tcp 2>/dev/null | grep -c TIME_WAIT || true)
        [[ "$n" -lt 2000 ]] && return 0
        [[ "$i" -eq 1 ]] && echo "   waiting for $n TIME_WAIT sockets to drain" >&2
        sleep 1
    done
}

cd "$root"
for bench in "${benches[@]}"; do
    wait_for_ports
    echo "== $bench" >&2
    if [[ -n "$filter" ]]; then
        cargo bench --locked --offline --all-features --bench "$bench" -- "$filter"
    else
        cargo bench --locked --offline --all-features --bench "$bench"
    fi
done
echo "wrote $(wc -l < "$out" | tr -d ' ') results to $out" >&2
