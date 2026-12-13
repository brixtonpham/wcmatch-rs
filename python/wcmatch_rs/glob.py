"""Drop-in replacement for ``wcmatch.glob`` backed by Rust linear-time DFA & Rayon."""

from __future__ import annotations

import os
from collections.abc import Iterable, Iterator, Sequence
from typing import TypeVar, Union

from ._core import WcMatcher as _NativeWcMatcher
from ._core import filter_batch as _filter_batch
from ._core import filter_batch_indices as _filter_batch_indices
from ._core import glob_fs as _glob_fs
from ._core import match_one as _match_one
from ._core import translate_patterns as _translate_patterns

CASE = C = 0x1
IGNORECASE = I = 0x2
RAWCHARS = R = 0x4
NEGATE = N = 0x8
MINUSNEGATE = M = 0x10
_PATHNAME = 0x20
DOTMATCH = DOTGLOB = D = 0x40
EXTMATCH = EXTGLOB = E = 0x80
GLOBSTAR = G = 0x100
BRACE = B = 0x200
REALPATH = P = 0x400
FOLLOW = L = 0x800
SPLIT = S = 0x1000
MATCHBASE = X = 0x2000
NODIR = O = 0x4000
NEGATEALL = A = 0x8000
FORCEWIN = W = 0x10000
FORCEUNIX = U = 0x20000
GLOBTILDE = T = 0x40000
NOUNIQUE = Q = 0x80000
MARK = K = 0x1000000

PathLikeStr = Union[str, os.PathLike[str]]
PatternInput = Union[str, Sequence[str]]
_T = TypeVar("_T", bound=PathLikeStr)

__all__ = [
    "BRACE",
    "CASE",
    "DOTGLOB",
    "DOTMATCH",
    "EXTGLOB",
    "EXTMATCH",
    "FOLLOW",
    "FORCEUNIX",
    "FORCEWIN",
    "GLOBSTAR",
    "GLOBTILDE",
    "IGNORECASE",
    "MARK",
    "MATCHBASE",
    "MINUSNEGATE",
    "NEGATE",
    "NEGATEALL",
    "NODIR",
    "NOUNIQUE",
    "RAWCHARS",
    "REALPATH",
    "SPLIT",
    "A",
    "B",
    "C",
    "D",
    "E",
    "G",
    "I",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "W",
    "WcMatcher",
    "X",
    "compile",
    "filter_batch",
    "glob",
    "globfilter",
    "globmatch",
    "iglob",
    "translate",
]


def _ensure_str_path(p: object) -> str:
    if isinstance(p, (bytes, bytearray)):
        raise TypeError("bytes paths are not supported; pass str or os.PathLike[str]")
    res = os.fspath(p)  # type: ignore[arg-type]
    if isinstance(res, bytes):
        raise TypeError("bytes paths are not supported; pass str or os.PathLike[str]")
    return res


def _normalize_patterns(patterns: PatternInput | None, flags: int) -> list[str]:
    if patterns is None:
        return []
    if isinstance(patterns, (bytes, bytearray)):
        raise TypeError("bytes patterns are not supported; pass str or Sequence[str]")
    raw = [patterns] if isinstance(patterns, str) else [_ensure_str_path(p) for p in patterns]
    if flags & GLOBTILDE:
        return [os.path.expanduser(p) for p in raw]
    return raw


def _exists_on_fs(path_str: str, root_dir: str | None) -> bool:
    target = os.path.join(root_dir, path_str) if root_dir and not os.path.isabs(path_str) else path_str
    return os.path.lexists(target)


class WcMatcher:
    """Compiled glob matcher for repeated fast matching and Rayon batch filtering."""

    def __init__(
        self,
        patterns: PatternInput,
        *,
        flags: int = 0,
        limit: int = 1000,
        exclude: PatternInput | None = None,
        root_dir: PathLikeStr | None = None,
    ) -> None:
        eff_flags = flags | _PATHNAME
        self._flags = eff_flags
        self._root_dir = _ensure_str_path(root_dir) if root_dir is not None else None
        self._native = _NativeWcMatcher(
            _normalize_patterns(patterns, eff_flags),
            flags=eff_flags,
            limit=limit,
            exclude=_normalize_patterns(exclude, eff_flags) if exclude is not None else None,
        )

    def match(self, filename: PathLikeStr) -> bool:
        p = _ensure_str_path(filename)
        if (self._flags & REALPATH) and not _exists_on_fs(p, self._root_dir):
            return False
        return self._native.match_path(p)

    def filter(self, filenames: Iterable[_T]) -> list[_T]:
        items = list(filenames)
        if not items:
            return []
        if not (self._flags & REALPATH) and all(type(x) is str for x in items):
            return self._native.filter(items)  # type: ignore[return-value]
        strs = [_ensure_str_path(x) for x in items]
        indices = self._native.filter_indices(strs)
        if self._flags & REALPATH:
            return [items[i] for i in indices if _exists_on_fs(strs[i], self._root_dir)]
        return [items[i] for i in indices]


def compile(
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
    root_dir: PathLikeStr | None = None,
) -> WcMatcher:
    return WcMatcher(patterns, flags=flags, limit=limit, exclude=exclude, root_dir=root_dir)


def globmatch(
    filename: PathLikeStr,
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
    root_dir: PathLikeStr | None = None,
) -> bool:
    eff_flags = flags | _PATHNAME
    p = _ensure_str_path(filename)
    root = _ensure_str_path(root_dir) if root_dir is not None else None
    if (eff_flags & REALPATH) and not _exists_on_fs(p, root):
        return False
    return _match_one(
        p,
        _normalize_patterns(patterns, eff_flags),
        flags=eff_flags,
        limit=limit,
        exclude=_normalize_patterns(exclude, eff_flags) if exclude is not None else None,
    )


def globfilter(
    filenames: Iterable[_T],
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
    root_dir: PathLikeStr | None = None,
) -> list[_T]:
    eff_flags = flags | _PATHNAME
    items = list(filenames)
    if not items:
        return []
    root = _ensure_str_path(root_dir) if root_dir is not None else None
    if not (eff_flags & REALPATH) and all(type(x) is str for x in items):
        return _filter_batch(  # type: ignore[return-value]
            items,
            _normalize_patterns(patterns, eff_flags),
            flags=eff_flags,
            limit=limit,
            exclude=_normalize_patterns(exclude, eff_flags) if exclude is not None else None,
        )
    strs = [_ensure_str_path(x) for x in items]
    indices = _filter_batch_indices(
        strs,
        _normalize_patterns(patterns, eff_flags),
        flags=eff_flags,
        limit=limit,
        exclude=_normalize_patterns(exclude, eff_flags) if exclude is not None else None,
    )
    if eff_flags & REALPATH:
        return [items[i] for i in indices if _exists_on_fs(strs[i], root)]
    return [items[i] for i in indices]


def filter_batch(
    paths: Iterable[_T],
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
    root_dir: PathLikeStr | None = None,
) -> list[_T]:
    """GIL-released Rayon parallel batch glob filter over paths."""
    return globfilter(
        paths,
        patterns,
        flags=flags,
        limit=limit,
        exclude=exclude,
        root_dir=root_dir,
    )


def glob(
    patterns: PatternInput,
    *,
    flags: int = 0,
    root_dir: PathLikeStr | None = None,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> list[str]:
    eff_flags = flags | _PATHNAME
    root = _ensure_str_path(root_dir) if root_dir is not None else None
    return _glob_fs(
        _normalize_patterns(patterns, eff_flags),
        flags=eff_flags,
        root_dir=root,
        limit=limit,
        exclude=_normalize_patterns(exclude, eff_flags) if exclude is not None else None,
    )


def iglob(
    patterns: PatternInput,
    *,
    flags: int = 0,
    root_dir: PathLikeStr | None = None,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> Iterator[str]:
    return iter(
        glob(
            patterns,
            flags=flags,
            root_dir=root_dir,
            limit=limit,
            exclude=exclude,
        )
    )


def translate(
    patterns: PatternInput,
    *,
    flags: int = 0,
    limit: int = 1000,
    exclude: PatternInput | None = None,
) -> tuple[list[str], list[str]]:
    eff_flags = flags | _PATHNAME
    return _translate_patterns(
        _normalize_patterns(patterns, eff_flags),
        flags=eff_flags,
        limit=limit,
        exclude=_normalize_patterns(exclude, eff_flags) if exclude is not None else None,
    )
