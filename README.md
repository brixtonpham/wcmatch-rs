# wcmatch-rs

Fast, linear-time, 2026-ReDoS-hardened Rust drop-in replacement for Python's `wcmatch` with GIL-released Rayon batch filtering.

## Features

- **Drop-in `wcmatch.fnmatch` & `wcmatch.glob` APIs**: `fnmatch`, `fnmatchcase`, `filter`, `translate`, `globmatch`, `globfilter`, `glob`, `iglob`, `compile` (`WcMatcher`), plus GIL-released Rayon `filter_batch`
- **Full flag compatibility**: `CASE`, `IGNORECASE`, `RAWCHARS`, `NEGATE`, `MINUSNEGATE`, `NEGATEALL`, `DOTMATCH` / `DOTGLOB`, `EXTMATCH` / `EXTGLOB`, `GLOBSTAR`, `BRACE`, `REALPATH`, `FOLLOW`, `SPLIT`, `MATCHBASE`, `NODIR`, `NOUNIQUE`, `MARK`, `GLOBTILDE`, `FORCEUNIX`, `FORCEWIN`
- **Memory-safe Rust core**: `#![forbid(unsafe_code)]` crate-wide, `abi3-py39` wheel, zero runtime Python dependencies
- **2026 ReDoS CVE-hardened** (including CISA-flagged `CVE-2026-132276`):
  - All standard globs and positive extglobs (`@(...)`, `?(...)`, `*(...)`, `+(...)`) compile to Rust's linear-time `regex` DFA/PikeVM (zero backtracking)
  - Arbitrary negated extglobs (`!(...)`, including nested `!(a|!(b))`, multiple `!(a)!(b)`, and wildcard-adjacent `a*!(b)b`) execute via a memoized polynomial-time AST evaluator
  - Strictly bounded brace expansion (`limit` cap + aggregate pattern budget + nesting depth cap) and consecutive `**` collapsing prevent memory/CPU exhaustion

## Usage

```python
from wcmatch_rs import fnmatch, glob

fnmatch.fnmatch("src/main.rs", "*.{rs,py}", flags=fnmatch.BRACE | fnmatch.CASE)
glob.globmatch("src/core/lib.rs", "src/!(test|vendor)/*.rs", flags=glob.EXTGLOB | glob.CASE)

# GIL-released Rayon parallel filtering over large path lists
matches = glob.filter_batch(paths, "**/*.{rs,py}|!**/target/**", flags=glob.GLOBSTAR | glob.BRACE | glob.NEGATE | glob.SPLIT)
```

## Benchmarks

Measured with `python demos/bench_wcmatch.py` (`tracemalloc=OFF`, Python 3.12, Apple Silicon, warmed up) against `wcmatch==13.0`:

| Scenario | `wcmatch` (Python) | `wcmatch-rs` | Speedup |
| --- | ---: | ---: | ---: |
| `globfilter` 20k paths (`GLOBSTAR\|BRACE\|NEGATE\|SPLIT`) | 93.09 ms | 3.91 ms | **23.8x** |
| `compiled.filter` 20k paths | 92.22 ms | 3.60 ms | **25.6x** |
| `filter_batch` 100k paths (Rayon parallel) | 211.19 ms | 13.16 ms | **16.0x** |

## License

MIT
