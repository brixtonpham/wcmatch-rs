"""Honest warmed-up benchmark (tracemalloc=OFF) comparing wcmatch-rs vs upstream wcmatch."""

from __future__ import annotations

import time
import tracemalloc

from wcmatch import glob as up_glob
from wcmatch_rs import glob as rs_glob

assert not tracemalloc.is_tracing(), "Benchmark must run with tracemalloc=OFF"


def bench(fn, iters: int = 20) -> float:
    for _ in range(3):
        fn()
    t0 = time.perf_counter()
    for _ in range(iters):
        fn()
    return (time.perf_counter() - t0) * 1000.0 / iters


def main() -> None:
    paths_20k = [
        f"services/mod_{i % 25}/src/sub_{i % 7}/file_{i}.{'py' if i % 4 == 0 else 'rs' if i % 4 == 1 else 'ts' if i % 4 == 2 else 'md'}"
        for i in range(20_000)
    ]
    paths_100k = [
        f"repo/pkg_{i % 50}/src/layer_{i % 10}/item_{i}.{'py' if i % 3 == 0 else 'rs' if i % 3 == 1 else 'txt'}"
        for i in range(100_000)
    ]

    flags = rs_glob.CASE | rs_glob.GLOBSTAR | rs_glob.BRACE | rs_glob.NEGATE | rs_glob.SPLIT
    pattern = "**/*.{rs,py}|!**/sub_0/**"

    up_20k = bench(lambda: up_glob.globfilter(paths_20k, pattern, flags=flags), iters=10)
    rs_20k = bench(lambda: rs_glob.globfilter(paths_20k, pattern, flags=flags), iters=10)

    up_100k = bench(lambda: up_glob.globfilter(paths_100k, "**/*.rs", flags=rs_glob.CASE | rs_glob.GLOBSTAR), iters=5)
    rs_100k = bench(lambda: rs_glob.filter_batch(paths_100k, "**/*.rs", flags=rs_glob.CASE | rs_glob.GLOBSTAR), iters=5)

    # Compiled matcher reuse over 20k paths
    up_compiled = up_glob.compile(pattern, flags=flags)
    rs_compiled = rs_glob.compile(pattern, flags=flags)
    up_comp_ms = bench(lambda: up_compiled.filter(paths_20k), iters=10)
    rs_comp_ms = bench(lambda: rs_compiled.filter(paths_20k), iters=10)

    print("Benchmark: wcmatch-rs vs wcmatch (tracemalloc=OFF)")
    print(f"globfilter 20k paths (GLOBSTAR|BRACE|NEGATE|SPLIT):  wcmatch={up_20k:.2f}ms | wcmatch-rs={rs_20k:.2f}ms ({up_20k / rs_20k:.1f}x)")
    print(f"compiled.filter 20k paths:                           wcmatch={up_comp_ms:.2f}ms | wcmatch-rs={rs_comp_ms:.2f}ms ({up_comp_ms / rs_comp_ms:.1f}x)")
    print(f"filter_batch 100k paths (Rayon parallel):            wcmatch={up_100k:.2f}ms | wcmatch-rs={rs_100k:.2f}ms ({up_100k / rs_100k:.1f}x)")


if __name__ == "__main__":
    main()
