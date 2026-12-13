"""Audit regression tests covering all P0 and P1 findings for wcmatch_rs."""

from __future__ import annotations

import os
import re
import time
from pathlib import Path

import pytest
from wcmatch import fnmatch as up_fnmatch
from wcmatch import glob as up_glob
from wcmatch_rs import fnmatch, glob


def test_posix_character_classes() -> None:
    assert fnmatch.fnmatch("abc123", "[[:alpha:]][[:alpha:]][[:alpha:]][[:digit:]]*", flags=fnmatch.CASE)
    assert not fnmatch.fnmatch("123abc", "[[:alpha:]]*", flags=fnmatch.CASE)


def test_large_batch_rayon_filter_preserves_order() -> None:
    paths = [f"pkg/sub_{i % 10}/file_{i}.{'rs' if i % 3 == 0 else 'py'}" for i in range(5000)]
    res = glob.filter_batch(paths, "**/*.rs", flags=glob.CASE | glob.GLOBSTAR)
    expected = [p for p in paths if p.endswith(".rs")]
    assert res == expected


def test_p0_1_brace_sequence_step_overflow_and_zero() -> None:
    assert fnmatch.fnmatch("0", "{0..10..-9223372036854775808}", flags=fnmatch.BRACE) is True
    assert fnmatch.fnmatch("-9223372036854775808", "{0..10..-9223372036854775808}", flags=fnmatch.BRACE) is False
    assert fnmatch.fnmatch("a", "{a..z..4294967296}", flags=fnmatch.BRACE) is True
    assert fnmatch.fnmatch("a", "{a..z..2147483648}", flags=fnmatch.BRACE) is True
    assert fnmatch.fnmatch("0", "{0..10..0}", flags=fnmatch.BRACE) is True


def test_p0_2_absolute_glob_and_pruning_fast(tmp_path: Path) -> None:
    (tmp_path / "sub").mkdir()
    (tmp_path / "sub" / "a.py").write_text("a")
    t0 = time.perf_counter()
    abs_pat = f"{tmp_path.as_posix()}/sub/*.py"
    res = glob.glob(abs_pat)
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    assert elapsed_ms < 50.0
    assert len(res) == 1
    assert res[0].replace("\\", "/").endswith("sub/a.py")


def test_p0_3_aggregate_brace_pattern_budget_enforced_early() -> None:
    t0 = time.perf_counter()
    with pytest.raises(ValueError, match="exceed"):
        fnmatch.fnmatch("0", ["{0..4000}"] * 20, flags=fnmatch.BRACE, limit=5000)
    assert (time.perf_counter() - t0) * 1000.0 < 50.0


def test_p0_4_escaped_chars_and_reversed_ranges_in_char_class() -> None:
    assert fnmatch.fnmatch("d", r"[\d]", flags=fnmatch.CASE) is True
    assert fnmatch.fnmatch("5", r"[\d]", flags=fnmatch.CASE) is False
    assert fnmatch.fnmatch("p", r"[\p]", flags=fnmatch.CASE) is True
    assert fnmatch.fnmatch("a", "[z-a]", flags=fnmatch.CASE) is False


def test_p0_5_negative_limit_handled_cleanly() -> None:
    assert fnmatch.fnmatch("a", "{a,b}", flags=fnmatch.BRACE, limit=-1) is True


@pytest.mark.parametrize(
    ("text", "pat", "expected"),
    [
        ("xy", "!(a)!(b)", True),
        ("ab", "!(a)!(b)", True),
        ("a", "!(a)!(b)", True),
        ("c", "!(a|!(b))", False),
        ("a", "!(!(b))", False),
        ("b", "!(!(b))", True),
        ("ab", "a*!(b)", True),
        ("ab", "!(a)*", True),
        ("b", "*!(b)*", True),
        ("ab", "*!(b)", True),
        ("aabb", "a*!(b)b", True),
        ("foo", "@(!(bar))", True),
        ("bar", "@(!(bar))", False),
        ("foo", "+(!(bar))", True),
        ("!(foo", "!(foo", True),
    ],
)
def test_p1_1_complex_negated_extglob_parity(text: str, pat: str, expected: bool) -> None:
    flags = fnmatch.CASE | fnmatch.EXTMATCH
    assert fnmatch.fnmatch(text, pat, flags=flags) is expected


@pytest.mark.parametrize(
    ("path", "pat", "flags", "is_glob"),
    [
        (".hidden/bar", "*/!(foo)", glob.CASE | glob.EXTMATCH, True),
        (".hidden", "**hidden", glob.CASE, True),
        (".hidden", "[.]hidden", glob.CASE, True),
        (".hidden", "[!a]hidden", glob.CASE, True),
        ("a/.hidden", "a/[!b]hidden", glob.CASE, True),
        (".hidden", r"\.hidden", fnmatch.CASE, False),
        (".hidden", "@(.hidden)", fnmatch.CASE | fnmatch.EXTMATCH, False),
        (".hidden", "*(.)hidden", fnmatch.CASE | fnmatch.EXTMATCH, False),
        (".hidden", "?(.)hidden", fnmatch.CASE | fnmatch.EXTMATCH, False),
    ],
)
def test_p1_2_dotmatch_leading_dot_parity(path: str, pat: str, flags: int, is_glob: bool) -> None:
    if is_glob:
        assert glob.globmatch(path, pat, flags=flags) == up_glob.globmatch(path, pat, flags=flags)
    else:
        assert fnmatch.fnmatch(path, pat, flags=flags) == up_fnmatch.fnmatch(path, pat, flags=flags)


def test_p1_3_default_case_sensitivity_matches_upstream() -> None:
    assert fnmatch.fnmatch("FOO", "foo") == up_fnmatch.fnmatch("FOO", "foo")
    assert glob.globmatch("FOO", "foo") == up_glob.globmatch("FOO", "foo")


def test_p1_4_rawchars_semantics_match_upstream() -> None:
    assert fnmatch.fnmatch("a\nb", r"a\nb", flags=fnmatch.RAWCHARS) is True
    assert fnmatch.fnmatch(r"a\nb", r"a\nb", flags=fnmatch.RAWCHARS) is False
    assert fnmatch.fnmatch("a*b", r"a\*b", flags=fnmatch.RAWCHARS) is True


def test_p1_5_realpath_trailing_slash_nounique_negateall(tmp_path: Path) -> None:
    (tmp_path / "sub").mkdir()
    (tmp_path / "a.py").write_text("a")
    assert glob.glob("sub/", root_dir=tmp_path) == [f"sub{os.sep}"]
    assert glob.glob(["*.py", "*.py"], flags=glob.NOUNIQUE, root_dir=tmp_path) == ["a.py", "a.py"]
    assert glob.globmatch("nonexistent.py", "*.py", flags=glob.REALPATH, root_dir=tmp_path) is False
    assert glob.globmatch("a.py", "*.py", flags=glob.REALPATH, root_dir=tmp_path) is True
    assert glob.globmatch("a/b.py", "!*.log", flags=glob.NEGATE | glob.NEGATEALL) is True


def test_p1_6_translate_negated_extglob_compiles_in_python_re() -> None:
    inc, _ = fnmatch.translate("!(foo)", flags=fnmatch.EXTMATCH)
    compiled = re.compile(inc[0])
    assert compiled.match("bar") is not None
    assert compiled.match("foo") is None


def test_p1_7_bytes_rejected_cleanly_and_pathlike_preserved() -> None:
    with pytest.raises(TypeError, match="bytes"):
        fnmatch.fnmatch("a.py", b"*.py")  # type: ignore[arg-type]
    paths = [Path("a.py"), Path("b.rs")]
    filtered = fnmatch.filter(paths, "*.py", flags=fnmatch.CASE)
    assert filtered == [Path("a.py")]
    assert isinstance(filtered[0], Path)


def test_p2_1_sequential_non_nested_braces_not_capped_as_nested() -> None:
    pat = "{a}" * 17
    assert fnmatch.fnmatch(pat, pat, flags=fnmatch.BRACE) is True
