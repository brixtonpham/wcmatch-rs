"""Fast, linear-time, 2026-ReDoS-hardened Rust drop-in replacement for wcmatch."""

from . import fnmatch, glob
from ._core import WcMatcher, filter_batch

__all__ = ["WcMatcher", "filter_batch", "fnmatch", "glob"]
__version__ = "0.1.0"
