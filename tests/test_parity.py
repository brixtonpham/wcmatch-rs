"""Differential parity tests comparing wcmatch_rs against upstream wcmatch."""

from __future__ import annotations

from pathlib import Path

import pytest
from wcmatch import fnmatch as up_fnmatch
from wcmatch import glob as up_glob
from wcmatch_rs import fnmatch as rs_fnmatch
from wcmatch_rs import glob as rs_glob


@pytest.mark.parametrize(
    ("name", "pattern", "flags"),
    [
        ("main.rs", "*.rs", rs_fnmatch.CASE),
        ("main.RS", "*.rs", rs_fnmatch.CASE),
        ("main.RS", "*.rs", rs_fnmatch.IGNORECASE),
        (".hidden.rs", "*.rs", rs_fnmatch.CASE),
        (".hidden.rs", "*.rs", rs_fnmatch.CASE | rs_fnmatch.DOTMATCH),
        (".hidden.rs", ".*.rs", rs_fnmatch.CASE),
        ("file1.py", "file[0-9].py", rs_fnmatch.CASE),
        ("filea.py", "file[!0-9].py", rs_fnmatch.CASE),
        ("foo.py", "*.{py,rs}", rs_fnmatch.CASE | rs_fnmatch.BRACE),
        ("foo.js", "*.{py,rs}", rs_fnmatch.CASE | rs_fnmatch.BRACE),
        ("item03.txt", "item{01..05}.txt", rs_fnmatch.CASE | rs_fnmatch.BRACE),
        ("app.py", "*.py|!test_*.py", rs_fnmatch.CASE | rs_fnmatch.SPLIT | rs_fnmatch.NEGATE),
        ("test_app.py", "*.py|!test_*.py", rs_fnmatch.CASE | rs_fnmatch.SPLIT | rs_fnmatch.NEGATE),
        ("app.py", "*.py|-test_*.py", rs_fnmatch.CASE | rs_fnmatch.SPLIT | rs_fnmatch.NEGATE | rs_fnmatch.MINUSNEGATE),
        ("test_app.py", "*.py|-test_*.py", rs_fnmatch.CASE | rs_fnmatch.SPLIT | rs_fnmatch.NEGATE | rs_fnmatch.MINUSNEGATE),
        ("foo.py", "@(foo|bar).py", rs_fnmatch.CASE | rs_fnmatch.EXTMATCH),
        ("baz.py", "@(foo|bar).py", rs_fnmatch.CASE | rs_fnmatch.EXTMATCH),
        ("foofoo.py", "+(foo|bar).py", rs_fnmatch.CASE | rs_fnmatch.EXTMATCH),
        ("baz.py", "!(foo|bar).py", rs_fnmatch.CASE | rs_fnmatch.EXTMATCH),
        ("foo.py", "!(foo|bar).py", rs_fnmatch.CASE | rs_fnmatch.EXTMATCH),
        ("app.py", "!*.log", rs_fnmatch.CASE | rs_fnmatch.NEGATE | rs_fnmatch.NEGATEALL),
        ("debug.log", "!*.log", rs_fnmatch.CASE | rs_fnmatch.NEGATE | rs_fnmatch.NEGATEALL),
    ],
)
def test_fnmatch_differential_parity(name: str, pattern: str, flags: int) -> None:
    expected = up_fnmatch.fnmatch(name, pattern, flags=flags)
    actual = rs_fnmatch.fnmatch(name, pattern, flags=flags)
    assert actual == expected, f"fnmatch mismatch for ({name!r}, {pattern!r}, {hex(flags)})"


@pytest.mark.parametrize(
    ("path", "pattern", "flags"),
    [
        ("src/main.rs", "src/*.rs", rs_glob.CASE),
        ("src/sub/main.rs", "src/*.rs", rs_glob.CASE),
        ("src/sub/main.rs", "src/**/*.rs", rs_glob.CASE | rs_glob.GLOBSTAR),
        ("src/main.rs", "src/**/*.rs", rs_glob.CASE | rs_glob.GLOBSTAR),
        (".git/config", "**/*.rs", rs_glob.CASE | rs_glob.GLOBSTAR),
        (".git/main.rs", "**/*.rs", rs_glob.CASE | rs_glob.GLOBSTAR),
        (".git/main.rs", "**/*.rs", rs_glob.CASE | rs_glob.GLOBSTAR | rs_glob.DOTMATCH),
        ("a/b/c/mod.py", "*.py", rs_glob.CASE | rs_glob.MATCHBASE),
        (".hidden/mod.py", "*.py", rs_glob.CASE | rs_glob.MATCHBASE),
        ("src/core/lib.rs", "src/!(test|vendor)/*.rs", rs_glob.CASE | rs_glob.EXTGLOB),
        ("src/test/lib.rs", "src/!(test|vendor)/*.rs", rs_glob.CASE | rs_glob.EXTGLOB),
        ("src/vendor/lib.rs", "src/!(test|vendor)/*.rs", rs_glob.CASE | rs_glob.EXTGLOB),
        ("src/a/file.ts", "**/*.{ts,tsx}", rs_glob.CASE | rs_glob.GLOBSTAR | rs_glob.BRACE),
    ],
)
def test_globmatch_differential_parity(path: str, pattern: str, flags: int) -> None:
    expected = up_glob.globmatch(path, pattern, flags=flags)
    actual = rs_glob.globmatch(path, pattern, flags=flags)
    assert actual == expected, f"globmatch mismatch for ({path!r}, {pattern!r}, {hex(flags)})"


def test_filter_and_globfilter_and_batch_parity() -> None:
    paths = [
        "src/lib.rs",
        "src/core/mod.rs",
        "src/test/mod.rs",
        "tests/test_a.py",
        ".git/hooks/pre-commit",
        "README.md",
    ]
    flags = rs_glob.CASE | rs_glob.GLOBSTAR | rs_glob.BRACE | rs_glob.NEGATE | rs_glob.SPLIT
    pat = "**/*.{rs,py}|!**/test/**"
    assert rs_glob.globfilter(paths, pat, flags=flags) == up_glob.globfilter(paths, pat, flags=flags)
    assert rs_glob.filter_batch(paths, pat, flags=flags) == up_glob.globfilter(paths, pat, flags=flags)

    matcher = rs_glob.compile(pat, flags=flags)
    assert matcher.filter(paths) == up_glob.globfilter(paths, pat, flags=flags)


def test_filesystem_glob_and_iglob(tmp_path: Path) -> None:
    (tmp_path / "src" / "sub").mkdir(parents=True)
    (tmp_path / ".hidden").mkdir()
    (tmp_path / "src" / "a.py").write_text("a")
    (tmp_path / "src" / "sub" / "b.py").write_text("b")
    (tmp_path / "src" / "sub" / "c.rs").write_text("c")
    (tmp_path / ".hidden" / "secret.py").write_text("s")

    flags = rs_glob.CASE | rs_glob.GLOBSTAR
    rs_res = sorted(rs_glob.glob("**/*.py", flags=flags, root_dir=tmp_path))
    up_res = sorted(up_glob.glob("**/*.py", flags=flags, root_dir=tmp_path))
    assert rs_res == up_res
    assert sorted(rs_glob.iglob("**/*.py", flags=flags, root_dir=tmp_path)) == up_res

    rs_nodir = sorted(
        rs_glob.glob("**/*", flags=rs_glob.CASE | rs_glob.GLOBSTAR | rs_glob.NODIR, root_dir=tmp_path)
    )
    up_nodir = sorted(
        up_glob.glob("**/*", flags=up_glob.CASE | up_glob.GLOBSTAR | up_glob.NODIR, root_dir=tmp_path)
    )
    assert rs_nodir == up_nodir


def test_fnmatchcase_and_translate() -> None:
    assert rs_fnmatch.fnmatchcase("main.rs", "*.rs") is True
    assert rs_fnmatch.fnmatchcase("main.RS", "*.rs") is False
    inc, exc = rs_fnmatch.translate("*.py|!test_*.py", flags=rs_fnmatch.SPLIT | rs_fnmatch.NEGATE)
    assert len(inc) == 1
    assert len(exc) == 1
