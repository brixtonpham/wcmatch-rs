#![forbid(unsafe_code)]

pub const MAX_BRACE_LIMIT: usize = 10_000;
const MAX_BRACE_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BraceError(pub String);

impl std::fmt::Display for BraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for BraceError {}

/// Expand bash-style brace expressions (`{a,b}`, `{1..5}`, `{1..10..2}`, `{a..z}`)
/// with a strict upper bound on total generated patterns to prevent exponential brace bombs.
pub fn expand_braces(pattern: &str, limit: usize) -> Result<Vec<String>, BraceError> {
    let effective_limit = if limit == 0 {
        MAX_BRACE_LIMIT
    } else {
        limit.min(MAX_BRACE_LIMIT)
    };
    expand_inner(pattern, effective_limit, 0)
}

fn expand_inner(pattern: &str, limit: usize, depth: usize) -> Result<Vec<String>, BraceError> {
    if depth > MAX_BRACE_DEPTH {
        return Err(BraceError(format!(
            "Brace expansion nesting exceeds maximum depth {MAX_BRACE_DEPTH}"
        )));
    }

    let bytes = pattern.as_bytes();
    let mut i = 0;
    let mut open_idx = None;
    let mut in_bracket = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == b'[' && !in_bracket {
            in_bracket = true;
            i += 1;
            continue;
        }
        if b == b']' && in_bracket {
            in_bracket = false;
            i += 1;
            continue;
        }
        if !in_bracket && b == b'{' {
            open_idx = Some(i);
            break;
        }
        i += 1;
    }

    let Some(start) = open_idx else {
        return Ok(vec![pattern.to_string()]);
    };

    // Find matching '}' and top-level ',' separators
    let mut brace_depth = 0usize;
    let mut commas = Vec::new();
    let mut close_idx = None;
    let mut j = start;
    let mut inner_bracket = false;

    while j < bytes.len() {
        let b = bytes[j];
        if b == b'\\' && j + 1 < bytes.len() {
            j += 2;
            continue;
        }
        if b == b'[' && !inner_bracket {
            inner_bracket = true;
            j += 1;
            continue;
        }
        if b == b']' && inner_bracket {
            inner_bracket = false;
            j += 1;
            continue;
        }
        if !inner_bracket {
            if b == b'{' {
                brace_depth += 1;
            } else if b == b'}' {
                brace_depth -= 1;
                if brace_depth == 0 {
                    close_idx = Some(j);
                    break;
                }
            } else if b == b',' && brace_depth == 1 {
                commas.push(j);
            }
        }
        j += 1;
    }

    let Some(end) = close_idx else {
        // Unmatched '{' -> literal
        return Ok(vec![pattern.to_string()]);
    };

    let prefix = &pattern[..start];
    let body = &pattern[start + 1..end];
    let suffix = &pattern[end + 1..];

    let alternatives: Vec<String> = if !commas.is_empty() {
        let mut alts = Vec::with_capacity(commas.len() + 1);
        let mut prev = start + 1;
        for c in commas {
            alts.push(pattern[prev..c].to_string());
            prev = c + 1;
        }
        alts.push(pattern[prev..end].to_string());
        alts
    } else if let Some(seq) = try_expand_sequence(body, limit)? {
        seq
    } else {
        // `{foo}` with neither comma nor `..` sequence -> literal braces (same nesting depth for suffix)
        let tail_expanded = expand_inner(suffix, limit, depth)?;
        let mut out = Vec::with_capacity(tail_expanded.len());
        for t in tail_expanded {
            out.push(format!("{prefix}{{{body}}}{t}"));
        }
        return Ok(out);
    };

    // Sequential braces in suffix stay at the same nesting depth; nested braces inside `alt` increment depth.
    let suffix_expanded = expand_inner(suffix, limit, depth)?;
    let mut results = Vec::new();

    for alt in alternatives {
        let alt_expanded = expand_inner(&alt, limit, depth + 1)?;
        for a in &alt_expanded {
            for s in &suffix_expanded {
                if results.len() >= limit {
                    return Err(BraceError(format!(
                        "Brace expansion exceeds pattern limit of {limit}"
                    )));
                }
                let mut combined = String::with_capacity(prefix.len() + a.len() + s.len());
                combined.push_str(prefix);
                combined.push_str(a);
                combined.push_str(s);
                results.push(combined);
            }
        }
    }

    Ok(results)
}

fn try_expand_sequence(body: &str, limit: usize) -> Result<Option<Vec<String>>, BraceError> {
    let parts: Vec<&str> = body.split("..").collect();
    if parts.len() != 2 && parts.len() != 3 {
        return Ok(None);
    }
    let step_u64: u64 = if parts.len() == 3 {
        match parts[2].parse::<i64>() {
            Ok(0) => 1, // bash / bracex treats step 0 as 1
            Ok(s) => s.unsigned_abs(),
            Err(_) => return Ok(None),
        }
    } else {
        1
    };

    // Integer sequence
    if let (Ok(start), Ok(end)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
        let pad_width = if (parts[0].starts_with('0') && parts[0].len() > 1)
            || (parts[1].starts_with('0') && parts[1].len() > 1)
        {
            parts[0].len().max(parts[1].len())
        } else {
            0
        };
        let mut out = Vec::new();
        let mut cur = start;
        let forward = start <= end;
        loop {
            if out.len() >= limit {
                return Err(BraceError(format!(
                    "Brace sequence expansion exceeds limit of {limit}"
                )));
            }
            if pad_width > 0 && cur >= 0 {
                out.push(format!("{cur:0pad_width$}"));
            } else {
                out.push(cur.to_string());
            }
            if forward {
                match cur.checked_add_unsigned(step_u64) {
                    Some(n) if n <= end => cur = n,
                    _ => break,
                }
            } else {
                match cur.checked_sub_unsigned(step_u64) {
                    Some(n) if n >= end => cur = n,
                    _ => break,
                }
            }
        }
        return Ok(Some(out));
    }

    // Single ASCII letter sequence: a..z or A..Z
    let b0 = parts[0].as_bytes();
    let b1 = parts[1].as_bytes();
    if b0.len() == 1 && b1.len() == 1 && b0[0].is_ascii_alphabetic() && b1[0].is_ascii_alphabetic()
    {
        let start = u16::from(b0[0]);
        let end = u16::from(b1[0]);
        let mut out = Vec::new();
        let mut cur = start;
        let forward = start <= end;
        loop {
            if out.len() >= limit {
                return Err(BraceError(format!(
                    "Brace sequence expansion exceeds limit of {limit}"
                )));
            }
            out.push((cur as u8 as char).to_string());
            if step_u64 > 255 {
                break;
            }
            let step = step_u64 as u16;
            if forward {
                if cur + step <= end {
                    cur += step;
                } else {
                    break;
                }
            } else if cur >= end + step {
                cur -= step;
            } else {
                break;
            }
        }
        return Ok(Some(out));
    }

    Ok(None)
}
