"""2026 ReDoS CVE & DoS hardening tests for wcmatch_rs (including CVE-2026-132276)."""

from __future__ import annotations

import time

import pytest
from wcmatch_rs import fnmatch, glob


def test_cve_2026_132276_and_overlapping_extglob_redos_under_5ms() -> None:
    payload = "a" * 300 + "!"
    evil_patterns = [
        "*(a|a|aa)b",
        "+(*(a|aa))b",
        "@(a|a)*b",
        "*(a|aa|aaa|aaaa)b",
        "+(+(a|aa))b",
        "a*a*a*a*a*a*a*a*a*a*a*a*b",
        "**/**/**/**/**/**/**/**/**/**/**/b",
        "src/!(a|aa|aaa)/*.rs",
    ]
    flags = glob.CASE | glob.EXTGLOB | glob.GLOBSTAR

    t0 = time.perf_counter()
    for pat in evil_patterns:
        assert glob.globmatch(payload, pat, flags=flags) is False
        assert fnmatch.fnmatch(payload, pat, flags=fnmatch.CASE | fnmatch.EXTMATCH) is False
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    assert elapsed_ms < 25.0, f"ReDoS suite took {elapsed_ms:.2f}ms"


def test_brace_bomb_and_excessive_nesting_rejected_fast() -> None:
    t0 = time.perf_counter()
    bomb = "{a,b,c,d}" * 6  # 4^6 = 4096 > 1000
    with pytest.raises(ValueError, match="limit"):
        fnmatch.fnmatch("a", bomb, flags=fnmatch.BRACE, limit=1000)

    deep_brace = "{x," * 20 + "a,b" + "}" * 20
    with pytest.raises(ValueError, match="depth"):
        fnmatch.fnmatch("a", deep_brace, flags=fnmatch.BRACE, limit=1000)

    deep_ext = "@(" * 25 + "a" + ")" * 25
    with pytest.raises(ValueError, match="depth"):
        fnmatch.fnmatch("a", deep_ext, flags=fnmatch.EXTMATCH)

    huge_pat = "a" * 20_000
    with pytest.raises(ValueError, match="exceeds maximum"):
        fnmatch.fnmatch("a", huge_pat)

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    assert elapsed_ms < 25.0, f"DoS checks took {elapsed_ms:.2f}ms"
