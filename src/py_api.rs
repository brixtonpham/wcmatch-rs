#![forbid(unsafe_code)]

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::brace::MAX_BRACE_LIMIT;
use crate::compiler::WcMatcherCore;
use crate::flags::MatchFlags;
use crate::fs_glob::glob_filesystem;

fn normalize_limit(limit: isize) -> usize {
    if limit <= 0 {
        MAX_BRACE_LIMIT
    } else {
        (limit as usize).min(MAX_BRACE_LIMIT)
    }
}

#[pyclass(frozen, name = "WcMatcher", module = "wcmatch_rs._core")]
pub struct PyWcMatcher {
    core: WcMatcherCore,
}

#[pymethods]
impl PyWcMatcher {
    #[new]
    #[pyo3(signature = (patterns, flags=0, limit=1000, exclude=None))]
    fn new(
        patterns: Vec<String>,
        flags: u32,
        limit: isize,
        exclude: Option<Vec<String>>,
    ) -> PyResult<Self> {
        let exc = exclude.unwrap_or_default();
        let core = WcMatcherCore::compile(
            &patterns,
            &exc,
            MatchFlags::new(flags),
            normalize_limit(limit),
        )
        .map_err(PyValueError::new_err)?;
        Ok(Self { core })
    }

    fn match_path(&self, py: Python<'_>, path: String) -> bool {
        let core = &self.core;
        py.detach(|| core.is_match(&path))
    }

    fn filter(&self, py: Python<'_>, paths: Vec<String>) -> Vec<String> {
        let core = &self.core;
        py.detach(|| core.filter_batch(paths))
    }

    fn filter_indices(&self, py: Python<'_>, paths: Vec<String>) -> Vec<usize> {
        let core = &self.core;
        py.detach(|| core.filter_indices(&paths))
    }

    fn translate(&self) -> (Vec<String>, Vec<String>) {
        self.core.translate_strings()
    }
}

#[pyfunction]
#[pyo3(signature = (filename, patterns, flags=0, limit=1000, exclude=None))]
fn match_one(
    py: Python<'_>,
    filename: String,
    patterns: Vec<String>,
    flags: u32,
    limit: isize,
    exclude: Option<Vec<String>>,
) -> PyResult<bool> {
    let exc = exclude.unwrap_or_default();
    let core = WcMatcherCore::compile(
        &patterns,
        &exc,
        MatchFlags::new(flags),
        normalize_limit(limit),
    )
    .map_err(PyValueError::new_err)?;
    Ok(py.detach(|| core.is_match(&filename)))
}

#[pyfunction]
#[pyo3(signature = (paths, patterns, flags=0, limit=1000, exclude=None))]
fn filter_batch(
    py: Python<'_>,
    paths: Vec<String>,
    patterns: Vec<String>,
    flags: u32,
    limit: isize,
    exclude: Option<Vec<String>>,
) -> PyResult<Vec<String>> {
    let exc = exclude.unwrap_or_default();
    let core = WcMatcherCore::compile(
        &patterns,
        &exc,
        MatchFlags::new(flags),
        normalize_limit(limit),
    )
    .map_err(PyValueError::new_err)?;
    Ok(py.detach(|| core.filter_batch(paths)))
}

#[pyfunction]
#[pyo3(signature = (paths, patterns, flags=0, limit=1000, exclude=None))]
fn filter_batch_indices(
    py: Python<'_>,
    paths: Vec<String>,
    patterns: Vec<String>,
    flags: u32,
    limit: isize,
    exclude: Option<Vec<String>>,
) -> PyResult<Vec<usize>> {
    let exc = exclude.unwrap_or_default();
    let core = WcMatcherCore::compile(
        &patterns,
        &exc,
        MatchFlags::new(flags),
        normalize_limit(limit),
    )
    .map_err(PyValueError::new_err)?;
    Ok(py.detach(|| core.filter_indices(&paths)))
}

#[pyfunction]
#[pyo3(signature = (patterns, flags=0, limit=1000, exclude=None))]
fn translate_patterns(
    patterns: Vec<String>,
    flags: u32,
    limit: isize,
    exclude: Option<Vec<String>>,
) -> PyResult<(Vec<String>, Vec<String>)> {
    let exc = exclude.unwrap_or_default();
    let core = WcMatcherCore::compile(
        &patterns,
        &exc,
        MatchFlags::new(flags),
        normalize_limit(limit),
    )
    .map_err(PyValueError::new_err)?;
    Ok(core.translate_strings())
}

#[pyfunction]
#[pyo3(signature = (patterns, flags=0, root_dir=None, limit=1000, exclude=None))]
fn glob_fs(
    py: Python<'_>,
    patterns: Vec<String>,
    flags: u32,
    root_dir: Option<String>,
    limit: isize,
    exclude: Option<Vec<String>>,
) -> PyResult<Vec<String>> {
    let exc = exclude.unwrap_or_default();
    let mf = MatchFlags::new(flags);
    let eff_limit = normalize_limit(limit);
    py.detach(|| glob_filesystem(&patterns, &exc, root_dir.as_deref(), mf, eff_limit))
        .map_err(PyValueError::new_err)
}

pub fn register_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyWcMatcher>()?;
    m.add_function(wrap_pyfunction!(match_one, m)?)?;
    m.add_function(wrap_pyfunction!(filter_batch, m)?)?;
    m.add_function(wrap_pyfunction!(filter_batch_indices, m)?)?;
    m.add_function(wrap_pyfunction!(translate_patterns, m)?)?;
    m.add_function(wrap_pyfunction!(glob_fs, m)?)?;
    Ok(())
}
