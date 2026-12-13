"""Drop-in replacement for ``wcmatch.fnmatch`` backed by Rust linear-time DFA & Rayon."""

from __future__ import annotations

import os
from collections.abc import Iterable, Sequence
from typing import TypeVar, Union

from ._core import WcMatcher as _NativeWcMatcher
from ._core import filter_batch_indices as _filter_batch_indices
from ._core import match_one as _match_one
from ._core import translate_patterns as _translate_patterns

CASE = C = 0x1
IGNORECASE = I = 0x2
RAWCHARS = R = 0x4
NEGATE = N = 0x8
MINUSNEGATE = M = 0x10
DOTMATCH = D = 0x40
EXTMATCH = EXTGLOB = E = 0x80
BRACE = B = 0x200
SPLIT = S = 0x1000
NEGATEALL = A = 0x8000
FORCEWIN = W = 0x10000
FORCEUNIX = U = 0x20000

PathLikeStr = Union[str, os.PathLike[str]]
PatternInput = Union[str, Sequence[str]]
_T = TypeVar("_T", bound=PathLikeStr)

__all__ = [
    "BRACE",
    "CASE",
    "DOTMATCH",
    "EXTGLOB",
    "EXTMATCH",
    "FORCEUNIX",
    "FORCEWIN",
    "IGNORECASE",
    "MINUSNEGATE",
    "NEGATE",
    "NEGATEALL",
    "RAWCHARS",
    "SPLIT",
    "A",
    "B",
    "C",
    "D",
    "E",
    "I",
    "M",
    "N",
    "R",
    "S",
    "U",
    "W",
    "WcMatcher",
    "compile",
    "filter",
    "filter_batch",
    "fnmatch",
    "fnmatchcase",
    "translate",
]


def _ensure_str_path(p: object) -> str:
    if isinstance(p, (bytes, bytearray)):
        raise TypeError("bytes paths are not supported; pass str or os.PathLike[str]")
    res = os.fspath(p)  # type: ignore[arg-type]
    if isinstance(res, bytes):
        raise TypeError("bytes paths are not supported; pass str or os.PathLike[str]")
    return res


def _normalize_patterns(patterns: PatternInput | None) -> list[str]:
    if patterns is None:
        return []
    if isinstance(patterns, (bytes, bytearray)):
        raise TypeError("bytes patterns are not supported; pass str or Sequence[str]")
    if isinstance(patterns, str):
        return [patterns]
    return [_ensure_str_path(p) for p in patterns]


class WcMatcher:
    """Compiled pattern matcher for repeated fast matching and Rayon batch filtering."""

    def __init__(
        self,
        patterns: PatternInput,
        *,
        flags: int = 0,
        limit: int = 1000,
        exclude: PatternInput | None = None,
    ) -> None:
        self._native = _NativeWcMatcher(
            _normalize_patterns(patterns),
            flags=flags,
            limit=limit,
            exclude=_normalize_patterns(exclude) if exclude is not None else None,
        )

    def match(self, filename: PathLikeStr) -> bool:
        return self._native.match_path(_ensure_str_path(filename))

    def filter(self, filenames: Iterable[_T]) -> list[_T]:
        items = list(filenames)
        if not items:
            return []
        if all(type(x) is str for x in items):
            return self._native.filter(items)  # type: ignore[return-value]
        strs = [_ensure_str_path(x) for x in items]
        indices = self._native.filter_indices(strs)
        return [items[i] for i in indices]


def compile(
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> WcMatcher:
    return WcMatcher(patterns, flags=flags, limit=limit, exclude=exclude)


def fnmatch(
    filename: PathLikeStr,
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> bool:
    return _match_one(
        _ensure_str_path(filename),
        _normalize_patterns(patterns),
        flags=flags,
        limit=limit,
        exclude=_normalize_patterns(exclude) if exclude is not None else None,
    )


def fnmatchcase(
    filename: PathLikeStr,
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> bool:
    return fnmatch(
        filename,
        patterns,
        flags=(flags & ~IGNORECASE) | CASE,
        limit=limit,
        exclude=exclude,
    )


def filter(
    filenames: Iterable[_T],
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> list[_T]:
    items = list(filenames)
    if not items:
        return []
    strs = [_ensure_str_path(x) for x in items]
    indices = _filter_batch_indices(
        strs,
        _normalize_patterns(patterns),
        flags=flags,
        limit=limit,
        exclude=_normalize_patterns(exclude) if exclude is not None else None,
    )
    return [items[i] for i in indices]


def filter_batch(
    paths: Iterable[_T],
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> list[_T]:
    """GIL-released Rayon parallel batch filter over paths."""
    return filter(paths, patterns, flags=flags, limit=limit, exclude=exclude)


def translate(
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> tuple[list[str], list[str]]:
    return _translate_patterns(
        _normalize_patterns(patterns),
        flags=flags,
        limit=limit,
        exclude=_normalize_patterns(exclude) if exclude is not None else None,
    )
