use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};
use std::collections::HashMap;

fn top<'py>(
    row: &Bound<'py, PyTuple>,
    viewer: Option<i64>,
    group: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(row.py());
    let owner = row.get_item(1)?.extract::<Option<i64>>()?;
    let visibility = row
        .get_item(6)?
        .extract::<Option<String>>()?
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "public".to_owned());
    if visibility != "public" && !(group && visibility == "group") {
        return Err(PyValueError::new_err("unexpected ranking visibility"));
    }
    out.set_item("user_id", owner)?;
    out.set_item(
        "nickname",
        row.get_item(2)?
            .extract::<Option<String>>()?
            .unwrap_or_default(),
    )?;
    out.set_item("judgment_percent", row.get_item(4)?.extract::<f64>()?)?;
    out.set_item("score", row.get_item(3)?.extract::<Option<i64>>()?)?;
    out.set_item("combo", row.get_item(5)?.extract::<Option<i64>>()?)?;
    out.set_item("is_mine", owner.is_some() && owner == viewer)?;
    out.set_item("visibility", visibility)?;
    out.set_item(
        "speed",
        row.get_item(7)?
            .extract::<Option<String>>()?
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "ultra".to_owned()),
    )?;
    Ok(out)
}

#[pyfunction]
pub fn rankings<'py>(
    py: Python<'py>,
    public: &Bound<'py, PyList>,
    groups: &Bound<'py, PyList>,
    viewer: Option<i64>,
) -> PyResult<Bound<'py, PyList>> {
    let mut group_top = HashMap::with_capacity(groups.len());
    if viewer.is_some() {
        for raw in groups.iter() {
            let row = raw.cast::<PyTuple>()?;
            group_top.insert(row.get_item(0)?.extract::<i64>()?, top(row, viewer, true)?);
        }
    }
    let result = PyList::empty(py);
    for raw in public.iter() {
        let row = raw.cast::<PyTuple>()?;
        let song = row.get_item(0)?.extract::<i64>()?;
        let item = PyDict::new(py);
        item.set_item("song_id", song)?;
        item.set_item("top", top(row, viewer, false)?)?;
        item.set_item("total_records", row.get_item(8)?.extract::<i64>()?)?;
        item.set_item("group_top", group_top.get(&song))?;
        result.append(item)?;
    }
    Ok(result)
}

#[pyfunction]
pub fn bpm_events(raw: &str) -> Option<Vec<(f64, f64)>> {
    let mut points = Vec::new();
    for part in raw.split('|').map(str::trim).filter(|s| !s.is_empty()) {
        let (frame, bpm) = part.split_once(':')?;
        let frame: i32 = frame.trim().parse().ok()?;
        let bpm: f64 = bpm.trim().parse().ok()?;
        if !bpm.is_finite() {
            return None;
        }
        let seconds = if frame % 3 == 0 && frame % 2 != 0 {
            // Decimal ties depend on the exact binary representation of frame / 60.
            format!("{:.1}", frame as f64 / 60.0).parse().ok()?
        } else {
            (frame as f64 / 6.0).round() / 10.0
        };
        points.push((seconds, bpm));
    }
    Some(points)
}

#[pyfunction]
pub fn hair_order(
    shape: Vec<usize>,
    colors: Vec<f32>,
    alternate: Option<Vec<f32>>,
) -> PyResult<Vec<usize>> {
    let n = shape.len();
    let mut ranks = vec![0usize; n];
    if colors.len() != n || alternate.as_ref().is_some_and(|a| a.len() != n) {
        return Err(PyValueError::new_err("invalid candidate length"));
    }
    for (i, &idx) in shape.iter().enumerate() {
        if idx >= n || ranks[idx] != 0 {
            return Err(PyValueError::new_err("invalid shape order"));
        }
        ranks[idx] = i + 1;
    }
    let fuse = |values: &[f32]| {
        let mut ids = (0..n).collect::<Vec<_>>();
        ids.sort_by(|&a, &b| {
            values[b]
                .partial_cmp(&values[a])
                .unwrap_or_else(|| values[a].is_nan().cmp(&values[b].is_nan()))
        });
        let mut scores = vec![0.0f32; n];
        for (rank, &i) in ids.iter().enumerate() {
            scores[i] = 1.0 / (60.0 + ranks[i] as f32) + 1.0 / (61.0 + rank as f32);
        }
        ids.sort_unstable_by(|&a, &b| scores[b].total_cmp(&scores[a]).then(a.cmp(&b)));
        ids
    };
    let mut used = vec![false; n];
    let mut result = Vec::with_capacity(120.min(n));
    let limit = if alternate.is_some() { 108 } else { 120 };
    for i in shape.iter().take(40).copied().chain(fuse(&colors)) {
        if !used[i] {
            used[i] = true;
            result.push(i);
        }
        if result.len() == limit {
            break;
        }
    }
    if let Some(values) = alternate {
        for i in fuse(&values) {
            if !used[i] {
                result.push(i);
            }
            if result.len() == 120 {
                break;
            }
        }
    }
    Ok(result)
}

#[pyclass(frozen)]
pub struct CandidateIndex {
    items: Vec<(String, String, String, String)>,
}

#[pymethods]
impl CandidateIndex {
    #[new]
    fn new(rows: &Bound<'_, PyList>) -> PyResult<Self> {
        let mut items = Vec::with_capacity(rows.len());
        for row in rows.iter() {
            items.push((
                row.get_item("id")?.str()?.to_string(),
                row.get_item("sex")?.extract()?,
                row.get_item("slot")?.extract()?,
                row.get_item("thumbnail")?.extract()?,
            ));
        }
        Ok(Self { items })
    }

    fn matching(&self, sex: &str, slot: &str, allowed: &Bound<'_, PyDict>) -> PyResult<Vec<usize>> {
        let mut matches = Vec::new();
        for (i, (id, gender, part, thumbnail)) in self.items.iter().enumerate() {
            if part != slot || (gender != sex && gender != "common") {
                continue;
            }
            if let Some(value) = allowed.get_item(id)? {
                if value.eq(thumbnail)? {
                    matches.push(i);
                }
            }
        }
        Ok(matches)
    }
}

#[pyfunction]
pub fn outfit_indices(
    allowed: &Bound<'_, PyDict>,
    by_id: &Bound<'_, PyDict>,
    rows: &Bound<'_, PyList>,
    sex: &str,
    slot: &str,
) -> PyResult<Vec<usize>> {
    let py = allowed.py();
    let slot_key = pyo3::intern!(py, "slot");
    let sex_key = pyo3::intern!(py, "sex");
    let thumb_key = pyo3::intern!(py, "thumbnail");
    let common = pyo3::intern!(py, "common");
    let part = PyString::new(py, slot);
    let gender = PyString::new(py, sex);
    let mut indices = Vec::new();
    for (id, row) in allowed.iter() {
        if !row.get_item(slot_key)?.eq(&part)? {
            continue;
        }
        let kind = row.get_item(sex_key)?;
        if !kind.eq(&gender)? && !kind.eq(common)? {
            continue;
        }
        let Some(value) = by_id.get_item(id)? else {
            continue;
        };
        let i = value.extract::<usize>()?;
        if rows
            .get_item(i)?
            .get_item(thumb_key)?
            .eq(row.get_item(thumb_key)?)?
        {
            indices.push(i);
        }
    }
    indices.sort_unstable();
    Ok(indices)
}
