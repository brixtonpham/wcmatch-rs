#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::compiler::WcMatcherCore;
use crate::flags::MatchFlags;

fn is_magic_segment(seg: &str) -> bool {
    seg.bytes().any(|b| {
        matches!(
            b,
            b'*' | b'?' | b'[' | b']' | b'{' | b'}' | b'(' | b')' | b'!' | b'@' | b'+'
        )
    })
}

fn is_abs_pattern(pattern: &str) -> bool {
    let b = pattern.as_bytes();
    pattern.starts_with('/')
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'/' || b[2] == b'\\'))
}

fn static_dir_prefix(pattern: &str) -> (bool, PathBuf, usize) {
    let normalized = pattern.replace('\\', "/");
    let is_abs = is_abs_pattern(&normalized);
    let b = normalized.as_bytes();
    let (mut prefix, rest) =
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/' {
            (PathBuf::from(&normalized[..3]), &normalized[3..])
        } else if normalized.starts_with('/') {
            (PathBuf::from("/"), normalized.trim_start_matches('/'))
        } else {
            (PathBuf::new(), normalized.as_str())
        };
    let mut consumed = 0usize;
    let segs: Vec<&str> = rest.split('/').collect();
    // Never consume the last segment as a directory prefix
    let limit = segs.len().saturating_sub(1);
    for &seg in &segs[..limit] {
        if seg.is_empty() || is_magic_segment(seg) {
            break;
        }
        prefix.push(seg);
        consumed += 1;
    }
    let remaining_depth = segs.len().saturating_sub(consumed);
    (is_abs, prefix, remaining_depth)
}

pub fn glob_filesystem(
    patterns: &[String],
    exclude_patterns: &[String],
    root_dir: Option<&str>,
    flags: MatchFlags,
    limit: usize,
) -> Result<Vec<String>, String> {
    if flags.is_nounique() && patterns.len() > 1 {
        let mut all = Vec::new();
        for p in patterns {
            let sub = glob_filesystem(
                std::slice::from_ref(p),
                exclude_patterns,
                root_dir,
                flags,
                limit,
            )?;
            all.extend(sub);
        }
        return Ok(all);
    }

    let matcher = WcMatcherCore::compile(patterns, exclude_patterns, flags, limit)?;
    let raw_inc = matcher.raw_includes();
    if raw_inc.is_empty() {
        return Ok(Vec::new());
    }

    let wants_trailing_slash = raw_inc.iter().any(|p| p.ends_with('/'));
    let all_abs = raw_inc.iter().all(|p| is_abs_pattern(p));
    let base = match root_dir {
        Some(r) if !r.is_empty() => PathBuf::from(r),
        _ => PathBuf::from("."),
    };

    // Determine pruned walk root and max_depth
    let (walk_root, max_depth_opt) = if raw_inc.len() == 1 {
        let (is_abs, prefix, rem_depth) = static_dir_prefix(&raw_inc[0]);
        let root = if is_abs {
            prefix
        } else if prefix.as_os_str().is_empty() {
            base.clone()
        } else {
            base.join(prefix)
        };
        let depth = if flags.is_globstar() || flags.is_matchbase() {
            None
        } else {
            Some(rem_depth.max(1))
        };
        (root, depth)
    } else if all_abs {
        // Common static prefix across absolute patterns
        let (_, first_prefix, _) = static_dir_prefix(&raw_inc[0]);
        (first_prefix, None)
    } else {
        let depth = if flags.is_globstar() || flags.is_matchbase() {
            None
        } else {
            let max_segs = raw_inc
                .iter()
                .map(|p| p.trim_end_matches('/').split('/').count())
                .max()
                .unwrap_or(1);
            Some(max_segs.max(1))
        };
        (base.clone(), depth)
    };

    if !walk_root.exists() {
        return Ok(Vec::new());
    }

    let mut walker = WalkDir::new(&walk_root).follow_links(flags.is_follow());
    if let Some(d) = max_depth_opt {
        walker = walker.max_depth(d);
    }

    let allow_dot = flags.is_dotmatch() || matcher.allows_dot_prefix();
    let mut results = Vec::new();
    let mut seen = if flags.is_nounique() {
        None
    } else {
        Some(HashSet::new())
    };

    let iter = walker.into_iter().filter_entry(|entry| {
        if entry.depth() == 0 {
            return true;
        }
        if !allow_dot {
            if let Some(name) = entry.file_name().to_str() {
                if name.starts_with('.') && name != "." && name != ".." {
                    return false;
                }
            }
        }
        true
    });

    for entry in iter.filter_map(Result::ok) {
        if entry.depth() == 0 && !wants_trailing_slash {
            continue;
        }
        let is_dir = entry.file_type().is_dir();
        if is_dir && flags.is_nodir() {
            continue;
        }

        let match_path = if all_abs {
            entry.path()
        } else {
            match entry.path().strip_prefix(&base) {
                Ok(p) => p,
                Err(_) => entry.path(),
            }
        };

        let mut posix = path_to_posix(match_path);
        if posix.is_empty() {
            continue;
        }

        let matched = if is_dir && wants_trailing_slash {
            let with_slash = format!("{posix}/");
            if matcher.is_match(&with_slash) {
                posix = with_slash;
                true
            } else {
                matcher.is_match(&posix)
            }
        } else {
            matcher.is_match(&posix)
        };

        if matched {
            let mut display = if cfg!(windows) {
                posix.replace('/', "\\")
            } else {
                posix
            };

            if is_dir && flags.is_mark() && !display.ends_with('/') && !display.ends_with('\\') {
                display.push(std::path::MAIN_SEPARATOR);
            }

            if let Some(ref mut set) = seen {
                if !set.insert(display.clone()) {
                    continue;
                }
            }
            results.push(display);
        }
    }

    Ok(results)
}

fn path_to_posix(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}
