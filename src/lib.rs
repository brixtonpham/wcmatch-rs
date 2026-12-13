#![forbid(unsafe_code)]

pub mod brace;
pub mod compiler;
pub mod flags;
pub mod fs_glob;

#[cfg(feature = "python")]
mod py_api;

#[cfg(feature = "python")]
use pyo3::prelude::*;

#[cfg(feature = "python")]
#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    py_api::register_module(m)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use crate::compiler::WcMatcherCore;
    use crate::flags::{
        MatchFlags, BRACE, CASE, DOTMATCH, EXTMATCH, GLOBSTAR, IGNORECASE, MATCHBASE, NEGATE,
        NEGATEALL, PATHNAME, SPLIT,
    };

    #[test]
    fn fnmatch_and_glob_basics() {
        let m = WcMatcherCore::compile(&["*.rs".to_string()], &[], MatchFlags::new(CASE), 1000)
            .unwrap();
        assert!(m.is_match("main.rs"));
        assert!(!m.is_match(".hidden.rs"));
        assert!(!m.is_match("main.RS"));

        let dm = WcMatcherCore::compile(
            &["*.rs".to_string()],
            &[],
            MatchFlags::new(CASE | DOTMATCH),
            1000,
        )
        .unwrap();
        assert!(dm.is_match(".hidden.rs"));

        let g = WcMatcherCore::compile(
            &["**/*.{rs,py}".to_string()],
            &[],
            MatchFlags::new(PATHNAME | GLOBSTAR | BRACE | CASE),
            1000,
        )
        .unwrap();
        assert!(g.is_match("src/lib.rs"));
        assert!(g.is_match("a/b/c/mod.py"));
        assert!(!g.is_match(".git/foo.rs"));
    }

    #[test]
    fn extglob_and_negation_and_matchbase() {
        let m = WcMatcherCore::compile(
            &["src/!(test|vendor)/*.rs".to_string()],
            &[],
            MatchFlags::new(PATHNAME | EXTMATCH | CASE),
            1000,
        )
        .unwrap();
        assert!(m.is_match("src/core/lib.rs"));
        assert!(!m.is_match("src/test/lib.rs"));
        assert!(!m.is_match("src/vendor/lib.rs"));

        let neg = WcMatcherCore::compile(
            &["*.py|!test_*.py".to_string()],
            &[],
            MatchFlags::new(SPLIT | NEGATE | CASE),
            1000,
        )
        .unwrap();
        assert!(neg.is_match("app.py"));
        assert!(!neg.is_match("test_app.py"));

        let neg_all = WcMatcherCore::compile(
            &["!*.log".to_string()],
            &[],
            MatchFlags::new(NEGATE | NEGATEALL | IGNORECASE),
            1000,
        )
        .unwrap();
        assert!(neg_all.is_match("app.py"));
        assert!(!neg_all.is_match("APP.LOG"));

        let mb = WcMatcherCore::compile(
            &["*.py".to_string()],
            &[],
            MatchFlags::new(PATHNAME | MATCHBASE | CASE),
            1000,
        )
        .unwrap();
        assert!(mb.is_match("a/b/c/app.py"));
        assert!(!mb.is_match(".hidden/app.py"));
    }

    #[test]
    fn kills_2026_redos_cves_in_linear_time() {
        let t0 = Instant::now();
        let payload = format!("{}!", "a".repeat(200));

        // CVE-2026-132276 style overlapping extglob + nested quantifiers
        for pat in [
            "*(a|a|aa)b",
            "+(*(a|aa))b",
            "@(a|a)*b",
            "a*a*a*a*a*a*a*a*a*a*b",
            "**/**/**/**/**/**/**/**/**/b",
        ] {
            let m = WcMatcherCore::compile(
                &[pat.to_string()],
                &[],
                MatchFlags::new(PATHNAME | EXTMATCH | GLOBSTAR | CASE),
                1000,
            )
            .unwrap();
            assert!(!m.is_match(&payload));
        }

        // Brace bomb rejected cleanly
        let bomb = "{a,b}".repeat(20);
        let err = WcMatcherCore::compile(&[bomb], &[], MatchFlags::new(BRACE), 1000);
        assert!(err.is_err());

        assert!(
            t0.elapsed().as_millis() < 100,
            "ReDoS suite took {:?}",
            t0.elapsed()
        );
    }
}
