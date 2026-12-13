#![forbid(unsafe_code)]

use std::collections::HashMap;

use rayon::prelude::*;
use regex::{Regex, RegexBuilder};

use crate::brace::expand_braces;
use crate::flags::{MatchFlags, GLOBSTAR, RAWCHARS};

pub const MAX_PATTERN_LEN: usize = 16_384;
pub const MAX_PATTERNS: usize = 10_000;
const MAX_EXTGLOB_DEPTH: usize = 16;
const REGEX_SIZE_LIMIT: usize = 4 * 1024 * 1024;

// ---------- Memoized polynomial-time AST for segments containing `!(...)` ----------

#[derive(Debug, Clone)]
enum ExtNode {
    Literal(Vec<char>),
    AnyChar,
    AnyStar,
    CharClass(Regex),
    Seq(Vec<usize>),
    Alt(Vec<usize>),
    Opt(usize),
    Star(usize),
    Plus(usize),
    Not(Vec<usize>),
}

#[derive(Debug, Clone)]
struct ExtAst {
    nodes: Vec<ExtNode>,
    root: usize,
    case_insensitive: bool,
    allow_leading_dot: bool,
}

impl ExtAst {
    fn is_match(&self, text: &str, dotmatch: bool) -> bool {
        if !dotmatch && !self.allow_leading_dot && text.starts_with('.') {
            return false;
        }
        let chars: Vec<char> = if self.case_insensitive {
            text.chars().flat_map(char::to_lowercase).collect()
        } else {
            text.chars().collect()
        };
        let mut memo: HashMap<(usize, usize, usize), bool> = HashMap::new();
        self.eval(self.root, &chars, 0, chars.len(), &mut memo)
    }

    fn eval(
        &self,
        id: usize,
        chars: &[char],
        s: usize,
        e: usize,
        memo: &mut HashMap<(usize, usize, usize), bool>,
    ) -> bool {
        if let Some(&cached) = memo.get(&(id, s, e)) {
            return cached;
        }
        let res = match &self.nodes[id] {
            ExtNode::Literal(lit) => e - s == lit.len() && &chars[s..e] == lit.as_slice(),
            ExtNode::AnyChar => e - s == 1,
            ExtNode::AnyStar => true,
            ExtNode::CharClass(re) => {
                if e - s != 1 {
                    false
                } else {
                    let mut buf = [0u8; 4];
                    let ch_str = chars[s].encode_utf8(&mut buf);
                    re.is_match(ch_str)
                }
            }
            ExtNode::Seq(items) => self.eval_seq(items, 0, chars, s, e, memo),
            ExtNode::Alt(branches) => branches.iter().any(|&b| self.eval(b, chars, s, e, memo)),
            ExtNode::Opt(inner) => s == e || self.eval(*inner, chars, s, e, memo),
            ExtNode::Star(inner) => {
                if s == e {
                    true
                } else {
                    self.eval_plus(*inner, chars, s, e, memo)
                }
            }
            ExtNode::Plus(inner) => self.eval_plus(*inner, chars, s, e, memo),
            ExtNode::Not(branches) => !branches.iter().any(|&b| self.eval(b, chars, s, e, memo)),
        };
        memo.insert((id, s, e), res);
        res
    }

    fn eval_seq(
        &self,
        items: &[usize],
        idx: usize,
        chars: &[char],
        s: usize,
        e: usize,
        memo: &mut HashMap<(usize, usize, usize), bool>,
    ) -> bool {
        if idx == items.len() {
            return s == e;
        }
        if idx + 1 == items.len() {
            return self.eval(items[idx], chars, s, e, memo);
        }
        let cur = items[idx];
        // Fast path for fixed-length literal or single char
        match &self.nodes[cur] {
            ExtNode::Literal(lit) => {
                let len = lit.len();
                if e - s >= len && &chars[s..s + len] == lit.as_slice() {
                    return self.eval_seq(items, idx + 1, chars, s + len, e, memo);
                }
                return false;
            }
            ExtNode::AnyChar => {
                if s < e {
                    return self.eval_seq(items, idx + 1, chars, s + 1, e, memo);
                }
                return false;
            }
            ExtNode::CharClass(_) => {
                if s < e && self.eval(cur, chars, s, s + 1, memo) {
                    return self.eval_seq(items, idx + 1, chars, s + 1, e, memo);
                }
                return false;
            }
            _ => {}
        }
        for mid in s..=e {
            if self.eval(cur, chars, s, mid, memo)
                && self.eval_seq(items, idx + 1, chars, mid, e, memo)
            {
                return true;
            }
        }
        false
    }

    fn eval_plus(
        &self,
        inner: usize,
        chars: &[char],
        s: usize,
        e: usize,
        memo: &mut HashMap<(usize, usize, usize), bool>,
    ) -> bool {
        if self.eval(inner, chars, s, e, memo) {
            return true;
        }
        // Strictly advance mid > s to guarantee termination even if inner matches empty string
        for mid in (s + 1)..e {
            if self.eval(inner, chars, s, mid, memo) && self.eval_plus(inner, chars, mid, e, memo) {
                return true;
            }
        }
        false
    }
}

struct ExtAstBuilder {
    nodes: Vec<ExtNode>,
    flags: MatchFlags,
    pathname: bool,
    ci: bool,
}

impl ExtAstBuilder {
    fn new(flags: MatchFlags, pathname: bool) -> Self {
        Self {
            nodes: Vec::new(),
            flags,
            pathname,
            ci: flags.is_case_insensitive(),
        }
    }

    fn push(&mut self, node: ExtNode) -> usize {
        let id = self.nodes.len();
        self.nodes.push(node);
        id
    }

    fn parse_seq(&mut self, s: &str, depth: usize) -> Result<usize, String> {
        if depth > MAX_EXTGLOB_DEPTH {
            return Err(format!(
                "Extglob nesting depth exceeds maximum {MAX_EXTGLOB_DEPTH}"
            ));
        }
        let bytes = s.as_bytes();
        let mut items = Vec::new();
        let mut lit = Vec::new();
        let mut i = 0;

        let flush_lit = |builder: &mut Self, items: &mut Vec<usize>, lit: &mut Vec<char>| {
            if !lit.is_empty() {
                let v = std::mem::take(lit);
                let id = builder.push(ExtNode::Literal(v));
                items.push(id);
            }
        };

        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\\' && i + 1 < bytes.len() {
                let ch = s[i + 1..].chars().next().unwrap();
                if self.ci {
                    lit.extend(ch.to_lowercase());
                } else {
                    lit.push(ch);
                }
                i += 1 + ch.len_utf8();
                continue;
            }

            if self.flags.is_extmatch()
                && matches!(b, b'@' | b'?' | b'*' | b'+' | b'!')
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'('
            {
                if let Some(close) = find_matching_paren(s, i + 1) {
                    flush_lit(self, &mut items, &mut lit);
                    let inner = &s[i + 2..close];
                    let alts = split_extglob_alts(inner);
                    let mut branch_ids = Vec::with_capacity(alts.len());
                    for alt in alts {
                        branch_ids.push(self.parse_seq(&alt, depth + 1)?);
                    }
                    let node_id = match b {
                        b'@' => self.push(ExtNode::Alt(branch_ids)),
                        b'?' => {
                            let alt_id = self.push(ExtNode::Alt(branch_ids));
                            self.push(ExtNode::Opt(alt_id))
                        }
                        b'*' => {
                            let alt_id = self.push(ExtNode::Alt(branch_ids));
                            self.push(ExtNode::Star(alt_id))
                        }
                        b'+' => {
                            let alt_id = self.push(ExtNode::Alt(branch_ids));
                            self.push(ExtNode::Plus(alt_id))
                        }
                        b'!' => self.push(ExtNode::Not(branch_ids)),
                        _ => unreachable!(),
                    };
                    items.push(node_id);
                    i = close + 1;
                    continue;
                }
            }

            match b {
                b'*' => {
                    flush_lit(self, &mut items, &mut lit);
                    while i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                        i += 1;
                    }
                    let id = self.push(ExtNode::AnyStar);
                    items.push(id);
                    i += 1;
                }
                b'?' => {
                    flush_lit(self, &mut items, &mut lit);
                    let id = self.push(ExtNode::AnyChar);
                    items.push(id);
                    i += 1;
                }
                b'[' => {
                    if let Some((class_re, next_i)) = parse_char_class(s, i, self.pathname) {
                        flush_lit(self, &mut items, &mut lit);
                        let re = build_regex(&format!("^(?:{class_re})$"), self.ci)?;
                        let id = self.push(ExtNode::CharClass(re));
                        items.push(id);
                        i = next_i;
                    } else {
                        lit.push('[');
                        i += 1;
                    }
                }
                _ => {
                    let ch = s[i..].chars().next().unwrap();
                    if self.ci {
                        lit.extend(ch.to_lowercase());
                    } else {
                        lit.push(ch);
                    }
                    i += ch.len_utf8();
                }
            }
        }
        flush_lit(self, &mut items, &mut lit);
        if items.len() == 1 {
            Ok(items[0])
        } else {
            Ok(self.push(ExtNode::Seq(items)))
        }
    }
}

// ---------- Segment & Pattern Matching ----------

#[derive(Debug, Clone)]
enum SegmentMatcher {
    GlobStar,
    Positive { re: Regex, allow_leading_dot: bool },
    ExtAst(ExtAst),
}

#[derive(Debug, Clone)]
enum CompiledPattern {
    Direct {
        re: Regex,
        allow_leading_dot: bool,
    },
    Segmented {
        segments: Vec<SegmentMatcher>,
        matchbase: bool,
        dotmatch: bool,
    },
}

impl CompiledPattern {
    fn is_match(&self, text: &str, pathname: bool, dotmatch: bool) -> bool {
        match self {
            Self::Direct {
                re,
                allow_leading_dot,
            } => {
                if !dotmatch && !allow_leading_dot && !pathname && text.starts_with('.') {
                    return false;
                }
                re.is_match(text)
            }
            Self::Segmented {
                segments,
                matchbase,
                dotmatch: dm,
            } => {
                if !pathname {
                    return match_segments(segments, &[text], *dm);
                }
                let parts: Vec<&str> = text.split('/').collect();
                if *matchbase && segments.len() == 1 {
                    if !*dm
                        && parts[..parts.len().saturating_sub(1)]
                            .iter()
                            .any(|s| s.starts_with('.') && *s != "." && *s != "..")
                    {
                        return false;
                    }
                    return match_segments(segments, &[parts[parts.len() - 1]], *dm);
                }
                match_segments(segments, &parts, *dm)
            }
        }
    }
}

fn match_segments(pats: &[SegmentMatcher], parts: &[&str], dotmatch: bool) -> bool {
    let m = pats.len();
    let n = parts.len();
    let mut dp = vec![false; n + 1];
    dp[n] = true;

    for i in (0..m).rev() {
        let mut next_dp = vec![false; n + 1];
        match &pats[i] {
            SegmentMatcher::GlobStar => {
                for j in (0..=n).rev() {
                    if dp[j] {
                        next_dp[j] = true;
                    } else if j < n && next_dp[j + 1] {
                        let seg = parts[j];
                        if dotmatch || !seg.starts_with('.') || seg == "." || seg == ".." {
                            next_dp[j] = true;
                        }
                    }
                }
            }
            SegmentMatcher::Positive {
                re,
                allow_leading_dot,
            } => {
                for j in 0..n {
                    let seg = parts[j];
                    if dp[j + 1]
                        && (dotmatch || *allow_leading_dot || !seg.starts_with('.'))
                        && re.is_match(seg)
                    {
                        next_dp[j] = true;
                    }
                }
            }
            SegmentMatcher::ExtAst(ast) => {
                for j in 0..n {
                    if dp[j + 1] && ast.is_match(parts[j], dotmatch) {
                        next_dp[j] = true;
                    }
                }
            }
        }
        dp = next_dp;
    }

    dp[0]
}

#[derive(Debug, Clone)]
pub struct WcMatcherCore {
    includes: Vec<CompiledPattern>,
    excludes: Vec<CompiledPattern>,
    include_regex_strings: Vec<String>,
    exclude_regex_strings: Vec<String>,
    raw_includes: Vec<String>,
    flags: MatchFlags,
    any_explicit_dot: bool,
}

impl WcMatcherCore {
    pub fn compile(
        patterns: &[String],
        exclude_patterns: &[String],
        flags: MatchFlags,
        limit: usize,
    ) -> Result<Self, String> {
        let mut raw_includes = Vec::new();
        let mut raw_excludes = Vec::new();

        for p in patterns {
            if p.len() > MAX_PATTERN_LEN {
                return Err(format!(
                    "Pattern length {} exceeds maximum {MAX_PATTERN_LEN}",
                    p.len()
                ));
            }
            let decoded = if flags.has(RAWCHARS) {
                decode_rawchars(p)
            } else {
                p.clone()
            };
            let remaining = MAX_PATTERNS.saturating_sub(raw_includes.len() + raw_excludes.len());
            if remaining == 0 {
                return Err(format!(
                    "Total expanded pattern count exceeds maximum {MAX_PATTERNS}"
                ));
            }
            let pieces = split_and_expand(&decoded, flags, limit.min(remaining))?;
            for piece in pieces {
                if let Some(neg) = strip_negation(&piece, flags) {
                    raw_excludes.push(neg.to_string());
                } else {
                    raw_includes.push(piece);
                }
                if raw_includes.len() + raw_excludes.len() > MAX_PATTERNS {
                    return Err(format!(
                        "Total expanded pattern count exceeds maximum {MAX_PATTERNS}"
                    ));
                }
            }
        }

        for p in exclude_patterns {
            if p.len() > MAX_PATTERN_LEN {
                return Err(format!(
                    "Exclude pattern length {} exceeds maximum {MAX_PATTERN_LEN}",
                    p.len()
                ));
            }
            let decoded = if flags.has(RAWCHARS) {
                decode_rawchars(p)
            } else {
                p.clone()
            };
            let remaining = MAX_PATTERNS.saturating_sub(raw_includes.len() + raw_excludes.len());
            if remaining == 0 {
                return Err(format!(
                    "Total expanded pattern count exceeds maximum {MAX_PATTERNS}"
                ));
            }
            let pieces = split_and_expand(&decoded, flags, limit.min(remaining))?;
            if raw_includes.len() + raw_excludes.len() + pieces.len() > MAX_PATTERNS {
                return Err(format!(
                    "Total expanded pattern count exceeds maximum {MAX_PATTERNS}"
                ));
            }
            raw_excludes.extend(pieces);
        }

        let mut negateall_injected = false;
        if raw_includes.is_empty() && !raw_excludes.is_empty() && flags.is_negateall() {
            negateall_injected = true;
            if flags.is_pathname() {
                raw_includes.push("**".to_string());
            } else {
                raw_includes.push("*".to_string());
            }
        }

        let mut includes = Vec::with_capacity(raw_includes.len());
        let mut include_regex_strings = Vec::with_capacity(raw_includes.len());
        let mut any_explicit_dot = false;

        for p in &raw_includes {
            if pattern_has_explicit_dot(p) {
                any_explicit_dot = true;
            }
            let eff_flags = if negateall_injected && flags.is_pathname() {
                MatchFlags::new(flags.0 | GLOBSTAR)
            } else {
                flags
            };
            let (compiled, re_str) = compile_single(p, eff_flags)?;
            includes.push(compiled);
            include_regex_strings.push(re_str);
        }

        let mut excludes = Vec::with_capacity(raw_excludes.len());
        let mut exclude_regex_strings = Vec::with_capacity(raw_excludes.len());
        for p in &raw_excludes {
            let (compiled, re_str) = compile_single(p, flags)?;
            excludes.push(compiled);
            exclude_regex_strings.push(re_str);
        }

        Ok(Self {
            includes,
            excludes,
            include_regex_strings,
            exclude_regex_strings,
            raw_includes,
            flags,
            any_explicit_dot,
        })
    }

    pub fn allows_dot_prefix(&self) -> bool {
        self.flags.is_dotmatch() || self.any_explicit_dot
    }

    pub fn raw_includes(&self) -> &[String] {
        &self.raw_includes
    }

    pub fn is_match(&self, path: &str) -> bool {
        let normalized = normalize_path(path, self.flags);
        let pathname = self.flags.is_pathname();
        let dotmatch = self.flags.is_dotmatch();

        let matched = self
            .includes
            .iter()
            .any(|p| p.is_match(&normalized, pathname, dotmatch));
        if !matched {
            return false;
        }
        !self
            .excludes
            .iter()
            .any(|p| p.is_match(&normalized, pathname, dotmatch))
    }

    pub fn translate_strings(&self) -> (Vec<String>, Vec<String>) {
        (
            self.include_regex_strings.clone(),
            self.exclude_regex_strings.clone(),
        )
    }

    pub fn filter_batch(&self, paths: Vec<String>) -> Vec<String> {
        if paths.len() >= 1024 {
            paths.into_par_iter().filter(|p| self.is_match(p)).collect()
        } else {
            paths.into_iter().filter(|p| self.is_match(p)).collect()
        }
    }

    pub fn filter_indices(&self, paths: &[String]) -> Vec<usize> {
        if paths.len() >= 1024 {
            paths
                .par_iter()
                .enumerate()
                .filter_map(|(i, p)| if self.is_match(p) { Some(i) } else { None })
                .collect()
        } else {
            paths
                .iter()
                .enumerate()
                .filter_map(|(i, p)| if self.is_match(p) { Some(i) } else { None })
                .collect()
        }
    }
}

/// Decode C-style character escapes for `RAWCHARS` while preserving glob escapes (`\*`, `\?`, `\[`, etc.).
fn decode_rawchars(pat: &str) -> String {
    let mut out = String::with_capacity(pat.len());
    let mut chars = pat.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('a') => {
                chars.next();
                out.push('\x07');
            }
            Some('b') => {
                chars.next();
                out.push('\x08');
            }
            Some('f') => {
                chars.next();
                out.push('\x0c');
            }
            Some('n') => {
                chars.next();
                out.push('\n');
            }
            Some('r') => {
                chars.next();
                out.push('\r');
            }
            Some('t') => {
                chars.next();
                out.push('\t');
            }
            Some('v') => {
                chars.next();
                out.push('\x0b');
            }
            Some('x') => {
                chars.next();
                let hex: String = chars.by_ref().take(2).collect();
                if hex.len() == 2 {
                    if let Ok(v) = u8::from_str_radix(&hex, 16) {
                        out.push(v as char);
                        continue;
                    }
                }
                out.push_str("\\x");
                out.push_str(&hex);
            }
            Some('u') => {
                chars.next();
                let hex: String = chars.by_ref().take(4).collect();
                if hex.len() == 4 {
                    if let Ok(v) = u32::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(v) {
                            out.push(ch);
                            continue;
                        }
                    }
                }
                out.push_str("\\u");
                out.push_str(&hex);
            }
            Some(next) => {
                chars.next();
                out.push('\\');
                out.push(next);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn normalize_path(path: &str, flags: MatchFlags) -> std::borrow::Cow<'_, str> {
    let use_win = flags.is_forcewin() || (!flags.is_forceunix() && cfg!(windows));
    if use_win && path.contains('\\') {
        std::borrow::Cow::Owned(path.replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(path)
    }
}

/// Normalize pattern slashes for Windows/FORCEWIN without clobbering escaped glob metacharacters.
fn normalize_pattern_win(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek().copied() {
                Some(
                    m @ ('*' | '?' | '[' | ']' | '{' | '}' | '!' | '@' | '+' | '(' | ')' | '.'),
                ) => {
                    chars.next();
                    out.push('\\');
                    out.push(m);
                }
                Some('\\') => {
                    chars.next();
                    out.push('/');
                }
                _ => out.push('/'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Returns true iff a pattern segment explicitly starts with a literal dot (e.g. `.foo`, `\.foo`,
/// `@(.foo|bar)`, `*(.)foo`, `?(.)foo`) so it is permitted to match leading `.` without `DOTMATCH`.
fn segment_allows_leading_dot(seg: &str, extmatch: bool) -> bool {
    if seg.starts_with('.') || seg.starts_with("\\.") {
        return true;
    }
    let bytes = seg.as_bytes();
    if extmatch
        && bytes.len() >= 2
        && matches!(bytes[0], b'@' | b'?' | b'*' | b'+')
        && bytes[1] == b'('
    {
        if let Some(close) = find_matching_paren(seg, 1) {
            let inner = &seg[2..close];
            let alts = split_extglob_alts(inner);
            if alts.iter().any(|a| segment_allows_leading_dot(a, extmatch)) {
                return true;
            }
            // For `?(...)` or `*(...)`, the group may match empty, so check what follows `)`
            if matches!(bytes[0], b'?' | b'*') {
                return segment_allows_leading_dot(&seg[close + 1..], extmatch);
            }
        }
    }
    false
}

fn pattern_has_explicit_dot(pat: &str) -> bool {
    pat.split('/')
        .any(|seg| segment_allows_leading_dot(seg, true))
}

fn split_and_expand(pat: &str, flags: MatchFlags, limit: usize) -> Result<Vec<String>, String> {
    let split_parts = if flags.is_split() {
        split_top_level_pipes(pat)
    } else {
        vec![pat.to_string()]
    };

    if !flags.is_brace() {
        return Ok(split_parts);
    }

    let mut out = Vec::new();
    for part in split_parts {
        let remaining = limit.saturating_sub(out.len());
        if remaining == 0 {
            return Err(format!(
                "Brace expansion exceeded maximum pattern count {limit}"
            ));
        }
        let expanded = expand_braces(&part, remaining).map_err(|e| e.0)?;
        if out.len() + expanded.len() > limit {
            return Err(format!(
                "Brace expansion exceeded maximum pattern count {limit}"
            ));
        }
        out.extend(expanded);
    }
    Ok(out)
}

fn split_top_level_pipes(pat: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = pat.as_bytes();
    let mut paren_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut in_bracket = false;
    let mut start = 0usize;
    let mut i = 0usize;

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
        if !in_bracket {
            match b {
                b'(' => paren_depth += 1,
                b')' => paren_depth = paren_depth.saturating_sub(1),
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                b'|' if paren_depth == 0 && brace_depth == 0 => {
                    out.push(pat[start..i].to_string());
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push(pat[start..].to_string());
    out
}

fn strip_negation(pat: &str, flags: MatchFlags) -> Option<&str> {
    if !flags.is_negate() {
        return None;
    }
    if flags.is_minusnegate() {
        return pat.strip_prefix('-');
    }
    if let Some(rest) = pat.strip_prefix('!') {
        if flags.is_extmatch() && rest.starts_with('(') {
            return None;
        }
        return Some(rest);
    }
    None
}

fn build_regex(pattern: &str, case_insensitive: bool) -> Result<Regex, String> {
    RegexBuilder::new(pattern)
        .case_insensitive(case_insensitive)
        .dot_matches_new_line(true)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|e| format!("Failed to compile pattern regex: {e}"))
}

fn compile_single(raw_pat: &str, flags: MatchFlags) -> Result<(CompiledPattern, String), String> {
    let pat_owned;
    let pat = if flags.is_pathname()
        && (flags.is_forcewin() || (!flags.is_forceunix() && cfg!(windows)))
    {
        pat_owned = normalize_pattern_win(raw_pat);
        pat_owned.as_str()
    } else {
        raw_pat
    };

    let ci = flags.is_case_insensitive();
    let pathname = flags.is_pathname();
    let dotmatch = flags.is_dotmatch();
    let extmatch = flags.is_extmatch();

    // Check if the pattern contains a CLOSED negated extglob `!(...)` when EXTMATCH is enabled
    if extmatch && contains_closed_negated_extglob(pat) {
        let raw_segs: Vec<&str> = if pathname {
            pat.split('/').collect()
        } else {
            vec![pat]
        };
        // Collapse consecutive `**` segments in Segmented mode too
        let mut segs: Vec<&str> = Vec::with_capacity(raw_segs.len());
        for s in raw_segs {
            if pathname && flags.is_globstar() && s == "**" && segs.last() == Some(&"**") {
                continue;
            }
            segs.push(s);
        }

        let mut segments = Vec::with_capacity(segs.len());
        let mut py_re_segs = Vec::with_capacity(segs.len());
        for seg in segs {
            if pathname && flags.is_globstar() && seg == "**" {
                segments.push(SegmentMatcher::GlobStar);
                py_re_segs.push(".*".to_string());
                continue;
            }
            if contains_closed_negated_extglob(seg) {
                let mut builder = ExtAstBuilder::new(flags, pathname);
                let root = builder.parse_seq(seg, 0)?;
                let ast = ExtAst {
                    nodes: builder.nodes,
                    root,
                    case_insensitive: ci,
                    allow_leading_dot: segment_allows_leading_dot(seg, extmatch),
                };
                segments.push(SegmentMatcher::ExtAst(ast));
                py_re_segs.push(translate_segment_to_python_regex(seg, flags, 0, pathname)?);
            } else {
                let re_body = translate_segment_to_regex(seg, flags, 0, pathname)?;
                let full = format!("^(?:{re_body})$");
                segments.push(SegmentMatcher::Positive {
                    re: build_regex(&full, ci)?,
                    allow_leading_dot: segment_allows_leading_dot(seg, extmatch),
                });
                py_re_segs.push(re_body);
            }
        }
        let re_str = format!("^(?:{})$", py_re_segs.join("/"));
        let matchbase = pathname && flags.is_matchbase() && !pat.contains('/');
        return Ok((
            CompiledPattern::Segmented {
                segments,
                matchbase,
                dotmatch,
            },
            re_str,
        ));
    }

    // In pathname mode with !dotmatch, use Segmented mode if any non-globstar segment starts with
    // a character class (`[...]`) or extglob that could accidentally match leading `.`
    if pathname
        && !dotmatch
        && pat.split('/').any(|seg| {
            !seg.is_empty()
                && seg != "**"
                && !segment_allows_leading_dot(seg, extmatch)
                && (seg.starts_with('[')
                    || seg.starts_with('*')
                    || seg.starts_with('?')
                    || (extmatch && seg.len() >= 2 && seg.as_bytes()[1] == b'('))
        })
    {
        let raw_segs: Vec<&str> = pat.split('/').collect();
        let mut segs: Vec<&str> = Vec::with_capacity(raw_segs.len());
        for s in raw_segs {
            if flags.is_globstar() && s == "**" && segs.last() == Some(&"**") {
                continue;
            }
            segs.push(s);
        }
        let mut segments = Vec::with_capacity(segs.len());
        let mut py_re_segs = Vec::with_capacity(segs.len());
        for seg in segs {
            if flags.is_globstar() && seg == "**" {
                segments.push(SegmentMatcher::GlobStar);
                py_re_segs.push(".*".to_string());
                continue;
            }
            let re_body = translate_segment_to_regex(seg, flags, 0, true)?;
            segments.push(SegmentMatcher::Positive {
                re: build_regex(&format!("^(?:{re_body})$"), ci)?,
                allow_leading_dot: segment_allows_leading_dot(seg, extmatch),
            });
            py_re_segs.push(re_body);
        }
        let re_str = format!("^(?:{})$", py_re_segs.join("/"));
        let matchbase = flags.is_matchbase() && !pat.contains('/');
        return Ok((
            CompiledPattern::Segmented {
                segments,
                matchbase,
                dotmatch,
            },
            re_str,
        ));
    }

    let re_str = if pathname {
        translate_pathname_to_regex(pat, flags)?
    } else {
        let body = translate_segment_to_regex(pat, flags, 0, false)?;
        format!("^(?:{body})$")
    };

    let re = build_regex(&re_str, ci)?;
    let allow_leading_dot = segment_allows_leading_dot(pat, extmatch);
    Ok((
        CompiledPattern::Direct {
            re,
            allow_leading_dot,
        },
        re_str,
    ))
}

fn contains_closed_negated_extglob(pat: &str) -> bool {
    let bytes = pat.as_bytes();
    let mut i = 0;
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
        if !in_bracket
            && b == b'!'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'('
            && find_matching_paren(pat, i + 1).is_some()
        {
            return true;
        }
        i += 1;
    }
    false
}

fn translate_pathname_to_regex(pat: &str, flags: MatchFlags) -> Result<String, String> {
    let dotmatch = flags.is_dotmatch();
    let globstar = flags.is_globstar();
    let matchbase = flags.is_matchbase() && !pat.contains('/');

    let raw_segs: Vec<&str> = pat.split('/').collect();
    let mut segs: Vec<&str> = Vec::with_capacity(raw_segs.len());
    for s in raw_segs {
        if globstar && s == "**" && segs.last() == Some(&"**") {
            continue;
        }
        segs.push(s);
    }

    let mut out = String::from("^");
    if matchbase {
        if dotmatch {
            out.push_str("(?:.*/)?");
        } else {
            out.push_str("(?:(?:[^./][^/]*/)*)");
        }
    }

    let mut i = 0;
    while i < segs.len() {
        let seg = segs[i];
        let is_last = i + 1 == segs.len();

        if globstar && seg == "**" {
            if is_last {
                if dotmatch {
                    out.push_str(".*");
                } else {
                    out.push_str("(?:[^./][^/]*(?:/[^./][^/]*)*)?");
                }
            } else if dotmatch {
                out.push_str("(?:.*/)?");
            } else {
                out.push_str("(?:[^./][^/]*/)*");
            }
            i += 1;
            continue;
        }

        if seg.is_empty() {
            if !is_last {
                out.push('/');
            }
            i += 1;
            continue;
        }

        let seg_re = translate_segment_to_regex(seg, flags, 0, true)?;
        out.push_str(&seg_re);

        if !is_last {
            out.push('/');
        }
        i += 1;
    }

    out.push('$');
    Ok(out)
}

fn translate_segment_to_python_regex(
    seg: &str,
    flags: MatchFlags,
    depth: usize,
    pathname: bool,
) -> Result<String, String> {
    if depth > MAX_EXTGLOB_DEPTH {
        return Err(format!(
            "Extglob nesting depth exceeds maximum {MAX_EXTGLOB_DEPTH}"
        ));
    }
    let bytes = seg.as_bytes();
    let any_char = if pathname { "[^/]" } else { "." };
    let any_star = if pathname { "[^/]*" } else { ".*" };
    let mut out = String::with_capacity(seg.len() * 2);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() {
            let ch = seg[i + 1..].chars().next().unwrap();
            out.push_str(&regex::escape(&ch.to_string()));
            i += 1 + ch.len_utf8();
            continue;
        }
        if flags.is_extmatch()
            && matches!(b, b'@' | b'?' | b'*' | b'+' | b'!')
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'('
        {
            if let Some(close) = find_matching_paren(seg, i + 1) {
                let inner = &seg[i + 2..close];
                let alts = split_extglob_alts(inner);
                let mut alt_res = Vec::with_capacity(alts.len());
                for alt in alts {
                    alt_res.push(translate_segment_to_python_regex(
                        &alt,
                        flags,
                        depth + 1,
                        pathname,
                    )?);
                }
                if b == b'!' {
                    out.push_str(&format!("(?:(?!(?:{})$){any_star})", alt_res.join("|")));
                } else {
                    let quant = match b {
                        b'@' => "",
                        b'?' => "?",
                        b'*' => "*",
                        b'+' => "+",
                        _ => "",
                    };
                    out.push_str(&format!("(?:{}){quant}", alt_res.join("|")));
                }
                i = close + 1;
                continue;
            }
        }
        match b {
            b'*' => {
                while i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    i += 1;
                }
                out.push_str(any_star);
                i += 1;
            }
            b'?' => {
                out.push_str(any_char);
                i += 1;
            }
            b'[' => {
                if let Some((class_re, next_i)) = parse_char_class(seg, i, pathname) {
                    out.push_str(&class_re);
                    i = next_i;
                } else {
                    out.push_str("\\[");
                    i += 1;
                }
            }
            _ => {
                let ch = seg[i..].chars().next().unwrap();
                out.push_str(&regex::escape(&ch.to_string()));
                i += ch.len_utf8();
            }
        }
    }
    Ok(out)
}

fn translate_segment_to_regex(
    seg: &str,
    flags: MatchFlags,
    depth: usize,
    pathname: bool,
) -> Result<String, String> {
    if depth > MAX_EXTGLOB_DEPTH {
        return Err(format!(
            "Extglob nesting depth exceeds maximum {MAX_EXTGLOB_DEPTH}"
        ));
    }

    let bytes = seg.as_bytes();
    let any_char = if pathname { "[^/]" } else { "." };
    let any_star = if pathname { "[^/]*" } else { ".*" };
    let extmatch = flags.is_extmatch();

    let mut out = String::with_capacity(seg.len() * 2);
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];

        // Backslash escape
        if b == b'\\' && i + 1 < bytes.len() {
            let next_ch = seg[i + 1..].chars().next().unwrap();
            out.push_str(&regex::escape(&next_ch.to_string()));
            i += 1 + next_ch.len_utf8();
            continue;
        }

        // Extglob: `@(...)`, `?(...)`, `*(...)`, `+(...)`
        if extmatch
            && matches!(b, b'@' | b'?' | b'*' | b'+')
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'('
        {
            if let Some(close) = find_matching_paren(seg, i + 1) {
                let inner = &seg[i + 2..close];
                let alts = split_extglob_alts(inner);
                let mut alt_res = Vec::with_capacity(alts.len());
                for alt in alts {
                    alt_res.push(translate_segment_to_regex(
                        &alt,
                        flags,
                        depth + 1,
                        pathname,
                    )?);
                }
                let quant = match b {
                    b'@' => "",
                    b'?' => "?",
                    b'*' => "*",
                    b'+' => "+",
                    _ => "",
                };
                out.push_str("(?:");
                out.push_str(&alt_res.join("|"));
                out.push(')');
                out.push_str(quant);
                i = close + 1;
                continue;
            }
        }

        match b {
            b'*' => {
                while i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    i += 1;
                }
                out.push_str(any_star);
                i += 1;
            }
            b'?' => {
                out.push_str(any_char);
                i += 1;
            }
            b'[' => {
                if let Some((class_re, next_i)) = parse_char_class(seg, i, pathname) {
                    out.push_str(&class_re);
                    i = next_i;
                } else {
                    out.push_str("\\[");
                    i += 1;
                }
            }
            _ => {
                let ch = seg[i..].chars().next().unwrap();
                out.push_str(&regex::escape(&ch.to_string()));
                i += ch.len_utf8();
            }
        }
    }

    Ok(out)
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_bracket = false;
    let mut i = open_idx;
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
        if !in_bracket {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn split_extglob_alts(inner: &str) -> Vec<String> {
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_bracket = false;
    let mut start = 0usize;
    let mut i = 0usize;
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
        if !in_bracket {
            match b {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b'|' if depth == 0 => {
                    out.push(inner[start..i].to_string());
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push(inner[start..].to_string());
    out
}

fn escape_char_class_char(ch: char, out: &mut String) {
    if matches!(ch, '\\' | '-' | '[' | ']' | '^' | '&' | '~') {
        out.push('\\');
    }
    out.push(ch);
}

fn parse_char_class(s: &str, start: usize, pathname: bool) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    let mut i = start + 1;
    if i >= bytes.len() {
        return None;
    }

    let negated = bytes[i] == b'!' || bytes[i] == b'^';
    if negated {
        i += 1;
    }

    let mut body = String::new();
    let mut first = true;
    let mut has_invalid_range = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b']' && !first {
            if has_invalid_range && !negated {
                // Reversed range like [z-a] matches nothing (avoid Rust regex parse error)
                return Some(("[^\x00-\u{10ffff}]".to_string(), i + 1));
            }
            let mut res = String::from("[");
            if negated {
                res.push('^');
                if pathname {
                    res.push('/');
                }
            }
            res.push_str(&body);
            res.push(']');
            return Some((res, i + 1));
        }
        first = false;

        // POSIX class `[:alpha:]`
        if b == b'[' && i + 1 < bytes.len() && bytes[i + 1] == b':' {
            if let Some(rel_end) = s[i + 2..].find(":]") {
                let posix_name = &s[i + 2..i + 2 + rel_end];
                if matches!(
                    posix_name,
                    "alnum"
                        | "alpha"
                        | "ascii"
                        | "blank"
                        | "cntrl"
                        | "digit"
                        | "graph"
                        | "lower"
                        | "print"
                        | "punct"
                        | "space"
                        | "upper"
                        | "word"
                        | "xdigit"
                ) {
                    body.push_str(&format!("[:{posix_name}:]"));
                    i = i + 2 + rel_end + 2;
                    continue;
                }
            }
        }

        // Read current char (possibly escaped)
        let (ch, next_i) = if b == b'\\' && i + 1 < bytes.len() {
            let c = s[i + 1..].chars().next()?;
            (c, i + 1 + c.len_utf8())
        } else {
            let c = s[i..].chars().next()?;
            (c, i + c.len_utf8())
        };

        // Check for range `ch-end_ch`
        if next_i + 1 < bytes.len() && bytes[next_i] == b'-' && bytes[next_i + 1] != b']' {
            let (end_ch, after_end) = if bytes[next_i + 1] == b'\\' && next_i + 2 < bytes.len() {
                let c = s[next_i + 2..].chars().next()?;
                (c, next_i + 2 + c.len_utf8())
            } else {
                let c = s[next_i + 1..].chars().next()?;
                (c, next_i + 1 + c.len_utf8())
            };
            if ch <= end_ch {
                escape_char_class_char(ch, &mut body);
                body.push('-');
                escape_char_class_char(end_ch, &mut body);
            } else {
                has_invalid_range = true;
            }
            i = after_end;
            continue;
        }

        escape_char_class_char(ch, &mut body);
        i = next_i;
    }

    None
}
